//! 全局热键文本（如 "Alt+C"）与 global-hotkey 类型互转。

use global_hotkey::hotkey::{Code, HotKey, Modifiers};

pub fn parse(text: &str) -> Option<HotKey> {
    let mut mods = Modifiers::empty();
    let mut key: Option<Code> = None;
    for part in text.split('+') {
        let name = part.trim().to_ascii_lowercase();
        match name.as_str() {
            "" => {}
            "ctrl" | "control" => mods |= Modifiers::CONTROL,
            "alt" | "option" => mods |= Modifiers::ALT,
            "shift" => mods |= Modifiers::SHIFT,
            "win" | "super" | "cmd" | "meta" => mods |= Modifiers::SUPER,
            _ => key = Some(code_from_name(&name)?),
        }
    }
    let key = key?;
    if mods.is_empty() {
        return None;
    }
    Some(HotKey::new(Some(mods), key))
}

fn code_from_name(name: &str) -> Option<Code> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_alphabetic() {
            return format!("Key{}", c.to_ascii_uppercase()).parse().ok();
        }
        if c.is_ascii_digit() {
            return format!("Digit{c}").parse().ok();
        }
    }
    let code = match name {
        "space" => Code::Space,
        "enter" | "return" => Code::Enter,
        "tab" => Code::Tab,
        "backspace" => Code::Backspace,
        "delete" | "del" => Code::Delete,
        "escape" | "esc" => Code::Escape,
        "up" => Code::ArrowUp,
        "down" => Code::ArrowDown,
        "left" => Code::ArrowLeft,
        "right" => Code::ArrowRight,
        "home" => Code::Home,
        "end" => Code::End,
        "pageup" => Code::PageUp,
        "pagedown" => Code::PageDown,
        "insert" => Code::Insert,
        "minus" | "-" => Code::Minus,
        "equal" | "=" => Code::Equal,
        "backquote" | "`" => Code::Backquote,
        "comma" | "," => Code::Comma,
        "period" | "." => Code::Period,
        "slash" | "/" => Code::Slash,
        "semicolon" | ";" => Code::Semicolon,
        "quote" | "'" => Code::Quote,
        "bracketleft" | "[" => Code::BracketLeft,
        "bracketright" | "]" => Code::BracketRight,
        "backslash" | "\\" => Code::Backslash,
        other if other.starts_with('f') => {
            format!("F{}", &other[1..]).parse::<Code>().ok()?
        }
        _ => return None,
    };
    Some(code)
}

fn key_label(code: Code) -> String {
    let text = code.to_string();
    if let Some(rest) = text.strip_prefix("Key") {
        return rest.to_string();
    }
    if let Some(rest) = text.strip_prefix("Digit") {
        return rest.to_string();
    }
    match text.as_str() {
        "ArrowUp" => "↑".into(),
        "ArrowDown" => "↓".into(),
        "ArrowLeft" => "←".into(),
        "ArrowRight" => "→".into(),
        "Space" => "Space".into(),
        "Escape" => "Esc".into(),
        "Backspace" => "Backspace".into(),
        "Delete" => "Del".into(),
        "PageUp" => "PgUp".into(),
        "PageDown" => "PgDn".into(),
        "Backquote" => "`".into(),
        "Minus" => "-".into(),
        "Equal" => "=".into(),
        "Comma" => ",".into(),
        "Period" => ".".into(),
        "Slash" => "/".into(),
        "Semicolon" => ";".into(),
        "Quote" => "'".into(),
        "BracketLeft" => "[".into(),
        "BracketRight" => "]".into(),
        "Backslash" => "\\".into(),
        other => other.to_string(),
    }
}

/// 规范化的显示文本，如 "Ctrl+Alt+C"；无法解析时原样返回。
pub fn display(text: &str) -> String {
    let Some(hotkey) = parse(text) else {
        return text.to_string();
    };
    let mut parts = Vec::new();
    let mods = hotkey.mods;
    if mods.contains(Modifiers::CONTROL) {
        parts.push("Ctrl".to_string());
    }
    if mods.contains(Modifiers::ALT) {
        parts.push("Alt".to_string());
    }
    if mods.contains(Modifiers::SHIFT) {
        parts.push("Shift".to_string());
    }
    if mods.contains(Modifiers::SUPER) {
        parts.push("Win".to_string());
    }
    parts.push(key_label(hotkey.key));
    parts.join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_displays() {
        assert_eq!(display("alt+c"), "Alt+C");
        assert_eq!(display("Ctrl+Shift+v"), "Ctrl+Shift+V");
        assert_eq!(display("win+space"), "Win+Space");
        assert!(parse("Alt+C").is_some());
        assert!(parse("F5").is_none(), "global hotkeys need a modifier");
        assert!(parse("alt+banana").is_none());
        assert!(parse("alt+f12").is_some());
    }
}
