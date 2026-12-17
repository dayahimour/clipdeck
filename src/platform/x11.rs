//! Pure-Rust X11 Backend (`x11rb` — ZERO `libX11` / `libxcb` / `libXtst` C dependencies!).
//!
//! Single socket connection providing:
//! - 32-bit ARGB TrueColor translucent window (with automatic 24-bit square fallback when non-composited)
//! - Zero-copy `MIT-SHM` shared-memory framebuffer + `madvise(MADV_DONTNEED)` hibernation
//! - `XRandR` exact hardware refresh-rate detection (`60.11 Hz`, `120 Hz`, `144 Hz`, `240 Hz`)
//! - `XFixes` zero-polling clipboard event subscription
//! - `ICCCM` clipboard read/write + secret MIME filtering + ownership persistence (`SelectionRequest`)
//! - `XGrabKey` global shortcuts across CapsLock/NumLock + Arabic/AZERTY/QWERTY layouts
//! - `XTest` terminal-aware auto-paste (`Ctrl+Shift+V` for terminals, `Ctrl+V` elsewhere)

use std::collections::HashMap;
use std::os::fd::{AsRawFd, RawFd};
use std::ptr;

use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::randr::ConnectionExt as RandrExt;
use x11rb::protocol::render::{ConnectionExt as RenderExt, CreatePictureAux, PictType, Pictformat};
use x11rb::protocol::shm::{self, ConnectionExt as ShmExt};
use x11rb::protocol::xfixes::{self, ConnectionExt as XFixesExt, SelectionEventMask};
use x11rb::protocol::xkb::{self, ConnectionExt as XkbExt};
use x11rb::protocol::xproto::*;
use x11rb::protocol::xtest::ConnectionExt as XTestExt;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as WrapperExt;

use crate::config::normalize_shortcut;
use crate::platform::{is_secret_mime, is_terminal_class, ClipboardPayload, CursorKind, OwnedClipboard, X11Event};

const SHIFT_MASK: u16 = 1 << 0;
const LOCK_MASK: u16 = 1 << 1;
const CTRL_MASK: u16 = 1 << 2;
const MOD1_MASK: u16 = 1 << 3;
const MOD2_MASK: u16 = 1 << 4;
const MOD4_MASK: u16 = 1 << 6;
const RELEVANT_MODS: u16 = SHIFT_MASK | CTRL_MASK | MOD1_MASK | MOD4_MASK;
const LOCK_COMBOS: [u16; 4] = [0, LOCK_MASK, MOD2_MASK, LOCK_MASK | MOD2_MASK];

#[derive(Debug, Clone)]
pub struct ActiveWindowSnapshot {
    pub window_id: Window,
    pub wm_class: String,
    pub is_terminal: bool,
}

struct Atoms {
    clipboard: Atom,
    targets: Atom,
    utf8_string: Atom,
    text_plain_utf8: Atom,
    text_plain: Atom,
    string: Atom,
    image_png: Atom,
    incr: Atom,
    clipdeck_prop: Atom,
    net_active_window: Atom,
    net_wm_window_type: Atom,
    net_wm_window_type_dialog: Atom,
    net_wm_state: Atom,
    net_wm_state_above: Atom,
    net_wm_state_skip_taskbar: Atom,
    net_wm_state_skip_pager: Atom,
    motif_wm_hints: Atom,
    wm_class: Atom,
}

struct ShmBuffer {
    seg: shm::Seg,
    ptr: *mut u32,
    byte_len: usize,
    width: u16,
    height: u16,
}

impl ShmBuffer {
    fn create(conn: &RustConnection, width: u16, height: u16) -> Option<Self> {
        let byte_len = (width as usize) * (height as usize) * 4;
        let shmid = unsafe { libc::shmget(libc::IPC_PRIVATE, byte_len, libc::IPC_CREAT | 0o600) };
        if shmid < 0 {
            return None;
        }
        let ptr = unsafe { libc::shmat(shmid, ptr::null(), 0) };
        unsafe { libc::shmctl(shmid, libc::IPC_RMID, ptr::null_mut()) };
        if ptr == (-1isize as *mut libc::c_void) {
            return None;
        }
        let seg = conn.generate_id().ok()?;
        if conn.shm_attach(seg, shmid as u32, false).is_err() {
            unsafe { libc::shmdt(ptr) };
            return None;
        }
        Some(Self {
            seg,
            ptr: ptr.cast::<u32>(),
            byte_len,
            width,
            height,
        })
    }

    fn as_slice_mut(&mut self) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, (self.width as usize) * (self.height as usize)) }
    }

    fn advise_dontneed(&self) {
        unsafe {
            libc::madvise(self.ptr.cast(), self.byte_len, libc::MADV_DONTNEED);
        }
    }
}

impl Drop for ShmBuffer {
    fn drop(&mut self) {
        unsafe {
            libc::shmdt(self.ptr.cast());
        }
    }
}

pub struct X11Backend {
    conn: RustConnection,
    screen_num: usize,
    root: Window,
    atoms: Atoms,
    pub compositing: bool,
    pub refresh_hz: f64,
    pub popup_window: Window,
    depth: u8,
    gc: Gcontext,
    /// Double-buffered MIT-SHM ring: CPU paints into `back_idx` while Xorg composites the front buffer -> zero scroll flicker!
    shm_bufs: Option<[ShmBuffer; 2]>,
    shm_back: usize,
    shm_in_flight: [bool; 2],
    fallback_fb: Vec<u32>,
    width: u16,
    height: u16,
    pub visible: bool,
    pub disconnected: bool,
    pub win_x: i16,
    pub win_y: i16,
    cursors: [Cursor; 4], // Default (NONE = inherit system), Pointer, Text, Move
    cursor_theme: (String, u32),
    active_cursor: CursorKind,
    active_grabs: HashMap<(u8, u16), String>,
    last_bindings: Vec<(String, String)>,
    owned_clipboard: Option<OwnedClipboard>,
    pending_read_stage: Option<ReadStage>,
    incr_state: Option<IncrReceive>,
    min_keycode: u8,
    keysyms_per_keycode: usize,
    keysym_table: Vec<u32>,
    xkb_enabled: bool,
    xkb_keymap: Option<XkbKeymap>,
    xfixes_event_base: u8,
}

#[derive(Debug, Clone)]
pub struct XkbKeymap {
    pub first_key_sym: u8,
    pub types: Vec<xkb::KeyType>,
    pub syms: Vec<xkb::KeySymMap>,
}

impl XkbKeymap {
    /// Exact XKB specification lookup: resolves `(keycode, state)` -> `(active_keysym, base_group0_keysym)`.
    /// Handles all 4 layout groups (e.g. `dz,ara`), Shift, CapsLock, and AltGr (Mod5 / Level 3 & 4).
    pub fn resolve(&self, keycode: u8, state: u16) -> Option<(u32, u32)> {
        let idx = keycode.checked_sub(self.first_key_sym)? as usize;
        let sm = self.syms.get(idx)?;
        let n_groups = (sm.group_info & 0x0F) as usize;
        let width = sm.width as usize;
        if n_groups == 0 || width == 0 || sm.syms.is_empty() {
            return None;
        }
        let base_ks = sm.syms[0];
        let raw_group = ((state >> 13) & 0x03) as usize;
        let group = if raw_group < n_groups {
            raw_group
        } else {
            match (sm.group_info >> 6) & 0x03 {
                0 => raw_group % n_groups, // WrapIntoRange
                1 => n_groups - 1,         // ClampIntoRange
                _ => {
                    let redir = ((sm.group_info >> 4) & 0x03) as usize;
                    if redir < n_groups { redir } else { 0 }
                }
            }
        };

        let mods = state & 0xFF;
        let kt_idx = *sm.kt_index.get(group).unwrap_or(&0) as usize;
        let level = if let Some(kt) = self.types.get(kt_idx) {
            let eff = mods & u16::from(kt.mods_mask);
            kt.map
                .iter()
                .find(|e| e.active && u16::from(e.mods_mask) == eff)
                .map(|e| e.level as usize)
                .unwrap_or(0)
        } else {
            usize::from((state & SHIFT_MASK) != 0)
        };

        let sym_idx = group * width + level;
        let mut active_ks = sm
            .syms
            .get(sym_idx)
            .copied()
            .filter(|&k| k != 0)
            .or_else(|| sm.syms.get(group * width).copied().filter(|&k| k != 0))
            .unwrap_or(base_ks);

        // If CapsLock wasn't part of the key type's mask, apply standard Latin capitalization only
        if (state & LOCK_MASK) != 0 {
            let kt_handles_lock = self
                .types
                .get(kt_idx)
                .is_some_and(|kt| (u16::from(kt.mods_mask) & LOCK_MASK) != 0);
            if !kt_handles_lock && (0x0061..=0x007A).contains(&active_ks) {
                active_ks -= 0x20;
            }
        }
        Some((active_ks, base_ks))
    }
}

#[derive(Debug)]
struct IncrReceive {
    stage: ReadStage,
    property: Atom,
    buf: Vec<u8>,
    max_bytes: usize,
    aborted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadStage {
    Targets,
    Text,
    ImagePng,
}

fn intern(conn: &RustConnection, name: &[u8]) -> Atom {
    conn.intern_atom(false, name)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.atom)
        .unwrap_or(0)
}

impl X11Backend {
    pub fn connect(card_w: usize, card_h: usize, shadow_margin: usize) -> Result<Self, String> {
        let (conn, screen_num) = RustConnection::connect(None).map_err(|e| format!("X11 connect failed: {e}"))?;
        let screen = &conn.setup().roots[screen_num];
        let root = screen.root;

        let atoms = Atoms {
            clipboard: intern(&conn, b"CLIPBOARD"),
            targets: intern(&conn, b"TARGETS"),
            utf8_string: intern(&conn, b"UTF8_STRING"),
            text_plain_utf8: intern(&conn, b"text/plain;charset=utf-8"),
            text_plain: intern(&conn, b"text/plain"),
            string: AtomEnum::STRING.into(),
            image_png: intern(&conn, b"image/png"),
            incr: intern(&conn, b"INCR"),
            clipdeck_prop: intern(&conn, b"CLIPDECK_SEL"),
            net_active_window: intern(&conn, b"_NET_ACTIVE_WINDOW"),
            net_wm_window_type: intern(&conn, b"_NET_WM_WINDOW_TYPE"),
            net_wm_window_type_dialog: intern(&conn, b"_NET_WM_WINDOW_TYPE_DIALOG"),
            net_wm_state: intern(&conn, b"_NET_WM_STATE"),
            net_wm_state_above: intern(&conn, b"_NET_WM_STATE_ABOVE"),
            net_wm_state_skip_taskbar: intern(&conn, b"_NET_WM_STATE_SKIP_TASKBAR"),
            net_wm_state_skip_pager: intern(&conn, b"_NET_WM_STATE_SKIP_PAGER"),
            motif_wm_hints: intern(&conn, b"_MOTIF_WM_HINTS"),
            wm_class: AtomEnum::WM_CLASS.into(),
        };

        // Check compositor via EWMH `_NET_WM_CM_S<screen>`
        let cm_atom = intern(&conn, format!("_NET_WM_CM_S{screen_num}").as_bytes());
        let has_cm = cm_atom != 0
            && conn
                .get_selection_owner(cm_atom)
                .ok()
                .and_then(|c| c.reply().ok())
                .is_some_and(|r| r.owner != 0);

        let argb_visual = if has_cm { find_argb32_visual(&conn, screen) } else { None };
        let compositing = argb_visual.is_some();
        let (depth, visual) = argb_visual.unwrap_or((screen.root_depth, screen.root_visual));

        let margin = if compositing { shadow_margin } else { 0 };
        let width = (card_w + 2 * margin) as u16;
        let height = (card_h + 2 * margin) as u16;

        // Subscribe to XFixes CLIPBOARD selection changes (zero polling!)
        let mut xfixes_event_base = 0u8;
        if let Ok(Some(ext)) = conn.extension_information(xfixes::X11_EXTENSION_NAME) {
            xfixes_event_base = ext.first_event;
            let _ = conn.xfixes_query_version(5, 0).ok().and_then(|c| c.reply().ok());
            let _ = conn.xfixes_select_selection_input(
                root,
                atoms.clipboard,
                SelectionEventMask::SET_SELECTION_OWNER,
            );
        }

        // Query monitor refresh rate via XRandR
        let refresh_hz = query_refresh_hz(&conn, root).unwrap_or(60.0);

        // Negotiate XKEYBOARD (XKB) extension so X11 delivers real active layout groups
        // (bits 13..14 in KeyPress.state) for Arabic, French AZERTY, English, and all multi-layout configs!
        let mut xkb_enabled = false;
        let mut xkb_keymap: Option<XkbKeymap> = None;
        if let Some(rep) = conn.xkb_use_extension(1, 0).ok().and_then(|c| c.reply().ok()) {
            if rep.supported {
                xkb_enabled = true;
                let nkn = xkb::EventType::NEW_KEYBOARD_NOTIFY | xkb::EventType::MAP_NOTIFY;
                let parts = xkb::MapPart::KEY_TYPES | xkb::MapPart::KEY_SYMS;
                let aux = xkb::SelectEventsAux::new();
                let _ = conn.xkb_select_events(
                    xkb::ID::USE_CORE_KBD.into(),
                    xkb::EventType::from(0u16),
                    nkn,
                    parts,
                    parts,
                    &aux,
                );
                xkb_keymap = fetch_xkb_keymap(&conn);
            }
        }

        // Fetch core keyboard mapping table (fallback + hotkey reverse lookup)
        let min_kc = conn.setup().min_keycode;
        let max_kc = conn.setup().max_keycode;
        let count = max_kc.saturating_sub(min_kc).saturating_add(1);
        let (keysyms_per_keycode, keysym_table) = conn
            .get_keyboard_mapping(min_kc, count)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| (r.keysyms_per_keycode as usize, r.keysyms))
            .unwrap_or((1, Vec::new()));

        // Create colormap + borderless floating popup window
        let colormap = conn.generate_id().map_err(|e| e.to_string())?;
        conn.create_colormap(ColormapAlloc::NONE, colormap, root, visual)
            .map_err(|e| e.to_string())?;

        let popup_window = conn.generate_id().map_err(|e| e.to_string())?;
        // background_pixmap(NONE) prevents Xorg from ever clearing the window to black/transparent before repaint (zero flicker!)
        let win_aux = CreateWindowAux::new()
            .background_pixmap(x11rb::NONE)
            .border_pixel(0)
            .colormap(colormap)
            .event_mask(
                EventMask::EXPOSURE
                    | EventMask::KEY_PRESS
                    | EventMask::KEY_RELEASE
                    | EventMask::BUTTON_PRESS
                    | EventMask::BUTTON_RELEASE
                    | EventMask::POINTER_MOTION
                    | EventMask::LEAVE_WINDOW
                    | EventMask::FOCUS_CHANGE
                    | EventMask::PROPERTY_CHANGE,
            );
        conn.create_window(
            depth,
            popup_window,
            root,
            200,
            150,
            width,
            height,
            0,
            WindowClass::INPUT_OUTPUT,
            visual,
            &win_aux,
        )
        .map_err(|e| e.to_string())?;

        // Set WM_CLASS = "clipdeck\0ClipDeck\0" & frameless hints
        let _ = conn.change_property8(
            PropMode::REPLACE,
            popup_window,
            atoms.wm_class,
            AtomEnum::STRING,
            b"clipdeck\0ClipDeck\0",
        );
        let _ = conn.change_property8(
            PropMode::REPLACE,
            popup_window,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            b"ClipDeck",
        );
        // Motif frameless hint: flags=2 (decorations), decorations=0
        if atoms.motif_wm_hints != 0 {
            let hints: [u32; 5] = [2, 0, 0, 0, 0];
            let _ = conn.change_property32(
                PropMode::REPLACE,
                popup_window,
                atoms.motif_wm_hints,
                atoms.motif_wm_hints,
                &hints,
            );
        }
        if atoms.net_wm_window_type != 0 && atoms.net_wm_window_type_dialog != 0 {
            let _ = conn.change_property32(
                PropMode::REPLACE,
                popup_window,
                atoms.net_wm_window_type,
                AtomEnum::ATOM,
                &[atoms.net_wm_window_type_dialog],
            );
        }
        if atoms.net_wm_state != 0 {
            let states = [
                atoms.net_wm_state_above,
                atoms.net_wm_state_skip_taskbar,
                atoms.net_wm_state_skip_pager,
            ];
            let _ = conn.change_property32(
                PropMode::REPLACE,
                popup_window,
                atoms.net_wm_state,
                AtomEnum::ATOM,
                &states,
            );
        }

        let gc = conn.generate_id().map_err(|e| e.to_string())?;
        conn.create_gc(gc, popup_window, &CreateGCAux::new())
            .map_err(|e| e.to_string())?;

        // Load native system Xcursor theme cursors via XRender (zero libXcursor .so!).
        // Automatically tracks the desktop's active theme & size (e.g. DMZ-Black, Breeze, Adwaita, Bibata).
        let cursor_theme = detect_xcursor_theme_and_size(&conn, root);
        let cursors = load_x11_cursors(&conn, root, &cursor_theme.0, cursor_theme.1);

        // Attach DOUBLE-BUFFERED MIT-SHM shared-memory ring (tear-free & flicker-free scrolling!)
        let has_shm = conn
            .shm_query_version()
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some();
        let shm_bufs = if has_shm {
            match (ShmBuffer::create(&conn, width, height), ShmBuffer::create(&conn, width, height)) {
                (Some(a), Some(b)) => Some([a, b]),
                _ => None,
            }
        } else {
            None
        };
        let fallback_fb = if shm_bufs.is_none() {
            vec![0u32; (width as usize) * (height as usize)]
        } else {
            Vec::new()
        };

        let _ = conn.flush();

        Ok(Self {
            conn,
            screen_num,
            root,
            atoms,
            compositing,
            refresh_hz,
            popup_window,
            depth,
            gc,
            shm_bufs,
            shm_back: 0,
            shm_in_flight: [false, false],
            fallback_fb,
            width,
            height,
            visible: false,
            disconnected: false,
            win_x: 200,
            win_y: 150,
            cursors,
            cursor_theme,
            active_cursor: CursorKind::Default,
            active_grabs: HashMap::new(),
            last_bindings: Vec::new(),
            owned_clipboard: None,
            pending_read_stage: None,
            incr_state: None,
            min_keycode: min_kc,
            keysyms_per_keycode,
            keysym_table,
            xkb_enabled,
            xkb_keymap,
            xfixes_event_base,
        })
    }

    pub fn fd(&self) -> RawFd {
        self.conn.stream().as_raw_fd()
    }

    /// Update the hardware X11 mouse cursor using the OS system cursor theme (deduplicated).
    pub fn set_cursor(&mut self, kind: CursorKind) {
        if kind == self.active_cursor {
            return;
        }
        self.active_cursor = kind;
        let cid = match kind {
            CursorKind::Default => x11rb::NONE,
            CursorKind::Pointer => self.cursors[1],
            CursorKind::Text => self.cursors[2],
            CursorKind::Move => self.cursors[3],
        };
        let _ = self.conn.change_window_attributes(
            self.popup_window,
            &ChangeWindowAttributesAux::new().cursor(cid),
        );
        let _ = self.conn.flush();
    }

    /// Automatically reload system Xcursor theme if the user switched cursor themes in desktop settings.
    fn sync_system_cursors(&mut self) {
        let current = detect_xcursor_theme_and_size(&self.conn, self.root);
        if current == self.cursor_theme {
            return;
        }
        for &cid in &self.cursors {
            if cid != 0 {
                let _ = self.conn.free_cursor(cid);
            }
        }
        self.cursors = load_x11_cursors(&self.conn, self.root, &current.0, current.1);
        self.cursor_theme = current;
        self.active_cursor = CursorKind::Default;
        let _ = self.conn.change_window_attributes(
            self.popup_window,
            &ChangeWindowAttributesAux::new().cursor(x11rb::NONE),
        );
    }

    pub fn framebuffer_mut(&mut self) -> &mut [u32] {
        if let Some(ref mut bufs) = self.shm_bufs {
            // If Xorg hasn't yet returned ShmCompletion for this back buffer, sync briefly (~40 us)
            // so CPU NEVER writes over a buffer while Xorg/xfwm4 is reading it!
            if self.shm_in_flight[self.shm_back] {
                let _ = self.conn.get_input_focus().ok().and_then(|c| c.reply().ok());
                self.shm_in_flight[self.shm_back] = false;
            }
            bufs[self.shm_back].as_slice_mut()
        } else {
            &mut self.fallback_fb
        }
    }

    /// Blit back framebuffer to X11 window via tear-free double-buffered `MIT-SHM` + `ShmCompletion`.
    pub fn present(&mut self) {
        if let Some(ref bufs) = self.shm_bufs {
            let idx = self.shm_back;
            let seg = bufs[idx].seg;
            self.shm_in_flight[idx] = true;
            let _ = self.conn.shm_put_image(
                self.popup_window,
                self.gc,
                self.width,
                self.height,
                0,
                0,
                self.width,
                self.height,
                0,
                0,
                self.depth,
                ImageFormat::Z_PIXMAP.into(),
                true, // send_event -> delivers ShmCompletion when Xorg finishes reading `seg`
                seg,
                0,
            );
            self.shm_back ^= 1;
        } else {
            let bytes: &[u8] = unsafe {
                std::slice::from_raw_parts(
                    self.fallback_fb.as_ptr().cast::<u8>(),
                    self.fallback_fb.len() * 4,
                )
            };
            let _ = self.conn.put_image(
                ImageFormat::Z_PIXMAP,
                self.popup_window,
                self.gc,
                self.width,
                self.height,
                0,
                0,
                0,
                self.depth,
                bytes,
            );
        }
        let _ = self.conn.flush();
    }

    pub fn hibernate_framebuffer(&mut self) {
        if let Some(ref bufs) = self.shm_bufs {
            let _ = self.conn.get_input_focus().ok().and_then(|c| c.reply().ok());
            self.shm_in_flight = [false, false];
            bufs[0].advise_dontneed();
            bufs[1].advise_dontneed();
        }
    }

    pub fn show_popup(&mut self, position_mode: &str, margin: i32) {
        self.sync_system_cursors();
        let screen = &self.conn.setup().roots[self.screen_num];
        let sw = screen.width_in_pixels as i32;
        let sh = screen.height_in_pixels as i32;
        let w = self.width as i32;
        let h = self.height as i32;

        let (mut x, mut y) = match position_mode {
            "center" => ((sw - w) / 2, (sh - h) / 2),
            "top_center" => ((sw - w) / 2, (sh as f32 * 0.12) as i32),
            _ => {
                if let Some(ptr) = self.conn.query_pointer(self.root).ok().and_then(|c| c.reply().ok()) {
                    let px = ptr.root_x as i32;
                    let py = ptr.root_y as i32;
                    let cx = px - w / 2;
                    let mut cy = py + 12 - margin;
                    if cy + h > sh {
                        cy = py - h - 8 + margin;
                    }
                    (cx, cy)
                } else {
                    ((sw - w) / 2, (sh - h) / 2)
                }
            }
        };
        let pad = 10;
        let min_x = pad - margin;
        let max_x = (sw - pad - w + margin).max(min_x);
        let min_y = pad - margin;
        let max_y = (sh - pad - h + margin).max(min_y);
        x = x.clamp(min_x, max_x);
        y = y.clamp(min_y, max_y);
        self.win_x = x as i16;
        self.win_y = y as i16;

        // Re-apply EWMH floating/above/skip-taskbar states before every map because ICCCM/EWMH WMs
        // (including xfwm4) strip _NET_WM_STATE when a window is unmapped/withdrawn!
        if self.atoms.net_wm_state != 0 {
            let states = [
                self.atoms.net_wm_state_above,
                self.atoms.net_wm_state_skip_taskbar,
                self.atoms.net_wm_state_skip_pager,
            ];
            let _ = self.conn.change_property32(
                PropMode::REPLACE,
                self.popup_window,
                self.atoms.net_wm_state,
                AtomEnum::ATOM,
                &states,
            );
        }

        let _ = self.conn.configure_window(
            self.popup_window,
            &ConfigureWindowAux::new().x(x).y(y).stack_mode(StackMode::ABOVE),
        );
        let _ = self.conn.map_window(self.popup_window);
        // Send EWMH _NET_ACTIVE_WINDOW ClientMessage (source=2 pager/user action) so WMs never
        // bury the popup behind Chrome/VSCode due to focus-stealing prevention.
        if self.atoms.net_active_window != 0 {
            let ev = ClientMessageEvent::new(
                32,
                self.popup_window,
                self.atoms.net_active_window,
                [2u32, x11rb::CURRENT_TIME, 0, 0, 0],
            );
            let _ = self.conn.send_event(
                false,
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                ev,
            );
        }
        let _ = self.conn.set_input_focus(InputFocus::POINTER_ROOT, self.popup_window, x11rb::CURRENT_TIME);
        let _ = self.conn.flush();
        self.visible = true;
    }

    pub fn move_popup(&mut self, x: i32, y: i32) {
        self.win_x = x as i16;
        self.win_y = y as i16;
        let _ = self.conn.configure_window(self.popup_window, &ConfigureWindowAux::new().x(x).y(y));
        let _ = self.conn.flush();
    }

    pub fn hide_popup(&mut self) {
        if !self.visible {
            return;
        }
        let _ = self.conn.unmap_window(self.popup_window);
        // ICCCM XWithdrawWindow protocol: notify WM cleanly so re-mapping always restores stacking & focus
        let unmap_ev = UnmapNotifyEvent {
            response_type: UNMAP_NOTIFY_EVENT,
            sequence: 0,
            event: self.root,
            window: self.popup_window,
            from_configure: false,
        };
        let _ = self.conn.send_event(
            false,
            self.root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            unmap_ev,
        );
        let _ = self.conn.flush();
        self.visible = false;
    }

    // ------------------------------------------------------------------ global hotkeys
    pub fn bind_hotkeys(&mut self, bindings: &[(&str, &str)]) {
        self.ungrab_all();
        self.last_bindings = bindings
            .iter()
            .map(|&(a, s)| (a.to_string(), s.to_string()))
            .collect();
        self.apply_saved_bindings();
    }

    fn apply_saved_bindings(&mut self) {
        let bindings = self.last_bindings.clone();
        for (action, shortcut) in bindings {
            if shortcut.trim().is_empty() {
                continue;
            }
            if let Some((mods, keysym)) = parse_shortcut_x11(&shortcut) {
                if let Some(kc) = self.keysym_to_keycode(keysym) {
                    for &lock in &LOCK_COMBOS {
                        let _ = self.conn.grab_key(
                            false,
                            self.root,
                            ModMask::from(mods | lock),
                            kc,
                            GrabMode::ASYNC,
                            GrabMode::ASYNC,
                        );
                    }
                    self.active_grabs.insert((kc, mods), action);
                }
            }
        }
        let _ = self.conn.flush();
    }

    pub fn ungrab_all(&mut self) {
        for &(kc, mods) in self.active_grabs.keys() {
            for &lock in &LOCK_COMBOS {
                let _ = self.conn.ungrab_key(kc, self.root, ModMask::from(mods | lock));
            }
        }
        self.active_grabs.clear();
        self.last_bindings.clear();
        let _ = self.conn.flush();
    }

    fn keysym_to_keycode(&self, target: u32) -> Option<u8> {
        let per = self.keysyms_per_keycode.max(1);
        for (idx, chunk) in self.keysym_table.chunks(per).enumerate() {
            if chunk.iter().take(4).any(|&ks| ks == target) {
                return Some(self.min_keycode.saturating_add(idx as u8));
            }
        }
        None
    }

    /// Reload both XKB and core keyboard mappings when layouts change dynamically (e.g. `setxkbmap`).
    pub fn reload_keymap(&mut self) {
        if self.xkb_enabled {
            self.xkb_keymap = fetch_xkb_keymap(&self.conn);
        }
        let min_kc = self.conn.setup().min_keycode;
        let max_kc = self.conn.setup().max_keycode;
        let count = max_kc.saturating_sub(min_kc).saturating_add(1);
        if let Some(r) = self.conn.get_keyboard_mapping(min_kc, count).ok().and_then(|c| c.reply().ok()) {
            self.min_keycode = min_kc;
            self.keysyms_per_keycode = r.keysyms_per_keycode as usize;
            self.keysym_table = r.keysyms;
        }
    }

    /// Resolve hardware keycode -> `(active_keysym, base_latin_keysym)` so both Arabic/AZERTY typing
    /// AND layout-independent physical shortcuts work seamlessly across all XKB groups!
    pub fn resolve_keycode(&self, keycode: u8, state: u16) -> (u32, u32) {
        if let Some(ref xkb) = self.xkb_keymap {
            if let Some(pair) = xkb.resolve(keycode, state) {
                return pair;
            }
        }
        let per = self.keysyms_per_keycode.max(1);
        let row_idx = keycode.saturating_sub(self.min_keycode) as usize;
        let start = row_idx * per;
        if start >= self.keysym_table.len() {
            return (0, 0);
        }
        let row = &self.keysym_table[start..(start + per).min(self.keysym_table.len())];
        let base_ks = row.first().copied().unwrap_or(0);
        let shift = (state & SHIFT_MASK) != 0;
        let group = ((state >> 13) & 0x03) as usize;
        let idx = group * 2 + usize::from(shift);
        let active_ks = row
            .get(idx)
            .copied()
            .filter(|&k| k != 0)
            .or_else(|| row.get(usize::from(shift)).copied().filter(|&k| k != 0))
            .unwrap_or(base_ks);
        (active_ks, base_ks)
    }

    // ------------------------------------------------------------------ clipboard read/write
    pub fn request_clipboard_targets(&mut self) {
        // Ignore if WE already own the clipboard
        if let Some(owner) = self.conn.get_selection_owner(self.atoms.clipboard).ok().and_then(|c| c.reply().ok()) {
            if owner.owner == 0 || owner.owner == self.popup_window {
                return;
            }
        }
        self.pending_read_stage = Some(ReadStage::Targets);
        let _ = self.conn.convert_selection(
            self.popup_window,
            self.atoms.clipboard,
            self.atoms.targets,
            self.atoms.clipdeck_prop,
            x11rb::CURRENT_TIME,
        );
        let _ = self.conn.flush();
    }

    pub fn set_clipboard_text(&mut self, text: String) {
        self.owned_clipboard = Some(OwnedClipboard::Text(text));
        let _ = self.conn.set_selection_owner(self.popup_window, self.atoms.clipboard, x11rb::CURRENT_TIME);
        let _ = self.conn.flush();
    }

    pub fn set_clipboard_png(&mut self, png: Vec<u8>) {
        self.owned_clipboard = Some(OwnedClipboard::Png(png));
        let _ = self.conn.set_selection_owner(self.popup_window, self.atoms.clipboard, x11rb::CURRENT_TIME);
        let _ = self.conn.flush();
    }

    fn handle_selection_request(&self, req: &SelectionRequestEvent) {
        let prop = if req.property == 0 { req.target } else { req.property };
        let mut answered = false;

        if let Some(ref owned) = self.owned_clipboard {
            if req.target == self.atoms.targets {
                let mut list = vec![self.atoms.targets];
                match owned {
                    OwnedClipboard::Text(_) => {
                        list.push(self.atoms.utf8_string);
                        list.push(self.atoms.text_plain_utf8);
                        list.push(self.atoms.text_plain);
                        list.push(self.atoms.string);
                    }
                    OwnedClipboard::Png(_) => {
                        list.push(self.atoms.image_png);
                    }
                }
                if self.conn.change_property32(PropMode::REPLACE, req.requestor, prop, AtomEnum::ATOM, &list).is_ok() {
                    answered = true;
                }
            } else {
                match owned {
                    OwnedClipboard::Text(s)
                        if req.target == self.atoms.utf8_string
                            || req.target == self.atoms.text_plain_utf8
                            || req.target == self.atoms.text_plain
                            || req.target == self.atoms.string =>
                    {
                        if self.conn.change_property8(PropMode::REPLACE, req.requestor, prop, req.target, s.as_bytes()).is_ok() {
                            answered = true;
                        }
                    }
                    OwnedClipboard::Png(bytes) if req.target == self.atoms.image_png => {
                        if self.conn.change_property8(PropMode::REPLACE, req.requestor, prop, req.target, bytes).is_ok() {
                            answered = true;
                        }
                    }
                    _ => {}
                }
            }
        }

        let notify = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: req.time,
            requestor: req.requestor,
            selection: req.selection,
            target: req.target,
            property: if answered { prop } else { 0 },
        };
        let _ = self.conn.send_event(false, req.requestor, EventMask::NO_EVENT, notify);
        let _ = self.conn.flush();
    }

    fn handle_selection_notify(&mut self, ev: &SelectionNotifyEvent, save_images: bool, max_text_bytes: usize, max_img_bytes: usize) -> Option<X11Event> {
        let stage = self.pending_read_stage.take()?;
        if ev.property == 0 {
            return None;
        }
        let max_len = match stage {
            ReadStage::Targets => 65_536,
            ReadStage::Text => max_text_bytes.min(20 * 1024 * 1024) as u32,
            ReadStage::ImagePng => max_img_bytes.min(100 * 1024 * 1024) as u32,
        };
        let reply = self
            .conn
            .get_property(true, self.popup_window, ev.property, AtomEnum::ANY, 0, max_len / 4 + 1)
            .ok()
            .and_then(|c| c.reply().ok())?;

        if reply.type_ == self.atoms.incr {
            // Begin non-blocking ICCCM INCR chunked reception (handles multi-MB text / 4K PNGs!)
            self.incr_state = Some(IncrReceive {
                stage,
                property: ev.property,
                buf: Vec::with_capacity(65_536),
                max_bytes: match stage {
                    ReadStage::Text => max_text_bytes,
                    ReadStage::ImagePng => max_img_bytes,
                    ReadStage::Targets => 65_536,
                },
                aborted: false,
            });
            let _ = self.conn.delete_property(self.popup_window, ev.property);
            let _ = self.conn.flush();
            return None;
        }

        match stage {
            ReadStage::Targets => {
                let target_atoms: Vec<Atom> = reply.value32().map(|it| it.collect()).unwrap_or_default();
                let mut names = Vec::with_capacity(target_atoms.len());
                for &a in &target_atoms {
                    if let Some(r) = self.conn.get_atom_name(a).ok().and_then(|c| c.reply().ok()) {
                        names.push(String::from_utf8_lossy(&r.name).to_string());
                    }
                }
                if is_secret_mime(&names) {
                    return Some(X11Event::SecretSkipped);
                }
                if save_images && target_atoms.contains(&self.atoms.image_png) {
                    self.pending_read_stage = Some(ReadStage::ImagePng);
                    let _ = self.conn.convert_selection(
                        self.popup_window,
                        self.atoms.clipboard,
                        self.atoms.image_png,
                        self.atoms.clipdeck_prop,
                        x11rb::CURRENT_TIME,
                    );
                    let _ = self.conn.flush();
                    return None;
                }
                let text_target = [
                    self.atoms.utf8_string,
                    self.atoms.text_plain_utf8,
                    self.atoms.text_plain,
                    self.atoms.string,
                ]
                .into_iter()
                .find(|t| *t != 0 && target_atoms.contains(t));
                if let Some(t) = text_target {
                    self.pending_read_stage = Some(ReadStage::Text);
                    let _ = self.conn.convert_selection(
                        self.popup_window,
                        self.atoms.clipboard,
                        t,
                        self.atoms.clipdeck_prop,
                        x11rb::CURRENT_TIME,
                    );
                    let _ = self.conn.flush();
                }
                None
            }
            ReadStage::Text => {
                if reply.value.is_empty() || reply.value.len() > max_text_bytes {
                    return None;
                }
                let text = String::from_utf8_lossy(&reply.value).into_owned();
                Some(X11Event::ClipboardCaptured(ClipboardPayload::Text(text)))
            }
            ReadStage::ImagePng => {
                if reply.value.is_empty() || reply.value.len() > max_img_bytes {
                    return None;
                }
                Some(X11Event::ClipboardCaptured(ClipboardPayload::Png(reply.value)))
            }
        }
    }

    // ------------------------------------------------------------------ active window & XTest paste
    pub fn capture_active_window(&self) -> Option<ActiveWindowSnapshot> {
        let reply = self
            .conn
            .get_property(false, self.root, self.atoms.net_active_window, AtomEnum::WINDOW, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        let win_id = reply.value32()?.next()?;
        if win_id == 0 || win_id == self.popup_window {
            return None;
        }
        let wm_class = self
            .conn
            .get_property(false, win_id, self.atoms.wm_class, AtomEnum::STRING, 0, 128)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| {
                r.value
                    .split(|&b| b == 0)
                    .filter(|s| !s.is_empty())
                    .map(|s| String::from_utf8_lossy(s).to_string())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        Some(ActiveWindowSnapshot {
            window_id: win_id,
            is_terminal: is_terminal_class(&wm_class),
            wm_class,
        })
    }

    pub fn restore_focus(&self, snap: &ActiveWindowSnapshot) {
        let ev = ClientMessageEvent::new(
            32,
            snap.window_id,
            self.atoms.net_active_window,
            [2u32, 0, 0, 0, 0],
        );
        let _ = self.conn.send_event(
            false,
            self.root,
            EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT,
            ev,
        );
        let _ = self.conn.flush();
    }

    pub fn send_paste_keys(&self, is_terminal: bool) {
        // Release any physically held modifiers first
        if let Some(km) = self.conn.query_keymap().ok().and_then(|c| c.reply().ok()) {
            for ks in [0xFFEB, 0xFFEC, 0xFFE9, 0xFFEA, 0xFFE1, 0xFFE2, 0xFFE3, 0xFFE4] {
                if let Some(kc) = self.keysym_to_keycode(ks) {
                    let byte = km.keys[(kc / 8) as usize];
                    if (byte & (1 << (kc % 8))) != 0 {
                        let _ = self.conn.xtest_fake_input(KEY_RELEASE_EVENT, kc, 0, self.root, 0, 0, 0);
                    }
                }
            }
        }
        let Some(ctrl) = self.keysym_to_keycode(0xFFE3) else { return };
        let Some(v_kc) = self.keysym_to_keycode(b'v' as u32) else { return };
        let shift = if is_terminal { self.keysym_to_keycode(0xFFE1) } else { None };

        let _ = self.conn.xtest_fake_input(KEY_PRESS_EVENT, ctrl, 0, self.root, 0, 0, 0);
        if let Some(sh) = shift {
            let _ = self.conn.xtest_fake_input(KEY_PRESS_EVENT, sh, 0, self.root, 0, 0, 0);
        }
        let _ = self.conn.xtest_fake_input(KEY_PRESS_EVENT, v_kc, 0, self.root, 0, 0, 0);
        let _ = self.conn.xtest_fake_input(KEY_RELEASE_EVENT, v_kc, 0, self.root, 0, 0, 0);
        if let Some(sh) = shift {
            let _ = self.conn.xtest_fake_input(KEY_RELEASE_EVENT, sh, 0, self.root, 0, 0, 0);
        }
        let _ = self.conn.xtest_fake_input(KEY_RELEASE_EVENT, ctrl, 0, self.root, 0, 0, 0);
        let _ = self.conn.flush();
    }

    /// Non-blocking drain of all queued X11 events (sets `self.disconnected` on X server disconnect).
    pub fn poll_events(&mut self, save_images: bool, max_text_bytes: usize, max_img_bytes: usize) -> Vec<X11Event> {
        let mut out = Vec::new();
        loop {
            let ev = match self.conn.poll_for_event() {
                Ok(Some(e)) => e,
                Ok(None) => break,
                Err(_) => {
                    self.disconnected = true;
                    break;
                }
            };
            match ev {
                Event::ShmCompletion(comp) => {
                    if let Some(ref bufs) = self.shm_bufs {
                        if comp.shmseg == bufs[0].seg {
                            self.shm_in_flight[0] = false;
                        } else if comp.shmseg == bufs[1].seg {
                            self.shm_in_flight[1] = false;
                        }
                    }
                }
                Event::LeaveNotify(_) => {
                    out.push(X11Event::PointerLeave);
                }
                Event::KeyPress(k) => {
                    let mods = u16::from(k.state) & RELEVANT_MODS;
                    if let Some(act) = self.active_grabs.get(&(k.detail, mods)) {
                        out.push(X11Event::GlobalHotkey(act.clone()));
                        continue;
                    }
                    let (active_ks, base_ks) = self.resolve_keycode(k.detail, u16::from(k.state));
                    let ch = if (mods & (CTRL_MASK | MOD1_MASK | MOD4_MASK)) == 0 {
                        keysym_to_char(active_ks)
                    } else {
                        None
                    };
                    out.push(X11Event::KeyPress {
                        keycode: k.detail,
                        state: u16::from(k.state),
                        keysym: if active_ks != 0 { active_ks } else { base_ks },
                        text_char: ch,
                    });
                }
                Event::KeyRelease(k) => {
                    let (active_ks, _) = self.resolve_keycode(k.detail, u16::from(k.state));
                    out.push(X11Event::KeyRelease {
                        keycode: k.detail,
                        keysym: active_ks,
                    });
                }
                Event::ButtonPress(b) => out.push(X11Event::ButtonPress {
                    x: b.event_x as i32,
                    y: b.event_y as i32,
                    root_x: b.root_x as i32,
                    root_y: b.root_y as i32,
                    button: b.detail,
                    state: u16::from(b.state),
                }),
                Event::ButtonRelease(b) => out.push(X11Event::ButtonRelease {
                    x: b.event_x as i32,
                    y: b.event_y as i32,
                    button: b.detail,
                    state: u16::from(b.state),
                }),
                Event::MotionNotify(m) => out.push(X11Event::Motion {
                    x: m.event_x as i32,
                    y: m.event_y as i32,
                    root_x: m.root_x as i32,
                    root_y: m.root_y as i32,
                }),
                Event::Expose(e) if e.count == 0 => out.push(X11Event::Expose),
                Event::FocusOut(f) => {
                    if f.mode == NotifyMode::NORMAL {
                        out.push(X11Event::FocusOut);
                    }
                }
                Event::XfixesSelectionNotify(sn) if sn.selection == self.atoms.clipboard => {
                    if sn.owner != self.popup_window && sn.owner != 0 {
                        out.push(X11Event::ClipboardOwnerChanged);
                    }
                }
                Event::SelectionNotify(sn) => {
                    if let Some(ev) = self.handle_selection_notify(&sn, save_images, max_text_bytes, max_img_bytes) {
                        out.push(ev);
                    }
                }
                Event::SelectionRequest(req) => {
                    self.handle_selection_request(&req);
                }
                Event::SelectionClear(sc) if sc.selection == self.atoms.clipboard => {
                    self.owned_clipboard = None;
                }
                Event::PropertyNotify(pn)
                    if pn.window == self.popup_window && pn.state == Property::NEW_VALUE =>
                {
                    if let Some(mut incr) = self.incr_state.take() {
                        if pn.atom == incr.property {
                            if let Ok(Some(reply)) = self
                                .conn
                                .get_property(true, self.popup_window, incr.property, AtomEnum::ANY, 0, 262_144)
                                .map(|c| c.reply().ok())
                            {
                                if reply.value.is_empty() {
                                    // Zero-length chunk marks completion of ICCCM INCR transfer!
                                    if !incr.aborted && !incr.buf.is_empty() {
                                        match incr.stage {
                                            ReadStage::Text => {
                                                let s = String::from_utf8_lossy(&incr.buf).into_owned();
                                                out.push(X11Event::ClipboardCaptured(ClipboardPayload::Text(s)));
                                            }
                                            ReadStage::ImagePng => {
                                                out.push(X11Event::ClipboardCaptured(ClipboardPayload::Png(incr.buf)));
                                            }
                                            ReadStage::Targets => {}
                                        }
                                    }
                                } else {
                                    if !incr.aborted {
                                        if incr.buf.len() + reply.value.len() > incr.max_bytes {
                                            incr.aborted = true;
                                            incr.buf.clear();
                                            incr.buf.shrink_to_fit();
                                        } else {
                                            incr.buf.extend_from_slice(&reply.value);
                                        }
                                    }
                                    self.incr_state = Some(incr);
                                }
                            } else {
                                self.incr_state = Some(incr);
                            }
                        } else {
                            self.incr_state = Some(incr);
                        }
                    }
                }
                Event::MappingNotify(_) | Event::XkbNewKeyboardNotify(_) | Event::XkbMapNotify(_) => {
                    self.reload_keymap();
                    if !self.last_bindings.is_empty() {
                        for &(kc, mods) in self.active_grabs.keys() {
                            for &lock in &LOCK_COMBOS {
                                let _ = self.conn.ungrab_key(kc, self.root, ModMask::from(mods | lock));
                            }
                        }
                        self.active_grabs.clear();
                        self.apply_saved_bindings();
                    }
                }
                _ => {
                    let _ = self.xfixes_event_base;
                }
            }
        }
        out
    }
}

fn detect_xcursor_theme_and_size(conn: &RustConnection, root: Window) -> (String, u32) {
    let mut theme: Option<String> = None;
    let mut size: Option<u32> = None;

    // 1. Authoritative X11 RESOURCE_MANAGER property (maintained live by XFCE xfsettingsd, KDE, GNOME, i3)
    if let Some(rep) = conn
        .get_property(false, root, AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING, 0, 16384)
        .ok()
        .and_then(|c| c.reply().ok())
    {
        let raw = String::from_utf8_lossy(&rep.value);
        for line in raw.lines() {
            if let Some((k, v)) = line.split_once(':') {
                let key = k.trim();
                let val = v.trim();
                if key == "Xcursor.theme" && !val.is_empty() {
                    theme = Some(val.to_string());
                } else if key == "Xcursor.size" {
                    if let Ok(n) = val.parse::<u32>() {
                        if (12..=128).contains(&n) {
                            size = Some(n);
                        }
                    }
                }
            }
        }
    }

    // 2. Environment variable overrides
    if theme.is_none() {
        if let Ok(v) = std::env::var("XCURSOR_THEME") {
            let t = v.trim();
            if !t.is_empty() {
                theme = Some(t.to_string());
            }
        }
    }
    if size.is_none() {
        if let Ok(v) = std::env::var("XCURSOR_SIZE") {
            if let Ok(n) = v.trim().parse::<u32>() {
                if (12..=128).contains(&n) {
                    size = Some(n);
                }
            }
        }
    }

    // 3. Fallback: XFCE xsettings.xml & GTK settings.ini
    if theme.is_none() || size.is_none() {
        let cfg_root = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|s| !s.is_empty())
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| crate::paths::home_dir().join(".config"));
        if let Ok(raw) = std::fs::read_to_string(cfg_root.join("xfce4/xfconf/xfce-perchannel-xml/xsettings.xml")) {
            if theme.is_none() {
                if let Some(v) = extract_xml_prop(&raw, "CursorThemeName") {
                    if !v.is_empty() {
                        theme = Some(v);
                    }
                }
            }
            if size.is_none() {
                if let Some(v) = extract_xml_prop(&raw, "CursorThemeSize") {
                    if let Ok(n) = v.parse::<u32>() {
                        if (12..=128).contains(&n) {
                            size = Some(n);
                        }
                    }
                }
            }
        }
        for rel in ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"] {
            if theme.is_some() && size.is_some() {
                break;
            }
            if let Ok(raw) = std::fs::read_to_string(cfg_root.join(rel)) {
                for line in raw.lines() {
                    let t = line.trim();
                    if theme.is_none() {
                        if let Some(rest) = t.strip_prefix("gtk-cursor-theme-name") {
                            if let Some((_, val)) = rest.split_once('=') {
                                let v = val.trim();
                                if !v.is_empty() {
                                    theme = Some(v.to_string());
                                }
                            }
                        }
                    }
                    if size.is_none() {
                        if let Some(rest) = t.strip_prefix("gtk-cursor-theme-size") {
                            if let Some((_, val)) = rest.split_once('=') {
                                if let Ok(n) = val.trim().parse::<u32>() {
                                    if (12..=128).contains(&n) {
                                        size = Some(n);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    (theme.unwrap_or_else(|| "default".into()), size.unwrap_or(24))
}

fn extract_xml_prop(xml: &str, name: &str) -> Option<String> {
    let needle = format!("name=\"{name}\"");
    let pos = xml.find(&needle)?;
    let tail = &xml[pos..xml.len().min(pos + 220)];
    let vp = tail.find("value=\"")? + 7;
    let ve = tail[vp..].find('"')?;
    Some(tail[vp..vp + ve].trim().to_string())
}

fn resolve_xcursor_file(theme: &str, names: &[&str]) -> Option<Vec<u8>> {
    let home = crate::paths::home_dir();
    let xdg_data = std::env::var_os("XDG_DATA_HOME")
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    let roots = [
        home.join(".icons"),
        xdg_data.join("icons"),
        std::path::PathBuf::from("/usr/share/icons"),
        std::path::PathBuf::from("/usr/local/share/icons"),
    ];

    let mut queue = std::collections::VecDeque::new();
    let mut visited = Vec::<String>::new();
    for init in [theme, "default", "Adwaita"] {
        if !init.is_empty() && !visited.iter().any(|v| v == init) {
            visited.push(init.to_string());
            queue.push_back(init.to_string());
        }
    }

    while let Some(cur_theme) = queue.pop_front() {
        for root in &roots {
            let dir = root.join(&cur_theme);
            if !dir.is_dir() {
                continue;
            }
            let cursors_dir = dir.join("cursors");
            for &name in names {
                let candidate = cursors_dir.join(name);
                if let Ok(meta) = std::fs::metadata(&candidate) {
                    if meta.is_file() && meta.len() >= 16 && meta.len() <= 4 * 1024 * 1024 {
                        if let Ok(bytes) = std::fs::read(&candidate) {
                            if bytes.starts_with(b"Xcur") {
                                return Some(bytes);
                            }
                        }
                    }
                }
            }
            // Follow `Inherits=` chain in `index.theme` (e.g. custom theme -> DMZ-Black -> default)
            for idx_name in ["index.theme", "cursor.theme"] {
                if let Ok(ini) = std::fs::read_to_string(dir.join(idx_name)) {
                    for line in ini.lines() {
                        if let Some(rest) = line.trim().strip_prefix("Inherits") {
                            if let Some((_, rhs)) = rest.split_once('=') {
                                for parent in rhs.split([',', ':', ';']) {
                                    let p = parent.trim();
                                    if !p.is_empty() && !visited.iter().any(|v| v == p) {
                                        visited.push(p.to_string());
                                        queue.push_back(p.to_string());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// Pure-Rust parser for the standard Xcursor (`Xcur`) binary image format.
/// Returns `(width, height, xhot, yhot, premul_argb32_bytes)` closest to `target_size`.
pub(crate) fn parse_xcursor_image(data: &[u8], target_size: u32) -> Option<(u16, u16, u16, u16, &[u8])> {
    if data.len() < 16 || &data[0..4] != b"Xcur" {
        return None;
    }
    let u32_le = |off: usize| -> Option<u32> {
        let s = data.get(off..off + 4)?;
        Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    };
    let header_len = u32_le(4)? as usize;
    let ntoc = (u32_le(12)? as usize).min(4096);
    if header_len < 16 || header_len.checked_add(ntoc.checked_mul(12)?)? > data.len() {
        return None;
    }

    const XCURSOR_IMAGE_TYPE: u32 = 0xFFFD_0002;
    let mut best: Option<(u32, bool, usize)> = None; // (abs_diff, is_larger_or_eq, chunk_pos)
    for i in 0..ntoc {
        let off = header_len + i * 12;
        let ctype = u32_le(off)?;
        if ctype != XCURSOR_IMAGE_TYPE {
            continue;
        }
        let nominal = u32_le(off + 4)?;
        let pos = u32_le(off + 8)? as usize;
        let diff = nominal.abs_diff(target_size);
        let ge = nominal >= target_size;
        let better = match best {
            None => true,
            Some((bd, bge, _)) => diff < bd || (diff == bd && ge && !bge),
        };
        if better {
            best = Some((diff, ge, pos));
        }
    }
    let (_, _, pos) = best?;
    if pos.checked_add(36)? > data.len() {
        return None;
    }
    let w = u32_le(pos + 16)?;
    let h = u32_le(pos + 20)?;
    let xhot = u32_le(pos + 24)?;
    let yhot = u32_le(pos + 28)?;
    if w == 0 || h == 0 || w > 256 || h > 256 || xhot >= w || yhot >= h {
        return None;
    }
    let byte_len = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    let pixels = data.get(pos + 36..pos + 36 + byte_len)?;
    Some((w as u16, h as u16, xhot as u16, yhot as u16, pixels))
}

fn find_argb32_pictformat(conn: &RustConnection) -> Option<Pictformat> {
    let picts = conn.render_query_pict_formats().ok()?.reply().ok()?;
    picts
        .formats
        .iter()
        .find(|f| {
            f.type_ == PictType::DIRECT
                && f.depth == 32
                && f.direct.alpha_shift == 24
                && f.direct.alpha_mask == 0xFF
                && f.direct.red_shift == 16
                && f.direct.green_shift == 8
                && f.direct.blue_shift == 0
        })
        .map(|f| f.id)
}

fn create_xrender_cursor(
    conn: &RustConnection,
    root: Window,
    fmt: Pictformat,
    w: u16,
    h: u16,
    xhot: u16,
    yhot: u16,
    pixels: &[u8],
) -> Option<Cursor> {
    let pixmap = conn.generate_id().ok()?;
    conn.create_pixmap(32, pixmap, root, w, h).ok()?;
    let gc = conn.generate_id().ok()?;
    if conn.create_gc(gc, pixmap, &CreateGCAux::new()).is_err() {
        let _ = conn.free_pixmap(pixmap);
        return None;
    }
    let put_ok = conn
        .put_image(ImageFormat::Z_PIXMAP, pixmap, gc, w, h, 0, 0, 0, 32, pixels)
        .is_ok();
    let _ = conn.free_gc(gc);
    if !put_ok {
        let _ = conn.free_pixmap(pixmap);
        return None;
    }
    let pic = conn.generate_id().ok()?;
    if conn
        .render_create_picture(pic, pixmap, fmt, &CreatePictureAux::new())
        .is_err()
    {
        let _ = conn.free_pixmap(pixmap);
        return None;
    }
    let cid = conn.generate_id().ok()?;
    let cur_ok = conn.render_create_cursor(cid, pic, xhot, yhot).is_ok();
    let _ = conn.render_free_picture(pic);
    let _ = conn.free_pixmap(pixmap);
    if cur_ok { Some(cid) } else { None }
}

fn load_x11_cursors(conn: &RustConnection, root: Window, theme: &str, size: u32) -> [Cursor; 4] {
    // Index 0 (Default) = x11rb::NONE (0) so X11 inherits the desktop's own default pointer untouched.
    let mut out = [x11rb::NONE; 4];
    let argb_fmt = find_argb32_pictformat(conn);

    // Load exact system cursor theme shapes via pure-Rust Xcursor + XRender (zero libXcursor .so!).
    let specs: [(usize, &[&str], u16); 3] = [
        (1, &["pointer", "hand2", "hand1", "hand", "pointing_hand", "openhand"], 60),
        (2, &["text", "xterm", "ibeam"], 152),
        (3, &["grabbing", "move", "fleur", "dnd-move", "all-scroll"], 52),
    ];

    if let Some(fmt) = argb_fmt {
        for &(slot, names, _) in &specs {
            if let Some(bytes) = resolve_xcursor_file(theme, names) {
                if let Some((w, h, xh, yh, pixels)) = parse_xcursor_image(&bytes, size) {
                    if let Some(cid) = create_xrender_cursor(conn, root, fmt, w, h, xh, yh, pixels) {
                        out[slot] = cid;
                    }
                }
            }
        }
    }

    // Core X11 glyph fallback ONLY for slots where no Xcursor theme exists on disk (e.g. bare Xvfb)
    if out[1] == 0 || out[2] == 0 || out[3] == 0 {
        if let Ok(font) = conn.generate_id() {
            if conn.open_font(font, b"cursor").is_ok() {
                for &(slot, _, glyph) in &specs {
                    if out[slot] == 0 {
                        if let Ok(cid) = conn.generate_id() {
                            if conn
                                .create_glyph_cursor(cid, font, font, glyph, glyph + 1, 0, 0, 0, 65535, 65535, 65535)
                                .is_ok()
                            {
                                out[slot] = cid;
                            }
                        }
                    }
                }
                let _ = conn.close_font(font);
            }
        }
    }
    out
}

fn find_argb32_visual(conn: &RustConnection, screen: &Screen) -> Option<(u8, Visualid)> {
    let picts = conn.render_query_pict_formats().ok()?.reply().ok()?;
    for depth in &screen.allowed_depths {
        if depth.depth != 32 {
            continue;
        }
        for vis in &depth.visuals {
            if vis.class != VisualClass::TRUE_COLOR {
                continue;
            }
            for ps in &picts.screens {
                for pd in &ps.depths {
                    if pd.depth != 32 {
                        continue;
                    }
                    for pv in &pd.visuals {
                        if pv.visual == vis.visual_id {
                            if let Some(fmt) = picts.formats.iter().find(|f| f.id == pv.format) {
                                if fmt.type_ == PictType::DIRECT && fmt.direct.alpha_mask != 0 {
                                    return Some((32, vis.visual_id));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn query_refresh_hz(conn: &RustConnection, root: Window) -> Option<f64> {
    let res = conn.randr_get_screen_resources_current(root).ok()?.reply().ok()?;
    for &crtc in &res.crtcs {
        if let Some(info) = conn.randr_get_crtc_info(crtc, 0).ok().and_then(|c| c.reply().ok()) {
            if info.mode != 0 {
                if let Some(mode) = res.modes.iter().find(|m| m.id == info.mode) {
                    let denom = (mode.htotal as f64) * (mode.vtotal as f64);
                    if denom > 0.0 {
                        let hz = (mode.dot_clock as f64) / denom;
                        if (30.0..=360.0).contains(&hz) {
                            return Some(hz);
                        }
                    }
                }
            }
        }
    }
    None
}

fn parse_shortcut_x11(shortcut: &str) -> Option<(u16, u32)> {
    let norm = normalize_shortcut(shortcut);
    if norm.is_empty() {
        return None;
    }
    let mut mods = 0u16;
    let mut key_tok = "";
    for tok in norm.split('+') {
        match tok {
            "Ctrl" => mods |= CTRL_MASK,
            "Alt" => mods |= MOD1_MASK,
            "Shift" => mods |= SHIFT_MASK,
            "Super" => mods |= MOD4_MASK,
            k => key_tok = k,
        }
    }
    if key_tok.is_empty() {
        return None;
    }
    let keysym = match key_tok {
        "Space" => 0x0020,
        "Return" => 0xFF0D,
        "Escape" => 0xFF1B,
        "Tab" => 0xFF09,
        "Backspace" => 0xFF08,
        "Delete" => 0xFFFF,
        "Home" => 0xFF50,
        "End" => 0xFF57,
        "Up" => 0xFF52,
        "Down" => 0xFF54,
        "Left" => 0xFF51,
        "Right" => 0xFF53,
        "," => b',' as u32,
        "." => b'.' as u32,
        s if s.len() == 1 => s.as_bytes()[0].to_ascii_lowercase() as u32,
        s if s.starts_with('F') => {
            let n: u32 = s[1..].parse().ok()?;
            0xFFBD + n
        }
        _ => return None,
    };
    Some((mods, keysym))
}

fn fetch_xkb_keymap(conn: &RustConnection) -> Option<XkbKeymap> {
    let parts = xkb::MapPart::KEY_TYPES | xkb::MapPart::KEY_SYMS;
    let rep = conn
        .xkb_get_map(
            xkb::ID::USE_CORE_KBD.into(),
            parts,
            xkb::MapPart::from(0u16),
            0, 0,
            0, 0,
            0, 0,
            0, 0,
            xkb::VMod::from(0u16),
            0, 0,
            0, 0,
            0, 0,
        )
        .ok()?
        .reply()
        .ok()?;
    let types = rep.map.types_rtrn.unwrap_or_default();
    let syms = rep.map.syms_rtrn.unwrap_or_default();
    if syms.is_empty() {
        return None;
    }
    Some(XkbKeymap {
        first_key_sym: rep.first_key_sym,
        types,
        syms,
    })
}

/// Convert X11 keysym (ASCII, Latin-1, Unicode `0x01000000 | cp`, standard X11 Arabic `0x05A0..=0x05FF`,
/// French ligatures `œ`/`Œ`, Euro `€`, and keypad digits) to `char`.
pub fn keysym_to_char(ks: u32) -> Option<char> {
    if (0x0020..=0x007E).contains(&ks) || (0x00A0..=0x00FF).contains(&ks) {
        return char::from_u32(ks);
    }
    if (ks & 0xFF00_0000) == 0x0100_0000 {
        return char::from_u32(ks & 0x00FF_FFFF);
    }
    // Keypad characters
    match ks {
        0xFFB0..=0xFFB9 => return char::from_u32(b'0' as u32 + (ks - 0xFFB0)),
        0xFFAA => return Some('*'),
        0xFFAB => return Some('+'),
        0xFFAC => return Some(','),
        0xFFAD => return Some('-'),
        0xFFAE => return Some('.'),
        0xFFAF => return Some('/'),
        0x20AC => return Some('€'),
        0x13BC => return Some('Œ'),
        0x13BD => return Some('œ'),
        0x13BE => return Some('Ÿ'),
        _ => {}
    }
    // Standard X11 Arabic keysym block (keysymdef.h: XK_Arabic_comma .. XK_Arabic_sukun)
    let ar_cp = match ks {
        0x05AC => 0x060C, // ،
        0x05BB => 0x061B, // ؛
        0x05BF => 0x061F, // ؟
        0x05C1..=0x05DA => ks - 0x05C1 + 0x0621, // ء .. غ
        0x05E0..=0x05F2 => ks - 0x05E0 + 0x0640, // ـ .. ْ
        _ => 0,
    };
    if ar_cp != 0 {
        return char::from_u32(ar_cp);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_xkb_multi_layout_dz_and_arabic_resolution() {
        // Synthetic XKB table matching `layout: dz,ara` on keycode 24 (`a`/`A`/`æ`/`Æ` vs `ض`/`َ`)
        let kt_four_alpha = xkb::KeyType {
            mods_mask: ModMask::from(SHIFT_MASK | LOCK_MASK | 0x80u16),
            mods_mods: ModMask::from(SHIFT_MASK | LOCK_MASK | 0x80u16),
            mods_vmods: xkb::VMod::from(0u16),
            num_levels: 4,
            has_preserve: false,
            map: vec![
                xkb::KTMapEntry { active: true, mods_mask: ModMask::from(SHIFT_MASK), level: 1, mods_mods: ModMask::from(SHIFT_MASK), mods_vmods: xkb::VMod::from(0u16) },
                xkb::KTMapEntry { active: true, mods_mask: ModMask::from(LOCK_MASK), level: 1, mods_mods: ModMask::from(LOCK_MASK), mods_vmods: xkb::VMod::from(0u16) },
                xkb::KTMapEntry { active: true, mods_mask: ModMask::from(0x80u16), level: 2, mods_mods: ModMask::from(0x80u16), mods_vmods: xkb::VMod::from(0u16) },
                xkb::KTMapEntry { active: true, mods_mask: ModMask::from(SHIFT_MASK | 0x80u16), level: 3, mods_mods: ModMask::from(SHIFT_MASK | 0x80u16), mods_vmods: xkb::VMod::from(0u16) },
            ],
            preserve: Vec::new(),
        };
        let kt_two_level = xkb::KeyType {
            mods_mask: ModMask::from(SHIFT_MASK),
            mods_mods: ModMask::from(SHIFT_MASK),
            mods_vmods: xkb::VMod::from(0u16),
            num_levels: 2,
            has_preserve: false,
            map: vec![
                xkb::KTMapEntry { active: true, mods_mask: ModMask::from(SHIFT_MASK), level: 1, mods_mods: ModMask::from(SHIFT_MASK), mods_vmods: xkb::VMod::from(0u16) },
            ],
            preserve: Vec::new(),
        };
        let km = XkbKeymap {
            first_key_sym: 24,
            types: vec![kt_four_alpha, kt_two_level],
            syms: vec![xkb::KeySymMap {
                kt_index: [0, 1, 0, 0],
                group_info: 2, // 2 groups: group 0 = dz, group 1 = ara
                width: 4,
                syms: vec![
                    0x0061, 0x0041, 0x00E6, 0x00C6, // Group 0: a, A, æ, Æ
                    0x05D6, 0x05EE, 0x0000, 0x0000, // Group 1: ض, َ
                ],
            }],
        };

        // Group 0 (dz): plain -> 'a', Shift -> 'A', AltGr -> 'æ'
        assert_eq!(km.resolve(24, 0).and_then(|(a, _)| keysym_to_char(a)), Some('a'));
        assert_eq!(km.resolve(24, SHIFT_MASK).and_then(|(a, _)| keysym_to_char(a)), Some('A'));
        assert_eq!(km.resolve(24, 0x80).and_then(|(a, _)| keysym_to_char(a)), Some('æ'));

        // Group 1 (ara — bits 13..14 = 1 -> 0x2000): plain -> 'ض', Shift -> 'َ', base key still 'a' for shortcuts!
        let (ar_ks, base_ks) = km.resolve(24, 1 << 13).unwrap();
        assert_eq!(keysym_to_char(ar_ks), Some('ض'));
        assert_eq!(keysym_to_char(base_ks), Some('a'));
        assert_eq!(km.resolve(24, (1 << 13) | SHIFT_MASK).and_then(|(a, _)| keysym_to_char(a)), Some('\u{064E}'));
        // CapsLock in Arabic group must NOT turn ض into fatha!
        assert_eq!(km.resolve(24, (1 << 13) | LOCK_MASK).and_then(|(a, _)| keysym_to_char(a)), Some('ض'));
    }

    #[test]
    #[ignore = "Requires live Xvfb with setxkbmap -layout dz,ara"]
    fn test_live_xkb_arabic_and_dz_typing() {
        let mut x11 = X11Backend::connect(440, 560, 18).expect("connect X11");
        assert!(x11.xkb_enabled, "XKB extension must be enabled");
        assert!(x11.xkb_keymap.is_some(), "XKB keymap must be loaded");
        x11.show_popup("center", 0);
        // Set focus on popup_window explicitly (Xvfb has no WM)
        let _ = x11.conn.set_input_focus(InputFocus::PARENT, x11.popup_window, x11rb::CURRENT_TIME);
        let _ = x11.conn.flush();
        std::thread::sleep(std::time::Duration::from_millis(80));
        let _ = x11.poll_events(false, 1024, 1024);

        // 1. Lock Group 0 (`dz` AZERTY) and send physical keycodes 24, 38, 39 via XTest -> "aqs"
        let _ = x11.conn.xkb_latch_lock_state(
            xkb::ID::USE_CORE_KBD.into(),
            ModMask::from(0u16),
            ModMask::from(0u16),
            true,
            xkb::Group::M1,
            ModMask::from(0u16),
            false,
            0,
        );
        let _ = x11.conn.flush();
        std::thread::sleep(std::time::Duration::from_millis(40));
        for kc in [24u8, 38u8, 39u8] {
            let _ = x11.conn.xtest_fake_input(KEY_PRESS_EVENT, kc, 0, x11.root, 0, 0, 0);
            let _ = x11.conn.xtest_fake_input(KEY_RELEASE_EVENT, kc, 0, x11.root, 0, 0, 0);
        }
        let _ = x11.conn.flush();
        std::thread::sleep(std::time::Duration::from_millis(80));
        let typed_dz: String = x11
            .poll_events(false, 1024, 1024)
            .into_iter()
            .filter_map(|e| match e {
                X11Event::KeyPress { text_char, .. } => text_char,
                _ => None,
            })
            .collect();
        println!("LIVE XKB TYPED IN GROUP 0 (dz): {typed_dz:?}");
        assert_eq!(typed_dz, "aqs", "Expected dz AZERTY 'aqs' on group 0, got {typed_dz:?}");

        // 2. Lock Group 1 (`ara` Arabic) and send the EXACT SAME physical keycodes 24, 38, 39 -> "ضشس"
        let _ = x11.conn.xkb_latch_lock_state(
            xkb::ID::USE_CORE_KBD.into(),
            ModMask::from(0u16),
            ModMask::from(0u16),
            true,
            xkb::Group::M2,
            ModMask::from(0u16),
            false,
            0,
        );
        let _ = x11.conn.flush();
        std::thread::sleep(std::time::Duration::from_millis(40));
        for kc in [24u8, 38u8, 39u8] {
            let _ = x11.conn.xtest_fake_input(KEY_PRESS_EVENT, kc, 0, x11.root, 0, 0, 0);
            let _ = x11.conn.xtest_fake_input(KEY_RELEASE_EVENT, kc, 0, x11.root, 0, 0, 0);
        }
        let _ = x11.conn.flush();
        std::thread::sleep(std::time::Duration::from_millis(80));
        let typed_ar: String = x11
            .poll_events(false, 1024, 1024)
            .into_iter()
            .filter_map(|e| match e {
                X11Event::KeyPress { text_char, .. } => text_char,
                _ => None,
            })
            .collect();
        println!("LIVE XKB TYPED IN GROUP 1 (ara): {typed_ar:?}");
        assert_eq!(typed_ar, "ضشس", "Expected Arabic 'ضشس' on dz,ara group 1, got {typed_ar:?}");

        // 3. Base keysym for shortcuts must remain physical Latin 'a' regardless of active group!
        let (ar_ks, base_ks) = x11.resolve_keycode(24, 1 << 13);
        assert_eq!(keysym_to_char(ar_ks), Some('ض'));
        assert_eq!(base_ks, b'a' as u32);
    }

    #[test]
    fn test_xcursor_binary_parser_and_system_theme() {
        // Synthetic valid Xcursor binary with 2 sizes (24px and 32px)
        let mut buf = Vec::new();
        buf.extend_from_slice(b"Xcur");
        buf.extend_from_slice(&16u32.to_le_bytes()); // header_len
        buf.extend_from_slice(&0x0001_0000u32.to_le_bytes()); // version
        buf.extend_from_slice(&2u32.to_le_bytes()); // ntoc = 2

        let pos0 = 16u32 + 24;
        let pos1 = pos0 + 36 + 2 * 2 * 4;
        // TOC 0: nominal 24
        buf.extend_from_slice(&0xFFFD_0002u32.to_le_bytes());
        buf.extend_from_slice(&24u32.to_le_bytes());
        buf.extend_from_slice(&pos0.to_le_bytes());
        // TOC 1: nominal 32
        buf.extend_from_slice(&0xFFFD_0002u32.to_le_bytes());
        buf.extend_from_slice(&32u32.to_le_bytes());
        buf.extend_from_slice(&pos1.to_le_bytes());

        // Chunk 0 (2x2, hot 1,0)
        for v in [36u32, 0xFFFD_0002, 24, 1, 2, 2, 1, 0, 50] {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        buf.extend_from_slice(&[0xFF; 16]);
        // Chunk 1 (3x3, hot 2,1)
        for v in [36u32, 0xFFFD_0002, 32, 1, 3, 3, 2, 1, 50] {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        buf.extend_from_slice(&[0xAA; 36]);

        let (w22, h22, xh22, yh22, p22) = parse_xcursor_image(&buf, 22).expect("pick 24 for target 22");
        assert_eq!((w22, h22, xh22, yh22, p22.len()), (2, 2, 1, 0, 16));

        let (w30, h30, xh30, yh30, p30) = parse_xcursor_image(&buf, 30).expect("pick 32 for target 30");
        assert_eq!((w30, h30, xh30, yh30, p30.len()), (3, 3, 2, 1, 36));

        // If a real system cursor theme (like DMZ-Black / Adwaita) is present, verify it parses cleanly
        if let Some(real_bytes) = resolve_xcursor_file("DMZ-Black", &["pointer", "hand2"]) {
            let (rw, rh, rxh, ryh, rpx) = parse_xcursor_image(&real_bytes, 22).expect("parse real DMZ-Black hand2");
            assert!(rw >= 16 && rh >= 16 && rxh < rw && ryh < rh);
            assert_eq!(rpx.len(), (rw as usize) * (rh as usize) * 4);
        }
    }
}
