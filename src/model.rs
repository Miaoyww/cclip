use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContentKind {
    #[default]
    Text,
    Image,
    Link,
    Video,
    Files,
}

impl ContentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ContentKind::Text => "text",
            ContentKind::Image => "image",
            ContentKind::Link => "link",
            ContentKind::Video => "video",
            ContentKind::Files => "files",
        }
    }

    pub fn parse(text: &str) -> ContentKind {
        match text {
            "image" => ContentKind::Image,
            "link" => ContentKind::Link,
            "video" => ContentKind::Video,
            "files" => ContentKind::Files,
            _ => ContentKind::Text,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ContentKind::Text => "文本",
            ContentKind::Image => "图片",
            ContentKind::Link => "链接",
            ContentKind::Video => "视频",
            ContentKind::Files => "文件",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Entry {
    pub id: i64,
    pub kind: ContentKind,
    /// 文本/链接为文本内容；图片为 PNG 文件名；视频/文件为 JSON 路径数组。
    pub content: String,
    pub hash: i64,
    pub preview: String,
    pub source_app: String,
    pub created_at: i64,
    pub last_used_at: i64,
    pub sort_at: i64,
    pub is_pinned: bool,
    pub pinned_order: i64,
    pub note: String,
    pub use_count: i64,
    pub tags: Vec<String>,
    pub size_bytes: i64,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// 呼出/隐藏主窗口的全局热键，默认 "Win+V"。
    pub hotkey: String,
    /// 是否接管系统 Win+V（禁用 Explorer 剪贴板历史）。
    pub take_over_win_v: bool,
    /// 顺序粘贴热键，如 "Alt+V"。
    pub sequential_hotkey: String,
    /// 是否启用顺序粘贴热键。
    pub sequential_mode: bool,
    /// 历史记录上限（固定项不计入清理）。
    pub max_entries: usize,
    /// 回车/单击时直接粘贴到上一个窗口（false 时仅复制）。
    pub paste_on_select: bool,
    /// 粘贴后把记录移到最前。
    pub move_to_top_on_paste: bool,
    /// 粘贴后删除该记录。
    pub delete_after_paste: bool,
    /// 采集图片。
    pub capture_images: bool,
    /// 采集复制的文件列表。
    pub capture_files: bool,
    /// 相同内容去重（更新原记录的时间）。
    pub deduplicate: bool,
    /// 窗口失焦时自动隐藏。
    pub hide_on_blur: bool,
    /// 主窗口置顶。
    pub always_on_top: bool,
    /// 贴边收起：窗口拖到屏幕边缘时收起，鼠标移上去展开。
    pub edge_docking: bool,
    /// 开机自启。
    pub autostart: bool,
    /// 启动时只驻留托盘。
    pub start_hidden: bool,
    /// 主题：system / light / dark。
    pub theme: String,
    /// 更新检查地址（返回 JSON 或纯文本版本号）。
    pub update_url: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hotkey: "Win+V".into(),
            take_over_win_v: false,
            sequential_hotkey: "Alt+V".into(),
            sequential_mode: true,
            max_entries: 500,
            paste_on_select: true,
            move_to_top_on_paste: true,
            delete_after_paste: false,
            capture_images: true,
            capture_files: true,
            deduplicate: true,
            hide_on_blur: true,
            always_on_top: true,
            edge_docking: false,
            autostart: false,
            start_hidden: true,
            theme: "system".into(),
            update_url: "https://api.github.com/repos/NonsPlayer/NonsClip/releases/latest".into(),
        }
    }
}

pub const TAG_PALETTE: [u32; 8] = [
    0x2f_7c_f6, // blue
    0x16_a3_4a, // green
    0xd9_77_06, // amber
    0xdc_26_26, // red
    0x93_33_ea, // purple
    0x0e_74_90, // cyan
    0xdb_27_77, // pink
    0x64_74_8b, // slate
];

/// FNV-1a 64 位，用作内容去重与图片文件名。
pub fn hash_bytes(bytes: &[u8]) -> i64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash as i64
}

pub fn hash_text(text: &str) -> i64 {
    hash_bytes(text.as_bytes())
}

pub fn thumbnail_name(hash: i64) -> String {
    format!("{:016x}.png", hash as u64)
}

pub fn image_name(hash: i64, extension: &str) -> String {
    let ext = match extension.to_ascii_lowercase().as_str() {
        "gif" => "gif",
        "jpg" | "jpeg" => "jpg",
        "webp" => "webp",
        "bmp" => "bmp",
        _ => "png",
    };
    format!("{:016x}.{ext}", hash as u64)
}

pub fn app_icon_name(source_app: &str) -> String {
    format!("app-{:016x}.png", hash_text(source_app) as u64)
}

pub fn is_http_url(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || text.chars().any(char::is_whitespace) {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    let Some(rest) = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.starts_with('.') || authority.ends_with('.') {
        return false;
    }
    let host = authority.rsplit('@').next().unwrap_or(authority);
    !host.is_empty() && host.chars().any(char::is_alphanumeric)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn make_preview(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let mut preview: String = line.chars().take(120).collect();
    if line.chars().count() > 120 {
        preview.push('…');
    }
    preview
}

/// 把毫秒时间戳格式化成 "刚刚 / N 分钟前 / N 小时前 / M-D" 形式。
pub fn format_time(timestamp: i64, now: i64) -> String {
    let diff = (now - timestamp).max(0) / 1000;
    if diff < 60 {
        "刚刚".into()
    } else if diff < 3600 {
        format!("{} 分钟前", diff / 60)
    } else if diff < 86400 {
        format!("{} 小时前", diff / 3600)
    } else if diff < 86400 * 30 {
        format!("{} 天前", diff / 86400)
    } else {
        // 简单换算成本地无关的日期，足够列表展示。
        let days = timestamp / 86_400_000;
        let (year, month, day) = civil_from_days(days);
        format!("{year}-{month:02}-{day:02}")
    }
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    // Howard Hinnant's days-from-civil inverse.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 应用信息：本地数据目录 %APPDATA%\nonsclip。
pub fn data_dir() -> std::path::PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    base.join("nonsclip")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_standalone_http_urls() {
        assert!(is_http_url("https://example.com"));
        assert!(is_http_url("http://example.com/path?q=1"));
        assert!(is_http_url("  HTTPS://EXAMPLE.COM/a  "));
        assert!(is_http_url("http://localhost:3000"));
        assert!(is_http_url("https://例子.测试/路径"));
        assert!(!is_http_url("see https://example.com"));
        assert!(!is_http_url("https://example.com and more"));
        assert!(!is_http_url("https://"));
        assert!(!is_http_url("ftp://example.com"));
        assert!(!is_http_url("hello"));
    }
}
