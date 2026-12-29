//! 设置变更的应用：保存配置、热键重载、自启与历史上限。

use crate::model::Settings;
use crate::platform;
use crate::shell::hotkey;
use crate::update::{UpdateStatus, Updater};

use super::NonsClip;

impl NonsClip {
    pub fn apply_settings(&mut self, before: &Settings) {
        self.store.save_settings(&self.settings);
        let hotkeys_changed = before.hotkey != self.settings.hotkey
            || before.sequential_hotkey != self.settings.sequential_hotkey
            || before.sequential_mode != self.settings.sequential_mode;
        if hotkeys_changed {
            self.reload_hotkeys();
        }
        if before.autostart != self.settings.autostart {
            platform::set_autostart(self.settings.autostart);
        }
        if before.max_entries != self.settings.max_entries {
            self.trim();
        }
    }

    pub fn reload_hotkeys(&self) {
        if let Some(shell) = &self.shell {
            shell.set_hotkeys(
                hotkey::parse(&self.settings.hotkey),
                if self.settings.sequential_mode {
                    hotkey::parse(&self.settings.sequential_hotkey)
                } else {
                    None
                },
            );
        }
    }

    pub fn apply_win_v_takeover(&mut self, enable: bool) {
        match platform::set_win_v_takeover(enable) {
            Ok(_) => {
                self.settings.take_over_win_v = enable;
                if enable {
                    self.settings.hotkey = "Win+V".into();
                } else if platform::is_win_v_hotkey(&self.settings.hotkey) {
                    self.settings.hotkey = "Alt+C".into();
                }
                self.store.save_settings(&self.settings);
                self.reload_hotkeys();
                self.toast(if enable {
                    "已写入 Win+V 接管配置，若未生效请点击重启 Explorer"
                } else {
                    "已恢复系统默认 Win+V"
                });
            }
            Err(error) => {
                self.toast(error);
            }
        }
    }

    pub fn refresh_explorer_for_win_v(&mut self) {
        let events = self.events_tx.clone();
        let waker = self.waker.clone();
        self.toast("正在重启 Explorer 并重新注册热键…");
        std::thread::spawn(move || {
            if let Err(error) = platform::restart_explorer() {
                crate::log::write(format_args!("nonsclip: 重启 Explorer 失败：{error}"));
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(900));
            let _ = events.send(crate::app::event::AppEvent::ReloadHotkeys);
            if let Some(waker) = waker {
                waker.wake();
            }
        });
    }

    pub fn update_status(&self) -> UpdateStatus {
        self.updater
            .as_ref()
            .map(Updater::status)
            .unwrap_or_default()
    }
}
