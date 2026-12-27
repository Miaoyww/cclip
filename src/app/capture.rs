//! 剪贴板采集：快照去重后写入存储。

use std::sync::atomic::Ordering;

use crate::clipboard;
use crate::model::{
    ContentKind, Entry, app_icon_name, hash_bytes, hash_text, is_http_url, make_preview, now_ms,
    thumbnail_name,
};
use crate::platform;

use super::NonsClip;

impl NonsClip {
    pub fn capture(&mut self) {
        let Some(dirty) = &self.clipboard_dirty else {
            return;
        };
        if !dirty.swap(false, Ordering::SeqCst) {
            return;
        }
        let snapshot = clipboard::snapshot();
        let source = platform::active_app();
        let now = now_ms();
        self.ingest(snapshot, source, now);
    }

    fn ingest(&mut self, snapshot: clipboard::Snapshot, source: platform::ActiveApp, now: i64) {
        let platform::ActiveApp {
            name: source,
            icon,
        } = source;
        self.cache_source_icon(&source, icon.as_ref());
        if self.settings.capture_files && !snapshot.files.is_empty() {
            let content = serde_json::to_string(&snapshot.files).unwrap_or_default();
            let hash = hash_text(&content);
            if self.take_suppressed(hash) {
                return;
            }
            let first = snapshot
                .files
                .first()
                .map(|p| {
                    std::path::Path::new(p)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| p.clone())
                })
                .unwrap_or_default();
            let preview = if snapshot.files.len() > 1 {
                format!("{first} 等 {} 个文件", snapshot.files.len())
            } else {
                first
            };
            let kind =
                if snapshot.files.len() == 1 && crate::video::is_video_file(&snapshot.files[0]) {
                    ContentKind::Video
                } else {
                    ContentKind::Files
                };
            self.add_entry(kind, content, hash, preview, source, now, 0, 0, 0);
            return;
        }

        if self.settings.capture_images
            && let Some(png) = &snapshot.png
        {
            let hash = snapshot.rgba_hash.unwrap_or_else(|| hash_bytes(png));
            if self.take_suppressed(hash) {
                return;
            }
            let name = thumbnail_name(hash);
            let path = self.store.images_dir.join(&name);
            if std::fs::write(&path, png).is_err() {
                return;
            }
            let preview = format!("图片 {}×{}", snapshot.width, snapshot.height);
            self.add_entry(
                ContentKind::Image,
                name,
                hash,
                preview,
                source,
                now,
                snapshot.width,
                snapshot.height,
                png.len() as i64,
            );
            return;
        }

        if let Some(text) = snapshot.text
            && !text.trim().is_empty()
        {
            let hash = hash_text(&text);
            if self.take_suppressed(hash) {
                return;
            }
            let preview = make_preview(&text);
            let size = text.len() as i64;
            let kind = if is_http_url(&text) {
                ContentKind::Link
            } else {
                ContentKind::Text
            };
            self.add_entry(kind, text, hash, preview, source, now, 0, 0, size);
        }
    }

    fn take_suppressed(&self, hash: i64) -> bool {
        let mut guard = self.suppress.lock().unwrap_or_else(|p| p.into_inner());
        if *guard == Some(hash) {
            *guard = None;
            true
        } else {
            false
        }
    }

    fn cache_source_icon(&mut self, source_app: &str, icon: Option<&(u32, u32, Vec<u8>)>) {
        if source_app.is_empty() {
            return;
        }
        if let Some((width, height, rgba)) = icon {
            let path = self.store.images_dir.join(app_icon_name(source_app));
            if !path.exists() {
                let png = crate::image::encode_rgba(*width, *height, rgba);
                if !png.is_empty() {
                    let _ = std::fs::write(path, png);
                }
            }
        }
        self.app_icons.remove(source_app);
    }

    #[allow(clippy::too_many_arguments)]
    fn add_entry(
        &mut self,
        kind: ContentKind,
        content: String,
        hash: i64,
        preview: String,
        source_app: String,
        now: i64,
        width: u32,
        height: u32,
        size_bytes: i64,
    ) {
        if self.settings.deduplicate
            && let Some(existing) = self.store.find_by_hash(hash)
        {
            self.store.touch(existing, now);
            self.reload();
            return;
        }
        let entry = Entry {
            id: 0,
            kind,
            content,
            hash,
            preview,
            source_app,
            created_at: now,
            last_used_at: 0,
            sort_at: now,
            is_pinned: false,
            pinned_order: 0,
            note: String::new(),
            use_count: 0,
            tags: Vec::new(),
            size_bytes,
            width,
            height,
        };
        self.store.insert_entry(&entry);
        self.trim();
        self.reload();
    }

    pub fn trim(&mut self) {
        let removed = self.store.trim(self.settings.max_entries);
        for name in removed {
            let _ = std::fs::remove_file(self.store.images_dir.join(name));
        }
        self.reload();
    }
}
