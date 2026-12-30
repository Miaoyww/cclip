//! 剪贴板监听与读写（Win32）：
//! - 独立 worker 线程采集（`WM_CLIPBOARDUPDATE` 仅做通知与来源快照，不阻塞消息循环和 UI）；
//! - 序列号去重、写回回环抑制、隐私标记跳过、`OpenClipboard` 重试与稳定延迟；
//! - 支持多格式原图保留（GIF/PNG/JPEG/WebP）、`CF_DIBV5` → `CF_DIB` 解码回退、
//!   `CF_HDROP` `fWide` 缺失探测，以及 Office/WPS 富文本伴随位图识别。

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{
    GlobalFree, HANDLE, HGLOBAL, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    GetClipboardOwner, GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, RemoveClipboardFormatListener, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DROPFILES, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
    GetMessageW, GetWindowLongPtrW, GWLP_USERDATA, HWND_MESSAGE, MSG, RegisterClassW,
    SetWindowLongPtrW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLIPBOARDUPDATE, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

use crate::image::{decode_to_rgba, dib_to_rgba, encode_rgba, image_extension_from_magic, rgba_to_dib};
use crate::model::hash_bytes;
use crate::platform::{self, ActiveApp, wide};

const MAX_GLOBAL_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;

const OPEN_RETRY_ATTEMPTS: u32 = 5;
const OPEN_RETRY_DELAY: Duration = Duration::from_millis(20);
const DEFAULT_SETTLE_DELAY: Duration = Duration::from_millis(100);
const SNIPPING_SETTLE_DELAY: Duration = Duration::from_millis(1200);
const IMAGE_RETRY_ATTEMPTS: u32 = 3;
const IMAGE_RETRY_DELAY: Duration = Duration::from_millis(35);

// ---------------------------------------------------------------------------
// 写回回环抑制（计数 + 序列号，避免分步写入或重编码触发回采）
// ---------------------------------------------------------------------------

static OWN_WRITES_IN_PROGRESS: AtomicU32 = AtomicU32::new(0);
static OWN_WRITE_SEQUENCE: AtomicU64 = AtomicU64::new(u64::MAX);

struct OwnClipboardWrite;

fn begin_own_write() -> OwnClipboardWrite {
    OWN_WRITES_IN_PROGRESS.fetch_add(1, Ordering::SeqCst);
    OwnClipboardWrite
}

impl Drop for OwnClipboardWrite {
    fn drop(&mut self) {
        let seq = unsafe { GetClipboardSequenceNumber() } as u64;
        OWN_WRITE_SEQUENCE.store(seq, Ordering::SeqCst);
        OWN_WRITES_IN_PROGRESS.fetch_sub(1, Ordering::SeqCst);
    }
}

fn is_own_write() -> bool {
    let seq = unsafe { GetClipboardSequenceNumber() } as u64;
    OWN_WRITES_IN_PROGRESS.load(Ordering::SeqCst) > 0
        || OWN_WRITE_SEQUENCE.load(Ordering::SeqCst) == seq
}

// ---------------------------------------------------------------------------
// 采集结果
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct CapturedImage {
    pub bytes: Vec<u8>,
    pub extension: String,
    pub width: u32,
    pub height: u32,
    pub rgba_hash: i64,
    pub format_name: String,
}

#[derive(Debug, Default, Clone)]
pub struct Snapshot {
    pub files: Vec<String>,
    pub text: Option<String>,
    pub image: Option<CapturedImage>,
    /// 是否检测到非纯图片的富文本格式（HTML Format / Rich Text Format）。
    pub prefer_text_over_image: bool,
    pub sequence: u32,
}

pub struct CapturedClipboard {
    pub snapshot: Snapshot,
    pub source: ActiveApp,
}

// ---------------------------------------------------------------------------
// 监听线程 + 独立采集 worker 线程
// ---------------------------------------------------------------------------

struct PendingNotification {
    sequence: u32,
    owner_hwnd: isize,
    foreground_hwnd: isize,
}

struct ListenerState {
    pending: Mutex<Option<PendingNotification>>,
    ready: Condvar,
}

pub fn spawn_listener(on_captured: impl Fn(CapturedClipboard) + Send + Sync + 'static) {
    let state = Arc::new(ListenerState {
        pending: Mutex::new(None),
        ready: Condvar::new(),
    });
    let worker_state = state.clone();
    let on_captured = Arc::new(on_captured);

    std::thread::Builder::new()
        .name("clipboard-worker".into())
        .spawn(move || {
            run_capture_worker(worker_state, on_captured);
        })
        .expect("无法创建剪贴板采集线程");

    let notify_state = state;
    std::thread::Builder::new()
        .name("clipboard-listener".into())
        .spawn(move || unsafe {
            let class_name = w!("NonsClipClipboardListener");
            let Ok(hinstance) = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
            else {
                crate::log::capture(format_args!("listener: GetModuleHandleW 失败"));
                return;
            };
            let instance: HINSTANCE = hinstance.into();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(clipboard_wndproc),
                hInstance: instance,
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);
            let Ok(hwnd) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                w!(""),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(instance),
                None,
            ) else {
                crate::log::capture(format_args!("listener: CreateWindowExW 失败"));
                return;
            };

            let state_ptr = Box::into_raw(Box::new(notify_state));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

            if let Err(err) = AddClipboardFormatListener(hwnd) {
                crate::log::capture(format_args!(
                    "listener: AddClipboardFormatListener 失败: {err}"
                ));
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(state_ptr));
                let _ = DestroyWindow(hwnd);
                return;
            }
            let init_seq = GetClipboardSequenceNumber();
            crate::log::capture(format_args!("listener: 已启动 init_seq={init_seq}"));

            let mut msg = MSG::default();
            loop {
                let ret = GetMessageW(&mut msg, None, 0, 0);
                if ret.0 <= 0 {
                    crate::log::capture(format_args!(
                        "listener: 消息循环结束 ret={}",
                        ret.0
                    ));
                    break;
                }
                DispatchMessageW(&msg);
            }
            let _ = RemoveClipboardFormatListener(hwnd);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(state_ptr));
            let _ = DestroyWindow(hwnd);
        })
        .expect("无法创建剪贴板监听线程");
}

unsafe extern "system" fn clipboard_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CLIPBOARDUPDATE {
        let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
        if state_ptr != 0 {
            let state = unsafe { &*(state_ptr as *const Arc<ListenerState>) };
            let sequence = unsafe { GetClipboardSequenceNumber() };
            let owner_hwnd = unsafe { GetClipboardOwner() }
                .map(|h| h.0 as isize)
                .unwrap_or(0);
            let foreground_hwnd = unsafe { GetForegroundWindow() }.0 as isize;
            let mut guard = state.pending.lock().unwrap_or_else(|p| p.into_inner());
            *guard = Some(PendingNotification {
                sequence,
                owner_hwnd,
                foreground_hwnd,
            });
            state.ready.notify_one();
        }
        LRESULT(0)
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

fn run_capture_worker(
    state: Arc<ListenerState>,
    on_captured: Arc<dyn Fn(CapturedClipboard) + Send + Sync + 'static>,
) {
    let mut last_sequence: Option<u32> = None;
    loop {
        let note = {
            let mut guard = state.pending.lock().unwrap_or_else(|p| p.into_inner());
            while guard.is_none() {
                guard = state.ready.wait(guard).unwrap_or_else(|p| p.into_inner());
            }
            guard.take().unwrap()
        };

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            process_notification(note, &mut last_sequence, &*on_captured);
        }));
        if result.is_err() {
            crate::log::capture(format_args!("worker: 采集发生 panic，已继续运行"));
        }
    }
}

fn process_notification(
    note: PendingNotification,
    last_sequence: &mut Option<u32>,
    on_captured: &(dyn Fn(CapturedClipboard) + Send + Sync),
) {
    let started = Instant::now();
    if is_own_write() {
        crate::log::capture(format_args!(
            "skip: own_write seq={}",
            note.sequence
        ));
        return;
    }

    let current_seq = unsafe { GetClipboardSequenceNumber() };
    if *last_sequence == Some(current_seq) && current_seq != 0 {
        crate::log::capture(format_args!("skip: duplicate_seq seq={current_seq}"));
        return;
    }

    let source_hwnd = if note.owner_hwnd != 0 {
        note.owner_hwnd
    } else {
        note.foreground_hwnd
    };
    let mut source = platform::app_for_window(source_hwnd);
    if source.name.is_empty() && note.foreground_hwnd != 0 && note.foreground_hwnd != source_hwnd {
        source = platform::app_for_window(note.foreground_hwnd);
    }

    // 1. 立即尝试读取文件列表（避免快速连续复制文件被延迟覆盖）
    let mut files = try_read_files_quick();

    // 2. 若暂未看到文件，按来源应用等待稳定延迟（截图工具给更长等待）
    if files.is_empty() {
        let delay = if is_snipping_tool_source(&source) {
            SNIPPING_SETTLE_DELAY
        } else {
            DEFAULT_SETTLE_DELAY
        };
        std::thread::sleep(delay);
    }

    if is_own_write() {
        crate::log::capture(format_args!("skip: own_write_after_delay seq={current_seq}"));
        return;
    }

    let settled_seq = unsafe { GetClipboardSequenceNumber() };
    if *last_sequence == Some(settled_seq) && settled_seq != 0 {
        crate::log::capture(format_args!(
            "skip: duplicate_settled_seq seq={settled_seq}"
        ));
        return;
    }

    // 3. 读取完整快照（带 OpenClipboard 重试）
    let snapshot = match snapshot_with_retry(&source, &mut files, settled_seq) {
        SnapshotOutcome::Captured(snapshot) => snapshot,
        SnapshotOutcome::Private => {
            *last_sequence = Some(settled_seq);
            return;
        }
        SnapshotOutcome::OpenFailed => {
            // 暂不更新 last_sequence，避免后续再次触发时被误跳过。
            return;
        }
    };

    let elapsed_ms = started.elapsed().as_millis();
    if snapshot.files.is_empty()
        && snapshot.text.as_deref().is_none_or(str::is_empty)
        && snapshot.image.is_none()
    {
        crate::log::capture(format_args!(
            "empty: seq={} src={} elapsed={}ms",
            snapshot.sequence, source.name, elapsed_ms
        ));
        *last_sequence = Some(snapshot.sequence);
        return;
    }

    *last_sequence = Some(snapshot.sequence);
    let img_desc = snapshot
        .image
        .as_ref()
        .map(|i| format!("{}:{}x{}:{}B", i.format_name, i.width, i.height, i.bytes.len()))
        .unwrap_or_else(|| "none".into());
    crate::log::capture(format_args!(
        "captured: seq={} src={} files={} text_len={} img={} prefer_text={} elapsed={}ms",
        snapshot.sequence,
        source.name,
        snapshot.files.len(),
        snapshot.text.as_ref().map_or(0, String::len),
        img_desc,
        snapshot.prefer_text_over_image,
        elapsed_ms
    ));
    on_captured(CapturedClipboard { snapshot, source });
}

enum SnapshotOutcome {
    Captured(Snapshot),
    Private,
    OpenFailed,
}

fn source_identity(source: &ActiveApp) -> String {
    format!(
        "{} {}",
        source.name,
        source.path.as_deref().unwrap_or_default()
    )
    .to_ascii_lowercase()
}

fn is_snipping_tool_source(source: &ActiveApp) -> bool {
    let identity = source_identity(source);
    [
        "snippingtool",
        "screenclippinghost",
        "screensketch",
        "snipandsketch",
        "snip & sketch",
    ]
    .iter()
    .any(|needle| identity.contains(needle))
}

fn is_likely_rich_text_source(source: &ActiveApp) -> bool {
    let identity = source_identity(source);
    [
        "wps",
        "winword",
        "word",
        "excel",
        "et.exe",
        "powerpoint",
        "onenote",
        "outlook",
        "soffice",
        "libreoffice",
        "writer",
        "calc",
        "impress",
    ]
    .iter()
    .any(|needle| identity.contains(needle))
}

unsafe fn open_clipboard_with_retry() -> bool {
    for attempt in 0..OPEN_RETRY_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(OPEN_RETRY_DELAY);
        }
        if unsafe { OpenClipboard(None) }.is_ok() {
            if attempt > 0 {
                crate::log::capture(format_args!(
                    "open_clipboard: 第 {} 次重试成功",
                    attempt + 1
                ));
            }
            return true;
        }
    }
    crate::log::capture(format_args!(
        "open_clipboard: 连续 {OPEN_RETRY_ATTEMPTS} 次打开失败（剪贴板被占用）"
    ));
    false
}

fn try_read_files_quick() -> Vec<String> {
    unsafe {
        let available = IsClipboardFormatAvailable(u32::from(CF_HDROP.0)).is_ok();
        if !available {
            return Vec::new();
        }
        if OpenClipboard(None).is_err() {
            return Vec::new();
        }
        let files = read_files_open();
        let _ = CloseClipboard();
        files
    }
}

fn snapshot_with_retry(
    source: &ActiveApp,
    initial_files: &mut Vec<String>,
    fallback_seq: u32,
) -> SnapshotOutcome {
    for img_attempt in 0..IMAGE_RETRY_ATTEMPTS {
        if img_attempt > 0 {
            std::thread::sleep(IMAGE_RETRY_DELAY);
        }
        let (opened, result) = unsafe {
            if !open_clipboard_with_retry() {
                (false, None)
            } else {
                let res = read_snapshot_open(source, initial_files, fallback_seq);
                let _ = CloseClipboard();
                (true, res)
            }
        };
        if !opened {
            return SnapshotOutcome::OpenFailed;
        }
        let Some(snapshot) = result else {
            return SnapshotOutcome::Private;
        };
        if !snapshot.files.is_empty()
            || snapshot.image.is_some()
            || snapshot.text.as_deref().is_some_and(|t| !t.is_empty())
            || img_attempt + 1 == IMAGE_RETRY_ATTEMPTS
        {
            return SnapshotOutcome::Captured(snapshot);
        }
        crate::log::capture(format_args!(
            "retry: 剪贴板暂时为空 seq={} attempt={}",
            snapshot.sequence,
            img_attempt + 1
        ));
    }
    SnapshotOutcome::Captured(Snapshot {
        sequence: fallback_seq,
        ..Default::default()
    })
}

unsafe fn is_private_open() -> bool {
    unsafe {
        for name in [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("Clipboard Viewer Ignore"),
        ] {
            let fmt = RegisterClipboardFormatW(name);
            if fmt != 0 && IsClipboardFormatAvailable(fmt).is_ok() {
                return true;
            }
        }
        let history_fmt = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        if history_fmt != 0
            && IsClipboardFormatAvailable(history_fmt).is_ok()
            && let Ok(handle) = GetClipboardData(history_fmt)
        {
            let bytes = read_global_bytes(handle);
            if let Some(chunk) = bytes.get(0..4)
                && u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) == 0
            {
                return true;
            }
        }
        false
    }
}

unsafe fn read_snapshot_open(
    source: &ActiveApp,
    initial_files: &mut Vec<String>,
    fallback_seq: u32,
) -> Option<Snapshot> {
    unsafe {
        if is_private_open() {
            crate::log::capture(format_args!(
                "skip: privacy_marker seq={fallback_seq} src={}",
                source.name
            ));
            return None;
        }

        let seq = GetClipboardSequenceNumber();
        let mut snapshot = Snapshot {
            sequence: if seq != 0 { seq } else { fallback_seq },
            ..Default::default()
        };

        // 1. 文件列表（延迟后再重读一次，避免资源管理器分步填充 CF_HDROP）
        let files = read_files_open();
        snapshot.files = if !files.is_empty() {
            files
        } else {
            std::mem::take(initial_files)
        };

        // 2. Unicode 文本
        if let Ok(handle) = GetClipboardData(u32::from(CF_UNICODETEXT.0)) {
            let bytes = read_global_bytes(handle);
            let wide: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&c| c != 0)
                .collect();
            if !wide.is_empty() {
                snapshot.text = Some(String::from_utf16_lossy(&wide));
            }
        }

        // 3. 图片（文件列表非空时跳过位图，避免把文件图标误抓为图片）
        if snapshot.files.is_empty() {
            snapshot.image = read_image_open();
        }

        // 4. 若同时存在文本与图片，判断是否为富文本/表格伴随预览位图
        if snapshot.image.is_some()
            && snapshot
                .text
                .as_deref()
                .is_some_and(|text| !text.trim().is_empty())
        {
            let rich_source = is_likely_rich_text_source(source);
            let has_rtf = {
                let fmt = RegisterClipboardFormatW(w!("Rich Text Format"));
                fmt != 0 && IsClipboardFormatAvailable(fmt).is_ok()
            };
            let has_rich_html = {
                let fmt = RegisterClipboardFormatW(w!("HTML Format"));
                if fmt != 0 && IsClipboardFormatAvailable(fmt).is_ok() {
                    GetClipboardData(fmt)
                        .ok()
                        .map(|h| read_global_bytes(h))
                        .and_then(|raw| parse_cf_html(&raw))
                        .is_some_and(|html| !html.trim().is_empty() && !html_is_image_only(&html))
                } else {
                    false
                }
            };
            snapshot.prefer_text_over_image = rich_source || has_rtf || has_rich_html;
        }

        Some(snapshot)
    }
}

/// 解析 CF_HTML 字节并提取 HTML 片段（优先 `StartFragment`..`EndFragment`）。
fn parse_cf_html(raw: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(raw);
    if let Some(start_idx) = text.find("<!--StartFragment-->") {
        let content_start = start_idx + "<!--StartFragment-->".len();
        if let Some(end_rel) = text[content_start..].find("<!--EndFragment-->") {
            return Some(text[content_start..content_start + end_rel].trim().to_string());
        }
    }
    let start = header_offset(&text, "StartFragment:");
    let end = header_offset(&text, "EndFragment:");
    if let (Some(s), Some(e)) = (start, end)
        && s < e
        && e <= raw.len()
    {
        return Some(String::from_utf8_lossy(&raw[s..e]).trim().to_string());
    }
    if let Some(idx) = text.find('<') {
        return Some(text[idx..].trim_end_matches('\0').trim().to_string());
    }
    None
}

fn header_offset(header: &str, key: &str) -> Option<usize> {
    for line in header.lines() {
        if let Some(rest) = line.strip_prefix(key) {
            return rest.trim().parse::<usize>().ok();
        }
    }
    None
}

/// 判断 HTML 片段是否仅包裹了图片（如浏览器“复制图片”），不含正文文字。
pub fn html_is_image_only(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    if !lower.contains("<img") {
        return false;
    }
    let mut in_tag = false;
    let mut visible_text = String::new();
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => visible_text.push(ch),
            _ => {}
        }
    }
    let cleaned = visible_text
        .replace("&nbsp;", "")
        .replace("&#160;", "")
        .replace("<!--StartFragment-->", "")
        .replace("<!--EndFragment-->", "");
    cleaned.trim().is_empty()
}

unsafe fn read_image_open() -> Option<CapturedImage> {
    // 1. 优先读取原生编码格式，保留原始字节（动图 GIF 不压成静态 PNG）。
    const CANDIDATES: [(&str, &str); 11] = [
        ("GIF", "gif"),
        ("Animated GIF", "gif"),
        ("gif", "gif"),
        ("image/gif", "gif"),
        ("PNG", "png"),
        ("image/png", "png"),
        ("JFIF", "jpg"),
        ("JPEG", "jpg"),
        ("image/jpeg", "jpg"),
        ("WebP", "webp"),
        ("image/webp", "webp"),
    ];

    for (name, expected_ext) in CANDIDATES {
        let fmt_w = wide(name);
        let fmt = unsafe { RegisterClipboardFormatW(PCWSTR(fmt_w.as_ptr())) };
        if fmt == 0 || unsafe { IsClipboardFormatAvailable(fmt) }.is_err() {
            continue;
        }
        let Ok(handle) = (unsafe { GetClipboardData(fmt) }) else {
            continue;
        };
        let bytes = unsafe { read_global_bytes(handle) };
        if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
            crate::log::capture(format_args!(
                "image: 跳过格式 {name} size={}",
                bytes.len()
            ));
            continue;
        }
        let Some(detected) = image_extension_from_magic(&bytes) else {
            crate::log::capture(format_args!("image: 格式 {name} magic 校验未通过"));
            continue;
        };
        let ext = if detected == expected_ext {
            expected_ext
        } else {
            detected
        };
        let Some((width, height, rgba)) = decode_to_rgba(&bytes) else {
            crate::log::capture(format_args!("image: 格式 {name} 解码失败，继续回退"));
            continue;
        };
        return Some(CapturedImage {
            bytes,
            extension: ext.to_string(),
            width,
            height,
            rgba_hash: hash_bytes(&rgba),
            format_name: name.to_string(),
        });
    }

    // 2. 回退 DIB：先 CF_DIBV5，获取或解码失败都继续尝试 CF_DIB。
    for (format, name) in [(CF_DIBV5, "CF_DIBV5"), (CF_DIB, "CF_DIB")] {
        let fmt = u32::from(format.0);
        if unsafe { IsClipboardFormatAvailable(fmt) }.is_err() {
            continue;
        }
        let Ok(handle) = (unsafe { GetClipboardData(fmt) }) else {
            continue;
        };
        let dib = unsafe { read_global_bytes(handle) };
        if dib.is_empty() || dib.len() > MAX_GLOBAL_BYTES {
            continue;
        }
        let Some((width, height, rgba)) = dib_to_rgba(&dib) else {
            crate::log::capture(format_args!(
                "image: {name} 解码失败 size={}，继续回退",
                dib.len()
            ));
            continue;
        };
        let png = encode_rgba(width, height, &rgba);
        if png.is_empty() {
            crate::log::capture(format_args!("image: {name} 转 PNG 失败 {width}x{height}"));
            continue;
        }
        return Some(CapturedImage {
            bytes: png,
            extension: "png".to_string(),
            width,
            height,
            rgba_hash: hash_bytes(&rgba),
            format_name: name.to_string(),
        });
    }

    None
}

unsafe fn read_files_open() -> Vec<String> {
    unsafe {
        if IsClipboardFormatAvailable(u32::from(CF_HDROP.0)).is_err() {
            return Vec::new();
        }
        let Ok(handle) = GetClipboardData(u32::from(CF_HDROP.0)) else {
            return Vec::new();
        };
        let bytes = read_global_bytes(handle);
        if let Some(paths) = parse_hdrop(&bytes) {
            return paths;
        }
        // 回退 DragQueryFileW（例如真正的 ANSI 非 UTF-8 中文路径）。
        let mut out = Vec::new();
        let hdrop = HDROP(handle.0);
        let count = DragQueryFileW(hdrop, u32::MAX, None);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, None) as usize;
            if len == 0 {
                continue;
            }
            let mut buf = vec![0u16; len + 1];
            let got = DragQueryFileW(hdrop, i, Some(&mut buf));
            if got > 0 {
                let text = OsString::from_wide(&buf[..got as usize])
                    .to_string_lossy()
                    .into_owned();
                out.push(text);
            }
        }
        out
    }
}

/// 解析 `DROPFILES` 内存块；兼容部分应用写入 UTF-16 却未设置 `fWide` 的情况。
/// 若为纯 ANSI（`f_wide == 0` 且字节特征非 UTF-16）且含非 ASCII 字节，返回 `None` 交给 `DragQueryFileW`。
fn parse_hdrop(bytes: &[u8]) -> Option<Vec<String>> {
    const HEADER: usize = std::mem::size_of::<DROPFILES>();
    if bytes.len() < HEADER {
        return None;
    }
    let p_files = u32::from_le_bytes(bytes[0..4].try_into().ok()?) as usize;
    let f_wide = i32::from_le_bytes(bytes[HEADER - 4..HEADER].try_into().ok()?);
    if p_files < HEADER || p_files > bytes.len() {
        return None;
    }
    let list = &bytes[p_files..];
    let wide = f_wide != 0 || sniff_wide(list);
    let mut paths = Vec::new();
    if wide {
        let mut current: Vec<u16> = Vec::new();
        for chunk in list.chunks_exact(2) {
            let unit = u16::from_le_bytes([chunk[0], chunk[1]]);
            if unit == 0 {
                if current.is_empty() {
                    break;
                }
                paths.push(String::from_utf16_lossy(&current));
                current.clear();
            } else {
                current.push(unit);
            }
        }
    } else {
        let mut current: Vec<u8> = Vec::new();
        for &byte in list {
            if byte == 0 {
                if current.is_empty() {
                    break;
                }
                // 含非 ASCII 字节时交回 DragQueryFileW 按系统代码页转换
                if !current.is_ascii() {
                    return None;
                }
                paths.push(String::from_utf8_lossy(&current).into_owned());
                current.clear();
            } else {
                current.push(byte);
            }
        }
    }
    if paths.is_empty() { None } else { Some(paths) }
}

fn sniff_wide(list: &[u8]) -> bool {
    let mut pairs = 0;
    let mut nonzero_low = false;
    for pair in list.chunks_exact(2).take(8) {
        if pair[1] != 0 {
            return false;
        }
        if pair[0] != 0 {
            nonzero_low = true;
        }
        pairs += 1;
    }
    pairs > 0 && nonzero_low
}

unsafe fn read_global_bytes(handle: HANDLE) -> Vec<u8> {
    if handle.is_invalid() {
        return Vec::new();
    }
    unsafe {
        let hglobal = HGLOBAL(handle.0);
        let size = GlobalSize(hglobal);
        if size == 0 || size > MAX_GLOBAL_BYTES {
            if size > MAX_GLOBAL_BYTES {
                crate::log::capture(format_args!(
                    "read_global: 跳过超大内存块 size={size}"
                ));
            }
            return Vec::new();
        }
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            return Vec::new();
        }
        let bytes = std::slice::from_raw_parts(ptr as *const u8, size).to_vec();
        let _ = GlobalUnlock(hglobal);
        bytes
    }
}

unsafe fn set_global_bytes(format: u32, bytes: &[u8]) -> bool {
    unsafe {
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) else {
            crate::log::capture(format_args!("write: GlobalAlloc 失败 fmt={format}"));
            return false;
        };
        let ptr = GlobalLock(hmem);
        if ptr.is_null() {
            let _ = GlobalFree(Some(hmem));
            crate::log::capture(format_args!("write: GlobalLock 失败 fmt={format}"));
            return false;
        }
        if !bytes.is_empty() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
        } else {
            *(ptr as *mut u8) = 0;
        }
        let _ = GlobalUnlock(hmem);
        if let Err(err) = SetClipboardData(format, Some(HANDLE(hmem.0))) {
            let _ = GlobalFree(Some(hmem));
            crate::log::capture(format_args!("write: SetClipboardData 失败 fmt={format}: {err}"));
            return false;
        }
        true
    }
}

fn build_hdrop_bytes(paths: &[String]) -> Vec<u8> {
    let header = std::mem::size_of::<DROPFILES>();
    let mut bytes = vec![0u8; header];
    let drop = DROPFILES {
        pFiles: header as u32,
        pt: POINT::default(),
        fNC: false.into(),
        fWide: true.into(),
    };
    unsafe {
        std::ptr::copy_nonoverlapping(
            &drop as *const DROPFILES as *const u8,
            bytes.as_mut_ptr(),
            header,
        );
    }
    for path in paths {
        for unit in path.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        bytes.extend_from_slice(&[0u8, 0u8]);
    }
    bytes.extend_from_slice(&[0u8, 0u8]);
    bytes
}

pub fn set_text(text: &str) -> bool {
    let _own = begin_own_write();
    let utf16 = wide(text);
    let bytes: Vec<u8> = utf16.iter().flat_map(|u| u.to_le_bytes()).collect();
    unsafe {
        if !open_clipboard_with_retry() {
            return false;
        }
        let _ = EmptyClipboard();
        let ok = set_global_bytes(u32::from(CF_UNICODETEXT.0), &bytes);
        let _ = CloseClipboard();
        ok
    }
}

pub fn set_files(paths: &[String]) -> bool {
    if paths.is_empty() {
        return false;
    }
    let _own = begin_own_write();
    let bytes = build_hdrop_bytes(paths);
    unsafe {
        if !open_clipboard_with_retry() {
            return false;
        }
        let _ = EmptyClipboard();
        let ok = set_global_bytes(u32::from(CF_HDROP.0), &bytes);
        let _ = CloseClipboard();
        ok
    }
}

/// 将图片原字节写回剪贴板：
/// - 写入对应的原始编码格式（GIF/PNG/JPEG/WebP）；
/// - GIF 额外生成临时 `.gif` 文件并写入 `CF_HDROP`（提升聊天软件动图粘贴兼容性）；
/// - 始终写入 `CF_DIB` 作为通用兜底。
pub fn set_image(bytes: &[u8], fallback_ext: &str) -> bool {
    let ext = image_extension_from_magic(bytes).unwrap_or(fallback_ext);
    let Some((width, height, rgba)) = decode_to_rgba(bytes) else {
        crate::log::capture(format_args!("write_image: 解码失败 ext={ext} len={}", bytes.len()));
        return false;
    };
    if width == 0 || height == 0 {
        return false;
    }
    let dib = rgba_to_dib(&rgba, width, height);

    let gif_temp_path = if ext == "gif" {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let path = std::env::temp_dir().join(format!("NonsClip_GIF_{ts}.gif"));
        std::fs::write(&path, bytes)
            .ok()
            .map(|()| path.to_string_lossy().into_owned())
    } else {
        None
    };

    let format_names: &[&str] = match ext {
        "gif" => &[
            "GIF",
            "Animated GIF",
            "gif",
            "image/gif",
            "Graphics Interchange Format",
        ],
        "png" => &["PNG", "image/png"],
        "jpg" | "jpeg" => &["JFIF", "JPEG", "image/jpeg"],
        "webp" => &["WebP", "image/webp"],
        _ => &[],
    };

    let _own = begin_own_write();
    unsafe {
        if !open_clipboard_with_retry() {
            return false;
        }
        let _ = EmptyClipboard();

        if let Some(ref path) = gif_temp_path {
            let hdrop = build_hdrop_bytes(std::slice::from_ref(path));
            let _ = set_global_bytes(u32::from(CF_HDROP.0), &hdrop);
        }

        for name in format_names {
            let name_w = wide(name);
            let fmt = RegisterClipboardFormatW(PCWSTR(name_w.as_ptr()));
            if fmt != 0 {
                let _ = set_global_bytes(fmt, bytes);
            }
        }

        let ok = set_global_bytes(u32::from(CF_DIB.0), &dib);
        let _ = CloseClipboard();
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hdrop_bytes(paths: &[&str], wide_flag: bool) -> Vec<u8> {
        let header = std::mem::size_of::<DROPFILES>();
        let mut bytes = vec![0u8; header];
        bytes[0..4].copy_from_slice(&(header as u32).to_le_bytes());
        bytes[16..20].copy_from_slice(&(wide_flag as i32).to_le_bytes());
        for path in paths {
            if wide_flag {
                for unit in path.encode_utf16() {
                    bytes.extend_from_slice(&unit.to_le_bytes());
                }
                bytes.extend_from_slice(&[0, 0]);
            } else {
                bytes.extend_from_slice(path.as_bytes());
                bytes.push(0);
            }
        }
        bytes.push(0);
        if wide_flag {
            bytes.push(0);
        }
        bytes
    }

    #[test]
    fn hdrop_round_trip_and_missing_fwide_detection() {
        let paths = vec![
            r"F:\备份\新建文件夹".to_string(),
            r"D:\报告.docx".to_string(),
        ];
        let bytes = build_hdrop_bytes(&paths);
        assert_eq!(parse_hdrop(&bytes), Some(paths));

        let mut no_flag = hdrop_bytes(&[r"C:\code\test\demo"], true);
        no_flag[16..20].copy_from_slice(&0i32.to_le_bytes());
        assert_eq!(parse_hdrop(&no_flag), Some(vec![r"C:\code\test\demo".into()]));

        let ansi = hdrop_bytes(&[r"C:\folder\a.txt"], false);
        assert_eq!(parse_hdrop(&ansi), Some(vec![r"C:\folder\a.txt".into()]));
    }

    #[test]
    fn detects_image_only_html_fragments() {
        assert!(html_is_image_only(r#"<img src="https://example.com/a.png">"#));
        assert!(html_is_image_only(r#"<div>&nbsp;<img src="blob:x"/></div>"#));
        assert!(!html_is_image_only(r#"<p>Hello</p><img src="a.png">"#));
        assert!(!html_is_image_only(r#"<table><tr><td>1</td></tr></table>"#));
    }

    #[test]
    fn parses_cf_html_fragment() {
        let raw = b"Version:0.9\r\n<!--StartFragment--><p>Hello</p><!--EndFragment-->";
        assert_eq!(parse_cf_html(raw).as_deref(), Some("<p>Hello</p>"));
    }
}
