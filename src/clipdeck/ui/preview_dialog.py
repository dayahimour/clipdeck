"""Full-content preview for long text and full-resolution images."""

from __future__ import annotations

import html
import shutil
from pathlib import Path

from PyQt6.QtCore import QSize, Qt, QUrl, pyqtSignal
from PyQt6.QtGui import QColor, QDesktopServices, QImage, QKeyEvent, QPainter, QPixmap, QResizeEvent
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
from clipdeck.ui.widgets import ConfirmDialog, key_event_to_shortcut

_PREVIEW_CHAR_CAP = 120_000
# Up to this size the editor re-checks "only whitespace?" on every keystroke (a copy of
# 64 KB is ~0.05 ms); beyond it the check happens when Save is pressed.
_LIVE_BLANK_CHECK_CHARS = 65_536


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
    edit_saved = pyqtSignal(int, str)  # (clip_id, full new text)

    def __init__(
        self,
        item: ClipItem,
        *,
        image_path: Path | None,
        palette: Palette,
        lang: str,
        auto_paste: bool,
        max_chars: int = 1_000_000,
        start_editing: bool = False,
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self.item = item
        self.image_path = image_path
        self.palette_tokens = palette
        self.lang = lang
        self.auto_paste = auto_paste
        self.max_chars = max_chars
        self._full_text = (item.text_content or "") if item.kind == "text" else ""
        self._editor: QPlainTextEdit | None = None
        self._diff_box: QWidget | None = None
        self._trunc_bar: QWidget | None = None
        self._editing = False
        self._crlf_cache: bool | None = None
        p = palette

        self.setLayoutDirection(Qt.LayoutDirection.RightToLeft if lang == "ar" else Qt.LayoutDirection.LeftToRight)
        self.setStyleSheet(dialog_qss(palette))
        self.setWindowTitle(tr("preview_title_image" if item.kind == "image" else "preview_title_text", lang))
        self.setMinimumSize(520, 400)
        self.resize(680, 520)

        root = QVBoxLayout(self)
        root.setContentsMargins(22, 18, 22, 16)
        root.setSpacing(12)
        self._root = root

        # Header: kind + meta
        kind = tr(_KIND_LABEL.get(item.subtype if item.kind == "text" else "image", "kind_text"), lang)
        if item.kind == "text" and item.subtype == "url" and item.text_content:
            res = clean_url(item.text_content.strip())
            if res is not None and res.platform:
                kind = PLATFORM_NAMES[res.platform]
        title = QLabel(kind)
        self._title = title
        self._view_title = kind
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
            self._diff_box = self._build_link_diff(item)
            root.addWidget(self._diff_box, 1)
        elif item.kind == "image":
            pix = QPixmap(str(image_path)) if image_path and image_path.exists() else QPixmap()
            root.addWidget(_ImageStage(pix), 1)
        else:
            full_text = self._full_text
            truncated = len(full_text) > _PREVIEW_CHAR_CAP
            editor = self._make_editor(truncated)
            editor.setPlainText(full_text[:_PREVIEW_CHAR_CAP] if truncated else full_text)
            root.addWidget(editor, 1)
            self._editor = editor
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
                load_btn.clicked.connect(self._load_full_text)
                blay.addWidget(load_btn)
                root.addWidget(bar)
                self._trunc_bar = bar

        # Actions (view mode)
        self._view_bar = QWidget()
        btns = QHBoxLayout(self._view_bar)
        btns.setContentsMargins(0, 0, 0, 0)
        btns.setSpacing(8)
        pin_btn = QPushButton(tr("tooltip_unpin" if item.pinned else "tooltip_pin", lang))
        pin_btn.setObjectName("GhostBtn")
        pin_btn.setIcon(render_svg_icon("pin_filled" if item.pinned else "pin", p.accent if item.pinned else p.text_secondary, 15))
        pin_btn.clicked.connect(self._on_pin)
        btns.addWidget(pin_btn)

        if item.kind == "text":
            edit_btn = QPushButton(tr("btn_edit", lang))
            edit_btn.setObjectName("GhostBtn")
            edit_btn.setIcon(render_svg_icon("edit", p.text_secondary, 15))
            edit_btn.setToolTip("Ctrl+E")
            edit_btn.clicked.connect(self.enter_edit_mode)
            btns.addWidget(edit_btn)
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
            self._view_default = paste_btn
        else:
            copy_btn.setObjectName("PrimaryBtn")
            copy_btn.setDefault(True)
            self._view_default = copy_btn
        root.addWidget(self._view_bar)

        # Actions (edit mode) — built now (a few widgets), shown only while editing.
        self._edit_bar = QWidget()
        ebl = QHBoxLayout(self._edit_bar)
        ebl.setContentsMargins(0, 0, 0, 0)
        ebl.setSpacing(8)
        self._edit_hint = QLabel(tr("edit_hint", lang))
        self._edit_hint.setObjectName("RowHint")
        # Absolute alignment: the hint starts with Latin "Ctrl+S", which would otherwise
        # pull it to the left (next to the buttons) in the Arabic UI.
        self._edit_hint.setAlignment(
            (Qt.AlignmentFlag.AlignRight if lang == "ar" else Qt.AlignmentFlag.AlignLeft)
            | Qt.AlignmentFlag.AlignAbsolute
            | Qt.AlignmentFlag.AlignVCenter
        )
        ebl.addWidget(self._edit_hint, 1)
        cancel_btn = QPushButton(tr("btn_cancel", lang))
        cancel_btn.clicked.connect(self.cancel_edit)
        ebl.addWidget(cancel_btn)
        self._save_btn = QPushButton(tr("btn_save", lang))
        self._save_btn.setObjectName("PrimaryBtn")
        self._save_btn.clicked.connect(self.save_edit)
        ebl.addWidget(self._save_btn)
        self._edit_bar.hide()
        root.addWidget(self._edit_bar)

        if start_editing and item.kind == "text":
            self.enter_edit_mode()

    # ------------------------------------------------------------------ editing
    @property
    def is_editing(self) -> bool:
        return self._editing

    @property
    def editor(self) -> QPlainTextEdit | None:
        return self._editor

    def _make_editor(self, wide: bool) -> QPlainTextEdit:
        editor = QPlainTextEdit()
        editor.setReadOnly(True)
        editor.setTextInteractionFlags(
            Qt.TextInteractionFlag.TextSelectableByMouse | Qt.TextInteractionFlag.TextSelectableByKeyboard
        )
        subtype = self.item.subtype
        if subtype in ("code", "url", "color", "email"):
            editor.setFont(choose_mono_font(10))
            editor.setLayoutDirection(Qt.LayoutDirection.LeftToRight)
            editor.setLineWrapMode(
                QPlainTextEdit.LineWrapMode.NoWrap
                if (subtype == "code" or wide)
                else QPlainTextEdit.LineWrapMode.WidgetWidth
            )
        elif wide:
            editor.setLineWrapMode(QPlainTextEdit.LineWrapMode.NoWrap)
        return editor

    def _load_full_text(self) -> None:
        if self._trunc_bar is not None and self._editor is not None:
            self._editor.setPlainText(self._full_text)
            self._trunc_bar.hide()
            self._trunc_bar = None

    def enter_edit_mode(self) -> None:
        """Make the clip's full text editable in place (Save / Cancel replace the actions)."""
        if self._editing or self.item.kind != "text":
            return
        if self._editor is None:
            # Cleaned link: edit the clean link; the before/after diff comes back on cancel.
            self._editor = self._make_editor(False)
            self._editor.setPlainText(self._full_text)
            idx = self._root.indexOf(self._diff_box) if self._diff_box is not None else 2
            self._root.insertWidget(idx, self._editor, 1)
            if self._diff_box is not None:
                self._diff_box.hide()
        else:
            # Never save a truncated view: load every character before editing.
            self._load_full_text()
        editor = self._editor
        editor.setReadOnly(False)
        editor.setTextInteractionFlags(Qt.TextInteractionFlag.TextEditorInteraction)
        editor.document().setModified(False)
        editor.document().clearUndoRedoStacks()
        editor.document().contentsChanged.connect(self._update_save_state)
        editor.document().modificationChanged.connect(self._update_save_state)
        self._editing = True
        self._title.setText(tr("edit_title", self.lang))
        self._view_bar.hide()
        self._edit_bar.show()
        self._view_default.setDefault(False)
        self._update_save_state()
        editor.setFocus()

    def _update_save_state(self, *_args) -> None:
        if not self._editing or self._editor is None:
            return
        doc = self._editor.document()
        length = doc.characterCount() - 1  # O(1); excludes the final paragraph separator
        if self._crlf:
            length += doc.blockCount() - 1  # each LF is saved back as CRLF
        if 0 < length <= _LIVE_BLANK_CHECK_CHARS and doc.toPlainText().isspace():
            length = 0  # only whitespace: nothing worth saving
        if length > self.max_chars:
            self._set_save_state(False, tr("edit_too_long", self.lang, limit=f"{self.max_chars:,}"))
        elif length == 0:
            self._set_save_state(False, tr("edit_empty", self.lang))
        else:
            self._set_save_state(doc.isModified(), tr("edit_hint", self.lang))

    def _set_save_state(self, enabled: bool, hint: str) -> None:
        self._save_btn.setEnabled(enabled)
        self._edit_hint.setText(hint)

    @property
    def _crlf(self) -> bool:
        """True when the clip used Windows line endings throughout (QPlainTextEdit shows them as LF)."""
        if self._crlf_cache is None:
            original = self._full_text
            crlf = original.count("\r\n")
            self._crlf_cache = bool(crlf) and crlf == original.count("\n")
        return self._crlf_cache

    def _edited_text(self) -> str:
        assert self._editor is not None
        text = self._editor.toPlainText()
        return text.replace("\n", "\r\n") if self._crlf else text

    def save_edit(self) -> None:
        if not self._editing or self._editor is None or not self._save_btn.isEnabled():
            return
        text = self._edited_text()
        # Re-check what is actually saved: the live checks are O(1) approximations, and
        # the dialog must never close as "saved" when the app would refuse the text.
        if not text or text.isspace():
            self._set_save_state(False, tr("edit_empty", self.lang))
            return
        if len(text) > self.max_chars:
            self._set_save_state(False, tr("edit_too_long", self.lang, limit=f"{self.max_chars:,}"))
            return
        if text == self._full_text:
            self._leave_edit_mode(restore=False)
            return
        self._editing = False
        self.edit_saved.emit(self.item.id, text)
        self.accept()

    def _has_unsaved_changes(self) -> bool:
        return self._editing and self._editor is not None and self._editor.document().isModified()

    def _confirm_discard(self) -> bool:
        if not self._has_unsaved_changes():
            return True
        return ConfirmDialog.ask(
            self,
            self.palette_tokens,
            self.lang,
            tr("edit_discard_title", self.lang),
            tr("edit_discard_body", self.lang),
            tr("btn_discard", self.lang),
        )

    def cancel_edit(self) -> None:
        if self._editing and self._confirm_discard():
            self._leave_edit_mode(restore=True)

    def _leave_edit_mode(self, *, restore: bool) -> None:
        editor = self._editor
        assert editor is not None
        doc = editor.document()
        doc.contentsChanged.disconnect(self._update_save_state)
        doc.modificationChanged.disconnect(self._update_save_state)
        self._editing = False
        if self._diff_box is not None:
            # Back to the link's before/after view; drop the temporary editor.
            self._root.removeWidget(editor)
            editor.deleteLater()
            self._editor = None
            self._diff_box.show()
        else:
            if restore:
                editor.setPlainText(self._full_text)
            editor.setReadOnly(True)
            editor.setTextInteractionFlags(
                Qt.TextInteractionFlag.TextSelectableByMouse | Qt.TextInteractionFlag.TextSelectableByKeyboard
            )
        self._title.setText(self._view_title)
        self._edit_bar.hide()
        self._view_bar.show()
        self._view_default.setDefault(True)

    def keyPressEvent(self, event: QKeyEvent) -> None:
        seq = key_event_to_shortcut(event)  # physical key: works on Arabic layouts too
        if self._editing:
            if event.key() == Qt.Key.Key_Escape and not event.modifiers():
                self.cancel_edit()
                return
            if seq == "Ctrl+S":
                self.save_edit()
                return
        elif seq == "Ctrl+E" and self.item.kind == "text":
            self.enter_edit_mode()
            return
        super().keyPressEvent(event)

    def reject(self) -> None:
        # Window close (or Esc outside editing) must not silently drop unsaved edits.
        if self._editing and not self._confirm_discard():
            return
        self._editing = False
        super().reject()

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
