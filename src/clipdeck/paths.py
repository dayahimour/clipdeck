"""XDG-compliant filesystem paths for ClipDeck.

Clipboard history routinely contains secrets (passwords, tokens, private
messages), so every directory ClipDeck owns is created — and kept — private to
the current user (mode 0700), symlinked paths are refused, and sensitive files
are locked to owner-only (mode 0600).
"""

from __future__ import annotations

import os
import stat
import tempfile
from pathlib import Path

from clipdeck import __app_id__

PRIVATE_DIR_MODE = 0o700
PRIVATE_FILE_MODE = 0o600


def _private_dir(path: Path) -> Path:
    """Create `path` (and parents) and make sure it is a real directory owned only by the user."""
    if path.is_symlink():
        raise PermissionError(f"Refusing symlinked directory: {path}")
    path.mkdir(parents=True, exist_ok=True, mode=PRIVATE_DIR_MODE)
    st = path.lstat()
    if stat.S_ISLNK(st.st_mode) or not stat.S_ISDIR(st.st_mode):
        raise PermissionError(f"{path} is not a real directory")
    if hasattr(os, "getuid") and st.st_uid != os.getuid():
        # Someone else pre-created this directory (e.g. a squatted /tmp name): refuse it.
        raise PermissionError(f"{path} is not owned by the current user")
    if (st.st_mode & 0o777) != PRIVATE_DIR_MODE:
        try:
            path.chmod(PRIVATE_DIR_MODE)
        except OSError:
            pass
    return path


def enforce_private_file(path: Path) -> None:
    """Ensure an existing file is not a symlink, is owned by current user, and has mode 0600."""
    try:
        st = path.lstat()
    except FileNotFoundError:
        return
    if stat.S_ISLNK(st.st_mode):
        raise PermissionError(f"Refusing symlinked file: {path}")
    if hasattr(os, "getuid") and st.st_uid != os.getuid():
        raise PermissionError(f"{path} is not owned by the current user")
    if (st.st_mode & 0o777) != PRIVATE_FILE_MODE:
        try:
            path.chmod(PRIVATE_FILE_MODE)
        except OSError:
            pass


def _xdg(var: str, fallback: Path) -> Path:
    raw = os.environ.get(var, "").strip()
    # The XDG spec says relative paths must be ignored.
    if raw and os.path.isabs(raw):
        return Path(raw)
    return fallback


def config_dir() -> Path:
    """Return user config directory (~/.config/clipdeck)."""
    return _private_dir(_xdg("XDG_CONFIG_HOME", Path.home() / ".config") / __app_id__)


def data_dir() -> Path:
    """Return user data directory (~/.local/share/clipdeck)."""
    return _private_dir(_xdg("XDG_DATA_HOME", Path.home() / ".local" / "share") / __app_id__)


def images_dir() -> Path:
    """Return directory where captured clipboard images are stored."""
    return _private_dir(data_dir() / "images")


def thumbnails_dir() -> Path:
    """Return directory where pre-rendered image thumbnails are stored."""
    return _private_dir(data_dir() / "thumbnails")


def database_path() -> Path:
    """Return SQLite database file path."""
    return data_dir() / "history.db"


def config_file_path() -> Path:
    """Return JSON settings file path."""
    return config_dir() / "settings.json"


def autostart_file_path() -> Path:
    """Return XDG autostart desktop file path."""
    return _xdg("XDG_CONFIG_HOME", Path.home() / ".config") / "autostart" / f"{__app_id__}.desktop"


def runtime_dir() -> Path:
    """Return a private per-user runtime directory for sockets.

    Prefers $XDG_RUNTIME_DIR (tmpfs, 0700, owned by the user). Falls back to a
    private folder under the temp dir — never a shared, guessable /tmp name.
    """
    base = _xdg("XDG_RUNTIME_DIR", Path())
    if str(base) not in ("", ".") and base.is_dir() and not base.is_symlink() and os.access(base, os.W_OK):
        return _private_dir(base / __app_id__)
    uid = os.getuid() if hasattr(os, "getuid") else 0
    return _private_dir(Path(tempfile.gettempdir()) / f"{__app_id__}-{uid}")


def ipc_server_name() -> str:
    """Return the full path of the per-user IPC socket for single-instance communication."""
    return str(runtime_dir() / "ipc.sock")
