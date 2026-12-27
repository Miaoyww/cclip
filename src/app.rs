use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use cpui::{App, AppControl, Bitmap, Options, Ui, Waker, Window};

use crate::event::AppEvent;
use crate::hotkey;
use crate::model::{
    ContentKind, Entry, Settings, data_dir, hash_bytes, hash_text, make_preview, now_ms,
};
use crate::shell::{ShellHandle, spawn_shell};
use crate::store::Store;
use crate::ui_main;
use crate::ui_settings;
use crate::update::{UpdateStatus, Updater};
use crate::win;

pub const MAIN_W: f32 = 760.0;
pub const MAIN_H: f32 = 580.0;
pub const DOCK_W: f32 = 6.0;
pub const DOCK_H: f32 = 96.0;

pub fn apply_theme(settings: &Settings, ui: &mut Ui<'_>) {
    ui.set_themes(cpui::Theme::light(), cpui::Theme::dark());
    let appearance = match settings.theme.as_str() {
        "light" => cpui::Appearance::Light,
        "dark" => cpui::Appearance::Dark,
        _ => cpui::Appearance::System,
    };
    ui.set_appearance(appearance);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Pinned,
    Text,
    Image,
    Files,
}

impl Filter {
    pub const ALL: [Filter; 5] = [
        Filter::All,
        Filter::Pinned,
        Filter::Text,
        Filter::Image,
        Filter::Files,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "全部",
            Filter::Pinned => "固定",
            Filter::Text => "文本",
            Filter::Image => "图片",
            Filter::Files => "文件",
        }
    }
}

#[derive(Debug, Clone)]
pub struct EditState {
    pub id: i64,
    pub note: String,
    pub tags: Vec<String>,
    pub tag_input: String,
}

#[derive(Debug, Clone)]
pub struct DockState {
    pub edge_left: bool,
    /// 收起时窗口的 x（逻辑像素）。
    pub x: f32,
    /// 收起/展开时窗口的 y（逻辑像素）。
    pub y: f32,
    pub expanded_x: f32,
    pub expanded_w: f32,
    pub expanded_h: f32,
    pub collapsed: bool,
    /// 收起后光标必须先离开细条，再移回来才展开。
    pub armed: bool,
    /// 展开状态下光标最后一次在窗口内的时间。
    pub last_inside: Option<Instant>,
}

pub struct NonsClip {
    pub store: Store,
    pub settings: Settings,
    pub entries: Vec<Entry>,
    pub query: String,
    pub filter: Filter,
    pub tag_filter: Option<String>,
    pub selected_id: Option<i64>,
    pub scroll_to: Option<i64>,
    pub queue: Vec<i64>,
    pub tag_colors: HashMap<String, i64>,
    pub bitmaps: HashMap<i64, Bitmap>,
    pub bitmap_broken: HashSet<i64>,
    pub edit: Option<EditState>,

    pub events_tx: Sender<AppEvent>,
    pub events_rx: Receiver<AppEvent>,
    pub started: bool,
    pub waker: Option<Waker>,
    pub shell: Option<ShellHandle>,
    pub clipboard_dirty: Option<Arc<AtomicBool>>,
    pub suppress: Arc<Mutex<Option<i64>>>,
    pub updater: Option<Updater>,

    pub prev_foreground: isize,
    pub pending_hide: bool,
    pub force_foreground: bool,
    pub was_focused: bool,
    pub menu_open: bool,
    pub dock: Option<DockState>,
    pub expand_dock: bool,
    pub dragging: bool,
    pub drag_last: Option<(f32, f32)>,
    pub toast: Option<(String, Instant)>,
    pub quit: bool,
    pub settings_was_open: bool,
    pub focus_search: bool,
    pub search_focused: bool,
    pub applied_always_on_top: bool,
}

impl NonsClip {
    pub fn new() -> std::result::Result<NonsClip, rusqlite::Error> {
        let store = Store::open(&data_dir())?;
        let settings = store.load_settings();
        let applied_always_on_top = settings.always_on_top;
        let (events_tx, events_rx) = channel();
        let mut app = NonsClip {
            store,
            settings,
            entries: Vec::new(),
            query: String::new(),
            filter: Filter::All,
            tag_filter: None,
            selected_id: None,
            scroll_to: None,
            queue: Vec::new(),
            tag_colors: HashMap::new(),
            bitmaps: HashMap::new(),
            bitmap_broken: HashSet::new(),
            edit: None,
            events_tx,
            events_rx,
            started: false,
            waker: None,
            shell: None,
            clipboard_dirty: None,
            suppress: Arc::new(Mutex::new(None)),
            updater: None,
            prev_foreground: 0,
            pending_hide: false,
            force_foreground: false,
            was_focused: false,
            menu_open: false,
            dock: None,
            expand_dock: false,
            dragging: false,
            drag_last: None,
            toast: None,
            quit: false,
            settings_was_open: false,
            focus_search: false,
            search_focused: false,
            applied_always_on_top,
        };
        if std::env::args().any(|arg| arg == "--show") {
            app.settings.start_hidden = false;
        }
        if std::env::args().any(|arg| arg == "--hidden") {
            app.settings.start_hidden = true;
        }
        app.reload();
        Ok(app)
    }

    pub fn reload(&mut self) {
        self.entries = self.store.list_entries();
        self.tag_colors = self.store.tag_palette();
        let entries = &self.entries;
        self.queue.retain(|id| entries.iter().any(|e| e.id == *id));
        let ids: HashSet<i64> = entries.iter().map(|e| e.id).collect();
        self.bitmaps.retain(|id, _| ids.contains(id));
        self.bitmap_broken.retain(|id| ids.contains(id));
        if let Some(selected) = self.selected_id
            && !ids.contains(&selected)
        {
            self.selected_id = None;
        }
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    pub fn entry(&self, id: i64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn visible_ids(&self) -> Vec<i64> {
        let query = self.query.trim().to_lowercase();
        self.entries
            .iter()
            .filter(|entry| {
                let kind_ok = match self.filter {
                    Filter::All => true,
                    Filter::Pinned => entry.is_pinned,
                    Filter::Text => entry.kind == ContentKind::Text,
                    Filter::Image => entry.kind == ContentKind::Image,
                    Filter::Files => entry.kind == ContentKind::Files,
                };
                let tag_ok = self
                    .tag_filter
                    .as_ref()
                    .is_none_or(|tag| entry.tags.iter().any(|t| t == tag));
                let query_ok = query.is_empty()
                    || entry.preview.to_lowercase().contains(&query)
                    || entry.note.to_lowercase().contains(&query)
                    || entry.tags.iter().any(|t| t.to_lowercase().contains(&query))
                    || (entry.kind != ContentKind::Image
                        && entry.content.to_lowercase().contains(&query));
                kind_ok && tag_ok && query_ok
            })
            .map(|entry| entry.id)
            .collect()
    }

    pub fn all_tags(&self) -> Vec<String> {
        let mut tags: Vec<String> = Vec::new();
        for entry in &self.entries {
            for tag in &entry.tags {
                if !tags.contains(tag) {
                    tags.push(tag.clone());
                }
            }
        }
        tags.sort();
        tags
    }

    pub fn bitmap_for(&mut self, id: i64) -> Option<&Bitmap> {
        if self.bitmaps.contains_key(&id) || self.bitmap_broken.contains(&id) {
            return self.bitmaps.get(&id);
        }
        let entry = self.entry(id)?;
        if entry.kind != ContentKind::Image {
            return None;
        }
        let path = self.store.images_dir.join(&entry.content);
        let Ok(bytes) = std::fs::read(path) else {
            self.bitmap_broken.insert(id);
            return None;
        };
        match Bitmap::from_png(&bytes) {
            Ok(bitmap) => {
                self.bitmaps.insert(id, bitmap);
                self.bitmaps.get(&id)
            }
            Err(_) => {
                self.bitmap_broken.insert(id);
                None
            }
        }
    }

    // ------------------------------------------------------------------
    // 启动与后台线程
    // ------------------------------------------------------------------

    pub fn start(&mut self, app: &mut AppControl<'_>) {
        self.started = true;
        let waker = app.waker();
        self.waker = Some(waker.clone());

        let main_hotkey = hotkey::parse(&self.settings.hotkey);
        let sequential_hotkey = if self.settings.sequential_mode {
            hotkey::parse(&self.settings.sequential_hotkey)
        } else {
            None
        };
        let shell = spawn_shell(self.events_tx.clone(), waker.clone(), main_hotkey, sequential_hotkey);
        self.shell = Some(shell);

        {
            let events = self.events_tx.clone();
            let waker = waker.clone();
            self.clipboard_dirty = Some(win::spawn_clipboard_listener(move || {
                let _ = events.send(AppEvent::ClipboardChanged);
                waker.wake();
            }));
        }

        {
            let events = self.events_tx.clone();
            let waker = waker.clone();
            win::spawn_show_listener("Local\\NonsClip-Show", move || {
                let _ = events.send(AppEvent::ShowMain);
                waker.wake();
            });
        }

        self.updater = Some(Updater::new(waker.clone()));

        if !self.settings.start_hidden {
            self.show_main(app);
        }
    }

    // ------------------------------------------------------------------
    // 窗口
    // ------------------------------------------------------------------

    fn main_window_position(&self) -> (f32, f32) {
        let scale = win::system_scale();
        let (cx, cy) = win::cursor_pos();
        let (wx, wy, ww, wh) = win::work_area(cx, cy);
        let (wx, wy, ww, wh) = (wx / scale, wy / scale, ww / scale, wh / scale);
        let x = wx + (ww - MAIN_W) / 2.0;
        let y = wy + (wh - MAIN_H) * 0.28;
        (x.max(wx), y.max(wy))
    }

    pub fn main_options(&self, x: f32, y: f32, docked: bool) -> Options {
        let (width, height) = if docked { (DOCK_W, DOCK_H) } else { (MAIN_W, MAIN_H) };
        let mut options = Options::new("NonsClip")
            .size(width, height)
            .position(x, y)
            .decorations(false)
            .always_on_top(self.settings.always_on_top)
            .skip_taskbar(true)
            .resizable(!docked);
        if let Some(icon) = crate::icon::app_icon_bitmap() {
            options = options.icon(icon);
        }
        options
    }

    pub fn show_main(&mut self, app: &mut AppControl<'_>) {
        
        self.query.clear();
        self.focus_search = true;
        self.force_foreground = true;
        self.was_focused = false;
        self.tag_filter = None;
        self.filter = Filter::All;

        if app.windows().contains(&Window::MAIN) {
            app.show_window(Window::MAIN);
            app.focus_window(Window::MAIN);
            return;
        }
        let foreground = win::foreground_window();
        if foreground != 0 {
            self.prev_foreground = foreground;
        }
        if let Some(dock) = self.dock.as_mut() {
            dock.collapsed = true;
            let (x, y) = (dock.x, dock.y);
            app.open_window(Window::MAIN, self.main_options(x, y, true));
            return;
        }
        let (x, y) = self.main_window_position();
        app.open_window(Window::MAIN, self.main_options(x, y, false));
    }

    pub fn show_settings(&mut self, app: &mut AppControl<'_>) {
        let settings_window = Window::named("settings");
        self.settings_was_open = true;
        if app.windows().contains(&settings_window) {
            app.show_window(settings_window);
            app.focus_window(settings_window);
            return;
        }
        let mut options = Options::new("NonsClip 设置")
            .size(580.0, 640.0)
            .min_size(480.0, 420.0)
            .resizable(true);
        if let Some(icon) = crate::icon::app_icon_bitmap() {
            options = options.icon(icon);
        }
        app.open_window(settings_window, options);
    }

    // ------------------------------------------------------------------
    // 剪贴板采集
    // ------------------------------------------------------------------

    pub fn capture(&mut self) {
        let Some(dirty) = &self.clipboard_dirty else {
            return;
        };
        if !dirty.swap(false, Ordering::SeqCst) {
            return;
        }
        let snapshot = win::clipboard_snapshot();
        let source = win::active_app();
        let now = now_ms();
        self.ingest(snapshot, source, now);
    }

    fn ingest(&mut self, snapshot: win::ClipboardSnapshot, source: String, now: i64) {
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
            self.add_entry(
                ContentKind::Files,
                content,
                hash,
                preview,
                source,
                now,
                0,
                0,
                0,
            );
            return;
        }

        if self.settings.capture_images
            && let Some(png) = &snapshot.png
        {
            let hash = snapshot.rgba_hash.unwrap_or_else(|| hash_bytes(png));
            if self.take_suppressed(hash) {
                return;
            }
            let name = format!("{:016x}.png", hash as u64);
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
            self.add_entry(
                ContentKind::Text,
                text,
                hash,
                preview,
                source,
                now,
                0,
                0,
                size,
            );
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

    // ------------------------------------------------------------------
    // 粘贴
    // ------------------------------------------------------------------

    pub fn copy_entry_to_clipboard(&mut self, id: i64) -> bool {
        let Some(entry) = self.entry(id).cloned() else {
            return false;
        };
        let ok = match entry.kind {
            ContentKind::Text => {
                win::clipboard_set_text(&entry.content);
                true
            }
            ContentKind::Image => {
                let path = self.store.images_dir.join(&entry.content);
                match std::fs::read(path) {
                    Ok(png) => win::clipboard_set_png(&png),
                    Err(_) => false,
                }
            }
            ContentKind::Files => {
                let paths: Vec<String> =
                    serde_json::from_str(&entry.content).unwrap_or_default();
                win::clipboard_set_files(&paths);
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
            win::spawn_paste(target, 80);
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
        win::spawn_paste(target, 90);
    }

    pub fn queue_toggle(&mut self, id: i64) {
        if let Some(pos) = self.queue.iter().position(|&q| q == id) {
            self.queue.remove(pos);
        } else {
            self.queue.push(id);
        }
    }

    // ------------------------------------------------------------------
    // 增删改
    // ------------------------------------------------------------------

    pub fn delete_entry(&mut self, id: i64) {
        if let Some(entry) = self.entry(id).cloned()
            && entry.kind == ContentKind::Image
        {
            let _ = std::fs::remove_file(self.store.images_dir.join(&entry.content));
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

    pub fn tag_color(&self, tag: &str) -> cpui::Color {
        let palette = self.tag_colors.get(tag).copied().unwrap_or(0) as usize;
        let rgb = crate::model::TAG_PALETTE[palette % crate::model::TAG_PALETTE.len()];
        cpui::Color::hex(rgb)
    }

    // ------------------------------------------------------------------
    // 设置
    // ------------------------------------------------------------------

    pub fn apply_settings(&mut self, before: &Settings) {
        self.store.save_settings(&self.settings);
        let hotkeys_changed = before.hotkey != self.settings.hotkey
            || before.sequential_hotkey != self.settings.sequential_hotkey
            || before.sequential_mode != self.settings.sequential_mode;
        if hotkeys_changed
            && let Some(shell) = &self.shell
        {
            shell.set_hotkeys(
                hotkey::parse(&self.settings.hotkey),
                if self.settings.sequential_mode {
                    hotkey::parse(&self.settings.sequential_hotkey)
                } else {
                    None
                },
            );
        }
        if before.autostart != self.settings.autostart {
            win::set_autostart(self.settings.autostart);
        }
        if before.max_entries != self.settings.max_entries {
            self.trim();
        }
    }

    pub fn update_status(&self) -> UpdateStatus {
        self.updater
            .as_ref()
            .map(Updater::status)
            .unwrap_or_default()
    }
}

impl App for NonsClip {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        match ui.window() {
            Window::MAIN => ui_main::show(self, ui),
            _ => ui_settings::show(self, ui),
        }
    }

    fn close_requested(&mut self, window: Window) -> bool {
        if window == Window::MAIN {
            self.pending_hide = true;
            false
        } else {
            true
        }
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        if !self.started {
            self.start(app);
        }
        while let Ok(event) = self.events_rx.try_recv() {
            match event {
                AppEvent::ClipboardChanged => {}
                AppEvent::ToggleMain => {
                    if app.is_window_visible(Window::MAIN) {
                        if self.dock.as_ref().is_some_and(|d| d.collapsed) {
                            self.expand_dock = true;
                        } else {
                            app.hide_window(Window::MAIN);
                            self.was_focused = false;
                        }
                    } else {
                        self.show_main(app);
                    }
                }
                AppEvent::ShowMain => self.show_main(app),
                AppEvent::ShowSettings => self.show_settings(app),
                AppEvent::SequentialPaste => self.sequential_step(app),
                AppEvent::Quit => self.quit = true,
            }
        }
        self.capture();
        let settings_open = app.windows().contains(&Window::named("settings"));
        if self.settings_was_open && !settings_open {
            self.show_main(app);
        }
        self.settings_was_open = settings_open;
        if std::mem::take(&mut self.pending_hide) {
            app.hide_window(Window::MAIN);
            self.was_focused = false;
        }
        if self.quit {
            if let Some(shell) = &self.shell {
                shell.quit();
            }
            app.quit();
        }
    }
}
