//! Windows DIB 与 RGBA 互转。

pub fn dib_to_rgba(dib: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if dib.len() < 40 {
        return None;
    }
    let u16_at = |at: usize| -> Option<u16> {
        Some(u16::from_le_bytes(dib.get(at..at + 2)?.try_into().ok()?))
    };
    let u32_at = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?))
    };
    let i32_at = |at: usize| -> Option<i32> {
        Some(i32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?))
    };
    let header = u32_at(0)? as usize;
    if header < 40 || dib.len() < header {
        return None;
    }
    let width = i32_at(4)?;
    let height_raw = i32_at(8)?;
    if width <= 0 || height_raw == 0 {
        return None;
    }
    let top_down = height_raw < 0;
    let height = height_raw.unsigned_abs();
    let width = width as u32;
    let bitcount = u16_at(14)?;
    let compression = u32_at(16)?;
    if !(bitcount == 24 || bitcount == 32) {
        return None;
    }
    let (masks, data_offset) = if compression == 0 {
        (
            [
                0x00ff_0000u32,
                0x0000_ff00u32,
                0x0000_00ffu32,
                if bitcount == 32 { 0xff00_0000 } else { 0 },
            ],
            header,
        )
    } else if compression == 3 {
        let masks = if header >= 52 {
            [u32_at(40)?, u32_at(44)?, u32_at(48)?, u32_at(52).unwrap_or(0)]
        } else {
            [u32_at(header)?, u32_at(header + 4)?, u32_at(header + 8)?, 0]
        };
        let offset = if header >= 52 { header } else { header + 12 };
        (masks, offset)
    } else {
        return None;
    };
    let bytes_per_pixel = (bitcount / 8) as usize;
    let stride = (width as usize * bytes_per_pixel).div_ceil(4) * 4;
    if dib.len() < data_offset + stride * height as usize {
        return None;
    }
    let channel = |pixel: u32, mask: u32, default: u8| -> u8 {
        if mask == 0 {
            return default;
        }
        let shift = mask.trailing_zeros();
        let max = mask >> shift;
        if max == 0 {
            return default;
        }
        (((pixel & mask) >> shift) * 255 / max) as u8
    };
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    let mut any_alpha = false;
    for row in 0..height as usize {
        let src_row = if top_down {
            row
        } else {
            height as usize - 1 - row
        };
        let base = data_offset + src_row * stride;
        for col in 0..width as usize {
            let p = base + col * bytes_per_pixel;
            let pixel = if bytes_per_pixel == 4 {
                u32::from_le_bytes([dib[p], dib[p + 1], dib[p + 2], dib[p + 3]])
            } else {
                u32::from_le_bytes([dib[p], dib[p + 1], dib[p + 2], 0])
            };
            let r = channel(pixel, masks[0], 0);
            let g = channel(pixel, masks[1], 0);
            let b = channel(pixel, masks[2], 0);
            let a = channel(pixel, masks[3], 255);
            if a != 0 {
                any_alpha = true;
            }
            let dst = (row * width as usize + col) * 4;
            rgba[dst] = r;
            rgba[dst + 1] = g;
            rgba[dst + 2] = b;
            rgba[dst + 3] = a;
        }
    }
    if !any_alpha {
        for pixel in rgba.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
    }
    Some((width, height, rgba))
}

/// 把非预乘 RGBA 行（顶部在前）编码成 BITMAPINFOHEADER + 32 位像素行（底部在前）。
pub fn rgba_to_dib(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    let size = width as usize * height as usize * 4;
    let mut dib = Vec::with_capacity(40 + size);
    // BITMAPINFOHEADER
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(width as i32).to_le_bytes());
    dib.extend_from_slice(&(height as i32).to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    dib.extend_from_slice(&(size as u32).to_le_bytes());
    dib.extend_from_slice(&[0u8; 16]); // 分辨率与调色板
    for row in rgba.chunks_exact(width as usize * 4).rev() {
        for pixel in row.chunks_exact(4) {
            let [r, g, b, a] = [pixel[0], pixel[1], pixel[2], pixel[3]];
            dib.extend_from_slice(&[b, g, r, a]);
        }
    }
    dib
}
