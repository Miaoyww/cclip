//! Windows 平台相关：单实例、剪贴板监听与读写、前台窗口、粘贴模拟、
//! 开机自启、显示器工作区、WinHTTP 下载。
#![allow(non_snake_case)]

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT,
    WPARAM, WIN32_ERROR,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegSetValueExW,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, CREATE_NO_WINDOW, CreateEventW, CreateMutexW, GetCurrentThreadId,
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW, SetEvent, WaitForSingleObject,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, SendInput, SetFocus, VIRTUAL_KEY,
};
use windows::Win32::UI::Shell::{DROPFILES, DragQueryFileW, HDROP, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    FindWindowW, GetCursorPos, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId,
    HWND_MESSAGE, MSG, RegisterClassW, SW_SHOW, SW_SHOWNORMAL, SetForegroundWindow, ShowWindow,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLIPBOARDUPDATE, WNDCLASSW,
};
use windows::core::{PCWSTR, PWSTR, w};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------
// 单实例
// ---------------------------------------------------------------------------

/// 创建单实例互斥体；返回 `true` 表示当前进程是第一个实例。
pub fn acquire_single_instance(name: &str) -> bool {
    unsafe {
        let name = wide(name);
        match CreateMutexW(None, false, PCWSTR(name.as_ptr())) {
            Ok(_handle) => {
                // 句柄故意不关闭：进程存活期间互斥体一直存在。
                GetLastError() != ERROR_ALREADY_EXISTS
            }
            Err(_) => true,
        }
    }
}

/// 已运行的实例等待"唤起"事件。
pub fn spawn_show_listener(name: &str, wake: impl Fn() + Send + Sync + 'static) {
    let name = wide(name);
    std::thread::spawn(move || unsafe {
        let Ok(event) = CreateEventW(None, false, false, PCWSTR(name.as_ptr())) else {
            return;
        };
        loop {
            WaitForSingleObject(event, u32::MAX);
            wake();
        }
    });
}

/// 通知已运行的实例显示窗口（第二个实例启动时调用）。
pub fn notify_running_instance(name: &str) {
    unsafe {
        let name = wide(name);
        if let Ok(event) = windows::Win32::System::Threading::OpenEventW(
            windows::Win32::System::Threading::EVENT_MODIFY_STATE,
            false,
            PCWSTR(name.as_ptr()),
        ) {
            let _ = SetEvent(event);
            let _ = CloseHandle(event);
        }
    }
}

// ---------------------------------------------------------------------------
// 剪贴板监听
// ---------------------------------------------------------------------------

pub fn spawn_clipboard_listener(wake: impl Fn() + Send + Sync + 'static) -> Arc<AtomicBool> {
    let dirty = Arc::new(AtomicBool::new(false));
    let flag = dirty.clone();
    std::thread::spawn(move || unsafe {
        let class_name = w!("NonsClipClipboardListener");
        let hinstance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None);
        let Ok(hinstance) = hinstance else { return };
        let instance: windows::Win32::Foundation::HINSTANCE = hinstance.into();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(clipboard_wndproc),
            hInstance: instance,
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance),
            None,
        ) else {
            return;
        };
        if AddClipboardFormatListener(hwnd).is_err() {
            return;
        }
        let mut msg = MSG::default();
        loop {
            let ret = GetMessageW(&mut msg, None, 0, 0);
            if ret.0 <= 0 {
                break;
            }
            if msg.message == WM_CLIPBOARDUPDATE {
                flag.store(true, Ordering::SeqCst);
                wake();
            }
            DispatchMessageW(&msg);
        }
        let _ = DestroyWindow(hwnd);
    });
    dirty
}

unsafe extern "system" fn clipboard_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

// ---------------------------------------------------------------------------
// 剪贴板读写
// ---------------------------------------------------------------------------

unsafe fn read_files_open() -> Vec<String> {
    unsafe {
        let mut out = Vec::new();
        if let Ok(handle) = GetClipboardData(u32::from(CF_HDROP.0)) {
            let hdrop = HDROP(handle.0);
            let count = DragQueryFileW(hdrop, u32::MAX, None);
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None) as usize;
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; len + 1];
                let got = DragQueryFileW(hdrop, i, Some(&mut buf));
                if got > 0 {
                    let text = OsString::from_wide(&buf[..got as usize])
                        .to_string_lossy()
                        .into_owned();
                    out.push(text);
                }
            }
        }
        out
    }
}

unsafe fn read_global_bytes(handle: windows::Win32::Foundation::HANDLE) -> Vec<u8> {
    unsafe {
        let hglobal = HGLOBAL(handle.0);
        let size = GlobalSize(hglobal);
        if size == 0 {
            return Vec::new();
        }
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            return Vec::new();
        }
        let bytes = std::slice::from_raw_parts(ptr as *const u8, size).to_vec();
        let _ = GlobalUnlock(hglobal);
        bytes
    }
}

/// 一次打开剪贴板读取所有关心的格式。
#[derive(Debug, Default, Clone)]
pub struct ClipboardSnapshot {
    pub files: Vec<String>,
    pub text: Option<String>,
    pub png: Option<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    /// 解码后 RGBA 的哈希，用于去重与回环抑制（PNG 字节可能因重新编码而不同）。
    pub rgba_hash: Option<i64>,
}

pub fn clipboard_snapshot() -> ClipboardSnapshot {
    let mut snapshot = ClipboardSnapshot::default();
    unsafe {
        if OpenClipboard(None).is_err() {
            return snapshot;
        }
        snapshot.files = read_files_open();

        if let Ok(handle) = GetClipboardData(u32::from(CF_UNICODETEXT.0)) {
            let bytes = read_global_bytes(handle);
            let wide: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&c| c != 0)
                .collect();
            if !wide.is_empty() {
                snapshot.text = Some(String::from_utf16_lossy(&wide));
            }
        }

        // 浏览器等会直接提供 "PNG" 格式，优先使用。
        let png_format = RegisterClipboardFormatW(w!("PNG"));
        let mut got_png = false;
        if png_format != 0
            && let Ok(handle) = GetClipboardData(png_format)
        {
            let bytes = read_global_bytes(handle);
            if bytes.starts_with(b"\x89PNG") {
                if let Ok(size) = cpui::Bitmap::from_png(&bytes) {
                    let (w, h) = size.size();
                    snapshot.width = w;
                    snapshot.height = h;
                    snapshot.rgba_hash = Some(crate::model::hash_bytes(size.rgba()));
                }
                snapshot.png = Some(bytes);
                got_png = true;
            }
        }
        if !got_png {
            let handle = GetClipboardData(u32::from(CF_DIBV5.0))
                .or_else(|_| GetClipboardData(u32::from(CF_DIB.0)));
            if let Ok(handle) = handle {
                let dib = read_global_bytes(handle);
                if let Some((w, h, rgba)) = dib_to_rgba(&dib) {
                    let png = crate::png::encode_rgba(w, h, &rgba);
                    if !png.is_empty() {
                        snapshot.width = w;
                        snapshot.height = h;
                        snapshot.rgba_hash = Some(crate::model::hash_bytes(&rgba));
                        snapshot.png = Some(png);
                    }
                }
            }
        }
        let _ = CloseClipboard();
    }
    snapshot
}

pub(crate) fn dib_to_rgba(dib: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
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

fn alloc_global(bytes: &[u8]) -> Option<HGLOBAL> {
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
        let ptr = GlobalLock(hmem);
        if ptr.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
        let _ = GlobalUnlock(hmem);
        Some(hmem)
    }
}

pub fn clipboard_set_text(text: &str) {
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        let mut wide = wide(text);
        // 去掉末尾 NUL 再补上，保持原样（wide 已含一个 NUL）。
        let bytes = std::slice::from_raw_parts(
            wide.as_mut_ptr() as *const u8,
            wide.len() * std::mem::size_of::<u16>(),
        );
        if let Some(hmem) = alloc_global(bytes) {
            let _ = SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(hmem.0)));
        }
        let _ = CloseClipboard();
    }
}

pub fn clipboard_set_files(paths: &[String]) {
    if paths.is_empty() {
        return;
    }
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        let header = size_of::<DROPFILES>();
        let mut wides: Vec<Vec<u16>> = paths
            .iter()
            .map(|p| p.encode_utf16().chain(std::iter::once(0)).collect())
            .collect();
        let mut bytes = vec![0u8; header];
        let drop = DROPFILES {
            pFiles: header as u32,
            pt: Default::default(),
            fNC: false.into(),
            fWide: true.into(),
        };
        std::ptr::copy_nonoverlapping(
            &drop as *const DROPFILES as *const u8,
            bytes.as_mut_ptr(),
            header,
        );
        for wide in &mut wides {
            let part = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            bytes.extend_from_slice(part);
        }
        bytes.extend_from_slice(&[0u8, 0u8]);
        if let Some(hmem) = alloc_global(&bytes) {
            let _ = SetClipboardData(u32::from(CF_HDROP.0), Some(HANDLE(hmem.0)));
        }
        let _ = CloseClipboard();
    }
}

/// 把 PNG 图片放到剪贴板（转换为 CF_DIB）。
pub fn clipboard_set_png(png: &[u8]) -> bool {
    let Ok(bitmap) = cpui::Bitmap::from_png(png) else {
        return false;
    };
    let (width, height) = bitmap.size();
    if width == 0 || height == 0 {
        return false;
    }
    let dib = rgba_to_dib(bitmap.rgba(), width, height);
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        if let Some(hmem) = alloc_global(&dib) {
            let _ = SetClipboardData(u32::from(CF_DIB.0), Some(HANDLE(hmem.0)));
        }
        let _ = CloseClipboard();
    }
    true
}

/// 把非预乘 RGBA 行（顶部在前）编码成 BITMAPINFOHEADER + 32 位像素行（底部在前）。
fn rgba_to_dib(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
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

/// 当前前台窗口对应的进程名（不含 .exe）。
pub fn active_app() -> String {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return String::new();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return String::new();
        }
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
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
            return String::new();
        }
        let path = OsString::from_wide(&buf[..len as usize])
            .to_string_lossy()
            .into_owned();
        path.rsplit('\\')
            .next()
            .unwrap_or_default()
            .trim_end_matches(".exe")
            .to_string()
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

// ---------------------------------------------------------------------------
// 开机自启
// ---------------------------------------------------------------------------

fn current_exe() -> String {
    unsafe {
        let mut buf = [0u16; 1024];
        let len = GetModuleFileNameW(None, &mut buf) as usize;
        OsString::from_wide(&buf[..len]).to_string_lossy().into_owned()
    }
}

pub fn set_autostart(enabled: bool) {
    unsafe {
        let mut key = HKEY::default();
        let subkey = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let result = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        );
        if result.0 != 0 {
            return;
        }
        let value_name = wide("NonsClip");
        if enabled {
            let command = wide(&format!("\"{}\" --hidden", current_exe()));
            let bytes = std::slice::from_raw_parts(command.as_ptr() as *const u8, command.len() * 2);
            let _ = RegSetValueExW(
                key,
                PCWSTR(value_name.as_ptr()),
                None,
                REG_SZ,
                Some(bytes),
            );
        } else {
            let _ = RegDeleteValueW(key, PCWSTR(value_name.as_ptr()));
        }
        let _ = RegCloseKey(key);
    }
}

// ---------------------------------------------------------------------------
// WinHTTP 下载
// ---------------------------------------------------------------------------

struct Url {
    host: String,
    path: String,
    https: bool,
    port: u16,
}

fn parse_url(url: &str) -> Option<Url> {
    let (scheme, rest) = url.split_once("://")?;
    let https = scheme.eq_ignore_ascii_case("https");
    let (host_port, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((host, port)) => (host.to_string(), port.parse().ok()?),
        None => (host_port.to_string(), if https { 443 } else { 80 }),
    };
    Some(Url {
        host,
        path: path.to_string(),
        https,
        port,
    })
}

/// GET 一个 URL，返回完整响应体。`on_progress(已下载, 总大小)` 可为 None。
pub fn http_get(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    http_get_with(url, max_bytes, &mut |_, _| {})
}

pub fn http_get_with(
    url: &str,
    max_bytes: usize,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<Vec<u8>, String> {
    let parsed = parse_url(url).ok_or_else(|| "无效的更新地址".to_string())?;
    unsafe {
        let agent = wide("nonsclip");
        let session = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err("无法初始化网络".into());
        }
        let result = (|| -> Result<Vec<u8>, String> {
            let host = wide(&parsed.host);
            let connect = WinHttpConnect(
                session,
                PCWSTR(host.as_ptr()),
                parsed.port,
                0,
            );
            if connect.is_null() {
                return Err("无法连接服务器".into());
            }
            let verb = wide("GET");
            let path = wide(&parsed.path);
            let flags = if parsed.https {
                WINHTTP_FLAG_SECURE
            } else {
                windows::Win32::Networking::WinHttp::WINHTTP_OPEN_REQUEST_FLAGS(0)
            };
            let request = WinHttpOpenRequest(
                connect,
                PCWSTR(verb.as_ptr()),
                PCWSTR(path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            );
            if request.is_null() {
                let _ = WinHttpCloseHandle(connect);
                return Err("无法创建请求".into());
            }
            let headers = wide("User-Agent: nonsclip\r\nAccept: */*\r\n\r\n");
            let sent = WinHttpSendRequest(
                request,
                Some(&headers[..headers.len() - 1]),
                None,
                0,
                0,
                0,
            );
            let mut body = Vec::new();
            if sent.is_ok() && WinHttpReceiveResponse(request, std::ptr::null_mut()).is_ok() {
                let mut status: u32 = 0;
                let mut status_len = size_of::<u32>() as u32;
                WinHttpQueryHeaders(
                    request,
                    WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                    PCWSTR::null(),
                    Some(&mut status as *mut u32 as *mut core::ffi::c_void),
                    &mut status_len,
                    std::ptr::null_mut(),
                )
                .ok();
                if !(200..300).contains(&status) {
                    let _ = WinHttpCloseHandle(request);
                    let _ = WinHttpCloseHandle(connect);
                    return Err(format!("服务器返回 HTTP {status}"));
                }
                let mut total: u32 = 0;
                let mut total_len = size_of::<u32>() as u32;
                WinHttpQueryHeaders(
                    request,
                    WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
                    PCWSTR::null(),
                    Some(&mut total as *mut u32 as *mut core::ffi::c_void),
                    &mut total_len,
                    std::ptr::null_mut(),
                )
                .ok();
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    let mut available: u32 = 0;
                    if WinHttpQueryDataAvailable(request, &mut available).is_err() {
                        break;
                    }
                    if available == 0 {
                        break;
                    }
                    let want = (available as usize).min(buf.len());
                    let mut read: u32 = 0;
                    if WinHttpReadData(
                        request,
                        buf.as_mut_ptr() as *mut core::ffi::c_void,
                        want as u32,
                        &mut read,
                    )
                    .is_err()
                    {
                        break;
                    }
                    if read == 0 {
                        break;
                    }
                    body.extend_from_slice(&buf[..read as usize]);
                    on_progress(body.len() as u64, total as u64);
                    if body.len() > max_bytes {
                        let _ = WinHttpCloseHandle(request);
                        let _ = WinHttpCloseHandle(connect);
                        return Err("响应过大".into());
                    }
                }
            } else {
                let _ = WinHttpCloseHandle(request);
                let _ = WinHttpCloseHandle(connect);
                return Err("请求失败".into());
            }
            let _ = WinHttpCloseHandle(request);
            let _ = WinHttpCloseHandle(connect);
            Ok(body)
        })();
        let _ = WinHttpCloseHandle(session);
        result
    }
}

/// 用系统默认方式打开文件/目录/网址。
pub fn shell_open(target: &str) {
    unsafe {
        let verb = wide("open");
        let file = wide(target);
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// 运行安装包（异步，不等待）。
pub fn run_installer(path: &Path) -> Result<(), String> {
    let path = path.to_string_lossy();
    let exe = wide(&path);
    let verb = wide("open");
    let ret = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(exe.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if ret.0 as usize > 32 {
        Ok(())
    } else {
        Err("无法启动安装器".into())
    }
}

#[allow(dead_code)]
pub fn is_error(code: WIN32_ERROR) -> bool {
    code.0 != 0
}

#[allow(dead_code)]
pub fn _unused() {
    let _ = CREATE_NO_WINDOW;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "需要网络"]
    fn http_get_example() {
        let body = http_get("https://www.example.com/", 1 << 20).expect("GET 失败");
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("Example"), "响应内容不符：{text:.80}");
    }

    #[test]
    #[ignore = "会修改当前用户的启动项"]
    fn autostart_roundtrip() {
        set_autostart(true);
        let output = std::process::Command::new("reg")
            .args([
                "query",
                "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                "/v",
                "NonsClip",
            ])
            .output()
            .expect("reg query");
        assert!(output.status.success(), "启动项未写入");
        set_autostart(false);
        let output = std::process::Command::new("reg")
            .args([
                "query",
                "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                "/v",
                "NonsClip",
            ])
            .output()
            .expect("reg query");
        assert!(!output.status.success(), "启动项未删除");
    }
}
