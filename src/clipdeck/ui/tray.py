"""System tray (panel) icon and quick-access menu for ClipDeck."""

from __future__ import annotations

from PyQt6.QtCore import Qt, QTimer, pyqtSignal
from PyQt6.QtGui import QAction
from PyQt6.QtWidgets import QMenu, QSystemTrayIcon

from clipdeck.config import AppConfig
from clipdeck.i18n import tr
from clipdeck.storage import ClipStorage
from clipdeck.ui.theme import format_shortcut_display, get_palette, render_svg_icon, tray_icon

_MENU_LABEL_CHARS = 48


def _menu_label(text: str) -> str:
    """One-line, length-capped, D-Bus-safe label; '&' escaped so Qt doesn't treat it as a mnemonic."""
    sample = text[:256].replace("\x00", "")
    one_line = " ".join(sample.split())
    if len(one_line) > _MENU_LABEL_CHARS:
        one_line = one_line[: _MENU_LABEL_CHARS - 1].rstrip() + "…"
    return one_line.replace("&", "&&")


class ClipTrayIcon(QSystemTrayIcon):
    """Panel icon: left-click toggles the window, right-click opens a compact menu.

    The menu is built *ahead of time* and refreshed whenever history changes.
    Most Linux panels (XFCE, KDE, GNOME AppIndicator, waybar …) talk to tray
    icons over D-Bus (StatusNotifierItem + dbusmenu) and read the menu layout
    before showing it, so a menu that is only filled in `aboutToShow` reaches
    the panel empty and nothing opens.
    """

    toggle_requested = pyqtSignal()
    pause_toggle_requested = pyqtSignal()
    clear_unpinned_requested = pyqtSignal()
    settings_requested = pyqtSignal()
    quit_requested = pyqtSignal()
    quick_copy_requested = pyqtSignal(int)

    RECENT_COUNT = 8

    def __init__(self, storage: ClipStorage, config: AppConfig, parent=None) -> None:
        super().__init__(parent)
        self.storage = storage
        self.config = config
        self._paused = False
        self._icons: dict[bool, object] = {False: tray_icon(False)}
        self._hidden_ids_provider = lambda: ()

        self._menu = QMenu()
        self._rebuild_timer = QTimer(self)
        self._rebuild_timer.setSingleShot(True)
        self._rebuild_timer.setInterval(120)
        self._rebuild_timer.timeout.connect(self._rebuild_menu)

        self.activated.connect(self._on_activated)
        self.refresh_state(config=config, paused=False)
        self._rebuild_menu()
        self.setContextMenu(self._menu)

    def set_hidden_ids_provider(self, provider) -> None:
        """IDs to leave out of "Recent" (e.g. items still inside the undo window)."""
        self._hidden_ids_provider = provider
        self.schedule_rebuild()

    def schedule_rebuild(self) -> None:
        """Refresh the menu soon (coalesces bursts of history changes)."""
        self._rebuild_timer.start()

    def refresh_state(self, *, config: AppConfig | None = None, paused: bool | None = None) -> None:
        if config is not None:
            self.config = config
        if paused is not None:
            self._paused = paused
        if self._paused not in self._icons:
            self._icons[self._paused] = tray_icon(self._paused)
        self.setIcon(self._icons[self._paused])  # type: ignore[arg-type]
        lang = self.config.language
        if self._paused:
            self.setToolTip(tr("tray_tooltip_paused", lang))
        else:
            sc = format_shortcut_display(self.config.shortcuts.global_toggle)
            self.setToolTip(tr("tray_tooltip_active", lang, shortcut=sc))
        if hasattr(self, "_rebuild_timer"):
            self.schedule_rebuild()

    def _on_activated(self, reason: QSystemTrayIcon.ActivationReason) -> None:
        if reason in (QSystemTrayIcon.ActivationReason.Trigger, QSystemTrayIcon.ActivationReason.MiddleClick):
            self.toggle_requested.emit()

    def _rebuild_menu(self) -> None:
        self._menu.clear()
        lang = self.config.language
        self._menu.setLayoutDirection(
            Qt.LayoutDirection.RightToLeft if lang == "ar" else Qt.LayoutDirection.LeftToRight
        )
        p = get_palette(self.config.theme)
        icon_color = p.text_secondary

        open_act = QAction(tr("tray_open", lang), self._menu)
        sc = self.config.shortcuts.global_toggle
        if sc:
            open_act.setShortcut(sc.replace("Super", "Meta"))
            open_act.setShortcutVisibleInContextMenu(True)
        open_act.triggered.connect(self.toggle_requested.emit)
        self._menu.addAction(open_act)
        self._menu.addSeparator()

        header = QAction(tr("tray_recent", lang), self._menu)
        header.setEnabled(False)
        self._menu.addAction(header)
        items = self.storage.list_items(
            limit=self.RECENT_COUNT,
            exclude_ids=self._hidden_ids_provider(),
            summary_only=True,
        )
        if not items:
            empty_act = QAction(tr("tray_empty", lang), self._menu)
            empty_act.setEnabled(False)
            self._menu.addAction(empty_act)
        for item in items:
            if item.kind == "image":
                label = f"{tr('kind_image', lang)} · {item.image_width}×{item.image_height}"
                icon = render_svg_icon("image", icon_color, 16)
            else:
                label = item.text_content or item.preview_text
                icon_name = {"url": "link", "code": "code", "email": "mail", "color": "palette"}.get(
                    item.subtype, "text"
                )
                icon = render_svg_icon(icon_name, icon_color, 16)
            if item.pinned:
                icon = render_svg_icon("pin_filled", p.accent, 16)
            act = QAction(icon, _menu_label(label), self._menu)
            act.triggered.connect(lambda _c=False, cid=item.id: self.quick_copy_requested.emit(cid))
            self._menu.addAction(act)

        self._menu.addSeparator()
        pause_act = QAction(
            render_svg_icon("play" if self._paused else "pause", icon_color, 16),
            tr("tray_resume" if self._paused else "tray_pause", lang),
            self._menu,
        )
        pause_act.triggered.connect(self.pause_toggle_requested.emit)
        self._menu.addAction(pause_act)

        clear_act = QAction(render_svg_icon("trash", icon_color, 16), tr("tray_clear_unpinned", lang), self._menu)
        clear_act.triggered.connect(self.clear_unpinned_requested.emit)
        self._menu.addAction(clear_act)

        settings_act = QAction(render_svg_icon("settings", icon_color, 16), tr("tray_settings", lang), self._menu)
        settings_act.triggered.connect(self.settings_requested.emit)
        self._menu.addAction(settings_act)

        self._menu.addSeparator()
        quit_act = QAction(tr("tray_quit", lang), self._menu)
        quit_act.triggered.connect(self.quit_requested.emit)
        self._menu.addAction(quit_act)
