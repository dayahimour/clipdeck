"""SQLite storage layer for ClipDeck clipboard history (text + images)."""

from __future__ import annotations

import hashlib
import os
import re
import sqlite3
import threading
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Callable, Iterable

from clipdeck.linkclean import same_site
from clipdeck.paths import database_path, enforce_private_file, images_dir, thumbnails_dir

_HEX_COLOR_RE = re.compile(r"^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$")
_URL_RE = re.compile(r"^(?:https?://|ftp://)\S+$", re.IGNORECASE)
_EMAIL_RE = re.compile(r"^[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}$")
_CODE_HINTS = (
    "def ",
    "class ",
    "import ",
    "from ",
    "function ",
    "const ",
    "let ",
    "return ",
    "SELECT ",
    "#!/",
    "sudo ",
    "git ",
    "docker ",
    "<?php",
    "package ",
    "fn ",
)

_CLASSIFY_SAMPLE_CHARS = 16_384
_SUMMARY_TEXT_CHARS = 1024
# Links keep their full text (bounded by the link cleaner's 8 KB cap) so opening or
# copying a long URL from a summary row never uses a truncated address.
_SUMMARY_URL_CHARS = 8192
_SUMMARY_TEXT_SQL = (
    f"CASE WHEN subtype = 'url' THEN SUBSTR(text_content, 1, {_SUMMARY_URL_CHARS}) "
    f"ELSE SUBSTR(text_content, 1, {_SUMMARY_TEXT_CHARS}) END"
)


def _trimmed_bounds(text: str) -> tuple[int, int]:
    """Return (start, end) indices excluding leading/trailing whitespace without copying `text`."""
    n = len(text)
    lo = 0
    while lo < n:
        chunk = text[lo : min(n, lo + 4096)]
        if chunk.isspace():
            lo += len(chunk)
            continue
        lo += len(chunk) - len(chunk.lstrip())
        break
    if lo >= n:
        return n, n
    hi = n
    while hi > lo:
        start = max(lo, hi - 4096)
        chunk = text[start:hi]
        if chunk.isspace():
            hi = start
            continue
        hi = start + len(chunk.rstrip())
        break
    return lo, hi


def text_metrics(text: str) -> tuple[int, int]:
    """Return (char_count, trimmed_line_count) in O(1) extra memory."""
    if not text:
        return 0, 0
    lo, hi = _trimmed_bounds(text)
    if lo >= hi:
        return len(text), 1
    # Count both LF and standalone CR line breaks cleanly
    lf = text.count("\n", lo, hi)
    if lf:
        return len(text), lf + 1
    return len(text), text.count("\r", lo, hi) + 1


def classify_text(text: str) -> str:
    """Classify plain text into a helpful UI subtype without copying multi-MB payloads."""
    if not text or text.isspace():
        return "text"
    if len(text) <= _CLASSIFY_SAMPLE_CHARS:
        stripped = text.strip()
        if not stripped:
            return "text"
        if "\n" not in stripped and "\r" not in stripped:
            if len(stripped) <= 9 and _HEX_COLOR_RE.match(stripped):
                return "color"
            if len(stripped) <= 8192 and _URL_RE.match(stripped):
                return "url"
            if len(stripped) <= 320 and "@" in stripped and _EMAIL_RE.match(stripped):
                return "email"
        if any(hint in stripped for hint in _CODE_HINTS):
            return "code"
        if ("\n" in stripped) and ("{" in stripped and "}" in stripped):
            return "code"
        return "text"

    # Large payload (> 16 KB): cannot be hex color, email, or cleanable single URL.
    lo, hi = _trimmed_bounds(text)
    head = text[lo : min(hi, lo + _CLASSIFY_SAMPLE_CHARS)]
    if any(hint in head for hint in _CODE_HINTS):
        return "code"
    if ("\n" in head or "\n" in text) and ("{" in text and "}" in text):
        return "code"
    return "text"


def make_text_preview(text: str, max_chars: int = 320, max_lines: int = 4) -> str:
    """Create a crisp preview snippet without allocating full line arrays on huge texts."""
    if not text:
        return ""
    lo, hi = _trimmed_bounds(text)
    if lo >= hi:
        return text[:max_chars]

    # Sample a bounded window from the first non-whitespace character; only fall back
    # to scanning further if `max_lines` non-empty lines span more than 8 KB.
    window_end = min(hi, lo + max(4096, max_chars * 16))
    sample = text[lo:window_end]
    has_trailing_content = window_end < hi

    lines = [line.rstrip() for line in sample.replace("\r\n", "\n").replace("\r", "\n").split("\n")]
    non_empty = [ln for ln in lines if ln.strip()]
    if not non_empty:
        return text[lo : lo + max_chars]
    joined = "\n".join(non_empty[:max_lines])
    if len(joined) > max_chars:
        return joined[: max_chars - 1].rstrip() + "…"
    if len(non_empty) > max_lines or has_trailing_content:
        return joined + "…"
    return joined


def _write_private_bytes(path: Path, payload: bytes) -> None:
    """Write bytes to `path` with strict 0600 permissions, refusing symlinks."""
    if path.is_symlink():
        raise PermissionError(f"Refusing symlinked target: {path}")
    flags = os.O_WRONLY | os.O_CREAT | os.O_TRUNC
    if hasattr(os, "O_NOFOLLOW"):
        flags |= os.O_NOFOLLOW
    fd = os.open(str(path), flags, 0o600)
    try:
        with os.fdopen(fd, "wb") as fh:
            fh.write(payload)
    except Exception:
        try:
            path.unlink(missing_ok=True)
        except OSError:
            pass
        raise
    enforce_private_file(path)


@dataclass
class ClipItem:
    """A single clipboard history record."""

    id: int
    kind: str  # "text" | "image"
    subtype: str  # "text" | "url" | "color" | "email" | "code" | "image"
    content_hash: str
    text_content: str | None
    preview_text: str
    image_path: str | None
    thumb_path: str | None
    image_width: int
    image_height: int
    byte_size: int
    created_at: float
    updated_at: float
    pinned: bool
    pinned_at: float | None
    copy_count: int
    #: the link exactly as copied, when ClipDeck stored a cleaned version
    original_text: str | None = None
    trackers_removed: int = 0
    char_count: int = 0
    line_count: int = 0


@dataclass
class TextEdit:
    """What `ClipStorage.edit_text` changed, so `undo_edit` can restore it exactly."""

    clip_id: int
    #: the edited row after saving (summary: text capped like list rows)
    item: ClipItem
    #: the row's previous content columns (including the full previous text)
    previous: dict[str, object]
    #: a duplicate entry that was folded into the edited one, as it was
    merged: dict[str, object] | None = None


@dataclass
class StorageStats:
    """Summary counts and disk usage of clipboard history."""

    total_items: int
    pinned_items: int
    text_items: int
    image_items: int
    disk_bytes: int
    trackers_removed_total: int = 0


class ClipStorage:
    """Thread-safe SQLite repository with SHA-256 deduplication, bounded RAM & secure deletion."""

    def __init__(
        self,
        db_path: Path | None = None,
        img_dir: Path | None = None,
        thumb_dir: Path | None = None,
    ) -> None:
        self.db_path = db_path or database_path()
        self.img_dir = img_dir or images_dir()
        self.thumb_dir = thumb_dir or thumbnails_dir()
        self.db_path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
        self.img_dir.mkdir(parents=True, exist_ok=True, mode=0o700)
        self.thumb_dir.mkdir(parents=True, exist_ok=True, mode=0o700)

        self._lock = threading.RLock()
        old_umask = os.umask(0o077)
        try:
            self._conn = sqlite3.connect(str(self.db_path), check_same_thread=False)
        finally:
            os.umask(old_umask)
        self._conn.row_factory = sqlite3.Row
        self._init_schema()
        self._enforce_db_permissions()

    def _enforce_db_permissions(self) -> None:
        for suffix in ("", "-wal", "-shm"):
            p = Path(f"{self.db_path}{suffix}")
            if p.exists():
                enforce_private_file(p)

    def _init_schema(self) -> None:
        with self._lock:
            self._conn.execute("PRAGMA journal_mode=WAL;")
            self._conn.execute("PRAGMA synchronous=NORMAL;")
            # Security & low-memory pragmas: zero deleted secrets on disk, cap page cache to 512 KB.
            self._conn.execute("PRAGMA secure_delete=ON;")
            self._conn.execute("PRAGMA cache_size=-512;")
            self._conn.execute("PRAGMA temp_store=FILE;")
            self._conn.execute("PRAGMA mmap_size=0;")
            self._conn.execute(
                """
                CREATE TABLE IF NOT EXISTS clips (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    kind TEXT NOT NULL,
                    subtype TEXT NOT NULL DEFAULT 'text',
                    content_hash TEXT NOT NULL UNIQUE,
                    text_content TEXT,
                    preview_text TEXT NOT NULL DEFAULT '',
                    image_path TEXT,
                    thumb_path TEXT,
                    image_width INTEGER NOT NULL DEFAULT 0,
                    image_height INTEGER NOT NULL DEFAULT 0,
                    byte_size INTEGER NOT NULL DEFAULT 0,
                    created_at REAL NOT NULL,
                    updated_at REAL NOT NULL,
                    pinned INTEGER NOT NULL DEFAULT 0,
                    pinned_at REAL,
                    copy_count INTEGER NOT NULL DEFAULT 1
                );
                """
            )
            self._conn.execute(
                """
                CREATE INDEX IF NOT EXISTS idx_clips_order
                ON clips (pinned DESC, pinned_at DESC, updated_at DESC);
                """
            )
            self._conn.execute(
                """
                CREATE INDEX IF NOT EXISTS idx_clips_kind
                ON clips (kind);
                """
            )
            self._conn.execute("CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value INTEGER NOT NULL DEFAULT 0)")
            # Lightweight migrations for databases created by older versions.
            cols = {r["name"] for r in self._conn.execute("PRAGMA table_info(clips)").fetchall()}
            if "original_text" not in cols:
                self._conn.execute("ALTER TABLE clips ADD COLUMN original_text TEXT")
            if "trackers_removed" not in cols:
                self._conn.execute("ALTER TABLE clips ADD COLUMN trackers_removed INTEGER NOT NULL DEFAULT 0")
            added_metrics = False
            if "char_count" not in cols:
                self._conn.execute("ALTER TABLE clips ADD COLUMN char_count INTEGER NOT NULL DEFAULT 0")
                added_metrics = True
            if "line_count" not in cols:
                self._conn.execute("ALTER TABLE clips ADD COLUMN line_count INTEGER NOT NULL DEFAULT 0")
                added_metrics = True
            if added_metrics:
                self._conn.execute(
                    """
                    UPDATE clips
                    SET char_count = LENGTH(text_content),
                        line_count = LENGTH(TRIM(text_content, char(32, 9, 10, 13)))
                            - LENGTH(REPLACE(TRIM(text_content, char(32, 9, 10, 13)), char(10), '')) + 1
                    WHERE kind = 'text' AND text_content IS NOT NULL AND char_count = 0
                    """
                )
            self._conn.commit()
            self._conn.execute("PRAGMA shrink_memory;")

    def shrink_memory(self) -> None:
        """Release unused SQLite page-cache memory back to the OS allocator."""
        with self._lock:
            try:
                self._conn.execute("PRAGMA shrink_memory;")
            except sqlite3.Error:
                pass

    def close(self) -> None:
        with self._lock:
            try:
                self._conn.execute("PRAGMA shrink_memory;")
            except sqlite3.Error:
                pass
            self._conn.close()

    @staticmethod
    def _row_to_item(row: sqlite3.Row) -> ClipItem:
        keys = row.keys()
        return ClipItem(
            id=int(row["id"]),
            kind=str(row["kind"]),
            subtype=str(row["subtype"]),
            content_hash=str(row["content_hash"]),
            text_content=row["text_content"],
            preview_text=str(row["preview_text"]),
            image_path=row["image_path"],
            thumb_path=row["thumb_path"],
            image_width=int(row["image_width"]),
            image_height=int(row["image_height"]),
            byte_size=int(row["byte_size"]),
            created_at=float(row["created_at"]),
            updated_at=float(row["updated_at"]),
            pinned=bool(row["pinned"]),
            pinned_at=float(row["pinned_at"]) if row["pinned_at"] is not None else None,
            copy_count=int(row["copy_count"]),
            original_text=row["original_text"],
            trackers_removed=int(row["trackers_removed"] or 0),
            char_count=int(row["char_count"] or 0) if "char_count" in keys else 0,
            line_count=int(row["line_count"] or 0) if "line_count" in keys else 0,
        )

    @staticmethod
    def _safe_child(folder: Path, name: str | None) -> Path | None:
        """Join a stored file name onto `folder`, refusing anything that escapes it."""
        if not name:
            return None
        base = Path(name).name
        if not base or base in (".", "..") or base != name or "/" in name or "\\" in name:
            return None
        target = folder / base
        if target.is_symlink():
            return None
        return target

    def resolve_image_path(self, item: ClipItem) -> Path | None:
        return self._safe_child(self.img_dir, item.image_path)

    def resolve_thumb_path(self, item: ClipItem) -> Path | None:
        return self._safe_child(self.thumb_dir, item.thumb_path)

    def _bump_counter(self, key: str, amount: int) -> None:
        if amount <= 0:
            return
        self._conn.execute(
            "INSERT INTO meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = value + excluded.value",
            (key, int(amount)),
        )

    def add_text(
        self,
        text: str,
        max_items: int = 250,
        now: float | None = None,
        *,
        original_text: str | None = None,
        trackers_removed: int = 0,
    ) -> ClipItem | None:
        """Insert or bump a text clipboard entry.

        `original_text` / `trackers_removed` record a cleaned link: `text` is the
        clean form (so the same video shared twice with different share IDs is one
        entry), and the original stays available for "copy original".
        """
        if not text or text.isspace():
            return None
        # Strip embedded NUL bytes that break C/X11/D-Bus string APIs while keeping valid Unicode intact.
        if "\x00" in text:
            text = text.replace("\x00", "")
            if not text or text.isspace():
                return None

        ts = now if now is not None else time.time()
        encoded = text.encode("utf-8", errors="replace")
        byte_len = len(encoded)
        content_hash = hashlib.sha256(b"text:" + encoded).hexdigest()
        del encoded  # release multi-MB UTF-8 buffer immediately
        subtype = classify_text(text)
        preview = make_text_preview(text)
        chars, lines = text_metrics(text)

        with self._lock:
            existing = self._conn.execute(
                "SELECT id FROM clips WHERE content_hash = ?",
                (content_hash,),
            ).fetchone()
            self._bump_counter("trackers_removed", trackers_removed)
            if existing:
                clip_id = int(existing["id"])
                if original_text:
                    self._conn.execute(
                        """
                        UPDATE clips
                        SET updated_at = ?, copy_count = copy_count + 1, original_text = ?, trackers_removed = ?,
                            char_count = ?, line_count = ?
                        WHERE id = ?
                        """,
                        (ts, original_text, int(trackers_removed), chars, lines, clip_id),
                    )
                else:
                    self._conn.execute(
                        "UPDATE clips SET updated_at = ?, copy_count = copy_count + 1, char_count = ?, line_count = ? WHERE id = ?",
                        (ts, chars, lines, clip_id),
                    )
                self._conn.commit()
                return self.get_summary_item(clip_id) if byte_len > 65_536 else self.get_item(clip_id)

            cur = self._conn.execute(
                """
                INSERT INTO clips (
                    kind, subtype, content_hash, text_content, preview_text,
                    image_path, thumb_path, image_width, image_height,
                    byte_size, created_at, updated_at, pinned, pinned_at, copy_count,
                    original_text, trackers_removed, char_count, line_count
                ) VALUES (?, ?, ?, ?, ?, NULL, NULL, 0, 0, ?, ?, ?, 0, NULL, 1, ?, ?, ?, ?)
                """,
                (
                    "text",
                    subtype,
                    content_hash,
                    text,
                    preview,
                    byte_len,
                    ts,
                    ts,
                    original_text,
                    int(trackers_removed),
                    chars,
                    lines,
                ),
            )
            self._conn.commit()
            clip_id = int(cur.lastrowid)
            self.prune(max_items)
            if byte_len > 65_536:
                self._conn.execute("PRAGMA shrink_memory;")
                return self.get_summary_item(clip_id)
            return self.get_item(clip_id)

    def add_image(
        self,
        png_bytes: bytes,
        width: int,
        height: int,
        thumb_bytes: bytes | Callable[[], bytes] | None = None,
        max_items: int = 250,
        now: float | None = None,
    ) -> ClipItem | None:
        """Insert or bump an image clipboard entry (stored as 0600 PNG on disk)."""
        if not png_bytes or width <= 0 or height <= 0:
            return None
        ts = now if now is not None else time.time()
        content_hash = hashlib.sha256(b"image:" + png_bytes).hexdigest()
        default_img_name = f"{content_hash[:24]}.png"
        default_thumb_name = f"{content_hash[:24]}_thumb.png"

        with self._lock:
            existing = self._conn.execute(
                "SELECT id, image_path, thumb_path FROM clips WHERE content_hash = ?",
                (content_hash,),
            ).fetchone()
            if existing:
                clip_id = int(existing["id"])
                img_file = self._safe_child(self.img_dir, existing["image_path"]) or (self.img_dir / default_img_name)
                if not img_file.exists():
                    _write_private_bytes(img_file, png_bytes)
                if thumb_bytes is not None:
                    t_file = self._safe_child(self.thumb_dir, existing["thumb_path"]) or (
                        self.thumb_dir / default_thumb_name
                    )
                    if not t_file.exists():
                        raw_thumb = thumb_bytes() if callable(thumb_bytes) else thumb_bytes
                        if raw_thumb:
                            _write_private_bytes(t_file, raw_thumb)

                self._conn.execute(
                    """
                    UPDATE clips
                    SET updated_at = ?, copy_count = copy_count + 1, image_path = ?
                    WHERE id = ?
                    """,
                    (ts, img_file.name, clip_id),
                )
                self._conn.commit()
                return self.get_item(clip_id)

            raw_thumb = thumb_bytes() if callable(thumb_bytes) else thumb_bytes
            img_name = default_img_name
            thumb_name = default_thumb_name if raw_thumb else None
            _write_private_bytes(self.img_dir / img_name, png_bytes)
            if raw_thumb and thumb_name:
                _write_private_bytes(self.thumb_dir / thumb_name, raw_thumb)

            preview = f"{width}×{height} PNG"
            cur = self._conn.execute(
                """
                INSERT INTO clips (
                    kind, subtype, content_hash, text_content, preview_text,
                    image_path, thumb_path, image_width, image_height,
                    byte_size, created_at, updated_at, pinned, pinned_at, copy_count
                ) VALUES (?, ?, ?, NULL, ?, ?, ?, ?, ?, ?, ?, ?, 0, NULL, 1)
                """,
                (
                    "image",
                    "image",
                    content_hash,
                    preview,
                    img_name,
                    thumb_name,
                    int(width),
                    int(height),
                    len(png_bytes),
                    ts,
                    ts,
                ),
            )
            self._conn.commit()
            clip_id = int(cur.lastrowid)
            self.prune(max_items)
            return self.get_item(clip_id)

    def get_summary_item(self, clip_id: int) -> ClipItem | None:
        with self._lock:
            row = self._conn.execute(
                f"""
                SELECT id, kind, subtype, content_hash,
                       {_SUMMARY_TEXT_SQL} AS text_content,
                       preview_text, image_path, thumb_path, image_width, image_height,
                       byte_size, created_at, updated_at, pinned, pinned_at, copy_count,
                       SUBSTR(original_text, 1, 256) AS original_text,
                       trackers_removed, char_count, line_count
                FROM clips WHERE id = ?
                """,
                (clip_id,),
            ).fetchone()
            return self._row_to_item(row) if row else None

    # ------------------------------------------------------------------ editing
    _EDIT_CONTENT_COLS = (
        "subtype",
        "content_hash",
        "text_content",
        "preview_text",
        "byte_size",
        "original_text",
        "trackers_removed",
        "char_count",
        "line_count",
    )
    _EDIT_MERGE_COLS = ("pinned", "pinned_at", "copy_count", "created_at")

    def edit_text(self, clip_id: int, new_text: str) -> TextEdit | None:
        """Replace a text clip's content in place; returns what changed (for Undo).

        The row keeps its id and its place in the list (``updated_at`` is untouched:
        editing is not copying). Hash, size, subtype, preview and metrics are
        recomputed. If the new text equals another entry, that entry is folded into
        this one (pinned if either was, copy counts summed) so history never holds
        duplicates. A cleaned link keeps the link exactly as copied
        (``original_text``) while it is still a link to the same site; otherwise that
        before/after pair no longer applies and is dropped.

        Returns None when nothing was saved: unknown/non-text item, blank text, or
        text identical to what is stored.
        """
        if "\x00" in new_text:
            new_text = new_text.replace("\x00", "")
        if not new_text or new_text.isspace():
            return None

        encoded = new_text.encode("utf-8", errors="replace")
        byte_len = len(encoded)
        content_hash = hashlib.sha256(b"text:" + encoded).hexdigest()
        del encoded
        subtype = classify_text(new_text)
        preview = make_text_preview(new_text)
        chars, lines = text_metrics(new_text)

        with self._lock:
            row = self._conn.execute(
                "SELECT * FROM clips WHERE id = ? AND kind = 'text'", (clip_id,)
            ).fetchone()
            if row is None or row["content_hash"] == content_hash:
                return None
            previous = {col: row[col] for col in (*self._EDIT_CONTENT_COLS, *self._EDIT_MERGE_COLS)}

            # The link as first copied stays meaningful (before/after view, "Copy original")
            # only while the edit is still a link to the same site — e.g. adding a timestamp.
            keep_original = (
                subtype == "url"
                and row["original_text"]
                and same_site(new_text.strip(), (row["text_content"] or "").strip())
            )
            pinned, pinned_at = int(row["pinned"]), row["pinned_at"]
            copy_count, created_at = int(row["copy_count"]), float(row["created_at"])

            merged: dict[str, object] | None = None
            dup = self._conn.execute(
                "SELECT * FROM clips WHERE content_hash = ? AND id != ?", (content_hash, clip_id)
            ).fetchone()
            if dup is not None:
                merged = {key: dup[key] for key in dup.keys()}
                if int(dup["pinned"]) and not pinned:
                    pinned, pinned_at = 1, dup["pinned_at"]
                copy_count += int(dup["copy_count"])
                created_at = min(created_at, float(dup["created_at"]))
                # Text hashes are namespaced ("text:"), so the duplicate is a text row: no files.
                self._conn.execute("DELETE FROM clips WHERE id = ?", (int(dup["id"]),))

            self._conn.execute(
                """
                UPDATE clips
                SET subtype = ?, content_hash = ?, text_content = ?, preview_text = ?, byte_size = ?,
                    original_text = ?, trackers_removed = ?, char_count = ?, line_count = ?,
                    pinned = ?, pinned_at = ?, copy_count = ?, created_at = ?
                WHERE id = ?
                """,
                (
                    subtype,
                    content_hash,
                    new_text,
                    preview,
                    byte_len,
                    row["original_text"] if keep_original else None,
                    int(row["trackers_removed"] or 0) if keep_original else 0,
                    chars,
                    lines,
                    pinned,
                    pinned_at,
                    copy_count,
                    created_at,
                    clip_id,
                ),
            )
            self._conn.commit()
            if byte_len > 65_536 or len(row["text_content"] or "") > 65_536:
                self._conn.execute("PRAGMA shrink_memory;")
            item = self.get_summary_item(clip_id)
        assert item is not None
        return TextEdit(clip_id=clip_id, item=item, previous=previous, merged=merged)

    def undo_edit(self, edit: TextEdit) -> ClipItem | None:
        """Put back exactly what `edit_text` replaced (and any entry it folded in)."""
        prev = edit.previous
        with self._lock:
            if self._conn.execute("SELECT 1 FROM clips WHERE id = ?", (edit.clip_id,)).fetchone() is None:
                return None  # deleted in the meantime: nothing to restore into
            # The old text may have been copied again since the edit, creating a new row
            # with the old hash; it is the same content, so it gives way to the restore.
            self._conn.execute(
                "DELETE FROM clips WHERE content_hash = ? AND id != ?", (prev["content_hash"], edit.clip_id)
            )
            cols = list(self._EDIT_CONTENT_COLS)
            if edit.merged is not None:
                cols += self._EDIT_MERGE_COLS
            self._conn.execute(
                f"UPDATE clips SET {', '.join(f'{c} = ?' for c in cols)} WHERE id = ?",
                (*(prev[c] for c in cols), edit.clip_id),
            )
            if edit.merged is not None:
                names = list(edit.merged)
                self._conn.execute(
                    f"INSERT OR IGNORE INTO clips ({', '.join(names)}) VALUES ({', '.join('?' * len(names))})",
                    tuple(edit.merged[n] for n in names),
                )
            self._conn.commit()
            return self.get_summary_item(edit.clip_id)

    def get_item(self, clip_id: int) -> ClipItem | None:
        with self._lock:
            row = self._conn.execute("SELECT * FROM clips WHERE id = ?", (clip_id,)).fetchone()
            return self._row_to_item(row) if row else None

    def list_items(
        self,
        *,
        search: str = "",
        kind_filter: str = "all",  # "all" | "pinned" | "text" | "image"
        limit: int = 300,
        offset: int = 0,
        exclude_ids: Iterable[int] = (),
        summary_only: bool = False,
    ) -> list[ClipItem]:
        """List clipboard entries with pinned items always anchored at top.

        When `summary_only=True` (used by UI lists & tray menus), multi-megabyte
        `text_content` columns are truncated in SQLite so RAM stays tiny regardless
        of how large stored texts are.
        """
        clauses: list[str] = []
        where_params: list[object] = []
        select_params: list[object] = []

        excluded = [int(i) for i in exclude_ids]
        if excluded:
            clauses.append(f"id NOT IN ({','.join('?' * len(excluded))})")
            where_params.extend(excluded)

        if kind_filter == "pinned":
            clauses.append("pinned = 1")
        elif kind_filter == "text":
            clauses.append("kind = 'text'")
        elif kind_filter == "image":
            clauses.append("kind = 'image'")

        query = search.strip()
        if query:
            # Escape LIKE wildcards so "50%" or "snake_case" match literally.
            escaped = query.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")
            like = f"%{escaped}%"
            clauses.append(
                "(text_content LIKE ? ESCAPE '\\' OR preview_text LIKE ? ESCAPE '\\' OR subtype = ?)"
            )
            where_params.extend([like, like, query.lower()])

        if summary_only:
            if query:
                text_expr = (
                    f"CASE WHEN text_content IS NULL THEN NULL "
                    f"WHEN LENGTH(text_content) <= {_SUMMARY_TEXT_CHARS} OR subtype = 'url' THEN {_SUMMARY_TEXT_SQL} "
                    f"ELSE SUBSTR(text_content, MAX(1, INSTR(LOWER(text_content), LOWER(?)) - 80), 400) END AS text_content"
                )
                select_params.append(query)
            else:
                text_expr = f"{_SUMMARY_TEXT_SQL} AS text_content"
            cols_sql = (
                f"id, kind, subtype, content_hash, {text_expr}, preview_text, "
                f"image_path, thumb_path, image_width, image_height, byte_size, "
                f"created_at, updated_at, pinned, pinned_at, copy_count, "
                f"SUBSTR(original_text, 1, 256) AS original_text, trackers_removed, char_count, line_count"
            )
        else:
            cols_sql = "*"

        where = f"WHERE {' AND '.join(clauses)}" if clauses else ""
        sql = f"""
            SELECT {cols_sql} FROM clips
            {where}
            ORDER BY pinned DESC, COALESCE(pinned_at, 0) DESC, updated_at DESC, id DESC
            LIMIT ? OFFSET ?
        """
        params = [*select_params, *where_params, int(limit), max(0, int(offset))]

        with self._lock:
            rows = self._conn.execute(sql, params).fetchall()
            return [self._row_to_item(r) for r in rows]

    def toggle_pin(self, clip_id: int, now: float | None = None) -> ClipItem | None:
        ts = now if now is not None else time.time()
        with self._lock:
            row = self._conn.execute("SELECT pinned FROM clips WHERE id = ?", (clip_id,)).fetchone()
            if not row:
                return None
            new_pinned = 0 if row["pinned"] else 1
            pinned_at = ts if new_pinned else None
            self._conn.execute(
                "UPDATE clips SET pinned = ?, pinned_at = ? WHERE id = ?",
                (new_pinned, pinned_at, clip_id),
            )
            self._conn.commit()
            return self.get_summary_item(clip_id)

    def touch_item(self, clip_id: int, now: float | None = None, *, reorder: bool = False) -> ClipItem | None:
        """Increment usage count when re-copied from ClipDeck.

        By default `reorder=False` preserves the item's timestamp and list position so
        browsing and copying previous items never causes the list to jump unexpectedly.
        """
        with self._lock:
            if reorder:
                ts = now if now is not None else time.time()
                self._conn.execute(
                    "UPDATE clips SET updated_at = ?, copy_count = copy_count + 1 WHERE id = ?",
                    (ts, clip_id),
                )
            else:
                self._conn.execute(
                    "UPDATE clips SET copy_count = copy_count + 1 WHERE id = ?",
                    (clip_id,),
                )
            self._conn.commit()
            return self.get_summary_item(clip_id)

    def _remove_files(self, rows: Iterable[sqlite3.Row]) -> None:
        for row in rows:
            for folder, name in ((self.img_dir, row["image_path"]), (self.thumb_dir, row["thumb_path"])):
                target = self._safe_child(folder, name)
                if target is None:
                    continue
                try:
                    target.unlink(missing_ok=True)
                except OSError:
                    pass

    def delete_item(self, clip_id: int) -> bool:
        with self._lock:
            rows = self._conn.execute(
                "SELECT image_path, thumb_path FROM clips WHERE id = ?",
                (clip_id,),
            ).fetchall()
            if not rows:
                return False
            self._conn.execute("DELETE FROM clips WHERE id = ?", (clip_id,))
            self._conn.commit()
            self._remove_files(rows)
            self._conn.execute("PRAGMA shrink_memory;")
            return True

    def clear_unpinned(self) -> int:
        with self._lock:
            rows = self._conn.execute(
                "SELECT image_path, thumb_path FROM clips WHERE pinned = 0"
            ).fetchall()
            cur = self._conn.execute("DELETE FROM clips WHERE pinned = 0")
            self._conn.commit()
            self._remove_files(rows)
            try:
                self._conn.execute("PRAGMA wal_checkpoint(PASSIVE);")
                self._conn.execute("PRAGMA shrink_memory;")
            except sqlite3.Error:
                pass
            return cur.rowcount

    def clear_all(self) -> int:
        with self._lock:
            rows = self._conn.execute("SELECT image_path, thumb_path FROM clips").fetchall()
            cur = self._conn.execute("DELETE FROM clips")
            self._conn.execute("DELETE FROM meta")
            self._conn.commit()
            self._remove_files(rows)
            try:
                self._conn.execute("VACUUM;")
                self._conn.execute("PRAGMA wal_checkpoint(TRUNCATE);")
                self._conn.execute("PRAGMA shrink_memory;")
            except sqlite3.Error:
                pass
            return cur.rowcount

    def prune(self, max_unpinned: int) -> int:
        """Keep at most `max_unpinned` unpinned items; pinned items are never pruned."""
        max_unpinned = max(1, int(max_unpinned))
        with self._lock:
            rows = self._conn.execute(
                """
                SELECT id, image_path, thumb_path FROM clips
                WHERE pinned = 0
                ORDER BY updated_at DESC, id DESC
                LIMIT -1 OFFSET ?
                """,
                (max_unpinned,),
            ).fetchall()
            if not rows:
                return 0
            ids = [(int(r["id"]),) for r in rows]
            self._conn.executemany("DELETE FROM clips WHERE id = ?", ids)
            self._conn.commit()
            self._remove_files(rows)
            try:
                self._conn.execute("PRAGMA shrink_memory;")
            except sqlite3.Error:
                pass
            return len(rows)

    def get_stats(self) -> StorageStats:
        with self._lock:
            row = self._conn.execute(
                """
                SELECT
                    COUNT(*) AS total,
                    SUM(CASE WHEN pinned = 1 THEN 1 ELSE 0 END) AS pinned,
                    SUM(CASE WHEN kind = 'text' THEN 1 ELSE 0 END) AS texts,
                    SUM(CASE WHEN kind = 'image' THEN 1 ELSE 0 END) AS images
                FROM clips
                """
            ).fetchone()

        disk = 0
        for p in (self.db_path, Path(f"{self.db_path}-wal"), Path(f"{self.db_path}-shm")):
            if p.exists():
                disk += p.stat().st_size
        for folder in (self.img_dir, self.thumb_dir):
            if folder.exists():
                for entry in os.scandir(folder):
                    if entry.is_file(follow_symlinks=False):
                        disk += entry.stat(follow_symlinks=False).st_size

        with self._lock:
            meta = self._conn.execute("SELECT value FROM meta WHERE key = 'trackers_removed'").fetchone()
        return StorageStats(
            trackers_removed_total=int(meta["value"]) if meta else 0,
            total_items=int(row["total"] or 0),
            pinned_items=int(row["pinned"] or 0),
            text_items=int(row["texts"] or 0),
            image_items=int(row["images"] or 0),
            disk_bytes=disk,
        )
