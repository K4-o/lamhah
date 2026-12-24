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

/// Generates the signature 32x32 supersampled deep-blue/violet ARGB logo (matching `assets/lamhah.ico`)
/// with a subtle companion spark tinted by the user's chosen `AccentColor`.
pub fn create_app_icon(accent: AccentColor) -> HICON {
    const SIZE: i32 = 32;
    const SS: i32 = 3;
    let (ar, ag, ab) = accent.rgb();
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
            let inv_size = 1.0_f32 / SIZE as f32;
            let inv_ss2 = 1.0_f32 / (SS * SS) as f32;
            let star_lim = 0.38_f32.powf(0.58);
            let cap_angles: [f32; 4] = [-2.88, -1.56, 0.26, 1.58];
            let cap_pts: [(f32, f32); 4] = cap_angles.map(|a| (0.57 * a.cos(), 0.57 * a.sin()));

            for y in 0..SIZE {
                for x in 0..SIZE {
                    let mut acc_r = 0.0_f32;
                    let mut acc_g = 0.0_f32;
                    let mut acc_b = 0.0_f32;
                    let mut acc_a = 0.0_f32;

                    for sy in 0..SS {
                        let ny = ((y as f32 + (sy as f32 + 0.5) / SS as f32) * inv_size) * 2.0 - 1.0;
                        for sx in 0..SS {
                            let nx = ((x as f32 + (sx as f32 + 0.5) / SS as f32) * inv_size) * 2.0 - 1.0;
                            let ax = nx.abs();
                            let ay = ny.abs();

                            // Squircle SDF
                            let half = 0.90_f32;
                            let rad = 0.36_f32;
                            let qx = (ax - (half - rad)).max(0.0);
                            let qy = (ay - (half - rad)).max(0.0);
                            let sq_dist = qx.hypot(qy)
                                + (ax - (half - rad)).max(ay - (half - rad)).min(0.0)
                                - rad;
                            if sq_dist > 0.0 {
                                continue;
                            }

                            // Signature deep midnight-blue -> royal indigo -> electric violet gradient
                            let u = (nx + 1.0) * 0.5;
                            let v = (ny + 1.0) * 0.5;
                            let diag = (u * 0.65 + (1.0 - v) * 0.55).clamp(0.0, 1.0);
                            let (mut r, mut g, mut b) = if diag < 0.5 {
                                let t = diag * 2.0;
                                (18.0 + t * 36.0, 22.0 + t * 30.0, 68.0 + t * 114.0)
                            } else {
                                let t = (diag - 0.5) * 2.0;
                                (54.0 + t * 80.0, 52.0 + t * 34.0, 182.0 + t * 64.0)
                            };

                            // Subtle radial glow
                            let gx = nx - 0.16;
                            let gy = ny + 0.16;
                            let glow = (-(gx * gx + gy * gy) * 3.0).exp() * 0.34;
                            r = (r + glow * 125.0).min(255.0);
                            g = (g + glow * 130.0).min(255.0);
                            b = (b + glow * 255.0).min(255.0);

                            // Delicate inner glass rim
                            if sq_dist > -0.055 {
                                r = r * 0.76 + 218.0 * 0.24;
                                g = g * 0.76 + 226.0 * 0.24;
                                b = b * 0.76 + 255.0 * 0.24;
                            }

                            // Twin optical aperture arcs
                            let rad_c = nx.hypot(ny);
                            let ang = ny.atan2(nx);
                            let ring_dist = (rad_c - 0.57).abs();
                            let in_tl = (-2.88..=-1.56).contains(&ang);
                            let in_br = (0.26..=1.58).contains(&ang);
                            let arc_w = 0.072_f32;
                            let mut cap_dist = 99.0_f32;
                            for (cx2, cy2) in cap_pts {
                                let d = (nx - cx2).hypot(ny - cy2);
                                if d < cap_dist {
                                    cap_dist = d;
                                }
                            }
                            let in_arc = ((in_tl || in_br) && ring_dist <= arc_w) || cap_dist <= arc_w;

                            // Centered 4-point luminous prism star
                            let star_val = (ax + 1e-6).powf(0.58) + (ay + 1e-6).powf(0.58);
                            let in_star = star_val <= star_lim;

                            // Companion spark dot subtly harmonized with user accent
                            let in_spark = (nx - 0.41).hypot(ny + 0.41) <= 0.095;

                            if in_star {
                                r = 252.0;
                                g = 253.0;
                                b = 255.0;
                            } else if in_spark {
                                r = (ar as f32 * 0.45 + 150.0).min(255.0);
                                g = (ag as f32 * 0.45 + 165.0).min(255.0);
                                b = (ab as f32 * 0.45 + 185.0).min(255.0);
                            } else if in_arc {
                                r = 232.0;
                                g = 236.0;
                                b = 255.0;
                            }

                            acc_r += r;
                            acc_g += g;
                            acc_b += b;
                            acc_a += 1.0;
                        }
                    }

                    let idx = ((y * SIZE + x) * 4) as usize;
                    let alpha = (acc_a * inv_ss2).clamp(0.0, 1.0);
                    if alpha <= 0.002 {
                        px[idx] = 0;
                        px[idx + 1] = 0;
                        px[idx + 2] = 0;
                        px[idx + 3] = 0;
                    } else {
                        let inv_cnt = 1.0 / acc_a;
                        let r = acc_r * inv_cnt;
                        let g = acc_g * inv_cnt;
                        let b = acc_b * inv_cnt;
                        px[idx] = (b * alpha).round().clamp(0.0, 255.0) as u8;
                        px[idx + 1] = (g * alpha).round().clamp(0.0, 255.0) as u8;
                        px[idx + 2] = (r * alpha).round().clamp(0.0, 255.0) as u8;
                        px[idx + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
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
