//! ClipDeck Feather Engine — Zero-GPU Premultiplied BGRA8888 Renderer & Design System.

pub mod icons;
pub mod popup_view;
pub mod sdf;
pub mod settings_view;
pub mod text;

/// Straight RGBA8 color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub fn from_hex(s: &str) -> Option<Self> {
        let hex = s.trim().strip_prefix('#')?;
        match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                Some(Self::rgb(r, g, b))
            }
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some(Self::rgb(r, g, b))
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                Some(Self::rgba(r, g, b, a))
            }
            _ => None,
        }
    }

    pub fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    pub fn hex_rgb(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Pack into premultiplied native-endian `0xAARRGGBB` (X11 ARGB32 / Wayland ARGB8888).
    #[inline]
    pub const fn to_premul_u32(self) -> u32 {
        let a = self.a as u32;
        let r = (self.r as u32 * a + 127) / 255;
        let g = (self.g as u32 * a + 127) / 255;
        let b = (self.b as u32 * a + 127) / 255;
        (a << 24) | (r << 16) | (g << 8) | b
    }
}

/// Complete design system palette matching ClipDeck v1.2 Graphite (Dark) & Paper (Light).
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    pub window_bg: Color,
    pub window_border: Color,
    pub surface: Color,
    pub surface_raised: Color,
    pub row_hover: Color,
    pub row_selected: Color,
    pub hairline: Color,
    pub hairline_strong: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub text_faint: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_text: Color,
    pub accent_soft: Color,
    pub danger: Color,
    pub danger_soft: Color,
    pub kbd_bg: Color,
    pub kbd_border: Color,
    pub scrollbar: Color,
    pub toast_bg: Color,
    pub toast_text: Color,
    pub toast_action: Color,
    pub shadow_peak: f32,
}

pub const GRAPHITE: Palette = Palette {
    is_dark: true,
    window_bg: Color::rgb(0x1C, 0x1B, 0x1A),
    window_border: Color::rgba(255, 255, 255, 30),
    surface: Color::rgb(0x25, 0x24, 0x22),
    surface_raised: Color::rgb(0x2B, 0x2A, 0x27),
    row_hover: Color::rgba(255, 255, 255, 10),
    row_selected: Color::rgba(255, 255, 255, 19),
    hairline: Color::rgba(255, 255, 255, 17),
    hairline_strong: Color::rgba(255, 255, 255, 28),
    text_primary: Color::rgb(0xED, 0xEB, 0xE7),
    text_secondary: Color::rgb(0xAD, 0xA9, 0xA2),
    text_muted: Color::rgb(0x7E, 0x7A, 0x73),
    text_faint: Color::rgb(0x5A, 0x56, 0x50),
    accent: Color::rgb(0xF0, 0x76, 0x4F),
    accent_hover: Color::rgb(0xF5, 0x8B, 0x68),
    accent_text: Color::rgb(0x1C, 0x14, 0x10),
    accent_soft: Color::rgba(240, 118, 79, 38),
    danger: Color::rgb(0xEF, 0x61, 0x61),
    danger_soft: Color::rgba(239, 97, 97, 36),
    kbd_bg: Color::rgba(255, 255, 255, 14),
    kbd_border: Color::rgba(255, 255, 255, 23),
    scrollbar: Color::rgba(255, 255, 255, 34),
    toast_bg: Color::rgb(0xED, 0xEB, 0xE7),
    toast_text: Color::rgb(0x1C, 0x1B, 0x1A),
    toast_action: Color::rgb(0xC2, 0x47, 0x1F),
    shadow_peak: 0.58,
};

pub const PAPER: Palette = Palette {
    is_dark: false,
    window_bg: Color::rgb(0xFA, 0xF9, 0xF7),
    window_border: Color::rgba(0, 0, 0, 36),
    surface: Color::rgb(0xF0, 0xEE, 0xEA),
    surface_raised: Color::rgb(0xFF, 0xFF, 0xFF),
    row_hover: Color::rgba(28, 26, 23, 9),
    row_selected: Color::rgba(28, 26, 23, 17),
    hairline: Color::rgba(28, 26, 23, 19),
    hairline_strong: Color::rgba(28, 26, 23, 33),
    text_primary: Color::rgb(0x1C, 0x1A, 0x17),
    text_secondary: Color::rgb(0x5C, 0x58, 0x52),
    text_muted: Color::rgb(0x8A, 0x85, 0x7D),
    text_faint: Color::rgb(0xB5, 0xB0, 0xA8),
    accent: Color::rgb(0xDD, 0x5A, 0x30),
    accent_hover: Color::rgb(0xC9, 0x4D, 0x25),
    accent_text: Color::rgb(0xFF, 0xFF, 0xFF),
    accent_soft: Color::rgba(221, 90, 48, 28),
    danger: Color::rgb(0xCF, 0x3E, 0x3E),
    danger_soft: Color::rgba(207, 62, 62, 26),
    kbd_bg: Color::rgba(28, 26, 23, 12),
    kbd_border: Color::rgba(28, 26, 23, 26),
    scrollbar: Color::rgba(28, 26, 23, 42),
    toast_bg: Color::rgb(0x1C, 0x1B, 0x1A),
    toast_text: Color::rgb(0xF4, 0xF2, 0xEE),
    toast_action: Color::rgb(0xF5, 0x8B, 0x68),
    shadow_peak: 0.22,
};

/// Lightweight OS dark-mode detection (zero GUI toolkit overhead on Linux, Windows, and macOS).
pub fn detect_system_dark() -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::ptr;
        use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
        let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
            .encode_utf16()
            .collect();
        let value: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
        let mut data: u32 = 0;
        let mut len: u32 = std::mem::size_of::<u32>() as u32;
        let rc = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_DWORD,
                ptr::null_mut(),
                (&mut data as *mut u32).cast(),
                &mut len,
            )
        };
        if rc == 0 {
            return data == 0;
        }
        return true;
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("defaults")
            .args(["read", "-g", "AppleInterfaceStyle"])
            .output()
        {
            if out.status.success() {
                return String::from_utf8_lossy(&out.stdout)
                    .to_ascii_lowercase()
                    .contains("dark");
            }
            return false;
        }
        return true;
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        use std::env;
        use std::fs;
        use std::path::PathBuf;
        if let Ok(v) = env::var("GTK_THEME") {
            let low = v.to_ascii_lowercase();
            if low.contains("dark") || low.contains("black") {
                return true;
            }
            if low.contains("light") {
                return false;
            }
        }
        let cfg_root = env::var_os("XDG_CONFIG_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| crate::paths::home_dir().join(".config"));

        let xfce = cfg_root.join("xfce4/xfconf/xfce-perchannel-xml/xsettings.xml");
        if let Ok(raw) = fs::read_to_string(xfce) {
            if let Some(pos) = raw.find("name=\"ThemeName\"") {
                let tail = &raw[pos..raw.len().min(pos + 200)];
                if let Some(vp) = tail.find("value=\"") {
                    let val_start = vp + 7;
                    if let Some(ve) = tail[val_start..].find('"') {
                        let val = tail[val_start..val_start + ve].to_ascii_lowercase();
                        return val.contains("dark") || val.contains("black");
                    }
                }
            }
        }
        for rel in ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"] {
            if let Ok(raw) = fs::read_to_string(cfg_root.join(rel)) {
                for line in raw.lines() {
                    let t = line.trim();
                    if let Some(rest) = t.strip_prefix("gtk-application-prefer-dark-theme") {
                        if let Some((_, val)) = rest.split_once('=') {
                            if matches!(val.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes") {
                                return true;
                            }
                        }
                    }
                    if let Some(rest) = t.strip_prefix("gtk-theme-name") {
                        if let Some((_, val)) = rest.split_once('=') {
                            let low = val.trim().to_ascii_lowercase();
                            if !low.is_empty() {
                                return low.contains("dark") || low.contains("black");
                            }
                        }
                    }
                }
            }
        }
        if let Ok(raw) = fs::read_to_string(cfg_root.join("kdeglobals")) {
            for line in raw.lines() {
                if let Some(rest) = line.trim().strip_prefix("ColorScheme") {
                    if let Some((_, val)) = rest.split_once('=') {
                        let low = val.trim().to_ascii_lowercase();
                        if !low.is_empty() {
                            return low.contains("dark");
                        }
                    }
                }
            }
        }
        true
    }
}

pub fn palette_for_theme(theme: &str) -> Palette {
    match theme {
        "light" => PAPER,
        "dark" => GRAPHITE,
        _ => if detect_system_dark() { GRAPHITE } else { PAPER },
    }
}

/// Premultiplied `0xAARRGGBB` pixel surface backed by either heap `Vec<u32>` or an X11 `MIT-SHM` slice.
pub struct Canvas<'a> {
    pub width: usize,
    pub height: usize,
    pub pixels: &'a mut [u32],
    pub clip_y0: i32,
    pub clip_y1: i32,
}

impl<'a> Canvas<'a> {
    pub fn new(width: usize, height: usize, pixels: &'a mut [u32]) -> Self {
        Self {
            width,
            height,
            pixels,
            clip_y0: 0,
            clip_y1: height as i32,
        }
    }

    pub fn set_clip_y(&mut self, y0: i32, y1: i32) {
        self.clip_y0 = y0.max(0);
        self.clip_y1 = y1.min(self.height as i32);
    }

    pub fn reset_clip(&mut self) {
        self.clip_y0 = 0;
        self.clip_y1 = self.height as i32;
    }

    /// Blend straight color `(r,g,b)` with coverage alpha `a` (0..=255) over premultiplied pixel `dst`.
    #[inline]
    pub fn blend_pixel(&mut self, x: i32, y: i32, r: u8, g: u8, b: u8, a: u8) {
        if a == 0 || x < 0 || x >= self.width as i32 || y < self.clip_y0 || y >= self.clip_y1 {
            return;
        }
        let idx = (y as usize) * self.width + (x as usize);
        if a == 255 {
            self.pixels[idx] = (0xFFu32 << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
            return;
        }
        let dst = self.pixels[idx];
        let da = (dst >> 24) & 0xFF;
        let dr = (dst >> 16) & 0xFF;
        let dg = (dst >> 8) & 0xFF;
        let db = dst & 0xFF;
        let sa = a as u32;
        let inv = 255 - sa;
        let oa = sa + ((da * inv + 127) / 255);
        let or = (r as u32 * sa + dr * inv + 127) / 255;
        let og = (g as u32 * sa + dg * inv + 127) / 255;
        let ob = (b as u32 * sa + db * inv + 127) / 255;
        self.pixels[idx] = (oa.min(255) << 24) | (or.min(255) << 16) | (og.min(255) << 8) | ob.min(255);
    }

    /// Blend a premultiplied `0xAARRGGBB` sprite pixel over `dst`.
    #[inline]
    pub fn blend_premul(&mut self, x: i32, y: i32, src: u32) {
        let sa = (src >> 24) & 0xFF;
        if sa == 0 || x < 0 || x >= self.width as i32 || y < self.clip_y0 || y >= self.clip_y1 {
            return;
        }
        let idx = (y as usize) * self.width + (x as usize);
        if sa == 255 {
            self.pixels[idx] = src;
            return;
        }
        let dst = self.pixels[idx];
        let inv = 255 - sa;
        let oa = sa + (((dst >> 24) & 0xFF) * inv + 127) / 255;
        let or = ((src >> 16) & 0xFF) + (((dst >> 16) & 0xFF) * inv + 127) / 255;
        let og = ((src >> 8) & 0xFF) + (((dst >> 8) & 0xFF) * inv + 127) / 255;
        let ob = (src & 0xFF) + ((dst & 0xFF) * inv + 127) / 255;
        self.pixels[idx] = (oa.min(255) << 24) | (or.min(255) << 16) | (og.min(255) << 8) | ob.min(255);
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: Color) {
        if c.a == 0 || w <= 0 || h <= 0 {
            return;
        }
        let x0 = x.max(0);
        let x1 = (x + w).min(self.width as i32);
        let y0 = y.max(self.clip_y0);
        let y1 = (y + h).min(self.clip_y1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        if c.a == 255 {
            let px = c.to_premul_u32();
            for py in y0..y1 {
                let row = &mut self.pixels[(py as usize) * self.width + (x0 as usize)..(py as usize) * self.width + (x1 as usize)];
                row.fill(px);
            }
        } else {
            for py in y0..y1 {
                for px in x0..x1 {
                    self.blend_pixel(px, py, c.r, c.g, c.b, c.a);
                }
            }
        }
    }

    /// Export premultiplied BGRA8888 canvas to straight RGBA8888 PNG (for visual verification / screenshots).
    pub fn to_png_bytes(&self) -> std::io::Result<Vec<u8>> {
        let mut rgba = vec![0u8; self.width * self.height * 4];
        for (i, &px) in self.pixels.iter().enumerate() {
            let a = (px >> 24) & 0xFF;
            let (r, g, b) = if a == 0 {
                (0, 0, 0)
            } else if a == 255 {
                ((px >> 16) & 0xFF, (px >> 8) & 0xFF, px & 0xFF)
            } else {
                (
                    (((px >> 16) & 0xFF) * 255 / a).min(255),
                    (((px >> 8) & 0xFF) * 255 / a).min(255),
                    ((px & 0xFF) * 255 / a).min(255),
                )
            };
            rgba[i * 4] = r as u8;
            rgba[i * 4 + 1] = g as u8;
            rgba[i * 4 + 2] = b as u8;
            rgba[i * 4 + 3] = a as u8;
        }
        crate::qoi::encode_png(self.width as u32, self.height as u32, &rgba)
    }
}
