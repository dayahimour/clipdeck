"""End-to-end link cleaning on capture: storage, clipboard rewrite, settings, migration, UI."""

from __future__ import annotations

import sqlite3
from pathlib import Path

from PyQt6.QtCore import QMimeData
from PyQt6.QtWidgets import QApplication

from clipdeck.config import AppConfig
from clipdeck.monitor import ClipboardMonitor
from clipdeck.storage import ClipStorage

DIRTY = "https://youtu.be/dQw4w9WgXcQ?si=SHAREID123&t=42"
CLEAN = "https://youtu.be/dQw4w9WgXcQ?t=42"


def _copy(text: str) -> None:
    mime = QMimeData()
    mime.setText(text)
    QApplication.clipboard().setMimeData(mime)


def _storage(tmp_path: Path) -> ClipStorage:
    return ClipStorage(tmp_path / "c.db", tmp_path / "i", tmp_path / "t")


def test_dirty_link_is_stored_clean_and_clipboard_rewritten(tmp_path: Path):
    st = _storage(tmp_path)
    try:
        mon = ClipboardMonitor(st, AppConfig())
        cleaned: list[int] = []
        mon.link_cleaned.connect(lambda _item, n: cleaned.append(n))
        _copy(DIRTY)
        mon._process_clipboard()
        items = st.list_items()
        assert len(items) == 1
        assert items[0].text_content == CLEAN
        assert items[0].original_text == DIRTY
        assert items[0].trackers_removed == 1
        assert QApplication.clipboard().text() == CLEAN
        assert cleaned == [1]
        assert st.get_stats().trackers_removed_total == 1

        # Our own rewrite must not be recorded as a second item.
        mon._process_clipboard()
        assert len(st.list_items()) == 1

        # The same video shared again with another share id is the same entry.
        _copy("https://youtu.be/dQw4w9WgXcQ?si=OTHER999&t=42")
        mon._last_fp = None
        mon._process_clipboard()
        assert len(st.list_items()) == 1
        assert st.get_stats().trackers_removed_total == 2
    finally:
        st.close()


def test_clean_without_touching_clipboard(tmp_path: Path):
    st = _storage(tmp_path)
    try:
        mon = ClipboardMonitor(st, AppConfig(clean_clipboard=False))
        _copy(DIRTY)
        mon._process_clipboard()
        assert st.list_items()[0].text_content == CLEAN
        assert QApplication.clipboard().text() == DIRTY
    finally:
        st.close()


def test_cleaning_disabled_keeps_link_as_copied(tmp_path: Path):
    st = _storage(tmp_path)
    try:
        mon = ClipboardMonitor(st, AppConfig(clean_links=False))
        _copy(DIRTY)
        mon._process_clipboard()
        item = st.list_items()[0]
        assert item.text_content == DIRTY and item.original_text is None
    finally:
        st.close()


def test_text_containing_links_is_never_rewritten(tmp_path: Path):
    st = _storage(tmp_path)
    try:
        mon = ClipboardMonitor(st, AppConfig())
        text = f"watch this {DIRTY} it's great"
        _copy(text)
        mon._process_clipboard()
        assert st.list_items()[0].text_content == text
        assert QApplication.clipboard().text() == text
    finally:
        st.close()


def test_old_database_is_migrated(tmp_path: Path):
    db = tmp_path / "old.db"
    con = sqlite3.connect(db)
    con.execute(
        """CREATE TABLE clips (id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, subtype TEXT NOT NULL DEFAULT 'text',
        content_hash TEXT NOT NULL UNIQUE, text_content TEXT, preview_text TEXT NOT NULL DEFAULT '', image_path TEXT,
        thumb_path TEXT, image_width INTEGER NOT NULL DEFAULT 0, image_height INTEGER NOT NULL DEFAULT 0,
        byte_size INTEGER NOT NULL DEFAULT 0, created_at REAL NOT NULL, updated_at REAL NOT NULL,
        pinned INTEGER NOT NULL DEFAULT 0, pinned_at REAL, copy_count INTEGER NOT NULL DEFAULT 1)"""
    )
    con.execute("INSERT INTO clips (kind, content_hash, text_content, created_at, updated_at) VALUES ('text','h','old',1,1)")
    con.commit()
    con.close()
    st = ClipStorage(db, tmp_path / "i", tmp_path / "t")
    try:
        old = st.list_items()[0]
        assert old.text_content == "old" and old.original_text is None and old.trackers_removed == 0
        st.add_text(CLEAN, original_text=DIRTY, trackers_removed=1)
        assert st.get_stats().trackers_removed_total == 1
        st.clear_all()
        assert st.get_stats().trackers_removed_total == 0
    finally:
        st.close()


def test_link_rows_and_preview_render(tmp_path: Path):
    from clipdeck.ui.popup import ClipPopupWindow
    from clipdeck.ui.preview_dialog import ClipPreviewDialog
    from clipdeck.ui.theme import get_palette

    st = _storage(tmp_path)
    try:
        item = st.add_text(CLEAN, original_text=DIRTY, trackers_removed=1)
        popup = ClipPopupWindow(st, AppConfig(language="en", theme="dark"))
        row = popup.rows[0]
        assert row._platform == "youtube"
        assert "YouTube" in row.meta.full_text() and "Tracking removed" in row.meta.full_text()
        dlg = ClipPreviewDialog(item, image_path=None, palette=get_palette("dark"), lang="ar", auto_paste=True)
        assert dlg.windowTitle()
        dlg.close()
        popup.close()
    finally:
        st.close()
