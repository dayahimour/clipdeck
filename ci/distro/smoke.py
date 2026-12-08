"""End-to-end smoke test of an *installed* ClipDeck on a real (virtual) X11 display.

Run by `ci/distro/run.sh` inside a fresh distro container, as a normal user, after
`install.sh` succeeded, with the venv's Python (it has PyQt6) and DISPLAY set to an
Xvfb server. It drives ClipDeck exactly like a user would — the launcher in
~/.local/bin, the real clipboard, the global shortcut — and checks the results in
the history database.

Exit code 0 = every check passed. Writes a log and a screenshot to $SMOKE_OUT.
"""

from __future__ import annotations

import ctypes
import ctypes.util
import os
import sqlite3
import subprocess
import sys
import textwrap
import time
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


def wait_for(predicate, timeout: float = 15.0, step: float = 0.25):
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


# --------------------------------------------------------------------------- clipboard owner
# A separate process owns the X11 selection (like any app the user copies from) and
# serves it until it is replaced, so ClipDeck reads it through the real X protocol.
_OWNER = textwrap.dedent(
    """
    import sys
    from PyQt6.QtCore import QTimer
    from PyQt6.QtGui import QColor, QImage
    from PyQt6.QtWidgets import QApplication
    app = QApplication(["smoke-clipboard-owner"])
    cb = app.clipboard()
    kind, payload = sys.argv[1], sys.argv[2]
    def arm():
        if kind == "text":
            cb.setText(payload)
        else:
            img = QImage(320, 200, QImage.Format.Format_ARGB32)
            img.fill(QColor(payload))
            cb.setImage(img)
        print("owned", flush=True)
    QTimer.singleShot(50, arm)
    QTimer.singleShot(20000, app.quit)
    app.exec()
    """
)


def own_clipboard(kind: str, payload: str) -> subprocess.Popen:
    proc = subprocess.Popen(
        [sys.executable, "-c", _OWNER, kind, payload],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        env={**os.environ, "QT_QPA_PLATFORM": "xcb"},
    )
    assert proc.stdout is not None
    line = proc.stdout.readline().strip()
    if line != "owned":
        print(f"clipboard owner said: {line!r}", flush=True)
    return proc


# --------------------------------------------------------------------------- X11 helpers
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
            ctypes.c_void_p,
            ctypes.c_ulong,
            ctypes.POINTER(ctypes.c_ulong),
            ctypes.POINTER(ctypes.c_ulong),
            ctypes.POINTER(ctypes.POINTER(ctypes.c_ulong)),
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
        """True when a ClipDeck top-level of real size is mapped (IsViewable)."""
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
    """Running ClipDeck app processes of this user (no pgrep: not on every distro)."""
    me, found = os.getuid(), []
    my_home = f"HOME={HOME}".encode()  # ignore a ClipDeck the same user runs elsewhere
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
    return int(fields[11]) + int(fields[12])  # utime + stime


def proc_threads(pid: int) -> int:
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        if line.startswith("Threads:"):
            return int(line.split()[1])
    return -1


def screenshot(name: str) -> None:
    code = textwrap.dedent(
        f"""
        from PyQt6.QtWidgets import QApplication
        app = QApplication(["smoke-shot"])
        app.primaryScreen().grabWindow(0).save({str(OUT / name)!r})
        """
    )
    subprocess.run([sys.executable, "-c", code], env={**os.environ, "QT_QPA_PLATFORM": "xcb"}, timeout=30)


# --------------------------------------------------------------------------- the run
def main() -> int:
    print(f"python {sys.version.split()[0]} · DISPLAY={os.environ.get('DISPLAY')} · user={os.getuid()}", flush=True)
    if not check("launcher installed", LAUNCHER.exists(), str(LAUNCHER)):
        return 1

    log = open(OUT / "clipdeck.log", "w")
    app = subprocess.Popen([str(LAUNCHER), "--background"], stdout=log, stderr=subprocess.STDOUT)
    try:
        status = wait_for(lambda: "state=active" in cli("--status").stdout, timeout=30)
        if not check("starts and answers --status", bool(status), cli("--status").stdout.strip()):
            return 1

        pids = clipdeck_pids()
        if not check("one ClipDeck process", len(pids) == 1, str(pids)):
            return 1
        pid = pids[0]

        t = time.monotonic()
        second = cli("--background")
        quick = time.monotonic() - t < 5
        check(
            "second launch hands over to the running one",
            second.returncode == 0 and quick and clipdeck_pids() == pids,
            f"exit {second.returncode}, {clipdeck_pids()}",
        )

        # 1) Text copied in another app is recorded.
        marker = f"clipdeck smoke {os.getpid()} العربية تعمل"
        owner = own_clipboard("text", marker)
        got = wait_for(lambda: db_rows("SELECT 1 FROM clips WHERE text_content = ?", (marker,)), timeout=10)
        check("captures copied text (incl. Arabic)", bool(got))
        owner.terminate()

        # 2) A tracking link is cleaned on the way in, original kept.
        owner = own_clipboard("text", "https://youtu.be/dQw4w9WgXcQ?si=TRACKING123")
        got = wait_for(
            lambda: db_rows(
                "SELECT text_content, original_text FROM clips WHERE text_content = ?",
                ("https://youtu.be/dQw4w9WgXcQ",),
            ),
            timeout=10,
        )
        check("cleans tracking from links", bool(got) and "si=" in (got[0][1] or ""), str(got[:1]))
        owner.terminate()

        # 3) Images are recorded.
        owner = own_clipboard("image", "#ef6a4c")
        got = wait_for(lambda: db_rows("SELECT image_width, image_height FROM clips WHERE kind = 'image'"), timeout=10)
        check("captures copied images", bool(got) and got[0] == (320, 200), str(got[:1]))
        owner.terminate()

        # 4) The window opens and closes from the CLI (what Wayland users bind).
        x = _X()
        cli("--toggle")
        check("--toggle opens the window", bool(wait_for(x.clipdeck_window_visible, timeout=10)))
        screenshot("window.png")
        cli("--toggle")
        check("--toggle hides the window", bool(wait_for(lambda: not x.clipdeck_window_visible(), timeout=10)))

        # 5) The global shortcut works (X11: Super+V grabbed by ClipDeck itself).
        x.press("Super_L", "v")
        check("Super+V opens the window", bool(wait_for(x.clipdeck_window_visible, timeout=10)))
        x.press("Super_L", "v")
        check("Super+V hides the window", bool(wait_for(lambda: not x.clipdeck_window_visible(), timeout=10)))

        # 6) Light at idle: no CPU burned, few threads.
        time.sleep(3)
        t0 = proc_ticks(pid)
        time.sleep(10)
        idle_ticks = proc_ticks(pid) - t0
        check("idle CPU ~0 over 10 s", idle_ticks <= 3, f"{idle_ticks} ticks")
        threads = proc_threads(pid)
        check("few threads at idle", 0 < threads <= 8, f"{threads} threads")

        # 7) Clean shutdown.
        cli("--quit")
        try:
            code = app.wait(timeout=15)
        except subprocess.TimeoutExpired:
            code = None
        check("--quit exits cleanly", code == 0, f"exit code {code}")
    finally:
        if app.poll() is None:
            app.kill()
        log.close()

    text = (OUT / "clipdeck.log").read_text(errors="replace")
    check("no Python traceback in the app log", "Traceback" not in text)

    failed = [n for n, ok, _ in _results if not ok]
    (OUT / "result.txt").write_text(
        "\n".join(f"{'PASS' if ok else 'FAIL'} {n} {d}" for n, ok, d in _results) + "\n"
    )
    print(f"\n{len(_results) - len(failed)}/{len(_results)} checks passed", flush=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
