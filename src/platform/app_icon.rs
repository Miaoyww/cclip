//! 来源应用图标提取：窗口图标、可执行文件图标与运行中进程查找。

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HGDIOBJ, RGBQUAD,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GCLP_HICON, GCLP_HICONSM, GetClassLongPtrW, GetIconInfo, HICON, ICON_BIG,
    ICON_SMALL, ICONINFO, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_GETICON,
};
use windows::core::PCWSTR;

use super::{wide, window::process_path};

#[repr(C)]
#[derive(Default)]
struct MonoBitmapInfo {
    header: BITMAPINFOHEADER,
    colors: [RGBQUAD; 2],
}

pub fn from_window(hwnd: HWND) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut hicon = window_icon(hwnd, ICON_BIG);
        if hicon.0.is_null() {
            hicon = window_icon(hwnd, ICON_SMALL);
        }
        if hicon.0.is_null() {
            let ptr = GetClassLongPtrW(hwnd, GCLP_HICON);
            if ptr != 0 {
                hicon = HICON(ptr as *mut core::ffi::c_void);
            }
        }
        if hicon.0.is_null() {
            let ptr = GetClassLongPtrW(hwnd, GCLP_HICONSM);
            if ptr != 0 {
                hicon = HICON(ptr as *mut core::ffi::c_void);
            }
        }
        if hicon.0.is_null() {
            return None;
        }
        hicon_to_rgba(hicon)
    }
}

pub fn from_executable(path: &str) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let wide_path = wide(path);
        let mut large = HICON(std::ptr::null_mut());
        let mut small = HICON(std::ptr::null_mut());
        let count = ExtractIconExW(
            PCWSTR(wide_path.as_ptr()),
            0,
            Some(&mut large),
            Some(&mut small),
            1,
        );
        if count == 0 {
            return None;
        }
        let icon = if !large.0.is_null() { large } else { small };
        let result = if icon.0.is_null() {
            None
        } else {
            hicon_to_rgba(icon)
        };
        if !large.0.is_null() {
            let _ = DestroyIcon(large);
        }
        if !small.0.is_null() {
            let _ = DestroyIcon(small);
        }
        result
    }
}

pub fn from_process_name(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    if name.is_empty() {
        return None;
    }
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut path = None;
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&ch| ch == 0)
                    .unwrap_or(entry.szExeFile.len());
                let executable = OsString::from_wide(&entry.szExeFile[..len])
                    .to_string_lossy()
                    .into_owned();
                let stem = std::path::Path::new(&executable)
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("");
                if stem.eq_ignore_ascii_case(name)
                    && let Some(found) = process_path(entry.th32ProcessID)
                {
                    path = Some(found);
                    break;
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
        from_executable(&path?)
    }
}

unsafe fn window_icon(hwnd: HWND, kind: u32) -> HICON {
    unsafe {
        let mut result = 0usize;
        let ok = SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            WPARAM(kind as usize),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            150,
            Some(&mut result),
        );
        if ok.0 == 0 {
            return HICON(std::ptr::null_mut());
        }
        HICON(result as *mut core::ffi::c_void)
    }
}

unsafe fn hicon_to_rgba(hicon: HICON) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(hicon, &mut info).ok()?;
        let result = icon_info_to_rgba(&info);
        if !info.hbmColor.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
        }
        if !info.hbmMask.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        }
        result
    }
}

unsafe fn icon_info_to_rgba(info: &ICONINFO) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        if info.hbmColor.0.is_null() {
            return None;
        }
        let mut bitmap = BITMAP::default();
        let copied = GetObjectW(
            HGDIOBJ(info.hbmColor.0),
            size_of::<BITMAP>() as i32,
            Some(&mut bitmap as *mut _ as *mut core::ffi::c_void),
        );
        if copied == 0 || bitmap.bmWidth <= 0 || bitmap.bmHeight <= 0 {
            return None;
        }
        let width = bitmap.bmWidth as u32;
        let height = bitmap.bmHeight as u32;
        if width > 512 || height > 512 {
            return None;
        }
        let hdc = CreateCompatibleDC(None);
        if hdc.0.is_null() {
            return None;
        }
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: height as i32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let pixel_count = width as usize * height as usize;
        let mut pixels = vec![0u8; pixel_count * 4];
        let lines = GetDIBits(
            hdc,
            info.hbmColor,
            0,
            height,
            Some(pixels.as_mut_ptr() as *mut core::ffi::c_void),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        if lines == 0 {
            let _ = DeleteDC(hdc);
            return None;
        }

        let any_alpha = pixels.chunks_exact(4).any(|pixel| pixel[3] != 0);
        let mask_stride = (width as usize).div_ceil(32) * 4;
        let mut mask = Vec::new();
        if !any_alpha && !info.hbmMask.0.is_null() {
            mask.resize(mask_stride * height as usize, 0);
            let mut mono = MonoBitmapInfo::default();
            mono.header = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: height as i32,
                biPlanes: 1,
                biBitCount: 1,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let mask_lines = GetDIBits(
                hdc,
                info.hbmMask,
                0,
                height,
                Some(mask.as_mut_ptr() as *mut core::ffi::c_void),
                &mut mono as *mut _ as *mut BITMAPINFO,
                DIB_RGB_COLORS,
            );
            if mask_lines == 0 {
                mask.clear();
            }
        }
        let _ = DeleteDC(hdc);

        let mut rgba = vec![0u8; pixel_count * 4];
        for y in 0..height as usize {
            let source_row = height as usize - 1 - y;
            for x in 0..width as usize {
                let source = (source_row * width as usize + x) * 4;
                let target = (y * width as usize + x) * 4;
                rgba[target] = pixels[source + 2];
                rgba[target + 1] = pixels[source + 1];
                rgba[target + 2] = pixels[source];
                rgba[target + 3] = if any_alpha {
                    pixels[source + 3]
                } else if mask.is_empty() {
                    255
                } else {
                    let bit = (mask[source_row * mask_stride + x / 8] >> (7 - (x % 8))) & 1;
                    if bit == 1 { 0 } else { 255 }
                };
            }
        }
        Some((width, height, rgba))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_icon_from_windows_executable() {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let path = std::path::PathBuf::from(root)
            .join("explorer.exe")
            .to_string_lossy()
            .into_owned();
        let (width, height, rgba) = from_executable(&path).expect("explorer icon");
        assert!(width >= 16 && height >= 16);
        assert_eq!(rgba.len(), width as usize * height as usize * 4);
        assert!(rgba.chunks_exact(4).any(|pixel| pixel[3] > 0));
        assert!(rgba.chunks_exact(4).any(|pixel| pixel[3] == 255));
        assert!(rgba.chunks_exact(4).any(|pixel| pixel[3] == 0));
    }
}
