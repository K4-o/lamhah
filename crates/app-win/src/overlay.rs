use crate::capture::{capture_rect_in_ram, BgraImage};
use crate::util::to_wide;
use lamhah_core::config::AccentColor;
use std::ffi::c_void;
use std::ptr;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, CreatePen, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, GetMonitorInfoW, MonitorFromPoint, RoundRect, SelectObject, SetBkMode,
    SetTextColor, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS,
    DT_CENTER, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, HBITMAP, HDC, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PS_SOLID, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetSystemMetrics, GetWindowLongPtrW,
    IsWindowVisible, LoadCursorW, PostMessageW, RegisterClassW, SetCursor, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW,
    GWLP_USERDATA, HMENU, HWND_TOPMOST, IDC_CROSS, IDC_HAND, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_SHOWWINDOW, SW_HIDE, ULW_ALPHA,
    WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_CAPTURECHANGED, WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_SETCURSOR, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

pub const WM_SELECTION_DONE: u32 = WM_APP + 30;
pub const WM_OVERLAY_OPEN_SETTINGS: u32 = WM_APP + 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayMode {
    Translate,
    Screenshot,
}

pub struct SelectionPayload {
    pub rect: RECT,
    pub mode: OverlayMode,
    /// Present in Screenshot mode: cropped directly from the frozen screen frame in RAM!
    pub frozen_crop: Option<BgraImage>,
}

// Premultiplied BGRA u32 colors (little-endian: 0xAA_RR_GG_BB)
const DIM_PIXEL: u32 = 0x28_02_04_08; // airy ~15% dark slate dim
const CLEAR_PIXEL: u32 = 0x01_00_00_00; // invisible 0.4% alpha (keeps hit-testing solid)
const CORNER_PIXEL: u32 = 0xFF_F8_FA_FC; // crisp light corner brackets

const BAR_W: i32 = 204;
const BAR_H: i32 = 36;
const GEAR_SIZE: i32 = 36;

struct OverlayBuffer {
    hdc: HDC,
    hbm: HBITMAP,
    pixels: *mut u32,
    width: i32,
    height: i32,
}

impl OverlayBuffer {
    fn new(width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        unsafe {
            let hdc = CreateCompatibleDC(None);
            if hdc.is_invalid() {
                return None;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = ptr::null_mut();
            let Ok(hbm) = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(hdc);
                return None;
            };
            let _ = SelectObject(hdc, hbm);
            Some(Self {
                hdc,
                hbm,
                pixels: bits as *mut u32,
                width,
                height,
            })
        }
    }
}

impl Drop for OverlayBuffer {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.hbm);
            let _ = DeleteDC(self.hdc);
        }
    }
}

struct ModeBarSprite {
    pixels: Vec<u32>,
    width: i32,
    height: i32,
}

fn tab_rect_local(idx: usize) -> RECT {
    // RTL visual order: rightmost = ترجمة (0), leftmost = لقطة (1)
    let pad = 6;
    let gap = 6;
    let tab_w = (BAR_W - pad * 2 - gap) / 2;
    let visual_col = 1 - idx as i32;
    let left = pad + visual_col * (tab_w + gap);
    RECT {
        left,
        top: 5,
        right: left + tab_w,
        bottom: BAR_H - 5,
    }
}

fn mode_at_local_point(lx: i32, ly: i32) -> Option<OverlayMode> {
    if lx < 0 || lx >= BAR_W || ly < 0 || ly >= BAR_H {
        return None;
    }
    let modes = [OverlayMode::Translate, OverlayMode::Screenshot];
    for (idx, m) in modes.iter().enumerate() {
        let rc = tab_rect_local(idx);
        if lx >= rc.left && lx < rc.right && ly >= rc.top && ly < rc.bottom {
            return Some(*m);
        }
    }
    None
}

impl ModeBarSprite {
    fn render(active: OverlayMode, hovered: Option<OverlayMode>, accent: AccentColor) -> Option<Self> {
        let w = BAR_W;
        let h = BAR_H;
        let buf = OverlayBuffer::new(w, h)?;
        let (ar, ag, ab) = accent.rgb();
        let accent_bgr = accent.colorref();
        unsafe {
            let slice = std::slice::from_raw_parts_mut(buf.pixels, (w * h) as usize);
            // Sleek deep charcoal-slate base RGB
            slice.fill(0x00_16_1B_24);

            let font_name = to_wide("Segoe UI");
            let font = CreateFontW(
                -13,
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                CLEARTYPE_QUALITY.0 as u32,
                (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
                PCWSTR(font_name.as_ptr()),
            );
            let old_font = SelectObject(buf.hdc, font);
            SetBkMode(buf.hdc, TRANSPARENT);

            let tabs = [
                (OverlayMode::Translate, "ترجمة"),
                (OverlayMode::Screenshot, "لقطة"),
            ];

            for (idx, (m, label)) in tabs.iter().enumerate() {
                let mut rc = tab_rect_local(idx);
                let is_active = *m == active;
                let is_hover = hovered == Some(*m);

                // BGR COLORREF for GDI
                let bg_bgr = if is_active {
                    accent_bgr
                } else if is_hover {
                    0x00_3B_2F_26
                } else {
                    0x00_24_1B_16
                };
                let fg_bgr = if is_active {
                    0x00_FF_FF_FF
                } else if is_hover {
                    0x00_FA_F5_F1
                } else {
                    0x00_C0_B2_A2
                };

                if is_active || is_hover {
                    let b = CreateSolidBrush(COLORREF(bg_bgr));
                    let p = CreatePen(PS_SOLID, 1, COLORREF(bg_bgr));
                    let ob = SelectObject(buf.hdc, b);
                    let op = SelectObject(buf.hdc, p);
                    let _ = RoundRect(buf.hdc, rc.left, rc.top, rc.right, rc.bottom, 12, 12);
                    let _ = SelectObject(buf.hdc, ob);
                    let _ = SelectObject(buf.hdc, op);
                    let _ = DeleteObject(b);
                    let _ = DeleteObject(p);
                }

                SetTextColor(buf.hdc, COLORREF(fg_bgr));
                let mut wide = to_wide(label);
                let wlen = wide.len().saturating_sub(1);
                let _ = DrawTextW(
                    buf.hdc,
                    &mut wide[..wlen],
                    &mut rc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
            }

            let _ = SelectObject(buf.hdc, old_font);
            let _ = DeleteObject(font);

            // Convert into airy pill-shaped premultiplied ARGB sprite
            let mut out = vec![0u32; (w * h) as usize];
            let radius = 16.0_f32;
            for y in 0..h {
                for x in 0..w {
                    let fx = x as f32 + 0.5;
                    let fy = y as f32 + 0.5;
                    let cx = fx - w as f32 * 0.5;
                    let cy = fy - h as f32 * 0.5;
                    let hx = w as f32 * 0.5 - 1.0 - radius;
                    let hy = h as f32 * 0.5 - 1.0 - radius;
                    let qx = cx.abs() - hx;
                    let qy = cy.abs() - hy;
                    let dist = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    if cov <= 0.01 {
                        continue;
                    }
                    let idx = (y * w + x) as usize;
                    let raw = slice[idx];
                    let is_border = dist > -1.1;
                    let (r, g, b, alpha) = if is_border {
                        (ar as f32, ag as f32, ab as f32, 0.55 * cov)
                    } else {
                        let rb = ((raw >> 16) & 0xFF) as f32;
                        let gb = ((raw >> 8) & 0xFF) as f32;
                        let bb = (raw & 0xFF) as f32;
                        (rb, gb, bb, 0.93 * cov)
                    };
                    let a8 = (alpha * 255.0).round() as u32;
                    let r8 = (r * alpha).round() as u32;
                    let g8 = (g * alpha).round() as u32;
                    let b8 = (b * alpha).round() as u32;
                    out[idx] = (a8 << 24) | (r8 << 16) | (g8 << 8) | b8;
                }
            }
            Some(Self {
                pixels: out,
                width: w,
                height: h,
            })
        }
    }
}

struct GearButtonSprite {
    pixels: Vec<u32>,
    size: i32,
}

impl GearButtonSprite {
    /// Draws an airy, frosted circular button with a thin minimalist 8-tooth gear ring.
    fn render(hovered: bool, accent: AccentColor) -> Self {
        let s = GEAR_SIZE;
        let mut out = vec![0u32; (s * s) as usize];
        let half = s as f32 * 0.5;
        let circle_r = half - 1.2;
        let (ar, ag, ab) = accent.rgb();

        let (bg_r, bg_g, bg_b, bg_a) = if hovered {
            (38.0_f32, 48.0_f32, 64.0_f32, 0.95_f32)
        } else {
            (22.0_f32, 27.0_f32, 36.0_f32, 0.92_f32)
        };
        let (fg_r, fg_g, fg_b) = if hovered {
            (255.0_f32, 255.0_f32, 255.0_f32)
        } else {
            (208.0_f32, 218.0_f32, 232.0_f32)
        };

        for y in 0..s {
            for x in 0..s {
                let fx = x as f32 + 0.5 - half;
                let fy = y as f32 + 0.5 - half;
                let r_dist = fx.hypot(fy);

                let box_dist = r_dist - circle_r;
                let box_cov = (0.5 - box_dist).clamp(0.0, 1.0);
                if box_cov <= 0.01 {
                    continue;
                }

                // Airy thin-stroke 8-tooth gear ring + delicate center ring
                let angle = fy.atan2(fx);
                let tooth = ((angle * 8.0).cos() * 0.5 + 0.5).powf(2.0);
                let outer_r = 6.6 + 1.8 * tooth;
                let inner_r = 4.6;
                let ring = (outer_r - r_dist + 0.45).clamp(0.0, 1.0)
                    * (r_dist - inner_r + 0.45).clamp(0.0, 1.0);
                let center_ring = (2.6 - r_dist + 0.45).clamp(0.0, 1.0)
                    * (r_dist - 1.4 + 0.45).clamp(0.0, 1.0);
                let gear_cov = ring.max(center_ring);

                let is_border = box_dist > -1.1;
                let (r, g, b, alpha) = if gear_cov > 0.05 {
                    let mr = bg_r + (fg_r - bg_r) * gear_cov;
                    let mg = bg_g + (fg_g - bg_g) * gear_cov;
                    let mb = bg_b + (fg_b - bg_b) * gear_cov;
                    (mr, mg, mb, (bg_a + (1.0 - bg_a) * gear_cov) * box_cov)
                } else if is_border {
                    let ba = if hovered { 0.85 } else { 0.52 };
                    (ar as f32, ag as f32, ab as f32, ba * box_cov)
                } else {
                    (bg_r, bg_g, bg_b, bg_a * box_cov)
                };

                let a8 = (alpha * 255.0).round() as u32;
                let r8 = (r * alpha).round() as u32;
                let g8 = (g * alpha).round() as u32;
                let b8 = (b * alpha).round() as u32;
                out[(y * s + x) as usize] = (a8 << 24) | (r8 << 16) | (g8 << 8) | b8;
            }
        }

        Self {
            pixels: out,
            size: s,
        }
    }
}

struct OverlayState {
    main_hwnd: HWND,
    mode: OverlayMode,
    accent: AccentColor,
    hovered_mode: Option<OverlayMode>,
    hovered_gear: bool,
    vx: i32,
    vy: i32,
    vw: i32,
    vh: i32,
    bar_x: i32,
    bar_y: i32,
    gear_x: i32,
    gear_y: i32,
    dragging: bool,
    freezing_now: bool,
    start_x: i32,
    start_y: i32,
    curr_x: i32,
    curr_y: i32,
    buf: Option<OverlayBuffer>,
    /// Full-virtual-screen frozen frame held ONLY while in Screenshot mode, wiped immediately on hide!
    frozen_screen: Option<BgraImage>,
    bar_sprite: Option<ModeBarSprite>,
    gear_normal: GearButtonSprite,
    gear_hover: GearButtonSprite,
}

pub struct OverlayWindow {
    hwnd: HWND,
}

impl OverlayWindow {
    pub fn create(main_hwnd: HWND) -> Result<Self, String> {
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class_name = to_wide("LamhahOverlayClass");

            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(overlay_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            RegisterClassW(&wc);

            let state = Box::new(OverlayState {
                main_hwnd,
                mode: OverlayMode::Translate,
                accent: AccentColor::default(),
                hovered_mode: None,
                hovered_gear: false,
                vx: 0,
                vy: 0,
                vw: 0,
                vh: 0,
                bar_x: 0,
                bar_y: 20,
                gear_x: 20,
                gear_y: 20,
                dragging: false,
                freezing_now: false,
                start_x: 0,
                start_y: 0,
                curr_x: 0,
                curr_y: 0,
                buf: None,
                frozen_screen: None,
                bar_sprite: ModeBarSprite::render(OverlayMode::Translate, None, AccentColor::default()),
                gear_normal: GearButtonSprite::render(false, AccentColor::default()),
                gear_hover: GearButtonSprite::render(true, AccentColor::default()),
            });

            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                PCWSTR(class_name.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                HMENU::default(),
                hinst,
                None,
            )
            .map_err(|e| format!("Overlay CreateWindowExW: {e}"))?;

            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
            Ok(Self { hwnd })
        }
    }

    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    pub fn show(&self, initial_mode: OverlayMode, accent: AccentColor) {
        unsafe {
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut OverlayState;
            if ptr.is_null() {
                return;
            }
            let st = &mut *ptr;

            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);

            if st.vw != vw || st.vh != vh || st.buf.is_none() {
                st.buf = OverlayBuffer::new(vw, vh);
            }
            st.vx = vx;
            st.vy = vy;
            st.vw = vw;
            st.vh = vh;
            st.dragging = false;
            st.mode = initial_mode;
            if st.accent != accent {
                st.accent = accent;
                st.gear_normal = GearButtonSprite::render(false, accent);
                st.gear_hover = GearButtonSprite::render(true, accent);
            }
            st.hovered_mode = None;
            st.hovered_gear = false;
            st.bar_sprite = ModeBarSprite::render(st.mode, None, st.accent);

            // Capture a clean frozen frame BEFORE showing the overlay when starting in Screenshot mode
            st.frozen_screen = if initial_mode == OverlayMode::Screenshot {
                capture_rect_in_ram(vx, vy, vw, vh).ok()
            } else {
                None
            };

            // Place minimal mode pill centered at top and settings gear at top-right of active monitor
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            let mon = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(mon, &mut mi).as_bool() {
                let rc = mi.rcWork;
                st.bar_x = ((rc.left + rc.right) / 2 - BAR_W / 2) - vx;
                st.bar_y = (rc.top + 16) - vy;
                st.gear_x = (rc.right - GEAR_SIZE - 18) - vx;
                st.gear_y = (rc.top + 16) - vy;
            } else {
                st.bar_x = (vw - BAR_W) / 2;
                st.bar_y = 18;
                st.gear_x = vw - GEAR_SIZE - 18;
                st.gear_y = 18;
            }

            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, vx, vy, vw, vh, SWP_SHOWWINDOW);
            render_overlay(self.hwnd, st);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
        }
    }
}

fn render_overlay(hwnd: HWND, st: &OverlayState) {
    let Some(buf) = &st.buf else {
        return;
    };
    let w = buf.width;
    let h = buf.height;
    if w <= 0 || h <= 0 || buf.pixels.is_null() {
        return;
    }

    unsafe {
        let px = std::slice::from_raw_parts_mut(buf.pixels, (w * h) as usize);

        // In Screenshot mode, paint the frozen screen frame with a subtle dark dim so moving
        // videos/menus freeze cleanly; in Translate mode, keep the live transparent dim overlay.
        if let Some(frozen) = &st.frozen_screen {
            if frozen.width as i32 == w && frozen.height as i32 == h {
                let src_px = &frozen.pixels;
                for i in 0..(w * h) as usize {
                    let p = i * 4;
                    // ~78% darkened frozen background (opaque alpha=255)
                    let b = ((src_px[p] as u32) * 196) >> 8;
                    let g = ((src_px[p + 1] as u32) * 196) >> 8;
                    let r = ((src_px[p + 2] as u32) * 196) >> 8;
                    px[i] = 0xFF_00_00_00 | (r << 16) | (g << 8) | b;
                }
            } else {
                px.fill(DIM_PIXEL);
            }
        } else {
            px.fill(DIM_PIXEL);
        }

        if st.dragging {
            let x0 = st.start_x.min(st.curr_x).clamp(0, w - 1);
            let x1 = st.start_x.max(st.curr_x).clamp(0, w - 1);
            let y0 = st.start_y.min(st.curr_y).clamp(0, h - 1);
            let y1 = st.start_y.max(st.curr_y).clamp(0, h - 1);

            if x1 > x0 + 2 && y1 > y0 + 2 {
                if let Some(frozen) = &st.frozen_screen {
                    if frozen.width as i32 == w && frozen.height as i32 == h {
                        // Reveal 100% crisp un-dimmed frozen frame inside the selected box!
                        let src_px = &frozen.pixels;
                        for y in y0..=y1 {
                            let row = (y * w) as usize;
                            for x in x0..=x1 {
                                let idx = row + x as usize;
                                let p = idx * 4;
                                let b = src_px[p] as u32;
                                let g = src_px[p + 1] as u32;
                                let r = src_px[p + 2] as u32;
                                px[idx] = 0xFF_00_00_00 | (r << 16) | (g << 8) | b;
                            }
                        }
                    } else {
                        for y in y0..=y1 {
                            let row = (y * w) as usize;
                            px[row + x0 as usize..=row + x1 as usize].fill(CLEAR_PIXEL);
                        }
                    }
                } else {
                    for y in y0..=y1 {
                        let row = (y * w) as usize;
                        px[row + x0 as usize..=row + x1 as usize].fill(CLEAR_PIXEL);
                    }
                }

                let border_px = st.accent.argb();
                for t in 0..2 {
                    let top_y = (y0 + t).min(y1);
                    let bot_y = (y1 - t).max(y0);
                    let top_row = (top_y * w) as usize;
                    let bot_row = (bot_y * w) as usize;
                    px[top_row + x0 as usize..=top_row + x1 as usize].fill(border_px);
                    px[bot_row + x0 as usize..=bot_row + x1 as usize].fill(border_px);

                    let left_x = (x0 + t).min(x1);
                    let right_x = (x1 - t).max(x0);
                    for y in y0..=y1 {
                        let row = (y * w) as usize;
                        px[row + left_x as usize] = border_px;
                        px[row + right_x as usize] = border_px;
                    }
                }

                let arm = 8.min((x1 - x0) / 3).min((y1 - y0) / 3);
                if arm >= 3 {
                    for d in 0..arm {
                        for t in 0..2 {
                            let coords = [
                                (x0 + d, y0 + t),
                                (x0 + t, y0 + d),
                                (x1 - d, y0 + t),
                                (x1 - t, y0 + d),
                                (x0 + d, y1 - t),
                                (x0 + t, y1 - d),
                                (x1 - d, y1 - t),
                                (x1 - t, y1 - d),
                            ];
                            for (cx, cy) in coords {
                                if cx >= 0 && cx < w && cy >= 0 && cy < h {
                                    px[(cy * w + cx) as usize] = CORNER_PIXEL;
                                }
                            }
                        }
                    }
                }
            }
        } else {
            if let Some(bar) = &st.bar_sprite {
                for by in 0..bar.height {
                    let dy = st.bar_y + by;
                    if dy < 0 || dy >= h {
                        continue;
                    }
                    for bx in 0..bar.width {
                        let dx = st.bar_x + bx;
                        if dx < 0 || dx >= w {
                            continue;
                        }
                        let src = bar.pixels[(by * bar.width + bx) as usize];
                        if (src >> 24) > 0 {
                            px[(dy * w + dx) as usize] = src;
                        }
                    }
                }
            }

            // Draw corner settings gear icon
            let gear = if st.hovered_gear {
                &st.gear_hover
            } else {
                &st.gear_normal
            };
            for gy in 0..gear.size {
                let dy = st.gear_y + gy;
                if dy < 0 || dy >= h {
                    continue;
                }
                for gx in 0..gear.size {
                    let dx = st.gear_x + gx;
                    if dx < 0 || dx >= w {
                        continue;
                    }
                    let src = gear.pixels[(gy * gear.size + gx) as usize];
                    if (src >> 24) > 0 {
                        px[(dy * w + dx) as usize] = src;
                    }
                }
            }
        }

        let pt_dst = POINT { x: st.vx, y: st.vy };
        let size = SIZE { cx: w, cy: h };
        let pt_src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };

        let _ = UpdateLayeredWindow(
            hwnd,
            None,
            Some(&pt_dst),
            Some(&size),
            buf.hdc,
            Some(&pt_src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
    }
}

fn lparam_xy(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

fn hit_mode_bar(st: &OverlayState, x: i32, y: i32) -> (bool, Option<OverlayMode>) {
    let lx = x - st.bar_x;
    let ly = y - st.bar_y;
    let inside = lx >= 0 && lx < BAR_W && ly >= 0 && ly < BAR_H;
    (inside, if inside { mode_at_local_point(lx, ly) } else { None })
}

fn hit_gear_btn(st: &OverlayState, x: i32, y: i32) -> bool {
    x >= st.gear_x && x < st.gear_x + GEAR_SIZE && y >= st.gear_y && y < st.gear_y + GEAR_SIZE
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayState;

    match msg {
        WM_SETCURSOR => {
            if !ptr.is_null() {
                let st = &*ptr;
                let cur_id = if !st.dragging && (st.hovered_mode.is_some() || st.hovered_gear) {
                    IDC_HAND
                } else {
                    IDC_CROSS
                };
                if let Ok(cur) = LoadCursorW(None, cur_id) {
                    SetCursor(cur);
                    return LRESULT(1);
                }
            }
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if vk == VK_ESCAPE.0 {
                cancel_overlay(hwnd, ptr);
                return LRESULT(0);
            }
            if !ptr.is_null() && !(*ptr).dragging {
                let next = match vk {
                    0x31 => Some(OverlayMode::Translate),  // '1'
                    0x32 => Some(OverlayMode::Screenshot), // '2'
                    _ => None,
                };
                if let Some(m) = next {
                    let st = &mut *ptr;
                    if st.mode != m {
                        switch_overlay_mode(hwnd, st, m);
                    }
                    return LRESULT(0);
                }
            }
        }
        WM_RBUTTONDOWN => {
            cancel_overlay(hwnd, ptr);
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            if !ptr.is_null()
                && !(*ptr).freezing_now
                && (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE
                && IsWindowVisible(hwnd).as_bool()
            {
                cancel_overlay(hwnd, ptr);
                return LRESULT(0);
            }
        }
        WM_CAPTURECHANGED => {
            if !ptr.is_null() && (*ptr).dragging {
                cancel_overlay(hwnd, ptr);
                return LRESULT(0);
            }
        }
        WM_LBUTTONDOWN => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                let (x, y) = lparam_xy(lparam);
                // Clicking corner gear icon closes overlay and opens Settings immediately
                if hit_gear_btn(st, x, y) {
                    let main = st.main_hwnd;
                    cancel_overlay(hwnd, ptr);
                    let _ = PostMessageW(main, WM_OVERLAY_OPEN_SETTINGS, WPARAM(0), LPARAM(0));
                    return LRESULT(0);
                }
                // Clicking inside the top mode bar switches mode without starting a drag!
                let (in_bar, clicked_mode) = hit_mode_bar(st, x, y);
                if in_bar {
                    if let Some(m) = clicked_mode {
                        if st.mode != m {
                            switch_overlay_mode(hwnd, st, m);
                        }
                    }
                    return LRESULT(0);
                }

                st.dragging = true;
                st.hovered_mode = None;
                st.hovered_gear = false;
                st.start_x = x;
                st.start_y = y;
                st.curr_x = x;
                st.curr_y = y;
                SetCapture(hwnd);
                render_overlay(hwnd, st);
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                let (x, y) = lparam_xy(lparam);
                if st.dragging {
                    if x != st.curr_x || y != st.curr_y {
                        st.curr_x = x;
                        st.curr_y = y;
                        render_overlay(hwnd, st);
                    }
                } else {
                    let (_, hov_mode) = hit_mode_bar(st, x, y);
                    let hov_gear = hit_gear_btn(st, x, y);
                    if hov_mode != st.hovered_mode || hov_gear != st.hovered_gear {
                        st.hovered_mode = hov_mode;
                        st.hovered_gear = hov_gear;
                        st.bar_sprite = ModeBarSprite::render(st.mode, st.hovered_mode, st.accent);
                        render_overlay(hwnd, st);
                    }
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                if st.dragging {
                    st.dragging = false;
                    let _ = ReleaseCapture();
                    let (x, y) = lparam_xy(lparam);
                    st.curr_x = x;
                    st.curr_y = y;

                    let local_x0 = st.start_x.min(st.curr_x).clamp(0, st.vw - 1);
                    let local_y0 = st.start_y.min(st.curr_y).clamp(0, st.vh - 1);
                    let local_x1 = st.start_x.max(st.curr_x).clamp(0, st.vw);
                    let local_y1 = st.start_y.max(st.curr_y).clamp(0, st.vh);

                    let left = st.vx + local_x0;
                    let top = st.vy + local_y0;
                    let right = st.vx + local_x1;
                    let bottom = st.vy + local_y1;
                    let chosen_mode = st.mode;

                    // If in Screenshot mode, extract the exact cropped rectangle straight from the frozen frame!
                    let frozen_crop = if chosen_mode == OverlayMode::Screenshot
                        && (right - left) >= 8
                        && (bottom - top) >= 8
                    {
                        st.frozen_screen.as_ref().and_then(|full| {
                            crop_from_image(
                                full,
                                local_x0 as u32,
                                local_y0 as u32,
                                (local_x1 - local_x0) as u32,
                                (local_y1 - local_y0) as u32,
                            )
                        })
                    } else {
                        None
                    };

                    // Hide overlay, free fullscreen DIB & frozen snapshot immediately, wait 1 VSync frame
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    st.buf = None;
                    st.frozen_screen = None;
                    if chosen_mode != OverlayMode::Screenshot {
                        let _ = DwmFlush();
                    }

                    if (right - left) >= 8 && (bottom - top) >= 8 {
                        let payload = Box::new(SelectionPayload {
                            rect: RECT {
                                left,
                                top,
                                right,
                                bottom,
                            },
                            mode: chosen_mode,
                            frozen_crop,
                        });
                        let _ = PostMessageW(
                            st.main_hwnd,
                            WM_SELECTION_DONE,
                            WPARAM(0),
                            LPARAM(Box::into_raw(payload) as isize),
                        );
                    }
                }
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            if !ptr.is_null() {
                let _ = Box::from_raw(ptr);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            return LRESULT(0);
        }
        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn switch_overlay_mode(hwnd: HWND, st: &mut OverlayState, new_mode: OverlayMode) {
    st.mode = new_mode;
    st.bar_sprite = ModeBarSprite::render(st.mode, st.hovered_mode, st.accent);
    if new_mode == OverlayMode::Screenshot && st.frozen_screen.is_none() {
        // Hide briefly for 1 VSync frame so the dim overlay never leaks into the frozen screenshot
        st.freezing_now = true;
        let _ = ShowWindow(hwnd, SW_HIDE);
        let _ = DwmFlush();
        st.frozen_screen = capture_rect_in_ram(st.vx, st.vy, st.vw, st.vh).ok();
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            st.vx,
            st.vy,
            st.vw,
            st.vh,
            SWP_SHOWWINDOW,
        );
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);
        st.freezing_now = false;
    } else if new_mode != OverlayMode::Screenshot {
        // Free frozen screen RAM immediately when switching back to live Translate mode
        st.frozen_screen = None;
    }
    render_overlay(hwnd, st);
}

fn crop_from_image(src: &BgraImage, x: u32, y: u32, w: u32, h: u32) -> Option<BgraImage> {
    if w < 4 || h < 4 || x + w > src.width || y + h > src.height {
        return None;
    }
    let sw = src.width as usize;
    let cw = w as usize;
    let ch = h as usize;
    let mut pixels = vec![0u8; cw * ch * 4];
    for row in 0..ch {
        let src_start = ((y as usize + row) * sw + x as usize) * 4;
        let dst_start = row * cw * 4;
        pixels[dst_start..dst_start + cw * 4]
            .copy_from_slice(&src.pixels[src_start..src_start + cw * 4]);
    }
    Some(BgraImage {
        width: w,
        height: h,
        pixels,
    })
}

unsafe fn cancel_overlay(hwnd: HWND, ptr: *mut OverlayState) {
    if !ptr.is_null() {
        (*ptr).dragging = false;
        (*ptr).buf = None;
        (*ptr).frozen_screen = None;
    }
    let _ = ReleaseCapture();
    let _ = ShowWindow(hwnd, SW_HIDE);
}
