# ClipDeck 2.0 Architecture Guide (Feather Engine)

This document maps out every directory and module in **ClipDeck 2.0** (pure Rust) so contributors can quickly navigate the codebase.

## Directory Overview

```text
clipdeck/
├── .github/workflows/        # 3-OS CI (Linux/Windows/macOS), 17-distro matrix, and multi-OS Release workflow
├── assets/                   # Brand SVG, .desktop entry, hicolor icons, README media & screenshots
├── ci/distro/                # Distro container runner & zero-dep X11 smoke test driver
├── docs/                     # Architecture guide, changelog, and roadmap
├── scripts/                  # Developer runner (dev.sh)
├── install.sh / uninstall.sh # User-level Linux installer & uninstaller (no sudo)
├── Cargo.toml / Cargo.lock   # Pure-Rust package manifest & locked dependency graph
└── src/
    ├── main.rs               # CLI (`--toggle`, `--background`, `--settings`, `--bench`, `--render-*`)
    ├── lib.rs                # Crate exports
    ├── app.rs                # Shared cross-platform AppCore controller + PlatformHost trait
    ├── paths.rs              # Cross-platform private paths (Linux XDG, macOS App Support, Windows AppData)
    ├── config.rs             # AppConfig/ShortcutConfig, per-field fallback validation, atomic JSON save
    ├── i18n.rs               # Arabic (RTL) & English (LTR) strings, pluralization, time/byte formatters
    ├── storage.rs            # SQLite WAL (secure_delete=ON), SHA-256 dedup, pins, edit+undo, stats
    ├── linkclean.rs          # Zero-regex linear offline link cleaner (9 platforms, redirects, trackers)
    ├── search.rs             # L1-cache 128-bit AVX2 Bloom filter, Arabic orthographic folding, Frecency
    ├── physics.rs            # Analytical critically-damped harmonic spring ODE (zeta=1, omega0=66)
    ├── qoi.rs                # Lossless QOI codec, 36 MP bomb-safe PNG codec, bilinear resize, BLAKE3
    ├── ipc.rs                # Cross-platform local IPC (SO_PEERCRED, getpeereid, Windows Named Pipes)
    ├── platform/
    │   ├── mod.rs            # Session detection, CursorKind, DisplayEvent, SECRET_MIME_HINTS, memory trim
    │   ├── epoll_loop.rs     # Linux single-thread zero-idle-CPU epoll host driving AppCore
    │   ├── x11.rs            # Pure-Rust X11 (x11rb): ARGB32, double-buffered MIT-SHM, XKB, hardware cursors, XFixes, XTest
    │   ├── wayland.rs        # Pure-Rust Wayland: wl_shm memfd, layer-shell/xdg, ext/zwlr-data-control, wtype
    │   ├── tray.rs           # Pure-Rust D-Bus StatusNotifierItem + dbusmenu + cold-boot watcher re-registration
    │   ├── windows.rs        # Pure-Rust Win32 backend: UpdateLayeredWindow, AddClipboardFormatListener, WM_CHAR, tray
    │   ├── macos.rs          # Pure-Rust macOS backend: AppKit NSPanel, CGImage, Carbon hotkeys, NSPasteboard, NSStatusBar
    │   └── autostart.rs      # Cross-platform autostart (systemd/XDG, Windows Registry Run, macOS LaunchAgent)
    └── render/
        ├── mod.rs            # Color, GRAPHITE & PAPER palettes, OS dark detection (Linux/Win/macOS), Canvas
        ├── sdf.rs            # AVX2 analytic rounded-rect SDF + erf Gaussian drop shadow
        ├── text.rs           # mmap system fonts (Linux/Win/macOS), rustybuzz + unicode-bidi shaping, LineCache
        ├── icons.rs          # resvg/tiny-skia icons, Simple Icons platform marks, embedded brand SVG
        ├── popup_view.rs     # O(1) virtualized list, hover preview tooltip, link diff/image preview, editor, context menu
        └── settings_view.rs  # 4-tab Settings overlay (General, Shortcuts + live recorder, Privacy, About)
```

## Core Engineering Pillars

1. **Zero-GPU Direct-to-SHM Rendering:** A `476×596` RGBA32 framebuffer (`1.08 MB`) fits comfortably inside modern CPU L3 cache. Rendering directly into MIT-SHM (`X11`) or `wl_shm` (`Wayland`) avoids Mesa/EGL/GLX's ~60 MB memory and multi-thread overhead while achieving `~1.1 ms` (`906 FPS`) warm frames and instant `madvise(MADV_DONTNEED)` hibernation.
2. **Single-Thread `epoll` Event Loop:** Every file descriptor — display server, Unix IPC socket, D-Bus session tray socket, `signalfd`, on-demand `timerfd` (frame VSync & housekeeping), and Wayland clipboard pipes — sleeps in one `epoll_wait(..., -1)` call. At rest: **1 thread, 0 CPU ticks, 0 wakeups/sec**.
3. **Zero Runtime Shared-Library Fragility:** Pure-Rust protocol implementations (`x11rb`, `wayland-client`, hand-written D-Bus wire protocol) and bundled SQLite mean the standalone `6.2 MB` binary links only `libc`, `libm`, and `libgcc_s`.
4. **Hardware-Adaptive Physics & L1-Cache Search:** Closed-form critically-damped springs ($\zeta = 1$) adapt seamlessly to exact display refresh rates (`XRandR`/`wl_output`), while a 128-bit AVX2 SoA Bloom filter searches 2,000 Arabic+English items in `~15 µs` with zero input debounce.
5. **Privacy & Backward Compatibility:** 100% compatible with ClipDeck v1.x `history.db` and `settings.json`; strict `0700`/`0600` permissions, `O_NOFOLLOW`, `SO_PEERCRED`, `secure_delete=ON`, and pre-read password-manager MIME filtering.
