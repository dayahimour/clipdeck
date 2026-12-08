"""Tests for X11 shortcut parsing and terminal window detection."""

from __future__ import annotations

from clipdeck.platform.x11_hotkey import (
    CONTROL_MASK,
    MOD1_MASK,
    MOD4_MASK,
    SHIFT_MASK,
    parse_shortcut_for_x11,
)
from clipdeck.platform.x11_paste import is_terminal_class


def test_parse_shortcut_for_x11():
    assert parse_shortcut_for_x11("Super+V") == (MOD4_MASK, "v")
    assert parse_shortcut_for_x11("Super+Shift+V") == (MOD4_MASK | SHIFT_MASK, "v")
    assert parse_shortcut_for_x11("Ctrl+Alt+Space") == (CONTROL_MASK | MOD1_MASK, "space")
    assert parse_shortcut_for_x11("Ctrl+,") == (CONTROL_MASK, "comma")
    assert parse_shortcut_for_x11("F9") == (0, "F9")
    assert parse_shortcut_for_x11("") is None


def test_terminal_detection():
    assert is_terminal_class("xfce4-terminal Xfce4-terminal") is True
    assert is_terminal_class("Alacritty") is True
    assert is_terminal_class("kitty") is True
    assert is_terminal_class("gnome-terminal-server") is True
    assert is_terminal_class("firefox Navigator") is False
    assert is_terminal_class("code Code") is False
