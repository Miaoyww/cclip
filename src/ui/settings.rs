//! 主窗口内嵌设置面板：对齐 Nons 播放器独立圆角卡片、左侧可滚动导航与关于页面。

use cpui::{Align, Color, IconName, Ui};

use crate::app::{NonsClip, SettingsTab};
use crate::model::data_dir;
use crate::platform;
use crate::shell::hotkey;
use crate::ui::Palette;
use crate::update::{UpdateStatus, VERSION};

const REPO_URL: &str = "https://github.com/NonsPlayer/NonsClip";
const DEFAULT_UPDATE_URL: &str = "https://api.github.com/repos/NonsPlayer/NonsClip/releases/latest";

pub fn show_overlay(app: &mut NonsClip, ui: &mut Ui<'_>, p: &Palette) {
    let before = app.settings.clone();
    let mut close = false;
    let mut toggle_win_v: Option<bool> = None;
    let mut refresh_explorer = false;
    let mut open_data_dir = false;
    let mut open_url: Option<&'static str> = None;
    let mut quit_app = false;
    let mut check_update = false;
    let mut download_update = false;
    let mut install_update = false;

    let mut clicked_inside = false;
    let (_, scrim_resp) = ui
        .container(
            cpui::Style::row()
                .fill()
                .bg(p.scrim)
                .items_center()
                .justify_center()
                .p(22.0),
        )
        .children_with_response(|ui| {
            let (_, dialog_resp) = ui
                .row()
                .fill()
                .rounded(12.0)
                .bg(p.bg)
                .border(1, p.border)
                .overflow_hidden()
                .shadow(28, 8, Color::hex(0x000000).alpha(0.24))
                .children_with_response(|ui| {
                    settings_rail(app, ui, p, &mut quit_app);
                    ui.container(cpui::Style::default().w(1.0).h_fill().bg(p.border))
                        .children(|_| {});
                    settings_content(
                        app,
                        ui,
                        p,
                        &mut close,
                        &mut toggle_win_v,
                        &mut refresh_explorer,
                        &mut open_data_dir,
                        &mut open_url,
                        &mut check_update,
                        &mut download_update,
                        &mut install_update,
                    );
                });
            if dialog_resp.clicked() || dialog_resp.hovered() {
                clicked_inside = true;
            }
        });
    if scrim_resp.clicked() && !clicked_inside {
        close = true;
    }

    if close {
        app.settings_open = false;
    }
    if let Some(enable) = toggle_win_v {
        app.apply_win_v_takeover(enable);
    } else if before != app.settings {
        app.apply_settings(&before);
    }
    if refresh_explorer {
        app.refresh_explorer_for_win_v();
    }
    if check_update && let Some(updater) = &app.updater {
        let url = if app.settings.update_url.trim().is_empty() {
            DEFAULT_UPDATE_URL
        } else {
            &app.settings.update_url
        };
        updater.check(url);
    }
    if download_update && let Some(updater) = &app.updater {
        updater.download();
    }
    if install_update && let Some(updater) = &app.updater {
        match updater.install() {
            Ok(()) => app.quit = true,
            Err(error) => app.toast(error),
        }
    }
    if open_data_dir {
        platform::shell_open(&data_dir().to_string_lossy());
    }
    if let Some(url) = open_url {
        platform::shell_open(url);
    }
    if quit_app {
        app.quit = true;
    }
}

fn settings_rail(app: &mut NonsClip, ui: &mut Ui<'_>, p: &Palette, quit_app: &mut bool) {
    let items: [(SettingsTab, &str, IconName); 5] = [
        (SettingsTab::General, "常规设置", IconName::Gear),
        (SettingsTab::Paste, "粘贴行为", IconName::Clipboard),
        (SettingsTab::Shortcuts, "快捷键设置", IconName::Keyboard),
        (SettingsTab::Capture, "采集与历史", IconName::Database),
        (SettingsTab::About, "关于", IconName::Info),
    ];

    ui.column()
        .w(204.0)
        .h_fill()
        .bg(p.rail)
        .children(|ui| {
            // 顶部标题与搜索
            ui.column()
                .w_fill()
                .px(16.0)
                .pt(18.0)
                .pb(12.0)
                .gap(4.0)
                .children(|ui| {
                    ui.row().gap(8.0).items_end().children(|ui| {
                        ui.text("设置")
                            .text_size(22.0)
                            .font_bold()
                            .text_color(p.text);
                        ui.text(format!("v{VERSION}"))
                            .mb(2.0)
                            .text_size(11.5)
                            .text_color(p.text_muted);
                    });
                    ui.text("个性化与系统集成")
                        .text_size(12.0)
                        .text_color(p.text_muted);
                    ui.container(
                        cpui::Style::row()
                            .w_fill()
                            .h(32.0)
                            .mt(8.0)
                            .px(9.0)
                            .gap(6.0)
                            .items_center()
                            .rounded(8.0)
                            .bg(p.bg)
                            .border(1, p.border),
                    )
                    .children(|ui| {
                        ui.text_input(&mut app.settings_search)
                            .unframed()
                            .w_fill()
                            .icon(IconName::Search)
                            .placeholder("搜索设置")
                            .clearable();
                    });
                });

            ui.container(
                cpui::Style::default()
                    .w_fill()
                    .h(1.0)
                    .mx(12.0)
                    .bg(p.border),
            )
            .children(|_| {});

            // 可滚动导航菜单（包含「关于」）
            ui.scroll()
                .fill()
                .w_fill()
                .scrollbar(cpui::Scrollbar::Never)
                .children(|ui| {
                    ui.column()
                        .w_fill()
                        .px(10.0)
                        .py(10.0)
                        .gap(3.0)
                        .children(|ui| {
                            for (tab, label, icon) in items {
                                let active = app.settings_tab == tab;
                                if nav_button(ui, p, icon, label, active).clicked() {
                                    app.settings_tab = tab;
                                    app.settings_search.clear();
                                }
                            }
                        });
                });

            ui.container(
                cpui::Style::default()
                    .w_fill()
                    .h(1.0)
                    .mx(12.0)
                    .bg(p.border),
            )
            .children(|_| {});

            // 底部退出操作
            ui.row().w_fill().p(10.0).children(|ui| {
                if quit_button(ui, p).clicked() {
                    *quit_app = true;
                }
            });
        });
}

fn nav_button(
    ui: &mut Ui<'_>,
    p: &Palette,
    icon: IconName,
    label: &str,
    active: bool,
) -> cpui::Response {
    let bg = if active {
        p.active_nav
    } else {
        Color::hex(0x000000).alpha(0.0)
    };
    let fg = if active { p.text } else { p.text_secondary };
    let hover_bg = if active { p.active_nav } else { p.surface };
    ui.row()
        .w_fill()
        .h(34.0)
        .px(10.0)
        .gap(10.0)
        .items_center()
        .rounded(8.0)
        .bg(bg)
        .hover(move |s| s.bg(hover_bg))
        .children_with_response(|ui| {
            ui.icon(icon).size(15.0).text_color(fg);
            ui.text(label)
                .text_size(13.0)
                .when(active, |t| t.font_semibold())
                .when(!active, |t| t.font_medium())
                .text_color(fg);
        })
        .1
}

fn quit_button(ui: &mut Ui<'_>, p: &Palette) -> cpui::Response {
    let hover_bg = p.danger.alpha(0.12);
    ui.row()
        .w_fill()
        .h(32.0)
        .gap(6.0)
        .items_center()
        .justify_center()
        .rounded(8.0)
        .bg(p.bg)
        .border(1, p.border)
        .hover(move |s| s.bg(hover_bg))
        .children_with_response(|ui| {
            ui.icon(IconName::Power)
                .size(13.0)
                .text_color(p.text_secondary);
            ui.text("退出")
                .text_size(12.5)
                .font_medium()
                .text_color(p.text_secondary);
        })
        .1
}

#[allow(clippy::too_many_arguments)]
fn settings_content(
    app: &mut NonsClip,
    ui: &mut Ui<'_>,
    p: &Palette,
    close: &mut bool,
    toggle_win_v: &mut Option<bool>,
    refresh_explorer: &mut bool,
    open_data_dir: &mut bool,
    open_url: &mut Option<&'static str>,
    check_update: &mut bool,
    download_update: &mut bool,
    install_update: &mut bool,
) {
    ui.column().fill().bg(p.bg).children(|ui| {
        ui.row()
            .w_fill()
            .px(24.0)
            .pt(14.0)
            .items_center()
            .children(|ui| {
                ui.spacer();
                if ui
                    .button("关闭")
                    .icon(IconName::Close)
                    .icon_only()
                    .ghost()
                    .small()
                    .tooltip("关闭设置 (Esc)")
                    .clicked()
                {
                    *close = true;
                }
            });

        ui.scroll()
            .fill()
            .w_fill()
            .scrollbar(cpui::Scrollbar::Never)
            .children(|ui| {
                let query = app.settings_search.trim().to_lowercase();
                ui.column()
                    .w_fill()
                    .px(32.0)
                    .pt(2.0)
                    .pb(32.0)
                    .gap(22.0)
                    .children(|ui| {
                        if !query.is_empty() {
                            general_page(app, ui, p, &query);
                            paste_page(app, ui, p, &query);
                            shortcuts_page(app, ui, p, toggle_win_v, refresh_explorer, &query);
                            capture_page(app, ui, p, &query);
                        } else {
                            match app.settings_tab {
                                SettingsTab::General => general_page(app, ui, p, ""),
                                SettingsTab::Paste => paste_page(app, ui, p, ""),
                                SettingsTab::Shortcuts => {
                                    shortcuts_page(app, ui, p, toggle_win_v, refresh_explorer, "")
                                }
                                SettingsTab::Capture => capture_page(app, ui, p, ""),
                                SettingsTab::About => about_page(
                                    app,
                                    ui,
                                    p,
                                    open_data_dir,
                                    open_url,
                                    check_update,
                                    download_update,
                                    install_update,
                                ),
                            }
                        }
                    });
            });
    });
}

fn page_header(ui: &mut Ui<'_>, p: &Palette, title: &str, desc: &str) {
    ui.column().w_fill().gap(4.0).children(|ui| {
        ui.text(title)
            .text_size(20.0)
            .font_bold()
            .text_color(p.text);
        ui.text(desc).text_size(13.0).text_color(p.text_muted);
    });
}

fn section_heading(ui: &mut Ui<'_>, p: &Palette, title: &str) {
    ui.text(title)
        .text_size(14.5)
        .font_semibold()
        .text_color(p.text);
}

fn setting_card(
    ui: &mut Ui<'_>,
    p: &Palette,
    title: &str,
    hint: &str,
    badge: Option<(&str, bool)>,
    control: impl FnOnce(&mut Ui<'_>),
) {
    ui.row()
        .w_fill()
        .px(18.0)
        .py(14.0)
        .gap(16.0)
        .items_center()
        .rounded(10.0)
        .bg(p.card)
        .children(|ui| {
            ui.column().w_fill().gap(3.0).children(|ui| {
                ui.row().gap(8.0).items_center().children(|ui| {
                    ui.text(title)
                        .text_size(13.5)
                        .font_semibold()
                        .text_color(p.text);
                    if let Some((text, active)) = badge {
                        ui.container(
                            cpui::Style::row()
                                .h(20.0)
                                .px(8.0)
                                .rounded(999.0)
                                .bg(if active { p.accent_tint } else { p.surface })
                                .items_center(),
                        )
                        .children(|ui| {
                            ui.text(text)
                                .text_size(11.0)
                                .font_medium()
                                .text_color(if active { p.accent } else { p.text_muted });
                        });
                    }
                });
                if !hint.is_empty() {
                    ui.text(hint).text_size(12.0).text_color(p.text_muted);
                }
            });
            control(ui);
        });
}

fn mono_switch(ui: &mut Ui<'_>, p: &Palette, value: &mut bool) -> bool {
    let on = *value;
    let bg = if on { p.switch_on } else { p.switch_off };
    let (_, resp) = ui
        .container(
            cpui::Style::row()
                .w(34.0)
                .h(19.0)
                .p(2.5)
                .rounded(999.0)
                .bg(bg)
                .items_center()
                .when(on, |s| s.justify_end()),
        )
        .children_with_response(|ui| {
            ui.container(
                cpui::Style::default()
                    .w(14.0)
                    .h(14.0)
                    .rounded(999.0)
                    .bg(p.switch_thumb),
            )
            .children(|_| {});
        });
    if resp.clicked() {
        *value = !*value;
        true
    } else {
        false
    }
}

fn switch_card(ui: &mut Ui<'_>, p: &Palette, value: &mut bool, title: &str, hint: &str) {
    setting_card(ui, p, title, hint, None, |ui| {
        mono_switch(ui, p, value);
    });
}

fn matches_query(query: &str, title: &str, hint: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    title.to_lowercase().contains(query) || hint.to_lowercase().contains(query)
}

fn kbd_group(ui: &mut Ui<'_>, p: &Palette, text: &str) {
    ui.row().gap(4.0).items_center().children(|ui| {
        for part in text.split('+') {
            ui.container(
                cpui::Style::row()
                    .h(22.0)
                    .px(7.0)
                    .rounded(5.0)
                    .bg(p.surface)
                    .border(1, p.border)
                    .items_center()
                    .justify_center(),
            )
            .children(|ui| {
                ui.text(part.trim())
                    .text_size(11.0)
                    .font_medium()
                    .text_color(p.text_secondary);
            });
        }
    });
}

fn general_page(app: &mut NonsClip, ui: &mut Ui<'_>, p: &Palette, query: &str) {
    if query.is_empty() {
        page_header(ui, p, "常规", "调整外观主题、窗口行为与开机启动。");
    }

    // 外观放在常规设置最上面
    ui.column().w_fill().gap(10.0).children(|ui| {
        if query.is_empty() {
            section_heading(ui, p, "外观");
        }
        if matches_query(query, "主题模式 外观", "跟随系统 浅色 深色") {
            setting_card(
                ui,
                p,
                "主题模式",
                "跟随系统或手动指定浅色与深色外观。",
                None,
                |ui| {
                    ui.segmented(&mut app.settings.theme)
                        .small()
                        .children(|group| {
                            group.item("system".to_string(), "跟随系统");
                            group.item("light".to_string(), "浅色");
                            group.item("dark".to_string(), "深色");
                        });
                },
            );
        }
    });

    ui.column().w_fill().gap(10.0).children(|ui| {
        if query.is_empty() {
            section_heading(ui, p, "窗口与启动");
        }
        if matches_query(query, "失去焦点时自动隐藏", "主窗口临时固定") {
            switch_card(
                ui,
                p,
                &mut app.settings.hide_on_blur,
                "失去焦点时自动隐藏",
                "主窗口标题栏临时固定后，本次显示期间失焦不会隐藏。",
            );
        }
        if matches_query(query, "主窗口始终置顶", "") {
            switch_card(
                ui,
                p,
                &mut app.settings.always_on_top,
                "主窗口始终置顶",
                "呼出剪贴板面板时保持在其他窗口上方。",
            );
        }
        if matches_query(query, "贴边收起", "屏幕边缘") {
            switch_card(
                ui,
                p,
                &mut app.settings.edge_docking,
                "贴边收起",
                "拖到屏幕左右边缘收成细条，鼠标移上去展开。",
            );
        }
        if matches_query(query, "开机自启", "") {
            switch_card(
                ui,
                p,
                &mut app.settings.autostart,
                "开机自启",
                "登录 Windows 后自动在后台启动 NonsClip。",
            );
        }
        if matches_query(query, "静默启动", "隐藏到托盘") {
            switch_card(
                ui,
                p,
                &mut app.settings.start_hidden,
                "静默启动",
                "启动时隐藏到系统托盘，不主动弹出主窗口。",
            );
        }
    });
}

fn paste_page(app: &mut NonsClip, ui: &mut Ui<'_>, p: &Palette, query: &str) {
    if query.is_empty() {
        page_header(ui, p, "粘贴行为", "自定义选择记录与粘贴后的列表变化。");
    }
    ui.column().w_fill().gap(10.0).children(|ui| {
        if matches_query(query, "选择后直接粘贴", "Ctrl+V") {
            switch_card(
                ui,
                p,
                &mut app.settings.paste_on_select,
                "选择后直接粘贴",
                "回车或单击记录后自动模拟 Ctrl+V 粘贴到上一个窗口。",
            );
        }
        if matches_query(query, "粘贴后移到最前", "") {
            switch_card(
                ui,
                p,
                &mut app.settings.move_to_top_on_paste,
                "粘贴后移到最前",
                "将刚使用过的记录移回历史列表顶部。",
            );
        }
        if matches_query(query, "粘贴后删除", "固定项") {
            switch_card(
                ui,
                p,
                &mut app.settings.delete_after_paste,
                "粘贴后删除",
                "粘贴后自动移除该条目（固定项除外）。",
            );
        }
    });
}

fn shortcuts_page(
    app: &mut NonsClip,
    ui: &mut Ui<'_>,
    p: &Palette,
    toggle_win_v: &mut Option<bool>,
    refresh_explorer: &mut bool,
    query: &str,
) {
    if query.is_empty() {
        page_header(ui, p, "快捷键设置", "接管系统 Win+V 入口，配置全局与顺序粘贴热键。");
    }
    let taken_over = platform::is_win_v_taken_over();
    let main_err = app.shell.as_ref().and_then(|s| s.main_hotkey_error());

    ui.column().w_fill().gap(10.0).children(|ui| {
        if query.is_empty() {
            section_heading(ui, p, "系统剪贴板接管");
        }
        if matches_query(query, "接管系统 Win+V", "DisabledHotkeys 禁用") {
            let mut flag = taken_over;
            setting_card(
                ui,
                p,
                "接管系统 Win+V",
                "禁用 Windows 自带剪贴板历史（写入 HKCU 注册表，无需管理员权限）。关闭时自动恢复系统默认。",
                Some(if taken_over {
                    ("已接管", true)
                } else {
                    ("未接管", false)
                }),
                |ui| {
                    if mono_switch(ui, p, &mut flag) {
                        *toggle_win_v = Some(flag);
                    }
                },
            );
        }
        if matches_query(query, "呼出与隐藏主窗口", "热键 Win+V Alt+C") {
            let hint = if let Some(err) = &main_err {
                format!("当前热键注册失败：{err}。若为 Win+V，请开启接管并重启 Explorer。")
            } else {
                format!("当前：{}", hotkey::display(&app.settings.hotkey))
            };
            setting_card(ui, p, "呼出与隐藏主窗口", &hint, None, |ui| {
                ui.row().gap(8.0).items_center().children(|ui| {
                    ui.text_input(&mut app.settings.hotkey).w(120.0);
                    if taken_over && ui.button("重启 Explorer").small().outline().clicked() {
                        *refresh_explorer = true;
                    }
                });
            });
            if hotkey::parse(&app.settings.hotkey).is_none() {
                ui.text("格式无效：需要 Ctrl / Alt / Shift / Win 之一 + 按键")
                    .text_color(p.danger)
                    .text_size(12.0);
            }
        }
    });

    ui.column().w_fill().gap(10.0).children(|ui| {
        if query.is_empty() {
            section_heading(ui, p, "顺序粘贴");
        }
        if matches_query(query, "启用顺序粘贴热键", "Ctrl+Q") {
            switch_card(
                ui,
                p,
                &mut app.settings.sequential_mode,
                "启用顺序粘贴热键",
                "队列非空时按此热键逐条粘贴（主窗口 Ctrl+Q 加入队列）。",
            );
        }
        if app.settings.sequential_mode && matches_query(query, "顺序粘贴快捷键", "Alt+V") {
            setting_card(
                ui,
                p,
                "顺序粘贴快捷键",
                "默认 Alt+V，可在后台直接触发。",
                None,
                |ui| {
                    ui.text_input(&mut app.settings.sequential_hotkey).w(120.0);
                },
            );
        }
    });

    if query.is_empty() {
        ui.column().w_fill().gap(10.0).children(|ui| {
            section_heading(ui, p, "应用内快捷键");
            setting_card(ui, p, "粘贴所选条目", "主窗口内生效，固定不可更改。", None, |ui| {
                kbd_group(ui, p, "Enter");
            });
            setting_card(
                ui,
                p,
                "仅复制到剪贴板",
                "写入系统剪贴板但不自动发送粘贴。",
                None,
                |ui| {
                    kbd_group(ui, p, "Ctrl+Enter");
                },
            );
            setting_card(ui, p, "加入或移出队列", "切换顺序粘贴队列成员。", None, |ui| {
                kbd_group(ui, p, "Ctrl+Q");
            });
        });
    }
}

fn capture_page(app: &mut NonsClip, ui: &mut Ui<'_>, p: &Palette, query: &str) {
    if query.is_empty() {
        page_header(ui, p, "采集与历史", "控制记录内容类型、去重策略与历史上限。");
    }
    ui.column().w_fill().gap(10.0).children(|ui| {
        if query.is_empty() {
            section_heading(ui, p, "采集范围");
        }
        if matches_query(query, "采集图片", "PNG") {
            switch_card(
                ui,
                p,
                &mut app.settings.capture_images,
                "采集图片",
                "将剪贴板图片编码为 PNG 保存到本地数据目录。",
            );
        }
        if matches_query(query, "采集文件列表", "视频") {
            switch_card(
                ui,
                p,
                &mut app.settings.capture_files,
                "采集文件列表",
                "复制单个视频文件时自动提取首帧缩略图。",
            );
        }
    });
    ui.column().w_fill().gap(10.0).children(|ui| {
        if query.is_empty() {
            section_heading(ui, p, "存储与清理");
        }
        if matches_query(query, "自动去重", "重复内容") {
            switch_card(
                ui,
                p,
                &mut app.settings.deduplicate,
                "自动去重",
                "重复复制相同内容时只保留一条并移到最前。",
            );
        }
        if matches_query(query, "历史记录上限", "置顶记录") {
            setting_card(
                ui,
                p,
                "历史记录上限",
                "已固定（置顶）的记录不会被自动清理。",
                None,
                |ui| {
                    ui.row().gap(10.0).items_center().children(|ui| {
                        let mut max = app.settings.max_entries as u32;
                        if ui.slider(&mut max, 50..=2000).step(50).w(140).changed() {
                            app.settings.max_entries = max as usize;
                        }
                        ui.text(format!("{}", app.settings.max_entries))
                            .w(42.0)
                            .text_align(Align::End)
                            .text_size(12.5)
                            .text_color(p.text_secondary);
                    });
                },
            );
        }
    });
}

fn update_status_card(
    app: &NonsClip,
    ui: &mut Ui<'_>,
    p: &Palette,
    check: &mut bool,
    download: &mut bool,
    install: &mut bool,
) {
    let status = app.update_status();
    ui.column()
        .w_fill()
        .px(18.0)
        .py(14.0)
        .gap(10.0)
        .rounded(10.0)
        .bg(p.card)
        .children(|ui| {
            ui.row().w_fill().items_center().gap(12.0).children(|ui| {
                ui.column().w_fill().gap(3.0).children(|ui| {
                    ui.text("软件更新")
                        .text_size(13.5)
                        .font_semibold()
                        .text_color(p.text);
                    let subtitle = match &status {
                        UpdateStatus::Idle => format!("当前版本 v{VERSION}"),
                        UpdateStatus::Checking => "正在检查更新".into(),
                        UpdateStatus::UpToDate => format!("已是最新版本 v{VERSION}"),
                        UpdateStatus::Available { version, .. } => format!("发现新版本 v{version}"),
                        UpdateStatus::Downloading { version, .. } => format!("正在下载 v{version}"),
                        UpdateStatus::Ready { version, .. } => format!("v{version} 已下载，可以安装"),
                        UpdateStatus::Failed(err) => format!("更新失败：{err}"),
                    };
                    let color = if matches!(status, UpdateStatus::Failed(_)) {
                        p.danger
                    } else {
                        p.text_muted
                    };
                    ui.text(subtitle).text_size(12.0).text_color(color);
                });
                match &status {
                    UpdateStatus::Checking => {
                        ui.spinner();
                    }
                    UpdateStatus::Available { version, .. } => {
                        if ui
                            .button(format!("下载 v{version}"))
                            .small()
                            .primary()
                            .clicked()
                        {
                            *download = true;
                        }
                    }
                    UpdateStatus::Ready { .. } => {
                        if ui.button("立即安装并退出").small().primary().clicked() {
                            *install = true;
                        }
                    }
                    _ => {
                        if ui.button("检查更新").small().outline().clicked() {
                            *check = true;
                        }
                    }
                }
            });
            match status {
                UpdateStatus::Available { notes, .. } if !notes.trim().is_empty() => {
                    ui.text(notes.lines().take(8).collect::<Vec<_>>().join("\n"))
                        .text_size(12.0)
                        .text_color(p.text_muted);
                }
                UpdateStatus::Downloading {
                    received, total, ..
                } => {
                    let fraction = if total > 0 {
                        Some(received as f64 / total as f64)
                    } else {
                        None
                    };
                    ui.progress(fraction).w_fill();
                    ui.text(format!(
                        "{:.1} MB{}{}",
                        received as f64 / 1_048_576.0,
                        if total > 0 { " / " } else { "" },
                        if total > 0 {
                            format!("{:.1} MB", total as f64 / 1_048_576.0)
                        } else {
                            String::new()
                        }
                    ))
                    .text_size(12.0)
                    .text_color(p.text_muted);
                }
                _ => {}
            }
        });
}

fn about_page(
    app: &NonsClip,
    ui: &mut Ui<'_>,
    p: &Palette,
    open_data_dir: &mut bool,
    open_url: &mut Option<&'static str>,
    check: &mut bool,
    download: &mut bool,
    install: &mut bool,
) {
    // 对齐 Nons Player AboutPage：居中大图标 + 大标题（无统计区块）
    ui.column()
        .w_fill()
        .items_center()
        .py(16.0)
        .gap(12.0)
        .children(|ui| {
            if let Some(logo) = app.app_logo.clone() {
                ui.container(
                    cpui::Style::default()
                        .size(88.0, 88.0)
                        .rounded(20.0)
                        .border(1, p.border_subtle)
                        .overflow_hidden(),
                )
                .children(|ui| {
                    ui.image(&logo).size(88.0, 88.0).alt("NonsClip 图标");
                });
            }
            ui.text("NonsClip")
                .text_size(26.0)
                .font_bold()
                .text_color(p.text);
        });

    ui.column().w_fill().gap(10.0).children(|ui| {
        setting_card(ui, p, "版本号", "当前应用版本。", None, |ui| {
            ui.text(format!("v{VERSION}"))
                .text_size(13.0)
                .text_color(p.text);
        });
        update_status_card(app, ui, p, check, download, install);
        setting_card(
            ui,
            p,
            "GitHub 仓库",
            "查看源码或提交 Issue。",
            None,
            |ui| {
                if ui
                    .button("NonsPlayer/NonsClip")
                    .icon(IconName::ExternalLink)
                    .small()
                    .outline()
                    .clicked()
                {
                    *open_url = Some(REPO_URL);
                }
            },
        );
        setting_card(
            ui,
            p,
            "本地数据目录",
            "%APPDATA%\\nonsclip (SQLite 与图片缩略图)",
            None,
            |ui| {
                if ui.button("打开目录").small().outline().clicked() {
                    *open_data_dir = true;
                }
            },
        );
    });

    ui.column().w_fill().gap(10.0).children(|ui| {
        ui.text("特别鸣谢")
            .text_size(17.0)
            .font_bold()
            .text_color(p.text);
        setting_card(ui, p, "CPUI", "致谢与敬意。", None, |ui| {
            if ui
                .button("cpui.io")
                .icon(IconName::ExternalLink)
                .small()
                .outline()
                .clicked()
            {
                *open_url = Some("https://cpui.io");
            }
        });
    });
}
