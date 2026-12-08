"""Privacy & hardening tests: private directories, IPC socket location, secret skipping."""

from __future__ import annotations

import os
import stat
from pathlib import Path

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from PyQt6.QtCore import QMimeData
from PyQt6.QtWidgets import QApplication

from clipdeck import paths
from clipdeck.config import AppConfig
from clipdeck.monitor import ClipboardMonitor, is_secret_mime
from clipdeck.storage import ClipStorage


def _app() -> QApplication:
    return QApplication.instance() or QApplication([])


def test_data_and_config_dirs_are_private(tmp_path: Path, monkeypatch):
    monkeypatch.setenv("XDG_DATA_HOME", str(tmp_path / "data"))
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path / "cfg"))
    pre = tmp_path / "data" / "clipdeck"
    pre.mkdir(parents=True)
    pre.chmod(0o755)  # pre-existing install with loose permissions gets tightened
    for d in (paths.data_dir(), paths.images_dir(), paths.thumbnails_dir(), paths.config_dir()):
        assert stat.S_IMODE(d.stat().st_mode) == 0o700, d


def test_relative_xdg_paths_are_ignored(monkeypatch, tmp_path: Path):
    monkeypatch.setenv("HOME", str(tmp_path))
    monkeypatch.setenv("XDG_DATA_HOME", "relative/dir")
    assert paths.data_dir() == tmp_path / ".local" / "share" / "clipdeck"


def test_ipc_socket_lives_in_private_runtime_dir(monkeypatch, tmp_path: Path):
    run = tmp_path / "run"
    run.mkdir(mode=0o700)
    monkeypatch.setenv("XDG_RUNTIME_DIR", str(run))
    name = paths.ipc_server_name()
    assert name.startswith(str(run))
    assert stat.S_IMODE(Path(name).parent.stat().st_mode) == 0o700


def test_secret_mime_hints():
    assert is_secret_mime(["text/plain", "x-kde-passwordManagerHint"])
    assert is_secret_mime(["application/x-nspasteboard-concealed-type"])
    assert not is_secret_mime(["text/plain", "text/html"])


def test_monitor_skips_password_manager_content(tmp_path: Path):
    app = _app()
    storage = ClipStorage(tmp_path / "s.db", tmp_path / "i", tmp_path / "t")
    try:
        mon = ClipboardMonitor(storage, AppConfig())
        skipped: list[bool] = []
        mon.secret_skipped.connect(lambda: skipped.append(True))

        mime = QMimeData()
        mime.setText("hunter2-super-secret")
        mime.setData("x-kde-passwordManagerHint", b"secret")
        app.clipboard().setMimeData(mime)
        mon._process_clipboard()
        assert storage.get_stats().total_items == 0
        assert skipped

        normal = QMimeData()
        normal.setText("just a normal note")
        app.clipboard().setMimeData(normal)
        mon._process_clipboard()
        assert storage.get_stats().total_items == 1
    finally:
        storage.close()


def test_stored_file_names_cannot_escape_storage(tmp_path: Path):
    storage = ClipStorage(tmp_path / "s.db", tmp_path / "i", tmp_path / "t")
    try:
        assert storage._safe_child(tmp_path / "i", "../../etc/passwd") is None
        assert storage._safe_child(tmp_path / "i", "/etc/passwd") is None
        assert storage._safe_child(tmp_path / "i", "abc.png") == tmp_path / "i" / "abc.png"
    finally:
        storage.close()
