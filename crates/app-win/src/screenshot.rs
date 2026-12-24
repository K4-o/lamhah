use crate::capture::BgraImage;
use crate::icons::{draw_icon, IconKind};
use crate::util::{is_windows_11, is_windows_dark_mode, to_wide};
use lamhah_core::config::{AccentColor, ThemeMode};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    COLORREF, GENERIC_WRITE, GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, POINT, RECT,
    WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    FillRect, GetMonitorInfoW, InvalidateRect, LineTo, MonitorFromPoint, MoveToEx, RoundRect,
    SelectObject, SetBkMode, SetTextColor, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER, DT_SINGLELINE, DT_VCENTER,
    FF_DONTCARE, HFONT, MONITORINFO, MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
    PS_SOLID, TRANSPARENT,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Controls::Dialogs::{
    GetSaveFileNameW, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{FOLDERID_Pictures, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, IsWindowVisible, KillTimer, LoadCursorW,
    MessageBoxW, PostMessageW, RegisterClassW, SetCursor, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_DROPSHADOW, CS_HREDRAW, CS_VREDRAW,
    GWLP_USERDATA, HMENU, HWND_TOPMOST, IDC_ARROW, IDC_HAND, MB_ICONWARNING, MB_OK, SWP_SHOWWINDOW,
    SW_HIDE, WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_DESTROY, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_PAINT,
    WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

pub const WM_SHOT_OPEN_PREVIEW: u32 = WM_APP + 70;

pub struct PreviewPayload {
    pub anchor: RECT,
    pub image: BgraImage,
}

const CF_DIB: u32 = 8;
const TIMER_AUTO_CLOSE: usize = 201;

#[derive(Clone, Copy, PartialEq, Eq)]
enum BarBtn {
    None,
    Copy,
    Save,
    Preview,
    Close,
}

#[derive(Clone, Copy)]
struct BarPalette {
    bg: u32,
    border: u32,
    text: u32,
    muted: u32,
    pill_bg: u32,
    pill_hover: u32,
    accent: u32,
    accent_hover: u32,
    accent_text: u32,
    success_bg: u32,
    danger_hover: u32,
}

fn bar_palette(dark: bool, accent: AccentColor) -> BarPalette {
    let acc = accent.colorref();
    let acc_hov = accent.hover_colorref();
    if dark {
        BarPalette {
            bg: 0x00_24_17_14,
            border: 0x00_48_31_2B,
            text: 0x00_FB_F6_F3,
            muted: 0x00_B5_9C_90,
            pill_bg: 0x00_3C_29_24,
            pill_hover: 0x00_50_38_31,
            accent: acc,
            accent_hover: acc_hov,
            accent_text: 0x00_FF_FF_FF,
            success_bg: 0x00_59_8A_15,
            danger_hover: 0x00_3B_2A_7F,
        }
    } else {
        BarPalette {
            bg: 0x00_FF_FF_FF,
            border: 0x00_EE_E2_DC,
            text: 0x00_33_22_1C,
            muted: 0x00_88_70_64,
            pill_bg: 0x00_F7_EF_EB,
            pill_hover: 0x00_EE_E2_DC,
            accent: acc,
            accent_hover: acc_hov,
            accent_text: 0x00_FF_FF_FF,
            success_bg: 0x00_59_8A_15,
            danger_hover: 0x00_D5_D5_FE,
        }
    }
}

struct BarState {
    main_hwnd: HWND,
    font: HFONT,
    dpi: i32,
    dark: bool,
    accent: AccentColor,
    width: i32,
    height: i32,
    hovered: BarBtn,
    tracking_mouse: bool,
    saving_dialog_open: bool,
    status_flash: Option<&'static str>,
    anchor: RECT,
    image: Option<BgraImage>,
    rc_copy: RECT,
    rc_save: RECT,
    rc_preview: RECT,
    rc_close: RECT,
}

impl BarState {
    fn sc(&self, px: i32) -> i32 {
        (px * self.dpi + 48) / 96
    }

    fn layout(&mut self) {
        let pad_x = self.sc(8);
        let pad_y = self.sc(7);
        let gap = self.sc(6);
        let btn_h = self.height - pad_y * 2;
        let copy_w = self.sc(86);
        let save_w = self.sc(82);
        let prev_w = self.sc(96);
        let close_w = self.sc(28);

        let mut x = pad_x;
        self.rc_copy = RECT {
            left: x,
            top: pad_y,
            right: x + copy_w,
            bottom: pad_y + btn_h,
        };
        x += copy_w + gap;
        self.rc_save = RECT {
            left: x,
            top: pad_y,
            right: x + save_w,
            bottom: pad_y + btn_h,
        };
        x += save_w + gap;
        self.rc_preview = RECT {
            left: x,
            top: pad_y,
            right: x + prev_w,
            bottom: pad_y + btn_h,
        };
        x += prev_w + gap;
        self.rc_close = RECT {
            left: x,
            top: pad_y,
            right: x + close_w,
            bottom: pad_y + btn_h,
        };
    }

    fn hit_test(&self, x: i32, y: i32) -> BarBtn {
        if pt_in(x, y, &self.rc_copy) {
            BarBtn::Copy
        } else if pt_in(x, y, &self.rc_save) {
            BarBtn::Save
        } else if pt_in(x, y, &self.rc_preview) {
            BarBtn::Preview
        } else if pt_in(x, y, &self.rc_close) {
            BarBtn::Close
        } else {
            BarBtn::None
        }
    }
}

fn pt_in(x: i32, y: i32, r: &RECT) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

pub struct ScreenshotBar {
    hwnd: HWND,
}

impl ScreenshotBar {
    pub fn create(main_hwnd: HWND, theme: ThemeMode, accent: AccentColor) -> Result<Self, String> {
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let cls = to_wide("LamhahShotBarClass");
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW | CS_DROPSHADOW,
                lpfnWndProc: Some(shot_bar_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                326,
                42,
                None,
                HMENU::default(),
                hinst,
                None,
            )
            .map_err(|e| format!("ShotBar CreateWindowExW: {e}"))?;

            let dpi = (GetDpiForWindow(hwnd) as i32).max(96);
            let dark = resolve_dark(theme);
            let font_name = to_wide("Segoe UI");
            let font = CreateFontW(
                -((12 * dpi + 48) / 96),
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

            let mut st = Box::new(BarState {
                main_hwnd,
                font,
                dpi,
                dark,
                accent,
                width: (326 * dpi + 48) / 96,
                height: (42 * dpi + 48) / 96,
                hovered: BarBtn::None,
                tracking_mouse: false,
                saving_dialog_open: false,
                status_flash: None,
                anchor: RECT::default(),
                image: None,
                rc_copy: RECT::default(),
                rc_save: RECT::default(),
                rc_preview: RECT::default(),
                rc_close: RECT::default(),
            });
            st.layout();
            apply_bar_dwm(hwnd, dark, accent);

            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(st) as isize);
            Ok(Self { hwnd })
        }
    }

    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    pub fn is_self(&self, target: HWND) -> bool {
        target == self.hwnd
    }

    pub fn hide_and_clear(&self) {
        unsafe {
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut BarState;
            if !ptr.is_null() {
                (*ptr).image = None; // Zeroes and drops pixels from RAM immediately
                (*ptr).status_flash = None;
            }
            let _ = KillTimer(self.hwnd, TIMER_AUTO_CLOSE);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn show(&self, anchor: RECT, image: BgraImage, theme: ThemeMode, accent: AccentColor) {
        unsafe {
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut BarState;
            if ptr.is_null() {
                return;
            }
            let st = &mut *ptr;
            st.dark = resolve_dark(theme);
            st.accent = accent;
            st.anchor = anchor;
            st.image = Some(image);
            st.status_flash = None;
            st.hovered = BarBtn::None;
            st.saving_dialog_open = false;
            let _ = KillTimer(self.hwnd, TIMER_AUTO_CLOSE);
            apply_bar_dwm(self.hwnd, st.dark, accent);

            let (x, y) = place_bar(anchor, st.width, st.height);
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                st.width,
                st.height,
                SWP_SHOWWINDOW,
            );
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
            let _ = InvalidateRect(self.hwnd, None, true);
        }
    }

    /// Handles instant single-key or Ctrl shortcuts while ScreenshotBar is visible:
    /// - `C`, `Enter`, or `Space` (or `Ctrl+C`): Copy immediately
    /// - `S` (or `Ctrl+S`): Save PNG dialog immediately
    /// - `E` or `P`: Open Preview & Micro-Editor immediately
    pub fn handle_shortcut(&self, vk: u16) -> bool {
        unsafe {
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut BarState;
            if ptr.is_null() {
                return false;
            }
            let st = &mut *ptr;
            if st.status_flash.is_some() || st.saving_dialog_open {
                return false;
            }
            match vk {
                0x43 | 0x0D | 0x20 => {
                    // C, Enter, Space -> Instant Copy
                    perform_bar_copy(self.hwnd, st);
                    true
                }
                0x53 => {
                    // S -> Instant Save PNG
                    perform_bar_save(self.hwnd, st);
                    true
                }
                0x45 | 0x50 => {
                    // E or P -> Open Preview & Editor
                    perform_bar_preview(self.hwnd, st);
                    true
                }
                _ => false,
            }
        }
    }
}

fn resolve_dark(mode: ThemeMode) -> bool {
    match mode {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::System => is_windows_dark_mode(),
    }
}

unsafe fn apply_bar_dwm(hwnd: HWND, dark: bool, accent: AccentColor) {
    let val: i32 = if dark { 1 } else { 0 };
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &val as *const i32 as *const c_void,
        std::mem::size_of::<i32>() as u32,
    );
    if is_windows_11() {
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const c_void,
            std::mem::size_of_val(&pref) as u32,
        );
        let pal = bar_palette(dark, accent);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &pal.border as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

fn place_bar(anchor: RECT, w: i32, h: i32) -> (i32, i32) {
    let margin = 8;
    unsafe {
        let mon = MonitorFromPoint(
            POINT {
                x: (anchor.left + anchor.right) / 2,
                y: anchor.bottom,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(mon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        };

        let mut x = anchor.right - w;
        if x < work.left + margin {
            x = anchor.left;
        }
        let mut y = anchor.bottom + 8;
        if y + h > work.bottom - margin {
            y = anchor.top - h - 8;
        }
        x = x.clamp(work.left + margin, (work.right - w - margin).max(work.left + margin));
        y = y.clamp(work.top + margin, (work.bottom - h - margin).max(work.top + margin));
        (x, y)
    }
}

unsafe fn draw_btn_icon_label(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    rc: &RECT,
    icon: Option<IconKind>,
    label: &str,
    bg: u32,
    fg: u32,
    rad: i32,
    dpi: i32,
) {
    let brush = CreateSolidBrush(COLORREF(bg));
    let pen = CreatePen(PS_SOLID, 1, COLORREF(bg));
    let ob = SelectObject(hdc, brush);
    let op = SelectObject(hdc, pen);
    let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, rad, rad);
    let _ = SelectObject(hdc, ob);
    let _ = SelectObject(hdc, op);
    let _ = DeleteObject(brush);
    let _ = DeleteObject(pen);

    let sc = |px: i32| (px * dpi + 48) / 96;
    if let Some(ik) = icon {
        if label.is_empty() {
            draw_icon(hdc, rc, ik, fg, dpi);
            return;
        }
        let icon_rc = RECT {
            left: rc.left + sc(6),
            top: rc.top,
            right: rc.left + sc(22),
            bottom: rc.bottom,
        };
        draw_icon(hdc, &icon_rc, ik, fg, dpi);

        SetTextColor(hdc, COLORREF(fg));
        let mut trc = RECT {
            left: rc.left + sc(20),
            top: rc.top,
            right: rc.right - sc(4),
            bottom: rc.bottom,
        };
        let mut w = to_wide(label);
        let len = w.len().saturating_sub(1);
        let _ = DrawTextW(hdc, &mut w[..len], &mut trc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    } else {
        SetTextColor(hdc, COLORREF(fg));
        let mut trc = *rc;
        let mut w = to_wide(label);
        let len = w.len().saturating_sub(1);
        let _ = DrawTextW(hdc, &mut w[..len], &mut trc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    }
}

unsafe extern "system" fn shot_bar_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut BarState;

    match msg {
        WM_PAINT => {
            if !ptr.is_null() {
                let st = &*ptr;
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let pal = bar_palette(st.dark, st.accent);

                let full = RECT {
                    left: 0,
                    top: 0,
                    right: st.width,
                    bottom: st.height,
                };
                let bg_b = CreateSolidBrush(COLORREF(pal.bg));
                FillRect(hdc, &full, bg_b);
                let _ = DeleteObject(bg_b);

                let old_f = SelectObject(hdc, st.font);
                SetBkMode(hdc, TRANSPARENT);
                let rad = st.sc(8);

                if let Some(flash_msg) = st.status_flash {
                    let pill = RECT {
                        left: st.sc(8),
                        top: st.sc(7),
                        right: st.width - st.sc(8),
                        bottom: st.height - st.sc(7),
                    };
                    draw_btn_icon_label(
                        hdc,
                        &pill,
                        Some(IconKind::Check),
                        flash_msg,
                        pal.success_bg,
                        pal.accent_text,
                        rad,
                        st.dpi,
                    );
                } else {
                    let copy_bg = if st.hovered == BarBtn::Copy {
                        pal.accent_hover
                    } else {
                        pal.accent
                    };
                    draw_btn_icon_label(
                        hdc,
                        &st.rc_copy,
                        Some(IconKind::Copy),
                        "نسخ · C",
                        copy_bg,
                        pal.accent_text,
                        rad,
                        st.dpi,
                    );

                    let save_bg = if st.hovered == BarBtn::Save {
                        pal.pill_hover
                    } else {
                        pal.pill_bg
                    };
                    draw_btn_icon_label(
                        hdc,
                        &st.rc_save,
                        Some(IconKind::Save),
                        "حفظ · S",
                        save_bg,
                        pal.text,
                        rad,
                        st.dpi,
                    );

                    let prev_bg = if st.hovered == BarBtn::Preview {
                        pal.pill_hover
                    } else {
                        pal.pill_bg
                    };
                    draw_btn_icon_label(
                        hdc,
                        &st.rc_preview,
                        Some(IconKind::Preview),
                        "معاينة · E",
                        prev_bg,
                        pal.text,
                        rad,
                        st.dpi,
                    );

                    let close_bg = if st.hovered == BarBtn::Close {
                        pal.danger_hover
                    } else {
                        pal.bg
                    };
                    let close_fg = if st.hovered == BarBtn::Close {
                        pal.accent_text
                    } else {
                        pal.muted
                    };
                    draw_btn_icon_label(
                        hdc,
                        &st.rc_close,
                        Some(IconKind::Close),
                        "",
                        close_bg,
                        close_fg,
                        rad,
                        st.dpi,
                    );
                }

                let _ = SelectObject(hdc, old_f);

                let bp = CreatePen(PS_SOLID, 1, COLORREF(pal.border));
                let obp = SelectObject(hdc, bp);
                let _ = MoveToEx(hdc, 0, 0, None);
                let _ = LineTo(hdc, st.width - 1, 0);
                let _ = LineTo(hdc, st.width - 1, st.height - 1);
                let _ = LineTo(hdc, 0, st.height - 1);
                let _ = LineTo(hdc, 0, 0);
                let _ = SelectObject(hdc, obp);
                let _ = DeleteObject(bp);

                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            }
        }
        WM_ACTIVATE => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE && !st.saving_dialog_open {
                    st.image = None;
                    st.status_flash = None;
                    let _ = KillTimer(hwnd, TIMER_AUTO_CLOSE);
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                if !st.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    st.tracking_mouse = true;
                }
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let hit = if st.status_flash.is_some() {
                    BarBtn::None
                } else {
                    st.hit_test(x, y)
                };
                if hit != st.hovered {
                    st.hovered = hit;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                st.tracking_mouse = false;
                if st.hovered != BarBtn::None {
                    st.hovered = BarBtn::None;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            if !ptr.is_null() && (*ptr).hovered != BarBtn::None {
                if let Ok(cur) = LoadCursorW(None, IDC_HAND) {
                    SetCursor(cur);
                    return LRESULT(1);
                }
            }
        }
        WM_LBUTTONDOWN => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                if st.status_flash.is_some() {
                    return LRESULT(0);
                }
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                match st.hit_test(x, y) {
                    BarBtn::Copy => perform_bar_copy(hwnd, st),
                    BarBtn::Save => perform_bar_save(hwnd, st),
                    BarBtn::Preview => perform_bar_preview(hwnd, st),
                    BarBtn::Close => {
                        st.image = None;
                        let _ = ShowWindow(hwnd, SW_HIDE);
                    }
                    BarBtn::None => {}
                }
            }
            return LRESULT(0);
        }
        WM_TIMER => {
            if wparam.0 == TIMER_AUTO_CLOSE && !ptr.is_null() {
                let st = &mut *ptr;
                let _ = KillTimer(hwnd, TIMER_AUTO_CLOSE);
                st.image = None;
                st.status_flash = None;
                let _ = ShowWindow(hwnd, SW_HIDE);
                return LRESULT(0);
            }
        }
        WM_DESTROY => {
            if !ptr.is_null() {
                let st = Box::from_raw(ptr);
                let _ = DeleteObject(st.font);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            return LRESULT(0);
        }
        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn perform_bar_copy(hwnd: HWND, st: &mut BarState) {
    if let Some(img) = st.image.take() {
        let ok = copy_image_to_clipboard(hwnd, &img);
        drop(img); // Immediately zero & free from RAM
        if ok {
            st.status_flash = Some("تم نسخ اللقطة");
            let _ = InvalidateRect(hwnd, None, false);
            let _ = SetTimer(hwnd, TIMER_AUTO_CLOSE, 650, None);
        } else {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

unsafe fn perform_bar_save(hwnd: HWND, st: &mut BarState) {
    if st.image.is_none() {
        return;
    }
    st.saving_dialog_open = true;
    let path_opt = prompt_save_png_dialog(hwnd);
    st.saving_dialog_open = false;

    if let Some(path) = path_opt {
        if let Some(img) = st.image.take() {
            let res = save_bgra_as_png(&img, &path);
            drop(img);
            match res {
                Ok(()) => {
                    st.status_flash = Some("تم حفظ اللقطة");
                    let _ = InvalidateRect(hwnd, None, false);
                    let _ = SetTimer(hwnd, TIMER_AUTO_CLOSE, 750, None);
                }
                Err(e) => {
                    let msg = to_wide(&format!("تعذر حفظ الصورة: {e}"));
                    let title = to_wide("لمحة — خطأ الحفظ");
                    MessageBoxW(
                        hwnd,
                        PCWSTR(msg.as_ptr()),
                        PCWSTR(title.as_ptr()),
                        MB_OK | MB_ICONWARNING,
                    );
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
        }
    } else {
        // User cancelled Save dialog -> keep bar open & focused so they can still Copy!
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);
    }
}

unsafe fn perform_bar_preview(hwnd: HWND, st: &mut BarState) {
    if let Some(img) = st.image.take() {
        let anchor = st.anchor;
        let main = st.main_hwnd;
        let _ = KillTimer(hwnd, TIMER_AUTO_CLOSE);
        let _ = ShowWindow(hwnd, SW_HIDE);
        let payload = Box::new(PreviewPayload { anchor, image: img });
        let _ = PostMessageW(
            main,
            WM_SHOT_OPEN_PREVIEW,
            WPARAM(0),
            LPARAM(Box::into_raw(payload) as isize),
        );
    }
}

/// Copies a BGRA32 image to the Windows Clipboard as standard bottom-up CF_DIB (universal paste!).
pub fn copy_image_to_clipboard(hwnd: HWND, img: &BgraImage) -> bool {
    let w = img.width as usize;
    let h = img.height as usize;
    if w == 0 || h == 0 {
        return false;
    }

    let hdr_size = std::mem::size_of::<BITMAPINFOHEADER>();
    let row_bytes = w * 4;
    let total_bytes = hdr_size + row_bytes * h;

    unsafe {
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

        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, total_bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let dst = GlobalLock(hmem) as *mut u8;
        if dst.is_null() {
            let _ = GlobalFree(hmem);
            let _ = CloseClipboard();
            return false;
        }

        let bmi = BITMAPINFOHEADER {
            biSize: hdr_size as u32,
            biWidth: w as i32,
            biHeight: h as i32, // bottom-up DIB for maximum app compatibility
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: (row_bytes * h) as u32,
            ..Default::default()
        };
        ptr::copy_nonoverlapping(&bmi as *const BITMAPINFOHEADER as *const u8, dst, hdr_size);

        // Copy rows bottom-to-top
        let px_dst = dst.add(hdr_size);
        for y in 0..h {
            let src_row = (h - 1 - y) * row_bytes;
            ptr::copy_nonoverlapping(
                img.pixels.as_ptr().add(src_row),
                px_dst.add(y * row_bytes),
                row_bytes,
            );
        }

        let _ = GlobalUnlock(hmem);
        let ok = SetClipboardData(CF_DIB, HANDLE(hmem.0)).is_ok();
        if !ok {
            let _ = GlobalFree(HGLOBAL(hmem.0));
        }
        let _ = CloseClipboard();
        ok
    }
}

/// Saves a BGRA32 image as a crisp lossless PNG using Windows built-in WIC (0 external crates!).
pub fn save_bgra_as_png(img: &BgraImage, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let path_w = to_wide(&path.to_string_lossy());

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC factory: {}", e.message()))?;

        let stream = factory
            .CreateStream()
            .map_err(|e| format!("WIC CreateStream: {}", e.message()))?;
        stream
            .InitializeFromFilename(PCWSTR(path_w.as_ptr()), GENERIC_WRITE.0)
            .map_err(|e| format!("WIC open file: {}", e.message()))?;

        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatPng, ptr::null())
            .map_err(|e| format!("WIC PNG encoder: {}", e.message()))?;
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("WIC encoder init: {}", e.message()))?;

        let mut frame = None;
        encoder
            .CreateNewFrame(&mut frame, ptr::null_mut())
            .map_err(|e| format!("WIC CreateNewFrame: {}", e.message()))?;
        let frame = frame.ok_or_else(|| "WIC frame is null".to_string())?;
        frame
            .Initialize(None)
            .map_err(|e| format!("WIC frame init: {}", e.message()))?;
        frame
            .SetSize(img.width, img.height)
            .map_err(|e| format!("WIC SetSize: {}", e.message()))?;

        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        frame
            .SetPixelFormat(&mut fmt)
            .map_err(|e| format!("WIC SetPixelFormat: {}", e.message()))?;

        frame
            .WritePixels(img.height, img.width * 4, &img.pixels)
            .map_err(|e| format!("WIC WritePixels: {}", e.message()))?;
        frame
            .Commit()
            .map_err(|e| format!("WIC frame commit: {}", e.message()))?;
        encoder
            .Commit()
            .map_err(|e| format!("WIC encoder commit: {}", e.message()))?;
    }

    Ok(())
}

/// Encodes a BGRA32 image directly into PNG bytes in RAM using native Windows WIC (zero disk files!).
pub fn encode_bgra_to_png_bytes(img: &BgraImage) -> Result<Vec<u8>, String> {
    if img.width == 0 || img.height == 0 {
        return Err("صورة فارغة".to_string());
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC factory: {}", e.message()))?;

        let mem_stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)
            .map_err(|e| format!("CreateStreamOnHGlobal: {}", e.message()))?;

        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatPng, ptr::null())
            .map_err(|e| format!("WIC PNG encoder: {}", e.message()))?;
        encoder
            .Initialize(&mem_stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("WIC encoder init: {}", e.message()))?;

        let mut frame = None;
        encoder
            .CreateNewFrame(&mut frame, ptr::null_mut())
            .map_err(|e| format!("WIC CreateNewFrame: {}", e.message()))?;
        let frame = frame.ok_or_else(|| "WIC frame is null".to_string())?;
        frame
            .Initialize(None)
            .map_err(|e| format!("WIC frame init: {}", e.message()))?;
        frame
            .SetSize(img.width, img.height)
            .map_err(|e| format!("WIC SetSize: {}", e.message()))?;

        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        frame
            .SetPixelFormat(&mut fmt)
            .map_err(|e| format!("WIC SetPixelFormat: {}", e.message()))?;

        frame
            .WritePixels(img.height, img.width * 4, &img.pixels)
            .map_err(|e| format!("WIC WritePixels: {}", e.message()))?;
        frame
            .Commit()
            .map_err(|e| format!("WIC frame commit: {}", e.message()))?;
        encoder
            .Commit()
            .map_err(|e| format!("WIC encoder commit: {}", e.message()))?;

        let hglobal = GetHGlobalFromStream(&mem_stream)
            .map_err(|e| format!("GetHGlobalFromStream: {}", e.message()))?;
        let size = GlobalSize(hglobal);
        if size == 0 {
            return Err("فشل ترميز PNG في الرام".to_string());
        }
        let ptr_data = GlobalLock(hglobal) as *const u8;
        if ptr_data.is_null() {
            return Err("GlobalLock failed".to_string());
        }
        let bytes = std::slice::from_raw_parts(ptr_data, size).to_vec();
        let _ = GlobalUnlock(hglobal);
        Ok(bytes)
    }
}

fn default_pictures_dir() -> Option<String> {
    unsafe {
        if let Ok(pwstr) = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None) {
            if !pwstr.0.is_null() {
                let mut len = 0usize;
                while *pwstr.0.add(len) != 0 {
                    len += 1;
                }
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(pwstr.0, len));
                CoTaskMemFree(Some(pwstr.0 as *const c_void));
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn timestamp_filename() -> String {
    let st = unsafe { GetLocalTime() };
    format!(
        "lamhah_{:04}-{:02}-{:02}_{:02}-{:02}-{:02}.png",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

pub(crate) fn prompt_save_png_dialog(owner: HWND) -> Option<PathBuf> {
    let mut file_buf = [0u16; 1024];
    let default_name = timestamp_filename();
    for (i, ch) in default_name.encode_utf16().take(file_buf.len() - 1).enumerate() {
        file_buf[i] = ch;
    }

    let filter: Vec<u16> = "PNG Image (*.png)\0*.png\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let def_ext = to_wide("png");
    let init_dir_opt = default_pictures_dir().map(|s| to_wide(&s));

    let mut ofn = OPENFILENAMEW::default();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = PCWSTR(filter.as_ptr());
    ofn.lpstrFile = PWSTR(file_buf.as_mut_ptr());
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrDefExt = PCWSTR(def_ext.as_ptr());
    if let Some(ref dir) = init_dir_opt {
        ofn.lpstrInitialDir = PCWSTR(dir.as_ptr());
    }
    ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

    let ok = unsafe { GetSaveFileNameW(&mut ofn).as_bool() };
    if !ok {
        return None;
    }
    let end = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    let chosen = String::from_utf16_lossy(&file_buf[..end]);
    if chosen.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(chosen))
    }
}
