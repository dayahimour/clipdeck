//! Pure-Rust, Zero-Dependency, Zero-Thread D-Bus `StatusNotifierItem` + `com.canonical.dbusmenu`.
//!
//! Talks directly to `$DBUS_SESSION_BUS_ADDRESS` over a single non-blocking `UnixStream`
//! multiplexed inside ClipDeck's main `epoll` loop — zero `zbus`/`tokio`/GLib threads!
//!
//! Full `com.canonical.dbusmenu` v3 support (`GetLayout`, `GetGroupProperties`, `GetProperty`,
//! `Event`, `EventGroup`, `AboutToShow`, `AboutToShowGroup`, `TextDirection`, `icon-data` PNG
//! thumbnails & vector icons, and `shortcut` hints) across XFCE (`xfce4-panel` Status Tray /
//! `libdbusmenu-gtk3`), KDE Plasma, GNOME AppIndicator, and Waybar.

use std::collections::{HashMap, VecDeque};
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;

use crate::config::{format_shortcut_display, AppConfig};
use crate::i18n::tr;
use crate::linkclean::platform_of;
use crate::qoi::{decode_png_safe, decode_qoi, resize_cover};
use crate::render::icons::{
    render_color_swatch_png, render_icon_png, render_platform_png, render_rounded_rgba_png,
    render_tray_icon_argb_be,
};
use crate::render::{palette_for_theme, Color};
use crate::storage::{ClipItem, ClipStorage};

const MSG_METHOD_CALL: u8 = 1;
const MSG_METHOD_RETURN: u8 = 2;
const MSG_ERROR: u8 = 3;
const MSG_SIGNAL: u8 = 4;

const HDR_PATH: u8 = 1;
const HDR_INTERFACE: u8 = 2;
const HDR_MEMBER: u8 = 3;
const HDR_ERROR_NAME: u8 = 4;
const HDR_REPLY_SERIAL: u8 = 5;
const HDR_DESTINATION: u8 = 6;
const HDR_SENDER: u8 = 7;
const HDR_SIGNATURE: u8 = 8;

const ID_OPEN: i32 = 1;
const ID_SEP1: i32 = 2;
const ID_RECENT_HDR: i32 = 3;
const ID_RECENT_BASE: i32 = 100;
const ID_EMPTY: i32 = 99;
const ID_SEP2: i32 = 10;
const ID_PAUSE: i32 = 11;
const ID_CLEAR: i32 = 12;
const ID_SETTINGS: i32 = 13;
const ID_SEP3: i32 = 14;
const ID_QUIT: i32 = 15;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayEvent {
    Toggle,
    QuickCopy(i64),
    TogglePause,
    ClearUnpinned,
    OpenSettings,
    Quit,
}

#[derive(Debug, Clone)]
struct MenuRow {
    id: i32,
    label: String,
    enabled: bool,
    separator: bool,
    clip_id: Option<i64>,
    icon_png: Option<Vec<u8>>,
    shortcut: Option<Vec<String>>,
}

// ============================================================================
// Minimal D-Bus Little-Endian Wire Encoder / Decoder (Spec v0.41)
// ============================================================================

struct WireWriter {
    buf: Vec<u8>,
}

impl WireWriter {
    fn new() -> Self {
        Self { buf: Vec::with_capacity(256) }
    }

    fn align(&mut self, n: usize) {
        let rem = self.buf.len() % n;
        if rem != 0 {
            self.buf.resize(self.buf.len() + (n - rem), 0);
        }
    }

    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    fn bool(&mut self, v: bool) {
        self.u32(if v { 1 } else { 0 });
    }

    fn i32(&mut self, v: i32) {
        self.align(4);
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn u32(&mut self, v: u32) {
        self.align(4);
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn string(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.buf.extend_from_slice(s.as_bytes());
        self.buf.push(0);
    }

    fn sig(&mut self, s: &str) {
        self.buf.push(s.len() as u8);
        self.buf.extend_from_slice(s.as_bytes());
        self.buf.push(0);
    }

    fn variant_string(&mut self, s: &str) {
        self.sig("s");
        self.string(s);
    }

    fn variant_objpath(&mut self, p: &str) {
        self.sig("o");
        self.string(p);
    }

    fn variant_bool(&mut self, v: bool) {
        self.sig("b");
        self.bool(v);
    }

    fn variant_u32(&mut self, v: u32) {
        self.sig("u");
        self.u32(v);
    }

    fn variant_byte_array(&mut self, bytes: &[u8]) {
        self.sig("ay");
        let a = self.begin_array(1);
        self.buf.extend_from_slice(bytes);
        self.end_array(a);
    }

    fn variant_string_array(&mut self, items: &[&str]) {
        self.sig("as");
        let a = self.begin_array(4);
        for s in items {
            self.string(s);
        }
        self.end_array(a);
    }

    /// Encode `com.canonical.dbusmenu` `shortcut` property (`aas`, e.g. `[["Super", "V"]]`).
    fn variant_shortcut(&mut self, tokens: &[String]) {
        self.sig("aas");
        let outer = self.begin_array(4);
        let inner = self.begin_array(4);
        for tok in tokens {
            self.string(tok);
        }
        self.end_array(inner);
        self.end_array(outer);
    }

    fn begin_array(&mut self, elem_align: usize) -> (usize, usize) {
        self.align(4);
        let len_pos = self.buf.len();
        self.buf.extend_from_slice(&0u32.to_le_bytes());
        self.align(elem_align);
        let data_start = self.buf.len();
        (len_pos, data_start)
    }

    fn end_array(&mut self, handle: (usize, usize)) {
        let (len_pos, data_start) = handle;
        let byte_len = (self.buf.len() - data_start) as u32;
        self.buf[len_pos..len_pos + 4].copy_from_slice(&byte_len.to_le_bytes());
    }

    fn dict_entry<F: FnOnce(&mut Self)>(&mut self, key: &str, f: F) {
        self.align(8);
        self.string(key);
        f(self);
    }

    fn write_icon_pixmap_array(&mut self, pixmaps: &[(i32, i32, Vec<u8>)]) {
        let arr = self.begin_array(8);
        for (w, h, bytes) in pixmaps {
            self.align(8);
            self.i32(*w);
            self.i32(*h);
            let ba = self.begin_array(1);
            self.buf.extend_from_slice(bytes);
            self.end_array(ba);
        }
        self.end_array(arr);
    }

    fn write_tooltip_struct(&mut self, title: &str, desc: &str) {
        self.align(8);
        self.string(""); // icon name
        let arr = self.begin_array(8);
        self.end_array(arr); // empty pixmap array
        self.string(title);
        self.string(desc);
    }
}

fn dbus_type_align(sig: &str) -> usize {
    match sig.as_bytes().first().copied() {
        Some(b'y' | b'g' | b'v') => 1,
        Some(b'n' | b'q') => 2,
        Some(b'b' | b'i' | b'u' | b'h' | b's' | b'o' | b'a') => 4,
        Some(b'x' | b't' | b'd' | b'(' | b'{') => 8,
        _ => 1,
    }
}

/// Length in bytes of one complete D-Bus type starting at `sig[0]`.
fn complete_type_len(sig: &str) -> Option<usize> {
    let bytes = sig.as_bytes();
    let first = *bytes.first()?;
    match first {
        b'y' | b'b' | b'n' | b'q' | b'i' | b'u' | b'x' | b't' | b'd' | b'h' | b's' | b'o' | b'g' | b'v' => Some(1),
        b'a' => Some(1 + complete_type_len(&sig[1..])?),
        b'(' | b'{' => {
            let close = if first == b'(' { b')' } else { b'}' };
            let mut idx = 1usize;
            while idx < bytes.len() && bytes[idx] != close {
                idx += complete_type_len(&sig[idx..])?;
            }
            if idx < bytes.len() && bytes[idx] == close {
                Some(idx + 1)
            } else {
                None
            }
        }
        _ => None,
    }
}

struct WireReader<'a> {
    buf: &'a [u8],
    pos: usize,
    le: bool,
}

impl<'a> WireReader<'a> {
    fn new(buf: &'a [u8], le: bool) -> Self {
        Self { buf, pos: 0, le }
    }

    fn align(&mut self, n: usize) {
        let rem = self.pos % n;
        if rem != 0 {
            self.pos = (self.pos + (n - rem)).min(self.buf.len());
        }
    }

    fn skip_bytes(&mut self, n: usize) -> Option<()> {
        let end = self.pos.checked_add(n)?;
        if end > self.buf.len() {
            return None;
        }
        self.pos = end;
        Some(())
    }

    fn u8(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn u32(&mut self) -> Option<u32> {
        self.align(4);
        let s = self.buf.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(if self.le {
            u32::from_le_bytes([s[0], s[1], s[2], s[3]])
        } else {
            u32::from_be_bytes([s[0], s[1], s[2], s[3]])
        })
    }

    fn i32(&mut self) -> Option<i32> {
        Some(self.u32()? as i32)
    }

    fn string(&mut self) -> Option<String> {
        let len = self.u32()? as usize;
        let s = self.buf.get(self.pos..self.pos + len)?;
        self.pos = self.pos.checked_add(len + 1)?; // skip NUL
        Some(String::from_utf8_lossy(s).into_owned())
    }

    fn sig(&mut self) -> Option<String> {
        let len = self.u8()? as usize;
        let s = self.buf.get(self.pos..self.pos + len)?;
        self.pos = self.pos.checked_add(len + 1)?;
        Some(String::from_utf8_lossy(s).into_owned())
    }

    fn i32_array(&mut self) -> Option<Vec<i32>> {
        let byte_len = self.u32()? as usize;
        self.align(4);
        let end = self.pos.checked_add(byte_len)?;
        if end > self.buf.len() {
            return None;
        }
        let mut out = Vec::with_capacity(byte_len / 4);
        while self.pos + 4 <= end {
            out.push(self.i32()?);
        }
        self.pos = end;
        Some(out)
    }

    fn skip_variant(&mut self) -> Option<()> {
        let inner = self.sig()?;
        self.skip_value(&inner)
    }

    fn skip_value(&mut self, sig: &str) -> Option<()> {
        let first = *sig.as_bytes().first()?;
        match first {
            b'y' => self.skip_bytes(1),
            b'n' | b'q' => {
                self.align(2);
                self.skip_bytes(2)
            }
            b'b' | b'i' | b'u' | b'h' => {
                self.align(4);
                self.skip_bytes(4)
            }
            b'x' | b't' | b'd' => {
                self.align(8);
                self.skip_bytes(8)
            }
            b's' | b'o' => {
                let _ = self.string()?;
                Some(())
            }
            b'g' => {
                let _ = self.sig()?;
                Some(())
            }
            b'v' => self.skip_variant(),
            b'a' => {
                let byte_len = self.u32()? as usize;
                let elem_align = dbus_type_align(&sig[1..]);
                self.align(elem_align);
                self.skip_bytes(byte_len)
            }
            b'(' | b'{' => {
                let close = if first == b'(' { b')' } else { b'}' };
                self.align(8);
                let mut idx = 1usize;
                let bytes = sig.as_bytes();
                while idx < bytes.len() && bytes[idx] != close {
                    let tlen = complete_type_len(&sig[idx..])?;
                    self.skip_value(&sig[idx..idx + tlen])?;
                    idx += tlen;
                }
                Some(())
            }
            _ => None,
        }
    }
}

#[derive(Debug)]
struct IncomingMsg {
    msg_type: u8,
    serial: u32,
    path: String,
    interface: String,
    member: String,
    sender: String,
    body: Vec<u8>,
    le: bool,
}

fn build_dbus_message(
    msg_type: u8,
    serial: u32,
    headers: &[(u8, &str, &str)], // (code, sig, str_val)
    reply_serial: Option<u32>,
    body_sig: Option<&str>,
    body: &[u8],
) -> Vec<u8> {
    let mut w = WireWriter::new();
    w.u8(b'l'); // Little-endian
    w.u8(msg_type);
    w.u8(0); // flags
    w.u8(1); // protocol version
    w.u32(body.len() as u32);
    w.u32(serial);

    let arr = w.begin_array(8);
    for &(code, sig, val) in headers {
        w.align(8);
        w.u8(code);
        w.sig(sig);
        if sig == "g" {
            w.sig(val);
        } else {
            w.string(val);
        }
    }
    if let Some(rs) = reply_serial {
        w.align(8);
        w.u8(HDR_REPLY_SERIAL);
        w.sig("u");
        w.u32(rs);
    }
    if let Some(bs) = body_sig {
        if !bs.is_empty() {
            w.align(8);
            w.u8(HDR_SIGNATURE);
            w.sig("g");
            w.sig(bs);
        }
    }
    w.end_array(arr);
    w.align(8);
    w.buf.extend_from_slice(body);
    w.buf
}

fn parse_one_message(buf: &mut Vec<u8>) -> Option<IncomingMsg> {
    if buf.len() < 16 {
        return None;
    }
    let le = buf[0] == b'l';
    let read_u32 = |off: usize| -> u32 {
        if le {
            u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
        } else {
            u32::from_be_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
        }
    };
    let msg_type = buf[1];
    let body_len = read_u32(4) as usize;
    let serial = read_u32(8);
    let hdr_arr_len = read_u32(12) as usize;
    let hdr_end = 16 + hdr_arr_len;
    let padded_hdr_end = (hdr_end + 7) & !7;
    let total = padded_hdr_end + body_len;
    if buf.len() < total {
        return None;
    }

    let mut path = String::new();
    let mut interface = String::new();
    let mut member = String::new();
    let mut sender = String::new();

    {
        let mut r = WireReader::new(&buf[16..hdr_end], le);
        while r.pos < hdr_arr_len {
            r.align(8);
            if r.pos >= hdr_arr_len {
                break;
            }
            let Some(code) = r.u8() else { break };
            let Some(sig) = r.sig() else { break };
            match sig.as_str() {
                "o" | "s" => {
                    if let Some(s) = r.string() {
                        match code {
                            HDR_PATH => path = s,
                            HDR_INTERFACE => interface = s,
                            HDR_MEMBER => member = s,
                            HDR_SENDER => sender = s,
                            _ => {}
                        }
                    }
                }
                "g" => {
                    let _ = r.sig();
                }
                "u" => {
                    let _ = r.u32();
                }
                _ => {
                    if r.skip_value(&sig).is_none() {
                        break;
                    }
                }
            }
        }
    }

    let body = buf[padded_hdr_end..total].to_vec();
    buf.drain(..total);
    Some(IncomingMsg {
        msg_type,
        serial,
        path,
        interface,
        member,
        sender,
        body,
        le,
    })
}

fn connect_session_bus() -> io::Result<UnixStream> {
    let addr = env::var("DBUS_SESSION_BUS_ADDRESS").ok().or_else(|| {
        env::var("XDG_RUNTIME_DIR")
            .ok()
            .map(|r| format!("unix:path={r}/bus"))
    });
    let Some(addr) = addr else {
        return Err(io::Error::new(io::ErrorKind::NotFound, "No DBUS_SESSION_BUS_ADDRESS"));
    };
    for part in addr.split(';') {
        if let Some(rest) = part.strip_prefix("unix:") {
            for kv in rest.split(',') {
                if let Some(path) = kv.strip_prefix("path=") {
                    return UnixStream::connect(path);
                }
            }
        }
    }
    Err(io::Error::new(io::ErrorKind::NotFound, "Unsupported D-Bus address"))
}

fn sasl_handshake(stream: &mut UnixStream) -> io::Result<()> {
    let uid_str = unsafe { libc::geteuid() }.to_string();
    let hex_uid: String = uid_str.bytes().map(|b| format!("{b:02x}")).collect();
    stream.write_all(format!("\0AUTH EXTERNAL {hex_uid}\r\n").as_bytes())?;
    let mut line = Vec::new();
    let mut b = [0u8; 1];
    while line.len() < 256 {
        stream.read_exact(&mut b)?;
        line.push(b[0]);
        if line.ends_with(b"\r\n") {
            break;
        }
    }
    if !line.starts_with(b"OK ") {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "D-Bus SASL AUTH EXTERNAL rejected"));
    }
    stream.write_all(b"BEGIN\r\n")?;
    Ok(())
}

/// Format a one-line D-Bus menu label with GTK mnemonic underscore escaping (`_` -> `__`).
fn format_menu_label(s: &str) -> String {
    let one_line = s
        .chars()
        .take(200)
        .filter(|&c| c != '\0')
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let truncated = if one_line.chars().count() > 46 {
        let head: String = one_line.chars().take(45).collect();
        format!("{}…", head.trim_end())
    } else {
        one_line
    };
    truncated.replace('_', "__")
}

/// Convert ClipDeck shortcut notation (`Super+V`, `Ctrl+Shift+P`) into `dbusmenu` `aas` tokens.
fn shortcut_to_dbusmenu_tokens(sc: &str) -> Option<Vec<String>> {
    let trimmed = sc.trim();
    if trimmed.is_empty() {
        return None;
    }
    let tokens: Vec<String> = trimmed
        .split('+')
        .filter(|t| !t.is_empty())
        .map(|t| match t {
            "Ctrl" => "Control".to_string(),
            other => other.to_string(),
        })
        .collect();
    if tokens.is_empty() { None } else { Some(tokens) }
}

pub struct TrayClient {
    stream: UnixStream,
    read_buf: Vec<u8>,
    write_queue: VecDeque<u8>,
    next_serial: u32,
    service_name: String,
    paused: bool,
    rtl: bool,
    tooltip: String,
    menu_revision: u32,
    menu_rows: Vec<MenuRow>,
    icons_active: Vec<(i32, i32, Vec<u8>)>,
    icons_paused: Vec<(i32, i32, Vec<u8>)>,
    /// Bounded cache of 24x24 rounded PNG thumbnails for recent image clips (`clip_id -> PNG bytes`).
    thumb_png_cache: HashMap<i64, Vec<u8>>,
    /// Cached 16x16 SVG/platform icon PNGs (`cache_key -> PNG bytes`).
    icon_png_cache: HashMap<String, Vec<u8>>,
}

impl TrayClient {
    /// Connect to the Linux session D-Bus and register as a StatusNotifierItem (non-fatal if absent).
    pub fn connect(
        items: &[ClipItem],
        excluded_ids: &[i64],
        storage: &ClipStorage,
        paused: bool,
        cfg: &AppConfig,
    ) -> Option<Self> {
        let mut stream = connect_session_bus().ok()?;
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(500)));
        let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(500)));
        sasl_handshake(&mut stream).ok()?;
        let _ = stream.set_nonblocking(true);

        let service_name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
        let icons_active = vec![
            (22, 22, render_tray_icon_argb_be(22, false)),
            (32, 32, render_tray_icon_argb_be(32, false)),
        ];
        let icons_paused = vec![
            (22, 22, render_tray_icon_argb_be(22, true)),
            (32, 32, render_tray_icon_argb_be(32, true)),
        ];

        let mut client = Self {
            stream,
            read_buf: Vec::with_capacity(4096),
            write_queue: VecDeque::new(),
            next_serial: 1,
            service_name: service_name.clone(),
            paused,
            rtl: cfg.language == "ar",
            tooltip: String::new(),
            menu_revision: 1,
            menu_rows: Vec::new(),
            icons_active,
            icons_paused,
            thumb_png_cache: HashMap::with_capacity(16),
            icon_png_cache: HashMap::with_capacity(24),
        };
        client.rebuild_menu_data(items, excluded_ids, storage, paused, cfg);

        // 1. Hello()
        client.send_call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "Hello",
            None,
            &[],
        );
        // 2. RequestName(service_name, 0)
        let mut bw = WireWriter::new();
        bw.string(&service_name);
        bw.u32(0);
        client.send_call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "RequestName",
            Some("su"),
            &bw.buf,
        );
        // 3. Subscribe to NameOwnerChanged for StatusNotifierWatcher so laptop reboots
        // (where clipdeck.service starts before xfce4-panel/Waybar) & panel restarts
        // always trigger automatic tray re-registration!
        let mut mw = WireWriter::new();
        mw.string("type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.kde.StatusNotifierWatcher'");
        client.send_call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "AddMatch",
            Some("s"),
            &mw.buf,
        );
        // 4. RegisterStatusNotifierItem(service_name) immediately (in case watcher is already up)
        client.register_with_watcher();
        client.flush();
        Some(client)
    }

    pub fn register_with_watcher(&mut self) {
        let mut rw = WireWriter::new();
        rw.string(&self.service_name);
        self.send_call(
            "org.kde.StatusNotifierWatcher",
            "/StatusNotifierWatcher",
            "org.kde.StatusNotifierWatcher",
            "RegisterStatusNotifierItem",
            Some("s"),
            &rw.buf,
        );
    }

    pub fn fd(&self) -> RawFd {
        self.stream.as_raw_fd()
    }

    pub fn has_pending_write(&self) -> bool {
        !self.write_queue.is_empty()
    }

    pub fn flush_writes(&mut self) {
        self.flush();
    }

    fn alloc_serial(&mut self) -> u32 {
        let s = self.next_serial;
        self.next_serial = self.next_serial.wrapping_add(1).max(1);
        s
    }

    fn queue_bytes(&mut self, bytes: &[u8]) {
        self.write_queue.extend(bytes);
    }

    fn flush(&mut self) {
        while !self.write_queue.is_empty() {
            let (s1, _) = self.write_queue.as_slices();
            match self.stream.write(s1) {
                Ok(0) => break,
                Ok(n) => {
                    self.write_queue.drain(..n);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => {
                    self.write_queue.clear();
                    break;
                }
            }
        }
    }

    fn send_call(&mut self, dest: &str, path: &str, iface: &str, member: &str, sig: Option<&str>, body: &[u8]) {
        let serial = self.alloc_serial();
        let msg = build_dbus_message(
            MSG_METHOD_CALL,
            serial,
            &[
                (HDR_PATH, "o", path),
                (HDR_INTERFACE, "s", iface),
                (HDR_MEMBER, "s", member),
                (HDR_DESTINATION, "s", dest),
            ],
            None,
            sig,
            body,
        );
        self.queue_bytes(&msg);
    }

    fn send_signal(&mut self, path: &str, iface: &str, member: &str, sig: Option<&str>, body: &[u8]) {
        let serial = self.alloc_serial();
        let msg = build_dbus_message(
            MSG_SIGNAL,
            serial,
            &[
                (HDR_PATH, "o", path),
                (HDR_INTERFACE, "s", iface),
                (HDR_MEMBER, "s", member),
            ],
            None,
            sig,
            body,
        );
        self.queue_bytes(&msg);
    }

    fn send_reply(&mut self, dest: &str, reply_serial: u32, sig: Option<&str>, body: &[u8]) {
        let serial = self.alloc_serial();
        let msg = build_dbus_message(
            MSG_METHOD_RETURN,
            serial,
            &[(HDR_DESTINATION, "s", dest)],
            Some(reply_serial),
            sig,
            body,
        );
        self.queue_bytes(&msg);
    }

    fn send_error(&mut self, dest: &str, reply_serial: u32, err_name: &str) {
        let serial = self.alloc_serial();
        let msg = build_dbus_message(
            MSG_ERROR,
            serial,
            &[
                (HDR_ERROR_NAME, "s", err_name),
                (HDR_DESTINATION, "s", dest),
            ],
            Some(reply_serial),
            None,
            &[],
        );
        self.queue_bytes(&msg);
    }

    fn cached_icon_png(&mut self, name: &str, color: Color) -> Option<Vec<u8>> {
        let key = format!("ic:{name}:{:08x}", color.to_premul_u32());
        if let Some(bytes) = self.icon_png_cache.get(&key) {
            return Some(bytes.clone());
        }
        let png = render_icon_png(name, color, 16)?;
        if self.icon_png_cache.len() > 48 {
            self.icon_png_cache.clear();
        }
        self.icon_png_cache.insert(key, png.clone());
        Some(png)
    }

    fn cached_platform_png(&mut self, pid: &str, mono_color: Color) -> Option<Vec<u8>> {
        let key = format!("pm:{pid}:{:08x}", mono_color.to_premul_u32());
        if let Some(bytes) = self.icon_png_cache.get(&key) {
            return Some(bytes.clone());
        }
        let png = render_platform_png(pid, mono_color, 16)?;
        if self.icon_png_cache.len() > 48 {
            self.icon_png_cache.clear();
        }
        self.icon_png_cache.insert(key, png.clone());
        Some(png)
    }

    fn cached_image_thumb_png(&mut self, item: &ClipItem, storage: &ClipStorage) -> Option<Vec<u8>> {
        if let Some(bytes) = self.thumb_png_cache.get(&item.id) {
            return Some(bytes.clone());
        }
        let path = storage
            .resolve_thumb_path(item)
            .filter(|p| p.is_file())
            .or_else(|| storage.resolve_image_path(item).filter(|p| p.is_file()))?;
        let raw = fs::read(&path).ok()?;
        let decoded = if path.extension().and_then(|e| e.to_str()) == Some("qoi") {
            decode_qoi(&raw).ok()?
        } else {
            decode_png_safe(&raw).ok()?
        };
        let cover = resize_cover(&decoded, 24, 24);
        let png = render_rounded_rgba_png(&cover, 4.0)?;
        if self.thumb_png_cache.len() >= 16 {
            self.thumb_png_cache.clear();
        }
        self.thumb_png_cache.insert(item.id, png.clone());
        Some(png)
    }

    fn rebuild_menu_data(
        &mut self,
        items: &[ClipItem],
        excluded_ids: &[i64],
        storage: &ClipStorage,
        paused: bool,
        cfg: &AppConfig,
    ) {
        let lang = cfg.language.as_str();
        let pal = palette_for_theme(&cfg.theme);
        let ic_col = pal.text_secondary;
        self.paused = paused;
        self.rtl = lang == "ar";
        self.tooltip = if paused {
            if lang == "ar" {
                "ClipDeck — التسجيل متوقف".into()
            } else {
                "ClipDeck — recording paused".into()
            }
        } else {
            format!("ClipDeck — {}", format_shortcut_display(&cfg.shortcuts.global_toggle))
        };

        let mut rows = Vec::with_capacity(18);
        rows.push(MenuRow {
            id: ID_OPEN,
            label: tr("tray_open", lang).into(),
            enabled: true,
            separator: false,
            clip_id: None,
            icon_png: self.cached_icon_png("clipboard", pal.accent),
            shortcut: shortcut_to_dbusmenu_tokens(&cfg.shortcuts.global_toggle),
        });
        rows.push(MenuRow {
            id: ID_SEP1,
            label: String::new(),
            enabled: true,
            separator: true,
            clip_id: None,
            icon_png: None,
            shortcut: None,
        });
        rows.push(MenuRow {
            id: ID_RECENT_HDR,
            label: tr("tray_recent", lang).into(),
            enabled: false,
            separator: false,
            clip_id: None,
            icon_png: None,
            shortcut: None,
        });

        let recent: Vec<&ClipItem> = items
            .iter()
            .filter(|it| !excluded_ids.contains(&it.id))
            .take(8)
            .collect();

        if recent.is_empty() {
            rows.push(MenuRow {
                id: ID_EMPTY,
                label: tr("tray_empty", lang).into(),
                enabled: false,
                separator: false,
                clip_id: None,
                icon_png: None,
                shortcut: None,
            });
        } else {
            for (i, item) in recent.into_iter().enumerate() {
                let raw = if item.kind == "image" {
                    format!("{} · {}×{}", tr("kind_image", lang), item.image_width, item.image_height)
                } else {
                    item.text_content.as_deref().unwrap_or(&item.preview_text).to_string()
                };
                let prefix = if item.pinned { "★ " } else { "" };

                let icon_png = if item.kind == "image" {
                    self.cached_image_thumb_png(item, storage)
                        .or_else(|| self.cached_icon_png("image", ic_col))
                } else if item.pinned {
                    self.cached_icon_png("pin_filled", pal.accent)
                } else if item.subtype == "color" {
                    item.text_content
                        .as_deref()
                        .and_then(Color::from_hex)
                        .and_then(|sw| render_color_swatch_png(sw, pal.hairline_strong, 16))
                        .or_else(|| self.cached_icon_png("palette", ic_col))
                } else if item.subtype == "url" {
                    item.text_content
                        .as_deref()
                        .and_then(|u| platform_of(u.trim()))
                        .and_then(|pid| self.cached_platform_png(pid, pal.text_primary))
                        .or_else(|| self.cached_icon_png("link", ic_col))
                } else {
                    let ic_name = match item.subtype.as_str() {
                        "code" => "code",
                        "email" => "mail",
                        "color" => "palette",
                        _ => "text",
                    };
                    self.cached_icon_png(ic_name, ic_col)
                };

                rows.push(MenuRow {
                    id: ID_RECENT_BASE + i as i32,
                    label: format!("{prefix}{}", format_menu_label(&raw)),
                    enabled: true,
                    separator: false,
                    clip_id: Some(item.id),
                    icon_png,
                    shortcut: None,
                });
            }
        }
        rows.push(MenuRow {
            id: ID_SEP2,
            label: String::new(),
            enabled: true,
            separator: true,
            clip_id: None,
            icon_png: None,
            shortcut: None,
        });
        rows.push(MenuRow {
            id: ID_PAUSE,
            label: tr(if paused { "tray_resume" } else { "tray_pause" }, lang).into(),
            enabled: true,
            separator: false,
            clip_id: None,
            icon_png: self.cached_icon_png(if paused { "play" } else { "pause" }, ic_col),
            shortcut: None,
        });
        rows.push(MenuRow {
            id: ID_CLEAR,
            label: tr("tray_clear_unpinned", lang).into(),
            enabled: true,
            separator: false,
            clip_id: None,
            icon_png: self.cached_icon_png("trash", ic_col),
            shortcut: None,
        });
        rows.push(MenuRow {
            id: ID_SETTINGS,
            label: tr("tray_settings", lang).into(),
            enabled: true,
            separator: false,
            clip_id: None,
            icon_png: self.cached_icon_png("settings", ic_col),
            shortcut: None,
        });
        rows.push(MenuRow {
            id: ID_SEP3,
            label: String::new(),
            enabled: true,
            separator: true,
            clip_id: None,
            icon_png: None,
            shortcut: None,
        });
        rows.push(MenuRow {
            id: ID_QUIT,
            label: tr("tray_quit", lang).into(),
            enabled: true,
            separator: false,
            clip_id: None,
            icon_png: self.cached_icon_png("close", ic_col),
            shortcut: None,
        });
        self.menu_rows = rows;
    }

    /// Update tray state + emit `LayoutUpdated`, `NewIcon`, and `NewToolTip` over D-Bus.
    pub fn update_state(
        &mut self,
        items: &[ClipItem],
        excluded_ids: &[i64],
        storage: &ClipStorage,
        paused: bool,
        cfg: &AppConfig,
    ) {
        let icon_changed = self.paused != paused;
        self.rebuild_menu_data(items, excluded_ids, storage, paused, cfg);
        self.menu_revision = self.menu_revision.wrapping_add(1).max(1);

        let mut lw = WireWriter::new();
        lw.u32(self.menu_revision);
        lw.i32(0);
        self.send_signal("/MenuBar", "com.canonical.dbusmenu", "LayoutUpdated", Some("ui"), &lw.buf);

        if icon_changed {
            self.send_signal("/StatusNotifierItem", "org.kde.StatusNotifierItem", "NewIcon", None, &[]);
        }
        self.send_signal("/StatusNotifierItem", "org.kde.StatusNotifierItem", "NewToolTip", None, &[]);
        self.flush();
    }

    /// Non-blocking drain of D-Bus traffic; returns high-level tray actions to dispatch.
    pub fn poll_events(&mut self) -> Vec<TrayEvent> {
        let mut tmp = [0u8; 4096];
        loop {
            match self.stream.read(&mut tmp) {
                Ok(0) => break,
                Ok(n) => self.read_buf.extend_from_slice(&tmp[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }

        let mut out = Vec::new();
        while let Some(msg) = parse_one_message(&mut self.read_buf) {
            if msg.msg_type == MSG_METHOD_CALL {
                let evs = self.handle_method_call(&msg);
                out.extend(evs);
            } else if msg.msg_type == MSG_SIGNAL
                && msg.interface == "org.freedesktop.DBus"
                && msg.member == "NameOwnerChanged"
            {
                let mut r = WireReader::new(&msg.body, msg.le);
                let name = r.string().unwrap_or_default();
                let _old_owner = r.string().unwrap_or_default();
                let new_owner = r.string().unwrap_or_default();
                if name == "org.kde.StatusNotifierWatcher" && !new_owner.is_empty() {
                    self.register_with_watcher();
                }
            }
        }
        self.flush();
        out
    }

    fn handle_method_call(&mut self, msg: &IncomingMsg) -> Vec<TrayEvent> {
        let mut out = Vec::new();
        let iface = msg.interface.as_str();
        let member = msg.member.as_str();
        let is_menu_path = msg.path == "/MenuBar";

        match (iface, member) {
            ("org.freedesktop.DBus.Introspectable", "Introspect") | ("", "Introspect") => {
                let xml = if is_menu_path {
                    DBUSMENU_INTROSPECT_XML
                } else {
                    SNI_INTROSPECT_XML
                };
                let mut w = WireWriter::new();
                w.string(xml);
                self.send_reply(&msg.sender, msg.serial, Some("s"), &w.buf);
            }
            ("org.freedesktop.DBus.Properties", "Get") | ("", "Get") => {
                let mut r = WireReader::new(&msg.body, msg.le);
                let prop_iface = r.string().unwrap_or_default();
                let prop = r.string().unwrap_or_default();
                if let Some(body) = self.encode_single_property(&prop_iface, &prop) {
                    self.send_reply(&msg.sender, msg.serial, Some("v"), &body);
                } else {
                    self.send_error(&msg.sender, msg.serial, "org.freedesktop.DBus.Error.UnknownProperty");
                }
            }
            ("org.freedesktop.DBus.Properties", "GetAll") | ("", "GetAll") => {
                let mut r = WireReader::new(&msg.body, msg.le);
                let prop_iface = r.string().unwrap_or_default();
                let target_iface = if prop_iface.is_empty() && is_menu_path {
                    "com.canonical.dbusmenu"
                } else {
                    prop_iface.as_str()
                };
                let body = self.encode_all_properties(target_iface);
                self.send_reply(&msg.sender, msg.serial, Some("a{sv}"), &body);
            }
            ("org.kde.StatusNotifierItem", "Activate")
            | ("org.kde.StatusNotifierItem", "SecondaryActivate")
            | ("", "Activate")
            | ("", "SecondaryActivate") => {
                self.send_reply(&msg.sender, msg.serial, None, &[]);
                out.push(TrayEvent::Toggle);
            }
            ("org.kde.StatusNotifierItem", "ContextMenu")
            | ("org.kde.StatusNotifierItem", "Scroll")
            | ("", "ContextMenu")
            | ("", "Scroll") => {
                self.send_reply(&msg.sender, msg.serial, None, &[]);
            }
            ("com.canonical.dbusmenu", "GetLayout") | ("", "GetLayout") => {
                let mut r = WireReader::new(&msg.body, msg.le);
                let parent_id = r.i32().unwrap_or(0);
                let body = self.encode_menu_layout(parent_id);
                self.send_reply(&msg.sender, msg.serial, Some("u(ia{sv}av)"), &body);
            }
            ("com.canonical.dbusmenu", "GetGroupProperties") | ("", "GetGroupProperties") => {
                let mut r = WireReader::new(&msg.body, msg.le);
                let req_ids = r.i32_array().unwrap_or_default();
                let mut w = WireWriter::new();
                let arr = w.begin_array(8);
                if req_ids.is_empty() || req_ids.contains(&0) {
                    w.align(8);
                    w.i32(0);
                    let root_props = w.begin_array(8);
                    w.dict_entry("children-display", |w| w.variant_string("submenu"));
                    w.end_array(root_props);
                }
                for row in &self.menu_rows {
                    if !req_ids.is_empty() && !req_ids.contains(&row.id) {
                        continue;
                    }
                    w.align(8);
                    w.i32(row.id);
                    Self::encode_row_props(&mut w, row);
                }
                w.end_array(arr);
                self.send_reply(&msg.sender, msg.serial, Some("a(ia{sv})"), &w.buf);
            }
            ("com.canonical.dbusmenu", "GetProperty") | ("", "GetProperty") => {
                let mut r = WireReader::new(&msg.body, msg.le);
                let id = r.i32().unwrap_or(0);
                let prop = r.string().unwrap_or_default();
                if let Some(body) = self.encode_menu_item_property(id, &prop) {
                    self.send_reply(&msg.sender, msg.serial, Some("v"), &body);
                } else {
                    self.send_error(&msg.sender, msg.serial, "org.freedesktop.DBus.Error.UnknownProperty");
                }
            }
            ("com.canonical.dbusmenu", "AboutToShow") | ("", "AboutToShow") => {
                let mut w = WireWriter::new();
                w.bool(false);
                self.send_reply(&msg.sender, msg.serial, Some("b"), &w.buf);
            }
            ("com.canonical.dbusmenu", "AboutToShowGroup") | ("", "AboutToShowGroup") => {
                // Out: (ai updatesNeeded, ai idErrors) -> two empty i32 arrays
                let mut w = WireWriter::new();
                let a1 = w.begin_array(4);
                w.end_array(a1);
                let a2 = w.begin_array(4);
                w.end_array(a2);
                self.send_reply(&msg.sender, msg.serial, Some("aiai"), &w.buf);
            }
            ("com.canonical.dbusmenu", "Event") | ("", "Event") => {
                let mut r = WireReader::new(&msg.body, msg.le);
                let id = r.i32().unwrap_or(0);
                let ev_name = r.string().unwrap_or_default();
                self.send_reply(&msg.sender, msg.serial, None, &[]);
                if ev_name == "clicked" {
                    if let Some(ev) = self.action_for_menu_id(id) {
                        out.push(ev);
                    }
                }
            }
            ("com.canonical.dbusmenu", "EventGroup") | ("", "EventGroup") => {
                // In: a(isvu) events — used by libdbusmenu-glib (xfce4-panel, GNOME AppIndicator, KDE)
                let clicked_ids = parse_event_group_clicks(&msg.body, msg.le);
                let mut w = WireWriter::new();
                let errs = w.begin_array(4);
                w.end_array(errs);
                self.send_reply(&msg.sender, msg.serial, Some("ai"), &w.buf);
                for id in clicked_ids {
                    if let Some(ev) = self.action_for_menu_id(id) {
                        out.push(ev);
                    }
                }
            }
            _ => {
                self.send_error(&msg.sender, msg.serial, "org.freedesktop.DBus.Error.UnknownMethod");
            }
        }
        out
    }

    fn action_for_menu_id(&self, id: i32) -> Option<TrayEvent> {
        match id {
            ID_OPEN => Some(TrayEvent::Toggle),
            ID_PAUSE => Some(TrayEvent::TogglePause),
            ID_CLEAR => Some(TrayEvent::ClearUnpinned),
            ID_SETTINGS => Some(TrayEvent::OpenSettings),
            ID_QUIT => Some(TrayEvent::Quit),
            other => self
                .menu_rows
                .iter()
                .find(|r| r.id == other)
                .and_then(|r| r.clip_id)
                .map(TrayEvent::QuickCopy),
        }
    }

    fn encode_menu_item_property(&self, id: i32, prop: &str) -> Option<Vec<u8>> {
        let mut w = WireWriter::new();
        if id == 0 {
            if prop == "children-display" {
                w.variant_string("submenu");
                return Some(w.buf);
            }
            return None;
        }
        let row = self.menu_rows.iter().find(|r| r.id == id)?;
        match prop {
            "type" if row.separator => w.variant_string("separator"),
            "label" if !row.separator => w.variant_string(&row.label),
            "enabled" => w.variant_bool(row.enabled),
            "visible" => w.variant_bool(true),
            "icon-data" => {
                let png = row.icon_png.as_ref()?;
                w.variant_byte_array(png);
            }
            "shortcut" => {
                let sc = row.shortcut.as_ref()?;
                w.variant_shortcut(sc);
            }
            _ => return None,
        }
        Some(w.buf)
    }

    fn encode_single_property(&self, iface: &str, prop: &str) -> Option<Vec<u8>> {
        let mut w = WireWriter::new();
        if iface == "com.canonical.dbusmenu" {
            match prop {
                "Version" => w.variant_u32(3),
                "Status" => w.variant_string("normal"),
                "TextDirection" => w.variant_string(if self.rtl { "rtl" } else { "ltr" }),
                "IconThemePath" => w.variant_string_array(&[]),
                _ => return None,
            }
            return Some(w.buf);
        }
        match prop {
            "Category" => w.variant_string("ApplicationStatus"),
            "Id" => w.variant_string("clipdeck"),
            "Title" => w.variant_string("ClipDeck"),
            "Status" => w.variant_string("Active"),
            "WindowId" => w.variant_u32(0),
            "IconName" | "OverlayIconName" | "AttentionIconName" | "AttentionMovieName" => w.variant_string(""),
            "IconThemePath" => w.variant_string(""),
            "ItemIsMenu" => w.variant_bool(false),
            "Menu" => w.variant_objpath("/MenuBar"),
            "IconPixmap" => {
                w.sig("a(iiay)");
                let pix = if self.paused { &self.icons_paused } else { &self.icons_active };
                w.write_icon_pixmap_array(pix);
            }
            "ToolTip" => {
                w.sig("(sa(iiay)ss)");
                w.write_tooltip_struct("ClipDeck", &self.tooltip);
            }
            _ => return None,
        }
        Some(w.buf)
    }

    fn encode_all_properties(&self, iface: &str) -> Vec<u8> {
        let mut w = WireWriter::new();
        let arr = w.begin_array(8);
        if iface == "com.canonical.dbusmenu" {
            w.dict_entry("Version", |w| w.variant_u32(3));
            w.dict_entry("Status", |w| w.variant_string("normal"));
            w.dict_entry("TextDirection", |w| w.variant_string(if self.rtl { "rtl" } else { "ltr" }));
            w.dict_entry("IconThemePath", |w| w.variant_string_array(&[]));
        } else {
            w.dict_entry("Category", |w| w.variant_string("ApplicationStatus"));
            w.dict_entry("Id", |w| w.variant_string("clipdeck"));
            w.dict_entry("Title", |w| w.variant_string("ClipDeck"));
            w.dict_entry("Status", |w| w.variant_string("Active"));
            w.dict_entry("WindowId", |w| w.variant_u32(0));
            w.dict_entry("IconName", |w| w.variant_string(""));
            w.dict_entry("ItemIsMenu", |w| w.variant_bool(false));
            w.dict_entry("Menu", |w| w.variant_objpath("/MenuBar"));
            w.dict_entry("IconPixmap", |w| {
                w.sig("a(iiay)");
                let pix = if self.paused { &self.icons_paused } else { &self.icons_active };
                w.write_icon_pixmap_array(pix);
            });
            w.dict_entry("ToolTip", |w| {
                w.sig("(sa(iiay)ss)");
                w.write_tooltip_struct("ClipDeck", &self.tooltip);
            });
        }
        w.end_array(arr);
        w.buf
    }

    fn encode_row_props(w: &mut WireWriter, row: &MenuRow) {
        let dict = w.begin_array(8);
        if row.separator {
            w.dict_entry("type", |w| w.variant_string("separator"));
            w.dict_entry("visible", |w| w.variant_bool(true));
        } else {
            w.dict_entry("label", |w| w.variant_string(&row.label));
            w.dict_entry("enabled", |w| w.variant_bool(row.enabled));
            w.dict_entry("visible", |w| w.variant_bool(true));
            if let Some(ref png) = row.icon_png {
                w.dict_entry("icon-data", |w| w.variant_byte_array(png));
            }
            if let Some(ref sc) = row.shortcut {
                w.dict_entry("shortcut", |w| w.variant_shortcut(sc));
            }
        }
        w.end_array(dict);
    }

    fn encode_menu_layout(&self, parent_id: i32) -> Vec<u8> {
        let mut w = WireWriter::new();
        w.u32(self.menu_revision);
        // Root or requested leaf node: (ia{sv}av)
        w.align(8);
        if parent_id != 0 {
            if let Some(row) = self.menu_rows.iter().find(|r| r.id == parent_id) {
                w.i32(row.id);
                Self::encode_row_props(&mut w, row);
                let sub = w.begin_array(1);
                w.end_array(sub);
                return w.buf;
            }
        }
        w.i32(0);
        let root_props = w.begin_array(8);
        w.dict_entry("children-display", |w| w.variant_string("submenu"));
        w.end_array(root_props);

        let children = w.begin_array(1); // array of variants -> elem align 1!
        for row in &self.menu_rows {
            w.sig("(ia{sv}av)");
            w.align(8);
            w.i32(row.id);
            Self::encode_row_props(&mut w, row);
            let sub = w.begin_array(1);
            w.end_array(sub);
        }
        w.end_array(children);
        w.buf
    }

    pub fn service_name(&self) -> &str {
        &self.service_name
    }
}

/// Decode `com.canonical.dbusmenu.EventGroup` body (`a(isvu)`) and return all clicked menu item IDs.
fn parse_event_group_clicks(body: &[u8], le: bool) -> Vec<i32> {
    let mut out = Vec::new();
    let mut r = WireReader::new(body, le);
    let Some(arr_len) = r.u32().map(|v| v as usize) else {
        return out;
    };
    r.align(8); // struct alignment inside `a(isvu)`
    let Some(end) = r.pos.checked_add(arr_len) else {
        return out;
    };
    let end = end.min(body.len());
    while r.pos < end {
        r.align(8);
        if r.pos >= end {
            break;
        }
        let Some(id) = r.i32() else { break };
        let Some(ev_name) = r.string() else { break };
        if r.skip_variant().is_none() {
            break;
        }
        if r.u32().is_none() {
            break;
        }
        if ev_name == "clicked" {
            out.push(id);
        }
    }
    out
}

const SNI_INTROSPECT_XML: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
"http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node>
  <interface name="org.kde.StatusNotifierItem">
    <property name="Category" type="s" access="read"/>
    <property name="Id" type="s" access="read"/>
    <property name="Title" type="s" access="read"/>
    <property name="Status" type="s" access="read"/>
    <property name="IconName" type="s" access="read"/>
    <property name="IconPixmap" type="a(iiay)" access="read"/>
    <property name="ItemIsMenu" type="b" access="read"/>
    <property name="Menu" type="o" access="read"/>
    <property name="ToolTip" type="(sa(iiay)ss)" access="read"/>
    <method name="Activate"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
    <method name="SecondaryActivate"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
    <method name="ContextMenu"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
    <signal name="NewIcon"/>
    <signal name="NewToolTip"/>
  </interface>
</node>"#;

const DBUSMENU_INTROSPECT_XML: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
"http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node>
  <interface name="com.canonical.dbusmenu">
    <property name="Version" type="u" access="read"/>
    <property name="TextDirection" type="s" access="read"/>
    <property name="Status" type="s" access="read"/>
    <property name="IconThemePath" type="as" access="read"/>
    <method name="GetLayout">
      <arg name="parentId" type="i" direction="in"/>
      <arg name="recursionDepth" type="i" direction="in"/>
      <arg name="propertyNames" type="as" direction="in"/>
      <arg name="revision" type="u" direction="out"/>
      <arg name="layout" type="(ia{sv}av)" direction="out"/>
    </method>
    <method name="GetGroupProperties">
      <arg name="ids" type="ai" direction="in"/>
      <arg name="propertyNames" type="as" direction="in"/>
      <arg name="properties" type="a(ia{sv})" direction="out"/>
    </method>
    <method name="GetProperty">
      <arg name="id" type="i" direction="in"/>
      <arg name="name" type="s" direction="in"/>
      <arg name="value" type="v" direction="out"/>
    </method>
    <method name="AboutToShow">
      <arg name="id" type="i" direction="in"/>
      <arg name="needUpdate" type="b" direction="out"/>
    </method>
    <method name="AboutToShowGroup">
      <arg name="ids" type="ai" direction="in"/>
      <arg name="updatesNeeded" type="ai" direction="out"/>
      <arg name="idErrors" type="ai" direction="out"/>
    </method>
    <method name="Event">
      <arg name="id" type="i" direction="in"/>
      <arg name="eventId" type="s" direction="in"/>
      <arg name="data" type="v" direction="in"/>
      <arg name="timestamp" type="u" direction="in"/>
    </method>
    <method name="EventGroup">
      <arg name="events" type="a(isvu)" direction="in"/>
      <arg name="idErrors" type="ai" direction="out"/>
    </method>
    <signal name="ItemsPropertiesUpdated">
      <arg name="updatedProps" type="a(ia{sv})"/>
      <arg name="removedProps" type="a(ias)"/>
    </signal>
    <signal name="LayoutUpdated">
      <arg name="revision" type="u"/>
      <arg name="parent" type="i"/>
    </signal>
  </interface>
</node>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dbus_wire_roundtrip_header_and_body() {
        let mut body = WireWriter::new();
        body.string("org.kde.StatusNotifierItem");
        body.string("Title");
        let mut raw = build_dbus_message(
            MSG_METHOD_CALL,
            42,
            &[
                (HDR_PATH, "o", "/StatusNotifierItem"),
                (HDR_INTERFACE, "s", "org.freedesktop.DBus.Properties"),
                (HDR_MEMBER, "s", "Get"),
                (HDR_SENDER, "s", ":1.99"),
            ],
            None,
            Some("ss"),
            &body.buf,
        );
        let msg = parse_one_message(&mut raw).expect("valid D-Bus message");
        assert!(raw.is_empty());
        assert_eq!(msg.serial, 42);
        assert_eq!(msg.path, "/StatusNotifierItem");
        assert_eq!(msg.interface, "org.freedesktop.DBus.Properties");
        assert_eq!(msg.member, "Get");
        assert_eq!(msg.sender, ":1.99");
        let mut r = WireReader::new(&msg.body, msg.le);
        assert_eq!(r.string().as_deref(), Some("org.kde.StatusNotifierItem"));
        assert_eq!(r.string().as_deref(), Some("Title"));
    }

    #[test]
    fn test_event_group_parses_multiple_events_and_variants() {
        // Encode a(isvu) with:
        // 1) (100, "hovered", variant<string>(""), 1000)
        // 2) (1, "clicked", variant<int32>(0), 1001)
        // 3) (102, "clicked", variant<string>("ok"), 1002)
        // 4) (13, "closed", variant<array<byte>>([1,2,3]), 1003)
        let mut w = WireWriter::new();
        let arr = w.begin_array(8);

        w.align(8);
        w.i32(100);
        w.string("hovered");
        w.variant_string("");
        w.u32(1000);

        w.align(8);
        w.i32(1);
        w.string("clicked");
        w.sig("i");
        w.i32(0);
        w.u32(1001);

        w.align(8);
        w.i32(102);
        w.string("clicked");
        w.variant_string("ok");
        w.u32(1002);

        w.align(8);
        w.i32(13);
        w.string("closed");
        w.variant_byte_array(&[1, 2, 3]);
        w.u32(1003);

        w.end_array(arr);

        let clicked = parse_event_group_clicks(&w.buf, true);
        assert_eq!(clicked, vec![1, 102]);
    }

    #[test]
    fn test_menu_label_escapes_gtk_mnemonics() {
        assert_eq!(format_menu_label("my_var_name"), "my__var__name");
        assert_eq!(format_menu_label("hello\n  world"), "hello world");
    }

    #[test]
    fn test_shortcut_to_dbusmenu_tokens() {
        assert_eq!(
            shortcut_to_dbusmenu_tokens("Super+V"),
            Some(vec!["Super".to_string(), "V".to_string()])
        );
        assert_eq!(
            shortcut_to_dbusmenu_tokens("Ctrl+Shift+P"),
            Some(vec!["Control".to_string(), "Shift".to_string(), "P".to_string()])
        );
        assert_eq!(shortcut_to_dbusmenu_tokens(""), None);
    }

    #[test]
    fn test_tray_icon_pixmap_renders_non_empty() {
        let active = render_tray_icon_argb_be(22, false);
        let paused = render_tray_icon_argb_be(22, true);
        assert_eq!(active.len(), 22 * 22 * 4);
        assert_ne!(active, paused);
        assert!(active.iter().any(|&b| b != 0));
    }
}
