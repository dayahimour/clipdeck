"""Headless PyQt6 UI smoke tests for the window, preview, settings, and tray icon."""

from __future__ import annotations

import os
from pathlib import Path

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from PyQt6.QtGui import QColor, QImage
from PyQt6.QtWidgets import QApplication

from clipdeck.config import AppConfig
from clipdeck.monitor import make_thumbnail_png, qimage_to_png_bytes
from clipdeck.platform import SessionInfo
from clipdeck.storage import ClipStorage
from clipdeck.ui.popup import ClipPopupWindow
from clipdeck.ui.preview_dialog import ClipPreviewDialog
from clipdeck.ui.settings_dialog import SettingsDialog
from clipdeck.ui.theme import get_palette


def _get_app() -> QApplication:
    app = QApplication.instance()
    if app is None:
        app = QApplication([])
    return app


def test_popup_and_dialogs_smoke(tmp_path: Path):
    _app = _get_app()
    storage = ClipStorage(
        db_path=tmp_path / "ui.db",
        img_dir=tmp_path / "images",
        thumb_dir=tmp_path / "thumbs",
    )
    try:
        t1 = storage.add_text("مرحباً بك في ClipDeck — تجربة سلسة", now=100.0)
        t2 = storage.add_text("https://github.com/open-source/clipdeck", now=110.0)
        t3 = storage.add_text("#4F8CFF", now=120.0)
        assert t1 and t2 and t3
        storage.toggle_pin(t1.id, now=125.0)

        img = QImage(160, 100, QImage.Format.Format_ARGB32)
        img.fill(QColor("#4F8CFF"))
        img_item = storage.add_image(
            qimage_to_png_bytes(img), 160, 100, thumb_bytes=make_thumbnail_png(img), now=130.0
        )
        assert img_item is not None

        cfg = AppConfig(language="ar", theme="dark")
        popup = ClipPopupWindow(storage, cfg)
        assert len(popup.rows) == 4
        assert popup.rows[0].item.id == t1.id  # pinned item first

        # Filter tabs
        popup.set_filter("pinned")
        assert len(popup.rows) == 1
        popup.set_filter("image")
        assert len(popup.rows) == 1
        popup.set_filter("text")
        assert len(popup.rows) == 3
        popup.set_filter("all")
        assert len(popup.rows) == 4

        # Live search (debounced in the UI -> refresh explicitly here)
        popup.search_input.setText("github")
        popup.refresh_list(reset_scroll=True)
        assert len(popup.rows) == 1
        popup.search_input.clear()
        popup.refresh_list(reset_scroll=True)
        assert len(popup.rows) == 4

        # In-place copy feedback never reorders rows
        order_before = [r.item.id for r in popup.rows]
        popup.mark_item_copied(t2.id, t2.content_hash)
        assert [r.item.id for r in popup.rows] == order_before
        t2_row = next(r for r in popup.rows if r.item.id == t2.id)
        assert not t2_row.meta_accent.isHidden()

        # Items pending deletion (undo window) are hidden from the list
        popup.set_hidden_ids_provider(lambda: [t3.id])
        popup.refresh_list()
        assert t3.id not in [r.item.id for r in popup.rows]
        popup.set_hidden_ids_provider(lambda: [])
        popup.refresh_list()
        assert len(popup.rows) == 4

        # Switch live to English + light theme
        popup.apply_config(AppConfig(language="en", theme="light"))
        assert len(popup.rows) == 4

        # Paused strip
        popup.set_paused(True)
        assert not popup.status_wrap.isHidden()
        popup.set_paused(False)
        assert popup.status_wrap.isHidden()

        # Preview dialogs (text + image)
        p_txt = ClipPreviewDialog(t2, image_path=None, palette=get_palette("dark"), lang="ar", auto_paste=True)
        p_img = ClipPreviewDialog(
            img_item,
            image_path=storage.resolve_image_path(img_item),
            palette=get_palette("light"),
            lang="en",
            auto_paste=False,
        )
        assert p_txt.windowTitle()
        assert p_img.windowTitle()

        # Settings: sidebar with four pages; global recorders disabled on Wayland
        x11 = SessionInfo("x11", "XFCE", True, True, False, False)
        settings = SettingsDialog(cfg, storage, x11, get_palette("dark"))
        assert settings.stack.count() == 4
        assert settings._recorders["global_toggle"].isEnabled()
        wl = SessionInfo("wayland", "GNOME", False, False, True, False)
        settings_wl = SettingsDialog(cfg, storage, wl, get_palette("light"))
        assert not settings_wl._recorders["global_toggle"].isEnabled()

        for w in (p_txt, p_img, settings, settings_wl, popup):
            w.close()
    finally:
        storage.close()


def test_popup_renders_lazily(tmp_path: Path):
    _get_app()
    storage = ClipStorage(tmp_path / "lazy.db", tmp_path / "i", tmp_path / "t")
    try:
        for i in range(150):
            storage.add_text(f"entry number {i}", max_items=500, now=1000.0 + i)
        popup = ClipPopupWindow(storage, AppConfig(language="en", theme="dark"))
        assert len(popup.rows) == ClipPopupWindow.PAGE_SIZE
        popup._set_selected_index(len(popup.rows) - 1)
        assert len(popup.rows) > ClipPopupWindow.PAGE_SIZE
        popup.close()
    finally:
        storage.close()


def test_tray_and_app_icons_render_at_native_sizes():
    _get_app()
    from clipdeck.ui.theme import app_icon, tray_icon

    for paused in (False, True):
        sizes = {(s.width(), s.height()) for s in tray_icon(paused).availableSizes()}
        assert {(16, 16), (22, 22), (24, 24), (32, 32)} <= sizes
    assert not app_icon().pixmap(48, 48).isNull()


def test_tray_menu_is_populated_before_it_is_shown(tmp_path: Path):
    """D-Bus panels read the menu layout up front; it must never be empty."""
    _get_app()
    from clipdeck.ui.tray import ClipTrayIcon

    storage = ClipStorage(tmp_path / "tray.db", tmp_path / "i", tmp_path / "t")
    try:
        storage.add_text("first & second", now=1.0)
        tray = ClipTrayIcon(storage, AppConfig(language="en", theme="dark"))
        labels = [a.text() for a in tray.contextMenu().actions() if not a.isSeparator()]
        assert "Open ClipDeck" in labels
        assert "first && second" in labels  # '&' escaped, not eaten as a mnemonic
        assert "Quit" in labels

        tray.set_hidden_ids_provider(lambda: [storage.list_items()[0].id])
        tray._rebuild_menu()
        labels = [a.text() for a in tray.contextMenu().actions()]
        assert "first && second" not in labels
    finally:
        storage.close()
