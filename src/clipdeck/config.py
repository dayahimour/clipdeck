"""Configuration schema, validation, and atomic JSON persistence for ClipDeck."""

from __future__ import annotations

import json
import os
import tempfile
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Any

from clipdeck.paths import config_file_path

MODIFIER_ORDER = ("Ctrl", "Alt", "Super", "Shift")

_MODIFIER_ALIASES: dict[str, str] = {
    "ctrl": "Ctrl",
    "control": "Ctrl",
    "primary": "Ctrl",
    "alt": "Alt",
    "mod1": "Alt",
    "shift": "Shift",
    "super": "Super",
    "meta": "Super",
    "win": "Super",
    "mod4": "Super",
}

_SPECIAL_KEY_ALIASES: dict[str, str] = {
    "del": "Delete",
    "delete": "Delete",
    "backspace": "Backspace",
    "bs": "Backspace",
    "esc": "Escape",
    "escape": "Escape",
    "return": "Return",
    "enter": "Return",
    "space": "Space",
    "tab": "Tab",
    "up": "Up",
    "down": "Down",
    "left": "Left",
    "right": "Right",
    "home": "Home",
    "end": "End",
    "pageup": "PageUp",
    "pgup": "PageUp",
    "pagedown": "PageDown",
    "pgdown": "PageDown",
    "insert": "Insert",
    "ins": "Insert",
    "comma": ",",
    "period": ".",
    "slash": "/",
    "backslash": "\\",
    "minus": "-",
    "plus": "+",
    "equal": "=",
    "semicolon": ";",
}


def normalize_shortcut(raw: str) -> str:
    """Normalize a shortcut string to canonical modifier order (e.g. 'Ctrl+Alt+V').

    Returns empty string if invalid or blank.
    """
    if not raw or not raw.strip():
        return ""

    # Handle literal '+' as the key (e.g. 'Ctrl++')
    cleaned = raw.strip()
    if cleaned.endswith("++"):
        parts = [p.strip() for p in cleaned[:-2].split("+") if p.strip()]
        parts.append("+")
    else:
        parts = [p.strip() for p in cleaned.split("+") if p.strip()]

    if not parts:
        return ""

    modifiers: set[str] = set()
    main_key = ""

    for token in parts:
        low = token.lower()
        if low in _MODIFIER_ALIASES:
            modifiers.add(_MODIFIER_ALIASES[low])
        else:
            if main_key:
                # Multiple non-modifier keys are invalid
                return ""
            if low in _SPECIAL_KEY_ALIASES:
                main_key = _SPECIAL_KEY_ALIASES[low]
            elif len(token) == 1:
                main_key = token.upper()
            elif low.startswith("f") and low[1:].isdigit() and 1 <= int(low[1:]) <= 24:
                main_key = f"F{int(low[1:])}"
            else:
                main_key = token[0].upper() + token[1:]

    if not main_key:
        return ""

    ordered_mods = [m for m in MODIFIER_ORDER if m in modifiers]
    return "+".join([*ordered_mods, main_key])


def to_qt_shortcut(canonical: str) -> str:
    """Convert ClipDeck canonical shortcut string into a Qt QKeySequence string."""
    if not canonical:
        return ""
    tokens = canonical.split("+")
    out: list[str] = []
    for tok in tokens:
        if tok == "Super":
            out.append("Meta")
        elif tok == "Delete":
            out.append("Del")
        else:
            out.append(tok)
    return "+".join(out)


@dataclass
class ShortcutConfig:
    """User-customizable global and in-popup keyboard shortcuts."""

    global_toggle: str = "Super+V"
    global_pause: str = "Super+Shift+V"
    pin_item: str = "Ctrl+P"
    delete_item: str = "Delete"
    preview_item: str = "Ctrl+O"
    clear_unpinned: str = "Ctrl+Shift+Delete"
    open_settings: str = "Ctrl+,"

    def normalized(self) -> "ShortcutConfig":
        defaults = ShortcutConfig()
        data: dict[str, str] = {}
        for key in asdict(defaults):
            val = getattr(self, key, "")
            norm = normalize_shortcut(val) if isinstance(val, str) else ""
            # Global pause may intentionally be blank to disable it
            if key == "global_pause":
                data[key] = norm
            else:
                data[key] = norm or getattr(defaults, key)
        return ShortcutConfig(**data)


def _clamp_int(value: Any, default: int, low: int, high: int) -> int:
    try:
        number = int(value)
    except (TypeError, ValueError):
        number = default
    return max(low, min(high, number))


def _as_bool(value: Any, default: bool) -> bool:
    if isinstance(value, bool):
        return value
    if isinstance(value, (int, float)):
        return bool(value)
    if isinstance(value, str):
        low = value.strip().lower()
        if low in ("1", "true", "yes", "on"):
            return True
        if low in ("0", "false", "no", "off"):
            return False
    return default


THEMES = ("system", "dark", "light")


def system_language() -> str:
    """'ar' when the desktop locale is Arabic, otherwise 'en'."""
    for var in ("LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"):
        value = os.environ.get(var, "").strip()
        if value and value not in ("C", "POSIX"):
            return "ar" if value.lower().startswith("ar") else "en"
    return "en"


@dataclass
class AppConfig:
    """Application settings persisted as JSON."""

    language: str = field(default_factory=system_language)  # "ar" | "en"
    theme: str = "system"  # "system" | "dark" | "light"
    auto_paste: bool = True
    popup_position: str = "cursor"  # "cursor" | "center" | "top_center"
    max_history_items: int = 250
    save_images: bool = True
    max_image_mb: int = 15
    max_text_chars: int = 1_000_000
    autostart: bool = False
    confirm_clear: bool = True
    show_tray_notifications: bool = False
    clean_links: bool = True  # store copied links without tracking parameters
    clean_clipboard: bool = True  # …and put the clean link back on the clipboard
    shortcuts: ShortcutConfig = field(default_factory=ShortcutConfig)

    def validated(self) -> "AppConfig":
        defaults = _DEFAULTS
        lang = self.language if self.language in ("ar", "en") else system_language()
        theme = self.theme if self.theme in THEMES else defaults.theme
        pos = self.popup_position if self.popup_position in ("cursor", "center", "top_center") else "cursor"
        shortcuts = self.shortcuts.normalized() if isinstance(self.shortcuts, ShortcutConfig) else ShortcutConfig()
        return AppConfig(
            language=lang,
            theme=theme,
            auto_paste=_as_bool(self.auto_paste, defaults.auto_paste),
            popup_position=pos,
            max_history_items=_clamp_int(self.max_history_items, defaults.max_history_items, 20, 2000),
            save_images=_as_bool(self.save_images, defaults.save_images),
            max_image_mb=_clamp_int(self.max_image_mb, defaults.max_image_mb, 1, 100),
            max_text_chars=_clamp_int(self.max_text_chars, defaults.max_text_chars, 10_000, 5_000_000),
            autostart=_as_bool(self.autostart, defaults.autostart),
            confirm_clear=_as_bool(self.confirm_clear, defaults.confirm_clear),
            show_tray_notifications=_as_bool(self.show_tray_notifications, defaults.show_tray_notifications),
            clean_links=_as_bool(self.clean_links, defaults.clean_links),
            clean_clipboard=_as_bool(self.clean_clipboard, defaults.clean_clipboard),
            shortcuts=shortcuts,
        )

    def to_dict(self) -> dict[str, Any]:
        return asdict(self.validated())

    @classmethod
    def from_dict(cls, raw: dict[str, Any]) -> "AppConfig":
        if not isinstance(raw, dict):
            return cls()
        defaults = cls()
        sc_raw = raw.get("shortcuts")
        if isinstance(sc_raw, dict):
            sc_defaults = asdict(ShortcutConfig())
            sc_merged = {k: sc_raw.get(k, v) for k, v in sc_defaults.items()}
            shortcuts = ShortcutConfig(**sc_merged)
        else:
            shortcuts = ShortcutConfig()

        return cls(
            language=raw.get("language", defaults.language),
            theme=raw.get("theme", defaults.theme),
            auto_paste=raw.get("auto_paste", defaults.auto_paste),
            popup_position=raw.get("popup_position", defaults.popup_position),
            max_history_items=raw.get("max_history_items", defaults.max_history_items),
            save_images=raw.get("save_images", defaults.save_images),
            max_image_mb=raw.get("max_image_mb", defaults.max_image_mb),
            max_text_chars=raw.get("max_text_chars", defaults.max_text_chars),
            autostart=raw.get("autostart", defaults.autostart),
            confirm_clear=raw.get("confirm_clear", defaults.confirm_clear),
            show_tray_notifications=raw.get("show_tray_notifications", defaults.show_tray_notifications),
            clean_links=raw.get("clean_links", defaults.clean_links),
            clean_clipboard=raw.get("clean_clipboard", defaults.clean_clipboard),
            shortcuts=shortcuts,
        ).validated()


_DEFAULTS = AppConfig()


def load_config(path: Path | None = None) -> AppConfig:
    """Load configuration from disk, returning safe defaults if missing or corrupt."""
    target = path or config_file_path()
    if not target.exists():
        return AppConfig()
    try:
        with target.open("r", encoding="utf-8") as fh:
            data = json.load(fh)
        return AppConfig.from_dict(data)
    except Exception:
        return AppConfig()


def save_config(config: AppConfig, path: Path | None = None) -> Path:
    """Atomically save configuration to disk."""
    target = path or config_file_path()
    target.parent.mkdir(parents=True, exist_ok=True)
    payload = json.dumps(config.validated().to_dict(), indent=2, ensure_ascii=False) + "\n"

    fd, tmp_name = tempfile.mkstemp(prefix=".settings-", suffix=".tmp", dir=str(target.parent))
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            fh.write(payload)
            fh.flush()
            os.fsync(fh.fileno())
        os.replace(tmp_name, target)
    except Exception:
        if os.path.exists(tmp_name):
            os.unlink(tmp_name)
        raise
    return target
