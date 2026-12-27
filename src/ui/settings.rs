use cpui::{Align, IconName, Key, Ui};

use crate::app::NonsClip;
use crate::ui::apply_theme;
use crate::shell::hotkey;
use crate::model::data_dir;
use crate::update::{UpdateStatus, VERSION};
use crate::platform;

pub fn show(app: &mut NonsClip, ui: &mut Ui<'_>) {
    apply_theme(&app.settings, ui);
    let before = app.settings.clone();

    let mut open_data_dir = false;
    let mut quit_app = false;
    let mut check_update = false;
    let mut download_update = false;
    let mut install_update = false;

    if ui.key_pressed(Key::Escape) {
        ui.close_window();
    }

    ui.column().fill().children(|ui| {
        ui.row()
            .w_fill()
            .px(20)
            .py(16)
            .items_center()
            .gap(10)
            .drag_window()
            .children(|ui| {
                ui.column().gap(2).children(|ui| {
                    ui.title("NonsClip 设置");
                    ui.text(format!("v{VERSION}")).muted().text_sm();
                });
                ui.spacer();
                if ui
                    .button("关闭")
                    .icon(IconName::Close)
                    .icon_only()
                    .ghost()
                    .small()
                    .tooltip("关闭 (Esc)")
                    .clicked()
                {
                    ui.request_close();
                }
            });
        ui.scroll().fill().w_fill().children(|ui| {
            ui.column().w_fill().px(20).pt(4).pb(24).gap(18).children(|ui| {
                hotkeys_section(app, ui);
                general_section(app, ui);
                capture_section(app, ui);
                appearance_section(app, ui);
                update_section(
                    app,
                    ui,
                    &mut check_update,
                    &mut download_update,
                    &mut install_update,
                );
                about_section(ui, &mut open_data_dir, &mut quit_app);
            });
        });
    });

    if before != app.settings {
        app.apply_settings(&before);
    }
    if check_update && let Some(updater) = &app.updater {
        updater.check(&app.settings.update_url);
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
    if quit_app {
        app.quit = true;
    }
}

fn settings_card(ui: &mut Ui<'_>, children: impl FnOnce(&mut Ui<'_>)) {
    let t = ui.theme();
    ui.column()
        .w_fill()
        .bg(t.muted.mix(t.background, 0.35))
        .rounded(14.0)
        .p(18.0)
        .gap(14.0)
        .children(children);
}

fn section(ui: &mut Ui<'_>, title: &str, children: impl FnOnce(&mut Ui<'_>)) {
    ui.column().w_fill().gap(8.0).children(|ui| {
        ui.text(title).font_semibold().text_size(16.0);
        settings_card(ui, children);
    });
}

fn setting_row(ui: &mut Ui<'_>, title: &str, hint: &str, control: impl FnOnce(&mut Ui<'_>)) {
    ui.row()
        .w_fill()
        .items_center()
        .gap(12)
        .children(|ui| {
            ui.column().w_fill().gap(2).children(|ui| {
                ui.text(title).font_medium();
                if !hint.is_empty() {
                    ui.text(hint).muted().text_sm();
                }
            });
            control(ui);
        });
}

fn switch_row(ui: &mut Ui<'_>, value: &mut bool, title: &str, hint: &str) {
    setting_row(ui, title, hint, |ui| {
        ui.switch(value, "").aria_label(title);
    });
}

fn hotkeys_section(app: &mut NonsClip, ui: &mut Ui<'_>) {
    let warning = ui.theme().danger;
    section(ui, "快捷键", |ui| {
        setting_row(
            ui,
            "呼出 / 隐藏主窗口",
            "例如 Alt+C、Ctrl+Shift+V，需包含修饰键",
            |ui| {
                ui.text_input(&mut app.settings.hotkey).w(180);
            },
        );
        if hotkey::parse(&app.settings.hotkey).is_none() {
            ui.text("格式无效：需要 Ctrl / Alt / Shift / Win 之一 + 按键")
                .text_color(warning)
                .text_sm();
        } else {
            ui.text(format!(
                "当前：{}",
                hotkey::display(&app.settings.hotkey)
            ))
            .muted()
            .text_sm();
        }
        setting_row(
            ui,
            "顺序粘贴",
            "队列非空时按此热键逐条粘贴（主窗口 Ctrl+Q 加入队列）",
            |ui| {
                ui.text_input(&mut app.settings.sequential_hotkey).w(180);
            },
        );
        if app.settings.sequential_mode
            && hotkey::parse(&app.settings.sequential_hotkey).is_none()
        {
            ui.text("顺序粘贴热键格式无效")
                .text_color(warning)
                .text_sm();
        }
        switch_row(
            ui,
            &mut app.settings.sequential_mode,
            "启用顺序粘贴热键",
            "",
        );
    });
}

fn general_section(app: &mut NonsClip, ui: &mut Ui<'_>) {
    section(ui, "常规", |ui| {
        setting_row(ui, "历史记录上限", "固定（置顶）的记录不会被清理", |ui| {
            let mut max = app.settings.max_entries as u32;
            if ui.slider(&mut max, 50..=2000).step(50).w(180).changed() {
                app.settings.max_entries = max as usize;
            }
            ui.text(format!("{}", app.settings.max_entries))
                .w(48)
                .text_align(Align::End)
                .text_sm();
        });
        switch_row(
            ui,
            &mut app.settings.deduplicate,
            "去重：重复内容只保留一条并移到最前",
            "",
        );
        switch_row(
            ui,
            &mut app.settings.move_to_top_on_paste,
            "粘贴后移到最前",
            "",
        );
        switch_row(
            ui,
            &mut app.settings.delete_after_paste,
            "粘贴后删除（固定项除外）",
            "",
        );
        switch_row(
            ui,
            &mut app.settings.paste_on_select,
            "选择后直接发送 Ctrl+V 粘贴",
            "",
        );
        switch_row(ui, &mut app.settings.hide_on_blur, "失去焦点时自动隐藏", "");
        switch_row(ui, &mut app.settings.always_on_top, "主窗口始终置顶", "");
        switch_row(
            ui,
            &mut app.settings.edge_docking,
            "贴边收起（拖到屏幕边缘收起，移上去展开）",
            "",
        );
        switch_row(ui, &mut app.settings.autostart, "开机自启", "");
        switch_row(ui, &mut app.settings.start_hidden, "启动时隐藏到托盘", "");
    });
}

fn capture_section(app: &mut NonsClip, ui: &mut Ui<'_>) {
    section(ui, "采集", |ui| {
        switch_row(ui, &mut app.settings.capture_images, "采集图片", "");
        switch_row(
            ui,
            &mut app.settings.capture_files,
            "采集复制的文件列表",
            "",
        );
    });
}

fn appearance_section(app: &mut NonsClip, ui: &mut Ui<'_>) {
    section(ui, "外观", |ui| {
        setting_row(ui, "主题", "跟随系统或手动指定", |ui| {
            ui.segmented(&mut app.settings.theme)
                .small()
                .children(|group| {
                    group.item("system".to_string(), "跟随系统");
                    group.item("light".to_string(), "浅色");
                    group.item("dark".to_string(), "深色");
                });
        });
    });
}

#[allow(clippy::collapsible_match)]
fn update_section(
    app: &mut NonsClip,
    ui: &mut Ui<'_>,
    check: &mut bool,
    download: &mut bool,
    install: &mut bool,
) {
    let t = ui.theme();
    section(ui, "更新", |ui| {
        ui.text("地址可以是 GitHub Releases API（JSON），或自建地址（第一行版本号，第二行安装包 URL）")
            .muted()
            .text_sm();
        ui.text_input(&mut app.settings.update_url).w_fill();
        let status = app.update_status();
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            if ui.button("检查更新").small().clicked() {
                *check = true;
            }
            match &status {
                UpdateStatus::Available { version, .. } => {
                    if ui.button(format!("下载 v{version}")).small().primary().clicked() {
                        *download = true;
                    }
                }
                UpdateStatus::Ready { .. } => {
                    if ui.button("立即安装并退出").small().primary().clicked() {
                        *install = true;
                    }
                }
                _ => {}
            }
        });
        match status {
            UpdateStatus::Idle => {}
            UpdateStatus::Checking => {
                ui.row().gap(8).items_center().children(|ui| {
                    ui.spinner();
                    ui.text("正在检查更新…").text_sm();
                });
            }
            UpdateStatus::UpToDate => {
                ui.text(format!("已是最新版本 v{VERSION}")).muted().text_sm();
            }
            UpdateStatus::Available { version, notes, .. } => {
                ui.text(format!("发现新版本 v{version}")).text_sm();
                if !notes.trim().is_empty() {
                    ui.text(notes.lines().take(8).collect::<Vec<_>>().join("\n"))
                        .muted()
                        .text_sm();
                }
            }
            UpdateStatus::Downloading {
                version,
                received,
                total,
                ..
            } => {
                let fraction = if total > 0 {
                    Some(received as f64 / total as f64)
                } else {
                    None
                };
                ui.progress(fraction).w_fill();
                ui.text(format!(
                    "正在下载 v{version}：{:.1} MB{}{}",
                    received as f64 / 1_048_576.0,
                    if total > 0 { " / " } else { "" },
                    if total > 0 {
                        format!("{:.1} MB", total as f64 / 1_048_576.0)
                    } else {
                        String::new()
                    }
                ))
                .muted()
                .text_sm();
            }
            UpdateStatus::Ready { version, .. } => {
                ui.text(format!("v{version} 已下载，可以安装")).text_sm();
            }
            UpdateStatus::Failed(error) => {
                ui.text(format!("更新失败：{error}"))
                    .text_color(t.danger)
                    .text_sm();
            }
        }
    });
}

fn about_section(ui: &mut Ui<'_>, open_data_dir: &mut bool, quit: &mut bool) {
    section(ui, "关于", |ui| {
        ui.row().w_fill().gap(8).children(|ui| {
            if ui.button("打开数据目录").small().clicked() {
                *open_data_dir = true;
            }
            if ui.button("退出 NonsClip").small().danger().clicked() {
                *quit = true;
            }
        });
        ui.text("NonsClip — 极轻量剪贴板历史（CPUI 实现，Windows）")
            .muted()
            .text_sm();
    });
}
