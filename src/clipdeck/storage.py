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
from typing import Iterable

from clipdeck.paths import database_path, images_dir, thumbnails_dir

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


def classify_text(text: str) -> str:
    """Classify plain text into a helpful UI subtype."""
    stripped = text.strip()
    if not stripped:
        return "text"
    if "\n" not in stripped:
        if _HEX_COLOR_RE.match(stripped):
            return "color"
        if _URL_RE.match(stripped):
            return "url"
        if _EMAIL_RE.match(stripped):
            return "email"
    if any(hint in stripped for hint in _CODE_HINTS):
        return "code"
    if ("\n" in stripped) and ("{" in stripped and "}" in stripped):
        return "code"
    return "text"


def make_text_preview(text: str, max_chars: int = 320, max_lines: int = 4) -> str:
    """Create a crisp preview snippet without leading empty lines."""
    lines = [line.rstrip() for line in text.replace("\r\n", "\n").replace("\r", "\n").split("\n")]
    non_empty = [ln for ln in lines if ln.strip()]
    if not non_empty:
        return text[:max_chars]
    joined = "\n".join(non_empty[:max_lines])
    if len(joined) > max_chars:
        return joined[: max_chars - 1].rstrip() + "…"
    if len(non_empty) > max_lines:
        return joined + "…"
    return joined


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
    """Thread-safe SQLite repository with SHA-256 deduplication & image cleanup."""

    def __init__(
        self,
        db_path: Path | None = None,
        img_dir: Path | None = None,
        thumb_dir: Path | None = None,
    ) -> None:
        self.db_path = db_path or database_path()
        self.img_dir = img_dir or images_dir()
        self.thumb_dir = thumb_dir or thumbnails_dir()
        self.db_path.parent.mkdir(parents=True, exist_ok=True)
        self.img_dir.mkdir(parents=True, exist_ok=True)
        self.thumb_dir.mkdir(parents=True, exist_ok=True)

        self._lock = threading.RLock()
        self._conn = sqlite3.connect(str(self.db_path), check_same_thread=False)
        self._conn.row_factory = sqlite3.Row
        self._init_schema()

    def _init_schema(self) -> None:
        with self._lock:
            self._conn.execute("PRAGMA journal_mode=WAL;")
            self._conn.execute("PRAGMA synchronous=NORMAL;")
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
            self._conn.commit()

    def close(self) -> None:
        with self._lock:
            self._conn.close()

    @staticmethod
    def _row_to_item(row: sqlite3.Row) -> ClipItem:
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
        )

    @staticmethod
    def _safe_child(folder: Path, name: str | None) -> Path | None:
        """Join a stored file name onto `folder`, refusing anything that escapes it."""
        if not name:
            return None
        base = Path(name).name
        if not base or base in (".", "..") or base != name:
            return None
        return folder / base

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
        if not text or not text.strip():
            return None
        ts = now if now is not None else time.time()
        encoded = text.encode("utf-8", errors="replace")
        content_hash = hashlib.sha256(b"text:" + encoded).hexdigest()
        subtype = classify_text(text)
        preview = make_text_preview(text)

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
                        SET updated_at = ?, copy_count = copy_count + 1, original_text = ?, trackers_removed = ?
                        WHERE id = ?
                        """,
                        (ts, original_text, int(trackers_removed), clip_id),
                    )
                else:
                    self._conn.execute(
                        "UPDATE clips SET updated_at = ?, copy_count = copy_count + 1 WHERE id = ?",
                        (ts, clip_id),
                    )
                self._conn.commit()
                return self.get_item(clip_id)

            cur = self._conn.execute(
                """
                INSERT INTO clips (
                    kind, subtype, content_hash, text_content, preview_text,
                    image_path, thumb_path, image_width, image_height,
                    byte_size, created_at, updated_at, pinned, pinned_at, copy_count,
                    original_text, trackers_removed
                ) VALUES (?, ?, ?, ?, ?, NULL, NULL, 0, 0, ?, ?, ?, 0, NULL, 1, ?, ?)
                """,
                ("text", subtype, content_hash, text, preview, len(encoded), ts, ts, original_text, int(trackers_removed)),
            )
            self._conn.commit()
            clip_id = int(cur.lastrowid)
            self.prune(max_items)
            return self.get_item(clip_id)

    def add_image(
        self,
        png_bytes: bytes,
        width: int,
        height: int,
        thumb_bytes: bytes | None = None,
        max_items: int = 250,
        now: float | None = None,
    ) -> ClipItem | None:
        """Insert or bump an image clipboard entry (stored as PNG on disk)."""
        if not png_bytes or width <= 0 or height <= 0:
            return None
        ts = now if now is not None else time.time()
        content_hash = hashlib.sha256(b"image:" + png_bytes).hexdigest()

        with self._lock:
            existing = self._conn.execute(
                "SELECT id, image_path, thumb_path FROM clips WHERE content_hash = ?",
                (content_hash,),
            ).fetchone()
            if existing:
                clip_id = int(existing["id"])
                # Ensure backing files still exist
                img_name = existing["image_path"] or f"{content_hash[:24]}.png"
                img_file = self.img_dir / img_name
                if not img_file.exists():
                    img_file.write_bytes(png_bytes)
                if thumb_bytes and existing["thumb_path"]:
                    t_file = self.thumb_dir / existing["thumb_path"]
                    if not t_file.exists():
                        t_file.write_bytes(thumb_bytes)

                self._conn.execute(
                    """
                    UPDATE clips
                    SET updated_at = ?, copy_count = copy_count + 1
                    WHERE id = ?
                    """,
                    (ts, clip_id),
                )
                self._conn.commit()
                return self.get_item(clip_id)

            img_name = f"{content_hash[:24]}.png"
            thumb_name = f"{content_hash[:24]}_thumb.png" if thumb_bytes else None
            (self.img_dir / img_name).write_bytes(png_bytes)
            if thumb_bytes and thumb_name:
                (self.thumb_dir / thumb_name).write_bytes(thumb_bytes)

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
    ) -> list[ClipItem]:
        """List clipboard entries with pinned items always anchored at top."""
        clauses: list[str] = []
        params: list[object] = []

        excluded = [int(i) for i in exclude_ids]
        if excluded:
            clauses.append(f"id NOT IN ({','.join('?' * len(excluded))})")
            params.extend(excluded)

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
            params.extend([like, like, query.lower()])

        where = f"WHERE {' AND '.join(clauses)}" if clauses else ""
        sql = f"""
            SELECT * FROM clips
            {where}
            ORDER BY pinned DESC, COALESCE(pinned_at, 0) DESC, updated_at DESC, id DESC
            LIMIT ? OFFSET ?
        """
        params.extend([int(limit), max(0, int(offset))])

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
            return self.get_item(clip_id)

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
            return self.get_item(clip_id)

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
            return True

    def clear_unpinned(self) -> int:
        with self._lock:
            rows = self._conn.execute(
                "SELECT image_path, thumb_path FROM clips WHERE pinned = 0"
            ).fetchall()
            cur = self._conn.execute("DELETE FROM clips WHERE pinned = 0")
            self._conn.commit()
            self._remove_files(rows)
            return cur.rowcount

    def clear_all(self) -> int:
        with self._lock:
            rows = self._conn.execute("SELECT image_path, thumb_path FROM clips").fetchall()
            cur = self._conn.execute("DELETE FROM clips")
            self._conn.execute("DELETE FROM meta")
            self._conn.commit()
            self._remove_files(rows)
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
        for p in (self.db_path, self.db_path.with_suffix(".db-wal"), self.db_path.with_suffix(".db-shm")):
            if p.exists():
                disk += p.stat().st_size
        for folder in (self.img_dir, self.thumb_dir):
            if folder.exists():
                for entry in os.scandir(folder):
                    if entry.is_file():
                        disk += entry.stat().st_size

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
