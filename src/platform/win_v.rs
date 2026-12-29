//! Windows 系统 Win+V 剪贴板接管：通过 HKCU 注册表禁用 Explorer 的 Win+V 与系统剪贴板历史，
//! 无需管理员权限。关闭时恢复默认并清理相关策略键。

use std::os::windows::process::CommandExt;
use std::process::Command;

use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};
use windows::core::PCWSTR;

use super::wide;

const EXPLORER_ADVANCED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced";
const CLIPBOARD_KEY: &str = "Software\\Microsoft\\Clipboard";
const POLICIES_EXPLORER: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Policies\\Explorer";
const POLICIES_SYSTEM: &str = "Software\\Policies\\Microsoft\\Windows\\System";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 判断热键字符串是否为 Win+V（允许 Super/Win 别名，不允许额外修饰键）。
pub fn is_win_v_hotkey(text: &str) -> bool {
    let parts: Vec<String> = text
        .split('+')
        .map(|p| p.trim().to_ascii_uppercase())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return false;
    }
    let mut has_win = false;
    let mut has_v = false;
    for part in parts {
        match part.as_str() {
            "WIN" | "SUPER" | "CMD" | "META" => has_win = true,
            "V" => has_v = true,
            _ => return false,
        }
    }
    has_win && has_v
}

/// 检查当前 HKCU 是否已禁用 Explorer 的 Win+V 并关闭系统剪贴板历史。
pub fn is_win_v_taken_over() -> bool {
    let disabled = read_string(EXPLORER_ADVANCED, "DisabledHotkeys").unwrap_or_default();
    let v_disabled = disabled.to_ascii_uppercase().contains('V');
    let history_enabled = read_dword(CLIPBOARD_KEY, "EnableClipboardHistory").unwrap_or(1) != 0;
    v_disabled && !history_enabled
}

/// 开启或关闭系统 Win+V 接管；返回是否实际改动了注册表。
pub fn set_win_v_takeover(enable: bool) -> Result<bool, String> {
    let mut changed = false;

    // 1. Explorer\Advanced -> DisabledHotkeys
    let current = read_string(EXPLORER_ADVANCED, "DisabledHotkeys").unwrap_or_default();
    let upper = current.to_ascii_uppercase();
    if enable && !upper.contains('V') {
        let next = format!("{current}V");
        write_string(EXPLORER_ADVANCED, "DisabledHotkeys", &next)?;
        changed = true;
    } else if !enable && upper.contains('V') {
        let cleaned: String = current
            .chars()
            .filter(|c| !c.eq_ignore_ascii_case(&'v'))
            .collect();
        if cleaned.is_empty() {
            delete_value(EXPLORER_ADVANCED, "DisabledHotkeys");
        } else {
            write_string(EXPLORER_ADVANCED, "DisabledHotkeys", &cleaned)?;
        }
        changed = true;
    }

    // 2. Software\Microsoft\Clipboard -> EnableClipboardHistory & EnableCloudClipboard
    let val: u32 = if enable { 0 } else { 1 };
    let prev_history = read_dword(CLIPBOARD_KEY, "EnableClipboardHistory");
    let prev_cloud = read_dword(CLIPBOARD_KEY, "EnableCloudClipboard");
    write_dword(CLIPBOARD_KEY, "EnableClipboardHistory", val)?;
    write_dword(CLIPBOARD_KEY, "EnableCloudClipboard", val)?;
    if prev_history != Some(val) || prev_cloud != Some(val) {
        changed = true;
    }

    // 3. 恢复系统默认时清理可能禁用系统剪贴板的策略值
    if !enable {
        if read_dword(POLICIES_EXPLORER, "DisallowClipboardHistory").unwrap_or(0) != 0 {
            delete_value(POLICIES_EXPLORER, "DisallowClipboardHistory");
            changed = true;
        }
        if read_dword(POLICIES_SYSTEM, "AllowClipboardHistory").unwrap_or(1) == 0 {
            delete_value(POLICIES_SYSTEM, "AllowClipboardHistory");
            changed = true;
        }
        if read_dword(POLICIES_SYSTEM, "AllowCrossDeviceClipboard").unwrap_or(1) == 0 {
            delete_value(POLICIES_SYSTEM, "AllowCrossDeviceClipboard");
            changed = true;
        }
    }

    Ok(changed)
}

/// 重启 explorer.exe 以让 DisabledHotkeys 立即生效。
pub fn restart_explorer() -> Result<(), String> {
    let kill = Command::new("taskkill")
        .args(["/F", "/IM", "explorer.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("结束 Explorer 失败：{e}"))?;
    if !kill.success() {
        return Err("未能结束 Explorer 进程".into());
    }
    std::thread::sleep(std::time::Duration::from_millis(260));
    Command::new("explorer.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("重新启动 Explorer 失败：{e}"))?;
    Ok(())
}

fn read_string(subkey: &str, name: &str) -> Option<String> {
    unsafe {
        let mut key = HKEY::default();
        let subkey_w = wide(subkey);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey_w.as_ptr()), None, KEY_READ, &mut key).0
            != 0
        {
            return None;
        }
        let name_w = wide(name);
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let query = RegQueryValueExW(
            key,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut kind),
            None,
            Some(&mut size),
        );
        if query.0 != 0 || kind != REG_SZ || size == 0 {
            let _ = RegCloseKey(key);
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        let query = RegQueryValueExW(
            key,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut kind),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut size),
        );
        let _ = RegCloseKey(key);
        if query.0 != 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }
}

fn read_dword(subkey: &str, name: &str) -> Option<u32> {
    unsafe {
        let mut key = HKEY::default();
        let subkey_w = wide(subkey);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey_w.as_ptr()), None, KEY_READ, &mut key).0
            != 0
        {
            return None;
        }
        let name_w = wide(name);
        let mut kind = REG_VALUE_TYPE::default();
        let mut value = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let query = RegQueryValueExW(
            key,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut value as *mut u32 as *mut u8),
            Some(&mut size),
        );
        let _ = RegCloseKey(key);
        (query.0 == 0 && kind == REG_DWORD).then_some(value)
    }
}

fn write_string(subkey: &str, name: &str, value: &str) -> Result<(), String> {
    unsafe {
        let mut key = HKEY::default();
        let subkey_w = wide(subkey);
        let res = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        );
        if res.0 != 0 {
            return Err(format!("打开注册表失败：{subkey} ({})", res.0));
        }
        let name_w = wide(name);
        let value_w = wide(value);
        let bytes = std::slice::from_raw_parts(value_w.as_ptr() as *const u8, value_w.len() * 2);
        let set = RegSetValueExW(key, PCWSTR(name_w.as_ptr()), None, REG_SZ, Some(bytes));
        let _ = RegCloseKey(key);
        if set.0 != 0 {
            return Err(format!("写入注册表值失败：{name} ({})", set.0));
        }
        Ok(())
    }
}

fn write_dword(subkey: &str, name: &str, value: u32) -> Result<(), String> {
    unsafe {
        let mut key = HKEY::default();
        let subkey_w = wide(subkey);
        let res = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        );
        if res.0 != 0 {
            return Err(format!("打开注册表失败：{subkey} ({})", res.0));
        }
        let name_w = wide(name);
        let bytes = value.to_le_bytes();
        let set = RegSetValueExW(key, PCWSTR(name_w.as_ptr()), None, REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(key);
        if set.0 != 0 {
            return Err(format!("写入注册表值失败：{name} ({})", set.0));
        }
        Ok(())
    }
}

fn delete_value(subkey: &str, name: &str) {
    unsafe {
        let mut key = HKEY::default();
        let subkey_w = wide(subkey);
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
        .0 != 0
        {
            return;
        }
        let name_w = wide(name);
        let _ = RegDeleteValueW(key, PCWSTR(name_w.as_ptr()));
        let _ = RegCloseKey(key);
    }
}

#[cfg(test)]
mod tests {
    use super::is_win_v_hotkey;

    #[test]
    fn recognizes_win_v_without_extra_modifiers() {
        assert!(is_win_v_hotkey("Win+V"));
        assert!(is_win_v_hotkey("super + v"));
        assert!(!is_win_v_hotkey("Ctrl+Win+V"));
        assert!(!is_win_v_hotkey("Alt+C"));
    }
}
