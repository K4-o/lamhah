use lamhah_core::config::{HotkeyConfig, MouseSideTrigger};
use std::sync::atomic::{AtomicIsize, AtomicU8, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, PostMessageW, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, MSLLHOOKSTRUCT,
    WH_MOUSE_LL, WM_APP, WM_XBUTTONDOWN,
};

pub const HOTKEY_ID: i32 = 1;
pub const WM_TRIGGER_CAPTURE: u32 = WM_APP + 20;

static TARGET_HWND: AtomicIsize = AtomicIsize::new(0);
static MOUSE_MODE: AtomicU8 = AtomicU8::new(0); // 0=None, 1=XButton1, 2=XButton2

pub struct HotkeyManager {
    hwnd: HWND,
    registered: bool,
    mouse_hook: HHOOK,
}

impl HotkeyManager {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            registered: false,
            mouse_hook: HHOOK::default(),
        }
    }

    pub fn apply(&mut self, cfg: &HotkeyConfig) -> Result<(), String> {
        self.unregister();

        let mods = HOT_KEY_MODIFIERS(cfg.modifiers | MOD_NOREPEAT.0);
        let ok = unsafe { RegisterHotKey(self.hwnd, HOTKEY_ID, mods, cfg.vk).is_ok() };
        if !ok {
            return Err(format!(
                "تعذر تسجيل الاختصار ({}) — قد يكون مستخدماً من برنامج آخر",
                cfg.display_string()
            ));
        }
        self.registered = true;

        // Only install low-level mouse hook if user explicitly enabled a side mouse button
        let mode_val = match cfg.mouse_side {
            MouseSideTrigger::None => 0,
            MouseSideTrigger::XButton1 => 1,
            MouseSideTrigger::XButton2 => 2,
        };
        MOUSE_MODE.store(mode_val, Ordering::SeqCst);
        TARGET_HWND.store(self.hwnd.0 as isize, Ordering::SeqCst);

        if mode_val != 0 {
            if let Ok(hook) = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_ll_proc), None, 0) }
            {
                self.mouse_hook = hook;
            }
        }

        Ok(())
    }

    pub fn unregister(&mut self) {
        if self.registered {
            unsafe {
                let _ = UnregisterHotKey(self.hwnd, HOTKEY_ID);
            }
            self.registered = false;
        }
        if !self.mouse_hook.0.is_null() {
            unsafe {
                let _ = UnhookWindowsHookEx(self.mouse_hook);
            }
            self.mouse_hook = HHOOK::default();
        }
        MOUSE_MODE.store(0, Ordering::SeqCst);
    }
}

impl Drop for HotkeyManager {
    fn drop(&mut self) {
        self.unregister();
    }
}

unsafe extern "system" fn mouse_ll_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && wparam.0 as u32 == WM_XBUTTONDOWN {
        let mode = MOUSE_MODE.load(Ordering::Relaxed);
        if mode != 0 && lparam.0 != 0 {
            let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
            let xbutton = ((info.mouseData >> 16) & 0xFFFF) as u8;
            if xbutton == mode {
                let raw_hwnd = TARGET_HWND.load(Ordering::Relaxed);
                if raw_hwnd != 0 {
                    let _ = PostMessageW(
                        HWND(raw_hwnd as _),
                        WM_TRIGGER_CAPTURE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                    // Swallow the side-button click so browser doesn't navigate Back/Forward
                    return LRESULT(1);
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}
