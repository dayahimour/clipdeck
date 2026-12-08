# Plan — ClipDeck on Windows and macOS

Status: **planned** (2026-12-09). Read `AGENTS.md` first.

## Decisions (maintainer, 2026-12-09)

- **Windows first; macOS postponed.** No Apple Developer subscription for now, and no Mac available for the
  manual gate — so no macOS release until both exist (an unsigned, untested Mac build would fail the bar).
- **Windows ships unsigned at first**, with the SmartScreen step explained on the download page; apply to the
  SignPath Foundation for free signing later (prepare the CI signing step so it can be switched on).
- **macOS clipboard polling approved** (`changeCount` every ~0.5 s, macOS only) — the single documented
  exception to "no polling timers", for when macOS work starts.

## The bar (maintainer's words)

*Anyone who downloads it must be able to run it.* Not "it works on our machines": the exact file a user
downloads from the Releases page must install and work on a clean machine of every supported OS version,
with no Python, no terminal, and no unexplained security warning.

## What ports as-is

Storage (SQLite), the whole UI (`ui/`), link cleaning, i18n/RTL, config — pure Python + Qt, no changes.
`QSystemTrayIcon` and `QClipboard` work on both systems.

## What has to change (audit of `src/clipdeck`, 2026-12-09)

| Area | Linux today | Windows | macOS |
| --- | --- | --- | --- |
| `paths.py` | XDG dirs, `0700`/`0600` | `%APPDATA%` / `%LOCALAPPDATA%` (user-profile ACLs; chmod is a no-op) | `~/Library/Application Support/ClipDeck` |
| `ipc.py` | `AF_UNIX` + `SO_PEERCRED` | **CPython has no `AF_UNIX` on Windows** → named pipe (QLocalServer, i.e. QtNetwork on Windows only, or ctypes) | `AF_UNIX` works; peer check via `getpeereid`/`LOCAL_PEERCRED` |
| Clipboard watch | `dataChanged` (X11), `wl-paste` (Wayland) | `dataChanged` (Qt uses `AddClipboardFormatListener`) — no polling | **No change notification exists for background apps** → read `NSPasteboard.changeCount` every ~0.5 s. Cost ≈ 0, but it is the one exception to "no polling timers" and must be documented as such |
| Global hotkey | `XGrabKey` (`x11_hotkey.py`) | `RegisterHotKey` + native event filter (`WM_HOTKEY`) | Carbon `RegisterEventHotKey` (no permission needed) |
| Paste into previous app | XTest Ctrl+V | remember `GetForegroundWindow`, `SetForegroundWindow` + `SendInput` Ctrl+V | remember frontmost app, re-activate, `CGEventPost` Cmd+V — **needs the Accessibility permission**, asked on first use with a clear explanation; without it ClipDeck still copies, the user presses Cmd+V |
| Physical-key shortcuts | X11 scancode → key | `nativeVirtualKey` (VK codes are positional for letters, Arabic layout included) | `nativeVirtualKey` (`kVK_ANSI_*` are physical) |
| Autostart | systemd unit / XDG autostart | `HKCU\…\Run` value | LaunchAgent plist in `~/Library/LaunchAgents` |
| Startup tuning | GTK theme bypass, `mallopt`, `malloc_trim` | skip (already guarded) | skip (already guarded) |
| App identity | `.desktop`, hicolor icons | `.ico`, Start-menu entry | `.icns`, `LSUIElement` (menu-bar app, no Dock icon), monochrome template tray icon |
| Default shortcut | Super+V | **Win+V is taken by Windows' own clipboard history** → default Ctrl+Shift+V or Win+Shift+V (decide) | Cmd+Shift+V |

Dependencies: keep "PyQt6 only". Native calls via `ctypes` (user32 on Windows; objc runtime + Carbon +
ApplicationServices on macOS). PyObjC only if the ctypes route proves fragile.

## Packaging (the files users download)

- Built **on CI from a tag** (no hand-built releases): PyInstaller, one bundle per OS/arch, PyQt6 pinned.
- Windows: installer (Inno Setup, per-user, no admin) + portable `.zip`. x64 (runs on Windows-on-ARM via emulation).
- macOS: `.app` in a `.dmg`, separate **arm64** and **x86_64** builds (or universal2 if the Qt wheels allow).
- Minimum versions (Qt 6.7/6.8): Windows 10 1809+ / Windows 11; macOS 12+. Stated on the download page.

## Release gates — how we *know* it works

1. **Tests on all three OSes on every push** — add `windows-latest` and `macos-latest` to the CI matrix;
   Linux-only tests get explicit markers. (Free: public repo.)
2. **Clean-machine smoke test of the downloaded artifact**, per OS image (Windows Server 2022 + 2025;
   macOS 14 + 15 arm64; macOS Intel): a fresh job downloads the *release file* (not the source), installs it
   with Python removed from `PATH`, launches it, checks `--status` over IPC, puts text and an image on the
   real clipboard and verifies capture, opens the window, uploads a screenshot, uninstalls. A release is
   blocked unless every job is green.
3. **No OS block on first run** — signing:
   - macOS: Developer ID signing + notarization (**Apple Developer Program, 99 USD/year**). Without it,
     Gatekeeper refuses to open the app and users must find *System Settings → Privacy & Security → Open Anyway*
     — that fails the bar above.
   - Windows: unsigned apps run after *More info → Run anyway* (SmartScreen). Free signing for open-source
     projects via the SignPath Foundation (application + review); until then, document the warning.
4. **Manual checklist on real systems before each release** (what CI cannot do: a human pressing the global
   shortcut, pasting into another app, tray/menu-bar look, permission prompts, Arabic + English layouts):
   Windows 11 in a VM (Microsoft's free 90-day evaluation image) and a **real Mac** (macOS can't legally run
   in a VM on non-Apple hardware).
5. **Public pre-release** to a few testers on both systems before marking a release stable.

## Order of work

1. CI matrix on Windows/macOS + test markers (shows what breaks before any porting).
2. `paths.py`, `ipc.py`, autostart — make the app start and stay single-instance on both.
3. Windows backends (hotkey, paste), Windows packaging + smoke-test job, VM checklist.
4. macOS backends (pasteboard watch, hotkey, paste + Accessibility flow), packaging, signing/notarization, Mac checklist.
5. README/README.ar install sections per OS, CHANGELOG, release.

Windows first: cheaper to verify (free VM), no paid account required to ship. Steps 1–3 and 5 are the
current scope; step 4 waits for the decisions above to change.
