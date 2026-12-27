//! 界面：主窗口、设置窗口与共享的主题应用。

pub mod main;
pub mod settings;

use cpui::{BaseColor, Color, Ui};

use crate::model::Settings;

pub fn apply_theme(settings: &Settings, ui: &mut Ui<'_>) {
    let light = cpui::Theme::light()
        .with_base_color(BaseColor::Neutral)
        .with_accent(Color::hex(0x2f63f3))
        .with_radius(9.0);
    let dark = cpui::Theme::dark()
        .with_base_color(BaseColor::Neutral)
        .with_accent(Color::hex(0x8cb0ff))
        .with_radius(9.0);
    ui.set_themes(light, dark);
    let appearance = match settings.theme.as_str() {
        "light" => cpui::Appearance::Light,
        "dark" => cpui::Appearance::Dark,
        _ => cpui::Appearance::System,
    };
    ui.set_appearance(appearance);
}
