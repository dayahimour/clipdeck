//! Pure-Rust Wayland Backend (`wayland-client` — ZERO `libwayland-client.so` / `libxkbcommon.so` C deps!).
//!
//! Single socket connection multiplexed into ClipDeck's `epoll` loop providing:
//! - Zero-copy `wl_shm` (`memfd_create` + `mmap`) ARGB8888 framebuffer + `madvise(MADV_DONTNEED)` hibernation
//! - `zwlr_layer_shell_v1` floating overlay surface (Sway, Hyprland, River, Wayfire, KDE Plasma 6)
//!   with automatic `xdg_wm_base` toplevel fallback
//! - Exact monitor refresh-rate detection via `wl_output::Event::Mode` (mHz -> Hz)
//! - Background zero-polling clipboard capture & write via standardized `ext-data-control-v1`
//!   with automatic fallback to `zwlr-data-control-v1`
//! - Pre-receive `SECRET_MIME_HINTS` guard (password manager pipes are never even opened)
//! - Non-blocking `pipe2(O_NONBLOCK)` clipboard ingestion with strict byte caps
//! - Optional `wtype` synthetic paste helper

use std::collections::HashMap;
use std::ffi::CStr;
use std::io::Write;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::process::{Command, Stdio};
use std::ptr;

use wayland_client::backend::ObjectId;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_keyboard::{self, KeyState, WlKeyboard};
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_pointer::{self, Axis, ButtonState, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::protocol::wl_shm::{self, Format, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};

use wayland_protocols::ext::data_control::v1::client::ext_data_control_device_v1::{
    self, ExtDataControlDeviceV1,
};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_manager_v1::ExtDataControlManagerV1;
use wayland_protocols::ext::data_control::v1::client::ext_data_control_offer_v1::{
    self, ExtDataControlOfferV1,
};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_source_v1::{
    self, ExtDataControlSourceV1,
};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};

use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_device_v1::{
    self, ZwlrDataControlDeviceV1,
};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_manager_v1::ZwlrDataControlManagerV1;
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_offer_v1::{
    self, ZwlrDataControlOfferV1,
};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_source_v1::{
    self, ZwlrDataControlSourceV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{
    Layer, ZwlrLayerShellV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1,
};

use crate::platform::{is_secret_mime, ClipboardPayload, OwnedClipboard, X11Event};

const SHIFT_MASK: u16 = 1 << 0;
const CTRL_MASK: u16 = 1 << 2;
const MOD1_MASK: u16 = 1 << 3;
const MOD4_MASK: u16 = 1 << 6;

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MimeChoice {
    Text(&'static str),
    ImagePng,
}

/// Select the best clipboard MIME type from offered Wayland MIME strings,
/// returning `None` if secret or unsupported.
pub fn select_best_mime(mimes: &[String], save_images: bool) -> Option<MimeChoice> {
    if is_secret_mime(mimes) {
        return None;
    }
    for pref in [
        "text/plain;charset=utf-8",
        "UTF8_STRING",
        "text/plain",
        "STRING",
    ] {
        if mimes.iter().any(|m| m.eq_ignore_ascii_case(pref)) {
            return Some(MimeChoice::Text(pref));
        }
    }
    if save_images && mimes.iter().any(|m| m.eq_ignore_ascii_case("image/png")) {
        return Some(MimeChoice::ImagePng);
    }
    None
}

/// Pure-Rust `memfd_create` + `mmap` backing buffer for `wl_shm`.
struct WlShmCanvas {
    fd: OwnedFd,
    ptr: *mut u32,
    byte_len: usize,
    width: i32,
    height: i32,
}

impl WlShmCanvas {
    fn create(width: usize, height: usize) -> Result<Self, String> {
        let byte_len = width * height * 4;
        let name = CStr::from_bytes_with_nul(b"clipdeck-wl-shm\0").unwrap();
        let raw_fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
        if raw_fd < 0 {
            return Err(format!("memfd_create failed: {}", std::io::Error::last_os_error()));
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        if unsafe { libc::ftruncate(fd.as_raw_fd(), byte_len as libc::off_t) } != 0 {
            return Err(format!("ftruncate failed: {}", std::io::Error::last_os_error()));
        }
        let ptr = unsafe {
            libc::mmap(
                ptr::null_mut(),
                byte_len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(format!("mmap failed: {}", std::io::Error::last_os_error()));
        }
        Ok(Self {
            fd,
            ptr: ptr.cast::<u32>(),
            byte_len,
            width: width as i32,
            height: height as i32,
        })
    }

    fn as_slice_mut(&mut self) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, (self.width * self.height) as usize) }
    }

    fn advise_dontneed(&self) {
        unsafe {
            libc::madvise(self.ptr.cast(), self.byte_len, libc::MADV_DONTNEED);
        }
    }
}

impl Drop for WlShmCanvas {
    fn drop(&mut self) {
        unsafe {
            libc::munmap(self.ptr.cast(), self.byte_len);
        }
    }
}

struct PendingPipeRead {
    fd: OwnedFd,
    is_image: bool,
    max_bytes: usize,
    buf: Vec<u8>,
    aborted: bool,
}

enum ActiveOffer {
    Ext(ExtDataControlOfferV1),
    Wlr(ZwlrDataControlOfferV1),
}

enum OwnedSource {
    Ext(ExtDataControlSourceV1),
    Wlr(ZwlrDataControlSourceV1),
}

enum SurfaceShell {
    Layer(ZwlrLayerSurfaceV1),
    Xdg(XdgSurface, XdgToplevel),
}

struct WlState {
    compositor: Option<WlCompositor>,
    shm: Option<WlShm>,
    seat: Option<WlSeat>,
    layer_shell: Option<ZwlrLayerShellV1>,
    xdg_wm_base: Option<XdgWmBase>,
    ext_dc_mgr: Option<ExtDataControlManagerV1>,
    wlr_dc_mgr: Option<ZwlrDataControlManagerV1>,

    keyboard: Option<WlKeyboard>,
    pointer: Option<WlPointer>,
    ext_dc_dev: Option<ExtDataControlDeviceV1>,
    wlr_dc_dev: Option<ZwlrDataControlDeviceV1>,
    _outputs: Vec<WlOutput>,

    surface: Option<WlSurface>,
    shell: Option<SurfaceShell>,
    pool: Option<WlShmPool>,
    buffer: Option<WlBuffer>,
    configured: bool,

    // Clipboard tracking
    offer_mimes: HashMap<ObjectId, Vec<String>>,
    pending_offer: Option<(ActiveOffer, Vec<String>)>,
    pending_pipe: Option<PendingPipeRead>,
    owned_source: Option<OwnedSource>,
    owned_clip: Option<OwnedClipboard>,

    // Input & display state
    refresh_hz: f64,
    pointer_x: i32,
    pointer_y: i32,
    mod_state: u16,
    save_images: bool,
    max_text_bytes: usize,
    max_img_bytes: usize,
    events: Vec<X11Event>,
}

impl WlState {
    fn new() -> Self {
        Self {
            compositor: None,
            shm: None,
            seat: None,
            layer_shell: None,
            xdg_wm_base: None,
            ext_dc_mgr: None,
            wlr_dc_mgr: None,
            keyboard: None,
            pointer: None,
            ext_dc_dev: None,
            wlr_dc_dev: None,
            _outputs: Vec::new(),
            surface: None,
            shell: None,
            pool: None,
            buffer: None,
            configured: false,
            offer_mimes: HashMap::new(),
            pending_offer: None,
            pending_pipe: None,
            owned_source: None,
            owned_clip: None,
            refresh_hz: 60.0,
            pointer_x: 0,
            pointer_y: 0,
            mod_state: 0,
            save_images: true,
            max_text_bytes: 2_000_000,
            max_img_bytes: 16 * 1024 * 1024,
            events: Vec::new(),
        }
    }

    fn handle_new_selection(&mut self, offer: Option<ActiveOffer>) {
        self.pending_offer = None;
        let Some(off) = offer else { return };
        let oid = match &off {
            ActiveOffer::Ext(o) => o.id(),
            ActiveOffer::Wlr(o) => o.id(),
        };
        let mimes = self.offer_mimes.remove(&oid).unwrap_or_default();
        if is_secret_mime(&mimes) {
            destroy_offer(off);
            self.events.push(X11Event::SecretSkipped);
            return;
        }
        if mimes.is_empty() {
            destroy_offer(off);
            return;
        }
        self.pending_offer = Some((off, mimes));
        self.events.push(X11Event::ClipboardOwnerChanged);
    }

    fn handle_source_send(&self, mime_type: &str, fd: OwnedFd) {
        let Some(ref owned) = self.owned_clip else { return };
        let payload: &[u8] = match owned {
            OwnedClipboard::Text(s) => s.as_bytes(),
            OwnedClipboard::Png(b) => {
                if !mime_type.eq_ignore_ascii_case("image/png") {
                    return;
                }
                b.as_slice()
            }
        };
        // Set O_NONBLOCK to avoid stalling the single-thread loop if receiver vanishes
        unsafe {
            let flags = libc::fcntl(fd.as_raw_fd(), libc::F_GETFL);
            if flags >= 0 {
                libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK);
            }
        }
        let mut f = std::fs::File::from(fd);
        let _ = f.write_all(payload);
    }
}

fn destroy_offer(offer: ActiveOffer) {
    match offer {
        ActiveOffer::Ext(o) => o.destroy(),
        ActiveOffer::Wlr(o) => o.destroy(),
    }
}

fn create_nonblock_pipe() -> Option<(OwnedFd, OwnedFd)> {
    let mut fds = [0i32; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) } != 0 {
        return None;
    }
    unsafe { Some((OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1]))) }
}

// ============================================================================
// Wayland Protocol Dispatch Implementations
// ============================================================================

impl Dispatch<WlRegistry, ()> for WlState {
    fn event(
        state: &mut Self,
        reg: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_compositor" => {
                    state.compositor = Some(reg.bind::<WlCompositor, _, _>(name, version.min(4), qh, ()));
                }
                "wl_shm" => {
                    state.shm = Some(reg.bind::<WlShm, _, _>(name, version.min(1), qh, ()));
                }
                "wl_seat" => {
                    state.seat = Some(reg.bind::<WlSeat, _, _>(name, version.min(7), qh, ()));
                }
                "wl_output" => {
                    let out = reg.bind::<WlOutput, _, _>(name, version.min(2), qh, ());
                    state._outputs.push(out);
                }
                "zwlr_layer_shell_v1" => {
                    state.layer_shell = Some(reg.bind::<ZwlrLayerShellV1, _, _>(name, version.min(4), qh, ()));
                }
                "xdg_wm_base" => {
                    state.xdg_wm_base = Some(reg.bind::<XdgWmBase, _, _>(name, version.min(2), qh, ()));
                }
                "ext_data_control_manager_v1" => {
                    state.ext_dc_mgr = Some(reg.bind::<ExtDataControlManagerV1, _, _>(name, version.min(1), qh, ()));
                }
                "zwlr_data_control_manager_v1" => {
                    state.wlr_dc_mgr = Some(reg.bind::<ZwlrDataControlManagerV1, _, _>(name, version.min(2), qh, ()));
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<WlCompositor, ()> for WlState {
    fn event(_: &mut Self, _: &WlCompositor, _: <WlCompositor as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WlShm, ()> for WlState {
    fn event(_: &mut Self, _: &WlShm, _: wl_shm::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WlShmPool, ()> for WlState {
    fn event(_: &mut Self, _: &WlShmPool, _: <WlShmPool as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WlBuffer, ()> for WlState {
    fn event(_: &mut Self, _: &WlBuffer, _: <WlBuffer as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WlSurface, ()> for WlState {
    fn event(_: &mut Self, _: &WlSurface, _: <WlSurface as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<ZwlrLayerShellV1, ()> for WlState {
    fn event(_: &mut Self, _: &ZwlrLayerShellV1, _: <ZwlrLayerShellV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<ExtDataControlManagerV1, ()> for WlState {
    fn event(_: &mut Self, _: &ExtDataControlManagerV1, _: <ExtDataControlManagerV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<ZwlrDataControlManagerV1, ()> for WlState {
    fn event(_: &mut Self, _: &ZwlrDataControlManagerV1, _: <ZwlrDataControlManagerV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlOutput, ()> for WlState {
    fn event(state: &mut Self, _: &WlOutput, event: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_output::Event::Mode { flags, refresh, .. } = event {
            if let WEnum::Value(f) = flags {
                if f.contains(wl_output::Mode::Current) && refresh > 0 {
                    let hz = (refresh as f64) / 1000.0;
                    if (24.0..=500.0).contains(&hz) {
                        state.refresh_hz = hz;
                    }
                }
            }
        }
    }
}

impl Dispatch<WlSeat, ()> for WlState {
    fn event(state: &mut Self, seat: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = event {
            if caps.contains(Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(qh, ()));
            }
            if caps.contains(Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
            }
        }
    }
}

impl Dispatch<WlKeyboard, ()> for WlState {
    fn event(state: &mut Self, _: &WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_keyboard::Event::Modifiers { mods_depressed, .. } => {
                // Standard XKB mod bits: bit 0 Shift, bit 2 Ctrl, bit 3 Mod1/Alt, bit 6 Mod4/Super
                state.mod_state = (mods_depressed as u16) & (SHIFT_MASK | CTRL_MASK | MOD1_MASK | MOD4_MASK);
            }
            wl_keyboard::Event::Key { key, state: WEnum::Value(ks), .. } => {
                let x11_keycode = (key.saturating_add(8)).min(255) as u8;
                let (text_char, keysym) = evdev_to_keysym(key, state.mod_state);
                match ks {
                    KeyState::Pressed => {
                        state.events.push(X11Event::KeyPress {
                            keycode: x11_keycode,
                            state: state.mod_state,
                            keysym,
                            text_char,
                        });
                    }
                    KeyState::Released => {
                        state.events.push(X11Event::KeyRelease {
                            keycode: x11_keycode,
                            keysym,
                        });
                    }
                    _ => {}
                }
            }
            wl_keyboard::Event::Leave { .. } => {
                state.events.push(X11Event::FocusOut);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for WlState {
    fn event(state: &mut Self, _: &WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_pointer::Event::Enter { surface_x, surface_y, .. }
            | wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                state.pointer_x = surface_x.round() as i32;
                state.pointer_y = surface_y.round() as i32;
                state.events.push(X11Event::Motion {
                    x: state.pointer_x,
                    y: state.pointer_y,
                    root_x: state.pointer_x,
                    root_y: state.pointer_y,
                });
            }
            wl_pointer::Event::Button { button, state: WEnum::Value(bs), .. } => {
                let b = match button {
                    BTN_LEFT => 1u8,
                    BTN_MIDDLE => 2u8,
                    BTN_RIGHT => 3u8,
                    _ => return,
                };
                match bs {
                    ButtonState::Pressed => state.events.push(X11Event::ButtonPress {
                        x: state.pointer_x,
                        y: state.pointer_y,
                        root_x: state.pointer_x,
                        root_y: state.pointer_y,
                        button: b,
                        state: state.mod_state,
                    }),
                    ButtonState::Released => state.events.push(X11Event::ButtonRelease {
                        x: state.pointer_x,
                        y: state.pointer_y,
                        button: b,
                        state: state.mod_state,
                    }),
                    _ => {}
                }
            }
            wl_pointer::Event::Axis { axis: WEnum::Value(Axis::VerticalScroll), value, .. } => {
                if value.abs() > 0.1 {
                    let b = if value < 0.0 { 4u8 } else { 5u8 };
                    state.events.push(X11Event::ButtonPress {
                        x: state.pointer_x,
                        y: state.pointer_y,
                        root_x: state.pointer_x,
                        root_y: state.pointer_y,
                        button: b,
                        state: state.mod_state,
                    });
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for WlState {
    fn event(
        state: &mut Self,
        ls: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, .. } => {
                ls.ack_configure(serial);
                state.configured = true;
                state.events.push(X11Event::Expose);
            }
            zwlr_layer_surface_v1::Event::Closed => {
                state.events.push(X11Event::FocusOut);
            }
            _ => {}
        }
    }
}

impl Dispatch<XdgWmBase, ()> for WlState {
    fn event(_: &mut Self, base: &XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, ()> for WlState {
    fn event(state: &mut Self, surf: &XdgSurface, event: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            surf.ack_configure(serial);
            state.configured = true;
            state.events.push(X11Event::Expose);
        }
    }
}

impl Dispatch<XdgToplevel, ()> for WlState {
    fn event(state: &mut Self, _: &XdgToplevel, event: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_toplevel::Event::Close = event {
            state.events.push(X11Event::FocusOut);
        }
    }
}

// Standardized ext-data-control-v1
impl Dispatch<ExtDataControlDeviceV1, ()> for WlState {
    fn event(
        state: &mut Self,
        _: &ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_device_v1::Event::DataOffer { id } => {
                state.offer_mimes.insert(id.id(), Vec::new());
            }
            ext_data_control_device_v1::Event::Selection { id } => {
                state.handle_new_selection(id.map(ActiveOffer::Ext));
            }
            _ => {}
        }
    }
    wayland_client::event_created_child!(WlState, ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ExtDataControlOfferV1, ()> for WlState {
    fn event(state: &mut Self, offer: &ExtDataControlOfferV1, event: ext_data_control_offer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let ext_data_control_offer_v1::Event::Offer { mime_type } = event {
            state.offer_mimes.entry(offer.id()).or_default().push(mime_type);
        }
    }
}

impl Dispatch<ExtDataControlSourceV1, ()> for WlState {
    fn event(state: &mut Self, src: &ExtDataControlSourceV1, event: ext_data_control_source_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            ext_data_control_source_v1::Event::Send { mime_type, fd } => {
                state.handle_source_send(&mime_type, fd);
            }
            ext_data_control_source_v1::Event::Cancelled => {
                src.destroy();
                if matches!(state.owned_source, Some(OwnedSource::Ext(ref cur)) if cur.id() == src.id()) {
                    state.owned_source = None;
                }
            }
            _ => {}
        }
    }
}

// wlroots zwlr-data-control-v1
impl Dispatch<ZwlrDataControlDeviceV1, ()> for WlState {
    fn event(
        state: &mut Self,
        _: &ZwlrDataControlDeviceV1,
        event: zwlr_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_data_control_device_v1::Event::DataOffer { id } => {
                state.offer_mimes.insert(id.id(), Vec::new());
            }
            zwlr_data_control_device_v1::Event::Selection { id } => {
                state.handle_new_selection(id.map(ActiveOffer::Wlr));
            }
            _ => {}
        }
    }
    wayland_client::event_created_child!(WlState, ZwlrDataControlDeviceV1, [
        zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ZwlrDataControlOfferV1, ()> for WlState {
    fn event(state: &mut Self, offer: &ZwlrDataControlOfferV1, event: zwlr_data_control_offer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = event {
            state.offer_mimes.entry(offer.id()).or_default().push(mime_type);
        }
    }
}

impl Dispatch<ZwlrDataControlSourceV1, ()> for WlState {
    fn event(state: &mut Self, src: &ZwlrDataControlSourceV1, event: zwlr_data_control_source_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            zwlr_data_control_source_v1::Event::Send { mime_type, fd } => {
                state.handle_source_send(&mime_type, fd);
            }
            zwlr_data_control_source_v1::Event::Cancelled => {
                src.destroy();
                if matches!(state.owned_source, Some(OwnedSource::Wlr(ref cur)) if cur.id() == src.id()) {
                    state.owned_source = None;
                }
            }
            _ => {}
        }
    }
}

// ============================================================================
// Pure-Rust Evdev Keycode -> X11 Keysym + ASCII Mapping (Zero libxkbcommon!)
// ============================================================================

pub fn evdev_to_keysym(evdev_key: u32, state: u16) -> (Option<char>, u32) {
    let shift = (state & SHIFT_MASK) != 0;
    let ctrl_alt_super = (state & (CTRL_MASK | MOD1_MASK | MOD4_MASK)) != 0;
    match evdev_key {
        1 => (None, 0xFF1B),   // Escape
        14 => (None, 0xFF08),  // Backspace
        15 => (None, if shift { 0xFE20 } else { 0xFF09 }), // Tab / ISO_Left_Tab
        28 | 96 => (None, 0xFF0D), // Return / KP_Enter
        29 => (None, 0xFFE3),  // Control_L
        97 => (None, 0xFFE4),  // Control_R
        42 => (None, 0xFFE1),  // Shift_L
        54 => (None, 0xFFE2),  // Shift_R
        56 => (None, 0xFFE9),  // Alt_L
        100 => (None, 0xFFEA), // Alt_R
        125 => (None, 0xFFEB), // Super_L
        126 => (None, 0xFFEC), // Super_R
        102 => (None, 0xFF50), // Home
        103 => (None, 0xFF52), // Up
        104 => (None, 0xFF55), // Page_Up
        105 => (None, 0xFF51), // Left
        106 => (None, 0xFF53), // Right
        107 => (None, 0xFF57), // End
        108 => (None, 0xFF54), // Down
        109 => (None, 0xFF56), // Page_Down
        110 => (None, 0xFF63), // Insert
        111 => (None, 0xFFFF), // Delete
        59..=68 => (None, 0xFFBE + (evdev_key - 59)), // F1..F10
        87 => (None, 0xFFC8),  // F11
        88 => (None, 0xFFC9),  // F12
        _ => {
            let pair: Option<(char, char)> = match evdev_key {
                2 => Some(('1', '!')), 3 => Some(('2', '@')), 4 => Some(('3', '#')),
                5 => Some(('4', '$')), 6 => Some(('5', '%')), 7 => Some(('6', '^')),
                8 => Some(('7', '&')), 9 => Some(('8', '*')), 10 => Some(('9', '(')),
                11 => Some(('0', ')')), 12 => Some(('-', '_')), 13 => Some(('=', '+')),
                16 => Some(('q', 'Q')), 17 => Some(('w', 'W')), 18 => Some(('e', 'E')),
                19 => Some(('r', 'R')), 20 => Some(('t', 'T')), 21 => Some(('y', 'Y')),
                22 => Some(('u', 'U')), 23 => Some(('i', 'I')), 24 => Some(('o', 'O')),
                25 => Some(('p', 'P')), 26 => Some(('[', '{')), 27 => Some((']', '}')),
                30 => Some(('a', 'A')), 31 => Some(('s', 'S')), 32 => Some(('d', 'D')),
                33 => Some(('f', 'F')), 34 => Some(('g', 'G')), 35 => Some(('h', 'H')),
                36 => Some(('j', 'J')), 37 => Some(('k', 'K')), 38 => Some(('l', 'L')),
                39 => Some((';', ':')), 40 => Some(('\'', '"')), 41 => Some(('`', '~')),
                43 => Some(('\\', '|')), 44 => Some(('z', 'Z')), 45 => Some(('x', 'X')),
                46 => Some(('c', 'C')), 47 => Some(('v', 'V')), 48 => Some(('b', 'B')),
                49 => Some(('n', 'N')), 50 => Some(('m', 'M')), 51 => Some((',', '<')),
                52 => Some(('.', '>')), 53 => Some(('/', '?')), 57 => Some((' ', ' ')),
                _ => None,
            };
            if let Some((lo, hi)) = pair {
                let ch = if shift { hi } else { lo };
                let txt = if ctrl_alt_super { None } else { Some(ch) };
                (txt, ch as u32)
            } else {
                (None, 0)
            }
        }
    }
}

// ============================================================================
// Public WaylandBackend
// ============================================================================

pub struct WaylandBackend {
    conn: Connection,
    queue: EventQueue<WlState>,
    state: WlState,
    canvas: WlShmCanvas,
    pub width: usize,
    pub height: usize,
    pub compositing: bool,
    pub refresh_hz: f64,
    pub visible: bool,
    pub has_data_control: bool,
    pub has_layer_shell: bool,
}

impl WaylandBackend {
    pub fn connect(card_w: usize, card_h: usize, shadow_margin: usize) -> Result<Self, String> {
        let conn = Connection::connect_to_env().map_err(|e| format!("Wayland connect failed: {e}"))?;
        let mut queue: EventQueue<WlState> = conn.new_event_queue();
        let qh = queue.handle();
        let display = conn.display();
        let _registry = display.get_registry(&qh, ());

        let mut state = WlState::new();
        queue.roundtrip(&mut state).map_err(|e| format!("Wayland roundtrip 1 failed: {e}"))?;

        if state.compositor.is_none() || state.shm.is_none() {
            return Err("Wayland compositor missing wl_compositor or wl_shm".into());
        }

        // Bind data-control device if supported by compositor
        if let Some(ref seat) = state.seat {
            if let Some(ref mgr) = state.ext_dc_mgr {
                state.ext_dc_dev = Some(mgr.get_data_device(seat, &qh, ()));
            } else if let Some(ref mgr) = state.wlr_dc_mgr {
                state.wlr_dc_dev = Some(mgr.get_data_device(seat, &qh, ()));
            }
        }
        queue.roundtrip(&mut state).map_err(|e| format!("Wayland roundtrip 2 failed: {e}"))?;

        let width = card_w + 2 * shadow_margin;
        let height = card_h + 2 * shadow_margin;
        let canvas = WlShmCanvas::create(width, height)?;
        if let Some(ref shm) = state.shm {
            let pool = shm.create_pool(canvas.fd.as_fd(), canvas.byte_len as i32, &qh, ());
            let buffer = pool.create_buffer(
                0,
                width as i32,
                height as i32,
                (width * 4) as i32,
                Format::Argb8888,
                &qh,
                (),
            );
            state.pool = Some(pool);
            state.buffer = Some(buffer);
        }
        let _ = conn.flush();

        let refresh_hz = state.refresh_hz;
        let has_data_control = state.ext_dc_dev.is_some() || state.wlr_dc_dev.is_some();
        let has_layer_shell = state.layer_shell.is_some();

        Ok(Self {
            conn,
            queue,
            state,
            canvas,
            width,
            height,
            compositing: true,
            refresh_hz,
            visible: false,
            has_data_control,
            has_layer_shell,
        })
    }

    pub fn fd(&self) -> RawFd {
        self.conn.backend().poll_fd().as_raw_fd()
    }

    pub fn pending_pipe_fd(&self) -> Option<RawFd> {
        self.state.pending_pipe.as_ref().map(|p| p.fd.as_raw_fd())
    }

    pub fn framebuffer_mut(&mut self) -> &mut [u32] {
        self.canvas.as_slice_mut()
    }

    pub fn hibernate_framebuffer(&mut self) {
        self.canvas.advise_dontneed();
    }

    pub fn show_popup(&mut self, position: &str, _margin: i32) {
        if self.visible {
            return;
        }
        let qh = self.queue.handle();
        let Some(ref comp) = self.state.compositor else { return };
        let surf = comp.create_surface(&qh, ());
        self.state.configured = false;

        if let Some(ref ls) = self.state.layer_shell {
            let layer = ls.get_layer_surface(
                &surf,
                None,
                Layer::Overlay,
                "clipdeck".into(),
                &qh,
                (),
            );
            layer.set_size(self.width as u32, self.height as u32);
            layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
            match position {
                "top_center" => {
                    layer.set_anchor(Anchor::Top);
                    layer.set_margin(48, 0, 0, 0);
                }
                _ => {
                    layer.set_anchor(Anchor::empty());
                }
            }
            surf.commit();
            self.state.shell = Some(SurfaceShell::Layer(layer));
        } else if let Some(ref wm) = self.state.xdg_wm_base {
            let xs = wm.get_xdg_surface(&surf, &qh, ());
            let tl = xs.get_toplevel(&qh, ());
            tl.set_app_id("clipdeck".into());
            tl.set_title("ClipDeck".into());
            tl.set_min_size(self.width as i32, self.height as i32);
            tl.set_max_size(self.width as i32, self.height as i32);
            surf.commit();
            self.state.shell = Some(SurfaceShell::Xdg(xs, tl));
        }
        self.state.surface = Some(surf);
        self.visible = true;
        let _ = self.conn.flush();
    }

    pub fn hide_popup(&mut self) {
        if !self.visible {
            return;
        }
        if let Some(shell) = self.state.shell.take() {
            match shell {
                SurfaceShell::Layer(l) => l.destroy(),
                SurfaceShell::Xdg(xs, tl) => {
                    tl.destroy();
                    xs.destroy();
                }
            }
        }
        if let Some(surf) = self.state.surface.take() {
            surf.destroy();
        }
        self.state.configured = false;
        self.visible = false;
        let _ = self.conn.flush();
    }

    pub fn present(&mut self) {
        if !self.visible || !self.state.configured {
            return;
        }
        if let (Some(ref surf), Some(ref buf)) = (&self.state.surface, &self.state.buffer) {
            surf.attach(Some(buf), 0, 0);
            surf.damage_buffer(0, 0, self.width as i32, self.height as i32);
            surf.commit();
            let _ = self.conn.flush();
        }
    }

    pub fn request_clipboard_targets(&mut self) {
        let Some((offer, mimes)) = self.state.pending_offer.take() else { return };
        let choice = select_best_mime(&mimes, self.state.save_images);
        let Some(choice) = choice else {
            destroy_offer(offer);
            return;
        };
        let (mime_str, is_image, max_bytes) = match choice {
            MimeChoice::Text(m) => (m, false, self.state.max_text_bytes),
            MimeChoice::ImagePng => ("image/png", true, self.state.max_img_bytes),
        };
        let Some((rfd, wfd)) = create_nonblock_pipe() else {
            destroy_offer(offer);
            return;
        };
        let borrowed: BorrowedFd<'_> = wfd.as_fd();
        match &offer {
            ActiveOffer::Ext(o) => o.receive(mime_str.into(), borrowed),
            ActiveOffer::Wlr(o) => o.receive(mime_str.into(), borrowed),
        }
        destroy_offer(offer);
        drop(wfd);
        let _ = self.conn.flush();
        self.state.pending_pipe = Some(PendingPipeRead {
            fd: rfd,
            is_image,
            max_bytes,
            buf: Vec::new(),
            aborted: false,
        });
    }

    pub fn set_clipboard_text(&mut self, text: String) {
        self.state.owned_clip = Some(OwnedClipboard::Text(text));
        self.publish_owned_source(&["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"]);
    }

    pub fn set_clipboard_png(&mut self, png_bytes: Vec<u8>) {
        self.state.owned_clip = Some(OwnedClipboard::Png(png_bytes));
        self.publish_owned_source(&["image/png"]);
    }

    fn publish_owned_source(&mut self, mimes: &[&str]) {
        let qh = self.queue.handle();
        if let (Some(ref mgr), Some(ref dev)) = (&self.state.ext_dc_mgr, &self.state.ext_dc_dev) {
            let src = mgr.create_data_source(&qh, ());
            for m in mimes {
                src.offer((*m).into());
            }
            dev.set_selection(Some(&src));
            self.state.owned_source = Some(OwnedSource::Ext(src));
            let _ = self.conn.flush();
        } else if let (Some(ref mgr), Some(ref dev)) = (&self.state.wlr_dc_mgr, &self.state.wlr_dc_dev) {
            let src = mgr.create_data_source(&qh, ());
            for m in mimes {
                src.offer((*m).into());
            }
            dev.set_selection(Some(&src));
            self.state.owned_source = Some(OwnedSource::Wlr(src));
            let _ = self.conn.flush();
        }
    }

    pub fn send_paste_keys(&self) {
        // Optional `wtype` synthetic Ctrl+V on wlroots compositors (non-blocking best effort)
        let _ = Command::new("wtype")
            .args(["-M", "ctrl", "-P", "v", "-p", "v", "-m", "ctrl"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }

    pub fn resolve_keycode(&self, keycode: u8, state: u16) -> (Option<char>, u32) {
        evdev_to_keysym(keycode.saturating_sub(8) as u32, state)
    }

    pub fn poll_pipe(&mut self) -> Option<X11Event> {
        let mut p = self.state.pending_pipe.take()?;
        let mut tmp = [0u8; 8192];
        loop {
            let n = unsafe {
                libc::read(
                    p.fd.as_raw_fd(),
                    tmp.as_mut_ptr().cast(),
                    tmp.len(),
                )
            };
            if n > 0 {
                let n = n as usize;
                if p.buf.len() + n > p.max_bytes {
                    p.aborted = true;
                } else if !p.aborted {
                    p.buf.extend_from_slice(&tmp[..n]);
                }
            } else if n == 0 {
                // EOF — payload complete
                if p.aborted || p.buf.is_empty() {
                    return None;
                }
                if p.is_image {
                    return Some(X11Event::ClipboardCaptured(ClipboardPayload::Png(p.buf)));
                }
                let text = String::from_utf8_lossy(&p.buf).into_owned();
                return Some(X11Event::ClipboardCaptured(ClipboardPayload::Text(text)));
            } else {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::WouldBlock {
                    // Still streaming — keep pipe open in epoll
                    self.state.pending_pipe = Some(p);
                    return None;
                }
                return None;
            }
        }
    }

    pub fn poll_events(&mut self, save_images: bool, max_text_bytes: usize, max_img_bytes: usize) -> Vec<X11Event> {
        self.state.save_images = save_images;
        self.state.max_text_bytes = max_text_bytes;
        self.state.max_img_bytes = max_img_bytes;

        let _ = self.conn.flush();
        if let Some(guard) = self.queue.prepare_read() {
            let _ = guard.read();
        }
        let _ = self.queue.dispatch_pending(&mut self.state);
        self.refresh_hz = self.state.refresh_hz;

        let mut out = std::mem::take(&mut self.state.events);
        if let Some(ev) = self.poll_pipe() {
            out.push(ev);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wayland_secret_mime_rejected_before_receive() {
        let mimes = vec![
            "text/plain;charset=utf-8".to_string(),
            "x-kde-passwordManagerHint".to_string(),
        ];
        assert_eq!(select_best_mime(&mimes, true), None);
    }

    #[test]
    fn test_wayland_mime_preference_order() {
        let mimes = vec!["STRING".into(), "text/plain;charset=utf-8".into(), "image/png".into()];
        assert_eq!(select_best_mime(&mimes, true), Some(MimeChoice::Text("text/plain;charset=utf-8")));

        let img_only = vec!["image/png".into(), "image/bmp".into()];
        assert_eq!(select_best_mime(&img_only, true), Some(MimeChoice::ImagePng));
        assert_eq!(select_best_mime(&img_only, false), None);
    }

    #[test]
    fn test_evdev_key_mapping_matches_x11_keysyms() {
        assert_eq!(evdev_to_keysym(1, 0), (None, 0xFF1B)); // Esc
        assert_eq!(evdev_to_keysym(28, 0), (None, 0xFF0D)); // Enter
        assert_eq!(evdev_to_keysym(16, 0), (Some('q'), b'q' as u32));
        assert_eq!(evdev_to_keysym(16, SHIFT_MASK), (Some('Q'), b'Q' as u32));
        assert_eq!(evdev_to_keysym(47, CTRL_MASK), (None, b'v' as u32)); // Ctrl+V suppresses text_char
    }

    #[test]
    fn test_wl_shm_memfd_canvas_and_hibernate() {
        let mut c = WlShmCanvas::create(476, 596).expect("memfd canvas");
        c.as_slice_mut()[0] = 0xFF1E1D1F;
        assert_eq!(c.as_slice_mut()[0], 0xFF1E1D1F);
        c.advise_dontneed();
    }
}
