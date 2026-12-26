//! 程序化生成应用图标（32×32），同时用于窗口图标与托盘图标。

const SIZE: u32 = 32;
const SS: u32 = 3; // 超采样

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

/// 返回 (宽, 高, RGBA 非预乘)。
pub fn app_icon_rgba() -> (u32, u32, Vec<u8>) {
    let accent = [0x2f, 0x7c, 0xf6];
    let white = [0xff, 0xff, 0xff];
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut acc = [0u32; 4];
            for sy in 0..SS {
                for sx in 0..SS {
                    let px = (x as f32 + (sx as f32 + 0.5) / SS as f32) * (32.0 / SIZE as f32);
                    let py = (y as f32 + (sy as f32 + 0.5) / SS as f32) * (32.0 / SIZE as f32);
                    let mut color = [0u8; 4];
                    if inside_round_rect(px, py, 1.0, 1.0, 31.0, 31.0, 7.0) {
                        color = [accent[0], accent[1], accent[2], 255];
                        // 剪贴板主体
                        if inside_round_rect(px, py, 8.0, 9.0, 24.0, 27.0, 3.0) {
                            color = [white[0], white[1], white[2], 255];
                        }
                        // 顶部夹子
                        if inside_round_rect(px, py, 12.0, 5.0, 20.0, 12.0, 2.5) {
                            color = [accent[0], accent[1], accent[2], 255];
                        }
                        // 三条横线
                        for row in 0..3 {
                            let ly = 13.5 + row as f32 * 4.0;
                            if inside_round_rect(px, py, 11.0, ly, 21.0 - row as f32 * 2.5, ly + 2.0, 1.0) {
                                color = [accent[0], accent[1], accent[2], 255];
                            }
                        }
                    }
                    acc[0] += u32::from(color[0]) * u32::from(color[3]);
                    acc[1] += u32::from(color[1]) * u32::from(color[3]);
                    acc[2] += u32::from(color[2]) * u32::from(color[3]);
                    acc[3] += u32::from(color[3]);
                }
            }
            let n = SS * SS;
            let a = acc[3] / n;
            let idx = ((y * SIZE + x) * 4) as usize;
            if a > 0 {
                rgba[idx] = (acc[0] / acc[3]) as u8;
                rgba[idx + 1] = (acc[1] / acc[3]) as u8;
                rgba[idx + 2] = (acc[2] / acc[3]) as u8;
                rgba[idx + 3] = a as u8;
            }
        }
    }
    (SIZE, SIZE, rgba)
}

pub fn app_icon_bitmap() -> Option<cpui::Bitmap> {
    let (w, h, rgba) = app_icon_rgba();
    cpui::Bitmap::from_rgba(w, h, rgba)
}
