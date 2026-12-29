//! 主窗口与设置窗口的显示、尺寸与位置。

use cpui::{AppControl, Options, Window};

use crate::platform;

use super::{DOCK_H, DOCK_W, Filter, MAIN_H, MAIN_W, NonsClip, SETTINGS_H, SETTINGS_W, SIDEBAR_TOTAL_W};

impl NonsClip {
    fn main_window_position(&self) -> (f32, f32) {
        let scale = platform::system_scale();
        let (cx, cy) = platform::cursor_pos();
        let (wx, wy, ww, wh) = platform::work_area(cx, cy);
        let (wx, wy, ww, wh) = (wx / scale, wy / scale, ww / scale, wh / scale);
        let x = wx + (ww - MAIN_W) / 2.0;
        let y = wy + (wh - MAIN_H) * 0.28;
        (x.max(wx), y.max(wy))
    }

    pub fn main_options(&self, x: f32, y: f32, docked: bool) -> Options {
        let (width, height) = if docked {
            (DOCK_W, DOCK_H)
        } else if self.sidebar_open {
            (MAIN_W + SIDEBAR_TOTAL_W, MAIN_H)
        } else {
            (MAIN_W, MAIN_H)
        };
        let mut options = Options::new("NonsClip")
            .size(width, height)
            .position(x, y)
            .decorations(false)
            .always_on_top(self.settings.always_on_top)
            .skip_taskbar(true)
            .resizable(!docked);
        if !docked {
            options = options.min_size(MAIN_W, MAIN_H);
        }
        if let Some(icon) = crate::icon::app_icon_bitmap() {
            options = options.icon(icon);
        }
        options
    }

    pub fn show_main(&mut self, app: &mut AppControl<'_>) {
        if !app.is_window_visible(Window::MAIN) {
            self.window_pinned = false;
        }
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
        let foreground = platform::foreground_window();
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

    pub fn settings_options(&self) -> Options {
        let mut options = Options::new("NonsClip 设置")
            .size(SETTINGS_W, SETTINGS_H)
            .min_size(SETTINGS_W, SETTINGS_H)
            .decorations(false)
            .resizable(true);
        if let Some(icon) = crate::icon::app_icon_bitmap() {
            options = options.icon(icon);
        }
        options
    }

    pub fn show_settings(&mut self, app: &mut AppControl<'_>) {
        let settings_window = Window::named("settings");
        self.settings_open = true;
        if app.windows().contains(&settings_window) {
            app.show_window(settings_window);
            app.focus_window(settings_window);
            return;
        }
        app.open_window(settings_window, self.settings_options());
    }
}
