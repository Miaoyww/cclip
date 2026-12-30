//! 图像编解码：原图格式识别、多格式解码（PNG/GIF/JPEG/WebP/BMP）、PNG 编码与 Windows DIB 互转。

use std::io::Cursor;

use image::{ImageReader, Limits};

pub mod dib;
pub mod png;

pub use dib::{MAX_IMAGE_DIMENSION, MAX_IMAGE_PIXELS, dib_to_rgba, rgba_to_dib};
pub use png::encode_rgba;

const MAX_DECODE_ALLOC_BYTES: u64 = 256 * 1024 * 1024;

/// 根据文件头 magic bytes 识别图片扩展名（png / gif / jpg / webp / bmp）。
pub fn image_extension_from_magic(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        Some("png")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        Some("jpg")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("webp")
    } else if bytes.starts_with(b"BM") {
        Some("bmp")
    } else {
        None
    }
}

/// 将 PNG / GIF / JPEG / WebP / BMP 字节解码为自上而下的 RGBA（动图 GIF 取首帧）。
pub fn decode_to_rgba(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION as u32);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION as u32);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
    let mut reader = reader;
    reader.limits(limits);
    let rgba = reader.decode().ok()?.into_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0
        || height == 0
        || (width as usize)
            .checked_mul(height as usize)
            .is_none_or(|n| n > MAX_IMAGE_PIXELS)
    {
        return None;
    }
    Some((width, height, rgba.into_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_image_magic_bytes() {
        assert_eq!(
            image_extension_from_magic(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0]),
            Some("png")
        );
        assert_eq!(image_extension_from_magic(b"GIF89a\x01\x00"), Some("gif"));
        assert_eq!(image_extension_from_magic(b"GIF87a\x01\x00"), Some("gif"));
        assert_eq!(image_extension_from_magic(&[0xff, 0xd8, 0xff]), Some("jpg"));
        assert_eq!(image_extension_from_magic(b"RIFF\x00\x00\x00\x00WEBP"), Some("webp"));
        assert_eq!(image_extension_from_magic(b"BM\x00\x00"), Some("bmp"));
        assert_eq!(image_extension_from_magic(b"not an image"), None);
    }

    #[test]
    fn decodes_encoded_png_round_trip() {
        let rgba = vec![255, 0, 0, 255, 0, 255, 0, 255];
        let png = encode_rgba(2, 1, &rgba);
        let (w, h, decoded) = decode_to_rgba(&png).expect("decode png");
        assert_eq!((w, h), (2, 1));
        assert_eq!(decoded, rgba);
    }
}
