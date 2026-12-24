use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EngineKind {
    FreeFast,
    Gemini,
    OpenAiCompat,
}

impl Default for EngineKind {
    fn default() -> Self {
        Self::FreeFast
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetMode {
    AutoSmart,
    Arabic,
    English,
}

impl Default for TargetMode {
    fn default() -> Self {
        Self::AutoSmart
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    System,
    Dark,
    Light,
}

impl Default for ThemeMode {
    fn default() -> Self {
        Self::System
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccentColor {
    Sky,
    Blue,
    Emerald,
    Violet,
    Rose,
    Amber,
    Slate,
}

impl Default for AccentColor {
    fn default() -> Self {
        Self::Violet
    }
}

impl AccentColor {
    /// Returns (R, G, B) primary accent color.
    pub fn rgb(&self) -> (u8, u8, u8) {
        match self {
            AccentColor::Sky => (14, 165, 233),     // #0EA5E9 airy sky
            AccentColor::Blue => (37, 99, 235),     // #2563EB royal blue
            AccentColor::Emerald => (16, 185, 129), // #10B981 fresh emerald
            AccentColor::Violet => (108, 92, 231),  // #6C5CE7 luminous indigo-violet
            AccentColor::Rose => (244, 63, 94),     // #F43F5E crisp rose
            AccentColor::Amber => (245, 158, 11),   // #F59E0B warm amber
            AccentColor::Slate => (100, 116, 139),  // #64748B stealth slate
        }
    }

    /// Returns lighter hover/highlight (R, G, B).
    pub fn hover_rgb(&self) -> (u8, u8, u8) {
        let (r, g, b) = self.rgb();
        (
            r.saturating_add(22),
            g.saturating_add(22),
            b.saturating_add(22),
        )
    }

    /// Win32 COLORREF (0x00BBGGRR)
    pub fn colorref(&self) -> u32 {
        let (r, g, b) = self.rgb();
        ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
    }

    /// Win32 hover COLORREF (0x00BBGGRR)
    pub fn hover_colorref(&self) -> u32 {
        let (r, g, b) = self.hover_rgb();
        ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
    }

    /// Premultiplied ARGB u32 (0xFFRRGGBB) for layered overlay pixels
    pub fn argb(&self) -> u32 {
        let (r, g, b) = self.rgb();
        0xFF_00_00_00 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
    }

    pub fn from_index(idx: usize) -> Self {
        match idx {
            0 => AccentColor::Sky,
            1 => AccentColor::Blue,
            2 => AccentColor::Emerald,
            3 => AccentColor::Violet,
            4 => AccentColor::Rose,
            5 => AccentColor::Amber,
            6 => AccentColor::Slate,
            _ => AccentColor::Sky,
        }
    }

    pub fn to_index(&self) -> usize {
        match self {
            AccentColor::Sky => 0,
            AccentColor::Blue => 1,
            AccentColor::Emerald => 2,
            AccentColor::Violet => 3,
            AccentColor::Rose => 4,
            AccentColor::Amber => 5,
            AccentColor::Slate => 6,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseSideTrigger {
    None,
    XButton1,
    XButton2,
}

impl Default for MouseSideTrigger {
    fn default() -> Self {
        Self::None
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyConfig {
    /// Win32 MOD_* flags: MOD_ALT = 0x0001, MOD_CONTROL = 0x0002, MOD_SHIFT = 0x0004
    pub modifiers: u32,
    /// Win32 VK_* code (default 0x51 = 'Q')
    pub vk: u32,
    #[serde(default)]
    pub mouse_side: MouseSideTrigger,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            modifiers: 0x0001, // Alt
            vk: 0x51,          // Q
            mouse_side: MouseSideTrigger::None,
        }
    }
}

impl HotkeyConfig {
    pub fn default_screenshot() -> Self {
        Self {
            modifiers: 0x0001, // Alt
            vk: 0x53,          // S
            mouse_side: MouseSideTrigger::None,
        }
    }

    pub fn same_key_combo(&self, other: &Self) -> bool {
        self.modifiers == other.modifiers && self.vk == other.vk
    }

    pub fn display_string(&self) -> String {
        let mut parts = Vec::new();
        if self.modifiers & 0x0002 != 0 {
            parts.push("Ctrl".to_string());
        }
        if self.modifiers & 0x0001 != 0 {
            parts.push("Alt".to_string());
        }
        if self.modifiers & 0x0004 != 0 {
            parts.push("Shift".to_string());
        }
        let key_name = vk_to_label(self.vk);
        parts.push(key_name);
        parts.join(" + ")
    }
}

pub fn vk_to_label(vk: u32) -> String {
    match vk {
        0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x30..=0x39 => ((vk as u8) as char).to_string(),
        0x70..=0x7B => format!("F{}", vk - 0x6F),
        0x20 => "Space".to_string(),
        0xC0 => "`".to_string(),
        _ => format!("0x{:02X}", vk),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub engine: EngineKind,
    pub target_mode: TargetMode,
    pub theme: ThemeMode,
    pub accent: AccentColor,
    pub hotkey: HotkeyConfig,
    #[serde(default = "HotkeyConfig::default_screenshot")]
    pub screenshot_hotkey: HotkeyConfig,
    pub smart_reflow: bool,
    pub auto_start: bool,
    /// Encrypted (DPAPI base64 on Windows) Gemini API key
    pub gemini_api_key_enc: String,
    pub gemini_model: String,
    /// Encrypted (DPAPI base64 on Windows) OpenAI-compatible API key
    pub openai_api_key_enc: String,
    pub openai_base_url: String,
    pub openai_model: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            engine: EngineKind::FreeFast,
            target_mode: TargetMode::AutoSmart,
            theme: ThemeMode::System,
            accent: AccentColor::Sky,
            hotkey: HotkeyConfig::default(),
            screenshot_hotkey: HotkeyConfig::default_screenshot(),
            smart_reflow: true,
            auto_start: false,
            gemini_api_key_enc: String::new(),
            gemini_model: "gemini-3.5-flash-lite".to_string(),
            openai_api_key_enc: String::new(),
            openai_base_url: "https://api.openai.com/v1".to_string(),
            openai_model: "gpt-4o-mini".to_string(),
        }
    }
}

impl AppConfig {
    pub fn has_ai_configured(&self) -> bool {
        !self.gemini_api_key_enc.trim().is_empty() || !self.openai_api_key_enc.trim().is_empty()
    }

    pub fn load_from_path(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(content) => serde_json::from_str(&content).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Failed creating config dir: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed serializing config: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(|e| format!("Failed writing temp config: {e}"))?;
        if path.exists() {
            let _ = fs::remove_file(path);
        }
        fs::rename(&tmp, path).map_err(|e| format!("Failed finalizing config: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_hotkey_display() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.hotkey.display_string(), "Alt + Q");
        assert_eq!(cfg.screenshot_hotkey.display_string(), "Alt + S");
        assert!(!cfg.hotkey.same_key_combo(&cfg.screenshot_hotkey));
        assert!(cfg.smart_reflow);
    }

    #[test]
    fn roundtrip_config_json() {
        let mut cfg = AppConfig::default();
        cfg.engine = EngineKind::Gemini;
        cfg.accent = AccentColor::Emerald;
        cfg.hotkey.modifiers = 0x0002 | 0x0004;
        cfg.hotkey.vk = 0x54; // T
        cfg.screenshot_hotkey.modifiers = 0x0001 | 0x0004;
        cfg.screenshot_hotkey.vk = 0x53; // S
        assert_eq!(cfg.hotkey.display_string(), "Ctrl + Shift + T");
        assert_eq!(cfg.screenshot_hotkey.display_string(), "Alt + Shift + S");
        let s = serde_json::to_string(&cfg).unwrap();
        let parsed: AppConfig = serde_json::from_str(&s).unwrap();
        assert_eq!(parsed.engine, EngineKind::Gemini);
        assert_eq!(parsed.accent, AccentColor::Emerald);
        assert_eq!(parsed.hotkey.vk, 0x54);
        assert_eq!(parsed.screenshot_hotkey.vk, 0x53);
        assert_eq!(parsed.screenshot_hotkey.modifiers, 0x0001 | 0x0004);
    }

    #[test]
    fn legacy_config_without_screenshot_hotkey_gets_default() {
        let legacy_json = r#"{"hotkey":{"modifiers":1,"vk":81}}"#;
        let parsed: AppConfig = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(parsed.hotkey.display_string(), "Alt + Q");
        assert_eq!(parsed.screenshot_hotkey.display_string(), "Alt + S");
    }
}
