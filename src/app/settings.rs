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
            platform::set_autostart(self.settings.autostart);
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
