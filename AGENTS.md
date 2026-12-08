# AGENTS.md — ClipDeck

Guide for AI coding agents (Claude Code, Codex, Cursor, Copilot …) and new contributors.
Read this before changing anything. `CLAUDE.md` points here.

---

## 1. What ClipDeck is

A fast, private, keyboard-first **clipboard history manager for Linux** (X11 and Wayland).
Press <kbd>Super</kbd>+<kbd>V</kbd>, search everything you copied — text and images — and paste it
straight back into the app you were using. Every link you copy is cleaned of tracking
parameters on the way in, offline.

- Python 3.10+ · PyQt6 ≥ 6.5 · SQLite · `ctypes` bindings to `libX11` / `libXtst`. No other runtime deps.
- Public, MIT-licensed: <https://github.com/dayahimour/clipdeck> (maintainer: **dayahimour**).
- Current version: see `src/clipdeck/__init__.py` (`__version__`) — keep `pyproject.toml` in sync.

## 2. Why it exists — the idea behind it

ClipDeck comes from two real frustrations of its maintainer, in this order:

1. **"Where did that thing I copied go?"** As a daily Linux user, the maintainer kept losing text
   and screenshots copied minutes or days earlier — Linux desktops keep only the *last* clipboard
   item, and existing managers felt dated, heavy, or broke Arabic text. ClipDeck is the answer:
   every copy is kept, searchable, pinnable, one shortcut away, and it looks and feels native.
2. **"Why does every link I share carry a tracker?"** Using X (Twitter), every *Share → Copy link*
   appends `?s=20&t=…`; YouTube adds `?si=`, Instagram `?igsh=`. The maintainer had already built a
   **Link Cleaner** web tool for this (dayahimour.org/link-cleaner — source: `src/lib/clean-link.ts`
   in the sibling project `../ai-dayahimour`). Since ClipDeck sees every copy anyway, that tool was
   ported to Python and built into the capture path, so links are clean *before* you paste them.

Keep both ideas central: **instant recall of everything you copied**, and **privacy by default**.

## 3. Product principles (non-negotiable)

| Principle | What it means in code |
| --- | --- |
| **Local only** | No network requests, ever. No telemetry. Shortened links (`t.co`) are recognised but never expanded. |
| **Private by default** | Data/config dirs are `0700` (`paths.py`); IPC socket lives in `$XDG_RUNTIME_DIR` with owner-only access; content marked secret by password managers (`x-kde-passwordManagerHint` …) is never stored. |
| **Never surprise the user** | Only a clipboard holding *exactly one link* is rewritten; free text is never modified. The original link is always kept (`original_text`). Deletes have Undo; clears ask first. |
| **Keyboard-first** | Every action has a shortcut; shortcuts follow the physical key across layouts (Arabic ↔ English). |
| **Light** | ~30 MB RAM, **zero idle CPU**: no polling timers. Use signal wake-up fds, blocking `select`, Qt notifiers. Lazy list rendering. |
| **Crafted, not generic** | No "AI-looking" UI: no boxed cards, no Tailwind indigo, no emoji chips. Warm graphite/paper neutrals + one coral accent. Content-first rows. |
| **Bilingual & correct RTL** | Arabic (RTL) and English. Latin text, code, URLs and numbers inside an RTL UI must stay correctly shaped and aligned. |

## 4. Working with the maintainer

- **Always talk to the maintainer in Arabic.** This is a firm, final preference. Code, commit
  messages, docs and the English README stay in English.
- **README media must contain no Arabic text** (hero, GIF, screenshots render the English UI with
  English demo data). `README.ar.md` itself is wanted and kept in sync with `README.md`.
- The bar is "professional": verify visually (render screenshots), test, and explain trade-offs.
- Ask before outward-facing actions (publishing, pushing tags/releases, messaging anyone, billing).

## 5. Repository map

```text
src/clipdeck/
  app.py              Controller: wires storage, monitor, IPC, hotkeys, window, tray; Undo; settings apply
  cli.py              `clipdeck --toggle|--background|--pause|--settings|--status|--quit`
  config.py           AppConfig/ShortcutConfig dataclasses, per-field validation, atomic JSON save
  i18n.py             TRANSLATIONS["ar"|"en"], tr(), row times, date sections, byte sizes
  storage.py          SQLite (WAL) history, SHA-256 dedup, pins, pruning, migrations, meta counters
  monitor.py          Clipboard capture: secret-hint skip, link cleaning, echo suppression, wl-paste reader
  linkclean.py        Offline link cleaner (pure Python, no Qt) — platform rules, redirects, generic trackers
  ipc.py              Single-instance QLocalServer/QLocalSocket (private socket)
  paths.py            XDG paths, 0700 enforcement, runtime dir, socket path
  platform/
    __init__.py       Session detection (X11/Wayland), compositor detection
    x11_hotkey.py     Global hotkeys via XGrabKey on a dedicated thread (blocking select)
    x11_paste.py      Restore previous window + XTest Ctrl+V / Ctrl+Shift+V (terminals)
    wayland_watch.py  `wl-paste --watch` bridge
    autostart.py      systemd user unit or XDG autostart
  resources/clipdeck.svg   The brand mark (single source of truth)
  ui/
    theme.py          Design system: palettes, fonts, icon set, logo + tray rendering, all QSS
    widgets.py        ClipRow, ElidedLabel, ToggleSwitch, Toast, KeySequenceRecorder, ConfirmDialog
    popup.py          Main window: search, filters, date sections, lazy list, keyboard handling
    preview_dialog.py Full preview; link before/after diff
    settings_dialog.py Sidebar settings (General, Shortcuts, Privacy & storage, About)
    tray.py           Panel icon + menu (built eagerly — see gotchas)
    platform_marks.py Brand marks for link rows (Simple Icons, CC0)
tests/                pytest, headless (offscreen Qt); conftest.py owns the single QApplication
scripts/              dev runner, render_screenshots.py, render_readme_media.py, build_icons.py
assets/               desktop entry, icons (hicolor PNG + SVG), README screenshots and media
docs/                 ARCHITECTURE.md, CHANGELOG.md, ROADMAP.md
install.sh / uninstall.sh   User-level installer (no sudo), supports `curl … | bash`
```

## 6. How data flows

```
copy in any app
  → QClipboard.dataChanged (X11)  or  wl-paste --watch (Wayland)
  → monitor._process_clipboard  (debounced 70 ms)
      1. secret MIME hint?          → skip, emit secret_skipped
      2. image?                     → fingerprint pixels (no PNG encode) → storage.add_image
      3. text: exactly one link?    → linkclean.clean_single_link → store clean + original_text
                                      (+ write clean link back to the clipboard if enabled)
      4. echo suppression           → our own clipboard writes are never re-recorded
  → storage (SQLite, dedup by content hash) → item_captured → popup.refresh_list / tray menu
Super+V → x11_hotkey → app.toggle_popup → popup (search-first) → Enter → app writes clipboard
        → x11_paste restores the previous window and sends Ctrl+V (Ctrl+Shift+V in terminals)
```

## 7. Commands

```bash
make test            # QT_QPA_PLATFORM=offscreen pytest (57 tests, ~2 s). Run before every commit.
make dev             # run from ./src in the foreground
make install-dev     # launcher runs ./src directly; the maintainer's daily install uses this
systemctl --user restart clipdeck.service   # pick up code changes in the running app
clipdeck --status    # state, session, item counts
make screenshots     # regenerate assets/screenshots/*.png
python3 scripts/render_readme_media.py      # (with QT_QPA_PLATFORM=offscreen PYTHONPATH=src) hero.png, demo.gif
make icons           # re-render hicolor PNGs from the SVG
```

CI (`.github/workflows/ci.yml`) runs compileall + pytest on Python 3.10 and 3.12.

## 8. Conventions

- **Design system lives in `ui/theme.py` only.** Colours are `Palette` tokens; widgets get styled by
  `objectName` selectors in the QSS builders. Don't hard-code colours in widgets.
- **Every user-visible string goes through `tr()`** with keys in *both* `ar` and `en`.
  `tests/test_i18n.py` fails if a key used in code is missing, or if `ar` and `en` differ.
- **Qt mnemonics:** a literal `&` in button/menu/action text must be written `&&`.
- **Rich text from clipboard content must be HTML-escaped** (tooltips render rich text).
- **RTL text alignment:** use `Qt.AlignmentFlag.AlignAbsolute` with explicit Left/Right; Qt otherwise
  mirrors alignment by *text* direction, so Latin rows misalign inside the Arabic UI. LTR content
  (code, URLs, `1280 × 720`) uses `ElidedLabel.set_ltr_text(True)`.
- **Paths only via `paths.py`; settings only via `AppConfig.validated()`** — a bad value falls back to
  its own default, never wipes other settings.
- **Schema changes:** add columns via the `PRAGMA table_info` migration in `ClipStorage._init_schema`.
- **Link rules** belong in `linkclean.py` with a test in `tests/test_linkclean.py`. Be conservative:
  never remove a parameter that changes what opens (timestamps, playlists, carousel index, search).
- **No polling timers.** If you need to wait for something, use a notifier/fd/signal.
- **Commits:** small, descriptive, English. Update `docs/CHANGELOG.md` for user-facing changes.

## 9. Gotchas learned the hard way

- **Tray menu must be built eagerly.** Panels talk to tray icons over D-Bus (StatusNotifierItem +
  dbusmenu) and read the layout *before* showing it; a menu filled in `aboutToShow` arrives empty.
  `ClipTrayIcon.schedule_rebuild()` refreshes it when history changes.
- **One `QApplication` per process.** Tests share the instance from `tests/conftest.py`; creating a
  second one after the first is garbage-collected aborts the interpreter.
- **The clipboard is shared with the real desktop.** Tests and scripts must use
  `QT_QPA_PLATFORM=offscreen`; anything on the real display overwrites the user's clipboard.
- **`systemctl --user` always targets the real session**, even with a fake `HOME`. Never run
  `uninstall.sh` (or anything touching systemd) in a "sandboxed" home; test installs with
  `--no-autostart`.
- **Incomplete system PyQt6** (Ubuntu ships it without QtSvg): `pip install PyQt6` reports "already
  satisfied" and installs nothing — the installer uses `--ignore-installed` inside the venv.
- **zsh:** never name a shell variable `path` (it is tied to `$PATH`).
- **Wayland:** GNOME has no data-control protocol (no background capture, no synthetic paste);
  wlroots compositors work with `wl-clipboard` + `wtype`. Global hotkeys = bind `clipdeck --toggle`.
- **No compositor on X11** → translucent windows render black corners; `is_compositing_active()`
  switches the window to square, shadowless mode.
- **README GIFs:** gradients band in 256 colours — use flat backgrounds and per-frame palettes.
- **GitHub account billing lock** (Dec 2026, resolved by GitHub Support, ticket #5118104): a declined
  card authorization hold locks Actions account-wide even on the Free plan. Symptom: jobs end in
  ~2 s with zero steps and the annotation "account is locked due to a billing issue".
  Fixed by the maintainer with GitHub Support; **verified 2026-12-09**: the last locked run was
  2026-12-08 15:47 UTC (`b58a3da`, 4 s, no steps); every run since passed with all steps on
  Python 3.10 and 3.12 (latest: run 48117855257 on `fc22000`). If the symptom returns, contact
  Support with the same ticket number before changing the workflow.
- **CI on Windows/macOS is free here:** GitHub-hosted runners (`windows-latest`, `macos-latest`)
  cost nothing for public repositories; minutes only count on private ones (macOS ×10).

## 10. Releasing

1. Bump `__version__` (`src/clipdeck/__init__.py`) and `version` (`pyproject.toml`).
2. Add a `docs/CHANGELOG.md` entry; regenerate screenshots/media if the UI changed.
3. `make test`, commit, push `main`; confirm CI is green.
4. Tag `vX.Y.Z`, push the tag, publish a GitHub Release with notes and the one-line install command.

## 11. Where it's heading

See `docs/ROADMAP.md`. Directions discussed with the maintainer:
- **Phone companion** — Android can only read the clipboard from a keyboard (IME), so it would be a
  separate Kotlin keyboard app; the differentiator would be end-to-end-encrypted LAN sync with the
  desktop (no server).
- **Windows / macOS** — UI, storage and i18n port as-is; only `platform/` needs new backends
  (RegisterHotKey/SendInput; Carbon hotkeys/CGEvent + Accessibility permission, pasteboard polling).
- **GNOME Wayland** — run under XWayland for background capture.
