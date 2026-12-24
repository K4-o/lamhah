use crate::secret::{decrypt_secret, encrypt_secret};
use crate::util::to_wide;
use lamhah_core::config::{
    AccentColor, AppConfig, EngineKind, MouseSideTrigger, TargetMode, ThemeMode,
};
use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, DeleteObject, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, FF_DONTCARE, HBRUSH, HFONT, OUT_DEFAULT_PRECIS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowTextLengthW, GetWindowTextW, LoadCursorW, MessageBoxW, PostMessageW, RegisterClassW,
    SendMessageW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, BM_GETCHECK, BM_SETCHECK,
    BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL,
    CBS_DROPDOWNLIST, CS_HREDRAW, CS_VREDRAW, ES_AUTOHSCROLL, ES_PASSWORD, GWLP_USERDATA, HICON,
    HMENU, IDC_ARROW, MB_ICONWARNING, MB_OK, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_SETFONT, WNDCLASSW, WS_BORDER,
    WS_CAPTION, WS_CHILD, WS_EX_LAYOUTRTL, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP,
    WS_VISIBLE, WS_VSCROLL,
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
const ID_EDT_GEMINI_KEY: isize = 3011;
const ID_EDT_GEMINI_MODEL: isize = 3012;
const ID_EDT_OPENAI_KEY: isize = 3013;
const ID_EDT_OPENAI_URL: isize = 3014;
const ID_EDT_OPENAI_MODEL: isize = 3015;
const ID_BTN_SAVE: isize = 3016;
const ID_BTN_CANCEL: isize = 3017;

const BST_CHECKED: usize = 1;
const BST_UNCHECKED: usize = 0;

struct SettingsState {
    main_hwnd: HWND,
    font: HFONT,
    chk_alt: HWND,
    chk_ctrl: HWND,
    chk_shift: HWND,
    cmb_key: HWND,
    chk_shot_alt: HWND,
    chk_shot_ctrl: HWND,
    chk_shot_shift: HWND,
    cmb_shot_key: HWND,
    cmb_mouse: HWND,
    cmb_engine: HWND,
    cmb_target: HWND,
    cmb_theme: HWND,
    cmb_accent: HWND,
    chk_reflow: HWND,
    chk_autostart: HWND,
    edt_gemini_key: HWND,
    edt_gemini_model: HWND,
    edt_openai_key: HWND,
    edt_openai_url: HWND,
    edt_openai_model: HWND,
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
        if !existing.0.is_null() && windows::Win32::UI::WindowsAndMessaging::IsWindow(*existing).as_bool() {
            let _ = ShowWindow(*existing, SW_SHOW);
            let _ = SetForegroundWindow(*existing);
            return;
        }

        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let class_name = to_wide("LamhahSettingsClass");

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(settings_wnd_proc),
            hInstance: hinst.into(),
            hIcon: app_icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH(16 as *mut c_void), // COLOR_BTNFACE + 1
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let dpi = (GetDpiForSystem() as i32).max(96);
        let sc = |px: i32| (px * dpi + 48) / 96;

        let win_w = sc(510);
        let win_h = sc(660);
        let sx = GetSystemMetrics(SM_CXSCREEN);
        let sy = GetSystemMetrics(SM_CYSCREEN);
        let wx = ((sx - win_w) / 2).max(20);
        let wy = ((sy - win_h) / 2).max(20);

        let title = to_wide(concat!("إعدادات لمحة — Lamhah v", env!("CARGO_PKG_VERSION")));
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_LAYOUTRTL,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            wx,
            wy,
            win_w,
            win_h,
            None,
            HMENU::default(),
            hinst,
            None,
        ) else {
            return;
        };

        let font_name = to_wide("Segoe UI");
        let font = CreateFontW(
            -sc(15),
            0,
            0,
            0,
            400,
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

        let mut y = sc(16);
        let lbl_x = sc(18);
        let lbl_w = sc(155);
        let ctl_x = sc(180);
        let ctl_w = sc(295);

        // 1. Translate hotkey modifiers + key
        make_label(hwnd, font, "اختصار الترجمة:", lbl_x, y + sc(3), lbl_w, sc(22));
        let chk_alt = make_checkbox(hwnd, font, "Alt", ctl_x, y, sc(52), sc(24), ID_CHK_ALT);
        let chk_ctrl = make_checkbox(hwnd, font, "Ctrl", ctl_x + sc(56), y, sc(56), sc(24), ID_CHK_CTRL);
        let chk_shift = make_checkbox(hwnd, font, "Shift", ctl_x + sc(116), y, sc(60), sc(24), ID_CHK_SHIFT);
        let cmb_key = make_combo(hwnd, font, ctl_x + sc(184), y, sc(111), sc(220), ID_CMB_KEY);
        for &vk in HOTKEY_VKS {
            let lbl = lamhah_core::config::vk_to_label(vk);
            combo_add(cmb_key, &lbl);
        }
        set_check(chk_alt, current.hotkey.modifiers & 0x0001 != 0);
        set_check(chk_ctrl, current.hotkey.modifiers & 0x0002 != 0);
        set_check(chk_shift, current.hotkey.modifiers & 0x0004 != 0);
        let key_idx = HOTKEY_VKS
            .iter()
            .position(|&v| v == current.hotkey.vk)
            .unwrap_or(16); // 'Q'
        combo_select(cmb_key, key_idx);
        y += sc(36);

        // 1b. Screenshot hotkey modifiers + key
        make_label(hwnd, font, "اختصار لقط الشاشة:", lbl_x, y + sc(3), lbl_w, sc(22));
        let chk_shot_alt = make_checkbox(hwnd, font, "Alt", ctl_x, y, sc(52), sc(24), ID_CHK_SHOT_ALT);
        let chk_shot_ctrl = make_checkbox(hwnd, font, "Ctrl", ctl_x + sc(56), y, sc(56), sc(24), ID_CHK_SHOT_CTRL);
        let chk_shot_shift = make_checkbox(hwnd, font, "Shift", ctl_x + sc(116), y, sc(60), sc(24), ID_CHK_SHOT_SHIFT);
        let cmb_shot_key = make_combo(hwnd, font, ctl_x + sc(184), y, sc(111), sc(220), ID_CMB_SHOT_KEY);
        for &vk in HOTKEY_VKS {
            let lbl = lamhah_core::config::vk_to_label(vk);
            combo_add(cmb_shot_key, &lbl);
        }
        set_check(chk_shot_alt, current.screenshot_hotkey.modifiers & 0x0001 != 0);
        set_check(chk_shot_ctrl, current.screenshot_hotkey.modifiers & 0x0002 != 0);
        set_check(chk_shot_shift, current.screenshot_hotkey.modifiers & 0x0004 != 0);
        let shot_key_idx = HOTKEY_VKS
            .iter()
            .position(|&v| v == current.screenshot_hotkey.vk)
            .unwrap_or(18); // 'S'
        combo_select(cmb_shot_key, shot_key_idx);
        y += sc(36);

        // 2. Side mouse button
        make_label(hwnd, font, "زر الماوس الجانبي:", lbl_x, y + sc(3), lbl_w, sc(22));
        let cmb_mouse = make_combo(hwnd, font, ctl_x, y, ctl_w, sc(120), ID_CMB_MOUSE);
        combo_add(cmb_mouse, "معطّل (اختصار الكيبورد فقط)");
        combo_add(cmb_mouse, "الزر الجانبي 1 (Back)");
        combo_add(cmb_mouse, "الزر الجانبي 2 (Forward)");
        combo_select(
            cmb_mouse,
            match current.hotkey.mouse_side {
                MouseSideTrigger::None => 0,
                MouseSideTrigger::XButton1 => 1,
                MouseSideTrigger::XButton2 => 2,
            },
        );
        y += sc(36);

        // 3. Engine
        make_label(hwnd, font, "محرك الترجمة:", lbl_x, y + sc(3), lbl_w, sc(22));
        let cmb_engine = make_combo(hwnd, font, ctl_x, y, ctl_w, sc(120), ID_CMB_ENGINE);
        combo_add(cmb_engine, "مجاني وسريع (بدون مفتاح)");
        combo_add(cmb_engine, "Gemini AI (بمفتاحك الخاص)");
        combo_add(cmb_engine, "OpenAI / متوافق (Groq / Ollama)");
        combo_select(
            cmb_engine,
            match current.engine {
                EngineKind::FreeFast => 0,
                EngineKind::Gemini => 1,
                EngineKind::OpenAiCompat => 2,
            },
        );
        y += sc(36);

        // 4. Target mode
        make_label(hwnd, font, "نظام اللغات:", lbl_x, y + sc(3), lbl_w, sc(22));
        let cmb_target = make_combo(hwnd, font, ctl_x, y, ctl_w, sc(120), ID_CMB_TARGET);
        combo_add(cmb_target, "تلقائي ذكي (أجنبي ← عربي، عربي ← إنجليزي)");
        combo_add(cmb_target, "ترجمة إلى العربية دائماً");
        combo_add(cmb_target, "ترجمة إلى الإنجليزية دائماً");
        combo_select(
            cmb_target,
            match current.target_mode {
                TargetMode::AutoSmart => 0,
                TargetMode::Arabic => 1,
                TargetMode::English => 2,
            },
        );
        y += sc(36);

        // 5. Theme & Accent Color
        make_label(hwnd, font, "مظهر البطاقة:", lbl_x, y + sc(3), lbl_w, sc(22));
        let cmb_theme = make_combo(hwnd, font, ctl_x, y, ctl_w, sc(120), ID_CMB_THEME);
        combo_add(cmb_theme, "تلقائي حسب ثيم ويندوز");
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
        y += sc(36);

        make_label(hwnd, font, "لون الواجهة (Accent):", lbl_x, y + sc(3), lbl_w, sc(22));
        let cmb_accent = make_combo(hwnd, font, ctl_x, y, ctl_w, sc(180), ID_CMB_ACCENT);
        combo_add(cmb_accent, "سماوي هادئ (افتراضي)");
        combo_add(cmb_accent, "أزرق ملكي");
        combo_add(cmb_accent, "زمردي أخضر");
        combo_add(cmb_accent, "بنفسجي ناعم");
        combo_add(cmb_accent, "وردي أنيق");
        combo_add(cmb_accent, "عنبري دافئ");
        combo_add(cmb_accent, "رمادي محايد");
        combo_select(cmb_accent, current.accent.to_index());
        y += sc(36);

        // 6. Toggles
        let chk_reflow = make_checkbox(
            hwnd,
            font,
            "دمج السطور المكسورة تلقائياً في الفقرات (PDF ومقالات)",
            lbl_x,
            y,
            sc(456),
            sc(24),
            ID_CHK_REFLOW,
        );
        set_check(chk_reflow, current.smart_reflow);
        y += sc(30);

        let chk_autostart = make_checkbox(
            hwnd,
            font,
            "تشغيل البرنامج تلقائياً مع بداية ويندوز",
            lbl_x,
            y,
            sc(456),
            sc(24),
            ID_CHK_AUTOSTART,
        );
        set_check(chk_autostart, current.auto_start);
        y += sc(38);

        // 7. AI Keys Section (DPAPI encrypted)
        make_label(
            hwnd,
            font,
            "── إعدادات الذكاء الاصطناعي الاختيارية (تُحفظ مشفّرة محلياً) ──",
            lbl_x,
            y,
            sc(458),
            sc(22),
        );
        y += sc(28);

        let gemini_plain = decrypt_secret(&current.gemini_api_key_enc);
        make_label(hwnd, font, "مفتاح Gemini API:", lbl_x, y + sc(3), lbl_w, sc(22));
        let edt_gemini_key = make_edit(
            hwnd,
            font,
            &gemini_plain,
            true,
            ctl_x,
            y,
            ctl_w,
            sc(25),
            ID_EDT_GEMINI_KEY,
        );
        y += sc(34);

        make_label(hwnd, font, "موديل Gemini:", lbl_x, y + sc(3), lbl_w, sc(22));
        let edt_gemini_model = make_edit(
            hwnd,
            font,
            &current.gemini_model,
            false,
            ctl_x,
            y,
            ctl_w,
            sc(25),
            ID_EDT_GEMINI_MODEL,
        );
        y += sc(34);

        let openai_plain = decrypt_secret(&current.openai_api_key_enc);
        make_label(hwnd, font, "مفتاح OpenAI API:", lbl_x, y + sc(3), lbl_w, sc(22));
        let edt_openai_key = make_edit(
            hwnd,
            font,
            &openai_plain,
            true,
            ctl_x,
            y,
            ctl_w,
            sc(25),
            ID_EDT_OPENAI_KEY,
        );
        y += sc(34);

        make_label(hwnd, font, "رابط OpenAI URL:", lbl_x, y + sc(3), lbl_w, sc(22));
        let edt_openai_url = make_edit(
            hwnd,
            font,
            &current.openai_base_url,
            false,
            ctl_x,
            y,
            ctl_w,
            sc(25),
            ID_EDT_OPENAI_URL,
        );
        y += sc(34);

        make_label(hwnd, font, "موديل OpenAI:", lbl_x, y + sc(3), lbl_w, sc(22));
        let edt_openai_model = make_edit(
            hwnd,
            font,
            &current.openai_model,
            false,
            ctl_x,
            y,
            ctl_w,
            sc(25),
            ID_EDT_OPENAI_MODEL,
        );
        y += sc(44);

        // Save / Cancel buttons
        make_button(hwnd, font, "حفظ وإغلاق", sc(180), y, sc(135), sc(32), ID_BTN_SAVE, true);
        make_button(hwnd, font, "إلغاء", sc(330), y, sc(110), sc(32), ID_BTN_CANCEL, false);
        y += sc(40);

        let langs_str = if ocr_langs.is_empty() {
            "غير متوفرة".to_string()
        } else {
            ocr_langs.join(", ")
        };
        let footer = format!(
            "لمحة v{}  •  حزم القراءة المثبّتة بجهازك: {langs_str}",
            env!("CARGO_PKG_VERSION")
        );
        make_label(hwnd, font, &footer, lbl_x, y, sc(460), sc(22));

        let st = Box::new(SettingsState {
            main_hwnd,
            font,
            chk_alt,
            chk_ctrl,
            chk_shift,
            cmb_key,
            chk_shot_alt,
            chk_shot_ctrl,
            chk_shot_shift,
            cmb_shot_key,
            cmb_mouse,
            cmb_engine,
            cmb_target,
            cmb_theme,
            cmb_accent,
            chk_reflow,
            chk_autostart,
            edt_gemini_key,
            edt_gemini_model,
            edt_openai_key,
            edt_openai_url,
            edt_openai_model,
        });

        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(st) as isize);
        *existing = hwnd;
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

unsafe fn set_font(hwnd: HWND, font: HFONT) {
    SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
}

unsafe fn make_label(parent: HWND, font: HFONT, text: &str, x: i32, y: i32, w: i32, h: i32) {
    let cls = to_wide("STATIC");
    let txt = to_wide(text);
    if let Ok(ctl) = CreateWindowExW(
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
    ) {
        set_font(ctl, font);
    }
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
) {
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
    if let Ok(ctl) = CreateWindowExW(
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
    ) {
        set_font(ctl, font);
    }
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
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as isize;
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

                // Require at least one modifier unless using Function keys F1-F12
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
                    "gemini-2.5-flash-lite".to_string()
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
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            return LRESULT(0);
        }
        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}
