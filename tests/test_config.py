"""Tests for ClipDeck configuration persistence and shortcut normalization."""

from __future__ import annotations

from pathlib import Path

from clipdeck.config import (
    AppConfig,
    ShortcutConfig,
    load_config,
    normalize_shortcut,
    save_config,
    to_qt_shortcut,
)


def test_normalize_shortcut_variants():
    assert normalize_shortcut("super+v") == "Super+V"
    assert normalize_shortcut("alt + ctrl + v") == "Ctrl+Alt+V"
    assert normalize_shortcut("Win+Shift+v") == "Super+Shift+V"
    assert normalize_shortcut("Primary+p") == "Ctrl+P"
    assert normalize_shortcut("ctrl+shift+del") == "Ctrl+Shift+Delete"
    assert normalize_shortcut("Ctrl++") == "Ctrl++"
    assert normalize_shortcut("f12") == "F12"
    assert normalize_shortcut("") == ""
    assert normalize_shortcut("Ctrl+Alt") == ""  # missing key
    assert normalize_shortcut("Ctrl+A+B") == ""  # two main keys


def test_to_qt_shortcut():
    assert to_qt_shortcut("Super+V") == "Meta+V"
    assert to_qt_shortcut("Ctrl+Shift+Delete") == "Ctrl+Shift+Del"


def test_config_roundtrip_and_validation(tmp_path: Path):
    cfg_path = tmp_path / "settings.json"
    cfg = AppConfig(
        language="en",
        theme="light",
        auto_paste=False,
        popup_position="center",
        max_history_items=99999,  # should clamp to 2000
        max_image_mb=0,           # should clamp to 1
        shortcuts=ShortcutConfig(global_toggle="alt+ctrl+v", global_pause=""),
    )
    save_config(cfg, cfg_path)
    loaded = load_config(cfg_path)

    assert loaded.language == "en"
    assert loaded.theme == "light"
    assert loaded.auto_paste is False
    assert loaded.popup_position == "center"
    assert loaded.max_history_items == 2000
    assert loaded.max_image_mb == 1
    assert loaded.shortcuts.global_toggle == "Ctrl+Alt+V"
    assert loaded.shortcuts.global_pause == ""


def test_corrupt_config_falls_back_to_defaults(tmp_path: Path, monkeypatch):
    monkeypatch.setenv("LC_ALL", "ar_DZ.UTF-8")
    cfg_path = tmp_path / "broken.json"
    cfg_path.write_text("{not valid json", encoding="utf-8")
    loaded = load_config(cfg_path)
    assert loaded.language == "ar"
    assert loaded.theme == "system"
    assert loaded.shortcuts.global_toggle == "Super+V"


def test_bad_field_types_do_not_wipe_other_settings(tmp_path: Path):
    cfg_path = tmp_path / "settings.json"
    cfg_path.write_text(
        '{"language": "en", "theme": "light", "max_history_items": "lots", "auto_paste": "no"}',
        encoding="utf-8",
    )
    loaded = load_config(cfg_path)
    assert loaded.language == "en"
    assert loaded.theme == "light"
    assert loaded.max_history_items == AppConfig().max_history_items
    assert loaded.auto_paste is False


def test_default_language_follows_system_locale(monkeypatch):
    from clipdeck.config import system_language

    for var in ("LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"):
        monkeypatch.delenv(var, raising=False)
    monkeypatch.setenv("LANG", "ar_SA.UTF-8")
    assert system_language() == "ar" and AppConfig().language == "ar"
    monkeypatch.setenv("LANG", "de_DE.UTF-8")
    assert system_language() == "en" and AppConfig().language == "en"
    monkeypatch.setenv("LC_ALL", "C")
    assert system_language() == "en"
