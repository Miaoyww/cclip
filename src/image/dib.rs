//! Windows DIB 与 RGBA 互转。

pub const MAX_IMAGE_DIMENSION: usize = 32_768;
pub const MAX_IMAGE_PIXELS: usize = 60_000_000;

const BITMAPINFOHEADER_SIZE: usize = 40;
const BI_RGB: u32 = 0;
const BI_BITFIELDS: u32 = 3;
const BI_ALPHABITFIELDS: u32 = 6;

fn read_u16_le(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32_le(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_i32_le(data: &[u8], offset: usize) -> Option<i32> {
    read_u32_le(data, offset).map(|value| value as i32)
}

fn masked_component(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max_value = mask >> shift;
    if max_value == 0 {
        return 0;
    }
    let value = (pixel & mask) >> shift;
    (((u64::from(value) * 255) + u64::from(max_value) / 2) / u64::from(max_value)) as u8
}

fn redundant_extended_masks_size(
    raw_data: &[u8],
    offset: usize,
    red_mask: u32,
    green_mask: u32,
    blue_mask: u32,
    alpha_mask: u32,
) -> usize {
    if read_u32_le(raw_data, offset) != Some(red_mask)
        || read_u32_le(raw_data, offset + 4) != Some(green_mask)
        || read_u32_le(raw_data, offset + 8) != Some(blue_mask)
    {
        return 0;
    }
    if alpha_mask != 0 && read_u32_le(raw_data, offset + 12) == Some(alpha_mask) {
        16
    } else {
        12
    }
}

/// 将 Windows `CF_DIB` / `CF_DIBV5` 内存块解码为自上而下的 8 位 RGBA。
/// 支持 1 / 4 / 8 / 16 / 24 / 32 位及 `BI_RGB` / `BI_BITFIELDS` / `BI_ALPHABITFIELDS`。
pub fn dib_to_rgba(dib: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if dib.len() < BITMAPINFOHEADER_SIZE {
        return None;
    }

    let header_size = read_u32_le(dib, 0)? as usize;
    if header_size < BITMAPINFOHEADER_SIZE || header_size > dib.len() {
        return None;
    }

    let width_raw = read_i32_le(dib, 4)?;
    let height_raw = read_i32_le(dib, 8)?;
    if width_raw <= 0 || height_raw == 0 {
        return None;
    }
    let width = usize::try_from(width_raw).ok()?;
    let height = usize::try_from(height_raw.checked_abs()?).ok()?;
    if width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return None;
    }
    let pixel_count = width.checked_mul(height)?;
    if pixel_count == 0 || pixel_count > MAX_IMAGE_PIXELS {
        return None;
    }

    if read_u16_le(dib, 12)? != 1 {
        return None;
    }
    let bit_count = usize::from(read_u16_le(dib, 14)?);
    if !matches!(bit_count, 1 | 4 | 8 | 16 | 24 | 32) {
        return None;
    }
    let compression = read_u32_le(dib, 16)?;
    if !matches!(compression, BI_RGB | BI_BITFIELDS | BI_ALPHABITFIELDS)
        || (bit_count <= 8 && compression != BI_RGB)
    {
        return None;
    }

    let mut external_mask_size = 0usize;
    let (red_mask, green_mask, blue_mask, alpha_mask) =
        if matches!(compression, BI_BITFIELDS | BI_ALPHABITFIELDS) {
            if !matches!(bit_count, 16 | 24 | 32) {
                return None;
            }
            if header_size >= 52 {
                // BITMAPV2INFOHEADER (52 字节) 仅含 RGB 掩码；alpha 掩码从 BITMAPV3INFOHEADER (56 字节) 开始。
                let alpha = if header_size >= 56 {
                    read_u32_le(dib, 52).unwrap_or(0)
                } else {
                    0
                };
                (
                    read_u32_le(dib, 40)?,
                    read_u32_le(dib, 44)?,
                    read_u32_le(dib, 48)?,
                    alpha,
                )
            } else if header_size == BITMAPINFOHEADER_SIZE {
                let red = read_u32_le(dib, header_size)?;
                let green = read_u32_le(dib, header_size + 4)?;
                let blue = read_u32_le(dib, header_size + 8)?;
                let has_alpha = compression == BI_ALPHABITFIELDS;
                let alpha = if has_alpha {
                    read_u32_le(dib, header_size + 12)?
                } else {
                    0
                };
                external_mask_size = if has_alpha { 16 } else { 12 };
                (red, green, blue, alpha)
            } else {
                return None;
            }
        } else {
            match bit_count {
                16 => (0x0000_7c00, 0x0000_03e0, 0x0000_001f, 0),
                24 | 32 => (0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000),
                _ => (0, 0, 0, 0),
            }
        };

    if matches!(compression, BI_BITFIELDS | BI_ALPHABITFIELDS)
        && (red_mask == 0 || green_mask == 0 || blue_mask == 0)
    {
        return None;
    }

    let redundant_mask_size =
        if header_size > BITMAPINFOHEADER_SIZE && matches!(compression, BI_BITFIELDS | BI_ALPHABITFIELDS) {
            redundant_extended_masks_size(dib, header_size, red_mask, green_mask, blue_mask, alpha_mask)
        } else {
            0
        };

    let palette_entries = if bit_count <= 8 {
        let declared = read_u32_le(dib, 32)? as usize;
        let maximum = 1usize.checked_shl(bit_count as u32)?;
        if declared == 0 {
            maximum
        } else if declared <= maximum {
            declared
        } else {
            return None;
        }
    } else {
        0
    };
    let palette_size = palette_entries.checked_mul(4)?;
    let palette_offset = header_size
        .checked_add(external_mask_size)?
        .checked_add(redundant_mask_size)?;
    let pixel_data_offset = palette_offset.checked_add(palette_size)?;
    if pixel_data_offset > dib.len() {
        return None;
    }

    let row_bits = width.checked_mul(bit_count)?;
    let row_stride_formula = row_bits.checked_add(31)?.checked_div(32)?.checked_mul(4)?;
    let available = dib.len().checked_sub(pixel_data_offset)?;
    let size_image = read_u32_le(dib, 20)? as usize;
    let row_stride = if size_image > 0 && size_image % height == 0 {
        let candidate = size_image / height;
        let candidate_size = candidate.checked_mul(height)?;
        if candidate >= row_stride_formula
            && candidate <= row_stride_formula.saturating_add(4096)
            && candidate_size <= available
        {
            candidate
        } else {
            row_stride_formula
        }
    } else {
        row_stride_formula
    };
    let required_pixel_bytes = row_stride.checked_mul(height)?;
    if required_pixel_bytes > available {
        return None;
    }

    let mut rgba = vec![0u8; pixel_count.checked_mul(4)?];
    let raw_bi_rgb_alpha = bit_count == 32 && compression == BI_RGB;
    let mut any_alpha = false;

    for y in 0..height {
        let source_y = if height_raw > 0 { height - 1 - y } else { y };
        let row_start = pixel_data_offset.checked_add(source_y.checked_mul(row_stride)?)?;
        let row = dib.get(row_start..row_start.checked_add(row_stride)?)?;

        for x in 0..width {
            let dst = y.checked_mul(width)?.checked_add(x)?.checked_mul(4)?;
            let (r, g, b, a) = match bit_count {
                1 | 4 | 8 => {
                    let index = match bit_count {
                        1 => (row.get(x / 8)? >> (7 - (x % 8))) & 0x01,
                        4 => {
                            let byte = *row.get(x / 2)?;
                            if x % 2 == 0 { byte >> 4 } else { byte & 0x0f }
                        }
                        8 => *row.get(x)?,
                        _ => unreachable!(),
                    } as usize;
                    if index >= palette_entries {
                        return None;
                    }
                    let color_offset = palette_offset.checked_add(index.checked_mul(4)?)?;
                    let color = dib.get(color_offset..color_offset + 4)?;
                    (color[2], color[1], color[0], 255)
                }
                16 => {
                    let offset = x.checked_mul(2)?;
                    let bytes = row.get(offset..offset + 2)?;
                    let pixel = u16::from_le_bytes([bytes[0], bytes[1]]) as u32;
                    let a = if alpha_mask == 0 {
                        255
                    } else {
                        masked_component(pixel, alpha_mask)
                    };
                    (
                        masked_component(pixel, red_mask),
                        masked_component(pixel, green_mask),
                        masked_component(pixel, blue_mask),
                        a,
                    )
                }
                24 => {
                    let offset = x.checked_mul(3)?;
                    let bytes = row.get(offset..offset + 3)?;
                    if compression == BI_RGB {
                        (bytes[2], bytes[1], bytes[0], 255)
                    } else {
                        let pixel = u32::from(bytes[0])
                            | (u32::from(bytes[1]) << 8)
                            | (u32::from(bytes[2]) << 16);
                        let a = if alpha_mask == 0 {
                            255
                        } else {
                            masked_component(pixel, alpha_mask)
                        };
                        (
                            masked_component(pixel, red_mask),
                            masked_component(pixel, green_mask),
                            masked_component(pixel, blue_mask),
                            a,
                        )
                    }
                }
                32 => {
                    let offset = x.checked_mul(4)?;
                    let bytes = row.get(offset..offset + 4)?;
                    let pixel = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                    let a = if raw_bi_rgb_alpha {
                        bytes[3]
                    } else if alpha_mask == 0 {
                        255
                    } else {
                        masked_component(pixel, alpha_mask)
                    };
                    (
                        masked_component(pixel, red_mask),
                        masked_component(pixel, green_mask),
                        masked_component(pixel, blue_mask),
                        a,
                    )
                }
                _ => return None,
            };

            rgba[dst] = r;
            rgba[dst + 1] = g;
            rgba[dst + 2] = b;
            rgba[dst + 3] = a;
            any_alpha |= a != 0;
        }
    }

    // 很多应用写 32 位 BI_RGB 时不填 alpha，全 0 时按不透明处理。
    if raw_bi_rgb_alpha && !any_alpha {
        for alpha in rgba.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }
    }

    Some((width as u32, height as u32, rgba))
}

/// 把非预乘 RGBA 行（顶部在前）编码成 BITMAPINFOHEADER + 32 位像素行（底部在前）。
pub fn rgba_to_dib(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    let size = width as usize * height as usize * 4;
    let mut dib = Vec::with_capacity(BITMAPINFOHEADER_SIZE + size);
    dib.extend_from_slice(&(BITMAPINFOHEADER_SIZE as u32).to_le_bytes());
    dib.extend_from_slice(&(width as i32).to_le_bytes());
    dib.extend_from_slice(&(height as i32).to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&BI_RGB.to_le_bytes());
    dib.extend_from_slice(&(size as u32).to_le_bytes());
    dib.extend_from_slice(&[0u8; 16]);
    for row in rgba.chunks_exact(width as usize * 4).rev() {
        for pixel in row.chunks_exact(4) {
            dib.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    dib
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dib_header(
        header_size: u32,
        width: i32,
        height: i32,
        bit_count: u16,
        compression: u32,
        image_size: u32,
        color_count: u32,
    ) -> Vec<u8> {
        let mut header = vec![0u8; header_size as usize];
        header[0..4].copy_from_slice(&header_size.to_le_bytes());
        header[4..8].copy_from_slice(&width.to_le_bytes());
        header[8..12].copy_from_slice(&height.to_le_bytes());
        header[12..14].copy_from_slice(&1u16.to_le_bytes());
        header[14..16].copy_from_slice(&bit_count.to_le_bytes());
        header[16..20].copy_from_slice(&compression.to_le_bytes());
        header[20..24].copy_from_slice(&image_size.to_le_bytes());
        header[32..36].copy_from_slice(&color_count.to_le_bytes());
        header
    }

    #[test]
    fn decodes_32bit_bi_rgb_and_repairs_zero_alpha() {
        let mut dib = dib_header(40, 2, 1, 32, BI_RGB, 8, 0);
        dib.extend_from_slice(&[0, 0, 255, 0, 0, 255, 0, 0]);
        let (w, h, rgba) = dib_to_rgba(&dib).expect("32-bit DIB");
        assert_eq!((w, h), (2, 1));
        assert_eq!(rgba, vec![255, 0, 0, 255, 0, 255, 0, 255]);
    }

    #[test]
    fn decodes_top_down_24bit_rows_with_padding() {
        let mut dib = dib_header(40, 1, -2, 24, BI_RGB, 8, 0);
        dib.extend_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]);
        let (w, h, rgba) = dib_to_rgba(&dib).expect("24-bit DIB");
        assert_eq!((w, h), (1, 2));
        assert_eq!(rgba, vec![255, 0, 0, 255, 0, 0, 255, 255]);
    }

    #[test]
    fn decodes_16bit_bitfields() {
        let mut dib = dib_header(40, 1, 1, 16, BI_BITFIELDS, 4, 0);
        dib.extend_from_slice(&0x0000_f800u32.to_le_bytes());
        dib.extend_from_slice(&0x0000_07e0u32.to_le_bytes());
        dib.extend_from_slice(&0x0000_001fu32.to_le_bytes());
        dib.extend_from_slice(&[0x00, 0xf8, 0x00, 0x00]);
        let (w, h, rgba) = dib_to_rgba(&dib).expect("16-bit bitfields DIB");
        assert_eq!((w, h), (1, 1));
        assert_eq!(rgba, vec![255, 0, 0, 255]);
    }

    #[test]
    fn decodes_8bit_palette_dib() {
        let mut dib = dib_header(40, 2, 1, 8, BI_RGB, 4, 2);
        // BGR0 palette: index 0 = red, index 1 = blue
        dib.extend_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]);
        dib.extend_from_slice(&[0, 1, 0, 0]);
        let (w, h, rgba) = dib_to_rgba(&dib).expect("8-bit palette DIB");
        assert_eq!((w, h), (2, 1));
        assert_eq!(rgba, vec![255, 0, 0, 255, 0, 0, 255, 255]);
    }

    #[test]
    fn v2_header_52_bytes_does_not_read_pixels_as_alpha_mask() {
        let mut dib = dib_header(52, 1, 1, 32, BI_BITFIELDS, 4, 0);
        dib[40..44].copy_from_slice(&0x00ff_0000u32.to_le_bytes());
        dib[44..48].copy_from_slice(&0x0000_ff00u32.to_le_bytes());
        dib[48..52].copy_from_slice(&0x0000_00ffu32.to_le_bytes());
        dib.extend_from_slice(&[0, 128, 255, 0]);
        let (_, _, rgba) = dib_to_rgba(&dib).expect("52-byte BITMAPV2INFOHEADER DIB");
        assert_eq!(rgba, vec![255, 128, 0, 255]);
    }

    #[test]
    fn decodes_bi_alphabitfields_with_40_byte_header() {
        let mut dib = dib_header(40, 1, 1, 32, BI_ALPHABITFIELDS, 4, 0);
        dib.extend_from_slice(&0x00ff_0000u32.to_le_bytes());
        dib.extend_from_slice(&0x0000_ff00u32.to_le_bytes());
        dib.extend_from_slice(&0x0000_00ffu32.to_le_bytes());
        dib.extend_from_slice(&0xff00_0000u32.to_le_bytes());
        dib.extend_from_slice(&[10, 20, 30, 128]);
        let (_, _, rgba) = dib_to_rgba(&dib).expect("BI_ALPHABITFIELDS DIB");
        assert_eq!(rgba, vec![30, 20, 10, 128]);
    }

    #[test]
    fn rejects_invalid_or_oversized_dimensions() {
        assert!(dib_to_rgba(&dib_header(40, 0, 1, 32, BI_RGB, 0, 0)).is_none());
        assert!(dib_to_rgba(&dib_header(40, i32::MAX, 1, 32, BI_RGB, 0, 0)).is_none());
        assert!(dib_to_rgba(&dib_header(40, 1, i32::MIN, 32, BI_RGB, 0, 0)).is_none());
    }
}
