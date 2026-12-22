use crate::capture::{upscale_bicubic, BgraImage};
use crate::icons::{draw_icon, IconKind};
use crate::screenshot::{copy_image_to_clipboard, prompt_save_png_dialog, save_bgra_as_png};
use crate::util::{is_windows_11, is_windows_dark_mode, to_wide};
use lamhah_core::config::{AccentColor, ThemeMode};
use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, GetMonitorInfoW,
    InvalidateRect, LineTo, MonitorFromPoint, MoveToEx, RoundRect, SelectObject, SetBkMode,
    SetBrushOrgEx, SetStretchBltMode, SetTextColor, StretchDIBits, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH,
    DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, HALFTONE, HFONT,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, IsWindowVisible, KillTimer, LoadCursorW,
    MessageBoxW, RegisterClassW, SendMessageW, SetCursor, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_DROPSHADOW, CS_HREDRAW, CS_VREDRAW,
    GWLP_USERDATA, HMENU, HTCAPTION, HWND_TOPMOST, IDC_ARROW, IDC_CROSS, IDC_HAND, MB_ICONWARNING,
    MB_OK, SWP_SHOWWINDOW, SW_HIDE, WM_DESTROY, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCLBUTTONDOWN, WM_PAINT, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

const TIMER_PREVIEW_FLASH: usize = 301;
const MAX_UNDO_STEPS: usize = 15;

// Crisp crimson annotation color in BGRA bytes (B, G, R)
const DRAW_BGR: [u8; 3] = [68, 68, 239]; // #EF4444

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Pen,
    Rect,
    Blur,
    Crop,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PreviewBtn {
    None,
    Pen,
    Rect,
    Blur,
    Crop,
    Scale,
    Undo,
    Copy,
    Save,
    Close,
}

#[derive(Clone, Copy)]
struct PrevPalette {
    header_bg: u32,
    canvas_bg: u32,
    border: u32,
    divider: u32,
    text: u32,
    muted: u32,
    pill_bg: u32,
    pill_hover: u32,
    accent: u32,
    accent_text: u32,
    success_bg: u32,
    danger_hover: u32,
}

fn prev_palette(dark: bool, accent: AccentColor) -> PrevPalette {
    let acc = accent.colorref();
    if dark {
        PrevPalette {
            header_bg: 0x00_26_1E_1A,
            canvas_bg: 0x00_16_12_10,
            border: 0x00_42_36_2E,
            divider: 0x00_34_2B_24,
            text: 0x00_F9_F5_F1,
            muted: 0x00_B2_9F_90,
            pill_bg: 0x00_33_2A_24,
            pill_hover: 0x00_45_39_31,
            accent: acc,
            accent_text: 0x00_FF_FF_FF,
            success_bg: 0x00_59_8A_15,
            danger_hover: 0x00_3B_2A_7F,
        }
    } else {
        PrevPalette {
            header_bg: 0x00_FC_FA_F8,
            canvas_bg: 0x00_F2_EE_EA,
            border: 0x00_E5_DC_D4,
            divider: 0x00_EF_EA_E6,
            text: 0x00_2A_17_0F,
            muted: 0x00_8B_74_64,
            pill_bg: 0x00_F4_EE_E9,
            pill_hover: 0x00_E5_DC_D4,
            accent: acc,
            accent_text: 0x00_FF_FF_FF,
            success_bg: 0x00_59_8A_15,
            danger_hover: 0x00_D5_D5_FE,
        }
    }
}

struct PreviewState {
    font: HFONT,
    dpi: i32,
    dark: bool,
    accent: AccentColor,
    width: i32,
    height: i32,
    canvas_rc: RECT,
    tool: Tool,
    export_scale_pct: u32, // 100, 200, or 50
    hovered: PreviewBtn,
    tracking_mouse: bool,
    status_flash: Option<&'static str>,
    image: Option<BgraImage>,
    undo_stack: Vec<BgraImage>,
    // Active drag state in image pixel coordinates
    dragging: bool,
    drag_start_ix: i32,
    drag_start_iy: i32,
    drag_curr_ix: i32,
    drag_curr_iy: i32,
    // Toolbar rects
    rc_pen: RECT,
    rc_rect: RECT,
    rc_blur: RECT,
    rc_crop: RECT,
    rc_scale: RECT,
    rc_undo: RECT,
    rc_copy: RECT,
    rc_save: RECT,
    rc_close: RECT,
}

impl PreviewState {
    fn sc(&self, px: i32) -> i32 {
        (px * self.dpi + 48) / 96
    }

    fn header_h(&self) -> i32 {
        self.sc(42)
    }

    fn layout_toolbar(&mut self) {
        let hh = self.header_h();
        let pad_x = self.sc(10);
        let pad_y = self.sc(7);
        let btn_h = hh - pad_y * 2;
        let gap = self.sc(5);

        // Right side actions: [نسخ] [حفظ] [×]
        let close_w = self.sc(28);
        let save_w = self.sc(58);
        let copy_w = self.sc(60);

        let mut rx = self.width - pad_x;
        self.rc_close = RECT {
            left: rx - close_w,
            top: pad_y,
            right: rx,
            bottom: pad_y + btn_h,
        };
        rx -= close_w + gap;
        self.rc_save = RECT {
            left: rx - save_w,
            top: pad_y,
            right: rx,
            bottom: pad_y + btn_h,
        };
        rx -= save_w + gap;
        self.rc_copy = RECT {
            left: rx - copy_w,
            top: pad_y,
            right: rx,
            bottom: pad_y + btn_h,
        };

        // Left side minimalist icon tools: [قلم] [مربع] [طمس] [قص] | [100%] [↶]
        let mut lx = pad_x;
        let next_rect = |lx: &mut i32, w: i32| {
            let r = RECT {
                left: *lx,
                top: pad_y,
                right: *lx + w,
                bottom: pad_y + btn_h,
            };
            *lx += w + gap;
            r
        };
        self.rc_pen = next_rect(&mut lx, self.sc(52));
        self.rc_rect = next_rect(&mut lx, self.sc(56));
        self.rc_blur = next_rect(&mut lx, self.sc(54));
        self.rc_crop = next_rect(&mut lx, self.sc(48));
        lx += self.sc(6);
        self.rc_scale = next_rect(&mut lx, self.sc(46));
        self.rc_undo = next_rect(&mut lx, self.sc(28));
    }

    fn hit_btn(&self, x: i32, y: i32) -> PreviewBtn {
        if pt_in(x, y, &self.rc_close) {
            PreviewBtn::Close
        } else if pt_in(x, y, &self.rc_save) {
            PreviewBtn::Save
        } else if pt_in(x, y, &self.rc_copy) {
            PreviewBtn::Copy
        } else if pt_in(x, y, &self.rc_pen) {
            PreviewBtn::Pen
        } else if pt_in(x, y, &self.rc_rect) {
            PreviewBtn::Rect
        } else if pt_in(x, y, &self.rc_blur) {
            PreviewBtn::Blur
        } else if pt_in(x, y, &self.rc_crop) {
            PreviewBtn::Crop
        } else if pt_in(x, y, &self.rc_scale) {
            PreviewBtn::Scale
        } else if pt_in(x, y, &self.rc_undo) {
            PreviewBtn::Undo
        } else {
            PreviewBtn::None
        }
    }

    fn push_undo(&mut self) {
        if let Some(img) = &self.image {
            if self.undo_stack.len() >= MAX_UNDO_STEPS {
                self.undo_stack.remove(0);
            }
            self.undo_stack.push(clone_image(img));
        }
    }

    fn client_to_image(&self, cx: i32, cy: i32) -> Option<(i32, i32)> {
        let img = self.image.as_ref()?;
        let cw = (self.canvas_rc.right - self.canvas_rc.left).max(1);
        let ch = (self.canvas_rc.bottom - self.canvas_rc.top).max(1);
        let rel_x = (cx - self.canvas_rc.left).clamp(0, cw - 1);
        let rel_y = (cy - self.canvas_rc.top).clamp(0, ch - 1);
        let ix = ((rel_x as i64 * img.width as i64) / cw as i64)
            .clamp(0, img.width as i64 - 1) as i32;
        let iy = ((rel_y as i64 * img.height as i64) / ch as i64)
            .clamp(0, img.height as i64 - 1) as i32;
        Some((ix, iy))
    }

    fn image_to_client(&self, ix: i32, iy: i32) -> (i32, i32) {
        let Some(img) = &self.image else {
            return (self.canvas_rc.left, self.canvas_rc.top);
        };
        let cw = (self.canvas_rc.right - self.canvas_rc.left).max(1);
        let ch = (self.canvas_rc.bottom - self.canvas_rc.top).max(1);
        let cx = self.canvas_rc.left + ((ix as i64 * cw as i64) / img.width.max(1) as i64) as i32;
        let cy = self.canvas_rc.top + ((iy as i64 * ch as i64) / img.height.max(1) as i64) as i32;
        (cx, cy)
    }

    fn clear_all_ram(&mut self) {
        self.image = None;
        self.undo_stack.clear();
        self.dragging = false;
        self.status_flash = None;
    }
}

fn pt_in(x: i32, y: i32, r: &RECT) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

pub struct PreviewWindow {
    hwnd: HWND,
}

impl PreviewWindow {
    pub fn create(theme: ThemeMode, accent: AccentColor) -> Result<Self, String> {
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let cls = to_wide("LamhahPreviewClass");
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW | CS_DROPSHADOW,
                lpfnWndProc: Some(preview_wnd_proc),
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
                540,
                360,
                None,
                HMENU::default(),
                hinst,
                None,
            )
            .map_err(|e| format!("Preview CreateWindowExW: {e}"))?;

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

            let mut st = Box::new(PreviewState {
                font,
                dpi,
                dark,
                accent,
                width: (540 * dpi + 48) / 96,
                height: (360 * dpi + 48) / 96,
                canvas_rc: RECT::default(),
                tool: Tool::Pen,
                export_scale_pct: 100,
                hovered: PreviewBtn::None,
                tracking_mouse: false,
                status_flash: None,
                image: None,
                undo_stack: Vec::new(),
                dragging: false,
                drag_start_ix: 0,
                drag_start_iy: 0,
                drag_curr_ix: 0,
                drag_curr_iy: 0,
                rc_pen: RECT::default(),
                rc_rect: RECT::default(),
                rc_blur: RECT::default(),
                rc_crop: RECT::default(),
                rc_scale: RECT::default(),
                rc_undo: RECT::default(),
                rc_copy: RECT::default(),
                rc_save: RECT::default(),
                rc_close: RECT::default(),
            });
            st.layout_toolbar();
            apply_prev_dwm(hwnd, dark, accent);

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
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut PreviewState;
            if !ptr.is_null() {
                (*ptr).clear_all_ram();
            }
            let _ = KillTimer(self.hwnd, TIMER_PREVIEW_FLASH);
            let _ = ReleaseCapture();
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn show(&self, anchor: RECT, image: BgraImage, theme: ThemeMode, accent: AccentColor) {
        unsafe {
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut PreviewState;
            if ptr.is_null() {
                return;
            }
            let st = &mut *ptr;
            st.clear_all_ram();
            st.dark = resolve_dark(theme);
            st.accent = accent;
            st.tool = Tool::Pen;
            st.export_scale_pct = 100;
            st.image = Some(image);
            let _ = KillTimer(self.hwnd, TIMER_PREVIEW_FLASH);
            apply_prev_dwm(self.hwnd, st.dark, accent);

            fit_preview_window(self.hwnd, st, Some(anchor));
            let _ = SetForegroundWindow(self.hwnd);
            let _ = InvalidateRect(self.hwnd, None, true);
        }
    }

    pub fn handle_shortcut(&self, vk: u16) -> bool {
        unsafe {
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut PreviewState;
            if ptr.is_null() {
                return false;
            }
            let st = &mut *ptr;
            match vk {
                0x5A => {
                    // Ctrl+Z -> Undo
                    perform_undo(self.hwnd, st);
                    true
                }
                0x43 => {
                    // Ctrl+C -> Copy
                    perform_copy(self.hwnd, st);
                    true
                }
                0x53 => {
                    // Ctrl+S -> Save
                    perform_save(self.hwnd, st);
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

unsafe fn apply_prev_dwm(hwnd: HWND, dark: bool, accent: AccentColor) {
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
        let pal = prev_palette(dark, accent);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &pal.border as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

unsafe fn fit_preview_window(hwnd: HWND, st: &mut PreviewState, anchor: Option<RECT>) {
    let Some(img) = &st.image else {
        return;
    };
    let pt = match anchor {
        Some(a) => POINT {
            x: (a.left + a.right) / 2,
            y: (a.top + a.bottom) / 2,
        },
        None => {
            let mut cur = RECT::default();
            let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut cur);
            POINT {
                x: (cur.left + cur.right) / 2,
                y: (cur.top + cur.bottom) / 2,
            }
        }
    };

    let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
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
            right: 1366,
            bottom: 728,
        }
    };

    let work_w = (work.right - work.left).max(600);
    let work_h = (work.bottom - work.top).max(400);
    let hh = st.header_h();
    let pad = st.sc(12);

    let max_canvas_w = ((work_w as f32) * 0.84) as i32 - pad * 2;
    let max_canvas_h = ((work_h as f32) * 0.82) as i32 - hh - pad * 2;

    let iw = img.width as f32;
    let ih = img.height as f32;
    let scale = (max_canvas_w as f32 / iw)
        .min(max_canvas_h as f32 / ih)
        .min(1.0);
    let disp_w = (iw * scale).round().max(48.0) as i32;
    let disp_h = (ih * scale).round().max(48.0) as i32;

    let min_win_w = st.sc(520);
    let min_win_h = hh + st.sc(110);

    st.width = (disp_w + pad * 2).max(min_win_w);
    st.height = (hh + disp_h + pad * 2).max(min_win_h);
    st.layout_toolbar();

    let cx = (st.width - disp_w) / 2;
    let cy = hh + ((st.height - hh) - disp_h) / 2;
    st.canvas_rc = RECT {
        left: cx,
        top: cy,
        right: cx + disp_w,
        bottom: cy + disp_h,
    };

    let wx = work.left + (work_w - st.width) / 2;
    let wy = work.top + (work_h - st.height) / 2;
    let _ = SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        wx,
        wy,
        st.width,
        st.height,
        SWP_SHOWWINDOW,
    );
}

unsafe fn perform_undo(hwnd: HWND, st: &mut PreviewState) {
    if let Some(prev) = st.undo_stack.pop() {
        let size_changed = st
            .image
            .as_ref()
            .map(|i| i.width != prev.width || i.height != prev.height)
            .unwrap_or(true);
        st.image = Some(prev);
        if size_changed {
            fit_preview_window(hwnd, st, None);
        }
        let _ = InvalidateRect(hwnd, None, false);
    }
}

unsafe fn perform_copy(hwnd: HWND, st: &mut PreviewState) {
    if let Some(img) = &st.image {
        let export = scale_image_export(img, st.export_scale_pct);
        let ok = copy_image_to_clipboard(hwnd, &export);
        drop(export);
        if ok {
            st.status_flash = Some("✓ تم النسخ");
            let _ = InvalidateRect(hwnd, None, false);
            let _ = SetTimer(hwnd, TIMER_PREVIEW_FLASH, 1100, None);
        }
    }
}

unsafe fn perform_save(hwnd: HWND, st: &mut PreviewState) {
    if st.image.is_none() {
        return;
    }
    if let Some(path) = prompt_save_png_dialog(hwnd) {
        if let Some(img) = &st.image {
            let export = scale_image_export(img, st.export_scale_pct);
            let res = save_bgra_as_png(&export, &path);
            drop(export);
            match res {
                Ok(()) => {
                    st.status_flash = Some("✓ تم الحفظ");
                    let _ = InvalidateRect(hwnd, None, false);
                    let _ = SetTimer(hwnd, TIMER_PREVIEW_FLASH, 1200, None);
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
                }
            }
        }
    }
    let _ = SetForegroundWindow(hwnd);
}

unsafe fn draw_pill_with_icon(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    rc: &RECT,
    icon: Option<IconKind>,
    label: &str,
    bg: u32,
    fg: u32,
    rad: i32,
    dpi: i32,
) {
    let b = CreateSolidBrush(COLORREF(bg));
    let p = CreatePen(PS_SOLID, 1, COLORREF(bg));
    let ob = SelectObject(hdc, b);
    let op = SelectObject(hdc, p);
    let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, rad, rad);
    let _ = SelectObject(hdc, ob);
    let _ = SelectObject(hdc, op);
    let _ = DeleteObject(b);
    let _ = DeleteObject(p);

    let sc = |px: i32| (px * dpi + 48) / 96;
    if let Some(ik) = icon {
        if label.is_empty() {
            draw_icon(hdc, rc, ik, fg, dpi);
            return;
        }
        let icon_rc = RECT {
            left: rc.left + sc(4),
            top: rc.top,
            right: rc.left + sc(18),
            bottom: rc.bottom,
        };
        draw_icon(hdc, &icon_rc, ik, fg, dpi);

        SetTextColor(hdc, COLORREF(fg));
        let mut trc = RECT {
            left: rc.left + sc(17),
            top: rc.top,
            right: rc.right - sc(3),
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

unsafe fn paint_preview(hwnd: HWND, st: &PreviewState) {
    let mut ps = PAINTSTRUCT::default();
    let hdc_win = BeginPaint(hwnd, &mut ps);

    // Double-buffered painting so dragging tools renders at 60 FPS with zero flicker
    let mem_dc = CreateCompatibleDC(hdc_win);
    let mem_bm = CreateCompatibleBitmap(hdc_win, st.width, st.height);
    let old_bm = SelectObject(mem_dc, mem_bm);
    let hdc = mem_dc;

    let pal = prev_palette(st.dark, st.accent);
    let hh = st.header_h();

    // Background & Canvas area
    let full = RECT {
        left: 0,
        top: 0,
        right: st.width,
        bottom: st.height,
    };
    let canvas_b = CreateSolidBrush(COLORREF(pal.canvas_bg));
    FillRect(hdc, &full, canvas_b);
    let _ = DeleteObject(canvas_b);

    // Header bar
    let hdr_rc = RECT {
        left: 0,
        top: 0,
        right: st.width,
        bottom: hh,
    };
    let hdr_b = CreateSolidBrush(COLORREF(pal.header_bg));
    FillRect(hdc, &hdr_rc, hdr_b);
    let _ = DeleteObject(hdr_b);

    let div_p = CreatePen(PS_SOLID, 1, COLORREF(pal.divider));
    let odp = SelectObject(hdc, div_p);
    let _ = MoveToEx(hdc, 0, hh, None);
    let _ = LineTo(hdc, st.width, hh);
    let _ = SelectObject(hdc, odp);
    let _ = DeleteObject(div_p);

    // Toolbar buttons with crisp featherlight icons
    let old_f = SelectObject(hdc, st.font);
    SetBkMode(hdc, TRANSPARENT);
    let rad = st.sc(7);

    let tool_btn = |rc: &RECT, ik: IconKind, lbl: &str, t: Tool, b_id: PreviewBtn| {
        let (bg, fg) = if st.tool == t {
            (pal.accent, pal.accent_text)
        } else if st.hovered == b_id {
            (pal.pill_hover, pal.text)
        } else {
            (pal.pill_bg, pal.text)
        };
        draw_pill_with_icon(hdc, rc, Some(ik), lbl, bg, fg, rad, st.dpi);
    };
    tool_btn(&st.rc_pen, IconKind::Pen, "قلم", Tool::Pen, PreviewBtn::Pen);
    tool_btn(&st.rc_rect, IconKind::Rect, "مربع", Tool::Rect, PreviewBtn::Rect);
    tool_btn(&st.rc_blur, IconKind::Blur, "طمس", Tool::Blur, PreviewBtn::Blur);
    tool_btn(&st.rc_crop, IconKind::Crop, "قص", Tool::Crop, PreviewBtn::Crop);

    // Scale cycle pill (100% / 200% / 50%)
    let scale_lbl = format!("{}%", st.export_scale_pct);
    let (sc_bg, sc_fg) = if st.export_scale_pct != 100 {
        (pal.accent, pal.accent_text)
    } else if st.hovered == PreviewBtn::Scale {
        (pal.pill_hover, pal.text)
    } else {
        (pal.pill_bg, pal.muted)
    };
    draw_pill_with_icon(hdc, &st.rc_scale, None, &scale_lbl, sc_bg, sc_fg, rad, st.dpi);

    // Minimalist Undo icon button
    let can_undo = !st.undo_stack.is_empty();
    let (u_bg, u_fg) = if can_undo && st.hovered == PreviewBtn::Undo {
        (pal.pill_hover, pal.text)
    } else if can_undo {
        (pal.pill_bg, pal.text)
    } else {
        (pal.header_bg, pal.muted)
    };
    draw_pill_with_icon(hdc, &st.rc_undo, Some(IconKind::Undo), "", u_bg, u_fg, rad, st.dpi);

    // Copy & Save (or green status flash)
    if let Some(flash) = st.status_flash {
        let flash_rc = RECT {
            left: st.rc_copy.left,
            top: st.rc_copy.top,
            right: st.rc_save.right,
            bottom: st.rc_save.bottom,
        };
        draw_pill_with_icon(
            hdc,
            &flash_rc,
            Some(IconKind::Check),
            flash,
            pal.success_bg,
            pal.accent_text,
            rad,
            st.dpi,
        );
    } else {
        let copy_bg = if st.hovered == PreviewBtn::Copy {
            st.accent.hover_colorref()
        } else {
            pal.accent
        };
        draw_pill_with_icon(
            hdc,
            &st.rc_copy,
            Some(IconKind::Copy),
            "نسخ",
            copy_bg,
            pal.accent_text,
            rad,
            st.dpi,
        );
        let save_bg = if st.hovered == PreviewBtn::Save {
            pal.pill_hover
        } else {
            pal.pill_bg
        };
        draw_pill_with_icon(
            hdc,
            &st.rc_save,
            Some(IconKind::Save),
            "حفظ",
            save_bg,
            pal.text,
            rad,
            st.dpi,
        );
    }

    let (cl_bg, cl_fg) = if st.hovered == PreviewBtn::Close {
        (pal.danger_hover, pal.accent_text)
    } else {
        (pal.header_bg, pal.muted)
    };
    draw_pill_with_icon(hdc, &st.rc_close, Some(IconKind::Close), "", cl_bg, cl_fg, rad, st.dpi);
    let _ = SelectObject(hdc, old_f);

    // Render screenshot image crisp via StretchDIBits(HALFTONE)
    if let Some(img) = &st.image {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: img.width as i32,
                biHeight: -(img.height as i32), // top-down BGRA
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let _ = SetStretchBltMode(hdc, HALFTONE);
        let _ = SetBrushOrgEx(hdc, 0, 0, None);
        let cw = st.canvas_rc.right - st.canvas_rc.left;
        let ch = st.canvas_rc.bottom - st.canvas_rc.top;
        let _ = StretchDIBits(
            hdc,
            st.canvas_rc.left,
            st.canvas_rc.top,
            cw,
            ch,
            0,
            0,
            img.width as i32,
            img.height as i32,
            Some(img.pixels.as_ptr() as *const c_void),
            &bmi,
            DIB_RGB_COLORS,
            SRCCOPY,
        );

        // Subtle frame around screenshot canvas
        let fp = CreatePen(PS_SOLID, 1, COLORREF(pal.divider));
        let ofp = SelectObject(hdc, fp);
        let _ = MoveToEx(hdc, st.canvas_rc.left - 1, st.canvas_rc.top - 1, None);
        let _ = LineTo(hdc, st.canvas_rc.right, st.canvas_rc.top - 1);
        let _ = LineTo(hdc, st.canvas_rc.right, st.canvas_rc.bottom);
        let _ = LineTo(hdc, st.canvas_rc.left - 1, st.canvas_rc.bottom);
        let _ = LineTo(hdc, st.canvas_rc.left - 1, st.canvas_rc.top - 1);
        let _ = SelectObject(hdc, ofp);
        let _ = DeleteObject(fp);

        // Live rubber-band preview while dragging Rect, Blur, or Crop
        if st.dragging && st.tool != Tool::Pen {
            let (x0, y0) = st.image_to_client(
                st.drag_start_ix.min(st.drag_curr_ix),
                st.drag_start_iy.min(st.drag_curr_iy),
            );
            let (x1, y1) = st.image_to_client(
                st.drag_start_ix.max(st.drag_curr_ix),
                st.drag_start_iy.max(st.drag_curr_iy),
            );
            let color = match st.tool {
                Tool::Rect => COLORREF(0x00_44_44_EF), // crimson
                Tool::Blur => COLORREF(0x00_F8_BD_38), // sky blue
                Tool::Crop => COLORREF(0x00_5E_C5_22), // emerald green
                Tool::Pen => COLORREF(0x00_44_44_EF),
            };
            let pen = CreatePen(PS_SOLID, 2, color);
            let op = SelectObject(hdc, pen);
            let _ = MoveToEx(hdc, x0, y0, None);
            let _ = LineTo(hdc, x1, y0);
            let _ = LineTo(hdc, x1, y1);
            let _ = LineTo(hdc, x0, y1);
            let _ = LineTo(hdc, x0, y0);
            let _ = SelectObject(hdc, op);
            let _ = DeleteObject(pen);
        }
    }

    // Outer 1px window border
    let bp = CreatePen(PS_SOLID, 1, COLORREF(pal.border));
    let obp = SelectObject(hdc, bp);
    let _ = MoveToEx(hdc, 0, 0, None);
    let _ = LineTo(hdc, st.width - 1, 0);
    let _ = LineTo(hdc, st.width - 1, st.height - 1);
    let _ = LineTo(hdc, 0, st.height - 1);
    let _ = LineTo(hdc, 0, 0);
    let _ = SelectObject(hdc, obp);
    let _ = DeleteObject(bp);

    let _ = BitBlt(hdc_win, 0, 0, st.width, st.height, hdc, 0, 0, SRCCOPY);
    let _ = SelectObject(mem_dc, old_bm);
    let _ = DeleteObject(mem_bm);
    let _ = DeleteDC(mem_dc);
    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn preview_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PreviewState;

    match msg {
        WM_PAINT => {
            if !ptr.is_null() {
                paint_preview(hwnd, &*ptr);
                return LRESULT(0);
            }
        }
        WM_MOUSEMOVE => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;

                if st.dragging {
                    if let Some((ix, iy)) = st.client_to_image(x, y) {
                        if st.tool == Tool::Pen {
                            let prev_x = st.drag_curr_ix;
                            let prev_y = st.drag_curr_iy;
                            if let Some(img) = &mut st.image {
                                draw_pen_segment(img, prev_x, prev_y, ix, iy, 3, DRAW_BGR);
                            }
                        }
                        st.drag_curr_ix = ix;
                        st.drag_curr_iy = iy;
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                    return LRESULT(0);
                }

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

                let hit = st.hit_btn(x, y);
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
                if st.hovered != PreviewBtn::None {
                    st.hovered = PreviewBtn::None;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            if !ptr.is_null() {
                let st = &*ptr;
                let mut pt = POINT::default();
                let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                let cur_id = if st.hovered != PreviewBtn::None {
                    IDC_HAND
                } else if pt_in(pt.x, pt.y, &st.canvas_rc) {
                    IDC_CROSS
                } else {
                    IDC_ARROW
                };
                if let Ok(cur) = LoadCursorW(None, cur_id) {
                    SetCursor(cur);
                    return LRESULT(1);
                }
            }
        }
        WM_LBUTTONDOWN => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;

                match st.hit_btn(x, y) {
                    PreviewBtn::Pen => {
                        st.tool = Tool::Pen;
                        let _ = InvalidateRect(hwnd, None, false);
                        return LRESULT(0);
                    }
                    PreviewBtn::Rect => {
                        st.tool = Tool::Rect;
                        let _ = InvalidateRect(hwnd, None, false);
                        return LRESULT(0);
                    }
                    PreviewBtn::Blur => {
                        st.tool = Tool::Blur;
                        let _ = InvalidateRect(hwnd, None, false);
                        return LRESULT(0);
                    }
                    PreviewBtn::Crop => {
                        st.tool = Tool::Crop;
                        let _ = InvalidateRect(hwnd, None, false);
                        return LRESULT(0);
                    }
                    PreviewBtn::Scale => {
                        st.export_scale_pct = match st.export_scale_pct {
                            100 => 200,
                            200 => 50,
                            _ => 100,
                        };
                        let _ = InvalidateRect(hwnd, None, false);
                        return LRESULT(0);
                    }
                    PreviewBtn::Undo => {
                        perform_undo(hwnd, st);
                        return LRESULT(0);
                    }
                    PreviewBtn::Copy => {
                        perform_copy(hwnd, st);
                        return LRESULT(0);
                    }
                    PreviewBtn::Save => {
                        perform_save(hwnd, st);
                        return LRESULT(0);
                    }
                    PreviewBtn::Close => {
                        st.clear_all_ram();
                        let _ = KillTimer(hwnd, TIMER_PREVIEW_FLASH);
                        let _ = ShowWindow(hwnd, SW_HIDE);
                        return LRESULT(0);
                    }
                    PreviewBtn::None => {}
                }

                // Dragging empty header space moves the preview window
                if y < st.header_h() {
                    let _ = ReleaseCapture();
                    SendMessageW(
                        hwnd,
                        WM_NCLBUTTONDOWN,
                        WPARAM(HTCAPTION as usize),
                        LPARAM(0),
                    );
                    return LRESULT(0);
                }

                // Start drawing/blurring/cropping on the canvas
                if pt_in(x, y, &st.canvas_rc) {
                    if let Some((ix, iy)) = st.client_to_image(x, y) {
                        st.push_undo();
                        st.dragging = true;
                        st.drag_start_ix = ix;
                        st.drag_start_iy = iy;
                        st.drag_curr_ix = ix;
                        st.drag_curr_iy = iy;
                        if st.tool == Tool::Pen {
                            if let Some(img) = &mut st.image {
                                draw_pen_segment(img, ix, iy, ix, iy, 3, DRAW_BGR);
                            }
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                        SetCapture(hwnd);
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
                    let x0 = st.drag_start_ix.min(st.drag_curr_ix);
                    let y0 = st.drag_start_iy.min(st.drag_curr_iy);
                    let x1 = st.drag_start_ix.max(st.drag_curr_ix);
                    let y1 = st.drag_start_iy.max(st.drag_curr_iy);

                    match st.tool {
                        Tool::Pen => {}
                        Tool::Rect => {
                            if x1 - x0 >= 4 && y1 - y0 >= 4 {
                                if let Some(img) = &mut st.image {
                                    draw_rect_outline(img, x0, y0, x1, y1, 3, DRAW_BGR);
                                }
                            } else {
                                let _ = st.undo_stack.pop();
                            }
                        }
                        Tool::Blur => {
                            if x1 - x0 >= 4 && y1 - y0 >= 4 {
                                if let Some(img) = &mut st.image {
                                    apply_mosaic_blur(img, x0, y0, x1, y1, 10);
                                }
                            } else {
                                let _ = st.undo_stack.pop();
                            }
                        }
                        Tool::Crop => {
                            if x1 - x0 >= 12 && y1 - y0 >= 12 {
                                if let Some(img) = &st.image {
                                    if let Some(cropped) = crop_image(img, x0, y0, x1, y1) {
                                        st.image = Some(cropped);
                                        fit_preview_window(hwnd, st, None);
                                    }
                                }
                            } else {
                                let _ = st.undo_stack.pop();
                            }
                        }
                    }
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            return LRESULT(0);
        }
        WM_TIMER => {
            if wparam.0 == TIMER_PREVIEW_FLASH && !ptr.is_null() {
                let st = &mut *ptr;
                let _ = KillTimer(hwnd, TIMER_PREVIEW_FLASH);
                st.status_flash = None;
                let _ = InvalidateRect(hwnd, None, false);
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

// ============================================================================
// Pure-Rust In-RAM Image Editing Primitives (0 external crates, unit-tested!)
// ============================================================================

pub fn clone_image(src: &BgraImage) -> BgraImage {
    BgraImage {
        width: src.width,
        height: src.height,
        pixels: src.pixels.clone(),
    }
}

pub fn draw_pen_segment(
    img: &mut BgraImage,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    radius: i32,
    bgr: [u8; 3],
) {
    let w = img.width as i32;
    let h = img.height as i32;
    let dx = (x1 - x0) as f32;
    let dy = (y1 - y0) as f32;
    let steps = dx.hypot(dy).ceil().max(1.0) as i32;
    let r2 = radius * radius;

    for s in 0..=steps {
        let t = s as f32 / steps as f32;
        let cx = (x0 as f32 + dx * t).round() as i32;
        let cy = (y0 as f32 + dy * t).round() as i32;
        for oy in -radius..=radius {
            let py = cy + oy;
            if py < 0 || py >= h {
                continue;
            }
            for ox in -radius..=radius {
                if ox * ox + oy * oy > r2 {
                    continue;
                }
                let px = cx + ox;
                if px < 0 || px >= w {
                    continue;
                }
                let idx = ((py * w + px) * 4) as usize;
                img.pixels[idx] = bgr[0];
                img.pixels[idx + 1] = bgr[1];
                img.pixels[idx + 2] = bgr[2];
                img.pixels[idx + 3] = 255;
            }
        }
    }
}

pub fn draw_rect_outline(
    img: &mut BgraImage,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    thickness: i32,
    bgr: [u8; 3],
) {
    let w = img.width as i32;
    let h = img.height as i32;
    let lx = x0.min(x1).clamp(0, w - 1);
    let rx = x0.max(x1).clamp(0, w - 1);
    let ty = y0.min(y1).clamp(0, h - 1);
    let by = y0.max(y1).clamp(0, h - 1);

    let mut set = |x: i32, y: i32| {
        if x >= 0 && x < w && y >= 0 && y < h {
            let idx = ((y * w + x) * 4) as usize;
            img.pixels[idx] = bgr[0];
            img.pixels[idx + 1] = bgr[1];
            img.pixels[idx + 2] = bgr[2];
            img.pixels[idx + 3] = 255;
        }
    };

    for t in 0..thickness {
        for x in lx..=rx {
            set(x, ty + t);
            set(x, by - t);
        }
        for y in ty..=by {
            set(lx + t, y);
            set(rx - t, y);
        }
    }
}

/// Irreversible block-averaged mosaic pixelation for hiding sensitive text/numbers cleanly.
pub fn apply_mosaic_blur(
    img: &mut BgraImage,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    block_size: i32,
) {
    let w = img.width as i32;
    let h = img.height as i32;
    let lx = x0.min(x1).clamp(0, w - 1);
    let rx = x0.max(x1).clamp(0, w - 1);
    let ty = y0.min(y1).clamp(0, h - 1);
    let by = y0.max(y1).clamp(0, h - 1);
    let bs = block_size.max(4);

    let mut y = ty;
    while y <= by {
        let y_end = (y + bs - 1).min(by);
        let mut x = lx;
        while x <= rx {
            let x_end = (x + bs - 1).min(rx);
            let mut sb = 0u64;
            let mut sg = 0u64;
            let mut sr = 0u64;
            let mut count = 0u64;

            for yy in y..=y_end {
                for xx in x..=x_end {
                    let idx = ((yy * w + xx) * 4) as usize;
                    sb += img.pixels[idx] as u64;
                    sg += img.pixels[idx + 1] as u64;
                    sr += img.pixels[idx + 2] as u64;
                    count += 1;
                }
            }
            if count > 0 {
                let ab = (sb / count) as u8;
                let ag = (sg / count) as u8;
                let ar = (sr / count) as u8;
                for yy in y..=y_end {
                    for xx in x..=x_end {
                        let idx = ((yy * w + xx) * 4) as usize;
                        img.pixels[idx] = ab;
                        img.pixels[idx + 1] = ag;
                        img.pixels[idx + 2] = ar;
                        img.pixels[idx + 3] = 255;
                    }
                }
            }
            x += bs;
        }
        y += bs;
    }
}

pub fn crop_image(src: &BgraImage, x0: i32, y0: i32, x1: i32, y1: i32) -> Option<BgraImage> {
    let w = src.width as i32;
    let h = src.height as i32;
    let lx = x0.min(x1).clamp(0, w - 1) as usize;
    let rx = x0.max(x1).clamp(0, w) as usize;
    let ty = y0.min(y1).clamp(0, h - 1) as usize;
    let by = y0.max(y1).clamp(0, h) as usize;
    let cw = rx.saturating_sub(lx);
    let ch = by.saturating_sub(ty);
    if cw < 8 || ch < 8 {
        return None;
    }
    let sw = src.width as usize;
    let mut pixels = vec![0u8; cw * ch * 4];
    for row in 0..ch {
        let s_off = ((ty + row) * sw + lx) * 4;
        let d_off = row * cw * 4;
        pixels[d_off..d_off + cw * 4].copy_from_slice(&src.pixels[s_off..s_off + cw * 4]);
    }
    Some(BgraImage {
        width: cw as u32,
        height: ch as u32,
        pixels,
    })
}

/// Scales the exported screenshot cleanly: 100% lossless 1:1, 200% crisp Catmull-Rom, or 50% area-averaged downscale.
pub fn scale_image_export(src: &BgraImage, scale_pct: u32) -> BgraImage {
    match scale_pct {
        200 if src.width * 2 <= 4096 && src.height * 2 <= 4096 => upscale_bicubic(src, 2),
        50 if src.width >= 16 && src.height >= 16 => {
            let sw = src.width as usize;
            let dw = (src.width / 2) as usize;
            let dh = (src.height / 2) as usize;
            let mut dst = vec![255u8; dw * dh * 4];
            for y in 0..dh {
                for x in 0..dw {
                    let i00 = ((y * 2) * sw + (x * 2)) * 4;
                    let i10 = ((y * 2) * sw + (x * 2 + 1)) * 4;
                    let i01 = ((y * 2 + 1) * sw + (x * 2)) * 4;
                    let i11 = ((y * 2 + 1) * sw + (x * 2 + 1)) * 4;
                    let di = (y * dw + x) * 4;
                    for c in 0..3 {
                        let sum = src.pixels[i00 + c] as u32
                            + src.pixels[i10 + c] as u32
                            + src.pixels[i01 + c] as u32
                            + src.pixels[i11 + c] as u32;
                        dst[di + c] = (sum / 4) as u8;
                    }
                    dst[di + 3] = 255;
                }
            }
            BgraImage {
                width: dw as u32,
                height: dh as u32,
                pixels: dst,
            }
        }
        _ => clone_image(src),
    }
}
