#!/usr/bin/env python3
"""Render reproducible UI screenshots for the README (headless, demo data only)."""

from __future__ import annotations

import os
import sys
import tempfile
import time
from pathlib import Path

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from PyQt6.QtCore import QPointF
from PyQt6.QtGui import QColor, QImage, QLinearGradient, QPainter, QRadialGradient
from PyQt6.QtWidgets import QApplication

from clipdeck.config import AppConfig
from clipdeck.monitor import make_thumbnail_png, qimage_to_png_bytes
from clipdeck.platform import SessionInfo
from clipdeck.storage import ClipStorage
from clipdeck.ui.popup import ClipPopupWindow
from clipdeck.ui.settings_dialog import SettingsDialog
from clipdeck.ui.theme import build_app_qss, get_palette

DAY = 86400.0


def _demo_image(w: int, h: int) -> QImage:
    img = QImage(w, h, QImage.Format.Format_ARGB32)
    p = QPainter(img)
    grad = QLinearGradient(0, 0, w, h)
    grad.setColorAt(0.0, QColor("#2B2F3A"))
    grad.setColorAt(1.0, QColor("#141518"))
    p.fillRect(0, 0, w, h, grad)
    glow = QRadialGradient(QPointF(w * 0.72, h * 0.3), w * 0.45)
    glow.setColorAt(0.0, QColor(240, 118, 79, 190))
    glow.setColorAt(1.0, QColor(240, 118, 79, 0))
    p.fillRect(0, 0, w, h, glow)
    p.setPen(QColor(255, 255, 255, 40))
    for i in range(6):
        p.drawLine(int(w * 0.08), int(h * (0.25 + i * 0.1)), int(w * (0.35 + (i % 3) * 0.12)), int(h * (0.25 + i * 0.1)))
    p.end()
    return img


def seed(st: ClipStorage, now: float) -> dict[str, int]:
    ids: dict[str, int] = {}

    def add(key: str, text: str, ago: float) -> None:
        item = st.add_text(text, now=now - ago)
        assert item is not None
        ids[key] = item.id

    add("older1", "Meeting notes — Q4 roadmap review with design and platform teams", 9 * DAY)
    add("older2", "https://docs.python.org/3/library/sqlite3.html", 12 * DAY)
    add("week1", "rsync -avz --progress ./build/ deploy@203.0.113.24:/srv/app/", 3 * DAY)
    add("yday1", "Could you send me the file before end of day? I'll review it first thing tomorrow.", DAY + 3600)
    add("yday2", "hello@example.com", DAY + 7200)
    add("color", "#F0764F", 5400)
    add(
        "code",
        "def debounce(fn, wait=0.2):\n    timer = None\n    def wrapper(*args):\n        nonlocal timer\n        ...\n    return wrapper",
        2400,
    )
    img = _demo_image(1280, 720)
    item = st.add_image(qimage_to_png_bytes(img), 1280, 720, thumb_bytes=make_thumbnail_png(img), now=now - 900)
    assert item is not None
    ids["image"] = item.id
    add("url", "https://github.com/clipdeck/clipdeck/releases/tag/v1.1.0", 300)

    from clipdeck.linkclean import clean_url

    def add_link(key: str, dirty: str, ago: float) -> None:
        res = clean_url(dirty)
        assert res is not None and res.changed
        item = st.add_text(res.clean, now=now - ago, original_text=dirty, trackers_removed=res.removed_count)
        assert item is not None
        ids[key] = item.id

    add_link("ig", "https://www.instagram.com/reel/C9xYzAbC/?igsh=MWQ1ZGUxMzBkMw==&utm_source=qr", 1500)
    add_link("x", "https://x.com/clipdeck/status/1867000000000000000?s=46&t=Qm9vbGVhbg", 600)
    add_link("yt", "https://youtu.be/dQw4w9WgXcQ?si=Zk3ZqU8bW1xY2vN0&t=42", 120)
    add("text", "The quick brown fox jumps over the lazy dog — a pangram used to preview type.", 40)
    add("pin1", "ssh -p 2222 deploy@203.0.113.24", 20 * DAY)
    add("pin2", "Standup notes: ship the link cleaner, update the README, tag v1.2.0", 30 * DAY)
    st.toggle_pin(ids["pin1"], now=now - 10 * DAY)
    st.toggle_pin(ids["pin2"], now=now - 11 * DAY)
    return ids


def main() -> None:
    root = Path(__file__).resolve().parent.parent
    out_dir = Path(sys.argv[1]) if len(sys.argv) > 1 else root / "assets" / "screenshots"
    out_dir.mkdir(parents=True, exist_ok=True)

    app = QApplication(["clipdeck"])
    now = time.time()

    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        st = ClipStorage(tmp / "demo.db", tmp / "img", tmp / "thumb")
        ids = seed(st, now)
        active_hash = st.get_item(ids["text"]).content_hash  # type: ignore[union-attr]

        for name, lang, theme in (("popup-dark", "en", "dark"), ("popup-light", "en", "light")):
            cfg = AppConfig(language=lang, theme=theme)
            app.setStyleSheet(build_app_qss(get_palette(theme)))
            popup = ClipPopupWindow(st, cfg)
            popup.set_active_clipboard_hash(active_hash)
            popup.show()
            app.processEvents()
            popup._set_selected_index(2, scroll=False)
            app.processEvents()
            popup.grab().save(str(out_dir / f"{name}.png"))
            popup.close()
            popup.deleteLater()

        session = SessionInfo("x11", "XFCE", True, True, False, False)
        for name, lang, theme, page in (
            ("settings-general", "en", "dark", 0),
            ("settings-shortcuts", "en", "dark", 1),
            ("settings-privacy", "en", "light", 2),
        ):
            cfg = AppConfig(language=lang, theme=theme)
            app.setStyleSheet(build_app_qss(get_palette(theme)))
            dlg = SettingsDialog(cfg, st, session, get_palette(theme))
            dlg._select_page(page)
            dlg.show()
            app.processEvents()
            dlg.grab().save(str(out_dir / f"{name}.png"))
            dlg.close()

        from clipdeck.ui.preview_dialog import ClipPreviewDialog

        for name, lang, theme in (("preview-link-dark", "en", "dark"), ("preview-link-light", "en", "light")):
            app.setStyleSheet(build_app_qss(get_palette(theme)))
            dlg = ClipPreviewDialog(
                st.get_item(ids["yt"]), image_path=None, palette=get_palette(theme), lang=lang, auto_paste=True
            )
            dlg.show()
            app.processEvents()
            dlg.grab().save(str(out_dir / f"{name}.png"))
            dlg.close()

        st.close()
    print(f"Saved screenshots into {out_dir}")


if __name__ == "__main__":
    main()
