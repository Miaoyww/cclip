//! 窗口：前台窗口、激活置顶、活动应用与粘贴模拟。

use std::path::Path;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, SendInput, SetFocus, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, FindWindowW, GetForegroundWindow, GetWindowThreadProcessId, SW_SHOW,
    SetForegroundWindow, ShowWindow,
};
use windows::core::{PCWSTR, PWSTR};

use super::wide;

// ---------------------------------------------------------------------------
// 前台窗口与粘贴模拟
// ---------------------------------------------------------------------------

pub fn foreground_window() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

pub fn focus_window(hwnd: isize) {
    if hwnd != 0 {
        unsafe {
            let _ = SetForegroundWindow(HWND(hwnd as *mut core::ffi::c_void));
        }
    }
}

/// 把标题为 `title` 的窗口强制带到前台。后台进程直接 `SetForegroundWindow`
/// 会被系统拒绝，这里通过附加输入线程绕开限制。
pub fn bring_to_front_by_title(title: &str) -> bool {
    unsafe {
        let title = wide(title);
        let Ok(hwnd) = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) else {
            return false;
        };
        if hwnd.0.is_null() {
            return false;
        }
        let foreground = GetForegroundWindow();
        let foreground_thread = if foreground.0.is_null() {
            0
        } else {
            GetWindowThreadProcessId(foreground, None)
        };
        let this_thread = GetCurrentThreadId();
        let attached = foreground_thread != 0
            && foreground_thread != this_thread
            && AttachThreadInput(this_thread, foreground_thread, true).as_bool();
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = BringWindowToTop(hwnd);
        let _ = SetFocus(Some(hwnd));
        if attached {
            let _ = AttachThreadInput(this_thread, foreground_thread, false);
        }
        true
    }
}

/// 当前前台窗口的应用信息：进程名（不含 .exe）、完整路径与可选图标。
pub struct ActiveApp {
    pub name: String,
    pub path: Option<String>,
    pub icon: Option<(u32, u32, Vec<u8>)>,
}

/// 根据窗口句柄获取对应进程信息（不依赖前台焦点）。
pub fn app_for_window(hwnd_raw: isize) -> ActiveApp {
    if hwnd_raw == 0 {
        return ActiveApp {
            name: String::new(),
            path: None,
            icon: None,
        };
    }
    let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Some(path) = process_path(pid) else {
            return ActiveApp {
                name: String::new(),
                path: None,
                icon: super::app_icon::from_window(hwnd),
            };
        };
        let name = Path::new(&path)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let icon = super::app_icon::from_window(hwnd)
            .or_else(|| super::app_icon::from_executable(&path));
        ActiveApp {
            name,
            path: Some(path),
            icon,
        }
    }
}

pub(crate) fn process_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(process);
        if !ok || len == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// 模拟 Ctrl+V：先等待窗口隐藏，再恢复目标窗口焦点并发送按键。
pub fn spawn_paste(hwnd: isize, delay_ms: u64) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(delay_ms));
        if hwnd != 0 {
            focus_window(hwnd);
            std::thread::sleep(Duration::from_millis(40));
        }
        send_ctrl_v();
    });
}

pub fn send_ctrl_v() {
    const VK_CONTROL: u16 = 0x11;
    const VK_V: u16 = 0x56;
    fn key(vk: u16, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: if up {
                        KEYBD_EVENT_FLAGS(0x0002)
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }
    let inputs = [
        key(VK_CONTROL, false),
        key(VK_V, false),
        key(VK_V, true),
        key(VK_CONTROL, true),
    ];
    unsafe {
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}
