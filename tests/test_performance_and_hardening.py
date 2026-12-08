"""Hardening, security, memory-bound, and large-payload regression tests."""

from __future__ import annotations

import os
from pathlib import Path
import sqlite3
import stat
import subprocess
import sys
import time

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from PyQt6.QtGui import QColor, QImage
from PyQt6.QtWidgets import QApplication

from clipdeck import paths
from clipdeck.app import ClipDeckApp
from clipdeck.config import AppConfig
from clipdeck.ipc import SingleInstanceServer, send_ipc_command
from clipdeck.linkclean import clean_links_in_text, clean_url, has_cleanable_links, platform_of
from clipdeck.monitor import MAX_IMAGE_PIXELS, ClipboardMonitor, qimage_to_png_bytes
from clipdeck.platform import SessionInfo
from clipdeck.storage import ClipStorage, classify_text, make_text_preview, text_metrics
from clipdeck.ui.popup import ClipPopupWindow
from clipdeck.ui.preview_dialog import ClipPreviewDialog, _PREVIEW_CHAR_CAP
from clipdeck.ui.theme import get_palette
from clipdeck.ui.tray import ClipTrayIcon, _menu_label


def _app() -> QApplication:
    return QApplication.instance() or QApplication(["clipdeck-tests"])


def test_huge_text_storage_summary_and_ui_stay_fast_and_bounded(tmp_path: Path):
    """A 3 MB text payload must not be loaded in full by UI list/tray queries or freeze Preview."""
    _app()
    st = ClipStorage(tmp_path / "huge.db", tmp_path / "i", tmp_path / "t")
    try:
        # 3 MB multi-line payload with a unique needle near the very end.
        line = "2026-12-08 INFO worker processed batch item_status=ok latency_ms=4\n"
        huge = (line * 45_000) + "FINAL_NEEDLE_TOKEN_42\n"
        assert len(huge) > 3_000_000

        t0 = time.perf_counter()
        chars, lines = text_metrics(huge)
        assert chars == len(huge)
        assert lines == 45_001
        assert classify_text(huge) == "text"
        prev = make_text_preview(huge)
        assert prev.endswith("…") and len(prev) <= 320

        inserted = st.add_text(huge, now=100.0)
        dt_insert = time.perf_counter() - t0
        assert inserted is not None
        assert dt_insert < 0.5, f"Huge text insert too slow: {dt_insert:.3f}s"
        # Large insert returns a lightweight summary item, while get_item returns full payload.
        assert inserted.text_content is not None and len(inserted.text_content) <= 1024
        full = st.get_item(inserted.id)
        assert full is not None and full.text_content == huge

        # UI summary query truncates text_content in SQLite instead of loading 3 MB into RAM.
        summary_rows = st.list_items(summary_only=True)
        assert len(summary_rows) == 1
        assert summary_rows[0].text_content is not None
        assert len(summary_rows[0].text_content) <= 1024
        assert summary_rows[0].char_count == len(huge)
        assert summary_rows[0].line_count == 45_001

        # Searching a token at byte ~3,000,000 extracts a compact window around the hit in SQLite.
        hits = st.list_items(search="FINAL_NEEDLE_TOKEN_42", summary_only=True)
        assert len(hits) == 1
        assert hits[0].text_content is not None
        assert "FINAL_NEEDLE_TOKEN_42" in hits[0].text_content
        assert len(hits[0].text_content) <= 400

        # Tray, Popup, and Preview open instantaneously on 3 MB items.
        t1 = time.perf_counter()
        cfg = AppConfig(language="ar", theme="dark")
        tray = ClipTrayIcon(st, cfg)
        popup = ClipPopupWindow(st, cfg)
        assert len(popup.rows) == 1
        assert "45001" in popup.rows[0].meta.full_text()

        dlg = ClipPreviewDialog(full, image_path=None, palette=get_palette("dark"), lang="ar", auto_paste=False)
        dt_ui = time.perf_counter() - t1
        assert dt_ui < 0.5, f"UI build on 3 MB text too slow: {dt_ui:.3f}s"
        from PyQt6.QtWidgets import QPlainTextEdit

        editor = dlg.findChild(QPlainTextEdit)
        assert editor is not None
        assert len(editor.toPlainText()) == _PREVIEW_CHAR_CAP
        dlg.close()
        popup.close()
        tray.hide()
        # Destroy the tray (and its pending rebuild timer) before the DB closes, so a
        # deferred menu rebuild can't fire against a closed connection in a later test.
        tray.deleteLater()
        from PyQt6.QtCore import QCoreApplication, QEvent

        QCoreApplication.sendPostedEvents(None, QEvent.Type.DeferredDelete)
    finally:
        st.close()


def test_link_extraction_linear_on_large_text_and_oversized_url_capped():
    """`_find_links` must run in O(N log M) without quadratic stalls, and huge URLs are ignored."""
    oversized_url = "https://x.com/user/status/123?" + ("a=1&" * 5000)
    assert len(oversized_url) > 8192
    assert clean_url(oversized_url) is None
    assert platform_of(oversized_url) is None

    # 1,500 dirty links interleaved with 60,000 words (previously O(N*M) ~90M checks).
    chunk = "watch https://youtu.be/dQw4w9WgXcQ?si=TRACKER&t=10 and read some normal words here "
    big_doc = chunk * 1500
    t0 = time.perf_counter()
    assert has_cleanable_links(big_doc) is True
    dt_check = time.perf_counter() - t0
    assert dt_check < 0.05, f"has_cleanable_links should early-exit in <50ms, took {dt_check:.3f}s"

    t1 = time.perf_counter()
    cleaned, count = clean_links_in_text(big_doc)
    dt_clean = time.perf_counter() - t1
    assert count == 1500
    assert "si=TRACKER" not in cleaned
    assert dt_clean < 0.8, f"clean_links_in_text too slow: {dt_clean:.3f}s"


def test_long_dotless_blob_does_not_backtrack():
    """A 200 KB base64-like blob without dots or spaces must scan in linear time."""
    from clipdeck.linkclean import _find_links

    blob = "QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVo" * 6000
    t0 = time.perf_counter()
    assert _find_links(blob) == []
    assert has_cleanable_links(blob) is False
    assert time.perf_counter() - t0 < 0.1


def test_nul_bytes_sanitized_for_storage_and_dbus_tray(tmp_path: Path):
    """Embedded NUL bytes must never corrupt SQLite entries or D-Bus tray menu labels."""
    assert "\x00" not in _menu_label("hello\x00world & friends")
    assert _menu_label("hello\x00world & friends") == "helloworld && friends"

    st = ClipStorage(tmp_path / "nul.db", tmp_path / "i", tmp_path / "t")
    try:
        assert st.add_text("\x00\x00   \x00") is None
        item = st.add_text("alpha\x00beta", now=1.0)
        assert item is not None
        assert item.text_content == "alphabeta"
    finally:
        st.close()


def test_sqlite_secure_delete_erases_deleted_secrets_from_disk(tmp_path: Path):
    """Deleted clipboard items must be overwritten on disk, not left in SQLite free pages."""
    db_file = tmp_path / "sec.db"
    st = ClipStorage(db_file, tmp_path / "i", tmp_path / "t")
    secret = b"TOP_SECRET_RECOVERY_TOKEN_99441122_DO_NOT_LEAK"
    try:
        item = st.add_text(secret.decode("ascii"), now=10.0)
        assert item is not None
        st.delete_item(item.id)
        st.clear_all()
    finally:
        st.close()

    for candidate in (db_file, Path(f"{db_file}-wal"), Path(f"{db_file}-shm")):
        if candidate.exists():
            raw = candidate.read_bytes()
            assert secret not in raw, f"Deleted secret still present in {candidate.name}!"


def test_strict_0600_file_permissions_and_symlink_rejection(tmp_path: Path, monkeypatch):
    """Database, settings, and stored images must be owner-only (0600), and symlinks refused."""
    db_file = tmp_path / "perm.db"
    st = ClipStorage(db_file, tmp_path / "img", tmp_path / "thumb")
    try:
        assert stat.S_IMODE(db_file.stat().st_mode) == 0o600
        img = QImage(32, 32, QImage.Format.Format_ARGB32)
        img.fill(QColor("#F0764F"))
        png = qimage_to_png_bytes(img)

        thumb_calls = 0

        def _make_thumb() -> bytes:
            nonlocal thumb_calls
            thumb_calls += 1
            return png

        saved = st.add_image(png, 32, 32, thumb_bytes=_make_thumb, now=1.0)
        assert saved is not None and thumb_calls == 1
        img_path = st.resolve_image_path(saved)
        thumb_path = st.resolve_thumb_path(saved)
        assert img_path is not None and thumb_path is not None
        assert stat.S_IMODE(img_path.stat().st_mode) == 0o600
        assert stat.S_IMODE(thumb_path.stat().st_mode) == 0o600

        # Re-copying an existing image with intact files on disk must NOT re-run thumb factory.
        saved_again = st.add_image(png, 32, 32, thumb_bytes=_make_thumb, now=2.0)
        assert saved_again is not None and saved_again.id == saved.id
        assert thumb_calls == 1

        # Tampered traversal path in DB on duplicate add_image must not escape img_dir.
        con = sqlite3.connect(db_file)
        con.execute("UPDATE clips SET image_path = '../../escaped.png' WHERE id = ?", (saved.id,))
        con.commit()
        con.close()
        escaped = tmp_path.parent / "escaped.png"
        st.add_image(png, 32, 32, thumb_bytes=_make_thumb, now=3.0)
        assert not escaped.exists()
    finally:
        st.close()

    # Symlinked data dir is refused by paths._private_dir.
    real_target = tmp_path / "real"
    real_target.mkdir()
    sym_dir = tmp_path / "sym_clipdeck"
    sym_dir.symlink_to(real_target)
    try:
        paths._private_dir(sym_dir)
        raise AssertionError("Expected PermissionError on symlinked directory")
    except PermissionError:
        pass


def test_image_pixel_bomb_rejected(tmp_path: Path):
    """Images exceeding MAX_IMAGE_PIXELS are rejected before fingerprinting or PNG encoding."""
    _app()
    st = ClipStorage(tmp_path / "b.db", tmp_path / "i", tmp_path / "t")
    try:
        mon = ClipboardMonitor(st, AppConfig())

        class _FakeBombImage:
            def isNull(self) -> bool:
                return False

            def width(self) -> int:
                return 10_000

            def height(self) -> int:
                return (MAX_IMAGE_PIXELS // 10_000) + 100

        assert mon._capture_image(_FakeBombImage()) is False  # type: ignore[arg-type]
        assert st.get_stats().total_items == 0
    finally:
        st.close()


def test_ipc_client_imports_zero_qt_and_enforces_0600_socket(tmp_path: Path, monkeypatch):
    """`send_ipc_command` must work without importing PyQt6 and use a 0600 Unix socket."""
    _app()
    monkeypatch.setenv("XDG_RUNTIME_DIR", str(tmp_path))
    sock_path = str(tmp_path / "test_ipc.sock")
    srv = SingleInstanceServer(server_name=sock_path)
    srv.set_status_provider(lambda: "ClipDeck OK")
    received: list[str] = []
    srv.command_received.connect(received.append)
    assert srv.start() is True
    try:
        assert stat.S_IMODE(Path(sock_path).lstat().st_mode) == 0o600
        # Second server on active socket refuses to steal it.
        srv2 = SingleInstanceServer(server_name=sock_path)
        assert srv2.start() is False

        # Subprocess client test: verify PyQt6 is NOT loaded by CLI IPC client.
        src_dir = str(Path(__file__).resolve().parent.parent / "src")
        code = (
            "import sys\n"
            "from clipdeck.ipc import send_ipc_command\n"
            "assert 'PyQt6' not in sys.modules, f'Unexpected Qt import: {list(sys.modules)}'\n"
            f"print('NO_QT_OK')\n"
        )
        out = subprocess.check_output(
            [sys.executable, "-c", code],
            env={**os.environ, "PYTHONPATH": src_dir},
            text=True,
        ).strip()
        assert out == "NO_QT_OK"

        # In-process roundtrip while pumping Qt event loop via background client thread.
        import threading

        results: dict[str, tuple[bool, str]] = {}

        def _client_calls() -> None:
            results["ping"] = send_ipc_command("ping", server_name=sock_path)
            results["status"] = send_ipc_command("status", server_name=sock_path)
            results["toggle"] = send_ipc_command("toggle", server_name=sock_path)
            results["bad"] = send_ipc_command("evil_cmd", server_name=sock_path)

        t = threading.Thread(target=_client_calls)
        t.start()
        deadline = time.monotonic() + 2.0
        while t.is_alive() and time.monotonic() < deadline:
            QApplication.processEvents()
            time.sleep(0.005)
        t.join(timeout=1.0)

        assert results["ping"] == (True, "pong")
        assert results["status"] == (True, "ClipDeck OK")
        assert results["toggle"] == (True, "ok")
        assert results["bad"] == (True, "error: unknown command")
        assert received == ["toggle"]
    finally:
        srv.stop()
        assert not Path(sock_path).exists()


def test_lazy_popup_scoped_event_filter_and_hibernation(tmp_path: Path, monkeypatch):
    """Background start pre-builds the popup off the startup path; the global eventFilter
    is attached only while visible; idle release drops rows but keeps the window (instant open)."""
    qt_app = _app()
    monkeypatch.setenv("XDG_DATA_HOME", str(tmp_path / "data"))
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path / "cfg"))
    monkeypatch.setenv("XDG_RUNTIME_DIR", str(tmp_path / "run"))
    (tmp_path / "run").mkdir(mode=0o700)

    headless_session = SessionInfo("unknown", "XFCE", False, False, False, False)
    ctrl = ClipDeckApp(qt_app, show_on_start=False, session=headless_session)
    try:
        ctrl.storage.add_text("first clip")
        ctrl.storage.add_text("second clip")
        # 1) Background mode does not build the popup during construction…
        assert ctrl._popup is None
        # …but pre-warms it once idle, so the first Super+V doesn't pay for it.
        ctrl._prewarm_popup()
        popup = ctrl._popup
        assert popup is not None
        assert popup._app_filter_installed is False
        assert popup.rows == []

        # 2) The global eventFilter is attached ONLY while visible.
        ctrl.open_popup()
        QApplication.processEvents()
        assert popup._app_filter_installed is True
        assert len(popup.rows) == 2

        # 3) Hiding immediately detaches the global eventFilter.
        popup.hide()
        QApplication.processEvents()
        assert popup._app_filter_installed is False

        # 4) Idle release drops the rendered rows but keeps the window itself.
        ctrl._hibernate_ui()
        QApplication.processEvents()
        assert ctrl._popup is popup
        assert popup.rows == []
        ctrl.open_popup()
        QApplication.processEvents()
        assert len(popup.rows) == 2
        popup.hide()
    finally:
        ctrl.storage.close()


def test_summary_rows_keep_long_links_whole(tmp_path: Path):
    """List/tray summaries cap text at 1 KB, but a link row must keep its full URL (open/copy use it)."""
    st = ClipStorage(db_path=tmp_path / "h.db", img_dir=tmp_path / "i", thumb_dir=tmp_path / "t")
    try:
        long_url = "https://example.com/" + "a" * 3000
        st.add_text(long_url)
        st.add_text("x" * 5000)
        rows = {i.subtype: i for i in st.list_items(summary_only=True)}
        assert rows["url"].text_content == long_url
        assert len(rows["text"].text_content) == 1024
        hits = st.list_items(search="example", summary_only=True)
        assert hits[0].text_content == long_url
    finally:
        st.close()


def test_metrics_migration_matches_text_metrics(tmp_path: Path):
    """Pre-1.3 databases get char_count/line_count back-filled exactly like new captures."""
    db = tmp_path / "old.db"
    st = ClipStorage(db_path=db, img_dir=tmp_path / "i", thumb_dir=tmp_path / "t")
    samples = ["one line", "two\nlines\n\n\n", "  \n padded \n text \n  ", "a\r\nb\r\nc"]
    for s in samples:
        st.add_text(s)
    st.close()
    # Simulate a v1.2 database: drop the new columns' values.
    con = sqlite3.connect(db)
    con.execute("ALTER TABLE clips DROP COLUMN char_count")
    con.execute("ALTER TABLE clips DROP COLUMN line_count")
    con.commit()
    con.close()

    st = ClipStorage(db_path=db, img_dir=tmp_path / "i", thumb_dir=tmp_path / "t")
    try:
        for item in st.list_items():
            assert (item.char_count, item.line_count) == text_metrics(item.text_content), item.text_content
    finally:
        st.close()


def test_ipc_quit_command_stopping_the_server_mid_loop(tmp_path: Path):
    """`clipdeck --quit` stops the server from inside its accept loop; that must not raise."""
    import socket

    _app()
    sock_path = str(tmp_path / "quit.sock")
    srv = SingleInstanceServer(server_name=sock_path)
    srv.command_received.connect(lambda cmd: srv.stop() if cmd == "quit" else None)
    assert srv.start() is True
    client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        client.connect(sock_path)
        client.sendall(b"quit\n")
        srv._on_ready()  # handles "quit", which stops the server mid-loop
        client.settimeout(1.0)
        assert client.recv(64) == b"ok\n"
    finally:
        client.close()
        srv.stop()
    assert not Path(sock_path).exists()
