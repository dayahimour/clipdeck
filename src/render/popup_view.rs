//! Virtualized O(1) ClipDeck Popup Renderer & Hit-Tester (Graphite / Paper · Arabic RTL & English LTR).
//!
//! Renders ONLY the <= 10 rows visible in the viewport regardless of whether history holds
//! 15 items or 50,000 items. Smooth critically-damped springs drive selection glide, kinetic
//! scrolling, and toast fades — disarming to 0.00% idle CPU the instant motion settles.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use super::icons::IconCache;
use super::sdf::{blit_rounded_rgba, fill_rounded_rect, render_card_backdrop};
use super::settings_view::{
    paint_settings_overlay, SettingsDropdown, SettingsState, SettingsTab, ShortcutField,
};
use super::text::TextEngine;
use super::{Canvas, Color, Palette};
use crate::config::{format_shortcut_display, AppConfig};
use crate::i18n::{format_bytes, format_full_datetime, format_row_time, section_key, tr, tr_count};
use crate::linkclean::{clean_url, find_links, platform_name, platform_of};
use crate::physics::PopupSprings;
use crate::platform::CursorKind;
use crate::qoi::{decode_png_safe, decode_qoi, resize_cover, RgbaImage};
use crate::search::search_snippet;
use crate::storage::{ClipItem, ClipStorage};

pub const CARD_WIDTH: usize = 440;
pub const CARD_HEIGHT: usize = 560;
pub const SHADOW_MARGIN: usize = 18;
pub const CARD_RADIUS: f32 = 12.0;
pub const ROW_TEXT_H: f32 = 50.0;
pub const ROW_IMAGE_H: f32 = 64.0;
pub const SECTION_H: f32 = 26.0;

pub const FILTERS: [&str; 4] = ["all", "pinned", "text", "image"];

#[derive(Debug, Clone, Copy)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmKind {
    ClearUnpinned,
    ClearAll,
    DiscardEdit,
    Quit,
}

#[derive(Debug, Clone)]
pub struct EditorState {
    pub clip_id: i64,
    pub original_text: String,
    pub text: String,
    pub cursor_byte: usize,
    pub crlf: bool,
    pub scroll_line: usize,
}

impl EditorState {
    pub fn open(clip_id: i64, full_text: &str) -> Self {
        let crlf_cnt = full_text.matches("\r\n").count();
        let lf_cnt = full_text.bytes().filter(|&b| b == b'\n').count();
        let crlf = crlf_cnt > 0 && crlf_cnt == lf_cnt;
        let normalized = if crlf {
            full_text.replace("\r\n", "\n")
        } else {
            full_text.to_string()
        };
        let len = normalized.len();
        Self {
            clip_id,
            original_text: normalized.clone(),
            text: normalized,
            cursor_byte: len,
            crlf,
            scroll_line: 0,
        }
    }

    pub fn is_modified(&self) -> bool {
        self.text != self.original_text
    }

    pub fn final_text(&self) -> String {
        if self.crlf {
            self.text.replace('\n', "\r\n")
        } else {
            self.text.clone()
        }
    }

    pub fn insert_char(&mut self, ch: char) {
        self.text.insert(self.cursor_byte, ch);
        self.cursor_byte += ch.len_utf8();
    }

    pub fn backspace(&mut self) {
        if self.cursor_byte == 0 {
            return;
        }
        let prev = self.text[..self.cursor_byte]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0);
        self.text.drain(prev..self.cursor_byte);
        self.cursor_byte = prev;
    }

    pub fn delete_forward(&mut self) {
        if self.cursor_byte >= self.text.len() {
            return;
        }
        if let Some(ch) = self.text[self.cursor_byte..].chars().next() {
            self.text.drain(self.cursor_byte..self.cursor_byte + ch.len_utf8());
        }
    }

    pub fn move_left(&mut self) {
        if self.cursor_byte == 0 {
            return;
        }
        self.cursor_byte = self.text[..self.cursor_byte]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0);
    }

    pub fn move_right(&mut self) {
        if let Some(ch) = self.text[self.cursor_byte..].chars().next() {
            self.cursor_byte += ch.len_utf8();
        }
    }

    pub fn move_up(&mut self) {
        let before = &self.text[..self.cursor_byte];
        let Some(cur_line_start) = before.rfind('\n').map(|i| i + 1) else {
            self.cursor_byte = 0;
            return;
        };
        let col = before[cur_line_start..].chars().count();
        let prev_end = cur_line_start - 1;
        let prev_start = self.text[..prev_end].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let prev_line = &self.text[prev_start..prev_end];
        let off = prev_line
            .char_indices()
            .nth(col)
            .map(|(i, _)| i)
            .unwrap_or(prev_line.len());
        self.cursor_byte = prev_start + off;
    }

    pub fn delete_word_backward(&mut self) {
        if self.cursor_byte == 0 {
            return;
        }
        let before = &self.text[..self.cursor_byte];
        let mut cut = 0usize;
        let mut saw_non_ws = false;
        for (idx, ch) in before.char_indices().rev() {
            if ch.is_whitespace() {
                if saw_non_ws {
                    cut = idx + ch.len_utf8();
                    break;
                }
            } else {
                saw_non_ws = true;
            }
        }
        self.text.drain(cut..self.cursor_byte);
        self.cursor_byte = cut;
    }

    pub fn move_down(&mut self) {
        let cur_start = self.text[..self.cursor_byte].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let col = self.text[cur_start..self.cursor_byte].chars().count();
        let Some(nl_rel) = self.text[self.cursor_byte..].find('\n') else {
            self.cursor_byte = self.text.len();
            return;
        };
        let next_start = self.cursor_byte + nl_rel + 1;
        let next_end = self.text[next_start..]
            .find('\n')
            .map(|i| next_start + i)
            .unwrap_or(self.text.len());
        let next_line = &self.text[next_start..next_end];
        let off = next_line
            .char_indices()
            .nth(col)
            .map(|(i, _)| i)
            .unwrap_or(next_line.len());
        self.cursor_byte = next_start + off;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HitTarget {
    HeaderDrag,
    SearchInput,
    SearchClear,
    MoreButton,
    FilterTab(&'static str),
    ResumePause,
    Row(usize),
    RowActionOpenUrl(i64),
    RowActionCopy(i64),
    RowActionPin(i64),
    RowActionPreview(i64),
    RowActionDelete(i64),
    ToastAction,
    MenuKeepOpen,
    MenuPause,
    MenuClearUnpinned,
    MenuOpenSettings,
    MenuToggleTheme,
    MenuToggleLang,
    MenuQuit,
    // Row right-click context menu
    CtxPaste(i64),
    CtxCopy(i64),
    CtxCopyOriginal(i64),
    CtxCopyCleanText(i64),
    CtxPin(i64),
    CtxPreview(i64),
    CtxEdit(i64),
    CtxDelete(i64),
    // Preview + In-place editor
    PreviewClose,
    PreviewCopy(i64),
    PreviewCopyPaste(i64),
    PreviewCopyOriginal(i64),
    PreviewOpenUrl(i64),
    PreviewPin(i64),
    PreviewStartEdit(i64),
    PreviewSaveEdit,
    PreviewCancelEdit,
    PreviewSaveImage(i64),
    EditorArea,
    // Confirmation dialog
    ConfirmAccept,
    ConfirmCancel,
    // Settings overlay
    SettingsSelectTab(SettingsTab),
    SettingsToggleDropdown(SettingsDropdown),
    SettingsPickDropdown(SettingsDropdown, &'static str),
    SettingsToggleAutoPaste,
    SettingsToggleAutostart,
    SettingsToggleConfirmClear,
    SettingsToggleSaveImages,
    SettingsStepMaxItems(i32),
    SettingsStepMaxImageMb(i32),
    SettingsRecordShortcut(ShortcutField),
    SettingsResetShortcuts,
    SettingsToggleCleanLinks,
    SettingsToggleCleanClipboard,
    SettingsOpenDataFolder,
    SettingsRequestClearUnpinned,
    SettingsRequestClearAll,
    SettingsSave,
    SettingsCancel,
}

#[derive(Debug, Clone)]
pub enum ListEntry {
    Section(&'static str),
    Item {
        item_idx: usize,
        visible_rank: usize,
    },
}

#[derive(Debug, Clone)]
pub struct ToastState {
    pub message: String,
    pub action_label: Option<String>,
    pub expires_at: f64,
}

pub struct PopupView {
    pub width: usize,
    pub height: usize,
    pub margin: usize,
    pub compositing: bool,
    pub palette: Palette,
    pub springs: PopupSprings,

    // UI state
    pub search_query: String,
    pub active_filter: &'static str,
    pub paused: bool,
    pub keep_open: bool,
    pub ctrl_held: bool,
    pub more_menu_open: bool,
    pub context_menu: Option<(i64, i32, i32)>,
    pub preview_clip_id: Option<i64>,
    pub preview_scroll: usize,
    pub editor: Option<EditorState>,
    pub confirm: Option<ConfirmKind>,
    pub settings: SettingsState,
    pub session_label: String,
    pub refresh_hz: f64,
    pub active_clipboard_hash: Option<String>,
    pub flashed_clip_id: Option<(i64, f64)>,
    pub selected_rank: usize,
    pub hovered_rank: Option<usize>,
    pub hovered_target: Option<HitTarget>,
    pub hover_preview_clip_id: Option<i64>,
    pub hover_preview_anchor_y: i32,
    pub toast: Option<ToastState>,

    // Cached layout & hit regions
    pub entries: Vec<(ListEntry, f32, f32)>, // (entry, y_offset, height)
    pub item_y_map: Vec<(f32, f32)>,         // rank -> (y, height)
    pub content_height: f32,
    pub list_y0: i32,
    pub list_y1: i32,
    pub hits: Vec<(Rect, HitTarget)>,

    // Cached backdrop + thumbnails + text/icons
    backdrop: Vec<u32>,
    backdrop_dirty: bool,
    thumb_cache: HashMap<i64, RgbaImage>,
    hover_img_cache: HashMap<i64, RgbaImage>,
    pub text: TextEngine,
    pub icons: IconCache,
}

impl PopupView {
    pub fn new(palette: Palette, compositing: bool) -> Self {
        let margin = if compositing { SHADOW_MARGIN } else { 0 };
        let width = CARD_WIDTH + 2 * margin;
        let height = CARD_HEIGHT + 2 * margin;
        Self {
            width,
            height,
            margin,
            compositing,
            palette,
            springs: PopupSprings::default(),
            search_query: String::new(),
            active_filter: "all",
            paused: false,
            keep_open: false,
            ctrl_held: false,
            more_menu_open: false,
            context_menu: None,
            preview_clip_id: None,
            preview_scroll: 0,
            editor: None,
            confirm: None,
            settings: SettingsState::new(&AppConfig::default()),
            session_label: "X11".into(),
            refresh_hz: 60.0,
            active_clipboard_hash: None,
            flashed_clip_id: None,
            selected_rank: 0,
            hovered_rank: None,
            hovered_target: None,
            hover_preview_clip_id: None,
            hover_preview_anchor_y: 0,
            toast: None,
            entries: Vec::new(),
            item_y_map: Vec::new(),
            content_height: 0.0,
            list_y0: 0,
            list_y1: 0,
            hits: Vec::with_capacity(64),
            backdrop: vec![0u32; width * height],
            backdrop_dirty: true,
            thumb_cache: HashMap::with_capacity(32),
            hover_img_cache: HashMap::with_capacity(8),
            text: TextEngine::new(),
            icons: IconCache::new(),
        }
    }

    pub fn set_palette(&mut self, palette: Palette) {
        self.palette = palette;
        self.backdrop_dirty = true;
    }

    pub fn release_hibernate_caches(&mut self) {
        self.thumb_cache.clear();
        self.hover_img_cache.clear();
        self.backdrop.clear();
        self.backdrop.shrink_to_fit();
        self.backdrop_dirty = true;
        self.text.clear_cache();
        self.icons.clear();
    }

    fn ensure_backdrop(&mut self) {
        if !self.backdrop_dirty && self.backdrop.len() == self.width * self.height {
            return;
        }
        self.backdrop.resize(self.width * self.height, 0);
        render_card_backdrop(
            &mut self.backdrop,
            self.width,
            self.height,
            self.margin as f32,
            if self.compositing { CARD_RADIUS } else { 0.0 },
            7.5,
            &self.palette,
            self.compositing,
        );
        self.backdrop_dirty = false;
    }

    /// Recompute O(N) virtual list geometry (no widgets allocated!).
    pub fn rebuild_layout(&mut self, items: &[ClipItem], visible_indices: &[usize], now: f64, reset_scroll: bool) {
        self.entries.clear();
        self.item_y_map.clear();

        let show_sections = self.active_filter != "pinned" && self.search_query.trim().is_empty();
        let mut last_sec: Option<&'static str> = None;
        let mut y = 6.0f32;

        for (rank, &item_idx) in visible_indices.iter().enumerate() {
            let item = &items[item_idx];
            if show_sections {
                let sec = if item.pinned { "pinned" } else { section_key(item.updated_at, now) };
                if last_sec != Some(sec) {
                    if last_sec.is_some() {
                        y += 6.0;
                    }
                    self.entries.push((ListEntry::Section(sec), y, SECTION_H));
                    y += SECTION_H;
                    last_sec = Some(sec);
                }
            }
            let h = if item.kind == "image" { ROW_IMAGE_H } else { ROW_TEXT_H };
            self.entries.push((ListEntry::Item { item_idx, visible_rank: rank }, y, h));
            self.item_y_map.push((y, h));
            y += h + 2.0;
        }
        self.content_height = y + 8.0;

        if self.item_y_map.is_empty() {
            self.selected_rank = 0;
        } else if self.selected_rank >= self.item_y_map.len() {
            self.selected_rank = self.item_y_map.len() - 1;
        }
        if reset_scroll {
            self.springs.scroll_y.snap(0.0);
            if let Some(&(sy, _)) = self.item_y_map.get(self.selected_rank) {
                self.springs.selection_y.snap(sy as f64);
            }
        } else {
            let max_scroll = self.max_scroll();
            if self.springs.scroll_y.target > max_scroll {
                self.springs.scroll_y.set_target(max_scroll);
            }
        }
    }

    pub fn viewport_height(&self) -> f32 {
        (self.list_y1 - self.list_y0).max(100) as f32
    }

    pub fn max_scroll(&self) -> f64 {
        (self.content_height - self.viewport_height()).max(0.0) as f64
    }

    pub fn select_rank(&mut self, rank: usize, ensure_visible: bool) {
        if self.item_y_map.is_empty() {
            self.selected_rank = 0;
            return;
        }
        let clamped = rank.min(self.item_y_map.len() - 1);
        self.selected_rank = clamped;
        let (ry, rh) = self.item_y_map[clamped];
        self.springs.selection_y.set_target(ry as f64);

        if ensure_visible {
            let vp = self.viewport_height() as f64;
            let cur = self.springs.scroll_y.target;
            let top = ry as f64;
            let bot = (ry + rh) as f64;
            if clamped == 0 {
                self.springs.scroll_y.set_target(0.0);
            } else if top < cur + 12.0 {
                self.springs.scroll_y.set_target((top - 12.0).max(0.0));
            } else if bot > cur + vp - 12.0 {
                self.springs.scroll_y.set_target((bot - vp + 12.0).min(self.max_scroll()));
            }
        }
    }

    pub fn scroll_by(&mut self, delta_px: f64) {
        let next = (self.springs.scroll_y.target + delta_px).clamp(0.0, self.max_scroll());
        self.springs.scroll_y.set_target(next);
    }

    pub fn hit_test(&self, x: i32, y: i32) -> Option<HitTarget> {
        // Reverse order so top-most overlays (menus, toast, row buttons) win!
        for (rect, target) in self.hits.iter().rev() {
            if rect.contains(x, y) {
                return Some(target.clone());
            }
        }
        None
    }

    /// Map pointer coordinates to the exact hardware OS cursor (Pointer hand / I-beam / Default).
    pub fn cursor_for_point(&self, x: i32, y: i32) -> CursorKind {
        match self.hit_test(x, y) {
            Some(HitTarget::SearchInput | HitTarget::EditorArea) => CursorKind::Text,
            Some(HitTarget::HeaderDrag) | None => CursorKind::Default,
            Some(_) => CursorKind::Pointer,
        }
    }

    /// True if a clip holds an image or long/multi-line text worth showing in the hover preview tooltip.
    pub fn needs_hover_preview(item: &ClipItem) -> bool {
        if item.kind == "image" {
            return true;
        }
        if item.kind != "text" {
            return false;
        }
        item.line_count > 1
            || item.char_count > 44
            || item.preview_text.contains('\n')
            || item.subtype == "url"
            || item.text_content.as_deref().is_some_and(|t| t.chars().count() > 44)
    }

    fn load_hover_image_cached(&mut self, item: &ClipItem, storage: &ClipStorage) -> Option<RgbaImage> {
        if let Some(img) = self.hover_img_cache.get(&item.id) {
            return Some(img.clone());
        }
        let candidate: Option<PathBuf> = storage
            .resolve_thumb_path(item)
            .filter(|p| p.is_file())
            .or_else(|| storage.resolve_image_path(item).filter(|p| p.is_file()));
        let path = candidate?;
        let bytes = fs::read(&path).ok()?;
        let decoded = if path.extension().and_then(|e| e.to_str()) == Some("qoi") {
            decode_qoi(&bytes).ok()?
        } else {
            decode_png_safe(&bytes).ok()?
        };
        let max_w = 220.0f32;
        let max_h = 148.0f32;
        let scale = (max_w / decoded.width as f32).min(max_h / decoded.height as f32).min(1.0);
        let dw = ((decoded.width as f32 * scale).round() as u32).max(1);
        let dh = ((decoded.height as f32 * scale).round() as u32).max(1);
        let fit = resize_cover(&decoded, dw, dh);
        if self.hover_img_cache.len() >= 8 {
            self.hover_img_cache.clear();
        }
        self.hover_img_cache.insert(item.id, fit.clone());
        Some(fit)
    }

    fn load_thumb_cached(&mut self, item: &ClipItem, storage: &ClipStorage) -> Option<RgbaImage> {
        if let Some(img) = self.thumb_cache.get(&item.id) {
            return Some(img.clone());
        }
        let candidate: Option<PathBuf> = storage
            .resolve_thumb_path(item)
            .filter(|p| p.is_file())
            .or_else(|| storage.resolve_image_path(item).filter(|p| p.is_file()));
        let path = candidate?;
        let bytes = fs::read(&path).ok()?;
        let decoded = if path.extension().and_then(|e| e.to_str()) == Some("qoi") {
            decode_qoi(&bytes).ok()?
        } else {
            decode_png_safe(&bytes).ok()?
        };
        let cover = resize_cover(&decoded, 68, 46);
        if self.thumb_cache.len() > 64 {
            self.thumb_cache.clear();
        }
        self.thumb_cache.insert(item.id, cover.clone());
        Some(cover)
    }

    /// Paint the complete popup frame directly into premultiplied `fb` (`width * height` u32s).
    pub fn paint(
        &mut self,
        fb: &mut [u32],
        items: &[ClipItem],
        visible_indices: &[usize],
        storage: &ClipStorage,
        config: &AppConfig,
        now: f64,
    ) {
        self.ensure_backdrop();
        fb.copy_from_slice(&self.backdrop);
        self.hits.clear();

        let p = self.palette;
        let lang = config.language.as_str();
        let rtl = lang == "ar";
        let m = self.margin as i32;
        let cw = CARD_WIDTH as i32;
        let ch = CARD_HEIGHT as i32;

        let mut canvas = Canvas::new(self.width, self.height, fb);

        // ---- 1. Header: Search icon + input + More button ----
        let header_y = m + 12;
        self.hits.push((Rect { x: m, y: m, w: cw, h: 48 }, HitTarget::HeaderDrag));

        let more_x = if rtl { m + 12 } else { m + cw - 40 };
        let more_rect = Rect { x: more_x, y: header_y + 1, w: 28, h: 28 };
        if self.more_menu_open || self.hovered_target == Some(HitTarget::MoreButton) {
            let bg = if self.more_menu_open { p.row_selected } else { p.row_hover };
            fill_rounded_rect(&mut canvas, more_rect.x as f32, more_rect.y as f32, 28.0, 28.0, 7.0, bg, None);
        }
        self.icons.draw_icon(&mut canvas, "more", p.text_secondary, 16, more_rect.x + 6, more_rect.y + 6);
        self.hits.push((more_rect, HitTarget::MoreButton));

        let search_icon_x = if rtl { m + cw - 34 } else { m + 16 };
        self.icons.draw_icon(&mut canvas, "search", p.text_muted, 18, search_icon_x, header_y + 6);

        let input_x = if rtl { m + 46 } else { m + 44 };
        let input_w = cw - 88;
        self.hits.push((Rect { x: input_x, y: header_y, w: input_w, h: 30 }, HitTarget::SearchInput));

        if self.search_query.is_empty() {
            let ph = tr("search_placeholder", lang);
            self.text.draw_elided(&mut canvas, ph, input_x, header_y + 20, input_w, 15.0, p.text_muted, false, rtl, false);
            let cx = if rtl { input_x + input_w - 1 } else { input_x + 1 };
            canvas.fill_rect(cx, header_y + 6, 2, 18, p.accent);
        } else {
            let clear_sz = 22;
            let clear_x = if rtl { input_x + 2 } else { input_x + input_w - clear_sz - 2 };
            let clear_y = header_y + 4;
            let txt_x = if rtl { input_x + clear_sz + 6 } else { input_x };
            let txt_w = (input_w - clear_sz - 8).max(40);
            let q_rtl = has_arabic_char(&self.search_query) || (rtl && !starts_with_latin(&self.search_query));
            let drawn = self.text.draw_elided(&mut canvas, &self.search_query, txt_x, header_y + 20, txt_w - 4, 15.0, p.text_primary, false, q_rtl, false);
            let cx = if q_rtl { (txt_x + txt_w - drawn - 3).max(txt_x) } else { (txt_x + drawn + 2).min(txt_x + txt_w - 2) };
            canvas.fill_rect(cx, header_y + 6, 2, 18, p.accent);
            let clr_hov = self.hovered_target == Some(HitTarget::SearchClear);
            if clr_hov {
                fill_rounded_rect(&mut canvas, clear_x as f32, clear_y as f32, clear_sz as f32, clear_sz as f32, 6.0, p.row_hover, None);
            }
            self.icons.draw_icon(
                &mut canvas,
                "close",
                if clr_hov { p.text_primary } else { p.text_muted },
                13,
                clear_x + 4,
                clear_y + 4,
            );
            self.hits.push((Rect { x: clear_x, y: clear_y, w: clear_sz, h: clear_sz }, HitTarget::SearchClear));
        }

        // ---- 2. Filter Tabs ----
        let tab_y = m + 50;
        let mut cursor_x = if rtl { m + cw - 12 } else { m + 12 };
        for &fk in &FILTERS {
            let label = tr(
                match fk {
                    "pinned" => "filter_pinned",
                    "text" => "filter_text",
                    "image" => "filter_images",
                    _ => "filter_all",
                },
                lang,
            );
            let tw = self.text.measure_width(label, 12.5, false, rtl).ceil() as i32 + 20;
            let tx = if rtl { cursor_x - tw } else { cursor_x };
            let active = self.active_filter == fk;
            let hovered = self.hovered_target == Some(HitTarget::FilterTab(fk));
            if active || hovered {
                fill_rounded_rect(
                    &mut canvas,
                    tx as f32,
                    tab_y as f32,
                    tw as f32,
                    26.0,
                    6.0,
                    if active { p.row_selected } else { p.row_hover },
                    None,
                );
            }
            self.text.draw_elided(
                &mut canvas,
                label,
                tx + 10,
                tab_y + 17,
                tw - 20,
                12.5,
                if active || hovered { p.text_primary } else { p.text_muted },
                false,
                rtl,
                false,
            );
            self.hits.push((Rect { x: tx, y: tab_y, w: tw, h: 26 }, HitTarget::FilterTab(fk)));
            cursor_x = if rtl { tx - 4 } else { tx + tw + 4 };
        }

        let mut next_y = tab_y + 34;

        // ---- 3. Optional Paused Strip ----
        if self.paused {
            let sx = m + 12;
            let sw = cw - 24;
            fill_rounded_rect(&mut canvas, sx as f32, next_y as f32, sw as f32, 32.0, 8.0, p.accent_soft, None);
            let ic_x = if rtl { sx + sw - 24 } else { sx + 10 };
            self.icons.draw_icon(&mut canvas, "pause", p.accent, 14, ic_x, next_y + 9);
            let res_lbl = tr("status_resume", lang);
            let rw = self.text.measure_width(res_lbl, 12.0, false, rtl).ceil() as i32 + 12;
            let rx = if rtl { sx + 6 } else { sx + sw - rw - 6 };
            self.text.draw_elided(&mut canvas, res_lbl, rx + 6, next_y + 20, rw, 12.0, p.accent, false, rtl, false);
            self.hits.push((Rect { x: rx, y: next_y, w: rw, h: 32 }, HitTarget::ResumePause));
            let msg_x = if rtl { rx + rw + 6 } else { sx + 30 };
            let msg_w = (sw - rw - 44).max(40);
            self.text.draw_elided(&mut canvas, tr("status_paused", lang), msg_x, next_y + 20, msg_w, 12.0, p.text_primary, false, rtl, false);
            next_y += 40;
        }

        // Top hairline
        canvas.fill_rect(m + 1, next_y, cw - 2, 1, p.hairline);
        let list_y0 = next_y + 1;
        let footer_h = 36;
        let list_y1 = m + ch - footer_h - 1;
        self.list_y0 = list_y0;
        self.list_y1 = list_y1;

        // ---- 4. Virtualized O(1) List ----
        canvas.set_clip_y(list_y0, list_y1);
        let scroll_y = self.springs.scroll_y.value as f32;

        if self.entries.is_empty() {
            let icon_name = if !self.search_query.trim().is_empty() {
                "search"
            } else if self.active_filter == "pinned" {
                "pin"
            } else {
                "clipboard"
            };
            self.icons.draw_icon(&mut canvas, icon_name, p.text_faint, 30, m + cw / 2 - 15, list_y0 + 110);
            let title = if !self.search_query.trim().is_empty() {
                if rtl {
                    format!("لا نتائج لـ «{}»", self.search_query.trim())
                } else {
                    format!("No results for “{}”", self.search_query.trim())
                }
            } else if self.active_filter == "pinned" {
                tr("empty_pinned_title", lang).to_string()
            } else {
                tr("empty_title", lang).to_string()
            };
            let tw = self.text.measure_width(&title, 14.0, false, rtl).ceil() as i32;
            self.text.draw_elided(&mut canvas, &title, m + (cw - tw) / 2, list_y0 + 164, cw - 40, 14.0, p.text_primary, false, false, false);
            let sub = if !self.search_query.trim().is_empty() {
                tr("empty_search_subtitle", lang).to_string()
            } else if self.active_filter == "pinned" {
                tr("empty_pinned_subtitle", lang).to_string()
            } else {
                let sc = format_shortcut_display(&config.shortcuts.global_toggle);
                if rtl {
                    format!("اضغط {sc} لفتح ClipDeck في أي وقت.")
                } else {
                    format!("Press {sc} to open ClipDeck anytime.")
                }
            };
            let sw = self.text.measure_width(&sub, 12.5, false, rtl).ceil() as i32;
            self.text.draw_elided(&mut canvas, &sub, m + (cw - sw.min(cw - 48)) / 2, list_y0 + 188, cw - 48, 12.5, p.text_muted, false, false, false);
        } else {
            // Paint smooth spring-gliding selection pill FIRST (behind row text!)
            if let Some(&(_, sel_h)) = self.item_y_map.get(self.selected_rank) {
                let sel_screen_y = list_y0 as f32 + (self.springs.selection_y.value as f32) - scroll_y;
                if sel_screen_y + sel_h >= list_y0 as f32 && sel_screen_y <= list_y1 as f32 {
                    fill_rounded_rect(
                        &mut canvas,
                        (m + 8) as f32,
                        sel_screen_y,
                        (cw - 16) as f32,
                        sel_h,
                        8.0,
                        p.row_selected,
                        None,
                    );
                }
            }

            // Collect thumbs needed for visible rows before borrowing canvas mutably
            let mut needed_thumbs: Vec<usize> = Vec::new();
            for &(ref entry, ey, eh) in &self.entries {
                let sy = list_y0 as f32 + ey - scroll_y;
                if sy + eh < list_y0 as f32 || sy > list_y1 as f32 {
                    continue;
                }
                if let ListEntry::Item { item_idx, .. } = *entry {
                    if items[item_idx].kind == "image" {
                        needed_thumbs.push(item_idx);
                    }
                }
            }
            let mut visible_thumbs: Vec<(usize, RgbaImage)> = Vec::with_capacity(needed_thumbs.len());
            for item_idx in needed_thumbs {
                if let Some(th) = self.load_thumb_cached(&items[item_idx], storage) {
                    visible_thumbs.push((item_idx, th));
                }
            }

            // Paint ONLY visible rows (strictly <= 10 rows!)
            let entries_snapshot = self.entries.clone();
            for (entry, ey, eh) in entries_snapshot {
                let sy = list_y0 as f32 + ey - scroll_y;
                if sy + eh < list_y0 as f32 || sy > list_y1 as f32 {
                    continue;
                }
                let ry = sy.round() as i32;
                let rh = eh.round() as i32;

                match entry {
                    ListEntry::Section(sec_key) => {
                        let lbl = tr(
                            match sec_key {
                                "pinned" => "section_pinned",
                                "today" => "section_today",
                                "yesterday" => "section_yesterday",
                                "week" => "section_week",
                                _ => "section_older",
                            },
                            lang,
                        );
                        self.text.draw_elided(
                            &mut canvas,
                            lbl,
                            m + 18,
                            ry + 17,
                            cw - 36,
                            11.5,
                            p.text_muted,
                            false,
                            rtl,
                            false,
                        );
                    }
                    ListEntry::Item { item_idx, visible_rank } => {
                        let item = &items[item_idx];
                        let is_selected = visible_rank == self.selected_rank;
                        let is_hovered = self.hovered_rank == Some(visible_rank) && !is_selected;
                        if is_hovered {
                            fill_rounded_rect(&mut canvas, (m + 8) as f32, sy, (cw - 16) as f32, eh, 8.0, p.row_hover, None);
                        }
                        let clip_top = ry.max(list_y0);
                        let clip_bot = (ry + rh).min(list_y1);
                        if clip_bot > clip_top {
                            self.hits.push((
                                Rect { x: m + 8, y: clip_top, w: cw - 16, h: clip_bot - clip_top },
                                HitTarget::Row(visible_rank),
                            ));
                        }

                        // Leading tile (68x46 for image, 32x32 for text/link/color/code)
                        let (tile_w, tile_h) = if item.kind == "image" { (68, 46) } else { (32, 32) };
                        let tile_x = if rtl { m + cw - 16 - tile_w } else { m + 16 };
                        let tile_y = ry + (rh - tile_h) / 2;

                        let plat = if item.kind == "text" && item.subtype == "url" {
                            item.text_content.as_deref().and_then(|u| platform_of(u.trim()))
                        } else {
                            None
                        };

                        if item.kind == "image" {
                            fill_rounded_rect(&mut canvas, tile_x as f32, tile_y as f32, tile_w as f32, tile_h as f32, 6.0, p.surface, None);
                            if let Some((_, th)) = visible_thumbs.iter().find(|(idx, _)| *idx == item_idx) {
                                blit_rounded_rgba(&mut canvas, tile_x, tile_y, th.width, th.height, &th.pixels, 6.0);
                            } else {
                                self.icons.draw_icon(&mut canvas, "image", p.text_muted, 18, tile_x + 25, tile_y + 14);
                            }
                        } else if item.subtype == "color" {
                            let swatch = item.text_content.as_deref().and_then(Color::from_hex).unwrap_or(p.surface);
                            fill_rounded_rect(&mut canvas, tile_x as f32, tile_y as f32, 32.0, 32.0, 7.0, swatch, Some(p.hairline_strong));
                        } else {
                            fill_rounded_rect(&mut canvas, tile_x as f32, tile_y as f32, 32.0, 32.0, 7.0, p.surface, None);
                            let mut drew_plat = false;
                            if let Some(pid) = plat {
                                drew_plat = self.icons.draw_platform(&mut canvas, pid, p.text_primary, 18, tile_x + 7, tile_y + 7);
                            }
                            if !drew_plat {
                                let ic = match item.subtype.as_str() {
                                    "url" => "link",
                                    "code" => "code",
                                    "email" => "mail",
                                    "color" => "palette",
                                    _ => "text",
                                };
                                self.icons.draw_icon(&mut canvas, ic, p.text_secondary, 16, tile_x + 8, tile_y + 8);
                            }
                        }

                        // Trailing area: action buttons on selected row, otherwise pin / Ctrl 1..9 keycap
                        let trailing_reserve = if is_selected {
                            if item.subtype == "url" { 136 } else { 110 }
                        } else if self.ctrl_held && visible_rank < 9 {
                            32
                        } else if item.pinned {
                            26
                        } else {
                            8
                        };

                        if is_selected {
                            let mut btns: Vec<(&str, Color, HitTarget)> = Vec::with_capacity(5);
                            if item.subtype == "url" {
                                btns.push(("external_link", p.text_muted, HitTarget::RowActionOpenUrl(item.id)));
                            }
                            let is_flashed = self.flashed_clip_id.is_some_and(|(id, until)| id == item.id && now < until);
                            btns.push((
                                if is_flashed { "check" } else { "copy" },
                                if is_flashed { p.accent } else { p.text_muted },
                                HitTarget::RowActionCopy(item.id),
                            ));
                            btns.push((
                                if item.pinned { "pin_filled" } else { "pin" },
                                if item.pinned { p.accent } else { p.text_muted },
                                HitTarget::RowActionPin(item.id),
                            ));
                            btns.push(("eye", p.text_muted, HitTarget::RowActionPreview(item.id)));
                            btns.push(("trash", p.text_muted, HitTarget::RowActionDelete(item.id)));

                            let btn_y = ry + (rh - 26) / 2;
                            for (bi, (ic_name, ic_col, target)) in btns.iter().enumerate() {
                                let bx = if rtl {
                                    m + 14 + (bi as i32) * 26
                                } else {
                                    m + cw - 14 - ((btns.len() - bi) as i32) * 26
                                };
                                let hovered = self.hovered_target.as_ref() == Some(target);
                                let mut draw_col = *ic_col;
                                if hovered {
                                    let is_del = matches!(target, HitTarget::RowActionDelete(_));
                                    let pill_bg = if is_del { p.danger_soft } else { p.row_selected };
                                    if is_del {
                                        draw_col = p.danger;
                                    } else if draw_col == p.text_muted {
                                        draw_col = p.text_primary;
                                    }
                                    fill_rounded_rect(&mut canvas, bx as f32, btn_y as f32, 26.0, 26.0, 6.0, pill_bg, None);
                                }
                                self.icons.draw_icon(&mut canvas, ic_name, draw_col, 15, bx + 5, btn_y + 5);
                                let b_top = btn_y.max(list_y0);
                                let b_bot = (btn_y + 26).min(list_y1);
                                if b_bot > b_top {
                                    self.hits.push((Rect { x: bx, y: b_top, w: 26, h: b_bot - b_top }, target.clone()));
                                }
                            }
                        } else if self.ctrl_held && visible_rank < 9 {
                            let kx = if rtl { m + 16 } else { m + cw - 36 };
                            let ky = ry + (rh - 18) / 2;
                            fill_rounded_rect(&mut canvas, kx as f32, ky as f32, 20.0, 18.0, 4.0, p.kbd_bg, Some(p.kbd_border));
                            let dig = format!("{}", visible_rank + 1);
                            self.text.draw_elided(&mut canvas, &dig, kx + 6, ky + 13, 12, 11.0, p.text_secondary, true, false, true);
                        } else if item.pinned {
                            let px = if rtl { m + 18 } else { m + cw - 30 };
                            self.icons.draw_icon(&mut canvas, "pin_filled", p.accent, 13, px, ry + (rh - 13) / 2);
                        }

                        // Primary + meta text columns
                        let text_x = if rtl { m + 14 + trailing_reserve } else { m + 16 + tile_w + 11 };
                        let text_w = (cw - 32 - tile_w - 11 - trailing_reserve).max(40);

                        let primary = if item.kind == "image" {
                            format!("{} × {}", item.image_width, item.image_height)
                        } else {
                            let raw = item.text_content.as_deref().unwrap_or(&item.preview_text);
                            if !self.search_query.trim().is_empty() {
                                search_snippet(raw, &self.search_query)
                            } else {
                                raw.lines()
                                    .find(|l| !l.trim().is_empty())
                                    .unwrap_or(raw)
                                    .split_whitespace()
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            }
                        };
                        let is_mono_row = item.kind == "text"
                            && matches!(item.subtype.as_str(), "code" | "url" | "color" | "email");
                        let force_ltr = is_mono_row || item.kind == "image";

                        let primary_y = ry + rh / 2 - 4;
                        let meta_y = ry + rh / 2 + 13;

                        self.text.draw_elided(
                            &mut canvas,
                            &primary,
                            text_x,
                            primary_y,
                            text_w,
                            if is_mono_row { 12.5 } else { 13.0 },
                            p.text_primary,
                            is_mono_row,
                            rtl,
                            force_ltr,
                        );

                        // Meta line with coral "In clipboard" / "Copied" prefix when active
                        let is_flashed = self.flashed_clip_id.is_some_and(|(id, until)| id == item.id && now < until);
                        let is_active_clip = self.active_clipboard_hash.as_deref() == Some(item.content_hash.as_str());
                        let accent_prefix = if is_flashed {
                            Some(format!("{}  ·  ", tr("copied_label", lang)))
                        } else if is_active_clip {
                            Some(format!("{}  ·  ", tr("active_in_clipboard", lang)))
                        } else {
                            None
                        };

                        let kind_lbl = if let Some(pid) = plat {
                            platform_name(pid).to_string()
                        } else {
                            tr(
                                match item.subtype.as_str() {
                                    "url" => "kind_link",
                                    "code" => "kind_code",
                                    "email" => "kind_email",
                                    "color" => "kind_color",
                                    "image" => "kind_image",
                                    _ => "kind_text",
                                },
                                lang,
                            )
                            .to_string()
                        };
                        let mut parts = vec![kind_lbl];
                        if item.trackers_removed > 0 {
                            parts.push(tr("meta_tracking_removed", lang).to_string());
                        }
                        if item.kind == "image" {
                            parts.push(format_bytes(item.byte_size, lang));
                        } else if item.line_count > 1 {
                            parts.push(tr_count("lines_count", lang, item.line_count));
                        } else if item.subtype == "text" && item.char_count > 60 {
                            parts.push(tr_count("chars_count", lang, item.char_count));
                        }
                        parts.push(format_row_time(item.updated_at, lang, now));
                        let meta_str = parts.join("  ·  ");

                        if let Some(prefix) = accent_prefix {
                            let pw = self.text.draw_elided(&mut canvas, &prefix, text_x, meta_y, text_w, 11.5, p.accent, false, rtl, false);
                            let rem_w = (text_w - pw).max(0);
                            if rem_w > 10 {
                                let mx = if rtl { text_x } else { text_x + pw };
                                self.text.draw_elided(&mut canvas, &meta_str, mx, meta_y, rem_w, 11.5, p.text_muted, false, rtl, false);
                            }
                        } else {
                            self.text.draw_elided(&mut canvas, &meta_str, text_x, meta_y, text_w, 11.5, p.text_muted, false, rtl, false);
                        }
                    }
                }
            }

            // Custom ultra-thin scrollbar thumb
            let vp = self.viewport_height();
            if self.content_height > vp + 1.0 {
                let ratio = (vp / self.content_height).clamp(0.08, 1.0);
                let thumb_h = (vp * ratio).max(28.0);
                let frac = (scroll_y / (self.content_height - vp)).clamp(0.0, 1.0);
                let thumb_y = list_y0 as f32 + 4.0 + frac * (vp - thumb_h - 8.0);
                let thumb_x = if rtl { (m + 3) as f32 } else { (m + cw - 7) as f32 };
                fill_rounded_rect(&mut canvas, thumb_x, thumb_y, 4.0, thumb_h, 2.0, p.scrollbar, None);
            }
        }
        canvas.reset_clip();

        // ---- 5. Footer ----
        canvas.fill_rect(m + 1, list_y1, cw - 2, 1, p.hairline);
        let fy = list_y1 + 1;
        let (status_text, status_col) = match self.hovered_target {
            Some(HitTarget::RowActionOpenUrl(_)) => (tr("tooltip_open_url", lang).to_string(), p.text_primary),
            Some(HitTarget::RowActionCopy(_)) => (tr("tooltip_copy", lang).to_string(), p.text_primary),
            Some(HitTarget::RowActionPin(cid)) => {
                let pinned = items.iter().any(|i| i.id == cid && i.pinned);
                (tr(if pinned { "tooltip_unpin" } else { "tooltip_pin" }, lang).to_string(), p.text_primary)
            }
            Some(HitTarget::RowActionPreview(_)) => (tr("tooltip_preview", lang).to_string(), p.text_primary),
            Some(HitTarget::RowActionDelete(_)) => (tr("tooltip_delete", lang).to_string(), p.danger),
            _ => {
                let mut s = tr_count("footer_items", lang, visible_indices.len());
                if self.keep_open {
                    s.push_str("  ·  ");
                    s.push_str(tr("footer_keep_open", lang));
                }
                (s, p.text_muted)
            }
        };
        let status_x = if rtl { m + cw - 134 } else { m + 14 };
        self.text.draw_elided(
            &mut canvas,
            &status_text,
            status_x,
            fy + 22,
            120,
            11.5,
            status_col,
            false,
            rtl,
            false,
        );

        // Footer keycap hints
        let hints: [(&str, &str); 3] = if config.auto_paste && !self.keep_open {
            [
                ("Enter", tr("hint_paste", lang)),
                ("Shift", tr("hint_copy_only", lang)),
                ("Ctrl", tr("hint_quick", lang)),
            ]
        } else {
            [
                ("Enter", tr("hint_copy", lang)),
                ("Ctrl+O", tr("tooltip_preview", lang)),
                ("Ctrl", tr("hint_quick", lang)),
            ]
        };
        let mut hx = if rtl { m + 14 } else { m + cw - 14 };
        for (key_txt, lbl_txt) in hints.iter().rev() {
            let lw = self.text.measure_width(lbl_txt, 11.0, false, rtl).ceil() as i32;
            let kw = self.text.measure_width(key_txt, 10.5, true, false).ceil() as i32 + 10;
            if rtl {
                fill_rounded_rect(&mut canvas, hx as f32, (fy + 9) as f32, kw as f32, 17.0, 4.0, p.kbd_bg, Some(p.kbd_border));
                self.text.draw_elided(&mut canvas, key_txt, hx + 5, fy + 21, kw - 6, 10.5, p.text_secondary, true, false, true);
                self.text.draw_elided(&mut canvas, lbl_txt, hx + kw + 5, fy + 21, lw + 4, 11.0, p.text_muted, false, false, false);
                hx += kw + lw + 16;
            } else {
                hx -= lw;
                self.text.draw_elided(&mut canvas, lbl_txt, hx, fy + 21, lw + 4, 11.0, p.text_muted, false, false, false);
                hx -= kw + 5;
                fill_rounded_rect(&mut canvas, hx as f32, (fy + 9) as f32, kw as f32, 17.0, 4.0, p.kbd_bg, Some(p.kbd_border));
                self.text.draw_elided(&mut canvas, key_txt, hx + 5, fy + 21, kw - 6, 10.5, p.text_secondary, true, false, true);
                hx -= 11;
            }
        }

        // ---- 6. Floating Toast with Undo ----
        let toast_alpha = (self.springs.toast_opacity.value.clamp(0.0, 1.0) * 255.0) as u8;
        if toast_alpha > 4 {
            if let Some(ref toast) = self.toast {
                let mw = self.text.measure_width(&toast.message, 12.5, false, rtl).ceil() as i32;
                let aw = toast
                    .action_label
                    .as_deref()
                    .map(|a| self.text.measure_width(a, 12.5, false, rtl).ceil() as i32 + 14)
                    .unwrap_or(0);
                let pill_w = (mw + aw + 28).min(cw - 32);
                let pill_h = 34;
                let px = m + (cw - pill_w) / 2;
                let py = list_y1 - pill_h - 12;
                fill_rounded_rect(&mut canvas, px as f32, py as f32, pill_w as f32, pill_h as f32, 9.0, p.toast_bg.with_alpha(toast_alpha), None);
                self.text.draw_elided(
                    &mut canvas,
                    &toast.message,
                    if rtl { px + aw + 14 } else { px + 14 },
                    py + 21,
                    (pill_w - aw - 24).max(20),
                    12.5,
                    p.toast_text.with_alpha(toast_alpha),
                    false,
                    rtl,
                    false,
                );
                if let Some(ref act) = toast.action_label {
                    let ax = if rtl { px + 10 } else { px + pill_w - aw };
                    self.text.draw_elided(&mut canvas, act, ax, py + 21, aw, 12.5, p.toast_action.with_alpha(toast_alpha), false, rtl, false);
                    self.hits.push((Rect { x: ax - 4, y: py, w: aw + 8, h: pill_h }, HitTarget::ToastAction));
                }
            }
        }

        // ---- 6b. Floating Hover Preview Tooltip for Images & Long / Multi-Line Text ----
        if !self.more_menu_open
            && self.context_menu.is_none()
            && self.preview_clip_id.is_none()
            && !self.settings.open
            && self.confirm.is_none()
        {
            if let Some(cid) = self.hover_preview_clip_id {
                if let Ok(Some(full_item)) = storage.get_item(cid) {
                    self.paint_hover_preview_tooltip(&mut canvas, &full_item, storage, lang, rtl, m, cw, ch);
                }
            }
        }

        // ---- 7. Overflow Menu Overlay ----
        if self.more_menu_open {
            self.paint_more_menu(&mut canvas, config, lang, rtl, m, cw);
        }

        // ---- 8. Right-Click Row Context Menu ----
        if let Some((cid, mx, my)) = self.context_menu {
            if let Some(it) = items.iter().find(|i| i.id == cid) {
                self.paint_context_menu(&mut canvas, it, config, rtl, m, cw, ch, mx, my);
            }
        }

        // ---- 9. Inline Preview / Link-Diff / Image / In-Place Editor Overlay ----
        if let Some(cid) = self.preview_clip_id {
            if let Ok(Some(full_item)) = storage.get_item(cid) {
                self.paint_preview_overlay(&mut canvas, &full_item, storage, config, rtl, m, cw, ch);
            }
        }

        // ---- 10. Full Settings Overlay ----
        if self.settings.open {
            let sess = self.session_label.clone();
            let hz = self.refresh_hz;
            let comp = self.compositing;
            let pal = self.palette;
            paint_settings_overlay(
                &mut canvas,
                &mut self.text,
                &mut self.icons,
                &mut self.hits,
                &self.settings,
                self.hovered_target.as_ref(),
                &pal,
                comp,
                &sess,
                hz,
                m,
                cw,
                ch,
            );
        }

        // ---- 11. Themed Confirmation Dialog Overlay (always top-most!) ----
        if let Some(kind) = self.confirm.clone() {
            let confirm_lang = if self.settings.open {
                self.settings.draft.language.clone()
            } else {
                lang.to_string()
            };
            let confirm_rtl = confirm_lang == "ar";
            self.paint_confirm_overlay(&mut canvas, &kind, &confirm_lang, confirm_rtl, m, cw, ch);
        }
    }

    fn paint_more_menu(
        &mut self,
        canvas: &mut Canvas<'_>,
        config: &AppConfig,
        lang: &str,
        rtl: bool,
        m: i32,
        cw: i32,
    ) {
        let p = self.palette;
        let menu_w = 224;
        let sc_settings = format_shortcut_display(&config.shortcuts.open_settings);
        enum MoreRow<'a> {
            Item(&'a str, &'a str, Option<&'a str>, HitTarget),
            Sep,
        }
        let entries = [
            MoreRow::Item(
                if self.keep_open { "check" } else { "window_pin" },
                tr("menu_keep_open", lang),
                None,
                HitTarget::MenuKeepOpen,
            ),
            MoreRow::Item(
                if self.paused { "play" } else { "pause" },
                tr(if self.paused { "menu_resume" } else { "menu_pause" }, lang),
                None,
                HitTarget::MenuPause,
            ),
            MoreRow::Sep,
            MoreRow::Item("trash", tr("menu_clear_unpinned", lang), None, HitTarget::MenuClearUnpinned),
            MoreRow::Item(
                "settings",
                tr("menu_settings", lang),
                if sc_settings.is_empty() { None } else { Some(sc_settings.as_str()) },
                HitTarget::MenuOpenSettings,
            ),
            MoreRow::Sep,
            MoreRow::Item("close", tr("menu_quit", lang), None, HitTarget::MenuQuit),
        ];
        let row_h = 32;
        let sep_h = 9;
        let menu_h: i32 = 10
            + entries
                .iter()
                .map(|e| match e {
                    MoreRow::Item(..) => row_h,
                    MoreRow::Sep => sep_h,
                })
                .sum::<i32>();
        let mx = if rtl { m + 12 } else { m + cw - menu_w - 12 };
        let my = m + 46;
        fill_rounded_rect(
            canvas,
            (mx - 1) as f32,
            (my + 2) as f32,
            (menu_w + 2) as f32,
            (menu_h + 2) as f32,
            11.0,
            Color::rgba(0, 0, 0, if p.is_dark { 110 } else { 36 }),
            None,
        );
        fill_rounded_rect(canvas, mx as f32, my as f32, menu_w as f32, menu_h as f32, 10.0, p.surface_raised, Some(p.hairline_strong));

        let mut ry = my + 5;
        for row in entries {
            match row {
                MoreRow::Sep => {
                    canvas.fill_rect(mx + 10, ry + 4, menu_w - 20, 1, p.hairline);
                    ry += sep_h;
                }
                MoreRow::Item(ic, lbl, sc_hint, target) => {
                    if self.hovered_target.as_ref() == Some(&target) {
                        fill_rounded_rect(canvas, (mx + 4) as f32, ry as f32, (menu_w - 8) as f32, row_h as f32, 6.0, p.row_selected, None);
                    }
                    let ic_col = if matches!(target, HitTarget::MenuKeepOpen) && self.keep_open {
                        p.accent
                    } else {
                        p.text_secondary
                    };
                    let ic_x = if rtl { mx + menu_w - 26 } else { mx + 12 };
                    self.icons.draw_icon(canvas, ic, ic_col, 15, ic_x, ry + 8);
                    let mut sc_reserve = 0;
                    if let Some(sc) = sc_hint {
                        let sw = self.text.measure_width(sc, 10.5, true, false).ceil() as i32;
                        let sx = if rtl { mx + 12 } else { mx + menu_w - 12 - sw };
                        self.text.draw_elided(canvas, sc, sx, ry + 20, sw + 4, 10.5, p.text_muted, true, false, true);
                        sc_reserve = sw + 10;
                    }
                    let tx = if rtl { mx + 10 + sc_reserve } else { mx + 36 };
                    self.text.draw_elided(canvas, lbl, tx, ry + 20, (menu_w - 46 - sc_reserve).max(40), 12.5, p.text_primary, false, rtl, false);
                    self.hits.push((Rect { x: mx + 4, y: ry, w: menu_w - 8, h: row_h }, target));
                    ry += row_h;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_context_menu(
        &mut self,
        canvas: &mut Canvas<'_>,
        item: &ClipItem,
        config: &AppConfig,
        rtl: bool,
        m: i32,
        cw: i32,
        ch: i32,
        click_x: i32,
        click_y: i32,
    ) {
        let p = self.palette;
        let lang = config.language.as_str();
        let cid = item.id;
        enum CtxRow<'a> {
            Item(&'a str, &'a str, Color, HitTarget),
            Sep,
        }
        let mut entries: Vec<CtxRow<'_>> = Vec::with_capacity(9);
        if config.auto_paste {
            entries.push(CtxRow::Item("clipboard", tr("hint_paste", lang), p.text_primary, HitTarget::CtxPaste(cid)));
        }
        entries.push(CtxRow::Item("copy", tr("btn_copy", lang), p.text_primary, HitTarget::CtxCopy(cid)));
        if item.original_text.is_some() {
            entries.push(CtxRow::Item("link", tr("menu_copy_original", lang), p.text_primary, HitTarget::CtxCopyOriginal(cid)));
        } else if item.kind == "text" && item.subtype != "url" {
            if let Some(ref txt) = item.text_content {
                let has_cleanable = find_links(txt)
                    .into_iter()
                    .any(|(_, raw)| clean_url(&raw).is_some_and(|r| r.changed));
                if has_cleanable {
                    entries.push(CtxRow::Item("link", tr("menu_copy_clean_text", lang), p.text_primary, HitTarget::CtxCopyCleanText(cid)));
                }
            }
        }
        entries.push(CtxRow::Item(
            if item.pinned { "pin_filled" } else { "pin" },
            tr(if item.pinned { "tooltip_unpin" } else { "tooltip_pin" }, lang),
            p.text_primary,
            HitTarget::CtxPin(cid),
        ));
        entries.push(CtxRow::Item("eye", tr("tooltip_preview", lang), p.text_primary, HitTarget::CtxPreview(cid)));
        if item.kind == "text" {
            entries.push(CtxRow::Item("edit", tr("menu_edit", lang), p.text_primary, HitTarget::CtxEdit(cid)));
        }
        entries.push(CtxRow::Sep);
        entries.push(CtxRow::Item("trash", tr("tooltip_delete", lang), p.danger, HitTarget::CtxDelete(cid)));

        let menu_w = 204;
        let row_h = 30;
        let sep_h = 9;
        let menu_h: i32 = 10
            + entries
                .iter()
                .map(|e| match e {
                    CtxRow::Item(..) => row_h,
                    CtxRow::Sep => sep_h,
                })
                .sum::<i32>();
        let mx = click_x.clamp(m + 8, m + cw - menu_w - 8);
        let my = click_y.clamp(m + 8, m + ch - menu_h - 8);
        fill_rounded_rect(
            canvas,
            (mx - 1) as f32,
            (my + 2) as f32,
            (menu_w + 2) as f32,
            (menu_h + 2) as f32,
            11.0,
            Color::rgba(0, 0, 0, if p.is_dark { 110 } else { 36 }),
            None,
        );
        fill_rounded_rect(canvas, mx as f32, my as f32, menu_w as f32, menu_h as f32, 10.0, p.surface_raised, Some(p.hairline_strong));

        let mut ry = my + 5;
        for row in entries {
            match row {
                CtxRow::Sep => {
                    canvas.fill_rect(mx + 10, ry + 4, menu_w - 20, 1, p.hairline);
                    ry += sep_h;
                }
                CtxRow::Item(ic, lbl, col, target) => {
                    if self.hovered_target.as_ref() == Some(&target) {
                        let hbg = if col == p.danger { p.danger_soft } else { p.row_selected };
                        fill_rounded_rect(canvas, (mx + 4) as f32, ry as f32, (menu_w - 8) as f32, row_h as f32, 6.0, hbg, None);
                    }
                    let ic_x = if rtl { mx + menu_w - 25 } else { mx + 11 };
                    self.icons.draw_icon(canvas, ic, if col == p.danger { p.danger } else { p.text_secondary }, 14, ic_x, ry + 8);
                    let tx = if rtl { mx + 10 } else { mx + 34 };
                    self.text.draw_elided(canvas, lbl, tx, ry + 19, menu_w - 44, 12.0, col, false, rtl, false);
                    self.hits.push((Rect { x: mx + 4, y: ry, w: menu_w - 8, h: row_h }, target));
                    ry += row_h;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_hover_preview_tooltip(
        &mut self,
        canvas: &mut Canvas<'_>,
        item: &ClipItem,
        storage: &ClipStorage,
        lang: &str,
        rtl: bool,
        m: i32,
        cw: i32,
        ch: i32,
    ) {
        let p = self.palette;

        // Image hover preview tooltip (crisp rounded 220x148 preview + dimensions & size)
        if item.kind == "image" {
            let Some(img) = self.load_hover_image_cached(item, storage) else {
                return;
            };
            let pad = 10;
            let box_w = (img.width as i32 + pad * 2).max(200).min(cw - 36);
            let box_h = img.height as i32 + pad * 2 + 26;
            let bx = m + (cw - box_w) / 2;
            let anchor = self.hover_preview_anchor_y;
            let by = if anchor + 38 + box_h <= m + ch - 42 {
                anchor + 36
            } else {
                (anchor - box_h - 14).max(self.list_y0 + 6)
            };
            fill_rounded_rect(
                canvas,
                (bx - 2) as f32,
                (by + 3) as f32,
                (box_w + 4) as f32,
                (box_h + 4) as f32,
                11.0,
                Color::rgba(0, 0, 0, if p.is_dark { 130 } else { 44 }),
                None,
            );
            fill_rounded_rect(
                canvas,
                bx as f32,
                by as f32,
                box_w as f32,
                box_h as f32,
                10.0,
                p.surface_raised,
                Some(p.hairline_strong),
            );
            let ix = bx + (box_w - img.width as i32) / 2;
            let iy = by + pad;
            blit_rounded_rgba(canvas, ix, iy, img.width, img.height, &img.pixels, 6.0);

            let sep_y = by + box_h - 24;
            canvas.fill_rect(bx + 1, sep_y, box_w - 2, 1, p.hairline);
            let meta = format!("{} × {}  ·  {}", item.image_width, item.image_height, format_bytes(item.byte_size, lang));
            let hint = if rtl { "Ctrl+O" } else { "Ctrl+O" };
            let hw = self.text.measure_width(hint, 10.5, true, false).ceil() as i32;
            let (mx, hx) = if rtl {
                (bx + hw + 18, bx + 10)
            } else {
                (bx + 10, bx + box_w - hw - 10)
            };
            self.text.draw_elided(canvas, &meta, mx, sep_y + 16, (box_w - hw - 28).max(40), 10.5, p.text_muted, false, rtl, true);
            self.text.draw_elided(canvas, hint, hx, sep_y + 16, hw + 4, 10.5, p.accent, true, false, true);
            return;
        }

        let raw_full = item.text_content.as_deref().unwrap_or(&item.preview_text);
        if raw_full.trim().is_empty() {
            return;
        }
        let sample: String = raw_full.chars().take(1200).collect();
        let is_mono = matches!(item.subtype.as_str(), "code" | "url" | "color" | "email");
        let line_rtl = !is_mono && (has_arabic_char(&sample) || rtl);

        let box_w = cw - 36;
        let inner_w = box_w - 24;
        let max_lines = 8usize;
        let mut wrapped: Vec<String> = Vec::with_capacity(max_lines);
        let mut truncated = raw_full.chars().count() > 1200;

        'outer: for raw_line in sample.split('\n') {
            if wrapped.len() >= max_lines {
                truncated = true;
                break;
            }
            if raw_line.is_empty() {
                wrapped.push(String::new());
                continue;
            }
            let mut seg_start = 0usize;
            while seg_start < raw_line.len() {
                if wrapped.len() >= max_lines {
                    truncated = true;
                    break 'outer;
                }
                let rem = &raw_line[seg_start..];
                if self.text.measure_width(rem, 12.0, is_mono, line_rtl).ceil() as i32 <= inner_w {
                    wrapped.push(rem.to_string());
                    break;
                }
                let mut fit = 0usize;
                let mut last_sp = 0usize;
                for (ci, ch) in rem.char_indices() {
                    let ne = ci + ch.len_utf8();
                    if self.text.measure_width(&rem[..ne], 12.0, is_mono, line_rtl).ceil() as i32 <= inner_w {
                        fit = ne;
                        if ch.is_whitespace() {
                            last_sp = ne;
                        }
                    } else {
                        break;
                    }
                }
                let take = if last_sp > 0 {
                    last_sp
                } else {
                    fit.max(rem.chars().next().map_or(1, char::len_utf8))
                };
                wrapped.push(rem[..take].trim_end().to_string());
                seg_start += take;
            }
        }
        if wrapped.is_empty() {
            return;
        }
        if truncated {
            if let Some(last) = wrapped.last_mut() {
                if !last.ends_with('…') {
                    last.push('…');
                }
            }
        }

        let line_h = 18;
        let box_h = 14 + (wrapped.len() as i32) * line_h + 26;
        let bx = m + 18;
        let anchor = self.hover_preview_anchor_y;
        let by = if anchor + 34 + box_h <= m + ch - 42 {
            anchor + 32
        } else {
            (anchor - box_h - 14).max(self.list_y0 + 6)
        };

        fill_rounded_rect(
            canvas,
            (bx - 2) as f32,
            (by + 3) as f32,
            (box_w + 4) as f32,
            (box_h + 4) as f32,
            11.0,
            Color::rgba(0, 0, 0, if p.is_dark { 120 } else { 42 }),
            None,
        );
        fill_rounded_rect(
            canvas,
            bx as f32,
            by as f32,
            box_w as f32,
            box_h as f32,
            10.0,
            p.surface_raised,
            Some(p.hairline_strong),
        );

        let mut ly = by + 22;
        for line in &wrapped {
            self.text.draw_elided(
                canvas,
                line,
                bx + 12,
                ly,
                inner_w,
                12.0,
                p.text_primary,
                is_mono,
                line_rtl,
                is_mono,
            );
            ly += line_h;
        }

        let sep_y = by + box_h - 24;
        canvas.fill_rect(bx + 1, sep_y, box_w - 2, 1, p.hairline);
        let mut meta = tr_count("chars_count", lang, item.char_count.max(raw_full.chars().count()));
        if item.line_count > 1 {
            meta.push_str("  ·  ");
            meta.push_str(&tr_count("lines_count", lang, item.line_count));
        }
        let hint = if rtl { "Ctrl+O للمعاينة الكاملة" } else { "Ctrl+O full preview" };
        let hw = self.text.measure_width(hint, 10.5, false, rtl).ceil() as i32;
        let (mx, hx) = if rtl {
            (bx + hw + 20, bx + 12)
        } else {
            (bx + 12, bx + box_w - hw - 12)
        };
        self.text.draw_elided(canvas, &meta, mx, sep_y + 16, (box_w - hw - 32).max(40), 10.5, p.text_muted, false, rtl, false);
        self.text.draw_elided(canvas, hint, hx, sep_y + 16, hw + 4, 10.5, p.accent, false, false, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_preview_overlay(
        &mut self,
        canvas: &mut Canvas<'_>,
        item: &ClipItem,
        storage: &ClipStorage,
        config: &AppConfig,
        rtl: bool,
        m: i32,
        cw: i32,
        ch: i32,
    ) {
        let p = self.palette;
        let lang = config.language.as_str();
        let is_editing = self.editor.as_ref().is_some_and(|e| e.clip_id == item.id);

        fill_rounded_rect(
            canvas,
            m as f32,
            m as f32,
            cw as f32,
            ch as f32,
            if self.compositing { CARD_RADIUS } else { 0.0 },
            Color::rgba(0, 0, 0, 150),
            None,
        );

        let ox = m + 16;
        let oy = m + 26;
        let ow = cw - 32;
        let oh = ch - 52;
        fill_rounded_rect(canvas, ox as f32, oy as f32, ow as f32, oh as f32, 11.0, p.window_bg, Some(p.hairline_strong));

        // Header + Close button (hoverable, flush right-aligned in RTL!)
        let close_x = if rtl { ox + 12 } else { ox + ow - 38 };
        let close_rect = Rect { x: close_x, y: oy + 10, w: 26, h: 26 };
        if self.hovered_target == Some(HitTarget::PreviewClose) {
            fill_rounded_rect(canvas, close_rect.x as f32, close_rect.y as f32, 26.0, 26.0, 6.0, p.row_hover, None);
        }
        self.icons.draw_icon(canvas, "close", p.text_secondary, 16, close_x + 5, oy + 15);
        self.hits.push((close_rect, HitTarget::PreviewClose));

        let plat = if item.kind == "text" && item.subtype == "url" {
            item.text_content.as_deref().and_then(|u| platform_of(u.trim()))
        } else {
            None
        };
        let title: String = if is_editing {
            tr("edit_title", lang).to_string()
        } else if let Some(pid) = plat {
            platform_name(pid).to_string()
        } else {
            tr(
                match item.subtype.as_str() {
                    "url" => "kind_link",
                    "code" => "kind_code",
                    "email" => "kind_email",
                    "color" => "kind_color",
                    "image" => "kind_image",
                    _ => "kind_text",
                },
                lang,
            )
            .to_string()
        };
        let title_x = if rtl { ox + 46 } else { ox + 16 };
        self.text.draw_elided(canvas, &title, title_x, oy + 28, ow - 62, 15.0, p.text_primary, false, rtl, false);

        // Rich metadata line matching v1.2.0 (date · dims/size OR trackers OR chars · words · lines)
        let mut meta_parts = vec![format_full_datetime(item.updated_at, lang)];
        if item.kind == "image" {
            meta_parts.push(format!("{} × {}", item.image_width, item.image_height));
            meta_parts.push(format_bytes(item.byte_size, lang));
        } else if item.subtype == "url" && item.trackers_removed > 0 {
            meta_parts.push(tr_count("meta_trackers_count", lang, item.trackers_removed as usize));
        } else if let Some(ref txt) = item.text_content {
            let chars = txt.chars().count();
            let words = txt.split_whitespace().count();
            let lines = txt.bytes().filter(|&b| b == b'\n').count() + 1;
            meta_parts.push(tr_count("chars_count", lang, chars));
            if words > 0 {
                meta_parts.push(tr_count("words_count", lang, words));
            }
            if lines > 1 {
                meta_parts.push(tr_count("lines_count", lang, lines));
            }
        }
        let meta_line = meta_parts.join("  ·  ");
        self.text.draw_elided(canvas, &meta_line, ox + 16, oy + 47, ow - 32, 11.0, p.text_muted, false, rtl, false);
        canvas.fill_rect(ox + 1, oy + 58, ow - 2, 1, p.hairline);

        let body_y = oy + 68;
        let body_h = oh - 124;

        if is_editing {
            // In-place text editor box with soft word wrapping, coral focus ring & auto-scrolling cursor
            fill_rounded_rect(canvas, (ox + 14) as f32, body_y as f32, (ow - 28) as f32, body_h as f32, 9.0, p.surface, Some(p.accent));
            self.hits.push((Rect { x: ox + 14, y: body_y, w: ow - 28, h: body_h }, HitTarget::EditorArea));
            canvas.set_clip_y(body_y + 6, body_y + body_h - 6);
            let mono = matches!(item.subtype.as_str(), "code" | "url" | "color" | "email");
            let max_vis_lines = ((body_h - 16) / 19).max(1) as usize;
            let tx = ox + 22;
            let tw = ow - 44;
            let ed_text_snapshot = self.editor.as_ref().unwrap().text.clone();
            let ed_cursor = self.editor.as_ref().unwrap().cursor_byte;
            let line_rtl = !mono && (has_arabic_char(&ed_text_snapshot) || rtl);

            // Build soft-wrapped visual lines with exact (start_byte, end_byte) spans
            let mut visual_lines: Vec<(usize, usize)> = Vec::new();
            let mut byte_pos = 0usize;
            for raw_line in ed_text_snapshot.split('\n') {
                let line_start = byte_pos;
                let line_end = byte_pos + raw_line.len();
                byte_pos = line_end + 1;
                if raw_line.is_empty() {
                    visual_lines.push((line_start, line_start));
                    continue;
                }
                let mut seg_start = 0usize;
                while seg_start < raw_line.len() {
                    let rem = &raw_line[seg_start..];
                    if self.text.measure_width(rem, 12.5, mono, line_rtl).ceil() as i32 <= tw {
                        visual_lines.push((line_start + seg_start, line_end));
                        break;
                    }
                    let mut fit_end = 0usize;
                    let mut last_space = 0usize;
                    for (ci, ch) in rem.char_indices() {
                        let next_end = ci + ch.len_utf8();
                        if self.text.measure_width(&rem[..next_end], 12.5, mono, line_rtl).ceil() as i32 <= tw {
                            fit_end = next_end;
                            if ch.is_whitespace() {
                                last_space = next_end;
                            }
                        } else {
                            break;
                        }
                    }
                    let take = if last_space > 0 { last_space } else { fit_end.max(rem.chars().next().map_or(1, char::len_utf8)) };
                    visual_lines.push((line_start + seg_start, line_start + seg_start + take));
                    seg_start += take;
                }
            }

            // Keep cursor visual line inside the visible scroll window!
            let cursor_vline = visual_lines
                .iter()
                .position(|&(s, e)| ed_cursor >= s && ed_cursor <= e)
                .unwrap_or(0);
            let max_ed_scroll = visual_lines.len().saturating_sub(max_vis_lines);
            let scroll_line = if let Some(ref mut ed) = self.editor {
                if cursor_vline < ed.scroll_line {
                    ed.scroll_line = cursor_vline;
                } else if cursor_vline >= ed.scroll_line + max_vis_lines {
                    ed.scroll_line = cursor_vline + 1 - max_vis_lines;
                }
                ed.scroll_line = ed.scroll_line.min(max_ed_scroll);
                ed.scroll_line
            } else {
                0
            };

            let mut ly = body_y + 22;
            let mut cursor_drawn = false;
            for (vidx, &(s_byte, e_byte)) in visual_lines.iter().enumerate() {
                if vidx < scroll_line {
                    continue;
                }
                if vidx >= scroll_line + max_vis_lines {
                    break;
                }
                let seg_str = &ed_text_snapshot[s_byte..e_byte];
                self.text.draw_elided(canvas, seg_str, tx, ly, tw, 12.5, p.text_primary, mono, line_rtl, mono);
                if !cursor_drawn && ed_cursor >= s_byte && ed_cursor <= e_byte {
                    let prefix = &ed_text_snapshot[s_byte..ed_cursor];
                    let pw = self.text.measure_width(prefix, 12.5, mono, line_rtl).ceil() as i32;
                    let cx = if line_rtl {
                        (tx + tw - pw - 2).max(tx)
                    } else {
                        (tx + pw + 1).min(tx + tw - 2)
                    };
                    canvas.fill_rect(cx, ly - 13, 2, 16, p.accent);
                    cursor_drawn = true;
                }
                ly += 19;
            }
            canvas.reset_clip();

            // Edit footer bar: hint + Cancel + Save
            let ed = self.editor.as_ref().unwrap();
            let bar_y = oy + oh - 46;
            canvas.fill_rect(ox + 1, bar_y - 6, ow - 2, 1, p.hairline);
            let char_cnt = ed.text.chars().count();
            let valid = !ed.text.trim().is_empty() && char_cnt <= config.max_text_chars && ed.is_modified();
            let hint = if ed.text.trim().is_empty() {
                tr("edit_empty", lang)
            } else {
                tr("edit_hint", lang)
            };

            let save_lbl = tr("btn_save", lang);
            let cancel_lbl = tr("btn_cancel", lang);
            let sw = self.text.measure_width(save_lbl, 12.5, false, rtl).ceil() as i32 + 24;
            let cw_b = self.text.measure_width(cancel_lbl, 12.0, false, rtl).ceil() as i32 + 20;
            let (sx, cx_b) = if rtl {
                (ox + 14, ox + 14 + sw + 8)
            } else {
                (ox + ow - 14 - sw, ox + ow - 14 - sw - 8 - cw_b)
            };
            let ca_bg = if self.hovered_target == Some(HitTarget::PreviewCancelEdit) { p.row_selected } else { p.surface };
            fill_rounded_rect(canvas, cx_b as f32, bar_y as f32, cw_b as f32, 32.0, 7.0, ca_bg, Some(p.hairline_strong));
            self.text.draw_elided(canvas, cancel_lbl, cx_b + 10, bar_y + 20, cw_b - 20, 12.0, p.text_primary, false, rtl, false);
            self.hits.push((Rect { x: cx_b, y: bar_y, w: cw_b, h: 32 }, HitTarget::PreviewCancelEdit));

            let save_bg = if valid {
                if self.hovered_target == Some(HitTarget::PreviewSaveEdit) { p.accent_hover } else { p.accent }
            } else {
                p.surface
            };
            let save_fg = if valid { p.accent_text } else { p.text_faint };
            fill_rounded_rect(canvas, sx as f32, bar_y as f32, sw as f32, 32.0, 7.0, save_bg, None);
            self.text.draw_elided(canvas, save_lbl, sx + 12, bar_y + 20, sw - 24, 12.5, save_fg, false, rtl, false);
            if valid {
                self.hits.push((Rect { x: sx, y: bar_y, w: sw, h: 32 }, HitTarget::PreviewSaveEdit));
            }
            let hx = if rtl { cx_b + cw_b + 10 } else { ox + 14 };
            let hw = (ow - sw - cw_b - 46).max(40);
            self.text.draw_elided(canvas, hint, hx, bar_y + 20, hw, 11.0, p.text_muted, false, rtl, false);
            return;
        }

        // View mode body
        canvas.set_clip_y(body_y, body_y + body_h);
        if item.kind == "image" {
            fill_rounded_rect(canvas, (ox + 14) as f32, body_y as f32, (ow - 28) as f32, body_h as f32, 9.0, p.surface, Some(p.hairline));
            if let Some(img_path) = storage.resolve_image_path(item) {
                if let Ok(bytes) = fs::read(&img_path) {
                    if let Ok(dec) = decode_png_safe(&bytes) {
                        let max_w = (ow - 48).max(40) as f32;
                        let max_h = (body_h - 24).max(40) as f32;
                        let scale = (max_w / dec.width as f32).min(max_h / dec.height as f32).min(1.0);
                        let dw = ((dec.width as f32 * scale).round() as u32).max(1);
                        let dh = ((dec.height as f32 * scale).round() as u32).max(1);
                        let fit = resize_cover(&dec, dw, dh);
                        let ix = ox + (ow - dw as i32) / 2;
                        let iy = body_y + (body_h - dh as i32) / 2;
                        blit_rounded_rgba(canvas, ix, iy, fit.width, fit.height, &fit.pixels, 6.0);
                    }
                }
            }
        } else if let Some(ref orig) = item.original_text {
            // Link diff with multi-line wrapping inside Before/After boxes so long URLs & trackers are readable!
            let inner_w = ow - 48;
            self.text.draw_elided(canvas, tr("preview_before", lang), ox + 16, body_y + 12, ow - 32, 11.5, p.text_muted, false, rtl, false);
            let before_y = body_y + 20;
            let before_h = 84;
            fill_rounded_rect(canvas, (ox + 16) as f32, before_y as f32, (ow - 32) as f32, before_h as f32, 8.0, p.surface, Some(p.hairline));
            if let Some(res) = clean_url(orig) {
                let mut cx = ox + 24;
                let mut ly = before_y + 22;
                let max_x = ox + ow - 24;
                let max_y = before_y + before_h - 8;
                for seg in &res.segments {
                    let col = if seg.removed { p.danger } else { p.text_secondary };
                    let mut rest = seg.text.as_str();
                    while !rest.is_empty() && ly <= max_y {
                        let avail = (max_x - cx).max(0);
                        if avail < 10 {
                            cx = ox + 24;
                            ly += 19;
                            continue;
                        }
                        if self.text.measure_width(rest, 11.5, true, false).ceil() as i32 <= avail {
                            let w = self.text.draw_elided(canvas, rest, cx, ly, avail, 11.5, col, true, false, true);
                            if seg.removed && w > 0 {
                                canvas.fill_rect(cx, ly - 4, w, 1, p.danger);
                            }
                            cx += w;
                            break;
                        }
                        let mut fit = 0usize;
                        for (ci, ch) in rest.char_indices() {
                            let ne = ci + ch.len_utf8();
                            if self.text.measure_width(&rest[..ne], 11.5, true, false).ceil() as i32 <= avail {
                                fit = ne;
                            } else {
                                break;
                            }
                        }
                        if fit == 0 {
                            if cx > ox + 24 {
                                cx = ox + 24;
                                ly += 19;
                                continue;
                            }
                            fit = rest.chars().next().map_or(1, char::len_utf8);
                        }
                        let chunk = &rest[..fit];
                        let w = self.text.draw_elided(canvas, chunk, cx, ly, avail, 11.5, col, true, false, true);
                        if seg.removed && w > 0 {
                            canvas.fill_rect(cx, ly - 4, w, 1, p.danger);
                        }
                        rest = &rest[fit..];
                        cx = ox + 24;
                        ly += 19;
                    }
                }
            }

            let after_lbl_y = before_y + before_h + 20;
            self.text.draw_elided(canvas, tr("preview_after", lang), ox + 16, after_lbl_y, ow - 32, 11.5, p.accent, false, rtl, false);
            let after_y = after_lbl_y + 8;
            let after_h = 68;
            fill_rounded_rect(canvas, (ox + 16) as f32, after_y as f32, (ow - 32) as f32, after_h as f32, 8.0, p.surface, Some(p.hairline));
            let clean_txt = item.text_content.as_deref().unwrap_or("");
            let mut rest = clean_txt;
            let mut ly = after_y + 22;
            for _ in 0..3 {
                if rest.is_empty() {
                    break;
                }
                if self.text.measure_width(rest, 12.0, true, false).ceil() as i32 <= inner_w {
                    self.text.draw_elided(canvas, rest, ox + 24, ly, inner_w, 12.0, p.text_primary, true, false, true);
                    break;
                }
                let mut fit = 0usize;
                for (ci, ch) in rest.char_indices() {
                    let ne = ci + ch.len_utf8();
                    if self.text.measure_width(&rest[..ne], 12.0, true, false).ceil() as i32 <= inner_w {
                        fit = ne;
                    } else {
                        break;
                    }
                }
                let take = fit.max(rest.chars().next().map_or(1, char::len_utf8));
                self.text.draw_elided(canvas, &rest[..take], ox + 24, ly, inner_w, 12.0, p.text_primary, true, false, true);
                rest = &rest[take..];
                ly += 19;
            }

            let note = tr("preview_removed_note", lang);
            let note_w = ow - 32;
            let mut nl1 = String::new();
            let mut nl2 = String::new();
            for word in note.split_whitespace() {
                if nl2.is_empty() {
                    let cand = if nl1.is_empty() { word.to_string() } else { format!("{nl1} {word}") };
                    if self.text.measure_width(&cand, 11.5, false, rtl).ceil() as i32 <= note_w {
                        nl1 = cand;
                        continue;
                    }
                }
                if !nl2.is_empty() {
                    nl2.push(' ');
                }
                nl2.push_str(word);
            }
            let note_y = after_y + after_h + 22;
            self.text.draw_elided(canvas, &nl1, ox + 16, note_y, note_w, 11.5, p.text_muted, false, rtl, false);
            if !nl2.is_empty() {
                self.text.draw_elided(canvas, &nl2, ox + 16, note_y + 18, note_w, 11.5, p.text_muted, false, rtl, false);
            }
        } else {
            // Soft-wrapped scrollable preview text (bounded sample for instant O(1) framing on huge texts)
            let full_text = item.text_content.as_deref().unwrap_or(&item.preview_text);
            let sample: String = full_text.chars().take(16_000).collect();
            let mono = matches!(item.subtype.as_str(), "code" | "url" | "color" | "email");
            let line_rtl = !mono && (has_arabic_char(&sample) || rtl);
            let inner_w = ow - 38;
            let max_vis = ((body_h - 10) / 19).max(1) as usize;

            let mut wrapped: Vec<String> = Vec::with_capacity(64);
            for raw_line in sample.split('\n') {
                if raw_line.is_empty() {
                    wrapped.push(String::new());
                    continue;
                }
                let mut seg_start = 0usize;
                while seg_start < raw_line.len() {
                    let rem = &raw_line[seg_start..];
                    if self.text.measure_width(rem, 12.0, mono, line_rtl).ceil() as i32 <= inner_w {
                        wrapped.push(rem.to_string());
                        break;
                    }
                    let mut fit = 0usize;
                    let mut last_sp = 0usize;
                    for (ci, ch) in rem.char_indices() {
                        let ne = ci + ch.len_utf8();
                        if self.text.measure_width(&rem[..ne], 12.0, mono, line_rtl).ceil() as i32 <= inner_w {
                            fit = ne;
                            if ch.is_whitespace() {
                                last_sp = ne;
                            }
                        } else {
                            break;
                        }
                    }
                    let take = if last_sp > 0 {
                        last_sp
                    } else {
                        fit.max(rem.chars().next().map_or(1, char::len_utf8))
                    };
                    wrapped.push(rem[..take].trim_end().to_string());
                    seg_start += take;
                }
            }
            let max_scroll = wrapped.len().saturating_sub(max_vis);
            if self.preview_scroll > max_scroll {
                self.preview_scroll = max_scroll;
            }
            let mut ly = body_y + 16;
            for line in wrapped.iter().skip(self.preview_scroll).take(max_vis) {
                self.text.draw_elided(canvas, line, ox + 16, ly, inner_w, 12.0, p.text_primary, mono, line_rtl, mono);
                ly += 19;
            }
            if wrapped.len() > max_vis {
                let ratio = (max_vis as f32 / wrapped.len() as f32).clamp(0.08, 1.0);
                let th = (body_h as f32 * ratio).max(24.0);
                let frac = if max_scroll > 0 { self.preview_scroll as f32 / max_scroll as f32 } else { 0.0 };
                let ty = body_y as f32 + 4.0 + frac * (body_h as f32 - th - 8.0);
                let tx = if rtl { (ox + 4) as f32 } else { (ox + ow - 8) as f32 };
                fill_rounded_rect(canvas, tx, ty, 4.0, th, 2.0, p.scrollbar, None);
            }
        }
        canvas.reset_clip();

        // View mode bottom actions bar
        let bar_y = oy + oh - 46;
        canvas.fill_rect(ox + 1, bar_y - 6, ow - 2, 1, p.hairline);

        let primary_target = if config.auto_paste {
            HitTarget::PreviewCopyPaste(item.id)
        } else {
            HitTarget::PreviewCopy(item.id)
        };
        let primary_lbl = tr(if config.auto_paste { "btn_copy_paste" } else { "btn_copy" }, lang);
        let pw = self.text.measure_width(primary_lbl, 12.0, false, rtl).ceil() as i32 + 20;
        let px = if rtl { ox + 12 } else { ox + ow - pw - 12 };
        let prim_bg = if self.hovered_target.as_ref() == Some(&primary_target) { p.accent_hover } else { p.accent };
        fill_rounded_rect(canvas, px as f32, bar_y as f32, pw as f32, 32.0, 7.0, prim_bg, None);
        self.text.draw_elided(canvas, primary_lbl, px + 10, bar_y + 20, pw - 20, 12.0, p.accent_text, false, rtl, false);
        self.hits.push((Rect { x: px, y: bar_y, w: pw, h: 32 }, primary_target));

        let mut sec_x = if rtl { ox + ow - 12 } else { ox + 12 };
        let sec_limit = if rtl { px + pw + 8 } else { px - 8 };
        let mut add_sec_btn = |lbl: &str, target: HitTarget| {
            let w = self.text.measure_width(lbl, 11.5, false, rtl).ceil() as i32 + 16;
            let bx = if rtl { sec_x - w } else { sec_x };
            if (rtl && bx < sec_limit) || (!rtl && bx + w > sec_limit) {
                return;
            }
            let bg = if self.hovered_target.as_ref() == Some(&target) { p.row_selected } else { p.surface };
            fill_rounded_rect(canvas, bx as f32, bar_y as f32, w as f32, 32.0, 7.0, bg, Some(p.hairline_strong));
            self.text.draw_elided(canvas, lbl, bx + 8, bar_y + 20, w - 16, 11.5, p.text_primary, false, rtl, false);
            self.hits.push((Rect { x: bx, y: bar_y, w, h: 32 }, target));
            sec_x = if rtl { bx - 6 } else { bx + w + 6 };
        };

        add_sec_btn(tr(if item.pinned { "tooltip_unpin" } else { "tooltip_pin" }, lang), HitTarget::PreviewPin(item.id));
        if item.kind == "text" {
            add_sec_btn(tr("btn_edit", lang), HitTarget::PreviewStartEdit(item.id));
        } else {
            add_sec_btn(tr("btn_save_image", lang), HitTarget::PreviewSaveImage(item.id));
        }
        if item.subtype == "url" {
            add_sec_btn(tr("tooltip_open_url", lang), HitTarget::PreviewOpenUrl(item.id));
        }
        if item.original_text.is_some() {
            add_sec_btn(tr("btn_copy_original", lang), HitTarget::PreviewCopyOriginal(item.id));
        } else if config.auto_paste {
            add_sec_btn(tr("btn_copy", lang), HitTarget::PreviewCopy(item.id));
        }
    }

    fn paint_confirm_overlay(&mut self, canvas: &mut Canvas<'_>, kind: &ConfirmKind, lang: &str, rtl: bool, m: i32, cw: i32, ch: i32) {
        let p = self.palette;
        fill_rounded_rect(
            canvas,
            m as f32,
            m as f32,
            cw as f32,
            ch as f32,
            if self.compositing { CARD_RADIUS } else { 0.0 },
            Color::rgba(0, 0, 0, 165),
            None,
        );
        let dw = cw - 56;
        let dh = 176;
        let dx = m + 28;
        let dy = m + (ch - dh) / 2;
        fill_rounded_rect(canvas, dx as f32, dy as f32, dw as f32, dh as f32, 12.0, p.window_bg, Some(p.hairline_strong));

        let (t_key, b_key, ok_key) = match kind {
            ConfirmKind::ClearUnpinned => ("confirm_clear_title", "confirm_clear_body", "confirm_clear_btn"),
            ConfirmKind::ClearAll => ("confirm_clear_all_title", "confirm_clear_all_body", "confirm_clear_all_btn"),
            ConfirmKind::DiscardEdit => ("edit_discard_title", "edit_discard_body", "btn_discard"),
            ConfirmKind::Quit => ("confirm_quit_title", "confirm_quit_body", "confirm_quit_btn"),
        };
        let inner_w = dw - 36;
        self.text.draw_elided(canvas, tr(t_key, lang), dx + 18, dy + 32, inner_w, 15.0, p.text_primary, false, rtl, false);

        // Word-wrap confirmation body up to 3 lines so warning text is never truncated
        let body = tr(b_key, lang);
        let mut lines: Vec<String> = Vec::new();
        let mut cur = String::new();
        for word in body.split_whitespace() {
            let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if lines.len() < 2 && self.text.measure_width(&cand, 12.0, false, rtl).ceil() as i32 > inner_w && !cur.is_empty() {
                lines.push(cur);
                cur = word.to_string();
            } else {
                cur = cand;
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
        for (i, line) in lines.iter().take(3).enumerate() {
            self.text.draw_elided(canvas, line, dx + 18, dy + 58 + i as i32 * 18, inner_w, 12.0, p.text_muted, false, rtl, false);
        }

        let by = dy + dh - 48;
        let ok_lbl = tr(ok_key, lang);
        let cancel_lbl = tr("btn_cancel", lang);
        let ok_w = self.text.measure_width(ok_lbl, 12.5, false, rtl).ceil() as i32 + 24;
        let ca_w = self.text.measure_width(cancel_lbl, 12.5, false, rtl).ceil() as i32 + 24;
        let (ok_x, ca_x) = if rtl {
            (dx + 16, dx + 16 + ok_w + 8)
        } else {
            (dx + dw - 16 - ok_w, dx + dw - 16 - ok_w - 8 - ca_w)
        };
        let ca_bg = if self.hovered_target == Some(HitTarget::ConfirmCancel) { p.row_selected } else { p.surface };
        fill_rounded_rect(canvas, ca_x as f32, by as f32, ca_w as f32, 32.0, 7.0, ca_bg, Some(p.hairline_strong));
        self.text.draw_elided(canvas, cancel_lbl, ca_x + 12, by + 20, ca_w - 24, 12.5, p.text_primary, false, rtl, false);
        self.hits.push((Rect { x: ca_x, y: by, w: ca_w, h: 32 }, HitTarget::ConfirmCancel));

        let ok_bg = if self.hovered_target == Some(HitTarget::ConfirmAccept) {
            Color::rgb(p.danger.r.saturating_add(16), p.danger.g.saturating_add(12), p.danger.b.saturating_add(12))
        } else {
            p.danger
        };
        fill_rounded_rect(canvas, ok_x as f32, by as f32, ok_w as f32, 32.0, 7.0, ok_bg, None);
        self.text.draw_elided(canvas, ok_lbl, ok_x + 12, by + 20, ok_w - 24, 12.5, Color::rgb(255, 255, 255), false, rtl, false);
        self.hits.push((Rect { x: ok_x, y: by, w: ok_w, h: 32 }, HitTarget::ConfirmAccept));
    }
}

fn has_arabic_char(s: &str) -> bool {
    s.chars().any(|c| matches!(c as u32, 0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF))
}

fn starts_with_latin(s: &str) -> bool {
    s.chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(|c| c.is_ascii_alphabetic())
}
