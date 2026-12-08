"""Editing a clip's text in place: storage semantics, Undo, and the preview editor."""

from __future__ import annotations

import hashlib
import os
from pathlib import Path

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

import pytest
from PyQt6.QtCore import Qt
from PyQt6.QtTest import QTest
from PyQt6.QtWidgets import QApplication

from clipdeck.app import ClipDeckApp
from clipdeck.i18n import tr
from clipdeck.platform import SessionInfo
from clipdeck.storage import ClipStorage, text_metrics
from clipdeck.ui import preview_dialog as preview_mod
from clipdeck.ui.preview_dialog import ClipPreviewDialog
from clipdeck.ui.theme import get_palette


def _app() -> QApplication:
    return QApplication.instance() or QApplication(["clipdeck-tests"])


@pytest.fixture
def storage(tmp_path: Path):
    st = ClipStorage(db_path=tmp_path / "h.db", img_dir=tmp_path / "i", thumb_dir=tmp_path / "t")
    yield st
    st.close()


def _dialog(item, **kw) -> ClipPreviewDialog:
    _app()
    return ClipPreviewDialog(item, image_path=None, palette=get_palette("dark"), lang="ar", auto_paste=True, **kw)


# --------------------------------------------------------------------------- storage
def test_edit_recomputes_content_and_keeps_identity_and_position(storage: ClipStorage):
    a = storage.add_text("hello wrld", now=100.0)
    storage.add_text("another", now=200.0)
    storage.toggle_pin(a.id)

    edit = storage.edit_text(a.id, "def fix():\n    return {'x': 1}\n")
    assert edit is not None
    item = storage.get_item(a.id)
    assert item.id == a.id
    assert item.text_content == "def fix():\n    return {'x': 1}\n"
    assert item.content_hash == hashlib.sha256(b"text:" + item.text_content.encode()).hexdigest()
    assert item.byte_size == len(item.text_content.encode())
    assert item.subtype == "code"
    assert (item.char_count, item.line_count) == text_metrics(item.text_content)
    assert item.preview_text.startswith("def fix():")
    assert item.pinned is True or item.pinned == 1
    assert item.updated_at == 100.0  # editing is not copying: no reordering

    assert storage.edit_text(a.id, "https://example.com/page").item.subtype == "url"


def test_edit_refuses_blank_identical_and_images(storage: ClipStorage):
    a = storage.add_text("same")
    assert storage.edit_text(a.id, "same") is None
    assert storage.edit_text(a.id, "   \n\t") is None
    assert storage.edit_text(a.id, "\x00") is None
    assert storage.edit_text(999, "x") is None
    assert storage.get_item(a.id).text_content == "same"
    assert storage.edit_text(a.id, "sa\x00me!").item is not None
    assert storage.get_item(a.id).text_content == "same!"


def test_edit_into_existing_text_merges_and_undo_restores_both(storage: ClipStorage):
    a = storage.add_text("draft", now=100.0)
    b = storage.add_text("final", now=50.0)
    storage.add_text("final", now=60.0)  # b copied twice
    storage.toggle_pin(b.id)
    before_b = storage.get_item(b.id)

    edit = storage.edit_text(a.id, "final")
    assert edit is not None and edit.merged is not None
    assert storage.get_item(b.id) is None  # no duplicate rows
    merged = storage.get_item(a.id)
    assert merged.text_content == "final"
    assert merged.pinned  # pinned because the folded entry was
    assert merged.copy_count == 1 + before_b.copy_count
    assert len(storage.list_items()) == 1

    restored = storage.undo_edit(edit)
    assert restored is not None
    a2, b2 = storage.get_item(a.id), storage.get_item(b.id)
    assert a2.text_content == "draft" and not a2.pinned and a2.copy_count == 1
    assert b2 is not None and b2.text_content == "final" and b2.pinned and b2.copy_count == before_b.copy_count
    assert b2.updated_at == before_b.updated_at


def test_undo_survives_the_old_text_being_copied_again(storage: ClipStorage):
    a = storage.add_text("old text")
    edit = storage.edit_text(a.id, "new text")
    storage.add_text("old text")  # user re-copies the old text within the undo window
    assert storage.undo_edit(edit) is not None
    assert [i.text_content for i in storage.list_items()] == ["old text"]


def test_undo_after_delete_is_a_no_op(storage: ClipStorage):
    a = storage.add_text("x1")
    edit = storage.edit_text(a.id, "x2")
    storage.delete_item(a.id)
    assert storage.undo_edit(edit) is None


def test_cleaned_link_keeps_original_while_it_is_still_a_link(storage: ClipStorage):
    a = storage.add_text("https://youtu.be/abc", original_text="https://youtu.be/abc?si=TRACK", trackers_removed=1)
    storage.edit_text(a.id, "https://youtu.be/abc?t=42")
    item = storage.get_item(a.id)
    assert item.original_text == "https://youtu.be/abc?si=TRACK" and item.trackers_removed == 1
    storage.edit_text(a.id, "https://www.youtube.com/watch?v=abc&t=42")  # same platform, other host
    assert storage.get_item(a.id).original_text == "https://youtu.be/abc?si=TRACK"
    storage.edit_text(a.id, "watch this later")
    item = storage.get_item(a.id)
    assert item.subtype == "text" and item.original_text is None and item.trackers_removed == 0


def test_cleaned_link_edited_to_another_site_drops_original(storage: ClipStorage):
    a = storage.add_text("https://youtu.be/abc", original_text="https://youtu.be/abc?si=TRACK", trackers_removed=1)
    storage.edit_text(a.id, "https://github.com/dayahimour/clipdeck")
    item = storage.get_item(a.id)
    assert item.subtype == "url" and item.original_text is None and item.trackers_removed == 0


def test_large_text_round_trips_through_the_editor_without_truncation(storage: ClipStorage):
    big = "".join(f"line {i:06d} with some words\n" for i in range(22_000))  # ~600k chars
    assert len(big) > 500_000
    a = storage.add_text(big)
    item = storage.get_item(a.id)
    dlg = _dialog(item)
    try:
        # The view shows only the first 120k chars…
        assert len(dlg.editor.toPlainText()) == preview_mod._PREVIEW_CHAR_CAP
        saved: list[tuple[int, str]] = []
        dlg.edit_saved.connect(lambda cid, text: saved.append((cid, text)))
        dlg.enter_edit_mode()
        # …but editing loads every character first.
        assert dlg.editor.toPlainText() == big
        dlg.editor.moveCursor(dlg.editor.textCursor().MoveOperation.End)
        dlg.editor.insertPlainText("TAIL")
        dlg.save_edit()
        assert saved and saved[0][0] == a.id and saved[0][1] == big + "TAIL"
    finally:
        dlg.deleteLater()

    storage.edit_text(a.id, saved[0][1])
    assert storage.get_item(a.id).text_content == big + "TAIL"
    assert len(storage.list_items(summary_only=True)[0].text_content) <= 1024


# --------------------------------------------------------------------------- dialog
def test_dialog_edit_buttons_shortcuts_and_save_state(storage: ClipStorage):
    item = storage.get_item(storage.add_text("hello").id)
    dlg = _dialog(item)
    try:
        dlg.show()
        assert not dlg.is_editing
        QTest.keyClick(dlg.editor, Qt.Key.Key_E, Qt.KeyboardModifier.ControlModifier)
        assert dlg.is_editing
        assert not dlg.editor.isReadOnly()
        assert not dlg._save_btn.isEnabled()  # nothing changed yet
        QTest.keyClicks(dlg.editor, "!")
        assert dlg._save_btn.isEnabled()

        saved: list[str] = []
        dlg.edit_saved.connect(lambda _cid, text: saved.append(text))
        QTest.keyClick(dlg.editor, Qt.Key.Key_S, Qt.KeyboardModifier.ControlModifier)
        assert saved == ["!hello"]
    finally:
        dlg.deleteLater()


def test_dialog_save_disabled_when_blank_or_over_limit(storage: ClipStorage):
    item = storage.get_item(storage.add_text("abc").id)
    dlg = _dialog(item, max_chars=5, start_editing=True)
    try:
        assert dlg.is_editing

        def replace_all(text: str) -> None:  # like select-all + paste
            dlg.editor.selectAll()
            dlg.editor.insertPlainText(text)

        replace_all("")
        assert not dlg._save_btn.isEnabled()
        replace_all("123456")
        assert not dlg._save_btn.isEnabled()
        assert "5" in dlg._edit_hint.text()
        replace_all("12345")
        assert dlg._save_btn.isEnabled()
        replace_all("   \n  ")  # only whitespace: disabled, with the reason shown
        assert not dlg._save_btn.isEnabled()
        assert dlg._edit_hint.text() == tr("edit_empty", "ar")
    finally:
        dlg.deleteLater()


def test_cancel_and_escape_ask_before_discarding(storage: ClipStorage, monkeypatch):
    item = storage.get_item(storage.add_text("keep me").id)
    answers: list[bool] = []
    asked: list[str] = []

    def fake_ask(*args, **kwargs):
        asked.append(args[3])
        return answers.pop(0)

    monkeypatch.setattr(preview_mod.ConfirmDialog, "ask", staticmethod(fake_ask))
    dlg = _dialog(item, start_editing=True)
    try:
        dlg.show()
        dlg.editor.insertPlainText("CHANGED ")
        answers.append(False)  # "keep editing"
        QTest.keyClick(dlg.editor, Qt.Key.Key_Escape)
        assert dlg.is_editing and len(asked) == 1

        answers.append(True)  # "discard"
        dlg.cancel_edit()
        assert not dlg.is_editing
        assert dlg.editor.toPlainText() == "keep me"
        assert dlg.editor.isReadOnly()

        # Unmodified edits leave without asking.
        dlg.enter_edit_mode()
        dlg.cancel_edit()
        assert not dlg.is_editing and len(asked) == 2

        # Closing the window with unsaved edits asks too.
        dlg.enter_edit_mode()
        dlg.editor.insertPlainText("x")
        answers.append(False)
        dlg.reject()
        assert dlg.isVisible() and dlg.is_editing
    finally:
        answers.append(True)
        dlg.reject()
        dlg.deleteLater()


def test_crlf_text_keeps_its_line_endings(storage: ClipStorage):
    item = storage.get_item(storage.add_text("a\r\nb\r\nc").id)
    dlg = _dialog(item, start_editing=True)
    try:
        saved: list[str] = []
        dlg.edit_saved.connect(lambda _cid, text: saved.append(text))
        dlg.editor.moveCursor(dlg.editor.textCursor().MoveOperation.End)
        dlg.editor.insertPlainText("\nd")
        dlg.save_edit()
        assert saved == ["a\r\nb\r\nc\r\nd"]
    finally:
        dlg.deleteLater()


def test_crlf_clip_counts_restored_carriage_returns_against_the_limit(storage: ClipStorage):
    item = storage.get_item(storage.add_text("a\r\nb").id)  # 4 chars stored
    dlg = _dialog(item, max_chars=6, start_editing=True)
    try:
        saved: list[str] = []
        dlg.edit_saved.connect(lambda _cid, text: saved.append(text))
        dlg.editor.moveCursor(dlg.editor.textCursor().MoveOperation.End)
        dlg.editor.insertPlainText("\nc")  # editor shows 5 chars, but saving needs 7
        assert not dlg._save_btn.isEnabled()
        assert "6" in dlg._edit_hint.text()
        dlg._save_btn.setEnabled(True)  # even if forced, Save must not "succeed" silently
        dlg.save_edit()
        assert saved == [] and dlg.is_editing
        dlg.editor.textCursor().deletePreviousChar()  # "a\nb\n" → 6 chars as CRLF
        assert dlg._save_btn.isEnabled()
        dlg.save_edit()
        assert saved == ["a\r\nb\r\n"]
    finally:
        dlg.deleteLater()


def test_toast_drops_its_callback_when_hidden_early():
    from PyQt6.QtWidgets import QWidget

    from clipdeck.ui.widgets import Toast

    _app()
    host = QWidget()
    host.resize(300, 200)
    toast = Toast(host)
    big = "x" * 1_000_000
    host.show()
    toast.show_message("Saved", action_text="Undo", on_action=lambda b=big: None, duration_ms=5000)
    assert toast._callback is not None
    host.hide()  # the window closes mid-toast (Esc / paste)
    toast.hide()
    assert toast._callback is None and not toast._timer.isActive()
    host.deleteLater()


def test_monitor_falls_back_when_utf8_format_is_empty(storage: ClipStorage):
    from PyQt6.QtCore import QMimeData

    from clipdeck.config import AppConfig
    from clipdeck.monitor import ClipboardMonitor

    app = _app()
    mon = ClipboardMonitor(storage, AppConfig())
    mime = QMimeData()
    mime.setData("text/plain;charset=utf-8", b"")  # advertised, but empty
    mime.setData("text/plain", "from the next format".encode())
    app.clipboard().setMimeData(mime)
    mon._process_clipboard()
    assert [i.text_content for i in storage.list_items()] == ["from the next format"]
    mon.deleteLater()


def test_link_edit_swaps_diff_for_editor_and_back(storage: ClipStorage):
    a = storage.add_text("https://youtu.be/abc", original_text="https://youtu.be/abc?si=T", trackers_removed=1)
    dlg = _dialog(storage.get_item(a.id))
    try:
        assert dlg.editor is None and dlg._diff_box is not None
        dlg.enter_edit_mode()
        assert dlg.editor is not None and dlg.editor.toPlainText() == "https://youtu.be/abc"
        assert dlg._diff_box.isHidden()
        dlg.cancel_edit()
        assert dlg.editor is None and not dlg._diff_box.isHidden()
    finally:
        dlg.deleteLater()


def test_images_have_no_edit(storage: ClipStorage):
    from PyQt6.QtWidgets import QPushButton

    from clipdeck.i18n import tr

    item = storage.add_image(b"\x89PNG fake", 4, 4)
    dlg = _dialog(storage.get_item(item.id), start_editing=True)
    try:
        assert not dlg.is_editing
        labels = {b.text() for b in dlg.findChildren(QPushButton)}
        assert tr("btn_edit", "ar") not in labels
    finally:
        dlg.deleteLater()


# --------------------------------------------------------------------------- app
def test_app_saves_edit_and_undo_restores(tmp_path: Path, monkeypatch):
    qt_app = _app()
    monkeypatch.setenv("XDG_DATA_HOME", str(tmp_path / "data"))
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path / "cfg"))
    monkeypatch.setenv("XDG_RUNTIME_DIR", str(tmp_path / "run"))
    (tmp_path / "run").mkdir(mode=0o700)
    ctrl = ClipDeckApp(qt_app, show_on_start=False, session=SessionInfo("unknown", "XFCE", False, False, False, False))
    try:
        a = ctrl.storage.add_text("typo teh")
        ctrl.open_popup()
        QApplication.processEvents()
        ctrl._on_edit_saved(a.id, "typo the")
        assert ctrl.storage.get_item(a.id).text_content == "typo the"
        assert ctrl.popup.rows[0].item.text_content == "typo the"
        toast = ctrl.popup.toast
        assert toast.isVisible() and toast._callback is not None
        toast._on_action()  # click "Undo"
        assert ctrl.storage.get_item(a.id).text_content == "typo teh"
        assert ctrl.popup.rows[0].item.text_content == "typo teh"
        ctrl._on_edit_saved(a.id, "x" * (ctrl.config.max_text_chars + 1))
        assert ctrl.storage.get_item(a.id).text_content == "typo teh"
    finally:
        from PyQt6.QtCore import QCoreApplication, QEvent

        ctrl._hide_popup_if_open()
        if ctrl._popup is not None:
            ctrl._popup.deleteLater()
        # Destroy the controller and its children (clipboard monitor, tray and their
        # timers) before the DB closes, so nothing fires against it in later tests.
        ctrl.ipc.stop()
        ctrl.deleteLater()
        QCoreApplication.sendPostedEvents(None, QEvent.Type.DeferredDelete)
        ctrl.storage.close()
