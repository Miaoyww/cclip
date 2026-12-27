//! 应用图标（窗口 + 托盘）。
//!
//! 加载顺序：
//! 1. 运行时可替换的文件：`icon.ico` / `icon.png`（exe 同目录、`assets/` 子目录、当前目录的 `assets/`）；
//! 2. 编译期嵌入的 `assets/icon.png`（`include_bytes!`，与 Tauri 打包图标的方式一致）；
//! 3. 程序化生成的设计（NonsClip C1 · 纯白高级版，64×64）作为兜底。
//!
//! 支持 PNG（cpui 内置解码）与 ICO（含 PNG 压缩与 BPM 两种条目，取最大尺寸）。

use std::path::PathBuf;

const EMBEDDED_PNG: &[u8] = include_bytes!("../assets/icon.png");
const EMBEDDED_TRAY_PNG: &[u8] = include_bytes!("../assets/tray.png");
const DESIGN_SIZE: f32 = 512.0;

/// 返回 (宽, 高, RGBA 非预乘) 的应用图标。
pub fn app_icon_rgba() -> (u32, u32, Vec<u8>) {
    if let Some(icon) = load_file_icon() {
        return icon;
    }
    if let Some(icon) = decode_png(EMBEDDED_PNG) {
        return icon;
    }
    render(64)
}

/// 托盘图标（优先使用编译期嵌入的托盘专用 64×64 图标，失败时回退至应用图标降采样）。
pub fn tray_icon_rgba() -> (u32, u32, Vec<u8>) {
    if let Some(icon) = decode_png(EMBEDDED_TRAY_PNG) {
        return icon;
    }
    let (w, h, rgba) = app_icon_rgba();
    if w == 32 && h == 32 {
        return (w, h, rgba);
    }
    downsample(&rgba, w, h, 32)
}

pub fn app_icon_bitmap() -> Option<cpui::Bitmap> {
    let (w, h, rgba) = app_icon_rgba();
    cpui::Bitmap::from_rgba(w, h, rgba)
}

// ---------------------------------------------------------------------------
// 文件 / 格式解码
// ---------------------------------------------------------------------------

fn icon_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        dirs.push(parent.to_path_buf());
        dirs.push(parent.join("assets"));
    }
    dirs.push(PathBuf::from("assets"));
    dirs.push(PathBuf::from("."));
    dirs
}

fn load_file_icon() -> Option<(u32, u32, Vec<u8>)> {
    for dir in icon_dirs() {
        for name in ["icon.ico", "icon.png", "logo.png"] {
            let Ok(bytes) = std::fs::read(dir.join(name)) else {
                continue;
            };
            let decoded = if name.ends_with(".ico") {
                decode_ico(&bytes)
            } else {
                decode_png(&bytes)
            };
            if let Some(icon) = decoded {
                return Some(icon);
            }
        }
    }
    None
}

fn decode_png(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let bitmap = cpui::Bitmap::from_png(bytes).ok()?;
    let (w, h) = bitmap.size();
    (w > 0 && h > 0).then(|| (w, h, bitmap.rgba().to_vec()))
}

/// 解析 Windows ICO：取最大（同尺寸时取位深最高）的条目。
fn decode_ico(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.len() < 6 {
        return None;
    }
    let u16_at = |at: usize| -> Option<u16> {
        Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
    };
    let u32_at = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    if u16_at(0)? != 0 || u16_at(2)? != 1 {
        return None;
    }
    let count = u16_at(4)? as usize;
    let mut best: Option<(u32, u16, usize, usize)> = None; // 面积、位深、偏移、长度
    for index in 0..count {
        let base = 6 + index * 16;
        if base + 16 > bytes.len() {
            break;
        }
        let w = if bytes[base] == 0 {
            256
        } else {
            u32::from(bytes[base])
        };
        let h = if bytes[base + 1] == 0 {
            256
        } else {
            u32::from(bytes[base + 1])
        };
        let bit_count = u16_at(base + 6)?;
        let len = u32_at(base + 8)? as usize;
        let offset = u32_at(base + 12)? as usize;
        let score = w * h;
        if best.is_none_or(|(s, bits, ..)| score > s || (score == s && bit_count > bits)) {
            best = Some((score, bit_count, offset, len));
        }
    }
    let (_, bit_count, offset, len) = best?;
    let data = bytes.get(offset..offset.checked_add(len)?)?;

    // Vista+ 的 ICO 条目可以直接是 PNG。
    if data.starts_with(b"\x89PNG") {
        return decode_png(data);
    }

    // 否则是 BMP（DIB）：高度是图标高度的两倍（下半部分为 AND 掩码）。
    let mut dib = data.to_vec();
    if dib.len() < 40 {
        return None;
    }
    let header = u32::from_le_bytes(dib[0..4].try_into().ok()?) as usize;
    let raw_height = i32::from_le_bytes(dib[8..12].try_into().ok()?);
    let height = raw_height / 2;
    dib[8..12].copy_from_slice(&height.to_le_bytes());
    let (width, height, mut rgba) = crate::image::dib_to_rgba(&dib)?;

    // AND 掩码：1 位/像素，位于 XOR 像素数据之后，每行按 32 位对齐。
    let bytes_per_pixel = (bit_count / 8).max(1) as usize;
    let xor_stride = (width as usize * bytes_per_pixel).div_ceil(4) * 4;
    let mask_offset = header + xor_stride * height as usize;
    let mask_stride = width.div_ceil(32) as usize * 4;
    if let Some(mask) = data.get(mask_offset..)
        && mask.len() >= mask_stride * height as usize
    {
        for row in 0..height as usize {
            for col in 0..width as usize {
                let bit = (mask[row * mask_stride + col / 8] >> (7 - (col % 8))) & 1;
                if bit == 1 {
                    rgba[(row * width as usize + col) * 4 + 3] = 0;
                }
            }
        }
    }
    Some((width, height, rgba))
}

/// 盒式降采样（用于托盘 32×32）。
fn downsample(rgba: &[u8], w: u32, h: u32, target: u32) -> (u32, u32, Vec<u8>) {
    let target = target.min(w).min(h).max(1);
    let mut out = vec![0u8; (target * target * 4) as usize];
    for y in 0..target {
        let y0 = (y * h) / target;
        let y1 = ((y + 1) * h).div_ceil(target).max(y0 + 1).min(h);
        for x in 0..target {
            let x0 = (x * w) / target;
            let x1 = ((x + 1) * w).div_ceil(target).max(x0 + 1).min(w);
            let mut acc = [0u32; 4];
            let mut count = 0u32;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let idx = ((sy * w + sx) * 4) as usize;
                    if idx + 3 >= rgba.len() {
                        continue;
                    }
                    let alpha = u32::from(rgba[idx + 3]);
                    acc[0] += u32::from(rgba[idx]) * alpha;
                    acc[1] += u32::from(rgba[idx + 1]) * alpha;
                    acc[2] += u32::from(rgba[idx + 2]) * alpha;
                    acc[3] += alpha;
                    count += 1;
                }
            }
            let dst = ((y * target + x) * 4) as usize;
            if count > 0 && acc[3] > 0 {
                out[dst] = (acc[0] / acc[3]) as u8;
                out[dst + 1] = (acc[1] / acc[3]) as u8;
                out[dst + 2] = (acc[2] / acc[3]) as u8;
                out[dst + 3] = (acc[3] / count) as u8;
            }
        }
    }
    (target, target, out)
}

// ---------------------------------------------------------------------------
// 程序化兜底设计（NonsClip C1 · 纯白高级版）
// ---------------------------------------------------------------------------

fn inside_round_rect(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    if x < x0 || x > x1 || y < y0 || y > y1 {
        return false;
    }
    let cx = x.clamp(x0 + r, x1 - r);
    let cy = y.clamp(y0 + r, y1 - r);
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= r * r
}

/// 连续超椭圆（squircle）判定，中心 (256, 256)。
fn inside_squircle(x: f32, y: f32, half: f32) -> bool {
    let dx = ((x - 256.0).abs() / half).max(0.0);
    let dy = ((y - 256.0).abs() / half).max(0.0);
    dx.powf(4.6) + dy.powf(4.6) <= 1.0
}

/// 程序化渲染（size×size）。
pub fn render(size: u32) -> (u32, u32, Vec<u8>) {
    let ss = 4u32; // 4×4 超采样抗锯齿
    let bg = [0xff, 0xff, 0xff]; // 纯白底 #FFFFFF
    let border = [0xdc, 0xde, 0xe8]; // 极细描边 #DCDFE8
    let ink = [0x17, 0x17, 0x17]; // 墨黑 #171717
    let accent = [0x24, 0x5d, 0xf1]; // Nons 项目主 Accent 蓝 #245DF1

    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0u32; 4];
            for sy in 0..ss {
                for sx in 0..ss {
                    let px =
                        (x as f32 + (sx as f32 + 0.5) / ss as f32) * (DESIGN_SIZE / size as f32);
                    let py =
                        (y as f32 + (sy as f32 + 0.5) / ss as f32) * (DESIGN_SIZE / size as f32);
                    let mut color = [0u8; 4];

                    if inside_squircle(px, py, 228.0) {
                        // 外圈细描边，内部填充纯白
                        color = if inside_squircle(px, py, 214.0) {
                            [bg[0], bg[1], bg[2], 255]
                        } else {
                            [border[0], border[1], border[2], 255]
                        };

                        // 剪贴板圆角粗框
                        let on_board_outer =
                            inside_round_rect(px, py, 132.0, 136.0, 380.0, 402.0, 50.0);
                        let in_board_inner =
                            inside_round_rect(px, py, 164.0, 168.0, 348.0, 370.0, 18.0);
                        if on_board_outer && !in_board_inner {
                            color = [ink[0], ink[1], ink[2], 255];
                        }

                        // 顶部夹头留白缺口
                        if inside_round_rect(px, py, 190.0, 114.0, 322.0, 176.0, 31.0) {
                            color = [bg[0], bg[1], bg[2], 255];
                        }

                        // 顶部 Accent 蓝夹扣胶囊
                        if inside_round_rect(px, py, 206.0, 122.0, 306.0, 168.0, 23.0) {
                            color = [accent[0], accent[1], accent[2], 255];
                        }

                        // 内部两条圆角内容条（上墨黑、下 Accent 蓝）
                        if inside_round_rect(px, py, 204.0, 224.0, 308.0, 254.0, 15.0) {
                            color = [ink[0], ink[1], ink[2], 255];
                        }
                        if inside_round_rect(px, py, 204.0, 280.0, 276.0, 310.0, 15.0) {
                            color = [accent[0], accent[1], accent[2], 255];
                        }
                    }

                    acc[0] += u32::from(color[0]) * u32::from(color[3]);
                    acc[1] += u32::from(color[1]) * u32::from(color[3]);
                    acc[2] += u32::from(color[2]) * u32::from(color[3]);
                    acc[3] += u32::from(color[3]);
                }
            }
            let n = ss * ss;
            let alpha = acc[3] / n;
            let idx = ((y * size + x) * 4) as usize;
            if alpha > 0 {
                rgba[idx] = (acc[0] / acc[3]) as u8;
                rgba[idx + 1] = (acc[1] / acc[3]) as u8;
                rgba[idx + 2] = (acc[2] / acc[3]) as u8;
                rgba[idx + 3] = alpha as u8;
            }
        }
    }
    (size, size, rgba)
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "调试用：导出当前图标到临时目录"]
    fn dump_icon() {
        let (w, h, rgba) = super::app_icon_rgba();
        let png = crate::image::encode_rgba(w, h, &rgba);
        let path = std::env::temp_dir().join("nonsclip-icon.png");
        std::fs::write(&path, png).unwrap();
        println!("wrote {}", path.display());
    }

    #[test]
    fn embedded_png_decodes() {
        let icon = super::decode_png(super::EMBEDDED_PNG).expect("assets/icon.png 可解码");
        assert!(icon.0 >= 64 && icon.1 >= 64);
        let tray = super::tray_icon_rgba();
        assert_eq!(tray.0, 64);
        assert_eq!(tray.1, 64);
        assert_eq!(tray.2.len(), 64 * 64 * 4);
    }

    #[test]
    fn embedded_tray_png_is_full_bleed_rounded_white() {
        let (width, height, rgba) =
            super::decode_png(super::EMBEDDED_TRAY_PNG).expect("assets/tray.png 可解码");
        assert_eq!((width, height), (64, 64));
        let width = width as usize;
        let height = height as usize;
        let edge_midpoints = [
            (width / 2) * 4,
            ((height - 1) * width + width / 2) * 4,
            ((height / 2) * width) * 4,
            ((height / 2) * width + width - 1) * 4,
        ];
        for offset in edge_midpoints {
            assert_eq!(rgba[offset], 255, "edge midpoint should be white");
            assert_eq!(rgba[offset + 1], 255, "edge midpoint should be white");
            assert_eq!(rgba[offset + 2], 255, "edge midpoint should be white");
            assert_eq!(rgba[offset + 3], 255, "edge midpoint should be opaque");
        }
    }

    #[test]
    fn ico_decodes_largest_entry() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icon.ico");
        let bytes = std::fs::read(path).expect("assets/icon.ico 存在");
        let (w, h, rgba) = super::decode_ico(&bytes).expect("ICO 可解码");
        assert_eq!((w, h), (256, 256));
        assert_eq!(rgba.len(), 256 * 256 * 4);
    }
}
