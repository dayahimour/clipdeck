"""Main ClipDeck application orchestrator connecting UI, storage, IPC, hotkeys, and monitor."""

from __future__ import annotations

import signal
import socket
import sys

from PyQt6.QtCore import QObject, QSocketNotifier, Qt, QTimer
from PyQt6.QtGui import QGuiApplication
from PyQt6.QtWidgets import QApplication, QSystemTrayIcon

from clipdeck import __app_id__, __app_name__, __version__
from clipdeck.config import AppConfig, load_config, save_config
from clipdeck.i18n import tr
from clipdeck.ipc import SingleInstanceServer
from clipdeck.linkclean import clean_links_in_text
from clipdeck.monitor import ClipboardMonitor
from clipdeck.platform import SessionInfo, detect_session, is_compositing_active
from clipdeck.platform.autostart import is_autostart_enabled, set_autostart
from clipdeck.platform.wayland_watch import WaylandClipboardWatcher
from clipdeck.platform.x11_hotkey import X11HotkeyListener
from clipdeck.platform.x11_paste import (
    ActiveWindowSnapshot,
    capture_active_window_x11,
    paste_into_window_x11,
    paste_on_wayland,
)
from clipdeck.storage import ClipStorage
from clipdeck.ui.popup import ClipPopupWindow
from clipdeck.ui.preview_dialog import ClipPreviewDialog
from clipdeck.ui.settings_dialog import SettingsDialog
from clipdeck.ui.theme import app_icon, build_app_qss, choose_ui_font, get_palette
from clipdeck.ui.tray import ClipTrayIcon
from clipdeck.ui.widgets import ConfirmDialog

UNDO_WINDOW_MS = 5000


class ClipDeckApp(QObject):
    """Coordinates storage, clipboard monitoring, global hotkeys, the window, and the tray."""

    def __init__(self, qt_app: QApplication, *, show_on_start: bool = True) -> None:
        super().__init__()
        self.qt_app = qt_app
        self.qt_app.setApplicationName(__app_name__)
        self.qt_app.setApplicationDisplayName(__app_name__)
        self.qt_app.setDesktopFileName(__app_id__)
        self.qt_app.setApplicationVersion(__version__)
        self.qt_app.setQuitOnLastWindowClosed(False)
        self.qt_app.setWindowIcon(app_icon())

        self.session: SessionInfo = detect_session()
        self.config: AppConfig = load_config()
        self.config.autostart = is_autostart_enabled()

        self._apply_qt_app_style()

        self.storage = ClipStorage()
        self.monitor = ClipboardMonitor(
            self.storage,
            self.config,
            parent=self,
            use_wl_paste=self.session.is_wayland and self.session.has_wl_paste,
        )
        self.popup = ClipPopupWindow(self.storage, self.config, compositing=is_compositing_active(self.session))
        self.tray = ClipTrayIcon(self.storage, self.config, parent=self)

        self.ipc = SingleInstanceServer(parent=self)
        self.ipc.set_status_provider(self._status_line)
        self.ipc.command_received.connect(self._on_ipc_command)

        self._hotkey_listener: X11HotkeyListener | None = None
        self._wayland_watcher: WaylandClipboardWatcher | None = None
        self._last_active_window: ActiveWindowSnapshot | None = None
        self._settings_dialog: SettingsDialog | None = None
        self._show_on_start = show_on_start
        self._pending_deletes: dict[int, QTimer] = {}
        self.popup.set_hidden_ids_provider(lambda: list(self._pending_deletes))
        self.tray.set_hidden_ids_provider(lambda: list(self._pending_deletes))

        self._connect_signals()

    # ------------------------------------------------------------------ setup
    def _apply_qt_app_style(self) -> None:
        self.qt_app.setFont(choose_ui_font(self.config.language, 10))
        self.qt_app.setLayoutDirection(
            Qt.LayoutDirection.RightToLeft if self.config.language == "ar" else Qt.LayoutDirection.LeftToRight
        )
        self.qt_app.setStyleSheet(build_app_qss(get_palette(self.config.theme)))

    def _connect_signals(self) -> None:
        self.monitor.item_captured.connect(self._on_item_captured)
        self.monitor.paused_changed.connect(self._on_paused_changed)
        self.monitor.secret_skipped.connect(self._on_secret_skipped)
        self.monitor.link_cleaned.connect(self._on_link_cleaned)

        self.popup.item_activate_requested.connect(self._on_activate_item)
        self.popup.copy_only_requested.connect(self._on_copy_in_place)
        self.popup.copy_original_requested.connect(self._on_copy_original)
        self.popup.copy_clean_text_requested.connect(self._on_copy_clean_text)
        self.popup.pin_requested.connect(self._on_toggle_pin)
        self.popup.preview_requested.connect(self._on_preview_item)
        self.popup.delete_requested.connect(self._on_delete_item)
        self.popup.clear_unpinned_requested.connect(self._on_clear_unpinned)
        self.popup.pause_toggle_requested.connect(self.toggle_pause)
        self.popup.settings_requested.connect(self.open_settings)
        self.popup.quit_requested.connect(self.quit)

        self.tray.toggle_requested.connect(self.toggle_popup)
        self.tray.pause_toggle_requested.connect(self.toggle_pause)
        self.tray.clear_unpinned_requested.connect(self._on_tray_clear_unpinned)
        self.tray.settings_requested.connect(self.open_settings)
        self.tray.quit_requested.connect(self.quit)
        self.tray.quick_copy_requested.connect(lambda cid: self._copy_item_only(cid, show_feedback=False))

        hints = QGuiApplication.styleHints()
        if hasattr(hints, "colorSchemeChanged"):
            hints.colorSchemeChanged.connect(self._on_system_scheme_changed)

    def start(self) -> bool:
        """Start IPC server, tray, clipboard watchers, and global hotkeys."""
        if not self.ipc.start():
            return False

        if QSystemTrayIcon.isSystemTrayAvailable():
            self.tray.show()

        if self.session.is_x11 and self.session.has_x11_libs:
            self._hotkey_listener = X11HotkeyListener(self._global_hotkey_map(), parent=self)
            self._hotkey_listener.hotkey_triggered.connect(self._on_global_hotkey)
            self._hotkey_listener.binding_failed.connect(self._on_hotkey_failed)
            self._hotkey_listener.start()
        elif self.session.is_wayland and self.session.has_wl_paste:
            self._wayland_watcher = WaylandClipboardWatcher(parent=self)
            self._wayland_watcher.clipboard_changed.connect(self.monitor.trigger_check)
            self._wayland_watcher.start()

        QTimer.singleShot(250, self.monitor.trigger_check)
        if self._show_on_start:
            QTimer.singleShot(120, self.open_popup)

        self._install_signal_handlers()
        return True

    def _install_signal_handlers(self) -> None:
        """Handle SIGINT/SIGTERM without a polling timer.

        Python only runs signal handlers when the interpreter is active; while Qt
        sleeps in C the signal would wait. Instead of waking every few hundred ms
        "just in case", the C-level handler writes to a socket that Qt watches,
        so the app stays fully asleep until a signal actually arrives.
        """
        self._sig_r, self._sig_w = socket.socketpair()
        self._sig_r.setblocking(False)
        self._sig_w.setblocking(False)
        signal.set_wakeup_fd(self._sig_w.fileno())
        self._sig_notifier = QSocketNotifier(self._sig_r.fileno(), QSocketNotifier.Type.Read, self)
        self._sig_notifier.activated.connect(self._drain_signal_socket)
        signal.signal(signal.SIGINT, lambda *_: self.quit())
        signal.signal(signal.SIGTERM, lambda *_: self.quit())

    def _drain_signal_socket(self, *_args) -> None:
        # Running any Python here lets the interpreter dispatch the pending handler.
        try:
            while self._sig_r.recv(64):
                pass
        except (BlockingIOError, OSError):
            pass

    def _global_hotkey_map(self) -> dict[str, str]:
        sc = self.config.shortcuts
        mapping: dict[str, str] = {"toggle": sc.global_toggle}
        if sc.global_pause:
            mapping["pause"] = sc.global_pause
        return mapping

    def _status_line(self) -> str:
        stats = self.storage.get_stats()
        state = "paused" if self.monitor.paused else "active"
        return (
            f"ClipDeck {__version__} | state={state} | session={self.session.label} "
            f"| items={stats.total_items} (pinned={stats.pinned_items}) "
            f"| toggle={self.config.shortcuts.global_toggle}"
        )

    # ------------------------------------------------------------------ events
    def _on_ipc_command(self, cmd: str) -> None:
        handlers = {
            "toggle": self.toggle_popup,
            "show": self.open_popup,
            "hide": self.popup.hide,
            "pause": self.toggle_pause,
            "settings": self.open_settings,
            "quit": self.quit,
        }
        handler = handlers.get(cmd)
        if handler is not None:
            handler()

    def _on_global_hotkey(self, action: str) -> None:
        if action == "toggle":
            self.toggle_popup()
        elif action == "pause":
            self.toggle_pause()

    def _notify(self, msg: str, warning: bool = False, ms: int = 2500) -> None:
        if self.popup.isVisible():
            self.popup.show_toast(msg)
        elif self.tray.isVisible():
            icon = QSystemTrayIcon.MessageIcon.Warning if warning else QSystemTrayIcon.MessageIcon.Information
            self.tray.showMessage(__app_name__, msg, icon, ms)

    def _on_hotkey_failed(self, _action: str, shortcut: str) -> None:
        self._notify(tr("toast_hotkey_error", self.config.language, shortcut=shortcut), warning=True, ms=4000)

    def _on_secret_skipped(self) -> None:
        if self.popup.isVisible():
            self.popup.show_toast(tr("toast_secret_skipped", self.config.language))

    def _on_link_cleaned(self, _item, removed: int) -> None:
        if self.popup.isVisible():
            self.popup.show_toast(tr("toast_link_cleaned", self.config.language, count=removed))

    def _on_copy_original(self, clip_id: int) -> None:
        item = self.storage.get_item(clip_id)
        if item is None or not item.original_text:
            return
        self.monitor.write_text(item.original_text)
        self.popup.show_toast(tr("toast_original_copied", self.config.language))

    def _on_copy_clean_text(self, clip_id: int) -> None:
        item = self.storage.get_item(clip_id)
        if item is None or not item.text_content:
            return
        cleaned, count = clean_links_in_text(item.text_content)
        self.monitor.write_text(cleaned)
        self.popup.show_toast(tr("toast_text_links_cleaned", self.config.language, count=count))

    def _on_system_scheme_changed(self, *_args) -> None:
        if self.config.theme == "system":
            self._apply_qt_app_style()
            self.popup.apply_config(self.config)

    def open_popup(self) -> None:
        if self.session.is_x11 and not self.popup.isVisible():
            self._last_active_window = capture_active_window_x11()
        self.popup.open_popup()

    def toggle_popup(self) -> None:
        if self.popup.isVisible():
            self.popup.hide()
        else:
            self.open_popup()

    def toggle_pause(self) -> None:
        paused = self.monitor.toggle_paused()
        self._notify(tr("toast_paused" if paused else "toast_resumed", self.config.language), ms=2000)

    def _on_paused_changed(self, paused: bool) -> None:
        self.popup.set_paused(paused)
        self.tray.refresh_state(paused=paused)

    def _history_changed(self) -> None:
        self.tray.schedule_rebuild()

    def _on_item_captured(self, item) -> None:
        self.popup.set_active_clipboard_hash(item.content_hash)
        self._history_changed()
        if self.popup.isVisible():
            self.popup.refresh_list()

    # ------------------------------------------------------------------ item actions
    def _copy_item_only(self, clip_id: int, *, show_feedback: bool = True) -> bool:
        """Copy an existing item without changing list order or timestamp."""
        item = self.storage.get_item(clip_id)
        if item is None or not self.monitor.write_item_to_clipboard(item):
            return False
        self.storage.touch_item(clip_id, reorder=False)
        self.popup.set_active_clipboard_hash(item.content_hash)
        if show_feedback and self.popup.isVisible():
            self.popup.mark_item_copied(clip_id, item.content_hash)
        return True

    def _on_copy_in_place(self, clip_id: int) -> None:
        self._copy_item_only(clip_id, show_feedback=True)

    def _on_activate_item(self, clip_id: int, auto_paste: bool) -> None:
        item = self.storage.get_item(clip_id)
        if item is None or not self.monitor.write_item_to_clipboard(item):
            return
        self.storage.touch_item(clip_id, reorder=False)
        self.popup.set_active_clipboard_hash(item.content_hash)
        self.popup.hide()
        if auto_paste:
            snapshot = self._last_active_window
            if self.session.is_x11:
                QTimer.singleShot(90, lambda s=snapshot: paste_into_window_x11(s))
            elif self.session.is_wayland:
                QTimer.singleShot(90, paste_on_wayland)

    def _on_toggle_pin(self, clip_id: int) -> None:
        updated = self.storage.toggle_pin(clip_id)
        if updated is not None:
            self._history_changed()
            self.popup.refresh_list()
            self.popup.show_toast(tr("toast_pinned" if updated.pinned else "toast_unpinned", self.config.language))

    def _on_delete_item(self, clip_id: int) -> None:
        """Hide immediately, delete for real after the undo window closes."""
        if clip_id in self._pending_deletes or self.storage.get_item(clip_id) is None:
            return
        timer = QTimer(self)
        timer.setSingleShot(True)
        timer.timeout.connect(lambda cid=clip_id: self._commit_delete(cid))
        timer.start(UNDO_WINDOW_MS)
        self._pending_deletes[clip_id] = timer
        self._history_changed()
        self.popup.refresh_list()
        self.popup.show_toast(
            tr("toast_deleted", self.config.language),
            action_text=tr("toast_undo", self.config.language),
            on_action=lambda cid=clip_id: self._undo_delete(cid),
            duration_ms=UNDO_WINDOW_MS,
        )

    def _undo_delete(self, clip_id: int) -> None:
        timer = self._pending_deletes.pop(clip_id, None)
        if timer is not None:
            timer.stop()
            timer.deleteLater()
            self._history_changed()
            self.popup.refresh_list()

    def _commit_delete(self, clip_id: int) -> None:
        timer = self._pending_deletes.pop(clip_id, None)
        if timer is not None:
            timer.deleteLater()
        self.storage.delete_item(clip_id)
        self._history_changed()

    def _flush_pending_deletes(self) -> None:
        for clip_id in list(self._pending_deletes):
            self._commit_delete(clip_id)

    def _on_clear_unpinned(self) -> None:
        self._flush_pending_deletes()
        removed = self.storage.clear_unpinned()
        self._history_changed()
        self.popup.refresh_list(reset_scroll=True)
        if self.popup.isVisible():
            self.popup.show_toast(tr("toast_cleared", self.config.language, count=removed))

    def _on_tray_clear_unpinned(self) -> None:
        if self.config.confirm_clear:
            lang = self.config.language
            if not ConfirmDialog.ask(
                None,
                get_palette(self.config.theme),
                lang,
                tr("confirm_clear_title", lang),
                tr("confirm_clear_body", lang),
                tr("confirm_clear_btn", lang),
            ):
                return
        self._on_clear_unpinned()

    def _on_clear_all(self) -> None:
        self._flush_pending_deletes()
        self.storage.clear_all()
        self._history_changed()
        self.popup.refresh_list(reset_scroll=True)

    def _on_preview_item(self, clip_id: int) -> None:
        item = self.storage.get_item(clip_id)
        if item is None:
            return
        self.popup.enter_modal()
        try:
            dlg = ClipPreviewDialog(
                item,
                image_path=self.storage.resolve_image_path(item),
                palette=get_palette(self.config.theme),
                lang=self.config.language,
                auto_paste=self.config.auto_paste,
                parent=self.popup,
            )
            dlg.copy_requested.connect(self._on_preview_copy)
            dlg.copy_original_requested.connect(self._on_copy_original)
            dlg.pin_requested.connect(self._on_toggle_pin)
            dlg.exec()
        finally:
            self.popup.exit_modal()
            if self.popup.isVisible():
                self.popup.activateWindow()
                self.popup.search_input.setFocus()

    def _on_preview_copy(self, clip_id: int, auto_paste: bool) -> None:
        if auto_paste:
            self._on_activate_item(clip_id, True)
        else:
            self._copy_item_only(clip_id, show_feedback=True)

    # ------------------------------------------------------------------ settings
    def open_settings(self) -> None:
        if self._settings_dialog is not None and self._settings_dialog.isVisible():
            self._settings_dialog.raise_()
            self._settings_dialog.activateWindow()
            return

        # Release global grabs while Settings is open so the recorder never collides.
        if self._hotkey_listener is not None:
            self._hotkey_listener.suspend_grabs()

        self.popup.enter_modal()
        self.popup.hide()
        saved = False
        try:
            dlg = SettingsDialog(self.config, self.storage, self.session, get_palette(self.config.theme))
            dlg.setWindowIcon(app_icon())
            self._settings_dialog = dlg

            def _handle_saved(new_cfg: AppConfig) -> None:
                nonlocal saved
                saved = True
                self._apply_new_config(new_cfg)

            dlg.config_saved.connect(_handle_saved)
            dlg.clear_unpinned_requested.connect(self._on_clear_unpinned)
            dlg.clear_all_requested.connect(self._on_clear_all)
            dlg.exec()
        finally:
            self._settings_dialog = None
            self.popup.exit_modal()
            if not saved and self._hotkey_listener is not None:
                self._hotkey_listener.resume_grabs()

    def _apply_new_config(self, new_cfg: AppConfig) -> None:
        self.config = new_cfg.validated()
        save_config(self.config)
        set_autostart(self.config.autostart)
        self.storage.prune(self.config.max_history_items)
        self.monitor.update_config(self.config)

        self._apply_qt_app_style()
        self.popup.apply_config(self.config)
        self.tray.refresh_state(config=self.config)

        if self._hotkey_listener is not None:
            self._hotkey_listener.update_bindings(self._global_hotkey_map())

    def quit(self) -> None:
        self._flush_pending_deletes()
        if self._hotkey_listener is not None:
            self._hotkey_listener.stop()
            self._hotkey_listener = None
        if self._wayland_watcher is not None:
            self._wayland_watcher.stop()
            self._wayland_watcher = None
        self.ipc.stop()
        self.tray.hide()
        self.popup.hide()
        self.storage.close()
        self.qt_app.quit()


def run_app(*, show_on_start: bool = True, open_settings: bool = False) -> int:
    # argv[0] becomes the X11 WM_CLASS instance name; make it "clipdeck" (not
    # "__main__.py") so docks, panels and the .desktop file match the windows.
    qt_app = QApplication([__app_id__, *sys.argv[1:]])
    controller = ClipDeckApp(qt_app, show_on_start=show_on_start)
    if not controller.start():
        return 1
    if open_settings:
        QTimer.singleShot(150, controller.open_settings)
    return qt_app.exec()
