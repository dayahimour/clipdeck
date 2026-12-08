"""ClipDeck Settings: sidebar navigation with grouped, system-style preference rows."""

from __future__ import annotations

from dataclasses import replace

from PyQt6.QtCore import Qt, QUrl, pyqtSignal
from PyQt6.QtGui import QDesktopServices
from PyQt6.QtWidgets import (
    QComboBox,
    QDialog,
    QFrame,
    QHBoxLayout,
    QLabel,
    QPushButton,
    QScrollArea,
    QSpinBox,
    QStackedWidget,
    QVBoxLayout,
    QWidget,
)

from clipdeck import __app_name__, __version__
from clipdeck.config import AppConfig, ShortcutConfig
from clipdeck.i18n import format_bytes, tr
from clipdeck.paths import data_dir
from clipdeck.platform import SessionInfo
from clipdeck.storage import ClipStorage
from clipdeck.ui.theme import Palette, dialog_qss, render_logo_pixmap, render_svg_icon, render_svg_pixmap
from clipdeck.ui.widgets import ConfirmDialog, KeySequenceRecorder, ToggleSwitch, repolish

_PAGES = (
    ("general", "nav_general", "sliders"),
    ("shortcuts", "nav_shortcuts", "keyboard"),
    ("privacy", "nav_privacy", "shield"),
    ("about", "nav_about", "info"),
)


class SettingsDialog(QDialog):
    """User preferences, keyboard shortcuts, and privacy/storage controls."""

    config_saved = pyqtSignal(object)  # AppConfig
    clear_unpinned_requested = pyqtSignal()
    clear_all_requested = pyqtSignal()

    def __init__(
        self,
        config: AppConfig,
        storage: ClipStorage,
        session: SessionInfo,
        palette: Palette,
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self._config = config
        self.storage = storage
        self.session = session
        self.palette_tokens = palette
        self.lang = config.language
        rtl = self.lang == "ar"

        self.setLayoutDirection(Qt.LayoutDirection.RightToLeft if rtl else Qt.LayoutDirection.LeftToRight)
        self.setStyleSheet(dialog_qss(palette))
        self.setWindowTitle(tr("settings_title", self.lang))
        self.setMinimumSize(700, 540)
        self.resize(720, 560)

        root = QHBoxLayout(self)
        root.setContentsMargins(0, 0, 0, 0)
        root.setSpacing(0)

        root.addWidget(self._build_sidebar())
        vline = QFrame()
        vline.setObjectName("VHairline")
        root.addWidget(vline)

        right = QVBoxLayout()
        right.setContentsMargins(0, 0, 0, 0)
        right.setSpacing(0)
        self.stack = QStackedWidget()
        self.stack.addWidget(self._scroll(self._build_general_page()))
        self.stack.addWidget(self._scroll(self._build_shortcuts_page()))
        self.stack.addWidget(self._scroll(self._build_privacy_page()))
        self.stack.addWidget(self._scroll(self._build_about_page()))
        right.addWidget(self.stack, 1)

        hl = QFrame()
        hl.setObjectName("Hairline")
        right.addWidget(hl)
        footer = QHBoxLayout()
        footer.setContentsMargins(24, 12, 20, 14)
        footer.setSpacing(8)
        footer.addStretch(1)
        cancel_btn = QPushButton(tr("btn_cancel", self.lang))
        cancel_btn.clicked.connect(self.reject)
        footer.addWidget(cancel_btn)
        save_btn = QPushButton(tr("btn_save", self.lang))
        save_btn.setObjectName("PrimaryBtn")
        save_btn.setDefault(True)
        save_btn.clicked.connect(self._on_save)
        footer.addWidget(save_btn)
        right.addLayout(footer)
        root.addLayout(right, 1)

        self._select_page(0)

    # ------------------------------------------------------------------ chrome
    def _build_sidebar(self) -> QWidget:
        side = QWidget()
        side.setObjectName("Sidebar")
        side.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        side.setFixedWidth(196)
        lay = QVBoxLayout(side)
        lay.setContentsMargins(12, 18, 12, 14)
        lay.setSpacing(2)

        brand = QHBoxLayout()
        brand.setContentsMargins(8, 0, 8, 14)
        brand.setSpacing(9)
        logo = QLabel()
        logo.setPixmap(render_logo_pixmap(22))
        brand.addWidget(logo)
        name = QLabel(__app_name__)
        name.setStyleSheet("font-size: 14px; font-weight: 700;")
        brand.addWidget(name)
        brand.addStretch(1)
        lay.addLayout(brand)

        self._nav_buttons: list[QPushButton] = []
        p = self.palette_tokens
        for idx, (_key, label_key, icon) in enumerate(_PAGES):
            btn = QPushButton(tr(label_key, self.lang).replace("&", "&&"))
            btn.setObjectName("NavItem")
            btn.setIcon(render_svg_icon(icon, p.text_secondary, 16))
            btn.setCursor(Qt.CursorShape.PointingHandCursor)
            btn.setFocusPolicy(Qt.FocusPolicy.TabFocus)
            btn.clicked.connect(lambda _c=False, i=idx: self._select_page(i))
            if self.lang == "ar":
                btn.setStyleSheet("text-align: right;")
            lay.addWidget(btn)
            self._nav_buttons.append(btn)
        lay.addStretch(1)
        ver = QLabel(tr("about_version", self.lang, version=__version__))
        ver.setObjectName("RowHint")
        ver.setContentsMargins(8, 0, 8, 0)
        lay.addWidget(ver)
        return side

    def _select_page(self, index: int) -> None:
        self.stack.setCurrentIndex(index)
        for i, btn in enumerate(self._nav_buttons):
            btn.setProperty("active", i == index)
            repolish(btn)

    @staticmethod
    def _scroll(page: QWidget) -> QScrollArea:
        area = QScrollArea()
        area.setWidgetResizable(True)
        area.setFrameShape(QFrame.Shape.NoFrame)
        area.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        area.setWidget(page)
        return area

    def _page(self, title_key: str, subtitle_key: str | None = None) -> tuple[QWidget, QVBoxLayout]:
        page = QWidget()
        lay = QVBoxLayout(page)
        lay.setContentsMargins(28, 24, 28, 24)
        lay.setSpacing(6)
        title = QLabel(tr(title_key, self.lang))
        title.setObjectName("PageTitle")
        lay.addWidget(title)
        if subtitle_key:
            sub = QLabel(tr(subtitle_key, self.lang))
            sub.setObjectName("PageSubtitle")
            sub.setWordWrap(True)
            lay.addWidget(sub)
        lay.addSpacing(10)
        return page, lay

    def _group(self, layout: QVBoxLayout, title_key: str | None, rows: list[QWidget]) -> None:
        if title_key:
            t = QLabel(tr(title_key, self.lang))
            t.setObjectName("GroupTitle")
            t.setContentsMargins(4, 8, 4, 4)
            layout.addWidget(t)
        box = QFrame()
        box.setObjectName("Group")
        b = QVBoxLayout(box)
        b.setContentsMargins(0, 0, 0, 0)
        b.setSpacing(0)
        for i, row in enumerate(rows):
            if i:
                div = QFrame()
                div.setObjectName("GroupDivider")
                b.addWidget(div)
            b.addWidget(row)
        layout.addWidget(box)
        layout.addSpacing(10)

    def _row(self, label_key: str, control: QWidget | None, hint_key: str | None = None, *, hint_text: str | None = None) -> QWidget:
        row = QWidget()
        h = QHBoxLayout(row)
        h.setContentsMargins(14, 10, 14, 10)
        h.setSpacing(16)
        col = QVBoxLayout()
        col.setSpacing(2)
        lbl = QLabel(tr(label_key, self.lang))
        lbl.setObjectName("RowLabel")
        col.addWidget(lbl)
        hint = hint_text if hint_text is not None else (tr(hint_key, self.lang) if hint_key else None)
        if hint:
            hl = QLabel(hint)
            hl.setObjectName("RowHint")
            hl.setWordWrap(True)
            col.addWidget(hl)
        h.addLayout(col, 1)
        if control is not None:
            h.addWidget(control, 0, Qt.AlignmentFlag.AlignVCenter)
        row.setMinimumHeight(48)
        return row

    def _combo(self, options: list[tuple[str, str]], current: str) -> QComboBox:
        combo = QComboBox()
        combo.setProperty("rtl", self.lang == "ar")
        for label_key, value in options:
            combo.addItem(tr(label_key, self.lang), value)
        idx = max(0, combo.findData(current))
        combo.setCurrentIndex(idx)
        combo.setMinimumWidth(170)
        combo.setCursor(Qt.CursorShape.PointingHandCursor)
        return combo

    def _spin(self, low: int, high: int, value: int, step: int = 1, suffix: str = "") -> QSpinBox:
        spin = QSpinBox()
        spin.setRange(low, high)
        spin.setSingleStep(step)
        spin.setValue(value)
        spin.setSuffix(suffix)
        spin.setAlignment(Qt.AlignmentFlag.AlignCenter)
        spin.setButtonSymbols(QSpinBox.ButtonSymbols.NoButtons)
        spin.setMinimumWidth(110)
        spin.setLayoutDirection(Qt.LayoutDirection.LeftToRight)
        return spin

    # ------------------------------------------------------------------ pages
    def _build_general_page(self) -> QWidget:
        page, lay = self._page("nav_general", "page_general_sub")
        c = self._config
        p = self.palette_tokens

        self.lang_combo = self._combo([("lang_ar", "ar"), ("lang_en", "en")], c.language)
        self.theme_combo = self._combo(
            [("theme_system", "system"), ("theme_dark", "dark"), ("theme_light", "light")], c.theme
        )
        self.pos_combo = self._combo(
            [("pos_cursor", "cursor"), ("pos_center", "center"), ("pos_top_center", "top_center")],
            c.popup_position,
        )
        self._group(
            lay,
            "group_appearance",
            [
                self._row("label_language", self.lang_combo),
                self._row("label_theme", self.theme_combo),
                self._row("label_popup_position", self.pos_combo),
            ],
        )

        self.auto_paste_chk = ToggleSwitch(p, c.auto_paste)
        self.autostart_chk = ToggleSwitch(p, c.autostart)
        self.confirm_clear_chk = ToggleSwitch(p, c.confirm_clear)
        self._group(
            lay,
            "group_behavior",
            [
                self._row("label_auto_paste", self.auto_paste_chk, "hint_auto_paste"),
                self._row("label_autostart", self.autostart_chk),
                self._row("label_confirm_clear", self.confirm_clear_chk),
            ],
        )

        self.max_items_spin = self._spin(20, 2000, c.max_history_items, 50)
        self.save_images_chk = ToggleSwitch(p, c.save_images)
        self.max_image_spin = self._spin(1, 100, c.max_image_mb, 1, tr("unit_mb", self.lang))
        self.max_image_spin.setEnabled(c.save_images)
        self.save_images_chk.toggled.connect(self.max_image_spin.setEnabled)
        self._group(
            lay,
            "group_history",
            [
                self._row("label_max_items", self.max_items_spin, "hint_max_items"),
                self._row("label_save_images", self.save_images_chk),
                self._row("label_max_image_mb", self.max_image_spin),
            ],
        )
        lay.addStretch(1)
        return page

    def _build_shortcuts_page(self) -> QWidget:
        page, lay = self._page("nav_shortcuts", "page_shortcuts_sub")
        sc = self._config.shortcuts
        self._recorders: dict[str, KeySequenceRecorder] = {}

        def rec(name: str, initial: str, allow_empty: bool, require_mod: bool) -> KeySequenceRecorder:
            r = KeySequenceRecorder(initial, allow_empty=allow_empty, require_modifier=require_mod, lang=self.lang)
            self._recorders[name] = r
            return r

        global_rows = [
            self._row("sc_global_toggle", rec("global_toggle", sc.global_toggle, False, True)),
            self._row("sc_global_pause", rec("global_pause", sc.global_pause, True, True)),
        ]
        if not self.session.is_x11:
            for r in ("global_toggle", "global_pause"):
                self._recorders[r].setEnabled(False)
            note = self._row("nav_shortcuts", None, hint_text=tr("shortcuts_wayland_note", self.lang))
            note.findChild(QLabel, "RowLabel").hide()
            global_rows.insert(0, note)
        self._group(lay, "group_global", global_rows)

        self._group(
            lay,
            "group_in_card",
            [
                self._row("sc_pin_item", rec("pin_item", sc.pin_item, False, False)),
                self._row("sc_preview_item", rec("preview_item", sc.preview_item, False, False)),
                self._row("sc_delete_item", rec("delete_item", sc.delete_item, False, False)),
                self._row("sc_clear_unpinned", rec("clear_unpinned", sc.clear_unpinned, False, False)),
                self._row("sc_open_settings", rec("open_settings", sc.open_settings, False, False)),
            ],
        )
        reset_row = QHBoxLayout()
        reset_btn = QPushButton(tr("btn_reset_shortcuts", self.lang))
        reset_btn.setObjectName("GhostBtn")
        reset_btn.clicked.connect(self._reset_shortcuts)
        reset_row.addWidget(reset_btn)
        reset_row.addStretch(1)
        lay.addLayout(reset_row)
        lay.addStretch(1)
        return page

    def _stat(self, key: str) -> QWidget:
        box = QWidget()
        v = QVBoxLayout(box)
        v.setContentsMargins(16, 14, 16, 14)
        v.setSpacing(1)
        num = QLabel("—")
        num.setObjectName("BigNumber")
        cap = QLabel(tr(key, self.lang))
        cap.setObjectName("RowHint")
        v.addWidget(num)
        v.addWidget(cap)
        self._stat_labels[key] = num
        return box

    def _build_privacy_page(self) -> QWidget:
        page, lay = self._page("nav_privacy", "page_privacy_sub")
        p = self.palette_tokens

        self._stat_labels: dict[str, QLabel] = {}
        stats_box = QFrame()
        stats_box.setObjectName("Group")
        sh = QHBoxLayout(stats_box)
        sh.setContentsMargins(0, 0, 0, 0)
        sh.setSpacing(0)
        for i, key in enumerate(("stat_total", "stat_pinned", "stat_images", "stat_disk")):
            if i:
                div = QFrame()
                div.setObjectName("VHairline")
                sh.addWidget(div)
            sh.addWidget(self._stat(key), 1)
        t = QLabel(tr("group_overview", self.lang))
        t.setObjectName("GroupTitle")
        t.setContentsMargins(4, 8, 4, 4)
        lay.addWidget(t)
        lay.addWidget(stats_box)
        lay.addSpacing(10)

        secret = QWidget()
        sh2 = QHBoxLayout(secret)
        sh2.setContentsMargins(14, 12, 14, 12)
        sh2.setSpacing(12)
        ic = QLabel()
        ic.setPixmap(render_svg_pixmap("lock", p.accent, 18))
        sh2.addWidget(ic, 0, Qt.AlignmentFlag.AlignTop)
        note = QLabel(tr("privacy_secret_note", self.lang))
        note.setObjectName("RowHint")
        note.setStyleSheet("font-size: 12.5px;")
        note.setWordWrap(True)
        sh2.addWidget(note, 1)
        self._group(lay, None, [secret])

        c = self._config
        self.clean_links_chk = ToggleSwitch(p, c.clean_links)
        self.clean_clipboard_chk = ToggleSwitch(p, c.clean_clipboard)
        self.clean_clipboard_chk.setEnabled(c.clean_links)
        self.clean_links_chk.toggled.connect(self.clean_clipboard_chk.setEnabled)
        self._trackers_lbl = QLabel("0")
        self._trackers_lbl.setObjectName("BigNumber")
        self._trackers_lbl.setStyleSheet("font-size: 15px;")
        self._group(
            lay,
            "group_links",
            [
                self._row("label_clean_links", self.clean_links_chk, "hint_clean_links"),
                self._row("label_clean_clipboard", self.clean_clipboard_chk, "hint_clean_clipboard"),
                self._row("label_trackers_total", self._trackers_lbl),
            ],
        )

        open_btn = QPushButton(tr("btn_open_folder", self.lang))
        open_btn.clicked.connect(lambda: QDesktopServices.openUrl(QUrl.fromLocalFile(str(data_dir()))))
        clear_btn = QPushButton(tr("btn_clear_unpinned_now", self.lang))
        clear_btn.clicked.connect(self._on_clear_unpinned)
        erase_btn = QPushButton(tr("btn_clear_all", self.lang))
        erase_btn.setObjectName("DangerBtn")
        erase_btn.clicked.connect(self._on_clear_all)
        folder = str(data_dir()).replace(str(__import__("pathlib").Path.home()), "~", 1)
        self._group(
            lay,
            "group_data",
            [
                self._row("label_data_folder", open_btn, hint_text=folder),
                self._row("label_clear_unpinned", clear_btn, "hint_clear_unpinned"),
                self._row("label_clear_all", erase_btn, "hint_clear_all"),
            ],
        )
        lay.addStretch(1)
        self._refresh_stats()
        return page

    def _build_about_page(self) -> QWidget:
        page = QWidget()
        lay = QVBoxLayout(page)
        lay.setContentsMargins(28, 48, 28, 28)
        lay.setSpacing(6)
        lay.setAlignment(Qt.AlignmentFlag.AlignHCenter | Qt.AlignmentFlag.AlignTop)
        logo = QLabel()
        logo.setPixmap(render_logo_pixmap(72))
        logo.setAlignment(Qt.AlignmentFlag.AlignCenter)
        lay.addWidget(logo)
        lay.addSpacing(8)
        for text, obj in (
            (__app_name__, "AboutName"),
            (tr("about_version", self.lang, version=__version__), "MetaLabel"),
            (tr("app_tagline", self.lang), "PageSubtitle"),
        ):
            lbl = QLabel(text)
            lbl.setObjectName(obj)
            lbl.setAlignment(Qt.AlignmentFlag.AlignCenter)
            lay.addWidget(lbl)
        lay.addSpacing(18)
        info = QLabel(f"{tr('about_session', self.lang)}: {self.session.label}\n{tr('about_license', self.lang)}")
        info.setObjectName("RowHint")
        info.setAlignment(Qt.AlignmentFlag.AlignCenter)
        lay.addWidget(info)
        lay.addStretch(1)
        return page

    # ------------------------------------------------------------------ actions
    def _refresh_stats(self) -> None:
        stats = self.storage.get_stats()
        self._stat_labels["stat_total"].setText(str(stats.total_items))
        self._stat_labels["stat_pinned"].setText(str(stats.pinned_items))
        self._stat_labels["stat_images"].setText(str(stats.image_items))
        self._stat_labels["stat_disk"].setText(format_bytes(stats.disk_bytes, self.lang))
        if hasattr(self, "_trackers_lbl"):
            self._trackers_lbl.setText(f"{stats.trackers_removed_total:,}")

    def _reset_shortcuts(self) -> None:
        defaults = ShortcutConfig()
        for name, rec in self._recorders.items():
            rec.set_shortcut(getattr(defaults, name))

    def _confirm(self, title_key: str, body_key: str, btn_key: str) -> bool:
        return ConfirmDialog.ask(
            self, self.palette_tokens, self.lang, tr(title_key, self.lang), tr(body_key, self.lang), tr(btn_key, self.lang)
        )

    def _on_clear_unpinned(self) -> None:
        if self._confirm("confirm_clear_title", "confirm_clear_body", "confirm_clear_btn"):
            self.clear_unpinned_requested.emit()
            self._refresh_stats()

    def _on_clear_all(self) -> None:
        if self._confirm("confirm_clear_all_title", "confirm_clear_all_body", "confirm_clear_all_btn"):
            self.clear_all_requested.emit()
            self._refresh_stats()

    def _on_save(self) -> None:
        sc_values = {name: rec.shortcut for name, rec in self._recorders.items()}
        seen: dict[str, str] = {}
        for name, val in sc_values.items():
            if not val:
                continue
            if val in seen:
                self._select_page(1)
                ConfirmDialog.ask(
                    self,
                    self.palette_tokens,
                    self.lang,
                    tr("shortcut_conflict_title", self.lang),
                    tr("shortcut_conflict_body", self.lang, shortcut=val),
                    tr("btn_close", self.lang),
                    destructive=False,
                    show_cancel=False,
                )
                return
            seen[val] = name

        new_cfg = replace(
            self._config,
            language=str(self.lang_combo.currentData()),
            theme=str(self.theme_combo.currentData()),
            popup_position=str(self.pos_combo.currentData()),
            max_history_items=int(self.max_items_spin.value()),
            max_image_mb=int(self.max_image_spin.value()),
            auto_paste=self.auto_paste_chk.isChecked(),
            autostart=self.autostart_chk.isChecked(),
            save_images=self.save_images_chk.isChecked(),
            confirm_clear=self.confirm_clear_chk.isChecked(),
            clean_links=self.clean_links_chk.isChecked(),
            clean_clipboard=self.clean_clipboard_chk.isChecked(),
            shortcuts=ShortcutConfig(**sc_values).normalized(),
        ).validated()
        self.config_saved.emit(new_cfg)
        self.accept()
