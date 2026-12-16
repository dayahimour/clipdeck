//! Typed configuration, per-field validation, shortcut normalization, and atomic JSON persistence.
//! 100% compatible with ClipDeck v1.2 `~/.config/clipdeck/settings.json`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::paths::{config_file_path, enforce_private_file, ensure_private_dir};
#[cfg(unix)]
use crate::paths::PRIVATE_FILE_MODE;

const MODIFIER_ORDER: [&str; 4] = ["Ctrl", "Alt", "Super", "Shift"];

fn modifier_alias(tok: &str) -> Option<&'static str> {
    match tok {
        "ctrl" | "control" | "primary" => Some("Ctrl"),
        "alt" | "option" | "opt" | "mod1" => Some("Alt"),
        "shift" => Some("Shift"),
        "super" | "meta" | "win" | "cmd" | "command" | "mod4" => Some("Super"),
        _ => None,
    }
}

fn special_key_alias(tok: &str) -> Option<&'static str> {
    match tok {
        "del" | "delete" => Some("Delete"),
        "backspace" | "bs" => Some("Backspace"),
        "esc" | "escape" => Some("Escape"),
        "return" | "enter" => Some("Return"),
        "space" => Some("Space"),
        "tab" => Some("Tab"),
        "up" => Some("Up"),
        "down" => Some("Down"),
        "left" => Some("Left"),
        "right" => Some("Right"),
        "home" => Some("Home"),
        "end" => Some("End"),
        "pageup" | "pgup" => Some("PageUp"),
        "pagedown" | "pgdown" => Some("PageDown"),
        "insert" | "ins" => Some("Insert"),
        "comma" => Some(","),
        "period" => Some("."),
        "slash" => Some("/"),
        "backslash" => Some("\\"),
        "minus" => Some("-"),
        "plus" => Some("+"),
        "equal" => Some("="),
        "semicolon" => Some(";"),
        _ => None,
    }
}

/// Normalize a shortcut string to canonical modifier order (e.g. `Ctrl+Alt+V`).
pub fn normalize_shortcut(raw: &str) -> String {
    let cleaned = raw.trim();
    if cleaned.is_empty() {
        return String::new();
    }
    let mut parts: Vec<&str> = if let Some(prefix) = cleaned.strip_suffix("++") {
        let mut v: Vec<&str> = prefix.split('+').map(str::trim).filter(|s| !s.is_empty()).collect();
        v.push("+");
        v
    } else {
        cleaned.split('+').map(str::trim).filter(|s| !s.is_empty()).collect()
    };
    if parts.is_empty() {
        return String::new();
    }

    let mut mods: HashSet<&'static str> = HashSet::new();
    let mut main_key = String::new();

    for token in parts.drain(..) {
        let low = token.to_ascii_lowercase();
        if let Some(m) = modifier_alias(&low) {
            mods.insert(m);
        } else {
            if !main_key.is_empty() {
                return String::new();
            }
            if let Some(sp) = special_key_alias(&low) {
                main_key.push_str(sp);
            } else if token.chars().count() == 1 {
                main_key.push_str(&token.to_uppercase());
            } else if let Some(rest) = low.strip_prefix('f') {
                if let Ok(n) = rest.parse::<u8>() {
                    if (1..=24).contains(&n) {
                        main_key = format!("F{n}");
                        continue;
                    }
                }
                let mut ch = token.chars();
                if let Some(first) = ch.next() {
                    main_key = format!("{}{}", first.to_uppercase(), ch.as_str());
                }
            } else {
                let mut ch = token.chars();
                if let Some(first) = ch.next() {
                    main_key = format!("{}{}", first.to_uppercase(), ch.as_str());
                }
            }
        }
    }

    if main_key.is_empty() {
        return String::new();
    }
    let mut ordered: Vec<&str> = MODIFIER_ORDER.iter().copied().filter(|m| mods.contains(m)).collect();
    ordered.push(&main_key);
    ordered.join("+")
}

pub fn format_shortcut_display(shortcut: &str) -> String {
    let s = shortcut.replace("Delete", "Del").replace("Return", "Enter");
    #[cfg(target_os = "macos")]
    {
        return s.replace("Super", "Cmd").replace("Alt", "Opt");
    }
    #[cfg(target_os = "windows")]
    {
        return s.replace("Super", "Win");
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        s
    }
}

pub fn system_language() -> String {
    for var in ["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"] {
        if let Ok(v) = env::var(var) {
            let trimmed = v.trim();
            if !trimmed.is_empty() && trimmed != "C" && trimmed != "POSIX" {
                return if trimmed.to_ascii_lowercase().starts_with("ar") {
                    "ar".to_string()
                } else {
                    "en".to_string()
                };
            }
        }
    }
    "en".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutConfig {
    pub global_toggle: String,
    pub global_pause: String,
    pub pin_item: String,
    pub delete_item: String,
    pub preview_item: String,
    pub clear_unpinned: String,
    pub open_settings: String,
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        #[cfg(target_os = "windows")]
        let (toggle, pause, pin, preview, clear, settings) = (
            "Alt+V",
            "Alt+Shift+V",
            "Ctrl+P",
            "Ctrl+O",
            "Ctrl+Shift+Delete",
            "Ctrl+,",
        );
        #[cfg(target_os = "macos")]
        let (toggle, pause, pin, preview, clear, settings) = (
            "Super+Shift+V",
            "Ctrl+Shift+P",
            "Super+P",
            "Super+O",
            "Super+Shift+Delete",
            "Super+,",
        );
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let (toggle, pause, pin, preview, clear, settings) = (
            "Super+V",
            "Super+Shift+V",
            "Ctrl+P",
            "Ctrl+O",
            "Ctrl+Shift+Delete",
            "Ctrl+,",
        );

        Self {
            global_toggle: toggle.into(),
            global_pause: pause.into(),
            pin_item: pin.into(),
            delete_item: "Delete".into(),
            preview_item: preview.into(),
            clear_unpinned: clear.into(),
            open_settings: settings.into(),
        }
    }
}

impl ShortcutConfig {
    pub fn normalized(&self) -> Self {
        let d = Self::default();
        let norm_or = |v: &str, def: &str| {
            let n = normalize_shortcut(v);
            if n.is_empty() { def.to_string() } else { n }
        };
        Self {
            global_toggle: norm_or(&self.global_toggle, &d.global_toggle),
            global_pause: normalize_shortcut(&self.global_pause), // intentionally allowed empty
            pin_item: norm_or(&self.pin_item, &d.pin_item),
            delete_item: norm_or(&self.delete_item, &d.delete_item),
            preview_item: norm_or(&self.preview_item, &d.preview_item),
            clear_unpinned: norm_or(&self.clear_unpinned, &d.clear_unpinned),
            open_settings: norm_or(&self.open_settings, &d.open_settings),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    pub language: String,
    pub theme: String,
    pub auto_paste: bool,
    pub popup_position: String,
    pub max_history_items: usize,
    pub save_images: bool,
    pub max_image_mb: usize,
    pub max_text_chars: usize,
    pub autostart: bool,
    pub confirm_clear: bool,
    pub show_tray_notifications: bool,
    pub clean_links: bool,
    pub clean_clipboard: bool,
    pub shortcuts: ShortcutConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            language: system_language(),
            theme: "system".into(),
            auto_paste: true,
            popup_position: "cursor".into(),
            max_history_items: 250,
            save_images: true,
            max_image_mb: 15,
            max_text_chars: 1_000_000,
            autostart: false,
            confirm_clear: true,
            show_tray_notifications: false,
            clean_links: true,
            clean_clipboard: true,
            shortcuts: ShortcutConfig::default(),
        }
    }
}

fn val_bool(v: Option<&Value>, def: bool) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().map(|x| x != 0).unwrap_or(def),
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => true,
            "0" | "false" | "no" | "off" => false,
            _ => def,
        },
        _ => def,
    }
}

fn val_usize(v: Option<&Value>, def: usize, lo: usize, hi: usize) -> usize {
    let parsed = match v {
        Some(Value::Number(n)) => n.as_u64().map(|x| x as usize),
        Some(Value::String(s)) => s.trim().parse::<usize>().ok(),
        _ => None,
    };
    parsed.unwrap_or(def).clamp(lo, hi)
}

impl AppConfig {
    pub fn validated(&self) -> Self {
        let lang = if matches!(self.language.as_str(), "ar" | "en") {
            self.language.clone()
        } else {
            system_language()
        };
        let theme = if matches!(self.theme.as_str(), "system" | "dark" | "light") {
            self.theme.clone()
        } else {
            "system".into()
        };
        let pos = if matches!(self.popup_position.as_str(), "cursor" | "center" | "top_center") {
            self.popup_position.clone()
        } else {
            "cursor".into()
        };
        Self {
            language: lang,
            theme,
            auto_paste: self.auto_paste,
            popup_position: pos,
            max_history_items: self.max_history_items.clamp(20, 2000),
            save_images: self.save_images,
            max_image_mb: self.max_image_mb.clamp(1, 100),
            max_text_chars: self.max_text_chars.clamp(10_000, 5_000_000),
            autostart: self.autostart,
            confirm_clear: self.confirm_clear,
            show_tray_notifications: self.show_tray_notifications,
            clean_links: self.clean_links,
            clean_clipboard: self.clean_clipboard,
            shortcuts: self.shortcuts.normalized(),
        }
    }

    /// Parse per-field so one malformed key falls back to its own default without wiping others.
    pub fn from_json_value(raw: &Value) -> Self {
        let def = Self::default();
        let Some(obj) = raw.as_object() else {
            return def;
        };
        let mut sc = ShortcutConfig::default();
        if let Some(sc_obj) = obj.get("shortcuts").and_then(Value::as_object) {
            if let Some(s) = sc_obj.get("global_toggle").and_then(Value::as_str) { sc.global_toggle = s.into(); }
            if let Some(s) = sc_obj.get("global_pause").and_then(Value::as_str) { sc.global_pause = s.into(); }
            if let Some(s) = sc_obj.get("pin_item").and_then(Value::as_str) { sc.pin_item = s.into(); }
            if let Some(s) = sc_obj.get("delete_item").and_then(Value::as_str) { sc.delete_item = s.into(); }
            if let Some(s) = sc_obj.get("preview_item").and_then(Value::as_str) { sc.preview_item = s.into(); }
            if let Some(s) = sc_obj.get("clear_unpinned").and_then(Value::as_str) { sc.clear_unpinned = s.into(); }
            if let Some(s) = sc_obj.get("open_settings").and_then(Value::as_str) { sc.open_settings = s.into(); }
        }
        Self {
            language: obj.get("language").and_then(Value::as_str).unwrap_or(&def.language).into(),
            theme: obj.get("theme").and_then(Value::as_str).unwrap_or(&def.theme).into(),
            auto_paste: val_bool(obj.get("auto_paste"), def.auto_paste),
            popup_position: obj.get("popup_position").and_then(Value::as_str).unwrap_or(&def.popup_position).into(),
            max_history_items: val_usize(obj.get("max_history_items"), def.max_history_items, 20, 2000),
            save_images: val_bool(obj.get("save_images"), def.save_images),
            max_image_mb: val_usize(obj.get("max_image_mb"), def.max_image_mb, 1, 100),
            max_text_chars: val_usize(obj.get("max_text_chars"), def.max_text_chars, 10_000, 5_000_000),
            autostart: val_bool(obj.get("autostart"), def.autostart),
            confirm_clear: val_bool(obj.get("confirm_clear"), def.confirm_clear),
            show_tray_notifications: val_bool(obj.get("show_tray_notifications"), def.show_tray_notifications),
            clean_links: val_bool(obj.get("clean_links"), def.clean_links),
            clean_clipboard: val_bool(obj.get("clean_clipboard"), def.clean_clipboard),
            shortcuts: sc,
        }
        .validated()
    }
}

pub fn load_config(path: Option<&Path>) -> AppConfig {
    let target = match path {
        Some(p) => p.to_path_buf(),
        None => match config_file_path() {
            Ok(p) => p,
            Err(_) => return AppConfig::default(),
        },
    };
    let Ok(raw) = fs::read_to_string(&target) else {
        return AppConfig::default();
    };
    match serde_json::from_str::<Value>(&raw) {
        Ok(v) => AppConfig::from_json_value(&v),
        Err(_) => AppConfig::default(),
    }
}

pub fn save_config(cfg: &AppConfig, path: Option<&Path>) -> io::Result<PathBuf> {
    let target = match path {
        Some(p) => p.to_path_buf(),
        None => config_file_path()?,
    };
    if let Some(parent) = target.parent() {
        ensure_private_dir(parent)?;
    }
    let payload = format!("{}\n", serde_json::to_string_pretty(&cfg.validated())?);
    let tmp = target.with_extension(format!("tmp.{}", std::process::id()));
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        opts.mode(PRIVATE_FILE_MODE).custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = opts.open(&tmp)?;
    file.write_all(payload.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, &target)?;
    enforce_private_file(&target)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_shortcut_normalization() {
        assert_eq!(normalize_shortcut("shift+win+v"), "Super+Shift+V");
        assert_eq!(normalize_shortcut("cmd+option+v"), "Alt+Super+V");
        assert_eq!(normalize_shortcut("command+comma"), "Super+,");
        assert_eq!(normalize_shortcut("ctrl++"), "Ctrl++");
        assert_eq!(normalize_shortcut("del"), "Delete");
        assert_eq!(normalize_shortcut("Ctrl+A+B"), "");
        assert_eq!(normalize_shortcut("   "), "");
    }

    #[test]
    fn test_partial_malformed_json_preserves_valid_fields() {
        let v: Value = serde_json::json!({
            "language": "ar",
            "theme": "invalid-theme",
            "max_history_items": 999999,
            "auto_paste": "false",
            "shortcuts": { "global_toggle": "ctrl+alt+c", "global_pause": "" }
        });
        let cfg = AppConfig::from_json_value(&v);
        assert_eq!(cfg.language, "ar");
        assert_eq!(cfg.theme, "system");
        assert_eq!(cfg.max_history_items, 2000);
        assert!(!cfg.auto_paste);
        assert_eq!(cfg.shortcuts.global_toggle, "Ctrl+Alt+C");
        assert_eq!(cfg.shortcuts.global_pause, "");
    }
}
