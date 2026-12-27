//! Windows 平台支持：单实例、窗口、屏幕、开机自启、WinHTTP、ShellExecute。
#![allow(non_snake_case)]

pub mod autostart;
pub mod http;
pub mod instance;
pub mod screen;
pub mod shell;
pub mod window;

pub use autostart::set_autostart;
pub use http::{http_get, http_get_with};
pub use instance::{acquire_single_instance, notify_running_instance, spawn_show_listener};
pub use screen::{cursor_pos, system_scale, work_area};
pub use shell::{run_installer, shell_open};
pub use window::{active_app, bring_to_front_by_title, foreground_window, spawn_paste};

pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
