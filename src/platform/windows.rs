//! Pure-Rust Native Win32 Backend for Windows 10/11 (ZERO Qt / WebView2 / GPU deps!).
//!
//! - Layered borderless translucent floating card (`WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`)
//!   presented tear-free via `UpdateLayeredWindow` + 32-bit BGRA premultiplied `DIBSection`
//! - Zero-polling clipboard notifications via `AddClipboardFormatListener` (`WM_CLIPBOARDUPDATE`)
//! - Password-manager secret format guard (`ExcludeClipboardContentFromMonitorProcessing` & `CanIncludeInClipboardHistory`)
//! - Native global hotkeys via `RegisterHotKey` (`WM_HOTKEY`)
//! - Previous-window focus capture (`GetForegroundWindow`) + synthetic `Ctrl+V` (`SendInput`)
//! - Native Windows System Tray icon (`Shell_NotifyIconW`) + native popup context menu
//! - Native UTF-16 `WM_CHAR` input (full Windows Arabic, French, English, and IME support!)
//! - Hardware Win32 pointer cursors (`IDC_ARROW`, `IDC_HAND`, `IDC_IBEAM`, `IDC_SIZEALL`)

use std::cell::RefCell;
use std::ffi::OsStr;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::ptr;
use std::time::Instant;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetMonitorInfoW, MonitorFromPoint,
    SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, EnumClipboardFormats,
    GetClipboardData, GetClipboardFormatNameW, OpenClipboard, RegisterClipboardFormatW,
    RemoveClipboardFormatListener, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, RegisterHotKey, SendInput, TrackMouseEvent, UnregisterHotKey, INPUT, INPUT_0,
    INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
    MOD_WIN, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END,
    VK_ESCAPE, VK_F1, VK_F12, VK_HOME, VK_INSERT, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR,
    VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetForegroundWindow, GetMessageW,
    GetSystemMetrics, KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassExW,
    SetCursor, SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, TrackPopupMenu,
    TranslateMessage, UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW, HCURSOR, HICON, HWND_TOPMOST,
    IDC_ARROW, IDC_HAND, IDC_IBEAM, IDC_SIZEALL, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG,
    SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOW,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTALIGN, ULW_ALPHA, WM_ACTIVATE, WM_CHAR,
    WM_CLIPBOARDUPDATE, WM_COMMAND, WM_CONTEXTMENU, WM_DESTROY, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NULL, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SETCURSOR, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WM_USER, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::app::{AppCore, PlatformHost, TrayAction, ALT_MASK, CTRL_MASK, SHIFT_MASK, SUPER_MASK};
use crate::config::{format_shortcut_display, normalize_shortcut, AppConfig};
use crate::i18n::tr;
use crate::ipc::IpcServer;
use crate::platform::{is_secret_mime, ClipboardPayload, CursorKind, DisplayEvent};
use crate::qoi::{decode_png_safe, encode_png};
use crate::render::icons::render_tray_icon_argb_be;
use crate::render::popup_view::{CARD_HEIGHT, CARD_WIDTH, SHADOW_MARGIN};
use crate::storage::{ClipItem, ClipStorage};

const WM_TRAY_ICON: u32 = WM_USER + 42;
const TIMER_FRAME: usize = 1;
const TIMER_TASK: usize = 2;
const TIMER_IPC: usize = 3;

const HOTKEY_TOGGLE: i32 = 1;
const HOTKEY_PAUSE: i32 = 2;

const MENU_OPEN: usize = 1001;
const MENU_PAUSE: usize = 1002;
const MENU_CLEAR: usize = 1003;
const MENU_SETTINGS: usize = 1004;
const MENU_QUIT: usize = 1005;
const MENU_RECENT_BASE: usize = 2000;

const CF_UNICODETEXT: u32 = 13;
const CF_DIB: u32 = 8;

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

struct DibSurface {
    hdc: HDC,
    hbmp: HBITMAP,
    old_obj: HGDIOBJ,
    pixels: *mut u32,
    width: i32,
    height: i32,
}

impl DibSurface {
    fn create(width: i32, height: i32) -> Result<Self, String> {
        unsafe {
            let hdc = CreateCompatibleDC(ptr::null_mut());
            if hdc.is_null() {
                return Err("CreateCompatibleDC failed".into());
            }
            let mut bmi: BITMAPINFO = zeroed();
            bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = width;
            bmi.bmiHeader.biHeight = -height; // Top-down DIB matches ClipDeck row order!
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;

            let mut bits: *mut core::ffi::c_void = ptr::null_mut();
            let hbmp = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
            if hbmp.is_null() || bits.is_null() {
                DeleteDC(hdc);
                return Err("CreateDIBSection failed".into());
            }
            let old_obj = SelectObject(hdc, hbmp.cast());
            Ok(Self {
                hdc,
                hbmp,
                old_obj,
                pixels: bits.cast::<u32>(),
                width,
                height,
            })
        }
    }

    fn as_slice_mut(&mut self) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.pixels, (self.width * self.height) as usize) }
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.hdc, self.old_obj);
            DeleteObject(self.hbmp.cast());
            DeleteDC(self.hdc);
        }
    }
}

struct Win32Host {
    hwnd: HWND,
    dib: DibSurface,
    visible: bool,
    win_x: i32,
    win_y: i32,
    active_cursor: CursorKind,
    cursors: [HCURSOR; 4],
    prev_foreground: HWND,
    tray_icon_active: HICON,
    tray_icon_paused: HICON,
    tray_added: bool,
    tray_recent: Vec<(i64, String)>,
    tray_paused: bool,
    tray_lang: String,
    png_format: u32,
    mouse_tracking: bool,
    fallback_fb: Vec<u32>,
}

impl Win32Host {
    fn new(hwnd: HWND, width: i32, height: i32) -> Result<Self, String> {
        let dib = DibSurface::create(width, height)?;
        let cursors = unsafe {
            [
                LoadCursorW(ptr::null_mut(), IDC_ARROW),
                LoadCursorW(ptr::null_mut(), IDC_HAND),
                LoadCursorW(ptr::null_mut(), IDC_IBEAM),
                LoadCursorW(ptr::null_mut(), IDC_SIZEALL),
            ]
        };
        let png_w = to_wide("PNG");
        let png_format = unsafe { RegisterClipboardFormatW(png_w.as_ptr()) };
        let tray_icon_active = create_tray_hicon(32, false);
        let tray_icon_paused = create_tray_hicon(32, true);

        let mut host = Self {
            hwnd,
            dib,
            visible: false,
            win_x: 200,
            win_y: 150,
            active_cursor: CursorKind::Default,
            cursors,
            prev_foreground: ptr::null_mut(),
            tray_icon_active,
            tray_icon_paused,
            tray_added: false,
            tray_recent: Vec::new(),
            tray_paused: false,
            tray_lang: "en".into(),
            png_format,
            mouse_tracking: false,
            fallback_fb: Vec::new(),
        };
        host.add_tray_icon();
        Ok(host)
    }

    fn add_tray_icon(&mut self) {
        if self.tray_icon_active.is_null() {
            return;
        }
        unsafe {
            let mut nid: NOTIFYICONDATAW = zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.hwnd;
            nid.uID = 1;
            nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            nid.uCallbackMessage = WM_TRAY_ICON;
            nid.hIcon = self.tray_icon_active;
            for (i, ch) in "ClipDeck".encode_utf16().take(127).enumerate() {
                nid.szTip[i] = ch;
            }
            if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
                self.tray_added = true;
            }
        }
    }

    fn show_tray_menu(&self) {
        unsafe {
            let hmenu = CreatePopupMenu();
            if hmenu.is_null() {
                return;
            }
            let lang = self.tray_lang.as_str();
            let add_item = |id: usize, text: &str, flags: u32| {
                let safe = text.replace('&', "&&");
                let w = to_wide(&safe);
                AppendMenuW(hmenu, flags, id, w.as_ptr());
            };
            add_item(MENU_OPEN, tr("tray_open", lang), MF_STRING);
            AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());
            add_item(0, tr("tray_recent", lang), MF_STRING | MF_GRAYED);
            if self.tray_recent.is_empty() {
                add_item(0, tr("tray_empty", lang), MF_STRING | MF_GRAYED);
            } else {
                for (i, (_, label)) in self.tray_recent.iter().take(8).enumerate() {
                    add_item(MENU_RECENT_BASE + i, label, MF_STRING);
                }
            }
            AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());
            add_item(MENU_PAUSE, tr(if self.tray_paused { "tray_resume" } else { "tray_pause" }, lang), MF_STRING);
            add_item(MENU_CLEAR, tr("tray_clear_unpinned", lang), MF_STRING);
            add_item(MENU_SETTINGS, tr("tray_settings", lang), MF_STRING);
            AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());
            add_item(MENU_QUIT, tr("tray_quit", lang), MF_STRING);

            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            SetForegroundWindow(self.hwnd);
            let align = if lang == "ar" { TPM_RIGHTALIGN } else { TPM_LEFTALIGN };
            TrackPopupMenu(hmenu, align | TPM_BOTTOMALIGN, pt.x, pt.y, 0, self.hwnd, ptr::null());
            // Required by Win32 Shell_NotifyIcon docs so clicking outside dismisses the menu reliably
            PostMessageW(self.hwnd, WM_NULL, 0, 0);
            DestroyMenu(hmenu);
        }
    }

    fn read_clipboard_payload(&self, save_images: bool, max_text_bytes: usize, max_img_bytes: usize) -> Option<DisplayEvent> {
        unsafe {
            if OpenClipboard(self.hwnd) == 0 {
                return None;
            }
            // 1. Inspect clipboard formats for password manager secret markers BEFORE reading data!
            let mut fmt = EnumClipboardFormats(0);
            let mut names = Vec::new();
            let mut has_png = false;
            let mut has_dib = false;
            let mut has_text = false;
            while fmt != 0 {
                if fmt == CF_UNICODETEXT {
                    has_text = true;
                } else if fmt == self.png_format && self.png_format != 0 {
                    has_png = true;
                } else if fmt == CF_DIB {
                    has_dib = true;
                } else {
                    let mut buf = [0u16; 128];
                    let n = GetClipboardFormatNameW(fmt, buf.as_mut_ptr(), buf.len() as i32);
                    if n > 0 {
                        names.push(String::from_utf16_lossy(&buf[..n as usize]));
                    }
                }
                fmt = EnumClipboardFormats(fmt);
            }
            if is_secret_mime(&names) {
                CloseClipboard();
                return Some(DisplayEvent::SecretSkipped);
            }
            if save_images && has_png {
                let h = GetClipboardData(self.png_format);
                if !h.is_null() {
                    let sz = GlobalSize(h);
                    if sz > 0 && sz <= max_img_bytes {
                        let p = GlobalLock(h) as *const u8;
                        if !p.is_null() {
                            let data = std::slice::from_raw_parts(p, sz).to_vec();
                            GlobalUnlock(h);
                            CloseClipboard();
                            return Some(DisplayEvent::ClipboardCaptured(ClipboardPayload::Png(data)));
                        }
                    }
                }
            }
            if save_images && has_dib && !has_text {
                let h = GetClipboardData(CF_DIB);
                if !h.is_null() {
                    let sz = GlobalSize(h);
                    if sz > size_of::<BITMAPINFOHEADER>() && sz <= max_img_bytes * 4 {
                        let p = GlobalLock(h) as *const u8;
                        if !p.is_null() {
                            let dib_bytes = std::slice::from_raw_parts(p, sz);
                            let png_opt = dib_to_png(dib_bytes);
                            GlobalUnlock(h);
                            CloseClipboard();
                            if let Some(png_data) = png_opt {
                                return Some(DisplayEvent::ClipboardCaptured(ClipboardPayload::Png(png_data)));
                            }
                            return None;
                        }
                    }
                }
            }
            if has_text {
                let h = GetClipboardData(CF_UNICODETEXT);
                if !h.is_null() {
                    let bytes = GlobalSize(h);
                    if bytes > 0 && bytes <= max_text_bytes * 2 {
                        let ptr_u16 = GlobalLock(h) as *const u16;
                        if !ptr_u16.is_null() {
                            let max_u16 = bytes / 2;
                            let slice = std::slice::from_raw_parts(ptr_u16, max_u16);
                            let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                            let text = String::from_utf16_lossy(&slice[..end]);
                            GlobalUnlock(h);
                            CloseClipboard();
                            return Some(DisplayEvent::ClipboardCaptured(ClipboardPayload::Text(text)));
                        }
                    }
                }
            }
            if save_images && has_dib {
                let h = GetClipboardData(CF_DIB);
                if !h.is_null() {
                    let sz = GlobalSize(h);
                    if sz > size_of::<BITMAPINFOHEADER>() && sz <= max_img_bytes * 4 {
                        let p = GlobalLock(h) as *const u8;
                        if !p.is_null() {
                            let dib_bytes = std::slice::from_raw_parts(p, sz);
                            let png_opt = dib_to_png(dib_bytes);
                            GlobalUnlock(h);
                            CloseClipboard();
                            if let Some(png_data) = png_opt {
                                return Some(DisplayEvent::ClipboardCaptured(ClipboardPayload::Png(png_data)));
                            }
                            return None;
                        }
                    }
                }
            }
            CloseClipboard();
            None
        }
    }
}

impl Drop for Win32Host {
    fn drop(&mut self) {
        unsafe {
            if self.tray_added {
                let mut nid: NOTIFYICONDATAW = zeroed();
                nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = self.hwnd;
                nid.uID = 1;
                Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            if !self.tray_icon_active.is_null() {
                DestroyIcon(self.tray_icon_active);
            }
            if !self.tray_icon_paused.is_null() {
                DestroyIcon(self.tray_icon_paused);
            }
        }
    }
}

impl PlatformHost for Win32Host {
    fn visible(&self) -> bool {
        self.visible
    }
    fn compositing(&self) -> bool {
        true
    }
    fn refresh_hz(&self) -> f64 {
        60.0
    }
    fn session_label(&self) -> &str {
        "WIN32 · Windows"
    }
    fn win_pos(&self) -> (i32, i32) {
        (self.win_x, self.win_y)
    }
    fn framebuffer_mut(&mut self) -> &mut [u32] {
        let _ = &self.fallback_fb;
        self.dib.as_slice_mut()
    }
    fn present(&mut self) {
        unsafe {
            let pt_dst = POINT { x: self.win_x, y: self.win_y };
            let sz = SIZE { cx: self.dib.width, cy: self.dib.height };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                self.hwnd,
                ptr::null_mut(),
                &pt_dst,
                &sz,
                self.dib.hdc,
                &pt_src,
                0,
                &blend,
                ULW_ALPHA,
            );
        }
    }
    fn hibernate_framebuffer(&mut self) {}

    fn show_popup(&mut self, position: &str, margin: i32) {
        unsafe {
            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            // Multi-monitor work area detection via MonitorFromPoint (supports 2+ monitors & taskbar!)
            let mut work = RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            };
            let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            if !hmon.is_null() {
                let mut mi: MONITORINFO = zeroed();
                mi.cbSize = size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(hmon, &mut mi) != 0 {
                    work = mi.rcWork;
                }
            }
            let sw = work.right - work.left;
            let sh = work.bottom - work.top;
            let w = self.dib.width;
            let h = self.dib.height;
            let (mut x, mut y) = match position {
                "center" => (work.left + (sw - w) / 2, work.top + (sh - h) / 2),
                "top_center" => (work.left + (sw - w) / 2, work.top + (sh as f32 * 0.12) as i32),
                _ => {
                    let cx = pt.x - w / 2;
                    let mut cy = pt.y + 12 - margin;
                    if cy + h > work.bottom {
                        cy = pt.y - h - 8 + margin;
                    }
                    (cx, cy)
                }
            };
            let pad = 10;
            let min_x = work.left + pad - margin;
            let max_x = (work.right - pad - w + margin).max(min_x);
            let min_y = work.top + pad - margin;
            let max_y = (work.bottom - pad - h + margin).max(min_y);
            x = x.clamp(min_x, max_x);
            y = y.clamp(min_y, max_y);
            self.win_x = x;
            self.win_y = y;
            SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOSIZE);
            ShowWindow(self.hwnd, SW_SHOW);
            SetForegroundWindow(self.hwnd);
            self.visible = true;
        }
    }

    fn hide_popup(&mut self) {
        unsafe {
            ShowWindow(self.hwnd, SW_HIDE);
        }
        self.visible = false;
    }

    fn move_popup(&mut self, x: i32, y: i32) {
        self.win_x = x;
        self.win_y = y;
        unsafe {
            SetWindowPos(self.hwnd, ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    fn set_cursor(&mut self, kind: CursorKind) {
        if kind == self.active_cursor {
            return;
        }
        self.active_cursor = kind;
        let idx = match kind {
            CursorKind::Default => 0,
            CursorKind::Pointer => 1,
            CursorKind::Text => 2,
            CursorKind::Move => 3,
        };
        unsafe {
            SetCursor(self.cursors[idx]);
        }
    }

    fn bind_hotkeys(&mut self, bindings: &[(&str, &str)]) {
        self.ungrab_all();
        for &(act, sc) in bindings {
            let id = match act {
                "toggle" => HOTKEY_TOGGLE,
                "pause" => HOTKEY_PAUSE,
                _ => continue,
            };
            if let Some((mods, vk)) = parse_shortcut_win32(sc) {
                unsafe {
                    RegisterHotKey(self.hwnd, id, mods | MOD_NOREPEAT, vk);
                }
            }
        }
    }

    fn ungrab_all(&mut self) {
        unsafe {
            UnregisterHotKey(self.hwnd, HOTKEY_TOGGLE);
            UnregisterHotKey(self.hwnd, HOTKEY_PAUSE);
        }
    }

    fn capture_active_window(&mut self) {
        let fg = unsafe { GetForegroundWindow() };
        if !fg.is_null() && fg != self.hwnd {
            self.prev_foreground = fg;
        }
    }

    fn restore_focus(&mut self) {
        if !self.prev_foreground.is_null() {
            unsafe {
                SetForegroundWindow(self.prev_foreground);
            }
        }
    }

    fn send_paste_keys(&mut self) {
        let make_key = |vk: u16, up: bool| -> INPUT {
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        wScan: 0,
                        dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }
        };
        let inputs = [
            make_key(VK_CONTROL, false),
            make_key(b'V' as u16, false),
            make_key(b'V' as u16, true),
            make_key(VK_CONTROL, true),
        ];
        unsafe {
            SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
        }
    }

    fn request_clipboard_read(&mut self) {}

    fn set_clipboard_text(&mut self, text: String) {
        let wide = to_wide(&text);
        let byte_len = wide.len() * 2;
        unsafe {
            if OpenClipboard(self.hwnd) == 0 {
                return;
            }
            EmptyClipboard();
            let h = GlobalAlloc(GMEM_MOVEABLE, byte_len);
            if !h.is_null() {
                let dst = GlobalLock(h) as *mut u16;
                if !dst.is_null() {
                    ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                    GlobalUnlock(h);
                    SetClipboardData(CF_UNICODETEXT, h);
                }
            }
            CloseClipboard();
        }
    }

    fn set_clipboard_png(&mut self, bytes: Vec<u8>) {
        let dib_opt = png_to_dib(&bytes);
        unsafe {
            if OpenClipboard(self.hwnd) == 0 {
                return;
            }
            EmptyClipboard();
            // Write BOTH registered PNG and universal CF_DIB so every Windows app (Paint, Word, browsers, Telegram) pastes cleanly!
            if self.png_format != 0 {
                let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
                if !h.is_null() {
                    let dst = GlobalLock(h) as *mut u8;
                    if !dst.is_null() {
                        ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
                        GlobalUnlock(h);
                        SetClipboardData(self.png_format, h);
                    }
                }
            }
            if let Some(dib) = dib_opt {
                let h = GlobalAlloc(GMEM_MOVEABLE, dib.len());
                if !h.is_null() {
                    let dst = GlobalLock(h) as *mut u8;
                    if !dst.is_null() {
                        ptr::copy_nonoverlapping(dib.as_ptr(), dst, dib.len());
                        GlobalUnlock(h);
                        SetClipboardData(CF_DIB, h);
                    }
                }
            }
            CloseClipboard();
        }
    }

    fn resolve_base_keysym(&self, keycode: u8) -> u32 {
        vk_to_keysym(keycode as u16)
    }

    fn sync_tray(&mut self, items: &[ClipItem], excluded_ids: &[i64], _storage: &ClipStorage, paused: bool, cfg: &AppConfig) {
        self.tray_paused = paused;
        self.tray_lang = cfg.language.clone();
        let lang = cfg.language.as_str();
        self.tray_recent = items
            .iter()
            .filter(|it| !excluded_ids.contains(&it.id))
            .take(8)
            .map(|it| {
                let prefix = if it.pinned { "★ " } else { "" };
                let lbl: String = if it.kind == "image" {
                    format!("{prefix}{} · {}×{}", tr("kind_image", lang), it.image_width, it.image_height)
                } else {
                    let s: String = it
                        .preview_text
                        .lines()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(44)
                        .collect();
                    format!("{prefix}{s}")
                };
                (it.id, lbl)
            })
            .collect();
        if self.tray_added {
            unsafe {
                let mut nid: NOTIFYICONDATAW = zeroed();
                nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = self.hwnd;
                nid.uID = 1;
                nid.uFlags = NIF_TIP | NIF_ICON;
                nid.hIcon = if paused { self.tray_icon_paused } else { self.tray_icon_active };
                let tip = if paused {
                    if lang == "ar" {
                        "ClipDeck — التسجيل متوقف".to_string()
                    } else {
                        "ClipDeck — recording paused".to_string()
                    }
                } else {
                    format!("ClipDeck — {}", format_shortcut_display(&cfg.shortcuts.global_toggle))
                };
                for (i, ch) in tip.encode_utf16().take(127).enumerate() {
                    nid.szTip[i] = ch;
                }
                Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }
    }
}

fn create_tray_hicon(size: u32, paused: bool) -> HICON {
    // render_tray_icon_argb_be returns big-endian premultiplied ARGB8888; convert to BGRA for Win32 CreateIcon
    let argb_be = render_tray_icon_argb_be(size, paused);
    let n = (size * size) as usize;
    let mut bgra = vec![0u8; n * 4];
    let mut mask = vec![0u8; n.div_ceil(8)];
    for i in 0..n {
        let a = argb_be[i * 4];
        let r = argb_be[i * 4 + 1];
        let g = argb_be[i * 4 + 2];
        let b = argb_be[i * 4 + 3];
        bgra[i * 4] = b;
        bgra[i * 4 + 1] = g;
        bgra[i * 4 + 2] = r;
        bgra[i * 4 + 3] = a;
        if a < 16 {
            mask[i / 8] |= 1 << (7 - (i % 8));
        }
    }
    unsafe { CreateIcon(ptr::null_mut(), size as i32, size as i32, 1, 32, mask.as_ptr(), bgra.as_ptr()) }
}

fn png_to_dib(png_bytes: &[u8]) -> Option<Vec<u8>> {
    let img = decode_png_safe(png_bytes).ok()?;
    let w = img.width as usize;
    let h = img.height as usize;
    let hdr_sz = size_of::<BITMAPINFOHEADER>();
    let mut out = vec![0u8; hdr_sz + w * h * 4];
    let hdr = BITMAPINFOHEADER {
        biSize: hdr_sz as u32,
        biWidth: img.width as i32,
        biHeight: -(img.height as i32), // top-down 32-bit BGRA
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        biSizeImage: (w * h * 4) as u32,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };
    unsafe {
        ptr::write_unaligned(out.as_mut_ptr().cast::<BITMAPINFOHEADER>(), hdr);
    }
    for i in 0..(w * h) {
        let si = i * 4;
        let di = hdr_sz + si;
        out[di] = img.pixels[si + 2];     // B
        out[di + 1] = img.pixels[si + 1]; // G
        out[di + 2] = img.pixels[si];     // R
        out[di + 3] = img.pixels[si + 3]; // A
    }
    Some(out)
}

fn dib_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < size_of::<BITMAPINFOHEADER>() {
        return None;
    }
    let hdr = unsafe { ptr::read_unaligned(dib.as_ptr().cast::<BITMAPINFOHEADER>()) };
    let w = hdr.biWidth.unsigned_abs();
    let h = hdr.biHeight.unsigned_abs();
    if w == 0 || h == 0 || (w as u64) * (h as u64) > 36_000_000 {
        return None;
    }
    if hdr.biBitCount != 32 && hdr.biBitCount != 24 {
        return None;
    }
    let bpp = (hdr.biBitCount / 8) as usize;
    let stride = ((w as usize) * bpp + 3) & !3;
    let pix_off = hdr.biSize as usize;
    if dib.len() < pix_off + stride * (h as usize) {
        return None;
    }
    let top_down = hdr.biHeight < 0;
    let mut rgba = vec![255u8; (w * h * 4) as usize];
    for y in 0..h as usize {
        let sy = if top_down { y } else { (h as usize - 1) - y };
        let src = &dib[pix_off + sy * stride..pix_off + (sy + 1) * stride];
        for x in 0..w as usize {
            let di = (y * w as usize + x) * 4;
            let si = x * bpp;
            rgba[di] = src[si + 2];
            rgba[di + 1] = src[si + 1];
            rgba[di + 2] = src[si];
            rgba[di + 3] = if bpp == 4 && src[si + 3] != 0 { src[si + 3] } else { 255 };
        }
    }
    encode_png(w, h, &rgba).ok()
}

fn parse_shortcut_win32(sc: &str) -> Option<(u32, u32)> {
    let norm = normalize_shortcut(sc);
    if norm.is_empty() {
        return None;
    }
    let mut mods = 0u32;
    let mut key = "";
    for tok in norm.split('+') {
        match tok {
            "Ctrl" => mods |= MOD_CONTROL,
            "Alt" => mods |= MOD_ALT,
            "Shift" => mods |= MOD_SHIFT,
            "Super" => mods |= MOD_WIN,
            k => key = k,
        }
    }
    let vk: u32 = match key {
        "Space" => VK_SPACE as u32,
        "Return" => VK_RETURN as u32,
        "Escape" => VK_ESCAPE as u32,
        "Tab" => VK_TAB as u32,
        "Backspace" => VK_BACK as u32,
        "Delete" => VK_DELETE as u32,
        "Insert" => VK_INSERT as u32,
        "Home" => VK_HOME as u32,
        "End" => VK_END as u32,
        "PageUp" => VK_PRIOR as u32,
        "PageDown" => VK_NEXT as u32,
        "Up" => VK_UP as u32,
        "Down" => VK_DOWN as u32,
        "Left" => VK_LEFT as u32,
        "Right" => VK_RIGHT as u32,
        "," => 0xBC, // VK_OEM_COMMA
        "." => 0xBE, // VK_OEM_PERIOD
        "/" => 0xBF, // VK_OEM_2
        "-" => 0xBD, // VK_OEM_MINUS
        "=" | "+" => 0xBB, // VK_OEM_PLUS
        ";" => 0xBA, // VK_OEM_1
        "[" => 0xDB, // VK_OEM_4
        "]" => 0xDD, // VK_OEM_6
        "\\" => 0xDC, // VK_OEM_5
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
            s.as_bytes()[0].to_ascii_uppercase() as u32
        }
        s if s.starts_with('F') => {
            let n: u32 = s[1..].parse().ok()?;
            if (1..=24).contains(&n) {
                (VK_F1 as u32) + (n - 1)
            } else {
                return None;
            }
        }
        _ => return None,
    };
    Some((mods, vk))
}

fn current_mod_state() -> u16 {
    let mut m = 0u16;
    unsafe {
        if (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 { m |= SHIFT_MASK; }
        if (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0 { m |= CTRL_MASK; }
        if (GetKeyState(VK_MENU as i32) as u16 & 0x8000) != 0 { m |= ALT_MASK; }
        if ((GetKeyState(VK_LWIN as i32) as u16 | GetKeyState(VK_RWIN as i32) as u16) & 0x8000) != 0 {
            m |= SUPER_MASK;
        }
    }
    m
}

fn vk_to_keysym(vk: u16) -> u32 {
    match vk {
        VK_ESCAPE => 0xFF1B,
        VK_BACK => 0xFF08,
        VK_TAB => 0xFF09,
        VK_RETURN => 0xFF0D,
        VK_SPACE => 0x0020,
        VK_CONTROL => 0xFFE3,
        VK_SHIFT => 0xFFE1,
        VK_MENU => 0xFFE9,
        VK_LWIN => 0xFFE7,
        VK_RWIN => 0xFFE8,
        VK_HOME => 0xFF50,
        VK_LEFT => 0xFF51,
        VK_UP => 0xFF52,
        VK_RIGHT => 0xFF53,
        VK_DOWN => 0xFF54,
        VK_PRIOR => 0xFF55,
        VK_NEXT => 0xFF56,
        VK_END => 0xFF57,
        VK_INSERT => 0xFF63,
        VK_DELETE => 0xFFFF,
        0xBA => b';' as u32,
        0xBB => b'=' as u32,
        0xBC => b',' as u32,
        0xBD => b'-' as u32,
        0xBE => b'.' as u32,
        0xBF => b'/' as u32,
        0xDB => b'[' as u32,
        0xDC => b'\\' as u32,
        0xDD => b']' as u32,
        k if (VK_F1..=VK_F12).contains(&k) => 0xFFBE + (k - VK_F1) as u32,
        k if (0x7C..=0x87).contains(&k) => 0xFFCA + (k - 0x7C) as u32, // F13..F24
        k if (0x30..=0x39).contains(&k) => k as u32,
        k if (0x41..=0x5A).contains(&k) => (k as u8 as char).to_ascii_lowercase() as u32,
        _ => 0,
    }
}

struct RuntimeSlot {
    app: AppCore,
    host: Win32Host,
    ipc: IpcServer,
    last_frame: Instant,
    frame_armed: bool,
}

thread_local! {
    static RT: RefCell<Option<RuntimeSlot>> = const { RefCell::new(None) };
}

fn sync_win32_timers(slot: &mut RuntimeSlot) {
    slot.app.paint_if_dirty(&mut slot.host);
    let want_frame = slot.app.want_frame_timer(&slot.host);
    unsafe {
        if want_frame && !slot.frame_armed {
            slot.last_frame = Instant::now();
            SetTimer(slot.host.hwnd, TIMER_FRAME, 16, None);
            slot.frame_armed = true;
        } else if !want_frame && slot.frame_armed {
            KillTimer(slot.host.hwnd, TIMER_FRAME);
            slot.frame_armed = false;
        }
        if let Some(dl) = slot.app.next_deadline() {
            let ms = dl.saturating_duration_since(Instant::now()).as_millis().clamp(10, 60_000) as u32;
            SetTimer(slot.host.hwnd, TIMER_TASK, ms, None);
        } else {
            KillTimer(slot.host.hwnd, TIMER_TASK);
        }
    }
    if !slot.app.running {
        unsafe { PostQuitMessage(0) };
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let handled = RT.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else { return false };
        let Some(slot) = guard.as_mut() else { return false };
        match msg {
            WM_HOTKEY => {
                let act = if wp as i32 == HOTKEY_TOGGLE { "toggle" } else { "pause" };
                slot.app.handle_display_event(DisplayEvent::GlobalHotkey(act.into()), &mut slot.host);
                sync_win32_timers(slot);
                true
            }
            WM_CLIPBOARDUPDATE => {
                if !slot.app.view.paused {
                    if let Some(ev) = slot.host.read_clipboard_payload(
                        slot.app.config.save_images,
                        slot.app.config.max_text_chars * 4,
                        slot.app.config.max_image_mb * 1024 * 1024,
                    ) {
                        slot.app.handle_display_event(ev, &mut slot.host);
                        sync_win32_timers(slot);
                    }
                }
                true
            }
            WM_TIMER => {
                match wp {
                    TIMER_FRAME => {
                        let now = Instant::now();
                        let dt = now.duration_since(slot.last_frame).as_secs_f64();
                        slot.last_frame = now;
                        slot.app.step_animations(dt);
                    }
                    TIMER_TASK => slot.app.process_timers(&mut slot.host),
                    TIMER_IPC => {
                        let cmds = slot.ipc.accept_commands(|| slot.app.status_line(&slot.host));
                        let had_cmds = !cmds.is_empty();
                        for c in cmds {
                            slot.app.handle_ipc_command(&c, &mut slot.host);
                        }
                        if had_cmds {
                            // Refresh cached status text immediately so the next `--status` sees updated state.
                            let _ = slot.ipc.accept_commands(|| slot.app.status_line(&slot.host));
                        }
                    }
                    _ => {}
                }
                sync_win32_timers(slot);
                true
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = (wp & 0xFFFF) as u16;
                let state = current_mod_state();
                let ks = vk_to_keysym(vk);
                // Printable keys without Ctrl/Alt arrive via WM_CHAR (full Arabic/Unicode IME!),
                // except while recording a shortcut in Settings where every physical key must reach AppCore.
                let recording = slot.app.view.settings.open && slot.app.view.settings.recording_shortcut.is_some();
                let is_ctrl_or_alt = (state & (CTRL_MASK | ALT_MASK | SUPER_MASK)) != 0;
                let is_special = ks >= 0xFF00 || is_ctrl_or_alt || recording;
                if is_special {
                    slot.app.handle_display_event(
                        DisplayEvent::KeyPress {
                            keycode: vk as u8,
                            state,
                            keysym: ks,
                            text_char: None,
                        },
                        &mut slot.host,
                    );
                    sync_win32_timers(slot);
                }
                true
            }
            WM_KEYUP | WM_SYSKEYUP => {
                let vk = (wp & 0xFFFF) as u16;
                slot.app.handle_display_event(
                    DisplayEvent::KeyRelease {
                        keycode: vk as u8,
                        keysym: vk_to_keysym(vk),
                    },
                    &mut slot.host,
                );
                sync_win32_timers(slot);
                true
            }
            WM_CHAR => {
                let recording = slot.app.view.settings.open && slot.app.view.settings.recording_shortcut.is_some();
                if !recording {
                    if let Some(ch) = char::from_u32(wp as u32) {
                        if !ch.is_control() {
                            slot.app.handle_display_event(
                                DisplayEvent::KeyPress {
                                    keycode: 0,
                                    state: current_mod_state(),
                                    keysym: ch as u32,
                                    text_char: Some(ch),
                                },
                                &mut slot.host,
                            );
                            sync_win32_timers(slot);
                        }
                    }
                }
                true
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                let x = (lp as i16) as i32;
                let y = ((lp >> 16) as i16) as i32;
                let btn = if msg == WM_LBUTTONDOWN { 1 } else { 3 };
                slot.app.handle_display_event(
                    DisplayEvent::ButtonPress {
                        x,
                        y,
                        root_x: slot.host.win_x + x,
                        root_y: slot.host.win_y + y,
                        button: btn,
                        state: current_mod_state(),
                    },
                    &mut slot.host,
                );
                sync_win32_timers(slot);
                true
            }
            WM_LBUTTONUP => {
                let x = (lp as i16) as i32;
                let y = ((lp >> 16) as i16) as i32;
                slot.app.handle_display_event(
                    DisplayEvent::ButtonRelease { x, y, button: 1, state: current_mod_state() },
                    &mut slot.host,
                );
                sync_win32_timers(slot);
                true
            }
            WM_MOUSEMOVE => {
                if !slot.host.mouse_tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut tme);
                    slot.host.mouse_tracking = true;
                }
                let x = (lp as i16) as i32;
                let y = ((lp >> 16) as i16) as i32;
                slot.app.handle_display_event(
                    DisplayEvent::Motion {
                        x,
                        y,
                        root_x: slot.host.win_x + x,
                        root_y: slot.host.win_y + y,
                    },
                    &mut slot.host,
                );
                sync_win32_timers(slot);
                true
            }
            WM_MOUSELEAVE => {
                slot.host.mouse_tracking = false;
                slot.app.handle_display_event(DisplayEvent::PointerLeave, &mut slot.host);
                sync_win32_timers(slot);
                true
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp >> 16) as i16) as i32;
                let btn = if delta > 0 { 4 } else { 5 };
                slot.app.handle_display_event(
                    DisplayEvent::ButtonPress { x: 0, y: 0, root_x: 0, root_y: 0, button: btn, state: current_mod_state() },
                    &mut slot.host,
                );
                sync_win32_timers(slot);
                true
            }
            WM_SETCURSOR => {
                let idx = match slot.host.active_cursor {
                    CursorKind::Default => 0,
                    CursorKind::Pointer => 1,
                    CursorKind::Text => 2,
                    CursorKind::Move => 3,
                };
                SetCursor(slot.host.cursors[idx]);
                true
            }
            WM_ACTIVATE => {
                if (wp & 0xFFFF) == 0 {
                    slot.app.handle_display_event(DisplayEvent::FocusOut, &mut slot.host);
                    sync_win32_timers(slot);
                }
                true
            }
            WM_TRAY_ICON => {
                let ev = (lp & 0xFFFF) as u32;
                if ev == WM_LBUTTONUP {
                    slot.app.handle_tray_action(TrayAction::Toggle, &mut slot.host);
                    sync_win32_timers(slot);
                } else if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                    slot.host.show_tray_menu();
                }
                true
            }
            WM_COMMAND => {
                let id = wp & 0xFFFF;
                let act = match id {
                    MENU_OPEN => Some(TrayAction::Toggle),
                    MENU_PAUSE => Some(TrayAction::TogglePause),
                    MENU_CLEAR => Some(TrayAction::ClearUnpinned),
                    MENU_SETTINGS => Some(TrayAction::OpenSettings),
                    MENU_QUIT => Some(TrayAction::Quit),
                    i if i >= MENU_RECENT_BASE => slot
                        .host
                        .tray_recent
                        .get(i - MENU_RECENT_BASE)
                        .map(|(cid, _)| TrayAction::QuickCopy(*cid)),
                    _ => None,
                };
                if let Some(a) = act {
                    slot.app.handle_tray_action(a, &mut slot.host);
                    sync_win32_timers(slot);
                }
                true
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                true
            }
            _ => false,
        }
    });
    if handled {
        0
    } else {
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

pub fn run_native_app(show_on_start: bool, open_settings_on_start: bool) -> Result<(), String> {
    let storage = ClipStorage::open_default().map_err(|e| format!("DB open error: {e}"))?;
    let ipc = match IpcServer::bind(None).map_err(|e| format!("IPC error: {e}"))? {
        Some(srv) => srv,
        None => return Ok(()),
    };

    let w = (CARD_WIDTH + 2 * SHADOW_MARGIN) as i32;
    let h = (CARD_HEIGHT + 2 * SHADOW_MARGIN) as i32;
    let class_name = to_wide("ClipDeckFeatherWindow");

    unsafe {
        // Opt into crisp per-monitor HiDPI rendering on Windows 10/11 (no blurry scaling!)
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hinst = GetModuleHandleW(ptr::null());
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: ptr::null_mut(),
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: ptr::null_mut(),
        };
        RegisterClassExW(&wc);

        let win_title = to_wide("ClipDeck");
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class_name.as_ptr(),
            win_title.as_ptr(),
            WS_POPUP,
            200,
            150,
            w,
            h,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null(),
        );
        if hwnd.is_null() {
            return Err("CreateWindowExW failed".into());
        }

        AddClipboardFormatListener(hwnd);
        let mut host = Win32Host::new(hwnd, w, h)?;
        let app = AppCore::new(storage, &mut host, show_on_start, open_settings_on_start);

        SetTimer(hwnd, TIMER_IPC, 50, None);
        RT.with(|cell| {
            let mut slot = RuntimeSlot {
                app,
                host,
                ipc,
                last_frame: Instant::now(),
                frame_armed: false,
            };
            sync_win32_timers(&mut slot);
            *cell.borrow_mut() = Some(slot);
        });

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        RemoveClipboardFormatListener(hwnd);
        RT.with(|cell| {
            if let Some(mut slot) = cell.borrow_mut().take() {
                slot.app.shutdown(&mut slot.host);
            }
        });
        DestroyWindow(hwnd);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_win32_shortcut_parse_and_keysym_roundtrip() {
        assert_eq!(parse_shortcut_win32("Alt+V"), Some((MOD_ALT, b'V' as u32)));
        assert_eq!(parse_shortcut_win32("Alt+Shift+V"), Some((MOD_ALT | MOD_SHIFT, b'V' as u32)));
        assert_eq!(parse_shortcut_win32("Ctrl+,"), Some((MOD_CONTROL, 0xBC)));
        assert_eq!(parse_shortcut_win32("Ctrl+Shift+Delete"), Some((MOD_CONTROL | MOD_SHIFT, VK_DELETE as u32)));
        assert_eq!(parse_shortcut_win32("Win+Space"), Some((MOD_WIN, VK_SPACE as u32)));
        assert_eq!(parse_shortcut_win32("Ctrl+F12"), Some((MOD_CONTROL, VK_F12 as u32)));
        assert_eq!(parse_shortcut_win32("Ctrl+PageUp"), Some((MOD_CONTROL, VK_PRIOR as u32)));
        assert_eq!(vk_to_keysym(VK_SPACE), 0x0020);
        assert_eq!(vk_to_keysym(0xBC), b',' as u32);
        assert_eq!(vk_to_keysym(b'1' as u16), b'1' as u32);
        assert_eq!(vk_to_keysym(b'V' as u16), b'v' as u32);
        assert_eq!(vk_to_keysym(VK_DELETE), 0xFFFF);
    }
}
