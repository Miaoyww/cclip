//! 界面：主窗口、设置窗口与共享的主题应用。

pub mod main;
pub mod settings;

use cpui::Ui;

use crate::model::Settings;

pub fn apply_theme(settings: &Settings, ui: &mut Ui<'_>) {
    ui.set_themes(cpui::Theme::light(), cpui::Theme::dark());
    let appearance = match settings.theme.as_str() {
        "light" => cpui::Appearance::Light,
        "dark" => cpui::Appearance::Dark,
        _ => cpui::Appearance::System,
    };
    ui.set_appearance(appearance);
}