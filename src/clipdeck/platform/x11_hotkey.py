"""Native X11 global hotkey daemon and layout-aware keymap helpers using libX11 via ctypes."""

from __future__ import annotations

import ctypes
import ctypes.util
import os
import queue
import select
import threading
from typing import Dict

from PyQt6.QtCore import QThread, pyqtSignal

from clipdeck.config import normalize_shortcut

# X11 modifier masks
SHIFT_MASK = 1 << 0
LOCK_MASK = 1 << 1     # CapsLock
CONTROL_MASK = 1 << 2
MOD1_MASK = 1 << 3     # Alt
MOD2_MASK = 1 << 4     # NumLock
MOD4_MASK = 1 << 6     # Super / Win / Meta

IGNORED_LOCK_MASKS = (
    0,
    LOCK_MASK,
    MOD2_MASK,
    LOCK_MASK | MOD2_MASK,
)
RELEVANT_MOD_MASK = SHIFT_MASK | CONTROL_MASK | MOD1_MASK | MOD4_MASK

KEY_PRESS_EVENT = 2
GRAB_MODE_ASYNC = 1
BAD_ACCESS = 10

_KEYSYM_MAP: dict[str, str] = {
    "Space": "space",
    "Return": "Return",
    "Escape": "Escape",
    "Tab": "Tab",
    "Backspace": "BackSpace",
    "Delete": "Delete",
    "Insert": "Insert",
    "Home": "Home",
    "End": "End",
    "PageUp": "Page_Up",
    "PageDown": "Page_Down",
    "Up": "Up",
    "Down": "Down",
    "Left": "Left",
    "Right": "Right",
    ",": "comma",
    ".": "period",
    "/": "slash",
    "\\": "backslash",
    "-": "minus",
    "+": "plus",
    "=": "equal",
    ";": "semicolon",
    "'": "apostrophe",
    "`": "grave",
    "[": "bracketleft",
    "]": "bracketright",
}

_X11_KEYSYM_TO_CANONICAL: dict[str, str] = {
    "comma": ",",
    "period": ".",
    "slash": "/",
    "backslash": "\\",
    "minus": "-",
    "plus": "+",
    "equal": "=",
    "semicolon": ";",
    "apostrophe": "'",
    "grave": "`",
    "bracketleft": "[",
    "bracketright": "]",
    "space": "Space",
    "Return": "Return",
    "KP_Enter": "Return",
    "Escape": "Escape",
    "Tab": "Tab",
    "BackSpace": "Backspace",
    "Delete": "Delete",
    "Insert": "Insert",
    "Home": "Home",
    "End": "End",
    "Page_Up": "PageUp",
    "Page_Down": "PageDown",
    "Up": "Up",
    "Down": "Down",
    "Left": "Left",
    "Right": "Right",
}


class _XKeyEvent(ctypes.Structure):
    _fields_ = [
        ("type", ctypes.c_int),
        ("serial", ctypes.c_ulong),
        ("send_event", ctypes.c_int),
        ("display", ctypes.c_void_p),
        ("window", ctypes.c_ulong),
        ("root", ctypes.c_ulong),
        ("subwindow", ctypes.c_ulong),
        ("time", ctypes.c_ulong),
        ("x", ctypes.c_int),
        ("y", ctypes.c_int),
        ("x_root", ctypes.c_int),
        ("y_root", ctypes.c_int),
        ("state", ctypes.c_uint),
        ("keycode", ctypes.c_uint),
        ("same_screen", ctypes.c_int),
    ]


class _XEvent(ctypes.Union):
    _fields_ = [
        ("type", ctypes.c_int),
        ("xkey", _XKeyEvent),
        ("pad", ctypes.c_long * 24),
    ]


class _XErrorEvent(ctypes.Structure):
    _fields_ = [
        ("type", ctypes.c_int),
        ("display", ctypes.c_void_p),
        ("resourceid", ctypes.c_ulong),
        ("serial", ctypes.c_ulong),
        ("error_code", ctypes.c_ubyte),
        ("request_code", ctypes.c_ubyte),
        ("minor_code", ctypes.c_ubyte),
    ]


_ERROR_HANDLER_FUNC = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.POINTER(_XErrorEvent))


def parse_shortcut_for_x11(shortcut: str) -> tuple[int, str] | None:
    """Convert canonical shortcut (e.g. 'Super+Shift+V') to (modifier_mask, X11 keysym name)."""
    norm = normalize_shortcut(shortcut)
    if not norm:
        return None

    if norm.endswith("++"):
        tokens = norm[:-2].split("+")
        tokens.append("+")
    else:
        tokens = norm.split("+")

    mask = 0
    key_tok = ""
    for tok in tokens:
        if tok == "Ctrl":
            mask |= CONTROL_MASK
        elif tok == "Alt":
            mask |= MOD1_MASK
        elif tok == "Shift":
            mask |= SHIFT_MASK
        elif tok == "Super":
            mask |= MOD4_MASK
        else:
            key_tok = tok

    if not key_tok:
        return None

    if key_tok in _KEYSYM_MAP:
        keysym = _KEYSYM_MAP[key_tok]
    elif len(key_tok) == 1:
        keysym = key_tok.lower()
    else:
        keysym = key_tok

    return mask, keysym


def _load_x11() -> ctypes.CDLL | None:
    lib_name = ctypes.util.find_library("X11") or "libX11.so.6"
    try:
        lib = ctypes.CDLL(lib_name)
    except OSError:
        return None

    lib.XOpenDisplay.argtypes = [ctypes.c_char_p]
    lib.XOpenDisplay.restype = ctypes.c_void_p
    lib.XCloseDisplay.argtypes = [ctypes.c_void_p]
    lib.XCloseDisplay.restype = ctypes.c_int
    lib.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
    lib.XDefaultRootWindow.restype = ctypes.c_ulong
    lib.XConnectionNumber.argtypes = [ctypes.c_void_p]
    lib.XConnectionNumber.restype = ctypes.c_int
    lib.XStringToKeysym.argtypes = [ctypes.c_char_p]
    lib.XStringToKeysym.restype = ctypes.c_ulong
    lib.XKeysymToString.argtypes = [ctypes.c_ulong]
    lib.XKeysymToString.restype = ctypes.c_char_p
    lib.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
    lib.XKeysymToKeycode.restype = ctypes.c_uint
    if hasattr(lib, "XkbKeycodeToKeysym"):
        lib.XkbKeycodeToKeysym.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint,
            ctypes.c_uint,
            ctypes.c_uint,
        ]
        lib.XkbKeycodeToKeysym.restype = ctypes.c_ulong
    lib.XGrabKey.argtypes = [
        ctypes.c_void_p,
        ctypes.c_int,
        ctypes.c_uint,
        ctypes.c_ulong,
        ctypes.c_int,
        ctypes.c_int,
        ctypes.c_int,
    ]
    lib.XGrabKey.restype = ctypes.c_int
    lib.XUngrabKey.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_uint, ctypes.c_ulong]
    lib.XUngrabKey.restype = ctypes.c_int
    lib.XPending.argtypes = [ctypes.c_void_p]
    lib.XPending.restype = ctypes.c_int
    lib.XNextEvent.argtypes = [ctypes.c_void_p, ctypes.POINTER(_XEvent)]
    lib.XNextEvent.restype = ctypes.c_int
    lib.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
    lib.XSync.restype = ctypes.c_int
    lib.XSetErrorHandler.argtypes = [_ERROR_HANDLER_FUNC]
    lib.XSetErrorHandler.restype = ctypes.c_void_p
    return lib


_SCANCODE_CACHE: dict[int, str] = {}


def resolve_x11_scancode_to_key(scancode: int) -> str:
    """Resolve a hardware X11 keycode to its base group-0 Latin key name.

    Works accurately across QWERTY, AZERTY (dz/fr), QWERTZ, and when currently
    switched to a non-Latin group such as Arabic (`ara`).
    """
    if scancode <= 0:
        return ""
    if scancode in _SCANCODE_CACHE:
        return _SCANCODE_CACHE[scancode]

    x11 = _load_x11()
    if x11 is None or not hasattr(x11, "XkbKeycodeToKeysym"):
        return ""
    dpy = x11.XOpenDisplay(None)
    if not dpy:
        return ""
    result = ""
    try:
        for level in (0, 1):
            ks = int(x11.XkbKeycodeToKeysym(dpy, scancode, 0, level))
            if not ks:
                continue
            raw_name = x11.XKeysymToString(ks)
            if not raw_name:
                continue
            sym_name = raw_name.decode("ascii", errors="ignore")
            if sym_name in _X11_KEYSYM_TO_CANONICAL:
                result = _X11_KEYSYM_TO_CANONICAL[sym_name]
                break
            if len(sym_name) == 1 and sym_name.isascii() and sym_name.isalnum():
                result = sym_name.upper()
                break
            if sym_name.startswith("F") and sym_name[1:].isdigit():
                result = sym_name
                break
    finally:
        x11.XCloseDisplay(dpy)

    _SCANCODE_CACHE[scancode] = result
    return result


class X11HotkeyListener(QThread):
    """Dedicated X11 event-loop thread for live-rebindable global keyboard shortcuts."""

    hotkey_triggered = pyqtSignal(str)
    binding_failed = pyqtSignal(str, str)  # (action_name, shortcut_str)

    def __init__(self, initial_bindings: Dict[str, str] | None = None, parent=None) -> None:
        super().__init__(parent)
        self._cmd_queue: queue.Queue[tuple[str, object]] = queue.Queue()
        self._pipe_r, self._pipe_w = os.pipe()
        self._running = threading.Event()
        self._initial_bindings: dict[str, str] = dict(initial_bindings or {})
        self._saved_bindings: dict[str, str] = dict(initial_bindings or {})
        self._last_error_code = 0
        self._c_error_cb = _ERROR_HANDLER_FUNC(self._handle_x_error)

    def _handle_x_error(self, _display, err_ptr) -> int:
        if err_ptr:
            self._last_error_code = int(err_ptr.contents.error_code)
        return 0

    def _wake(self) -> None:
        try:
            os.write(self._pipe_w, b"1")
        except OSError:
            pass

    def update_bindings(self, bindings: dict[str, str]) -> None:
        """Dynamically rebind global hotkeys without restarting the app."""
        self._saved_bindings = dict(bindings)
        self._cmd_queue.put(("rebind", dict(bindings)))
        self._wake()

    def suspend_grabs(self) -> None:
        """Temporarily release X11 grabs (e.g., while recording new shortcuts in Settings)."""
        self._cmd_queue.put(("suspend", None))
        self._wake()

    def resume_grabs(self) -> None:
        """Restore previously configured X11 grabs after recording finishes."""
        self._cmd_queue.put(("rebind", dict(self._saved_bindings)))
        self._wake()

    def stop(self) -> None:
        self._cmd_queue.put(("stop", None))
        self._running.clear()
        self._wake()
        self.wait(1500)
        for fd in (self._pipe_r, self._pipe_w):
            try:
                os.close(fd)
            except OSError:
                pass

    def run(self) -> None:
        x11 = _load_x11()
        if x11 is None:
            return

        display = x11.XOpenDisplay(None)
        if not display:
            return

        self._running.set()
        root = x11.XDefaultRootWindow(display)
        x11_fd = x11.XConnectionNumber(display)
        x11.XSetErrorHandler(self._c_error_cb)

        active_grabs: dict[tuple[int, int], str] = {}

        def ungrab_all() -> None:
            for keycode, mod_mask in list(active_grabs.keys()):
                for lock_mask in IGNORED_LOCK_MASKS:
                    x11.XUngrabKey(display, keycode, mod_mask | lock_mask, root)
            active_grabs.clear()
            x11.XSync(display, 0)

        def apply_bindings(bindings: dict[str, str]) -> None:
            ungrab_all()
            for action, shortcut in bindings.items():
                if not shortcut or not shortcut.strip():
                    continue
                parsed = parse_shortcut_for_x11(shortcut)
                if parsed is None:
                    self.binding_failed.emit(action, shortcut)
                    continue
                mod_mask, keysym_name = parsed
                keysym = x11.XStringToKeysym(keysym_name.encode("ascii", errors="ignore"))
                if not keysym:
                    self.binding_failed.emit(action, shortcut)
                    continue
                keycode = int(x11.XKeysymToKeycode(display, keysym))
                if keycode == 0:
                    self.binding_failed.emit(action, shortcut)
                    continue

                self._last_error_code = 0
                for lock_mask in IGNORED_LOCK_MASKS:
                    x11.XGrabKey(
                        display,
                        keycode,
                        mod_mask | lock_mask,
                        root,
                        0,
                        GRAB_MODE_ASYNC,
                        GRAB_MODE_ASYNC,
                    )
                x11.XSync(display, 0)
                if self._last_error_code == BAD_ACCESS:
                    for lock_mask in IGNORED_LOCK_MASKS:
                        x11.XUngrabKey(display, keycode, mod_mask | lock_mask, root)
                    x11.XSync(display, 0)
                    self.binding_failed.emit(action, shortcut)
                else:
                    active_grabs[(keycode, mod_mask)] = action

        apply_bindings(self._initial_bindings)
        event = _XEvent()

        try:
            while self._running.is_set():
                # Block until X sends a key event or we're woken through the pipe
                # (rebind / suspend / stop) — no periodic wakeups while idle.
                # Events Xlib already buffered must be handled before blocking.
                timeout = 0 if x11.XPending(display) > 0 else None
                try:
                    readable, _, _ = select.select([x11_fd, self._pipe_r], [], [], timeout)
                except (OSError, ValueError):
                    break

                if self._pipe_r in readable:
                    try:
                        os.read(self._pipe_r, 64)
                    except OSError:
                        pass
                    while not self._cmd_queue.empty():
                        cmd, payload = self._cmd_queue.get_nowait()
                        if cmd == "stop":
                            self._running.clear()
                            break
                        if cmd == "suspend":
                            ungrab_all()
                        elif cmd == "rebind" and isinstance(payload, dict):
                            apply_bindings(payload)

                if not self._running.is_set():
                    break

                while x11.XPending(display) > 0:
                    x11.XNextEvent(display, ctypes.byref(event))
                    if event.type == KEY_PRESS_EVENT:
                        kc = int(event.xkey.keycode)
                        mods = int(event.xkey.state) & RELEVANT_MOD_MASK
                        action = active_grabs.get((kc, mods))
                        if action:
                            self.hotkey_triggered.emit(action)
        finally:
            ungrab_all()
            x11.XCloseDisplay(display)
