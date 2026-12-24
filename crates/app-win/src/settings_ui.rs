use crate::secret::{decrypt_secret, encrypt_secret};
use crate::util::{is_windows_11, to_wide};
use lamhah_core::config::{
    AccentColor, AppConfig, EngineKind, MouseSideTrigger, TargetMode, ThemeMode,
};
use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    FillRect, InvalidateRect, LineTo, MoveToEx, RoundRect, SelectObject, SetBkColor, SetBkMode,
    SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_RIGHT,
    DT_RTLREADING, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, HBRUSH, HDC, HFONT, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, PS_SOLID, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, LoadCursorW, MessageBoxW, MoveWindow,
    PostMessageW, RegisterClassW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, SetWindowTextW, ShowWindow, BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX,
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CBS_DROPDOWNLIST,
    CS_HREDRAW, CS_VREDRAW, ES_AUTOHSCROLL, ES_PASSWORD, GWLP_USERDATA, HICON, HMENU, IDC_ARROW,
    MB_ICONWARNING, MB_OK, SM_CXSCREEN, SM_CYSCREEN, SWP_NOMOVE, SWP_NOZORDER, SW_HIDE, SW_SHOW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_PAINT, WM_SETFONT, WNDCLASSW, WS_BORDER, WS_CAPTION,
    WS_CHILD, WS_EX_LAYOUTRTL, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    WS_VSCROLL,
};

pub const WM_SETTINGS_SAVED: u32 = WM_APP + 50;

const ID_CHK_ALT: isize = 3001;
const ID_CHK_CTRL: isize = 3002;
const ID_CHK_SHIFT: isize = 3003;
const ID_CMB_KEY: isize = 3004;
const ID_CHK_SHOT_ALT: isize = 3019;
const ID_CHK_SHOT_CTRL: isize = 3020;
const ID_CHK_SHOT_SHIFT: isize = 3021;
const ID_CMB_SHOT_KEY: isize = 3022;
const ID_CMB_MOUSE: isize = 3005;
const ID_CMB_ENGINE: isize = 3006;
const ID_CMB_TARGET: isize = 3007;
const ID_CMB_THEME: isize = 3008;
const ID_CMB_ACCENT: isize = 3018;
const ID_CHK_REFLOW: isize = 3009;
const ID_CHK_AUTOSTART: isize = 3010;
const ID_BTN_TOGGLE_AI: isize = 3023;
const ID_EDT_GEMINI_KEY: isize = 3011;
const ID_EDT_GEMINI_MODEL: isize = 3012;
const ID_EDT_OPENAI_KEY: isize = 3013;
const ID_EDT_OPENAI_URL: isize = 3014;
const ID_EDT_OPENAI_MODEL: isize = 3015;
const ID_BTN_SAVE: isize = 3016;
const ID_BTN_CANCEL: isize = 3017;

const BST_CHECKED: usize = 1;
const BST_UNCHECKED: usize = 0;

// Clean modern light-indigo surface palette (BGR COLORREF)
const COL_CANVAS: u32 = 0x00_FA_F5_F2; // #F2F5FA airy cool off-white
const COL_CARD: u32 = 0x00_FF_FF_FF; // #FFFFFF elevated crisp card
const COL_CARD_BORDER: u32 = 0x00_EE_E4_DD; // #DDE4EE hairline card border
const COL_DIVIDER: u32 = 0x00_F4_EE_E9; // #E9EEF4 subtle inner rule
const COL_HEADING: u32 = 0x00_8F_2D_2E; // #2E2D8F deep royal indigo section header
const COL_TEXT: u32 = 0x00_33_22_1C; // #1C2233 crisp dark ink
const COL_MUTED: u32 = 0x00_88_70_64; // #647088 soft slate hint

struct SettingsState {
    main_hwnd: HWND,
    dpi: i32,
    client_w: i32,
    ai_expanded: bool,
    font: HFONT,
    title_font: HFONT,
    small_font: HFONT,
    bg_brush: HBRUSH,
    card_brush: HBRUSH,
    // Card rectangles painted in WM_PAINT
    card_shortcuts: RECT,
    card_general: RECT,
    card_ai: RECT,
    // Controls
    chk_alt: HWND,
    chk_ctrl: HWND,
    chk_shift: HWND,
    cmb_key: HWND,
    chk_shot_alt: HWND,
    chk_shot_ctrl: HWND,
    chk_shot_shift: HWND,
    cmb_shot_key: HWND,
    cmb_mouse: HWND,
    cmb_target: HWND,
    cmb_theme: HWND,
    cmb_accent: HWND,
    chk_reflow: HWND,
    chk_autostart: HWND,
    // Collapsible AI controls
    btn_toggle_ai: HWND,
    ai_controls: Vec<HWND>,
    cmb_engine: HWND,
    edt_gemini_key: HWND,
    edt_gemini_model: HWND,
    edt_openai_key: HWND,
    edt_openai_url: HWND,
    edt_openai_model: HWND,
    // Bottom bar controls (repositioned dynamically on expand/collapse)
    btn_save: HWND,
    btn_cancel: HWND,
    lbl_footer: HWND,
    // Labels rendered on canvas vs inside cards
    canvas_labels: Vec<HWND>,
    muted_labels: Vec<HWND>,
}

const HOTKEY_VKS: &[u32] = &[
    0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F,
    0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, // A-Z
    0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x7B, // F1-F12
    0xC0, // `
];

pub fn open_settings_window(
    main_hwnd: HWND,
    app_icon: HICON,
    current: &AppConfig,
    ocr_langs: &[String],
    existing: &mut HWND,
) {
    unsafe {
        if !existing.0.is_null()
            && windows::Win32::UI::WindowsAndMessaging::IsWindow(*existing).as_bool()
        {
            let _ = ShowWindow(*existing, SW_SHOW);
            let _ = SetForegroundWindow(*existing);
            return;
        }

        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let class_name = to_wide("LamhahSettingsClassV2");
        let bg_brush = CreateSolidBrush(COLORREF(COL_CANVAS));
        let card_brush = CreateSolidBrush(COLORREF(COL_CARD));

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(settings_wnd_proc),
            hInstance: hinst.into(),
            hIcon: app_icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: bg_brush,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let dpi = (GetDpiForSystem() as i32).max(96);
        let sc = |px: i32| (px * dpi + 48) / 96;

        let client_w = sc(512);
        let compact_client_h = sc(468);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let ex_style = WS_EX_LAYOUTRTL;

        let (win_w, win_h) = calc_window_size(client_w, compact_client_h, style, ex_style);
        let sx = GetSystemMetrics(SM_CXSCREEN);
        let sy = GetSystemMetrics(SM_CYSCREEN);
        let wx = ((sx - win_w) / 2).max(20);
        let wy = ((sy - win_h) / 2).max(20);

        let title = to_wide("إعدادات لمحة");
        let Ok(hwnd) = CreateWindowExW(
            ex_style,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            style,
            wx,
            wy,
            win_w,
            win_h,
            None,
            HMENU::default(),
            hinst,
            None,
        ) else {
            let _ = DeleteObject(bg_brush);
            let _ = DeleteObject(card_brush);
            return;
        };

        if is_windows_11() {
            let pref = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &pref as *const _ as *const c_void,
                std::mem::size_of_val(&pref) as u32,
            );
        }

        let font = make_ui_font(sc(14), 400);
        let title_font = make_ui_font(sc(14), 600);
        let small_font = make_ui_font(sc(12), 400);

        let margin = sc(16);
        let card_x = margin;
        let card_w = client_w - margin * 2;
        let inner_x = card_x + sc(16);
        let lbl_w = sc(142);
        let ctl_x = inner_x + lbl_w + sc(8);
        let ctl_w = (card_x + card_w - sc(16)) - ctl_x;

        let mut muted_labels = Vec::new();
        let mut canvas_labels = Vec::new();

        // ── Section 1: الاختصارات ───────────────────────────────────────────────
        let card1_top = sc(14);
        let mut y = card1_top + sc(38);

        make_label(hwnd, font, "الترجمة وقراءة QR:", inner_x, y + sc(3), lbl_w, sc(22));
        let chk_alt = make_checkbox(hwnd, font, "Alt", ctl_x, y, sc(48), sc(24), ID_CHK_ALT);
        let chk_ctrl = make_checkbox(hwnd, font, "Ctrl", ctl_x + sc(52), y, sc(52), sc(24), ID_CHK_CTRL);
        let chk_shift = make_checkbox(hwnd, font, "Shift", ctl_x + sc(108), y, sc(58), sc(24), ID_CHK_SHIFT);
        let cmb_key = make_combo(hwnd, font, ctl_x + sc(174), y, ctl_w - sc(174), sc(220), ID_CMB_KEY);
        for &vk in HOTKEY_VKS {
            combo_add(cmb_key, &lamhah_core::config::vk_to_label(vk));
        }
        set_check(chk_alt, current.hotkey.modifiers & 0x0001 != 0);
        set_check(chk_ctrl, current.hotkey.modifiers & 0x0002 != 0);
        set_check(chk_shift, current.hotkey.modifiers & 0x0004 != 0);
        combo_select(
            cmb_key,
            HOTKEY_VKS.iter().position(|&v| v == current.hotkey.vk).unwrap_or(16),
        );
        y += sc(34);

        make_label(hwnd, font, "لقط الشاشة السريع:", inner_x, y + sc(3), lbl_w, sc(22));
        let chk_shot_alt = make_checkbox(hwnd, font, "Alt", ctl_x, y, sc(48), sc(24), ID_CHK_SHOT_ALT);
        let chk_shot_ctrl = make_checkbox(hwnd, font, "Ctrl", ctl_x + sc(52), y, sc(52), sc(24), ID_CHK_SHOT_CTRL);
        let chk_shot_shift = make_checkbox(hwnd, font, "Shift", ctl_x + sc(108), y, sc(58), sc(24), ID_CHK_SHOT_SHIFT);
        let cmb_shot_key = make_combo(hwnd, font, ctl_x + sc(174), y, ctl_w - sc(174), sc(220), ID_CMB_SHOT_KEY);
        for &vk in HOTKEY_VKS {
            combo_add(cmb_shot_key, &lamhah_core::config::vk_to_label(vk));
        }
        set_check(chk_shot_alt, current.screenshot_hotkey.modifiers & 0x0001 != 0);
        set_check(chk_shot_ctrl, current.screenshot_hotkey.modifiers & 0x0002 != 0);
        set_check(chk_shot_shift, current.screenshot_hotkey.modifiers & 0x0004 != 0);
        combo_select(
            cmb_shot_key,
            HOTKEY_VKS
                .iter()
                .position(|&v| v == current.screenshot_hotkey.vk)
                .unwrap_or(18),
        );
        y += sc(34);

        make_label(hwnd, font, "زر الماوس الجانبي:", inner_x, y + sc(3), lbl_w, sc(22));
        let cmb_mouse = make_combo(hwnd, font, ctl_x, y, ctl_w, sc(120), ID_CMB_MOUSE);
        combo_add(cmb_mouse, "معطّل (الكيبورد فقط)");
        combo_add(cmb_mouse, "الزر الجانبي الخلفي (Back)");
        combo_add(cmb_mouse, "الزر الجانبي الأمامي (Forward)");
        combo_select(
            cmb_mouse,
            match current.hotkey.mouse_side {
                MouseSideTrigger::None => 0,
                MouseSideTrigger::XButton1 => 1,
                MouseSideTrigger::XButton2 => 2,
            },
        );
        let card1_bottom = y + sc(38);
        let card_shortcuts = RECT {
            left: card_x,
            top: card1_top,
            right: card_x + card_w,
            bottom: card1_bottom,
        };

        // ── Section 2: الترجمة والمظهر ──────────────────────────────────────────
        let card2_top = card1_bottom + sc(12);
        y = card2_top + sc(38);

        make_label(hwnd, font, "اتجاه الترجمة:", inner_x, y + sc(3), lbl_w, sc(22));
        let cmb_target = make_combo(hwnd, font, ctl_x, y, ctl_w, sc(120), ID_CMB_TARGET);
        combo_add(cmb_target, "تلقائي ذكي (عربي ↔ إنجليزي)");
        combo_add(cmb_target, "إلى العربية دائماً");
        combo_add(cmb_target, "إلى الإنجليزية دائماً");
        combo_select(
            cmb_target,
            match current.target_mode {
                TargetMode::AutoSmart => 0,
                TargetMode::Arabic => 1,
                TargetMode::English => 2,
            },
        );
        y += sc(34);

        make_label(hwnd, font, "مظهر الواجهة:", inner_x, y + sc(3), lbl_w, sc(22));
        let cmb_theme = make_combo(hwnd, font, ctl_x, y, ctl_w, sc(120), ID_CMB_THEME);
        combo_add(cmb_theme, "تلقائي مع ويندوز");
        combo_add(cmb_theme, "داكن (Dark)");
        combo_add(cmb_theme, "فاتح (Light)");
        combo_select(
            cmb_theme,
            match current.theme {
                ThemeMode::System => 0,
                ThemeMode::Dark => 1,
                ThemeMode::Light => 2,
            },
        );
        y += sc(34);

        make_label(hwnd, font, "لون التمييز:", inner_x, y + sc(3), lbl_w, sc(22));
        let cmb_accent = make_combo(hwnd, font, ctl_x, y, ctl_w, sc(190), ID_CMB_ACCENT);
        combo_add(cmb_accent, "سماوي هادئ");
        combo_add(cmb_accent, "أزرق ملكي");
        combo_add(cmb_accent, "زمردي أخضر");
        combo_add(cmb_accent, "بنفسجي نيلي (افتراضي)");
        combo_add(cmb_accent, "وردي أنيق");
        combo_add(cmb_accent, "عنبري دافئ");
        combo_add(cmb_accent, "رمادي محايد");
        combo_select(cmb_accent, current.accent.to_index());
        y += sc(36);

        let chk_reflow = make_checkbox(
            hwnd,
            font,
            "دمج سطور الفقرات تلقائياً (مفيد لملفات PDF والمقالات)",
            inner_x,
            y,
            card_w - sc(32),
            sc(24),
            ID_CHK_REFLOW,
        );
        set_check(chk_reflow, current.smart_reflow);
        y += sc(28);

        let chk_autostart = make_checkbox(
            hwnd,
            font,
            "تشغيل لمحة تلقائياً عند بدء ويندوز",
            inner_x,
            y,
            card_w - sc(32),
            sc(24),
            ID_CHK_AUTOSTART,
        );
        set_check(chk_autostart, current.auto_start);
        let card2_bottom = y + sc(34);
        let card_general = RECT {
            left: card_x,
            top: card2_top,
            right: card_x + card_w,
            bottom: card2_bottom,
        };

        // ── Section 3: Collapsible AI Dropdown Toggle ───────────────────────────
        let toggle_y = card2_bottom + sc(12);
        let toggle_h = sc(32);
        let toggle_label = ai_toggle_caption(false, current.engine);
        let btn_toggle_ai = make_button(
            hwnd,
            font,
            &toggle_label,
            card_x,
            toggle_y,
            card_w,
            toggle_h,
            ID_BTN_TOGGLE_AI,
            false,
        );

        // Collapsible AI Card (hidden by default so Settings stays ultra-clean!)
        let card3_top = toggle_y + toggle_h + sc(8);
        let mut ay = card3_top + sc(14);
        let mut ai_controls = Vec::new();

        let l_eng = make_label(hwnd, font, "محرك الترجمة:", inner_x, ay + sc(3), lbl_w, sc(22));
        let cmb_engine = make_combo(hwnd, font, ctl_x, ay, ctl_w, sc(120), ID_CMB_ENGINE);
        combo_add(cmb_engine, "مجاني وسريع (الافتراضي)");
        combo_add(cmb_engine, "Gemini AI (بمفتاحك الخاص)");
        combo_add(cmb_engine, "ChatGPT / OpenAI (أو Groq / Ollama)");
        combo_select(
            cmb_engine,
            match current.engine {
                EngineKind::FreeFast => 0,
                EngineKind::Gemini => 1,
                EngineKind::OpenAiCompat => 2,
            },
        );
        ai_controls.extend([l_eng, cmb_engine]);
        ay += sc(34);

        let gemini_plain = decrypt_secret(&current.gemini_api_key_enc);
        let l_gk = make_label(hwnd, font, "مفتاح Gemini:", inner_x, ay + sc(3), lbl_w, sc(22));
        let edt_gemini_key = make_edit(
            hwnd,
            font,
            &gemini_plain,
            true,
            ctl_x,
            ay,
            ctl_w,
            sc(24),
            ID_EDT_GEMINI_KEY,
        );
        ai_controls.extend([l_gk, edt_gemini_key]);
        ay += sc(32);

        let l_gm = make_label(hwnd, font, "موديل Gemini:", inner_x, ay + sc(3), lbl_w, sc(22));
        let edt_gemini_model = make_edit(
            hwnd,
            font,
            &current.gemini_model,
            false,
            ctl_x,
            ay,
            ctl_w,
            sc(24),
            ID_EDT_GEMINI_MODEL,
        );
        ai_controls.extend([l_gm, edt_gemini_model]);
        ay += sc(34);

        let openai_plain = decrypt_secret(&current.openai_api_key_enc);
        let l_ok = make_label(hwnd, font, "مفتاح ChatGPT:", inner_x, ay + sc(3), lbl_w, sc(22));
        let edt_openai_key = make_edit(
            hwnd,
            font,
            &openai_plain,
            true,
            ctl_x,
            ay,
            ctl_w,
            sc(24),
            ID_EDT_OPENAI_KEY,
        );
        ai_controls.extend([l_ok, edt_openai_key]);
        ay += sc(32);

        let l_ou = make_label(hwnd, font, "رابط الخادم:", inner_x, ay + sc(3), lbl_w, sc(22));
        let edt_openai_url = make_edit(
            hwnd,
            font,
            &current.openai_base_url,
            false,
            ctl_x,
            ay,
            ctl_w,
            sc(24),
            ID_EDT_OPENAI_URL,
        );
        ai_controls.extend([l_ou, edt_openai_url]);
        ay += sc(32);

        let l_om = make_label(hwnd, font, "موديل ChatGPT:", inner_x, ay + sc(3), lbl_w, sc(22));
        let edt_openai_model = make_edit(
            hwnd,
            font,
            &current.openai_model,
            false,
            ctl_x,
            ay,
            ctl_w,
            sc(24),
            ID_EDT_OPENAI_MODEL,
        );
        ai_controls.extend([l_om, edt_openai_model]);
        ay += sc(30);

        let l_note = make_label(
            hwnd,
            small_font,
            "تُحفظ المفاتيح مشفّرة محلياً عبر حماية ويندوز (DPAPI) ولا تُشارك مع أي جهة.",
            inner_x,
            ay,
            card_w - sc(32),
            sc(20),
        );
        muted_labels.push(l_note);
        ai_controls.push(l_note);

        let card3_bottom = ay + sc(26);
        let card_ai = RECT {
            left: card_x,
            top: card3_top,
            right: card_x + card_w,
            bottom: card3_bottom,
        };

        // Start with AI controls cleanly hidden
        for &ctl in &ai_controls {
            let _ = ShowWindow(ctl, SW_HIDE);
        }

        // ── Bottom Action Buttons & Clean Status Footer ─────────────────────────
        let btn_y = toggle_y + toggle_h + sc(16);
        let btn_save = make_button(
            hwnd,
            title_font,
            "حفظ التغييرات",
            card_x,
            btn_y,
            sc(144),
            sc(34),
            ID_BTN_SAVE,
            true,
        );
        let btn_cancel = make_button(
            hwnd,
            font,
            "إلغاء",
            card_x + sc(154),
            btn_y,
            sc(96),
            sc(34),
            ID_BTN_CANCEL,
            false,
        );

        let langs_str = if ocr_langs.is_empty() {
            "غير مثبّتة".to_string()
        } else {
            ocr_langs.join(" ، ")
        };
        let footer = format!(
            "لمحة v{}  •  لغات القراءة بجهازك: {langs_str}",
            env!("CARGO_PKG_VERSION")
        );
        let lbl_footer = make_label(
            hwnd,
            small_font,
            &footer,
            card_x,
            btn_y + sc(42),
            card_w,
            sc(20),
        );
        canvas_labels.push(lbl_footer);
        muted_labels.push(lbl_footer);

        let mut st = Box::new(SettingsState {
            main_hwnd,
            dpi,
            client_w,
            ai_expanded: false,
            font,
            title_font,
            small_font,
            bg_brush,
            card_brush,
            card_shortcuts,
            card_general,
            card_ai,
            chk_alt,
            chk_ctrl,
            chk_shift,
            cmb_key,
            chk_shot_alt,
            chk_shot_ctrl,
            chk_shot_shift,
            cmb_shot_key,
            cmb_mouse,
            cmb_target,
            cmb_theme,
            cmb_accent,
            chk_reflow,
            chk_autostart,
            btn_toggle_ai,
            ai_controls,
            cmb_engine,
            edt_gemini_key,
            edt_gemini_model,
            edt_openai_key,
            edt_openai_url,
            edt_openai_model,
            btn_save,
            btn_cancel,
            lbl_footer,
            canvas_labels,
            muted_labels,
        });

        apply_layout_height(hwnd, &mut st);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(st) as isize);
        *existing = hwnd;
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn ai_toggle_caption(expanded: bool, engine: EngineKind) -> String {
    if expanded {
        "▴   إخفاء خيارات الذكاء الاصطناعي (Gemini / ChatGPT)".to_string()
    } else {
        match engine {
            EngineKind::FreeFast => {
                "▾   خيارات متقدمة: الذكاء الاصطناعي (Gemini / ChatGPT — اختياري)".to_string()
            }
            EngineKind::Gemini => {
                "▾   خيارات الذكاء الاصطناعي (مُفعّل حالياً: Gemini AI)".to_string()
            }
            EngineKind::OpenAiCompat => {
                "▾   خيارات الذكاء الاصطناعي (مُفعّل حالياً: ChatGPT / OpenAI)".to_string()
            }
        }
    }
}

unsafe fn calc_window_size(
    client_w: i32,
    client_h: i32,
    style: WINDOW_STYLE,
    ex_style: WINDOW_EX_STYLE,
) -> (i32, i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: client_w,
        bottom: client_h,
    };
    let _ = AdjustWindowRectEx(&mut rc, style, false, ex_style);
    (rc.right - rc.left, rc.bottom - rc.top)
}

unsafe fn apply_layout_height(hwnd: HWND, st: &mut SettingsState) {
    let sc = |px: i32| (px * st.dpi + 48) / 96;
    let card_x = sc(16);
    let card_w = st.client_w - card_x * 2;
    let toggle_y = st.card_general.bottom + sc(12);
    let toggle_h = sc(32);

    let show_cmd = if st.ai_expanded { SW_SHOW } else { SW_HIDE };
    for &ctl in &st.ai_controls {
        let _ = ShowWindow(ctl, show_cmd);
    }

    let engine = match combo_current(st.cmb_engine) {
        1 => EngineKind::Gemini,
        2 => EngineKind::OpenAiCompat,
        _ => EngineKind::FreeFast,
    };
    let cap = to_wide(&ai_toggle_caption(st.ai_expanded, engine));
    let _ = SetWindowTextW(st.btn_toggle_ai, PCWSTR(cap.as_ptr()));

    let btn_y = if st.ai_expanded {
        st.card_ai.bottom + sc(14)
    } else {
        toggle_y + toggle_h + sc(14)
    };

    let _ = MoveWindow(st.btn_save, card_x, btn_y, sc(144), sc(34), true);
    let _ = MoveWindow(st.btn_cancel, card_x + sc(154), btn_y, sc(96), sc(34), true);
    let _ = MoveWindow(st.lbl_footer, card_x, btn_y + sc(42), card_w, sc(20), true);

    let client_h = btn_y + sc(70);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let ex_style = WS_EX_LAYOUTRTL;
    let (win_w, win_h) = calc_window_size(st.client_w, client_h, style, ex_style);
    let _ = SetWindowPos(hwnd, HWND::default(), 0, 0, win_w, win_h, SWP_NOMOVE | SWP_NOZORDER);
    let _ = InvalidateRect(hwnd, None, true);
}

unsafe fn make_ui_font(height: i32, weight: i32) -> HFONT {
    let font_name = to_wide("Segoe UI");
    CreateFontW(
        -height,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        CLEARTYPE_QUALITY.0 as u32,
        (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
        PCWSTR(font_name.as_ptr()),
    )
}

unsafe fn paint_section_card(
    hdc: HDC,
    rc: &RECT,
    title: Option<&str>,
    title_font: HFONT,
    dpi: i32,
) {
    let sc = |px: i32| (px * dpi + 48) / 96;
    let r = sc(10);
    let card_b = CreateSolidBrush(COLORREF(COL_CARD));
    let border_p = CreatePen(PS_SOLID, 1, COLORREF(COL_CARD_BORDER));
    let ob = SelectObject(hdc, card_b);
    let op = SelectObject(hdc, border_p);
    let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, r, r);
    let _ = SelectObject(hdc, ob);
    let _ = SelectObject(hdc, op);
    let _ = DeleteObject(card_b);
    let _ = DeleteObject(border_p);

    if let Some(heading) = title {
        let old_f = SelectObject(hdc, title_font);
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(COL_HEADING));
        let mut hrc = RECT {
            left: rc.left + sc(16),
            top: rc.top + sc(7),
            right: rc.right - sc(16),
            bottom: rc.top + sc(29),
        };
        let mut w = to_wide(heading);
        let len = w.len().saturating_sub(1);
        let _ = DrawTextW(
            hdc,
            &mut w[..len],
            &mut hrc,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_RTLREADING,
        );
        let _ = SelectObject(hdc, old_f);

        let div_p = CreatePen(PS_SOLID, 1, COLORREF(COL_DIVIDER));
        let odp = SelectObject(hdc, div_p);
        let line_y = rc.top + sc(31);
        let _ = MoveToEx(hdc, rc.left + sc(14), line_y, None);
        let _ = LineTo(hdc, rc.right - sc(14), line_y);
        let _ = SelectObject(hdc, odp);
        let _ = DeleteObject(div_p);
    }
}

unsafe fn set_font(hwnd: HWND, font: HFONT) {
    SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
}

unsafe fn make_label(parent: HWND, font: HFONT, text: &str, x: i32, y: i32, w: i32, h: i32) -> HWND {
    let cls = to_wide("STATIC");
    let txt = to_wide(text);
    let ctl = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        PCWSTR(cls.as_ptr()),
        PCWSTR(txt.as_ptr()),
        WS_CHILD | WS_VISIBLE,
        x,
        y,
        w,
        h,
        parent,
        HMENU::default(),
        None,
        None,
    )
    .unwrap_or_default();
    set_font(ctl, font);
    ctl
}

unsafe fn make_checkbox(
    parent: HWND,
    font: HFONT,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: isize,
) -> HWND {
    let cls = to_wide("BUTTON");
    let txt = to_wide(text);
    let ctl = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        PCWSTR(cls.as_ptr()),
        PCWSTR(txt.as_ptr()),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
        x,
        y,
        w,
        h,
        parent,
        HMENU(id as *mut c_void),
        None,
        None,
    )
    .unwrap_or_default();
    set_font(ctl, font);
    ctl
}

unsafe fn make_combo(
    parent: HWND,
    font: HFONT,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: isize,
) -> HWND {
    let cls = to_wide("COMBOBOX");
    let ctl = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        PCWSTR(cls.as_ptr()),
        PCWSTR::null(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
        x,
        y,
        w,
        h,
        parent,
        HMENU(id as *mut c_void),
        None,
        None,
    )
    .unwrap_or_default();
    set_font(ctl, font);
    ctl
}

unsafe fn make_edit(
    parent: HWND,
    font: HFONT,
    text: &str,
    password: bool,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: isize,
) -> HWND {
    let cls = to_wide("EDIT");
    let txt = to_wide(text);
    let mut style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
    if password {
        style |= WINDOW_STYLE(ES_PASSWORD as u32);
    }
    let ctl = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        PCWSTR(cls.as_ptr()),
        PCWSTR(txt.as_ptr()),
        style,
        x,
        y,
        w,
        h,
        parent,
        HMENU(id as *mut c_void),
        None,
        None,
    )
    .unwrap_or_default();
    set_font(ctl, font);
    ctl
}

unsafe fn make_button(
    parent: HWND,
    font: HFONT,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: isize,
    primary: bool,
) -> HWND {
    let cls = to_wide("BUTTON");
    let txt = to_wide(text);
    let style = WS_CHILD
        | WS_VISIBLE
        | WS_TABSTOP
        | WINDOW_STYLE(if primary {
            BS_DEFPUSHBUTTON as u32
        } else {
            BS_PUSHBUTTON as u32
        });
    let ctl = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        PCWSTR(cls.as_ptr()),
        PCWSTR(txt.as_ptr()),
        style,
        x,
        y,
        w,
        h,
        parent,
        HMENU(id as *mut c_void),
        None,
        None,
    )
    .unwrap_or_default();
    set_font(ctl, font);
    ctl
}

unsafe fn combo_add(cmb: HWND, text: &str) {
    let w = to_wide(text);
    SendMessageW(cmb, CB_ADDSTRING, WPARAM(0), LPARAM(w.as_ptr() as isize));
}

unsafe fn combo_select(cmb: HWND, idx: usize) {
    SendMessageW(cmb, CB_SETCURSEL, WPARAM(idx), LPARAM(0));
}

unsafe fn combo_current(cmb: HWND) -> usize {
    let r = SendMessageW(cmb, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
    if r < 0 { 0 } else { r as usize }
}

unsafe fn set_check(chk: HWND, checked: bool) {
    SendMessageW(
        chk,
        BM_SETCHECK,
        WPARAM(if checked { BST_CHECKED } else { BST_UNCHECKED }),
        LPARAM(0),
    );
}

unsafe fn is_checked(chk: HWND) -> bool {
    SendMessageW(chk, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 as usize == BST_CHECKED
}

unsafe fn get_edit_text(edt: HWND) -> String {
    let len = GetWindowTextLengthW(edt);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let copied = GetWindowTextW(edt, &mut buf);
    String::from_utf16_lossy(&buf[..copied as usize])
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsState;

    match msg {
        WM_PAINT => {
            if !ptr.is_null() {
                let st = &*ptr;
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                FillRect(hdc, &ps.rcPaint, st.bg_brush);

                paint_section_card(hdc, &st.card_shortcuts, Some("الاختصارات"), st.title_font, st.dpi);
                paint_section_card(
                    hdc,
                    &st.card_general,
                    Some("الترجمة والمظهر"),
                    st.title_font,
                    st.dpi,
                );
                if st.ai_expanded {
                    paint_section_card(hdc, &st.card_ai, None, st.title_font, st.dpi);
                }

                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            }
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            if !ptr.is_null() {
                let st = &*ptr;
                let hdc = HDC(wparam.0 as *mut c_void);
                let ctl = HWND(lparam.0 as *mut c_void);
                let on_canvas = st.canvas_labels.contains(&ctl)
                    || ctl == st.btn_toggle_ai
                    || ctl == st.btn_save
                    || ctl == st.btn_cancel;
                let is_muted = st.muted_labels.contains(&ctl);

                SetTextColor(hdc, COLORREF(if is_muted { COL_MUTED } else { COL_TEXT }));
                if on_canvas {
                    SetBkColor(hdc, COLORREF(COL_CANVAS));
                    return LRESULT(st.bg_brush.0 as isize);
                } else {
                    SetBkColor(hdc, COLORREF(COL_CARD));
                    return LRESULT(st.card_brush.0 as isize);
                }
            }
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as isize;
            if id == ID_BTN_TOGGLE_AI && !ptr.is_null() {
                let st = &mut *ptr;
                st.ai_expanded = !st.ai_expanded;
                apply_layout_height(hwnd, st);
                return LRESULT(0);
            }
            if id == ID_BTN_CANCEL {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            if id == ID_BTN_SAVE && !ptr.is_null() {
                let st = &*ptr;
                let mut mods = 0u32;
                if is_checked(st.chk_alt) {
                    mods |= 0x0001;
                }
                if is_checked(st.chk_ctrl) {
                    mods |= 0x0002;
                }
                if is_checked(st.chk_shift) {
                    mods |= 0x0004;
                }
                let key_idx = combo_current(st.cmb_key);
                let vk = *HOTKEY_VKS.get(key_idx).unwrap_or(&0x51);

                let mut shot_mods = 0u32;
                if is_checked(st.chk_shot_alt) {
                    shot_mods |= 0x0001;
                }
                if is_checked(st.chk_shot_ctrl) {
                    shot_mods |= 0x0002;
                }
                if is_checked(st.chk_shot_shift) {
                    shot_mods |= 0x0004;
                }
                let shot_key_idx = combo_current(st.cmb_shot_key);
                let shot_vk = *HOTKEY_VKS.get(shot_key_idx).unwrap_or(&0x53);

                if (mods == 0 && !(0x70..=0x7B).contains(&vk))
                    || (shot_mods == 0 && !(0x70..=0x7B).contains(&shot_vk))
                {
                    let msg_w = to_wide("يرجى اختيار مفتاح مساعد واحد على الأقل (Alt أو Ctrl أو Shift) مع الحروف.");
                    let cap_w = to_wide("تنبيه — لمحة");
                    MessageBoxW(hwnd, PCWSTR(msg_w.as_ptr()), PCWSTR(cap_w.as_ptr()), MB_OK | MB_ICONWARNING);
                    return LRESULT(0);
                }

                if mods == shot_mods && vk == shot_vk {
                    let msg_w = to_wide("لا يمكن تعيين نفس الاختصار للترجمة ولقط الشاشة معاً، يرجى اختيار اختصار مختلف لكل منهما.");
                    let cap_w = to_wide("تنبيه — لمحة");
                    MessageBoxW(hwnd, PCWSTR(msg_w.as_ptr()), PCWSTR(cap_w.as_ptr()), MB_OK | MB_ICONWARNING);
                    return LRESULT(0);
                }

                let mut cfg = AppConfig::default();
                cfg.hotkey.modifiers = mods;
                cfg.hotkey.vk = vk;
                cfg.screenshot_hotkey.modifiers = shot_mods;
                cfg.screenshot_hotkey.vk = shot_vk;
                cfg.hotkey.mouse_side = match combo_current(st.cmb_mouse) {
                    1 => MouseSideTrigger::XButton1,
                    2 => MouseSideTrigger::XButton2,
                    _ => MouseSideTrigger::None,
                };
                cfg.engine = match combo_current(st.cmb_engine) {
                    1 => EngineKind::Gemini,
                    2 => EngineKind::OpenAiCompat,
                    _ => EngineKind::FreeFast,
                };
                cfg.target_mode = match combo_current(st.cmb_target) {
                    1 => TargetMode::Arabic,
                    2 => TargetMode::English,
                    _ => TargetMode::AutoSmart,
                };
                cfg.theme = match combo_current(st.cmb_theme) {
                    1 => ThemeMode::Dark,
                    2 => ThemeMode::Light,
                    _ => ThemeMode::System,
                };
                cfg.accent = AccentColor::from_index(combo_current(st.cmb_accent));
                cfg.smart_reflow = is_checked(st.chk_reflow);
                cfg.auto_start = is_checked(st.chk_autostart);

                let g_key = get_edit_text(st.edt_gemini_key);
                cfg.gemini_api_key_enc = encrypt_secret(&g_key);
                let g_model = get_edit_text(st.edt_gemini_model).trim().to_string();
                cfg.gemini_model = if g_model.is_empty() {
                    "gemini-3.5-flash-lite".to_string()
                } else {
                    g_model
                };

                let o_key = get_edit_text(st.edt_openai_key);
                cfg.openai_api_key_enc = encrypt_secret(&o_key);
                let o_url = get_edit_text(st.edt_openai_url).trim().to_string();
                cfg.openai_base_url = if o_url.is_empty() {
                    "https://api.openai.com/v1".to_string()
                } else {
                    o_url
                };
                let o_model = get_edit_text(st.edt_openai_model).trim().to_string();
                cfg.openai_model = if o_model.is_empty() {
                    "gpt-4o-mini".to_string()
                } else {
                    o_model
                };

                let boxed = Box::new(cfg);
                let _ = PostMessageW(
                    st.main_hwnd,
                    WM_SETTINGS_SAVED,
                    WPARAM(0),
                    LPARAM(Box::into_raw(boxed) as isize),
                );
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }
        WM_DESTROY => {
            if !ptr.is_null() {
                let st = Box::from_raw(ptr);
                let _ = DeleteObject(st.font);
                let _ = DeleteObject(st.title_font);
                let _ = DeleteObject(st.small_font);
                let _ = DeleteObject(st.bg_brush);
                let _ = DeleteObject(st.card_brush);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            return LRESULT(0);
        }
        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}
