use crate::util::to_wide;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, SetForegroundWindow, TrackPopupMenu,
    HICON, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_BOTTOMALIGN, TPM_RIGHTALIGN,
    TPM_RIGHTBUTTON, WM_APP, WM_NULL,
};

pub const WM_TRAY_ICON: u32 = WM_APP + 10;

pub const CMD_CAPTURE: usize = 1001;
pub const CMD_SCREENSHOT: usize = 1006;
pub const CMD_SETTINGS: usize = 1002;
pub const CMD_AUTOSTART: usize = 1003;
pub const CMD_CHECK_UPDATE: usize = 1008;
pub const CMD_ABOUT: usize = 1007;
pub const CMD_EXIT: usize = 1004;

pub struct TrayIcon {
    hwnd: HWND,
    id: u32,
}

impl TrayIcon {
    pub fn add(hwnd: HWND, icon: HICON, tooltip: &str) -> Result<Self, String> {
        let mut nid = make_nid(hwnd, 1);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY_ICON;
        nid.hIcon = icon;
        write_tip(&mut nid.szTip, tooltip);

        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };
        if !ok {
            return Err("Shell_NotifyIconW(NIM_ADD) failed".to_string());
        }
        Ok(Self { hwnd, id: 1 })
    }

    pub fn update_tooltip(&self, tooltip: &str) {
        let mut nid = make_nid(self.hwnd, self.id);
        nid.uFlags = NIF_TIP;
        write_tip(&mut nid.szTip, tooltip);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn update_icon(&self, icon: HICON) {
        let mut nid = make_nid(self.hwnd, self.id);
        nid.uFlags = NIF_ICON;
        nid.hIcon = icon;
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn readd(&self, icon: HICON, tooltip: &str) {
        let mut nid = make_nid(self.hwnd, self.id);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY_ICON;
        nid.hIcon = icon;
        write_tip(&mut nid.szTip, tooltip);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        }
    }

    pub fn show_balloon(&self, title: &str, body: &str) {
        let mut nid = make_nid(self.hwnd, self.id);
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = NIIF_INFO;
        write_wide_buf(&mut nid.szInfoTitle, title);
        write_wide_buf(&mut nid.szInfo, body);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        let nid = make_nid(self.hwnd, self.id);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }
}

fn make_nid(hwnd: HWND, id: u32) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = id;
    nid
}

fn write_tip(dst: &mut [u16; 128], tip: &str) {
    write_wide_buf(dst, tip);
}

fn write_wide_buf<const N: usize>(dst: &mut [u16; N], text: &str) {
    dst.fill(0);
    if N == 0 {
        return;
    }
    for (i, ch) in text.encode_utf16().take(N - 1).enumerate() {
        dst[i] = ch;
    }
}

pub fn show_context_menu(
    hwnd: HWND,
    translate_hk: &str,
    screenshot_hk: &str,
    auto_start: bool,
) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };

        let capture_label = to_wide(&format!("ترجمة منطقة من الشاشة  ({translate_hk})"));
        let shot_label = to_wide(&format!("لقطة شاشة سريعة  ({screenshot_hk})"));
        let settings_label = to_wide("الإعدادات...");
        let autostart_label = to_wide("تشغيل تلقائي مع ويندوز");
        let update_label = to_wide("التحقق من التحديثات...");
        let about_label = to_wide(concat!("حول لمحة (v", env!("CARGO_PKG_VERSION"), ")"));
        let exit_label = to_wide("خروج");

        let _ = AppendMenuW(menu, MF_STRING, CMD_CAPTURE, PCWSTR(capture_label.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, CMD_SCREENSHOT, PCWSTR(shot_label.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_SETTINGS, PCWSTR(settings_label.as_ptr()));
        let check_flag = if auto_start { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(
            menu,
            MF_STRING | check_flag,
            CMD_AUTOSTART,
            PCWSTR(autostart_label.as_ptr()),
        );
        let _ = AppendMenuW(menu, MF_STRING, CMD_CHECK_UPDATE, PCWSTR(update_label.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, CMD_ABOUT, PCWSTR(about_label.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT, PCWSTR(exit_label.as_ptr()));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RIGHTALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(hwnd, WM_NULL, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0));
        let _ = DestroyMenu(menu);
    }
}
