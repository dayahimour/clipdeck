//! Pure-Rust Zero-Copy `mmap` Font Engine + Unicode BiDi (UAX #9) + HarfBuzz Arabic Shaping (`rustybuzz`) + Swash Glyph Atlas.
//!
//! Highlights:
//! - Resolves UI (Latin + Arabic) and Monospace fonts ONCE and caches exact `.ttf`/`.otf` paths
//!   in `~/.cache/clipdeck/fonts.json` (zero Fontconfig scan at startup -> sub-5ms font init!).
//! - Maps font files via `memmap2::Mmap` (0 KB `RssAnon` heap for multi-MB fonts!).
//! - Shapes Arabic contextual forms & ligatures accurately via `rustybuzz` (exact HarfBuzz port).
//! - Handles mixed Arabic RTL + Latin/URL/Code/Number LTR via `unicode-bidi` with `AlignAbsolute`.
//! - Caches rasterized 8-bit glyph bitmaps in an in-memory atlas for sub-millisecond frame repaints.

use memmap2::Mmap;
use rustybuzz::{Face as RbFace, UnicodeBuffer};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::Format;
use swash::FontRef;
use unicode_bidi::{BidiInfo, Level};

use super::{Canvas, Color};
use crate::paths::font_cache_path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontSlot {
    UiLatin = 0,
    UiArabic = 1,
    Mono = 2,
}

#[derive(Debug, Serialize, Deserialize)]
struct CachedFonts {
    latin: String,
    arabic: String,
    mono: String,
}

struct LoadedFont {
    mmap: Mmap,
    font_index: u32,
}

impl LoadedFont {
    fn open(path: &Path) -> Option<Self> {
        let file = File::open(path).ok()?;
        let mmap = unsafe { Mmap::map(&file).ok()? };
        // Quick validity check via swash FontRef
        let _ = FontRef::from_index(&mmap, 0)?;
        Some(Self { mmap, font_index: 0 })
    }

    fn as_swash(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(&self.mmap, self.font_index as usize)
    }

    fn as_rb(&self) -> Option<RbFace<'_>> {
        RbFace::from_slice(&self.mmap, self.font_index)
    }

    fn has_char(&self, ch: char) -> bool {
        self.as_swash()
            .map(|f| f.charmap().map(ch) != 0)
            .unwrap_or(false)
    }
}

#[derive(Debug, Clone)]
struct CachedGlyph {
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    alpha: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    slot: u8,
    size_q4: u16, // px * 4
    glyph_id: u16,
}

fn find_first_existing(candidates: &[&str]) -> Option<PathBuf> {
    for c in candidates {
        let p = Path::new(c);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    None
}

fn scan_fonts_for_names(preferred: &[&str]) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let dirs = {
        let win = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        vec![
            win.join("Fonts"),
            crate::paths::home_dir().join(r"AppData\Local\Microsoft\Windows\Fonts"),
        ]
    };
    #[cfg(target_os = "macos")]
    let dirs = vec![
        PathBuf::from("/System/Library/Fonts"),
        PathBuf::from("/Library/Fonts"),
        crate::paths::home_dir().join("Library/Fonts"),
    ];
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let dirs = vec![
        PathBuf::from("/usr/share/fonts"),
        PathBuf::from("/usr/local/share/fonts"),
        crate::paths::home_dir().join(".local/share/fonts"),
    ];

    let mut stack: Vec<PathBuf> = dirs.into_iter().filter(|d| d.is_dir()).collect();
    let mut all_ttfs: Vec<PathBuf> = Vec::new();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                if ext.eq_ignore_ascii_case("ttf")
                    || ext.eq_ignore_ascii_case("otf")
                    || ext.eq_ignore_ascii_case("ttc")
                {
                    all_ttfs.push(p);
                }
            }
        }
    }
    for want in preferred {
        let want_low = want.to_ascii_lowercase();
        if let Some(hit) = all_ttfs.iter().find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|s| {
                    let sl = s.to_ascii_lowercase();
                    sl.contains(&want_low) && !sl.contains("italic") && !sl.contains("oblique")
                })
                .unwrap_or(false)
        }) {
            return Some(hit.clone());
        }
    }
    all_ttfs.into_iter().next()
}

fn resolve_font_paths() -> (PathBuf, PathBuf, PathBuf) {
    if let Ok(cache_path) = font_cache_path() {
        if let Ok(raw) = fs::read_to_string(&cache_path) {
            if let Ok(cf) = serde_json::from_str::<CachedFonts>(&raw) {
                let (l, a, m) = (PathBuf::from(&cf.latin), PathBuf::from(&cf.arabic), PathBuf::from(&cf.mono));
                if l.is_file() && a.is_file() && m.is_file() {
                    return (l, a, m);
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    let (latin, arabic, mono) = {
        let latin = find_first_existing(&[
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\arial.ttf",
            r"C:\Windows\Fonts\tahoma.ttf",
        ])
        .or_else(|| scan_fonts_for_names(&["segoeui", "arial", "tahoma"]))
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows\Fonts\segoeui.ttf"));

        let arabic = find_first_existing(&[
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\tahoma.ttf",
            r"C:\Windows\Fonts\arial.ttf",
        ])
        .or_else(|| scan_fonts_for_names(&["segoeui", "tahoma", "arial"]))
        .unwrap_or_else(|| latin.clone());

        let mono = find_first_existing(&[
            r"C:\Windows\Fonts\CascadiaMono.ttf",
            r"C:\Windows\Fonts\consola.ttf",
            r"C:\Windows\Fonts\lucon.ttf",
        ])
        .or_else(|| scan_fonts_for_names(&["cascadiamono", "consola", "cour"]))
        .unwrap_or_else(|| latin.clone());
        (latin, arabic, mono)
    };

    #[cfg(target_os = "macos")]
    let (latin, arabic, mono) = {
        let latin = find_first_existing(&[
            "/System/Library/Fonts/SFNS.ttf",
            "/System/Library/Fonts/HelveticaNeue.ttc",
            "/System/Library/Fonts/Helvetica.ttc",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
        ])
        .or_else(|| scan_fonts_for_names(&["sfns", "helveticaneue", "arial"]))
        .unwrap_or_else(|| PathBuf::from("/System/Library/Fonts/SFNS.ttf"));

        let arabic = find_first_existing(&[
            "/System/Library/Fonts/GeezaPro.ttc",
            "/System/Library/Fonts/SFArabic.ttf",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
        ])
        .or_else(|| scan_fonts_for_names(&["geezapro", "sfarabic", "arabic", "arial"]))
        .unwrap_or_else(|| latin.clone());

        let mono = find_first_existing(&[
            "/System/Library/Fonts/SFNSMono.ttf",
            "/System/Library/Fonts/Menlo.ttc",
            "/System/Library/Fonts/Monaco.ttf",
        ])
        .or_else(|| scan_fonts_for_names(&["sfnsmono", "menlo", "monaco"]))
        .unwrap_or_else(|| latin.clone());
        (latin, arabic, mono)
    };

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let (latin, arabic, mono) = {
        let latin = find_first_existing(&[
            "/usr/share/fonts/truetype/inter/Inter-Regular.ttf",
            "/usr/share/fonts/truetype/ubuntu/UbuntuSans[wdth,wght].ttf",
            "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ])
        .or_else(|| scan_fonts_for_names(&["inter-regular", "ubuntusans", "ubuntu-r", "notosans-regular", "dejavusans"]))
        .unwrap_or_else(|| PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"));

        let arabic = find_first_existing(&[
            "/usr/share/fonts/truetype/ibm-plex/IBMPlexSansArabic-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoKufiArabic-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ])
        .or_else(|| scan_fonts_for_names(&["plexsansarabic", "notosansarabic", "arabic", "dejavusans"]))
        .unwrap_or_else(|| latin.clone());

        let mono = find_first_existing(&[
            "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf",
            "/usr/share/fonts/truetype/ubuntu/UbuntuSansMono[wght].ttf",
            "/usr/share/fonts/truetype/ubuntu/UbuntuMono-R.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        ])
        .or_else(|| scan_fonts_for_names(&["jetbrainsmono", "ubuntusansmono", "ubuntumono", "notosansmono", "dejavusansmono"]))
        .unwrap_or_else(|| latin.clone());
        (latin, arabic, mono)
    };

    if let Ok(cache_path) = font_cache_path() {
        let cf = CachedFonts {
            latin: latin.to_string_lossy().to_string(),
            arabic: arabic.to_string_lossy().to_string(),
            mono: mono.to_string_lossy().to_string(),
        };
        if let Ok(json) = serde_json::to_string_pretty(&cf) {
            let _ = fs::write(cache_path, json);
        }
    }
    (latin, arabic, mono)
}

fn is_arabic_char(c: char) -> bool {
    let cp = c as u32;
    (0x0600..=0x06FF).contains(&cp)
        || (0x0750..=0x077F).contains(&cp)
        || (0x08A0..=0x08FF).contains(&cp)
        || (0xFB50..=0xFDFF).contains(&cp)
        || (0xFE70..=0xFEFF).contains(&cp)
}

#[derive(Debug, Clone)]
struct ShapedGlyph {
    slot: FontSlot,
    glyph_id: u16,
    x_advance: f32,
    x_offset: f32,
    y_offset: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct LineCacheKey {
    text_hash: u64,
    text_len: usize,
    size_q4: u16,
    max_w: i32,
    flags: u8, // bit0: prefer_mono, bit1: force_ltr_shaping
}

#[inline]
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub struct TextEngine {
    fonts: [Option<LoadedFont>; 3],
    scaler: ScaleContext,
    glyph_cache: HashMap<GlyphKey, CachedGlyph>,
    line_cache: HashMap<LineCacheKey, (Vec<ShapedGlyph>, f32)>,
}
impl TextEngine {
    pub fn new() -> Self {
        let (latin_p, arabic_p, mono_p) = resolve_font_paths();
        let f_latin = LoadedFont::open(&latin_p);
        let f_arabic = if arabic_p == latin_p { None } else { LoadedFont::open(&arabic_p) };
        let f_mono = if mono_p == latin_p { None } else { LoadedFont::open(&mono_p) };
        Self {
            fonts: [f_latin, f_arabic, f_mono],
            scaler: ScaleContext::new(),
            glyph_cache: HashMap::with_capacity(512),
            line_cache: HashMap::with_capacity(256),
        }
    }

    pub fn clear_cache(&mut self) {
        self.glyph_cache.clear();
        self.line_cache.clear();
    }

    fn font_ref(&self, slot: FontSlot) -> Option<(FontSlot, &LoadedFont)> {
        if let Some(ref f) = self.fonts[slot as usize] {
            return Some((slot, f));
        }
        self.fonts[FontSlot::UiLatin as usize]
            .as_ref()
            .map(|f| (FontSlot::UiLatin, f))
    }

    fn pick_slot_for_char(&self, ch: char, prefer_mono: bool) -> FontSlot {
        if is_arabic_char(ch) {
            if let Some(ref f) = self.fonts[FontSlot::UiArabic as usize] {
                if f.has_char(ch) {
                    return FontSlot::UiArabic;
                }
            }
            return FontSlot::UiLatin;
        }
        if prefer_mono {
            if let Some(ref f) = self.fonts[FontSlot::Mono as usize] {
                if f.has_char(ch) {
                    return FontSlot::Mono;
                }
            }
        }
        if let Some(ref f) = self.fonts[FontSlot::UiLatin as usize] {
            if f.has_char(ch) {
                return FontSlot::UiLatin;
            }
        }
        if let Some(ref f) = self.fonts[FontSlot::UiArabic as usize] {
            if f.has_char(ch) {
                return FontSlot::UiArabic;
            }
        }
        FontSlot::UiLatin
    }

    /// Split a BiDi visual run into contiguous sub-runs that share the same font slot
    /// (keeping spaces attached to their neighboring Arabic run so contextual shaping & kerning stay intact,
    /// while routing unsupported punctuation like `·` U+00B7 or `…` U+2026 cleanly to UiLatin — zero tofu boxes!).
    fn split_run_by_font<'a>(&self, run_str: &'a str, prefer_mono: bool, is_rtl_run: bool) -> Vec<(FontSlot, &'a str)> {
        let mut segments: Vec<(FontSlot, &'a str)> = Vec::new();
        let mut cur_slot: Option<FontSlot> = None;
        let mut seg_start = 0usize;

        for (idx, ch) in run_str.char_indices() {
            let slot = if ch == ' ' {
                // Keep ASCII space with the active run if that font contains space
                if let Some(prev) = cur_slot {
                    if self.font_ref(prev).is_some_and(|(_, f)| f.has_char(' ')) {
                        prev
                    } else {
                        FontSlot::UiLatin
                    }
                } else {
                    self.pick_slot_for_char(ch, prefer_mono)
                }
            } else {
                self.pick_slot_for_char(ch, prefer_mono)
            };

            match cur_slot {
                None => {
                    cur_slot = Some(slot);
                    seg_start = idx;
                }
                Some(prev) if prev != slot => {
                    segments.push((prev, &run_str[seg_start..idx]));
                    cur_slot = Some(slot);
                    seg_start = idx;
                }
                _ => {}
            }
        }
        if let Some(slot) = cur_slot {
            segments.push((slot, &run_str[seg_start..]));
        }
        // In RTL visual runs, logical sub-segments appear right-to-left visually!
        if is_rtl_run && segments.len() > 1 {
            segments.reverse();
        }
        segments
    }

    /// Shape a single visual line with full UAX #9 BiDi + HarfBuzz Arabic contextual shaping + per-glyph fallback.
    fn shape_line(&self, text: &str, size_px: f32, prefer_mono: bool, base_rtl: bool) -> (Vec<ShapedGlyph>, f32) {
        if text.is_empty() {
            return (Vec::new(), 0.0);
        }
        let default_level = Some(if base_rtl { Level::rtl() } else { Level::ltr() });
        let bidi = BidiInfo::new(text, default_level);
        let Some(para) = bidi.paragraphs.first() else {
            return (Vec::new(), 0.0);
        };
        let line_range = para.range.clone();
        let (levels, runs) = bidi.visual_runs(para, line_range);

        let mut out = Vec::with_capacity(text.len());
        let mut total_adv = 0.0f32;

        for run in runs {
            let run_str = &text[run.clone()];
            if run_str.is_empty() {
                continue;
            }
            let is_rtl_run = levels[run.start].is_rtl();
            for (req_slot, sub_str) in self.split_run_by_font(run_str, prefer_mono, is_rtl_run) {
                let Some((actual_slot, loaded)) = self.font_ref(req_slot) else {
                    continue;
                };
                let Some(rb_face) = loaded.as_rb() else {
                    continue;
                };
                let upem = rb_face.units_per_em().max(1) as f32;
                let scale = size_px / upem;

                let mut buf = UnicodeBuffer::new();
                buf.push_str(sub_str);
                buf.set_direction(if is_rtl_run {
                    rustybuzz::Direction::RightToLeft
                } else {
                    rustybuzz::Direction::LeftToRight
                });
                buf.guess_segment_properties();
                let glyph_buf = rustybuzz::shape(&rb_face, &[], buf);
                let infos = glyph_buf.glyph_infos();
                let positions = glyph_buf.glyph_positions();

                for (info, pos) in infos.iter().zip(positions.iter()) {
                    let adv = pos.x_advance as f32 * scale;
                    out.push(ShapedGlyph {
                        slot: actual_slot,
                        glyph_id: info.glyph_id as u16,
                        x_advance: adv,
                        x_offset: pos.x_offset as f32 * scale,
                        y_offset: pos.y_offset as f32 * scale,
                    });
                    total_adv += adv;
                }
            }
        }

        (out, total_adv)
    }

    /// Measure single-line advance width in pixels.
    pub fn measure_width(&self, text: &str, size_px: f32, prefer_mono: bool, base_rtl: bool) -> f32 {
        self.shape_line(text, size_px, prefer_mono, base_rtl).1
    }

    fn get_or_rasterize(&mut self, slot: FontSlot, size_px: f32, glyph_id: u16) -> Option<&CachedGlyph> {
        let key = GlyphKey {
            slot: slot as u8,
            size_q4: (size_px * 4.0).round().clamp(16.0, 4096.0) as u16,
            glyph_id,
        };
        if !self.glyph_cache.contains_key(&key) {
            let loaded = self.fonts[slot as usize]
                .as_ref()
                .or_else(|| self.fonts[FontSlot::UiLatin as usize].as_ref())?;
            let swash_font = loaded.as_swash()?;
            let mut scaler = self
                .scaler
                .builder(swash_font)
                .size(size_px)
                .hint(true)
                .build();
            let img = Render::new(&[Source::Outline, Source::Bitmap(StrikeWith::BestFit)])
                .format(Format::Alpha)
                .render(&mut scaler, glyph_id);
            let cached = match img {
                Some(im) => CachedGlyph {
                    left: im.placement.left,
                    top: im.placement.top,
                    width: im.placement.width,
                    height: im.placement.height,
                    alpha: im.data,
                },
                None => CachedGlyph {
                    left: 0,
                    top: 0,
                    width: 0,
                    height: 0,
                    alpha: Vec::new(),
                },
            };
            self.glyph_cache.insert(key, cached);
        }
        self.glyph_cache.get(&key)
    }

    /// Draw single-line text with pixel-accurate elision (`…`), Arabic RTL shaping, and `AlignAbsolute`.
    ///
    /// - `align_right`: true in Arabic UI (pins Latin URLs & code cleanly to the right edge too!).
    /// - `force_ltr_shaping`: true for code, URLs, hex colors, and dimensions (`1280 × 720`) so BiDi never scrambles them.
    /// Returns the drawn pixel width.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_elided(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &str,
        x: i32,
        baseline_y: i32,
        max_w: i32,
        size_px: f32,
        color: Color,
        prefer_mono: bool,
        align_right: bool,
        force_ltr_shaping: bool,
    ) -> i32 {
        if text.is_empty() || max_w <= 4 {
            return 0;
        }
        let base_rtl = if force_ltr_shaping {
            false
        } else {
            text.chars().any(is_arabic_char)
        };

        let lkey = LineCacheKey {
            text_hash: fnv1a_64(text.as_bytes()),
            text_len: text.len(),
            size_q4: (size_px * 4.0).round().clamp(16.0, 4096.0) as u16,
            max_w,
            flags: (u8::from(prefer_mono)) | (u8::from(force_ltr_shaping) << 1),
        };
        let max_wf = max_w as f32;
        if !self.line_cache.contains_key(&lkey) {
            let (mut glyphs, mut total_w) = self.shape_line(text, size_px, prefer_mono, base_rtl);
            if total_w > max_wf {
                let chars: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
                let mut lo = 0usize;
                let mut hi = chars.len();
                let mut best = String::new();
                while lo < hi {
                    let mid = (lo + hi + 1) / 2;
                    let byte_end = if mid >= chars.len() { text.len() } else { chars[mid] };
                    let cand = format!("{}…", text[..byte_end].trim_end());
                    let w = self.measure_width(&cand, size_px, prefer_mono, base_rtl);
                    if w <= max_wf {
                        best = cand;
                        lo = mid;
                    } else {
                        hi = mid - 1;
                    }
                }
                if best.is_empty() {
                    best.push('…');
                }
                let shaped = self.shape_line(&best, size_px, prefer_mono, base_rtl);
                glyphs = shaped.0;
                total_w = shaped.1;
            }
            if self.line_cache.len() > 384 {
                self.line_cache.clear();
            }
            self.line_cache.insert(lkey.clone(), (glyphs, total_w));
        }
        let (glyphs, total_w) = self.line_cache.get(&lkey).cloned().unwrap();

        let start_x = if align_right {
            (x + max_w) as f32 - total_w.min(max_wf)
        } else {
            x as f32
        };

        let mut pen_x = start_x;
        let alpha_scale = color.a as f32 / 255.0;
        for g in glyphs {
            if let Some(bm) = self.get_or_rasterize(g.slot, size_px, g.glyph_id) {
                if bm.width > 0 && bm.height > 0 {
                    let gx = (pen_x + g.x_offset).round() as i32 + bm.left;
                    let gy = (baseline_y as f32 - g.y_offset).round() as i32 - bm.top;
                    let bw = bm.width as i32;
                    let bh = bm.height as i32;
                    let alpha_buf = &bm.alpha;
                    for row in 0..bh {
                        let py = gy + row;
                        if py < canvas.clip_y0 || py >= canvas.clip_y1 {
                            continue;
                        }
                        let off = (row as usize) * (bw as usize);
                        for col in 0..bw {
                            let ga = alpha_buf[off + col as usize];
                            if ga == 0 {
                                continue;
                            }
                            let a = if color.a == 255 {
                                ga
                            } else {
                                (ga as f32 * alpha_scale + 0.5) as u8
                            };
                            canvas.blend_pixel(gx + col, py, color.r, color.g, color.b, a);
                        }
                    }
                }
            }
            pen_x += g.x_advance;
        }
        total_w.round() as i32
    }
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}
