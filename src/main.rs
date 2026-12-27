#![windows_subsystem = "windows"]

mod app;
mod event;
mod hotkey;
mod icon;
mod log;
mod model;
mod png;
mod shell;
mod store;
mod ui_main;
mod ui_settings;
mod update;
mod win;

use cpui::Options;

fn main() -> Result<(), cpui::Error> {
    if !win::acquire_single_instance("Local\\NonsClip-SingleInstance") {
        win::notify_running_instance("Local\\NonsClip-Show");
        return Ok(());
    }
    let app = match app::NonsClip::new() {
        Ok(app) => app,
        Err(error) => {
            crate::log::write(format_args!("nonsclip: 无法打开数据文件：{error}"));
            return Ok(());
        }
    };
    crate::log::write(format_args!("nonsclip: 启动 {}", update::VERSION));
    cpui::run_in_background(Options::new("NonsClip"), app)
}
