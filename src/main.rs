#![windows_subsystem = "windows"]

mod app;
mod clipboard;
mod icon;
mod image;
mod log;
mod model;
mod platform;
mod shell;
mod store;
mod ui;
mod update;
mod video;

use cpui::Options;

fn main() -> Result<(), cpui::Error> {
    if !platform::acquire_single_instance("Local\\NonsClip-SingleInstance") {
        platform::notify_running_instance("Local\\NonsClip-Show");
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
