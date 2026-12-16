//! Cross-platform login autostart management:
//! - Linux: `systemd --user` service (zero-spawn wants check) or XDG `~/.config/autostart/clipdeck.desktop`
//! - Windows: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ClipDeck`
//! - macOS: `~/Library/LaunchAgents/org.clipdeck.app.plist`

use std::env;
#[cfg(not(target_os = "windows"))]
use std::fs;
#[cfg(not(target_os = "windows"))]
use std::path::PathBuf;

#[cfg(not(target_os = "windows"))]
use crate::paths::home_dir;
#[cfg(target_os = "linux")]
use crate::paths::APP_ID;
#[cfg(any(target_os = "linux", target_os = "windows"))]
use crate::paths::APP_NAME;

#[cfg(target_os = "linux")]
pub fn is_autostart_enabled() -> bool {
    let base = env::var_os("XDG_CONFIG_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"));
    let user_dir = base.join("systemd").join("user");
    let unit = format!("{APP_ID}.service");
    if user_dir.join(&unit).exists() {
        for target in ["default.target.wants", "graphical-session.target.wants"] {
            if user_dir.join(target).join(&unit).exists() {
                return true;
            }
        }
    }
    crate::paths::autostart_file_path().exists()
}

#[cfg(target_os = "linux")]
pub fn set_autostart(enabled: bool) {
    use std::process::{Command, Stdio};
    let base = env::var_os("XDG_CONFIG_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"));
    let svc = base.join("systemd").join("user").join(format!("{APP_ID}.service"));
    if svc.exists() {
        let ok = Command::new("systemctl")
            .args(["--user", "is-system-running"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| matches!(s.code(), Some(0 | 1)));
        if ok {
            let _ = Command::new("systemctl")
                .args(["--user", if enabled { "enable" } else { "disable" }, &format!("{APP_ID}.service")])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = fs::remove_file(crate::paths::autostart_file_path());
            return;
        }
    }

    let target = crate::paths::autostart_file_path();
    if !enabled {
        let _ = fs::remove_file(target);
        return;
    }
    if let Some(parent) = target.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let exec_cmd = env::current_exe()
        .map(|p| quote_desktop_arg(&p.to_string_lossy()))
        .unwrap_or_else(|_| APP_ID.to_string());
    let content = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name={APP_NAME}\n\
         Comment=Smart Clipboard Manager for Linux\n\
         Comment[ar]=مدير الحافظة الذكي لأنظمة لينكس\n\
         Exec={exec_cmd} --background\n\
         Icon={APP_ID}\n\
         Terminal=false\n\
         Categories=Utility;\n\
         X-GNOME-Autostart-enabled=true\n\
         StartupNotify=false\n"
    );
    let _ = fs::write(target, content);
}

#[cfg(target_os = "linux")]
fn quote_desktop_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| " \t\n\"'\\><~|&;$*?#()`".contains(c)) {
        return arg.to_string();
    }
    let escaped = arg
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('`', "\\`")
        .replace('$', "\\$");
    format!("\"{escaped}\"")
}

#[cfg(target_os = "windows")]
pub fn is_autostart_enabled() -> bool {
    use std::ptr;
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
        .encode_utf16()
        .collect();
    let val: Vec<u16> = format!("{APP_NAME}\0").encode_utf16().collect();
    let mut len = 0u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut len,
        )
    };
    rc == 0 && len > 0
}

#[cfg(target_os = "windows")]
pub fn set_autostart(enabled: bool) {
    use std::ptr;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_SZ,
    };
    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
        .encode_utf16()
        .collect();
    let val: Vec<u16> = format!("{APP_NAME}\0").encode_utf16().collect();
    let mut hkey: HKEY = ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_SET_VALUE, &mut hkey) };
    if rc != 0 {
        return;
    }
    if enabled {
        let exe = env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "clipdeck.exe".into());
        let cmd: Vec<u16> = format!("\"{exe}\" --background\0").encode_utf16().collect();
        unsafe {
            RegSetValueExW(
                hkey,
                val.as_ptr(),
                0,
                REG_SZ,
                cmd.as_ptr().cast::<u8>(),
                (cmd.len() * 2) as u32,
            );
        }
    } else {
        unsafe {
            RegDeleteValueW(hkey, val.as_ptr());
        }
    }
    unsafe { RegCloseKey(hkey) };
}

#[cfg(target_os = "macos")]
fn plist_path() -> PathBuf {
    home_dir()
        .join("Library")
        .join("LaunchAgents")
        .join("org.clipdeck.app.plist")
}

#[cfg(target_os = "macos")]
pub fn is_autostart_enabled() -> bool {
    plist_path().is_file()
}

#[cfg(target_os = "macos")]
pub fn set_autostart(enabled: bool) {
    let path = plist_path();
    if !enabled {
        let _ = fs::remove_file(path);
        return;
    }
    if let Some(p) = path.parent() {
        let _ = fs::create_dir_all(p);
    }
    let exe = env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "/usr/local/bin/clipdeck".into());
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
           <key>Label</key><string>org.clipdeck.app</string>\n\
           <key>ProgramArguments</key>\n\
           <array><string>{exe}</string><string>--background</string></array>\n\
           <key>RunAtLoad</key><true/>\n\
           <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>\n\
         </dict>\n\
         </plist>\n"
    );
    let _ = fs::write(path, plist);
}
