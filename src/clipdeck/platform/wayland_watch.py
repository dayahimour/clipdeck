"""Wayland background clipboard watcher using `wl-paste --watch` when available."""

from __future__ import annotations

import shutil
import subprocess
import threading

from PyQt6.QtCore import QObject, pyqtSignal


class WaylandClipboardWatcher(QObject):
    """Watches Wayland clipboard updates in the background via `wl-paste --watch`.

    On wlroots/KDE Wayland compositors, background Qt windows do not always receive
    clipboard change notifications while unfocused. Running `wl-paste --watch` bridges
    that gap cleanly with zero polling.
    """

    clipboard_changed = pyqtSignal()

    def __init__(self, parent: QObject | None = None) -> None:
        super().__init__(parent)
        self._procs: list[subprocess.Popen] = []
        self._stop_event = threading.Event()

    @staticmethod
    def is_supported() -> bool:
        return shutil.which("wl-paste") is not None

    def start(self) -> bool:
        if not self.is_supported():
            return False
        self._stop_event.clear()
        for extra_args in ([], ["--type", "image/png"]):
            cmd = ["wl-paste", *extra_args, "--watch", "echo", "CHANGED"]
            try:
                proc = subprocess.Popen(
                    cmd,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.DEVNULL,
                    text=True,
                )
            except OSError:
                continue
            self._procs.append(proc)
            t = threading.Thread(target=self._reader_loop, args=(proc,), daemon=True)
            t.start()
        return bool(self._procs)

    def _reader_loop(self, proc: subprocess.Popen) -> None:
        if proc.stdout is None:
            return
        for line in proc.stdout:
            if self._stop_event.is_set():
                break
            if line.strip():
                self.clipboard_changed.emit()

    def stop(self) -> None:
        self._stop_event.set()
        for proc in self._procs:
            try:
                proc.terminate()
                proc.wait(timeout=1.0)
            except Exception:
                try:
                    proc.kill()
                except Exception:
                    pass
        self._procs.clear()
