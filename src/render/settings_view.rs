//! Native Zero-GPU Settings View (General · Shortcuts · Privacy & Storage · About).
//!
//! Renders cleanly inside the floating ClipDeck card (Graphite Dark & Paper Light,
//! Arabic RTL & English LTR) with custom coral toggle switches, interactive shortcut recorder,
//! live storage & tracker statistics, hover feedback, and the embedded SVG brand mark.

use crate::config::{format_shortcut_display, AppConfig};
use crate::i18n::{format_bytes, language_label, tr, SUPPORTED_LANGUAGES};
use crate::render::icons::IconCache;
use crate::render::popup_view::{HitTarget, Rect, CARD_RADIUS};
use crate::render::sdf::fill_rounded_rect;
use crate::render::text::TextEngine;
use crate::render::{Canvas, Color, Palette};
use crate::storage::StorageStats;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General = 0,
    Shortcuts = 1,
    Privacy = 2,
    About = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutField {
    GlobalToggle,
    GlobalPause,
    PinItem,
    PreviewItem,
    DeleteItem,
    ClearUnpinned,
    OpenSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsDropdown {
    Language,
    Theme,
    Position,
}

pub fn dropdown_options(kind: SettingsDropdown, lang: &str) -> Vec<(&'static str, &'static str)> {
    match kind {
        SettingsDropdown::Language => SUPPORTED_LANGUAGES.to_vec(),
        SettingsDropdown::Theme => vec![
            ("system", tr("theme_system", lang)),
            ("dark", tr("theme_dark", lang)),
            ("light", tr("theme_light", lang)),
        ],
        SettingsDropdown::Position => vec![
            ("cursor", tr("pos_cursor", lang)),
            ("center", tr("pos_center", lang)),
            ("top_center", tr("pos_top_center", lang)),
        ],
    }
}

#[derive(Debug, Clone)]
pub struct SettingsState {
    pub open: bool,
    pub tab: SettingsTab,
    pub draft: AppConfig,
    pub recording_shortcut: Option<ShortcutField>,
    pub open_dropdown: Option<SettingsDropdown>,
    pub dropdown_index: usize,
    pub stats: StorageStats,
}

impl SettingsState {
    pub fn new(cfg: &AppConfig) -> Self {
        Self {
            open: false,
            tab: SettingsTab::General,
            draft: cfg.clone(),
            recording_shortcut: None,
            open_dropdown: None,
            dropdown_index: 0,
            stats: StorageStats::default(),
        }
    }

    pub fn open_with(&mut self, cfg: &AppConfig, stats: StorageStats) {
        self.draft = cfg.clone();
        self.stats = stats;
        self.recording_shortcut = None;
        self.open_dropdown = None;
        self.dropdown_index = 0;
        self.open = true;
    }

    pub fn current_dropdown_value(&self, kind: SettingsDropdown) -> &str {
        match kind {
            SettingsDropdown::Language => self.draft.language.as_str(),
            SettingsDropdown::Theme => self.draft.theme.as_str(),
            SettingsDropdown::Position => self.draft.popup_position.as_str(),
        }
    }

    pub fn get_shortcut(&self, f: ShortcutField) -> &str {
        let sc = &self.draft.shortcuts;
        match f {
            ShortcutField::GlobalToggle => &sc.global_toggle,
            ShortcutField::GlobalPause => &sc.global_pause,
            ShortcutField::PinItem => &sc.pin_item,
            ShortcutField::PreviewItem => &sc.preview_item,
            ShortcutField::DeleteItem => &sc.delete_item,
            ShortcutField::ClearUnpinned => &sc.clear_unpinned,
            ShortcutField::OpenSettings => &sc.open_settings,
        }
    }

    pub fn set_shortcut(&mut self, f: ShortcutField, val: String) {
        let sc = &mut self.draft.shortcuts;
        match f {
            ShortcutField::GlobalToggle => sc.global_toggle = val,
            ShortcutField::GlobalPause => sc.global_pause = val,
            ShortcutField::PinItem => sc.pin_item = val,
            ShortcutField::PreviewItem => sc.preview_item = val,
            ShortcutField::DeleteItem => sc.delete_item = val,
            ShortcutField::ClearUnpinned => sc.clear_unpinned = val,
            ShortcutField::OpenSettings => sc.open_settings = val,
        }
    }
}

fn draw_toggle(canvas: &mut Canvas<'_>, x: i32, y: i32, checked: bool, enabled: bool, p: &Palette, rtl: bool) {
    let w = 36.0f32;
    let h = 20.0f32;
    let track = if !enabled {
        if p.is_dark { Color::rgba(255, 255, 255, 18) } else { Color::rgb(0xE2, 0xDF, 0xD9) }
    } else if checked {
        p.accent
    } else if p.is_dark {
        Color::rgba(255, 255, 255, 42)
    } else {
        Color::rgb(0xD6, 0xD2, 0xCB)
    };
    fill_rounded_rect(canvas, x as f32, y as f32, w, h, h * 0.5, track, None);
    let knob_d = 16.0f32;
    let travel = w - knob_d - 4.0;
    let kx = x as f32 + 2.0 + if checked ^ rtl { travel } else { 0.0 };
    let knob_col = if enabled { Color::rgb(255, 255, 255) } else { Color::rgba(255, 255, 255, 130) };
    fill_rounded_rect(canvas, kx, y as f32 + 2.0, knob_d, knob_d, knob_d * 0.5, knob_col, None);
}

#[allow(clippy::too_many_arguments)]
pub fn paint_settings_overlay(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    icons: &mut IconCache,
    hits: &mut Vec<(Rect, HitTarget)>,
    state: &SettingsState,
    hovered: Option<&HitTarget>,
    palette: &Palette,
    compositing: bool,
    session_label: &str,
    refresh_hz: f64,
    m: i32,
    cw: i32,
    ch: i32,
) {
    let p = palette;
    let lang = state.draft.language.as_str();
    let rtl = lang == "ar";
    let card_bg = if p.is_dark { p.surface } else { p.surface_raised };

    // Full card surface inside the rounded card frame
    fill_rounded_rect(
        canvas,
        m as f32,
        m as f32,
        cw as f32,
        ch as f32,
        if compositing { CARD_RADIUS } else { 0.0 },
        p.window_bg,
        Some(p.window_border),
    );

    // Header: Brand icon + Settings title + Close button
    let close_x = if rtl { m + 12 } else { m + cw - 40 };
    if hovered == Some(&HitTarget::SettingsCancel) {
        fill_rounded_rect(canvas, close_x as f32, (m + 12) as f32, 28.0, 28.0, 7.0, p.row_hover, None);
    }
    icons.draw_icon(canvas, "close", p.text_secondary, 16, close_x + 6, m + 18);
    hits.push((Rect { x: close_x, y: m + 12, w: 28, h: 28 }, HitTarget::SettingsCancel));

    let logo_x = if rtl { m + cw - 36 } else { m + 14 };
    icons.draw_brand_logo(canvas, 22, logo_x, m + 15);
    let title_x = if rtl { m + 46 } else { m + 44 };
    text.draw_elided(canvas, tr("settings_title", lang), title_x, m + 31, cw - 90, 15.0, p.text_primary, false, rtl, false);

    // 4 Navigation Tabs (proportional widths so every label fits with zero ellipsis!)
    let tab_y = m + 48;
    let tabs = [
        (SettingsTab::General, "nav_general", "sliders"),
        (SettingsTab::Shortcuts, "nav_shortcuts", "keyboard"),
        (SettingsTab::Privacy, "nav_privacy", "shield"),
        (SettingsTab::About, "nav_about", "info"),
    ];
    let tab_gap = 4;
    let total_w = cw - 24;
    let mut tab_widths = [0i32; 4];
    let mut sum_w = 0i32;
    for (i, (_, lbl_key, _)) in tabs.iter().enumerate() {
        let lw = text.measure_width(tr(lbl_key, lang), 11.5, false, rtl).ceil() as i32;
        tab_widths[i] = lw + 28;
        sum_w += tab_widths[i];
    }
    let avail = total_w - tab_gap * 3;
    if sum_w < avail {
        let extra = (avail - sum_w) / 4;
        for w in &mut tab_widths {
            *w += extra;
        }
        tab_widths[2] += avail - tab_widths.iter().sum::<i32>();
    }
    let mut cur_x = if rtl { m + cw - 12 } else { m + 12 };
    for (i, (tab_id, lbl_key, ic_name)) in tabs.into_iter().enumerate() {
        let tw = tab_widths[i];
        let tx = if rtl {
            cur_x -= tw;
            let x = cur_x;
            cur_x -= tab_gap;
            x
        } else {
            let x = cur_x;
            cur_x += tw + tab_gap;
            x
        };
        let active = state.tab == tab_id;
        let is_hov = hovered == Some(&HitTarget::SettingsSelectTab(tab_id));
        if active || is_hov {
            fill_rounded_rect(
                canvas,
                tx as f32,
                tab_y as f32,
                tw as f32,
                28.0,
                7.0,
                if active { p.row_selected } else { p.row_hover },
                None,
            );
        }
        let lbl = tr(lbl_key, lang);
        let ic_col = if active { p.accent } else if is_hov { p.text_primary } else { p.text_muted };
        let ix = if rtl { tx + tw - 20 } else { tx + 7 };
        icons.draw_icon(canvas, ic_name, ic_col, 13, ix, tab_y + 7);
        let lx = if rtl { tx + 4 } else { tx + 24 };
        text.draw_elided(
            canvas,
            lbl,
            lx,
            tab_y + 18,
            tw - 28,
            11.5,
            if active || is_hov { p.text_primary } else { p.text_muted },
            false,
            rtl,
            false,
        );
        hits.push((Rect { x: tx, y: tab_y, w: tw, h: 28 }, HitTarget::SettingsSelectTab(tab_id)));
    }

    canvas.fill_rect(m + 1, tab_y + 36, cw - 2, 1, p.hairline);
    let body_y = tab_y + 44;
    let footer_y = m + ch - 48;
    let bx = m + 16;
    let bw = cw - 32;
    let mut open_dd_anchor: Option<(SettingsDropdown, i32, i32, i32)> = None;

    match state.tab {
        SettingsTab::General => {
            let mut y = body_y;
            let c = &state.draft;

            // Group 1: Appearance (Language, Theme, Position) — Dropdown select buttons
            text.draw_elided(canvas, tr("group_appearance", lang), bx + 4, y + 11, bw - 8, 11.5, p.text_muted, false, rtl, false);
            y += 17;
            let row_h1 = 36;
            let g1_h = 3 * row_h1;
            fill_rounded_rect(canvas, bx as f32, y as f32, bw as f32, g1_h as f32, 10.0, card_bg, Some(p.hairline));
            let appearance_rows = [
                (tr("label_language", lang), language_label(&c.language), SettingsDropdown::Language),
                (tr("label_theme", lang), tr(match c.theme.as_str() { "dark" => "theme_dark", "light" => "theme_light", _ => "theme_system" }, lang), SettingsDropdown::Theme),
                (tr("label_popup_position", lang), tr(match c.popup_position.as_str() { "center" => "pos_center", "top_center" => "pos_top_center", _ => "pos_cursor" }, lang), SettingsDropdown::Position),
            ];
            for (i, (label, value, dd_kind)) in appearance_rows.into_iter().enumerate() {
                let ry = y + i as i32 * row_h1;
                if i > 0 {
                    canvas.fill_rect(bx + 1, ry, bw - 2, 1, p.hairline);
                }
                let target = HitTarget::SettingsToggleDropdown(dd_kind);
                let is_open = state.open_dropdown == Some(dd_kind);
                let is_hov = hovered == Some(&target);
                let pill_w = 148;
                let pill_x = if rtl { bx + 12 } else { bx + bw - pill_w - 12 };
                let pill_bg = if is_open || is_hov { p.row_selected } else { p.window_bg };
                let pill_brd = if is_open { p.accent } else { p.hairline_strong };
                fill_rounded_rect(canvas, pill_x as f32, (ry + 5) as f32, pill_w as f32, 26.0, 6.0, pill_bg, Some(pill_brd));
                let chev_x = if rtl { pill_x + 7 } else { pill_x + pill_w - 20 };
                let chev_col = if is_open { p.accent } else { p.text_muted };
                icons.draw_icon(canvas, "chevron_down", chev_col, 13, chev_x, ry + 11);
                let val_x = if rtl { pill_x + 24 } else { pill_x + 10 };
                text.draw_elided(canvas, value, val_x, ry + 22, pill_w - 34, 12.0, p.text_primary, false, rtl, false);
                let lx = if rtl { pill_x + pill_w + 12 } else { bx + 14 };
                text.draw_elided(canvas, label, lx, ry + 22, bw - pill_w - 38, 12.5, p.text_primary, false, rtl, false);
                hits.push((Rect { x: bx, y: ry, w: bw, h: row_h1 }, target));
                if is_open {
                    open_dd_anchor = Some((dd_kind, pill_x, ry + 33, pill_w));
                }
            }
            y += g1_h + 11;

            // Group 2: Behavior toggles (Auto-paste, Autostart, Confirm clear)
            text.draw_elided(canvas, tr("group_behavior", lang), bx + 4, y + 11, bw - 8, 11.5, p.text_muted, false, rtl, false);
            y += 17;
            let row_h2 = 35;
            let g2_h = 3 * row_h2;
            fill_rounded_rect(canvas, bx as f32, y as f32, bw as f32, g2_h as f32, 10.0, card_bg, Some(p.hairline));
            let toggles = [
                (tr("label_auto_paste", lang), c.auto_paste, HitTarget::SettingsToggleAutoPaste),
                (tr("label_autostart", lang), c.autostart, HitTarget::SettingsToggleAutostart),
                (tr("label_confirm_clear", lang), c.confirm_clear, HitTarget::SettingsToggleConfirmClear),
            ];
            for (i, (label, on, target)) in toggles.into_iter().enumerate() {
                let ry = y + i as i32 * row_h2;
                if i > 0 {
                    canvas.fill_rect(bx + 1, ry, bw - 2, 1, p.hairline);
                }
                if hovered == Some(&target) {
                    fill_rounded_rect(canvas, (bx + 2) as f32, (ry + 1) as f32, (bw - 4) as f32, (row_h2 - 2) as f32, 6.0, p.row_hover, None);
                }
                let tx = if rtl { bx + 14 } else { bx + bw - 50 };
                draw_toggle(canvas, tx, ry + 8, on, true, p, rtl);
                let lx = if rtl { tx + 48 } else { bx + 14 };
                text.draw_elided(canvas, label, lx, ry + 22, bw - 74, 12.5, p.text_primary, false, rtl, false);
                hits.push((Rect { x: bx, y: ry, w: bw, h: row_h2 }, target));
            }
            y += g2_h + 11;

            // Group 3: History limits (Max items, Save images, Max image size MB)
            text.draw_elided(canvas, tr("group_history", lang), bx + 4, y + 11, bw - 8, 11.5, p.text_muted, false, rtl, false);
            y += 17;
            let row_h3 = 36;
            let g3_h = 3 * row_h3;
            fill_rounded_rect(canvas, bx as f32, y as f32, bw as f32, g3_h as f32, 10.0, card_bg, Some(p.hairline));

            // Row 3.1: Max history items stepper
            let step_x = if rtl { bx + 12 } else { bx + bw - 120 };
            let m_bg = if hovered == Some(&HitTarget::SettingsStepMaxItems(-50)) { p.row_selected } else { p.window_bg };
            fill_rounded_rect(canvas, step_x as f32, (y + 5) as f32, 26.0, 26.0, 6.0, m_bg, Some(p.hairline_strong));
            text.draw_elided(canvas, "-", step_x + 9, y + 22, 14, 14.0, p.text_primary, true, false, true);
            hits.push((Rect { x: step_x, y: y + 5, w: 26, h: 26 }, HitTarget::SettingsStepMaxItems(-50)));

            let val_s = format!("{}", c.max_history_items);
            let vw = text.measure_width(&val_s, 12.5, true, false).ceil() as i32;
            text.draw_elided(canvas, &val_s, step_x + 26 + ((56 - vw) / 2).max(2), y + 22, 52, 12.5, p.text_primary, true, false, true);

            let p_bg = if hovered == Some(&HitTarget::SettingsStepMaxItems(50)) { p.row_selected } else { p.window_bg };
            fill_rounded_rect(canvas, (step_x + 82) as f32, (y + 5) as f32, 26.0, 26.0, 6.0, p_bg, Some(p.hairline_strong));
            text.draw_elided(canvas, "+", step_x + 90, y + 22, 14, 14.0, p.text_primary, true, false, true);
            hits.push((Rect { x: step_x + 82, y: y + 5, w: 26, h: 26 }, HitTarget::SettingsStepMaxItems(50)));

            let lx = if rtl { step_x + 120 } else { bx + 14 };
            text.draw_elided(canvas, tr("label_max_items", lang), lx, y + 22, bw - 140, 12.5, p.text_primary, false, rtl, false);

            // Row 3.2: Save images toggle
            let ry2 = y + row_h3;
            canvas.fill_rect(bx + 1, ry2, bw - 2, 1, p.hairline);
            if hovered == Some(&HitTarget::SettingsToggleSaveImages) {
                fill_rounded_rect(canvas, (bx + 2) as f32, (ry2 + 1) as f32, (bw - 4) as f32, (row_h3 - 2) as f32, 6.0, p.row_hover, None);
            }
            let tx2 = if rtl { bx + 14 } else { bx + bw - 50 };
            draw_toggle(canvas, tx2, ry2 + 8, c.save_images, true, p, rtl);
            let lx2 = if rtl { tx2 + 48 } else { bx + 14 };
            text.draw_elided(canvas, tr("label_save_images", lang), lx2, ry2 + 22, bw - 74, 12.5, p.text_primary, false, rtl, false);
            hits.push((Rect { x: bx, y: ry2, w: bw, h: row_h3 }, HitTarget::SettingsToggleSaveImages));

            // Row 3.3: Max image size (MB) stepper — dimmed & inert when save_images is off
            let ry3 = y + 2 * row_h3;
            canvas.fill_rect(bx + 1, ry3, bw - 2, 1, p.hairline);
            let img_on = c.save_images;
            let fg3 = if img_on { p.text_primary } else { p.text_faint };
            let mb_m_bg = if img_on && hovered == Some(&HitTarget::SettingsStepMaxImageMb(-5)) { p.row_selected } else { p.window_bg };
            fill_rounded_rect(canvas, step_x as f32, (ry3 + 5) as f32, 26.0, 26.0, 6.0, mb_m_bg, Some(p.hairline_strong));
            text.draw_elided(canvas, "-", step_x + 9, ry3 + 22, 14, 14.0, fg3, true, false, true);
            if img_on {
                hits.push((Rect { x: step_x, y: ry3 + 5, w: 26, h: 26 }, HitTarget::SettingsStepMaxImageMb(-5)));
            }

            let mb_s = format!("{} {}", c.max_image_mb, tr("unit_mb", lang));
            let mw = text.measure_width(&mb_s, 12.0, false, rtl).ceil() as i32;
            text.draw_elided(canvas, &mb_s, step_x + 26 + ((56 - mw) / 2).max(2), ry3 + 22, 54, 12.0, fg3, false, false, false);

            let mb_p_bg = if img_on && hovered == Some(&HitTarget::SettingsStepMaxImageMb(5)) { p.row_selected } else { p.window_bg };
            fill_rounded_rect(canvas, (step_x + 82) as f32, (ry3 + 5) as f32, 26.0, 26.0, 6.0, mb_p_bg, Some(p.hairline_strong));
            text.draw_elided(canvas, "+", step_x + 90, ry3 + 22, 14, 14.0, fg3, true, false, true);
            if img_on {
                hits.push((Rect { x: step_x + 82, y: ry3 + 5, w: 26, h: 26 }, HitTarget::SettingsStepMaxImageMb(5)));
            }
            text.draw_elided(canvas, tr("label_max_image_mb", lang), lx, ry3 + 22, bw - 140, 12.5, fg3, false, rtl, false);
        }

        SettingsTab::Shortcuts => {
            let mut y = body_y;
            let is_wayland = session_label.starts_with("WAYLAND");
            text.draw_elided(canvas, tr("page_shortcuts_sub", lang), bx + 4, y + 12, bw - 8, 11.5, p.text_muted, false, rtl, false);
            y += 20;

            if is_wayland {
                fill_rounded_rect(canvas, bx as f32, y as f32, bw as f32, 32.0, 8.0, p.accent_soft, None);
                text.draw_elided(canvas, tr("shortcuts_wayland_note", lang), bx + 10, y + 20, bw - 20, 11.0, p.text_primary, false, rtl, false);
                y += 38;
            }

            let rows = [
                (ShortcutField::GlobalToggle, "sc_global_toggle"),
                (ShortcutField::GlobalPause, "sc_global_pause"),
                (ShortcutField::PinItem, "sc_pin_item"),
                (ShortcutField::PreviewItem, "sc_preview_item"),
                (ShortcutField::DeleteItem, "sc_delete_item"),
                (ShortcutField::ClearUnpinned, "sc_clear_unpinned"),
                (ShortcutField::OpenSettings, "sc_open_settings"),
            ];
            let row_h = if is_wayland { 36 } else { 40 };
            let gh = rows.len() as i32 * row_h;
            fill_rounded_rect(canvas, bx as f32, y as f32, bw as f32, gh as f32, 10.0, card_bg, Some(p.hairline));
            for (i, (field, lbl_key)) in rows.into_iter().enumerate() {
                let ry = y + i as i32 * row_h;
                if i > 0 {
                    canvas.fill_rect(bx + 1, ry, bw - 2, 1, p.hairline);
                }
                let recording = state.recording_shortcut == Some(field);
                let is_hov = hovered == Some(&HitTarget::SettingsRecordShortcut(field));
                let rec_w = 136;
                let rec_x = if rtl { bx + 12 } else { bx + bw - rec_w - 12 };
                let border = if recording { p.accent } else { p.hairline_strong };
                let bg = if recording {
                    p.accent_soft
                } else if is_hov {
                    p.row_selected
                } else {
                    p.window_bg
                };
                let py = ry + (row_h - 26) / 2;
                fill_rounded_rect(canvas, rec_x as f32, py as f32, rec_w as f32, 26.0, 6.0, bg, Some(border));
                let cur = state.get_shortcut(field);
                let pill_txt = if recording {
                    tr("recorder_press_keys", lang).to_string()
                } else if cur.is_empty() {
                    tr("recorder_empty", lang).to_string()
                } else {
                    format_shortcut_display(cur).replace('+', " + ")
                };
                text.draw_elided(
                    canvas,
                    &pill_txt,
                    rec_x + 8,
                    py + 17,
                    rec_w - 16,
                    11.5,
                    if recording { p.accent } else { p.text_primary },
                    !recording && !cur.is_empty(),
                    false,
                    !recording && !cur.is_empty(),
                );
                let lx = if rtl { rec_x + rec_w + 12 } else { bx + 14 };
                text.draw_elided(canvas, tr(lbl_key, lang), lx, py + 17, bw - rec_w - 36, 12.5, p.text_primary, false, rtl, false);
                hits.push((Rect { x: rec_x, y: ry + 2, w: rec_w, h: row_h - 4 }, HitTarget::SettingsRecordShortcut(field)));
            }
            y += gh + 12;
            let rst_lbl = tr("btn_reset_shortcuts", lang);
            let rw = text.measure_width(rst_lbl, 12.0, false, rtl).ceil() as i32 + 24;
            let rx = if rtl { bx + bw - rw } else { bx };
            let rst_bg = if hovered == Some(&HitTarget::SettingsResetShortcuts) { p.row_selected } else { p.surface };
            fill_rounded_rect(canvas, rx as f32, y as f32, rw as f32, 30.0, 7.0, rst_bg, Some(p.hairline_strong));
            text.draw_elided(canvas, rst_lbl, rx + 12, y + 19, rw - 24, 12.0, p.text_primary, false, rtl, false);
            hits.push((Rect { x: rx, y, w: rw, h: 30 }, HitTarget::SettingsResetShortcuts));
        }

        SettingsTab::Privacy => {
            let mut y = body_y;
            let s = &state.stats;

            // 4-column overview stat box
            text.draw_elided(canvas, tr("group_overview", lang), bx + 4, y + 12, bw - 8, 11.5, p.text_muted, false, rtl, false);
            y += 18;
            fill_rounded_rect(canvas, bx as f32, y as f32, bw as f32, 64.0, 10.0, card_bg, Some(p.hairline));
            let stat_cols = [
                (format!("{}", s.total_items), tr("stat_total", lang)),
                (format!("{}", s.pinned_items), tr("stat_pinned", lang)),
                (format!("{}", s.image_items), tr("stat_images", lang)),
                (format_bytes(s.disk_bytes, lang), tr("stat_disk", lang)),
            ];
            let col_w = bw / 4;
            for (i, (num, cap)) in stat_cols.into_iter().enumerate() {
                let cx = bx + (if rtl { 3 - i } else { i }) as i32 * col_w;
                if i > 0 {
                    canvas.fill_rect(bx + i as i32 * col_w, y + 8, 1, 48, p.hairline);
                }
                text.draw_elided(canvas, &num, cx + 10, y + 30, col_w - 20, 16.0, p.text_primary, false, rtl, true);
                text.draw_elided(canvas, cap, cx + 10, y + 50, col_w - 20, 11.0, p.text_muted, false, rtl, false);
            }
            y += 74;

            // Password manager privacy shield banner (2-line wrapped so zero text is truncated)
            fill_rounded_rect(canvas, bx as f32, y as f32, bw as f32, 52.0, 10.0, card_bg, Some(p.hairline));
            let lx = if rtl { bx + bw - 30 } else { bx + 12 };
            icons.draw_icon(canvas, "lock", p.accent, 16, lx, y + 18);
            let tx = if rtl { bx + 12 } else { bx + 36 };
            let note_w = bw - 48;
            let full_note = tr("privacy_secret_note", lang);
            let mut l1 = String::new();
            let mut l2 = String::new();
            for word in full_note.split_whitespace() {
                if l2.is_empty() {
                    let cand = if l1.is_empty() { word.to_string() } else { format!("{l1} {word}") };
                    if text.measure_width(&cand, 11.5, false, rtl).ceil() as i32 <= note_w {
                        l1 = cand;
                        continue;
                    }
                }
                if !l2.is_empty() {
                    l2.push(' ');
                }
                l2.push_str(word);
            }
            if l2.is_empty() {
                text.draw_elided(canvas, &l1, tx, y + 30, note_w, 11.5, p.text_muted, false, rtl, false);
            } else {
                text.draw_elided(canvas, &l1, tx, y + 21, note_w, 11.5, p.text_muted, false, rtl, false);
                text.draw_elided(canvas, &l2, tx, y + 39, note_w, 11.5, p.text_muted, false, rtl, false);
            }
            y += 60;

            // Link cleaning toggles + lifetime trackers counter
            text.draw_elided(canvas, tr("group_links", lang), bx + 4, y + 12, bw - 8, 11.5, p.text_muted, false, rtl, false);
            y += 18;
            fill_rounded_rect(canvas, bx as f32, y as f32, bw as f32, 114.0, 10.0, card_bg, Some(p.hairline));
            let clean_on = state.draft.clean_links;
            let link_toggles = [
                (tr("label_clean_links", lang), state.draft.clean_links, true, HitTarget::SettingsToggleCleanLinks),
                (tr("label_clean_clipboard", lang), state.draft.clean_clipboard, clean_on, HitTarget::SettingsToggleCleanClipboard),
            ];
            for (i, (lbl, on, enabled, target)) in link_toggles.into_iter().enumerate() {
                let ry = y + i as i32 * 38;
                if i > 0 {
                    canvas.fill_rect(bx + 1, ry, bw - 2, 1, p.hairline);
                }
                if enabled && hovered == Some(&target) {
                    fill_rounded_rect(canvas, (bx + 2) as f32, (ry + 1) as f32, (bw - 4) as f32, 36.0, 6.0, p.row_hover, None);
                }
                let tx = if rtl { bx + 14 } else { bx + bw - 50 };
                draw_toggle(canvas, tx, ry + 9, on && enabled, enabled, p, rtl);
                let lbx = if rtl { tx + 48 } else { bx + 14 };
                text.draw_elided(
                    canvas,
                    lbl,
                    lbx,
                    ry + 23,
                    bw - 74,
                    12.5,
                    if enabled { p.text_primary } else { p.text_faint },
                    false,
                    rtl,
                    false,
                );
                if enabled {
                    hits.push((Rect { x: bx, y: ry, w: bw, h: 38 }, target));
                }
            }
            let ry_tr = y + 76;
            canvas.fill_rect(bx + 1, ry_tr, bw - 2, 1, p.hairline);
            let tr_val = format!("{}", s.trackers_removed_total);
            let vx = if rtl { bx + 16 } else { bx + bw - 76 };
            text.draw_elided(canvas, &tr_val, vx, ry_tr + 24, 60, 14.0, p.accent, true, !rtl, true);
            let lbx = if rtl { bx + 84 } else { bx + 14 };
            text.draw_elided(canvas, tr("label_trackers_total", lang), lbx, ry_tr + 24, bw - 98, 12.5, p.text_primary, false, rtl, false);
            y += 120;

            // Data actions (Open folder | Clear unpinned | Erase all)
            let btn_w = (bw - 16) / 3;
            let data_btns = [
                (tr("btn_open_folder", lang), p.surface, p.text_primary, p.hairline_strong, HitTarget::SettingsOpenDataFolder),
                (tr("btn_clear_unpinned_now", lang), p.surface, p.text_primary, p.hairline_strong, HitTarget::SettingsRequestClearUnpinned),
                (tr("btn_clear_all", lang), p.danger_soft, p.danger, p.danger, HitTarget::SettingsRequestClearAll),
            ];
            for (i, (lbl, bg, fg, brd, target)) in data_btns.into_iter().enumerate() {
                let slot = if rtl { 2 - i } else { i };
                let x = bx + slot as i32 * (btn_w + 8);
                let is_hov = hovered == Some(&target);
                let draw_bg = if is_hov {
                    if matches!(target, HitTarget::SettingsRequestClearAll) {
                        p.danger
                    } else {
                        p.row_selected
                    }
                } else {
                    bg
                };
                let draw_fg = if is_hov && matches!(target, HitTarget::SettingsRequestClearAll) {
                    Color::rgb(255, 255, 255)
                } else {
                    fg
                };
                fill_rounded_rect(canvas, x as f32, y as f32, btn_w as f32, 34.0, 7.0, draw_bg, Some(brd));
                let lw = text.measure_width(lbl, 11.5, false, rtl).ceil() as i32;
                text.draw_elided(canvas, lbl, x + ((btn_w - lw) / 2).max(4), y + 21, btn_w - 8, 11.5, draw_fg, false, false, false);
                hits.push((Rect { x, y, w: btn_w, h: 34 }, target));
            }
        }

        SettingsTab::About => {
            let cy = body_y + 34;
            icons.draw_brand_logo(canvas, 72, m + (cw - 72) / 2, cy);
            let lines = [
                ("ClipDeck", 20.0, p.text_primary, false),
                (&format!("v{} · Rust Feather Engine", env!("CARGO_PKG_VERSION")), 12.5, p.accent, true),
                (tr("app_tagline", lang), 12.5, p.text_secondary, false),
                (&format!("{}: {session_label} · {:.1} Hz", tr("about_session", lang), refresh_hz), 11.5, p.text_muted, false),
                ("AVX2 Analytic SDF · Critically-Damped Springs · Zero GPU", 11.0, p.text_muted, true),
                (tr("about_license", lang), 11.5, p.text_faint, false),
            ];
            let mut ly = cy + 98;
            for (txt, sz, col, mono) in lines {
                let tw = text.measure_width(txt, sz, mono, false).ceil() as i32;
                text.draw_elided(canvas, txt, m + ((cw - tw) / 2).max(16), ly, cw - 32, sz, col, mono, false, mono);
                ly += (sz as i32) + 12;
            }
        }
    }

    // Bottom Save / Cancel footer
    canvas.fill_rect(m + 1, footer_y - 1, cw - 2, 1, p.hairline);
    let save_lbl = tr("btn_save", lang);
    let cancel_lbl = tr("btn_cancel", lang);
    let sw = text.measure_width(save_lbl, 12.5, false, rtl).ceil() as i32 + 28;
    let cw_btn = text.measure_width(cancel_lbl, 12.5, false, rtl).ceil() as i32 + 24;
    let sy = footer_y + 8;

    let (save_x, cancel_x) = if rtl {
        (m + 16, m + 16 + sw + 8)
    } else {
        (m + cw - 16 - sw, m + cw - 16 - sw - 8 - cw_btn)
    };
    let ca_bg = if hovered == Some(&HitTarget::SettingsCancel) { p.row_selected } else { p.surface };
    fill_rounded_rect(canvas, cancel_x as f32, sy as f32, cw_btn as f32, 32.0, 7.0, ca_bg, Some(p.hairline_strong));
    text.draw_elided(canvas, cancel_lbl, cancel_x + 12, sy + 20, cw_btn - 24, 12.5, p.text_primary, false, rtl, false);
    hits.push((Rect { x: cancel_x, y: sy, w: cw_btn, h: 32 }, HitTarget::SettingsCancel));

    let sv_bg = if hovered == Some(&HitTarget::SettingsSave) { p.accent_hover } else { p.accent };
    fill_rounded_rect(canvas, save_x as f32, sy as f32, sw as f32, 32.0, 7.0, sv_bg, None);
    text.draw_elided(canvas, save_lbl, save_x + 14, sy + 20, sw - 28, 12.5, p.accent_text, false, rtl, false);
    hits.push((Rect { x: save_x, y: sy, w: sw, h: 32 }, HitTarget::SettingsSave));

    // Floating Dropdown Popover (painted last so it renders & hit-tests above all Settings controls)
    if let Some((dd_kind, pill_x, anchor_y, pill_w)) = open_dd_anchor {
        let opts = dropdown_options(dd_kind, lang);
        let cur_val = state.current_dropdown_value(dd_kind);
        let item_h = 30;
        let pad_v = 4;
        let menu_w = (pill_w + 20).max(164);
        let menu_h = opts.len() as i32 * item_h + pad_v * 2;
        let menu_x = if rtl {
            pill_x.clamp(m + 12, m + cw - 12 - menu_w)
        } else {
            (pill_x + pill_w - menu_w).clamp(m + 12, m + cw - 12 - menu_w)
        };
        let menu_y = if anchor_y + menu_h <= footer_y - 4 {
            anchor_y
        } else {
            (anchor_y - 30 - menu_h).max(body_y)
        };

        let sh_col = if p.is_dark { Color::rgba(0, 0, 0, 110) } else { Color::rgba(0, 0, 0, 32) };
        fill_rounded_rect(canvas, (menu_x + 1) as f32, (menu_y + 3) as f32, menu_w as f32, menu_h as f32, 9.0, sh_col, None);
        let menu_bg = if p.is_dark { p.surface_raised } else { p.window_bg };
        fill_rounded_rect(canvas, menu_x as f32, menu_y as f32, menu_w as f32, menu_h as f32, 8.0, menu_bg, Some(p.hairline_strong));

        for (idx, (val_code, opt_label)) in opts.into_iter().enumerate() {
            let iy = menu_y + pad_v + idx as i32 * item_h;
            let opt_target = HitTarget::SettingsPickDropdown(dd_kind, val_code);
            let is_selected = cur_val == val_code;
            let is_hov = hovered == Some(&opt_target);
            let is_kb = hovered.is_none() && state.dropdown_index == idx;
            if is_hov || is_kb {
                fill_rounded_rect(
                    canvas,
                    (menu_x + 4) as f32,
                    (iy + 1) as f32,
                    (menu_w - 8) as f32,
                    (item_h - 2) as f32,
                    6.0,
                    p.row_selected,
                    None,
                );
            }
            let chk_x = if rtl { menu_x + 10 } else { menu_x + menu_w - 23 };
            if is_selected {
                icons.draw_icon(canvas, "check", p.accent, 13, chk_x, iy + 8);
            }
            let tx = if rtl { menu_x + 28 } else { menu_x + 12 };
            let fg = if is_selected { p.accent } else { p.text_primary };
            text.draw_elided(canvas, opt_label, tx, iy + 20, menu_w - 40, 12.0, fg, false, rtl, false);
            hits.push((Rect { x: menu_x + 2, y: iy, w: menu_w - 4, h: item_h }, opt_target));
        }
    }
}
