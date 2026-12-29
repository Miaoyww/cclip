//! 托盘图标 + 全局热键线程：一个线程里创建 tray-icon 与 global-hotkey，
//! 并运行 Win32 消息循环（两者都要求创建线程上有消息循环）。

pub mod hotkey;

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_REMOVE, PeekMessageW, PostThreadMessageW,
    TranslateMessage, WM_APP,
};

use crate::app::event::AppEvent;
use crate::icon;

pub enum ShellCommand {
    SetHotkeys {
        main: Option<HotKey>,
        sequential: Option<HotKey>,
    },
    Quit,
}

pub struct ShellHandle {
    tx: Sender<ShellCommand>,
    thread_id: u32,
    main_hotkey_error: Arc<Mutex<Option<String>>>,
    pub _join: Option<JoinHandle<()>>,
}

impl ShellHandle {
    fn post(&self, command: ShellCommand) {
        let _ = self.tx.send(command);
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_APP, Default::default(), Default::default());
        }
    }

    pub fn set_hotkeys(&self, main: Option<HotKey>, sequential: Option<HotKey>) {
        self.post(ShellCommand::SetHotkeys { main, sequential });
    }

    pub fn main_hotkey_error(&self) -> Option<String> {
        self.main_hotkey_error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn quit(&self) {
        self.post(ShellCommand::Quit);
    }
}

pub fn spawn_shell(
    events: Sender<AppEvent>,
    waker: cpui::Waker,
    main_hotkey: Option<HotKey>,
    sequential_hotkey: Option<HotKey>,
) -> ShellHandle {
    let (command_tx, command_rx) = channel::<ShellCommand>();
    let (ready_tx, ready_rx) = channel::<u32>();
    let main_hotkey_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let main_hotkey_error_bg = main_hotkey_error.clone();

    let join = std::thread::spawn(move || {
        let manager = GlobalHotKeyManager::new().ok();
        let ids: Arc<Mutex<(u32, u32)>> = Arc::new(Mutex::new((0, 0)));
        let registered: Arc<Mutex<Vec<HotKey>>> = Arc::new(Mutex::new(Vec::new()));

        let apply = {
            let manager = manager.as_ref();
            let ids = ids.clone();
            let registered = registered.clone();
            let main_hotkey_error = main_hotkey_error_bg.clone();
            move |main: Option<HotKey>, sequential: Option<HotKey>| {
                let Some(manager) = manager else {
                    *main_hotkey_error.lock().unwrap_or_else(|p| p.into_inner()) =
                        Some("无法初始化全局热键管理器".into());
                    return;
                };
                {
                    let old = registered.lock().unwrap_or_else(|p| p.into_inner());
                    for hotkey in old.iter() {
                        let _ = manager.unregister(*hotkey);
                    }
                }
                let mut next = Vec::new();
                let mut next_ids = (0u32, 0u32);
                let mut main_err: Option<String> = None;
                if let Some(hotkey) = main {
                    match manager.register(hotkey) {
                        Ok(()) => {
                            next_ids.0 = hotkey.id();
                            next.push(hotkey);
                        }
                        Err(error) => {
                            crate::log::write(format_args!("nonsclip: 注册主热键失败：{error}"));
                            main_err = Some(error.to_string());
                        }
                    }
                }
                if let Some(hotkey) = sequential
                    && match manager.register(hotkey) {
                        Ok(()) => true,
                        Err(error) => {
                            crate::log::write(format_args!("nonsclip: 注册顺序粘贴热键失败：{error}"));
                            false
                        }
                    }
                {
                    next_ids.1 = hotkey.id();
                    next.push(hotkey);
                }
                *registered.lock().unwrap_or_else(|p| p.into_inner()) = next;
                *ids.lock().unwrap_or_else(|p| p.into_inner()) = next_ids;
                *main_hotkey_error.lock().unwrap_or_else(|p| p.into_inner()) = main_err;
            }
        };
        apply(main_hotkey, sequential_hotkey);

        {
            let events = events.clone();
            let waker = waker.clone();
            let ids = ids.clone();
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                crate::log::write(format_args!("nonsclip: hotkey event id={} state={:?}", event.id(), event.state()));
                if event.state() != HotKeyState::Pressed {
                    return;
                }
                let (main_id, sequential_id) = *ids.lock().unwrap_or_else(|p| p.into_inner());
                let id = event.id();
                if id == main_id && main_id != 0 {
                    let _ = events.send(AppEvent::ToggleMain);
                    waker.wake();
                } else if id == sequential_id && sequential_id != 0 {
                    let _ = events.send(AppEvent::SequentialPaste);
                    waker.wake();
                }
            }));
        }

        {
            let events = events.clone();
            let waker = waker.clone();
            MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
                let app_event = match event.id.0.as_str() {
                    "show" => AppEvent::ToggleMain,
                    "settings" => AppEvent::ShowSettings,
                    "quit" => AppEvent::Quit,
                    _ => return,
                };
                let _ = events.send(app_event);
                waker.wake();
            })));
        }

        {
            let events = events.clone();
            let waker = waker.clone();
            TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    let _ = events.send(AppEvent::ShowMain);
                    waker.wake();
                }
            }));
        }

        // 托盘图标必须在本线程的整个生命周期内存活。
        let tray = build_tray();
        let _tray = tray;

        let tid = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        let _ = ready_tx.send(tid);

        let mut msg = MSG::default();
        loop {
            let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
            if got.0 <= 0 {
                break;
            }
            if msg.message == WM_APP {
                while let Ok(command) = command_rx.try_recv() {
                    match command {
                        ShellCommand::SetHotkeys { main, sequential } => {
                            apply(main, sequential);
                        }
                        ShellCommand::Quit => unsafe {
                            windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
                        },
                    }
                }
                continue;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        // 清理待处理消息，避免线程退出时残留。
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {}
        }
    });

    let thread_id = ready_rx.recv().unwrap_or(0);
    ShellHandle {
        tx: command_tx,
        thread_id,
        main_hotkey_error,
        _join: Some(join),
    }
}

fn build_tray() -> Option<tray_icon::TrayIcon> {
    let menu = Menu::new();
    let show = MenuItem::with_id("show", "打开 NonsClip", true, None);
    let settings = MenuItem::with_id("settings", "设置…", true, None);
    let quit = MenuItem::with_id("quit", "退出", true, None);
    let separator = PredefinedMenuItem::separator();
    let _ = menu.append_items(&[&show, &settings, &separator, &quit]);

    let (width, height, rgba) = icon::tray_icon_rgba();
    let icon = match tray_icon::Icon::from_rgba(rgba, width, height) {
        Ok(icon) => icon,
        Err(error) => {
            crate::log::write(format_args!("nonsclip: 托盘图标无效：{error}"));
            return None;
        }
    };
    match TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("NonsClip — 剪贴板历史")
        .with_icon(icon)
        .with_menu_on_left_click(false)
        .build()
    {
        Ok(tray) => Some(tray),
        Err(error) => {
            crate::log::write(format_args!("nonsclip: 创建托盘失败：{error}"));
            None
        }
    }
}
