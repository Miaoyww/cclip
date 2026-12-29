//! 条目操作：复制、粘贴、顺序队列、删除、固定与编辑。

use cpui::{AppControl, Window};

use crate::clipboard;
use crate::model::{ContentKind, now_ms, thumbnail_name};
use crate::platform;

use super::{EditState, NonsClip};

impl NonsClip {
    pub fn copy_entry_to_clipboard(&mut self, id: i64) -> bool {
        let Some(entry) = self.entry(id).cloned() else {
            return false;
        };
        let ok = match entry.kind {
            ContentKind::Text | ContentKind::Link => {
                clipboard::set_text(&entry.content);
                true
            }
            ContentKind::Image => {
                let path = self.store.images_dir.join(&entry.content);
                match std::fs::read(path) {
                    Ok(png) => clipboard::set_png(&png),
                    Err(_) => false,
                }
            }
            ContentKind::Files | ContentKind::Video => {
                let paths: Vec<String> = serde_json::from_str(&entry.content).unwrap_or_default();
                clipboard::set_files(&paths);
                !paths.is_empty()
            }
        };
        if ok {
            *self.suppress.lock().unwrap_or_else(|p| p.into_inner()) = Some(entry.hash);
        }
        ok
    }

    fn after_use(&mut self, id: i64) {
        let now = now_ms();
        self.store.mark_used(id, now, self.settings.move_to_top_on_paste);
        if self.settings.delete_after_paste {
            let pinned = self.entry(id).is_some_and(|e| e.is_pinned);
            if !pinned {
                self.delete_entry(id);
            }
        }
        self.reload();
    }

    /// 用户从主窗口选择了一条记录：复制并（按设置）粘贴。
    pub fn paste_entry(&mut self, id: i64) {
        if !self.copy_entry_to_clipboard(id) {
            self.toast("无法读取该条内容");
            return;
        }
        self.after_use(id);
        if self.settings.paste_on_select {
            let target = self.prev_foreground;
            self.pending_hide = true;
            platform::spawn_paste(target, 80);
        } else {
            self.toast("已复制到剪贴板");
        }
    }

    /// 只复制，不粘贴。
    pub fn copy_only(&mut self, id: i64) {
        if self.copy_entry_to_clipboard(id) {
            self.after_use(id);
            self.toast("已复制到剪贴板");
        }
    }

    /// 顺序粘贴热键：取队列首项复制并粘贴。
    pub fn sequential_step(&mut self, app: &mut AppControl<'_>) {
        self.queue
            .retain(|id| self.entries.iter().any(|e| e.id == *id));
        let Some(&id) = self.queue.first() else {
            return;
        };
        self.queue.remove(0);
        if !self.copy_entry_to_clipboard(id) {
            return;
        }
        self.after_use(id);
        let visible = app.is_window_visible(Window::MAIN);
        if visible {
            app.hide_window(Window::MAIN);
            self.was_focused = false;
        }
        let target = if visible { self.prev_foreground } else { 0 };
        platform::spawn_paste(target, 90);
    }

    pub fn queue_toggle(&mut self, id: i64) {
        if let Some(pos) = self.queue.iter().position(|&q| q == id) {
            self.queue.remove(pos);
        } else {
            self.queue.push(id);
        }
    }

    pub fn delete_entry(&mut self, id: i64) {
        if let Some(entry) = self.entry(id).cloned() {
            match entry.kind {
                ContentKind::Image => {
                    let _ = std::fs::remove_file(self.store.images_dir.join(&entry.content));
                }
                ContentKind::Video => {
                    let _ = std::fs::remove_file(
                        self.store.images_dir.join(thumbnail_name(entry.hash)),
                    );
                }
                _ => {}
            }
        }
        self.store.delete_entry(id);
        self.reload();
    }

    pub fn toggle_pin(&mut self, id: i64) {
        let Some(entry) = self.entry(id).cloned() else {
            return;
        };
        if entry.is_pinned {
            self.store.set_pinned(id, false, 0);
        } else {
            self.store.set_pinned(id, true, now_ms());
        }
        self.reload();
    }

    pub fn open_edit(&mut self, id: i64) {
        let Some(entry) = self.entry(id).cloned() else {
            return;
        };
        self.edit = Some(EditState {
            id,
            note: entry.note,
            tags: entry.tags,
            tag_input: String::new(),
        });
    }

    pub fn save_edit(&mut self) {
        let Some(edit) = self.edit.take() else {
            return;
        };
        self.store.set_note(edit.id, &edit.note);
        for tag in &edit.tags {
            if !self.tag_colors.contains_key(tag) {
                let palette = (self.tag_colors.len() % crate::model::TAG_PALETTE.len()) as i64;
                self.store.set_tag_palette(tag, palette);
            }
        }
        self.store.set_tags(edit.id, &edit.tags);
        self.reload();
    }

    #[allow(dead_code)]
    pub fn tag_color(&self, tag: &str) -> cpui::Color {
        let palette = self.tag_colors.get(tag).copied().unwrap_or(0) as usize;
        let rgb = crate::model::TAG_PALETTE[palette % crate::model::TAG_PALETTE.len()];
        cpui::Color::hex(rgb)
    }
}
