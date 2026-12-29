//! 界面：主窗口、内嵌设置面板与共享主题令牌（对齐 Nons 播放器蓝灰体系）。

pub mod main;
pub mod settings;

use cpui::{BaseColor, Color, Ui};

use crate::model::Settings;

pub struct Palette {
    pub bg: Color,
    pub rail: Color,
    pub surface: Color,
    pub card: Color,
    pub hover: Color,
    pub border: Color,
    pub border_subtle: Color,
    pub text: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub accent_fg: Color,
    pub accent_tint: Color,
    pub accent_tint_strong: Color,
    pub accent_border: Color,
    pub danger: Color,
    pub scrim: Color,
    pub switch_on: Color,
    pub switch_off: Color,
    pub switch_thumb: Color,
    pub tag_dot: Color,
    pub active_nav: Color,
}

pub fn palette(ui: &Ui<'_>) -> Palette {
    let t = ui.theme();
    let is_dark = t.background.r < 0.5;
    if is_dark {
        Palette {
            bg: Color::hex(0x171717),
            rail: Color::hex(0x121214),
            surface: Color::hex(0x242428),
            card: Color::hex(0x202024),
            hover: Color::hex(0x252529),
            border: Color::hex(0xffffff).alpha(0.09),
            border_subtle: Color::hex(0xffffff).alpha(0.05),
            text: Color::hex(0xf2f2f4),
            text_secondary: Color::hex(0xa8a8b2),
            text_muted: Color::hex(0x767682),
            accent: Color::hex(0x8cb0ff),
            accent_fg: Color::hex(0x0e1422),
            accent_tint: Color::hex(0x1d273c),
            accent_tint_strong: Color::hex(0x253350),
            accent_border: Color::hex(0x8cb0ff).alpha(0.34),
            danger: Color::hex(0xe28080),
            scrim: Color::hex(0x000000).alpha(0.50),
            switch_on: Color::hex(0xf2f2f4),
            switch_off: Color::hex(0x3f3f46),
            switch_thumb: Color::hex(0x171717),
            tag_dot: Color::hex(0x6c6c77),
            active_nav: Color::hex(0x2c2c31),
        }
    } else {
        Palette {
            bg: Color::hex(0xffffff),
            rail: Color::hex(0xfafafa),
            surface: Color::hex(0xf4f4f6),
            card: Color::hex(0xf7f7f8),
            hover: Color::hex(0xf3f4f6),
            border: Color::hex(0xe6e6ea),
            border_subtle: Color::hex(0xf0f0f3),
            text: Color::hex(0x171717),
            text_secondary: Color::hex(0x585862),
            text_muted: Color::hex(0x84848f),
            accent: Color::hex(0x245df1),
            accent_fg: Color::hex(0xffffff),
            accent_tint: Color::hex(0xeef2fe),
            accent_tint_strong: Color::hex(0xe2eafd),
            accent_border: Color::hex(0xc6d5fb),
            danger: Color::hex(0xb93838),
            scrim: Color::hex(0x000000).alpha(0.28),
            switch_on: Color::hex(0x171717),
            switch_off: Color::hex(0xd4d4d8),
            switch_thumb: Color::hex(0xffffff),
            tag_dot: Color::hex(0x9a9aa4),
            active_nav: Color::hex(0xefefef),
        }
    }
}

pub fn apply_theme(settings: &Settings, ui: &mut Ui<'_>) {
    let light = cpui::Theme::light()
        .with_base_color(BaseColor::Neutral)
        .with_accent(Color::hex(0x245df1))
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
