# AGENTS.md — ClipDeck

Guide for AI coding agents (Claude Code, Codex, Cursor, Copilot …) and new contributors.
Read this before changing anything. `CLAUDE.md` points here.

---

## 1. What ClipDeck is

A feather-light, private, zero-GPU, keyboard-first **clipboard history manager for Linux, Windows, and macOS**, written in **pure Rust**.
Press <kbd>Super</kbd>+<kbd>V</kbd>, search everything you copied — text and images — and paste it
straight back into the app you were using. Every link you copy is cleaned of tracking
parameters on the way in, offline.

- **Pure Rust (2021 edition)** · single `6.3 MB` standalone binary on Linux linking ONLY `libc`, `libm`, `libgcc_s`; native Win32 on Windows (`windows-sys`) and native AppKit/CoreGraphics/Carbon on macOS.
- Zero Qt, zero Python, zero GTK, zero X11/Wayland/D-Bus `.so`, zero WebView2/Electron, zero Mesa/OpenGL/Vulkan.
- Bundled SQLite (`rusqlite`, WAL, `secure_delete=ON`), pure-Rust X11 (`x11rb` + `xkb` + double-buffered `MIT-SHM`), pure-Rust Wayland (`wayland-client`), pure-Rust D-Bus SNI/dbusmenu tray (with `StatusNotifierWatcher` cold-boot re-registration), Win32 `UpdateLayeredWindow` + `Shell_NotifyIconW`, macOS `NSPanel` + `NSStatusBar`, HarfBuzz-grade shaping (`rustybuzz` + `unicode-bidi` + `swash`), SVG rasterization (`resvg`/`tiny-skia`).
- Public, MIT-licensed: <https://github.com/dayahimour/clipdeck> (maintainer: **dayahimour**).
- Current version: see `Cargo.toml` (`version = "2.0.0"`). (Legacy Python/PyQt6 v1.2.0 remains archived in Git history on tag `v1.2.0`.)

## 2. Why it exists — the idea behind it

ClipDeck comes from two real frustrations of its maintainer, in this order:

1. **"Where did that thing I copied go?"** As a daily Linux user, the maintainer kept losing text
   and screenshots copied minutes or days earlier — Linux desktops keep only the *last* clipboard
   item, and existing managers felt dated, heavy, or broke Arabic text. ClipDeck is the answer:
   every copy is kept, searchable, pinnable, one shortcut away, and it looks and feels native.
2. **"Why does every link I share carry a tracker?"** Using X (Twitter), every *Share → Copy link*
   appends `?s=20&t=…`; YouTube adds `?si=`, Instagram `?igsh=`. The maintainer had already built a
   **Link Cleaner** web tool for this (dayahimour.org/link-cleaner). Since ClipDeck sees every copy
   anyway, that tool is built into the capture path, so links are clean *before* you paste them.

Keep both ideas central: **instant recall of everything you copied**, and **privacy by default**.

## 3. Product principles (non-negotiable)

| Principle | What it means in code |
| --- | --- |
| **Local only** | No network requests, ever. No telemetry. Shortened links (`t.co`) are recognised but never expanded. |
| **Private by default** | Data/config dirs are `0700`, files `0600` (`paths.rs`, symlink-refusing `O_NOFOLLOW`); IPC socket lives in `$XDG_RUNTIME_DIR` with `SO_PEERCRED` UID verification; content marked secret by password managers (`x-kde-passwordManagerHint` …) is skipped before reading payloads. |
| **Never surprise the user** | Only a clipboard holding *exactly one link* is rewritten; free text is never modified. The original link is always kept (`original_text`). Deletes and in-place edits have 5 s Undo; clears ask first. |
| **Keyboard-first** | Every action has a shortcut; shortcuts follow the physical key across layouts (Arabic ↔ English). |
| **Feather-light** | `6.2 MB` binary, `~5 MB` idle USS (`~556 KB` RssAnon), **1 OS thread**, **0 idle CPU / 0 wakeups**: single `epoll_wait(..., -1)` loop, on-demand `timerfd`, `madvise(MADV_DONTNEED)` hibernation. |
| **Crafted, not generic** | No "AI-looking" UI: no boxed cards, no Tailwind indigo, no emoji chips. Warm Graphite/Paper neutrals + one coral accent (`#F0764F`). Direct-to-SHM AVX2 analytic SDF + critically-damped springs. |
| **Bilingual & correct RTL** | Arabic (RTL) and English (LTR) via `rustybuzz` + `unicode-bidi` with per-character font fallback. |

## 4. Working with the maintainer

- **Always talk to the maintainer in Arabic** (wrapped in `<div dir="rtl">...</div>`). Code, commit
  messages, docs and the English README stay in English.
- **README media must contain no Arabic text** (hero, GIF, screenshots in `assets/screenshots/` render
  the English UI with English demo data). `README.ar.md` itself is kept in sync with `README.md`.
- The bar is "professional": verify visually (render PNGs and inspect at 1:1), test, and explain trade-offs.
- Ask before outward-facing actions (publishing, pushing tags/releases, messaging anyone, billing).

## 5. Repository map

```text
Cargo.toml            ClipDeck 2.0 package metadata, pure-Rust deps, fat-LTO release profile
src/
  main.rs             CLI (`--toggle|--background|--settings|--pause|--status|--quit|--bench|--render-*`)
  lib.rs              Crate module root
  app.rs              Shared cross-platform `AppCore` controller & `PlatformHost` trait (UI/search/hover/undo)
  paths.rs            Cross-platform private paths (Linux XDG, macOS App Support, Windows AppData), 0700/0600, O_NOFOLLOW
  config.rs           AppConfig/ShortcutConfig, per-field fallback JSON load, atomic save
  i18n.rs             Bilingual (`ar`/`en`) translations, singular/plural forms, row times, byte sizes
  storage.rs          SQLite WAL (`secure_delete=ON`), SHA-256 dedup, pins, edit+undo, migrations, stats
  linkclean.rs        Zero-regex linear offline link cleaner (9 platforms, redirects, generic trackers)
  search.rs           L1-cache 128-bit AVX2 Bloom filter, Arabic orthographic folding, Frecency ranking
  physics.rs          Analytical closed-form critically-damped spring ODE (zeta=1, omega0=66)
  qoi.rs              Lossless QOI codec, 36 MP bomb-safe PNG decode/encode, bilinear cover resize, BLAKE3
  ipc.rs              Cross-platform local IPC (Linux SO_PEERCRED, macOS getpeereid, Windows Named Pipes)
  platform/
    mod.rs            Session detection, CursorKind, DisplayEvent, secret MIME hints, open_external, memory trim
    epoll_loop.rs     Linux single-thread zero-idle-CPU epoll host driving AppCore (X11/Wayland/IPC/Tray/timers)
    x11.rs            Pure-Rust X11 (x11rb): ARGB32, double-buffered MIT-SHM, XKB multi-layout, hardware cursors, XFixes, XTest
    wayland.rs        Pure-Rust Wayland: wl_shm memfd, zwlr_layer_shell/xdg, ext/zwlr-data-control, wtype
    tray.rs           Pure-Rust zero-dep D-Bus StatusNotifierItem + dbusmenu + NameOwnerChanged cold-boot recovery
    windows.rs        Pure-Rust native Win32 backend (UpdateLayeredWindow, AddClipboardFormatListener, WM_CHAR, tray)
    macos.rs          Pure-Rust native macOS backend (AppKit NSPanel, CGImage, Carbon hotkeys, NSPasteboard, NSStatusBar)
    autostart.rs      Cross-platform login autostart (Linux systemd/XDG, Windows Registry Run, macOS LaunchAgent)
  render/
    mod.rs            Color, GRAPHITE/PAPER palettes, OS dark-mode detection (Linux/Win/macOS), Canvas
    sdf.rs            AVX2 analytic rounded-rect SDF + erf Gaussian drop shadow + rounded blitting
    text.rs           mmap system fonts (Linux/Win/macOS), rustybuzz + unicode-bidi shaping, per-char fallback, LineCache
    icons.rs          resvg/tiny-skia stroke icons, Simple Icons platform marks, embedded brand SVG, tray icon
    popup_view.rs     O(1) virtualized list, hover preview tooltip, preview diff, image preview, editor, context menu, confirm
    settings_view.rs  4-tab Settings UI (General, Shortcuts + live recorder, Privacy & Storage, About)
assets/               clipdeck.svg (brand mark), clipdeck.desktop, hicolor icons, README screenshots/media
ci/distro/            17-distro container install & pure-stdlib X11 smoke test harness
docs/                 ARCHITECTURE.md, CHANGELOG.md, ROADMAP.md
install.sh / uninstall.sh   Zero-sudo user installer (preserves existing v1.x history & settings)
```

## 6. Commands

```bash
make test            # cargo test (all Rust unit tests, < 0.2 s). Run before every commit.
make build           # cargo build --release (fat-LTO stripped 6.2 MB standalone binary)
make bench           # live AVX2 search, SDF, 906 FPS frame paint & memory hibernation benchmark
make dev             # build and run in foreground
make install         # build & install ~/.local/bin/clipdeck + systemd user service
make install-dev     # symlink ~/.local/bin/clipdeck -> ./target/release/clipdeck
make restart         # rebuild & restart clipdeck.service
clipdeck --status    # state, session, Hz, item/pinned/tracker counts
make screenshots     # regenerate English README screenshots natively in Rust
make icons           # regenerate hicolor PNG + SVG icons natively in Rust
```

CI (`.github/workflows/ci.yml`) runs `cargo test`, `cargo build --release`, an `ldd` zero-bloat check, and a live `Xvfb` + `dbus-run-session` single-thread smoke test. `.github/workflows/distros.yml` verifies glibc + musl binaries across 17 Linux distributions.

## 7. Conventions

- **Zero extra `.so` dependencies:** keep `ldd target/release/clipdeck` limited strictly to `libc`, `libm`, and `libgcc_s`. Never add C dynamic library dependencies (`libgtk`, `libxkbcommon`, `libdbus`, `libEGL`, etc.).
- **Zero polling timers & single OS thread:** multiplex every fd (`X11`/`Wayland`, `IPC`, `D-Bus`, `signalfd`, on-demand `timerfd`, Wayland data pipe) inside `epoll_loop.rs`. Never spawn background polling threads.
- **Design system lives in `render/mod.rs`:** colours are `Palette` tokens (`GRAPHITE`/`PAPER`); never hard-code arbitrary hex colors in views.
- **Every user-visible string goes through `tr()`** in `src/i18n.rs` with keys in both `ar` and `en`.
- **100% SQLite & JSON backward compatibility:** keep `sha256("text:" + bytes)` for SQLite `content_hash` and `PRAGMA table_info` migrations so v1.x databases upgrade seamlessly.
- **Link rules** live in `src/linkclean.rs` with unit tests; linear time only, no regex backtracking, never strip parameters that change what opens.
- **Testing safety:** never touch the user's live `DISPLAY=:0.0` clipboard, `~/.local/share/clipdeck`, or `systemctl --user` during automated tests; always isolate via `Xvfb` + temp `XDG_*` env vars and `--no-autostart`.
- **Commits:** small, descriptive, English. Update `docs/CHANGELOG.md` for user-facing changes.

## 8. Releasing

1. Bump `version` in `Cargo.toml`.
2. Add a `docs/CHANGELOG.md` entry; run `make screenshots` / `make icons` if visuals changed.
3. Run `make test` and `make build`, verify `ldd`, commit and push `main`; confirm CI is green.
4. Tag `vX.Y.Z`, push the tag, and publish a GitHub Release with notes and binaries.
