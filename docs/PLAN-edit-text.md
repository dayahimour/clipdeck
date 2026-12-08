# Plan — Edit a clip's text (any size)

Status: **done (2026-12-08)** — on top of the lightweight pass. Read `AGENTS.md` first.

## What shipped

- `ClipStorage.edit_text()` / `undo_edit()` (`storage.py`): in-place update, no schema change; returns a
  `TextEdit` record (previous columns + any duplicate folded in) so Undo is exact. `updated_at` is not
  touched (editing is not copying, so the row doesn't jump). Links keep `original_text` while still a link.
- `ClipPreviewDialog` (`ui/preview_dialog.py`): **Edit** button / <kbd>Ctrl</kbd>+<kbd>E</kbd> (physical key),
  Save (<kbd>Ctrl</kbd>+<kbd>S</kbd>) / Cancel (<kbd>Esc</kbd>), discard confirmation (also on window close),
  Save disabled when blank, unchanged or over `max_text_chars` (O(1) checks per keystroke), CRLF preserved.
  Cleaned links swap the before/after view for an editor and back. Right-click → "Edit text" opens it directly.
- `app.py`: saves, refreshes list + tray, toast with Undo (the previous text lives only as long as the toast).
- Measured (offscreen, 924k chars): preview 45–69 ms, enter edit 82 ms, save 20–40 ms; +12 MB while the
  editor is open, back to baseline (+3.4 MB, flat over repeated edits) after it closes.
- Tests: `tests/test_edit_text.py` (14 tests). Polish: singular forms via `tr()` `_one` keys.

The original plan follows.

---

Recorded 2026-12-08 during the promo-video work.

## Why

ClipDeck keeps everything you copy, but today you can only *look* at it: the preview dialog is read-only
(`ui/preview_dialog.py` → `QPlainTextEdit.setReadOnly(True)`). Users want to fix a typo in a saved command,
trim a long log, or tweak a big Python snippet before pasting it again — without opening another editor.
It is also the one feature the maintainer wants to show in the launch video once it really exists.

## What "done" looks like

1. **Edit from the preview.** The preview of any *text* clip (plain text, code, email, colour, link) gets an
   **Edit** button (and a shortcut, e.g. <kbd>Ctrl</kbd>+<kbd>E</kbd>). The view becomes editable in place;
   buttons change to **Save** / **Cancel**.
2. **Any size.** Works for very large clips up to `AppConfig.max_text_chars` (1,000,000 by default).
   Today the preview loads only the first `_PREVIEW_CHAR_CAP` (120,000) characters with a "Show full text"
   button — entering edit mode must load the **full** text first, so saving never truncates the clip.
   Keep the UI responsive (no freeze on a 1 MB clip): measure, and use `QPlainTextEdit` (already used).
3. **Save** writes the new text to the same history item:
   - recompute `content_hash`, `byte_size`, subtype detection (text/code/url/…), keep `pinned` and position rules;
   - if the edited text now equals another item's content, follow the existing dedup rules (no duplicate rows);
   - if the clip is currently on the clipboard ("In clipboard"), ask nothing — just update the row; paste/copy
     afterwards uses the new text;
   - a schema change, if any, goes through the `PRAGMA table_info` migration in `ClipStorage._init_schema`.
4. **Safe.** Cancel or <kbd>Esc</kbd> with unsaved changes asks before discarding. Saving an edit can be undone
   (same spirit as delete-with-Undo: a toast with **Undo** that restores the previous text).
5. **Links.** For cleaned links (`original_text` set) decide explicitly: editing edits the clean link and keeps
   `original_text` untouched (recommended), and the before/after diff still makes sense.
6. **Images** are not editable (no button).
7. **i18n + RTL.** Every new string through `tr()` with keys in both `ar` and `en`
   (`tests/test_i18n.py` enforces it). Code/URLs stay LTR inside the Arabic UI (`AlignAbsolute`).
8. **Tests** (headless, `QT_QPA_PLATFORM=offscreen`): storage update + hash/dedup, large text (≥ 500k chars)
   round-trip without truncation, cancel/discard, undo, subtype re-detection, i18n keys. `make test` green.
9. **Docs:** `docs/CHANGELOG.md` entry, README feature line + shortcut table row, `README.ar.md` in sync.

## Before starting

- **Do [`PLAN-lightweight.md`](PLAN-lightweight.md) first.** The working tree holds an uncommitted
  performance + hardening pass (18 app files incl. `preview_dialog.py`, `storage.py`, `i18n.py`, and
  `tests/test_performance_and_hardening.py`). Verify and commit it, then build editing on top — it already
  changes how the preview loads huge text (`summary_only`, 120,000-char first view).
- Editing must keep the same lightness bar: no new threads or timers, no extra idle CPU, and memory for a
  huge clip released when the editor closes.
- Small polish noticed while filming, worth fixing in the same pass:
  - popup footer says **"1 items"** (`footer_items` has no singular form);
  - link preview meta says **"1 tracking parameter(s) removed"** (`meta_trackers_count`).

## After it ships

- Re-capture and add an **"Edit anything"** shot to the promo video (`promo/` — see `promo/README.md`).
