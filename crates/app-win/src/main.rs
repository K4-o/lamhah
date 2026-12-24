#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod capture;
mod card;
mod hotkey;
mod icons;
mod ocr;
mod overlay;
mod preview;
#[cfg(debug_assertions)]
mod qa_bench;
mod qr;
mod screenshot;
mod secret;
mod settings_ui;
mod tray;
mod updater;
mod util;
mod winhttp;

use card::{
    TranslationCard, CARD_ACTION_OPEN_QR_URL, CARD_ACTION_OPEN_SETTINGS, CARD_ACTION_START_CAPTURE,
    CARD_ACTION_SWAP_LANG, CARD_ACTION_TOGGLE_AI, WM_CARD_ACTION, WM_CARD_SOURCE_EDITED,
};
use hotkey::{HotkeyManager, HOTKEY_SCREENSHOT_ID, HOTKEY_TRANSLATE_ID, WM_TRIGGER_CAPTURE};
use lamhah_core::cache::TranslationCache;
use lamhah_core::config::{AccentColor, AppConfig, EngineKind};
use lamhah_core::lang::{detect_is_arabic, format_source_badge, resolve_languages, Lang};
use lamhah_core::translator::{translate, TranslateRequest, TranslationResult};
use overlay::{
    OverlayMode, OverlayWindow, SelectionPayload, WM_OVERLAY_OPEN_SETTINGS, WM_SELECTION_DONE,
};
use preview::PreviewWindow;
use screenshot::{PreviewPayload, ScreenshotBar, WM_SHOT_OPEN_PREVIEW};
use secret::decrypt_secret;
use settings_ui::{open_settings_window, WM_SETTINGS_SAVED};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tray::{
    TrayIcon, CMD_ABOUT, CMD_AUTOSTART, CMD_CAPTURE, CMD_CHECK_UPDATE, CMD_EXIT, CMD_SCREENSHOT,
    CMD_SETTINGS, WM_TRAY_ICON,
};
use util::{create_app_icon, get_config_path, to_wide};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CONTROL, VK_ESCAPE, VK_RETURN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, FindWindowW,
    GetMessageW, GetWindowLongPtrW, IsDialogMessageW, IsWindow, MessageBoxW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetWindowLongPtrW, TranslateMessage,
    GWLP_USERDATA, HICON, HMENU, IDYES, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_YESNO, MSG,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_HOTKEY, WM_KEYDOWN,
    WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
};
use winhttp::WinHttpClient;

const WM_TRANSLATION_READY: u32 = WM_APP + 60;
const WM_SHOW_WELCOME: u32 = WM_APP + 61;
const WM_UPDATE_CHECK_RESULT: u32 = WM_APP + 62;
const WM_UPDATE_INSTALL_DONE: u32 = WM_APP + 63;

struct UpdateCheckPayload {
    manual: bool,
    outcome: Result<Option<updater::ReleaseInfo>, String>,
}

struct UpdateInstallPayload {
    outcome: Result<(), String>,
}

enum WorkerKind {
    Translation {
        source_text: Option<String>,
        update_source_box: bool,
        engine_used: EngineKind,
        target_lang: Lang,
        outcome: Result<TranslationResult, String>,
    },
    QrCode {
        payload: String,
    },
}

struct WorkerResult {
    request_id: u64,
    kind: WorkerKind,
}

struct AppState {
    hwnd: HWND,
    taskbar_created_msg: u32,
    config_path: PathBuf,
    config: AppConfig,
    tray: Option<TrayIcon>,
    tray_icon_handle: HICON,
    hotkeys: HotkeyManager,
    overlay: OverlayWindow,
    card: TranslationCard,
    shot_bar: ScreenshotBar,
    preview: PreviewWindow,
    settings_hwnd: HWND,
    cache: Arc<Mutex<TranslationCache>>,
    req_counter: Arc<AtomicU64>,
    last_source_text: String,
    last_qr_payload: String,
    last_anchor_rect: RECT,
    last_target_lang: Lang,
    active_engine: EngineKind,
}

impl AppState {
    fn engine_label(kind: EngineKind) -> &'static str {
        match kind {
            EngineKind::FreeFast => "سريع",
            EngineKind::Gemini => "Gemini AI",
            EngineKind::OpenAiCompat => "AI",
        }
    }

    fn preferred_ai_engine(&self) -> Option<EngineKind> {
        if !self.config.gemini_api_key_enc.trim().is_empty() {
            Some(EngineKind::Gemini)
        } else if !self.config.openai_api_key_enc.trim().is_empty()
            || self.config.openai_base_url.contains("localhost")
            || self.config.openai_base_url.contains("127.0.0.1")
        {
            Some(EngineKind::OpenAiCompat)
        } else {
            None
        }
    }

    fn start_capture(&self, mode: OverlayMode) {
        if !self.overlay.is_visible() {
            self.card.hide();
            self.shot_bar.hide_and_clear();
            self.preview.hide_and_clear();
            self.overlay.show(mode, self.config.accent);
        } else if self.overlay.active_mode() != Some(mode) {
            self.overlay.switch_mode(mode);
        }
    }

    fn tray_tooltip(&self) -> String {
        format!(
            "لمحة — ترجمة ({}) | لقطة ({})",
            self.config.hotkey.display_string(),
            self.config.screenshot_hotkey.display_string()
        )
    }

    fn handle_selection(&mut self, sel: SelectionPayload) {
        self.last_anchor_rect = sel.rect;

        match sel.mode {
            OverlayMode::Screenshot => {
                // Prefer the exact frozen-frame crop captured when Screenshot mode froze the screen!
                let img_res = if let Some(frozen) = sel.frozen_crop {
                    Ok(frozen)
                } else {
                    let w = sel.rect.right - sel.rect.left;
                    let h = sel.rect.bottom - sel.rect.top;
                    capture::capture_rect_in_ram(sel.rect.left, sel.rect.top, w, h)
                };
                match img_res {
                    Ok(img) => {
                        self.card.hide();
                        self.shot_bar
                            .show(sel.rect, img, self.config.theme, self.config.accent);
                    }
                    Err(e) => {
                        self.card
                            .show_error_toast(sel.rect, self.config.theme, self.config.accent, &e);
                    }
                }
                return;
            }
            OverlayMode::Translate => {}
        }

        let req_id = self.req_counter.fetch_add(1, Ordering::SeqCst) + 1;
        self.active_engine = self.config.engine;
        let has_ai = self.config.has_ai_configured();
        let is_ai = self.active_engine != EngineKind::FreeFast;
        self.shot_bar.hide_and_clear();

        self.card.show_loading(
            sel.rect,
            self.config.theme,
            self.config.accent,
            Self::engine_label(self.active_engine),
            has_ai,
            is_ai,
        );

        let main_hwnd_raw = self.hwnd.0 as isize;
        let cfg = self.config.clone();
        let cache = Arc::clone(&self.cache);
        let engine = self.active_engine;
        let rect = sel.rect;

        std::thread::spawn(move || {
            let kind = run_capture_and_translate(rect, &cfg, engine, None, &cache);
            let payload = WorkerResult {
                request_id: req_id,
                kind,
            };
            unsafe {
                let _ = PostMessageW(
                    HWND(main_hwnd_raw as _),
                    WM_TRANSLATION_READY,
                    WPARAM(0),
                    LPARAM(Box::into_raw(Box::new(payload)) as isize),
                );
            }
        });
    }

    fn retranslate_last(
        &mut self,
        forced_target: Option<Lang>,
        engine: EngineKind,
        update_source_box: bool,
    ) {
        if self.last_source_text.trim().is_empty() {
            return;
        }
        let req_id = self.req_counter.fetch_add(1, Ordering::SeqCst) + 1;
        self.active_engine = engine;
        let (_, resolved_target) =
            resolve_languages(&self.last_source_text, self.config.target_mode, forced_target);
        self.last_target_lang = resolved_target;
        let has_ai = self.config.has_ai_configured();
        let is_ai = engine != EngineKind::FreeFast;
        let src_is_rtl = detect_is_arabic(&self.last_source_text);

        self.card.show_result(
            if update_source_box {
                Some(self.last_source_text.as_str())
            } else {
                None
            },
            src_is_rtl,
            update_source_box,
            "جاري تحديث الترجمة...",
            &format!("... → {}", resolved_target.badge()),
            Self::engine_label(engine),
            true,
            false,
            has_ai,
            is_ai,
        );

        let main_hwnd_raw = self.hwnd.0 as isize;
        let cfg = self.config.clone();
        let cache = Arc::clone(&self.cache);
        let text = self.last_source_text.clone();

        std::thread::spawn(move || {
            let outcome = translate_text_with_cache(&text, &cfg, engine, forced_target, &cache);
            let kind = match outcome {
                Ok((target_lang, res)) => WorkerKind::Translation {
                    source_text: Some(text),
                    update_source_box,
                    engine_used: engine,
                    target_lang,
                    outcome: Ok(res),
                },
                Err(err) => WorkerKind::Translation {
                    source_text: Some(text),
                    update_source_box,
                    engine_used: engine,
                    target_lang: resolved_target,
                    outcome: Err(err),
                },
            };
            let payload = WorkerResult {
                request_id: req_id,
                kind,
            };
            unsafe {
                let _ = PostMessageW(
                    HWND(main_hwnd_raw as _),
                    WM_TRANSLATION_READY,
                    WPARAM(0),
                    LPARAM(Box::into_raw(Box::new(payload)) as isize),
                );
            }
        });
    }

    fn handle_worker_result(&mut self, res: WorkerResult) {
        if res.request_id != self.req_counter.load(Ordering::SeqCst) {
            return; // Ignore stale result from an earlier selection
        }

        match res.kind {
            WorkerKind::QrCode { payload } => {
                self.last_qr_payload = payload.clone();
                self.last_source_text = payload.clone();
                let is_url = qr::is_safe_http_url(&payload);
                self.card.show_qr_result(&payload, is_url);
            }
            WorkerKind::Translation {
                source_text,
                update_source_box,
                engine_used,
                target_lang,
                outcome,
            } => {
                if let Some(src) = &source_text {
                    self.last_source_text = src.clone();
                }
                self.last_target_lang = target_lang;
                let has_ai = self.config.has_ai_configured();
                let is_ai = engine_used != EngineKind::FreeFast;
                let src_text_ref = source_text.as_deref();
                let src_is_rtl = src_text_ref.map(detect_is_arabic).unwrap_or(false);

                match outcome {
                    Ok(tr) => {
                        let src_badge = format_source_badge(&tr.detected_source_lang);
                        let lang_pill = format!("{src_badge} → {}", tr.target_lang.badge());
                        self.card.show_result(
                            src_text_ref,
                            src_is_rtl,
                            update_source_box,
                            &tr.translated_text,
                            &lang_pill,
                            &tr.provider_label,
                            tr.target_lang.is_rtl(),
                            false,
                            has_ai,
                            is_ai,
                        );
                    }
                    Err(err_msg) => {
                        self.card.show_result(
                            src_text_ref.or(Some("")),
                            src_is_rtl,
                            update_source_box,
                            &err_msg,
                            "تنبيه",
                            Self::engine_label(engine_used),
                            true,
                            true,
                            has_ai,
                            is_ai,
                        );
                    }
                }
            }
        }
    }

    fn apply_new_config(&mut self, new_cfg: AppConfig) {
        let accent_changed = new_cfg.accent != self.config.accent;
        self.config = new_cfg;
        self.active_engine = self.config.engine;
        let _ = self.config.save_to_path(&self.config_path);
        let _ = autostart::set_enabled(self.config.auto_start);

        if let Err(err) = self
            .hotkeys
            .apply_both(&self.config.hotkey, &self.config.screenshot_hotkey)
        {
            let msg = to_wide(&err);
            let title = to_wide("لمحة — تنبيه الاختصار");
            unsafe {
                MessageBoxW(
                    HWND::default(),
                    PCWSTR(msg.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    MB_OK | MB_ICONWARNING,
                );
            }
        }

        if accent_changed {
            let new_icon = create_app_icon(self.config.accent);
            if !new_icon.is_invalid() {
                if let Some(tray) = &self.tray {
                    tray.update_icon(new_icon);
                }
                let old_icon = self.tray_icon_handle;
                self.tray_icon_handle = new_icon;
                if !old_icon.0.is_null() {
                    unsafe {
                        let _ = DestroyIcon(old_icon);
                    }
                }
            }
        }

        if let Some(tray) = &self.tray {
            tray.update_tooltip(&self.tray_tooltip());
        }
        self.card.apply_theme(self.config.theme, self.config.accent);
    }
}

fn run_capture_and_translate(
    rect: RECT,
    cfg: &AppConfig,
    engine: EngineKind,
    forced_target: Option<Lang>,
    cache: &Arc<Mutex<TranslationCache>>,
) -> WorkerKind {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;

    // 1. Capture ONLY the selected rectangle directly into RAM (zero files, zero clipboard)
    let raw = match capture::capture_rect_in_ram(rect.left, rect.top, w, h) {
        Ok(img) => img,
        Err(e) => {
            return WorkerKind::Translation {
                source_text: None,
                update_source_box: true,
                engine_used: engine,
                target_lang: Lang::Arabic,
                outcome: Err(e),
            }
        }
    };

    // 1b. Automatic offline QR detection (0ms on wide text lines, ~4ms on square QRs)
    if let Some(qr_payload) = qr::try_decode_qr(&raw) {
        drop(raw);
        return WorkerKind::QrCode {
            payload: qr_payload,
        };
    }

    // 1c. True Multimodal Gemini Vision: when Gemini AI is selected, send the cropped PNG directly
    // from RAM so ANY language (Korean, Japanese, Chinese, handwriting, stylized fonts) is read
    // and translated accurately in one call without local Windows OCR limitations!
    if engine == EngineKind::Gemini {
        let gemini_key = decrypt_secret(&cfg.gemini_api_key_enc);
        if !gemini_key.trim().is_empty() {
            let png_res = screenshot::encode_bgra_to_png_bytes(&raw);
            drop(raw);
            let outcome = match png_res {
                Ok(png_bytes) => {
                    let b64 = secret::b64_encode(&png_bytes);
                    let client = WinHttpClient::new();
                    lamhah_core::translator::gemini::translate_image(
                        &client,
                        &b64,
                        cfg.target_mode,
                        forced_target,
                        &gemini_key,
                        &cfg.gemini_model,
                    )
                }
                Err(e) => Err(e),
            };
            return match outcome {
                Ok(vis) => WorkerKind::Translation {
                    source_text: Some(vis.source_text),
                    update_source_box: true,
                    engine_used: engine,
                    target_lang: vis.result.target_lang,
                    outcome: Ok(vis.result),
                },
                Err(err) => WorkerKind::Translation {
                    source_text: None,
                    update_source_box: true,
                    engine_used: engine,
                    target_lang: Lang::Arabic,
                    outcome: Err(err),
                },
            };
        }
    }

    // 2. Smart RAM preprocessing (dark-mode inversion + bicubic upscale + 20px margin)
    let prepared = capture::preprocess_for_ocr(raw);

    // 3. Local Windows OCR in RAM (Dual-Pass EN/AR auto-detection + smart reflow + video isolation)
    let ocr_out = match ocr::recognize_in_ram(&prepared, cfg.smart_reflow) {
        Ok(o) => o,
        Err(e) => {
            drop(prepared);
            return WorkerKind::Translation {
                source_text: None,
                update_source_box: true,
                engine_used: engine,
                target_lang: Lang::Arabic,
                outcome: Err(e),
            };
        }
    };

    // Explicitly drop & wipe pixel buffer from RAM right after OCR completes
    drop(prepared);

    let text = ocr_out.text;
    match translate_text_with_cache(&text, cfg, engine, forced_target, cache) {
        Ok((target_lang, res)) => WorkerKind::Translation {
            source_text: Some(text),
            update_source_box: true,
            engine_used: engine,
            target_lang,
            outcome: Ok(res),
        },
        Err(err) => {
            let (_, target_lang) = resolve_languages(&text, cfg.target_mode, forced_target);
            WorkerKind::Translation {
                source_text: Some(text),
                update_source_box: true,
                engine_used: engine,
                target_lang,
                outcome: Err(err),
            }
        }
    }
}

fn translate_text_with_cache(
    text: &str,
    cfg: &AppConfig,
    engine: EngineKind,
    forced_target: Option<Lang>,
    cache: &Arc<Mutex<TranslationCache>>,
) -> Result<(Lang, TranslationResult), String> {
    let (source_hint, target_lang) = resolve_languages(text, cfg.target_mode, forced_target);
    let engine_tag = match engine {
        EngineKind::FreeFast => "free",
        EngineKind::Gemini => "gemini",
        EngineKind::OpenAiCompat => "openai",
    };

    if let Ok(mut guard) = cache.lock() {
        if let Some(hit) = guard.get(text, target_lang.code(), engine_tag) {
            return Ok((target_lang, hit));
        }
    }

    let gemini_key = if engine == EngineKind::Gemini {
        decrypt_secret(&cfg.gemini_api_key_enc)
    } else {
        String::new()
    };
    let openai_key = if engine == EngineKind::OpenAiCompat {
        decrypt_secret(&cfg.openai_api_key_enc)
    } else {
        String::new()
    };

    let client = WinHttpClient::new();
    let req = TranslateRequest {
        text,
        source_hint,
        target_lang,
        engine,
        gemini_api_key: &gemini_key,
        gemini_model: &cfg.gemini_model,
        openai_api_key: &openai_key,
        openai_base_url: &cfg.openai_base_url,
        openai_model: &cfg.openai_model,
    };

    let res = translate(&client, &req)?;

    if let Ok(mut guard) = cache.lock() {
        guard.insert(text, target_lang.code(), engine_tag, res.clone());
    }

    Ok((target_lang, res))
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;

    match msg {
        WM_HOTKEY => {
            if !ptr.is_null() {
                match wparam.0 as i32 {
                    HOTKEY_TRANSLATE_ID => {
                        (*ptr).start_capture(OverlayMode::Translate);
                        return LRESULT(0);
                    }
                    HOTKEY_SCREENSHOT_ID => {
                        (*ptr).start_capture(OverlayMode::Screenshot);
                        return LRESULT(0);
                    }
                    _ => {}
                }
            }
        }
        WM_TRIGGER_CAPTURE => {
            if !ptr.is_null() {
                (*ptr).start_capture(OverlayMode::Translate);
                return LRESULT(0);
            }
        }
        WM_TRAY_ICON => {
            if !ptr.is_null() {
                let ev = (lparam.0 & 0xFFFF) as u32;
                let st = &*ptr;
                if ev == WM_LBUTTONUP {
                    st.start_capture(OverlayMode::Translate);
                } else if ev == WM_RBUTTONUP {
                    tray::show_context_menu(
                        hwnd,
                        &st.config.hotkey.display_string(),
                        &st.config.screenshot_hotkey.display_string(),
                        st.config.auto_start,
                    );
                }
            }
            return LRESULT(0);
        }
        WM_COMMAND => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                match wparam.0 & 0xFFFF {
                    CMD_CAPTURE => st.start_capture(OverlayMode::Translate),
                    CMD_SCREENSHOT => st.start_capture(OverlayMode::Screenshot),
                    CMD_SETTINGS => {
                        let ocr_langs = ocr::list_installed_ocr_languages();
                        open_settings_window(
                            hwnd,
                            st.tray_icon_handle,
                            &st.config,
                            &ocr_langs,
                            &mut st.settings_hwnd,
                        );
                    }
                    CMD_AUTOSTART => {
                        st.config.auto_start = !st.config.auto_start;
                        let _ = autostart::set_enabled(st.config.auto_start);
                        let _ = st.config.save_to_path(&st.config_path);
                    }
                    CMD_CHECK_UPDATE => {
                        spawn_update_check(hwnd, true);
                    }
                    CMD_ABOUT => {
                        let langs = ocr::list_installed_ocr_languages();
                        let langs_txt = if langs.is_empty() {
                            "غير مثبّتة".to_string()
                        } else {
                            langs.join(" ، ")
                        };
                        let hk = st.config.hotkey.display_string();
                        let shot_hk = st.config.screenshot_hotkey.display_string();
                        let ver = updater::CURRENT_VERSION;
                        let body = format!(
                            "لمحة — Lamhah v{ver}\n\
                             أداة خفيفة للترجمة الفورية، قراءة QR، ولقطات الشاشة.\n\n\
                             • اختصار الترجمة و QR: {hk}\n\
                             • اختصار لقط الشاشة: {shot_hk}\n\
                             • لغات القراءة بجهازك: {langs_txt}\n\
                             • الخصوصية: قراءة الشاشة تتم في الرام فقط دون حفظ أي صور.\n\
                             • الترخيص: MIT — Copyright © 2026 Lamhah"
                        );
                        let msg_w = to_wide(&body);
                        let cap_w = to_wide(&format!("حول لمحة — Lamhah v{ver}"));
                        MessageBoxW(
                            HWND::default(),
                            PCWSTR(msg_w.as_ptr()),
                            PCWSTR(cap_w.as_ptr()),
                            MB_OK | MB_ICONINFORMATION,
                        );
                    }
                    CMD_EXIT => {
                        PostQuitMessage(0);
                    }
                    _ => {}
                }
            }
            return LRESULT(0);
        }
        WM_SELECTION_DONE => {
            if !ptr.is_null() && lparam.0 != 0 {
                let sel = *Box::from_raw(lparam.0 as *mut SelectionPayload);
                (*ptr).handle_selection(sel);
            }
            return LRESULT(0);
        }
        WM_OVERLAY_OPEN_SETTINGS => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                let ocr_langs = ocr::list_installed_ocr_languages();
                open_settings_window(
                    hwnd,
                    st.tray_icon_handle,
                    &st.config,
                    &ocr_langs,
                    &mut st.settings_hwnd,
                );
            }
            return LRESULT(0);
        }
        WM_SHOT_OPEN_PREVIEW => {
            if !ptr.is_null() && lparam.0 != 0 {
                let payload = *Box::from_raw(lparam.0 as *mut PreviewPayload);
                let st = &*ptr;
                st.preview
                    .show(payload.anchor, payload.image, st.config.theme, st.config.accent);
            }
            return LRESULT(0);
        }
        WM_TRANSLATION_READY => {
            if !ptr.is_null() && lparam.0 != 0 {
                let res = *Box::from_raw(lparam.0 as *mut WorkerResult);
                (*ptr).handle_worker_result(res);
            }
            return LRESULT(0);
        }
        WM_CARD_ACTION => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                match wparam.0 {
                    CARD_ACTION_SWAP_LANG => {
                        let next_target = st.last_target_lang.flipped_target();
                        let eng = st.active_engine;
                        st.retranslate_last(Some(next_target), eng, false);
                    }
                    CARD_ACTION_TOGGLE_AI => {
                        let next_engine = if st.active_engine == EngineKind::FreeFast {
                            st.preferred_ai_engine().unwrap_or(EngineKind::FreeFast)
                        } else {
                            EngineKind::FreeFast
                        };
                        let target = st.last_target_lang;
                        st.retranslate_last(Some(target), next_engine, false);
                    }
                    CARD_ACTION_START_CAPTURE => {
                        st.start_capture(OverlayMode::Translate);
                    }
                    CARD_ACTION_OPEN_SETTINGS => {
                        st.card.hide();
                        let ocr_langs = ocr::list_installed_ocr_languages();
                        open_settings_window(
                            hwnd,
                            st.tray_icon_handle,
                            &st.config,
                            &ocr_langs,
                            &mut st.settings_hwnd,
                        );
                    }
                    CARD_ACTION_OPEN_QR_URL => {
                        if qr::open_safe_url(&st.last_qr_payload) {
                            st.card.hide();
                        }
                    }
                    _ => {}
                }
            }
            return LRESULT(0);
        }
        WM_CARD_SOURCE_EDITED => {
            if !ptr.is_null() && lparam.0 != 0 {
                let edited_text = *Box::from_raw(lparam.0 as *mut String);
                let st = &mut *ptr;
                st.last_source_text = edited_text;
                let eng = st.active_engine;
                st.retranslate_last(None, eng, false);
            }
            return LRESULT(0);
        }
        WM_SHOW_WELCOME => {
            if !ptr.is_null() {
                let st = &*ptr;
                st.card.show_welcome(
                    &st.config.hotkey.display_string(),
                    &st.config.screenshot_hotkey.display_string(),
                    st.config.theme,
                    st.config.accent,
                );
            }
            return LRESULT(0);
        }
        WM_SETTINGS_SAVED => {
            if !ptr.is_null() && lparam.0 != 0 {
                let new_cfg = *Box::from_raw(lparam.0 as *mut AppConfig);
                (*ptr).apply_new_config(new_cfg);
            }
            return LRESULT(0);
        }
        WM_UPDATE_CHECK_RESULT => {
            if !ptr.is_null() && lparam.0 != 0 {
                let payload = *Box::from_raw(lparam.0 as *mut UpdateCheckPayload);
                let st = &*ptr;
                match payload.outcome {
                    Ok(Some(info)) => {
                        let body = format!(
                            "يتوفر تحديث جديد لتطبيق لمحة (v{})!\n\
                             إصدارك الحالي: v{}\n\n\
                             هل تريد تحميل التحديث وتثبيته الآن؟\n\
                             (سيتم حفظ جميع إعداداتك وإعادة تشغيل لمحة تلقائياً)",
                            info.version,
                            updater::CURRENT_VERSION
                        );
                        let msg_w = to_wide(&body);
                        let cap_w = to_wide("تحديث جديد — لمحة");
                        let answer = MessageBoxW(
                            HWND::default(),
                            PCWSTR(msg_w.as_ptr()),
                            PCWSTR(cap_w.as_ptr()),
                            MB_YESNO | MB_ICONINFORMATION,
                        );
                        if answer == IDYES {
                            if let Some(t) = &st.tray {
                                t.show_balloon(
                                    "جاري تحديث لمحة...",
                                    &format!("يتم الآن تحميل الإصدار v{} والتحقق من سلامته.", info.version),
                                );
                            }
                            let hwnd_raw = hwnd.0 as isize;
                            std::thread::spawn(move || {
                                let outcome = updater::download_and_launch_installer(&info);
                                let res = UpdateInstallPayload { outcome };
                                let _ = PostMessageW(
                                    HWND(hwnd_raw as _),
                                    WM_UPDATE_INSTALL_DONE,
                                    WPARAM(0),
                                    LPARAM(Box::into_raw(Box::new(res)) as isize),
                                );
                            });
                        }
                    }
                    Ok(None) => {
                        if payload.manual {
                            let body = format!(
                                "أنت تستخدم أحدث إصدار من لمحة (v{}).",
                                updater::CURRENT_VERSION
                            );
                            let msg_w = to_wide(&body);
                            let cap_w = to_wide("التحقق من التحديثات — لمحة");
                            MessageBoxW(
                                HWND::default(),
                                PCWSTR(msg_w.as_ptr()),
                                PCWSTR(cap_w.as_ptr()),
                                MB_OK | MB_ICONINFORMATION,
                            );
                        }
                    }
                    Err(err) => {
                        if payload.manual {
                            let msg_w = to_wide(&err);
                            let cap_w = to_wide("تعذر التحقق من التحديثات — لمحة");
                            MessageBoxW(
                                HWND::default(),
                                PCWSTR(msg_w.as_ptr()),
                                PCWSTR(cap_w.as_ptr()),
                                MB_OK | MB_ICONWARNING,
                            );
                        }
                    }
                }
            }
            return LRESULT(0);
        }
        WM_UPDATE_INSTALL_DONE => {
            if lparam.0 != 0 {
                let payload = *Box::from_raw(lparam.0 as *mut UpdateInstallPayload);
                match payload.outcome {
                    Ok(()) => {
                        // Installer launched cleanly; exit so Inno Setup replaces lamhah.exe smoothly
                        PostQuitMessage(0);
                    }
                    Err(err) => {
                        let msg_w = to_wide(&err);
                        let cap_w = to_wide("تعذر إتمام التحديث — لمحة");
                        MessageBoxW(
                            HWND::default(),
                            PCWSTR(msg_w.as_ptr()),
                            PCWSTR(cap_w.as_ptr()),
                            MB_OK | MB_ICONWARNING,
                        );
                    }
                }
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {
            if !ptr.is_null() {
                let st = &*ptr;
                if st.taskbar_created_msg != 0 && msg == st.taskbar_created_msg {
                    if let Some(tray) = &st.tray {
                        tray.readd(st.tray_icon_handle, &st.tray_tooltip());
                    }
                    return LRESULT(0);
                }
            }
        }
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn run_self_test() -> i32 {
    println!("=== Lamhah Live Integration Self-Test ===");

    // 0. Test custom icon generation & System Tray NIM_ADD/NIM_DELETE on this Windows host
    let icon = create_app_icon(AccentColor::Sky);
    assert!(!icon.is_invalid(), "create_app_icon returned invalid HICON");
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let cls = to_wide("LamhahSelfTestTray");
        unsafe extern "system" fn selftest_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            DefWindowProcW(h, m, w, l)
        }
        let wc = WNDCLASSW {
            lpfnWndProc: Some(selftest_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let tmp_hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls.as_ptr()),
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            HMENU::default(),
            hinst,
            None,
        )
        .expect("Failed creating temp tray test window");
        let tray = TrayIcon::add(tmp_hwnd, icon, "Lamhah SelfTest")
            .expect("Shell_NotifyIconW(NIM_ADD) failed!");
        drop(tray);

        // 0b. Test dual global hotkey registration (Translate + Screenshot) & duplicate rejection
        {
            let mut hk_mgr = HotkeyManager::new(tmp_hwnd);
            let mut tr_hk = lamhah_core::config::HotkeyConfig::default();
            tr_hk.modifiers = 0x0002 | 0x0001 | 0x0004; // Ctrl+Alt+Shift+F11 (safe test slot)
            tr_hk.vk = 0x7A;
            let mut sh_hk = lamhah_core::config::HotkeyConfig::default_screenshot();
            sh_hk.modifiers = 0x0002 | 0x0001 | 0x0004; // Ctrl+Alt+Shift+F12 (safe test slot)
            sh_hk.vk = 0x7B;

            assert!(
                hk_mgr.apply_both(&tr_hk, &tr_hk).is_err(),
                "Duplicate translate & screenshot hotkeys should be rejected"
            );
            hk_mgr
                .apply_both(&tr_hk, &sh_hk)
                .expect("Dual Win32 RegisterHotKey (Translate + Screenshot) failed!");
            hk_mgr.unregister();
        }
        println!("[PASS] Dual Win32 RegisterHotKey (Translate + Screenshot) & duplicate-combo guard");

        let _ = DestroyWindow(tmp_hwnd);
        let _ = DestroyIcon(icon);
    }
    println!("[PASS] Custom ARGB icon & System Tray NIM_ADD/NIM_DELETE");

    // 1. Test DPAPI secret roundtrip
    let sample_secret = "AIzaSyTestKey_Lamhah_12345";
    let enc = secret::encrypt_secret(sample_secret);
    let dec = secret::decrypt_secret(&enc);
    assert_eq!(dec, sample_secret, "DPAPI encrypt/decrypt failed");
    println!("[PASS] Windows DPAPI secret encryption roundtrip");

    // 2. Test WinRT OCR on synthetic rendered English and Arabic bitmaps in RAM!
    let test_en = render_test_text_bitmap("Hello world from Lamhah instant translator", false);
    let prep_en = capture::preprocess_for_ocr(test_en);
    let ocr_en = ocr::recognize_in_ram(&prep_en, true).expect("English WinRT OCR failed");
    println!("[PASS] WinRT OCR (EN): {:?} (engine: {})", ocr_en.text, ocr_en.used_language);
    assert!(
        ocr_en.text.to_ascii_lowercase().contains("hello")
            || ocr_en.text.to_ascii_lowercase().contains("translator"),
        "Unexpected EN OCR output: {}",
        ocr_en.text
    );

    let test_ar = render_test_text_bitmap("مرحبا بكم في برنامج لمحة", true);
    let prep_ar = capture::preprocess_for_ocr(test_ar);
    let ocr_ar = ocr::recognize_in_ram(&prep_ar, true).expect("Arabic WinRT OCR failed");
    println!("[PASS] WinRT OCR (AR): {:?} (engine: {})", ocr_ar.text, ocr_ar.used_language);
    assert_eq!(
        ocr_ar.text.trim(),
        "مرحبا بكم في برنامج لمحة",
        "Arabic word order mismatch!"
    );

    // 3. Test live WinHTTP translation (EN -> AR and AR -> EN)
    let client = WinHttpClient::new();
    let t0 = std::time::Instant::now();
    let req = TranslateRequest {
        text: "Fast and lightweight screen translator",
        source_hint: Lang::Auto,
        target_lang: Lang::Arabic,
        engine: EngineKind::FreeFast,
        gemini_api_key: "",
        gemini_model: "",
        openai_api_key: "",
        openai_base_url: "",
        openai_model: "",
    };
    let tr = translate(&client, &req).expect("Live WinHTTP EN->AR translation failed");
    let ms = t0.elapsed().as_millis();
    println!(
        "[PASS] Live WinHTTP EN->AR ({}ms): {} (src={})",
        ms, tr.translated_text, tr.detected_source_lang
    );
    assert!(lamhah_core::lang::detect_is_arabic(&tr.translated_text));

    let t1 = std::time::Instant::now();
    let req_ar = TranslateRequest {
        text: &ocr_ar.text,
        source_hint: Lang::Arabic,
        target_lang: Lang::English,
        engine: EngineKind::FreeFast,
        gemini_api_key: "",
        gemini_model: "",
        openai_api_key: "",
        openai_base_url: "",
        openai_model: "",
    };
    let tr_en = translate(&client, &req_ar).expect("Live WinHTTP AR->EN translation failed");
    let ms2 = t1.elapsed().as_millis();
    println!(
        "[PASS] Live WinHTTP AR->EN ({}ms): {} (src={})",
        ms2, tr_en.translated_text, tr_en.detected_source_lang
    );
    assert!(!lamhah_core::lang::detect_is_arabic(&tr_en.translated_text));

    // 4. Test QR URL security validator + real WIC lossless PNG save + CF_DIB clipboard copy
    assert!(qr::is_safe_http_url("https://example.com/path?q=1"));
    assert!(qr::is_safe_http_url("http://example.org"));
    assert!(!qr::is_safe_http_url("file:///C:/Windows/system32/cmd.exe"));
    assert!(!qr::is_safe_http_url("javascript:alert(1)"));
    assert!(!qr::is_safe_http_url("https://evil.com/x\nnewline"));
    println!("[PASS] QR URL security filter (allows http/https only)");

    let sample_shot = render_test_text_bitmap("Lamhah Screenshot PNG Test", false);
    let tmp_png = std::env::temp_dir().join("lamhah_selftest_shot.png");
    screenshot::save_bgra_as_png(&sample_shot, &tmp_png).expect("WIC PNG save failed");
    let png_bytes = std::fs::read(&tmp_png).expect("Failed reading saved PNG");
    let _ = std::fs::remove_file(&tmp_png);
    assert!(
        png_bytes.len() > 100 && &png_bytes[..8] == b"\x89PNG\r\n\x1a\n",
        "Saved PNG signature invalid!"
    );
    let png_mem = screenshot::encode_bgra_to_png_bytes(&sample_shot)
        .expect("In-RAM WIC PNG encode failed");
    assert!(
        png_mem.len() > 100 && &png_mem[..8] == b"\x89PNG\r\n\x1a\n",
        "In-RAM PNG signature invalid!"
    );
    assert!(
        screenshot::copy_image_to_clipboard(HWND::default(), &sample_shot),
        "CF_DIB clipboard copy failed"
    );
    println!(
        "[PASS] Native Windows WIC PNG save ({} bytes), in-RAM PNG ({} bytes) & CF_DIB clipboard copy",
        png_bytes.len(),
        png_mem.len()
    );

    // 5. Test real QR code decoding (normal light + inverted dark-mode QR!)
    let qr_img = build_test_qr_image(false);
    let qr_decoded = qr::try_decode_qr(&qr_img).expect("Normal QR decode failed!");
    assert_eq!(qr_decoded, "HELLO", "Unexpected normal QR decode");
    let qr_dark = build_test_qr_image(true);
    let qr_dark_decoded = qr::try_decode_qr(&qr_dark).expect("Inverted dark-mode QR decode failed!");
    assert_eq!(qr_dark_decoded, "HELLO", "Unexpected dark-mode QR decode");
    println!("[PASS] Offline QR decode (light & dark-mode inverted): {:?}", qr_decoded);

    // 6. Test Screenshot Preview Editing Primitives (Pen, Rect, Mosaic Blur, Crop, 50%/200% Scale + WIC PNG)
    {
        let mut edit_img = preview::clone_image(&sample_shot);
        preview::draw_pen_segment(&mut edit_img, 10, 10, 120, 40, 3, [68, 68, 239]);
        preview::draw_rect_outline(&mut edit_img, 20, 15, 200, 75, 3, [68, 68, 239]);
        // Verify crimson pixel was drawn on the rect outline
        let r_idx = (15 * edit_img.width as usize + 20) * 4;
        assert_eq!(edit_img.pixels[r_idx + 2], 239, "Rect outline draw failed");

        preview::apply_mosaic_blur(&mut edit_img, 25, 20, 180, 70, 10);
        let cropped = preview::crop_image(&edit_img, 10, 10, 210, 80).expect("Crop failed");
        assert_eq!(cropped.width, 200);
        assert_eq!(cropped.height, 70);

        let scaled_200 = preview::scale_image_export(&cropped, 200);
        assert_eq!(scaled_200.width, 400);
        assert_eq!(scaled_200.height, 140);

        let scaled_50 = preview::scale_image_export(&cropped, 50);
        assert_eq!(scaled_50.width, 100);
        assert_eq!(scaled_50.height, 35);

        let tmp_edited = std::env::temp_dir().join("lamhah_selftest_edited.png");
        screenshot::save_bgra_as_png(&scaled_200, &tmp_edited).expect("Edited PNG save failed");
        let eb = std::fs::read(&tmp_edited).expect("Failed reading edited PNG");
        let _ = std::fs::remove_file(&tmp_edited);
        assert!(eb.len() > 100 && &eb[..8] == b"\x89PNG\r\n\x1a\n");
        println!(
            "[PASS] Preview micro-editor ops (pen, rect, mosaic blur, crop, 50%/200% scale, PNG {} bytes)",
            eb.len()
        );
    }

    // 7. Test Updater semver comparison, trusted GitHub URL policy, SHA-256 (FIPS 180-4), and SHA256SUMS lookup
    {
        assert!(updater::is_newer_version("v1.0.1", "1.0.0"));
        assert!(updater::is_newer_version("v1.1.0", "1.0.9"));
        assert!(updater::is_newer_version("2.0.0", "1.9.9"));
        assert!(!updater::is_newer_version("v1.0.0", "1.0.0"));
        assert!(!updater::is_newer_version("v0.9.9", "1.0.0"));

        assert!(updater::is_trusted_github_https_url(
            "https://github.com/user/lamhah/releases/download/v1.0.1/Lamhah-v1.0.1-win64-setup.exe"
        ));
        assert!(!updater::is_trusted_github_https_url("http://github.com/user/lamhah"));
        assert!(!updater::is_trusted_github_https_url("https://evil.example.com/setup.exe"));

        // Standard NIST SHA-256 vectors: "" and "abc"
        assert_eq!(
            updater::sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            updater::sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let sample_sums =
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  Lamhah-v1.0.1-win64-setup.exe\r\n";
        assert_eq!(
            updater::find_expected_sha256(sample_sums, "Lamhah-v1.0.1-win64-setup.exe").as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        println!("[PASS] Updater semver, trusted GitHub URL filter, and FIPS 180-4 SHA-256 verification");
    }

    println!("=== ALL SELF-TESTS PASSED ===");
    0
}

/// Builds a valid Version-1 (21x21) QR code encoding "HELLO" (EC Level M, Mask 0) in RAM.
fn build_test_qr_image(inverted: bool) -> capture::BgraImage {
    // Standard 21x21 Version-1-M QR for "HELLO" (verified ISO/IEC 18004 matrix)
    const ROWS: [&str; 21] = [
        "#######....#..#######",
        "#.....#...#.#.#.....#",
        "#.###.#.##....#.###.#",
        "#.###.#.#.#.#.#.###.#",
        "#.###.#.##..#.#.###.#",
        "#.....#.####..#.....#",
        "#######.#.#.#.#######",
        "........##...........",
        "#.#####...##..#####..",
        ".##.##.#.######..##..",
        "..#####.#...#.##.###.",
        ".##.#....######..##..",
        ".#.######...#..#..#.#",
        "........#.#.#..#.#...",
        "#######..###.#..#.##.",
        "#.....#.#.#....#####.",
        "#.###.#.##.#.#..#.##.",
        "#.###.#.##.#####.#...",
        "#.###.#.##..#.##..#..",
        "#.....#..######.###..",
        "#######.##..#...#.##.",
    ];
    let scale = 6usize;
    let pad = 4usize;
    let dim = (21 + pad * 2) * scale;
    let bg = if inverted { 16u8 } else { 255u8 };
    let fg = if inverted { 245u8 } else { 0u8 };
    let mut pixels = vec![bg; dim * dim * 4];
    for px in pixels.chunks_exact_mut(4) {
        px[3] = 255;
    }
    for (r, row) in ROWS.iter().enumerate() {
        for (c, ch) in row.bytes().enumerate() {
            if ch == b'#' {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let y = (r + pad) * scale + dy;
                        let x = (c + pad) * scale + dx;
                        let i = (y * dim + x) * 4;
                        pixels[i] = fg;
                        pixels[i + 1] = fg;
                        pixels[i + 2] = fg;
                        pixels[i + 3] = 255;
                    }
                }
            }
        }
    }
    capture::BgraImage {
        width: dim as u32,
        height: dim as u32,
        pixels,
    }
}

fn render_test_text_bitmap(text: &str, rtl: bool) -> capture::BgraImage {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW,
        SelectObject, SetBkMode, SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS,
        DT_CENTER, DT_RTLREADING, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, OUT_DEFAULT_PRECIS,
        TRANSPARENT,
    };

    let w = 640i32;
    let h = 96i32;
    unsafe {
        let hdc = CreateCompatibleDC(None);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbm = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        let old_bm = SelectObject(hdc, hbm);

        let len = (w * h * 4) as usize;
        let raw = std::slice::from_raw_parts_mut(bits as *mut u8, len);
        raw.fill(255); // Clean white background

        let face = to_wide("Segoe UI");
        let font = CreateFontW(
            -32,
            0,
            0,
            0,
            500,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            PCWSTR(face.as_ptr()),
        );
        let old_font = SelectObject(hdc, font);
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(0x00_11_11_11));

        let mut rc = RECT {
            left: 16,
            top: 0,
            right: w - 16,
            bottom: h,
        };
        let mut wide = to_wide(text);
        let wlen = wide.len().saturating_sub(1);
        let mut flags = DT_CENTER | DT_VCENTER | DT_SINGLELINE;
        if rtl {
            flags |= DT_RTLREADING;
        }
        let _ = DrawTextW(hdc, &mut wide[..wlen], &mut rc, flags);

        let mut pixels = vec![0u8; len];
        pixels.copy_from_slice(raw);
        for chunk in pixels.chunks_exact_mut(4) {
            chunk[3] = 255;
        }

        let _ = SelectObject(hdc, old_font);
        let _ = DeleteObject(font);
        let _ = SelectObject(hdc, old_bm);
        let _ = DeleteObject(hbm);
        let _ = DeleteDC(hdc);

        capture::BgraImage {
            width: w as u32,
            height: h as u32,
            pixels,
        }
    }
}

fn spawn_update_check(hwnd: HWND, manual: bool) {
    let hwnd_raw = hwnd.0 as isize;
    std::thread::spawn(move || {
        let outcome = match updater::github_repo() {
            Some(repo) => updater::check_latest_release(repo),
            None => {
                if manual {
                    Err(
                        "التحديث التلقائي يُفعَّل تلقائياً في النسخ المبنية عبر GitHub Releases."
                            .to_string(),
                    )
                } else {
                    Ok(None)
                }
            }
        };
        let payload = UpdateCheckPayload { manual, outcome };
        unsafe {
            let _ = PostMessageW(
                HWND(hwnd_raw as _),
                WM_UPDATE_CHECK_RESULT,
                WPARAM(0),
                LPARAM(Box::into_raw(Box::new(payload)) as isize),
            );
        }
    });
}

fn install_crash_logger() {
    std::panic::set_hook(Box::new(|info| {
        let log_path = get_config_path()
            .parent()
            .map(|p| p.join("lamhah.log"))
            .unwrap_or_else(|| PathBuf::from("lamhah.log"));
        if let Some(parent) = log_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let msg = format!("[Lamhah v{}] panic: {info}\n", updater::CURRENT_VERSION);
        let _ = std::fs::write(&log_path, msg);
    }));
}

fn main() {
    install_crash_logger();

    // Debug-only QA & raw BGRA crop verifiers (0 bytes in release binary)
    #[cfg(debug_assertions)]
    {
        let args: Vec<String> = std::env::args().collect();
        if args.iter().any(|a| a == "--qa-bench") {
            std::process::exit(qa_bench::qa_bench::run());
        }
        if args.len() == 5 && args[1] == "--test-raw" {
            let w: u32 = args[2].parse().unwrap();
            let h: u32 = args[3].parse().unwrap();
            let pixels = std::fs::read(&args[4]).unwrap();
            let img = capture::BgraImage { width: w, height: h, pixels };
            let prep = capture::preprocess_for_ocr(img);
            let t0 = std::time::Instant::now();
            let res = ocr::recognize_in_ram(&prep, true);
            println!("Full pipeline ({}ms): {:?}", t0.elapsed().as_millis(), res);
            if let Some(iso) = capture::isolate_bright_outlined_text(&prep) {
                let t1 = std::time::Instant::now();
                let res_iso = ocr::recognize_in_ram(&iso, true);
                println!("Isolated-only ({}ms): {:?}", t1.elapsed().as_millis(), res_iso);
            }
            if let Ok(out) = res {
                let client = WinHttpClient::new();
                let req = TranslateRequest {
                    text: &out.text,
                    source_hint: Lang::Auto,
                    target_lang: Lang::Arabic,
                    engine: EngineKind::FreeFast,
                    gemini_api_key: "",
                    gemini_model: "",
                    openai_api_key: "",
                    openai_base_url: "",
                    openai_model: "",
                };
                println!("Translation: {:?}", translate(&client, &req));
            }
            return;
        }
    }

    // Allow running live Windows OCR + DPAPI + WinHTTP integration test via `--self-test`
    if std::env::args().any(|a| a == "--self-test") {
        std::process::exit(run_self_test());
    }

    let silent_start = std::env::args().any(|a| a == "--silent");

    unsafe {
        // Critical: Enable Per-Monitor DPI v2 and modern Windows 10/11 visual styles (ComCtl32 v6)
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);

        // Single-instance guard: if already running, wake the existing instance to show its welcome card!
        let mutex_name = to_wide("Local\\Lamhah_SingleInstance_v1");
        let mutex = CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr())).ok();
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let class_name = to_wide("LamhahMainClass");
            if let Ok(existing) = FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) {
                if !existing.is_invalid() {
                    let _ = PostMessageW(existing, WM_SHOW_WELCOME, WPARAM(0), LPARAM(0));
                }
            }
            if let Some(m) = mutex {
                let _ = CloseHandle(m);
            }
            return;
        }

        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let class_name = to_wide("LamhahMainClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(main_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            HMENU::default(),
            hinst,
            None,
        ) else {
            return;
        };

        let tb_msg_name = to_wide("TaskbarCreated");
        let taskbar_created_msg = RegisterWindowMessageW(PCWSTR(tb_msg_name.as_ptr()));

        let config_path = get_config_path();
        let mut config = AppConfig::load_from_path(&config_path);
        // Sync autostart toggle with actual Windows Registry state
        config.auto_start = autostart::is_enabled();

        let tray_icon_handle = create_app_icon(config.accent);
        let hk_str = config.hotkey.display_string();
        let shot_hk_str = config.screenshot_hotkey.display_string();
        let tip = format!("لمحة — ترجمة ({hk_str}) | لقطة ({shot_hk_str})");
        let tray = TrayIcon::add(hwnd, tray_icon_handle, &tip).ok();

        let mut hotkeys = HotkeyManager::new(hwnd);
        if hotkeys.apply_translate(&config.hotkey).is_err() {
            // Graceful automatic fallback if user's PC already reserved Alt+Q
            let fallbacks = [
                (0x0001 | 0x0004, 0x51), // Alt + Shift + Q
                (0x0002 | 0x0001, 0x51), // Ctrl + Alt + Q
                (0x0001 | 0x0004, 0x54), // Alt + Shift + T
            ];
            let mut recovered = false;
            for (mods, vk) in fallbacks {
                let mut candidate = config.hotkey.clone();
                candidate.modifiers = mods;
                candidate.vk = vk;
                if !candidate.same_key_combo(&config.screenshot_hotkey)
                    && hotkeys.apply_translate(&candidate).is_ok()
                {
                    config.hotkey = candidate;
                    recovered = true;
                    break;
                }
            }
            if !recovered {
                let err = format!(
                    "تعذر تسجيل اختصار الترجمة ({}) — يمكنك اختيار اختصار آخر من الإعدادات.",
                    config.hotkey.display_string()
                );
                let msg = to_wide(&err);
                let title = to_wide("لمحة — تنبيه الاختصار");
                MessageBoxW(
                    HWND::default(),
                    PCWSTR(msg.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    MB_OK | MB_ICONWARNING,
                );
            }
        }

        if config.screenshot_hotkey.same_key_combo(&config.hotkey)
            || hotkeys.apply_screenshot(&config.screenshot_hotkey).is_err()
        {
            // Graceful automatic fallback if user's PC already reserved Alt+S
            let shot_fallbacks = [
                (0x0001 | 0x0004, 0x53), // Alt + Shift + S
                (0x0002 | 0x0001, 0x53), // Ctrl + Alt + S
                (0x0001, 0x41),          // Alt + A
            ];
            let mut recovered = false;
            for (mods, vk) in shot_fallbacks {
                let mut candidate = config.screenshot_hotkey.clone();
                candidate.modifiers = mods;
                candidate.vk = vk;
                if !candidate.same_key_combo(&config.hotkey)
                    && hotkeys.apply_screenshot(&candidate).is_ok()
                {
                    config.screenshot_hotkey = candidate;
                    recovered = true;
                    break;
                }
            }
            if !recovered {
                let err = format!(
                    "تعذر تسجيل اختصار لقط الشاشة ({}) — يمكنك اختيار اختصار آخر من الإعدادات.",
                    config.screenshot_hotkey.display_string()
                );
                let msg = to_wide(&err);
                let title = to_wide("لمحة — تنبيه الاختصار");
                MessageBoxW(
                    HWND::default(),
                    PCWSTR(msg.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    MB_OK | MB_ICONWARNING,
                );
            }
        }

        let hk_str = config.hotkey.display_string();
        let shot_hk_str = config.screenshot_hotkey.display_string();
        if let Some(t) = &tray {
            t.update_tooltip(&format!("لمحة — ترجمة ({hk_str}) | لقطة ({shot_hk_str})"));
        }

        let Ok(overlay) = OverlayWindow::create(hwnd) else {
            return;
        };
        let Ok(card) = TranslationCard::create(hwnd, config.theme, config.accent) else {
            return;
        };
        let Ok(shot_bar) = ScreenshotBar::create(hwnd, config.theme, config.accent) else {
            return;
        };
        let Ok(preview) = PreviewWindow::create(config.theme, config.accent) else {
            return;
        };

        // When launched manually (not via Windows Startup --silent), show ONLY our clean centered welcome card
        // (no noisy redundant Windows toast notification at bottom-right!)
        if !silent_start {
            card.show_welcome(&hk_str, &shot_hk_str, config.theme, config.accent);
        }

        let active_engine = config.engine;
        let state = Box::new(AppState {
            hwnd,
            taskbar_created_msg,
            config_path,
            config,
            tray,
            tray_icon_handle,
            hotkeys,
            overlay,
            card,
            shot_bar,
            preview,
            settings_hwnd: HWND::default(),
            cache: Arc::new(Mutex::new(TranslationCache::new())),
            req_counter: Arc::new(AtomicU64::new(0)),
            last_source_text: String::new(),
            last_qr_payload: String::new(),
            last_anchor_rect: RECT::default(),
            last_target_lang: Lang::Arabic,
            active_engine,
        });

        let state_ptr = Box::into_raw(state);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

        // Silent background update check (starts 12s after launch so startup stays instant & 0ms overhead)
        if updater::github_repo().is_some() {
            let hwnd_raw = hwnd.0 as isize;
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(12));
                spawn_update_check(HWND(hwnd_raw as _), false);
            });
        }

        // Main zero-CPU blocking message loop
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let st = &*state_ptr;
            // Support smooth Tab navigation and Esc-to-close inside Settings window
            if !st.settings_hwnd.0.is_null() && IsWindow(st.settings_hwnd).as_bool() {
                if msg.message == WM_KEYDOWN && msg.wParam.0 as u16 == VK_ESCAPE.0 {
                    let _ = PostMessageW(st.settings_hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                    continue;
                }
                if IsDialogMessageW(st.settings_hwnd, &msg).as_bool() {
                    continue;
                }
            }
            if msg.message == WM_KEYDOWN {
                let vk = msg.wParam.0 as u16;
                // Esc dismisses floating card, screenshot bar, or preview window immediately
                if vk == VK_ESCAPE.0 {
                    if st.preview.is_visible() && st.preview.is_self(msg.hwnd) {
                        st.preview.hide_and_clear();
                        continue;
                    }
                    if st.shot_bar.is_visible() && st.shot_bar.is_self(msg.hwnd) {
                        st.shot_bar.hide_and_clear();
                        continue;
                    }
                    if st.card.is_visible() && st.card.is_child_or_self(msg.hwnd) {
                        st.card.hide();
                        continue;
                    }
                }
                // Instant single-key / Ctrl shortcuts while Screenshot floating bar is open (C/Enter=Copy, S=Save, E=Preview)
                if st.shot_bar.is_visible() && st.shot_bar.is_self(msg.hwnd) {
                    if st.shot_bar.handle_shortcut(vk) {
                        continue;
                    }
                }
                // Ctrl+Z / Ctrl+C / Ctrl+S shortcuts inside Preview window
                if st.preview.is_visible() && st.preview.is_self(msg.hwnd) {
                    let ctrl_down = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                    if ctrl_down && st.preview.handle_shortcut(vk) {
                        continue;
                    }
                }
                // Enter (without Shift) inside editable source box triggers instant re-translation
                if vk == VK_RETURN.0 && st.card.is_visible() && st.card.is_source_edit(msg.hwnd) {
                    let shift_down = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                    if !shift_down {
                        st.card.trigger_immediate_retranslate();
                        continue;
                    }
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Clean shutdown: drop AppState (unregisters hotkeys & removes tray icon cleanly!)
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let boxed_state = Box::from_raw(state_ptr);
        let icon_h = boxed_state.tray_icon_handle;
        drop(boxed_state);
        if !icon_h.0.is_null() {
            let _ = DestroyIcon(icon_h);
        }
        if let Some(m) = mutex {
            let _ = CloseHandle(m);
        }
    }
}
