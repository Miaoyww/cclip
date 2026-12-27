//! 图像编解码：PNG 编码与 Windows DIB 互转。

pub mod dib;
pub mod png;

pub use dib::{dib_to_rgba, rgba_to_dib};
pub use png::encode_rgba;