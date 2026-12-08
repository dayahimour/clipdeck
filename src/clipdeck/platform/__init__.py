"""Linux display server & desktop environment detection."""

from __future__ import annotations

import ctypes
import ctypes.util
import os
import shutil
from dataclasses import dataclass
from functools import lru_cache


@lru_cache(maxsize=8)
def load_shared_lib(sonames: tuple[str, ...], fallback_name: str) -> ctypes.CDLL | None:
    """Load a shared library directly by SONAME without spawning `ldconfig` subprocesses."""
    for soname in sonames:
        try:
            return ctypes.CDLL(soname)
        except OSError:
            continue
    resolved = ctypes.util.find_library(fallback_name)
    if resolved:
        try:
            return ctypes.CDLL(resolved)
        except OSError:
            return None
    return None


@dataclass(frozen=True)
class SessionInfo:
    display_server: str  # "x11" | "wayland" | "unknown"
    desktop: str
    has_x11_libs: bool
    has_xtst_lib: bool
    has_wl_paste: bool
    has_wtype: bool

    @property
    def is_x11(self) -> bool:
        return self.display_server == "x11"

    @property
    def is_wayland(self) -> bool:
        return self.display_server == "wayland"

    @property
    def label(self) -> str:
        ds = self.display_server.upper()
        return f"{ds} · {self.desktop}" if self.desktop else ds


def detect_session() -> SessionInfo:
    """Detect active Linux display session and available helper capabilities."""
    session_type = (os.environ.get("XDG_SESSION_TYPE") or "").strip().lower()
    wayland_display = bool(os.environ.get("WAYLAND_DISPLAY"))
    x11_display = bool(os.environ.get("DISPLAY"))

    if session_type == "wayland" or (wayland_display and session_type != "x11"):
        ds = "wayland"
    elif session_type == "x11" or x11_display:
        ds = "x11"
    else:
        ds = "unknown"

    desktop = (
        os.environ.get("XDG_CURRENT_DESKTOP")
        or os.environ.get("DESKTOP_SESSION")
        or "Linux"
    ).strip()

    return SessionInfo(
        display_server=ds,
        desktop=desktop,
        has_x11_libs=load_shared_lib(("libX11.so.6", "libX11.so"), "X11") is not None,
        has_xtst_lib=load_shared_lib(("libXtst.so.6", "libXtst.so"), "Xtst") is not None,
        has_wl_paste=shutil.which("wl-paste") is not None,
        has_wtype=shutil.which("wtype") is not None,
    )


def is_compositing_active(session: SessionInfo | None = None) -> bool:
    """Return True when translucent windows (shadows, rounded corners) will render.

    Wayland compositors always composite. On X11 a compositing manager owns the
    `_NET_WM_CM_S<screen>` selection (EWMH); without one, translucent pixels
    would show up black, so the UI falls back to a square, shadowless window.
    """
    info = session or detect_session()
    if info.is_wayland:
        return True
    if not info.is_x11 or not info.has_x11_libs:
        return False

    x11 = load_shared_lib(("libX11.so.6", "libX11.so"), "X11")
    if x11 is None:
        return False
    x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XDefaultScreen.argtypes = [ctypes.c_void_p]
    x11.XDefaultScreen.restype = ctypes.c_int
    x11.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
    x11.XInternAtom.restype = ctypes.c_ulong
    x11.XGetSelectionOwner.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
    x11.XGetSelectionOwner.restype = ctypes.c_ulong
    x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
    display = x11.XOpenDisplay(None)
    if not display:
        return False
    try:
        screen = x11.XDefaultScreen(display)
        atom = x11.XInternAtom(display, f"_NET_WM_CM_S{screen}".encode(), 0)
        return bool(atom and x11.XGetSelectionOwner(display, atom))
    finally:
        x11.XCloseDisplay(display)
