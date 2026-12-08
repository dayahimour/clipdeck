"""Main ClipDeck application orchestrator connecting UI, storage, IPC, hotkeys, and monitor."""

from __future__ import annotations

import os
import signal
import socket
import sys

from typing import TYPE_CHECKING

from PyQt6.QtCore import QCoreApplication, QEvent, QObject, QSocketNotifier, Qt, QThreadPool, QTimer
from PyQt6.QtGui import QGuiApplication
from PyQt6.QtWidgets import QApplication, QSystemTrayIcon

from clipdeck import __app_id__, __app_name__, __version__
from clipdeck.config import AppConfig, load_config, save_config
from clipdeck.i18n import tr
from clipdeck.ipc import SingleInstanceServer
from clipdeck.linkclean import clean_links_in_text
from clipdeck.monitor import ClipboardMonitor, trim_process_memory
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
from clipdeck.ui.theme import app_icon, build_app_qss, choose_ui_font, get_palette
from clipdeck.ui.tray import ClipTrayIcon

if TYPE_CHECKING:
    from clipdeck.ui.popup import ClipPopupWindow
    from clipdeck.ui.settings_dialog import SettingsDialog

UNDO_WINDOW_MS = 5000
UI_HIBERNATE_MS = 15_000


class ClipDeckApp(QObject):
    """Coordinates storage, clipboard monitoring, global hotkeys, lazy UI, and the tray."""

    def __init__(
        self,
        qt_app: QApplication,
        *,
        show_on_start: bool = True,
        session: SessionInfo | None = None,
    ) -> None:
        super().__init__()
        self.qt_app = qt_app
        self.qt_app.setApplicationName(__app_name__)
        self.qt_app.setApplicationDisplayName(__app_name__)
        self.qt_app.setDesktopFileName(__app_id__)
        self.qt_app.setApplicationVersion(__version__)
        self.qt_app.setQuitOnLastWindowClosed(False)
        self._window_icon_applied = False

        self.session: SessionInfo = session or detect_session()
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
        self._compositing: bool | None = None
        self._popup: ClipPopupWindow | None = None
        self._active_clipboard_hash: str | None = None
        self._keep_open_pref = False

        self.tray = ClipTrayIcon(self.storage, self.config, parent=self)

        self.ipc = SingleInstanceServer(parent=self)
        self.ipc.set_status_provider(self._status_line)
        self.ipc.command_received.connect(self._on_ipc_command)

        self._hotkey_listener: X11HotkeyListener | None = None
        self._wayland_watcher: WaylandClipboardWatcher | None = None
        self._last_active_window: ActiveWindowSnapshot | None = None
        self._settings_dialog: SettingsDialog | None = None
        self._in_preview = False
        self._show_on_start = show_on_start
        self._pending_deletes: dict[int, QTimer] = {}
        self.tray.set_hidden_ids_provider(lambda: list(self._pending_deletes))

        self._hibernate_timer = QTimer(self)
        self._hibernate_timer.setSingleShot(True)
        self._hibernate_timer.setInterval(UI_HIBERNATE_MS)
        self._hibernate_timer.timeout.connect(self._hibernate_ui)

        self._connect_signals()
        if show_on_start:
            self._ensure_popup()

    # ------------------------------------------------------------------ lazy popup & hibernation
    def _ensure_window_icon(self) -> None:
        if not self._window_icon_applied:
            self._window_icon_applied = True
            self.qt_app.setWindowIcon(app_icon())

    def _ensure_popup(self) -> ClipPopupWindow:
        from clipdeck.ui.popup import ClipPopupWindow

        self._hibernate_timer.stop()
        if self._popup is not None:
            return self._popup
        self._ensure_window_icon()
        if self._compositing is None:
            self._compositing = is_compositing_active(self.session)
        popup = ClipPopupWindow(self.storage, self.config, compositing=self._compositing)
        popup.set_hidden_ids_provider(lambda: list(self._pending_deletes))
        popup.set_paused(self.monitor.paused)
        popup.set_active_clipboard_hash(self._active_clipboard_hash)
        if self._keep_open_pref:
            popup.set_keep_open(True)

        popup.item_activate_requested.connect(self._on_activate_item)
        popup.copy_only_requested.connect(self._on_copy_in_place)
        popup.copy_original_requested.connect(self._on_copy_original)
        popup.copy_clean_text_requested.connect(self._on_copy_clean_text)
        popup.pin_requested.connect(self._on_toggle_pin)
        popup.preview_requested.connect(self._on_preview_item)
        popup.edit_requested.connect(self._on_edit_item)
        popup.delete_requested.connect(self._on_delete_item)
        popup.clear_unpinned_requested.connect(self._on_clear_unpinned)
        popup.pause_toggle_requested.connect(self.toggle_pause)
        popup.settings_requested.connect(self.open_settings)
        popup.quit_requested.connect(self.quit)
        popup.popup_hidden.connect(self._on_popup_hidden)

        self._popup = popup
        return popup

    @property
    def popup(self) -> ClipPopupWindow:
        return self._ensure_popup()

    def _is_popup_visible(self) -> bool:
        return self._popup is not None and self._popup.isVisible()

    def _on_popup_hidden(self) -> None:
        if self._popup is None:
            return
        self._keep_open_pref = self._popup.keep_open
        if not self._in_preview and self._settings_dialog is None and not self._popup.keep_open:
            self._hibernate_timer.start()

    def _hibernate_ui(self) -> None:
        """After a while hidden, drop the popup's rows and return freed heap to the OS.

        The window itself is kept: rebuilding it would add tens of milliseconds to the
        next Super+V, and instant open beats saving a few MB. Rows cost nothing to drop
        because every open rebuilds the list from storage anyway.
        """
        if (
            self._popup is None
            or self._popup.isVisible()
            or self._in_preview
            or self._settings_dialog is not None
            or self._popup.keep_open
        ):
            return
        self._popup.release_cached_resources()
        # Flush Qt's DeferredDelete queue first so the destroyed row widgets are
        # really freed before the heaps are trimmed.
        QCoreApplication.sendPostedEvents(None, QEvent.Type.DeferredDelete)
        self.storage.shrink_memory()
        trim_process_memory()

    def _prewarm_popup(self) -> None:
        """Build the (hidden) popup once the app is idle, so the first Super+V is instant too."""
        self._ensure_popup()
        self._hibernate_ui()

    def _post_dialog_trim(self) -> None:
        self.storage.shrink_memory()
        trim_process_memory()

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
        else:
            QTimer.singleShot(400, self._prewarm_popup)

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
            "hide": self._hide_popup_if_open,
            "pause": self.toggle_pause,
            "settings": self.open_settings,
            "quit": self.quit,
        }
        handler = handlers.get(cmd)
        if handler is not None:
            handler()

    def _hide_popup_if_open(self) -> None:
        if self._popup is not None:
            self._popup.hide()

    def _on_global_hotkey(self, action: str) -> None:
        if action == "toggle":
            self.toggle_popup()
        elif action == "pause":
            self.toggle_pause()

    def _notify(self, msg: str, warning: bool = False, ms: int = 2500) -> None:
        if self._is_popup_visible():
            assert self._popup is not None
            self._popup.show_toast(msg)
        elif self.tray.isVisible():
            icon = QSystemTrayIcon.MessageIcon.Warning if warning else QSystemTrayIcon.MessageIcon.Information
            self.tray.showMessage(__app_name__, msg, icon, ms)

    def _on_hotkey_failed(self, _action: str, shortcut: str) -> None:
        self._notify(tr("toast_hotkey_error", self.config.language, shortcut=shortcut), warning=True, ms=4000)

    def _on_secret_skipped(self) -> None:
        if self._is_popup_visible():
            assert self._popup is not None
            self._popup.show_toast(tr("toast_secret_skipped", self.config.language))

    def _on_link_cleaned(self, _item, removed: int) -> None:
        if self._is_popup_visible():
            assert self._popup is not None
            self._popup.show_toast(tr("toast_link_cleaned", self.config.language, count=removed))

    def _on_copy_original(self, clip_id: int) -> None:
        item = self.storage.get_item(clip_id)
        if item is None or not item.original_text:
            return
        self.monitor.write_text(item.original_text)
        if self._is_popup_visible():
            assert self._popup is not None
            self._popup.show_toast(tr("toast_original_copied", self.config.language))

    def _on_copy_clean_text(self, clip_id: int) -> None:
        item = self.storage.get_item(clip_id)
        if item is None or not item.text_content:
            return
        cleaned, count = clean_links_in_text(item.text_content)
        self.monitor.write_text(cleaned)
        del cleaned, item
        if self._is_popup_visible():
            assert self._popup is not None
            self._popup.show_toast(tr("toast_text_links_cleaned", self.config.language, count=count))

    def _on_system_scheme_changed(self, *_args) -> None:
        if self.config.theme == "system":
            self._apply_qt_app_style()
            if self._popup is not None:
                self._popup.apply_config(self.config)

    def open_popup(self) -> None:
        if self.session.is_x11 and not self._is_popup_visible():
            self._last_active_window = capture_active_window_x11()
        self._ensure_popup().open_popup()

    def toggle_popup(self) -> None:
        if self._is_popup_visible():
            assert self._popup is not None
            self._popup.hide()
        else:
            self.open_popup()

    def toggle_pause(self) -> None:
        paused = self.monitor.toggle_paused()
        self._notify(tr("toast_paused" if paused else "toast_resumed", self.config.language), ms=2000)

    def _on_paused_changed(self, paused: bool) -> None:
        if self._popup is not None:
            self._popup.set_paused(paused)
        self.tray.refresh_state(paused=paused)

    def _history_changed(self) -> None:
        self.tray.schedule_rebuild()

    def _on_item_captured(self, item) -> None:
        self._active_clipboard_hash = item.content_hash
        if self._popup is not None:
            self._popup.set_active_clipboard_hash(item.content_hash)
            if self._popup.isVisible():
                self._popup.refresh_list()
        self._history_changed()

    # ------------------------------------------------------------------ item actions
    def _copy_item_only(self, clip_id: int, *, show_feedback: bool = True) -> bool:
        """Copy an existing item without changing list order or timestamp."""
        item = self.storage.get_item(clip_id)
        if item is None or not self.monitor.write_item_to_clipboard(item):
            return False
        content_hash = item.content_hash
        del item
        self.storage.touch_item(clip_id, reorder=False)
        self._active_clipboard_hash = content_hash
        if self._popup is not None:
            self._popup.set_active_clipboard_hash(content_hash)
            if show_feedback and self._popup.isVisible():
                self._popup.mark_item_copied(clip_id, content_hash)
        return True

    def _on_copy_in_place(self, clip_id: int) -> None:
        self._copy_item_only(clip_id, show_feedback=True)

    def _on_activate_item(self, clip_id: int, auto_paste: bool) -> None:
        item = self.storage.get_item(clip_id)
        if item is None or not self.monitor.write_item_to_clipboard(item):
            return
        content_hash = item.content_hash
        del item
        self.storage.touch_item(clip_id, reorder=False)
        self._active_clipboard_hash = content_hash
        if self._popup is not None:
            self._popup.set_active_clipboard_hash(content_hash)
            self._popup.hide()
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
            if self._popup is not None:
                self._popup.refresh_list()
                self._popup.show_toast(tr("toast_pinned" if updated.pinned else "toast_unpinned", self.config.language))

    def _on_delete_item(self, clip_id: int) -> None:
        """Hide immediately, delete for real after the undo window closes."""
        if clip_id in self._pending_deletes or self.storage.get_summary_item(clip_id) is None:
            return
        timer = QTimer(self)
        timer.setSingleShot(True)
        timer.timeout.connect(lambda cid=clip_id: self._commit_delete(cid))
        timer.start(UNDO_WINDOW_MS)
        self._pending_deletes[clip_id] = timer
        self._history_changed()
        if self._popup is not None:
            self._popup.refresh_list()
            self._popup.show_toast(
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
            if self._popup is not None:
                self._popup.refresh_list()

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
        if self._popup is not None:
            self._popup.refresh_list(reset_scroll=True)
            if self._popup.isVisible():
                self._popup.show_toast(tr("toast_cleared", self.config.language, count=removed))
        QTimer.singleShot(0, self._post_dialog_trim)

    def _on_tray_clear_unpinned(self) -> None:
        if self.config.confirm_clear:
            from clipdeck.ui.widgets import ConfirmDialog

            self._ensure_window_icon()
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
        if self._popup is not None:
            self._popup.refresh_list(reset_scroll=True)
        QTimer.singleShot(0, self._post_dialog_trim)

    def _on_edit_item(self, clip_id: int) -> None:
        self._on_preview_item(clip_id, start_editing=True)

    def _on_preview_item(self, clip_id: int, start_editing: bool = False) -> None:
        from clipdeck.ui.preview_dialog import ClipPreviewDialog

        item = self.storage.get_item(clip_id)
        if item is None:
            return
        self._ensure_window_icon()
        popup = self._ensure_popup()
        self._in_preview = True
        self._hibernate_timer.stop()
        popup.enter_modal()
        try:
            dlg = ClipPreviewDialog(
                item,
                image_path=self.storage.resolve_image_path(item),
                palette=get_palette(self.config.theme),
                lang=self.config.language,
                auto_paste=self.config.auto_paste,
                max_chars=self.config.max_text_chars,
                start_editing=start_editing and item.kind == "text",
                parent=popup,
            )
            dlg.edit_saved.connect(self._on_edit_saved)
            dlg.copy_requested.connect(self._on_preview_copy)
            dlg.copy_original_requested.connect(self._on_copy_original)
            dlg.pin_requested.connect(self._on_toggle_pin)
            dlg.exec()
            dlg.deleteLater()
        finally:
            del item
            self._in_preview = False
            popup.exit_modal()
            if popup.isVisible():
                popup.activateWindow()
                popup.search_input.setFocus()
            else:
                self._on_popup_hidden()
            QTimer.singleShot(0, self._post_dialog_trim)

    def _on_edit_saved(self, clip_id: int, text: str) -> None:
        """Save an edited clip in place and offer Undo (same 5 s window as delete)."""
        if len(text) > self.config.max_text_chars:
            return  # the editor never offers Save past the limit; guard anyway
        edit = self.storage.edit_text(clip_id, text)
        del text
        if edit is None:
            return
        self._history_changed()
        if self._popup is not None:
            self._popup.refresh_list()
            if self._popup.isVisible():
                # The toast holds the previous text only until it fades out.
                self._popup.show_toast(
                    tr("toast_edited", self.config.language),
                    action_text=tr("toast_undo", self.config.language),
                    on_action=lambda e=edit: self._undo_edit(e),
                    duration_ms=UNDO_WINDOW_MS,
                )

    def _undo_edit(self, edit) -> None:
        if self.storage.undo_edit(edit) is None:
            return
        self._history_changed()
        if self._popup is not None:
            self._popup.refresh_list()

    def _on_preview_copy(self, clip_id: int, auto_paste: bool) -> None:
        if auto_paste:
            self._on_activate_item(clip_id, True)
        else:
            self._copy_item_only(clip_id, show_feedback=True)

    # ------------------------------------------------------------------ settings
    def open_settings(self) -> None:
        from clipdeck.ui.settings_dialog import SettingsDialog

        if self._settings_dialog is not None and self._settings_dialog.isVisible():
            self._settings_dialog.raise_()
            self._settings_dialog.activateWindow()
            return

        self._ensure_window_icon()
        self._hibernate_timer.stop()

        # Release global grabs while Settings is open so the recorder never collides.
        if self._hotkey_listener is not None:
            self._hotkey_listener.suspend_grabs()

        if self._popup is not None:
            self._popup.enter_modal()
            self._popup.hide()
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
            dlg.deleteLater()
        finally:
            self._settings_dialog = None
            if self._popup is not None:
                self._popup.exit_modal()
                self._on_popup_hidden()
            if not saved and self._hotkey_listener is not None:
                self._hotkey_listener.resume_grabs()
            QTimer.singleShot(0, self._post_dialog_trim)

    def _apply_new_config(self, new_cfg: AppConfig) -> None:
        self.config = new_cfg.validated()
        save_config(self.config)
        set_autostart(self.config.autostart)
        self.storage.prune(self.config.max_history_items)
        self.monitor.update_config(self.config)

        self._apply_qt_app_style()
        if self._popup is not None:
            self._popup.apply_config(self.config)
        self.tray.refresh_state(config=self.config)

        if self._hotkey_listener is not None:
            self._hotkey_listener.update_bindings(self._global_hotkey_map())

    def quit(self) -> None:
        self._hibernate_timer.stop()
        self._flush_pending_deletes()
        if self._hotkey_listener is not None:
            self._hotkey_listener.stop()
            self._hotkey_listener = None
        if self._wayland_watcher is not None:
            self._wayland_watcher.stop()
            self._wayland_watcher = None
        self.ipc.stop()
        self.tray.hide()
        if self._popup is not None:
            self._popup.hide()
            self._popup.close()
        self.storage.close()
        self.qt_app.quit()


def _create_lean_qapplication(session: SessionInfo, argv: list[str]) -> QApplication:
    """Construct QApplication without pulling in the unused GTK3 platform theme.

    ClipDeck paints its own complete Graphite/Paper QSS design system and custom dialogs.
    On GTK desktops (XFCE/Xubuntu sets `QT_QPA_PLATFORMTHEME=gtk2`, GNOME/Mint/etc.),
    skipping Qt's `libqgtk3` platformtheme avoids mapping `libgtk-3.so`, `libgdk-3.so`,
    and four background GLib threads (~24 MB RSS / ~5.5 MB Private RAM), while restoring
    all environment variables immediately afterwards so child apps (`xdg-open`) and
    session reporting see the true desktop environment.
    """
    current_theme = os.environ.get("QT_QPA_PLATFORMTHEME", "").strip().lower()
    bypass_gtk_plugin = (
        current_theme in ("", "gtk", "gtk2", "gtk3", "gnome")
        and "kde" not in session.desktop.lower()
    )
    orig_xdg = os.environ.get("XDG_CURRENT_DESKTOP")
    orig_ds = os.environ.get("DESKTOP_SESSION")
    orig_pt = os.environ.get("QT_QPA_PLATFORMTHEME")
    if bypass_gtk_plugin:
        os.environ["XDG_CURRENT_DESKTOP"] = ""
        os.environ["DESKTOP_SESSION"] = ""
        os.environ["QT_QPA_PLATFORMTHEME"] = ""
    try:
        app = QApplication(argv)
        # Keep Qt's background image-scaling thread pool tiny and short-lived so
        # thumbnail scaling never leaves idle worker threads + arenas around.
        pool = QThreadPool.globalInstance()
        if pool is not None:
            pool.setMaxThreadCount(min(2, max(1, pool.maxThreadCount())))
            pool.setExpiryTimeout(1000)
        return app
    finally:
        if bypass_gtk_plugin:
            if orig_pt is not None:
                os.environ["QT_QPA_PLATFORMTHEME"] = orig_pt
            else:
                os.environ.pop("QT_QPA_PLATFORMTHEME", None)
            if orig_xdg is not None:
                os.environ["XDG_CURRENT_DESKTOP"] = orig_xdg
            else:
                os.environ.pop("XDG_CURRENT_DESKTOP", None)
            if orig_ds is not None:
                os.environ["DESKTOP_SESSION"] = orig_ds
            else:
                os.environ.pop("DESKTOP_SESSION", None)


def _tune_allocator() -> None:
    """Make glibc return freed memory to the kernel instead of hoarding it.

    Must run before Qt starts its threads. Large buffers (decoded images, multi-MB
    texts) are served by mmap and unmapped on free; at most two malloc arenas exist,
    so idle helper threads can't each pin a private 64 MB arena.
    """
    try:
        import ctypes

        libc = ctypes.CDLL("libc.so.6")
    except OSError:
        return
    M_TRIM_THRESHOLD, M_MMAP_THRESHOLD, M_ARENA_MAX = -1, -3, -8
    for param, value in ((M_ARENA_MAX, 2), (M_MMAP_THRESHOLD, 128 * 1024), (M_TRIM_THRESHOLD, 256 * 1024)):
        try:
            libc.mallopt(param, value)
        except Exception:
            pass


def run_app(*, show_on_start: bool = True, open_settings: bool = False) -> int:
    _tune_allocator()
    session = detect_session()
    # argv[0] becomes the X11 WM_CLASS instance name; make it "clipdeck" (not
    # "__main__.py") so docks, panels and the .desktop file match the windows.
    qt_app = _create_lean_qapplication(session, [__app_id__, *sys.argv[1:]])
    controller = ClipDeckApp(qt_app, show_on_start=show_on_start, session=session)
    if not controller.start():
        return 1
    if open_settings:
        QTimer.singleShot(150, controller.open_settings)
    return qt_app.exec()
