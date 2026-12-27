//! 开机自启：写入 / 删除 HKCU Run 启动项。

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegSetValueExW,
};
use windows::core::PCWSTR;

use super::wide;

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

#[cfg(test)]
mod tests {
    use super::*;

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
