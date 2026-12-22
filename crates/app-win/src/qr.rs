use crate::capture::BgraImage;
use crate::util::to_wide;
use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Attempts to decode a QR code from an in-RAM BGRA image.
/// Skips wide single-line text strips in 0ms; supports small QR upscaling and inverted dark-mode QRs.
pub fn try_decode_qr(img: &BgraImage) -> Option<String> {
    let w = img.width as usize;
    let h = img.height as usize;
    if w < 32 || h < 32 {
        return None;
    }
    // Fast skip for wide text lines (e.g. 400x36) so normal text translation pays 0ms overhead
    let min_d = w.min(h);
    let max_d = w.max(h);
    if min_d * 3 < max_d {
        return None;
    }

    let mut gray = Vec::with_capacity(w * h);
    for px in img.pixels.chunks_exact(4) {
        let b = px[0] as u32;
        let g = px[1] as u32;
        let r = px[2] as u32;
        gray.push(((r * 77 + g * 150 + b * 29) >> 8) as u8);
    }

    if let Some(decoded) = decode_gray(&gray, w, h) {
        return Some(decoded);
    }

    // Retry with 2x upscaling for tiny on-screen QR codes
    if w < 180 || h < 180 {
        let (up, uw, uh) = upscale_gray_2x(&gray, w, h);
        if let Some(decoded) = decode_gray(&up, uw, uh) {
            return Some(decoded);
        }
        let inv_up: Vec<u8> = up.iter().map(|&v| 255 - v).collect();
        if let Some(decoded) = decode_gray(&inv_up, uw, uh) {
            return Some(decoded);
        }
    } else {
        // Support inverted white-on-black QR codes in dark-mode apps
        let inv: Vec<u8> = gray.iter().map(|&v| 255 - v).collect();
        if let Some(decoded) = decode_gray(&inv, w, h) {
            return Some(decoded);
        }
    }

    None
}

fn decode_gray(gray: &[u8], w: usize, h: usize) -> Option<String> {
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| gray[y * w + x]);
    let grids = prepared.detect_grids();
    for grid in grids {
        if let Ok((_meta, content)) = grid.decode() {
            let trimmed = content.trim().to_string();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

fn upscale_gray_2x(src: &[u8], sw: usize, sh: usize) -> (Vec<u8>, usize, usize) {
    let dw = sw * 2;
    let dh = sh * 2;
    let mut dst = vec![0u8; dw * dh];
    for y in 0..sh {
        let srow = y * sw;
        let drow0 = (y * 2) * dw;
        let drow1 = (y * 2 + 1) * dw;
        for x in 0..sw {
            let v = src[srow + x];
            dst[drow0 + x * 2] = v;
            dst[drow0 + x * 2 + 1] = v;
            dst[drow1 + x * 2] = v;
            dst[drow1 + x * 2 + 1] = v;
        }
    }
    (dst, dw, dh)
}

/// Strictly validates that a decoded QR payload is an http(s) URL before allowing 1-click open.
pub fn is_safe_http_url(s: &str) -> bool {
    let t = s.trim();
    if t.len() < 10 || t.len() > 2048 {
        return false;
    }
    if t.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

/// Opens a strictly validated http(s) URL in the user's default browser.
pub fn open_safe_url(url: &str) -> bool {
    if !is_safe_http_url(url) {
        return false;
    }
    let verb = to_wide("open");
    let target = to_wide(url.trim());
    unsafe {
        let res = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        (res.0 as isize) > 32
    }
}
