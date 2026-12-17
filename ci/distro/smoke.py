"""End-to-end smoke test of an *installed* ClipDeck 2.0 (Rust) binary on virtual X11.

Zero external Python packages required (pure stdlib + ctypes libX11/libXtst for the test driver).
Drives ~/.local/bin/clipdeck exactly like a real user: clipboard capture (Arabic text, tracking link,
PNG image), Super+V global hotkey, --toggle, 1-thread / 0-CPU idle verification, and clean --quit.
"""

from __future__ import annotations

import ctypes
import ctypes.util
import os
import sqlite3
import struct
import subprocess
import sys
import textwrap
import time
import zlib
from pathlib import Path

HOME = Path.home()
LAUNCHER = HOME / ".local" / "bin" / "clipdeck"
DB = Path(os.environ.get("XDG_DATA_HOME") or HOME / ".local" / "share") / "clipdeck" / "history.db"
OUT = Path(os.environ.get("SMOKE_OUT", "/tmp/smoke-out"))
OUT.mkdir(parents=True, exist_ok=True)

_results: list[tuple[str, bool, str]] = []


def check(name: str, ok: bool, detail: str = "") -> bool:
    _results.append((name, ok, detail))
    print(f"[{'PASS' if ok else 'FAIL'}] {name}{(' — ' + detail) if detail else ''}", flush=True)
    return ok


def wait_for(predicate, timeout: float = 12.0, step: float = 0.2):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = predicate()
        if value:
            return value
        time.sleep(step)
    return predicate()


def cli(*args: str, timeout: float = 15.0) -> subprocess.CompletedProcess:
    return subprocess.run([str(LAUNCHER), *args], capture_output=True, text=True, timeout=timeout)


def db_rows(sql: str, params: tuple = ()) -> list[tuple]:
    if not DB.exists():
        return []
    try:
        con = sqlite3.connect(f"file:{DB}?mode=ro", uri=True, timeout=2)
        try:
            return con.execute(sql, params).fetchall()
        finally:
            con.close()
    except sqlite3.Error:
        return []


def make_solid_png(w: int, h: int, rgb: tuple[int, int, int]) -> bytes:
    """Create a valid RGBA PNG in pure Python stdlib (zero Pillow/Qt)."""
    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    raw = b"".join(b"\x00" + bytes([rgb[0], rgb[1], rgb[2], 255]) * w for _ in range(h))
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw, 1)) + chunk(b"IEND", b"")


# Pure-stdlib X11 ICCCM clipboard owner (no Qt, no xclip!)
_OWNER = textwrap.dedent(
    """
    import base64, ctypes, ctypes.util, sys

    x11 = ctypes.CDLL(ctypes.util.find_library("X11") or "libX11.so.6")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
    x11.XDefaultRootWindow.restype = ctypes.c_ulong
    x11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
    x11.XCreateSimpleWindow.restype = ctypes.c_ulong
    x11.XCreateSimpleWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_int,
                                        ctypes.c_uint, ctypes.c_uint, ctypes.c_uint, ctypes.c_ulong, ctypes.c_ulong]
    x11.XInternAtom.restype = ctypes.c_ulong
    x11.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
    x11.XSetSelectionOwner.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_ulong, ctypes.c_ulong]
    x11.XChangeProperty.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_ulong, ctypes.c_ulong,
                                    ctypes.c_int, ctypes.c_int, ctypes.c_void_p, ctypes.c_int]
    x11.XSendEvent.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_long, ctypes.c_void_p]
    x11.XNextEvent.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    x11.XFlush.argtypes = [ctypes.c_void_p]

    class XSelectionRequestEvent(ctypes.Structure):
        _fields_ = [
            ("type", ctypes.c_int), ("serial", ctypes.c_ulong), ("send_event", ctypes.c_int),
            ("display", ctypes.c_void_p), ("owner", ctypes.c_ulong), ("requestor", ctypes.c_ulong),
            ("selection", ctypes.c_ulong), ("target", ctypes.c_ulong), ("property", ctypes.c_ulong),
            ("time", ctypes.c_ulong),
        ]

    class XSelectionEvent(ctypes.Structure):
        _fields_ = [
            ("type", ctypes.c_int), ("serial", ctypes.c_ulong), ("send_event", ctypes.c_int),
            ("display", ctypes.c_void_p), ("requestor", ctypes.c_ulong), ("selection", ctypes.c_ulong),
            ("target", ctypes.c_ulong), ("property", ctypes.c_ulong), ("time", ctypes.c_ulong),
        ]

    kind = sys.argv[1]
    data = base64.b64decode(sys.argv[2])
    d = x11.XOpenDisplay(None)
    root = x11.XDefaultRootWindow(d)
    win = x11.XCreateSimpleWindow(d, root, 0, 0, 1, 1, 0, 0, 0)
    CLIPBOARD = x11.XInternAtom(d, b"CLIPBOARD", 0)
    TARGETS = x11.XInternAtom(d, b"TARGETS", 0)
    ATOM = 4
    UTF8 = x11.XInternAtom(d, b"UTF8_STRING", 0)
    PNG = x11.XInternAtom(d, b"image/png", 0)
    offered = (ctypes.c_ulong * 2)(TARGETS, UTF8 if kind == "text" else PNG)

    x11.XSetSelectionOwner(d, CLIPBOARD, win, 0)
    x11.XFlush(d)
    print("owned", flush=True)

    buf = (ctypes.c_char * 192)()
    while True:
        x11.XNextEvent(d, buf)
        ev_type = ctypes.cast(buf, ctypes.POINTER(ctypes.c_int)).contents.value
        if ev_type == 30:  # SelectionRequest
            req = ctypes.cast(buf, ctypes.POINTER(XSelectionRequestEvent)).contents
            prop = req.property or req.target
            if req.target == TARGETS:
                x11.XChangeProperty(d, req.requestor, prop, ATOM, 32, 0, offered, 2)
            elif kind == "text" and req.target == UTF8:
                x11.XChangeProperty(d, req.requestor, prop, UTF8, 8, 0, ctypes.c_char_p(data), len(data))
            elif kind == "image" and req.target == PNG:
                x11.XChangeProperty(d, req.requestor, prop, PNG, 8, 0, ctypes.c_char_p(data), len(data))
            else:
                prop = 0
            reply = XSelectionEvent(31, 0, 0, d, req.requestor, req.selection, req.target, prop, req.time)
            x11.XSendEvent(d, req.requestor, 0, 0, ctypes.byref(reply))
            x11.XFlush(d)
        elif ev_type == 29:  # SelectionClear
            break
    """
)


def own_clipboard(kind: str, payload: bytes) -> subprocess.Popen:
    import base64
    proc = subprocess.Popen(
        [sys.executable, "-c", _OWNER, kind, base64.b64encode(payload).decode()],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    assert proc.stdout is not None
    line = proc.stdout.readline().strip()
    if line != "owned":
        print(f"clipboard owner said: {line!r}", flush=True)
    return proc


class _X:
    def __init__(self) -> None:
        self.x = ctypes.CDLL(ctypes.util.find_library("X11") or "libX11.so.6")
        self.t = ctypes.CDLL(ctypes.util.find_library("Xtst") or "libXtst.so.6")
        x = self.x
        x.XOpenDisplay.restype = ctypes.c_void_p
        x.XOpenDisplay.argtypes = [ctypes.c_char_p]
        x.XDefaultRootWindow.restype = ctypes.c_ulong
        x.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
        x.XStringToKeysym.restype = ctypes.c_ulong
        x.XStringToKeysym.argtypes = [ctypes.c_char_p]
        x.XKeysymToKeycode.restype = ctypes.c_ubyte
        x.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
        x.XFlush.argtypes = [ctypes.c_void_p]
        x.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
        x.XQueryTree.argtypes = [
            ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(ctypes.c_ulong),
            ctypes.POINTER(ctypes.c_ulong), ctypes.POINTER(ctypes.POINTER(ctypes.c_ulong)),
            ctypes.POINTER(ctypes.c_uint),
        ]
        x.XFree.argtypes = [ctypes.c_void_p]
        self.t.XTestFakeKeyEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
        self.d = x.XOpenDisplay(None)
        if not self.d:
            raise RuntimeError("cannot open X display")
        self.root = x.XDefaultRootWindow(self.d)

        class XClassHint(ctypes.Structure):
            _fields_ = [("res_name", ctypes.c_char_p), ("res_class", ctypes.c_char_p)]

        class XWindowAttributes(ctypes.Structure):
            _fields_ = [
                ("x", ctypes.c_int), ("y", ctypes.c_int), ("width", ctypes.c_int), ("height", ctypes.c_int),
                ("border_width", ctypes.c_int), ("depth", ctypes.c_int), ("visual", ctypes.c_void_p),
                ("root", ctypes.c_ulong), ("c_class", ctypes.c_int), ("bit_gravity", ctypes.c_int),
                ("win_gravity", ctypes.c_int), ("backing_store", ctypes.c_int),
                ("backing_planes", ctypes.c_ulong), ("backing_pixel", ctypes.c_ulong),
                ("save_under", ctypes.c_int), ("colormap", ctypes.c_ulong),
                ("map_installed", ctypes.c_int), ("map_state", ctypes.c_int),
                ("all_event_masks", ctypes.c_long), ("your_event_mask", ctypes.c_long),
                ("do_not_propagate_mask", ctypes.c_long), ("override_redirect", ctypes.c_int),
                ("screen", ctypes.c_void_p),
            ]

        self.XClassHint, self.XWindowAttributes = XClassHint, XWindowAttributes
        x.XGetClassHint.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(XClassHint)]
        x.XGetWindowAttributes.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(XWindowAttributes)]

    def _children(self, win: int) -> list[int]:
        root, parent = ctypes.c_ulong(), ctypes.c_ulong()
        kids = ctypes.POINTER(ctypes.c_ulong)()
        n = ctypes.c_uint()
        if not self.x.XQueryTree(self.d, win, ctypes.byref(root), ctypes.byref(parent), ctypes.byref(kids), ctypes.byref(n)):
            return []
        out = [kids[i] for i in range(n.value)]
        if kids:
            self.x.XFree(kids)
        return out

    def clipdeck_window_visible(self) -> bool:
        stack = [self.root]
        while stack:
            win = stack.pop()
            hint = self.XClassHint()
            if self.x.XGetClassHint(self.d, win, ctypes.byref(hint)):
                name = (hint.res_name or b"").decode(errors="ignore").lower()
                cls = (hint.res_class or b"").decode(errors="ignore").lower()
                if "clipdeck" in (name, cls):
                    attrs = self.XWindowAttributes()
                    if self.x.XGetWindowAttributes(self.d, win, ctypes.byref(attrs)):
                        if attrs.map_state == 2 and attrs.width > 100 and attrs.height > 100:
                            return True
            stack.extend(self._children(win))
        return False

    def press(self, *keysyms: str) -> None:
        codes = [self.x.XKeysymToKeycode(self.d, self.x.XStringToKeysym(k.encode())) for k in keysyms]
        for kc in codes:
            self.t.XTestFakeKeyEvent(self.d, kc, 1, 0)
            self.x.XFlush(self.d)
            time.sleep(0.03)
        for kc in reversed(codes):
            self.t.XTestFakeKeyEvent(self.d, kc, 0, 0)
            self.x.XFlush(self.d)
            time.sleep(0.03)
        self.x.XSync(self.d, 0)


def clipdeck_pids() -> list[int]:
    me, found = os.getuid(), []
    my_home = f"HOME={HOME}".encode()
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            if entry.stat().st_uid != me:
                continue
            argv = (entry / "cmdline").read_bytes().split(b"\0")
            environ = (entry / "environ").read_bytes().split(b"\0")
        except OSError:
            continue
        names = {a.rsplit(b"/", 1)[-1] for a in argv}
        if b"clipdeck" in names and b"--background" in argv and my_home in environ:
            found.append(int(entry.name))
    return sorted(found)


def proc_ticks(pid: int) -> int:
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return int(fields[11]) + int(fields[12])


def proc_threads(pid: int) -> int:
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        if line.startswith("Threads:"):
            return int(line.split()[1])
    return -1


def main() -> int:
    print(f"ClipDeck 2.0 Rust smoke · DISPLAY={os.environ.get('DISPLAY')} · uid={os.getuid()}", flush=True)
    if not check("binary installed", LAUNCHER.exists(), str(LAUNCHER)):
        return 1

    log = open(OUT / "clipdeck.log", "w")
    app = subprocess.Popen([str(LAUNCHER), "--background"], stdout=log, stderr=subprocess.STDOUT)
    try:
        status = wait_for(lambda: "state=active" in cli("--status").stdout, timeout=15)
        if not check("starts and answers --status", bool(status), cli("--status").stdout.strip()):
            return 1

        pids = clipdeck_pids()
        if not check("one ClipDeck process", len(pids) == 1, str(pids)):
            return 1
        pid = pids[0]

        t = time.monotonic()
        second = cli("--background")
        check(
            "second launch hands over to running daemon",
            second.returncode == 0 and (time.monotonic() - t) < 3 and clipdeck_pids() == pids,
            f"exit {second.returncode}, {clipdeck_pids()}",
        )

        # 1) Arabic + English text capture
        marker = f"clipdeck smoke {os.getpid()} العربية تعمل"
        owner = own_clipboard("text", marker.encode("utf-8"))
        got = wait_for(lambda: db_rows("SELECT 1 FROM clips WHERE text_content = ?", (marker,)), timeout=8)
        check("captures copied text (incl. Arabic)", bool(got))
        owner.terminate()
        try:
            owner.wait(timeout=2)
        except Exception:
            pass

        # 2) Tracking link cleaned offline
        owner = own_clipboard("text", b"https://youtu.be/dQw4w9WgXcQ?si=TRACKING123")
        got = wait_for(
            lambda: db_rows(
                "SELECT text_content, original_text FROM clips WHERE text_content = ?",
                ("https://youtu.be/dQw4w9WgXcQ",),
            ),
            timeout=8,
        )
        check("cleans tracking from links", bool(got) and "si=" in (got[0][1] or ""), str(got[:1]))
        owner.terminate()
        try:
            owner.wait(timeout=2)
        except Exception:
            pass

        # 3) PNG image capture
        owner = own_clipboard("image", make_solid_png(320, 200, (0xEF, 0x6A, 0x4C)))
        got = wait_for(lambda: db_rows("SELECT image_width, image_height FROM clips WHERE kind = 'image'"), timeout=8)
        check("captures copied images", bool(got) and got[0] == (320, 200), str(got[:1]))
        owner.terminate()
        try:
            owner.wait(timeout=2)
        except Exception:
            pass

        # 4) --toggle opens and hides popup window
        x = _X()
        t_open = cli("--toggle")
        opened = bool(wait_for(x.clipdeck_window_visible, timeout=8))
        detail = "" if opened else f"rc={t_open.returncode} out={t_open.stdout.strip()!r} err={t_open.stderr.strip()!r} status={cli('--status').stdout.strip()!r}"
        check("--toggle opens the window", opened, detail)
        cli("--toggle")
        check("--toggle hides the window", bool(wait_for(lambda: not x.clipdeck_window_visible(), timeout=8)))

        # 5) Super+V global shortcut
        x.press("Super_L", "v")
        check("Super+V opens the window", bool(wait_for(x.clipdeck_window_visible, timeout=8)))
        x.press("Super_L", "v")
        check("Super+V hides the window", bool(wait_for(lambda: not x.clipdeck_window_visible(), timeout=8)))

        # 6) Feather-light idle: 0 CPU ticks, 1 OS thread!
        time.sleep(2.5)
        t0 = proc_ticks(pid)
        time.sleep(5.0)
        idle_ticks = proc_ticks(pid) - t0
        check("idle CPU == 0 over 5 s", idle_ticks <= 1, f"{idle_ticks} ticks")
        threads = proc_threads(pid)
        check("single OS thread at idle", threads == 1, f"{threads} thread(s)")

        # 7) Clean shutdown
        cli("--quit")
        code = app.wait(timeout=10)
        check("--quit exits cleanly", code == 0, f"exit code {code}")
    finally:
        if app.poll() is None:
            app.kill()
        log.close()

    failed = [n for n, ok, _ in _results if not ok]
    (OUT / "result.txt").write_text(
        "\n".join(f"{'PASS' if ok else 'FAIL'} {n} {d}" for n, ok, d in _results) + "\n"
    )
    print(f"\n{len(_results) - len(failed)}/{len(_results)} checks passed", flush=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
