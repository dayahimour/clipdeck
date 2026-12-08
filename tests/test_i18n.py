"""Tests for Arabic/English localization completeness and time formatting."""

from __future__ import annotations

import re
from pathlib import Path

from clipdeck.i18n import (
    TRANSLATIONS,
    format_bytes,
    format_full_datetime,
    format_row_time,
    section_key,
    tr,
)


def test_arabic_and_english_key_parity():
    en_keys = set(TRANSLATIONS["en"].keys())
    ar_keys = set(TRANSLATIONS["ar"].keys())
    assert en_keys == ar_keys, f"Key mismatch: EN-only={en_keys - ar_keys}, AR-only={ar_keys - en_keys}"


def test_every_used_key_is_translated():
    src = Path(__file__).resolve().parent.parent / "src" / "clipdeck"
    used: set[str] = set()
    for f in src.rglob("*.py"):
        used.update(re.findall(r'\btr\(\s*"([a-z0-9_]+)"', f.read_text(encoding="utf-8")))
    missing = sorted(k for k in used if k not in TRANSLATIONS["en"])
    assert not missing, f"Untranslated keys: {missing}"


def test_row_times_and_sections():
    now = 1_765_000_000.0
    assert format_row_time(now - 10, "ar", now=now) == "الآن"
    assert format_row_time(now - 10, "en", now=now) == "Just now"
    assert format_row_time(now - 300, "en", now=now) == "5 min ago"
    assert format_row_time(now - 300, "ar", now=now) == "منذ 5 دقيقة"
    assert section_key(now - 30, now) in ("today", "yesterday")
    assert section_key(now - 86400 * 1.5, now) in ("yesterday", "week")
    assert section_key(now - 86400 * 30, now) == "older"
    assert "—" in format_full_datetime(now, "ar")


def test_format_bytes_and_tr():
    assert format_bytes(2048, "en") == "2.0 KB"
    assert "ك.ب" in format_bytes(2048, "ar")
    assert format_bytes(10, "en") == "10 B"
    assert tr("footer_items", "en", count=5) == "5 items"
    assert tr("footer_items", "ar", count=5) == "5 عنصر"
    assert tr("does_not_exist", "en") == "does_not_exist"
