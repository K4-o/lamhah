use crate::icons::{draw_icon, IconKind};
use crate::util::{copy_text_to_clipboard, is_windows_11, is_windows_dark_mode, to_wide};
use lamhah_core::config::{AccentColor, ThemeMode};
use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    FillRect, GetMonitorInfoW, InvalidateRect, LineTo, MonitorFromPoint, MoveToEx, RoundRect,
    SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DT_CENTER, DT_RIGHT, DT_RTLREADING, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE,
    HFONT, MONITORINFO, MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows::Win32::UI::Controls::RichEdit::{
    CHARFORMAT2W, CFM_COLOR, CFM_FACE, CFM_SIZE, EM_REQUESTRESIZE, EM_SETBKGNDCOLOR,
    EM_SETCHARFORMAT, EM_SETEVENTMASK, EM_SETPARAFORMAT, EM_SETTEXTMODE, ENM_CHANGE,
    ENM_REQUESTRESIZE, EN_REQUESTRESIZE, PARAFORMAT2, PFA_LEFT, PFA_RIGHT, PFM_ALIGNMENT,
    PFM_RTLPARA, REQRESIZE, SCF_ALL, TM_PLAINTEXT,
};
use windows::Win32::UI::Controls::{EM_SETRECT, NMHDR, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW,
    GetWindowTextW, IsWindowVisible, KillTimer, LoadCursorW, MoveWindow, PostMessageW,
    RegisterClassW, SendMessageW, SetCursor, SetTimer, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, ShowWindow, CS_DROPSHADOW, CS_HREDRAW, CS_VREDRAW, EN_CHANGE, ES_AUTOVSCROLL,
    ES_MULTILINE, ES_READONLY, GWL_EXSTYLE, GWLP_USERDATA, HMENU, HTCAPTION, HWND_TOPMOST,
    IDC_ARROW, IDC_HAND, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW,
    WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_COMMAND, WM_DESTROY, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WM_NCLBUTTONDOWN, WM_NOTIFY, WM_PAINT, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_CHILD,
    WS_CLIPCHILDREN, WS_EX_RIGHT, WS_EX_RTLREADING, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WS_VISIBLE, WS_VSCROLL,
};

pub const WM_CARD_ACTION: u32 = WM_APP + 40;
pub const WM_CARD_SOURCE_EDITED: u32 = WM_APP + 41;
pub const CARD_ACTION_SWAP_LANG: usize = 1;
pub const CARD_ACTION_TOGGLE_AI: usize = 2;
pub const CARD_ACTION_START_CAPTURE: usize = 3;
pub const CARD_ACTION_OPEN_SETTINGS: usize = 4;
pub const CARD_ACTION_OPEN_QR_URL: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CardMode {
    Welcome,
    Translate,
    QrCode { is_url: bool },
}

const TIMER_COPY_FEEDBACK: usize = 101;
const TIMER_RETRANSLATE: usize = 102;
const TIMER_COPY_SOURCE: usize = 103;
const TIMER_COPY_TARGET: usize = 104;
const ID_RICHEDIT: isize = 2001;
const ID_SOURCE_RICH: isize = 2002;

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnId {
    None,
    Close,
    Pin,
    Copy,
    CopySource,
    CopyTarget,
    LangSwap,
    EngineToggle,
}

#[derive(Clone, Copy)]
struct Palette {
    bg: u32,        // BGR COLORREF
    source_bg: u32,
    header_bg: u32,
    border: u32,
    divider: u32,
    text: u32,
    source_text: u32,
    muted: u32,
    error: u32,
    pill_bg: u32,
    pill_hover: u32,
    accent: u32,
    accent_text: u32,
    success_bg: u32,
    danger_hover: u32,
}

fn palette_for(dark: bool, accent: AccentColor) -> Palette {
    let acc = accent.colorref();
    if dark {
        Palette {
            bg: 0x00_24_17_14,          // #141724 sleek midnight indigo
            source_bg: 0x00_1C_12_0F,   // #0F121C recessed dark input
            header_bg: 0x00_2E_1E_1A,   // #1A1E2E elevated header
            border: 0x00_48_31_2B,      // #2B3148 subtle indigo hairline
            divider: 0x00_3A_27_22,     // #22273A clean inner divider
            text: 0x00_FB_F6_F3,        // #F3F6FB crisp light text
            source_text: 0x00_E5_D6_CE, // #CED6E5 soft source text
            muted: 0x00_B5_9C_90,       // #909CB5 calm muted slate
            error: 0x00_71_71_F8,       // #F87171
            pill_bg: 0x00_3C_29_24,     // #24293C
            pill_hover: 0x00_50_38_31,  // #313850
            accent: acc,
            accent_text: 0x00_FF_FF_FF, // #FFFFFF
            success_bg: 0x00_59_8A_15,  // #158A59
            danger_hover: 0x00_3B_2A_7F,
        }
    } else {
        Palette {
            bg: 0x00_FF_FF_FF,          // #FFFFFF
            source_bg: 0x00_FB_F6_F4,   // #F4F6FB airy light input
            header_bg: 0x00_FD_FA_F8,   // #F8FAFD soft header
            border: 0x00_EE_E2_DC,      // #DCE2EE crisp hairline
            divider: 0x00_F4_EC_E8,     // #E8ECF4 subtle divider
            text: 0x00_33_22_1C,        // #1C2233 crisp dark ink
            source_text: 0x00_55_41_33, // #334155
            muted: 0x00_88_70_64,       // #647088
            error: 0x00_26_26_DC,       // #DC2626
            pill_bg: 0x00_F7_EF_EB,     // #EBEFF7
            pill_hover: 0x00_EE_E2_DC,  // #DCE2EE
            accent: acc,
            accent_text: 0x00_FF_FF_FF, // #FFFFFF
            success_bg: 0x00_59_8A_15,  // #158A59
            danger_hover: 0x00_D5_D5_FE,
        }
    }
}

struct CardState {
    main_hwnd: HWND,
    source_rich: HWND,
    rich_hwnd: HWND,
    ui_font: HFONT,
    label_font: HFONT,
    dpi: i32,
    dark: bool,
    accent: AccentColor,
    pinned: bool,
    copied_flash: bool,
    source_copied_flash: bool,
    target_copied_flash: bool,
    has_ai: bool,
    is_ai_active: bool,
    lang_label: String,
    engine_label: String,
    source_text: String,
    source_is_rtl: bool,
    current_text: String,
    is_rtl: bool,
    is_error: bool,
    is_loading: bool,
    mode: CardMode,
    suppress_source_change: bool,
    source_box_h: i32,
    target_box_h: i32,
    anchor_rect: RECT,
    width: i32,
    height: i32,
    hovered: BtnId,
    tracking_mouse: bool,
    rc_close: RECT,
    rc_pin: RECT,
    rc_copy: RECT,
    rc_copy_source: RECT,
    rc_copy_target: RECT,
    rc_lang: RECT,
    rc_engine: RECT,
}

impl CardState {
    fn scale(&self, px: i32) -> i32 {
        (px * self.dpi + 48) / 96
    }

    fn header_height(&self) -> i32 {
        self.scale(40)
    }

    fn layout_header_buttons(&mut self) {
        let h = self.header_height();
        let pad_y = self.scale(7);
        let btn_h = h - pad_y * 2;
        let gap = self.scale(6);
        let pad_x = self.scale(10);

        // Right-side header icon buttons: sleek compact [Pin] [X] (and [Copy] in QrCode mode)
        let icon_w = self.scale(28);

        let mut rx = self.width - pad_x;
        self.rc_close = RECT {
            left: rx - icon_w,
            top: pad_y,
            right: rx,
            bottom: pad_y + btn_h,
        };
        rx -= icon_w + gap;
        self.rc_pin = RECT {
            left: rx - icon_w,
            top: pad_y,
            right: rx,
            bottom: pad_y + btn_h,
        };
        rx -= icon_w + gap;
        if matches!(self.mode, CardMode::QrCode { .. }) {
            self.rc_copy = RECT {
                left: rx - icon_w,
                top: pad_y,
                right: rx,
                bottom: pad_y + btn_h,
            };
        } else {
            self.rc_copy = RECT::default();
        }

        // Left-side badges: adapt cleanly per CardMode
        let mut lx = pad_x;
        let lang_w = match self.mode {
            CardMode::Welcome => self.scale(86),
            CardMode::QrCode { .. } => self.scale(78),
            CardMode::Translate => self.scale(84),
        };
        self.rc_lang = RECT {
            left: lx,
            top: pad_y,
            right: lx + lang_w,
            bottom: pad_y + btn_h,
        };
        lx += lang_w + gap;

        let eng_w = match self.mode {
            CardMode::Welcome => self.scale(74),
            CardMode::QrCode { is_url: true } => self.scale(86),
            CardMode::QrCode { is_url: false } => 0,
            CardMode::Translate => {
                if self.engine_label.chars().count() > 6 {
                    self.scale(82)
                } else {
                    self.scale(56)
                }
            }
        };
        let max_right_left_group = if self.rc_copy.right > self.rc_copy.left {
            self.rc_copy.left - gap
        } else {
            self.rc_pin.left - gap
        };
        self.rc_engine = RECT {
            left: lx,
            top: pad_y,
            right: if eng_w > 0 {
                (lx + eng_w).min(max_right_left_group)
            } else {
                lx
            },
            bottom: pad_y + btn_h,
        };

        self.layout_pane_copy_buttons();
    }

    fn layout_pane_copy_buttons(&mut self) {
        if self.mode != CardMode::Translate {
            self.rc_copy_source = RECT::default();
            self.rc_copy_target = RECT::default();
            return;
        }
        let hh = self.header_height();
        let pad = self.scale(10);
        let src_h = self.source_box_h.clamp(self.scale(32), self.scale(116));
        let src_y = hh + self.scale(26);
        let split_y = src_y + src_h + self.scale(10);

        let mini_h = self.scale(20);
        let mini_w = self.scale(26);

        self.rc_copy_source = RECT {
            left: pad,
            top: hh + self.scale(3),
            right: pad + mini_w,
            bottom: hh + self.scale(3) + mini_h,
        };
        self.rc_copy_target = RECT {
            left: pad,
            top: split_y + self.scale(3),
            right: pad + mini_w,
            bottom: split_y + self.scale(3) + mini_h,
        };
    }

    fn hit_test_button(&self, x: i32, y: i32) -> BtnId {
        if pt_in_rect(x, y, &self.rc_close) {
            BtnId::Close
        } else if self.mode != CardMode::Welcome && pt_in_rect(x, y, &self.rc_pin) {
            BtnId::Pin
        } else if matches!(self.mode, CardMode::QrCode { .. }) && pt_in_rect(x, y, &self.rc_copy) {
            BtnId::Copy
        } else if self.mode == CardMode::Translate && pt_in_rect(x, y, &self.rc_copy_source) {
            BtnId::CopySource
        } else if self.mode == CardMode::Translate && pt_in_rect(x, y, &self.rc_copy_target) {
            BtnId::CopyTarget
        } else if matches!(self.mode, CardMode::Welcome | CardMode::Translate)
            && pt_in_rect(x, y, &self.rc_lang)
        {
            BtnId::LangSwap
        } else if (self.mode == CardMode::Welcome
            || matches!(self.mode, CardMode::QrCode { is_url: true })
            || (self.mode == CardMode::Translate && self.has_ai))
            && pt_in_rect(x, y, &self.rc_engine)
        {
            BtnId::EngineToggle
        } else {
            BtnId::None
        }
    }
}

fn pt_in_rect(x: i32, y: i32, rc: &RECT) -> bool {
    x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom
}

pub struct TranslationCard {
    hwnd: HWND,
}

impl TranslationCard {
    pub fn create(
        main_hwnd: HWND,
        theme: ThemeMode,
        accent: AccentColor,
    ) -> Result<Self, String> {
        unsafe {
            // Load native Windows RichEdit 4.1 (MSFTEDIT.DLL) for flawless Arabic RTL shaping & selection
            let dll = to_wide("Msftedit.dll");
            let _ = LoadLibraryW(PCWSTR(dll.as_ptr()));

            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class_name = to_wide("LamhahCardClass");
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW | CS_DROPSHADOW,
                lpfnWndProc: Some(card_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                PCWSTR(class_name.as_ptr()),
                PCWSTR::null(),
                WS_POPUP | WS_CLIPCHILDREN,
                0,
                0,
                420,
                140,
                None,
                HMENU::default(),
                hinst,
                None,
            )
            .map_err(|e| format!("Card CreateWindowExW: {e}"))?;

            let dpi = (GetDpiForWindow(hwnd) as i32).max(96);
            let dark = resolve_dark_mode(theme);

            let rich_class = to_wide("RICHEDIT50W");
            // Top pane: Editable captured/source text
            let source_rich = CreateWindowExW(
                Default::default(),
                PCWSTR(rich_class.as_ptr()),
                PCWSTR::null(),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_VSCROLL
                    | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                        (ES_MULTILINE | ES_AUTOVSCROLL) as u32,
                    ),
                12,
                62,
                396,
                46,
                hwnd,
                HMENU(ID_SOURCE_RICH as *mut c_void),
                hinst,
                None,
            )
            .map_err(|e| format!("Source RichEdit CreateWindowExW: {e}"))?;

            // Force plain-text mode so pasting formatted text (Ctrl+V) never breaks dark/light styling!
            SendMessageW(
                source_rich,
                EM_SETTEXTMODE,
                WPARAM(TM_PLAINTEXT.0 as usize),
                LPARAM(0),
            );
            SendMessageW(
                source_rich,
                EM_SETEVENTMASK,
                WPARAM(0),
                LPARAM((ENM_REQUESTRESIZE | ENM_CHANGE) as isize),
            );

            // Bottom pane: Read-only selectable translated text
            let rich_hwnd = CreateWindowExW(
                Default::default(),
                PCWSTR(rich_class.as_ptr()),
                PCWSTR::null(),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_VSCROLL
                    | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                        (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
                    ),
                12,
                126,
                396,
                72,
                hwnd,
                HMENU(ID_RICHEDIT as *mut c_void),
                hinst,
                None,
            )
            .map_err(|e| format!("RichEdit CreateWindowExW: {e}"))?;

            // Enable resize notifications so card height adapts snugly to translated paragraphs
            SendMessageW(
                rich_hwnd,
                EM_SETEVENTMASK,
                WPARAM(0),
                LPARAM(ENM_REQUESTRESIZE as isize),
            );

            let font_name = to_wide("Segoe UI");
            let ui_font = CreateFontW(
                -((13 * dpi + 48) / 96),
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
            let label_font = CreateFontW(
                -((11 * dpi + 48) / 96),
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

            let mut state = Box::new(CardState {
                main_hwnd,
                source_rich,
                rich_hwnd,
                ui_font,
                label_font,
                dpi,
                dark,
                accent,
                pinned: false,
                copied_flash: false,
                source_copied_flash: false,
                target_copied_flash: false,
                has_ai: false,
                is_ai_active: false,
                lang_label: "AUTO → AR".to_string(),
                engine_label: "سريع".to_string(),
                source_text: String::new(),
                source_is_rtl: false,
                current_text: String::new(),
                is_rtl: true,
                is_error: false,
                is_loading: false,
                mode: CardMode::Translate,
                suppress_source_change: false,
                source_box_h: (42 * dpi + 48) / 96,
                target_box_h: (54 * dpi + 48) / 96,
                anchor_rect: RECT::default(),
                width: (420 * dpi + 48) / 96,
                height: (190 * dpi + 48) / 96,
                hovered: BtnId::None,
                tracking_mouse: false,
                rc_close: RECT::default(),
                rc_pin: RECT::default(),
                rc_copy: RECT::default(),
                rc_copy_source: RECT::default(),
                rc_copy_target: RECT::default(),
                rc_lang: RECT::default(),
                rc_engine: RECT::default(),
            });
            state.layout_header_buttons();
            apply_dwm_style(hwnd, dark, accent);

            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
            Ok(Self { hwnd })
        }
    }

    pub fn is_child_or_self(&self, target: HWND) -> bool {
        if target == self.hwnd {
            return true;
        }
        unsafe {
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *const CardState;
            if !ptr.is_null() && ((*ptr).rich_hwnd == target || (*ptr).source_rich == target) {
                return true;
            }
        }
        false
    }

    pub fn is_source_edit(&self, target: HWND) -> bool {
        unsafe {
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *const CardState;
            !ptr.is_null() && (*ptr).source_rich == target
        }
    }

    pub fn trigger_immediate_retranslate(&self) {
        unsafe {
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut CardState;
            if !ptr.is_null() {
                let _ = KillTimer(self.hwnd, TIMER_RETRANSLATE);
                dispatch_source_edit(self.hwnd, &mut *ptr);
            }
        }
    }

    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    pub fn hide(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn apply_theme(&self, theme: ThemeMode, accent: AccentColor) {
        unsafe {
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut CardState;
            if ptr.is_null() {
                return;
            }
            let st = &mut *ptr;
            st.dark = resolve_dark_mode(theme);
            st.accent = accent;
            apply_dwm_style(self.hwnd, st.dark, accent);
            refresh_richedit_style(st);
            let _ = InvalidateRect(self.hwnd, None, true);
        }
    }

    pub fn show_welcome(
        &self,
        translate_hk: &str,
        screenshot_hk: &str,
        theme: ThemeMode,
        accent: AccentColor,
    ) {
        unsafe {
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut CardState;
            if ptr.is_null() {
                return;
            }
            let st = &mut *ptr;
            st.dark = resolve_dark_mode(theme);
            st.accent = accent;
            st.copied_flash = false;
            st.is_loading = false;
            st.is_error = false;
            st.mode = CardMode::Welcome;
            st.is_rtl = true;
            st.pinned = false;
            st.lang_label = "جرّب الآن".to_string();
            st.engine_label = "الإعدادات".to_string();
            st.current_text = format!(
                "لمحة جاهز للاستخدام\n\
                 • الترجمة وقراءة QR:  {translate_hk}\n\
                 • لقطة شاشة سريعة:  {screenshot_hk}\n\
                 • للإعدادات اضغط أيقونة لمحة بجانب الساعة."
            );

            apply_dwm_style(self.hwnd, st.dark, accent);

            st.width = st.scale(430);
            st.target_box_h = st.scale(112);
            st.height = st.scale(168);
            st.layout_header_buttons();
            let _ = ShowWindow(st.source_rich, SW_HIDE);

            // Place cleanly centered horizontally and slightly above vertical center (zero overlap with Windows notifications!)
            let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let (x, y) = if GetMonitorInfoW(mon, &mut mi).as_bool() {
                let w = mi.rcWork;
                let cx = w.left + ((w.right - w.left) - st.width) / 2;
                let cy = w.top + (((w.bottom - w.top) - st.height) * 38) / 100;
                (cx.max(w.left + st.scale(16)), cy.max(w.top + st.scale(24)))
            } else {
                (120, 120)
            };

            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                st.width,
                st.height,
                SWP_SHOWWINDOW,
            );
            layout_richedit(st);
            set_richedit_content(st);
            SendMessageW(st.rich_hwnd, EM_REQUESTRESIZE, WPARAM(0), LPARAM(0));
            let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(self.hwnd);
            let _ = InvalidateRect(self.hwnd, None, true);
        }
    }

    pub fn show_error_toast(&self, anchor: RECT, theme: ThemeMode, accent: AccentColor, err: &str) {
        unsafe {
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut CardState;
            if ptr.is_null() {
                return;
            }
            let st = &mut *ptr;
            st.anchor_rect = anchor;
            st.dark = resolve_dark_mode(theme);
            st.accent = accent;
            st.mode = CardMode::QrCode { is_url: false };
            st.is_loading = false;
            st.is_error = true;
            st.is_rtl = true;
            st.copied_flash = false;
            st.lang_label = "تنبيه".to_string();
            st.engine_label = String::new();
            st.current_text = err.to_string();

            apply_dwm_style(self.hwnd, st.dark, accent);
            st.width = st.scale(380);
            st.target_box_h = st.scale(48);
            st.height = compute_total_card_height(st);
            st.layout_header_buttons();
            let _ = ShowWindow(st.source_rich, SW_HIDE);

            let (x, y) = compute_card_pos(anchor, st.width, st.height);
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, st.width, st.height, SWP_SHOWWINDOW);
            layout_richedit(st);
            set_richedit_content(st);
            SendMessageW(st.rich_hwnd, EM_REQUESTRESIZE, WPARAM(0), LPARAM(0));
            let _ = InvalidateRect(self.hwnd, None, true);
        }
    }

    pub fn show_qr_result(&self, payload: &str, is_url: bool) {
        unsafe {
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut CardState;
            if ptr.is_null() {
                return;
            }
            let st = &mut *ptr;
            st.mode = CardMode::QrCode { is_url };
            st.is_loading = false;
            st.is_error = false;
            st.is_rtl = lamhah_core::lang::detect_is_arabic(payload);
            st.copied_flash = false;
            st.lang_label = "QR Code".to_string();
            st.engine_label = if is_url {
                "فتح الرابط".to_string()
            } else {
                String::new()
            };
            st.current_text = payload.to_string();

            let _ = ShowWindow(st.source_rich, SW_HIDE);
            st.width = st.scale(430);
            st.layout_header_buttons();
            let mut cur = RECT::default();
            let _ = GetWindowRect(self.hwnd, &mut cur);
            let (nx, ny) = clamp_to_monitor(cur.left, cur.top, st.width, st.height);
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, nx, ny, st.width, st.height, SWP_NOACTIVATE);
            layout_richedit(st);
            set_richedit_content(st);
            SendMessageW(st.rich_hwnd, EM_REQUESTRESIZE, WPARAM(0), LPARAM(0));
            let _ = InvalidateRect(self.hwnd, None, true);
        }
    }

    pub fn show_loading(
        &self,
        anchor: RECT,
        theme: ThemeMode,
        accent: AccentColor,
        engine_label: &str,
        has_ai: bool,
        is_ai_active: bool,
    ) {
        unsafe {
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut CardState;
            if ptr.is_null() {
                return;
            }
            let st = &mut *ptr;
            st.anchor_rect = anchor;
            st.dark = resolve_dark_mode(theme);
            st.accent = accent;
            st.engine_label = engine_label.to_string();
            st.has_ai = has_ai;
            st.is_ai_active = is_ai_active;
            st.copied_flash = false;
            st.source_copied_flash = false;
            st.target_copied_flash = false;
            st.is_loading = true;
            st.is_error = false;
            st.mode = CardMode::Translate;
            st.is_rtl = true;
            st.source_text = "...".to_string();
            st.source_is_rtl = false;
            st.current_text = "جاري الترجمة...".to_string();
            st.lang_label = "جاري...".to_string();

            apply_dwm_style(self.hwnd, st.dark, accent);

            // Pick a comfortable card width based on selection width
            let sel_w = anchor.right - anchor.left;
            let base_w = sel_w.clamp(390, 500);
            st.width = st.scale(base_w);
            st.source_box_h = st.scale(38);
            st.target_box_h = st.scale(44);
            st.height = compute_total_card_height(st);
            st.layout_header_buttons();

            let _ = ShowWindow(st.source_rich, SW_SHOW);
            let (x, y) = compute_card_pos(anchor, st.width, st.height);
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                st.width,
                st.height,
                SWP_SHOWWINDOW,
            );
            layout_richedit(st);
            set_source_content(st);
            set_richedit_content(st);
            let _ = InvalidateRect(self.hwnd, None, true);
        }
    }

    pub fn show_result(
        &self,
        source_text: Option<&str>,
        source_is_rtl: bool,
        update_source_box: bool,
        text: &str,
        lang_label: &str,
        engine_label: &str,
        is_rtl: bool,
        is_error: bool,
        has_ai: bool,
        is_ai_active: bool,
    ) {
        unsafe {
            let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut CardState;
            if ptr.is_null() {
                return;
            }
            let st = &mut *ptr;
            if let Some(src) = source_text {
                st.source_text = src.to_string();
                st.source_is_rtl = source_is_rtl;
            }
            st.current_text = text.to_string();
            st.lang_label = lang_label.to_string();
            st.engine_label = engine_label.to_string();
            st.is_rtl = is_rtl;
            st.is_error = is_error;
            st.is_loading = false;
            st.mode = CardMode::Translate;
            st.copied_flash = false;
            st.source_copied_flash = false;
            st.target_copied_flash = false;
            st.has_ai = has_ai;
            st.is_ai_active = is_ai_active;

            let _ = ShowWindow(st.source_rich, SW_SHOW);

            // Expand width slightly for longer paragraphs so both panes read effortlessly
            let max_chars = text.chars().count().max(st.source_text.chars().count());
            let desired_w = if max_chars > 220 {
                st.scale(510)
            } else if max_chars > 90 {
                st.scale(450)
            } else {
                st.scale(390)
            };
            if desired_w != st.width && update_source_box {
                st.width = desired_w;
                st.layout_header_buttons();
                let mut cur = RECT::default();
                let _ = GetWindowRect(self.hwnd, &mut cur);
                let (nx, ny) = clamp_to_monitor(cur.left, cur.top, st.width, st.height);
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    nx,
                    ny,
                    st.width,
                    st.height,
                    SWP_NOACTIVATE,
                );
            } else {
                st.layout_header_buttons();
            }

            layout_richedit(st);
            if update_source_box {
                set_source_content(st);
                SendMessageW(st.source_rich, EM_REQUESTRESIZE, WPARAM(0), LPARAM(0));
            }
            set_richedit_content(st);
            // Ask RichEdit for its exact needed content height
            SendMessageW(st.rich_hwnd, EM_REQUESTRESIZE, WPARAM(0), LPARAM(0));
            let _ = InvalidateRect(self.hwnd, None, true);
        }
    }
}

fn resolve_dark_mode(mode: ThemeMode) -> bool {
    match mode {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::System => is_windows_dark_mode(),
    }
}

unsafe fn apply_dwm_style(hwnd: HWND, dark: bool, accent: AccentColor) {
    let dark_val: i32 = if dark { 1 } else { 0 };
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &dark_val as *const i32 as *const c_void,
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
        let pal = palette_for(dark, accent);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &pal.border as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

fn compute_total_card_height(st: &CardState) -> i32 {
    let hh = st.header_height();
    if st.mode != CardMode::Translate {
        return (hh + st.target_box_h + st.scale(26)).clamp(st.scale(108), st.scale(360));
    }
    let src_h = st.source_box_h.clamp(st.scale(32), st.scale(116));
    let tgt_h = st.target_box_h.clamp(st.scale(42), st.scale(240));
    // Header + label1(26) + src_pad(6) + src_h + gap_div(12) + label2(26) + tgt_h + bottom_pad(12)
    (hh + st.scale(26) + st.scale(6) + src_h + st.scale(12) + st.scale(26) + tgt_h + st.scale(12))
        .clamp(st.scale(164), st.scale(485))
}

unsafe fn layout_richedit(st: &CardState) {
    let hh = st.header_height();
    let pad = st.scale(10);
    let body_w = (st.width - pad * 2).max(60);

    if st.mode != CardMode::Translate {
        let body_y = hh + st.scale(6);
        let body_h = (st.height - body_y - pad).max(40);
        let _ = MoveWindow(st.rich_hwnd, pad, body_y, body_w, body_h, true);
        set_inner_rect(st.rich_hwnd, body_w, body_h, st.scale(4), st.scale(2));
        return;
    }

    let src_h = st.source_box_h.clamp(st.scale(32), st.scale(116));
    let src_y = hh + st.scale(26);
    let src_x = pad + st.scale(4);
    let src_w = (body_w - st.scale(8)).max(50);
    let _ = MoveWindow(st.source_rich, src_x, src_y, src_w, src_h, true);
    set_inner_rect(st.source_rich, src_w, src_h, st.scale(4), st.scale(2));

    let split_y = src_y + src_h + st.scale(10);
    let tgt_y = split_y + st.scale(26);
    let tgt_h = (st.height - tgt_y - pad).max(st.scale(36));
    let _ = MoveWindow(st.rich_hwnd, pad, tgt_y, body_w, tgt_h, true);
    set_inner_rect(st.rich_hwnd, body_w, tgt_h, st.scale(4), st.scale(2));
}

unsafe fn set_inner_rect(hwnd: HWND, w: i32, h: i32, mx: i32, my: i32) {
    let inner = RECT {
        left: mx,
        top: my,
        right: (w - mx).max(20),
        bottom: (h - my).max(20),
    };
    SendMessageW(
        hwnd,
        EM_SETRECT,
        WPARAM(0),
        LPARAM(&inner as *const RECT as isize),
    );
}

unsafe fn style_one_richedit(hwnd: HWND, bg: u32, fg: u32, twips_size: i32, is_rtl: bool) {
    SendMessageW(hwnd, EM_SETBKGNDCOLOR, WPARAM(0), LPARAM(bg as isize));

    let cur_ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    let rtl_bits = WS_EX_RTLREADING.0 | WS_EX_RIGHT.0;
    let new_ex = if is_rtl {
        cur_ex | rtl_bits
    } else {
        cur_ex & !rtl_bits
    };
    if new_ex != cur_ex {
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex as isize);
    }

    let mut cf = CHARFORMAT2W::default();
    cf.Base.cbSize = std::mem::size_of::<CHARFORMAT2W>() as u32;
    cf.Base.dwMask = CFM_COLOR | CFM_SIZE | CFM_FACE;
    cf.Base.yHeight = twips_size;
    cf.Base.crTextColor = COLORREF(fg);
    let face = "Segoe UI";
    for (i, ch) in face.encode_utf16().take(31).enumerate() {
        cf.Base.szFaceName[i] = ch;
    }
    SendMessageW(
        hwnd,
        EM_SETCHARFORMAT,
        WPARAM(SCF_ALL as usize),
        LPARAM(&cf as *const CHARFORMAT2W as isize),
    );

    let mut pf = PARAFORMAT2::default();
    pf.Base.cbSize = std::mem::size_of::<PARAFORMAT2>() as u32;
    pf.Base.dwMask = PFM_ALIGNMENT | PFM_RTLPARA;
    if is_rtl {
        pf.Base.wAlignment = PFA_RIGHT;
        pf.Base.Anonymous.wEffects = (PFM_RTLPARA.0 >> 16) as u16;
    } else {
        pf.Base.wAlignment = PFA_LEFT;
        pf.Base.Anonymous.wEffects = 0;
    }
    SendMessageW(
        hwnd,
        EM_SETPARAFORMAT,
        WPARAM(0),
        LPARAM(&pf as *const PARAFORMAT2 as isize),
    );
}

unsafe fn refresh_richedit_style(st: &CardState) {
    let pal = palette_for(st.dark, st.accent);

    // Style editable source box (10.5pt = 210 twips)
    let src_fg = if st.is_loading { pal.muted } else { pal.source_text };
    style_one_richedit(st.source_rich, pal.source_bg, src_fg, 210, st.source_is_rtl);

    // Style prominent translation box (12pt = 240 twips)
    let text_color = if st.is_error {
        pal.error
    } else if st.is_loading {
        pal.muted
    } else {
        pal.text
    };
    style_one_richedit(st.rich_hwnd, pal.bg, text_color, 240, st.is_rtl);
}

unsafe fn set_source_content(st: &mut CardState) {
    st.suppress_source_change = true;
    let crlf = st.source_text.replace("\r\n", "\n").replace('\n', "\r\n");
    let wide = to_wide(&crlf);
    let _ = SetWindowTextW(st.source_rich, PCWSTR(wide.as_ptr()));
    let pal = palette_for(st.dark, st.accent);
    let src_fg = if st.is_loading { pal.muted } else { pal.source_text };
    style_one_richedit(st.source_rich, pal.source_bg, src_fg, 210, st.source_is_rtl);
    st.suppress_source_change = false;
}

unsafe fn set_richedit_content(st: &CardState) {
    // RichEdit prefers CRLF for clean multiline height calculations
    let crlf = st.current_text.replace("\r\n", "\n").replace('\n', "\r\n");
    let wide = to_wide(&crlf);
    let _ = SetWindowTextW(st.rich_hwnd, PCWSTR(wide.as_ptr()));
    refresh_richedit_style(st);
}

unsafe fn read_window_text(hwnd: HWND) -> String {
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let copied = GetWindowTextW(hwnd, &mut buf);
    String::from_utf16_lossy(&buf[..copied as usize])
}

unsafe fn dispatch_source_edit(hwnd: HWND, st: &mut CardState) {
    if st.mode != CardMode::Translate {
        return;
    }
    let raw = read_window_text(st.source_rich);
    let normalized = raw.replace("\r\n", "\n").trim().to_string();
    if normalized.is_empty() || normalized == st.source_text {
        return;
    }
    st.source_text = normalized.clone();
    let is_ar = lamhah_core::lang::detect_is_arabic(&normalized);
    if is_ar != st.source_is_rtl {
        st.source_is_rtl = is_ar;
        let pal = palette_for(st.dark, st.accent);
        style_one_richedit(st.source_rich, pal.source_bg, pal.source_text, 210, is_ar);
    }
    let _ = hwnd;
    let boxed = Box::new(normalized);
    let _ = PostMessageW(
        st.main_hwnd,
        WM_CARD_SOURCE_EDITED,
        WPARAM(0),
        LPARAM(Box::into_raw(boxed) as isize),
    );
}

fn compute_card_pos(anchor: RECT, w: i32, h: i32) -> (i32, i32) {
    let margin = 10;
    unsafe {
        let mon = MonitorFromPoint(
            POINT {
                x: (anchor.left + anchor.right) / 2,
                y: (anchor.top + anchor.bottom) / 2,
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

        let mut x = anchor.left;
        let mut y = anchor.bottom + 8;
        if y + h > work.bottom - margin {
            let above = anchor.top - h - 8;
            if above >= work.top + margin {
                y = above;
            } else {
                y = (work.bottom - h - margin).max(work.top + margin);
            }
        }
        x = x.clamp(work.left + margin, (work.right - w - margin).max(work.left + margin));
        y = y.clamp(work.top + margin, (work.bottom - h - margin).max(work.top + margin));
        (x, y)
    }
}

fn clamp_to_monitor(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    let margin = 8;
    unsafe {
        let mon = MonitorFromPoint(POINT { x: x + w / 2, y: y + 20 }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let work = mi.rcWork;
            let cx = x.clamp(work.left + margin, (work.right - w - margin).max(work.left + margin));
            let cy = y.clamp(work.top + margin, (work.bottom - h - margin).max(work.top + margin));
            return (cx, cy);
        }
    }
    (x, y)
}

unsafe fn draw_pill_button(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    rc: &RECT,
    label: &str,
    bg: u32,
    fg: u32,
    radius: i32,
) {
    let brush = CreateSolidBrush(COLORREF(bg));
    let pen = CreatePen(PS_SOLID, 1, COLORREF(bg));
    let old_b = SelectObject(hdc, brush);
    let old_p = SelectObject(hdc, pen);
    let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, radius, radius);
    let _ = SelectObject(hdc, old_b);
    let _ = SelectObject(hdc, old_p);
    let _ = DeleteObject(brush);
    let _ = DeleteObject(pen);

    SetTextColor(hdc, COLORREF(fg));
    let mut text_rc = *rc;
    let mut wide = to_wide(label);
    let wlen = wide.len().saturating_sub(1);
    let _ = DrawTextW(
        hdc,
        &mut wide[..wlen],
        &mut text_rc,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
}

unsafe fn draw_icon_pill(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    rc: &RECT,
    kind: IconKind,
    bg: u32,
    fg: u32,
    radius: i32,
    dpi: i32,
) {
    let brush = CreateSolidBrush(COLORREF(bg));
    let pen = CreatePen(PS_SOLID, 1, COLORREF(bg));
    let old_b = SelectObject(hdc, brush);
    let old_p = SelectObject(hdc, pen);
    let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, radius, radius);
    let _ = SelectObject(hdc, old_b);
    let _ = SelectObject(hdc, old_p);
    let _ = DeleteObject(brush);
    let _ = DeleteObject(pen);

    draw_icon(hdc, rc, kind, fg, dpi);
}

unsafe fn paint_card(hwnd: HWND, st: &CardState) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let pal = palette_for(st.dark, st.accent);

    // Fill body background
    let full_rc = RECT {
        left: 0,
        top: 0,
        right: st.width,
        bottom: st.height,
    };
    let bg_brush = CreateSolidBrush(COLORREF(pal.bg));
    FillRect(hdc, &full_rc, bg_brush);
    let _ = DeleteObject(bg_brush);

    // Fill header bar
    let hh = st.header_height();
    let hdr_rc = RECT {
        left: 0,
        top: 0,
        right: st.width,
        bottom: hh,
    };
    let hdr_brush = CreateSolidBrush(COLORREF(pal.header_bg));
    FillRect(hdc, &hdr_rc, hdr_brush);
    let _ = DeleteObject(hdr_brush);

    // Subtle divider line below header
    let div_pen = CreatePen(PS_SOLID, 1, COLORREF(pal.divider));
    let old_p = SelectObject(hdc, div_pen);
    let _ = MoveToEx(hdc, 0, hh, None);
    let _ = LineTo(hdc, st.width, hh);
    let _ = SelectObject(hdc, old_p);
    let _ = DeleteObject(div_pen);

    // Paint header interactive pills
    let old_font = SelectObject(hdc, st.ui_font);
    SetBkMode(hdc, TRANSPARENT);
    let rad = st.scale(7);

    // Left primary pill (adapts per mode)
    let (lang_bg, lang_fg) = match st.mode {
        CardMode::Welcome => (pal.accent, pal.accent_text),
        CardMode::QrCode { .. } => (pal.pill_bg, pal.text),
        _ if st.hovered == BtnId::LangSwap => (pal.pill_hover, pal.text),
        _ => (pal.pill_bg, pal.text),
    };
    draw_pill_button(hdc, &st.rc_lang, &st.lang_label, lang_bg, lang_fg, rad);

    // Second left pill (AI toggle, "الإعدادات", or "فتح الرابط")
    if !st.engine_label.is_empty() && st.rc_engine.right > st.rc_engine.left {
        let (eng_bg, eng_fg) = match st.mode {
            CardMode::QrCode { is_url: true } => (pal.accent, pal.accent_text),
            CardMode::Welcome => {
                if st.hovered == BtnId::EngineToggle {
                    (pal.pill_hover, pal.text)
                } else {
                    (pal.pill_bg, pal.text)
                }
            }
            _ if st.is_ai_active => (pal.accent, pal.accent_text),
            _ if st.has_ai && st.hovered == BtnId::EngineToggle => (pal.pill_hover, pal.text),
            _ => (pal.pill_bg, pal.muted),
        };
        draw_pill_button(hdc, &st.rc_engine, &st.engine_label, eng_bg, eng_fg, rad);
    }

    // Header Copy icon button (only in QrCode mode; Translate mode has dedicated Copy icons beside each box)
    if matches!(st.mode, CardMode::QrCode { .. }) && st.rc_copy.right > st.rc_copy.left {
        let (kind, copy_bg, copy_fg) = if st.copied_flash {
            (IconKind::Check, pal.success_bg, pal.accent_text)
        } else if st.hovered == BtnId::Copy {
            (IconKind::Copy, pal.pill_hover, pal.text)
        } else {
            (IconKind::Copy, pal.pill_bg, pal.muted)
        };
        draw_icon_pill(hdc, &st.rc_copy, kind, copy_bg, copy_fg, rad, st.dpi);
    }

    // Compact minimalist Pin icon button (hidden on welcome card)
    if st.mode != CardMode::Welcome {
        let (pin_bg, pin_fg) = if st.pinned {
            (pal.accent, pal.accent_text)
        } else if st.hovered == BtnId::Pin {
            (pal.pill_hover, pal.text)
        } else {
            (pal.header_bg, pal.muted)
        };
        draw_icon_pill(
            hdc,
            &st.rc_pin,
            IconKind::Pin { active: st.pinned },
            pin_bg,
            pin_fg,
            rad,
            st.dpi,
        );
    }

    // Airy vector Close button
    let close_bg = if st.hovered == BtnId::Close {
        pal.danger_hover
    } else {
        pal.header_bg
    };
    let close_fg = if st.hovered == BtnId::Close {
        pal.accent_text
    } else {
        pal.muted
    };
    draw_icon_pill(hdc, &st.rc_close, IconKind::Close, close_bg, close_fg, rad, st.dpi);

    let _ = SelectObject(hdc, old_font);

    // Draw two-pane section labels, minimalist per-pane copy icons, recessed source frame, and divider
    if st.mode == CardMode::Translate {
        let pad = st.scale(10);
        let src_h = st.source_box_h.clamp(st.scale(32), st.scale(116));
        let src_y = hh + st.scale(26);
        let split_y = src_y + src_h + st.scale(10);
        let mini_rad = st.scale(6);

        let old_lf = SelectObject(hdc, st.label_font);
        SetBkMode(hdc, TRANSPARENT);

        // Minimalist copy icon beside source text box
        let (sc_icon, sc_bg, sc_fg) = if st.source_copied_flash {
            (IconKind::Check, pal.success_bg, pal.accent_text)
        } else if st.hovered == BtnId::CopySource {
            (IconKind::Copy, pal.pill_hover, pal.text)
        } else {
            (IconKind::Copy, pal.pill_bg, pal.muted)
        };
        draw_icon_pill(hdc, &st.rc_copy_source, sc_icon, sc_bg, sc_fg, mini_rad, st.dpi);

        SetTextColor(hdc, COLORREF(pal.muted));
        let mut lbl1_rc = RECT {
            left: st.rc_copy_source.right + st.scale(6),
            top: hh + st.scale(4),
            right: st.width - pad,
            bottom: src_y - st.scale(2),
        };
        let mut lbl1 = to_wide("النص الملتقط • قابل للتعديل");
        let l1_len = lbl1.len().saturating_sub(1);
        let _ = DrawTextW(
            hdc,
            &mut lbl1[..l1_len],
            &mut lbl1_rc,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_RTLREADING,
        );

        // Recessed rounded background container for editable source box
        let src_brush = CreateSolidBrush(COLORREF(pal.source_bg));
        let src_pen = CreatePen(PS_SOLID, 1, COLORREF(pal.divider));
        let ob = SelectObject(hdc, src_brush);
        let op = SelectObject(hdc, src_pen);
        let r = st.scale(7);
        let _ = RoundRect(
            hdc,
            pad,
            src_y - st.scale(2),
            st.width - pad,
            src_y + src_h + st.scale(2),
            r,
            r,
        );
        let _ = SelectObject(hdc, ob);
        let _ = SelectObject(hdc, op);
        let _ = DeleteObject(src_brush);
        let _ = DeleteObject(src_pen);

        // Clean divider line between captured text and translation
        let div2 = CreatePen(PS_SOLID, 1, COLORREF(pal.divider));
        let od2 = SelectObject(hdc, div2);
        let _ = MoveToEx(hdc, pad, split_y, None);
        let _ = LineTo(hdc, st.width - pad, split_y);
        let _ = SelectObject(hdc, od2);
        let _ = DeleteObject(div2);

        // Minimalist copy icon beside translated text box
        let (tc_icon, tc_bg, tc_fg) = if st.target_copied_flash {
            (IconKind::Check, pal.success_bg, pal.accent_text)
        } else if st.hovered == BtnId::CopyTarget {
            (IconKind::Copy, pal.pill_hover, pal.text)
        } else {
            (IconKind::Copy, pal.pill_bg, pal.muted)
        };
        draw_icon_pill(hdc, &st.rc_copy_target, tc_icon, tc_bg, tc_fg, mini_rad, st.dpi);

        SetTextColor(hdc, COLORREF(pal.muted));
        let mut lbl2_rc = RECT {
            left: st.rc_copy_target.right + st.scale(6),
            top: split_y + st.scale(4),
            right: st.width - pad,
            bottom: split_y + st.scale(24),
        };
        let mut lbl2 = to_wide("الترجمة");
        let l2_len = lbl2.len().saturating_sub(1);
        let _ = DrawTextW(
            hdc,
            &mut lbl2[..l2_len],
            &mut lbl2_rc,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_RTLREADING,
        );
        let _ = SelectObject(hdc, old_lf);
    }

    // Crisp outer 1px border (especially important on Windows 10)
    let border_pen = CreatePen(PS_SOLID, 1, COLORREF(pal.border));
    let old_bp = SelectObject(hdc, border_pen);
    let _ = MoveToEx(hdc, 0, 0, None);
    let _ = LineTo(hdc, st.width - 1, 0);
    let _ = LineTo(hdc, st.width - 1, st.height - 1);
    let _ = LineTo(hdc, 0, st.height - 1);
    let _ = LineTo(hdc, 0, 0);
    let _ = SelectObject(hdc, old_bp);
    let _ = DeleteObject(border_pen);

    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn card_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut CardState;

    match msg {
        WM_PAINT => {
            if !ptr.is_null() {
                paint_card(hwnd, &*ptr);
                return LRESULT(0);
            }
        }
        WM_ACTIVATE => {
            if !ptr.is_null() {
                let st = &*ptr;
                let active_state = (wparam.0 & 0xFFFF) as u32;
                if active_state == WA_INACTIVE && !st.pinned {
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
                let hit = st.hit_test_button(x, y);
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
                if st.hovered != BtnId::None {
                    st.hovered = BtnId::None;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            if !ptr.is_null() {
                let st = &*ptr;
                if st.hovered != BtnId::None {
                    if let Ok(cur) = LoadCursorW(None, IDC_HAND) {
                        SetCursor(cur);
                        return LRESULT(1);
                    }
                }
            }
        }
        WM_LBUTTONDOWN => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                match st.hit_test_button(x, y) {
                    BtnId::Close => {
                        st.pinned = false;
                        let _ = ShowWindow(hwnd, SW_HIDE);
                    }
                    BtnId::Pin => {
                        st.pinned = !st.pinned;
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                    BtnId::Copy => {
                        if !st.current_text.is_empty() && !st.is_loading {
                            if copy_text_to_clipboard(hwnd, &st.current_text) {
                                st.copied_flash = true;
                                st.layout_header_buttons();
                                let _ = SetTimer(hwnd, TIMER_COPY_FEEDBACK, 1300, None);
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                        }
                    }
                    BtnId::CopySource => {
                        if !st.is_loading {
                            let live_src = read_window_text(st.source_rich)
                                .replace("\r\n", "\n")
                                .trim()
                                .to_string();
                            let to_copy = if live_src.is_empty() {
                                st.source_text.as_str()
                            } else {
                                live_src.as_str()
                            };
                            if !to_copy.is_empty() && copy_text_to_clipboard(hwnd, to_copy) {
                                st.source_copied_flash = true;
                                st.layout_pane_copy_buttons();
                                let _ = SetTimer(hwnd, TIMER_COPY_SOURCE, 1300, None);
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                        }
                    }
                    BtnId::CopyTarget => {
                        if !st.current_text.is_empty() && !st.is_loading {
                            if copy_text_to_clipboard(hwnd, &st.current_text) {
                                st.target_copied_flash = true;
                                st.layout_pane_copy_buttons();
                                let _ = SetTimer(hwnd, TIMER_COPY_TARGET, 1300, None);
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                        }
                    }
                    BtnId::LangSwap => {
                        let act = match st.mode {
                            CardMode::Welcome => Some(CARD_ACTION_START_CAPTURE),
                            CardMode::Translate => Some(CARD_ACTION_SWAP_LANG),
                            _ => None,
                        };
                        if let Some(a) = act {
                            let _ = PostMessageW(st.main_hwnd, WM_CARD_ACTION, WPARAM(a), LPARAM(0));
                        }
                    }
                    BtnId::EngineToggle => {
                        let act = match st.mode {
                            CardMode::Welcome => Some(CARD_ACTION_OPEN_SETTINGS),
                            CardMode::QrCode { is_url: true } => Some(CARD_ACTION_OPEN_QR_URL),
                            CardMode::Translate => Some(CARD_ACTION_TOGGLE_AI),
                            _ => None,
                        };
                        if let Some(a) = act {
                            let _ = PostMessageW(st.main_hwnd, WM_CARD_ACTION, WPARAM(a), LPARAM(0));
                        }
                    }
                    BtnId::None => {
                        // Allow dragging the card from empty header space
                        if y < st.header_height() {
                            let _ = ReleaseCapture();
                            SendMessageW(
                                hwnd,
                                WM_NCLBUTTONDOWN,
                                WPARAM(HTCAPTION as usize),
                                LPARAM(0),
                            );
                        }
                    }
                }
            }
            return LRESULT(0);
        }
        WM_COMMAND => {
            if !ptr.is_null() {
                let id = (wparam.0 & 0xFFFF) as isize;
                let notify_code = ((wparam.0 >> 16) & 0xFFFF) as u32;
                let st = &mut *ptr;
                if id == ID_SOURCE_RICH
                    && notify_code == EN_CHANGE
                    && !st.suppress_source_change
                    && st.mode == CardMode::Translate
                {
                    // Auto re-translate cleanly 450ms after user stops editing the captured text
                    let _ = SetTimer(hwnd, TIMER_RETRANSLATE, 450, None);
                    return LRESULT(0);
                }
            }
        }
        WM_TIMER => {
            if !ptr.is_null() {
                if wparam.0 == TIMER_COPY_FEEDBACK {
                    let st = &mut *ptr;
                    let _ = KillTimer(hwnd, TIMER_COPY_FEEDBACK);
                    st.copied_flash = false;
                    st.layout_header_buttons();
                    let _ = InvalidateRect(hwnd, None, false);
                    return LRESULT(0);
                } else if wparam.0 == TIMER_COPY_SOURCE {
                    let st = &mut *ptr;
                    let _ = KillTimer(hwnd, TIMER_COPY_SOURCE);
                    st.source_copied_flash = false;
                    st.layout_pane_copy_buttons();
                    let _ = InvalidateRect(hwnd, None, false);
                    return LRESULT(0);
                } else if wparam.0 == TIMER_COPY_TARGET {
                    let st = &mut *ptr;
                    let _ = KillTimer(hwnd, TIMER_COPY_TARGET);
                    st.target_copied_flash = false;
                    st.layout_pane_copy_buttons();
                    let _ = InvalidateRect(hwnd, None, false);
                    return LRESULT(0);
                } else if wparam.0 == TIMER_RETRANSLATE {
                    let st = &mut *ptr;
                    let _ = KillTimer(hwnd, TIMER_RETRANSLATE);
                    dispatch_source_edit(hwnd, st);
                    return LRESULT(0);
                }
            }
        }
        WM_NOTIFY => {
            if !ptr.is_null() && lparam.0 != 0 {
                let nmhdr = &*(lparam.0 as *const NMHDR);
                if nmhdr.code == EN_REQUESTRESIZE {
                    let req = &*(lparam.0 as *const REQRESIZE);
                    let st = &mut *ptr;
                    let content_h = (req.rc.bottom - req.rc.top).max(st.scale(26)) + st.scale(8);
                    let changed = if nmhdr.hwndFrom == st.source_rich {
                        let clamped = content_h.clamp(st.scale(32), st.scale(116));
                        if (clamped - st.source_box_h).abs() > 2 {
                            st.source_box_h = clamped;
                            true
                        } else {
                            false
                        }
                    } else {
                        let clamped = content_h.clamp(st.scale(42), st.scale(240));
                        if (clamped - st.target_box_h).abs() > 2 {
                            st.target_box_h = clamped;
                            true
                        } else {
                            false
                        }
                    };

                    if changed {
                        let new_total = compute_total_card_height(st);
                        if (new_total - st.height).abs() > 2 {
                            st.height = new_total;
                            let mut cur = RECT::default();
                            let _ = GetWindowRect(hwnd, &mut cur);
                            let (nx, ny) = clamp_to_monitor(cur.left, cur.top, st.width, st.height);
                            let _ = SetWindowPos(
                                hwnd,
                                HWND_TOPMOST,
                                nx,
                                ny,
                                st.width,
                                st.height,
                                SWP_NOACTIVATE | SWP_NOZORDER,
                            );
                        }
                        layout_richedit(st);
                        st.layout_pane_copy_buttons();
                        let _ = InvalidateRect(hwnd, None, true);
                    }
                    return LRESULT(0);
                }
            }
        }
        WM_DESTROY => {
            if !ptr.is_null() {
                let st = Box::from_raw(ptr);
                let _ = DeleteObject(st.ui_font);
                let _ = DeleteObject(st.label_font);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            return LRESULT(0);
        }
        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}
