use std::time::{Duration, Instant};

use cpui::{Color, IconName, Key, Shortcut, Ui};

use crate::app::{NonsClip, DOCK_H, DOCK_W, DockState, Filter};
use crate::ui::apply_theme;
use crate::model::{ContentKind, format_time, now_ms};
use crate::platform;

#[derive(Default)]
struct Actions {
    paste: Option<i64>,
    copy: Option<i64>,
    pin: Option<i64>,
    delete: Option<i64>,
    edit: Option<i64>,
    queue: Option<i64>,
    select: Option<i64>,
    hide: bool,
    settings: bool,
    clear_tag: bool,
}

pub fn show(app: &mut NonsClip, ui: &mut Ui<'_>) {
    apply_theme(&app.settings, ui);
    if app.applied_always_on_top != app.settings.always_on_top {
        app.applied_always_on_top = app.settings.always_on_top;
        ui.set_always_on_top(app.settings.always_on_top);
    }

    let mut actions = Actions::default();
    if edge_dock(app, ui) {
        return;
    }
    if std::mem::take(&mut app.force_foreground) {
        platform::bring_to_front_by_title("NonsClip");
    }

    let hide_after = std::mem::take(&mut app.pending_hide);

    let focused = ui.window_focused();
    // 先于搜索框等控件读取按键：Enter / 方向键始终用于列表操作。
    if focused && app.edit.is_none() && !app.menu_open {
        keyboard(app, ui, &mut actions);
    }

    app.menu_open = false;
    ui.column().fill().children(|ui| {
        title_bar(app, ui, &mut actions);
        filter_bar(app, ui, &mut actions);
        ui.separator();
        body(app, ui, &mut actions);
    });

    edit_dialog(app, ui);

    if hide_after || actions.hide {
        ui.hide_window();
        app.was_focused = false;
    }
    if actions.settings {
        app.settings_was_open = true;
        ui.open_window(cpui::Window::named("settings"), app.settings_options());
    }

    if focused {
        app.was_focused = true;
    } else if app.was_focused {
        if app.settings.hide_on_blur
            && !app.window_pinned
            && app.edit.is_none()
            && !app.menu_open
            && app.dock.is_none()
        {
            ui.hide_window();
            app.was_focused = false;
        } else if app.edit.is_none() && !app.menu_open {
            app.was_focused = false;
        }
    }

    // 应用动作
    if let Some(id) = actions.select {
        app.selected_id = Some(id);
    }
    if let Some(id) = actions.copy {
        app.copy_only(id);
    }
    if let Some(id) = actions.paste {
        app.paste_entry(id);
    }
    if let Some(id) = actions.pin {
        app.toggle_pin(id);
    }
    if let Some(id) = actions.queue {
        app.queue_toggle(id);
    }
    if let Some(id) = actions.edit {
        app.open_edit(id);
    }
    if let Some(id) = actions.delete {
        app.delete_entry(id);
    }
    if actions.clear_tag {
        app.tag_filter = None;
    }
    if app.pending_hide {
        app.pending_hide = false;
        ui.hide_window();
        app.was_focused = false;
    }
}

fn keyboard(app: &mut NonsClip, ui: &mut Ui<'_>, actions: &mut Actions) {
    let visible = app.visible_ids();
    let current = app
        .selected_id
        .and_then(|id| visible.iter().position(|&v| v == id))
        .unwrap_or(0);
    let len = visible.len();

    if ui.take_key(Key::Escape) {
        if app.query.is_empty() {
            actions.hide = true;
        } else {
            app.query.clear();
        }
    }
    if len > 0 {
        if ui.take_key(Key::Down) && current + 1 < len {
            actions.select = Some(visible[current + 1]);
        }
        if ui.take_key(Key::Up) && current > 0 {
            actions.select = Some(visible[current - 1]);
        }
        let selected = visible.get(current).copied();
        let ctrl_enter = ui.shortcut_pressed(Shortcut::new(Key::Enter).ctrl());
        if let Some(id) = selected {
            if ctrl_enter {
                actions.copy = Some(id);
            } else if ui.take_key(Key::Enter) {
                actions.paste = Some(id);
            }
            if !app.search_focused && ui.take_key(Key::Delete) {
                actions.delete = Some(id);
            }
        }
    }
    if ui.shortcut_pressed(Shortcut::new('p').ctrl())
        && let Some(id) = visible.get(current).copied()
    {
        actions.pin = Some(id);
    }
    if ui.shortcut_pressed(Shortcut::new('q').ctrl())
        && let Some(id) = visible.get(current).copied()
    {
        actions.queue = Some(id);
    }
    if ui.shortcut_pressed(Shortcut::new('e').ctrl())
        && let Some(id) = visible.get(current).copied()
    {
        actions.edit = Some(id);
    }
    if ui.shortcut_pressed(Shortcut::new('o').ctrl()) {
        actions.settings = true;
    }
}

fn title_bar(app: &mut NonsClip, ui: &mut Ui<'_>, actions: &mut Actions) {
    let pinned = app.window_pinned;
    let focus = std::mem::take(&mut app.focus_search);
    let t = ui.theme();
    ui.row()
        .w_fill()
        .px(16)
        .py(6)
        .gap(8)
        .items_center()
        .drag_window()
        .children(|ui| {
            let search = cpui::Style::row()
                .w_fill()
                .h(38.0)
                .px(10.0)
                .gap(8.0)
                .items_center()
                .bg(t.muted)
                .rounded(10.0);
            ui.container(search)
                .focus_within(|s| s.ring(2.0, t.ring))
                .children(|ui| {
                    let resp = {
                        let input = ui
                            .text_input(&mut app.query)
                            .unframed()
                            .w_fill()
                            .icon(IconName::Search)
                            .placeholder("搜索剪贴板历史…")
                            .clearable();
                        input.response()
                    };
                    if focus {
                        ui.focus(&resp);
                    }
                    app.search_focused = resp.focused();
                });
            if ui
                .button("固定窗口")
                .icon(IconName::Pin)
                .icon_only()
                .when(pinned, |b| b.link())
                .when(!pinned, |b| b.ghost())
                .tooltip(if pinned {
                    "取消固定窗口"
                } else {
                    "固定窗口（失焦不隐藏）"
                })
                .clicked()
            {
                app.window_pinned = !app.window_pinned;
            }
            if ui
                .button("设置")
                .icon(IconName::Gear)
                .icon_only()
                .ghost()
                .tooltip("设置 (Ctrl+O)")
                .clicked()
            {
                actions.settings = true;
            }
            if ui
                .button("关闭")
                .icon(IconName::Close)
                .icon_only()
                .ghost()
                .tooltip("关闭 (Esc)")
                .clicked()
            {
                actions.hide = true;
            }
        });
}

fn filter_bar(app: &mut NonsClip, ui: &mut Ui<'_>, actions: &mut Actions) {
    let tags = app.all_tags();
    let tabs: Vec<(Filter, &str)> = Filter::ALL
        .iter()
        .map(|filter| (*filter, filter.label()))
        .collect();
    ui.column().w_fill().px(16).pb(8).gap(8).children(|ui| {
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            ui.tabs(&mut app.filter, &tabs);
            ui.spacer();
            if !app.queue.is_empty() {
                ui.badge(format!("顺序粘贴队列 {}", app.queue.len()))
                    .primary();
            }
        });
        if let Some(active) = app.tag_filter.clone() {
            let color = app.tag_color(&active);
            ui.row().gap(6).items_center().children(|ui| {
                ui.text("标签筛选：").muted().text_sm();
                ui.row()
                    .px(8)
                    .py(2)
                    .rounded_full()
                    .bg(color.alpha(0.2))
                    .children(|ui| {
                        ui.text(&active).text_sm().text_color(color);
                    });
                if ui.button("清除").small().ghost().clicked() {
                    actions.clear_tag = true;
                }
            });
        } else if !tags.is_empty() {
            ui.flow().gap(6).children(|ui| {
                for tag in &tags {
                    let color = app.tag_color(tag);
                    let active = app.tag_filter.as_deref() == Some(tag.as_str());
                    if tag_chip(ui, tag, color, active).clicked() {
                        app.tag_filter = Some(tag.clone());
                    }
                }
            });
        }
    });
}

pub fn tag_chip(ui: &mut Ui<'_>, label: &str, color: Color, active: bool) -> cpui::Response {
    let bg = if active { color } else { color.alpha(0.16) };
    let fg = if active { Color::hex(0xffffff) } else { color };
    ui.row()
        .px(8)
        .py(2)
        .rounded_full()
        .bg(bg)
        .hover(move |s| s.bg(color.alpha(0.3)))
        .children_with_response(|ui| {
            ui.text(label).text_sm().text_color(fg);
        })
        .1
}

fn body(app: &mut NonsClip, ui: &mut Ui<'_>, actions: &mut Actions) {
    let visible = app.visible_ids();
    let selected_id = app
        .selected_id
        .filter(|id| visible.contains(id))
        .or_else(|| visible.first().copied());
    if selected_id != app.selected_id {
        app.selected_id = selected_id;
    }
    let scroll_to = app.scroll_to.take();
    let t = ui.theme();
    if visible.is_empty() {
        ui.column()
            .fill()
            .items_center()
            .justify_center()
            .gap(8.0)
            .children(|ui| {
                ui.icon(IconName::Clipboard)
                    .size(28.0)
                    .text_color(t.muted_foreground);
                ui.text("没有记录").font_semibold();
                ui.text("复制一些文本、图片、链接、视频或文件后，会出现在这里")
                    .muted()
                    .text_sm();
            });
        return;
    }

    let selected_bg = t.background.mix(t.accent, 0.09);
    let now = now_ms();
    let list = ui
        .list(visible.len())
        .estimated_row_height(96.0)
        .fill()
        .scrollbar(cpui::Scrollbar::Never)
        .row_key(|row| visible[row])
        .show(|ui, row| {
            let id = visible[row];
            let Some(entry) = app.entry(id).cloned() else {
                return;
            };
            let selected = selected_id == Some(id);
            let base = if selected {
                selected_bg
            } else {
                t.background
            };
            let mut pin_clicked = false;
            let mut delete_clicked = false;
            let style = ui
                .column()
                .w_fill()
                .mx(10)
                .my(2)
                .px(16)
                .py(14)
                .gap(10)
                .rounded(13.0)
                .bg(base)
                .hover(move |s| {
                    s.bg(if selected { selected_bg } else { t.surface })
                        .shadow(10, 2, t.shadow)
                });
            let (_, resp) = style.children_with_response(|ui| {
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    if selected {
                        ui.container(
                            cpui::Style::default()
                                .w(3.0)
                                .h(14.0)
                                .rounded(999.0)
                                .bg(t.accent),
                        )
                        .children(|_| {});
                    }
                    if !entry.source_app.is_empty() {
                        if let Some(icon) = app.app_icon_for(&entry.source_app).cloned() {
                            ui.image(&icon)
                                .size(16.0, 16.0)
                                .alt(format!("{} 图标", entry.source_app));
                        }
                        ui.text(&entry.source_app).text_sm().muted().truncate();
                    }
                    let kind_color = if selected {
                        t.accent
                    } else {
                        t.muted_foreground
                    };
                    ui.text(entry.kind.label())
                        .text_sm()
                        .font_medium()
                        .text_color(kind_color);
                    ui.spacer();
                    if ui
                        .button(if entry.is_pinned {
                            "取消固定"
                        } else {
                            "固定"
                        })
                        .icon(IconName::Pin)
                        .icon_only()
                        .small()
                        .when(entry.is_pinned, |b| b.link())
                        .when(!entry.is_pinned, |b| b.ghost())
                        .tooltip(if entry.is_pinned {
                            "取消固定"
                        } else {
                            "固定"
                        })
                        .clicked()
                    {
                        pin_clicked = true;
                    }
                    if ui
                        .button("删除")
                        .icon(IconName::Trash)
                        .icon_only()
                        .ghost()
                        .small()
                        .tooltip("删除")
                        .clicked()
                    {
                        delete_clicked = true;
                    }
                    ui.text(format_time(entry.created_at, now))
                        .muted()
                        .text_sm();
                });

                match entry.kind {
                    ContentKind::Text => {
                        ui.text(&entry.content).w_fill().line_clamp(3);
                    }
                    ContentKind::Link => {
                        ui.text(&entry.content)
                            .w_fill()
                            .line_clamp(3)
                            .text_color(t.accent);
                    }
                    ContentKind::Image => match app.bitmap_for(id).cloned() {
                        Some(bitmap) => {
                            let (w, h) = bitmap.size();
                            let max_width = (ui.window_size().0 - 72.0).clamp(120.0, 420.0);
                            let (width, height) = fit_preview(w, h, max_width, 220.0);
                            ui.container(
                                cpui::Style::default()
                                    .size(width, height)
                                    .rounded(12.0)
                                    .border(1, t.border)
                                    .overflow_hidden(),
                            )
                            .self_start()
                            .children(|ui| {
                                ui.image(&bitmap)
                                    .size(width, height)
                                    .alt(entry.preview.clone());
                            });
                            ui.text(format!("{w} × {h}")).muted().text_sm();
                        }
                        None => {
                            ui.text("图片文件丢失或无法解码").muted();
                        }
                    },
                    ContentKind::Video => match app.bitmap_for(id).cloned() {
                        Some(bitmap) => {
                            let (w, h) = bitmap.size();
                            let max_width = (ui.window_size().0 - 72.0).clamp(120.0, 420.0);
                            let (width, height) = fit_preview(w, h, max_width, 220.0);
                            ui.container(
                                cpui::Style::default()
                                    .size(width, height)
                                    .rounded(12.0)
                                    .border(1, t.border)
                                    .overflow_hidden(),
                            )
                            .self_start()
                            .children(|ui| {
                                ui.image(&bitmap)
                                    .size(width, height)
                                    .alt(entry.preview.clone());
                            });
                            ui.text(&entry.preview)
                                .muted()
                                .text_sm()
                                .truncate()
                                .w_fill();
                        }
                        None => {
                            ui.text(&entry.preview).w_fill().truncate();
                            ui.text("无法提取视频首帧").muted().text_sm();
                        }
                    },
                    ContentKind::Files => {
                        let paths: Vec<String> =
                            serde_json::from_str(&entry.content).unwrap_or_default();
                        for path in &paths {
                            ui.text(path).mono().text_sm().w_fill();
                        }
                    }
                }

                if !entry.tags.is_empty() {
                    ui.flow().gap(6).children(|ui| {
                        for tag in &entry.tags {
                            let color = app.tag_color(tag);
                            ui.row()
                                .px(8)
                                .py(2)
                                .rounded_full()
                                .bg(color.alpha(0.16))
                                .children(|ui| {
                                    ui.text(format!("#{tag}")).text_sm().text_color(color);
                                });
                        }
                    });
                }
                if !entry.note.is_empty() {
                    ui.row().w_fill().gap(6).children(|ui| {
                        ui.icon(IconName::Edit)
                            .size(13.0)
                            .text_color(t.muted_foreground);
                        ui.text(&entry.note).text_sm().w_fill();
                    });
                }
            });
            if pin_clicked {
                actions.pin = Some(id);
            }
            if delete_clicked {
                actions.delete = Some(id);
            }
            if resp.secondary_clicked() {
                actions.select = Some(id);
            }
            if !pin_clicked && !delete_clicked && resp.clicked() {
                actions.select = Some(id);
                actions.paste = Some(id);
            }
            let menu = ui.context_menu(&resp).children(|ui| {
                if ui.menu_item("粘贴").clicked() {
                    actions.paste = Some(id);
                }
                if ui.menu_item("仅复制").clicked() {
                    actions.copy = Some(id);
                }
                ui.menu_separator();
                if ui
                    .menu_item(if entry.is_pinned {
                        "取消固定"
                    } else {
                        "固定"
                    })
                    .clicked()
                {
                    actions.pin = Some(id);
                }
                if ui
                    .menu_item(if app.queue.contains(&id) {
                        "移出顺序粘贴队列"
                    } else {
                        "加入顺序粘贴队列"
                    })
                    .clicked()
                {
                    actions.queue = Some(id);
                }
                ui.menu_separator();
                if ui.menu_item("编辑备注与标签…").clicked() {
                    actions.edit = Some(id);
                }
                if ui.menu_item("删除").danger().clicked() {
                    actions.delete = Some(id);
                }
            });
            if menu.is_some() {
                app.menu_open = true;
            }
        });
    if let Some(id) = scroll_to
        && let Some(index) = visible.iter().position(|&v| v == id)
    {
        ui.scroll_to_row(&list, index);
    }
}

fn fit_preview(width: u32, height: u32, max_width: f32, max_height: f32) -> (f32, f32) {
    if width == 0 || height == 0 {
        return (0.0, 0.0);
    }
    let (width, height) = (width as f32, height as f32);
    let scale = (max_width / width).min(max_height / height).min(1.0);
    (width * scale, height * scale)
}

fn edit_dialog(app: &mut NonsClip, ui: &mut Ui<'_>) {
    if app.edit.is_none() {
        return;
    }
    ui.open_dialog("edit");
    let mut save = false;
    let mut cancel = false;
    let mut remove_tag: Option<usize> = None;
    let mut add_tag = false;
    let t = ui.theme();

    ui.dialog("edit")
        .title("编辑备注与标签")
        .children(|ui| {
            let Some(edit) = app.edit.as_mut() else {
                return;
            };
            ui.text("备注").muted().text_sm();
            ui.textarea(&mut edit.note)
                .placeholder("写点备注…")
                .h(110)
                .w_fill();
            ui.text("标签").muted().text_sm();
            if edit.tags.is_empty() {
                ui.text("还没有标签").muted().text_sm();
            } else {
                ui.flow().gap(6).children(|ui| {
                    for (index, tag) in edit.tags.iter().enumerate() {
                        if ui
                            .button(format!("{tag} ×"))
                            .small()
                            .outline()
                            .clicked()
                        {
                            remove_tag = Some(index);
                        }
                    }
                });
            }
            ui.row().w_fill().gap(6).children(|ui| {
                let submitted = {
                    let input = ui
                        .text_input(&mut edit.tag_input)
                        .placeholder("输入新标签，回车添加")
                        .w_fill();
                    input.submitted()
                };
                if ui.button("添加").small().clicked() || submitted {
                    add_tag = true;
                }
            });
            ui.separator();
            ui.row().w_fill().gap(8).justify_end().children(|ui| {
                if ui.button("取消").clicked() {
                    cancel = true;
                }
                if ui.button("保存").primary().clicked() {
                    save = true;
                }
            });
        });
    let _ = t;

    if let Some(index) = remove_tag
        && let Some(edit) = app.edit.as_mut()
    {
        edit.tags.remove(index);
    }
    if add_tag
        && let Some(edit) = app.edit.as_mut()
    {
        let name = edit.tag_input.trim().trim_start_matches('#').to_string();
        if !name.is_empty() && !edit.tags.contains(&name) {
            edit.tags.push(name);
        }
        edit.tag_input.clear();
    }
    if save {
        app.save_edit();
        ui.close_dialog("edit");
    } else if cancel || ui.dialog_dismissed("edit") {
        app.edit = None;
        ui.close_dialog("edit");
    }
}

/// 贴边收起：返回 true 表示当前处于收起状态（只画一条细条，不画完整界面）。
fn edge_dock(app: &mut NonsClip, ui: &mut Ui<'_>) -> bool {
    if !app.settings.edge_docking {
        if let Some(dock) = app.dock.take() {
            ui.set_window_size(dock.expanded_w, dock.expanded_h);
            ui.set_window_position(dock.expanded_x, dock.y);
        }
        app.dragging = false;
        app.drag_last = None;
        return false;
    }
    let Some(pos) = ui.window_position() else {
        return false;
    };
    let (sw, sh) = ui.window_size();
    let scale = ui.scale_factor().max(0.1);
    let (wx, wy, ww, wh) = work_area_logical(ui);

    // 热键在收起状态下按下：直接展开
    if std::mem::take(&mut app.expand_dock)
        && let Some(mut dock) = app.dock.clone()
        && dock.collapsed
    {
        dock.collapsed = false;
        dock.armed = false;
        dock.last_inside = Some(Instant::now());
        let x = if dock.edge_left {
            wx
        } else {
            (wx + ww - dock.expanded_w).max(wx)
        };
        dock.expanded_x = x;
        let y = dock.y.clamp(wy, (wy + wh - dock.expanded_h).max(wy));
        ui.set_window_size(dock.expanded_w, dock.expanded_h);
        ui.set_window_position(x, y);
        app.dock = Some(dock);
    }

    // 拖动检测
    let down = ui.input().down;
    if down {
        if app
            .drag_last
            .is_some_and(|(x, y)| (x - pos.0).abs() > 0.5 || (y - pos.1).abs() > 0.5)
        {
            app.dragging = true;
        }
        app.drag_last = Some(pos);
    } else if app.dragging {
        app.dragging = false;
        app.drag_last = None;
        let near_left = pos.0 <= wx + 16.0;
        let near_right = pos.0 + sw >= wx + ww - 16.0;
        if near_left || near_right {
            let edge_left = if near_left && near_right {
                pos.0 + sw / 2.0 < wx + ww / 2.0
            } else {
                near_left
            };
            let strip_x = if edge_left { wx } else { wx + ww - DOCK_W };
            let y = pos.1.clamp(wy, (wy + wh - DOCK_H).max(wy));
            app.dock = Some(DockState {
                edge_left,
                x: strip_x,
                y,
                expanded_x: pos.0,
                expanded_w: sw.max(crate::app::MAIN_W),
                expanded_h: sh.max(crate::app::MAIN_H),
                collapsed: true,
                armed: false,
                last_inside: None,
            });
            ui.set_window_size(DOCK_W, DOCK_H);
            ui.set_window_position(strip_x, y);
        } else {
            app.dock = None;
        }
    } else {
        app.drag_last = None;
    }

    let Some(dock) = app.dock.clone() else {
        return false;
    };

    // 光标（逻辑像素）
    let (cx, cy) = platform::cursor_pos();
    let (cx, cy) = (cx / scale, cy / scale);

    if dock.collapsed {
        let over = cx >= dock.x - 1.0
            && cx <= dock.x + DOCK_W + 1.0
            && cy >= dock.y - 2.0
            && cy <= dock.y + DOCK_H + 2.0;
        if !dock.armed {
            // 收起后光标还在细条上（刚拖到边缘），等光标离开后才武装展开。
            if !over {
                let mut dock = dock;
                dock.armed = true;
                app.dock = Some(dock);
            }
        } else if over {
            let mut dock = dock;
            dock.collapsed = false;
            dock.armed = false;
            dock.last_inside = Some(Instant::now());
            let x = if dock.edge_left {
                wx
            } else {
                (wx + ww - dock.expanded_w).max(wx)
            };
            let y = dock.y.clamp(wy, (wy + wh - dock.expanded_h).max(wy));
            ui.set_window_size(dock.expanded_w, dock.expanded_h);
            ui.set_window_position(x, y);
            app.dock = Some(dock);
            return false;
        }
        // 画收起状态的细条
        let t = ui.theme();
        ui.column()
            .fill()
            .items_center()
            .justify_center()
            .bg(t.accent)
            .children(|ui| {
                ui.icon(IconName::Clipboard).size(4.0).text_color(t.accent_foreground);
            });
        return true;
    }

    // 展开状态：光标离开一段时间后重新收起
    let inside = cx >= pos.0 && cx <= pos.0 + sw && cy >= pos.1 && cy <= pos.1 + sh;
    let mut dock = dock;
    if inside {
        dock.last_inside = Some(Instant::now());
    } else if dock
        .last_inside
        .is_some_and(|at| at.elapsed() > Duration::from_millis(700))
    {
        dock.collapsed = true;
        dock.armed = false;
        dock.last_inside = None;
        ui.set_window_size(DOCK_W, DOCK_H);
        ui.set_window_position(dock.x, dock.y);
        app.dock = Some(dock);
        return true;
    }
    app.dock = Some(dock);
    false
}

fn work_area_logical(ui: &Ui<'_>) -> (f32, f32, f32, f32) {
    let scale = ui.scale_factor().max(0.1);
    let (cx, cy) = platform::cursor_pos();
    let (x, y, w, h) = platform::work_area(cx, cy);
    (x / scale, y / scale, w / scale, h / scale)
}

#[cfg(test)]
mod tests {
    use super::fit_preview;

    #[test]
    fn preview_size_preserves_aspect_ratio() {
        let (width, height) = fit_preview(1920, 1080, 420.0, 220.0);
        assert!((width / height - 16.0 / 9.0).abs() < 0.001);
        assert!(width <= 420.0 && height <= 220.0);

        let (width, height) = fit_preview(1080, 1920, 420.0, 220.0);
        assert!((width / height - 9.0 / 16.0).abs() < 0.001);
        assert!(width <= 420.0 && height <= 220.0);

        assert_eq!(fit_preview(100, 50, 420.0, 220.0), (100.0, 50.0));
    }
}
