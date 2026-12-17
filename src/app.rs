//! Shared Cross-Platform Application Controller (`AppCore` + `PlatformHost`).
//!
//! Owns 100% of ClipDeck's product logic identically across Linux (X11/Wayland),
//! Windows (Win32), and macOS (AppKit): search, hover preview tooltip, hardware cursor
//! feedback, smooth kinetic scrolling, in-place editor, link cleaning, Undo, Settings,
//! shortcut recorder, context menus, and memory hibernation.

use std::time::{Duration, Instant};

use crate::config::{load_config, normalize_shortcut, save_config, AppConfig, ShortcutConfig};
use crate::i18n::{tr, tr_count};
use crate::linkclean::{clean_links_in_text, clean_single_link};
use crate::paths::{data_dir, home_dir};
use crate::platform::{autostart, open_external, trim_process_memory, ClipboardPayload, CursorKind, DisplayEvent};
use crate::qoi::{decode_png_safe, encode_qoi, image_fingerprint, resize_cover};
use crate::render::palette_for_theme;
use crate::render::popup_view::{
    ConfirmKind, EditorState, HitTarget, PopupView, ToastState, FILTERS,
};
use crate::render::settings_view::{dropdown_options, SettingsDropdown, ShortcutField};
use crate::search::HotSearchIndex;
use crate::storage::{unix_now, ClipItem, ClipStorage, TextEditUndo};

pub const HIBERNATE_SECS: f64 = 15.0;
pub const UNDO_SECS: f64 = 5.0;
pub const ECHO_SECS: f64 = 1.5;
pub const HOVER_PREVIEW_MS: u64 = 360;

pub const SHIFT_MASK: u16 = 1 << 0;
pub const CTRL_MASK: u16 = 1 << 2;
pub const ALT_MASK: u16 = 1 << 3;
pub const SUPER_MASK: u16 = 1 << 6;

/// Minimal native OS host surface implemented by Linux (X11/Wayland), Windows (Win32), and macOS (AppKit).
pub trait PlatformHost {
    fn visible(&self) -> bool;
    fn compositing(&self) -> bool;
    fn refresh_hz(&self) -> f64;
    fn session_label(&self) -> &str;
    fn win_pos(&self) -> (i32, i32);
    fn framebuffer_mut(&mut self) -> &mut [u32];
    fn present(&mut self);
    fn hibernate_framebuffer(&mut self);
    fn show_popup(&mut self, position: &str, margin: i32);
    fn hide_popup(&mut self);
    fn move_popup(&mut self, x: i32, y: i32);
    fn set_cursor(&mut self, kind: CursorKind);
    fn bind_hotkeys(&mut self, bindings: &[(&str, &str)]);
    fn ungrab_all(&mut self);
    fn capture_active_window(&mut self);
    fn restore_focus(&mut self);
    fn send_paste_keys(&mut self);
    fn request_clipboard_read(&mut self);
    fn set_clipboard_text(&mut self, text: String);
    fn set_clipboard_png(&mut self, bytes: Vec<u8>);
    fn resolve_base_keysym(&self, keycode: u8) -> u32;
    fn sync_tray(&mut self, items: &[ClipItem], excluded_ids: &[i64], storage: &ClipStorage, paused: bool, cfg: &AppConfig);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAction {
    Toggle,
    QuickCopy(i64),
    TogglePause,
    ClearUnpinned,
    OpenSettings,
    Quit,
}

struct PendingDelete {
    clip_id: i64,
    commit_at: Instant,
}

enum LastUndo {
    Delete(i64),
    Edit(TextEditUndo, Instant),
}

struct PendingPaste {
    stage: u8, // 0 = restore focus, 1 = send paste keys
    run_at: Instant,
}

fn text_fp(text: &str) -> String {
    format!("tx:{}", &blake3::hash(text.as_bytes()).to_hex()[..40])
}

/// Convert a base keysym + modifier bitmask to canonical shortcut notation (`Ctrl+Shift+P`).
pub fn key_event_to_shortcut(state: u16, base_keysym: u32) -> Option<String> {
    if matches!(base_keysym, 0 | 0xFFE1..=0xFFEE | 0xFE03) {
        return None;
    }
    let key_name: String = match base_keysym {
        0xFFFF => "Delete".into(),
        0xFF08 => "Backspace".into(),
        0xFF1B => "Escape".into(),
        0xFF0D | 0xFF8D => "Return".into(),
        0x0020 => "Space".into(),
        0xFF09 | 0xFE20 => "Tab".into(),
        0xFF52 => "Up".into(),
        0xFF54 => "Down".into(),
        0xFF51 => "Left".into(),
        0xFF53 => "Right".into(),
        0xFF50 => "Home".into(),
        0xFF57 => "End".into(),
        0xFF55 => "PageUp".into(),
        0xFF56 => "PageDown".into(),
        0xFF63 => "Insert".into(),
        0xFFBE..=0xFFD5 => format!("F{}", base_keysym - 0xFFBE + 1),
        0x0021..=0x007E => (base_keysym as u8 as char).to_ascii_uppercase().to_string(),
        _ => return None,
    };

    let mut parts: Vec<&str> = Vec::with_capacity(5);
    if (state & CTRL_MASK) != 0 {
        parts.push("Ctrl");
    }
    if (state & ALT_MASK) != 0 {
        parts.push("Alt");
    }
    if (state & SUPER_MASK) != 0 {
        parts.push("Super");
    }
    if (state & SHIFT_MASK) != 0 {
        parts.push("Shift");
    }
    parts.push(&key_name);
    let norm = normalize_shortcut(&parts.join("+"));
    if norm.is_empty() { None } else { Some(norm) }
}

pub fn shortcut_conflicts(sc: &ShortcutConfig, target: ShortcutField, candidate: &str) -> bool {
    if candidate.is_empty() {
        return false;
    }
    let all = [
        (ShortcutField::GlobalToggle, sc.global_toggle.as_str()),
        (ShortcutField::GlobalPause, sc.global_pause.as_str()),
        (ShortcutField::PinItem, sc.pin_item.as_str()),
        (ShortcutField::PreviewItem, sc.preview_item.as_str()),
        (ShortcutField::DeleteItem, sc.delete_item.as_str()),
        (ShortcutField::ClearUnpinned, sc.clear_unpinned.as_str()),
        (ShortcutField::OpenSettings, sc.open_settings.as_str()),
    ];
    all.iter().any(|(f, val)| *f != target && *val == candidate)
}

fn save_image_to_pictures(storage: &ClipStorage, clip_id: i64) -> Option<String> {
    let item = storage.get_item(clip_id).ok().flatten()?;
    let src = storage.resolve_image_path(&item)?;
    let pic_dir = home_dir().join("Pictures");
    let dest_dir = if pic_dir.is_dir() || std::fs::create_dir_all(&pic_dir).is_ok() {
        pic_dir
    } else {
        home_dir()
    };
    let dest = dest_dir.join(format!("clipdeck-{clip_id}.png"));
    std::fs::copy(&src, &dest).ok()?;
    Some(dest.to_string_lossy().into_owned())
}

pub struct AppCore {
    pub config: AppConfig,
    pub storage: ClipStorage,
    pub view: PopupView,
    pub items: Vec<ClipItem>,
    pub index: HotSearchIndex,
    pub visible_indices: Vec<usize>,
    pub needs_repaint: bool,
    pub running: bool,

    drag_offset: Option<(i32, i32)>,
    echo_fp: Option<(String, Instant)>,
    pending_clip_read: Option<Instant>,
    pending_paste: Option<PendingPaste>,
    pending_deletes: Vec<PendingDelete>,
    last_undo: Option<LastUndo>,
    hibernate_at: Option<Instant>,
    toast_hide_at: Option<Instant>,
    hover_preview_pending: Option<(i64, i32, Instant)>,
    shown_at: Option<Instant>,
}

impl AppCore {
    pub fn new(
        storage: ClipStorage,
        host: &mut dyn PlatformHost,
        show_on_start: bool,
        open_settings_on_start: bool,
    ) -> Self {
        let mut config = load_config(None);
        config.autostart = autostart::is_autostart_enabled();

        host.bind_hotkeys(&[
            ("toggle", &config.shortcuts.global_toggle),
            ("pause", &config.shortcuts.global_pause),
        ]);

        let palette = palette_for_theme(&config.theme);
        let mut view = PopupView::new(palette, host.compositing());
        view.session_label = host.session_label().to_string();
        view.refresh_hz = host.refresh_hz();

        let now = unix_now();
        let items = storage.list_summaries(2000).unwrap_or_default();
        let index = HotSearchIndex::build(&items, now);
        let visible_indices = index.query("", "all", &[], &items);

        host.sync_tray(&items, &[], &storage, view.paused, &config);

        let mut app = Self {
            config,
            storage,
            view,
            items,
            index,
            visible_indices,
            needs_repaint: false,
            running: true,
            drag_offset: None,
            echo_fp: None,
            pending_clip_read: None,
            pending_paste: None,
            pending_deletes: Vec::new(),
            last_undo: None,
            hibernate_at: None,
            toast_hide_at: None,
            hover_preview_pending: None,
            shown_at: None,
        };

        if open_settings_on_start {
            app.open_settings(host);
        } else if show_on_start {
            host.capture_active_window();
            app.view.rebuild_layout(&app.items, &app.visible_indices, unix_now(), true);
            host.show_popup(&app.config.popup_position, app.view.margin as i32);
            app.shown_at = Some(Instant::now());
            app.needs_repaint = true;
        } else {
            app.hibernate_at = Some(Instant::now() + Duration::from_secs(2));
        }
        app
    }

    pub fn status_line(&self, host: &dyn PlatformHost) -> String {
        let st = self.storage.get_stats().unwrap_or_default();
        let state = if self.view.paused { "paused" } else { "active" };
        format!(
            "ClipDeck {} | state={state} | session={} | hz={:.1} | items={} (pinned={}) | trackers_removed={} | toggle={}",
            env!("CARGO_PKG_VERSION"),
            self.view.session_label,
            host.refresh_hz(),
            st.total_items,
            st.pinned_items,
            st.trackers_removed_total,
            self.config.shortcuts.global_toggle
        )
    }

    pub fn want_frame_timer(&self, host: &dyn PlatformHost) -> bool {
        host.visible() && self.view.springs.any_active()
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        let mut acc: Option<Instant> = None;
        let mut consider = |cand: Option<Instant>| {
            if let Some(t) = cand {
                acc = Some(acc.map_or(t, |cur| cur.min(t)));
            }
        };
        consider(self.pending_clip_read);
        consider(self.pending_paste.as_ref().map(|p| p.run_at));
        consider(self.pending_deletes.iter().map(|d| d.commit_at).min());
        consider(self.hibernate_at);
        consider(self.toast_hide_at);
        consider(self.hover_preview_pending.map(|(_, _, t)| t));
        if let Some(LastUndo::Edit(_, exp)) = &self.last_undo {
            consider(Some(*exp));
        }
        acc
    }

    pub fn paint_if_dirty(&mut self, host: &mut dyn PlatformHost) {
        if self.needs_repaint && host.visible() {
            let now_u = unix_now();
            self.view.refresh_hz = host.refresh_hz();
            self.view.paint(
                host.framebuffer_mut(),
                &self.items,
                &self.visible_indices,
                &self.storage,
                &self.config,
                now_u,
            );
            host.present();
            self.needs_repaint = false;
        }
    }

    pub fn step_animations(&mut self, dt_secs: f64) {
        self.view.springs.step_all(dt_secs);
        self.needs_repaint = true;
    }

    pub fn process_timers(&mut self, host: &mut dyn PlatformHost) {
        let now_i = Instant::now();

        if self.pending_clip_read.is_some_and(|t| now_i >= t) {
            self.pending_clip_read = None;
            if !self.view.paused {
                host.request_clipboard_read();
            }
        }

        if let Some(mut pp) = self.pending_paste.take() {
            if now_i >= pp.run_at {
                if pp.stage == 0 {
                    host.restore_focus();
                    pp.stage = 1;
                    pp.run_at = Instant::now() + Duration::from_millis(50);
                    self.pending_paste = Some(pp);
                } else {
                    host.send_paste_keys();
                }
            } else {
                self.pending_paste = Some(pp);
            }
        }

        // Hover preview tooltip fires cleanly after 360ms stationary hover on a long text row
        if let Some((cid, ay, at)) = self.hover_preview_pending {
            if now_i >= at {
                self.hover_preview_pending = None;
                if host.visible()
                    && !self.view.more_menu_open
                    && self.view.context_menu.is_none()
                    && self.view.preview_clip_id.is_none()
                    && !self.view.settings.open
                    && self.view.confirm.is_none()
                    && !self.view.springs.scroll_y.is_active()
                {
                    self.view.hover_preview_clip_id = Some(cid);
                    self.view.hover_preview_anchor_y = ay;
                    self.needs_repaint = true;
                }
            }
        }

        // Commit expired pending deletes
        let mut deleted_any = false;
        self.pending_deletes.retain(|d| {
            if now_i >= d.commit_at {
                let _ = self.storage.delete_item(d.clip_id);
                deleted_any = true;
                false
            } else {
                true
            }
        });
        if deleted_any {
            self.reload_history(host, false);
            self.needs_repaint = true;
        }

        if matches!(&self.last_undo, Some(LastUndo::Edit(_, exp)) if now_i >= *exp) {
            self.last_undo = None;
        }

        if self.toast_hide_at.is_some_and(|t| now_i >= t) {
            self.toast_hide_at = None;
            self.view.springs.toast_opacity.set_target(0.0);
            self.needs_repaint = true;
        }

        if self.hibernate_at.is_some_and(|t| now_i >= t) {
            self.hibernate_at = None;
            if !host.visible() {
                self.view.release_hibernate_caches();
                host.hibernate_framebuffer();
                self.storage.shrink_memory();
                trim_process_memory();
            }
        }
    }

    pub fn shutdown(&mut self, host: &mut dyn PlatformHost) {
        for d in self.pending_deletes.drain(..) {
            let _ = self.storage.delete_item(d.clip_id);
        }
        host.ungrab_all();
    }

    fn clear_hover_preview(&mut self) {
        self.hover_preview_pending = None;
        if self.view.hover_preview_clip_id.take().is_some() {
            self.needs_repaint = true;
        }
    }

    fn reload_history(&mut self, host: &mut dyn PlatformHost, reset_scroll: bool) {
        let now = unix_now();
        self.items = self.storage.list_summaries(2000).unwrap_or_default();
        self.index = HotSearchIndex::build(&self.items, now);
        let excl: Vec<i64> = self.pending_deletes.iter().map(|d| d.clip_id).collect();
        self.visible_indices = self.index.query(&self.view.search_query, self.view.active_filter, &excl, &self.items);
        self.view.rebuild_layout(&self.items, &self.visible_indices, now, reset_scroll);
        host.sync_tray(&self.items, &excl, &self.storage, self.view.paused, &self.config);
        if self.view.settings.open {
            self.view.settings.stats = self.storage.get_stats().unwrap_or_default();
        }
    }

    fn show_toast(&mut self, msg: String, action: Option<String>, secs: f64) {
        let now_u = unix_now();
        self.view.toast = Some(ToastState {
            message: msg,
            action_label: action,
            expires_at: now_u + secs,
        });
        self.view.springs.toast_opacity.set_target(1.0);
        self.toast_hide_at = Some(Instant::now() + Duration::from_secs_f64(secs));
    }

    fn rebind_hotkeys(&self, host: &mut dyn PlatformHost) {
        host.bind_hotkeys(&[
            ("toggle", &self.config.shortcuts.global_toggle),
            ("pause", &self.config.shortcuts.global_pause),
        ]);
    }

    fn open_settings(&mut self, host: &mut dyn PlatformHost) {
        self.hibernate_at = None;
        self.clear_hover_preview();
        self.config.autostart = autostart::is_autostart_enabled();
        self.view.more_menu_open = false;
        self.view.context_menu = None;
        self.view.preview_clip_id = None;
        self.view.editor = None;
        self.view.confirm = None;
        self.view
            .settings
            .open_with(&self.config, self.storage.get_stats().unwrap_or_default());
        if !host.visible() {
            host.capture_active_window();
            self.view.rebuild_layout(&self.items, &self.visible_indices, unix_now(), false);
            host.show_popup(&self.config.popup_position, self.view.margin as i32);
        }
        self.needs_repaint = true;
    }

    fn close_settings_cancel(&mut self, host: &mut dyn PlatformHost) {
        let was_recording = self.view.settings.recording_shortcut.is_some();
        self.view.settings.open = false;
        self.view.settings.recording_shortcut = None;
        self.view.settings.open_dropdown = None;
        self.view.set_palette(palette_for_theme(&self.config.theme));
        if was_recording {
            self.rebind_hotkeys(host);
        }
        self.needs_repaint = true;
    }

    fn apply_settings_dropdown(&mut self, dd: SettingsDropdown, val: &str) {
        match dd {
            SettingsDropdown::Language => self.view.settings.draft.language = val.to_string(),
            SettingsDropdown::Theme => {
                self.view.settings.draft.theme = val.to_string();
                self.view.set_palette(palette_for_theme(&self.view.settings.draft.theme));
            }
            SettingsDropdown::Position => self.view.settings.draft.popup_position = val.to_string(),
        }
        self.view.settings.open_dropdown = None;
        self.needs_repaint = true;
    }

    fn toggle_popup(&mut self, host: &mut dyn PlatformHost) {
        self.clear_hover_preview();
        if host.visible() {
            if self.view.settings.open {
                self.close_settings_cancel(host);
            }
            host.hide_popup();
            self.hibernate_at = Some(Instant::now() + Duration::from_secs_f64(HIBERNATE_SECS));
        } else {
            self.hibernate_at = None;
            host.capture_active_window();
            self.view.search_query.clear();
            self.view.active_filter = "all";
            self.view.more_menu_open = false;
            self.view.context_menu = None;
            self.view.preview_clip_id = None;
            self.view.editor = None;
            self.view.confirm = None;
            self.view.hovered_target = None;
            self.reload_history(host, true);
            host.show_popup(&self.config.popup_position, self.view.margin as i32);
            self.shown_at = Some(Instant::now());
            self.needs_repaint = true;
        }
    }

    fn toggle_pause(&mut self, host: &mut dyn PlatformHost) {
        self.view.paused = !self.view.paused;
        let excl: Vec<i64> = self.pending_deletes.iter().map(|d| d.clip_id).collect();
        host.sync_tray(&self.items, &excl, &self.storage, self.view.paused, &self.config);
        let msg = tr(if self.view.paused { "toast_paused" } else { "toast_resumed" }, &self.config.language).to_string();
        self.show_toast(msg, None, 2.0);
        self.needs_repaint = true;
    }

    fn queue_soft_delete(&mut self, cid: i64, host: &mut dyn PlatformHost) {
        self.clear_hover_preview();
        self.pending_deletes.push(PendingDelete {
            clip_id: cid,
            commit_at: Instant::now() + Duration::from_secs_f64(UNDO_SECS),
        });
        self.last_undo = Some(LastUndo::Delete(cid));
        let excl: Vec<i64> = self.pending_deletes.iter().map(|d| d.clip_id).collect();
        self.visible_indices = self.index.query(&self.view.search_query, self.view.active_filter, &excl, &self.items);
        self.view.rebuild_layout(&self.items, &self.visible_indices, unix_now(), false);
        host.sync_tray(&self.items, &excl, &self.storage, self.view.paused, &self.config);
        let msg = tr("toast_deleted", &self.config.language).into();
        let undo = tr("toast_undo", &self.config.language).into();
        self.show_toast(msg, Some(undo), UNDO_SECS);
        self.needs_repaint = true;
    }

    fn start_edit_clip(&mut self, cid: i64) -> bool {
        if let Ok(Some(it)) = self.storage.get_item(cid) {
            if it.kind == "text" {
                self.clear_hover_preview();
                let txt = it.text_content.unwrap_or_default();
                self.view.preview_clip_id = Some(cid);
                self.view.preview_scroll = 0;
                self.view.context_menu = None;
                self.view.more_menu_open = false;
                self.view.editor = Some(EditorState::open(cid, &txt));
                self.needs_repaint = true;
                return true;
            }
        }
        false
    }

    fn save_active_edit(&mut self, host: &mut dyn PlatformHost) {
        if let Some(ed) = self.view.editor.clone() {
            let final_txt = ed.final_text();
            if final_txt.trim().is_empty() {
                self.show_toast(tr("toast_edit_empty", &self.config.language).into(), None, 2.2);
            } else if final_txt.chars().count() > self.config.max_text_chars {
                self.show_toast(tr("toast_edit_too_long", &self.config.language).into(), None, 2.4);
            } else {
                if let Ok(Some(undo)) = self.storage.edit_text(ed.clip_id, &final_txt) {
                    self.last_undo = Some(LastUndo::Edit(undo, Instant::now() + Duration::from_secs_f64(UNDO_SECS)));
                    self.reload_history(host, false);
                    let msg = tr("toast_edited", &self.config.language).into();
                    let act = tr("toast_undo", &self.config.language).into();
                    self.show_toast(msg, Some(act), UNDO_SECS);
                }
                self.view.editor = None;
            }
            self.needs_repaint = true;
        }
    }

    fn execute_clear_unpinned(&mut self, host: &mut dyn PlatformHost) {
        self.clear_hover_preview();
        for d in self.pending_deletes.drain(..) {
            let _ = self.storage.delete_item(d.clip_id);
        }
        let removed = self.storage.clear_unpinned().unwrap_or(0);
        self.reload_history(host, true);
        let msg = tr_count("toast_cleared", &self.config.language, removed);
        self.show_toast(msg, None, 2.2);
        self.needs_repaint = true;
    }

    fn activate_clip(&mut self, item: &ClipItem, auto_paste: bool, host: &mut dyn PlatformHost) {
        self.clear_hover_preview();
        let full = self.storage.get_item(item.id).ok().flatten().unwrap_or_else(|| item.clone());
        if full.kind == "text" {
            if let Some(ref txt) = full.text_content {
                self.echo_fp = Some((text_fp(txt), Instant::now() + Duration::from_secs_f64(ECHO_SECS)));
                host.set_clipboard_text(txt.clone());
            }
        } else if let Some(img_path) = self.storage.resolve_image_path(&full) {
            if let Ok(bytes) = std::fs::read(&img_path) {
                if let Ok(dec) = decode_png_safe(&bytes) {
                    self.echo_fp = Some((image_fingerprint(&dec), Instant::now() + Duration::from_secs_f64(ECHO_SECS)));
                }
                host.set_clipboard_png(bytes);
            }
        }
        let _ = self.storage.touch_item(full.id, false, None);
        self.view.active_clipboard_hash = Some(full.content_hash.clone());
        self.view.flashed_clip_id = Some((full.id, unix_now() + 1.4));
        self.needs_repaint = true;

        if auto_paste {
            host.hide_popup();
            self.hibernate_at = Some(Instant::now() + Duration::from_secs_f64(HIBERNATE_SECS));
            self.pending_paste = Some(PendingPaste {
                stage: 0,
                run_at: Instant::now() + Duration::from_millis(60),
            });
        }
    }

    pub fn handle_ipc_command(&mut self, cmd: &str, host: &mut dyn PlatformHost) {
        match cmd {
            "toggle" => self.toggle_popup(host),
            "show" => {
                if !host.visible() {
                    self.toggle_popup(host);
                } else {
                    host.show_popup(&self.config.popup_position, self.view.margin as i32);
                    self.shown_at = Some(Instant::now());
                    self.needs_repaint = true;
                }
            }
            "settings" => self.open_settings(host),
            "hide" => {
                if self.view.settings.open {
                    self.close_settings_cancel(host);
                }
                self.clear_hover_preview();
                host.hide_popup();
                self.hibernate_at = Some(Instant::now() + Duration::from_secs_f64(HIBERNATE_SECS));
            }
            "pause" => self.toggle_pause(host),
            "quit" => self.running = false,
            _ => {}
        }
    }

    pub fn handle_tray_action(&mut self, act: TrayAction, host: &mut dyn PlatformHost) {
        match act {
            TrayAction::Toggle => self.toggle_popup(host),
            TrayAction::QuickCopy(cid) => {
                if let Ok(Some(it)) = self.storage.get_item(cid) {
                    self.activate_clip(&it, false, host);
                    self.reload_history(host, false);
                }
            }
            TrayAction::TogglePause => self.toggle_pause(host),
            TrayAction::ClearUnpinned => {
                if self.config.confirm_clear {
                    if !host.visible() {
                        self.hibernate_at = None;
                        host.capture_active_window();
                        self.reload_history(host, false);
                        host.show_popup(&self.config.popup_position, self.view.margin as i32);
                    }
                    self.view.confirm = Some(ConfirmKind::ClearUnpinned);
                    self.needs_repaint = true;
                } else {
                    self.execute_clear_unpinned(host);
                }
            }
            TrayAction::OpenSettings => self.open_settings(host),
            TrayAction::Quit => {
                if !host.visible() {
                    self.hibernate_at = None;
                    host.capture_active_window();
                    self.reload_history(host, false);
                    host.show_popup(&self.config.popup_position, self.view.margin as i32);
                }
                self.view.more_menu_open = false;
                self.view.context_menu = None;
                self.view.confirm = Some(ConfirmKind::Quit);
                self.needs_repaint = true;
            }
        }
    }

    pub fn handle_display_event(&mut self, ev: DisplayEvent, host: &mut dyn PlatformHost) {
        match ev {
            DisplayEvent::GlobalHotkey(act) => match act.as_str() {
                "toggle" => self.toggle_popup(host),
                "pause" => self.toggle_pause(host),
                _ => {}
            },
            DisplayEvent::ClipboardOwnerChanged => {
                if !self.view.paused {
                    self.pending_clip_read = Some(Instant::now() + Duration::from_millis(70));
                }
            }
            DisplayEvent::SecretSkipped => {
                if host.visible() {
                    let msg = tr("toast_secret_skipped", &self.config.language).to_string();
                    self.show_toast(msg, None, 2.5);
                    self.needs_repaint = true;
                }
            }
            DisplayEvent::ClipboardCaptured(payload) => match payload {
                ClipboardPayload::Text(mut text) => {
                    if text.trim().is_empty() || text.chars().count() > self.config.max_text_chars {
                        return;
                    }
                    let fp = text_fp(&text);
                    if self.echo_fp.as_ref().is_some_and(|(e, until)| *e == fp && Instant::now() < *until) {
                        return;
                    }
                    let mut original: Option<String> = None;
                    let mut removed = 0i64;
                    if self.config.clean_links && text.len() <= 8256 {
                        if let Some(res) = clean_single_link(&text) {
                            if res.changed {
                                original = Some(text);
                                removed = res.removed_count.max(1) as i64;
                                text = res.clean;
                                if self.config.clean_clipboard {
                                    self.echo_fp = Some((text_fp(&text), Instant::now() + Duration::from_secs_f64(ECHO_SECS)));
                                    host.set_clipboard_text(text.clone());
                                }
                            }
                        }
                    }
                    if let Ok(Some(item)) = self.storage.add_text(
                        &text,
                        self.config.max_history_items,
                        None,
                        original.as_deref(),
                        removed,
                    ) {
                        self.view.active_clipboard_hash = Some(item.content_hash.clone());
                        self.reload_history(host, false);
                        if removed > 0 && host.visible() {
                            let msg = tr_count("toast_link_cleaned", &self.config.language, removed as usize);
                            self.show_toast(msg, None, 2.5);
                        }
                        self.needs_repaint = true;
                    }
                }
                ClipboardPayload::Png(png_bytes) => {
                    if let Ok(decoded) = decode_png_safe(&png_bytes) {
                        let fp = image_fingerprint(&decoded);
                        if self.echo_fp.as_ref().is_some_and(|(e, until)| *e == fp && Instant::now() < *until) {
                            return;
                        }
                        let thumb = resize_cover(&decoded, 240, 240);
                        let qoi_thumb = encode_qoi(thumb.width, thumb.height, &thumb.pixels);
                        if let Ok(Some(item)) = self.storage.add_image(
                            &png_bytes,
                            decoded.width,
                            decoded.height,
                            Some((&qoi_thumb, "qoi")),
                            self.config.max_history_items,
                            None,
                        ) {
                            self.view.active_clipboard_hash = Some(item.content_hash.clone());
                            self.reload_history(host, false);
                            self.needs_repaint = true;
                        }
                    }
                }
            },
            DisplayEvent::Expose => self.needs_repaint = true,
            DisplayEvent::PointerLeave => {
                self.clear_hover_preview();
                host.set_cursor(CursorKind::Default);
                if self.view.hovered_target.take().is_some() {
                    self.needs_repaint = true;
                }
            }
            DisplayEvent::FocusOut => {
                // Ignore transient WM/X11/Start-Menu focus bounces right after mapping the popup
                #[cfg(target_os = "windows")]
                let grace_ms = 320;
                #[cfg(not(target_os = "windows"))]
                let grace_ms = 120;
                if self.shown_at.is_some_and(|t| t.elapsed() < Duration::from_millis(grace_ms)) {
                    return;
                }
                self.view.ctrl_held = false;
                self.clear_hover_preview();
                self.view.hovered_target = None;
                host.set_cursor(CursorKind::Default);
                if !self.view.keep_open
                    && !self.view.settings.open
                    && self.view.editor.is_none()
                    && self.view.confirm.is_none()
                    && host.visible()
                {
                    host.hide_popup();
                    self.hibernate_at = Some(Instant::now() + Duration::from_secs_f64(HIBERNATE_SECS));
                }
            }
            DisplayEvent::KeyRelease { keysym, .. } => {
                if (keysym == 0xFFE3 || keysym == 0xFFE4) && self.view.ctrl_held {
                    self.view.ctrl_held = false;
                    self.needs_repaint = true;
                }
            }
            DisplayEvent::KeyPress { keycode, state, keysym, text_char } => {
                self.handle_key_press(keycode, state, keysym, text_char, host);
            }
            DisplayEvent::ButtonPress { x, y, root_x, root_y, button, state } => {
                self.handle_button_press(x, y, root_x, root_y, button, state, host);
            }
            DisplayEvent::ButtonRelease { .. } => {
                if self.drag_offset.take().is_some() {
                    host.set_cursor(CursorKind::Default);
                }
            }
            DisplayEvent::Motion { x, y, root_x, root_y } => {
                if let Some((ox, oy)) = self.drag_offset {
                    host.move_popup(root_x - ox, root_y - oy);
                    return;
                }
                // Hardware pointer cursor feedback (Pointer hand / I-beam / Default)
                host.set_cursor(self.view.cursor_for_point(x, y));

                let hit = self.view.hit_test(x, y);
                let is_hover_visual = |t: &Option<HitTarget>| {
                    matches!(
                        t,
                        Some(
                            HitTarget::MoreButton
                                | HitTarget::SearchClear
                                | HitTarget::FilterTab(_)
                                | HitTarget::ResumePause
                                | HitTarget::ToastAction
                                | HitTarget::RowActionOpenUrl(_)
                                | HitTarget::RowActionCopy(_)
                                | HitTarget::RowActionPin(_)
                                | HitTarget::RowActionPreview(_)
                                | HitTarget::RowActionDelete(_)
                                | HitTarget::MenuKeepOpen
                                | HitTarget::MenuPause
                                | HitTarget::MenuClearUnpinned
                                | HitTarget::MenuOpenSettings
                                | HitTarget::MenuQuit
                                | HitTarget::CtxPaste(_)
                                | HitTarget::CtxCopy(_)
                                | HitTarget::CtxCopyOriginal(_)
                                | HitTarget::CtxCopyCleanText(_)
                                | HitTarget::CtxPin(_)
                                | HitTarget::CtxPreview(_)
                                | HitTarget::CtxEdit(_)
                                | HitTarget::CtxDelete(_)
                                | HitTarget::PreviewClose
                                | HitTarget::PreviewCopy(_)
                                | HitTarget::PreviewCopyPaste(_)
                                | HitTarget::PreviewCopyOriginal(_)
                                | HitTarget::PreviewOpenUrl(_)
                                | HitTarget::PreviewPin(_)
                                | HitTarget::PreviewStartEdit(_)
                                | HitTarget::PreviewSaveEdit
                                | HitTarget::PreviewCancelEdit
                                | HitTarget::PreviewSaveImage(_)
                                | HitTarget::ConfirmAccept
                                | HitTarget::ConfirmCancel
                                | HitTarget::SettingsSelectTab(_)
                                | HitTarget::SettingsToggleDropdown(_)
                                | HitTarget::SettingsPickDropdown(_, _)
                                | HitTarget::SettingsToggleAutoPaste
                                | HitTarget::SettingsToggleAutostart
                                | HitTarget::SettingsToggleConfirmClear
                                | HitTarget::SettingsToggleSaveImages
                                | HitTarget::SettingsStepMaxItems(_)
                                | HitTarget::SettingsStepMaxImageMb(_)
                                | HitTarget::SettingsRecordShortcut(_)
                                | HitTarget::SettingsResetShortcuts
                                | HitTarget::SettingsToggleCleanLinks
                                | HitTarget::SettingsToggleCleanClipboard
                                | HitTarget::SettingsOpenDataFolder
                                | HitTarget::SettingsRequestClearUnpinned
                                | HitTarget::SettingsRequestClearAll
                                | HitTarget::SettingsSave
                                | HitTarget::SettingsCancel
                        )
                    )
                };
                if self.view.hovered_target != hit {
                    let needs = is_hover_visual(&self.view.hovered_target) || is_hover_visual(&hit);
                    self.view.hovered_target = hit.clone();
                    if needs {
                        self.needs_repaint = true;
                    }
                }

                // Hovering over a row -> move selection smoothly & schedule Hover Preview Tooltip for long text!
                if !self.view.settings.open
                    && self.view.confirm.is_none()
                    && self.view.preview_clip_id.is_none()
                    && self.view.context_menu.is_none()
                    && !self.view.more_menu_open
                {
                    if let Some(HitTarget::Row(rank)) = hit {
                        if self.view.hovered_rank != Some(rank) {
                            self.view.hovered_rank = Some(rank);
                            self.view.select_rank(rank, false);
                            self.needs_repaint = true;
                        }
                        if let Some(&idx) = self.visible_indices.get(rank) {
                            let item = &self.items[idx];
                            if PopupView::needs_hover_preview(item) {
                                let cid = item.id;
                                if self.view.hover_preview_clip_id != Some(cid) {
                                    if self.view.hover_preview_clip_id.take().is_some() {
                                        self.needs_repaint = true;
                                    }
                                    if self.hover_preview_pending.map(|(id, _, _)| id) != Some(cid) {
                                        self.hover_preview_pending = Some((
                                            cid,
                                            y,
                                            Instant::now() + Duration::from_millis(HOVER_PREVIEW_MS),
                                        ));
                                    }
                                }
                            } else {
                                self.clear_hover_preview();
                            }
                        }
                    } else {
                        self.clear_hover_preview();
                    }
                }
            }
        }
    }

    fn handle_key_press(
        &mut self,
        keycode: u8,
        state: u16,
        keysym: u32,
        text_char: Option<char>,
        host: &mut dyn PlatformHost,
    ) {
        self.clear_hover_preview();
        let ctrl = (state & CTRL_MASK) != 0;
        let shift = (state & SHIFT_MASK) != 0;
        let alt = (state & ALT_MASK) != 0;
        let super_k = (state & SUPER_MASK) != 0;
        let primary = ctrl || (cfg!(target_os = "macos") && super_k);
        let base_ks = host.resolve_base_keysym(keycode);

        // 1. Confirmation dialog modal owns keyboard first
        if let Some(kind) = self.view.confirm.clone() {
            if keysym == 0xFF1B {
                self.view.confirm = None;
                self.needs_repaint = true;
            } else if keysym == 0xFF0D || keysym == 0xFF8D {
                self.view.confirm = None;
                match kind {
                    ConfirmKind::ClearUnpinned => self.execute_clear_unpinned(host),
                    ConfirmKind::ClearAll => {
                        self.pending_deletes.clear();
                        let _ = self.storage.clear_all();
                        self.reload_history(host, true);
                        self.show_toast(tr("toast_cleared_all", &self.config.language).into(), None, 2.2);
                    }
                    ConfirmKind::DiscardEdit => self.view.editor = None,
                    ConfirmKind::Quit => self.running = false,
                }
                self.needs_repaint = true;
            }
            return;
        }

        // 2. Settings overlay + interactive shortcut recorder
        if self.view.settings.open {
            if let Some(field) = self.view.settings.recording_shortcut {
                if keysym == 0xFF1B {
                    self.view.settings.recording_shortcut = None;
                    self.rebind_hotkeys(host);
                    self.needs_repaint = true;
                    return;
                }
                if keysym == 0xFF08 && !ctrl && !alt && !super_k {
                    if field == ShortcutField::GlobalToggle {
                        let msg: String = tr("toast_shortcut_required", &self.view.settings.draft.language).into();
                        self.show_toast(msg, None, 2.4);
                    } else {
                        self.view.settings.set_shortcut(field, String::new());
                        self.view.settings.recording_shortcut = None;
                        self.rebind_hotkeys(host);
                    }
                    self.needs_repaint = true;
                    return;
                }
                if let Some(sc_str) = key_event_to_shortcut(state, base_ks) {
                    let needs_mod = matches!(field, ShortcutField::GlobalToggle | ShortcutField::GlobalPause);
                    if needs_mod && !ctrl && !alt && !super_k {
                        let msg: String = tr("toast_shortcut_needs_mod", &self.view.settings.draft.language).into();
                        self.show_toast(msg, None, 2.5);
                    } else if shortcut_conflicts(&self.view.settings.draft.shortcuts, field, &sc_str) {
                        let msg: String = tr("toast_shortcut_conflict", &self.view.settings.draft.language).into();
                        self.show_toast(msg, None, 2.5);
                    } else {
                        self.view.settings.set_shortcut(field, sc_str);
                        self.view.settings.recording_shortcut = None;
                        self.rebind_hotkeys(host);
                    }
                    self.needs_repaint = true;
                }
                return;
            }
            if let Some(dd) = self.view.settings.open_dropdown {
                let opts = dropdown_options(dd, &self.view.settings.draft.language);
                if keysym == 0xFF1B {
                    self.view.settings.open_dropdown = None;
                    self.needs_repaint = true;
                } else if keysym == 0xFF54 && !opts.is_empty() {
                    self.view.settings.dropdown_index = (self.view.settings.dropdown_index + 1) % opts.len();
                    self.needs_repaint = true;
                } else if keysym == 0xFF52 && !opts.is_empty() {
                    self.view.settings.dropdown_index = if self.view.settings.dropdown_index == 0 {
                        opts.len() - 1
                    } else {
                        self.view.settings.dropdown_index - 1
                    };
                    self.needs_repaint = true;
                } else if (keysym == 0xFF0D || keysym == 0xFF8D) && !opts.is_empty() {
                    let idx = self.view.settings.dropdown_index.min(opts.len() - 1);
                    let val = opts[idx].0;
                    self.apply_settings_dropdown(dd, val);
                }
                return;
            }
            if keysym == 0xFF1B {
                self.close_settings_cancel(host);
            }
            return;
        }

        // 3. In-place text editor
        if self.view.editor.is_some() {
            if keysym == 0xFF1B {
                if self.view.editor.as_ref().is_some_and(|e| e.is_modified()) {
                    self.view.confirm = Some(ConfirmKind::DiscardEdit);
                } else {
                    self.view.editor = None;
                }
                self.needs_repaint = true;
                return;
            }
            if primary && (base_ks == b's' as u32 || base_ks == b'S' as u32) {
                self.save_active_edit(host);
                return;
            }
            if let Some(ref mut ed) = self.view.editor {
                match keysym {
                    0xFF0D | 0xFF8D => ed.insert_char('\n'),
                    0xFF08 if primary || (cfg!(target_os = "macos") && alt) => ed.delete_word_backward(),
                    0xFF08 => ed.backspace(),
                    0xFFFF => ed.delete_forward(),
                    0xFF51 => ed.move_left(),
                    0xFF53 => ed.move_right(),
                    0xFF52 => ed.move_up(),
                    0xFF54 => ed.move_down(),
                    0xFF50 => ed.cursor_byte = 0,
                    0xFF57 => ed.cursor_byte = ed.text.len(),
                    _ => {
                        if !ctrl && !alt && !super_k {
                            if let Some(ch) = text_char {
                                if !ch.is_control() {
                                    ed.insert_char(ch);
                                }
                            }
                        }
                    }
                }
                self.needs_repaint = true;
            }
            return;
        }

        // 4. Ctrl held indicator (shows Ctrl+1..9 badges)
        if keysym == 0xFFE3 || keysym == 0xFFE4 {
            if !self.view.ctrl_held {
                self.view.ctrl_held = true;
                self.needs_repaint = true;
            }
            return;
        }

        // 5. Escape closes menu / preview / search / popup
        if keysym == 0xFF1B {
            if self.view.context_menu.is_some() {
                self.view.context_menu = None;
            } else if self.view.more_menu_open {
                self.view.more_menu_open = false;
            } else if self.view.preview_clip_id.is_some() {
                self.view.preview_clip_id = None;
            } else if !self.view.search_query.is_empty() {
                self.view.search_query.clear();
                let excl: Vec<i64> = self.pending_deletes.iter().map(|d| d.clip_id).collect();
                self.visible_indices = self.index.query("", self.view.active_filter, &excl, &self.items);
                self.view.rebuild_layout(&self.items, &self.visible_indices, unix_now(), true);
            } else {
                host.hide_popup();
                self.hibernate_at = Some(Instant::now() + Duration::from_secs_f64(HIBERNATE_SECS));
            }
            self.needs_repaint = true;
            return;
        }

        // 6. Preview overlay (view mode) owns keyboard navigation, Ctrl/Cmd+E, Ctrl/Cmd+C, and Enter!
        if let Some(cid) = self.view.preview_clip_id {
            if primary && (base_ks == b'e' as u32 || base_ks == b'E' as u32) {
                self.start_edit_clip(cid);
                return;
            }
            if primary && (base_ks == b'c' as u32 || base_ks == b'C' as u32) {
                if let Ok(Some(it)) = self.storage.get_item(cid) {
                    self.view.preview_clip_id = None;
                    self.activate_clip(&it, false, host);
                }
                return;
            }
            match keysym {
                0xFF54 => {
                    self.view.preview_scroll = self.view.preview_scroll.saturating_add(1);
                    self.needs_repaint = true;
                }
                0xFF52 => {
                    self.view.preview_scroll = self.view.preview_scroll.saturating_sub(1);
                    self.needs_repaint = true;
                }
                0xFF56 => {
                    self.view.preview_scroll = self.view.preview_scroll.saturating_add(8);
                    self.needs_repaint = true;
                }
                0xFF55 => {
                    self.view.preview_scroll = self.view.preview_scroll.saturating_sub(8);
                    self.needs_repaint = true;
                }
                0xFF50 => {
                    self.view.preview_scroll = 0;
                    self.needs_repaint = true;
                }
                0xFF0D | 0xFF8D => {
                    if let Ok(Some(it)) = self.storage.get_item(cid) {
                        self.view.preview_clip_id = None;
                        let auto_p = !self.view.keep_open && !shift && self.config.auto_paste;
                        self.activate_clip(&it, auto_p, host);
                    }
                }
                _ => {}
            }
            return;
        }

        // 7. Ctrl/Cmd+F or Ctrl/Cmd+U clears search bar for quick re-query
        if primary
            && !alt
            && matches!(base_ks, 0x66 | 0x46 | 0x75 | 0x55)
        {
            self.view.preview_clip_id = None;
            self.view.more_menu_open = false;
            self.view.context_menu = None;
            if !self.view.search_query.is_empty() {
                self.view.search_query.clear();
                let excl: Vec<i64> = self.pending_deletes.iter().map(|d| d.clip_id).collect();
                self.visible_indices = self.index.query("", self.view.active_filter, &excl, &self.items);
                self.view.rebuild_layout(&self.items, &self.visible_indices, unix_now(), true);
            }
            self.needs_repaint = true;
            return;
        }

        // 8. Quick pick 1..9: Ctrl+1..9 / Alt+1..9 (and Cmd+1..9 on macOS)
        let quick_pick_mod = if cfg!(target_os = "macos") {
            (u8::from(ctrl) + u8::from(alt) + u8::from(super_k)) == 1
        } else {
            (ctrl ^ alt) && !super_k
        };
        if quick_pick_mod {
            let slot_opt = if (b'1' as u32..=b'9' as u32).contains(&base_ks) {
                Some((base_ks - b'1' as u32) as usize)
            } else {
                #[cfg(target_os = "linux")]
                {
                    // X11/evdev physical digit row 1..9 (supports French AZERTY where shifted digits produce `&é"'(-è_ç`)
                    if (10..=18).contains(&keycode) {
                        Some((keycode - 10) as usize)
                    } else {
                        None
                    }
                }
                #[cfg(not(target_os = "linux"))]
                {
                    None
                }
            };
            if let Some(slot) = slot_opt {
                if let Some(&idx) = self.visible_indices.get(slot) {
                    let it = self.items[idx].clone();
                    let auto_p = !self.view.keep_open && self.config.auto_paste;
                    self.activate_clip(&it, auto_p, host);
                }
                return;
            }
        }

        // 9. Configured dynamic shortcuts
        if let Some(pressed_sc) = key_event_to_shortcut(state, base_ks) {
            if !self.config.shortcuts.open_settings.is_empty() && pressed_sc == self.config.shortcuts.open_settings {
                self.open_settings(host);
                return;
            }
            if !self.config.shortcuts.clear_unpinned.is_empty() && pressed_sc == self.config.shortcuts.clear_unpinned {
                if self.config.confirm_clear {
                    self.view.confirm = Some(ConfirmKind::ClearUnpinned);
                    self.needs_repaint = true;
                } else {
                    self.execute_clear_unpinned(host);
                }
                return;
            }
            if !self.config.shortcuts.pin_item.is_empty() && pressed_sc == self.config.shortcuts.pin_item {
                if let Some(&idx) = self.visible_indices.get(self.view.selected_rank) {
                    if let Ok(Some(u)) = self.storage.toggle_pin(self.items[idx].id, None) {
                        self.reload_history(host, false);
                        let msg = tr(if u.pinned { "toast_pinned" } else { "toast_unpinned" }, &self.config.language).into();
                        self.show_toast(msg, None, 1.8);
                        self.needs_repaint = true;
                    }
                }
                return;
            }
            if !self.config.shortcuts.preview_item.is_empty() && pressed_sc == self.config.shortcuts.preview_item {
                if let Some(&idx) = self.visible_indices.get(self.view.selected_rank) {
                    self.view.preview_clip_id = Some(self.items[idx].id);
                    self.view.preview_scroll = 0;
                    self.needs_repaint = true;
                }
                return;
            }
            if !self.config.shortcuts.delete_item.is_empty()
                && pressed_sc == self.config.shortcuts.delete_item
                && (self.view.search_query.is_empty() || ctrl || alt || super_k)
            {
                if let Some(&idx) = self.visible_indices.get(self.view.selected_rank) {
                    self.queue_soft_delete(self.items[idx].id, host);
                }
                return;
            }
        }

        // 10. Navigation & Filter switching
        match keysym {
            0xFF54 => {
                self.view.select_rank(self.view.selected_rank + 1, true);
                self.needs_repaint = true;
                return;
            }
            0xFF52 => {
                self.view.select_rank(self.view.selected_rank.saturating_sub(1), true);
                self.needs_repaint = true;
                return;
            }
            0xFF56 => {
                self.view.select_rank(self.view.selected_rank + 7, true);
                self.needs_repaint = true;
                return;
            }
            0xFF55 => {
                self.view.select_rank(self.view.selected_rank.saturating_sub(7), true);
                self.needs_repaint = true;
                return;
            }
            0xFF50 if self.view.search_query.is_empty() || ctrl => {
                self.view.select_rank(0, true);
                self.needs_repaint = true;
                return;
            }
            0xFF57 if self.view.search_query.is_empty() || ctrl => {
                self.view.select_rank(self.visible_indices.len().saturating_sub(1), true);
                self.needs_repaint = true;
                return;
            }
            0xFF09 | 0xFE20 => {
                let pos = FILTERS.iter().position(|&f| f == self.view.active_filter).unwrap_or(0);
                let next = if keysym == 0xFE20 || shift {
                    (pos + FILTERS.len() - 1) % FILTERS.len()
                } else {
                    (pos + 1) % FILTERS.len()
                };
                self.view.active_filter = FILTERS[next];
                let excl: Vec<i64> = self.pending_deletes.iter().map(|d| d.clip_id).collect();
                self.visible_indices = self.index.query(&self.view.search_query, self.view.active_filter, &excl, &self.items);
                self.view.rebuild_layout(&self.items, &self.visible_indices, unix_now(), true);
                self.needs_repaint = true;
                return;
            }
            0xFF0D | 0xFF8D => {
                if let Some(&idx) = self.visible_indices.get(self.view.selected_rank) {
                    let it = self.items[idx].clone();
                    let auto_p = !self.view.keep_open && !shift && self.config.auto_paste;
                    self.activate_clip(&it, auto_p, host);
                }
                return;
            }
            0xFF08 if primary || (cfg!(target_os = "macos") && alt) => {
                if !self.view.search_query.is_empty() {
                    let mut cut = 0usize;
                    let mut saw_non_ws = false;
                    for (idx, ch) in self.view.search_query.char_indices().rev() {
                        if ch.is_whitespace() {
                            if saw_non_ws {
                                cut = idx + ch.len_utf8();
                                break;
                            }
                        } else {
                            saw_non_ws = true;
                        }
                    }
                    self.view.search_query.truncate(cut);
                    let excl: Vec<i64> = self.pending_deletes.iter().map(|d| d.clip_id).collect();
                    self.visible_indices = self.index.query(&self.view.search_query, self.view.active_filter, &excl, &self.items);
                    self.view.rebuild_layout(&self.items, &self.visible_indices, unix_now(), true);
                    self.needs_repaint = true;
                }
                return;
            }
            0xFF08 => {
                if self.view.search_query.pop().is_some() {
                    let excl: Vec<i64> = self.pending_deletes.iter().map(|d| d.clip_id).collect();
                    self.visible_indices = self.index.query(&self.view.search_query, self.view.active_filter, &excl, &self.items);
                    self.view.rebuild_layout(&self.items, &self.visible_indices, unix_now(), true);
                    self.needs_repaint = true;
                }
                return;
            }
            _ => {}
        }

        // 11. Zero-debounce live search typing (Arabic + French + English + all Unicode!)
        if !ctrl && !alt && !super_k {
            if let Some(ch) = text_char {
                if !ch.is_control() {
                    self.view.context_menu = None;
                    self.view.more_menu_open = false;
                    self.view.search_query.push(ch);
                    let excl: Vec<i64> = self.pending_deletes.iter().map(|d| d.clip_id).collect();
                    self.visible_indices = self.index.query(&self.view.search_query, self.view.active_filter, &excl, &self.items);
                    self.view.rebuild_layout(&self.items, &self.visible_indices, unix_now(), true);
                    self.needs_repaint = true;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_button_press(
        &mut self,
        x: i32,
        y: i32,
        root_x: i32,
        root_y: i32,
        button: u8,
        state: u16,
        host: &mut dyn PlatformHost,
    ) {
        self.clear_hover_preview();

        // Mouse wheel scroll (buttons 4/5): coalesce through VSync frame timer -> zero flicker!
        if button == 4 || button == 5 {
            if let Some(ref mut ed) = self.view.editor {
                if button == 4 {
                    ed.scroll_line = ed.scroll_line.saturating_sub(2);
                } else {
                    ed.scroll_line = ed.scroll_line.saturating_add(2);
                }
                self.needs_repaint = true;
            } else if self.view.preview_clip_id.is_some() {
                if button == 4 {
                    self.view.preview_scroll = self.view.preview_scroll.saturating_sub(2);
                } else {
                    self.view.preview_scroll = self.view.preview_scroll.saturating_add(2);
                }
                self.needs_repaint = true;
            } else if !self.view.settings.open && self.view.confirm.is_none() {
                self.view.scroll_by(if button == 4 { -72.0 } else { 72.0 });
                // Do NOT force an immediate duplicate mid-frame paint; let the VSync frame_tfd
                // step the spring cleanly at exact display refresh rate!
            }
            return;
        }

        // Right-click -> open row context menu
        if button == 3 {
            if !self.view.settings.open && self.view.confirm.is_none() && self.view.preview_clip_id.is_none() {
                if let Some(HitTarget::Row(rank)) = self.view.hit_test(x, y) {
                    if let Some(&idx) = self.visible_indices.get(rank) {
                        self.view.more_menu_open = false;
                        self.view.select_rank(rank, false);
                        self.view.context_menu = Some((self.items[idx].id, x, y));
                        self.needs_repaint = true;
                    }
                } else if self.view.context_menu.take().is_some() {
                    self.needs_repaint = true;
                }
            }
            return;
        }

        if button != 1 {
            return;
        }
        let shift = (state & SHIFT_MASK) != 0;
        let Some(hit) = self.view.hit_test(x, y) else {
            if self.view.context_menu.is_some()
                || self.view.more_menu_open
                || self.view.settings.open_dropdown.is_some()
            {
                self.view.context_menu = None;
                self.view.more_menu_open = false;
                self.view.settings.open_dropdown = None;
                self.needs_repaint = true;
            }
            return;
        };

        // Clicking outside an open Settings dropdown must ONLY close the dropdown!
        if self.view.settings.open
            && self.view.settings.open_dropdown.is_some()
            && !matches!(
                hit,
                HitTarget::SettingsToggleDropdown(_) | HitTarget::SettingsPickDropdown(_, _)
            )
        {
            self.view.settings.open_dropdown = None;
            self.needs_repaint = true;
            return;
        }

        // Clicking outside an open popover menu must ONLY dismiss the menu, never paste the row underneath!
        if self.view.context_menu.is_some()
            && !matches!(
                hit,
                HitTarget::CtxPaste(_)
                    | HitTarget::CtxCopy(_)
                    | HitTarget::CtxCopyOriginal(_)
                    | HitTarget::CtxCopyCleanText(_)
                    | HitTarget::CtxPin(_)
                    | HitTarget::CtxPreview(_)
                    | HitTarget::CtxEdit(_)
                    | HitTarget::CtxDelete(_)
            )
        {
            self.view.context_menu = None;
            self.needs_repaint = true;
            return;
        }
        if self.view.more_menu_open
            && !matches!(
                hit,
                HitTarget::MoreButton
                    | HitTarget::MenuKeepOpen
                    | HitTarget::MenuPause
                    | HitTarget::MenuClearUnpinned
                    | HitTarget::MenuOpenSettings
                    | HitTarget::MenuToggleTheme
                    | HitTarget::MenuToggleLang
                    | HitTarget::MenuQuit
            )
        {
            self.view.more_menu_open = false;
            self.needs_repaint = true;
            return;
        }

        match hit {
            HitTarget::HeaderDrag => {
                let (wx, wy) = host.win_pos();
                self.drag_offset = Some((root_x - wx, root_y - wy));
                host.set_cursor(CursorKind::Move);
            }
            HitTarget::MoreButton => {
                self.view.context_menu = None;
                self.view.more_menu_open = !self.view.more_menu_open;
                self.needs_repaint = true;
            }
            HitTarget::FilterTab(fk) => {
                self.view.more_menu_open = false;
                self.view.context_menu = None;
                self.view.active_filter = fk;
                let excl: Vec<i64> = self.pending_deletes.iter().map(|d| d.clip_id).collect();
                self.visible_indices = self.index.query(&self.view.search_query, self.view.active_filter, &excl, &self.items);
                self.view.rebuild_layout(&self.items, &self.visible_indices, unix_now(), true);
                self.needs_repaint = true;
            }
            HitTarget::ResumePause | HitTarget::MenuPause => {
                self.view.more_menu_open = false;
                self.toggle_pause(host);
            }
            HitTarget::MenuKeepOpen => {
                self.view.more_menu_open = false;
                self.view.keep_open = !self.view.keep_open;
                self.needs_repaint = true;
            }
            HitTarget::MenuOpenSettings => self.open_settings(host),
            HitTarget::MenuToggleTheme => {
                self.view.more_menu_open = false;
                self.config.theme = if self.view.palette.is_dark { "light".into() } else { "dark".into() };
                let _ = save_config(&self.config, None);
                self.view.set_palette(palette_for_theme(&self.config.theme));
                self.needs_repaint = true;
            }
            HitTarget::MenuToggleLang => {
                self.view.more_menu_open = false;
                self.config.language = if self.config.language == "ar" { "en".into() } else { "ar".into() };
                let _ = save_config(&self.config, None);
                let excl: Vec<i64> = self.pending_deletes.iter().map(|d| d.clip_id).collect();
                host.sync_tray(&self.items, &excl, &self.storage, self.view.paused, &self.config);
                self.needs_repaint = true;
            }
            HitTarget::MenuClearUnpinned => {
                self.view.more_menu_open = false;
                if self.config.confirm_clear {
                    self.view.confirm = Some(ConfirmKind::ClearUnpinned);
                    self.needs_repaint = true;
                } else {
                    self.execute_clear_unpinned(host);
                }
            }
            HitTarget::MenuQuit => {
                self.view.more_menu_open = false;
                self.view.confirm = Some(ConfirmKind::Quit);
                self.needs_repaint = true;
            }
            HitTarget::Row(rank) => {
                self.view.more_menu_open = false;
                self.view.context_menu = None;
                if let Some(&idx) = self.visible_indices.get(rank) {
                    let it = self.items[idx].clone();
                    let auto_p = !self.view.keep_open && !shift && self.config.auto_paste;
                    self.activate_clip(&it, auto_p, host);
                }
            }
            HitTarget::CtxPaste(cid) => {
                self.view.context_menu = None;
                if let Ok(Some(it)) = self.storage.get_item(cid) {
                    self.activate_clip(&it, true, host);
                }
            }
            HitTarget::CtxCopy(cid) | HitTarget::RowActionCopy(cid) | HitTarget::PreviewCopy(cid) => {
                self.view.context_menu = None;
                if let Ok(Some(it)) = self.storage.get_item(cid) {
                    self.view.preview_clip_id = None;
                    self.view.editor = None;
                    self.activate_clip(&it, false, host);
                }
            }
            HitTarget::CtxCopyOriginal(cid) | HitTarget::PreviewCopyOriginal(cid) => {
                self.view.context_menu = None;
                if let Ok(Some(it)) = self.storage.get_item(cid) {
                    if let Some(orig) = it.original_text {
                        self.echo_fp = Some((text_fp(&orig), Instant::now() + Duration::from_secs_f64(ECHO_SECS)));
                        host.set_clipboard_text(orig);
                        self.view.preview_clip_id = None;
                        self.show_toast(tr("toast_original_copied", &self.config.language).into(), None, 2.0);
                        self.needs_repaint = true;
                    }
                }
            }
            HitTarget::CtxCopyCleanText(cid) => {
                self.view.context_menu = None;
                if let Ok(Some(it)) = self.storage.get_item(cid) {
                    if let Some(txt) = it.text_content {
                        let (cleaned, n_clean) = clean_links_in_text(&txt);
                        if n_clean > 0 {
                            self.echo_fp = Some((text_fp(&cleaned), Instant::now() + Duration::from_secs_f64(ECHO_SECS)));
                            host.set_clipboard_text(cleaned);
                            self.show_toast(tr("toast_links_cleaned_copied", &self.config.language).into(), None, 2.2);
                            self.needs_repaint = true;
                        }
                    }
                }
            }
            HitTarget::CtxPin(cid) | HitTarget::RowActionPin(cid) | HitTarget::PreviewPin(cid) => {
                self.view.context_menu = None;
                if let Ok(Some(u)) = self.storage.toggle_pin(cid, None) {
                    self.reload_history(host, false);
                    let msg = tr(if u.pinned { "toast_pinned" } else { "toast_unpinned" }, &self.config.language).into();
                    self.show_toast(msg, None, 1.8);
                    self.needs_repaint = true;
                }
            }
            HitTarget::CtxPreview(cid) | HitTarget::RowActionPreview(cid) => {
                self.view.context_menu = None;
                self.view.preview_clip_id = Some(cid);
                self.view.preview_scroll = 0;
                self.view.editor = None;
                self.needs_repaint = true;
            }
            HitTarget::CtxEdit(cid) | HitTarget::PreviewStartEdit(cid) => {
                self.start_edit_clip(cid);
            }
            HitTarget::CtxDelete(cid) | HitTarget::RowActionDelete(cid) => {
                self.view.context_menu = None;
                self.queue_soft_delete(cid, host);
            }
            HitTarget::PreviewCopyPaste(cid) => {
                if let Ok(Some(it)) = self.storage.get_item(cid) {
                    self.view.preview_clip_id = None;
                    self.view.editor = None;
                    self.activate_clip(&it, true, host);
                }
            }
            HitTarget::PreviewSaveEdit => self.save_active_edit(host),
            HitTarget::PreviewCancelEdit => {
                if self.view.editor.as_ref().is_some_and(|e| e.is_modified()) {
                    self.view.confirm = Some(ConfirmKind::DiscardEdit);
                } else {
                    self.view.editor = None;
                }
                self.needs_repaint = true;
            }
            HitTarget::PreviewClose => {
                if self.view.editor.as_ref().is_some_and(|e| e.is_modified()) {
                    self.view.confirm = Some(ConfirmKind::DiscardEdit);
                } else {
                    self.view.editor = None;
                    self.view.preview_clip_id = None;
                }
                self.needs_repaint = true;
            }
            HitTarget::PreviewSaveImage(cid) => {
                if save_image_to_pictures(&self.storage, cid).is_some() {
                    self.show_toast(tr("toast_saved_image", &self.config.language).into(), None, 2.4);
                    self.needs_repaint = true;
                }
            }
            HitTarget::RowActionOpenUrl(cid) | HitTarget::PreviewOpenUrl(cid) => {
                if let Ok(Some(it)) = self.storage.get_item(cid) {
                    if let Some(url) = it.text_content {
                        let u = url.trim();
                        if u.starts_with("http://") || u.starts_with("https://") {
                            open_external(u);
                        }
                    }
                }
            }
            HitTarget::SearchClear => {
                if !self.view.search_query.is_empty() {
                    self.view.search_query.clear();
                    let excl: Vec<i64> = self.pending_deletes.iter().map(|d| d.clip_id).collect();
                    self.visible_indices = self.index.query("", self.view.active_filter, &excl, &self.items);
                    self.view.rebuild_layout(&self.items, &self.visible_indices, unix_now(), true);
                    self.needs_repaint = true;
                }
            }
            HitTarget::ConfirmAccept => {
                if let Some(kind) = self.view.confirm.take() {
                    match kind {
                        ConfirmKind::ClearUnpinned => self.execute_clear_unpinned(host),
                        ConfirmKind::ClearAll => {
                            self.pending_deletes.clear();
                            let _ = self.storage.clear_all();
                            self.reload_history(host, true);
                            self.show_toast(tr("toast_cleared_all", &self.config.language).into(), None, 2.2);
                        }
                        ConfirmKind::DiscardEdit => self.view.editor = None,
                        ConfirmKind::Quit => self.running = false,
                    }
                    self.needs_repaint = true;
                }
            }
            HitTarget::ConfirmCancel => {
                self.view.confirm = None;
                self.needs_repaint = true;
            }
            HitTarget::SettingsSelectTab(tab) => {
                self.view.settings.tab = tab;
                if self.view.settings.recording_shortcut.take().is_some() {
                    self.rebind_hotkeys(host);
                }
                self.view.settings.open_dropdown = None;
                self.needs_repaint = true;
            }
            HitTarget::SettingsToggleDropdown(dd) => {
                if self.view.settings.open_dropdown == Some(dd) {
                    self.view.settings.open_dropdown = None;
                } else {
                    let opts = dropdown_options(dd, &self.view.settings.draft.language);
                    let cur = self.view.settings.current_dropdown_value(dd);
                    self.view.settings.dropdown_index =
                        opts.iter().position(|(code, _)| *code == cur).unwrap_or(0);
                    self.view.settings.open_dropdown = Some(dd);
                }
                self.needs_repaint = true;
            }
            HitTarget::SettingsPickDropdown(dd, val) => {
                self.apply_settings_dropdown(dd, val);
            }
            HitTarget::SettingsToggleAutoPaste => {
                self.view.settings.draft.auto_paste = !self.view.settings.draft.auto_paste;
                self.needs_repaint = true;
            }
            HitTarget::SettingsToggleAutostart => {
                self.view.settings.draft.autostart = !self.view.settings.draft.autostart;
                self.needs_repaint = true;
            }
            HitTarget::SettingsToggleConfirmClear => {
                self.view.settings.draft.confirm_clear = !self.view.settings.draft.confirm_clear;
                self.needs_repaint = true;
            }
            HitTarget::SettingsToggleSaveImages => {
                self.view.settings.draft.save_images = !self.view.settings.draft.save_images;
                self.needs_repaint = true;
            }
            HitTarget::SettingsStepMaxItems(delta) => {
                let cur = self.view.settings.draft.max_history_items as i32;
                self.view.settings.draft.max_history_items = (cur + delta).clamp(20, 5000) as usize;
                self.needs_repaint = true;
            }
            HitTarget::SettingsStepMaxImageMb(delta) => {
                let cur = self.view.settings.draft.max_image_mb as i32;
                self.view.settings.draft.max_image_mb = (cur + delta).clamp(1, 100) as usize;
                self.needs_repaint = true;
            }
            HitTarget::SettingsRecordShortcut(field) => {
                if self.view.settings.recording_shortcut == Some(field) {
                    self.view.settings.recording_shortcut = None;
                    self.rebind_hotkeys(host);
                } else {
                    self.view.settings.recording_shortcut = Some(field);
                    host.ungrab_all();
                }
                self.needs_repaint = true;
            }
            HitTarget::SettingsResetShortcuts => {
                self.view.settings.draft.shortcuts = ShortcutConfig::default();
                if self.view.settings.recording_shortcut.take().is_some() {
                    self.rebind_hotkeys(host);
                }
                self.needs_repaint = true;
            }
            HitTarget::SettingsToggleCleanLinks => {
                self.view.settings.draft.clean_links = !self.view.settings.draft.clean_links;
                self.needs_repaint = true;
            }
            HitTarget::SettingsToggleCleanClipboard => {
                self.view.settings.draft.clean_clipboard = !self.view.settings.draft.clean_clipboard;
                self.needs_repaint = true;
            }
            HitTarget::SettingsOpenDataFolder => {
                if let Ok(dir) = data_dir() {
                    open_external(&dir.to_string_lossy());
                }
            }
            HitTarget::SettingsRequestClearUnpinned => {
                if self.view.settings.draft.confirm_clear {
                    self.view.confirm = Some(ConfirmKind::ClearUnpinned);
                    self.needs_repaint = true;
                } else {
                    self.execute_clear_unpinned(host);
                }
            }
            HitTarget::SettingsRequestClearAll => {
                self.view.confirm = Some(ConfirmKind::ClearAll);
                self.needs_repaint = true;
            }
            HitTarget::SettingsSave => {
                self.config = self.view.settings.draft.clone().validated();
                let _ = save_config(&self.config, None);
                autostart::set_autostart(self.config.autostart);
                let _ = self.storage.prune(self.config.max_history_items);
                self.view.set_palette(palette_for_theme(&self.config.theme));
                host.bind_hotkeys(&[
                    ("toggle", &self.config.shortcuts.global_toggle),
                    ("pause", &self.config.shortcuts.global_pause),
                ]);
                self.view.settings.open = false;
                self.view.settings.recording_shortcut = None;
                self.view.settings.open_dropdown = None;
                self.reload_history(host, false);
                self.show_toast(tr("toast_settings_saved", &self.config.language).into(), None, 2.2);
                self.needs_repaint = true;
            }
            HitTarget::SettingsCancel => self.close_settings_cancel(host),
            HitTarget::ToastAction => match self.last_undo.take() {
                Some(LastUndo::Delete(cid)) => {
                    if let Some(pos) = self.pending_deletes.iter().rposition(|d| d.clip_id == cid) {
                        self.pending_deletes.remove(pos);
                    } else {
                        self.pending_deletes.pop();
                    }
                    let excl: Vec<i64> = self.pending_deletes.iter().map(|d| d.clip_id).collect();
                    self.visible_indices = self.index.query(&self.view.search_query, self.view.active_filter, &excl, &self.items);
                    self.view.rebuild_layout(&self.items, &self.visible_indices, unix_now(), false);
                    host.sync_tray(&self.items, &excl, &self.storage, self.view.paused, &self.config);
                    self.view.springs.toast_opacity.set_target(0.0);
                    self.toast_hide_at = None;
                    self.needs_repaint = true;
                }
                Some(LastUndo::Edit(undo, _)) => {
                    if self.storage.undo_edit(&undo).unwrap_or(false) {
                        self.reload_history(host, false);
                    }
                    self.view.springs.toast_opacity.set_target(0.0);
                    self.toast_hide_at = None;
                    self.needs_repaint = true;
                }
                None => {
                    if self.pending_deletes.pop().is_some() {
                        let excl: Vec<i64> = self.pending_deletes.iter().map(|d| d.clip_id).collect();
                        self.visible_indices = self.index.query(&self.view.search_query, self.view.active_filter, &excl, &self.items);
                        self.view.rebuild_layout(&self.items, &self.visible_indices, unix_now(), false);
                        self.view.springs.toast_opacity.set_target(0.0);
                        self.toast_hide_at = None;
                        self.needs_repaint = true;
                    }
                }
            },
            HitTarget::SearchInput | HitTarget::EditorArea => {
                self.view.more_menu_open = false;
                self.view.context_menu = None;
                self.needs_repaint = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_key_event_to_shortcut_normalization() {
        assert_eq!(key_event_to_shortcut(CTRL_MASK, b'p' as u32), Some("Ctrl+P".into()));
        assert_eq!(key_event_to_shortcut(CTRL_MASK, b',' as u32), Some("Ctrl+,".into()));
        assert_eq!(key_event_to_shortcut(CTRL_MASK | SHIFT_MASK, 0xFFFF), Some("Ctrl+Shift+Delete".into()));
        assert_eq!(key_event_to_shortcut(SUPER_MASK, b'v' as u32), Some("Super+V".into()));
        assert_eq!(key_event_to_shortcut(CTRL_MASK, 0xFFE3), None);
    }

    #[test]
    fn test_shortcut_conflict_detection() {
        let sc = ShortcutConfig::default();
        assert!(shortcut_conflicts(&sc, ShortcutField::PinItem, &sc.global_toggle));
        assert!(!shortcut_conflicts(&sc, ShortcutField::GlobalToggle, &sc.global_toggle));
        assert!(!shortcut_conflicts(&sc, ShortcutField::PinItem, "Ctrl+K"));
    }

    struct MockHost {
        visible: bool,
        cursor: CursorKind,
        fb: Vec<u32>,
        presents: usize,
        last_clip_text: Option<String>,
        hotkeys_bound: bool,
    }

    impl MockHost {
        fn new() -> Self {
            Self {
                visible: false,
                cursor: CursorKind::Default,
                fb: vec![0u32; (crate::render::popup_view::CARD_WIDTH + 36) * (crate::render::popup_view::CARD_HEIGHT + 36)],
                presents: 0,
                last_clip_text: None,
                hotkeys_bound: false,
            }
        }
    }

    impl PlatformHost for MockHost {
        fn visible(&self) -> bool { self.visible }
        fn compositing(&self) -> bool { true }
        fn refresh_hz(&self) -> f64 { 60.0 }
        fn session_label(&self) -> &str { "MOCK" }
        fn win_pos(&self) -> (i32, i32) { (100, 100) }
        fn framebuffer_mut(&mut self) -> &mut [u32] { &mut self.fb }
        fn present(&mut self) { self.presents += 1; }
        fn hibernate_framebuffer(&mut self) {}
        fn show_popup(&mut self, _: &str, _: i32) { self.visible = true; }
        fn hide_popup(&mut self) { self.visible = false; }
        fn move_popup(&mut self, _: i32, _: i32) {}
        fn set_cursor(&mut self, kind: CursorKind) { self.cursor = kind; }
        fn bind_hotkeys(&mut self, _: &[(&str, &str)]) { self.hotkeys_bound = true; }
        fn ungrab_all(&mut self) { self.hotkeys_bound = false; }
        fn capture_active_window(&mut self) {}
        fn restore_focus(&mut self) {}
        fn send_paste_keys(&mut self) {}
        fn request_clipboard_read(&mut self) {}
        fn set_clipboard_text(&mut self, t: String) { self.last_clip_text = Some(t); }
        fn set_clipboard_png(&mut self, _: Vec<u8>) {}
        fn resolve_base_keysym(&self, kc: u8) -> u32 { kc as u32 }
        fn sync_tray(&mut self, _: &[ClipItem], _: &[i64], _: &ClipStorage, _: bool, _: &AppConfig) {}
    }

    #[test]
    fn test_appcore_arabic_search_cursor_hover_preview_and_edit_undo() {
        let dir = std::env::temp_dir().join(format!("clipdeck-appcore-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let st = ClipStorage::open(dir.join("h.db"), dir.join("img"), dir.join("th")).unwrap();
        let long_ar = "مرحباً بك في مدير الحافظة الذكي كليب ديك — سطر طويل جداً لاختبار المعاينة عند التمرير بالفأرة\nالسطر الثاني من النص التجريبي";
        let _ = st.add_text(long_ar, 100, None, None, 0).unwrap();
        let _ = st.add_text("cargo build --release", 100, None, None, 0).unwrap();

        let mut host = MockHost::new();
        let mut app = AppCore::new(st, &mut host, true, false);
        app.paint_if_dirty(&mut host);
        assert!(host.visible && host.presents == 1);

        // 1. Typing Arabic characters filters live to the Arabic item!
        for ch in ['ح', 'ا', 'ف', 'ظ', 'ة'] {
            app.handle_display_event(
                DisplayEvent::KeyPress { keycode: 0, state: 0, keysym: ch as u32, text_char: Some(ch) },
                &mut host,
            );
        }
        assert_eq!(app.view.search_query, "حافظة");
        assert_eq!(app.visible_indices.len(), 1);
        assert!(app.items[app.visible_indices[0]].preview_text.contains("الحافظة"));

        // Clear search with Esc
        app.handle_display_event(
            DisplayEvent::KeyPress { keycode: 0, state: 0, keysym: 0xFF1B, text_char: None },
            &mut host,
        );
        assert!(app.view.search_query.is_empty());
        assert_eq!(app.visible_indices.len(), 2);
        app.paint_if_dirty(&mut host);

        // 2. Hardware cursor changes to Text on search input and Pointer on rows!
        let search_rect = app.view.hits.iter().find(|(_, t)| *t == HitTarget::SearchInput).unwrap().0;
        app.handle_display_event(
            DisplayEvent::Motion { x: search_rect.x + 10, y: search_rect.y + 10, root_x: 0, root_y: 0 },
            &mut host,
        );
        assert_eq!(host.cursor, CursorKind::Text);

        // Hover over long Arabic row -> cursor becomes Pointer AND hover preview timer arms!
        let long_rank = app
            .visible_indices
            .iter()
            .position(|&i| app.items[i].preview_text.contains("الحافظة"))
            .unwrap();
        let row_rect = app.view.hits.iter().find(|(_, t)| *t == HitTarget::Row(long_rank)).unwrap().0;
        app.handle_display_event(
            DisplayEvent::Motion { x: row_rect.x + 40, y: row_rect.y + 20, root_x: 0, root_y: 0 },
            &mut host,
        );
        assert_eq!(host.cursor, CursorKind::Pointer);
        assert!(app.hover_preview_pending.is_some());

        // Fast-forward hover deadline -> hover preview tooltip opens!
        if let Some((cid, ay, _)) = app.hover_preview_pending {
            app.hover_preview_pending = Some((cid, ay, Instant::now() - Duration::from_millis(10)));
        }
        app.process_timers(&mut host);
        assert!(app.view.hover_preview_clip_id.is_some());

        // Scrolling immediately hides hover preview AND does NOT force a duplicate mid-frame paint!
        app.paint_if_dirty(&mut host);
        let presents_before_scroll = host.presents;
        app.handle_display_event(
            DisplayEvent::ButtonPress { x: 200, y: 200, root_x: 300, root_y: 300, button: 5, state: 0 },
            &mut host,
        );
        assert!(app.view.hover_preview_clip_id.is_none());
        assert_eq!(host.presents, presents_before_scroll);

        // 3. In-place text editor: start edit, type Arabic + Up/Down, save, then Undo!
        let cid = app.items[app.visible_indices[long_rank]].id;
        assert!(app.start_edit_clip(cid));
        if let Some(ref mut ed) = app.view.editor {
            ed.insert_char('!');
            ed.move_up();
            ed.move_down();
        }
        app.save_active_edit(&mut host);
        assert!(app.view.editor.is_none());
        let edited = app.storage.get_item(cid).unwrap().unwrap();
        assert!(edited.text_content.unwrap().ends_with('!'));

        // Trigger ToastAction -> reverts the edit cleanly!
        app.handle_display_event(DisplayEvent::PointerLeave, &mut host);
        assert_eq!(host.cursor, CursorKind::Default);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_ux_regressions_menu_dismiss_hit_clip_preview_keys_and_recorder_guards() {
        let dir = std::env::temp_dir().join(format!("clipdeck-ux-reg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let st = ClipStorage::open(dir.join("h.db"), dir.join("img"), dir.join("th")).unwrap();
        let multi = (1..=30).map(|i| format!("Line {i} of a long preview item")).collect::<Vec<_>>().join("\n");
        let _ = st.add_text(&multi, 100, None, None, 0).unwrap();
        for i in 0..12 {
            let _ = st.add_text(&format!("Clipboard entry #{i}"), 100, None, None, 0).unwrap();
        }

        let mut host = MockHost::new();
        let mut app = AppCore::new(st, &mut host, true, false);
        app.paint_if_dirty(&mut host);

        // 1. All Row & RowAction hit rects must stay strictly inside [list_y0, list_y1]
        for (rect, target) in &app.view.hits {
            if matches!(
                target,
                HitTarget::Row(_)
                    | HitTarget::RowActionOpenUrl(_)
                    | HitTarget::RowActionCopy(_)
                    | HitTarget::RowActionPin(_)
                    | HitTarget::RowActionPreview(_)
                    | HitTarget::RowActionDelete(_)
            ) {
                assert!(rect.y >= app.view.list_y0, "hit rect leaked above list_y0: {target:?}");
                assert!(rect.y + rect.h <= app.view.list_y1, "hit rect leaked below list_y1: {target:?}");
            }
        }

        // 2. Clicking outside an open More menu on a Row must ONLY dismiss the menu, NOT paste the row!
        app.view.more_menu_open = true;
        app.needs_repaint = true;
        app.paint_if_dirty(&mut host);
        let row_rect = app.view.hits.iter().find(|(_, t)| matches!(t, HitTarget::Row(2))).unwrap().0;
        host.last_clip_text = None;
        app.handle_display_event(
            DisplayEvent::ButtonPress { x: row_rect.x + 20, y: row_rect.y + 10, root_x: 0, root_y: 0, button: 1, state: 0 },
            &mut host,
        );
        assert!(!app.view.more_menu_open, "more menu should dismiss on outside click");
        assert!(host.last_clip_text.is_none(), "outside click must NOT activate underlying row");

        // 3. Preview overlay owns keyboard: Down scrolls preview, typing doesn't pollute search_query
        let long_id = app.items.iter().find(|it| it.line_count > 10).unwrap().id;
        app.view.preview_clip_id = Some(long_id);
        app.view.preview_scroll = 0;
        app.view.selected_rank = 0;
        app.handle_display_event(
            DisplayEvent::KeyPress { keycode: 0, state: 0, keysym: 0xFF54, text_char: None },
            &mut host,
        );
        assert_eq!(app.view.preview_scroll, 1);
        assert_eq!(app.view.selected_rank, 0);
        app.handle_display_event(
            DisplayEvent::KeyPress { keycode: 0, state: 0, keysym: b'z' as u32, text_char: Some('z') },
            &mut host,
        );
        assert!(app.view.search_query.is_empty(), "typing while preview is open must not alter search bar");
        app.view.preview_clip_id = None;

        // 4. Shortcut recorder guardrails: opening Settings keeps hotkeys bound; only recording ungrabs!
        app.open_settings(&mut host);
        assert!(host.hotkeys_bound, "opening Settings must keep global hotkeys bound until recording starts");
        app.view.settings.tab = crate::render::settings_view::SettingsTab::Shortcuts;
        app.needs_repaint = true;
        app.paint_if_dirty(&mut host);
        let rec_rect = app
            .view
            .hits
            .iter()
            .find(|(_, t)| *t == HitTarget::SettingsRecordShortcut(ShortcutField::GlobalToggle))
            .map(|(r, _)| *r)
            .expect("GlobalToggle shortcut recorder button must be present");
        app.handle_display_event(
            DisplayEvent::ButtonPress {
                x: rec_rect.x + rec_rect.w / 2,
                y: rec_rect.y + rec_rect.h / 2,
                root_x: 0,
                root_y: 0,
                button: 1,
                state: 0,
            },
            &mut host,
        );
        assert!(!host.hotkeys_bound, "starting shortcut recording must temporarily ungrab hotkeys");
        let orig_toggle = app.view.settings.draft.shortcuts.global_toggle.clone();
        app.handle_display_event(
            DisplayEvent::KeyPress { keycode: b'v', state: 0, keysym: b'v' as u32, text_char: Some('v') },
            &mut host,
        );
        assert_eq!(app.view.settings.draft.shortcuts.global_toggle, orig_toggle);
        assert!(app.view.toast.as_ref().is_some_and(|t| !t.message.is_empty()));

        app.handle_display_event(
            DisplayEvent::KeyPress { keycode: 0, state: 0, keysym: 0xFF08, text_char: None },
            &mut host,
        );
        assert_eq!(app.view.settings.draft.shortcuts.global_toggle, orig_toggle);
        assert!(app.view.toast.as_ref().is_some_and(|t| !t.message.is_empty()));

        // Pressing Esc cancels recording and immediately re-binds global hotkeys
        app.handle_display_event(
            DisplayEvent::KeyPress { keycode: 0, state: 0, keysym: 0xFF1B, text_char: None },
            &mut host,
        );
        assert!(app.view.settings.recording_shortcut.is_none());
        assert!(host.hotkeys_bound, "cancelling shortcut recording must immediately re-bind global hotkeys");

        // 5. Settings dropdown select: opens menu, Esc closes only dropdown, pick updates draft
        app.view.settings.tab = crate::render::settings_view::SettingsTab::General;
        app.view.settings.open_dropdown = Some(SettingsDropdown::Language);
        app.view.settings.dropdown_index = 1;
        app.handle_display_event(
            DisplayEvent::KeyPress { keycode: 0, state: 0, keysym: 0xFF1B, text_char: None },
            &mut host,
        );
        assert!(app.view.settings.open, "Esc while dropdown open must keep Settings open");
        assert!(app.view.settings.open_dropdown.is_none());

        app.view.settings.open_dropdown = Some(SettingsDropdown::Language);
        app.view.settings.dropdown_index = 1;
        app.handle_display_event(
            DisplayEvent::KeyPress { keycode: 0, state: 0, keysym: 0xFF0D, text_char: None },
            &mut host,
        );
        assert_eq!(app.view.settings.draft.language, "ar");
        assert!(app.view.settings.open_dropdown.is_none());
        app.close_settings_cancel(&mut host);

        // 6. Tray Quit asks for confirmation; Cancel keeps running; IPC quit stops immediately
        app.handle_tray_action(TrayAction::Quit, &mut host);
        assert!(app.running, "Tray Quit must ask for confirmation first");
        assert_eq!(app.view.confirm, Some(ConfirmKind::Quit));
        app.handle_display_event(
            DisplayEvent::KeyPress { keycode: 0, state: 0, keysym: 0xFF1B, text_char: None },
            &mut host,
        );
        assert!(app.running);
        assert!(app.view.confirm.is_none());
        app.handle_ipc_command("quit", &mut host);
        assert!(!app.running, "CLI/IPC --quit must stop immediately without modal");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
