//! 单实例：互斥体判重、唤起事件监听与通知。

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject};
use windows::core::PCWSTR;

use super::wide;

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
