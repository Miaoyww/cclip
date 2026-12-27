//! WinHTTP：GET 下载（支持进度回调）。

use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
};
use windows::core::PCWSTR;

use super::wide;

// ---------------------------------------------------------------------------
// WinHTTP 下载
// ---------------------------------------------------------------------------

struct Url {
    host: String,
    path: String,
    https: bool,
    port: u16,
}

fn parse_url(url: &str) -> Option<Url> {
    let (scheme, rest) = url.split_once("://")?;
    let https = scheme.eq_ignore_ascii_case("https");
    let (host_port, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((host, port)) => (host.to_string(), port.parse().ok()?),
        None => (host_port.to_string(), if https { 443 } else { 80 }),
    };
    Some(Url {
        host,
        path: path.to_string(),
        https,
        port,
    })
}

/// GET 一个 URL，返回完整响应体。`on_progress(已下载, 总大小)` 可为 None。
pub fn http_get(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    http_get_with(url, max_bytes, &mut |_, _| {})
}

pub fn http_get_with(
    url: &str,
    max_bytes: usize,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<Vec<u8>, String> {
    let parsed = parse_url(url).ok_or_else(|| "无效的更新地址".to_string())?;
    unsafe {
        let agent = wide("nonsclip");
        let session = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err("无法初始化网络".into());
        }
        let result = (|| -> Result<Vec<u8>, String> {
            let host = wide(&parsed.host);
            let connect = WinHttpConnect(
                session,
                PCWSTR(host.as_ptr()),
                parsed.port,
                0,
            );
            if connect.is_null() {
                return Err("无法连接服务器".into());
            }
            let verb = wide("GET");
            let path = wide(&parsed.path);
            let flags = if parsed.https {
                WINHTTP_FLAG_SECURE
            } else {
                windows::Win32::Networking::WinHttp::WINHTTP_OPEN_REQUEST_FLAGS(0)
            };
            let request = WinHttpOpenRequest(
                connect,
                PCWSTR(verb.as_ptr()),
                PCWSTR(path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            );
            if request.is_null() {
                let _ = WinHttpCloseHandle(connect);
                return Err("无法创建请求".into());
            }
            let headers = wide("User-Agent: nonsclip\r\nAccept: */*\r\n\r\n");
            let sent = WinHttpSendRequest(
                request,
                Some(&headers[..headers.len() - 1]),
                None,
                0,
                0,
                0,
            );
            let mut body = Vec::new();
            if sent.is_ok() && WinHttpReceiveResponse(request, std::ptr::null_mut()).is_ok() {
                let mut status: u32 = 0;
                let mut status_len = size_of::<u32>() as u32;
                WinHttpQueryHeaders(
                    request,
                    WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                    PCWSTR::null(),
                    Some(&mut status as *mut u32 as *mut core::ffi::c_void),
                    &mut status_len,
                    std::ptr::null_mut(),
                )
                .ok();
                if !(200..300).contains(&status) {
                    let _ = WinHttpCloseHandle(request);
                    let _ = WinHttpCloseHandle(connect);
                    return Err(format!("服务器返回 HTTP {status}"));
                }
                let mut total: u32 = 0;
                let mut total_len = size_of::<u32>() as u32;
                WinHttpQueryHeaders(
                    request,
                    WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
                    PCWSTR::null(),
                    Some(&mut total as *mut u32 as *mut core::ffi::c_void),
                    &mut total_len,
                    std::ptr::null_mut(),
                )
                .ok();
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    let mut available: u32 = 0;
                    if WinHttpQueryDataAvailable(request, &mut available).is_err() {
                        break;
                    }
                    if available == 0 {
                        break;
                    }
                    let want = (available as usize).min(buf.len());
                    let mut read: u32 = 0;
                    if WinHttpReadData(
                        request,
                        buf.as_mut_ptr() as *mut core::ffi::c_void,
                        want as u32,
                        &mut read,
                    )
                    .is_err()
                    {
                        break;
                    }
                    if read == 0 {
                        break;
                    }
                    body.extend_from_slice(&buf[..read as usize]);
                    on_progress(body.len() as u64, total as u64);
                    if body.len() > max_bytes {
                        let _ = WinHttpCloseHandle(request);
                        let _ = WinHttpCloseHandle(connect);
                        return Err("响应过大".into());
                    }
                }
            } else {
                let _ = WinHttpCloseHandle(request);
                let _ = WinHttpCloseHandle(connect);
                return Err("请求失败".into());
            }
            let _ = WinHttpCloseHandle(request);
            let _ = WinHttpCloseHandle(connect);
            Ok(body)
        })();
        let _ = WinHttpCloseHandle(session);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "需要网络"]
    fn http_get_example() {
        let body = http_get("https://www.example.com/", 1 << 20).expect("GET 失败");
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("Example"), "响应内容不符：{text:.80}");
    }
}
