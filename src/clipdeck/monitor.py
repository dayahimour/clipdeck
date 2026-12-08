"""Event-driven clipboard monitor supporting text and images with echo suppression.

Privacy: password managers (KeePassXC, Bitwarden, KDE Wallet, 1Password …) tag
the secrets they copy with a "concealed" MIME hint. ClipDeck honours those hints
and never records such content.
"""

from __future__ import annotations

import hashlib
import shutil
import subprocess
import time

from PyQt6.QtCore import QBuffer, QIODevice, QMimeData, QObject, Qt, QTimer, pyqtSignal
from PyQt6.QtGui import QClipboard, QGuiApplication, QImage

from clipdeck.config import AppConfig
from clipdeck.linkclean import clean_single_link
from clipdeck.storage import ClipItem, ClipStorage

#: MIME types that mark clipboard content as sensitive / not-to-be-recorded.
SECRET_MIME_HINTS = frozenset(
    {
        "x-kde-passwordmanagerhint",
        "application/x-nspasteboard-concealed-type",
        "org.nspasteboard.concealedtype",
        "application/x-kde-passwordmanagerhint",
        "excludeclipboardcontentfrommonitorprocessing",
        "clipboardviewerignore",
    }
)

# Repeated notifications for the same content inside this window are one copy.
_BURST_WINDOW_S = 1.0
_ECHO_WINDOW_S = 1.5


def qimage_to_png_bytes(image: QImage) -> bytes:
    """Serialize a QImage into lossless PNG bytes."""
    buf = QBuffer()
    buf.open(QIODevice.OpenModeFlag.WriteOnly)
    image.save(buf, "PNG")
    return bytes(buf.data())


def make_thumbnail_png(image: QImage, max_width: int = 240, max_height: int = 240) -> bytes:
    """Create a crisp smooth thumbnail PNG for instant list rendering."""
    scaled = image.scaled(
        max_width,
        max_height,
        Qt.AspectRatioMode.KeepAspectRatio,
        Qt.TransformationMode.SmoothTransformation,
    )
    return qimage_to_png_bytes(scaled)


def image_fingerprint(image: QImage) -> str:
    """Fast, format-independent fingerprint of an image's pixels (no PNG encoding)."""
    norm = image.convertToFormat(QImage.Format.Format_ARGB32)
    bits = norm.constBits()
    size = norm.sizeInBytes()
    bits.setsize(size)
    h = hashlib.blake2b(digest_size=20)
    h.update(f"{norm.width()}x{norm.height()}:".encode())
    h.update(bytes(bits))
    return "px:" + h.hexdigest()


def text_fingerprint(text: str) -> str:
    return "tx:" + hashlib.blake2b(text.encode("utf-8", errors="replace"), digest_size=20).hexdigest()


def is_secret_mime(formats: list[str]) -> bool:
    return any(fmt.strip().lower() in SECRET_MIME_HINTS for fmt in formats)


class _WlPasteReader:
    """Reads the Wayland clipboard through `wl-paste`, which works for background apps."""

    def __init__(self) -> None:
        self.available = shutil.which("wl-paste") is not None

    @staticmethod
    def _run(args: list[str], timeout: float = 1.5) -> bytes | None:
        try:
            res = subprocess.run(
                ["wl-paste", *args],
                stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL,
                timeout=timeout,
                check=False,
            )
        except (OSError, subprocess.TimeoutExpired):
            return None
        return res.stdout if res.returncode == 0 else None

    def types(self) -> list[str]:
        raw = self._run(["--list-types"], timeout=1.0)
        if not raw:
            return []
        return [t for t in raw.decode("utf-8", errors="replace").splitlines() if t.strip()]

    def read(self, mime: str) -> bytes | None:
        return self._run(["--no-newline", "--type", mime], timeout=2.5)


class ClipboardMonitor(QObject):
    """Captures clipboard text and images into ClipStorage cleanly."""

    item_captured = pyqtSignal(object)  # ClipItem
    paused_changed = pyqtSignal(bool)
    secret_skipped = pyqtSignal()
    link_cleaned = pyqtSignal(object, int)  # (ClipItem, trackers removed)

    def __init__(
        self,
        storage: ClipStorage,
        config: AppConfig,
        parent: QObject | None = None,
        *,
        use_wl_paste: bool = False,
    ) -> None:
        super().__init__(parent)
        self.storage = storage
        self.config = config
        self._clipboard: QClipboard = QGuiApplication.clipboard()
        self._paused = False

        self._echo_fp: str | None = None
        self._echo_until = 0.0
        self._last_fp: str | None = None
        self._last_fp_at = 0.0

        self._wl = _WlPasteReader() if use_wl_paste else None
        if self._wl is not None and not self._wl.available:
            self._wl = None

        # Coalesce rapid back-to-back clipboard signals
        self._debounce = QTimer(self)
        self._debounce.setSingleShot(True)
        self._debounce.setInterval(70)
        self._debounce.timeout.connect(self._process_clipboard)

        self._clipboard.dataChanged.connect(self._schedule_capture)

    # ------------------------------------------------------------------ state
    @property
    def paused(self) -> bool:
        return self._paused

    def set_paused(self, paused: bool) -> None:
        paused = bool(paused)
        if self._paused == paused:
            return
        self._paused = paused
        self.paused_changed.emit(paused)

    def toggle_paused(self) -> bool:
        self.set_paused(not self._paused)
        return self._paused

    def update_config(self, config: AppConfig) -> None:
        self.config = config

    def trigger_check(self) -> None:
        """Manually schedule a clipboard read (used by the Wayland watcher bridge)."""
        self._schedule_capture()

    def _schedule_capture(self) -> None:
        if self._paused:
            return
        self._debounce.start()

    # ------------------------------------------------------------------ write
    def _arm_echo(self, fingerprint: str) -> None:
        self._echo_fp = fingerprint
        self._echo_until = time.monotonic() + _ECHO_WINDOW_S
        self._last_fp = fingerprint
        self._last_fp_at = time.monotonic()

    def write_text(self, text: str) -> bool:
        """Put plain text on the clipboard without it being recorded again."""
        self._arm_echo(text_fingerprint(text))
        if self._wl is not None and shutil.which("wl-copy"):
            # Unfocused Wayland clients can't own the clipboard; wl-copy can.
            try:
                subprocess.run(["wl-copy", "--type", "text/plain;charset=utf-8"], input=text.encode("utf-8"),
                               timeout=2, check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                return True
            except (OSError, subprocess.TimeoutExpired):
                pass
        mime = QMimeData()
        mime.setText(text)
        self._clipboard.setMimeData(mime, QClipboard.Mode.Clipboard)
        return True

    def write_item_to_clipboard(self, item: ClipItem) -> bool:
        """Put a saved ClipItem back onto the system clipboard without echo duplication."""
        if item.kind == "text" and item.text_content is not None:
            return self.write_text(item.text_content)

        if item.kind == "image":
            img_path = self.storage.resolve_image_path(item)
            if img_path and img_path.exists():
                image = QImage(str(img_path))
                if not image.isNull():
                    self._arm_echo(image_fingerprint(image))
                    self._clipboard.setImage(image, QClipboard.Mode.Clipboard)
                    return True
        return False

    # ------------------------------------------------------------------ read
    def _should_skip(self, fingerprint: str) -> bool:
        now = time.monotonic()
        if fingerprint == self._echo_fp and now < self._echo_until:
            return True
        if fingerprint == self._last_fp and (now - self._last_fp_at) < _BURST_WINDOW_S:
            return True
        self._last_fp = fingerprint
        self._last_fp_at = now
        return False

    def _process_clipboard(self) -> None:
        if self._paused:
            return
        if self._wl is not None:
            self._process_wayland()
            return

        mime = self._clipboard.mimeData(QClipboard.Mode.Clipboard)
        if mime is None:
            return
        if is_secret_mime(list(mime.formats())):
            self.secret_skipped.emit()
            return

        if self.config.save_images and mime.hasImage():
            image = self._clipboard.image(QClipboard.Mode.Clipboard)
            if self._capture_image(image):
                return

        if mime.hasText():
            self._capture_text(self._clipboard.text(QClipboard.Mode.Clipboard))

    def _process_wayland(self) -> None:
        assert self._wl is not None
        types = self._wl.types()
        if not types:
            return
        if is_secret_mime(types):
            self.secret_skipped.emit()
            return
        if self.config.save_images and "image/png" in types:
            data = self._wl.read("image/png")
            if data and len(data) <= self.config.max_image_mb * 1024 * 1024:
                image = QImage.fromData(data, "PNG")
                if self._capture_image(image, png_bytes=data):
                    return
        text_type = next(
            (t for t in ("text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT") if t in types),
            None,
        )
        if text_type:
            data = self._wl.read(text_type)
            if data:
                self._capture_text(data.decode("utf-8", errors="replace"))

    def _capture_image(self, image: QImage, png_bytes: bytes | None = None) -> bool:
        if image.isNull() or image.width() <= 0 or image.height() <= 0:
            return False
        fp = image_fingerprint(image)
        if self._should_skip(fp):
            return True
        png = png_bytes or qimage_to_png_bytes(image)
        if not png or len(png) > self.config.max_image_mb * 1024 * 1024:
            return False
        item = self.storage.add_image(
            png,
            width=image.width(),
            height=image.height(),
            thumb_bytes=make_thumbnail_png(image),
            max_items=self.config.max_history_items,
        )
        if item is not None:
            self.item_captured.emit(item)
        return True

    def _capture_text(self, text: str) -> None:
        if not text or not text.strip() or len(text) > self.config.max_text_chars:
            return
        if self._should_skip(text_fingerprint(text)):
            return

        original: str | None = None
        removed = 0
        if self.config.clean_links:
            result = clean_single_link(text)
            if result is not None and result.changed:
                original, removed, text = text, max(1, result.removed_count), result.clean
                if self.config.clean_clipboard:
                    # Whatever the user pastes next is already clean.
                    self.write_text(text)

        item = self.storage.add_text(
            text,
            max_items=self.config.max_history_items,
            original_text=original,
            trackers_removed=removed,
        )
        if item is not None:
            self.item_captured.emit(item)
            if removed:
                self.link_cleaned.emit(item, removed)
