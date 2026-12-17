# ClipDeck v1.2 (Python / PyQt6) → v2.0 (Pure Rust): Complete Migration & Benchmark Report

> **Date:** 2026-12-17  
> **Baseline:** `v1.2.0` (Python 3 + PyQt6) & `v1.2.1-dev` (heavily optimized Python + PyQt6, verified in [`PLAN-lightweight.md`](PLAN-lightweight.md))  
> **Current:** `v2.0.0` (Pure Rust — Feather Engine, zero Qt / Python / GTK / GPU runtime dependencies)  
> **Release:** <https://github.com/dayahimour/clipdeck/releases/tag/v2.0.0>

---

## 1. Executive Summary

ClipDeck **v2.0.0** is a complete ground-up rewrite in **pure Rust (2021 edition)** that retires the legacy Python/PyQt6 stack (archived on tag `v1.2.0`) while preserving **100% backward compatibility** with existing `~/.local/share/clipdeck/history.db` SQLite databases and `~/.config/clipdeck/settings.json` configurations.

Key verified improvements measured on the **same Linux X11 · XFCE workstation** (`clipdeck.service --background`, ~146–147 real clipboard items):

- **Install size:** `~241 MB` (Python venv + PyQt6 + Qt6) → **`6.4 MB`** single standalone binary (**97.3% smaller / 37.6× reduction**).
- **Idle private RAM (`USS`):** `66.7 MB` (`v1.2.0`) / `57.7 MB` (`v1.2.1-dev`) → **`2.0 MB`** cold idle (`3.2 MB` warm post-activity idle) (**~21–33× less private memory**).
- **Process-unique heap (`RssAnon`):** **`940 KB – 1.27 MB`** at rest.
- **OS threads at rest:** `12` (`v1.2.0`) / `3` (`v1.2.1-dev`) → **`1`** single OS thread (`epoll_wait(..., -1)`).
- **CLI round-trip (`clipdeck --status`):** `62.9 ms` (optimized Python) → **`2.29 ms`** median (**27.5× faster**).
- **Runtime shared libraries (`ldd`):** Qt6, XCB, Mesa/OpenGL, GLib/GTK, Python → **`libc.so.6`, `libm.so.6`, `libgcc_s.so.1` ONLY**.
- **Platform reach:** Linux-only → **Linux (all distros: x86_64 & ARM64, glibc & static musl, X11 & Wayland)** + **Windows 10/11 (x86_64 & ARM64, native Win32)** + **macOS (Apple Silicon & Intel, native AppKit + `ClipDeck.app`)**.

---

## 2. Live Apples-to-Apples Benchmarks (Linux X11 · XFCE)

All three columns were measured on the same machine under real `clipdeck.service` (`--background`) via `/proc/<pid>/smaps_rollup` and `/proc/<pid>/status`.  
`USS = Private_Clean + Private_Dirty`.

| Metric | v1.2.0 (Python + PyQt6) | v1.2.1-dev (Optimized PyQt6) | v2.0.0 (Pure Rust) | Improvement vs v1.2.0 |
| --- | --- | --- | --- | --- |
| **Install footprint** | ~241 MB (`venv` + PyQt6) | ~241 MB (`venv` + PyQt6) | **6.4 MB** standalone binary (`2.97 MB` `.tar.gz`) | **37.6× smaller (−97.3%)** |
| **Idle private RAM (`USS`)** | 66.7 MB | 57.7 MB *(47.2 MB lazy)* | **2.0 MB** cold · **3.2 MB** warm | **21×–33× lower** |
| **Idle proportional RAM (`PSS`)** | ~75+ MB | ~62 MB | **2.04 MB** cold · **3.33 MB** warm | **>22× lower** |
| **Idle resident RAM (`RSS`)** | ~95+ MB | ~60–75 MB | **4.23 MB** cold · **5.47 MB** warm | **~17×–22× lower** |
| **Anonymous heap (`Pss_Anon`)** | ~30+ MB | ~20+ MB | **940 KB** cold · **1.27 MB** warm | **>20× lower** |
| **OS threads at rest** | 12 | 3 *(+4 short-lived pool)* | **1** (strictly single-threaded) | **12× fewer** |
| **Idle CPU / wakeups** | periodic Qt timers | 0–1 ticks / 30 s | **0.0% CPU · 0 ticks · 0 wakeups/s** | **True zero-idle** |
| **`clipdeck --status` latency** | ~200+ ms *(imported QtNetwork)* | 62.9 ms *(Python startup)* | **2.29 ms** median (`1.95 ms` min) | **27.5×–87× faster** |
| **Shared libs (`ldd`)** | Python, Qt6, XCB, Mesa/EGL, GTK3… | Python, Qt6, XCB, Mesa/EGL… | **`libc`, `libm`, `libgcc_s` only** | **Zero GUI/GPU `.so`** |
| **Source codebase** | 26 files · 7,814 LOC (Python) | 26 files · ~8,600 LOC (Python) | 26 files · 19,497 LOC (Rust) | Full custom engine + 3 OS backends |

> **Why did `v2.0.0` show `2.0 MB` USS right after boot and `3.2 MB` USS after activity?**  
> On cold `--background` start, fonts and UI backing pages have not been touched yet (`2.00 MB` USS, `940 KB` anon heap). After opening the popup, rendering Arabic/English glyphs, and hibernating, memory settles to `~3.20 MB` USS (`1.27 MB` anon heap) because mapped font/SQLite pages stay warm in clean page cache while framebuffers are returned via `madvise(MADV_DONTNEED)`.

---

## 3. Hardware Micro-Benchmarks (`clipdeck --bench`)

Executed live on the same Linux x86_64 machine (AVX2 enabled) against a **2,000-item bilingual Arabic + English + tracked-URL workload**:

| Benchmark | Measured Result | Notes |
| --- | --- | --- |
| **AVX2 search — Arabic (`الحافظة`)** | **14.18 µs** median (`14.66 µs` p95) | 166 hits · 128-bit SoA Bloom filter |
| **AVX2 search — Arabic orthographic fold (`الحافظه` → `الحافظة`)** | **14.21 µs** median (`14.83 µs` p95) | 166 hits · `أ/إ/آ→ا`, `ة→ه`, `ى→ي`, tashkeel stripped |
| **AVX2 search — Arabic (`انترنت`)** | **17.89 µs** median (`18.83 µs` p95) | 167 hits |
| **AVX2 search — English (`benchmark`)** | **14.74 µs** median (`15.76 µs` p95) | 172 hits |
| **AVX2 search — Multi-word (`docker restart`)** | **24.75 µs** median (`31.81 µs` p95) | 167 hits |
| **AVX2 search — Broad match (`clipdeck`, 834 hits)** | **75.45 µs** median (`140.23 µs` p95) | Frecency re-ranking over 834 hits |
| **AVX2 search — Miss (`zzzznotfound`, 0 hits)** | **2.10 µs** median (`2.23 µs` p95) | Pure L1-cache bitmask rejection |
| **Offline link cleaner (20,000 URLs)** | **1.847 µs / link** | Linear parser, zero regex backtracking |
| **AVX2 analytic SDF + Gaussian shadow (`476×596`)** | **0.768 ms** median (`0.751 ms` min) | `21.6×` headroom vs 60 Hz frame budget |
| **Full PopupView paint (cold first frame)** | **15.92 ms** | Includes font mmap & initial glyph cache |
| **Full PopupView paint (warm frame)** | **2.045 ms (`489 FPS`)** | 100% CPU-only, zero GPU/Mesa |
| **Critically-damped spring ODE ($\zeta=1, \omega_0=66$)** | **11 frames** to settle (`250 px`) | Exact analytical closed form → 0% CPU at rest |
| **1366×768 screenshot encode** | **QOI: 4.17 ms (`64.6 KB`)** · **PNG: 1.07 ms (`92.2 KB`)** | Lossless thumbnails + bomb-safe `36 MP` cap |
| **2,000-item active memory (DB + index + UI + caches)** | **16.12 MB USS** (`9.71 MB` anon · `1` thread) | Heavy synthetic workload |
| **2,000-item hibernated memory (`madvise` + trim)** | **9.15 MB USS** (`2.74 MB` anon · `1` thread) | Instant recovery on reopen |

---

## 4. Architecture & Subsystem Comparison

| Subsystem | v1.2 (Python / PyQt6) | v2.0 (Pure Rust — Feather Engine) |
| --- | --- | --- |
| **UI & Rendering** | PyQt6 widgets (`QWidget`, `QPainter`, Qt stylesheets, OpenGL/Mesa backing) | Custom direct-to-SHM RGBA32 engine (`src/render/`): AVX2 analytic rounded-rect SDF + `erf` Gaussian shadow, O(1) virtualized list, `GRAPHITE` & `PAPER` token palettes |
| **Text Shaping & RTL** | Qt HarfBuzz + system fontconfig | Direct `mmap` system font discovery + `rustybuzz` + `unicode-bidi` + `swash` with per-character Arabic/emoji/symbol fallback & `LineCache` |
| **Event Loop (Linux)** | Qt `QApplication` event loop (3–12 threads) | Single-thread `epoll_wait(..., -1)` in `src/platform/epoll_loop.rs` multiplexing X11/Wayland, IPC, D-Bus tray, `signalfd`, and on-demand `timerfd` |
| **X11 Backend** | PyQt6 XCB + `ctypes` (`libX11`, `libXtst`) | Pure-Rust `x11rb`: ARGB32 visual, double-buffered `MIT-SHM` + `ShmCompletion`, `XFixes` selection notify, `ICCCM`/`INCR`, `XTest` auto-paste, pure-Rust XKB group/level mapping (`dz,ara`), binary `Xcursor` theme parser |
| **Wayland Backend** | External `wl-paste --watch` / `wl-copy` subprocesses | Pure-Rust `wayland-client`: `wl_shm` memfd, `zwlr-layer-shell`/`xdg-shell`, `ext-data-control-v1` / `zwlr-data-control-v1`, optional `wtype` |
| **System Tray (Linux)** | `QSystemTrayIcon` (Qt DBus/GTK bridge) | Pure-Rust zero-dep D-Bus wire protocol (`src/platform/tray.rs`): `StatusNotifierItem` + full `dbusmenu` v3 (`EventGroup`, `AboutToShowGroup`, `GetProperty`, `LayoutUpdated`), `NameOwnerChanged` cold-boot re-registration, **`24×24` rounded PNG thumbnails** & RTL `TextDirection` |
| **Windows Backend** | None | Pure-Rust Win32 (`src/platform/windows.rs`): `UpdateLayeredWindow` translucent card, Per-Monitor V2 HiDPI, `WM_CLIPBOARDUPDATE`, dual `PNG`+`CF_DIB` clipboard, `RegisterHotKey`, `SendInput`, `Shell_NotifyIconW`, `WM_CHAR` IME, Named Pipes IPC |
| **macOS Backend** | None | Pure-Rust AppKit (`src/platform/macos.rs`): `ClipDeckPanel` (`NSPanel`), `CGImage`, `NSPasteboard`, Carbon `RegisterEventHotKey`, `CGEventPost`, `NSStatusBar` + `NSMenu` with **`20×20` image thumbnails**, native `Cmd` shortcuts, Intel `objc_msgSend_stret` ABI, `ClipDeck.app` packager |
| **Search Engine** | Python substring scan + SQLite `LIKE` | L1-cache 128-bit AVX2 SoA Bloom filter (`src/search.rs`) + Arabic orthographic folding + Frecency ranking |
| **Link Cleaner** | Python regex + `urllib.parse` | Zero-regex linear-time parser (`src/linkclean.rs`) covering 9 platforms, redirect unwrappers, and generic tracking params |
| **Storage & Security** | Python `sqlite3` (`0700`/`0600`, `SO_PEERCRED`) | Bundled SQLite (`rusqlite`, WAL, `secure_delete=ON`), identical `sha256("text:" + bytes)` dedup & `PRAGMA table_info` migrations, `O_NOFOLLOW`, `SO_PEERCRED`/`getpeereid`/Win32 Named Pipes, pre-read secret MIME guard |
| **Installers** | Linux-only `install.sh` (creating 241 MB Python `venv`) | Universal `install.sh`/`uninstall.sh` (Linux x86_64/ARM64 glibc+musl with auto-fallback + macOS, SHA-256 verified), `install.ps1`/`uninstall.ps1` (zero-admin Windows x86_64/ARM64), `scripts/package-macos-app.sh` |

---

## 5. UX Fixes & New Capabilities Added in v2.0

Beyond raw performance, v2.0 restores full v1.2 UX parity and adds several quality-of-life upgrades:

1. **Responsive Tray Menu with Image Thumbnails (Linux & macOS):** Fixed `libdbusmenu-glib` `EventGroup` / `AboutToShowGroup` dispatch on XFCE/KDE/GNOME AppIndicator, added `24×24` rounded PNG image thumbnails + vector/platform icons + color swatches + RTL menu direction (`TextDirection`), GTK `_` mnemonic escaping, and `EPOLLOUT` partial-write draining.
2. **Floating Hover Preview Tooltips (Text & Images):** Hovering over long/multi-line text clips or image clips opens a floating preview card cleanly alongside the popup.
3. **Rich Preview Overlay & In-Place Editor:** Metadata header (word/line counts with Arabic dual forms `كلمتان` / `سطران`, byte size, removed tracker count), word-wrapped text and link-diff view, keyboard scrolling (`↑`/`↓`/`PgUp`/`PgDn`/`Home`), Open link button, cursor-tracking editor with `Ctrl/Cmd+Backspace` word delete, `Ctrl/Cmd+S` save, and 5-second **Undo**.
4. **Search & Keyboard Ergonomics:** Clear `×` button in search bar, `Ctrl/Cmd+F` & `Ctrl/Cmd+U` reset, `Ctrl/Alt+1..9` (plus `Cmd+1..9` on macOS) quick-pick badges, outside-click dismissal of dropdown/context menus without accidentally pasting underlying rows, clipped row hit-testing strictly inside `[list_y0, list_y1]`, and `120 ms` `FocusOut` bounce grace period.
5. **4-Tab Settings with Shortcut Recorder Guardrails:** General, Shortcuts (live click-and-press recorder refusing invalid/empty `GlobalToggle` or conflicts + Wayland note), Privacy & Storage (including `Max image size` stepper and lifetime tracker counter), and About.
6. **Strict CLI Validation:** Rejects unknown flags with exit code `2` instead of silently spawning a duplicate background instance.

---

## 6. Cross-Platform Release Artifacts (`v2.0.0`)

Built automatically by [`.github/workflows/release.yml`](../.github/workflows/release.yml) and published on [GitHub Releases](https://github.com/dayahimour/clipdeck/releases/tag/v2.0.0) with `SHA256SUMS.txt`:

| Platform & Architecture | Archive | Download Size |
| --- | --- | --- |
| **Linux x86_64 (glibc)** | `clipdeck-linux-x86_64-glibc.tar.gz` | **2.97 MB** |
| **Linux x86_64 (static musl)** | `clipdeck-linux-x86_64-musl.tar.gz` | **3.06 MB** |
| **Linux ARM64 (glibc)** | `clipdeck-linux-aarch64-glibc.tar.gz` | **2.84 MB** |
| **Linux ARM64 (static musl)** | `clipdeck-linux-aarch64-musl.tar.gz` | **2.89 MB** |
| **Windows x86_64 (Win32)** | `clipdeck-windows-x86_64.zip` | **2.48 MB** |
| **Windows ARM64 (Win32)** | `clipdeck-windows-arm64.zip` | **2.26 MB** |
| **macOS Apple Silicon (`arm64`)** | `clipdeck-macos-arm64.tar.gz` *(incl. `ClipDeck.app`)* | **4.90 MB** |
| **macOS Intel (`x86_64`)** | `clipdeck-macos-x86_64.tar.gz` *(incl. `ClipDeck.app`)* | **5.39 MB** |

---

## 7. Verification Matrix & Transparency

| Verification Gate | Status | Evidence / Scope |
| --- | :---: | --- |
| **Rust Unit Test Suite (`cargo test`)** | **PASS (32/32)** | Linux, Windows (incl. Win32 shortcut & Named Pipe IPC tests), and macOS (incl. AppKit/Carbon shortcut tests); 1 Xvfb `setxkbmap` test ignored by default |
| **Linux Zero-Bloat `ldd` Gate** | **PASS** | Links strictly `libc.so.6`, `libm.so.6`, `libgcc_s.so.1` |
| **Linux Live Desktop (`X11 · XFCE`)** | **PASS** | Verified live `clipdeck.service`, tray `dbusmenu` v3 `EventGroup` clicks & thumbnails, Arabic/English typing, `Super+V`, hover tooltips, RAM (`2.0–3.2 MB` USS), single thread |
| **17-Distro Linux Container Matrix** | **PASS (17/17)** | [RUN 49941053871](https://github.com/dayahimour/clipdeck/actions/runs/49941053871): Ubuntu 22.04/24.04/rolling, Debian 12/13, Mint 22, Kali (user & root), Fedora, AlmaLinux 9 (musl) & 10, Arch, Manjaro, openSUSE Tumbleweed & Leap 15.6, Alpine (musl), Void |
| **Windows CI (`windows-latest`)** | **PASS** | [RUN 49944673788](https://github.com/dayahimour/clipdeck/actions/runs/49944673788): `cargo test`, `release` build, `aarch64-pc-windows-msvc` cross-check, PowerShell syntax check, `--bench`, `--render-preview` PNGs, and live Win32 daemon (`--background` → `--status` → `--toggle` → `--pause` → `--quit`) |
| **macOS CI (`macos-15` Apple Silicon)** | **PASS** | [RUN 49944673788](https://github.com/dayahimour/clipdeck/actions/runs/49944673788): `cargo test`, `release` build, `x86_64-apple-darwin` ABI check, `--bench`, `--render-preview` PNGs, `ClipDeck.app` packaging + `codesign --verify --deep --strict` |
| **8-Target Release Pipeline (`v2.0.0`)** | **PASS (9/9)** | [RUN 49944690644](https://github.com/dayahimour/clipdeck/actions/runs/49944690644): all 8 archives + `SHA256SUMS.txt` published |

> **Honest verification scope note:**  
> - **Linux X11** has been verified end-to-end both on a real physical desktop (`XFCE`) and across 17 Linux distributions in CI.  
> - **Linux Wayland** protocol paths (`wl_shm`, `ext-data-control`, `zwlr-data-control`, key mapping, secret MIME guards) are unit-tested and compiled, but have not yet been manually exercised on a live physical Wayland compositor session.  
> - **Windows & macOS** backends are natively compiled, unit-tested, benchmarked, screenshot-rendered, packaged (`ClipDeck.app`), and (on Windows) live-daemon IPC-tested on real GitHub Actions Windows and Apple Silicon macOS runners; interactive manual desktop testing (e.g., global hotkeys `Alt+V` / `Cmd+Shift+V`, `SendInput` / macOS Accessibility auto-paste, and tray mouse interaction on physical hardware) is recommended on real Windows/macOS machines or a Windows KVM VM.

---

## 8. Reproducing These Benchmarks

```bash
# 1. Run all unit tests
make test

# 2. Build optimized release binary & verify zero shared-library bloat
make build
ls -lh target/release/clipdeck
ldd target/release/clipdeck

# 3. Run the 2,000-item AVX2 search, SDF, codec & hibernation benchmark
clipdeck --bench

# 4. Measure live idle RAM & threads on your running daemon
PID=$(pgrep -xo clipdeck)
ps -o pid,nlwp,rss,pcpu,cmd -p "$PID"
grep -E '^(Rss|Pss|Pss_Anon|Private_Clean|Private_Dirty):' "/proc/$PID/smaps_rollup"
```
