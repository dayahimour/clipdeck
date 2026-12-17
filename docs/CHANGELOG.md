# Changelog

All notable changes to **ClipDeck** will be documented in this file.

## [2.0.3] - 2026-12-17

### Windows Native App Icon & Start Menu Launch Fix
- **Embedded Windows Application Icon (`clipdeck.exe` & Start Menu):** added a multi-resolution `assets/icons/clipdeck.ico` (`16×16`–`256×256`) and a zero-dependency pure-Rust `build.rs` Win32 `.res` embedder so `clipdeck.exe`, Explorer, Taskbar, and the Start Menu shortcut natively display the official ClipDeck coral logo (`install.ps1` binds `IconLocation` and notifies Windows Shell via `SHChangeNotify` for immediate icon refresh).
- **Reliable Windows Start Menu Launch (`--show` + Foreground Activation):** added `--show` CLI flag (used by the Start Menu shortcut and bare `clipdeck.exe` launches so clicking ClipDeck always opens and raises it instead of toggling closed), transferred foreground activation privilege via `AllowSetForegroundWindow(ASFW_ANY)` before IPC wake, attached briefly via `AttachThreadInput` + `BringWindowToTop` + `SetForegroundWindow` in `Win32Host::show_popup`, and extended the Windows `FocusOut` grace period (`320 ms`) so Start Menu close animations never hide the popup.
- **Zero Clipboard Lock Contention on Windows:** `Win32Host` now copies raw `CF_DIBV5`/`CF_DIB` bytes and calls `CloseClipboard()` immediately before PNG encoding so `.NET` / Office `OleFlushClipboard` never contends with ClipDeck.

## [2.0.2] - 2026-12-17

### Reliability Fixes (Linux X11 · Windows Clipboard · UI)
- **Windows Image Capture (`CF_BITMAP` / `CF_DIBV5` / `BI_BITFIELDS`):** fixed capturing screenshots and bitmaps placed by PrintScreen, Snipping Tool, Paint, and .NET (`CF_BITMAP` / `CF_DIBV5` with automatic `CF_DIB` synthesis), added full `BI_BITFIELDS` + `BITMAPV4/V5HEADER` mask offset decoding with opaque XRGB fallback, and added brief `OpenClipboard` contention retries so copies from busy apps are never dropped.
- **Linux X11 Hotkey & Stacking Reliability (`Super+V`):** drained in-memory buffered `x11rb` events before sleeping in `epoll_wait`, re-applied `_NET_WM_STATE` (`ABOVE`, `SKIP_TASKBAR`, `SKIP_PAGER`) and `_NET_ACTIVE_WINDOW` on every popup show (since `xfwm4` strips states on withdraw), re-bound global grabs after `MappingNotify`/`XkbMapNotify`, and kept global hotkeys bound while Settings is open (only ungrabbing while actively recording a new shortcut).
- **Confirmation Dialog Language Sync:** themed confirmation dialogs opened from Settings now follow the active preview language (`settings.draft.language`) instead of the saved language.

## [2.0.1] - 2026-12-17

### UX Polish & Cross-Platform Fixes (Linux · Windows · macOS)
- **Settings Dropdown Menus:** replaced single-click cycling on Language, Theme, and Window position with native floating dropdown menus (chevron indicator, coral active checkmark, keyboard `↑/↓/Enter/Esc`, outside-click dismissal, and a scalable `SUPPORTED_LANGUAGES` registry ready for additional locales).
- **Quit Protection & Windows Relaunch:** added a bilingual Quit confirmation dialog (`ConfirmKind::Quit`) across Linux, Windows, and macOS (from both the `⋯` menu and system tray) to prevent accidental quits from stopping shortcuts and clipboard recording, while keeping CLI `--quit` immediate for scripts/CI; `install.ps1` also binds `Ctrl+Alt+V` on the Windows Start Menu shortcut (`--toggle`) so Windows can wake ClipDeck even after quitting.
- **Accurate Code Detection:** replaced naive substring checks (`"from "`, `"let "`, `"class "`, `"return "`, `"package "`) with syntax-aware linear detection so normal English prose (e.g. `"Hello from Lenovo…"`) is classified as `Text` rather than `Code`.
- **Window Edge Padding & Memory Metrics:** added a consistent `10 px` screen-edge safety margin on Linux (X11), Windows, and macOS so the floating card never clips flush against the monitor top/edge, and implemented native process memory reporting in `--bench` on Windows (`K32GetProcessMemoryInfo`) and macOS (`getrusage`).

## [2.0.0] - 2026-12-16

### Complete Pure-Rust Rewrite — Feather Engine
ClipDeck has been rewritten from the ground up in **pure Rust**, retiring the legacy Python/PyQt6 stack (archived on tag `v1.2.0`) while maintaining 100% backward compatibility with existing `~/.local/share/clipdeck/history.db` databases and `~/.config/clipdeck/settings.json` files.

- **Single `6.4 MB` standalone binary (down from 241 MB):** links ONLY `libc.so.6`, `libm.so.6`, and `libgcc_s.so.1` on Linux — zero Python, Qt, GTK, X11/Wayland/D-Bus `.so`, WebView2/Electron, or Mesa/OpenGL dependencies.
- **Cross-Platform Native Architecture (Linux · Windows · macOS):** unified pure-Rust `AppCore` engine + `PlatformHost` trait driving Linux (X11 & Wayland, x86_64 & ARM64, glibc & static musl), Windows 10/11 (Win32 `UpdateLayeredWindow`, HiDPI Per-Monitor V2, `AddClipboardFormatListener`, dual `PNG`+`CF_DIB` clipboard, `Shell_NotifyIconW`, `WM_CHAR` IME, Named Pipes), and macOS (AppKit `ClipDeckPanel`, `CGImage`, Carbon `RegisterEventHotKey`, `NSPasteboard`, `NSStatusBar` + `NSMenu` with `20×20` thumbnails, native `Cmd` shortcuts, `ClipDeck.app` packager).
- **Feather-light memory & absolute zero idle CPU:** live-measured **`2.0 MB` private memory (`USS`/`PSS`)**, `4.2 MB` RSS, and **`940 KB` anonymous heap** at idle (down from `57.7 MB`–`120 MB`), `1` OS thread total, `0.0%` CPU and `0` wakeups at rest via single-thread `epoll_wait` + on-demand `timerfd` + `madvise(MADV_DONTNEED)` hibernation.
- **Direct-to-SHM AVX2 Tear-Free Renderer:** double-buffered `MIT-SHM` with `ShmCompletion` pacing, `background_pixmap(NONE)`, VSync-coalesced kinetic scrolling, analytic rounded-rect SDF + `erf` Gaussian drop shadow (`0.77 ms`), HarfBuzz-grade Arabic RTL & bidirectional shaping (`rustybuzz` + `unicode-bidi` + `swash`) with per-character font fallback (`~2.0 ms` warm frame paint, `~489 FPS`), and critically-damped spring physics ($\zeta=1$) synchronized to exact display Hz.
- **Native Multi-Layout Keyboard, Tray Thumbnails & Hardware Polish:** pure-Rust XKB extension (`xkb_use_extension` + `xkb_get_map` group/level resolution so multi-layout setups like `dz,ara` type Arabic/French accurately while keeping physical-key shortcuts), full `dbusmenu` v3 (`EventGroup`, `AboutToShowGroup`, `GetProperty`) tray menu with `24×24` image thumbnails and RTL layout, hardware OS pointer cursors (`Pointer`, `Text`, `Move`, `Default`), tactile hover states, and floating **Hover Preview Tooltips** for long text and images.
- **L1-cache 128-bit AVX2 Arabic + Frecency search:** searches 2,000 items in `14–18 µs` with zero debounce and built-in Arabic orthographic folding (`أ/إ/آ→ا`, `ة→ه`, `ى→ي`, tashkeel stripping).
- **Reboot-Proof Desktop Integration:** D-Bus `StatusNotifierItem` subscribes to `NameOwnerChanged` for `org.kde.StatusNotifierWatcher` so the tray icon automatically re-registers if ClipDeck boots before the desktop panel, and `epoll_loop` exits cleanly within `~15 ms` on X11 disconnect/logout for safe `systemd` restart.
- **Full Feature Parity:** 4-tab Settings UI with interactive shortcut recorder & conflict checking, soft-wrapped in-place text editor with 5 s Undo, right-click context menu, hover preview tooltip, link diff preview, full image preview & save, confirmation dialogs, QOI thumbnails, linear-time zero-regex link cleaner (`1.85 µs/link`), and native autostart (`systemd --user`/XDG, Windows Registry Run, macOS LaunchAgent).
- **Universal Installers, 8-Target Releases & 3-OS CI:** `install.sh` / `uninstall.sh` (Linux x86_64/ARM64 glibc/musl + macOS, SHA-256 verified binary download or source build), `install.ps1` / `uninstall.ps1` (zero-admin Windows x86_64/ARM64), `scripts/package-macos-app.sh` (`ClipDeck.app`), and GitHub Actions running live Linux/Windows/macOS smoke tests plus a 17-distro Linux matrix.

## [1.2.1-dev / Previous Unreleased]

### Every Linux distribution, tested
- New CI matrix (`.github/workflows/distros.yml`): on every change and weekly, a fresh container of Ubuntu 22.04/24.04/newest, Debian 12/13, Linux Mint 22, Kali (as a user and as root), Fedora, AlmaLinux 9/10, Arch, Manjaro, openSUSE Tumbleweed/Leap, Alpine and Void installs ClipDeck as a user, follows only the installer's own instructions, and drives the installed app on a virtual X11 display (copy text/links/images, Super+V, idle CPU, clean quit).
- Installer: picks the newest Python 3.10+ when `python3` is old (openSUSE Leap, RHEL 9); knows Alpine and Void; when Qt can't load, asks the system which libraries are missing and prints one exact install command (it used to stop with no instruction on minimal Ubuntu, Debian, Fedora and openSUSE); never tries to compile PyQt6; uses the distro's PyQt6 on musl.
- Fix: `clipdeck --quit` raised an error inside the IPC loop while shutting down.

### Edit any clip
- The preview of any text clip has **Edit** (<kbd>Ctrl</kbd>+<kbd>E</kbd>, or "Edit text" in the right-click menu): edit in place, **Save** with <kbd>Ctrl</kbd>+<kbd>S</kbd>, **Cancel** with <kbd>Esc</kbd>. Unsaved changes are never dropped without asking, and every save can be undone from the toast for five seconds.
- Any size up to the text limit (1,000,000 characters by default): editing always loads the full text first, so a long clip is never saved truncated. A 900,000-character clip opens for editing in under 0.1 s, and its memory is returned when the editor closes.
- Saving keeps the clip's place and pin, re-detects its type (text, code, link…), and merges it with an identical entry instead of creating a duplicate. A cleaned link keeps its original while it is still a link to the same site. Windows (CRLF) line endings are preserved.
- Images are not editable.

### Polish
- Singular forms: "1 item", "1 tracking parameter removed", "1 link cleaned" (no more "1 items" / "(s)").

### Lighter
- Measured on X11 · XFCE against 1.2.0, both freshly started with `--background`: private memory at idle 66.7 → 57.7 MB, with the window open 74.5 → 62.6 MB; threads 12 → 3; 0 CPU ticks and ~1 wake-up per 30 s at idle.
- No helper threads: X11 global shortcuts and the Wayland `wl-paste --watch` bridge run on the main event loop (socket notifiers).
- The GTK 3 platform theme (and its four GLib threads) is no longer loaded; dark/light is read from the desktop's own settings files. `QtNetwork` is gone: single-instance IPC is a plain Unix socket, and `clipdeck --toggle/--status` no longer imports Qt at all.
- The window is built once, off the startup path, and kept, so `Super+V` stays instant; after 15 s hidden its rows are dropped and freed memory is returned to the system.
- glibc is told to return freed memory instead of hoarding it; SQLite uses a small page cache.

### Huge text and images
- The list and tray load short summaries only, so a multi-megabyte clip costs almost nothing until you open it (a 900,000-character copy adds ~1.4 MB).
- The preview shows the first 120,000 characters with **Load full text**; copy and paste always use the whole clip.
- Copies larger than the text limit are rejected before being decoded; link scanning is linear-time; image decompression bombs (> 36 MP) are refused.

### Security
- Deleted clips are overwritten on disk (`secure_delete`); "Clear all" also vacuums the database.
- Database and image files are created `0600`; symlinked data paths are refused; the IPC socket checks the peer's user id and never takes over a live socket.
- More password-manager hints are honoured; NUL bytes are stripped (they broke the panel menu over D-Bus); an X11 error can no longer terminate the app.

## [1.2.0] - 2026-12-07

### Link cleaning (new)
- Copied links are cleaned of tracking parameters automatically, offline — ported from the dayahimour.org Link Cleaner: platform-aware rules for X, YouTube, Instagram, TikTok, Facebook, Threads, LinkedIn, Reddit and Spotify (content pages lose their whole tail; timestamps, playlists and carousel slides are kept).
- Extras: redirect wrappers (Google, Facebook, Instagram, Threads, YouTube, Reddit, LinkedIn, Steam, Tumblr) are unwrapped offline; `utm_*`, `fbclid`, `gclid` and similar are removed on any site without touching its path or fragment; shorteners are recognised but never followed.
- The clean link replaces the clipboard (only when exactly one link was copied), the original is kept ("Copy original link"), and the same video shared with different share IDs becomes one entry.
- Link rows show the platform's mark and name; the preview shows the original with removed parts struck through, then the clean link.
- "Copy with clean links" for free text that contains links; Settings → Privacy gains a Links group and a lifetime "trackers removed" counter.

### Install & first run
- One-line install: `curl -fsSL https://raw.githubusercontent.com/dayahimour/clipdeck/main/install.sh | bash` (fetches the project with git or curl, no sudo).
- The interface language now follows the system locale on first run (Arabic for Arabic locales, English otherwise).

### Fixes
- Empty-state messages (Pinned, search, empty history) were clipped.
- Copy-only button is back on the selected row; hover shows a preview of long text.
- Installer: detects missing venv, too-old or incomplete PyQt6 (QtSvg), libxcb-cursor, libXtst, wl-clipboard and GNOME's hidden tray, with per-distro fixes; forces a complete PyQt6 into the venv when the system copy is incomplete.
- Tray menu is built ahead of time (D-Bus panels showed an empty menu); idle wakeups removed (no polling timers).

## [1.1.0] - 2026-12-07

### Design
- New visual language: warm graphite / paper neutrals with a single coral accent; content-first list rows instead of boxed cards.
- New app icon and a panel (tray) icon drawn natively at every size (16–128 px), legible on dark and light panels, with a distinct paused state.
- Search-first header with an overflow menu; text filter tabs; date sections (Pinned · Today · Yesterday · This week · Older).
- Row actions appear only on the selected row; hold Ctrl to reveal quick-pick numbers.
- Settings rebuilt with sidebar navigation, grouped rows, toggle switches and an About page.
- Themed confirmation dialogs, menus and tooltips; "Match system" theme option.
- Painted window shadow (no per-frame graphics effect) and automatic square fallback when no compositor is running.

### User experience
- Undo for deletions (5 s); counts shown after clearing; the tray "Clear unpinned" now asks for confirmation.
- Right-click context menu on items; Home/End, Ctrl+F; selection follows the pointer only when it actually moves.
- Lazy rendering of long histories, debounced search, cached thumbnails.
- Search results show a snippet around the match; Arabic layout keeps Latin text, code and numbers correctly aligned.
- Re-copying the same text now moves it back to the top.
- `clipdeck --settings` works even when ClipDeck isn't running; desktop entry gains Settings / Pause actions.

### Security & privacy
- Data and config directories are created and enforced as owner-only (0700).
- IPC socket moved from a shared `/tmp` name to `$XDG_RUNTIME_DIR/clipdeck/ipc.sock` with owner-only access; unknown commands are rejected.
- Content marked secret by password managers (KeePassXC, KDE Wallet, Bitwarden, 1Password …) is never recorded.
- Search escapes SQL `LIKE` wildcards; stored file names are validated before use.
- Wayland: clipboard is read through `wl-paste`, so background capture works where Qt alone cannot see it.

### Fixes
- One malformed value in `settings.json` no longer resets every setting.
- `systemctl` calls have timeouts; autostart `Exec=` paths are quoted; systemd unit retries until the session is ready.
- X11 `WM_CLASS` is now `clipdeck` so panels match windows to the launcher.
- JPEG export flattens transparency onto white instead of black.

## [1.0.0] - 2026-12-06

### Added
- Modern frameless floating clipboard card UI with Dark and Light themes.
- Full bilingual support: Arabic (RTL) and English (LTR) with live switching.
- Automatic capture of text (with URL, Code, Email, and Hex Color swatch detection) and images/screenshots with smooth rounded thumbnails.
- Relative and exact date/time stamps on every clipboard item.
- Multi-item pinning anchored at the top of the deck and protected from auto-pruning.
- Terminal-aware auto-paste (`Ctrl+Shift+V` for terminals, `Ctrl+V` for standard apps) plus copy-only mode (`Shift+Enter`).
- Live-rebindable X11 global shortcuts (`Super+V`, `Super+Shift+V`) and customizable in-card shortcuts via an interactive key recorder.
- Wayland compatibility via `clipdeck --toggle` IPC socket and `wl-paste --watch`.
- Full-content text & image preview modal with PNG/JPEG image export.
- System tray integration, Privacy/Pause recording mode, and XDG autostart support.
- Universal Linux installer (`install.sh`), uninstaller (`uninstall.sh`), and automated `pytest` suite.
