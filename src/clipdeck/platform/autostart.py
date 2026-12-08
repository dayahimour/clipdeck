"""Autostart management for Linux desktops (systemd --user service or XDG .desktop)."""

from __future__ import annotations

import os
from pathlib import Path
import shutil
import subprocess
import sys

from clipdeck import __app_id__, __app_name__
from clipdeck.paths import autostart_file_path


def _systemd_user_dir() -> Path:
    base = Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config")
    return base / "systemd" / "user"


def _systemd_service_path() -> Path:
    return _systemd_user_dir() / f"{__app_id__}.service"


def _has_systemd_user() -> bool:
    if not shutil.which("systemctl"):
        return False
    try:
        res = subprocess.run(
            ["systemctl", "--user", "is-system-running"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=1.5,
        )
        return res.returncode in (0, 1)  # running or degraded
    except Exception:
        return False


def _quote_exec_arg(arg: str) -> str:
    """Quote an argument for a .desktop Exec= line (freedesktop spec)."""
    if arg and not any(c in arg for c in ' \t\n"\'\\><~|&;$*?#()`'):
        return arg
    escaped = arg.replace("\\", "\\\\").replace('"', '\\"').replace("`", "\\`").replace("$", "\\$")
    return f'"{escaped}"'


def _resolve_exec_command() -> str:
    cli_bin = shutil.which(__app_id__)
    if cli_bin:
        return _quote_exec_arg(cli_bin)
    local_bin = Path.home() / ".local" / "bin" / __app_id__
    if local_bin.exists():
        return _quote_exec_arg(str(local_bin))
    return f"{_quote_exec_arg(sys.executable)} -m clipdeck"


def _systemctl(*args: str) -> int:
    try:
        return subprocess.run(
            ["systemctl", "--user", *args],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=3,
            check=False,
        ).returncode
    except (OSError, subprocess.TimeoutExpired):
        return -1


def is_autostart_enabled() -> bool:
    """Check whether autostart is enabled without spawning `systemctl` on the common path."""
    svc = _systemd_service_path()
    if svc.exists():
        user_dir = _systemd_user_dir()
        unit_name = f"{__app_id__}.service"
        for target in ("default.target.wants", "graphical-session.target.wants"):
            if (user_dir / target / unit_name).exists():
                return True
        if autostart_file_path().exists():
            return True
        return False
    return autostart_file_path().exists()


def set_autostart(enabled: bool) -> None:
    svc = _systemd_service_path()
    if svc.exists() and _has_systemd_user():
        _systemctl("enable" if enabled else "disable", f"{__app_id__}.service")
        autostart_file_path().unlink(missing_ok=True)
        return

    target = autostart_file_path()
    if not enabled:
        target.unlink(missing_ok=True)
        return

    target.parent.mkdir(parents=True, exist_ok=True)
    exec_cmd = _resolve_exec_command()
    desktop_content = (
        "[Desktop Entry]\n"
        "Type=Application\n"
        "Version=1.0\n"
        f"Name={__app_name__}\n"
        "Comment=Smart Clipboard Manager for Linux\n"
        "Comment[ar]=مدير الحافظة الذكي لأنظمة لينكس\n"
        f"Exec={exec_cmd} --background\n"
        f"Icon={__app_id__}\n"
        "Terminal=false\n"
        "Categories=Utility;\n"
        "X-GNOME-Autostart-enabled=true\n"
        "StartupNotify=false\n"
    )
    target.write_text(desktop_content, encoding="utf-8")
