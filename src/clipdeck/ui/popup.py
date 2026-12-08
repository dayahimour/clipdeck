"""The ClipDeck window: a search-first, keyboard-first list of clipboard history."""

from __future__ import annotations

import time
from typing import Callable, Iterable

from PyQt6 import sip
from PyQt6.QtCore import (
    QEasingCurve,
    QEvent,
    QPoint,
    QPropertyAnimation,
    QRectF,
    QSize,
    Qt,
    QTimer,
    pyqtSignal,
)
from PyQt6.QtGui import (
    QAction,
    QColor,
    QCursor,
    QGuiApplication,
    QKeyEvent,
    QMouseEvent,
    QPainter,
    QPaintEvent,
    QPen,
    QPixmap,
)
from PyQt6.QtWidgets import (
    QApplication,
    QFrame,
    QHBoxLayout,
    QLabel,
    QLineEdit,
    QMenu,
    QPushButton,
    QScrollArea,
    QVBoxLayout,
    QWidget,
)

from clipdeck.config import AppConfig
from clipdeck.i18n import section_key, tr
from clipdeck.linkclean import has_cleanable_links
from clipdeck.storage import ClipItem, ClipStorage
from clipdeck.ui.theme import (
    Palette,
    build_popup_qss,
    choose_ui_font,
    format_shortcut_display,
    get_palette,
    render_svg_icon,
    render_svg_pixmap,
)
from clipdeck.ui.widgets import (
    ClipRow,
    ConfirmDialog,
    Toast,
    key_event_to_digit_slot,
    key_event_to_shortcut,
    keycap_hint,
    repolish,
)

FILTERS = ("all", "pinned", "text", "image")
_FILTER_LABELS = {"all": "filter_all", "pinned": "filter_pinned", "text": "filter_text", "image": "filter_images"}
_SECTION_LABELS = {
    "pinned": "section_pinned",
    "today": "section_today",
    "yesterday": "section_yesterday",
    "week": "section_week",
    "older": "section_older",
}


class ClipPopupWindow(QWidget):
    """Frameless floating window with search, filters and a lazily rendered history list."""

    item_activate_requested = pyqtSignal(int, bool)  # (clip_id, auto_paste)
    copy_only_requested = pyqtSignal(int)
    copy_original_requested = pyqtSignal(int)
    copy_clean_text_requested = pyqtSignal(int)
    pin_requested = pyqtSignal(int)
    preview_requested = pyqtSignal(int)
    edit_requested = pyqtSignal(int)
    delete_requested = pyqtSignal(int)
    clear_unpinned_requested = pyqtSignal()
    pause_toggle_requested = pyqtSignal()
    settings_requested = pyqtSignal()
    quit_requested = pyqtSignal()
    popup_hidden = pyqtSignal()

    CARD_WIDTH = 440
    CARD_HEIGHT = 560
    SHADOW_MARGIN = 18
    RADIUS = 12
    PAGE_SIZE = 40
    FETCH_LIMIT = 2600

    def __init__(
        self,
        storage: ClipStorage,
        config: AppConfig,
        parent: QWidget | None = None,
        *,
        compositing: bool = True,
    ) -> None:
        super().__init__(parent)
        self.storage = storage
        self.config = config
        self.palette_tokens: Palette = get_palette(config.theme)
        self._compositing = compositing
        self._margin = self.SHADOW_MARGIN if compositing else 0
        self._radius = self.RADIUS if compositing else 0
        self._shadow_cache: QPixmap | None = None

        self._active_filter = "all"
        self._paused = False
        self._keep_open = False
        self._active_clipboard_hash: str | None = None
        self._items: list[ClipItem] = []
        self._rendered = 0
        self._rows: list[ClipRow] = []
        self._last_section: str | None = None
        self._selected_index = -1
        self._modal_depth = 0
        self._drag_offset: QPoint | None = None
        self._numbers_visible = False
        self._nav_cursor_pos = QPoint(-1, -1)
        self._hidden_ids_provider: Callable[[], Iterable[int]] = lambda: ()
        self._load_more_lbl: QLabel | None = None
        self._app_filter_installed = False

        self.setObjectName("PopupRoot")
        self.setWindowFlags(
            Qt.WindowType.FramelessWindowHint | Qt.WindowType.WindowStaysOnTopHint | Qt.WindowType.Tool
        )
        self.setWindowTitle("ClipDeck")
        if compositing:
            self.setAttribute(Qt.WidgetAttribute.WA_TranslucentBackground, True)
        self.setFixedSize(self.CARD_WIDTH + 2 * self._margin, self.CARD_HEIGHT + 2 * self._margin)

        self._search_timer = QTimer(self)
        self._search_timer.setSingleShot(True)
        self._search_timer.setInterval(90)
        self._search_timer.timeout.connect(lambda: self.refresh_list(reset_scroll=True))

        self._fade = QPropertyAnimation(self, b"windowOpacity", self)
        self._fade.setDuration(110)
        self._fade.setEasingCurve(QEasingCurve.Type.OutCubic)

        self._build_ui()
        self.apply_config(config)

    def _set_app_event_filter(self, enabled: bool) -> None:
        """Attach global QApplication event filter ONLY while visible — zero Python overhead when hidden."""
        if enabled == self._app_filter_installed:
            return
        app = QApplication.instance()
        if app is None:
            return
        if enabled:
            app.installEventFilter(self)
            self._app_filter_installed = True
        else:
            app.removeEventFilter(self)
            self._app_filter_installed = False

    # ------------------------------------------------------------------ public api
    @property
    def keep_open(self) -> bool:
        return self._keep_open

    def set_hidden_ids_provider(self, provider: Callable[[], Iterable[int]]) -> None:
        """IDs to hide from the list (e.g. items pending deletion, still undoable)."""
        self._hidden_ids_provider = provider

    # ------------------------------------------------------------------ build
    def _build_ui(self) -> None:
        outer = QVBoxLayout(self)
        outer.setContentsMargins(self._margin, self._margin, self._margin, self._margin)
        outer.setSpacing(0)

        self.body = QWidget()
        self.body.setObjectName("PopupBody")
        outer.addWidget(self.body)
        lay = QVBoxLayout(self.body)
        lay.setContentsMargins(0, 0, 0, 0)
        lay.setSpacing(0)

        # Header: search field + overflow menu (also the drag handle)
        self.header = QWidget()
        self.header.installEventFilter(self)
        h = QHBoxLayout(self.header)
        h.setContentsMargins(16, 12, 10, 8)
        h.setSpacing(10)
        self.search_icon = QLabel()
        self.search_icon.setFixedSize(18, 18)
        h.addWidget(self.search_icon)
        self.search_input = QLineEdit()
        self.search_input.setObjectName("SearchInput")
        self.search_input.setFixedHeight(30)
        self.search_input.setClearButtonEnabled(False)
        self.search_input.textChanged.connect(self._on_search_changed)
        self.search_input.installEventFilter(self)
        h.addWidget(self.search_input, 1)
        self.more_btn = QPushButton()
        self.more_btn.setObjectName("GhostIconBtn")
        self.more_btn.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        self.more_btn.setCursor(Qt.CursorShape.PointingHandCursor)
        self.more_btn.setIconSize(QSize(16, 16))
        self.more_btn.clicked.connect(self._show_more_menu)
        h.addWidget(self.more_btn)
        lay.addWidget(self.header)

        # Filter tabs
        tabs = QWidget()
        t = QHBoxLayout(tabs)
        t.setContentsMargins(12, 0, 12, 8)
        t.setSpacing(2)
        self._filter_buttons: dict[str, QPushButton] = {}
        for key in FILTERS:
            btn = QPushButton()
            btn.setObjectName("FilterTab")
            btn.setFocusPolicy(Qt.FocusPolicy.NoFocus)
            btn.setCursor(Qt.CursorShape.PointingHandCursor)
            btn.clicked.connect(lambda _c=False, k=key: self.set_filter(k))
            self._filter_buttons[key] = btn
            t.addWidget(btn)
        t.addStretch(1)
        lay.addWidget(tabs)

        # Paused strip
        strip_wrap = QWidget()
        sw = QVBoxLayout(strip_wrap)
        sw.setContentsMargins(12, 0, 12, 8)
        self.status_strip = QFrame()
        self.status_strip.setObjectName("StatusStrip")
        s = QHBoxLayout(self.status_strip)
        s.setContentsMargins(10, 6, 6, 6)
        s.setSpacing(8)
        self.status_icon = QLabel()
        s.addWidget(self.status_icon)
        self.status_text = QLabel()
        self.status_text.setObjectName("StatusStripText")
        self.status_text.setWordWrap(True)
        s.addWidget(self.status_text, 1)
        self.resume_btn = QPushButton()
        self.resume_btn.setObjectName("InlineLinkBtn")
        self.resume_btn.setCursor(Qt.CursorShape.PointingHandCursor)
        self.resume_btn.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        self.resume_btn.clicked.connect(self.pause_toggle_requested.emit)
        s.addWidget(self.resume_btn)
        sw.addWidget(self.status_strip)
        self.status_wrap = strip_wrap
        self.status_wrap.hide()
        lay.addWidget(strip_wrap)

        lay.addWidget(self._hairline())

        # List
        self.scroll_area = QScrollArea()
        self.scroll_area.setObjectName("ClipsScroll")
        self.scroll_area.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        self.scroll_area.setWidgetResizable(True)
        self.scroll_area.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        self.scroll_area.setFrameShape(QFrame.Shape.NoFrame)
        self.scroll_area.verticalScrollBar().valueChanged.connect(self._on_scrolled)
        self.clips_container = QWidget()
        self.clips_container.setObjectName("ClipsContainer")
        self.clips_layout = QVBoxLayout(self.clips_container)
        self.clips_layout.setContentsMargins(8, 6, 8, 8)
        self.clips_layout.setSpacing(1)
        self.clips_layout.addStretch(1)
        self.scroll_area.setWidget(self.clips_container)
        lay.addWidget(self.scroll_area, 1)

        lay.addWidget(self._hairline())

        # Footer
        footer = QWidget()
        footer.setObjectName("Footer")
        f = QHBoxLayout(footer)
        f.setContentsMargins(16, 8, 14, 9)
        f.setSpacing(14)
        self.footer_status = QLabel()
        self.footer_status.setObjectName("FooterStatus")
        f.addWidget(self.footer_status)
        f.addStretch(1)
        self.hints_box = QWidget()
        self.hints_lay = QHBoxLayout(self.hints_box)
        self.hints_lay.setContentsMargins(0, 0, 0, 0)
        self.hints_lay.setSpacing(12)
        f.addWidget(self.hints_box)
        lay.addWidget(footer)

        self.toast = Toast(self.body)

    @staticmethod
    def _hairline() -> QFrame:
        line = QFrame()
        line.setObjectName("Hairline")
        line.setFixedHeight(1)
        return line

    # ------------------------------------------------------------------ painting
    def resizeEvent(self, event) -> None:
        self._shadow_cache = None
        super().resizeEvent(event)

    def _build_shadow(self) -> QPixmap:
        dpr = self.devicePixelRatioF() or 1.0
        pix = QPixmap(int(self.width() * dpr), int(self.height() * dpr))
        pix.setDevicePixelRatio(dpr)
        pix.fill(Qt.GlobalColor.transparent)
        p = QPainter(pix)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        p.setPen(Qt.PenStyle.NoPen)
        m = self._margin
        base = QRectF(m, m + 5, self.width() - 2 * m, self.height() - 2 * m)
        peak = self.palette_tokens.shadow_alpha
        steps = m
        for i in range(steps, 0, -1):
            t = i / steps
            alpha = int(peak * (1 - t) ** 2.2 / steps * 2.4)
            if alpha <= 0:
                continue
            p.setBrush(QColor(0, 0, 0, alpha))
            r = base.adjusted(-i * 0.9, -i * 0.7, i * 0.9, i * 0.9)
            p.drawRoundedRect(r, self._radius + i * 0.8, self._radius + i * 0.8)
        p.end()
        return pix

    def paintEvent(self, event: QPaintEvent) -> None:
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        if self._compositing:
            if self._shadow_cache is None:
                self._shadow_cache = self._build_shadow()
            p.drawPixmap(0, 0, self._shadow_cache)
        m = self._margin
        rect = QRectF(m + 0.5, m + 0.5, self.width() - 2 * m - 1, self.height() - 2 * m - 1)
        p.setBrush(QColor(self.palette_tokens.window_bg))
        border = QColor(self.palette_tokens.hairline_strong if self.palette_tokens.is_dark else "#00000024")
        if self.palette_tokens.is_dark:
            border = QColor(255, 255, 255, 30)
        p.setPen(QPen(border, 1))
        p.drawRoundedRect(rect, self._radius, self._radius)
        p.end()

    # ------------------------------------------------------------------ config & visuals
    def apply_config(self, config: AppConfig) -> None:
        self.config = config
        self.palette_tokens = get_palette(config.theme)
        self._shadow_cache = None
        p = self.palette_tokens
        lang = config.language
        rtl = lang == "ar"

        self.setFont(choose_ui_font(lang, 10))
        self.setLayoutDirection(Qt.LayoutDirection.RightToLeft if rtl else Qt.LayoutDirection.LeftToRight)
        self.setStyleSheet(build_popup_qss(p))

        self.search_icon.setPixmap(render_svg_pixmap("search", p.text_muted, 18))
        self.search_input.setPlaceholderText(tr("search_placeholder", lang))
        self.more_btn.setIcon(render_svg_icon("more", p.text_secondary, 16))
        self.more_btn.setToolTip(tr("tooltip_more", lang))
        self.more_btn.setAccessibleName(tr("tooltip_more", lang))
        self.status_icon.setPixmap(render_svg_pixmap("pause", p.accent, 14))
        self.status_text.setText(tr("status_paused", lang))
        self.resume_btn.setText(tr("status_resume", lang))
        for key, btn in self._filter_buttons.items():
            btn.setText(tr(_FILTER_LABELS[key], lang))

        self._update_filter_tabs()
        self._update_pause_visuals()
        self._rebuild_hints()
        self.refresh_list(reset_scroll=True)
        self.update()

    def _rebuild_hints(self) -> None:
        while self.hints_lay.count():
            w = self.hints_lay.takeAt(0).widget()
            if w is not None:
                w.deleteLater()
        lang = self.config.language
        if self.config.auto_paste and not self._keep_open:
            self.hints_lay.addWidget(keycap_hint("↵", tr("hint_paste", lang)))
            self.hints_lay.addWidget(keycap_hint("Shift ↵", tr("hint_copy_only", lang)))
        else:
            self.hints_lay.addWidget(keycap_hint("↵", tr("hint_copy", lang)))
        self.hints_lay.addWidget(keycap_hint("Ctrl", tr("hint_quick", lang)))

    def _update_footer_status(self) -> None:
        lang = self.config.language
        parts = [tr("footer_items", lang, count=len(self._items))]
        if self._keep_open:
            parts.append(tr("footer_keep_open", lang))
        self.footer_status.setText("  ·  ".join(parts))

    def _update_filter_tabs(self) -> None:
        for key, btn in self._filter_buttons.items():
            btn.setProperty("active", key == self._active_filter)
            repolish(btn)

    def set_paused(self, paused: bool) -> None:
        self._paused = bool(paused)
        self._update_pause_visuals()

    def _update_pause_visuals(self) -> None:
        self.status_wrap.setVisible(self._paused)

    def set_keep_open(self, keep: bool) -> None:
        self._keep_open = bool(keep)
        self._rebuild_hints()
        self._update_footer_status()

    # ------------------------------------------------------------------ menus
    def _show_more_menu(self) -> None:
        lang = self.config.language
        p = self.palette_tokens
        menu = QMenu(self)
        menu.setLayoutDirection(self.layoutDirection())

        keep = QAction(tr("menu_keep_open", lang), menu)
        keep.setCheckable(True)
        keep.setChecked(self._keep_open)
        keep.toggled.connect(self.set_keep_open)
        menu.addAction(keep)

        pause = QAction(
            render_svg_icon("play" if self._paused else "pause", p.text_secondary, 16),
            tr("menu_resume" if self._paused else "menu_pause", lang),
            menu,
        )
        pause.triggered.connect(self.pause_toggle_requested.emit)
        menu.addAction(pause)
        menu.addSeparator()

        clear = QAction(render_svg_icon("trash", p.text_secondary, 16), tr("menu_clear_unpinned", lang), menu)
        clear.triggered.connect(self._request_clear_unpinned)
        menu.addAction(clear)

        settings = QAction(render_svg_icon("settings", p.text_secondary, 16), tr("menu_settings", lang), menu)
        settings.setShortcut(self.config.shortcuts.open_settings.replace("Super", "Meta"))
        settings.setShortcutVisibleInContextMenu(True)
        settings.triggered.connect(self.settings_requested.emit)
        menu.addAction(settings)
        menu.addSeparator()

        quit_act = QAction(tr("menu_quit", lang), menu)
        quit_act.triggered.connect(self.quit_requested.emit)
        menu.addAction(quit_act)

        self._exec_menu(menu, self.more_btn.mapToGlobal(QPoint(0, self.more_btn.height() + 4)))

    def _exec_menu(self, menu: QMenu, pos: QPoint) -> None:
        self.enter_modal()
        try:
            menu.exec(pos)
        finally:
            self.exit_modal()
            menu.deleteLater()

    def _show_row_menu(self, row: ClipRow, global_pos: QPoint) -> None:
        lang = self.config.language
        p = self.palette_tokens
        cid = row.item.id
        menu = QMenu(self)
        menu.setLayoutDirection(self.layoutDirection())
        if self.config.auto_paste:
            a = QAction(tr("hint_paste", lang), menu)
            a.triggered.connect(lambda: self.item_activate_requested.emit(cid, True))
            menu.addAction(a)
        c = QAction(render_svg_icon("copy", p.text_secondary, 16), tr("btn_copy", lang), menu)
        c.triggered.connect(lambda: self.copy_only_requested.emit(cid))
        menu.addAction(c)
        if row.item.original_text:
            o = QAction(render_svg_icon("link", p.text_secondary, 16), tr("menu_copy_original", lang), menu)
            o.triggered.connect(lambda: self.copy_original_requested.emit(cid))
            menu.addAction(o)
        elif row.item.kind == "text" and row.item.subtype != "url":
            # Free text that contains trackable links: offer a cleaned copy (early-exit bounded scan).
            full_item = self.storage.get_item(cid) or row.item
            if full_item.text_content and has_cleanable_links(full_item.text_content):
                t = QAction(render_svg_icon("link", p.text_secondary, 16), tr("menu_copy_clean_text", lang), menu)
                t.triggered.connect(lambda: self.copy_clean_text_requested.emit(cid))
                menu.addAction(t)
        pin = QAction(
            render_svg_icon("pin", p.text_secondary, 16),
            tr("tooltip_unpin" if row.item.pinned else "tooltip_pin", lang),
            menu,
        )
        pin.triggered.connect(lambda: self.pin_requested.emit(cid))
        menu.addAction(pin)
        pv = QAction(render_svg_icon("eye", p.text_secondary, 16), tr("tooltip_preview", lang), menu)
        pv.triggered.connect(lambda: self.preview_requested.emit(cid))
        menu.addAction(pv)
        if row.item.kind == "text":
            ed = QAction(render_svg_icon("edit", p.text_secondary, 16), tr("menu_edit", lang), menu)
            ed.triggered.connect(lambda: self.edit_requested.emit(cid))
            menu.addAction(ed)
        menu.addSeparator()
        d = QAction(render_svg_icon("trash", p.danger, 16), tr("tooltip_delete", lang), menu)
        d.triggered.connect(lambda: self.delete_requested.emit(cid))
        menu.addAction(d)
        self._exec_menu(menu, global_pos)

    # ------------------------------------------------------------------ filters & search
    def set_filter(self, kind_filter: str) -> None:
        if kind_filter not in FILTERS or kind_filter == self._active_filter:
            return
        self._active_filter = kind_filter
        self._update_filter_tabs()
        self.refresh_list(reset_scroll=True)

    def cycle_filter(self, reverse: bool = False) -> None:
        idx = FILTERS.index(self._active_filter)
        self.set_filter(FILTERS[(idx + (-1 if reverse else 1)) % len(FILTERS)])

    def _on_search_changed(self, _text: str) -> None:
        self._search_timer.start()

    # ------------------------------------------------------------------ feedback
    def show_toast(
        self,
        message: str,
        *,
        action_text: str | None = None,
        on_action: Callable[[], None] | None = None,
        duration_ms: int = 1800,
    ) -> None:
        self.toast.show_message(message, action_text=action_text, on_action=on_action, duration_ms=duration_ms)

    def set_active_clipboard_hash(self, content_hash: str | None) -> None:
        self._active_clipboard_hash = content_hash
        for row in self._rows:
            row.set_active_in_clipboard(bool(content_hash and row.item.content_hash == content_hash))

    def mark_item_copied(self, clip_id: int, content_hash: str | None) -> None:
        self.set_active_clipboard_hash(content_hash)
        for row in self._rows:
            if row.item.id == clip_id:
                row.flash_copied()
                break

    def enter_modal(self) -> None:
        self._modal_depth += 1

    def exit_modal(self) -> None:
        self._modal_depth = max(0, self._modal_depth - 1)

    # ------------------------------------------------------------------ show / hide
    def open_popup(self) -> None:
        self.search_input.blockSignals(True)
        self.search_input.clear()
        self.search_input.blockSignals(False)
        self._search_timer.stop()
        if self._active_filter != "all":
            self._active_filter = "all"
            self._update_filter_tabs()
        self.refresh_list(reset_scroll=True, reset_selection=True)
        self._position_on_screen()
        self.setWindowOpacity(0.0)
        self.show()
        self.raise_()
        self.activateWindow()
        self.search_input.setFocus(Qt.FocusReason.ActiveWindowFocusReason)
        self._fade.stop()
        self._fade.setStartValue(0.0)
        self._fade.setEndValue(1.0)
        self._fade.start()

    def showEvent(self, event) -> None:
        self._set_app_event_filter(True)
        super().showEvent(event)

    def hideEvent(self, event) -> None:
        self._set_app_event_filter(False)
        self._set_number_hints(False)
        self.toast.hide()
        super().hideEvent(event)
        self.popup_hidden.emit()

    def closeEvent(self, event) -> None:
        self._set_app_event_filter(False)
        super().closeEvent(event)

    def release_cached_resources(self) -> None:
        """Drop rendered row widgets and the item list (every open rebuilds them anyway)."""
        self._clear_list()
        self._items.clear()

    def _position_on_screen(self) -> None:
        cursor_pos = QCursor.pos()
        screen = QGuiApplication.screenAt(cursor_pos) or QGuiApplication.primaryScreen()
        if screen is None:
            return
        avail = screen.availableGeometry()
        w, h = self.width(), self.height()
        mode = self.config.popup_position
        if mode == "center":
            x = avail.x() + (avail.width() - w) // 2
            y = avail.y() + (avail.height() - h) // 2
        elif mode == "top_center":
            x = avail.x() + (avail.width() - w) // 2
            y = avail.y() + int(avail.height() * 0.12)
        else:
            x = cursor_pos.x() - w // 2
            y = cursor_pos.y() + 12 - self._margin
            if y + h > avail.bottom():
                y = cursor_pos.y() - h - 8 + self._margin
        x = max(avail.left() - self._margin, min(x, avail.right() - w + 1 + self._margin))
        y = max(avail.top() - self._margin, min(y, avail.bottom() - h + 1 + self._margin))
        self.move(QPoint(x, y))

    # ------------------------------------------------------------------ list
    def refresh_list(self, *, reset_scroll: bool = False, reset_selection: bool = False) -> None:
        """Reload items from storage and re-render the first page(s)."""
        prev_id = None if reset_selection else self.selected_item_id()
        prev_index = 0 if reset_selection else max(0, self._selected_index)
        scroll_val = 0 if reset_scroll else self.scroll_area.verticalScrollBar().value()
        keep_rendered = 0 if reset_scroll else self._rendered

        self._nav_cursor_pos = QCursor.pos()
        self._clear_list()
        query = self.search_input.text()
        self._items = self.storage.list_items(
            search=query,
            kind_filter=self._active_filter,
            limit=self.FETCH_LIMIT,
            exclude_ids=self._hidden_ids_provider(),
            summary_only=True,
        )
        self._update_footer_status()

        if not self._items:
            self._selected_index = -1
            self.clips_layout.insertWidget(self.clips_layout.count() - 1, self._build_empty_state(query))
            return

        target = max(self.PAGE_SIZE, keep_rendered)
        if prev_id is not None:
            for i, it in enumerate(self._items):
                if it.id == prev_id:
                    target = max(target, i + 10)
                    prev_index = i
                    break
        self._render_more(target)

        self._set_selected_index(min(prev_index, len(self._rows) - 1), scroll=False)
        QTimer.singleShot(0, lambda v=scroll_val: self._restore_scroll(v))

    def _restore_scroll(self, value: int) -> None:
        if not sip.isdeleted(self.scroll_area):  # the window may be gone by the time this runs
            self.scroll_area.verticalScrollBar().setValue(value)

    def _clear_list(self) -> None:
        while self.clips_layout.count() > 1:
            item = self.clips_layout.takeAt(0)
            w = item.widget()
            if w is not None:
                w.hide()
                w.deleteLater()
        self._rows.clear()
        self._rendered = 0
        self._last_section = None
        self._load_more_lbl = None

    def _section_for(self, item: ClipItem, now: float) -> str:
        if item.pinned and self._active_filter != "pinned":
            return "pinned"
        return section_key(item.updated_at, now)

    def _render_more(self, count: int) -> None:
        if self._rendered >= len(self._items):
            return
        if self._load_more_lbl is not None:
            self.clips_layout.removeWidget(self._load_more_lbl)
            self._load_more_lbl.deleteLater()
            self._load_more_lbl = None

        lang = self.config.language
        now = time.time()
        query = self.search_input.text()
        end = min(len(self._items), self._rendered + count)
        insert_at = self.clips_layout.count() - 1
        show_sections = self._active_filter != "pinned"
        self.clips_container.setUpdatesEnabled(False)
        try:
            for idx in range(self._rendered, end):
                clip = self._items[idx]
                if show_sections:
                    sec = self._section_for(clip, now)
                    if sec != self._last_section:
                        self.clips_layout.insertWidget(insert_at, self._section_label(tr(_SECTION_LABELS[sec], lang), first=idx == 0))
                        insert_at += 1
                        self._last_section = sec
                row = ClipRow(
                    clip,
                    palette=self.palette_tokens,
                    lang=lang,
                    index_number=idx + 1 if idx < 9 else None,
                    active_in_clipboard=bool(
                        self._active_clipboard_hash and clip.content_hash == self._active_clipboard_hash
                    ),
                    thumb_path=self.storage.resolve_thumb_path(clip),
                    image_path=self.storage.resolve_image_path(clip),
                    search_query=query,
                    now=now,
                    parent=self.clips_container,
                )
                row.activated.connect(self._on_row_activated)
                row.copy_requested.connect(self.copy_only_requested.emit)
                row.pin_requested.connect(self.pin_requested.emit)
                row.preview_requested.connect(self.preview_requested.emit)
                row.delete_requested.connect(self.delete_requested.emit)
                row.hovered_changed.connect(self._on_row_hovered)
                row.setContextMenuPolicy(Qt.ContextMenuPolicy.CustomContextMenu)
                row.customContextMenuRequested.connect(
                    lambda pos, r=row: self._show_row_menu(r, r.mapToGlobal(pos))
                )
                if self._numbers_visible:
                    row.set_number_hint_visible(True)
                self.clips_layout.insertWidget(insert_at, row)
                insert_at += 1
                self._rows.append(row)
            self._rendered = end
            if self._rendered < len(self._items):
                self._load_more_lbl = QLabel(tr("load_more", lang))
                self._load_more_lbl.setObjectName("LoadMore")
                self._load_more_lbl.setAlignment(Qt.AlignmentFlag.AlignCenter)
                self._load_more_lbl.setFixedHeight(28)
                self.clips_layout.insertWidget(insert_at, self._load_more_lbl)
        finally:
            self.clips_container.setUpdatesEnabled(True)

    def _on_scrolled(self, value: int) -> None:
        bar = self.scroll_area.verticalScrollBar()
        if self._rendered < len(self._items) and value >= bar.maximum() - 160:
            self._render_more(self.PAGE_SIZE)

    def _section_label(self, text: str, first: bool) -> QWidget:
        box = QWidget()
        lay = QHBoxLayout(box)
        lay.setContentsMargins(10, 4 if first else 12, 10, 4)
        lbl = QLabel(text)
        lbl.setObjectName("SectionHeader")
        lay.addWidget(lbl)
        lay.addStretch(1)
        return box

    def _build_empty_state(self, query: str) -> QWidget:
        # No layout-level centring: wrapped labels must get the full row width,
        # otherwise Qt sizes them to their narrowest form and clips the text.
        box = QWidget()
        lay = QVBoxLayout(box)
        lay.setContentsMargins(36, 70, 36, 40)
        lay.setSpacing(6)
        lang = self.config.language
        p = self.palette_tokens

        icon = QLabel()
        icon.setAlignment(Qt.AlignmentFlag.AlignCenter)
        icon_name = "search" if query.strip() else ("pin" if self._active_filter == "pinned" else "clipboard")
        icon.setPixmap(render_svg_pixmap(icon_name, p.text_faint, 30))
        lay.addWidget(icon)
        lay.addSpacing(6)

        if query.strip():
            q = query.strip()
            title = tr("empty_search_title", lang, query=q if len(q) <= 28 else q[:27] + "…")
            sub = tr("empty_search_subtitle", lang)
        elif self._active_filter == "pinned":
            title, sub = tr("empty_pinned_title", lang), tr("empty_pinned_subtitle", lang)
        else:
            title = tr("empty_title", lang)
            sub = tr("empty_subtitle", lang, shortcut=format_shortcut_display(self.config.shortcuts.global_toggle))

        t_lbl = QLabel(title)
        t_lbl.setObjectName("EmptyTitle")
        t_lbl.setTextFormat(Qt.TextFormat.PlainText)
        t_lbl.setAlignment(Qt.AlignmentFlag.AlignCenter)
        lay.addWidget(t_lbl)
        s_lbl = QLabel(sub)
        s_lbl.setObjectName("EmptySubtitle")
        s_lbl.setTextFormat(Qt.TextFormat.PlainText)
        s_lbl.setWordWrap(True)
        s_lbl.setAlignment(Qt.AlignmentFlag.AlignHCenter | Qt.AlignmentFlag.AlignTop)
        width = self.CARD_WIDTH - 2 * 36 - 16
        for lbl in (t_lbl, s_lbl):
            lbl.setFixedWidth(width)
        s_lbl.setMinimumHeight(s_lbl.heightForWidth(width))
        lay.addWidget(s_lbl)
        lay.addStretch(1)
        return box

    # ------------------------------------------------------------------ selection
    def selected_item_id(self) -> int | None:
        if 0 <= self._selected_index < len(self._rows):
            return self._rows[self._selected_index].item.id
        return None

    def _set_selected_index(self, index: int, scroll: bool = True) -> None:
        if not self._rows:
            self._selected_index = -1
            return
        if index >= len(self._rows) - 3 and self._rendered < len(self._items):
            self._render_more(self.PAGE_SIZE)
        index = max(0, min(index, len(self._rows) - 1))
        if 0 <= self._selected_index < len(self._rows) and self._selected_index != index:
            self._rows[self._selected_index].set_selected(False)
        self._selected_index = index
        row = self._rows[index]
        row.set_selected(True)
        if scroll:
            if index == 0:
                self.scroll_area.verticalScrollBar().setValue(0)
            else:
                self.scroll_area.ensureWidgetVisible(row, 0, 36)

    def _on_row_hovered(self, row: ClipRow, hovered: bool) -> None:
        # Pointer follows selection — but only when the mouse really moved, so a
        # list rebuild under a resting pointer never steals the keyboard selection.
        if not hovered or QCursor.pos() == self._nav_cursor_pos:
            return
        if row in self._rows:
            self._set_selected_index(self._rows.index(row), scroll=False)

    def _on_row_activated(self, clip_id: int, shift_held: bool) -> None:
        if self._keep_open or shift_held:
            self.copy_only_requested.emit(clip_id)
            return
        self.item_activate_requested.emit(clip_id, self.config.auto_paste)

    def _set_number_hints(self, visible: bool) -> None:
        if self._numbers_visible == visible:
            return
        self._numbers_visible = visible
        for row in self._rows[:9]:
            row.set_number_hint_visible(visible)

    def _request_clear_unpinned(self) -> None:
        if self.config.confirm_clear:
            self.enter_modal()
            try:
                ok = ConfirmDialog.ask(
                    self,
                    self.palette_tokens,
                    self.config.language,
                    tr("confirm_clear_title", self.config.language),
                    tr("confirm_clear_body", self.config.language),
                    tr("confirm_clear_btn", self.config.language),
                )
            finally:
                self.exit_modal()
                self.activateWindow()
                self.search_input.setFocus()
            if not ok:
                return
        self.clear_unpinned_requested.emit()

    # ------------------------------------------------------------------ keyboard
    def _handle_shortcut_key(self, event: QKeyEvent) -> bool:
        key = event.key()
        mods = event.modifiers()
        self._nav_cursor_pos = QCursor.pos()

        if key == Qt.Key.Key_Escape:
            if self.search_input.text():
                self.search_input.clear()
            else:
                self.hide()
            return True

        if key == Qt.Key.Key_Down:
            self._set_selected_index(self._selected_index + 1)
            return True
        if key == Qt.Key.Key_Up:
            self._set_selected_index(self._selected_index - 1)
            return True
        if key == Qt.Key.Key_PageDown:
            self._set_selected_index(self._selected_index + 7)
            return True
        if key == Qt.Key.Key_PageUp:
            self._set_selected_index(self._selected_index - 7)
            return True
        if key in (Qt.Key.Key_Home, Qt.Key.Key_End) and (
            not self.search_input.text() or mods & Qt.KeyboardModifier.ControlModifier
        ):
            if key == Qt.Key.Key_End:
                self._render_more(len(self._items))
                self._set_selected_index(len(self._rows) - 1)
            else:
                self._set_selected_index(0)
            return True

        if key == Qt.Key.Key_Tab:
            self.cycle_filter(reverse=False)
            return True
        if key == Qt.Key.Key_Backtab:
            self.cycle_filter(reverse=True)
            return True

        if key in (Qt.Key.Key_Return, Qt.Key.Key_Enter):
            cid = self.selected_item_id()
            if cid is not None:
                if self._keep_open or (mods & Qt.KeyboardModifier.ShiftModifier):
                    self.copy_only_requested.emit(cid)
                else:
                    self.item_activate_requested.emit(cid, self.config.auto_paste)
            return True

        if key == Qt.Key.Key_F and mods == Qt.KeyboardModifier.ControlModifier:
            self.search_input.setFocus()
            self.search_input.selectAll()
            return True

        slot = key_event_to_digit_slot(event)
        if slot is not None and 0 <= slot < len(self._rows):
            cid = self._rows[slot].item.id
            if self._keep_open:
                self.copy_only_requested.emit(cid)
            else:
                self.item_activate_requested.emit(cid, self.config.auto_paste)
            return True

        seq = key_event_to_shortcut(event)
        if not seq:
            return False
        sc = self.config.shortcuts
        if seq == sc.open_settings:
            self.settings_requested.emit()
            return True
        if seq == sc.clear_unpinned:
            self._request_clear_unpinned()
            return True
        cid = self.selected_item_id()
        if cid is not None:
            if seq == sc.pin_item:
                self.pin_requested.emit(cid)
                return True
            if seq == sc.preview_item:
                self.preview_requested.emit(cid)
                return True
            if seq == sc.delete_item:
                if seq in ("Delete", "Backspace") and self.search_input.text():
                    return False  # let the user edit their search
                self.delete_requested.emit(cid)
                return True
        return False

    def eventFilter(self, obj, event: QEvent) -> bool:
        if not hasattr(self, "search_input"):
            return super().eventFilter(obj, event)
        etype = event.type()

        # Header doubles as a drag handle
        if obj is self.header and isinstance(event, QMouseEvent):
            if etype == QEvent.Type.MouseButtonPress and event.button() == Qt.MouseButton.LeftButton:
                self._drag_offset = event.globalPosition().toPoint() - self.frameGeometry().topLeft()
                return True
            if etype == QEvent.Type.MouseMove and self._drag_offset is not None:
                self.move(event.globalPosition().toPoint() - self._drag_offset)
                return True
            if etype == QEvent.Type.MouseButtonRelease:
                self._drag_offset = None
                return False

        within = isinstance(obj, QWidget) and (obj is self or self.isAncestorOf(obj))
        if within and self.isVisible() and self._modal_depth == 0:
            if etype in (QEvent.Type.KeyPress, QEvent.Type.KeyRelease) and isinstance(event, QKeyEvent):
                if event.key() == Qt.Key.Key_Control:
                    self._set_number_hints(etype == QEvent.Type.KeyPress)
                elif etype == QEvent.Type.KeyPress:
                    if not (event.modifiers() & Qt.KeyboardModifier.ControlModifier):
                        self._set_number_hints(False)
                    if self._handle_shortcut_key(event):
                        return True
        return super().eventFilter(obj, event)

    def changeEvent(self, event: QEvent) -> None:
        if event.type() == QEvent.Type.ActivationChange:
            if not self.isActiveWindow():
                self._set_number_hints(False)
                if self._modal_depth == 0 and not self._keep_open:
                    self.hide()
        super().changeEvent(event)

    # ------------------------------------------------------------------ test helpers
    @property
    def rows(self) -> list[ClipRow]:
        return list(self._rows)
