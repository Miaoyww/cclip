//! 应用核心：NonsClip 状态、`App` 实现与事件循环。

pub mod actions;
pub mod capture;
pub mod event;
pub mod settings;
pub mod window;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use cpui::{App, AppControl, Bitmap, Ui, Waker, Window};

use crate::clipboard;
use crate::model::{
    ContentKind, Entry, Settings, app_icon_name, data_dir, is_http_url, thumbnail_name,
};
use crate::platform;
use crate::shell::hotkey;
use crate::shell::{ShellHandle, spawn_shell};
use crate::store::Store;
use crate::ui;
use crate::update::Updater;

use crate::app::event::AppEvent;

pub const MAIN_W: f32 = 860.0;
pub const MAIN_H: f32 = 568.0;
pub const DOCK_W: f32 = 6.0;
pub const DOCK_H: f32 = 96.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SettingsTab {
    #[default]
    General,
    Paste,
    Shortcuts,
    Capture,
    About,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Text,
    Image,
    Link,
    Video,
    Files,
}

impl Filter {
    pub const ALL: [Filter; 6] = [
        Filter::All,
        Filter::Text,
        Filter::Image,
        Filter::Link,
        Filter::Video,
        Filter::Files,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "全部",
            Filter::Text => "文本",
            Filter::Image => "图片",
            Filter::Link => "链接",
            Filter::Video => "视频",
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
    pub only_pinned: bool,
    pub only_queue: bool,
    pub selected_id: Option<i64>,
    pub scroll_to: Option<i64>,
    pub queue: Vec<i64>,
    pub tag_colors: HashMap<String, i64>,
    pub bitmaps: HashMap<i64, Bitmap>,
    pub bitmap_broken: HashSet<i64>,
    pub app_icons: HashMap<String, Option<Bitmap>>,
    pub app_logo: Option<Bitmap>,
    pub edit: Option<EditState>,
    pub settings_open: bool,
    pub settings_tab: SettingsTab,
    pub settings_search: String,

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
    pub window_pinned: bool,
    pub sidebar_open: bool,
    pub menu_open: bool,
    pub dock: Option<DockState>,
    pub expand_dock: bool,
    pub dragging: bool,
    pub drag_last: Option<(f32, f32)>,
    pub toast: Option<(String, Instant)>,
    pub quit: bool,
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
            only_pinned: false,
            only_queue: false,
            selected_id: None,
            scroll_to: None,
            queue: Vec::new(),
            tag_colors: HashMap::new(),
            bitmaps: HashMap::new(),
            bitmap_broken: HashSet::new(),
            app_icons: HashMap::new(),
            app_logo: crate::icon::app_icon_bitmap(),
            edit: None,
            settings_open: false,
            settings_tab: SettingsTab::General,
            settings_search: String::new(),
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
            window_pinned: false,
            sidebar_open: false,
            menu_open: false,
            dock: None,
            expand_dock: false,
            dragging: false,
            drag_last: None,
            toast: None,
            quit: false,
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
        app.migrate_entry_kinds();
        Ok(app)
    }

    fn migrate_entry_kinds(&mut self) {
        let mut changed = false;
        for entry in &self.entries {
            let kind = match entry.kind {
                ContentKind::Text if is_http_url(&entry.content) => Some(ContentKind::Link),
                ContentKind::Files => {
                    let paths: Vec<String> =
                        serde_json::from_str(&entry.content).unwrap_or_default();
                    if paths.len() == 1 && crate::video::is_video_file(&paths[0]) {
                        Some(ContentKind::Video)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(kind) = kind {
                self.store.set_kind(entry.id, kind);
                changed = true;
            }
        }
        if changed {
            self.reload();
        }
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
                if self.only_pinned && !entry.is_pinned {
                    return false;
                }
                if self.only_queue && !self.queue.contains(&entry.id) {
                    return false;
                }
                let kind_ok = match self.filter {
                    Filter::All => true,
                    Filter::Text => entry.kind == ContentKind::Text,
                    Filter::Image => entry.kind == ContentKind::Image,
                    Filter::Link => entry.kind == ContentKind::Link,
                    Filter::Video => entry.kind == ContentKind::Video,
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

    pub fn count_by_filter(&self, filter: Filter) -> usize {
        match filter {
            Filter::All => self.entries.len(),
            Filter::Text => self.entries.iter().filter(|e| e.kind == ContentKind::Text).count(),
            Filter::Image => self.entries.iter().filter(|e| e.kind == ContentKind::Image).count(),
            Filter::Link => self.entries.iter().filter(|e| e.kind == ContentKind::Link).count(),
            Filter::Video => self.entries.iter().filter(|e| e.kind == ContentKind::Video).count(),
            Filter::Files => self.entries.iter().filter(|e| e.kind == ContentKind::Files).count(),
        }
    }

    pub fn pinned_count(&self) -> usize {
        self.entries.iter().filter(|e| e.is_pinned).count()
    }

    pub fn tag_count(&self, tag: &str) -> usize {
        self.entries.iter().filter(|e| e.tags.iter().any(|t| t == tag)).count()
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
        let entry = self.entry(id)?.clone();
        let path = match entry.kind {
            ContentKind::Image => self.store.images_dir.join(&entry.content),
            ContentKind::Video => {
                let thumbnail = self.store.images_dir.join(thumbnail_name(entry.hash));
                if !thumbnail.exists() {
                    let paths: Vec<String> =
                        serde_json::from_str(&entry.content).unwrap_or_default();
                    let Some(video) = paths.first() else {
                        self.bitmap_broken.insert(id);
                        return None;
                    };
                    if !crate::video::extract_first_frame(std::path::Path::new(video), &thumbnail) {
                        self.bitmap_broken.insert(id);
                        return None;
                    }
                }
                thumbnail
            }
            _ => return None,
        };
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

    pub fn app_icon_for(&mut self, source_app: &str) -> Option<&Bitmap> {
        if source_app.is_empty() {
            return None;
        }
        if !self.app_icons.contains_key(source_app) {
            let icon = self.load_app_icon(source_app);
            self.app_icons.insert(source_app.to_string(), icon);
        }
        self.app_icons.get(source_app).and_then(Option::as_ref)
    }

    fn load_app_icon(&self, source_app: &str) -> Option<Bitmap> {
        let path = self.store.images_dir.join(app_icon_name(source_app));
        if let Ok(bytes) = std::fs::read(&path)
            && let Ok(bitmap) = Bitmap::from_png(&bytes)
        {
            return Some(bitmap);
        }
        let (width, height, rgba) = platform::source_app_icon(source_app)?;
        let png = crate::image::encode_rgba(width, height, &rgba);
        if !png.is_empty() {
            let _ = std::fs::write(&path, png);
        }
        Bitmap::from_rgba(width, height, rgba)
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
            self.clipboard_dirty = Some(clipboard::spawn_listener(move || {
                let _ = events.send(AppEvent::ClipboardChanged);
                waker.wake();
            }));
        }

        {
            let events = self.events_tx.clone();
            let waker = waker.clone();
            platform::spawn_show_listener("Local\\NonsClip-Show", move || {
                let _ = events.send(AppEvent::ShowMain);
                waker.wake();
            });
        }

        self.updater = Some(Updater::new(waker.clone()));

        if !self.settings.start_hidden {
            self.show_main(app);
        }
    }

}

impl App for NonsClip {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui::main::show(self, ui);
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
                            self.settings_open = false;
                            app.hide_window(Window::MAIN);
                            self.was_focused = false;
                        }
                    } else {
                        self.show_main(app);
                    }
                }
                AppEvent::ShowMain => self.show_main(app),
                AppEvent::ShowSettings => self.show_settings(app),
                AppEvent::ReloadHotkeys => self.reload_hotkeys(),
                AppEvent::SequentialPaste => self.sequential_step(app),
                AppEvent::Quit => self.quit = true,
            }
        }
        self.capture();
        if std::mem::take(&mut self.pending_hide) {
            self.settings_open = false;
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
