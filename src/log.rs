//! 日志：调试日志（`NONSCLIP_DEBUG`）与默认开启的采集诊断日志（`%APPDATA%\nonsclip\capture.log`，不含剪贴板正文）。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_CAPTURE_LOG_BYTES: u64 = 2 * 1024 * 1024;
static CAPTURE_LOG_LOCK: Mutex<()> = Mutex::new(());

pub fn write(args: std::fmt::Arguments<'_>) {
    if std::env::var_os("NONSCLIP_DEBUG").is_none() {
        return;
    }
    let path = std::env::temp_dir().join("nonsclip.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{args}");
    }
}

/// 写入不含剪贴板正文的采集与监听诊断日志，超过上限后轮转为 `.old`。
pub fn capture(args: std::fmt::Arguments<'_>) {
    let path = capture_log_path();
    write_bounded(&path, MAX_CAPTURE_LOG_BYTES, format_timestamp(), args);
}

fn capture_log_path() -> PathBuf {
    crate::model::data_dir().join("capture.log")
}

fn write_bounded(path: &Path, max_bytes: u64, timestamp: String, args: std::fmt::Arguments<'_>) {
    let _guard = CAPTURE_LOG_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::metadata(path).is_ok_and(|meta| meta.len() >= max_bytes) {
        let backup = path.with_extension("log.old");
        let _ = std::fs::remove_file(&backup);
        let _ = std::fs::rename(path, backup);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "[{timestamp}] {args}");
    }
}

fn format_timestamp() -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let total_secs = dur.as_secs() as i64;
    let millis = dur.subsec_millis();
    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_capture_log_when_exceeding_limit() {
        let dir = std::env::temp_dir().join(format!(
            "nonsclip-log-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let path = dir.join("capture.log");
        write_bounded(&path, 20, "2026-01-01T00:00:00.000Z".into(), format_args!("first entry"));
        write_bounded(&path, 20, "2026-01-01T00:00:01.000Z".into(), format_args!("second entry"));
        let backup = path.with_extension("log.old");
        assert!(backup.exists(), "should rotate old log");
        let current = std::fs::read_to_string(&path).unwrap();
        assert!(current.contains("second entry"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
