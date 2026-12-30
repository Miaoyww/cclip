//! Windows 平台支持：单实例、窗口、屏幕、开机自启、WinHTTP、ShellExecute。
#![allow(non_snake_case)]

pub mod app_icon;
pub mod autostart;
pub mod http;
pub mod instance;
pub mod screen;
pub mod shell;
pub mod win_v;
pub mod window;

pub use autostart::set_autostart;
pub use http::{http_get, http_get_with};
pub use instance::{acquire_single_instance, notify_running_instance, spawn_show_listener};
pub use screen::{cursor_pos, system_scale, work_area};
pub use shell::{run_installer, shell_open};
pub use win_v::{is_win_v_hotkey, is_win_v_taken_over, restart_explorer, set_win_v_takeover};
pub use window::{
    ActiveApp, app_for_window, bring_to_front_by_title, foreground_window, spawn_paste,
};

pub fn source_app_icon(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    app_icon::from_process_name(name)
}

pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
