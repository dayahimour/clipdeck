"""Single-instance local IPC server & client (Unix domain socket via QtNetwork).

The socket lives in the user's private runtime directory (``$XDG_RUNTIME_DIR``)
and is created with owner-only access, so other local users can neither talk
to a running ClipDeck nor squat its socket name.
"""

from __future__ import annotations

from typing import Callable

from PyQt6.QtCore import QObject, pyqtSignal
from PyQt6.QtNetwork import QLocalServer, QLocalSocket

from clipdeck.paths import ipc_server_name

KNOWN_COMMANDS = frozenset({"toggle", "show", "hide", "pause", "settings", "quit"})
_MAX_COMMAND_BYTES = 64


def send_ipc_command(command: str, server_name: str | None = None, timeout_ms: int = 500) -> tuple[bool, str]:
    """Send a single-line command to an already-running ClipDeck instance."""
    name = server_name or ipc_server_name()
    socket = QLocalSocket()
    socket.connectToServer(name)
    if not socket.waitForConnected(timeout_ms):
        return False, ""

    socket.write((command.strip() + "\n").encode("utf-8"))
    socket.flush()
    socket.waitForBytesWritten(timeout_ms)

    reply = ""
    if socket.waitForReadyRead(timeout_ms):
        reply = bytes(socket.readAll()).decode("utf-8", errors="replace").strip()
    socket.disconnectFromServer()
    return True, reply


class SingleInstanceServer(QObject):
    """Listens for CLI commands (`toggle`, `pause`, `settings`, `quit`, `status`)."""

    command_received = pyqtSignal(str)

    def __init__(self, server_name: str | None = None, parent: QObject | None = None) -> None:
        super().__init__(parent)
        self.server_name = server_name or ipc_server_name()
        self._server = QLocalServer(self)
        self._server.setSocketOptions(QLocalServer.SocketOption.UserAccessOption)
        self._server.newConnection.connect(self._on_new_connection)
        self._status_provider: Callable[[], str] = lambda: "running"

    def set_status_provider(self, provider: Callable[[], str]) -> None:
        self._status_provider = provider

    def start(self) -> bool:
        """Start listening; removes a stale socket if a previous run crashed."""
        alive, _ = send_ipc_command("ping", server_name=self.server_name, timeout_ms=200)
        if alive:
            return False
        QLocalServer.removeServer(self.server_name)
        return self._server.listen(self.server_name)

    def stop(self) -> None:
        self._server.close()
        QLocalServer.removeServer(self.server_name)

    def _on_new_connection(self) -> None:
        while self._server.hasPendingConnections():
            client = self._server.nextPendingConnection()
            if client is None:
                continue
            client.waitForReadyRead(250)
            raw = bytes(client.read(_MAX_COMMAND_BYTES)).decode("utf-8", errors="replace").strip()
            if raw == "ping":
                resp = "pong"
            elif raw == "status":
                resp = self._status_provider()
            elif raw in KNOWN_COMMANDS:
                self.command_received.emit(raw)
                resp = "ok"
            else:
                resp = "error: unknown command"
            client.write((resp + "\n").encode("utf-8"))
            client.flush()
            client.waitForBytesWritten(200)
            client.disconnectFromServer()
            client.deleteLater()
