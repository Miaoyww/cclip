//! PNG 编码（基于 `image` crate，带 deflate 压缩）。

use std::io::Cursor;

use image::{ImageFormat, RgbaImage};

pub fn encode_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4));
    let Some(expected) = expected else {
        return Vec::new();
    };
    if width == 0 || height == 0 || rgba.len() < expected {
        return Vec::new();
    }
    let Some(img) = RgbaImage::from_raw(width, height, rgba[..expected].to_vec()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if img
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .is_err()
    {
        return Vec::new();
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn encodes_png_readable_by_cpui() {
        let rgba: Vec<u8> = (0..2 * 3 * 4).map(|i| (i * 7 % 256) as u8).collect();
        let png = super::encode_rgba(2, 3, &rgba);
        assert!(png.starts_with(b"\x89PNG"));
        let bitmap = cpui::Bitmap::from_png(&png).expect("valid png");
        assert_eq!(bitmap.size(), (2, 3));
    }
}
