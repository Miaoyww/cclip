//! 剪贴板采集：从 worker 通道接收快照，按优先级与设置去重后写入存储。

use std::path::Path;

use crate::clipboard::{self, MAX_IMAGE_BYTES};
use crate::image::{decode_to_rgba, image_extension_from_magic};
use crate::model::{
    ContentKind, Entry, app_icon_name, hash_bytes, hash_text, image_name, is_http_url,
    make_preview, now_ms,
};
use crate::platform;

use super::NonsClip;

impl NonsClip {
    pub fn capture(&mut self) {
        let items: Vec<clipboard::CapturedClipboard> = match &self.captured_rx {
            Some(rx) => rx.try_iter().collect(),
            None => return,
        };
        for item in items {
            let now = now_ms();
            self.ingest(item.snapshot, item.source, now);
        }
    }

    fn ingest(&mut self, snapshot: clipboard::Snapshot, source: platform::ActiveApp, now: i64) {
        let platform::ActiveApp {
            name: source,
            icon,
            ..
        } = source;
        self.cache_source_icon(&source, icon.as_ref());

        // 1. 文件列表（CF_HDROP）
        if !snapshot.files.is_empty() {
            if self.settings.capture_files {
                let content = serde_json::to_string(&snapshot.files).unwrap_or_default();
                let hash = hash_text(&content);
                let first = snapshot
                    .files
                    .first()
                    .map(|p| {
                        Path::new(p)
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
                    if snapshot.files.len() == 1 && crate::video::is_video_file(&snapshot.files[0])
                    {
                        ContentKind::Video
                    } else {
                        ContentKind::Files
                    };
                self.add_entry(kind, content, hash, preview, source, now, 0, 0, 0);
            } else if self.settings.capture_images
                && let Some(image) = single_image_file(&snapshot.files)
            {
                self.save_captured_image(image, source, now);
            } else {
                crate::log::capture(format_args!(
                    "skip: files_disabled count={}",
                    snapshot.files.len()
                ));
            }
            return;
        }

        // 2. 同时存在富文本/表格与伴随预览位图时，优先存文本，避免正文被图片吞掉。
        if snapshot.prefer_text_over_image
            && let Some(text) = snapshot.text.as_deref()
            && !text.trim().is_empty()
        {
            self.save_text(text.to_string(), source, now);
            return;
        }

        // 3. 原生图片（保留原始字节与扩展名）
        if self.settings.capture_images
            && let Some(image) = snapshot.image
        {
            self.save_captured_image(image, source, now);
            return;
        }

        // 4. 纯文本 / 链接
        if let Some(text) = snapshot.text
            && !text.trim().is_empty()
        {
            self.save_text(text, source, now);
        }
    }

    fn save_captured_image(
        &mut self,
        image: clipboard::CapturedImage,
        source: String,
        now: i64,
    ) {
        let hash = image.rgba_hash;
        let name = image_name(hash, &image.extension);
        let path = self.store.images_dir.join(&name);
        if let Err(err) = std::fs::write(&path, &image.bytes) {
            crate::log::capture(format_args!(
                "store: 写入图片文件失败 name={name}: {err}"
            ));
            return;
        }
        let preview = format!("图片 {}×{}", image.width, image.height);
        self.add_entry(
            ContentKind::Image,
            name,
            hash,
            preview,
            source,
            now,
            image.width,
            image.height,
            image.bytes.len() as i64,
        );
    }

    fn save_text(&mut self, text: String, source: String, now: i64) {
        let hash = hash_text(&text);
        let preview = make_preview(&text);
        let size = text.len() as i64;
        let kind = if is_http_url(&text) {
            ContentKind::Link
        } else {
            ContentKind::Text
        };
        self.add_entry(kind, text, hash, preview, source, now, 0, 0, size);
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
        if self.store.insert_entry(&entry).is_none() {
            crate::log::capture(format_args!(
                "store: insert_entry 失败 kind={}",
                entry.kind.as_str()
            ));
            return;
        }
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

/// 关闭「采集文件」时，若复制的是单张图片文件仍按图片收录（保留原字节与扩展名）。
fn single_image_file(paths: &[String]) -> Option<clipboard::CapturedImage> {
    let [path] = paths else {
        return None;
    };
    let ext = Path::new(path)
        .extension()?
        .to_str()?
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "gif" | "png" | "jpg" | "jpeg" | "webp" | "bmp") {
        return None;
    }
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_IMAGE_BYTES as u64 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let detected = image_extension_from_magic(&bytes)?;
    let (width, height, rgba) = decode_to_rgba(&bytes)?;
    Some(clipboard::CapturedImage {
        bytes,
        extension: detected.to_string(),
        width,
        height,
        rgba_hash: hash_bytes(&rgba),
        format_name: format!("file:{detected}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::encode_rgba;

    #[test]
    fn single_image_file_loads_valid_image_and_rejects_multiple_or_non_image() {
        let dir = std::env::temp_dir().join(format!(
            "nonsclip-capture-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let img_path = dir.join("sample.png");
        let txt_path = dir.join("note.txt");
        let png = encode_rgba(2, 2, &[255; 16]);
        std::fs::write(&img_path, &png).unwrap();
        std::fs::write(&txt_path, b"hello").unwrap();

        let single = single_image_file(&[img_path.to_string_lossy().into_owned()])
            .expect("should load single image file");
        assert_eq!(single.extension, "png");
        assert_eq!((single.width, single.height), (2, 2));
        assert_eq!(single.bytes, png);

        assert!(single_image_file(&[txt_path.to_string_lossy().into_owned()]).is_none());
        assert!(
            single_image_file(&[
                img_path.to_string_lossy().into_owned(),
                txt_path.to_string_lossy().into_owned(),
            ])
            .is_none()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
