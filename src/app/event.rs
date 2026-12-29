/// 后台线程（托盘、热键、单实例、更新）发给主应用的事件。
#[derive(Debug, Clone)]
pub enum AppEvent {
    ClipboardChanged,
    ToggleMain,
    ShowMain,
    ShowSettings,
    ReloadHotkeys,
    SequentialPaste,
    Quit,
}
