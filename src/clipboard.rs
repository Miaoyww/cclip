//! 剪贴板监听与读写（Win32）：监听内容变化、读取快照、写入文本 / 文件 / 图片。

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DROPFILES, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_MESSAGE,
    MSG, RegisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLIPBOARDUPDATE, WNDCLASSW,
};
use windows::core::w;

use crate::image::{dib_to_rgba, encode_rgba, rgba_to_dib};
use crate::platform::wide;

// ---------------------------------------------------------------------------
// 剪贴板监听
// ---------------------------------------------------------------------------

pub fn spawn_listener(wake: impl Fn() + Send + Sync + 'static) -> Arc<AtomicBool> {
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
pub struct Snapshot {
    pub files: Vec<String>,
    pub text: Option<String>,
    pub png: Option<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    /// 解码后 RGBA 的哈希，用于去重与回环抑制（PNG 字节可能因重新编码而不同）。
    pub rgba_hash: Option<i64>,
}

pub fn snapshot() -> Snapshot {
    let mut snapshot = Snapshot::default();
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
                    let png = encode_rgba(w, h, &rgba);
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

pub fn set_text(text: &str) {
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

pub fn set_files(paths: &[String]) {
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
pub fn set_png(png: &[u8]) -> bool {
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

