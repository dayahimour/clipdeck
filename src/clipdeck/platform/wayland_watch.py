"""Wayland background clipboard watcher using `wl-paste --watch` with zero Python threads."""

from __future__ import annotations

import os
import shutil
import subprocess

from PyQt6.QtCore import QObject, QSocketNotifier, pyqtSignal


class WaylandClipboardWatcher(QObject):
    """Watches Wayland clipboard updates in the background via `wl-paste --watch`.

    Integrates pipe file descriptors directly with `QSocketNotifier` on the main event
    loop — zero extra Python threads and zero polling.
    """

    clipboard_changed = pyqtSignal()

    def __init__(self, parent: QObject | None = None) -> None:
        super().__init__(parent)
        self._procs: list[subprocess.Popen] = []
        self._notifiers: list[QSocketNotifier] = []

    @staticmethod
    def is_supported() -> bool:
        return shutil.which("wl-paste") is not None

    def start(self) -> bool:
        if not self.is_supported():
            return False
        self.stop()
        for extra_args in ([], ["--type", "image/png"]):
            cmd = ["wl-paste", *extra_args, "--watch", "echo", "1"]
            try:
                proc = subprocess.Popen(
                    cmd,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.DEVNULL,
                )
            except OSError:
                continue
            if proc.stdout is None:
                proc.terminate()
                continue
            fd = proc.stdout.fileno()
            os.set_blocking(fd, False)
            notifier = QSocketNotifier(fd, QSocketNotifier.Type.Read, self)
            notifier.activated.connect(lambda _fd=fd, p=proc, n=notifier: self._on_pipe_ready(p, n))
            self._procs.append(proc)
            self._notifiers.append(notifier)
        return bool(self._procs)

    def _on_pipe_ready(self, proc: subprocess.Popen, notifier: QSocketNotifier) -> None:
        if proc.stdout is None:
            notifier.setEnabled(False)
            return
        try:
            data = os.read(proc.stdout.fileno(), 256)
        except BlockingIOError:
            return
        except OSError:
            notifier.setEnabled(False)
            return
        if not data:
            notifier.setEnabled(False)
            return
        if data.strip():
            self.clipboard_changed.emit()

    def stop(self) -> None:
        for notifier in self._notifiers:
            notifier.setEnabled(False)
            notifier.deleteLater()
        self._notifiers.clear()
        for proc in self._procs:
            try:
                if proc.stdout is not None:
                    proc.stdout.close()
            except OSError:
                pass
            try:
                proc.terminate()
                proc.wait(timeout=0.8)
            except Exception:
                try:
                    proc.kill()
                    proc.wait(timeout=0.2)
                except Exception:
                    pass
        self._procs.clear()
