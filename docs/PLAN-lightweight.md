# Plan — Make ClipDeck weigh (almost) nothing

Status: **done — verified live on X11 and committed (2026-12-08).** Read `AGENTS.md` first.
The sections below the verified results are the original hand-over, kept for history.

Goal (maintainer's words): *the app must never be a burden* — idle CPU ≈ 0, as little RAM as possible,
no extra threads, and nothing that can freeze or crash it, even with huge text or images.

## Verified results (2026-12-08, X11 · XFCE, real service, `--background`)

Measured from `/proc/<pid>/smaps_rollup` + `status`, both versions freshly started on the same data.
USS = Private_Clean + Private_Dirty. USS shifts when another process maps the same Qt libraries
(e.g. a second PyQt app), so `RssAnon` is given too as the process-unique heap.

| Metric | 1.2.0 (HEAD) | This pass |
| --- | --- | --- |
| USS at idle | 66.7 MB | 57.7 MB (47.2 MB without the pre-built window) |
| USS with the window open | 74.5 MB | 62.6 MB |
| Threads at rest | 12 | 3 (Qt's image pool adds up to 4 short-lived ones after an open) |
| `libgtk-3` / `QtNetwork` mapped | yes / yes | no / no |
| Idle CPU over 30 s | 0 ticks | 0–1 ticks, 1–3 context switches |
| 900,000-char copy | — | +1.4 MB `RssAnon`, peak RSS unchanged |
| 5,000,000-char copy | — | rejected before decoding (over `max_text_chars`) |
| Live `Super+V` (XTest) | — | toggles the window via the thread-free listener |

The previous session's "17.9 MB USS" could not be reproduced; the table above is what ships.

Fixes made during verification:
- **UI hibernation no longer destroys the window.** Rebuilding it cost ~40 ms per open after 15 s idle
  (plus ~200 ms for the first open with `--background`) to save ~6 MB — against the "instant open"
  decision. Now the window is pre-built off the startup path and kept; after 15 s hidden only its rows
  are dropped (free: every open rebuilds them) and heaps are trimmed. The shadow pixmap stays cached.
- The X11 monitor fetched every text copy twice (size check, then `text()`); it now decodes the bytes
  it already has — one selection transfer per copy.
- Summary rows kept only 1 KB of text, which truncated long links (open/copy from the row);
  link rows now keep up to the 8 KB link cap.
- The `line_count` migration used SQLite `TRIM()` (spaces only) and miscounted trailing newlines.
- The paste delay after re-activating the target window was halved to 25 ms with no lightness gain;
  restored to 50 ms (reliability first).
- A UI test left a tray rebuild timer pointing at a closed database, which broke a later IPC test.

Known trade-offs (accepted): without the GTK platform theme, "Save as…" uses Qt's own file dialog and
"Match system" may only pick up a desktop dark/light switch on the next start.
Wayland paths are still unverified live (this machine is X11).

## Where it stood (hand-over from the previous session)

A previous agent session did a performance + hardening pass. Its changes are **uncommitted in the main
working tree**: 18 modified files (`install.sh`, `app.py`, `i18n.py`, `ipc.py`, `linkclean.py`, `monitor.py`,
`paths.py`, `platform/*`, `storage.py`, `ui/*`) and a new `tests/test_performance_and_hardening.py`.
Everything below is **as that session reported it** — re-measure before trusting any number.

### Reported measurements (X11 · XFCE, `--background`)

| Metric | Before (v1.2.0) | After (reported) |
| --- | --- | --- |
| Private memory (USS) | 31.7 MB (12.7 RAM + 19.0 swap) | 17.9 MB |
| PSS | 47.7 MB | 38.5 MB |
| Peak RSS (VmHWM) | 95.9 MB | 60.4 MB (82.1 MB after 20 MB text + 2 Full-HD images) |
| Threads | 8 | 3 |
| `libgtk-3`, `QtNetwork` loaded | yes | no |
| `clipdeck --status` | imports `PyQt6.QtNetwork` | 62.9 ms, no PyQt6 import |
| Tests | 57 | 66 passing |

### Reported changes

- **Idle CPU / wake-ups:** global `eventFilter` only while the popup is visible; X11 hotkeys and Wayland watch
  moved from threads to `QSocketNotifier` on the main loop; no `ldconfig`/`systemctl` forks at startup;
  skip the heavy `libqgtk3` platform theme and read dark/light from desktop config files; lazy popup creation
  with `--background`; after 15 s hidden, release UI + `PRAGMA shrink_memory` + `malloc_trim(0)`; row buttons
  and HTML tooltips built on demand.
- **Huge text / images:** list and tray load summaries only (`summary_only`, new `char_count`/`line_count`
  columns, ≤ 1024 chars, match snippet when searching); O(1)-memory preview/classify/metrics; preview shows
  the first 120,000 chars with "Show full text" (copy/paste always uses 100 %); link finder made linear with
  `_MAX_URL_LEN = 8192`; zero-copy image fingerprint, `MAX_IMAGE_PIXELS`, `QImageReader` allocation limit,
  no thumbnail regeneration on duplicates, bounded reads on Wayland.
- **Security / stability:** `PRAGMA secure_delete=ON`, small SQLite cache, `VACUUM` on clear-all; path-traversal
  fix in the duplicate-image branch; symlink checks, `0600` files, `SO_PEERCRED` on the IPC socket, no hijack of
  a live socket; X11 `BadWindow` no longer kills the process; NUL bytes stripped (tray D-Bus); more secret MIME
  hints; `QtNetwork` dependency removed (`ipc.py`, `install.sh`).

### Not verified

- **Wayland** paths (`wl-paste --watch`, `wl-copy`, `wtype`) were not run live — machine is X11.
- The running service (old PID) was never restarted on the new code; real user data was not touched.

## Next steps (in order)

1. **Review the diff** file by file against `AGENTS.md` principles (no polling, local only, i18n in `ar`+`en`,
   paths via `paths.py`, schema changes via the `PRAGMA table_info` migration). Look hard at the schema
   migration (`char_count`, `line_count`) on an existing real database copy, and at the 15 s UI release
   (popup must still open instantly).
2. `make test`, `python -m compileall src`, then **measure live yourself** on X11: restart the user service,
   read `/proc/<pid>/smaps_rollup` + `status` at idle, after opening the popup, and after a big copy; check
   `top` shows 0 % idle CPU and count wake-ups (`perf`/`powertop` if available).
3. Split into **small descriptive commits** (perf, hardening, huge-text, tests), English messages, no Claude
   co-author trailer. Update `docs/CHANGELOG.md`. Do not push without the maintainer's OK.
4. Then build the edit feature on top: [`PLAN-edit-text.md`](PLAN-edit-text.md).

## Decided: instant open beats going under 10 MB

**Decision (maintainer, 2026-12-08): keep one optimized PyQt6 process. `Super+V` must open instantly;
do not build the split daemon.** Squeeze the single process as far as it goes without adding open latency.
The options that were weighed:

A single PyQt6 process has a floor of roughly 15–18 MB private memory (Qt libs + Python) — reported
`QApplication` + empty tray alone ≈ 11.5 MB. Two options:

1. **Keep one optimized PyQt6 process** (~18 MB, 3 threads, 0 % idle CPU, instant `Super+V`). **Chosen.**
2. **Tiny daemon + UI on demand:** a Qt-free daemon (pure Python ≈ 6 MB USS, or C/Rust ≈ 2–3 MB) owns the
   clipboard, history and tray; the PyQt6 window starts only on `Super+V`. Goes under 10 MB but adds
   ~220–300 ms to every open and means reimplementing X11 selection ownership (ICCCM/INCR) and
   StatusNotifierItem + dbusmenu outside Qt. **Rejected.**

## Knock-on: the launch video

The ad (`promo/`) and README say **"~30 MB RAM"**. Once the new numbers are measured and shipped, update
`promo/video/src/scenes/Proof.tsx` and README with the *measured* figure, then rebuild (`promo/build.sh`).
