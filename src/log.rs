//! 调试日志：仅在设置环境变量 `CCLIP_DEBUG` 时写入 `%TEMP%\cclip.log`。

use std::io::Write;

pub fn write(args: std::fmt::Arguments<'_>) {
    if std::env::var_os("CCLIP_DEBUG").is_none() {
        return;
    }
    let path = std::env::temp_dir().join("cclip.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{args}");
    }
}
