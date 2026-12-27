//! 光标位置、显示器工作区与系统缩放。

use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

// ---------------------------------------------------------------------------
// 光标与显示器
// ---------------------------------------------------------------------------

/// 全局光标位置（物理像素）。
pub fn cursor_pos() -> (f32, f32) {
    unsafe {
        let mut point = Default::default();
        if GetCursorPos(&mut point).is_ok() {
            (point.x as f32, point.y as f32)
        } else {
            (0.0, 0.0)
        }
    }
}

/// 包含该点的显示器工作区（物理像素）：x, y, width, height。
pub fn work_area(x: f32, y: f32) -> (f32, f32, f32, f32) {
    unsafe {
        let monitor = MonitorFromPoint(
            windows::Win32::Foundation::POINT {
                x: x as i32,
                y: y as i32,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let rect = info.rcWork;
            (
                rect.left as f32,
                rect.top as f32,
                (rect.right - rect.left) as f32,
                (rect.bottom - rect.top) as f32,
            )
        } else {
            (0.0, 0.0, 1920.0, 1080.0)
        }
    }
}

/// 系统 DPI 缩放（物理像素 / 逻辑像素）。
pub fn system_scale() -> f32 {
    unsafe {
        let dpi = windows::Win32::UI::HiDpi::GetDpiForSystem();
        if dpi == 0 {
            1.0
        } else {
            dpi as f32 / 96.0
        }
    }
}
