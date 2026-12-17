//! SQLite WAL clipboard history repository — 100% schema-compatible with ClipDeck v1.2 `history.db`.
//!
//! Security & low-memory guarantees:
//! - `PRAGMA secure_delete=ON` overwrites deleted secrets on disk.
//! - `PRAGMA cache_size=-512` caps SQLite page cache to 512 KB.
//! - Owner-only `0600` permissions enforced on DB, WAL, SHM, images, and thumbnails.
//! - Safe basename resolution prevents path traversal or symlink escapes.
//! - Summary queries truncate large payloads inside SQLite so RAM stays tiny.

use rusqlite::{params, Connection, OptionalExtension, Row};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::linkclean::same_site;
use crate::paths::{
    database_path, enforce_private_file, ensure_private_dir, images_dir, safe_child,
    thumbnails_dir, write_private_bytes,
};

const SUMMARY_TEXT_CHARS: usize = 1024;
const SUMMARY_URL_CHARS: usize = 8192;
const CLASSIFY_SAMPLE_CHARS: usize = 16_384;

/// Zero-regex, linear-time code detector that avoids matching ordinary English prose
/// such as "Hello from Lenovo", "Let me know", or "Return the package".
fn looks_like_code(sample: &str) -> bool {
    const UNCONDITIONAL: [&str; 4] = ["#!/", "<?php", "SELECT ", "fn "];
    if UNCONDITIONAL.iter().any(|h| sample.contains(h)) {
        return true;
    }
    if sample.contains('\n') && sample.contains('{') && sample.contains('}') {
        return true;
    }
    for raw_line in sample.lines() {
        let line = raw_line.trim_start();
        if line.is_empty() {
            continue;
        }
        // Python `from pkg import ...`
        if line.starts_with("from ") && line.contains(" import ") {
            return true;
        }
        // Line-leading shell / language declarations
        if line.starts_with("def ")
            || line.starts_with("import ")
            || line.starts_with("sudo ")
            || line.starts_with("git ")
            || line.starts_with("docker ")
            || line.starts_with("pub fn ")
            || line.starts_with("async fn ")
            || line.starts_with("struct ")
            || line.starts_with("impl ")
        {
            return true;
        }
        // JS/TS/Rust/Java/Go/C++ keywords requiring syntax punctuation so English sentences don't match
        if (line.starts_with("const ") || line.starts_with("let ")) && (line.contains('=') || line.contains(':')) {
            return true;
        }
        if line.starts_with("function ") && line.contains('(') {
            return true;
        }
        if line.starts_with("class ") && (line.contains('{') || line.contains(':') || line.contains('(')) {
            return true;
        }
        if line.starts_with("package ") && !line.contains(' ') {
            return false;
        }
        if line.starts_with("package ") && (line.ends_with(';') || line.split_whitespace().count() == 2) {
            return true;
        }
        if line.starts_with("return ")
            && (line.ends_with(';') || line.contains('(') || line.contains('{') || line.contains("=>"))
        {
            return true;
        }
    }
    false
}

pub fn unix_now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub fn sha256_hex(prefix: &[u8], payload: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(prefix);
    h.update(payload);
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn text_metrics(text: &str) -> (usize, usize) {
    if text.is_empty() {
        return (0, 0);
    }
    let char_count = text.chars().count();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return (char_count, 1);
    }
    let lf = trimmed.as_bytes().iter().filter(|&&b| b == b'\n').count();
    if lf > 0 {
        return (char_count, lf + 1);
    }
    let cr = trimmed.as_bytes().iter().filter(|&&b| b == b'\r').count();
    (char_count, cr + 1)
}

fn is_hex_color(s: &str) -> bool {
    let Some(hex) = s.strip_prefix('#') else { return false };
    matches!(hex.len(), 3 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_simple_url(s: &str) -> bool {
    if s.len() > 8192 || s.chars().any(char::is_whitespace) {
        return false;
    }
    let low = s.get(..8).unwrap_or(s).to_ascii_lowercase();
    (low.starts_with("http://") || low.starts_with("https://") || low.starts_with("ftp://"))
        && s.len() > 8
}

fn is_simple_email(s: &str) -> bool {
    if s.len() > 320 || s.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = s.split_once('@') else { return false };
    if local.is_empty() || domain.is_empty() || domain.contains('@') {
        return false;
    }
    let Some((_, tld)) = domain.rsplit_once('.') else { return false };
    tld.len() >= 2
        && tld.bytes().all(|b| b.is_ascii_alphabetic())
        && local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-'))
        && domain
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
}

pub fn classify_text(text: &str) -> &'static str {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return "text";
    }
    let sample = if trimmed.len() <= CLASSIFY_SAMPLE_CHARS {
        trimmed
    } else {
        let mut end = CLASSIFY_SAMPLE_CHARS;
        while end > 0 && !trimmed.is_char_boundary(end) {
            end -= 1;
        }
        &trimmed[..end]
    };

    if trimmed.len() <= CLASSIFY_SAMPLE_CHARS && !trimmed.contains('\n') && !trimmed.contains('\r') {
        if is_hex_color(trimmed) {
            return "color";
        }
        if is_simple_url(trimmed) {
            return "url";
        }
        if is_simple_email(trimmed) {
            return "email";
        }
    }
    if looks_like_code(sample) {
        return "code";
    }
    "text"
}

pub fn make_text_preview(text: &str, max_chars: usize, max_lines: usize) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return text.chars().take(max_chars).collect();
    }
    let window_bytes = (max_chars * 16).max(4096).min(trimmed.len());
    let mut end = window_bytes;
    while end < trimmed.len() && !trimmed.is_char_boundary(end) {
        end += 1;
    }
    let sample = &trimmed[..end];
    let has_trailing = end < trimmed.len();

    let mut non_empty: Vec<&str> = Vec::new();
    for line in sample.lines() {
        let r = line.trim_end();
        if !r.trim().is_empty() {
            non_empty.push(r);
            if non_empty.len() > max_lines {
                break;
            }
        }
    }
    if non_empty.is_empty() {
        return trimmed.chars().take(max_chars).collect();
    }
    let truncated_lines = non_empty.len() > max_lines;
    let joined = non_empty[..non_empty.len().min(max_lines)].join("\n");
    if joined.chars().count() > max_chars {
        let head: String = joined.chars().take(max_chars.saturating_sub(1)).collect();
        return format!("{}…", head.trim_end());
    }
    if truncated_lines || has_trailing {
        format!("{joined}…")
    } else {
        joined
    }
}

#[derive(Debug, Clone)]
pub struct ClipItem {
    pub id: i64,
    pub kind: String,
    pub subtype: String,
    pub content_hash: String,
    pub text_content: Option<String>,
    pub preview_text: String,
    pub image_path: Option<String>,
    pub thumb_path: Option<String>,
    pub image_width: i32,
    pub image_height: i32,
    pub byte_size: usize,
    pub created_at: f64,
    pub updated_at: f64,
    pub pinned: bool,
    pub pinned_at: Option<f64>,
    pub copy_count: i64,
    pub original_text: Option<String>,
    pub trackers_removed: i64,
    pub char_count: usize,
    pub line_count: usize,
}

#[derive(Debug, Clone)]
pub struct TextEditUndo {
    pub clip_id: i64,
    pub prev_item: ClipItem,
    pub merged_item: Option<ClipItem>,
}

#[derive(Debug, Clone, Default)]
pub struct StorageStats {
    pub total_items: usize,
    pub pinned_items: usize,
    pub text_items: usize,
    pub image_items: usize,
    pub disk_bytes: usize,
    pub trackers_removed_total: i64,
}

pub struct ClipStorage {
    conn: Connection,
    pub db_path: PathBuf,
    pub img_dir: PathBuf,
    pub thumb_dir: PathBuf,
}

impl ClipStorage {
    pub fn open_default() -> rusqlite::Result<Self> {
        let db = database_path().map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let img = images_dir().map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let thumb = thumbnails_dir().map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        Self::open(db, img, thumb)
    }

    pub fn open(db_path: PathBuf, img_dir: PathBuf, thumb_dir: PathBuf) -> rusqlite::Result<Self> {
        if let Some(p) = db_path.parent() {
            let _ = ensure_private_dir(p);
        }
        let _ = ensure_private_dir(&img_dir);
        let _ = ensure_private_dir(&thumb_dir);

        #[cfg(unix)]
        let old_umask = unsafe { libc::umask(0o077) };
        let conn = Connection::open(&db_path);
        #[cfg(unix)]
        unsafe { libc::umask(old_umask) };
        let conn = conn?;

        let mut storage = Self {
            conn,
            db_path,
            img_dir,
            thumb_dir,
        };
        storage.init_schema()?;
        storage.enforce_db_permissions();
        Ok(storage)
    }

    fn enforce_db_permissions(&self) {
        let base = self.db_path.to_string_lossy();
        for suffix in ["", "-wal", "-shm"] {
            let p = PathBuf::from(format!("{base}{suffix}"));
            if p.exists() {
                let _ = enforce_private_file(&p);
            }
        }
    }

    fn init_schema(&mut self) -> rusqlite::Result<()> {
        self.conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA secure_delete=ON;
             PRAGMA cache_size=-512;
             PRAGMA temp_store=FILE;
             PRAGMA mmap_size=0;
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
             CREATE INDEX IF NOT EXISTS idx_clips_order
                 ON clips (pinned DESC, pinned_at DESC, updated_at DESC);
             CREATE INDEX IF NOT EXISTS idx_clips_kind ON clips (kind);
             CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value INTEGER NOT NULL DEFAULT 0);",
        )?;

        let mut stmt = self.conn.prepare("PRAGMA table_info(clips)")?;
        let cols: HashSet<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);

        if !cols.contains("original_text") {
            self.conn.execute("ALTER TABLE clips ADD COLUMN original_text TEXT", [])?;
        }
        if !cols.contains("trackers_removed") {
            self.conn.execute("ALTER TABLE clips ADD COLUMN trackers_removed INTEGER NOT NULL DEFAULT 0", [])?;
        }
        let mut added_metrics = false;
        if !cols.contains("char_count") {
            self.conn.execute("ALTER TABLE clips ADD COLUMN char_count INTEGER NOT NULL DEFAULT 0", [])?;
            added_metrics = true;
        }
        if !cols.contains("line_count") {
            self.conn.execute("ALTER TABLE clips ADD COLUMN line_count INTEGER NOT NULL DEFAULT 0", [])?;
            added_metrics = true;
        }
        if added_metrics {
            self.conn.execute(
                "UPDATE clips
                 SET char_count = LENGTH(text_content),
                     line_count = LENGTH(TRIM(text_content, char(32, 9, 10, 13)))
                         - LENGTH(REPLACE(TRIM(text_content, char(32, 9, 10, 13)), char(10), '')) + 1
                 WHERE kind = 'text' AND text_content IS NOT NULL AND char_count = 0",
                [],
            )?;
        }
        let _ = self.conn.execute_batch("PRAGMA shrink_memory;");
        Ok(())
    }

    pub fn shrink_memory(&self) {
        let _ = self.conn.execute_batch("PRAGMA shrink_memory;");
    }

    pub fn resolve_image_path(&self, item: &ClipItem) -> Option<PathBuf> {
        item.image_path.as_deref().and_then(|n| safe_child(&self.img_dir, n))
    }

    pub fn resolve_thumb_path(&self, item: &ClipItem) -> Option<PathBuf> {
        item.thumb_path.as_deref().and_then(|n| safe_child(&self.thumb_dir, n))
    }

    fn row_to_item(r: &Row<'_>) -> rusqlite::Result<ClipItem> {
        Ok(ClipItem {
            id: r.get("id")?,
            kind: r.get("kind")?,
            subtype: r.get("subtype")?,
            content_hash: r.get("content_hash")?,
            text_content: r.get("text_content")?,
            preview_text: r.get("preview_text")?,
            image_path: r.get("image_path")?,
            thumb_path: r.get("thumb_path")?,
            image_width: r.get("image_width")?,
            image_height: r.get("image_height")?,
            byte_size: r.get::<_, i64>("byte_size")?.max(0) as usize,
            created_at: r.get("created_at")?,
            updated_at: r.get("updated_at")?,
            pinned: r.get::<_, i64>("pinned")? != 0,
            pinned_at: r.get("pinned_at")?,
            copy_count: r.get("copy_count")?,
            original_text: r.get("original_text")?,
            trackers_removed: r.get::<_, Option<i64>>("trackers_removed")?.unwrap_or(0),
            char_count: r.get::<_, Option<i64>>("char_count")?.unwrap_or(0).max(0) as usize,
            line_count: r.get::<_, Option<i64>>("line_count")?.unwrap_or(0).max(0) as usize,
        })
    }

    fn bump_counter(&self, key: &str, amount: i64) -> rusqlite::Result<()> {
        if amount <= 0 {
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = value + excluded.value",
            params![key, amount],
        )?;
        Ok(())
    }

    pub fn add_text(
        &self,
        raw_text: &str,
        max_items: usize,
        now: Option<f64>,
        original_text: Option<&str>,
        trackers_removed: i64,
    ) -> rusqlite::Result<Option<ClipItem>> {
        let cleaned_owned;
        let text = if raw_text.contains('\0') {
            cleaned_owned = raw_text.replace('\0', "");
            cleaned_owned.as_str()
        } else {
            raw_text
        };
        if text.trim().is_empty() {
            return Ok(None);
        }

        let ts = now.unwrap_or_else(unix_now);
        let byte_len = text.len();
        let content_hash = sha256_hex(b"text:", text.as_bytes());
        let subtype = classify_text(text);
        let preview = make_text_preview(text, 320, 4);
        let (chars, lines) = text_metrics(text);

        let existing: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM clips WHERE content_hash = ?1",
                params![content_hash],
                |r| r.get(0),
            )
            .optional()?;
        self.bump_counter("trackers_removed", trackers_removed)?;

        if let Some(clip_id) = existing {
            if let Some(orig) = original_text {
                self.conn.execute(
                    "UPDATE clips
                     SET updated_at = ?1, copy_count = copy_count + 1, original_text = ?2,
                         trackers_removed = ?3, char_count = ?4, line_count = ?5
                     WHERE id = ?6",
                    params![ts, orig, trackers_removed, chars as i64, lines as i64, clip_id],
                )?;
            } else {
                self.conn.execute(
                    "UPDATE clips SET updated_at = ?1, copy_count = copy_count + 1,
                     char_count = ?2, line_count = ?3 WHERE id = ?4",
                    params![ts, chars as i64, lines as i64, clip_id],
                )?;
            }
            return if byte_len > 65_536 {
                self.get_summary_item(clip_id)
            } else {
                self.get_item(clip_id)
            };
        }

        self.conn.execute(
            "INSERT INTO clips (
                kind, subtype, content_hash, text_content, preview_text,
                image_path, thumb_path, image_width, image_height,
                byte_size, created_at, updated_at, pinned, pinned_at, copy_count,
                original_text, trackers_removed, char_count, line_count
             ) VALUES ('text', ?1, ?2, ?3, ?4, NULL, NULL, 0, 0, ?5, ?6, ?6, 0, NULL, 1, ?7, ?8, ?9, ?10)",
            params![
                subtype,
                content_hash,
                text,
                preview,
                byte_len as i64,
                ts,
                original_text,
                trackers_removed,
                chars as i64,
                lines as i64
            ],
        )?;
        let clip_id = self.conn.last_insert_rowid();
        self.prune(max_items)?;
        if byte_len > 65_536 {
            self.shrink_memory();
            self.get_summary_item(clip_id)
        } else {
            self.get_item(clip_id)
        }
    }

    pub fn add_image(
        &self,
        png_bytes: &[u8],
        width: u32,
        height: u32,
        thumb_bytes: Option<(&[u8], &str)>, // (bytes, ext e.g. "qoi" or "png")
        max_items: usize,
        now: Option<f64>,
    ) -> rusqlite::Result<Option<ClipItem>> {
        if png_bytes.is_empty() || width == 0 || height == 0 {
            return Ok(None);
        }
        let ts = now.unwrap_or_else(unix_now);
        let content_hash = sha256_hex(b"image:", png_bytes);
        let default_img = format!("{}.png", &content_hash[..24]);
        let default_thumb = thumb_bytes.map(|(_, ext)| format!("{}_thumb.{ext}", &content_hash[..24]));

        let existing: Option<(i64, Option<String>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT id, image_path, thumb_path FROM clips WHERE content_hash = ?1",
                params![content_hash],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;

        if let Some((clip_id, img_p, thumb_p)) = existing {
            let img_file = img_p
                .as_deref()
                .and_then(|n| safe_child(&self.img_dir, n))
                .unwrap_or_else(|| self.img_dir.join(&default_img));
            if !img_file.exists() {
                let _ = write_private_bytes(&img_file, png_bytes);
            }
            if let (Some((tb, _)), Some(def_t)) = (thumb_bytes, &default_thumb) {
                let t_file = thumb_p
                    .as_deref()
                    .and_then(|n| safe_child(&self.thumb_dir, n))
                    .unwrap_or_else(|| self.thumb_dir.join(def_t));
                if !t_file.exists() {
                    let _ = write_private_bytes(&t_file, tb);
                }
            }
            let img_name = img_file.file_name().unwrap_or_default().to_string_lossy().to_string();
            self.conn.execute(
                "UPDATE clips SET updated_at = ?1, copy_count = copy_count + 1, image_path = ?2 WHERE id = ?3",
                params![ts, img_name, clip_id],
            )?;
            return self.get_item(clip_id);
        }

        let _ = write_private_bytes(&self.img_dir.join(&default_img), png_bytes);
        if let (Some((tb, _)), Some(tn)) = (thumb_bytes, &default_thumb) {
            let _ = write_private_bytes(&self.thumb_dir.join(tn), tb);
        }

        let preview = format!("{width}×{height} PNG");
        self.conn.execute(
            "INSERT INTO clips (
                kind, subtype, content_hash, text_content, preview_text,
                image_path, thumb_path, image_width, image_height,
                byte_size, created_at, updated_at, pinned, pinned_at, copy_count
             ) VALUES ('image', 'image', ?1, NULL, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, 0, NULL, 1)",
            params![
                content_hash,
                preview,
                default_img,
                default_thumb,
                width as i32,
                height as i32,
                png_bytes.len() as i64,
                ts
            ],
        )?;
        let clip_id = self.conn.last_insert_rowid();
        self.prune(max_items)?;
        self.get_item(clip_id)
    }

    pub fn get_item(&self, clip_id: i64) -> rusqlite::Result<Option<ClipItem>> {
        self.conn
            .query_row("SELECT * FROM clips WHERE id = ?1", params![clip_id], Self::row_to_item)
            .optional()
    }

    pub fn get_summary_item(&self, clip_id: i64) -> rusqlite::Result<Option<ClipItem>> {
        let sql = format!(
            "SELECT id, kind, subtype, content_hash,
                    CASE WHEN subtype = 'url' THEN SUBSTR(text_content, 1, {SUMMARY_URL_CHARS})
                         ELSE SUBSTR(text_content, 1, {SUMMARY_TEXT_CHARS}) END AS text_content,
                    preview_text, image_path, thumb_path, image_width, image_height,
                    byte_size, created_at, updated_at, pinned, pinned_at, copy_count,
                    SUBSTR(original_text, 1, 256) AS original_text,
                    trackers_removed, char_count, line_count
             FROM clips WHERE id = ?1"
        );
        self.conn.query_row(&sql, params![clip_id], Self::row_to_item).optional()
    }

    /// Load summary items ordered identically to ClipDeck v1.2 (pinned first, then newest).
    pub fn list_summaries(&self, limit: usize) -> rusqlite::Result<Vec<ClipItem>> {
        let sql = format!(
            "SELECT id, kind, subtype, content_hash,
                    CASE WHEN subtype = 'url' THEN SUBSTR(text_content, 1, {SUMMARY_URL_CHARS})
                         ELSE SUBSTR(text_content, 1, {SUMMARY_TEXT_CHARS}) END AS text_content,
                    preview_text, image_path, thumb_path, image_width, image_height,
                    byte_size, created_at, updated_at, pinned, pinned_at, copy_count,
                    SUBSTR(original_text, 1, 256) AS original_text,
                    trackers_removed, char_count, line_count
             FROM clips
             ORDER BY pinned DESC, COALESCE(pinned_at, 0) DESC, updated_at DESC, id DESC
             LIMIT ?1"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![limit as i64], Self::row_to_item)?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn toggle_pin(&self, clip_id: i64, now: Option<f64>) -> rusqlite::Result<Option<ClipItem>> {
        let cur: Option<i64> = self
            .conn
            .query_row("SELECT pinned FROM clips WHERE id = ?1", params![clip_id], |r| r.get(0))
            .optional()?;
        let Some(p) = cur else { return Ok(None) };
        let new_p = if p != 0 { 0i64 } else { 1i64 };
        let pinned_at = if new_p != 0 { Some(now.unwrap_or_else(unix_now)) } else { None };
        self.conn.execute(
            "UPDATE clips SET pinned = ?1, pinned_at = ?2 WHERE id = ?3",
            params![new_p, pinned_at, clip_id],
        )?;
        self.get_summary_item(clip_id)
    }

    pub fn touch_item(&self, clip_id: i64, reorder: bool, now: Option<f64>) -> rusqlite::Result<()> {
        if reorder {
            let ts = now.unwrap_or_else(unix_now);
            self.conn.execute(
                "UPDATE clips SET updated_at = ?1, copy_count = copy_count + 1 WHERE id = ?2",
                params![ts, clip_id],
            )?;
        } else {
            self.conn.execute(
                "UPDATE clips SET copy_count = copy_count + 1 WHERE id = ?1",
                params![clip_id],
            )?;
        }
        Ok(())
    }

    /// Edit text in place, keeping list order and folding duplicates (100% parity with `edit_text`).
    pub fn edit_text(&self, clip_id: i64, raw_text: &str) -> rusqlite::Result<Option<TextEditUndo>> {
        let cleaned = raw_text.replace('\0', "");
        if cleaned.trim().is_empty() {
            return Ok(None);
        }
        let Some(prev) = self.get_item(clip_id)? else { return Ok(None) };
        if prev.kind != "text" {
            return Ok(None);
        }
        let new_hash = sha256_hex(b"text:", cleaned.as_bytes());
        if prev.content_hash == new_hash {
            return Ok(None);
        }

        let subtype = classify_text(&cleaned);
        let preview = make_text_preview(&cleaned, 320, 4);
        let (chars, lines) = text_metrics(&cleaned);
        let keep_orig = subtype == "url"
            && prev.original_text.is_some()
            && same_site(cleaned.trim(), prev.text_content.as_deref().unwrap_or("").trim());

        let mut pinned = prev.pinned;
        let mut pinned_at = prev.pinned_at;
        let mut copy_count = prev.copy_count;
        let mut created_at = prev.created_at;

        let merged: Option<ClipItem> = self
            .conn
            .query_row(
                "SELECT * FROM clips WHERE content_hash = ?1 AND id != ?2",
                params![new_hash, clip_id],
                Self::row_to_item,
            )
            .optional()?;
        if let Some(ref dup) = merged {
            if dup.pinned && !pinned {
                pinned = true;
                pinned_at = dup.pinned_at;
            }
            copy_count += dup.copy_count;
            created_at = created_at.min(dup.created_at);
            self.conn.execute("DELETE FROM clips WHERE id = ?1", params![dup.id])?;
        }

        self.conn.execute(
            "UPDATE clips
             SET subtype = ?1, content_hash = ?2, text_content = ?3, preview_text = ?4,
                 byte_size = ?5, original_text = ?6, trackers_removed = ?7,
                 char_count = ?8, line_count = ?9, pinned = ?10, pinned_at = ?11,
                 copy_count = ?12, created_at = ?13
             WHERE id = ?14",
            params![
                subtype,
                new_hash,
                cleaned,
                preview,
                cleaned.len() as i64,
                if keep_orig { prev.original_text.as_deref() } else { None },
                if keep_orig { prev.trackers_removed } else { 0 },
                chars as i64,
                lines as i64,
                if pinned { 1i64 } else { 0i64 },
                pinned_at,
                copy_count,
                created_at,
                clip_id
            ],
        )?;
        Ok(Some(TextEditUndo {
            clip_id,
            prev_item: prev,
            merged_item: merged,
        }))
    }

    pub fn undo_edit(&self, undo: &TextEditUndo) -> rusqlite::Result<bool> {
        let exists: Option<i64> = self
            .conn
            .query_row("SELECT 1 FROM clips WHERE id = ?1", params![undo.clip_id], |r| r.get(0))
            .optional()?;
        if exists.is_none() {
            return Ok(false);
        }
        let p = &undo.prev_item;
        self.conn.execute(
            "DELETE FROM clips WHERE content_hash = ?1 AND id != ?2",
            params![p.content_hash, undo.clip_id],
        )?;
        self.conn.execute(
            "UPDATE clips
             SET subtype = ?1, content_hash = ?2, text_content = ?3, preview_text = ?4,
                 byte_size = ?5, original_text = ?6, trackers_removed = ?7,
                 char_count = ?8, line_count = ?9, pinned = ?10, pinned_at = ?11,
                 copy_count = ?12, created_at = ?13
             WHERE id = ?14",
            params![
                p.subtype,
                p.content_hash,
                p.text_content,
                p.preview_text,
                p.byte_size as i64,
                p.original_text,
                p.trackers_removed,
                p.char_count as i64,
                p.line_count as i64,
                if p.pinned { 1i64 } else { 0i64 },
                p.pinned_at,
                p.copy_count,
                p.created_at,
                undo.clip_id
            ],
        )?;
        if let Some(ref m) = undo.merged_item {
            self.conn.execute(
                "INSERT OR IGNORE INTO clips (
                    id, kind, subtype, content_hash, text_content, preview_text,
                    image_path, thumb_path, image_width, image_height, byte_size,
                    created_at, updated_at, pinned, pinned_at, copy_count,
                    original_text, trackers_removed, char_count, line_count
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
                params![
                    m.id, m.kind, m.subtype, m.content_hash, m.text_content, m.preview_text,
                    m.image_path, m.thumb_path, m.image_width, m.image_height, m.byte_size as i64,
                    m.created_at, m.updated_at, if m.pinned { 1i64 } else { 0i64 }, m.pinned_at,
                    m.copy_count, m.original_text, m.trackers_removed, m.char_count as i64, m.line_count as i64
                ],
            )?;
        }
        Ok(true)
    }

    fn remove_files(&self, files: &[(Option<String>, Option<String>)]) {
        for (img, thumb) in files {
            if let Some(p) = img.as_deref().and_then(|n| safe_child(&self.img_dir, n)) {
                let _ = fs::remove_file(p);
            }
            if let Some(p) = thumb.as_deref().and_then(|n| safe_child(&self.thumb_dir, n)) {
                let _ = fs::remove_file(p);
            }
        }
    }

    pub fn delete_item(&self, clip_id: i64) -> rusqlite::Result<bool> {
        let files: Option<(Option<String>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT image_path, thumb_path FROM clips WHERE id = ?1",
                params![clip_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some(f) = files else { return Ok(false) };
        self.conn.execute("DELETE FROM clips WHERE id = ?1", params![clip_id])?;
        self.remove_files(&[f]);
        self.shrink_memory();
        Ok(true)
    }

    pub fn clear_unpinned(&self) -> rusqlite::Result<usize> {
        let mut stmt = self.conn.prepare("SELECT image_path, thumb_path FROM clips WHERE pinned = 0")?;
        let files: Vec<(Option<String>, Option<String>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        let removed = self.conn.execute("DELETE FROM clips WHERE pinned = 0", [])?;
        self.remove_files(&files);
        let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE); PRAGMA shrink_memory;");
        Ok(removed)
    }

    pub fn clear_all(&self) -> rusqlite::Result<usize> {
        let mut stmt = self.conn.prepare("SELECT image_path, thumb_path FROM clips")?;
        let files: Vec<(Option<String>, Option<String>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        let removed = self.conn.execute("DELETE FROM clips", [])?;
        self.conn.execute("DELETE FROM meta", [])?;
        self.remove_files(&files);
        let _ = self.conn.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE); PRAGMA shrink_memory;");
        Ok(removed)
    }

    pub fn prune(&self, max_unpinned: usize) -> rusqlite::Result<usize> {
        let cap = max_unpinned.max(1) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, image_path, thumb_path FROM clips
             WHERE pinned = 0
             ORDER BY updated_at DESC, id DESC
             LIMIT -1 OFFSET ?1",
        )?;
        let rows: Vec<(i64, Option<String>, Option<String>)> = stmt
            .query_map(params![cap], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        if rows.is_empty() {
            return Ok(0);
        }
        let mut files = Vec::with_capacity(rows.len());
        for (id, img, th) in &rows {
            self.conn.execute("DELETE FROM clips WHERE id = ?1", params![id])?;
            files.push((img.clone(), th.clone()));
        }
        self.remove_files(&files);
        self.shrink_memory();
        Ok(rows.len())
    }

    pub fn get_stats(&self) -> rusqlite::Result<StorageStats> {
        let (total, pinned, texts, images): (i64, i64, i64, i64) = self.conn.query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(CASE WHEN pinned = 1 THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN kind = 'text' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN kind = 'image' THEN 1 ELSE 0 END), 0)
             FROM clips",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        let trackers: i64 = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = 'trackers_removed'", [], |r| r.get(0))
            .optional()?
            .unwrap_or(0);

        let mut disk = 0usize;
        let base = self.db_path.to_string_lossy();
        for suffix in ["", "-wal", "-shm"] {
            if let Ok(m) = fs::symlink_metadata(Path::new(&format!("{base}{suffix}"))) {
                disk += m.len() as usize;
            }
        }
        for dir in [&self.img_dir, &self.thumb_dir] {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    if let Ok(m) = entry.metadata() {
                        if m.is_file() {
                            disk += m.len() as usize;
                        }
                    }
                }
            }
        }
        Ok(StorageStats {
            total_items: total.max(0) as usize,
            pinned_items: pinned.max(0) as usize,
            text_items: texts.max(0) as usize,
            image_items: images.max(0) as usize,
            disk_bytes: disk,
            trackers_removed_total: trackers,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_storage_crud_dedup_pin_edit_undo() {
        let dir = std::env::temp_dir().join(format!("clipdeck-store-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let st = ClipStorage::open(dir.join("h.db"), dir.join("img"), dir.join("th")).unwrap();

        let a = st.add_text("hello world", 10, Some(100.0), None, 0).unwrap().unwrap();
        let b = st.add_text("https://youtu.be/abc", 10, Some(101.0), Some("https://youtu.be/abc?si=1"), 1).unwrap().unwrap();
        assert_eq!(b.subtype, "url");
        assert_eq!(st.get_stats().unwrap().trackers_removed_total, 1);

        // Deduplicate & bump
        let a2 = st.add_text("hello world", 10, Some(105.0), None, 0).unwrap().unwrap();
        assert_eq!(a2.id, a.id);
        assert_eq!(a2.copy_count, 2);

        // Pin & edit with duplicate fold + undo
        st.toggle_pin(b.id, Some(110.0)).unwrap();
        let undo = st.edit_text(a.id, "https://youtu.be/abc").unwrap().unwrap();
        assert!(undo.merged_item.is_some());
        assert_eq!(st.get_stats().unwrap().total_items, 1);
        assert!(st.get_item(a.id).unwrap().unwrap().pinned);

        assert!(st.undo_edit(&undo).unwrap());
        assert_eq!(st.get_stats().unwrap().total_items, 2);
        assert_eq!(st.get_item(a.id).unwrap().unwrap().text_content.as_deref(), Some("hello world"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_classify_text_no_prose_false_positives() {
        // Ordinary English & Arabic prose must NOT be classified as code
        assert_eq!(classify_text("Hello from Lenovo IdeaPad Windows 10!"), "text");
        assert_eq!(classify_text("Let me know when the package arrives from Paris."), "text");
        assert_eq!(classify_text("Please return the form after class today."), "text");
        assert_eq!(classify_text("The function works smoothly."), "text");
        assert_eq!(classify_text("مرحباً بك في ClipDeck 2.0 على ويندوز 10"), "text");

        // Actual code snippets MUST still be classified as code
        assert_eq!(classify_text("from pathlib import Path"), "code");
        assert_eq!(classify_text("def hello():\n    return 1"), "code");
        assert_eq!(classify_text("fn main() { println!(\"hi\"); }"), "code");
        assert_eq!(classify_text("const x = 42;"), "code");
        assert_eq!(classify_text("let count: usize = 0;"), "code");
        assert_eq!(classify_text("function render(a) { return a; }"), "code");
        assert_eq!(classify_text("SELECT * FROM clips;"), "code");
        assert_eq!(classify_text("git status --short"), "code");
        assert_eq!(classify_text("docker compose up -d"), "code");
        assert_eq!(classify_text("class Foo:\n    pass"), "code");
        assert_eq!(classify_text("package main"), "code");
    }
}
