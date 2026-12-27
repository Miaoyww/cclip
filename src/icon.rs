//! 程序化生成应用图标（64×64，NonsClip C1 条形剪贴板 · 纯白高级版），同时用于窗口图标与托盘图标。

const SIZE: u32 = 64;
const SS: u32 = 4; // 4×4 超采样抗锯齿
const DESIGN_SIZE: f32 = 512.0;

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

/// 返回 (宽, 高, RGBA 非预乘)。
pub fn app_icon_rgba() -> (u32, u32, Vec<u8>) {
    let bg = [0xff, 0xff, 0xff]; // 纯白底 #FFFFFF
    let border = [0xdc, 0xde, 0xe8]; // 极细描边 #DCDFE8
    let ink = [0x17, 0x17, 0x17]; // 墨黑 #171717
    let accent = [0x24, 0x5d, 0xf1]; // Nons 项目主 Accent 蓝 #245DF1

    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut acc = [0u32; 4];
            for sy in 0..SS {
                for sx in 0..SS {
                    let px =
                        (x as f32 + (sx as f32 + 0.5) / SS as f32) * (DESIGN_SIZE / SIZE as f32);
                    let py =
                        (y as f32 + (sy as f32 + 0.5) / SS as f32) * (DESIGN_SIZE / SIZE as f32);
                    let mut color = [0u8; 4];

                    if inside_squircle(px, py, 228.0) {
                        // 外圈细描边，内部填充纯白
                        color = if inside_squircle(px, py, 214.0) {
                            [bg[0], bg[1], bg[2], 255]
                        } else {
                            [border[0], border[1], border[2], 255]
                        };

                        // 剪贴板圆角粗框：rect(148, 152, 216, 234, rx=34), stroke-width=32
                        let on_board_outer = inside_round_rect(px, py, 132.0, 136.0, 380.0, 402.0, 50.0);
                        let in_board_inner = inside_round_rect(px, py, 164.0, 168.0, 348.0, 370.0, 18.0);
                        if on_board_outer && !in_board_inner {
                            color = [ink[0], ink[1], ink[2], 255];
                        }

                        // 顶部夹头留白缺口
                        if inside_round_rect(px, py, 190.0, 114.0, 322.0, 176.0, 31.0) {
                            color = [bg[0], bg[1], bg[2], 255];
                        }

                        // 顶部 #245DF1 Accent 蓝夹扣胶囊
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

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "调试用：导出图标到临时目录"]
    fn dump_icon() {
        let (w, h, rgba) = super::app_icon_rgba();
        let png = crate::png::encode_rgba(w, h, &rgba);
        let path = std::env::temp_dir().join("cclip-icon.png");
        std::fs::write(&path, png).unwrap();
        println!("wrote {}", path.display());
    }
}
