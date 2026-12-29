use std::time::{Duration, Instant};

use cpui::{Color, IconName, Key, Shortcut, Ui};

use crate::app::{DOCK_H, DOCK_W, DockState, Filter, NonsClip};
use crate::model::{ContentKind, format_time, now_ms};
use crate::platform;
use crate::shell::hotkey;
use crate::ui::{Palette, apply_theme, palette, settings};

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
    open_settings: bool,
}

pub fn show(app: &mut NonsClip, ui: &mut Ui<'_>) {
    apply_theme(&app.settings, ui);
    if app.applied_always_on_top != app.settings.always_on_top {
        app.applied_always_on_top = app.settings.always_on_top;
        ui.set_always_on_top(app.settings.always_on_top);
    }

    // 过期 toast 自动清理
    if app
        .toast
        .as_ref()
        .is_some_and(|(_, at)| at.elapsed() > Duration::from_millis(2600))
    {
        app.toast = None;
    }

    if edge_dock(app, ui) {
        return;
    }
    if std::mem::take(&mut app.force_foreground) {
        platform::bring_to_front_by_title("NonsClip");
    }

    let hide_after = std::mem::take(&mut app.pending_hide);
    let mut actions = Actions::default();

    let focused = ui.window_focused();
    if focused && app.edit.is_none() && !app.menu_open {
        if app.settings_open {
            if ui.take_key(Key::Escape) {
                app.settings_open = false;
            }
        } else {
            keyboard(app, ui, &mut actions);
        }
    }

    app.menu_open = false;
    let p = palette(ui);

    ui.stack().fill().bg(p.bg).children(|ui| {
        if app.settings_open {
            if settings::show_page(app, ui, &p) {
                actions.hide = true;
            }
        } else {
            ui.row().fill().children(|ui| {
                if app.sidebar_open {
                    left_rail(app, ui, &p);
                    // 极细右分隔线
                    ui.container(cpui::Style::default().w(1.0).h_fill().bg(p.border))
                        .children(|_| {});
                }
                main_pane(app, ui, &p, &mut actions);
            });
        }

        if let Some((text, _)) = app.toast.clone() {
            toast_bar(ui, &p, &text);
        }
    });

    edit_dialog(app, ui);

    if hide_after || actions.hide {
        app.settings_open = false;
        ui.hide_window();
        app.was_focused = false;
    }
    if actions.open_settings {
        app.settings_open = true;
    }

    if focused {
        app.was_focused = true;
    } else if app.was_focused {
        if app.settings.hide_on_blur
            && !app.window_pinned
            && !app.settings_open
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
    if app.pending_hide {
        app.pending_hide = false;
        app.settings_open = false;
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
            app.scroll_to = actions.select;
        }
        if ui.take_key(Key::Up) && current > 0 {
            actions.select = Some(visible[current - 1]);
            app.scroll_to = actions.select;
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
        actions.open_settings = true;
    }
}

fn filter_icon(filter: Filter) -> IconName {
    match filter {
        Filter::All => IconName::List,
        Filter::Text => IconName::AlignLeft,
        Filter::Image => IconName::Image,
        Filter::Link => IconName::Link,
        Filter::Video => IconName::Video,
        Filter::Files => IconName::File,
    }
}

fn left_rail(app: &mut NonsClip, ui: &mut Ui<'_>, p: &Palette) {
    let tags = app.all_tags();
    let hotkey_label = format!("{} 唤出", hotkey::display(&app.settings.hotkey));

    ui.column()
        .w(176.0)
        .h_fill()
        .bg(p.rail)
        .px(10.0)
        .pt(9.0)
        .pb(10.0)
        .gap(10.0)
        .children(|ui| {
            // 品牌头部（可拖拽窗口）
            ui.row()
                .w_fill()
                .px(6.0)
                .pb(4.0)
                .gap(9.0)
                .items_center()
                .drag_window()
                .children(|ui| {
                    if let Some(logo) = app.app_logo.clone() {
                        ui.image(&logo)
                            .size(24.0, 24.0)
                            .alt("NonsClip 图标");
                    }
                    ui.column().gap(1.0).children(|ui| {
                        ui.text("NonsClip")
                            .text_size(14.0)
                            .font_semibold()
                            .text_color(p.text);
                        ui.text(&hotkey_label)
                            .text_size(11.0)
                            .text_color(p.text_muted);
                    });
                });

            // 分类导航
            ui.column().w_fill().gap(2.0).children(|ui| {
                ui.text("分类")
                    .mx(8.0)
                    .mb(2.0)
                    .text_size(10.5)
                    .font_semibold()
                    .text_color(p.text_muted);
                for filter in Filter::ALL {
                    let active =
                        app.filter == filter && !app.only_pinned && !app.only_queue;
                    let count = app.count_by_filter(filter);
                    if rail_nav_item(
                        ui,
                        p,
                        Some(filter_icon(filter)),
                        None,
                        filter.label(),
                        count,
                        active,
                    )
                    .clicked()
                    {
                        app.filter = filter;
                        app.only_pinned = false;
                        app.only_queue = false;
                    }
                }
            });

            // 快捷导航
            ui.column().w_fill().gap(2.0).children(|ui| {
                ui.text("快捷")
                    .mx(8.0)
                    .mb(2.0)
                    .text_size(10.5)
                    .font_semibold()
                    .text_color(p.text_muted);
                let pinned_count = app.pinned_count();
                if rail_nav_item(
                    ui,
                    p,
                    Some(IconName::Pin),
                    None,
                    "已固定",
                    pinned_count,
                    app.only_pinned,
                )
                .clicked()
                {
                    app.only_pinned = !app.only_pinned;
                    app.only_queue = false;
                    if app.only_pinned {
                        app.filter = Filter::All;
                    }
                }
                let queue_count = app.queue.len();
                if rail_nav_item(
                    ui,
                    p,
                    Some(IconName::ListOrdered),
                    None,
                    "顺序队列",
                    queue_count,
                    app.only_queue,
                )
                .clicked()
                {
                    app.only_queue = !app.only_queue;
                    app.only_pinned = false;
                    if app.only_queue {
                        app.filter = Filter::All;
                    }
                }
            });

            // 标签列表（纯中性灰圆点，取消花哨彩虹色）
            if !tags.is_empty() {
                ui.text("标签")
                    .mx(8.0)
                    .text_size(10.5)
                    .font_semibold()
                    .text_color(p.text_muted);
                ui.scroll()
                    .fill()
                    .w_fill()
                    .scrollbar(cpui::Scrollbar::Never)
                    .children(|ui| {
                        ui.column().w_fill().gap(2.0).children(|ui| {
                            for tag in &tags {
                                let active = app.tag_filter.as_deref() == Some(tag.as_str());
                                let count = app.tag_count(tag);
                                let dot = if active { p.accent } else { p.tag_dot };
                                if rail_nav_item(ui, p, None, Some(dot), tag, count, active)
                                    .clicked()
                                {
                                    app.tag_filter = if active { None } else { Some(tag.clone()) };
                                }
                            }
                        });
                    });
            } else {
                ui.spacer();
            }
        });
}

fn rail_nav_item(
    ui: &mut Ui<'_>,
    p: &Palette,
    icon: Option<IconName>,
    dot: Option<Color>,
    label: &str,
    count: usize,
    active: bool,
) -> cpui::Response {
    let bg = if active {
        p.accent_tint
    } else {
        Color::hex(0x000000).alpha(0.0)
    };
    let fg = if active { p.accent } else { p.text_secondary };
    let cnt_fg = if active { p.accent } else { p.text_muted };
    let hover_bg = if active { p.accent_tint } else { p.surface };

    ui.row()
        .w_fill()
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .rounded(7.0)
        .bg(bg)
        .hover(move |s| s.bg(hover_bg))
        .children_with_response(|ui| {
            if let Some(icon) = icon {
                ui.icon(icon).size(14.0).text_color(fg);
            } else if let Some(dot_color) = dot {
                ui.container(
                    cpui::Style::default()
                        .w(6.0)
                        .h(6.0)
                        .mx(4.0)
                        .rounded(999.0)
                        .bg(dot_color),
                )
                .children(|_| {});
            }
            ui.text(label)
                .w_fill()
                .truncate()
                .text_size(12.5)
                .when(active, |t| t.font_semibold())
                .when(!active, |t| t.font_medium())
                .text_color(fg);
            ui.text(format!("{count}"))
                .text_size(11.0)
                .text_color(cnt_fg);
        })
        .1
}

fn main_pane(app: &mut NonsClip, ui: &mut Ui<'_>, p: &Palette, actions: &mut Actions) {
    let visible = app.visible_ids();
    let selected_id = app
        .selected_id
        .filter(|id| visible.contains(id))
        .or_else(|| visible.first().copied());
    if selected_id != app.selected_id {
        app.selected_id = selected_id;
    }

    ui.column().fill().bg(p.bg).children(|ui| {
        top_bar(app, ui, p, actions);

        if !app.sidebar_open {
            category_bar(app, ui, p);
        }

        ui.container(
            cpui::Style::default()
                .w_fill()
                .h(1.0)
                .mx(14.0)
                .bg(p.border_subtle),
        )
        .children(|_| {});

        // 富内容单列流
        if visible.is_empty() {
            ui.column()
                .fill()
                .items_center()
                .justify_center()
                .gap(8.0)
                .children(|ui| {
                    ui.icon(IconName::Clipboard)
                        .size(28.0)
                        .text_color(p.text_muted);
                    ui.text("没有匹配的记录")
                        .font_semibold()
                        .text_color(p.text);
                    ui.text("复制文本、图片、链接、视频或文件后会出现在这里")
                        .text_size(12.5)
                        .text_color(p.text_muted);
                });
        } else {
            entry_stream(app, ui, p, &visible, selected_id, actions);
        }

        // 底部快捷键提示栏
        footer_bar(app, ui, p, visible.len());
    });
}

fn category_bar(app: &mut NonsClip, ui: &mut Ui<'_>, p: &Palette) {
    ui.row()
        .w_fill()
        .px(14.0)
        .pb(6.0)
        .gap(3.0)
        .items_center()
        .children(|ui| {
            for filter in Filter::ALL {
                let active = app.filter == filter && !app.only_pinned && !app.only_queue;
                let bg = if active {
                    p.accent_tint
                } else {
                    Color::hex(0x000000).alpha(0.0)
                };
                let fg = if active { p.accent } else { p.text_secondary };
                let hover_bg = if active { p.accent_tint } else { p.surface };
                let (_, resp) = ui
                    .row()
                    .h(24.0)
                    .px(9.0)
                    .items_center()
                    .rounded(6.0)
                    .bg(bg)
                    .hover(move |s| s.bg(hover_bg))
                    .children_with_response(|ui| {
                        ui.text(filter.label())
                            .text_size(12.0)
                            .when(active, |t| t.font_semibold())
                            .when(!active, |t| t.font_medium())
                            .text_color(fg);
                    });
                if resp.clicked() {
                    app.filter = filter;
                    app.only_pinned = false;
                    app.only_queue = false;
                }
            }
            ui.spacer();
            if app.only_pinned
                && filter_status_chip(ui, p, "已固定").clicked()
            {
                app.only_pinned = false;
            }
            if app.only_queue
                && filter_status_chip(ui, p, "顺序队列").clicked()
            {
                app.only_queue = false;
            }
            if let Some(tag) = app.tag_filter.clone()
                && filter_status_chip(ui, p, &format!("#{tag}")).clicked()
            {
                app.tag_filter = None;
            }
        });
}

fn filter_status_chip(ui: &mut Ui<'_>, p: &Palette, label: &str) -> cpui::Response {
    let hover_bg = p.accent_tint_strong;
    ui.row()
        .h(24.0)
        .px(8.0)
        .gap(4.0)
        .items_center()
        .rounded(999.0)
        .bg(p.accent_tint)
        .hover(move |s| s.bg(hover_bg))
        .children_with_response(|ui| {
            ui.text(label)
                .text_size(11.5)
                .font_medium()
                .text_color(p.accent);
            ui.icon(IconName::Close).size(11.0).text_color(p.accent);
        })
        .1
}

fn top_bar(app: &mut NonsClip, ui: &mut Ui<'_>, p: &Palette, actions: &mut Actions) {
    let pinned = app.window_pinned;
    let sidebar_open = app.sidebar_open;
    let focus = std::mem::take(&mut app.focus_search);
    let t = ui.theme();
    ui.row()
        .w_fill()
        .px(14.0)
        .pt(7.0)
        .pb(6.0)
        .gap(6.0)
        .items_center()
        .drag_window()
        .children(|ui| {
            if ui
                .button(if sidebar_open {
                    "收起面板"
                } else {
                    "展开面板"
                })
                .icon(if sidebar_open {
                    IconName::Sidebar
                } else {
                    IconName::SidebarCollapsed
                })
                .icon_only()
                .small()
                .ghost()
                .tooltip(if sidebar_open {
                    "收起左侧面板"
                } else {
                    "展开左侧面板"
                })
                .clicked()
            {
                app.sidebar_open = !app.sidebar_open;
            }
            let search = cpui::Style::row()
                .w_fill()
                .h(30.0)
                .px(9.0)
                .gap(6.0)
                .items_center()
                .bg(p.surface)
                .rounded(8.0);
            ui.container(search)
                .focus_within(|s| s.ring(2.0, t.ring))
                .children(|ui| {
                    let resp = ui
                        .text_input(&mut app.query)
                        .unframed()
                        .w_fill()
                        .icon(IconName::Search)
                        .placeholder("搜索剪贴板历史")
                        .clearable()
                        .response();
                    if focus && !app.settings_open {
                        ui.focus(&resp);
                    }
                    app.search_focused = resp.focused();
                });
            if ui
                .button("固定窗口")
                .icon(IconName::Pin)
                .icon_only()
                .small()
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
                .small()
                .ghost()
                .tooltip("设置 (Ctrl+O)")
                .clicked()
            {
                actions.open_settings = true;
            }
            if ui
                .button("关闭")
                .icon(IconName::Close)
                .icon_only()
                .small()
                .ghost()
                .tooltip("隐藏窗口 (Esc)")
                .clicked()
            {
                actions.hide = true;
            }
        });
}

fn source_badge(app: &mut NonsClip, ui: &mut Ui<'_>, p: &Palette, source_app: &str) {
    ui.row().gap(6.0).items_center().children(|ui| {
        if !source_app.is_empty() {
            if let Some(icon) = app.app_icon_for(source_app).cloned() {
                ui.image(&icon)
                    .size(16.0, 16.0)
                    .alt(format!("{source_app} 图标"));
            } else {
                ui.container(
                    cpui::Style::row()
                        .w(16.0)
                        .h(16.0)
                        .rounded(4.0)
                        .bg(p.surface)
                        .items_center()
                        .justify_center(),
                )
                .children(|ui| {
                    ui.icon(IconName::Clipboard)
                        .size(10.0)
                        .text_color(p.text_muted);
                });
            }
            ui.text(source_app)
                .text_size(12.0)
                .text_color(p.text_secondary)
                .truncate();
        } else {
            ui.text("未知来源")
                .text_size(12.0)
                .text_color(p.text_muted);
        }
    });
}

fn format_size(bytes: i64) -> String {
    if bytes <= 0 {
        String::new()
    } else if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", (bytes as f64 / 1024.0).round() as i64)
    } else {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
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

fn render_tags_and_note(
    ui: &mut Ui<'_>,
    p: &Palette,
    tags: &[String],
    note: &str,
    wrap_note: bool,
) {
    if tags.is_empty() && note.is_empty() {
        return;
    }
    ui.row().w_fill().gap(6.0).items_center().children(|ui| {
        for tag in tags {
            ui.container(
                cpui::Style::row()
                    .h(18.0)
                    .px(6.0)
                    .gap(4.0)
                    .rounded(999.0)
                    .bg(p.surface)
                    .items_center(),
            )
            .children(|ui| {
                ui.container(
                    cpui::Style::default()
                        .w(4.5)
                        .h(4.5)
                        .rounded(999.0)
                        .bg(p.tag_dot),
                )
                .children(|_| {});
                ui.text(tag)
                    .text_size(10.5)
                    .text_color(p.text_secondary);
            });
        }
        if !note.is_empty() {
            ui.row().gap(4.0).items_center().w_fill().children(|ui| {
                ui.icon(IconName::Edit)
                    .size(10.5)
                    .text_color(p.text_muted);
                let text = ui
                    .text(note)
                    .text_size(11.0)
                    .text_color(p.text_muted)
                    .w_fill();
                if wrap_note {
                    text.line_clamp(2);
                } else {
                    text.truncate();
                }
            });
        }
    });
}

fn entry_stream(
    app: &mut NonsClip,
    ui: &mut Ui<'_>,
    p: &Palette,
    ids: &[i64],
    selected_id: Option<i64>,
    actions: &mut Actions,
) {
    let scroll_to = app.scroll_to.take();
    let now = now_ms();

    let list = ui
        .list(ids.len())
        .estimated_row_height(84.0)
        .fill()
        .scrollbar(cpui::Scrollbar::Never)
        .row_key(|row| ids[row])
        .show(|ui, row| {
            let id = ids[row];
            let Some(entry) = app.entry(id).cloned() else {
                return;
            };
            let selected = selected_id == Some(id);
            let card_bg = if selected { p.accent_tint } else { p.card };
            let card_border = if selected {
                p.accent_border
            } else {
                p.border_subtle
            };
            let hover_bg = if selected { p.accent_tint } else { p.bg };
            let hover_border = if selected { p.accent_border } else { p.border };
            let queue_pos = app.queue.iter().position(|&q| q == id).map(|i| i + 1);
            let is_media = matches!(entry.kind, ContentKind::Image | ContentKind::Video);
            let mut copy_clicked = false;
            let mut pin_clicked = false;
            let mut delete_clicked = false;

            let (_, resp) = ui
                .row()
                .w_fill()
                .mx(12.0)
                .my(2.0)
                .rounded(9.0)
                .bg(card_bg)
                .border(1, card_border)
                .overflow_hidden()
                .hover(move |s| s.bg(hover_bg).border(1, hover_border))
                .children_with_response(|ui| {
                    // 选中态左侧 3px 蓝条标记
                    if selected {
                        ui.container(cpui::Style::default().w(3.0).h_fill().bg(p.accent))
                            .children(|_| {});
                    }

                    ui.column()
                        .w_fill()
                        .px(12.0)
                        .py(7.0)
                        .gap(5.0)
                        .children(|ui| {
                            // 卡片头部：来源应用图标 + 类型 + 固定/队列标记 + 操作/时间
                            ui.row()
                                .w_fill()
                                .gap(7.0)
                                .items_center()
                                .children(|ui| {
                                    source_badge(app, ui, p, &entry.source_app);
                                    ui.container(
                                        cpui::Style::row()
                                            .h(17.0)
                                            .px(5.0)
                                            .rounded(4.0)
                                            .bg(if selected {
                                                p.accent_tint_strong
                                            } else {
                                                p.surface
                                            })
                                            .items_center(),
                                    )
                                    .children(|ui| {
                                        ui.text(entry.kind.label())
                                            .text_size(10.0)
                                            .font_medium()
                                            .text_color(if selected {
                                                p.accent
                                            } else {
                                                p.text_muted
                                            });
                                    });
                                    if entry.is_pinned {
                                        ui.icon(IconName::Pin)
                                            .size(11.0)
                                            .text_color(p.accent);
                                    }
                                    if let Some(pos) = queue_pos {
                                        ui.container(
                                            cpui::Style::row()
                                                .h(15.0)
                                                .px(4.5)
                                                .rounded(999.0)
                                                .bg(p.accent)
                                                .items_center()
                                                .justify_center(),
                                        )
                                        .children(|ui| {
                                            ui.text(format!("{pos}"))
                                                .text_size(9.5)
                                                .font_semibold()
                                                .text_color(p.accent_fg);
                                        });
                                    }
                                    ui.spacer();
                                    if selected {
                                        if ui
                                            .button("仅复制")
                                            .icon(IconName::Copy)
                                            .icon_only()
                                            .small()
                                            .ghost()
                                            .tooltip("仅复制 (Ctrl+Enter)")
                                            .clicked()
                                        {
                                            copy_clicked = true;
                                        }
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
                                            .small()
                                            .ghost()
                                            .tooltip("删除")
                                            .clicked()
                                        {
                                            delete_clicked = true;
                                        }
                                    }
                                    ui.text(format_time(entry.created_at, now))
                                        .text_size(11.0)
                                        .text_color(p.text_muted);
                                });

                            // 高密度内容区：未选中紧凑扫视，选中适当多显示行
                            let mut has_inline_meta = false;
                            match entry.kind {
                                ContentKind::Text => {
                                    let lines = if selected { 4 } else { 2 };
                                    ui.text(&entry.content)
                                        .w_fill()
                                        .text_size(12.5)
                                        .text_color(p.text)
                                        .line_clamp(lines);
                                }
                                ContentKind::Link => {
                                    let lines = if selected { 2 } else { 1 };
                                    ui.text(&entry.content)
                                        .w_fill()
                                        .text_size(12.5)
                                        .text_color(p.accent)
                                        .line_clamp(lines);
                                }
                                ContentKind::Image => match app.bitmap_for(id).cloned() {
                                    Some(bitmap) => {
                                        has_inline_meta = true;
                                        let (w, h) = bitmap.size();
                                        let (width, height) = fit_preview(w, h, 220.0, 108.0);
                                        let size = format_size(entry.size_bytes);
                                        let spec = if size.is_empty() {
                                            format!("{w} × {h}")
                                        } else {
                                            format!("{w} × {h}  {size}")
                                        };
                                        ui.row()
                                            .w_fill()
                                            .gap(12.0)
                                            .items_start()
                                            .children(|ui| {
                                                ui.container(
                                                    cpui::Style::default()
                                                        .size(width, height)
                                                        .rounded(7.0)
                                                        .bg(p.bg)
                                                        .border(1, p.border)
                                                        .overflow_hidden(),
                                                )
                                                .children(|ui| {
                                                    ui.image(&bitmap)
                                                        .size(width, height)
                                                        .alt(entry.preview.clone());
                                                });
                                                ui.column()
                                                    .w_fill()
                                                    .gap(4.0)
                                                    .children(|ui| {
                                                        if !entry.preview.is_empty() {
                                                            ui.text(&entry.preview)
                                                                .w_fill()
                                                                .truncate()
                                                                .text_size(12.5)
                                                                .font_medium()
                                                                .text_color(p.text);
                                                        }
                                                        ui.text(spec)
                                                            .text_size(11.0)
                                                            .text_color(p.text_muted);
                                                        render_tags_and_note(
                                                            ui,
                                                            p,
                                                            &entry.tags,
                                                            &entry.note,
                                                            true,
                                                        );
                                                    });
                                            });
                                    }
                                    None => {
                                        ui.text("图片文件丢失或无法解码")
                                            .text_size(12.0)
                                            .text_color(p.text_muted);
                                    }
                                },
                                ContentKind::Video => match app.bitmap_for(id).cloned() {
                                    Some(bitmap) => {
                                        has_inline_meta = true;
                                        let (w, h) = bitmap.size();
                                        let (width, height) = fit_preview(w, h, 220.0, 108.0);
                                        ui.row()
                                            .w_fill()
                                            .gap(12.0)
                                            .items_start()
                                            .children(|ui| {
                                                ui.container(
                                                    cpui::Style::default()
                                                        .size(width, height)
                                                        .rounded(7.0)
                                                        .bg(p.bg)
                                                        .border(1, p.border)
                                                        .overflow_hidden(),
                                                )
                                                .children(|ui| {
                                                    ui.image(&bitmap)
                                                        .size(width, height)
                                                        .alt(entry.preview.clone());
                                                });
                                                ui.column()
                                                    .w_fill()
                                                    .gap(4.0)
                                                    .children(|ui| {
                                                        ui.text(&entry.preview)
                                                            .w_fill()
                                                            .truncate()
                                                            .text_size(12.5)
                                                            .font_medium()
                                                            .text_color(p.text);
                                                        ui.text(format!("{w} × {h}"))
                                                            .text_size(11.0)
                                                            .text_color(p.text_muted);
                                                        render_tags_and_note(
                                                            ui,
                                                            p,
                                                            &entry.tags,
                                                            &entry.note,
                                                            true,
                                                        );
                                                    });
                                            });
                                    }
                                    None => {
                                        ui.text(&entry.preview)
                                            .w_fill()
                                            .truncate()
                                            .text_size(12.5)
                                            .text_color(p.text);
                                        ui.text("无法提取视频首帧")
                                            .text_size(11.0)
                                            .text_color(p.text_muted);
                                    }
                                },
                                ContentKind::Files => {
                                    let paths: Vec<String> =
                                        serde_json::from_str(&entry.content).unwrap_or_default();
                                    let show_count = paths.len().min(if selected { 4 } else { 2 });
                                    ui.container(
                                        cpui::Style::column()
                                            .w_fill()
                                            .px(9.0)
                                            .py(5.0)
                                            .gap(2.0)
                                            .rounded(7.0)
                                            .bg(p.bg)
                                            .border(1, p.border_subtle),
                                    )
                                    .children(|ui| {
                                        for path in paths.iter().take(show_count) {
                                            let name = std::path::Path::new(path)
                                                .file_name()
                                                .and_then(|n| n.to_str())
                                                .filter(|n| !n.is_empty())
                                                .unwrap_or(path);
                                            ui.text(name)
                                                .text_size(12.0)
                                                .text_color(p.text)
                                                .w_fill()
                                                .truncate();
                                        }
                                        if paths.len() > show_count {
                                            ui.text(format!(
                                                "还有 {} 个文件",
                                                paths.len() - show_count
                                            ))
                                            .text_size(10.5)
                                            .text_color(p.text_muted);
                                        }
                                    });
                                }
                            }

                            // 非媒体卡片底部标签与备注
                            if !(is_media && has_inline_meta) {
                                render_tags_and_note(ui, p, &entry.tags, &entry.note, false);
                            }
                        });
                });

            if copy_clicked {
                actions.copy = Some(id);
            }
            if pin_clicked {
                actions.pin = Some(id);
            }
            if delete_clicked {
                actions.delete = Some(id);
            }
            if resp.secondary_clicked() {
                actions.select = Some(id);
            }
            if !copy_clicked && !pin_clicked && !delete_clicked && resp.clicked() {
                actions.select = Some(id);
                actions.paste = Some(id);
            }
            attach_context_menu(app, ui, &resp, id, entry.is_pinned, actions);
        });

    if let Some(id) = scroll_to
        && let Some(index) = ids.iter().position(|&v| v == id)
    {
        ui.scroll_to_row(&list, index);
    }
}

fn attach_context_menu(
    app: &mut NonsClip,
    ui: &mut Ui<'_>,
    resp: &cpui::Response,
    id: i64,
    is_pinned: bool,
    actions: &mut Actions,
) {
    let menu = ui.context_menu(resp).children(|ui| {
        if ui.menu_item("粘贴").clicked() {
            actions.paste = Some(id);
        }
        if ui.menu_item("仅复制").clicked() {
            actions.copy = Some(id);
        }
        ui.menu_separator();
        if ui
            .menu_item(if is_pinned { "取消固定" } else { "固定" })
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
        if ui.menu_item("编辑备注与标签").clicked() {
            actions.edit = Some(id);
        }
        if ui.menu_item("删除").danger().clicked() {
            actions.delete = Some(id);
        }
    });
    if menu.is_some() {
        app.menu_open = true;
    }
}

fn footer_bar(app: &NonsClip, ui: &mut Ui<'_>, p: &Palette, count: usize) {
    ui.container(
        cpui::Style::default()
            .w_fill()
            .h(1.0)
            .bg(p.border_subtle),
    )
    .children(|_| {});
    ui.row()
        .w_fill()
        .h(34.0)
        .px(18.0)
        .gap(12.0)
        .items_center()
        .bg(p.bg)
        .children(|ui| {
            hint_key(ui, p, "↑↓", "选择");
            hint_key(ui, p, "Enter", "粘贴");
            hint_key(ui, p, "Ctrl+Enter", "仅复制");
            hint_key(ui, p, "Ctrl+Q", "入队");
            hint_key(ui, p, "Esc", "关闭");
            ui.spacer();
            let summary = if app.queue.is_empty() {
                format!("共 {count} 条记录")
            } else {
                format!("顺序队列 {} 项", app.queue.len())
            };
            ui.text(summary).text_size(11.5).text_color(p.text_muted);
        });
}

fn hint_key(ui: &mut Ui<'_>, p: &Palette, key: &str, label: &str) {
    ui.row().gap(5.0).items_center().children(|ui| {
        ui.container(
            cpui::Style::row()
                .h(18.0)
                .px(5.0)
                .rounded(4.0)
                .bg(p.surface)
                .border(1, p.border)
                .items_center()
                .justify_center(),
        )
        .children(|ui| {
            ui.text(key).text_size(10.5).text_color(p.text_muted);
        });
        ui.text(label).text_size(11.5).text_color(p.text_muted);
    });
}

fn toast_bar(ui: &mut Ui<'_>, p: &Palette, text: &str) {
    let (ww, wh) = ui.window_size();
    let y = (wh - 76.0).max(16.0);
    ui.overlay(cpui::Place::At(0.0, y))
        .w(ww)
        .items_center()
        .children(|ui| {
            ui.row().w_fill().justify_center().children(|ui| {
                ui.container(
                    cpui::Style::row()
                        .h(30.0)
                        .px(14.0)
                        .rounded(999.0)
                        .bg(p.text)
                        .items_center()
                        .shadow(16, 4, Color::hex(0x000000).alpha(0.22)),
                )
                .children(|ui| {
                    ui.text(text)
                        .text_size(12.0)
                        .font_medium()
                        .text_color(p.bg);
                });
            });
        });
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

    ui.dialog("edit")
        .title("编辑备注与标签")
        .children(|ui| {
            let Some(edit) = app.edit.as_mut() else {
                return;
            };
            ui.text("备注").muted().text_sm();
            ui.textarea(&mut edit.note)
                .placeholder("写点备注")
                .h(110)
                .w_fill();
            ui.text("标签").muted().text_sm();
            if edit.tags.is_empty() {
                ui.text("还没有标签").muted().text_sm();
            } else {
                ui.flow().gap(6).children(|ui| {
                    for (index, tag) in edit.tags.iter().enumerate() {
                        if ui.button(format!("{tag} ×")).small().outline().clicked() {
                            remove_tag = Some(index);
                        }
                    }
                });
            }
            ui.row().w_fill().gap(6).children(|ui| {
                let submitted = ui
                    .text_input(&mut edit.tag_input)
                    .placeholder("输入新标签，回车添加")
                    .w_fill()
                    .submitted();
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
        let t = ui.theme();
        ui.column()
            .fill()
            .items_center()
            .justify_center()
            .bg(t.accent)
            .children(|ui| {
                ui.icon(IconName::Clipboard)
                    .size(4.0)
                    .text_color(t.accent_foreground);
            });
        return true;
    }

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
