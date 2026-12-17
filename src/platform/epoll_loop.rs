//! Linux Single-Thread Zero-Idle-CPU `epoll` Host (`X11 | Wayland` + `IPC` + `D-Bus Tray` + `signalfd` + on-demand `timerfd`).
//!
//! Zero background threads. Zero polling timers:
//! - `frame_tfd` runs ONLY while spring animations are active, then disarms completely.
//! - `task_tfd` runs ONLY while a scheduled deadline (debounce / hover preview / paste / undo / hibernate) is pending.
//! - Exits cleanly with error if X11/Wayland disconnects so `systemd --user` restarts gracefully on session reconnect.

use std::os::fd::RawFd;
use std::time::{Duration, Instant};

use crate::app::{AppCore, PlatformHost, TrayAction};
use crate::config::AppConfig;
use crate::ipc::IpcServer;
use crate::platform::tray::{TrayClient, TrayEvent};
use crate::platform::wayland::WaylandBackend;
use crate::platform::x11::{ActiveWindowSnapshot, X11Backend};
use crate::platform::{CursorKind, DisplayEvent, SessionInfo};
use crate::render::popup_view::{CARD_HEIGHT, CARD_WIDTH, SHADOW_MARGIN};
use crate::storage::{ClipItem, ClipStorage};

const TOK_DISPLAY: u64 = 1;
const TOK_IPC: u64 = 2;
const TOK_SIG: u64 = 3;
const TOK_FRAME: u64 = 4;
const TOK_TASK: u64 = 5;
const TOK_TRAY: u64 = 6;
const TOK_WL_PIPE: u64 = 7;

enum DisplayBackend {
    X11(X11Backend),
    Wayland(WaylandBackend),
}

impl DisplayBackend {
    fn connect(session: &SessionInfo) -> Result<(Self, String), String> {
        if session.display_server == "wayland" {
            match WaylandBackend::connect(CARD_WIDTH, CARD_HEIGHT, SHADOW_MARGIN) {
                Ok(wl) => {
                    let has_x11 = std::env::var_os("DISPLAY").is_some_and(|s| !s.is_empty());
                    if !wl.has_data_control && has_x11 {
                        if let Ok(x11) = X11Backend::connect(CARD_WIDTH, CARD_HEIGHT, SHADOW_MARGIN) {
                            return Ok((
                                DisplayBackend::X11(x11),
                                format!("XWAYLAND · {}", session.desktop),
                            ));
                        }
                    }
                    let tag = if wl.has_layer_shell {
                        format!("WAYLAND (layer-shell) · {}", session.desktop)
                    } else {
                        format!("WAYLAND (xdg) · {}", session.desktop)
                    };
                    return Ok((DisplayBackend::Wayland(wl), tag));
                }
                Err(wl_err) => {
                    if let Ok(x11) = X11Backend::connect(CARD_WIDTH, CARD_HEIGHT, SHADOW_MARGIN) {
                        return Ok((
                            DisplayBackend::X11(x11),
                            format!("XWAYLAND · {}", session.desktop),
                        ));
                    }
                    return Err(wl_err);
                }
            }
        }
        let x11 = X11Backend::connect(CARD_WIDTH, CARD_HEIGHT, SHADOW_MARGIN)?;
        Ok((DisplayBackend::X11(x11), session.label()))
    }

    fn fd(&self) -> RawFd {
        match self {
            DisplayBackend::X11(b) => b.fd(),
            DisplayBackend::Wayland(b) => b.fd(),
        }
    }

    fn wl_pipe_fd(&self) -> Option<RawFd> {
        match self {
            DisplayBackend::X11(_) => None,
            DisplayBackend::Wayland(b) => b.pending_pipe_fd(),
        }
    }

    fn is_disconnected(&self) -> bool {
        match self {
            DisplayBackend::X11(b) => b.disconnected,
            DisplayBackend::Wayland(_) => false,
        }
    }

    fn poll_events(&mut self, save_images: bool, max_text_bytes: usize, max_img_bytes: usize) -> Vec<DisplayEvent> {
        match self {
            DisplayBackend::X11(b) => b.poll_events(save_images, max_text_bytes, max_img_bytes),
            DisplayBackend::Wayland(b) => b.poll_events(save_images, max_text_bytes, max_img_bytes),
        }
    }

    /// Non-blocking drain of events that `x11rb` already buffered in memory while awaiting a
    /// synchronous reply (e.g. `query_pointer`, `get_selection_owner`, `get_input_focus`).
    /// Must run before `epoll_wait(..., -1)` so a queued `Super+V` hotkey can never stall in RAM!
    fn drain_buffered_events(&mut self, save_images: bool, max_text_bytes: usize, max_img_bytes: usize) -> Vec<DisplayEvent> {
        match self {
            DisplayBackend::X11(b) => b.poll_events(save_images, max_text_bytes, max_img_bytes),
            DisplayBackend::Wayland(_) => Vec::new(),
        }
    }

    fn poll_wl_pipe(&mut self) -> Option<DisplayEvent> {
        match self {
            DisplayBackend::X11(_) => None,
            DisplayBackend::Wayland(b) => b.poll_pipe(),
        }
    }
}

struct LinuxHost {
    display: DisplayBackend,
    session_label: String,
    tray: Option<TrayClient>,
    last_active_win: Option<ActiveWindowSnapshot>,
}

impl PlatformHost for LinuxHost {
    fn visible(&self) -> bool {
        match &self.display {
            DisplayBackend::X11(b) => b.visible,
            DisplayBackend::Wayland(b) => b.visible,
        }
    }

    fn compositing(&self) -> bool {
        match &self.display {
            DisplayBackend::X11(b) => b.compositing,
            DisplayBackend::Wayland(b) => b.compositing,
        }
    }

    fn refresh_hz(&self) -> f64 {
        match &self.display {
            DisplayBackend::X11(b) => b.refresh_hz,
            DisplayBackend::Wayland(b) => b.refresh_hz,
        }
    }

    fn session_label(&self) -> &str {
        &self.session_label
    }

    fn win_pos(&self) -> (i32, i32) {
        match &self.display {
            DisplayBackend::X11(b) => (b.win_x as i32, b.win_y as i32),
            DisplayBackend::Wayland(_) => (0, 0),
        }
    }

    fn framebuffer_mut(&mut self) -> &mut [u32] {
        match &mut self.display {
            DisplayBackend::X11(b) => b.framebuffer_mut(),
            DisplayBackend::Wayland(b) => b.framebuffer_mut(),
        }
    }

    fn present(&mut self) {
        match &mut self.display {
            DisplayBackend::X11(b) => b.present(),
            DisplayBackend::Wayland(b) => b.present(),
        }
    }

    fn hibernate_framebuffer(&mut self) {
        match &mut self.display {
            DisplayBackend::X11(b) => b.hibernate_framebuffer(),
            DisplayBackend::Wayland(b) => b.hibernate_framebuffer(),
        }
    }

    fn show_popup(&mut self, position: &str, margin: i32) {
        match &mut self.display {
            DisplayBackend::X11(b) => b.show_popup(position, margin),
            DisplayBackend::Wayland(b) => b.show_popup(position, margin),
        }
    }

    fn hide_popup(&mut self) {
        match &mut self.display {
            DisplayBackend::X11(b) => b.hide_popup(),
            DisplayBackend::Wayland(b) => b.hide_popup(),
        }
    }

    fn move_popup(&mut self, x: i32, y: i32) {
        if let DisplayBackend::X11(b) = &mut self.display {
            b.move_popup(x, y);
        }
    }

    fn set_cursor(&mut self, kind: CursorKind) {
        if let DisplayBackend::X11(b) = &mut self.display {
            b.set_cursor(kind);
        }
    }

    fn bind_hotkeys(&mut self, bindings: &[(&str, &str)]) {
        if let DisplayBackend::X11(b) = &mut self.display {
            b.bind_hotkeys(bindings);
        }
    }

    fn ungrab_all(&mut self) {
        if let DisplayBackend::X11(b) = &mut self.display {
            b.ungrab_all();
        }
    }

    fn capture_active_window(&mut self) {
        self.last_active_win = match &self.display {
            DisplayBackend::X11(b) => b.capture_active_window(),
            DisplayBackend::Wayland(_) => None,
        };
    }

    fn restore_focus(&mut self) {
        if let (DisplayBackend::X11(b), Some(ref snap)) = (&self.display, &self.last_active_win) {
            b.restore_focus(snap);
        }
    }

    fn send_paste_keys(&mut self) {
        match &self.display {
            DisplayBackend::X11(b) => {
                let is_term = self.last_active_win.as_ref().is_some_and(|s| s.is_terminal);
                b.send_paste_keys(is_term);
            }
            DisplayBackend::Wayland(b) => b.send_paste_keys(),
        }
    }

    fn request_clipboard_read(&mut self) {
        match &mut self.display {
            DisplayBackend::X11(b) => b.request_clipboard_targets(),
            DisplayBackend::Wayland(b) => b.request_clipboard_targets(),
        }
    }

    fn set_clipboard_text(&mut self, text: String) {
        match &mut self.display {
            DisplayBackend::X11(b) => b.set_clipboard_text(text),
            DisplayBackend::Wayland(b) => b.set_clipboard_text(text),
        }
    }

    fn set_clipboard_png(&mut self, bytes: Vec<u8>) {
        match &mut self.display {
            DisplayBackend::X11(b) => b.set_clipboard_png(bytes),
            DisplayBackend::Wayland(b) => b.set_clipboard_png(bytes),
        }
    }

    fn resolve_base_keysym(&self, keycode: u8) -> u32 {
        match &self.display {
            DisplayBackend::X11(b) => b.resolve_keycode(keycode, 0).1,
            DisplayBackend::Wayland(b) => b.resolve_keycode(keycode, 0).1,
        }
    }

    fn sync_tray(&mut self, items: &[ClipItem], excluded_ids: &[i64], storage: &ClipStorage, paused: bool, cfg: &AppConfig) {
        if let Some(ref mut t) = self.tray {
            t.update_state(items, excluded_ids, storage, paused, cfg);
        } else {
            self.tray = TrayClient::connect(items, excluded_ids, storage, paused, cfg);
        }
    }
}

fn create_timerfd() -> RawFd {
    unsafe { libc::timerfd_create(libc::CLOCK_MONOTONIC, libc::TFD_NONBLOCK | libc::TFD_CLOEXEC) }
}

fn arm_timerfd_oneshot(fd: RawFd, delay: Duration) {
    let secs = delay.as_secs() as libc::time_t;
    let nsecs = delay.subsec_nanos().max(1_000) as libc::c_long;
    let spec = libc::itimerspec {
        it_interval: libc::timespec { tv_sec: 0, tv_nsec: 0 },
        it_value: libc::timespec { tv_sec: secs, tv_nsec: nsecs },
    };
    unsafe { libc::timerfd_settime(fd, 0, &spec, std::ptr::null_mut()) };
}

fn arm_timerfd_periodic(fd: RawFd, period: Duration) {
    let secs = period.as_secs() as libc::time_t;
    let nsecs = period.subsec_nanos().max(1_000_000) as libc::c_long;
    let spec = libc::itimerspec {
        it_interval: libc::timespec { tv_sec: secs, tv_nsec: nsecs },
        it_value: libc::timespec { tv_sec: secs, tv_nsec: nsecs },
    };
    unsafe { libc::timerfd_settime(fd, 0, &spec, std::ptr::null_mut()) };
}

fn disarm_timerfd(fd: RawFd) {
    let spec = libc::itimerspec {
        it_interval: libc::timespec { tv_sec: 0, tv_nsec: 0 },
        it_value: libc::timespec { tv_sec: 0, tv_nsec: 0 },
    };
    unsafe { libc::timerfd_settime(fd, 0, &spec, std::ptr::null_mut()) };
}

fn drain_u64(fd: RawFd) {
    let mut val = 0u64;
    unsafe {
        while libc::read(fd, (&mut val as *mut u64).cast(), 8) == 8 {}
    }
}

fn create_signalfd() -> RawFd {
    unsafe {
        let mut mask: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut mask);
        libc::sigaddset(&mut mask, libc::SIGINT);
        libc::sigaddset(&mut mask, libc::SIGTERM);
        libc::sigprocmask(libc::SIG_BLOCK, &mask, std::ptr::null_mut());
        libc::signalfd(-1, &mask, libc::SFD_NONBLOCK | libc::SFD_CLOEXEC)
    }
}

pub fn run_native_app(show_on_start: bool, open_settings_on_start: bool) -> Result<(), String> {
    let session = SessionInfo::detect();
    let storage = ClipStorage::open_default().map_err(|e| format!("DB open error: {e}"))?;

    let ipc = match IpcServer::bind(None).map_err(|e| format!("IPC error: {e}"))? {
        Some(srv) => srv,
        None => return Ok(()),
    };

    let (display, session_label) = DisplayBackend::connect(&session)?;
    let mut host = LinuxHost {
        display,
        session_label,
        tray: None,
        last_active_win: None,
    };

    let mut app = AppCore::new(storage, &mut host, show_on_start, open_settings_on_start);

    let frame_period = Duration::from_secs_f64(1.0 / host.refresh_hz().clamp(30.0, 240.0));
    let epfd = unsafe { libc::epoll_create1(libc::EPOLL_CLOEXEC) };
    let sigfd = create_signalfd();
    let frame_tfd = create_timerfd();
    let task_tfd = create_timerfd();

    let add_ep = |fd: RawFd, tok: u64| unsafe {
        let mut ev = libc::epoll_event {
            events: libc::EPOLLIN as u32,
            u64: tok,
        };
        libc::epoll_ctl(epfd, libc::EPOLL_CTL_ADD, fd, &mut ev);
    };
    add_ep(host.display.fd(), TOK_DISPLAY);
    add_ep(ipc.fd(), TOK_IPC);
    add_ep(sigfd, TOK_SIG);
    add_ep(frame_tfd, TOK_FRAME);
    add_ep(task_tfd, TOK_TASK);

    let mut frame_armed = false;
    let mut last_frame_time = Instant::now();
    let mut registered_wl_pipe: Option<RawFd> = None;
    let mut registered_tray_fd: Option<(RawFd, bool)> = None; // (fd, epollout_armed)
    let mut disconnected_err: Option<String> = None;
    let mut events = [libc::epoll_event { events: 0, u64: 0 }; 16];

    while app.running {
        // Drain any X11 events that x11rb buffered in memory during synchronous replies before sleeping!
        loop {
            let buffered = host.display.drain_buffered_events(
                app.config.save_images,
                app.config.max_text_chars * 4,
                app.config.max_image_mb * 1024 * 1024,
            );
            if host.display.is_disconnected() {
                disconnected_err = Some("Display server connection lost".into());
                app.running = false;
                break;
            }
            if buffered.is_empty() {
                break;
            }
            for dev in buffered {
                app.handle_display_event(dev, &mut host);
            }
            if !app.running {
                break;
            }
        }
        if !app.running {
            break;
        }

        app.paint_if_dirty(&mut host);

        let cur_tray = host.tray.as_ref().map(|t| (t.fd(), t.has_pending_write()));
        if cur_tray != registered_tray_fd {
            match (registered_tray_fd, cur_tray) {
                (Some((old_fd, _)), None) => {
                    unsafe { libc::epoll_ctl(epfd, libc::EPOLL_CTL_DEL, old_fd, std::ptr::null_mut()) };
                }
                (Some((old_fd, _)), Some((new_fd, want_out))) if old_fd == new_fd => {
                    let mut ev = libc::epoll_event {
                        events: (libc::EPOLLIN | if want_out { libc::EPOLLOUT } else { 0 }) as u32,
                        u64: TOK_TRAY,
                    };
                    unsafe { libc::epoll_ctl(epfd, libc::EPOLL_CTL_MOD, new_fd, &mut ev) };
                }
                (old, Some((new_fd, want_out))) => {
                    if let Some((old_fd, _)) = old {
                        unsafe { libc::epoll_ctl(epfd, libc::EPOLL_CTL_DEL, old_fd, std::ptr::null_mut()) };
                    }
                    let mut ev = libc::epoll_event {
                        events: (libc::EPOLLIN | if want_out { libc::EPOLLOUT } else { 0 }) as u32,
                        u64: TOK_TRAY,
                    };
                    unsafe { libc::epoll_ctl(epfd, libc::EPOLL_CTL_ADD, new_fd, &mut ev) };
                }
                (None, None) => {}
            }
            registered_tray_fd = cur_tray;
        }

        let cur_wl_pipe = host.display.wl_pipe_fd();
        if cur_wl_pipe != registered_wl_pipe {
            if let Some(old_fd) = registered_wl_pipe.take() {
                unsafe { libc::epoll_ctl(epfd, libc::EPOLL_CTL_DEL, old_fd, std::ptr::null_mut()) };
            }
            if let Some(new_fd) = cur_wl_pipe {
                add_ep(new_fd, TOK_WL_PIPE);
                registered_wl_pipe = Some(new_fd);
            }
        }

        let want_frame = app.want_frame_timer(&host);
        if want_frame && !frame_armed {
            last_frame_time = Instant::now();
            arm_timerfd_periodic(frame_tfd, frame_period);
            frame_armed = true;
        } else if !want_frame && frame_armed {
            disarm_timerfd(frame_tfd);
            frame_armed = false;
        }

        if let Some(dl) = app.next_deadline() {
            let delay = dl.saturating_duration_since(Instant::now());
            arm_timerfd_oneshot(task_tfd, delay.max(Duration::from_millis(1)));
        } else {
            disarm_timerfd(task_tfd);
        }

        let n = unsafe { libc::epoll_wait(epfd, events.as_mut_ptr(), events.len() as i32, -1) };
        if n < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }

        for ev in &events[..n as usize] {
            match ev.u64 {
                TOK_SIG => app.running = false,
                TOK_FRAME => {
                    drain_u64(frame_tfd);
                    let now_i = Instant::now();
                    let dt = now_i.duration_since(last_frame_time).as_secs_f64();
                    last_frame_time = now_i;
                    app.step_animations(dt);
                }
                TOK_TASK => {
                    drain_u64(task_tfd);
                    app.process_timers(&mut host);
                }
                TOK_TRAY => {
                    if (ev.events & ((libc::EPOLLERR | libc::EPOLLHUP) as u32)) != 0 {
                        if let Some(old) = host.tray.take() {
                            unsafe { libc::epoll_ctl(epfd, libc::EPOLL_CTL_DEL, old.fd(), std::ptr::null_mut()) };
                            registered_tray_fd = None;
                        }
                        continue;
                    }
                    if (ev.events & (libc::EPOLLOUT as u32)) != 0 {
                        if let Some(ref mut t) = host.tray {
                            t.flush_writes();
                        }
                    }
                    let tevs = host.tray.as_mut().map(|t| t.poll_events()).unwrap_or_default();
                    for tev in tevs {
                        let act = match tev {
                            TrayEvent::Toggle => TrayAction::Toggle,
                            TrayEvent::QuickCopy(id) => TrayAction::QuickCopy(id),
                            TrayEvent::TogglePause => TrayAction::TogglePause,
                            TrayEvent::ClearUnpinned => TrayAction::ClearUnpinned,
                            TrayEvent::OpenSettings => TrayAction::OpenSettings,
                            TrayEvent::Quit => TrayAction::Quit,
                        };
                        app.handle_tray_action(act, &mut host);
                    }
                }
                TOK_IPC => {
                    let cmds = ipc.accept_commands(|| app.status_line(&host));
                    for cmd in cmds {
                        app.handle_ipc_command(&cmd, &mut host);
                    }
                }
                TOK_DISPLAY | TOK_WL_PIPE => {
                    if ev.u64 == TOK_DISPLAY && (ev.events & ((libc::EPOLLERR | libc::EPOLLHUP) as u32)) != 0 {
                        disconnected_err = Some("Display server disconnected".into());
                        app.running = false;
                        break;
                    }
                    let devs = if ev.u64 == TOK_WL_PIPE {
                        host.display.poll_wl_pipe().into_iter().collect::<Vec<_>>()
                    } else {
                        host.display.poll_events(
                            app.config.save_images,
                            app.config.max_text_chars * 4,
                            app.config.max_image_mb * 1024 * 1024,
                        )
                    };
                    if host.display.is_disconnected() {
                        disconnected_err = Some("Display server connection lost".into());
                        app.running = false;
                        break;
                    }
                    for dev in devs {
                        app.handle_display_event(dev, &mut host);
                    }
                }
                _ => {}
            }
        }
    }

    app.shutdown(&mut host);
    unsafe {
        libc::close(task_tfd);
        libc::close(frame_tfd);
        libc::close(sigfd);
        libc::close(epfd);
    }
    if let Some(err) = disconnected_err {
        return Err(err);
    }
    Ok(())
}
