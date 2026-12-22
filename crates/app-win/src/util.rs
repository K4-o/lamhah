use lamhah_core::config::AccentColor;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, TRUE};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, GetDC, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
    KEY_READ, REG_DWORD, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Shell::{FOLDERID_RoamingAppData, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, LoadIconW, HICON, ICONINFO, IDI_APPLICATION,
};

const CF_UNICODETEXT: u32 = 13;

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn get_config_path() -> PathBuf {
    unsafe {
        if let Ok(pwstr) = SHGetKnownFolderPath(&FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, None) {
            let s = pwstr_to_string(pwstr);
            CoTaskMemFree(Some(pwstr.0 as *const c_void));
            if !s.is_empty() {
                return PathBuf::from(s).join("Lamhah").join("config.json");
            }
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join("Lamhah").join("config.json");
    }
    PathBuf::from("lamhah_config.json")
}

unsafe fn pwstr_to_string(p: PWSTR) -> String {
    if p.0.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *p.0.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p.0, len))
}

pub fn is_windows_dark_mode() -> bool {
    unsafe {
        let subkey = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let valname = to_wide("AppsUseLightTheme");
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_ok()
        {
            let mut data: u32 = 0;
            let mut size = std::mem::size_of::<u32>() as u32;
            let mut ty = REG_VALUE_TYPE::default();
            let res = RegQueryValueExW(
                hkey,
                PCWSTR(valname.as_ptr()),
                None,
                Some(&mut ty),
                Some(&mut data as *mut u32 as *mut u8),
                Some(&mut size),
            );
            let _ = RegCloseKey(hkey);
            if res.is_ok() && ty == REG_DWORD {
                return data == 0;
            }
        }
    }
    true
}

pub fn windows_build_number() -> u32 {
    unsafe {
        let subkey = to_wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        let valname = to_wide("CurrentBuildNumber");
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_ok()
        {
            let mut buf = [0u16; 32];
            let mut size = (buf.len() * 2) as u32;
            let mut ty = REG_VALUE_TYPE::default();
            let res = RegQueryValueExW(
                hkey,
                PCWSTR(valname.as_ptr()),
                None,
                Some(&mut ty),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut size),
            );
            let _ = RegCloseKey(hkey);
            if res.is_ok() && ty == REG_SZ {
                return from_wide(&buf).trim().parse::<u32>().unwrap_or(19045);
            }
        }
    }
    19045
}

pub fn is_windows_11() -> bool {
    windows_build_number() >= 22000
}

pub fn copy_text_to_clipboard(hwnd: HWND, text: &str) -> bool {
    let wide = to_wide(text);
    let byte_len = wide.len() * 2;
    unsafe {
        // Retry briefly if another app holds clipboard momentarily
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(hwnd).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if !opened {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) else {
            let _ = CloseClipboard();
            return false;
        };
        let dst = GlobalLock(hmem) as *mut u16;
        if dst.is_null() {
            let _ = GlobalFree(hmem);
            let _ = CloseClipboard();
            return false;
        }
        ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
        let _ = GlobalUnlock(hmem);

        let ok = SetClipboardData(CF_UNICODETEXT, HANDLE(hmem.0)).is_ok();
        if !ok {
            let _ = GlobalFree(HGLOBAL(hmem.0));
        }
        let _ = CloseClipboard();
        ok
    }
}

/// Generates a crisp, airy 32x32 ARGB icon tinted with the user's chosen AccentColor.
pub fn create_app_icon(accent: AccentColor) -> HICON {
    const SIZE: i32 = 32;
    let (ar, ag, ab) = accent.rgb();
    let (hr, hg, hb) = accent.hover_rgb();
    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE,
                biHeight: -SIZE, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut c_void = ptr::null_mut();
        let screen_dc = GetDC(HWND::default());
        let hbm_color = match CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
        {
            Ok(b) => b,
            Err(_) => {
                let _ = ReleaseDC(HWND::default(), screen_dc);
                return LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
            }
        };
        let _ = ReleaseDC(HWND::default(), screen_dc);

        if !bits.is_null() {
            let px = std::slice::from_raw_parts_mut(bits as *mut u8, (SIZE * SIZE * 4) as usize);
            let radius = 8.5_f32;
            let s = SIZE as f32;

            for y in 0..SIZE {
                for x in 0..SIZE {
                    let fx = x as f32 + 0.5;
                    let fy = y as f32 + 0.5;

                    // Soft modern squircle-like rounded badge
                    let cx = fx - s * 0.5;
                    let cy = fy - s * 0.5;
                    let half = s * 0.5 - 1.5 - radius;
                    let qx = cx.abs() - half;
                    let qy = cy.abs() - half;
                    let dist = (qx.max(0.0).hypot(qy.max(0.0))) + qx.max(qy).min(0.0) - radius;

                    let alpha = (0.5 - dist).clamp(0.0, 1.0);
                    let idx = ((y * SIZE + x) * 4) as usize;

                    if alpha <= 0.001 {
                        px[idx] = 0;
                        px[idx + 1] = 0;
                        px[idx + 2] = 0;
                        px[idx + 3] = 0;
                        continue;
                    }

                    // Airy subtle diagonal gradient from rich accent to soft highlight
                    let t = ((fx + fy) / (2.0 * s)).clamp(0.0, 1.0);
                    let r1 = (ar as f32 * 0.85).max(0.0);
                    let g1 = (ag as f32 * 0.85).max(0.0);
                    let b1 = (ab as f32 * 0.85).max(0.0);
                    let r2 = (hr as f32 * 1.08).min(255.0);
                    let g2 = (hg as f32 * 1.08).min(255.0);
                    let b2 = (hb as f32 * 1.08).min(255.0);

                    let mut r = r1 + t * (r2 - r1);
                    let mut g = g1 + t * (g2 - g1);
                    let mut b = b1 + t * (b2 - b1);

                    // Minimalist thin 1.5px viewfinder corners + airy 4-point sparkle in center
                    let ax = cx.abs();
                    let ay = cy.abs();
                    let in_corner = ((ax >= 7.0 && ax <= 9.0 && ay >= 4.0 && ay <= 9.0)
                        || (ay >= 7.0 && ay <= 9.0 && ax >= 4.0 && ax <= 9.0))
                        && (ax >= 4.0 && ay >= 4.0);

                    // Featherlight 4-point star/sparkle ("لمحة" = glimpse/flash!)
                    let star = (ax * ay).sqrt() + (ax + ay) * 0.28;
                    let in_sparkle = star <= 3.3 && ax <= 5.2 && ay <= 5.2;

                    if in_corner || in_sparkle {
                        r = 255.0;
                        g = 255.0;
                        b = 255.0;
                    }

                    let a_byte = (alpha * 255.0).round() as u8;
                    px[idx] = (b * alpha).round() as u8;
                    px[idx + 1] = (g * alpha).round() as u8;
                    px[idx + 2] = (r * alpha).round() as u8;
                    px[idx + 3] = a_byte;
                }
            }
        }

        let mask_bytes = vec![0u8; ((SIZE * SIZE) / 8) as usize];
        let hbm_mask: HBITMAP = CreateBitmap(SIZE, SIZE, 1, 1, Some(mask_bytes.as_ptr() as *const _));

        let info = ICONINFO {
            fIcon: TRUE,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let icon = CreateIconIndirect(&info)
            .ok()
            .filter(|h| !h.is_invalid())
            .unwrap_or_else(|| LoadIconW(None, IDI_APPLICATION).unwrap_or_default());
        let _ = DeleteObject(hbm_color);
        let _ = DeleteObject(hbm_mask);
        icon
    }
}
