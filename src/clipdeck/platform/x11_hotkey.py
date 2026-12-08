"""Native X11 global hotkey listener (zero extra threads via QSocketNotifier) and keymap helpers."""

from __future__ import annotations

import ctypes
from functools import lru_cache
from typing import Dict

from PyQt6.QtCore import QObject, QSocketNotifier, pyqtSignal

from clipdeck.config import normalize_shortcut
from clipdeck.platform import load_shared_lib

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


@lru_cache(maxsize=1)
def _load_x11() -> ctypes.CDLL | None:
    lib = load_shared_lib(("libX11.so.6", "libX11.so"), "X11")
    if lib is None:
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
    # Restype must be c_void_p so the previous C handler pointer can be restored safely.
    lib.XSetErrorHandler.argtypes = [ctypes.c_void_p]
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


class X11HotkeyListener(QObject):
    """Event-driven X11 global shortcut listener integrated directly into Qt's main poll loop.

    Uses a dedicated X11 Display connection watched via `QSocketNotifier` — zero extra
    OS threads, zero pipes/queues, zero idle CPU, and scoped X11 error trapping so Qt's
    own XCB error handler is never overwritten globally.
    """

    hotkey_triggered = pyqtSignal(str)
    binding_failed = pyqtSignal(str, str)  # (action_name, shortcut_str)

    def __init__(self, initial_bindings: Dict[str, str] | None = None, parent: QObject | None = None) -> None:
        super().__init__(parent)
        self._initial_bindings: dict[str, str] = dict(initial_bindings or {})
        self._saved_bindings: dict[str, str] = dict(initial_bindings or {})
        self._active_grabs: dict[tuple[int, int], str] = {}
        self._x11: ctypes.CDLL | None = None
        self._display: int | None = None
        self._root: int = 0
        self._notifier: QSocketNotifier | None = None
        self._event = _XEvent()
        self._last_error_code = 0
        self._c_error_cb = _ERROR_HANDLER_FUNC(self._handle_x_error)
        self._c_error_ptr = ctypes.cast(self._c_error_cb, ctypes.c_void_p)

    def _handle_x_error(self, _display, err_ptr) -> int:
        if err_ptr:
            self._last_error_code = int(err_ptr.contents.error_code)
        return 0

    def start(self) -> bool:
        if self._display is not None:
            return True
        x11 = _load_x11()
        if x11 is None:
            return False
        display = x11.XOpenDisplay(None)
        if not display:
            return False

        self._x11 = x11
        self._display = display
        self._root = int(x11.XDefaultRootWindow(display))
        x11_fd = int(x11.XConnectionNumber(display))

        self._apply_bindings(self._initial_bindings)
        self._drain_events()

        self._notifier = QSocketNotifier(x11_fd, QSocketNotifier.Type.Read, self)
        self._notifier.activated.connect(self._on_x11_ready)
        return True

    def _sync_with_error_trap(self) -> int:
        assert self._x11 is not None and self._display is not None
        self._last_error_code = 0
        prev = self._x11.XSetErrorHandler(self._c_error_ptr)
        try:
            self._x11.XSync(self._display, 0)
        finally:
            self._x11.XSetErrorHandler(prev)
        return self._last_error_code

    def _ungrab_all(self) -> None:
        if self._x11 is None or self._display is None or not self._active_grabs:
            self._active_grabs.clear()
            return
        prev = self._x11.XSetErrorHandler(self._c_error_ptr)
        try:
            for keycode, mod_mask in list(self._active_grabs.keys()):
                for lock_mask in IGNORED_LOCK_MASKS:
                    self._x11.XUngrabKey(self._display, keycode, mod_mask | lock_mask, self._root)
            self._active_grabs.clear()
            self._x11.XSync(self._display, 0)
        finally:
            self._x11.XSetErrorHandler(prev)

    def _apply_bindings(self, bindings: dict[str, str]) -> None:
        if self._x11 is None or self._display is None:
            return
        x11, display, root = self._x11, self._display, self._root
        self._ungrab_all()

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
            prev = x11.XSetErrorHandler(self._c_error_ptr)
            try:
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
                    failed = True
                else:
                    failed = False
            finally:
                x11.XSetErrorHandler(prev)

            if failed:
                self.binding_failed.emit(action, shortcut)
            else:
                self._active_grabs[(keycode, mod_mask)] = action

    def _drain_events(self) -> None:
        if self._x11 is None or self._display is None:
            return
        x11, display = self._x11, self._display
        while x11.XPending(display) > 0:
            x11.XNextEvent(display, ctypes.byref(self._event))
            if self._event.type == KEY_PRESS_EVENT:
                kc = int(self._event.xkey.keycode)
                mods = int(self._event.xkey.state) & RELEVANT_MOD_MASK
                action = self._active_grabs.get((kc, mods))
                if action:
                    self.hotkey_triggered.emit(action)

    def _on_x11_ready(self, *_args) -> None:
        self._drain_events()

    def update_bindings(self, bindings: dict[str, str]) -> None:
        """Dynamically rebind global hotkeys without restarting the app."""
        self._saved_bindings = dict(bindings)
        if self._display is not None:
            self._apply_bindings(self._saved_bindings)
            self._drain_events()

    def suspend_grabs(self) -> None:
        """Temporarily release X11 grabs (e.g., while recording new shortcuts in Settings)."""
        if self._display is not None:
            self._ungrab_all()
            self._drain_events()

    def resume_grabs(self) -> None:
        """Restore previously configured X11 grabs after recording finishes."""
        if self._display is not None:
            self._apply_bindings(self._saved_bindings)
            self._drain_events()

    def stop(self) -> None:
        if self._notifier is not None:
            self._notifier.setEnabled(False)
            self._notifier.deleteLater()
            self._notifier = None
        if self._display is not None and self._x11 is not None:
            self._ungrab_all()
            self._x11.XCloseDisplay(self._display)
            self._display = None
