//! ShellExecute：用系统默认方式打开目标、运行安装包。

use std::path::Path;

use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::PCWSTR;

use super::wide;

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
