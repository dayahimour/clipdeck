<p align="center">
  <img src="assets/readme/hero.png" alt="ClipDeck — the clipboard manager Linux deserved" width="100%">
</p>

<p align="center">
  <a href="https://github.com/dayahimour/clipdeck/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/dayahimour/clipdeck/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/dayahimour/clipdeck/actions/workflows/distros.yml"><img alt="Linux distros" src="https://github.com/dayahimour/clipdeck/actions/workflows/distros.yml/badge.svg"></a>
  <a href="https://github.com/dayahimour/clipdeck/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/dayahimour/clipdeck?color=F0764F&label=release"></a>
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-2B2A27"></a>
  <img alt="Python 3.10+" src="https://img.shields.io/badge/python-3.10%2B-2B2A27">
  <img alt="Linux X11 and Wayland" src="https://img.shields.io/badge/linux-X11%20%7C%20Wayland-2B2A27">
  <a href="https://x.com/DayaHimour"><img alt="Follow @DayaHimour on X" src="https://img.shields.io/badge/follow-%40DayaHimour-2B2A27?logo=x&logoColor=white"></a>
</p>

<p align="center">
  <b>Fast, private, keyboard-first clipboard history for Linux.</b><br>
  Text and images, pins, instant search — and every link you copy, cleaned of trackers.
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

One command, no `sudo`, installs for your user only:

```bash
curl -fsSL https://raw.githubusercontent.com/dayahimour/clipdeck/main/install.sh | bash
```

Then press <kbd>Super</kbd>+<kbd>V</kbd>. ClipDeck starts automatically with every session from now on.

<details>
<summary><b>What the installer does</b></summary>

<br>

1. Checks Python 3.10+, `venv`, and a complete PyQt6 ≥ 6.5 — and prints the exact command for your distro if anything is missing.
2. Creates an isolated environment in `~/.local/share/clipdeck` (reusing your distro's PyQt6 when it is good enough).
3. Installs the `clipdeck` command to `~/.local/bin`, the app icon and the launcher entry.
4. Enables start-on-login (systemd user service, or XDG autostart).
5. Asks the system which libraries Qt is missing and prints one command to install them; warns about optional pieces: `libXtst` (auto-paste), `wl-clipboard` (Wayland), the AppIndicator extension (GNOME).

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
<summary><b>Tested on every Linux distribution family</b></summary>

<br>

On every change and every week, a fresh container of each distribution below installs ClipDeck as a normal user with the one-line installer, does only what the installer tells it to, and then uses the app: copy text (Arabic included), a tracking link and an image, open and close the window with <kbd>Super</kbd>+<kbd>V</kbd>, check idle CPU, quit. [Latest results](https://github.com/dayahimour/clipdeck/actions/workflows/distros.yml).

| Family | Tested | Same base (covered) |
| --- | --- | --- |
| Debian / Ubuntu | Ubuntu 22.04 · 24.04 · newest, Debian 12 · 13, Linux Mint 22, **Kali** (user and root) | Pop!_OS, Zorin, elementary, MX, Parrot… |
| Fedora / RHEL | Fedora, AlmaLinux 9 | Rocky, CentOS Stream, Nobara… |
| Arch | Arch Linux, Manjaro | EndeavourOS, Garuda, CachyOS… |
| openSUSE | Tumbleweed, Leap 15.6 | |
| Alpine (musl) | Alpine — uses Alpine's own PyQt6 (`py3-qt6`) | |
| Void | Void Linux | |

If something is missing (Python's `venv`, a newer Python, a Qt library), the installer prints the exact command for your distribution — and that command is part of what is tested. RHEL 10 and its clones have no X11 session at all: there install and start-up are tested, and the clipboard follows the GNOME-on-Wayland column of [Desktop support](#desktop-support). Other distributions (Gentoo, NixOS, Slackware…) aren't in the automatic tests yet.
</details>

**Update** — run the install command again. **Uninstall** — see [below](#uninstall).

---

## Why ClipDeck

ClipDeck started from a daily Linux annoyance: copy something, copy something else, and the first thing is gone — the text from an hour ago, yesterday's screenshot, the command you needed again. Linux desktops keep only the last clipboard item, and the managers that exist felt dated or heavy. ClipDeck keeps everything you copy, one shortcut away, and gets out of the way.

The link cleaner came next. Sharing posts from X meant every link carried `?s=20&t=…`; YouTube adds `?si=`, Instagram `?igsh=`. A [web tool](https://dayahimour.org/en/link-cleaner/) already existed for that — since ClipDeck sees every copy anyway, it now cleans links before you even paste them.

---

## Features

### Find anything in a second

Press <kbd>Super</kbd>+<kbd>V</kbd>, type a few letters, hit <kbd>Enter</kbd>. The item is pasted straight into the window you were using — terminals automatically get <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd>. Hold <kbd>Ctrl</kbd> to reveal numbers and pick any of the first nine with <kbd>Ctrl</kbd>+<kbd>1</kbd>–<kbd>9</kbd>.

### Links without trackers

Copy a link from YouTube, X, Instagram, TikTok and the share ID is gone before you paste. [More below.](#link-cleaning)

### Everything you copy, understood

Links show their platform, code is set in a monospace font, colours get a live swatch, emails and screenshots are recognised. History is grouped into **Pinned · Today · Yesterday · This week · Older**, with exact timestamps on hover and a full preview of long text and images.

### Pin what matters

Pinned items stay on top and are never pruned — commands, addresses, templates, the snippets you paste every day.

### Edit anything

Fix a typo in a saved command, trim a long log, tweak a snippet before pasting it again: open the preview and press **Edit** (<kbd>Ctrl</kbd>+<kbd>E</kbd>). Works on any text clip, even a megabyte of it, and saving can be undone.

### Forgiving by design

Deleting shows **Undo** for five seconds. Clearing history always asks first. Right-click any item for every action.

### Feels native

Dark, light or match-system theme. English and Arabic (right-to-left) interface. A sharp panel icon at every size, a proper launcher entry, and a window that opens by the pointer — or wherever you choose.

### Light

About **60 MB of private memory**, three threads and **no CPU at idle**: no polling timers, no background threads waking up. Long histories render lazily, a megabyte-long clip costs almost nothing until you open it, thumbnails are cached, and duplicate screenshots are detected without re-encoding.

<p align="center">
  <img src="assets/screenshots/popup-dark.png" width="49%" alt="ClipDeck, dark theme">
  <img src="assets/screenshots/popup-light.png" width="49%" alt="ClipDeck, light theme">
</p>

---

## Link cleaning

<p align="center">
  <img src="assets/readme/demo.gif" alt="A tracked YouTube link is copied, stored clean, and the preview shows what was removed" width="88%">
</p>

Share buttons append an identifier to the link — `?si=` on YouTube and Spotify, `?igsh=` on Instagram, `s=20&t=…` on X. It travels with the link to everyone you send it to. ClipDeck removes it **on your machine, the moment you copy**, and keeps everything that changes what opens.

| | Removed | Kept |
| --- | --- | --- |
| **YouTube** | `si`, `feature`, `pp` | `v`, `t` (timestamp), `list`, `index` |
| **X / Twitter** | everything on posts and profiles; `s`, `t`, `ref_src` elsewhere | search terms, intents |
| **Instagram** | everything on posts, reels, stories, profiles | `img_index` (carousel slide) |
| **TikTok** | `is_from_webapp`, `sender_device`, share IDs | the video |
| **Facebook** | `mibextid`, `__cft__`, `__tn__`, `ref` | the post |
| **Threads · LinkedIn · Reddit · Spotify** | platform share and tracking IDs | the content |
| **Any website** | `utm_*`, `fbclid`, `gclid`, `msclkid`, `mc_eid`, … | host, path, real parameters, `#anchor` |

- **Redirects unwrapped offline** — `google.com/url?q=…`, `l.facebook.com/l.php?u=…`, `youtube.com/redirect`, LinkedIn, Reddit and more: the real destination is already inside the link.
- **Your clipboard holds the clean link** — whatever you paste next is clean. This happens only when you copy exactly one link; text is never rewritten.
- **The original is one click away** — *Copy original link* from the right-click menu or the preview.
- **Duplicates collapse** — the same video shared twice with different share IDs is one entry.
- **Short links are never followed** — expanding `t.co` would need a network request, and ClipDeck makes none.

Both behaviours can be switched off in **Settings → Privacy & storage → Links**, which also counts the trackers removed so far.

<p align="center">
  <img src="assets/readme/link-clean.png" width="78%" alt="Before and after: the share ID is struck through">
</p>

---

## Keyboard shortcuts

Every shortcut can be changed in **Settings → Shortcuts** with a click-and-press recorder. They follow the physical key, so they keep working when you switch keyboard layouts.

| Action | Default |
| --- | --- |
| Show / hide ClipDeck *(global)* | <kbd>Super</kbd>+<kbd>V</kbd> |
| Pause / resume recording *(global)* | <kbd>Super</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> |
| Paste the selected item | <kbd>Enter</kbd> · click |
| Copy without pasting | <kbd>Shift</kbd>+<kbd>Enter</kbd> · <kbd>Shift</kbd>+click · copy button |
| Quick pick | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>9</kbd> |
| Move | <kbd>↑</kbd> <kbd>↓</kbd> <kbd>PgUp</kbd> <kbd>PgDn</kbd> <kbd>Home</kbd> <kbd>End</kbd> |
| Next / previous filter | <kbd>Tab</kbd> · <kbd>Shift</kbd>+<kbd>Tab</kbd> |
| Pin / unpin | <kbd>Ctrl</kbd>+<kbd>P</kbd> |
| Preview | <kbd>Ctrl</kbd>+<kbd>O</kbd> |
| Edit text *(in the preview)* · save | <kbd>Ctrl</kbd>+<kbd>E</kbd> · <kbd>Ctrl</kbd>+<kbd>S</kbd> |
| Delete (with undo) | <kbd>Delete</kbd> |
| Clear unpinned | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Delete</kbd> |
| Settings | <kbd>Ctrl</kbd>+<kbd>,</kbd> |
| Clear search · close | <kbd>Esc</kbd> |

## Command line

```bash
clipdeck                 # open the window (starts ClipDeck if needed)
clipdeck --background    # start in the panel without opening the window
clipdeck --toggle        # show / hide — bind this to a key on Wayland
clipdeck --pause         # pause / resume recording
clipdeck --settings      # open Settings
clipdeck --status        # print state, session and item counts
clipdeck --quit          # stop ClipDeck
```

---

## Privacy & security

- **Local only.** No network access, no telemetry, no accounts. History is a SQLite database in `~/.local/share/clipdeck`, settings are JSON in `~/.config/clipdeck`.
- **Private by default.** Both folders are created owner-only (`0700`). The control socket lives in your private `$XDG_RUNTIME_DIR` and accepts only your user.
- **Passwords are never stored.** Content that password managers mark as secret — KeePassXC, KDE Wallet, Bitwarden, 1Password — is skipped.
- **Links lose their trackers**, locally, without ever being opened.
- **Pause anytime** — from the window, the panel icon or <kbd>Super</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd>. ClipDeck keeps running; it just stops recording.

<p align="center">
  <img src="assets/screenshots/settings-privacy.png" width="78%" alt="Settings — Privacy & storage">
</p>

---

## Desktop support

| | X11 | Wayland — KDE, Sway, Hyprland | Wayland — GNOME |
| --- | :---: | :---: | :---: |
| Capture text & images | ✓ | ✓ with `wl-clipboard` | while ClipDeck is focused |
| Global shortcut | ✓ built in | bind `clipdeck --toggle` | bind `clipdeck --toggle` |
| Paste into the previous window | ✓ | ✓ with `wtype` (wlroots) | copy only |
| Panel icon | ✓ | ✓ | with the AppIndicator extension |

Developed and used daily on XFCE (X11). Wayland compositors restrict background apps by design; the table shows what each one allows.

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

Everything is available in Settings; the file is `~/.config/clipdeck/settings.json`.

<details>
<summary><b>All options</b></summary>

<br>

| Key | Default | |
| --- | --- | --- |
| `language` | your system language | `"en"` or `"ar"` |
| `theme` | `"system"` | `"system"`, `"dark"`, `"light"` |
| `auto_paste` | `true` | paste into the previous window on select |
| `popup_position` | `"cursor"` | `"cursor"`, `"center"`, `"top_center"` |
| `max_history_items` | `250` | 20–2000; pinned items don't count |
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

Another app may own the shortcut (GNOME uses it for notifications). ClipDeck tells you when it can't register a key — pick another one in Settings → Shortcuts. On Wayland, bind `clipdeck --toggle` in your desktop settings.
</details>

<details>
<summary><b>“Could not load the Qt platform plugin xcb”</b></summary>

<br>

Install `libxcb-cursor`: `sudo apt install libxcb-cursor0` · `sudo dnf install xcb-util-cursor` · `sudo pacman -S xcb-util-cursor`.
</details>

<details>
<summary><b>Selecting an item copies but doesn't paste</b></summary>

<br>

On X11, install `libXtst` (`libxtst6` on Debian/Ubuntu). On wlroots compositors install `wtype`. GNOME and KDE on Wayland don't allow synthetic key presses — paste yourself with <kbd>Ctrl</kbd>+<kbd>V</kbd>.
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

```bash
bash ~/.local/share/clipdeck/source/uninstall.sh            # keeps your history
bash ~/.local/share/clipdeck/source/uninstall.sh --purge    # removes history and settings too
```

From a clone, run `./uninstall.sh` instead.

---

## Development

```bash
git clone https://github.com/dayahimour/clipdeck.git && cd clipdeck
make dev            # run from ./src in the foreground
make test           # headless test suite
make install-dev    # install a launcher that runs ./src (live edits)
make screenshots    # regenerate README screenshots
make icons          # re-render the PNG icons from the SVG
```

Python 3.10+, PyQt6, SQLite and `ctypes` bindings to `libX11` / `libXtst` — no other runtime dependencies. Start with [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md); changes are tracked in [docs/CHANGELOG.md](docs/CHANGELOG.md) and plans in [docs/ROADMAP.md](docs/ROADMAP.md).

Contributions are welcome — see [CONTRIBUTING.md](CONTRIBUTING.md). Please open an issue before large changes.

## Credits

Link-cleaning rules ported from the [Link Cleaner](https://dayahimour.org/en/link-cleaner/) on dayahimour.org. Platform marks from [Simple Icons](https://simpleicons.org) (CC0).

## Author

Built by **Daya Himour**. Follow along on X — [@DayaHimour](https://x.com/DayaHimour) — for updates, new releases and other tools, or visit [dayahimour.org](https://dayahimour.org).

## License

[MIT](LICENSE) © ClipDeck contributors
