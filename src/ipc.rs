//! Cross-platform single-instance local IPC server & client:
//! - Linux: `AF_UNIX` non-blocking socket (`0600`) with kernel `SO_PEERCRED` UID verification
//! - macOS: `AF_UNIX` non-blocking socket (`0600`) with BSD `getpeereid()` UID verification
//! - Windows: Native Win32 Named Pipe (`\\.\pipe\clipdeck-<user>`)

use std::io;
use std::path::Path;

pub const KNOWN_COMMANDS: [&str; 6] = ["toggle", "show", "hide", "pause", "settings", "quit"];

#[cfg(unix)]
mod imp {
    use super::*;
    use std::fs;
    use std::io::{Read, Write};
    use std::os::fd::{AsRawFd, RawFd};
    use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::time::Duration;

    use crate::paths::{ensure_private_dir, ipc_socket_path, PRIVATE_FILE_MODE};

    const MAX_COMMAND_BYTES: usize = 64;
    const MAX_REPLY_BYTES: usize = 4096;

    #[cfg(target_os = "linux")]
    fn peer_uid_matches(stream: &UnixStream) -> bool {
        let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let rc = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut cred as *mut libc::ucred).cast(),
                &mut len,
            )
        };
        rc == 0 && cred.uid == unsafe { libc::geteuid() }
    }

    #[cfg(target_os = "macos")]
    fn peer_uid_matches(stream: &UnixStream) -> bool {
        let mut euid: libc::uid_t = u32::MAX;
        let mut egid: libc::gid_t = u32::MAX;
        let rc = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut euid, &mut egid) };
        rc == 0 && euid == unsafe { libc::geteuid() }
    }

    pub fn send_ipc_command(cmd: &str, socket_override: Option<&Path>) -> Option<String> {
        let path = match socket_override {
            Some(p) => p.to_path_buf(),
            None => ipc_socket_path().ok()?,
        };
        if !path.exists() {
            return None;
        }
        let mut stream = UnixStream::connect(&path).ok()?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(2000)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(2000)));
        stream.write_all(format!("{}\n", cmd.trim()).as_bytes()).ok()?;

        let mut buf = Vec::with_capacity(256);
        let mut chunk = [0u8; 512];
        while buf.len() < MAX_REPLY_BYTES {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if chunk[..n].contains(&b'\n') {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        Some(String::from_utf8_lossy(&buf).trim().to_string())
    }

    fn is_server_listening(path: &Path) -> bool {
        if !path.exists() {
            return false;
        }
        if let Ok(mut probe) = UnixStream::connect(path) {
            let _ = probe.set_read_timeout(Some(Duration::from_millis(50)));
            let _ = probe.write_all(b"ping\n");
            let mut buf = [0u8; 32];
            let _ = probe.read(&mut buf);
            return true;
        }
        false
    }

    pub struct IpcServer {
        path: PathBuf,
        listener: UnixListener,
    }

    impl IpcServer {
        pub fn bind(socket_override: Option<&Path>) -> io::Result<Option<Self>> {
            let path = match socket_override {
                Some(p) => p.to_path_buf(),
                None => ipc_socket_path()?,
            };
            if is_server_listening(&path) {
                return Ok(None);
            }
            if let Some(parent) = path.parent() {
                ensure_private_dir(parent)?;
            }
            if let Ok(meta) = fs::symlink_metadata(&path) {
                if meta.file_type().is_symlink() {
                    return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Refusing symlinked IPC socket"));
                }
                if meta.uid() != unsafe { libc::geteuid() } {
                    return Err(io::Error::new(io::ErrorKind::PermissionDenied, "IPC socket owned by another user"));
                }
                if !meta.file_type().is_socket() {
                    return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Non-socket file at IPC path"));
                }
                let _ = fs::remove_file(&path);
            }

            let old_umask = unsafe { libc::umask(0o077) };
            let res = UnixListener::bind(&path);
            unsafe { libc::umask(old_umask) };
            let listener = res?;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(PRIVATE_FILE_MODE));
            listener.set_nonblocking(true)?;
            Ok(Some(Self { path, listener }))
        }

        pub fn fd(&self) -> RawFd {
            self.listener.as_raw_fd()
        }

        pub fn accept_commands<F: Fn() -> String>(&self, status_fn: F) -> Vec<String> {
            let mut cmds = Vec::new();
            loop {
                match self.listener.accept() {
                    Ok((mut conn, _)) => {
                        if !peer_uid_matches(&conn) {
                            continue;
                        }
                        let _ = conn.set_nonblocking(false);
                        let _ = conn.set_read_timeout(Some(Duration::from_millis(250)));
                        let _ = conn.set_write_timeout(Some(Duration::from_millis(250)));
                        let mut buf = [0u8; MAX_COMMAND_BYTES];
                        let n = loop {
                            match conn.read(&mut buf) {
                                Ok(n) => break n,
                                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                                Err(_) => break 0,
                            }
                        };
                        let raw = String::from_utf8_lossy(&buf[..n]).trim().to_string();
                        let resp = if raw == "ping" {
                            "pong".to_string()
                        } else if raw == "status" {
                            status_fn()
                        } else if KNOWN_COMMANDS.contains(&raw.as_str()) {
                            cmds.push(raw);
                            "ok".to_string()
                        } else {
                            "error: unknown command".to_string()
                        };
                        let _ = conn.write_all(format!("{resp}\n").as_bytes());
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(_) => break,
                }
            }
            cmds
        }
    }

    impl Drop for IpcServer {
        fn drop(&mut self) {
            if let Ok(meta) = fs::symlink_metadata(&self.path) {
                if !meta.file_type().is_symlink() && meta.file_type().is_socket() {
                    let _ = fs::remove_file(&self.path);
                }
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use std::sync::{Arc, Mutex};
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FlushFileBuffers, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ,
        FILE_GENERIC_WRITE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, WaitNamedPipeW, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };

    use crate::paths::ipc_socket_path;

    struct SendHandle(HANDLE);
    unsafe impl Send for SendHandle {}

    fn wide_null(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn send_ipc_command(cmd: &str, socket_override: Option<&Path>) -> Option<String> {
        let path = match socket_override {
            Some(p) => p.to_path_buf(),
            None => ipc_socket_path().ok()?,
        };
        let wname = wide_null(path.as_os_str());
        unsafe {
            let mut h = INVALID_HANDLE_VALUE;
            for _ in 0..10 {
                h = CreateFileW(
                    wname.as_ptr(),
                    FILE_GENERIC_READ | FILE_GENERIC_WRITE,
                    0,
                    ptr::null(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    ptr::null_mut(),
                );
                if h != INVALID_HANDLE_VALUE && !h.is_null() {
                    break;
                }
                if GetLastError() == ERROR_PIPE_BUSY {
                    WaitNamedPipeW(wname.as_ptr(), 250);
                } else {
                    return None;
                }
            }
            if h == INVALID_HANDLE_VALUE || h.is_null() {
                return None;
            }
            let req = format!("{}\n", cmd.trim());
            let mut written = 0u32;
            WriteFile(h, req.as_ptr(), req.len() as u32, &mut written, ptr::null_mut());
            let mut buf = [0u8; 2048];
            let mut read = 0u32;
            let ok = ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, &mut read, ptr::null_mut());
            CloseHandle(h);
            if ok != 0 && read > 0 {
                Some(String::from_utf8_lossy(&buf[..read as usize]).trim().to_string())
            } else {
                None
            }
        }
    }

    pub struct IpcServer {
        pending: Arc<Mutex<Vec<String>>>,
        status_text: Arc<Mutex<String>>,
        stop_pipe: Vec<u16>,
    }

    impl IpcServer {
        pub fn bind(socket_override: Option<&Path>) -> io::Result<Option<Self>> {
            let path = match socket_override {
                Some(p) => p.to_path_buf(),
                None => ipc_socket_path()?,
            };
            if send_ipc_command("ping", Some(&path)).as_deref() == Some("pong") {
                return Ok(None);
            }
            let wname = wide_null(path.as_os_str());
            // Create the Named Pipe synchronously BEFORE returning so concurrent/immediate
            // clients and duplicate-instance checks see the live pipe with zero race window.
            let pipe_handle: HANDLE = unsafe {
                CreateNamedPipeW(
                    wname.as_ptr(),
                    PIPE_ACCESS_DUPLEX,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    4096,
                    512,
                    0,
                    ptr::null(),
                )
            };
            if pipe_handle == INVALID_HANDLE_VALUE || pipe_handle.is_null() {
                return Err(io::Error::last_os_error());
            }

            let pending = Arc::new(Mutex::new(Vec::<String>::new()));
            let status_text = Arc::new(Mutex::new(format!("ClipDeck {} | state=active", env!("CARGO_PKG_VERSION"))));
            let p_bg = pending.clone();
            let s_bg = status_text.clone();
            let send_h = SendHandle(pipe_handle);

            std::thread::spawn(move || {
                let send_h = send_h;
                let h = send_h.0;
                loop {
                    let connected = unsafe {
                        ConnectNamedPipe(h, ptr::null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED
                    };
                    if !connected {
                        break;
                    }
                    let mut buf = [0u8; 64];
                    let mut read = 0u32;
                    let ok = unsafe { ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, &mut read, ptr::null_mut()) };
                    if ok != 0 && read > 0 {
                        let raw = String::from_utf8_lossy(&buf[..read as usize]).trim().to_string();
                        if raw == "__stop_pipe__" {
                            unsafe {
                                DisconnectNamedPipe(h);
                                CloseHandle(h);
                            }
                            return;
                        }
                        let resp = if raw == "ping" {
                            "pong".to_string()
                        } else if raw == "status" {
                            s_bg.lock().map(|g| g.clone()).unwrap_or_default()
                        } else if KNOWN_COMMANDS.contains(&raw.as_str()) {
                            if let Ok(mut q) = p_bg.lock() {
                                q.push(raw);
                            }
                            "ok".to_string()
                        } else {
                            "error: unknown command".to_string()
                        };
                        let out = format!("{resp}\n");
                        let mut written = 0u32;
                        unsafe {
                            WriteFile(h, out.as_ptr(), out.len() as u32, &mut written, ptr::null_mut());
                            FlushFileBuffers(h);
                        }
                    }
                    unsafe { DisconnectNamedPipe(h) };
                }
                unsafe { CloseHandle(h) };
            });

            Ok(Some(Self {
                pending,
                status_text,
                stop_pipe: wname,
            }))
        }

        pub fn accept_commands<F: Fn() -> String>(&self, status_fn: F) -> Vec<String> {
            if let Ok(mut s) = self.status_text.lock() {
                *s = status_fn();
            }
            self.pending
                .lock()
                .map(|mut q| std::mem::take(&mut *q))
                .unwrap_or_default()
        }
    }

    impl Drop for IpcServer {
        fn drop(&mut self) {
            let _ = unsafe {
                let h = CreateFileW(
                    self.stop_pipe.as_ptr(),
                    FILE_GENERIC_WRITE,
                    0,
                    ptr::null(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    ptr::null_mut(),
                );
                if h != INVALID_HANDLE_VALUE && !h.is_null() {
                    let msg = b"__stop_pipe__\n";
                    let mut w = 0u32;
                    WriteFile(h, msg.as_ptr(), msg.len() as u32, &mut w, ptr::null_mut());
                    CloseHandle(h);
                }
            };
        }
    }
}

pub use imp::{send_ipc_command, IpcServer};

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn test_ipc_roundtrip_and_peercred() {
        #[cfg(unix)]
        let sock = {
            let dir = std::env::temp_dir().join(format!("clipdeck-ipc-dir-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            dir.join("ipc.sock")
        };
        #[cfg(windows)]
        let sock = std::path::PathBuf::from(format!(r"\\.\pipe\clipdeck-test-{}", std::process::id()));

        let srv = IpcServer::bind(Some(&sock)).unwrap().expect("should bind");
        assert!(IpcServer::bind(Some(&sock)).unwrap().is_none());

        let sock_c = sock.clone();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(15));
            let r1 = send_ipc_command("status", Some(&sock_c));
            let r2 = send_ipc_command("toggle", Some(&sock_c));
            let r3 = send_ipc_command("hack_cmd", Some(&sock_c));
            (r1, r2, r3)
        });

        let mut received = Vec::new();
        for _ in 0..40 {
            let batch = srv.accept_commands(|| "ClipDeck 2.0-rust | active".into());
            received.extend(batch);
            if !received.is_empty() && handle.is_finished() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let (r1, r2, r3) = handle.join().unwrap();
        assert_eq!(r1.as_deref(), Some("ClipDeck 2.0-rust | active"));
        assert_eq!(r2.as_deref(), Some("ok"));
        assert_eq!(r3.as_deref(), Some("error: unknown command"));
        assert_eq!(received, vec!["toggle".to_string()]);
        drop(srv);
        #[cfg(unix)]
        if let Some(p) = sock.parent() {
            let _ = std::fs::remove_dir_all(p);
        }
    }
}
