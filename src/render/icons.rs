//! Crisp vector icon & platform-mark rasterizer + in-memory sprite cache (`resvg` + `tiny-skia`).
//! Exact 1:1 visual parity with ClipDeck's 24px 1.75-stroke icon set & 9 Simple Icons platform marks.

use std::collections::HashMap;

use super::{Canvas, Color};
use crate::qoi::{encode_png, RgbaImage};

pub struct Sprite {
    pub width: u32,
    pub height: u32,
    /// Premultiplied `0xAARRGGBB` pixels ready for zero-swizzle blitting.
    pub pixels: Vec<u32>,
}

const ICON_HEAD: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="CURRENT" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" xmlns="http://www.w3.org/2000/svg">"#;

fn icon_body(name: &str) -> &'static str {
    match name {
        "search" => r#"<circle cx="11" cy="11" r="6.5"/><path d="m20 20-4.2-4.2"/>"#,
        "pin" => r#"<path d="M12 17v4.5"/><path d="M9 4h6l-.8 5.2 2.9 2.7a1 1 0 0 1 .3.7V14a1 1 0 0 1-1 1H7.6a1 1 0 0 1-1-1v-1.4a1 1 0 0 1 .3-.7L9.8 9.2Z"/>"#,
        "pin_filled" => r#"<path d="M12 17v4.5"/><path fill="CURRENT" d="M9 4h6l-.8 5.2 2.9 2.7a1 1 0 0 1 .3.7V14a1 1 0 0 1-1 1H7.6a1 1 0 0 1-1-1v-1.4a1 1 0 0 1 .3-.7L9.8 9.2Z"/>"#,
        "copy" => r#"<rect x="8.5" y="8.5" width="11" height="11" rx="2.2"/><path d="M15.5 8.5V6.2A1.7 1.7 0 0 0 13.8 4.5H6.2a1.7 1.7 0 0 0-1.7 1.7v7.6a1.7 1.7 0 0 0 1.7 1.7h2.3"/>"#,
        "check" => r#"<path d="m5 12.5 4.5 4.5L19 7.5"/>"#,
        "external_link" => r#"<path d="M14 4.5h5.5V10"/><path d="M19.5 4.5 11 13"/><path d="M17.5 13.5v4.3a1.7 1.7 0 0 1-1.7 1.7H6.2a1.7 1.7 0 0 1-1.7-1.7V8.2a1.7 1.7 0 0 1 1.7-1.7h4.3"/>"#,
        "eye" => r#"<path d="M2.8 12S6.2 5.5 12 5.5 21.2 12 21.2 12 17.8 18.5 12 18.5 2.8 12 2.8 12Z"/><circle cx="12" cy="12" r="2.8"/>"#,
        "trash" => r#"<path d="M4.5 7h15"/><path d="M9.5 7V5.3a.8.8 0 0 1 .8-.8h3.4a.8.8 0 0 1 .8.8V7"/><path d="m6.5 7 .8 11.3a1.6 1.6 0 0 0 1.6 1.5h6.2a1.6 1.6 0 0 0 1.6-1.5L17.5 7"/>"#,
        "settings" => r#"<path d="M10.3 4.3a1.7 1.7 0 0 1 3.4 0l.1.6a1.7 1.7 0 0 0 2.5 1l.5-.3a1.7 1.7 0 0 1 2.4 2.4l-.3.5a1.7 1.7 0 0 0 1 2.5l.6.1a1.7 1.7 0 0 1 0 3.4l-.6.1a1.7 1.7 0 0 0-1 2.5l.3.5a1.7 1.7 0 0 1-2.4 2.4l-.5-.3a1.7 1.7 0 0 0-2.5 1l-.1.6a1.7 1.7 0 0 1-3.4 0l-.1-.6a1.7 1.7 0 0 0-2.5-1l-.5.3a1.7 1.7 0 0 1-2.4-2.4l.3-.5a1.7 1.7 0 0 0-1-2.5l-.6-.1a1.7 1.7 0 0 1 0-3.4l.6-.1a1.7 1.7 0 0 0 1-2.5l-.3-.5a1.7 1.7 0 0 1 2.4-2.4l.5.3a1.7 1.7 0 0 0 2.5-1Z"/><circle cx="12" cy="12" r="2.6"/>"#,
        "close" => r#"<path d="M17.5 6.5l-11 11M6.5 6.5l11 11"/>"#,
        "more" => r#"<circle cx="5.5" cy="12" r="1.1" fill="CURRENT"/><circle cx="12" cy="12" r="1.1" fill="CURRENT"/><circle cx="18.5" cy="12" r="1.1" fill="CURRENT"/>"#,
        "pause" => r#"<path d="M9 5.5v13M15 5.5v13"/>"#,
        "play" => r#"<path d="M8 5.8v12.4a.8.8 0 0 0 1.2.7l9.7-6.2a.8.8 0 0 0 0-1.4L9.2 5.1a.8.8 0 0 0-1.2.7Z"/>"#,
        "image" => r#"<rect x="3.5" y="4.5" width="17" height="15" rx="2.5"/><circle cx="9" cy="10" r="1.6"/><path d="m20.5 15.5-4.6-4.6a1 1 0 0 0-1.4 0L5.5 19.5"/>"#,
        "link" => r#"<path d="M10.2 13.8a3.8 3.8 0 0 0 5.4 0l3-3a3.8 3.8 0 0 0-5.4-5.4l-1 1"/><path d="M13.8 10.2a3.8 3.8 0 0 0-5.4 0l-3 3a3.8 3.8 0 0 0 5.4 5.4l1-1"/>"#,
        "code" => r#"<path d="m8.5 7.5-4.5 4.5 4.5 4.5"/><path d="m15.5 7.5 4.5 4.5-4.5 4.5"/>"#,
        "mail" => r#"<rect x="3.5" y="5.5" width="17" height="13" rx="2.5"/><path d="m4.5 7.5 7.5 5.5 7.5-5.5"/>"#,
        "palette" => r#"<circle cx="12" cy="12" r="8.5"/><circle cx="12" cy="12" r="3.2"/>"#,
        "clipboard" => r#"<rect x="5.5" y="5" width="13" height="16" rx="2.5"/><path d="M9 5V4.3c0-.4.3-.8.8-.8h4.4c.5 0 .8.4.8.8V5"/><path d="M9 11h6M9 15h4"/>"#,
        "edit" => r#"<path d="M4.5 19.5h4L19 9a2.1 2.1 0 0 0-3-3L5.5 16.5Z"/><path d="m14 8 3 3"/>"#,
        "sliders" => r#"<path d="M4.5 7h9M17.5 7h2M4.5 17h3M11.5 17h8"/><circle cx="15.5" cy="7" r="2"/><circle cx="9.5" cy="17" r="2"/>"#,
        "keyboard" => r#"<rect x="2.5" y="6" width="19" height="12" rx="2.5"/><path d="M6.5 10h.01M10 10h.01M14 10h.01M17.5 10h.01M8 14h8"/>"#,
        "shield" => r#"<path d="M12 3.5 5.5 6v5.3c0 4.1 2.8 7.5 6.5 9.2 3.7-1.7 6.5-5.1 6.5-9.2V6Z"/>"#,
        "info" => r#"<circle cx="12" cy="12" r="8.5"/><path d="M12 11v5.5M12 7.8h.01"/>"#,
        "lock" => r#"<rect x="5.5" y="10.5" width="13" height="9.5" rx="2"/><path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5"/>"#,
        "folder" => r#"<path d="M3.5 7.5a2 2 0 0 1 2-2h3.8l2 2.2h7.2a2 2 0 0 1 2 2v7.8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2Z"/>"#,
        "undo" => r#"<path d="M9 14.5 4.5 10 9 5.5"/><path d="M4.5 10h10a5 5 0 0 1 0 10H12"/>"#,
        "window_pin" => r#"<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M3.5 9h17"/>"#,
        "chevron_down" => r#"<path d="m7 10 5 5 5-5"/>"#,
        _ => r#"<path d="M5 6.5h14M5 12h14M5 17.5h8.5"/>"#,
    }
}

fn platform_mark_body(id: &str) -> Option<(&'static str, bool)> {
    match id {
        "x" => Some((r##"<path fill="#fff" d="M18.901 1.153h3.68l-8.04 9.19L24 22.846h-7.406l-5.8-7.584-6.638 7.584H.474l8.6-9.83L0 1.154h7.594l5.243 6.932ZM17.61 20.644h2.039L6.486 3.24H4.298Z"/>"##, true)),
        "youtube" => Some((r##"<path fill="#fff" stroke="#fff" stroke-width=".6" stroke-linejoin="round" d="M9.545 15.568V8.432L15.818 12l-6.273 3.568z"/><path fill="#FF0000" d="M23.498 6.186a3.016 3.016 0 0 0-2.122-2.136C19.505 3.545 12 3.545 12 3.545s-7.505 0-9.377.505A3.017 3.017 0 0 0 .502 6.186C0 8.07 0 12 0 12s0 3.93.502 5.814a3.016 3.016 0 0 0 2.122 2.136c1.871.505 9.376.505 9.376.505s7.505 0 9.377-.505a3.015 3.015 0 0 0 2.122-2.136C24 15.93 24 12 24 12s0-3.93-.502-5.814zM9.545 15.568V8.432L15.818 12l-6.273 3.568z"/>"##, false)),
        "instagram" => Some((r##"<defs><linearGradient id="g" x1="0" y1="1" x2="1" y2="0"><stop offset="0" stop-color="#FEDA75"/><stop offset=".25" stop-color="#FA7E1E"/><stop offset=".5" stop-color="#D62976"/><stop offset=".75" stop-color="#962FBF"/><stop offset="1" stop-color="#4F5BD5"/></linearGradient></defs><rect width="24" height="24" rx="6.2" fill="url(#g)"/><circle cx="12" cy="12" r="4.2" fill="none" stroke="#fff" stroke-width="1.9"/><circle cx="17.2" cy="6.8" r="1.2" fill="#fff"/><rect x="3.5" y="3.5" width="17" height="17" rx="4.5" fill="none" stroke="#fff" stroke-width="1.8"/>"##, false)),
        "tiktok" => Some((r##"<path fill="#fff" d="M12.525.02c1.31-.02 2.61-.01 3.91-.02.08 1.53.63 3.09 1.75 4.17 1.12 1.11 2.7 1.62 4.24 1.79v4.03c-1.44-.05-2.89-.35-4.2-.97-.57-.26-1.1-.59-1.62-.93-.01 2.92.01 5.84-.02 8.75-.08 1.4-.54 2.79-1.35 3.94-1.31 1.92-3.58 3.17-5.91 3.21-1.43.08-2.86-.31-4.08-1.03-2.02-1.19-3.44-3.37-3.65-5.71-.02-.5-.03-1-.01-1.49.18-1.9 1.12-3.72 2.58-4.96 1.66-1.44 3.98-2.13 6.15-1.72.02 1.48-.04 2.96-.04 4.44-.99-.32-2.15-.23-3.02.37-.63.41-1.11 1.04-1.36 1.75-.21.51-.15 1.07-.14 1.61.24 1.64 1.82 3.02 3.5 2.87 1.12-.01 2.19-.66 2.77-1.61.19-.33.4-.67.41-1.06.1-1.79.06-3.57.07-5.36.01-4.03-.01-8.05.02-12.07z"/>"##, true)),
        "facebook" => Some((r##"<circle cx="12" cy="12" r="11.8" fill="#fff"/><path fill="#1877F2" d="M9.101 23.691v-7.98H6.627v-3.667h2.474v-1.58c0-4.085 1.848-5.978 5.858-5.978.401 0 .955.042 1.468.103a8.68 8.68 0 0 1 1.141.195v3.325a8.623 8.623 0 0 0-.653-.036 26.805 26.805 0 0 0-.733-.009c-.707 0-1.259.096-1.675.309a1.686 1.686 0 0 0-.679.622c-.258.42-.374.995-.374 1.752v1.297h3.919l-.386 2.103-.287 1.564h-3.246v8.245C19.396 23.238 24 18.179 24 12.044c0-6.627-5.373-12-12-12s-12 5.373-12 12c0 5.628 3.874 10.35 9.101 11.647Z"/>"##, false)),
        "threads" => Some((r##"<path fill="#fff" d="M12.186 24h-.007c-3.581-.024-6.334-1.205-8.184-3.509C2.35 18.44 1.5 15.586 1.472 12.01v-.017c.03-3.579.879-6.43 2.525-8.482C5.845 1.205 8.6.024 12.18 0h.014c2.746.02 5.043.725 6.826 2.098 1.677 1.29 2.858 3.13 3.509 5.467l-2.04.569c-1.104-3.96-3.898-5.984-8.304-6.015-2.91.022-5.11.936-6.54 2.717C4.307 6.504 3.616 8.914 3.589 12c.027 3.086.718 5.496 2.057 7.164 1.43 1.783 3.631 2.698 6.54 2.717 2.623-.02 4.358-.631 5.8-2.045 1.647-1.613 1.618-3.593 1.09-4.798-.31-.71-.873-1.3-1.634-1.75-.192 1.352-.622 2.446-1.284 3.272-.886 1.102-2.14 1.704-3.73 1.79-1.202.065-2.361-.218-3.259-.801-1.063-.689-1.685-1.74-1.752-2.964-.065-1.19.408-2.285 1.33-3.082.88-.76 2.119-1.207 3.583-1.291a13.853 13.853 0 0 1 3.02.142c-.126-.742-.375-1.332-.75-1.757-.513-.586-1.308-.883-2.359-.89h-.029c-.844 0-1.992.232-2.721 1.32L7.734 7.847c.98-1.454 2.568-2.256 4.478-2.256h.044c3.194.02 5.097 1.975 5.287 5.388.108.046.216.094.321.142 1.49.7 2.58 1.761 3.154 3.07.797 1.82.871 4.79-1.548 7.158-1.85 1.81-4.094 2.628-7.277 2.65Z"/>"##, true)),
        "linkedin" => Some((r##"<rect x=".4" y=".4" width="23.2" height="23.2" rx="2" fill="#fff"/><path fill="#0A66C2" d="M20.447 20.452h-3.554v-5.569c0-1.328-.027-3.037-1.852-3.037-1.853 0-2.136 1.445-2.136 2.939v5.667H9.351V9h3.414v1.561h.046c.477-.9 1.637-1.85 3.37-1.85 3.601 0 4.267 2.37 4.267 5.455v6.286zM5.337 7.433c-1.144 0-2.063-.926-2.063-2.065 0-1.138.92-2.063 2.063-2.063 1.14 0 2.064.925 2.064 2.063 0 1.139-.925 2.065-2.064 2.065zm1.782 13.019H3.555V9h3.564v11.452zM22.225 0H1.771C.792 0 0 .774 0 1.729v20.542C0 23.227.792 24 1.771 24h20.451C23.2 24 24 23.227 24 22.271V1.729C24 .774 23.2 0 22.222 0h.003z"/>"##, false)),
        "reddit" => Some((r##"<circle cx="12" cy="12" r="11.8" fill="#FF4500"/><circle cx="12" cy="13.5" r="5.5" fill="#fff"/><circle cx="9.8" cy="13" r="1.2" fill="#FF4500"/><circle cx="14.2" cy="13" r="1.2" fill="#FF4500"/>"##, false)),
        "spotify" => Some((r##"<circle cx="12" cy="12" r="11.8" fill="#fff"/><path fill="#1DB954" d="M12 0C5.4 0 0 5.4 0 12s5.4 12 12 12 12-5.4 12-12S18.66 0 12 0zm5.521 17.34c-.24.359-.66.48-1.021.24-2.82-1.74-6.36-2.101-10.561-1.141-.418.122-.779-.179-.899-.539-.12-.421.18-.78.54-.9 4.56-1.021 8.52-.6 11.64 1.32.42.18.479.659.301 1.02zm1.44-3.3c-.301.42-.841.6-1.262.3-3.239-1.98-8.159-2.58-11.939-1.38-.479.12-1.02-.12-1.14-.6-.12-.48.12-1.021.6-1.141C9.6 9.9 15 10.561 18.72 12.84c.361.181.54.78.241 1.2zm.12-3.36C15.24 8.4 8.82 8.16 5.16 9.301c-.6.179-1.2-.181-1.38-.721-.18-.601.18-1.2.72-1.381 4.26-1.26 11.28-1.02 15.721 1.621.539.3.719 1.02.419 1.56-.299.421-1.02.599-1.559.3z"/>"##, false)),
        _ => None,
    }
}

pub struct IconCache {
    cache: HashMap<(String, u32, u32), Sprite>,
}

impl Default for IconCache {
    fn default() -> Self {
        Self::new()
    }
}

impl IconCache {
    pub fn new() -> Self {
        Self {
            cache: HashMap::with_capacity(48),
        }
    }

    pub fn clear(&mut self) {
        self.cache.clear();
    }

    fn rasterize_svg(svg: &str, size: u32) -> Option<Sprite> {
        let opt = resvg::usvg::Options::default();
        let tree = resvg::usvg::Tree::from_str(svg, &opt).ok()?;
        let mut pixmap = tiny_skia::Pixmap::new(size, size)?;
        let sx = size as f32 / tree.size().width();
        let sy = size as f32 / tree.size().height();
        let ts = tiny_skia::Transform::from_scale(sx, sy);
        resvg::render(&tree, ts, &mut pixmap.as_mut());
        // Convert tiny-skia premultiplied RGBA -> premultiplied 0xAARRGGBB
        let data = pixmap.data();
        let mut pixels = Vec::with_capacity((size * size) as usize);
        for chunk in data.chunks_exact(4) {
            let (r, g, b, a) = (chunk[0] as u32, chunk[1] as u32, chunk[2] as u32, chunk[3] as u32);
            pixels.push((a << 24) | (r << 16) | (g << 8) | b);
        }
        Some(Sprite {
            width: size,
            height: size,
            pixels,
        })
    }

    pub fn draw_icon(&mut self, canvas: &mut Canvas<'_>, name: &str, color: Color, size: u32, x: i32, y: i32) {
        let key = (format!("ic:{name}"), color.to_premul_u32(), size);
        if !self.cache.contains_key(&key) {
            let svg = format!("{ICON_HEAD}{}</svg>", icon_body(name)).replace("CURRENT", &color.hex_rgb());
            if let Some(sp) = Self::rasterize_svg(&svg, size) {
                self.cache.insert(key.clone(), sp);
            }
        }
        if let Some(sp) = self.cache.get(&key) {
            blit_sprite(canvas, sp, x, y);
        }
    }

    pub fn draw_platform(&mut self, canvas: &mut Canvas<'_>, platform: &str, mono_color: Color, size: u32, x: i32, y: i32) -> bool {
        let Some((body, is_mono)) = platform_mark_body(platform) else {
            return false;
        };
        let c_key = if is_mono { mono_color.to_premul_u32() } else { 0 };
        let key = (format!("pm:{platform}"), c_key, size);
        if !self.cache.contains_key(&key) {
            let body_col = if is_mono {
                body.replace("#fff", &mono_color.hex_rgb())
            } else {
                body.to_string()
            };
            let svg = format!(r#"<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg">{body_col}</svg>"#);
            if let Some(sp) = Self::rasterize_svg(&svg, size) {
                self.cache.insert(key.clone(), sp);
            }
        }
        if let Some(sp) = self.cache.get(&key) {
            blit_sprite(canvas, sp, x, y);
            return true;
        }
        false
    }

    pub fn draw_brand_logo(&mut self, canvas: &mut Canvas<'_>, size: u32, x: i32, y: i32) {
        let key = ("brand:logo".to_string(), 0, size);
        if !self.cache.contains_key(&key) {
            if let Some(sp) = Self::rasterize_svg(BRAND_SVG, size) {
                self.cache.insert(key.clone(), sp);
            }
        }
        if let Some(sp) = self.cache.get(&key) {
            blit_sprite(canvas, sp, x, y);
        }
    }
}

pub const BRAND_SVG: &str = include_str!("../../assets/clipdeck.svg");

fn sprite_to_straight_rgba(sp: &Sprite) -> Vec<u8> {
    let mut out = vec![0u8; (sp.width * sp.height * 4) as usize];
    for (i, &px) in sp.pixels.iter().enumerate() {
        let a = (px >> 24) & 0xFF;
        let (r, g, b) = if a == 0 {
            (0u8, 0u8, 0u8)
        } else if a == 255 {
            (((px >> 16) & 0xFF) as u8, ((px >> 8) & 0xFF) as u8, (px & 0xFF) as u8)
        } else {
            let pr = (px >> 16) & 0xFF;
            let pg = (px >> 8) & 0xFF;
            let pb = px & 0xFF;
            (
                ((pr * 255 + a / 2) / a).min(255) as u8,
                ((pg * 255 + a / 2) / a).min(255) as u8,
                ((pb * 255 + a / 2) / a).min(255) as u8,
            )
        };
        out[i * 4] = r;
        out[i * 4 + 1] = g;
        out[i * 4 + 2] = b;
        out[i * 4 + 3] = a as u8;
    }
    out
}

/// Render ClipDeck's SVG brand mark into straight RGBA8 bytes for PNG icon export.
pub fn render_brand_logo_rgba(size: u32) -> Vec<u8> {
    IconCache::rasterize_svg(BRAND_SVG, size)
        .map(|sp| sprite_to_straight_rgba(&sp))
        .unwrap_or_else(|| vec![0u8; (size * size * 4) as usize])
}

/// Render a ClipDeck SVG stroke icon into compact PNG bytes (used for D-Bus `dbusmenu` `icon-data`).
pub fn render_icon_png(name: &str, color: Color, size: u32) -> Option<Vec<u8>> {
    let svg = format!("{ICON_HEAD}{}</svg>", icon_body(name)).replace("CURRENT", &color.hex_rgb());
    let sp = IconCache::rasterize_svg(&svg, size)?;
    let rgba = sprite_to_straight_rgba(&sp);
    encode_png(sp.width, sp.height, &rgba).ok()
}

/// Render a Simple Icons platform mark into compact PNG bytes (used for D-Bus `dbusmenu` `icon-data`).
pub fn render_platform_png(platform: &str, mono_color: Color, size: u32) -> Option<Vec<u8>> {
    let (body, is_mono) = platform_mark_body(platform)?;
    let body_col = if is_mono {
        body.replace("#fff", &mono_color.hex_rgb())
    } else {
        body.to_string()
    };
    let svg = format!(r#"<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg">{body_col}</svg>"#);
    let sp = IconCache::rasterize_svg(&svg, size)?;
    let rgba = sprite_to_straight_rgba(&sp);
    encode_png(sp.width, sp.height, &rgba).ok()
}

/// Render a rounded color-swatch tile into PNG bytes (used for hex color clips in tray menu).
pub fn render_color_swatch_png(swatch: Color, border: Color, size: u32) -> Option<Vec<u8>> {
    let svg = format!(
        r#"<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg"><rect x="2" y="2" width="20" height="20" rx="5" fill="{}" stroke="{}" stroke-width="1.5"/></svg>"#,
        swatch.hex_rgb(),
        border.hex_rgb()
    );
    let sp = IconCache::rasterize_svg(&svg, size)?;
    let rgba = sprite_to_straight_rgba(&sp);
    encode_png(sp.width, sp.height, &rgba).ok()
}

/// Clip a straight-RGBA thumbnail to anti-aliased rounded corners and encode to PNG bytes.
pub fn render_rounded_rgba_png(img: &RgbaImage, radius: f32) -> Option<Vec<u8>> {
    let w = img.width;
    let h = img.height;
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let r = radius.min(cx).min(cy);
    let hx = cx - r;
    let hy = cy - r;

    let mut out = img.pixels.clone();
    for y in 0..h {
        let dy = (y as f32 + 0.5 - cy).abs() - hy;
        let dyp = dy.max(0.0);
        let dyp2 = dyp * dyp;
        for x in 0..w {
            let dx = (x as f32 + 0.5 - cx).abs() - hx;
            let dxp = dx.max(0.0);
            let sdf = (dxp * dxp + dyp2).sqrt() + dx.max(dy).min(0.0) - r;
            let cov = (0.5 - sdf).clamp(0.0, 1.0);
            let idx = ((y * w + x) as usize) * 4;
            out[idx + 3] = (out[idx + 3] as f32 * cov + 0.5) as u8;
        }
    }
    encode_png(w, h, &out).ok()
}

/// Render ClipDeck's crisp panel tray icon in D-Bus StatusNotifierItem `ARGB32` big-endian format.
pub fn render_tray_icon_argb_be(size: u32, paused: bool) -> Vec<u8> {
    let svg = if paused {
        r##"<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg">
          <defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#6B6761"/><stop offset="1" stop-color="#4A4743"/></linearGradient></defs>
          <rect x="1" y="1" width="22" height="22" rx="6" fill="url(#g)"/>
          <rect x="7.5" y="7" width="3.2" height="10" rx="1.3" fill="#FFFFFF"/>
          <rect x="13.3" y="7" width="3.2" height="10" rx="1.3" fill="#FFFFFF"/>
        </svg>"##
    } else {
        r##"<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg">
          <defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#F7916B"/><stop offset="1" stop-color="#E25D36"/></linearGradient></defs>
          <rect x="1" y="1" width="22" height="22" rx="6" fill="url(#g)"/>
          <rect x="4.8" y="7.4" width="9.6" height="12" rx="2" fill="#FFFFFF" fill-opacity="0.45"/>
          <rect x="9.1" y="4.5" width="9.6" height="12" rx="2" fill="#FFFFFF"/>
          <rect x="11" y="7.2" width="5.8" height="1.6" rx="0.8" fill="#E25D36"/>
          <rect x="11" y="10.2" width="4.0" height="1.6" rx="0.8" fill="#E25D36"/>
        </svg>"##
    };
    let mut out = vec![0u8; (size * size * 4) as usize];
    if let Some(sp) = IconCache::rasterize_svg(svg, size) {
        for (i, &px) in sp.pixels.iter().enumerate() {
            // D-Bus SNI IconPixmap uses network byte order (big-endian ARGB32)
            let bytes = px.to_be_bytes();
            out[i * 4..i * 4 + 4].copy_from_slice(&bytes);
        }
    }
    out
}

fn blit_sprite(canvas: &mut Canvas<'_>, sp: &Sprite, dst_x: i32, dst_y: i32) {
    for sy in 0..sp.height as i32 {
        let py = dst_y + sy;
        if py < canvas.clip_y0 || py >= canvas.clip_y1 {
            continue;
        }
        let row_off = (sy as usize) * (sp.width as usize);
        for sx in 0..sp.width as i32 {
            let px = dst_x + sx;
            let src = sp.pixels[row_off + sx as usize];
            if (src >> 24) != 0 {
                canvas.blend_premul(px, py, src);
            }
        }
    }
}
