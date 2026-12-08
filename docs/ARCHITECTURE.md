# ClipDeck Architecture Guide

This document maps out every directory and module in **ClipDeck** so contributors can quickly find where to make changes.

## Directory Overview

```text
clipdeck/
├── .github/                  # GitHub Actions CI & issue templates
├── assets/                   # App icon (SVG + hicolor PNGs), .desktop launcher, README screenshots
├── docs/                     # Architecture guide, changelog, and roadmap
├── scripts/                  # Dev runner, screenshot generator, icon builder
├── src/clipdeck/             # Main Python package (src-layout)
│   ├── __init__.py           # App metadata and version
│   ├── __main__.py           # `python -m clipdeck` entry point
│   ├── cli.py                # CLI flags (`--toggle`, `--background`, `--status`, etc.)
│   ├── app.py                # Central controller wiring storage, monitor, hotkeys, UI, IPC
│   ├── paths.py              # XDG paths; owner-only (0700) dirs; private runtime dir for the socket
│   ├── config.py             # Typed settings dataclasses, validation, atomic JSON save/load
│   ├── i18n.py               # Arabic (RTL) & English (LTR) strings + time/size formatting
│   ├── storage.py            # SQLite WAL history, SHA-256 dedup, pinning, image/thumb cleanup
│   ├── ipc.py                # Single-instance local socket server/client (`QLocalServer`)
│   ├── monitor.py            # Clipboard monitor: echo suppression, secret-hint skipping, wl-paste reader, link cleaning on capture
│   ├── linkclean.py          # Offline link cleaner: platform rules, redirect unwrapping, generic trackers (pure Python)
│   ├── platform/             # OS & display-server abstractions
│   │   ├── __init__.py       # Session detection (X11 vs Wayland) + compositor detection
│   │   ├── x11_hotkey.py     # Dedicated X11 `XGrabKey` thread via ctypes `libX11`
│   │   ├── x11_paste.py      # `_NET_ACTIVE_WINDOW` restore + terminal-aware `libXtst` paste
│   │   ├── wayland_watch.py  # Background `wl-paste --watch` bridge for Wayland
│   │   └── autostart.py      # XDG `~/.config/autostart/clipdeck.desktop` manager
│   ├── resources/            # Brand mark (clipdeck.svg) shipped with the package
│   └── ui/                   # PyQt6 user interface
│       ├── theme.py          # Graphite/Paper palettes, type, icon set, logo & tray rendering, QSS
│       ├── widgets.py        # `ClipRow`, `ElidedLabel`, `ToggleSwitch`, `Toast`, `KeySequenceRecorder`, `ConfirmDialog`
│       ├── popup.py          # Search-first window with lazily rendered, date-grouped list
│       ├── preview_dialog.py # Full text / image viewer with Copy, Paste, Pin, Save
│       ├── settings_dialog.py# Sidebar Settings (General, Shortcuts, Privacy & storage, About)
│       └── tray.py           # Panel icon and quick-access menu
└── tests/                    # Automated unit & headless UI smoke tests (`pytest`)
```

## Key Design Decisions

1. **Zero Exotic Runtime Dependencies**: Runs solely on Python 3.10+, PyQt6, SQLite (stdlib), and standard Linux shared libraries (`libX11`, `libXtst`) via `ctypes`.
2. **Layout-Independent Shortcuts**: Both X11 global hotkeys (hardware keycodes) and in-card shortcuts (with X11 scancode fallback) work seamlessly when switching between Arabic and English keyboard layouts.
3. **100% Local XDG Storage**: User data stays strictly under `~/.local/share/clipdeck` and `~/.config/clipdeck` — never inside the repository directory.
4. **Live Dev Iteration**: Running `make install-dev` or `./scripts/dev.sh` executes directly from `src/clipdeck/` so code changes take effect immediately on restart.

5. **Design system in one place**: every colour, size and icon comes from `ui/theme.py`. Rows use objectName-based QSS; avoid inline styles in widgets.
6. **Privacy by construction**: owner-only storage, a private IPC socket, and secret MIME hints honoured before anything touches the database.
