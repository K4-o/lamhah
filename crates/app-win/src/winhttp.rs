use crate::util::to_wide;
use lamhah_core::http::{HttpClient, HttpRequest, HttpResponse};
use std::ffi::c_void;
use std::ptr;
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_FLAG_SECURE,
    WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const MAX_DOWNLOAD_BYTES: usize = 32 * 1024 * 1024;

struct WinHttpHandle(*mut c_void);

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

pub struct WinHttpClient;

impl WinHttpClient {
    pub fn new() -> Self {
        Self
    }

    pub fn send_with_limit(
        &self,
        req: &HttpRequest,
        max_bytes: usize,
    ) -> Result<HttpResponse, String> {
        let parsed = parse_url(&req.url)?;
        let ua = to_wide(concat!("Lamhah/", env!("CARGO_PKG_VERSION")));
        let host_w = to_wide(&parsed.host);
        let method_w = to_wide(&req.method);
        let path_w = to_wide(&parsed.path_and_query);

        unsafe {
            let session_raw = WinHttpOpen(
                PCWSTR(ua.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
            if session_raw.is_null() {
                return Err("WinHttpOpen failed".to_string());
            }
            let session = WinHttpHandle(session_raw);

            let timeout = req.timeout_ms.clamp(2000, 60000) as i32;
            let _ = WinHttpSetTimeouts(session.0, timeout, timeout, timeout, timeout);

            let connect_raw = WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), parsed.port, 0);
            if connect_raw.is_null() {
                return Err("WinHttpConnect failed".to_string());
            }
            let connect = WinHttpHandle(connect_raw);

            let flags = if parsed.is_https {
                WINHTTP_FLAG_SECURE
            } else {
                WINHTTP_OPEN_REQUEST_FLAGS(0)
            };

            let request_raw = WinHttpOpenRequest(
                connect.0,
                PCWSTR(method_w.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                ptr::null(),
                flags,
            );
            if request_raw.is_null() {
                return Err("WinHttpOpenRequest failed".to_string());
            }
            let request = WinHttpHandle(request_raw);

            for (k, v) in &req.headers {
                // Sanitize CRLF to prevent header injection if user pastes multiline keys
                let safe_k: String = k.chars().filter(|&c| c != '\r' && c != '\n').collect();
                let safe_v: String = v.chars().filter(|&c| c != '\r' && c != '\n').collect();
                let line: Vec<u16> = format!("{safe_k}: {safe_v}\r\n").encode_utf16().collect();
                let _ = WinHttpAddRequestHeaders(
                    request.0,
                    &line,
                    WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
                );
            }

            let (body_ptr, body_len) = match &req.body {
                Some(b) if !b.is_empty() => (Some(b.as_ptr() as *const c_void), b.len() as u32),
                _ => (None, 0),
            };

            WinHttpSendRequest(request.0, None, body_ptr, body_len, body_len, 0)
                .map_err(|e| format!("فشل إرسال الطلب: {}", e.message()))?;

            WinHttpReceiveResponse(request.0, ptr::null_mut())
                .map_err(|e| format!("فشل استقبال الاستجابة: {}", e.message()))?;

            let mut status_code: u32 = 0;
            let mut status_len = std::mem::size_of::<u32>() as u32;
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status_code as *mut u32 as *mut c_void),
                &mut status_len,
                ptr::null_mut(),
            )
            .map_err(|e| format!("فشل قراءة رمز الحالة: {}", e.message()))?;

            let mut body = Vec::new();
            loop {
                let mut avail: u32 = 0;
                WinHttpQueryDataAvailable(request.0, &mut avail)
                    .map_err(|e| format!("WinHttpQueryDataAvailable: {}", e.message()))?;
                if avail == 0 {
                    break;
                }
                if body.len() + avail as usize > max_bytes {
                    return Err("حجم الاستجابة كبير جداً".to_string());
                }
                let start = body.len();
                body.resize(start + avail as usize, 0);
                let mut read: u32 = 0;
                WinHttpReadData(
                    request.0,
                    body[start..].as_mut_ptr() as *mut c_void,
                    avail,
                    &mut read,
                )
                .map_err(|e| format!("WinHttpReadData: {}", e.message()))?;
                body.truncate(start + read as usize);
                if read == 0 {
                    break;
                }
            }

            Ok(HttpResponse {
                status: status_code as u16,
                body,
            })
        }
    }

    pub fn download_file_bytes(&self, url: &str) -> Result<Vec<u8>, String> {
        let req = HttpRequest {
            method: "GET".to_string(),
            url: url.to_string(),
            headers: vec![("Accept".to_string(), "application/octet-stream".to_string())],
            body: None,
            timeout_ms: 45_000,
        };
        let resp = self.send_with_limit(&req, MAX_DOWNLOAD_BYTES)?;
        if !(200..300).contains(&resp.status) {
            return Err(format!("فشل تحميل ملف التحديث (HTTP {})", resp.status));
        }
        Ok(resp.body)
    }
}

struct ParsedUrl {
    is_https: bool,
    host: String,
    port: u16,
    path_and_query: String,
}

fn parse_url(url: &str) -> Result<ParsedUrl, String> {
    let (is_https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("رابط غير مدعوم".to_string());
    };

    let (authority, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], rest[idx..].to_string()),
        None => (rest, "/".to_string()),
    };

    let default_port = if is_https { 443 } else { 80 };
    let (host, port) = if let Some(colon) = authority.rfind(':') {
        let host_part = &authority[..colon];
        let port_str = &authority[colon + 1..];
        if let Ok(p) = port_str.parse::<u16>() {
            (host_part.to_string(), p)
        } else {
            (authority.to_string(), default_port)
        }
    } else {
        (authority.to_string(), default_port)
    };

    if host.is_empty() {
        return Err("عنوان الخادم فارغ".to_string());
    }

    Ok(ParsedUrl {
        is_https,
        host,
        port,
        path_and_query,
    })
}

impl HttpClient for WinHttpClient {
    fn send(&self, req: &HttpRequest) -> Result<HttpResponse, String> {
        self.send_with_limit(req, MAX_RESPONSE_BYTES)
    }
}
