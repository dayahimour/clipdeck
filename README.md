<p align="center">
  <img src="assets/clipdeck.svg" alt="ClipDeck logo" width="96" height="96">
</p>

<h1 align="center">ClipDeck</h1>

<p align="center">
  <a href="https://github.com/dayahimour/clipdeck/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/dayahimour/clipdeck/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/dayahimour/clipdeck/actions/workflows/distros.yml"><img alt="Linux distros" src="https://github.com/dayahimour/clipdeck/actions/workflows/distros.yml/badge.svg"></a>
  <a href="https://github.com/dayahimour/clipdeck/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/dayahimour/clipdeck?color=F0764F&label=release"></a>
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-2B2A27"></a>
  <img alt="Pure Rust" src="https://img.shields.io/badge/rust-pure%20native%20%C2%B7%206.4%20MB-F0764F">
  <img alt="Linux, Windows, macOS" src="https://img.shields.io/badge/platforms-Linux%20%7C%20Windows%20%7C%20macOS-2B2A27">
  <a href="https://x.com/DayaHimour"><img alt="Follow @DayaHimour on X" src="https://img.shields.io/badge/follow-%40DayaHimour-2B2A27?logo=x&logoColor=white"></a>
</p>

<p align="center">
  <b>Feather-light, zero-GPU, keyboard-first clipboard history for Linux, Windows, and macOS — written in pure Rust.</b><br>
  Text and images, pins, instant AVX2 search — and every link you copy, cleaned of trackers offline.
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#features">Features</a> ·
  <a href="#link-cleaning">Link cleaning</a> ·
  <a href="#keyboard-shortcuts">Shortcuts</a> ·
  <a href="#privacy--security">Privacy</a> ·
  <a href="#troubleshooting">Troubleshooting</a> ·
  <a href="README.ar.md">العربية</a>
</p>

---

## Install

### Linux (any distro — x86_64 & ARM64, glibc & musl)

One command, no `sudo`, installs a single **6.4 MB** standalone binary for your user only (downloads a SHA-256 verified release binary automatically, or builds from source):

```bash
curl -fsSL https://raw.githubusercontent.com/dayahimour/clipdeck/main/install.sh | bash
```

### Windows 10 / 11 (x86_64 & ARM64 — no admin required)

```powershell
irm https://raw.githubusercontent.com/dayahimour/clipdeck/main/install.ps1 | iex
```

### macOS (Apple Silicon & Intel)

```bash
curl -fsSL https://raw.githubusercontent.com/dayahimour/clipdeck/main/install.sh | bash
```

Or download the ready-to-run **`ClipDeck.app`** bundle (or standalone binaries for all 8 targets) from [GitHub Releases](https://github.com/dayahimour/clipdeck/releases).

Once installed, press <kbd>Super</kbd>+<kbd>V</kbd> on **Linux**, <kbd>Alt</kbd>+<kbd>V</kbd> on **Windows**, or <kbd>Cmd</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> on **macOS**. ClipDeck starts automatically with every login session.

<details>
<summary><b>What the installer does</b></summary>

<br>

1. Builds (or installs) the single standalone `clipdeck` Rust binary — zero Qt, zero Python, zero GTK, zero GPU runtime libraries (`ldd` links only `libc`, `libm`, and `libgcc_s`).
2. Installs `~/.local/bin/clipdeck`, sharp hicolor icons, and the application launcher entry.
3. Preserves all existing v1.2 clipboard history (`~/.local/share/clipdeck/history.db`) and settings (`~/.config/clipdeck/settings.json`) while cleaning up any legacy Python `venv`.
4. Enables start-on-login (`systemd --user` service, or XDG autostart).

Nothing is written outside your home directory.
</details>

<details>
<summary><b>Install from a clone</b></summary>

<br>

```bash
git clone https://github.com/dayahimour/clipdeck.git
cd clipdeck
./install.sh                 # --no-autostart to skip start-on-login
```
</details>

<details>
<summary><b>Tested across every Linux distribution family</b></summary>

<br>

On every change and weekly, ClipDeck 2.0's standalone binary (glibc and static musl) is installed into fresh containers across 17 Linux distributions with **zero Qt, GTK, or OpenGL libraries installed**, and driven end-to-end on a virtual X11 display: copy Arabic and English text, a tracking link and a PNG image, open and close with <kbd>Super</kbd>+<kbd>V</kbd>, verify single-thread zero-CPU idle, and quit cleanly. [Latest results](https://github.com/dayahimour/clipdeck/actions/workflows/distros.yml).

| Family | Tested | Same base (covered) |
| --- | --- | --- |
| Debian / Ubuntu | Ubuntu 22.04 · 24.04 · newest, Debian 12 · 13, Linux Mint 22, **Kali** (user and root) | Pop!_OS, Zorin, elementary, MX, Parrot… |
| Fedora / RHEL | Fedora, AlmaLinux 9 · 10 | Rocky, CentOS Stream, Nobara… |
| Arch | Arch Linux, Manjaro | EndeavourOS, Garuda, CachyOS… |
| openSUSE | Tumbleweed, Leap 16.0 | |
| Alpine (musl) | Alpine — static musl binary | |
| Void | Void Linux | |

</details>

**Update** — run the install command again. **Uninstall** — see [below](#uninstall).

---

## Why ClipDeck

ClipDeck started from a daily Linux annoyance: copy something, copy something else, and the first thing is gone — the text from an hour ago, yesterday's screenshot, the command you needed again. Linux desktops keep only the last clipboard item, and existing managers felt dated, heavy, or broke Arabic text. ClipDeck keeps everything you copy, one shortcut away, and gets out of the way.

The link cleaner came next. Sharing posts from X meant every link carried `?s=20&t=…`; YouTube adds `?si=`, Instagram `?igsh=`. A [web tool](https://dayahimour.org/en/link-cleaner/) already existed for that — since ClipDeck sees every copy anyway, it cleans links before you even paste them.

In **v2.0**, ClipDeck was rewritten from the ground up in **pure Rust** with a custom zero-GPU direct-to-SHM engine shared across **Linux (X11/Wayland)**, **Windows (Win32)**, and **macOS (AppKit)**: **~2.0 MB** private memory (`USS`) and **940 KB** anonymous heap at idle, **1 OS thread**, **0% idle CPU**, **~14 µs** AVX2 Arabic+English search, tear-free double-buffered rendering (**~489 FPS** warm), native XKB/IME multi-layout typing, hardware cursors, tray thumbnails, and floating hover previews for long text and images.

<p align="center">
  <img src="assets/readme/hero.png" alt="ClipDeck 2.0 — pure Rust clipboard manager for Linux, Windows, and macOS" width="100%">
</p>

---

## Features

### Find anything in microseconds

Press <kbd>Super</kbd>+<kbd>V</kbd>, type a few letters (English or Arabic — `أ`/`ا` and `ة`/`ه` match naturally with zero debounce), hit <kbd>Enter</kbd>. The item is pasted straight into the window you were using — terminals automatically get <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd>. Hold <kbd>Ctrl</kbd> to reveal numbers and pick any of the first nine with <kbd>Ctrl</kbd>+<kbd>1</kbd>–<kbd>9</kbd>.

### Links without trackers

Copy a link from YouTube, X, Instagram, TikTok and the share ID is gone before you paste. [More below.](#link-cleaning)

### Everything you copy, understood

Links show their platform mark, code is set in a monospace font, colours get a live swatch, emails and screenshots are recognised. History is grouped into **Pinned · Today · Yesterday · This week · Older**, with exact timestamps and full preview of long text and images.

### Pin what matters

Pinned items stay on top and are never pruned — commands, addresses, templates, the snippets you paste every day.

### Edit anything in place

Fix a typo in a saved command, trim a long log, tweak a snippet before pasting it again: open the preview and press **Edit** (<kbd>Ctrl</kbd>+<kbd>E</kbd>). Works on any text clip with soft wrapping, CRLF preservation, and 5-second **Undo**.

### Forgiving by design

Deleting and editing show **Undo** for five seconds. Clearing history always asks first. Right-click any item for every action.

### Feels native — Zero GPU bloat

Dark (**Graphite**), light (**Paper**) or match-system theme. English and Arabic (true RTL + bidirectional shaping) interface. Hardware-adaptive critically-damped spring motion matched to your display refresh rate (`60 Hz`, `120 Hz`, `144 Hz`, `240 Hz`) and an analytic AVX2 Gaussian drop shadow — with zero Mesa/OpenGL/Vulkan memory overhead.

### Feather-light (live-measured)

Measured live on Linux x86_64 (`clipdeck.service` active with 146 real clips, plus `clipdeck --bench` on a 2,000-item bilingual workload):

| Metric | v1.2 (Python + PyQt6) | v2.0 (Pure Rust) |
| --- | --- | --- |
| **Install footprint** | ~241 MB (venv + Qt6) | **6.4 MB** single binary |
| **Idle private RAM (`USS`)** | ~85–120 MB | **2.0 MB** (`4.2 MB` RSS · `940 KB` heap) |
| **OS threads** | 12+ (Qt + OpenGL/Mesa) | **1** (`epoll_wait(..., -1)`) |
| **Idle CPU / wakeups** | periodic timers | **0.0% CPU · 0 wakeups/sec** |
| **Runtime shared libs (`ldd`)** | Qt6, XCB, Mesa, Python, … | **`libc`, `libm`, `libgcc_s` only** |
| **Arabic + English search (2,000 items)** | ~15–40 ms | **14–18 µs** (128-bit AVX2 Bloom) |
| **Link cleaning** | ~50 µs (regex) | **1.85 µs** (linear, zero regex) |
| **UI frame paint (warm)** | GPU / compositor | **~2.0 ms (~489 FPS)** CPU-only |

Run `clipdeck --bench` anytime to measure on your own hardware.

<p align="center">
  <img src="assets/screenshots/popup-dark.png" width="49%" alt="ClipDeck, dark theme">
  <img src="assets/screenshots/popup-light.png" width="49%" alt="ClipDeck, light theme">
</p>

---

## Link cleaning

<p align="center">
  <img src="assets/readme/demo.gif" alt="A tracked YouTube link is copied, stored clean, and the preview shows what was removed" width="88%">
</p>

Share buttons append an identifier to the link — `?si=` on YouTube and Spotify, `?igsh=` on Instagram, `s=20&t=…` on X. It travels with the link to everyone you send it to. ClipDeck removes it **on your machine, the moment you copy**, in ~1.9 µs with zero regex backtracking, and keeps everything that changes what opens.

| | Removed | Kept |
| --- | --- | --- |
| **YouTube** | `si`, `feature`, `pp` | `v`, `t` (timestamp), `list`, `index` |
| **X / Twitter** | everything on posts and profiles; `s`, `t`, `ref_src` elsewhere | search terms, intents |
| **Instagram** | everything on posts, reels, stories, profiles | `img_index` (carousel slide) |
| **TikTok** | `is_from_webapp`, `sender_device`, share IDs | the video |
| **Facebook** | `mibextid`, `__cft__`, `__tn__`, `ref` | the post |
| **Threads · LinkedIn · Reddit · Spotify** | platform share and tracking IDs | the content |
| **Any website** | `utm_*`, `fbclid`, `gclid`, `msclkid`, `mc_eid`, … | host, path, real parameters, `#anchor` |

- **Redirects unwrapped offline** — `google.com/url?q=…`, `l.facebook.com/l.php?u=…`, `youtube.com/redirect`, LinkedIn, Reddit and more.
- **Your clipboard holds the clean link** — only when you copy *exactly one link*; free text is never rewritten.
- **The original is one click away** — *Copy original link* from the right-click menu or the preview.
- **Duplicates collapse** — the same video shared twice with different share IDs is one entry.
- **Short links are never followed** — ClipDeck makes zero network requests.

Both behaviours can be switched off in **Settings → Privacy & storage → Links**, which also counts the trackers removed so far.

<p align="center">
  <img src="assets/screenshots/preview-link-dark.png" width="49%" alt="Link diff preview, dark theme">
  <img src="assets/screenshots/preview-link-light.png" width="49%" alt="Link diff preview, light theme">
</p>

---

## Keyboard shortcuts

Every shortcut can be changed in **Settings → Shortcuts** with a click-and-press recorder. They follow the physical key, so they keep working when you switch keyboard layouts (Arabic ↔ English).

| Action | Linux | Windows | macOS |
| --- | --- | --- | --- |
| Show / hide ClipDeck *(global)* | <kbd>Super</kbd>+<kbd>V</kbd> | <kbd>Alt</kbd>+<kbd>V</kbd> | <kbd>Cmd</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> |
| Pause / resume recording *(global)* | <kbd>Super</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> | <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd> |
| Paste the selected item | <kbd>Enter</kbd> · click | <kbd>Enter</kbd> · click | <kbd>Enter</kbd> · click |
| Copy without pasting | <kbd>Shift</kbd>+<kbd>Enter</kbd> · <kbd>Shift</kbd>+click | <kbd>Shift</kbd>+<kbd>Enter</kbd> · <kbd>Shift</kbd>+click | <kbd>Shift</kbd>+<kbd>Enter</kbd> · <kbd>Shift</kbd>+click |
| Quick pick | <kbd>Ctrl</kbd>/<kbd>Alt</kbd>+<kbd>1</kbd>–<kbd>9</kbd> | <kbd>Ctrl</kbd>/<kbd>Alt</kbd>+<kbd>1</kbd>–<kbd>9</kbd> | <kbd>Cmd</kbd>/<kbd>Ctrl</kbd>/<kbd>Opt</kbd>+<kbd>1</kbd>–<kbd>9</kbd> |
| Move | <kbd>↑</kbd> <kbd>↓</kbd> <kbd>PgUp</kbd> <kbd>PgDn</kbd> <kbd>Home</kbd> <kbd>End</kbd> | same | same |
| Next / previous filter | <kbd>Tab</kbd> · <kbd>Shift</kbd>+<kbd>Tab</kbd> | same | same |
| Pin / unpin | <kbd>Ctrl</kbd>+<kbd>P</kbd> | <kbd>Ctrl</kbd>+<kbd>P</kbd> | <kbd>Cmd</kbd>+<kbd>P</kbd> |
| Preview | <kbd>Ctrl</kbd>+<kbd>O</kbd> | <kbd>Ctrl</kbd>+<kbd>O</kbd> | <kbd>Cmd</kbd>+<kbd>O</kbd> |
| Edit text *(in preview)* · save | <kbd>Ctrl</kbd>+<kbd>E</kbd> · <kbd>Ctrl</kbd>+<kbd>S</kbd> | <kbd>Ctrl</kbd>+<kbd>E</kbd> · <kbd>Ctrl</kbd>+<kbd>S</kbd> | <kbd>Cmd</kbd>+<kbd>E</kbd> · <kbd>Cmd</kbd>+<kbd>S</kbd> |
| Delete (with undo) | <kbd>Delete</kbd> | <kbd>Delete</kbd> | <kbd>Delete</kbd> |
| Clear unpinned | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Delete</kbd> | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Delete</kbd> | <kbd>Cmd</kbd>+<kbd>Shift</kbd>+<kbd>Delete</kbd> |
| Settings | <kbd>Ctrl</kbd>+<kbd>,</kbd> | <kbd>Ctrl</kbd>+<kbd>,</kbd> | <kbd>Cmd</kbd>+<kbd>,</kbd> |
| Clear search · close | <kbd>Esc</kbd> | <kbd>Esc</kbd> | <kbd>Esc</kbd> |

## Command line

```bash
clipdeck                 # open the window (starts ClipDeck if needed)
clipdeck --background    # start in the panel without opening the window
clipdeck --toggle        # show / hide — bind this to a key on Wayland
clipdeck --pause         # pause / resume recording
clipdeck --settings      # open Settings
clipdeck --status        # print state, session, Hz, item & tracker counts
clipdeck --bench         # run local AVX2 search, rendering & memory benchmarks
clipdeck --quit          # stop ClipDeck cleanly
```

---

## Privacy & security

- **Local only.** No network access, no telemetry, no accounts. History is a SQLite WAL database (`secure_delete = ON`) in `~/.local/share/clipdeck`, settings are atomic JSON in `~/.config/clipdeck`.
- **Private by default.** Both folders are owner-only (`0700`), files are `0600`, symlinked paths are refused (`O_NOFOLLOW`), and the Unix IPC socket verifies peer UID via `SO_PEERCRED`.
- **Passwords are never stored.** Content marked secret by password managers (KeePassXC, KDE Wallet, Bitwarden, 1Password) is skipped *before* even reading the clipboard payload.
- **Links lose their trackers** locally without ever being opened.
- **Pause anytime** from the window, panel icon, or <kbd>Super</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd>.

<p align="center">
  <img src="assets/screenshots/settings-privacy.png" width="49%" alt="Settings — Privacy & storage">
  <img src="assets/screenshots/settings-general.png" width="49%" alt="Settings — General">
</p>

---

## Platform & desktop support

| | Linux X11 | Linux Wayland (KDE, Sway, Hyprland) | Linux Wayland (GNOME) | Windows 10 / 11 (x64 & ARM64) | macOS (Apple Silicon & Intel) |
| --- | :---: | :---: | :---: | :---: | :---: |
| **Capture text & images** | ✓ `XFixes` + `ICCCM`/`INCR` | ✓ `ext-data-control` / `zwlr-data-control` | via XWayland (`DISPLAY`) | ✓ `WM_CLIPBOARDUPDATE` (`PNG` + `CF_DIB`) | ✓ `NSPasteboard` (`public.png` / `utf8`) |
| **Global shortcut** | ✓ built-in (`XGrabKey`) | bind `clipdeck --toggle` | bind `clipdeck --toggle` | ✓ built-in (`RegisterHotKey`) | ✓ built-in (`RegisterEventHotKey`) |
| **Auto-paste into previous app** | ✓ built-in (`XTest`) | ✓ optional `wtype` (wlroots) | copy only | ✓ built-in (`SendInput`) | ✓ `CGEventPost` *(needs Accessibility permission)* |
| **Tray / menu bar icon** | ✓ D-Bus SNI + `dbusmenu` v3 (thumbnails) | ✓ D-Bus SNI + `dbusmenu` v3 (thumbnails) | with AppIndicator ext. | ✓ Win32 `Shell_NotifyIconW` | ✓ `NSStatusBar` + `NSMenu` (thumbnails) |
| **Start on login** | `systemd --user` / XDG | `systemd --user` / XDG | `systemd --user` / XDG | `HKCU\...\Run` | `LaunchAgents` `.plist` |

> **Platform notes:**
> - **Windows:** Default shortcut is <kbd>Alt</kbd>+<kbd>V</kbd> because Windows reserves <kbd>Win</kbd>+<kbd>V</kbd> for its built-in clipboard history.
> - **macOS:** Copying works immediately; to enable automatic pasting into other apps, allow ClipDeck in **System Settings → Privacy & Security → Accessibility**.

<details>
<summary><b>Binding the shortcut on Wayland</b></summary>

<br>

**GNOME** — Settings → Keyboard → Custom Shortcuts → command `clipdeck --toggle`.
**KDE Plasma** — System Settings → Shortcuts → Add Command → `clipdeck --toggle`.
**Hyprland** — in `hyprland.conf`:

```conf
exec-once = clipdeck --background
bind = SUPER, V, exec, clipdeck --toggle
```

**Sway** — in `~/.config/sway/config`:

```conf
exec clipdeck --background
bindsym $mod+v exec clipdeck --toggle
```
</details>

---

## Configuration

Everything is available in Settings; the file is `~/.config/clipdeck/settings.json` (100% compatible with v1.x).

<details>
<summary><b>All options</b></summary>

<br>

| Key | Default | |
| --- | --- | --- |
| `language` | your system language | `"en"` or `"ar"` |
| `theme` | `"system"` | `"system"`, `"dark"`, `"light"` |
| `auto_paste` | `true` | paste into the previous window on select |
| `popup_position` | `"cursor"` | `"cursor"`, `"center"`, `"top_center"` |
| `max_history_items` | `250` | 20–5000; pinned items don't count |
| `save_images` | `true` | record images and screenshots |
| `max_image_mb` | `15` | larger images are skipped |
| `clean_links` | `true` | remove tracking from copied links |
| `clean_clipboard` | `true` | put the clean link back on the clipboard |
| `confirm_clear` | `true` | ask before clearing history |
| `shortcuts` | — | `global_toggle`, `global_pause`, `pin_item`, `delete_item`, `preview_item`, `clear_unpinned`, `open_settings` |

A malformed value only falls back to its own default; the rest of your settings are kept.
</details>

---

## Troubleshooting

<details>
<summary><b>No panel icon on GNOME</b></summary>

<br>

GNOME hides tray icons. Install and enable the AppIndicator extension (`gnome-shell-extension-appindicator`), then log out and back in. ClipDeck works without it — <kbd>Super</kbd>+<kbd>V</kbd> still opens the window.
</details>

<details>
<summary><b><kbd>Super</kbd>+<kbd>V</kbd> doesn't open anything</b></summary>

<br>

Another app may own the shortcut (GNOME uses it for notifications). Pick another one in **Settings → Shortcuts**. On Wayland, bind `clipdeck --toggle` in your desktop settings.
</details>

<details>
<summary><b>Selecting an item copies but doesn't paste on Wayland</b></summary>

<br>

On X11, auto-paste is built directly into ClipDeck (zero extra libraries). On wlroots compositors (Sway, Hyprland), install `wtype`. GNOME and KDE on Wayland block synthetic keystrokes by design — paste with <kbd>Ctrl</kbd>+<kbd>V</kbd>.
</details>

<details>
<summary><b>Is it running?</b></summary>

<br>

```bash
clipdeck --status
systemctl --user status clipdeck.service
journalctl --user -u clipdeck.service -n 50
```
</details>

---

## Uninstall

**Linux & macOS:**

```bash
curl -fsSL https://raw.githubusercontent.com/dayahimour/clipdeck/main/uninstall.sh | bash
# Or from a clone (add --purge to remove history & settings too):
./uninstall.sh
./uninstall.sh --purge
```

**Windows (PowerShell):**

```powershell
irm https://raw.githubusercontent.com/dayahimour/clipdeck/main/uninstall.ps1 | iex
# Or from a clone (add -Purge to remove history & settings too):
.\uninstall.ps1 -Purge
```

---

## Development

```bash
git clone https://github.com/dayahimour/clipdeck.git && cd clipdeck
make test           # run all Rust unit tests
make build          # build optimized release binary (target/release/clipdeck)
make bench          # run live AVX2 search, SDF & memory benchmarks
make dev            # build and run in the foreground
make install-dev    # link ~/.local/bin/clipdeck -> ./target/release/clipdeck
make screenshots    # regenerate English README screenshots natively in Rust
make icons          # regenerate hicolor PNG + SVG icons natively in Rust
```

Pure Rust (2021 edition), bundled SQLite (`rusqlite`), pure-Rust X11 (`x11rb`), pure-Rust Wayland (`wayland-client`), HarfBuzz-grade shaping (`rustybuzz` + `unicode-bidi` + `swash`), and SVG rasterization (`resvg`/`tiny-skia`). Start with [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md); changes are tracked in [docs/CHANGELOG.md](docs/CHANGELOG.md) and plans in [docs/ROADMAP.md](docs/ROADMAP.md).

Contributions are welcome — see [CONTRIBUTING.md](CONTRIBUTING.md). Please open an issue before large changes.

## Credits

Link-cleaning rules ported from the [Link Cleaner](https://dayahimour.org/en/link-cleaner/) on dayahimour.org. Platform marks from [Simple Icons](https://simpleicons.org) (CC0).

## Author

Built by **Daya Himour**. Follow along on X — [@DayaHimour](https://x.com/DayaHimour) — for updates, new releases and other tools, or visit [dayahimour.org](https://dayahimour.org).

## License

[MIT](LICENSE) © ClipDeck contributors
