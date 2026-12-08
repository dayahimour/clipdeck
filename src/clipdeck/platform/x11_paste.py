"""Active window tracking & terminal-aware auto-paste for X11 (and Wayland fallback)."""

from __future__ import annotations

import ctypes
from dataclasses import dataclass
from functools import lru_cache
import shutil
import subprocess
import time

from clipdeck.platform import load_shared_lib

TERMINAL_WM_CLASSES = frozenset(
    {
        "xfce4-terminal",
        "gnome-terminal",
        "gnome-terminal-server",
        "konsole",
        "alacritty",
        "kitty",
        "wezterm",
        "org.wezfurlong.wezterm",
        "tilix",
        "terminator",
        "xterm",
        "uxterm",
        "urxvt",
        "rxvt",
        "st",
        "st-256color",
        "sakura",
        "qterminal",
        "lxterminal",
        "mate-terminal",
        "guake",
        "tilda",
        "foot",
        "ghostty",
        "com.mitchellh.ghostty",
        "rio",
        "warp",
        "hyper",
        "tabby",
        "cool-retro-term",
        "ptyxis",
    }
)


@dataclass(frozen=True)
class ActiveWindowSnapshot:
    window_id: int
    wm_class: str
    is_terminal: bool


class _XClassHint(ctypes.Structure):
    _fields_ = [
        ("res_name", ctypes.c_void_p),
        ("res_class", ctypes.c_void_p),
    ]


class _XClientMessageData(ctypes.Union):
    _fields_ = [("l", ctypes.c_long * 5)]


class _XClientMessageEvent(ctypes.Structure):
    _fields_ = [
        ("type", ctypes.c_int),
        ("serial", ctypes.c_ulong),
        ("send_event", ctypes.c_int),
        ("display", ctypes.c_void_p),
        ("window", ctypes.c_ulong),
        ("message_type", ctypes.c_ulong),
        ("format", ctypes.c_int),
        ("data", _XClientMessageData),
    ]


class _XEvent(ctypes.Union):
    _fields_ = [
        ("type", ctypes.c_int),
        ("xclient", _XClientMessageEvent),
        ("pad", ctypes.c_long * 24),
    ]


_IGNORE_X_ERROR_TYPE = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p)
_IGNORE_X_ERROR_CB = _IGNORE_X_ERROR_TYPE(lambda _dpy, _err: 0)
_IGNORE_X_ERROR_PTR = ctypes.cast(_IGNORE_X_ERROR_CB, ctypes.c_void_p)


@lru_cache(maxsize=1)
def _load_x11_and_xtst() -> tuple[ctypes.CDLL | None, ctypes.CDLL | None]:
    x11 = load_shared_lib(("libX11.so.6", "libX11.so"), "X11")
    if x11 is None:
        return None, None
    xtst = load_shared_lib(("libXtst.so.6", "libXtst.so"), "Xtst")

    x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
    x11.XCloseDisplay.restype = ctypes.c_int
    x11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
    x11.XDefaultRootWindow.restype = ctypes.c_ulong
    x11.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
    x11.XInternAtom.restype = ctypes.c_ulong
    x11.XGetWindowProperty.argtypes = [
        ctypes.c_void_p,
        ctypes.c_ulong,
        ctypes.c_ulong,
        ctypes.c_long,
        ctypes.c_long,
        ctypes.c_int,
        ctypes.c_ulong,
        ctypes.POINTER(ctypes.c_ulong),
        ctypes.POINTER(ctypes.c_int),
        ctypes.POINTER(ctypes.c_ulong),
        ctypes.POINTER(ctypes.c_ulong),
        ctypes.POINTER(ctypes.c_void_p),
    ]
    x11.XGetWindowProperty.restype = ctypes.c_int
    x11.XFree.argtypes = [ctypes.c_void_p]
    x11.XFree.restype = ctypes.c_int
    x11.XGetClassHint.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(_XClassHint)]
    x11.XGetClassHint.restype = ctypes.c_int
    x11.XSendEvent.argtypes = [
        ctypes.c_void_p,
        ctypes.c_ulong,
        ctypes.c_int,
        ctypes.c_long,
        ctypes.POINTER(_XEvent),
    ]
    x11.XSendEvent.restype = ctypes.c_int
    x11.XStringToKeysym.argtypes = [ctypes.c_char_p]
    x11.XStringToKeysym.restype = ctypes.c_ulong
    x11.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
    x11.XKeysymToKeycode.restype = ctypes.c_uint
    x11.XQueryKeymap.argtypes = [ctypes.c_void_p, ctypes.c_char * 32]
    x11.XQueryKeymap.restype = ctypes.c_int
    x11.XFlush.argtypes = [ctypes.c_void_p]
    x11.XFlush.restype = ctypes.c_int
    x11.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
    x11.XSync.restype = ctypes.c_int
    x11.XSetErrorHandler.argtypes = [ctypes.c_void_p]
    x11.XSetErrorHandler.restype = ctypes.c_void_p

    if xtst is not None:
        xtst.XTestFakeKeyEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint,
            ctypes.c_int,
            ctypes.c_ulong,
        ]
        xtst.XTestFakeKeyEvent.restype = ctypes.c_int

    return x11, xtst


def is_terminal_class(wm_class: str) -> bool:
    tokens = [t.strip().lower() for t in wm_class.replace(",", " ").split() if t.strip()]
    return any(tok in TERMINAL_WM_CLASSES or "terminal" in tok for tok in tokens)


def capture_active_window_x11() -> ActiveWindowSnapshot | None:
    """Capture currently focused X11 window ID and WM_CLASS before showing popup."""
    x11, _ = _load_x11_and_xtst()
    if x11 is None:
        return None
    display = x11.XOpenDisplay(None)
    if not display:
        return None
    prev_handler = x11.XSetErrorHandler(_IGNORE_X_ERROR_PTR)
    try:
        root = x11.XDefaultRootWindow(display)
        atom = x11.XInternAtom(display, b"_NET_ACTIVE_WINDOW", 1)
        if not atom:
            return None

        actual_type = ctypes.c_ulong()
        actual_format = ctypes.c_int()
        nitems = ctypes.c_ulong()
        bytes_after = ctypes.c_ulong()
        prop_ptr = ctypes.c_void_p()

        status = x11.XGetWindowProperty(
            display,
            root,
            atom,
            0,
            1,
            0,
            0,  # AnyPropertyType
            ctypes.byref(actual_type),
            ctypes.byref(actual_format),
            ctypes.byref(nitems),
            ctypes.byref(bytes_after),
            ctypes.byref(prop_ptr),
        )
        if status != 0 or nitems.value == 0 or not prop_ptr.value:
            return None

        try:
            win_id = ctypes.cast(prop_ptr, ctypes.POINTER(ctypes.c_ulong)).contents.value
        finally:
            x11.XFree(prop_ptr)

        if not win_id:
            return None

        class_hint = _XClassHint()
        wm_class = ""
        if x11.XGetClassHint(display, win_id, ctypes.byref(class_hint)):
            parts: list[str] = []
            if class_hint.res_name:
                parts.append(ctypes.string_at(class_hint.res_name).decode("utf-8", errors="ignore"))
                x11.XFree(class_hint.res_name)
            if class_hint.res_class:
                parts.append(ctypes.string_at(class_hint.res_class).decode("utf-8", errors="ignore"))
                x11.XFree(class_hint.res_class)
            wm_class = " ".join(parts)
        x11.XSync(display, 0)

        return ActiveWindowSnapshot(
            window_id=int(win_id),
            wm_class=wm_class,
            is_terminal=is_terminal_class(wm_class),
        )
    finally:
        x11.XSetErrorHandler(prev_handler)
        x11.XCloseDisplay(display)


def _release_held_modifiers(x11: ctypes.CDLL, xtst: ctypes.CDLL, display: ctypes.c_void_p) -> None:
    """Release any currently held modifier keys so synthetic Ctrl+V does not collide."""
    keymap = (ctypes.c_char * 32)()
    x11.XQueryKeymap(display, keymap)
    for sym_name in (
        b"Super_L",
        b"Super_R",
        b"Alt_L",
        b"Alt_R",
        b"Shift_L",
        b"Shift_R",
        b"Control_L",
        b"Control_R",
    ):
        ks = x11.XStringToKeysym(sym_name)
        if not ks:
            continue
        kc = int(x11.XKeysymToKeycode(display, ks))
        if kc <= 0 or kc >= 256:
            continue
        byte_idx = kc // 8
        bit_mask = 1 << (kc % 8)
        if keymap[byte_idx][0] & bit_mask:
            xtst.XTestFakeKeyEvent(display, kc, 0, 0)
    x11.XFlush(display)


def paste_into_window_x11(snapshot: ActiveWindowSnapshot | None) -> bool:
    """Restore previous X11 focus (if known) and trigger Ctrl+V or Ctrl+Shift+V."""
    x11, xtst = _load_x11_and_xtst()
    if x11 is None or xtst is None:
        return False

    display = x11.XOpenDisplay(None)
    if not display:
        return False
    prev_handler = x11.XSetErrorHandler(_IGNORE_X_ERROR_PTR)
    try:
        root = x11.XDefaultRootWindow(display)
        if snapshot and snapshot.window_id:
            net_active = x11.XInternAtom(display, b"_NET_ACTIVE_WINDOW", 0)
            ev = _XEvent()
            ev.xclient.type = 33  # ClientMessage
            ev.xclient.send_event = 1
            ev.xclient.display = display
            ev.xclient.window = snapshot.window_id
            ev.xclient.message_type = net_active
            ev.xclient.format = 32
            ev.xclient.data.l[0] = 2  # pager/utility source indication
            ev.xclient.data.l[1] = 0
            ev.xclient.data.l[2] = 0
            ev.xclient.data.l[3] = 0
            ev.xclient.data.l[4] = 0
            # SubstructureNotifyMask | SubstructureRedirectMask
            x11.XSendEvent(display, root, 0, (1 << 19) | (1 << 20), ctypes.byref(ev))
            x11.XSync(display, 0)
            time.sleep(0.05)

        _release_held_modifiers(x11, xtst, display)

        ctrl_kc = int(x11.XKeysymToKeycode(display, x11.XStringToKeysym(b"Control_L")))
        shift_kc = int(x11.XKeysymToKeycode(display, x11.XStringToKeysym(b"Shift_L")))
        v_kc = int(x11.XKeysymToKeycode(display, x11.XStringToKeysym(b"v")))
        if not ctrl_kc or not v_kc:
            return False

        use_shift = bool(snapshot and snapshot.is_terminal and shift_kc)
        xtst.XTestFakeKeyEvent(display, ctrl_kc, 1, 0)
        if use_shift:
            xtst.XTestFakeKeyEvent(display, shift_kc, 1, 0)
        xtst.XTestFakeKeyEvent(display, v_kc, 1, 0)
        xtst.XTestFakeKeyEvent(display, v_kc, 0, 0)
        if use_shift:
            xtst.XTestFakeKeyEvent(display, shift_kc, 0, 0)
        xtst.XTestFakeKeyEvent(display, ctrl_kc, 0, 0)
        x11.XSync(display, 0)
        return True
    finally:
        x11.XSetErrorHandler(prev_handler)
        x11.XCloseDisplay(display)


def paste_on_wayland() -> bool:
    """Optional auto-paste helper on Wayland using wtype if installed."""
    if shutil.which("wtype"):
        try:
            subprocess.Popen(
                ["wtype", "-M", "ctrl", "-k", "v", "-m", "ctrl"],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            return True
        except OSError:
            return False
    return False
