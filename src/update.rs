//! 更新器：从 GitHub Releases API 或自建（Cloudflare R1 等）地址读取最新版本，
//! 下载安装包并交给系统运行。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::platform;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available {
        version: String,
        url: String,
        notes: String,
    },
    Downloading {
        version: String,
        received: u64,
        total: u64,
    },
    Ready {
        version: String,
        path: PathBuf,
    },
    Failed(String),
}

#[derive(Clone)]
pub struct Updater {
    pub status: Arc<Mutex<UpdateStatus>>,
    waker: cpui::Waker,
}

impl Updater {
    pub fn new(waker: cpui::Waker) -> Updater {
        Updater {
            status: Arc::new(Mutex::new(UpdateStatus::Idle)),
            waker,
        }
    }

    pub fn status(&self) -> UpdateStatus {
        self.status.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn set(&self, value: UpdateStatus) {
        *self.status.lock().unwrap_or_else(|p| p.into_inner()) = value;
        self.waker.wake();
    }

    pub fn check(&self, url: &str) {
        self.set(UpdateStatus::Checking);
        let me = self.clone();
        let url = url.to_string();
        std::thread::spawn(move || {
            let result = (|| -> Result<UpdateStatus, String> {
                let body = platform::http_get(&url, 2 << 20)?;
                let text = String::from_utf8_lossy(&body).into_owned();
                let (version, url, notes) = parse_release(&text)?;
                if compare_versions(&version, VERSION) <= 0 {
                    return Ok(UpdateStatus::UpToDate);
                }
                Ok(UpdateStatus::Available {
                    version,
                    url,
                    notes,
                })
            })();
            match result {
                Ok(status) => me.set(status),
                Err(error) => me.set(UpdateStatus::Failed(error)),
            }
        });
    }

    pub fn download(&self) {
        let UpdateStatus::Available { version, url, .. } = self.status() else {
            return;
        };
        self.set(UpdateStatus::Downloading {
            version: version.clone(),
            received: 0,
            total: 0,
        });
        let me = self.clone();
        std::thread::spawn(move || {
            let target = std::env::temp_dir().join(format!("nonsclip-{version}-setup.exe"));
            let progress_me = me.clone();
            let mut progress = |received: u64, total: u64| {
                let mut status = progress_me.status.lock().unwrap_or_else(|p| p.into_inner());
                if let UpdateStatus::Downloading {
                    received: r,
                    total: t,
                    ..
                } = &mut *status
                {
                    *r = received;
                    *t = total;
                }
            };
            let result = platform::http_get_with(&url, 512 << 20, &mut progress)
                .and_then(|bytes| std::fs::write(&target, bytes).map_err(|e| e.to_string()));
            match result {
                Ok(()) => me.set(UpdateStatus::Ready {
                    version,
                    path: target,
                }),
                Err(error) => me.set(UpdateStatus::Failed(error)),
            }
        });
    }

    pub fn install(&self) -> Result<(), String> {
        let UpdateStatus::Ready { path, .. } = self.status() else {
            return Err("还没有下载完成的安装包".into());
        };
        platform::run_installer(&path)
    }
}

/// 解析两种格式：
/// 1. GitHub Releases API JSON（tag_name + assets）
/// 2. 纯文本："版本号\n下载地址\n备注…"
fn parse_release(text: &str) -> Result<(String, String, String), String> {
    let trimmed = text.trim_start();
    if trimmed.starts_with('{') {
        let value: serde_json::Value =
            serde_json::from_str(trimmed).map_err(|e| format!("更新信息解析失败：{e}"))?;
        let tag = value
            .get("tag_name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "缺少 tag_name".to_string())?;
        let version = tag.trim_start_matches('v').to_string();
        let notes = value
            .get("body")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let assets = value
            .get("assets")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let mut url = String::new();
        let mut fallback = String::new();
        for asset in &assets {
            let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let download = asset
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if download.is_empty() || !name.to_ascii_lowercase().ends_with(".exe") {
                continue;
            }
            if fallback.is_empty() {
                fallback = download.to_string();
            }
            let lower = name.to_ascii_lowercase();
            if lower.contains("setup") || lower.contains("x64") || lower.contains("windows") {
                url = download.to_string();
                break;
            }
        }
        if url.is_empty() {
            url = fallback;
        }
        if url.is_empty() {
            return Err("发布中没有 Windows 安装包".into());
        }
        Ok((version, url, notes))
    } else {
        let mut lines = trimmed.lines();
        let version = lines
            .next()
            .ok_or_else(|| "更新信息为空".to_string())?
            .trim()
            .trim_start_matches('v')
            .to_string();
        let url = lines
            .next()
            .ok_or_else(|| "缺少下载地址".to_string())?
            .trim()
            .to_string();
        let notes = lines.collect::<Vec<_>>().join("\n");
        Ok((version, url, notes))
    }
}

fn version_parts(version: &str) -> Vec<u64> {
    version
        .trim_start_matches('v')
        .split(['.', '-', '+'])
        .map(|part| part.trim().parse::<u64>().unwrap_or(0))
        .collect()
}

pub fn compare_versions(a: &str, b: &str) -> i32 {
    let pa = version_parts(a);
    let pb = version_parts(b);
    let len = pa.len().max(pb.len());
    for i in 0..len {
        let x = pa.get(i).copied().unwrap_or(0);
        let y = pb.get(i).copied().unwrap_or(0);
        if x != y {
            return if x < y { -1 } else { 1 };
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert_eq!(compare_versions("v1.2.3", "1.2.3"), 0);
        assert_eq!(compare_versions("1.3.0", "1.2.9"), 1);
        assert_eq!(compare_versions("0.9.9", "1.0.0"), -1);
        assert_eq!(compare_versions("1.0", "1.0.1"), -1);
    }

    #[test]
    fn parses_github_release() {
        let json = r#"{
            "tag_name": "v1.4.0",
            "body": "fixes",
            "assets": [
                {"name": "nonsclip_1.4.0_amd64.deb", "browser_download_url": "https://x/a.deb"},
                {"name": "NonsClip_1.4.0_x64-setup.exe", "browser_download_url": "https://x/setup.exe"}
            ]
        }"#;
        let (version, url, notes) = parse_release(json).unwrap();
        assert_eq!(version, "1.4.0");
        assert_eq!(url, "https://x/setup.exe");
        assert_eq!(notes, "fixes");
    }

    #[test]
    fn parses_plain_release() {
        let text = "1.4.0\nhttps://cdn.example.com/nonsclip-setup.exe\nsome notes";
        let (version, url, notes) = parse_release(text).unwrap();
        assert_eq!(version, "1.4.0");
        assert_eq!(url, "https://cdn.example.com/nonsclip-setup.exe");
        assert_eq!(notes, "some notes");
    }
}
