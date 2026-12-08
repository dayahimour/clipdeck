"""Reusable ClipDeck widgets: list rows, keycaps, toggle switch, toast, recorder, confirm."""

from __future__ import annotations

from pathlib import Path
from typing import Callable

from PyQt6.QtCore import (
    QEasingCurve,
    QPoint,
    QPropertyAnimation,
    QRectF,
    QSize,
    Qt,
    QTimer,
    pyqtProperty,
    pyqtSignal,
)
from PyQt6.QtGui import (
    QColor,
    QFontMetrics,
    QKeyEvent,
    QMouseEvent,
    QPainter,
    QPainterPath,
    QPaintEvent,
    QPixmap,
    QPixmapCache,
    QTextOption,
)
from PyQt6.QtWidgets import (
    QAbstractButton,
    QDialog,
    QFrame,
    QGraphicsOpacityEffect,
    QHBoxLayout,
    QLabel,
    QPushButton,
    QSizePolicy,
    QVBoxLayout,
    QWidget,
)

from clipdeck.config import normalize_shortcut
from clipdeck.i18n import format_bytes, format_full_datetime, format_row_time, tr
from clipdeck.linkclean import PLATFORM_NAMES, clean_url, platform_of
from clipdeck.platform.x11_hotkey import resolve_x11_scancode_to_key
from clipdeck.storage import ClipItem, text_metrics
from clipdeck.ui.theme import (
    Palette,
    choose_mono_font,
    dialog_qss,
    format_shortcut_display,
    render_platform_pixmap,
    render_svg_icon,
    render_svg_pixmap,
)

# Evdev physical number-row scancodes (universal across QWERTY, AZERTY, QWERTZ, Arabic!)
_EVDEV_NUMBER_SCANCODES: dict[int, str] = {
    10: "1", 11: "2", 12: "3", 13: "4", 14: "5",
    15: "6", 16: "7", 17: "8", 18: "9", 19: "0",
}

_QT_KEY_NAMES: dict[int, str] = {
    Qt.Key.Key_Space: "Space",
    Qt.Key.Key_Return: "Return",
    Qt.Key.Key_Enter: "Return",
    Qt.Key.Key_Tab: "Tab",
    Qt.Key.Key_Backspace: "Backspace",
    Qt.Key.Key_Delete: "Delete",
    Qt.Key.Key_Insert: "Insert",
    Qt.Key.Key_Home: "Home",
    Qt.Key.Key_End: "End",
    Qt.Key.Key_PageUp: "PageUp",
    Qt.Key.Key_PageDown: "PageDown",
    Qt.Key.Key_Up: "Up",
    Qt.Key.Key_Down: "Down",
    Qt.Key.Key_Left: "Left",
    Qt.Key.Key_Right: "Right",
    Qt.Key.Key_Comma: ",",
    Qt.Key.Key_Period: ".",
    Qt.Key.Key_Slash: "/",
    Qt.Key.Key_Backslash: "\\",
    Qt.Key.Key_Minus: "-",
    Qt.Key.Key_Plus: "+",
    Qt.Key.Key_Equal: "=",
    Qt.Key.Key_Semicolon: ";",
}

_MODIFIER_KEYS = {
    Qt.Key.Key_Control,
    Qt.Key.Key_Shift,
    Qt.Key.Key_Alt,
    Qt.Key.Key_Meta,
    Qt.Key.Key_Super_L,
    Qt.Key.Key_Super_R,
    Qt.Key.Key_AltGr,
    Qt.Key.Key_CapsLock,
    Qt.Key.Key_NumLock,
}


def key_event_to_digit_slot(event: QKeyEvent) -> int | None:
    """Return 0..8 if user pressed physical 1..9 with Ctrl or Alt (works on AZERTY & Arabic!)."""
    mods = event.modifiers() & ~Qt.KeyboardModifier.KeypadModifier
    if mods not in (Qt.KeyboardModifier.ControlModifier, Qt.KeyboardModifier.AltModifier):
        return None
    key = event.key()
    if Qt.Key.Key_1 <= key <= Qt.Key.Key_9:
        return key - Qt.Key.Key_1
    digit = _EVDEV_NUMBER_SCANCODES.get(int(event.nativeScanCode()))
    if digit and "1" <= digit <= "9":
        return int(digit) - 1
    return None


def key_event_to_shortcut(event: QKeyEvent) -> str:
    """Convert a QKeyEvent into a canonical ClipDeck shortcut string (layout-independent)."""
    key = event.key()
    if key in _MODIFIER_KEYS or key == Qt.Key.Key_unknown:
        return ""

    mods: list[str] = []
    qt_mods = event.modifiers()
    if qt_mods & Qt.KeyboardModifier.ControlModifier:
        mods.append("Ctrl")
    if qt_mods & Qt.KeyboardModifier.AltModifier:
        mods.append("Alt")
    if qt_mods & Qt.KeyboardModifier.MetaModifier:
        mods.append("Super")
    if qt_mods & Qt.KeyboardModifier.ShiftModifier:
        mods.append("Shift")

    key_name = ""
    if key in _QT_KEY_NAMES:
        key_name = _QT_KEY_NAMES[key]
    elif Qt.Key.Key_F1 <= key <= Qt.Key.Key_F24:
        key_name = f"F{key - Qt.Key.Key_F1 + 1}"
    elif Qt.Key.Key_A <= key <= Qt.Key.Key_Z:
        key_name = chr(ord("A") + (key - Qt.Key.Key_A))
    elif Qt.Key.Key_0 <= key <= Qt.Key.Key_9:
        key_name = chr(ord("0") + (key - Qt.Key.Key_0))
    else:
        # Query live X11 keymap for the hardware scancode (works for AZERTY, QWERTY, Arabic!)
        sc = int(event.nativeScanCode())
        key_name = resolve_x11_scancode_to_key(sc)
        if not key_name and sc in _EVDEV_NUMBER_SCANCODES:
            key_name = _EVDEV_NUMBER_SCANCODES[sc]
        if not key_name and event.text() and len(event.text()) == 1 and event.text().isascii():
            key_name = event.text().upper()

    if not key_name:
        return ""
    return normalize_shortcut("+".join([*mods, key_name]))


def repolish(widget: QWidget) -> None:
    style = widget.style()
    style.unpolish(widget)
    style.polish(widget)
    widget.update()


# --------------------------------------------------------------------------- small parts
class Keycap(QLabel):
    """A small keyboard key chip, e.g. [Ctrl] [P]."""

    def __init__(self, text: str, parent: QWidget | None = None) -> None:
        super().__init__(text, parent)
        self.setObjectName("Keycap")
        self.setFont(choose_mono_font(8.5))
        self.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self.setLayoutDirection(Qt.LayoutDirection.LeftToRight)


def keycap_hint(keys: str, label: str, parent: QWidget | None = None) -> QWidget:
    """A footer hint: one keycap chip followed by a muted label."""
    box = QWidget(parent)
    lay = QHBoxLayout(box)
    lay.setContentsMargins(0, 0, 0, 0)
    lay.setSpacing(5)
    lay.addWidget(Keycap(keys))
    lbl = QLabel(label)
    lbl.setObjectName("KeycapLabel")
    lay.addWidget(lbl)
    return box


class ElidedLabel(QLabel):
    """Single-line label that elides with "…" to whatever width it is given."""

    def __init__(self, text: str = "", parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self._full = ""
        self._ltr_text = False
        self.setSizePolicy(QSizePolicy.Policy.Ignored, QSizePolicy.Policy.Fixed)
        self.setTextFormat(Qt.TextFormat.PlainText)
        self.set_full_text(text)

    def set_full_text(self, text: str) -> None:
        self._full = text
        self.setText(text)
        self.update()

    def full_text(self) -> str:
        return self._full

    def set_ltr_text(self, ltr: bool) -> None:
        """Force left-to-right text shaping (code, URLs, numbers) while keeping the
        widget's own alignment — so Arabic UIs stay right-aligned without bidi
        reordering things like "1280 × 720"."""
        self._ltr_text = ltr
        self.update()

    def minimumSizeHint(self) -> QSize:
        return QSize(16, QFontMetrics(self.font()).height())

    def sizeHint(self) -> QSize:
        fm = QFontMetrics(self.font())
        return QSize(fm.horizontalAdvance(self._full), fm.height())

    def paintEvent(self, _event: QPaintEvent) -> None:
        painter = QPainter(self)
        painter.setRenderHint(QPainter.RenderHint.TextAntialiasing)
        painter.setPen(self.palette().color(self.foregroundRole()))
        painter.setFont(self.font())
        rect = self.contentsRect()
        elided = QFontMetrics(self.font()).elidedText(self._full, Qt.TextElideMode.ElideRight, rect.width())
        rtl = self.layoutDirection() == Qt.LayoutDirection.RightToLeft
        # AlignAbsolute: Qt otherwise mirrors Left/Right per *text* direction, which
        # makes Latin rows left-aligned inside an Arabic (RTL) list.
        align = (
            (Qt.AlignmentFlag.AlignRight if rtl else Qt.AlignmentFlag.AlignLeft)
            | Qt.AlignmentFlag.AlignVCenter
            | Qt.AlignmentFlag.AlignAbsolute
        )
        opt = QTextOption(align)
        opt.setWrapMode(QTextOption.WrapMode.NoWrap)
        if self._ltr_text:
            # An explicit LRM pins the paragraph direction even when Qt composites
            # this label inside an RTL parent (QTextOption alone is not honoured there).
            opt.setTextDirection(Qt.LayoutDirection.LeftToRight)
            elided = "\u200e" + elided
        painter.drawText(QRectF(rect), elided, opt)
        painter.end()


class HoverTintButton(QPushButton):
    """Icon button whose tint switches on hover (e.g. muted → danger for delete)."""

    def __init__(
        self,
        icon_name: str,
        normal_color: str,
        hover_color: str,
        icon_size: int = 15,
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self._icon_name = icon_name
        self._normal_color = normal_color
        self._hover_color = hover_color
        self._icon_size = icon_size
        self.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.setIconSize(QSize(icon_size, icon_size))
        self._apply(normal_color)

    def set_icon_name(self, name: str, normal: str | None = None, hover: str | None = None) -> None:
        self._icon_name = name
        if normal:
            self._normal_color = normal
        if hover:
            self._hover_color = hover
        self._apply(self._hover_color if self.underMouse() else self._normal_color)

    def _apply(self, color: str) -> None:
        self.setIcon(render_svg_icon(self._icon_name, color, self._icon_size))

    def enterEvent(self, event) -> None:
        self._apply(self._hover_color)
        super().enterEvent(event)

    def leaveEvent(self, event) -> None:
        self._apply(self._normal_color)
        super().leaveEvent(event)


def _cover_pixmap(path: Path, w: int, h: int, radius: float, dpr: float = 2.0) -> QPixmap | None:
    """Load an image scaled to *cover* (w×h) with rounded corners, cached across rebuilds."""
    if QPixmapCache.cacheLimit() > 2048:
        QPixmapCache.setCacheLimit(2048)
    key = f"cd-thumb:{path}:{w}x{h}:{radius}:{dpr}"
    cached = QPixmapCache.find(key)
    if cached is not None and not cached.isNull():
        return cached
    src = QPixmap(str(path))
    if src.isNull():
        return None
    tw, th = int(w * dpr), int(h * dpr)
    scaled = src.scaled(
        tw, th, Qt.AspectRatioMode.KeepAspectRatioByExpanding, Qt.TransformationMode.SmoothTransformation
    )
    x = max(0, (scaled.width() - tw) // 2)
    y = max(0, (scaled.height() - th) // 2)
    cropped = scaled.copy(x, y, tw, th)
    out = QPixmap(tw, th)
    out.fill(Qt.GlobalColor.transparent)
    p = QPainter(out)
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    p.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)
    clip = QPainterPath()
    clip.addRoundedRect(QRectF(0, 0, tw, th), radius * dpr, radius * dpr)
    p.setClipPath(clip)
    p.drawPixmap(0, 0, cropped)
    p.end()
    out.setDevicePixelRatio(dpr)
    QPixmapCache.insert(key, out)
    return out


# --------------------------------------------------------------------------- list row
_KIND_ICON = {"url": "link", "code": "code", "email": "mail", "color": "palette", "text": "text", "image": "image"}
_KIND_LABEL = {
    "url": "kind_link",
    "code": "kind_code",
    "email": "kind_email",
    "color": "kind_color",
    "text": "kind_text",
    "image": "kind_image",
}


def search_snippet(text: str, query: str, width_chars: int = 90) -> str:
    """Return a one-line snippet of `text`, centred on the first match of `query` (O(1) RAM)."""
    clean_text = text.replace("\x00", "") if "\x00" in text else text
    q = query.strip().lower()
    if len(clean_text) > 2048:
        if not q:
            return " ".join(clean_text[:512].split())
        pos = clean_text.lower().find(q)
        if pos < 0:
            return " ".join(clean_text[:512].split())
        win_start = max(0, pos - 64)
        window = clean_text[win_start : pos + max(width_chars * 3, len(q) + 120)]
        flat = " ".join(window.split())
        if win_start > 0:
            idx = flat.lower().find(q)
            if idx > 24:
                return "…" + flat[idx - 24 :].lstrip()
            return "…" + flat.lstrip()
        clean_text = window

    flat = " ".join(clean_text.split())
    if not q:
        return flat
    idx = flat.lower().find(q)
    if idx <= 24:
        return flat
    start = max(0, idx - 24)
    return "…" + flat[start:].lstrip()


class ClipRow(QWidget):
    """One history entry: leading tile · title + meta · trailing hints / hover actions."""

    activated = pyqtSignal(int, bool)  # (clip_id, shift_held)
    copy_requested = pyqtSignal(int)
    pin_requested = pyqtSignal(int)
    preview_requested = pyqtSignal(int)
    delete_requested = pyqtSignal(int)
    hovered_changed = pyqtSignal(object, bool)

    TEXT_HEIGHT = 50
    IMAGE_HEIGHT = 64

    def __init__(
        self,
        item: ClipItem,
        *,
        palette: Palette,
        lang: str,
        index_number: int | None = None,
        active_in_clipboard: bool = False,
        thumb_path: Path | None = None,
        image_path: Path | None = None,
        search_query: str = "",
        now: float | None = None,
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self.item = item
        self.palette_tokens = palette
        self.lang = lang
        self._selected = False
        self._hovered = False
        self._active = active_in_clipboard
        self._press_pos: QPoint | None = None
        self._platform: str | None = None
        self._is_short = False
        if item.kind == "text" and item.subtype == "url" and item.text_content:
            url = item.text_content.strip()
            self._platform = platform_of(url)
            res = clean_url(url) if self._platform else None
            self._is_short = bool(res and res.kind == "short")

        self.setObjectName("ClipRow")
        self.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        self.setAttribute(Qt.WidgetAttribute.WA_Hover, True)
        self.setProperty("selected", False)
        self.setProperty("hovered", False)
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.setFixedHeight(self.IMAGE_HEIGHT if item.kind == "image" else self.TEXT_HEIGHT)
        self.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Fixed)

        self._flash_timer: QTimer | None = None
        self._tooltip_ready = False
        self.actions: QWidget | None = None
        self.copy_btn: HoverTintButton | None = None
        self.pin_btn: HoverTintButton | None = None

        root = QHBoxLayout(self)
        root.setContentsMargins(8, 0, 8, 0)
        root.setSpacing(11)
        self._root_layout = root

        root.addWidget(self._build_tile(thumb_path, image_path), 0, Qt.AlignmentFlag.AlignVCenter)

        # Title + meta
        col = QVBoxLayout()
        col.setContentsMargins(0, 0, 0, 0)
        col.setSpacing(2)
        self.primary = ElidedLabel()
        self.primary.setObjectName("RowPrimary")
        self.primary.set_full_text(self._primary_text(search_query))
        if item.kind == "text" and item.subtype in ("code", "url", "color", "email"):
            self.primary.setFont(choose_mono_font(9.5))
            self.primary.set_ltr_text(True)
        elif item.kind == "image":
            self.primary.set_ltr_text(True)
        col.addStretch(1)
        col.addWidget(self.primary)

        meta_row = QHBoxLayout()
        meta_row.setContentsMargins(0, 0, 0, 0)
        meta_row.setSpacing(0)
        self.meta_accent = QLabel()
        self.meta_accent.setObjectName("RowMetaAccent")
        meta_row.addWidget(self.meta_accent)
        self.meta = ElidedLabel(self._meta_text(now))
        self.meta.setObjectName("RowMeta")
        meta_row.addWidget(self.meta, 1)
        col.addLayout(meta_row)
        col.addStretch(1)
        root.addLayout(col, 1)

        # Trailing: quiet indicators (pin, number) ↔ actions built lazily on selection
        self.indicators = QWidget()
        ind = QHBoxLayout(self.indicators)
        ind.setContentsMargins(0, 0, 0, 0)
        ind.setSpacing(6)
        if item.pinned:
            pin_lbl = QLabel()
            pin_lbl.setPixmap(render_svg_pixmap("pin_filled", palette.accent, 13))
            pin_lbl.setToolTip(tr("tooltip_pinned", lang))
            ind.addWidget(pin_lbl)
        self.number_cap: Keycap | None = None
        if index_number is not None and 1 <= index_number <= 9:
            self.number_cap = Keycap(str(index_number))
            self.number_cap.setVisible(False)
            ind.addWidget(self.number_cap)
        root.addWidget(self.indicators, 0, Qt.AlignmentFlag.AlignVCenter)

        self.setAccessibleName(self.primary.full_text()[:120])
        self._refresh_accent()

    def _ensure_actions(self) -> None:
        if self.actions is not None:
            return
        item, p, lang = self.item, self.palette_tokens, self.lang
        self.actions = QWidget(self)
        act = QHBoxLayout(self.actions)
        act.setContentsMargins(0, 0, 0, 0)
        act.setSpacing(1)
        if item.kind == "text" and item.subtype == "url" and item.text_content:
            url_btn = HoverTintButton("external_link", p.text_muted, p.text_primary, 15)
            url_btn.setObjectName("RowActionBtn")
            url_btn.setToolTip(tr("tooltip_open_url", lang))
            url_btn.setAccessibleName(tr("tooltip_open_url", lang))
            url_btn.clicked.connect(self._open_url)
            act.addWidget(url_btn)
        self.copy_btn = HoverTintButton("copy", p.text_muted, p.text_primary, 15)
        self.copy_btn.setObjectName("RowActionBtn")
        self.copy_btn.setToolTip(tr("tooltip_copy", lang))
        self.copy_btn.setAccessibleName(tr("tooltip_copy", lang))
        self.copy_btn.clicked.connect(lambda: self.copy_requested.emit(self.item.id))
        act.addWidget(self.copy_btn)

        self.pin_btn = HoverTintButton(
            "pin_filled" if item.pinned else "pin",
            p.accent if item.pinned else p.text_muted,
            p.accent if item.pinned else p.text_primary,
            15,
        )
        self.pin_btn.setObjectName("RowActionBtn")
        pin_tip = tr("tooltip_unpin" if item.pinned else "tooltip_pin", lang)
        self.pin_btn.setToolTip(pin_tip)
        self.pin_btn.setAccessibleName(pin_tip)
        self.pin_btn.clicked.connect(lambda: self.pin_requested.emit(self.item.id))
        act.addWidget(self.pin_btn)

        prev_btn = HoverTintButton("eye", p.text_muted, p.text_primary, 15)
        prev_btn.setObjectName("RowActionBtn")
        prev_btn.setToolTip(tr("tooltip_preview", lang))
        prev_btn.setAccessibleName(tr("tooltip_preview", lang))
        prev_btn.clicked.connect(lambda: self.preview_requested.emit(self.item.id))
        act.addWidget(prev_btn)

        del_btn = HoverTintButton("trash", p.text_muted, p.danger, 15)
        del_btn.setObjectName("RowActionBtn")
        del_btn.setToolTip(tr("tooltip_delete", lang))
        del_btn.setAccessibleName(tr("tooltip_delete", lang))
        del_btn.clicked.connect(lambda: self.delete_requested.emit(self.item.id))
        act.addWidget(del_btn)
        self.actions.setVisible(False)
        self._root_layout.addWidget(self.actions, 0, Qt.AlignmentFlag.AlignVCenter)

    # ------------------------------------------------------------------ build
    def _build_tile(self, thumb_path: Path | None, image_path: Path | None) -> QLabel:
        item, p = self.item, self.palette_tokens
        tile = QLabel()
        tile.setObjectName("RowTile")
        tile.setAlignment(Qt.AlignmentFlag.AlignCenter)
        if item.kind == "image":
            tile.setFixedSize(68, 46)
            src = thumb_path if (thumb_path and thumb_path.exists()) else image_path
            pix = _cover_pixmap(src, 68, 46, 6) if (src and src.exists()) else None
            if pix is not None:
                tile.setPixmap(pix)
            else:
                tile.setPixmap(render_svg_pixmap("image", p.text_muted, 18))
            return tile

        tile.setFixedSize(32, 32)
        if item.subtype == "url" and self._platform:
            mark = render_platform_pixmap(self._platform, p.text_primary, 18)
            if mark is not None:
                tile.setPixmap(mark)
                return tile
        if item.subtype == "color" and item.text_content:
            color = QColor(item.text_content.strip())
            if color.isValid():
                tile.setStyleSheet(
                    f"QLabel#RowTile {{ background-color: {color.name(QColor.NameFormat.HexArgb)};"
                    f" border: 1px solid {p.hairline_strong}; border-radius: 7px; }}"
                )
                return tile
        tile.setPixmap(render_svg_pixmap(_KIND_ICON.get(item.subtype, "text"), p.text_secondary, 16))
        return tile

    def _primary_text(self, query: str) -> str:
        item = self.item
        if item.kind == "image":
            return f"{item.image_width} × {item.image_height}"
        text = item.text_content or item.preview_text or ""
        if query.strip():
            return search_snippet(text, query)
        sample = text[:1024].replace("\x00", "")
        for line in sample.splitlines():
            if line.strip():
                return " ".join(line.split())
        return " ".join(sample.split())

    def _meta_text(self, now: float | None) -> str:
        item, lang = self.item, self.lang
        if self._platform:
            kind = PLATFORM_NAMES[self._platform]
            if self._is_short:
                kind += " · " + tr("kind_short_link", lang)
        else:
            kind = tr(_KIND_LABEL.get(item.subtype if item.kind == "text" else "image", "kind_text"), lang)
        parts = [kind]
        if item.trackers_removed > 0:
            parts.append(tr("meta_tracking_removed", lang))
        if item.kind == "image":
            parts.append(format_bytes(item.byte_size, lang))
        elif item.text_content or item.char_count > 0:
            if item.char_count > 0:
                chars, lines = item.char_count, max(1, item.line_count)
            else:
                chars, lines = text_metrics(item.text_content or "")
            if lines > 1:
                parts.append(tr("lines_count", lang, count=lines))
            elif item.subtype == "text" and chars > 60:
                parts.append(tr("chars_count", lang, count=chars))
        parts.append(format_row_time(item.updated_at, lang, now))
        return "  ·  ".join(parts)

    def _tooltip_text(self) -> str:
        """Hover preview: the first lines of the text (escaped) plus the exact time."""
        import html

        when = format_full_datetime(self.item.updated_at, self.lang)
        raw = self.item.text_content or self.item.preview_text
        if self.item.kind != "text" or not raw:
            return when
        sample = raw[:2048].replace("\x00", "").lstrip()
        lines = [ln.rstrip() for ln in sample.splitlines()][:8]
        body = "\n".join(ln[:90] + ("…" if len(ln) > 90 else "") for ln in lines)
        if len(body) > 480:
            body = body[:479] + "…"
        direction = "rtl" if self.lang == "ar" else "ltr"
        return (
            f'<div dir="{direction}" style="white-space:pre-wrap; max-width:380px">{html.escape(body)}</div>'
            f'<div style="color:{self.palette_tokens.text_muted}; margin-top:6px">{html.escape(when)}</div>'
        )

    # ------------------------------------------------------------------ state
    def _refresh_accent(self) -> None:
        if self._flash_timer is not None and self._flash_timer.isActive():
            self.meta_accent.setText(tr("copied_label", self.lang) + "  ·  ")
            self.meta_accent.show()
        elif self._active:
            self.meta_accent.setText(tr("active_in_clipboard", self.lang) + "  ·  ")
            self.meta_accent.show()
        else:
            self.meta_accent.hide()

    def set_active_in_clipboard(self, active: bool) -> None:
        if self._active != active:
            self._active = active
            self._refresh_accent()

    def flash_copied(self) -> None:
        self._ensure_actions()
        if self._flash_timer is None:
            self._flash_timer = QTimer(self)
            self._flash_timer.setSingleShot(True)
            self._flash_timer.setInterval(1400)
            self._flash_timer.timeout.connect(self._end_flash)
        self._flash_timer.start()
        if self.copy_btn is not None:
            self.copy_btn.set_icon_name("check", self.palette_tokens.accent, self.palette_tokens.accent)
        self._refresh_accent()

    def _end_flash(self) -> None:
        p = self.palette_tokens
        if self.copy_btn is not None:
            self.copy_btn.set_icon_name("copy", p.text_muted, p.text_primary)
        self._refresh_accent()

    def set_number_hint_visible(self, visible: bool) -> None:
        if self.number_cap is not None:
            self.number_cap.setVisible(visible)

    def _update_trailing(self) -> None:
        show_actions = self._selected
        if show_actions:
            self._ensure_actions()
        if self.actions is not None:
            self.actions.setVisible(show_actions)
        self.indicators.setVisible(not show_actions)

    def set_selected(self, selected: bool) -> None:
        if self._selected == selected:
            return
        self._selected = selected
        self.setProperty("selected", selected)
        repolish(self)
        self._update_trailing()

    def _set_hovered(self, hovered: bool) -> None:
        if self._hovered == hovered:
            return
        self._hovered = hovered
        self.setProperty("hovered", hovered)
        repolish(self)
        self._update_trailing()
        self.hovered_changed.emit(self, hovered)

    def enterEvent(self, event) -> None:
        if not self._tooltip_ready:
            self._tooltip_ready = True
            self.setToolTip(self._tooltip_text())
        self._set_hovered(True)
        super().enterEvent(event)

    def leaveEvent(self, event) -> None:
        self._set_hovered(False)
        super().leaveEvent(event)

    def _open_url(self) -> None:
        from PyQt6.QtCore import QUrl
        from PyQt6.QtGui import QDesktopServices

        url = QUrl((self.item.text_content or "").strip())
        if url.isValid() and url.scheme().lower() in ("http", "https", "ftp"):
            QDesktopServices.openUrl(url)

    def mousePressEvent(self, event: QMouseEvent) -> None:
        if event.button() == Qt.MouseButton.LeftButton:
            self._press_pos = event.position().toPoint()
            event.accept()
            return
        super().mousePressEvent(event)

    def mouseReleaseEvent(self, event: QMouseEvent) -> None:
        # Activate on release *inside* the row, so a press-and-drag away cancels.
        if event.button() == Qt.MouseButton.LeftButton and self._press_pos is not None:
            self._press_pos = None
            if self.rect().contains(event.position().toPoint()):
                shift = bool(event.modifiers() & Qt.KeyboardModifier.ShiftModifier)
                self.activated.emit(self.item.id, shift)
            event.accept()
            return
        super().mouseReleaseEvent(event)


# --------------------------------------------------------------------------- toggle
class ToggleSwitch(QAbstractButton):
    """Animated on/off switch (replaces checkboxes in Settings)."""

    def __init__(self, palette: Palette, checked: bool = False, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self._p = palette
        self.setCheckable(True)
        self.setChecked(checked)
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.setFixedSize(36, 20)
        self._pos = 1.0 if checked else 0.0
        self._anim = QPropertyAnimation(self, b"knob", self)
        self._anim.setDuration(140)
        self._anim.setEasingCurve(QEasingCurve.Type.OutCubic)
        self.toggled.connect(self._animate)

    def _get_knob(self) -> float:
        return self._pos

    def _set_knob(self, value: float) -> None:
        self._pos = value
        self.update()

    knob = pyqtProperty(float, fget=_get_knob, fset=_set_knob)

    def _animate(self, checked: bool) -> None:
        self._anim.stop()
        self._anim.setStartValue(self._pos)
        self._anim.setEndValue(1.0 if checked else 0.0)
        self._anim.start()

    def sizeHint(self) -> QSize:
        return QSize(36, 20)

    def paintEvent(self, _event: QPaintEvent) -> None:
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        rect = QRectF(0.5, 0.5, self.width() - 1, self.height() - 1)
        off = QColor(self._p.hairline_strong if self._p.is_dark else "#D6D2CB")
        if self._p.is_dark:
            off = QColor(255, 255, 255, 40)
        on = QColor(self._p.accent)
        t = self._pos
        track = QColor(
            int(off.red() + (on.red() - off.red()) * t),
            int(off.green() + (on.green() - off.green()) * t),
            int(off.blue() + (on.blue() - off.blue()) * t),
            int(off.alpha() + (on.alpha() - off.alpha()) * t),
        )
        if not self.isEnabled():
            track.setAlphaF(track.alphaF() * 0.45)
        p.setPen(Qt.PenStyle.NoPen)
        p.setBrush(track)
        p.drawRoundedRect(rect, rect.height() / 2, rect.height() / 2)

        d = rect.height() - 4
        rtl = self.layoutDirection() == Qt.LayoutDirection.RightToLeft
        travel = rect.width() - d - 4
        x = rect.left() + 2 + (travel * (1 - t) if rtl else travel * t)
        p.setBrush(QColor(0, 0, 0, 40))
        p.drawEllipse(QRectF(x, rect.top() + 2.6, d, d))
        p.setBrush(QColor("#FFFFFF"))
        p.drawEllipse(QRectF(x, rect.top() + 2, d, d))
        p.end()


# --------------------------------------------------------------------------- toast
class Toast(QFrame):
    """Floating feedback pill with an optional action (e.g. Undo). Never shifts layout."""

    def __init__(self, parent: QWidget) -> None:
        super().__init__(parent)
        self.setObjectName("Toast")
        self.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        lay = QHBoxLayout(self)
        lay.setContentsMargins(14, 7, 10, 7)
        lay.setSpacing(12)
        self._label = QLabel()
        self._label.setObjectName("ToastText")
        lay.addWidget(self._label)
        self._action = QPushButton()
        self._action.setObjectName("ToastAction")
        self._action.setCursor(Qt.CursorShape.PointingHandCursor)
        self._action.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        self._action.clicked.connect(self._on_action)
        lay.addWidget(self._action)
        self._callback: Callable[[], None] | None = None

        self._effect = QGraphicsOpacityEffect(self)
        self._effect.setOpacity(0.0)
        self.setGraphicsEffect(self._effect)
        self._fade = QPropertyAnimation(self._effect, b"opacity", self)
        self._fade.setDuration(160)
        self._fade.finished.connect(self._on_fade_done)

        self._timer = QTimer(self)
        self._timer.setSingleShot(True)
        self._timer.timeout.connect(self.dismiss)
        self.hide()

    def show_message(
        self,
        message: str,
        *,
        action_text: str | None = None,
        on_action: Callable[[], None] | None = None,
        duration_ms: int = 1800,
    ) -> None:
        self._label.setText(message)
        self._callback = on_action
        self._action.setVisible(bool(action_text))
        self._action.setText(action_text or "")
        self.adjustSize()
        self.reposition()
        self.show()
        self.raise_()
        self._fade.stop()
        self._fade.setStartValue(self._effect.opacity())
        self._fade.setEndValue(1.0)
        self._fade.start()
        self._timer.start(duration_ms)

    def dismiss(self) -> None:
        if not self.isVisible():
            return
        self._timer.stop()
        self._fade.stop()
        self._fade.setStartValue(self._effect.opacity())
        self._fade.setEndValue(0.0)
        self._fade.start()

    def _on_fade_done(self) -> None:
        if self._effect.opacity() <= 0.01:
            self.hide()

    def hideEvent(self, event) -> None:
        # Hidden any way (fade-out, or the window closing mid-toast): drop the action
        # callback now — it can hold large data (e.g. a clip's previous text for Undo).
        self._timer.stop()
        self._fade.stop()
        self._effect.setOpacity(0.0)
        self._callback = None
        super().hideEvent(event)

    def _on_action(self) -> None:
        cb = self._callback
        self._callback = None
        self.dismiss()
        if cb is not None:
            cb()

    def reposition(self, bottom_margin: int = 46) -> None:
        parent = self.parentWidget()
        if parent is None:
            return
        self.adjustSize()
        x = (parent.width() - self.width()) // 2
        y = parent.height() - self.height() - bottom_margin
        self.move(QPoint(x, y))


# --------------------------------------------------------------------------- recorder
class KeySequenceRecorder(QPushButton):
    """Click-and-press shortcut recorder supporting Super/Ctrl/Alt/Shift."""

    shortcut_changed = pyqtSignal(str)

    def __init__(
        self,
        initial: str = "",
        *,
        allow_empty: bool = False,
        require_modifier: bool = False,
        lang: str = "ar",
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self.setObjectName("ShortcutRecorder")
        self.setFont(choose_mono_font(9.5))
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.setLayoutDirection(Qt.LayoutDirection.LeftToRight)
        self.allow_empty = allow_empty
        self.require_modifier = require_modifier
        self.lang = lang
        self._recording = False
        self._shortcut = normalize_shortcut(initial)
        self.clicked.connect(self._start_recording)
        self._refresh_label()

    @property
    def shortcut(self) -> str:
        return self._shortcut

    def set_shortcut(self, value: str) -> None:
        self._shortcut = normalize_shortcut(value)
        self._stop_recording(emit=False)
        self._refresh_label()

    def _start_recording(self) -> None:
        self._recording = True
        self.setProperty("recording", True)
        repolish(self)
        self._refresh_label()
        self.setFocus(Qt.FocusReason.MouseFocusReason)
        self.grabKeyboard()

    def _stop_recording(self, emit: bool = False) -> None:
        if self._recording:
            self._recording = False
            self.releaseKeyboard()
            self.setProperty("recording", False)
            repolish(self)
        self._refresh_label()
        if emit:
            self.shortcut_changed.emit(self._shortcut)

    def _refresh_label(self) -> None:
        empty = not self._recording and not self._shortcut
        if self.property("empty") != empty:
            self.setProperty("empty", empty)
            repolish(self)
        if self._recording:
            self.setText(tr("recorder_press_keys", self.lang))
        elif self._shortcut:
            self.setText(format_shortcut_display(self._shortcut).replace("+", " + "))
        else:
            self.setText(tr("recorder_empty", self.lang))

    def keyPressEvent(self, event: QKeyEvent) -> None:
        if not self._recording:
            super().keyPressEvent(event)
            return
        event.accept()
        if event.key() == Qt.Key.Key_Escape and event.modifiers() == Qt.KeyboardModifier.NoModifier:
            self._stop_recording(emit=False)
            return
        if (
            self.allow_empty
            and event.key() in (Qt.Key.Key_Backspace, Qt.Key.Key_Delete)
            and event.modifiers() == Qt.KeyboardModifier.NoModifier
        ):
            self._shortcut = ""
            self._stop_recording(emit=True)
            return
        seq = key_event_to_shortcut(event)
        if not seq:
            return
        if self.require_modifier and "+" not in seq and not (seq.startswith("F") and seq[1:].isdigit()):
            return
        self._shortcut = seq
        self._stop_recording(emit=True)

    def focusOutEvent(self, event) -> None:
        if self._recording:
            self._stop_recording(emit=False)
        super().focusOutEvent(event)

    def hideEvent(self, event) -> None:
        if self._recording:
            self._stop_recording(emit=False)
        super().hideEvent(event)


# --------------------------------------------------------------------------- confirm
class ConfirmDialog(QDialog):
    """Small themed confirmation dialog (replaces unstyled QMessageBox)."""

    def __init__(
        self,
        parent: QWidget | None,
        palette: Palette,
        lang: str,
        title: str,
        body: str,
        confirm_text: str,
        *,
        destructive: bool = True,
        show_cancel: bool = True,
    ) -> None:
        super().__init__(parent)
        self.setWindowTitle(title)
        self.setModal(True)
        self.setStyleSheet(dialog_qss(palette))
        self.setLayoutDirection(
            Qt.LayoutDirection.RightToLeft if lang == "ar" else Qt.LayoutDirection.LeftToRight
        )
        self.setFixedWidth(400)

        root = QVBoxLayout(self)
        root.setContentsMargins(22, 20, 22, 18)
        root.setSpacing(8)
        t = QLabel(title)
        t.setObjectName("PageTitle")
        t.setStyleSheet("font-size: 15px;")
        t.setWordWrap(True)
        root.addWidget(t)
        b = QLabel(body)
        b.setObjectName("PageSubtitle")
        b.setWordWrap(True)
        b.setTextFormat(Qt.TextFormat.PlainText)
        root.addWidget(b)
        root.addSpacing(12)

        row = QHBoxLayout()
        row.setSpacing(8)
        row.addStretch(1)
        ok = QPushButton(confirm_text)
        ok.setObjectName("DangerSolidBtn" if destructive else "PrimaryBtn")
        ok.clicked.connect(self.accept)
        if show_cancel:
            cancel = QPushButton(tr("btn_cancel", lang))
            cancel.clicked.connect(self.reject)
            row.addWidget(cancel)
            # Destructive actions default to the safe choice.
            (cancel if destructive else ok).setDefault(True)
            (cancel if destructive else ok).setFocus()
        else:
            ok.setDefault(True)
            ok.setFocus()
        row.addWidget(ok)
        root.addLayout(row)

    @classmethod
    def ask(
        cls,
        parent: QWidget | None,
        palette: Palette,
        lang: str,
        title: str,
        body: str,
        confirm_text: str,
        *,
        destructive: bool = True,
        show_cancel: bool = True,
    ) -> bool:
        dlg = cls(parent, palette, lang, title, body, confirm_text, destructive=destructive, show_cancel=show_cancel)
        return dlg.exec() == QDialog.DialogCode.Accepted


__all__ = [
    "ClipRow",
    "ConfirmDialog",
    "ElidedLabel",
    "HoverTintButton",
    "KeySequenceRecorder",
    "Keycap",
    "Toast",
    "ToggleSwitch",
    "key_event_to_digit_slot",
    "key_event_to_shortcut",
    "keycap_hint",
    "repolish",
    "search_snippet",
]
