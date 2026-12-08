"""Single-instance local IPC server & client via native Unix domain sockets.

Uses Python's standard ``socket.AF_UNIX`` (zero ``QtNetwork`` / ``libcrypto`` overhead)
with owner-only ``0600`` permissions inside ``$XDG_RUNTIME_DIR`` and Linux kernel
``SO_PEERCRED`` UID verification. ``send_ipc_command`` imports no Qt modules at all,
so ``clipdeck --toggle`` and ``clipdeck --status`` return in a few milliseconds.
"""

from __future__ import annotations

import os
import select
import socket
import stat
import struct
from pathlib import Path
from typing import TYPE_CHECKING, Callable

from clipdeck.paths import ipc_server_name, runtime_dir

if TYPE_CHECKING:
    from PyQt6.QtCore import QObject

KNOWN_COMMANDS = frozenset({"toggle", "show", "hide", "pause", "settings", "quit"})
_MAX_COMMAND_BYTES = 64
_MAX_REPLY_BYTES = 4096


def _resolve_socket_path(server_name: str | None) -> str:
    name = (server_name or "").strip()
    if not name:
        return ipc_server_name()
    if "/" in name:
        return name
    base = Path(name).name
    return str(runtime_dir() / f"{base}.sock")


def send_ipc_command(command: str, server_name: str | None = None, timeout_ms: int = 500) -> tuple[bool, str]:
    """Send a single-line command to an already-running ClipDeck instance (pure Python, no Qt)."""
    sock_path = _resolve_socket_path(server_name)
    if not os.path.exists(sock_path):
        return False, ""
    timeout_s = max(0.05, timeout_ms / 1000.0)
    client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        client.settimeout(timeout_s)
        client.connect(sock_path)
        client.sendall((command.strip() + "\n").encode("utf-8"))
        chunks: list[bytes] = []
        total = 0
        while total < _MAX_REPLY_BYTES:
            data = client.recv(min(1024, _MAX_REPLY_BYTES - total))
            if not data:
                break
            chunks.append(data)
            total += len(data)
            if b"\n" in data:
                break
        reply = b"".join(chunks).decode("utf-8", errors="replace").strip()
        return True, reply
    except OSError:
        return False, ""
    finally:
        try:
            client.close()
        except OSError:
            pass


def _is_server_listening(sock_path: str) -> bool:
    """Return True if a live process has `sock_path` open in LISTEN state.

    On Linux `AF_UNIX` stream sockets, `connect()` fails immediately with
    `ECONNREFUSED` when the previous owner crashed, and succeeds whenever a live
    server holds the listening descriptor — even if its main loop is temporarily busy.
    """
    if not os.path.exists(sock_path):
        return False
    probe = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        probe.settimeout(0.15)
        probe.connect(sock_path)
        try:
            probe.sendall(b"ping\n")
            probe.settimeout(0.05)
            probe.recv(32)
        except OSError:
            pass
        return True
    except (ConnectionRefusedError, FileNotFoundError):
        return False
    except OSError:
        return False
    finally:
        try:
            probe.close()
        except OSError:
            pass


def _peer_uid_matches(conn: socket.socket) -> bool:
    """Verify via kernel SO_PEERCRED that the connecting process belongs to our UID."""
    if not (hasattr(socket, "SO_PEERCRED") and hasattr(os, "getuid")):
        return True
    try:
        creds = conn.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, struct.calcsize("3i"))
        _pid, uid, _gid = struct.unpack("3i", creds)
        return uid == os.getuid()
    except OSError:
        return False


def _prepare_socket_path(sock_path: str) -> None:
    """Safely remove a stale Unix socket file while refusing symlinks or foreign files."""
    target = Path(sock_path)
    target.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    if target.is_symlink():
        raise PermissionError(f"Refusing symlinked IPC socket path: {target}")
    if target.exists():
        st = target.lstat()
        if hasattr(os, "getuid") and st.st_uid != os.getuid():
            raise PermissionError(f"IPC socket {target} is not owned by current user")
        if not stat.S_ISSOCK(st.st_mode):
            raise PermissionError(f"Refusing non-socket file at IPC path: {target}")
        target.unlink(missing_ok=True)


def _build_server_class():
    from PyQt6.QtCore import QObject, QSocketNotifier, pyqtSignal

    class SingleInstanceServer(QObject):
        """Listens for CLI commands (`toggle`, `pause`, `settings`, `quit`, `status`)."""

        command_received = pyqtSignal(str)

        def __init__(self, server_name: str | None = None, parent: QObject | None = None) -> None:
            super().__init__(parent)
            self.server_name = _resolve_socket_path(server_name)
            self._sock: socket.socket | None = None
            self._notifier: QSocketNotifier | None = None
            self._status_provider: Callable[[], str] = lambda: "running"

        def set_status_provider(self, provider: Callable[[], str]) -> None:
            self._status_provider = provider

        def start(self) -> bool:
            """Start listening; removes a stale socket only if no live process is listening."""
            if _is_server_listening(self.server_name):
                return False
            try:
                _prepare_socket_path(self.server_name)
                srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                srv.setblocking(False)
                old_umask = os.umask(0o077)
                try:
                    srv.bind(self.server_name)
                finally:
                    os.umask(old_umask)
                os.chmod(self.server_name, 0o600)
                srv.listen(8)
            except OSError:
                return False

            self._sock = srv
            self._notifier = QSocketNotifier(srv.fileno(), QSocketNotifier.Type.Read, self)
            self._notifier.activated.connect(self._on_ready)
            return True

        def stop(self) -> None:
            if self._notifier is not None:
                self._notifier.setEnabled(False)
                self._notifier.deleteLater()
                self._notifier = None
            if self._sock is not None:
                try:
                    self._sock.close()
                except OSError:
                    pass
                self._sock = None
            try:
                target = Path(self.server_name)
                if not target.is_symlink() and target.exists() and stat.S_ISSOCK(target.lstat().st_mode):
                    target.unlink(missing_ok=True)
            except OSError:
                pass

        def _on_ready(self, *_args) -> None:
            # Re-checked every iteration: handling "quit" stops the server (and clears
            # the socket) from inside this loop.
            while self._sock is not None:
                try:
                    conn, _ = self._sock.accept()
                except (BlockingIOError, OSError):
                    break
                try:
                    if not _peer_uid_matches(conn):
                        continue
                    conn.setblocking(False)
                    raw_bytes = b""
                    try:
                        raw_bytes = conn.recv(_MAX_COMMAND_BYTES)
                    except BlockingIOError:
                        r, _, _ = select.select([conn], [], [], 0.03)
                        if r:
                            try:
                                raw_bytes = conn.recv(_MAX_COMMAND_BYTES)
                            except OSError:
                                raw_bytes = b""
                    raw = raw_bytes.decode("utf-8", errors="replace").strip()
                    if raw == "ping":
                        resp = "pong"
                    elif raw == "status":
                        resp = self._status_provider()
                    elif raw in KNOWN_COMMANDS:
                        self.command_received.emit(raw)
                        resp = "ok"
                    else:
                        resp = "error: unknown command"
                    conn.settimeout(0.05)
                    conn.sendall((resp + "\n").encode("utf-8"))
                except OSError:
                    pass
                finally:
                    try:
                        conn.close()
                    except OSError:
                        pass

    return SingleInstanceServer


def __getattr__(name: str):
    if name == "SingleInstanceServer":
        cls = _build_server_class()
        globals()["SingleInstanceServer"] = cls
        return cls
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")


__all__ = ["KNOWN_COMMANDS", "SingleInstanceServer", "send_ipc_command"]
