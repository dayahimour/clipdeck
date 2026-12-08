"""Full-content preview for long text and full-resolution images."""

from __future__ import annotations

import html
import shutil
from pathlib import Path

from PyQt6.QtCore import QSize, Qt, QUrl, pyqtSignal
from PyQt6.QtGui import QColor, QDesktopServices, QImage, QPainter, QPixmap, QResizeEvent
from PyQt6.QtWidgets import (
    QDialog,
    QFileDialog,
    QHBoxLayout,
    QLabel,
    QPlainTextEdit,
    QPushButton,
    QVBoxLayout,
    QWidget,
)

from clipdeck.i18n import format_bytes, format_full_datetime, tr
from clipdeck.linkclean import PLATFORM_NAMES, clean_url
from clipdeck.storage import ClipItem
from clipdeck.ui.theme import Palette, choose_mono_font, dialog_qss, render_svg_icon

_PREVIEW_CHAR_CAP = 120_000


def _count_words_streaming(text: str) -> int:
    """Count whitespace-delimited words in O(1) extra memory (safe on 5 MB texts)."""
    words = 0
    in_word = False
    chunk_size = 65_536
    for offset in range(0, len(text), chunk_size):
        for ch in text[offset : offset + chunk_size]:
            if ch.isspace():
                in_word = False
            elif not in_word:
                words += 1
                in_word = True
    return words

_KIND_LABEL = {
    "url": "kind_link",
    "code": "kind_code",
    "email": "kind_email",
    "color": "kind_color",
    "text": "kind_text",
    "image": "kind_image",
}


class _ImageStage(QLabel):
    """Shows an image scaled to fit (never upscaled), re-fitting when resized."""

    def __init__(self, pixmap: QPixmap, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.setObjectName("ImageStage")
        self.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        self.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self.setMinimumSize(200, 160)
        self._src = pixmap

    def resizeEvent(self, event: QResizeEvent) -> None:
        super().resizeEvent(event)
        if self._src.isNull():
            return
        dpr = self.devicePixelRatioF() or 1.0
        avail = QSize(int((self.width() - 24) * dpr), int((self.height() - 24) * dpr))
        if self._src.width() <= avail.width() and self._src.height() <= avail.height():
            pix = QPixmap(self._src)
        else:
            pix = self._src.scaled(
                avail, Qt.AspectRatioMode.KeepAspectRatio, Qt.TransformationMode.SmoothTransformation
            )
        pix.setDevicePixelRatio(dpr)
        self.setPixmap(pix)


class ClipPreviewDialog(QDialog):
    """Inspect a full text clip or image, then copy, paste, pin or save it."""

    copy_requested = pyqtSignal(int, bool)  # (clip_id, auto_paste)
    copy_original_requested = pyqtSignal(int)
    pin_requested = pyqtSignal(int)

    def __init__(
        self,
        item: ClipItem,
        *,
        image_path: Path | None,
        palette: Palette,
        lang: str,
        auto_paste: bool,
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self.item = item
        self.image_path = image_path
        self.palette_tokens = palette
        self.lang = lang
        self.auto_paste = auto_paste
        p = palette

        self.setLayoutDirection(Qt.LayoutDirection.RightToLeft if lang == "ar" else Qt.LayoutDirection.LeftToRight)
        self.setStyleSheet(dialog_qss(palette))
        self.setWindowTitle(tr("preview_title_image" if item.kind == "image" else "preview_title_text", lang))
        self.setMinimumSize(520, 400)
        self.resize(680, 520)

        root = QVBoxLayout(self)
        root.setContentsMargins(22, 18, 22, 16)
        root.setSpacing(12)

        # Header: kind + meta
        kind = tr(_KIND_LABEL.get(item.subtype if item.kind == "text" else "image", "kind_text"), lang)
        if item.kind == "text" and item.subtype == "url" and item.text_content:
            res = clean_url(item.text_content.strip())
            if res is not None and res.platform:
                kind = PLATFORM_NAMES[res.platform]
        title = QLabel(kind)
        # Absolute alignment: Latin names like "YouTube" must still sit on the right in Arabic.
        title.setAlignment(
            (Qt.AlignmentFlag.AlignRight if lang == "ar" else Qt.AlignmentFlag.AlignLeft) | Qt.AlignmentFlag.AlignAbsolute
        )
        title.setObjectName("PageTitle")
        title.setStyleSheet("font-size: 15px;")
        root.addWidget(title)

        meta_parts = [format_full_datetime(item.updated_at, lang)]
        if item.kind == "image":
            meta_parts += [f"{item.image_width} × {item.image_height}", format_bytes(item.byte_size, lang)]
        elif item.kind == "text" and item.subtype == "url":
            if item.trackers_removed:
                meta_parts.append(tr("meta_trackers_count", lang, count=item.trackers_removed))
        elif item.text_content:
            txt = item.text_content
            meta_parts += [
                tr("chars_count", lang, count=len(txt)),
                tr("words_count", lang, count=_count_words_streaming(txt)),
                tr("lines_count", lang, count=txt.count("\n") + 1),
            ]
        meta = QLabel("  ·  ".join(meta_parts))
        meta.setObjectName("MetaLabel")
        root.addWidget(meta)

        # Body
        if item.kind == "text" and item.original_text:
            root.addWidget(self._build_link_diff(item), 1)
        elif item.kind == "image":
            pix = QPixmap(str(image_path)) if image_path and image_path.exists() else QPixmap()
            root.addWidget(_ImageStage(pix), 1)
        else:
            full_text = item.text_content or ""
            editor = QPlainTextEdit()
            editor.setReadOnly(True)
            truncated = len(full_text) > _PREVIEW_CHAR_CAP
            editor.setPlainText(full_text[:_PREVIEW_CHAR_CAP] if truncated else full_text)
            editor.setTextInteractionFlags(
                Qt.TextInteractionFlag.TextSelectableByMouse | Qt.TextInteractionFlag.TextSelectableByKeyboard
            )
            if item.subtype in ("code", "url", "color", "email"):
                editor.setFont(choose_mono_font(10))
                editor.setLayoutDirection(Qt.LayoutDirection.LeftToRight)
                editor.setLineWrapMode(
                    QPlainTextEdit.LineWrapMode.NoWrap
                    if (item.subtype == "code" or truncated)
                    else QPlainTextEdit.LineWrapMode.WidgetWidth
                )
            elif truncated:
                editor.setLineWrapMode(QPlainTextEdit.LineWrapMode.NoWrap)
            root.addWidget(editor, 1)
            if truncated:
                bar = QWidget()
                blay = QHBoxLayout(bar)
                blay.setContentsMargins(2, 0, 2, 0)
                blay.setSpacing(10)
                note = QLabel(tr("preview_truncated_note", lang, shown=f"{_PREVIEW_CHAR_CAP:,}"))
                note.setObjectName("RowHint")
                note.setWordWrap(True)
                blay.addWidget(note, 1)
                load_btn = QPushButton(tr("btn_show_full_text", lang))
                load_btn.setObjectName("GhostBtn")

                def _load_full() -> None:
                    editor.setPlainText(full_text)
                    bar.hide()

                load_btn.clicked.connect(_load_full)
                blay.addWidget(load_btn)
                root.addWidget(bar)

        # Actions
        btns = QHBoxLayout()
        btns.setSpacing(8)
        pin_btn = QPushButton(tr("tooltip_unpin" if item.pinned else "tooltip_pin", lang))
        pin_btn.setObjectName("GhostBtn")
        pin_btn.setIcon(render_svg_icon("pin_filled" if item.pinned else "pin", p.accent if item.pinned else p.text_secondary, 15))
        pin_btn.clicked.connect(self._on_pin)
        btns.addWidget(pin_btn)

        if item.kind == "image" and image_path and image_path.exists():
            save_btn = QPushButton(tr("btn_save_image", lang))
            save_btn.setObjectName("GhostBtn")
            save_btn.clicked.connect(self._on_save_image)
            btns.addWidget(save_btn)
        if item.kind == "text" and item.subtype == "url" and item.text_content:
            url_btn = QPushButton(tr("tooltip_open_url", lang))
            url_btn.setObjectName("GhostBtn")
            url_btn.setIcon(render_svg_icon("external_link", p.text_secondary, 15))
            url_btn.clicked.connect(self._on_open_url)
            btns.addWidget(url_btn)
        if item.original_text:
            orig_btn = QPushButton(tr("btn_copy_original", lang))
            orig_btn.setObjectName("GhostBtn")
            orig_btn.clicked.connect(self._on_copy_original)
            btns.addWidget(orig_btn)
        btns.addStretch(1)

        copy_btn = QPushButton(tr("btn_copy", lang))
        copy_btn.clicked.connect(self._on_copy_only)
        btns.addWidget(copy_btn)
        if auto_paste:
            paste_btn = QPushButton(tr("btn_copy_paste", lang).replace("&", "&&"))
            paste_btn.setObjectName("PrimaryBtn")
            paste_btn.setDefault(True)
            paste_btn.clicked.connect(self._on_copy_paste)
            btns.addWidget(paste_btn)
        else:
            copy_btn.setObjectName("PrimaryBtn")
            copy_btn.setDefault(True)
        root.addLayout(btns)

    def _build_link_diff(self, item: ClipItem) -> QWidget:
        """Before (removed parts struck through) and after (clean) — all text HTML-escaped."""
        p = self.palette_tokens
        lang = self.lang
        res = clean_url(item.original_text or "")
        box = QWidget()
        lay = QVBoxLayout(box)
        lay.setContentsMargins(0, 4, 0, 0)
        lay.setSpacing(6)
        mono = choose_mono_font(10)

        def caption(text: str) -> QLabel:
            lbl = QLabel(text)
            lbl.setObjectName("GroupTitle")
            return lbl

        def code_block(rich: str) -> QLabel:
            lbl = QLabel(rich)
            lbl.setTextFormat(Qt.TextFormat.RichText)
            lbl.setWordWrap(True)
            lbl.setFont(mono)
            lbl.setLayoutDirection(Qt.LayoutDirection.LeftToRight)
            lbl.setAlignment(Qt.AlignmentFlag.AlignLeft | Qt.AlignmentFlag.AlignTop | Qt.AlignmentFlag.AlignAbsolute)
            lbl.setTextInteractionFlags(Qt.TextInteractionFlag.TextSelectableByMouse)
            bg = p.surface if p.is_dark else p.surface_raised
            lbl.setStyleSheet(
                f"QLabel {{ background-color: {bg}; border: 1px solid {p.hairline}; border-radius: 10px; padding: 10px 12px; }}"
            )
            return lbl

        def breakable(text: str) -> str:
            # Let long URLs wrap after separators instead of overflowing.
            out = html.escape(text)
            for sep in ("/", "?", "&amp;", "=", "-"):
                out = out.replace(sep, sep + "\u200b")
            return out

        segments = res.segments if res is not None else ()
        parts = []
        for seg in segments:
            if seg.removed:
                parts.append(
                    f'<span style="color:{p.danger}; text-decoration: line-through;">{breakable(seg.text)}</span>'
                )
            else:
                parts.append(f'<span style="color:{p.text_secondary};">{breakable(seg.text)}</span>')
        lay.addWidget(caption(tr("preview_before", lang)))
        lay.addWidget(code_block("".join(parts) or breakable(item.original_text or "")))
        lay.addSpacing(6)
        lay.addWidget(caption(tr("preview_after", lang)))
        lay.addWidget(code_block(f'<span style="color:{p.text_primary};">{breakable(item.text_content or "")}</span>'))
        note_text = tr("preview_removed_note", lang)
        if res is not None and res.unwrapped_from:
            note_text = tr("preview_unwrapped", lang, host=res.unwrapped_from) + " " + note_text
        note = QLabel(note_text)
        note.setObjectName("RowHint")
        note.setWordWrap(True)
        lay.addSpacing(4)
        lay.addWidget(note)
        lay.addStretch(1)
        return box

    def _on_copy_original(self) -> None:
        self.copy_original_requested.emit(self.item.id)
        self.accept()

    def _on_pin(self) -> None:
        self.pin_requested.emit(self.item.id)
        self.accept()

    def _on_copy_only(self) -> None:
        self.copy_requested.emit(self.item.id, False)
        self.accept()

    def _on_copy_paste(self) -> None:
        self.copy_requested.emit(self.item.id, True)
        self.accept()

    def _on_open_url(self) -> None:
        url = QUrl((self.item.text_content or "").strip())
        if url.isValid() and url.scheme().lower() in ("http", "https", "ftp"):
            QDesktopServices.openUrl(url)

    def _on_save_image(self) -> None:
        if not self.image_path or not self.image_path.exists():
            return
        default_name = f"clipdeck-{self.item.id}.png"
        dest, _ = QFileDialog.getSaveFileName(
            self,
            tr("save_image_dialog_title", self.lang),
            str(Path.home() / default_name),
            "PNG (*.png);;JPEG (*.jpg *.jpeg)",
        )
        if not dest:
            return
        if dest.lower().endswith((".jpg", ".jpeg")):
            # JPEG has no alpha: flatten onto white instead of black.
            src = QImage(str(self.image_path))
            flat = QImage(src.size(), QImage.Format.Format_RGB32)
            flat.fill(QColor("#FFFFFF"))
            painter = QPainter(flat)
            painter.drawImage(0, 0, src)
            painter.end()
            flat.save(dest, "JPEG", 92)
        else:
            if not dest.lower().endswith(".png"):
                dest += ".png"
            shutil.copy2(self.image_path, dest)
