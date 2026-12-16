//! Cross-platform private filesystem paths (Linux XDG, macOS Application Support, Windows AppData).
//!
//! Enforces owner-only `0700` / `0600` permissions & `O_NOFOLLOW` on Unix, refuses symlinks and
//! path-traversal names everywhere, and isolates IPC endpoints per user.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};

pub const APP_ID: &str = "clipdeck";
pub const APP_NAME: &str = "ClipDeck";
pub const PRIVATE_DIR_MODE: u32 = 0o700;
pub const PRIVATE_FILE_MODE: u32 = 0o600;

#[cfg(unix)]
fn current_uid() -> u32 {
    unsafe { libc::geteuid() }
}

#[cfg(target_os = "linux")]
fn xdg_dir(var: &str, fallback: PathBuf) -> PathBuf {
    if let Ok(raw) = env::var(var) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_absolute() {
                return p;
            }
        }
    }
    fallback
}

pub fn home_dir() -> PathBuf {
    #[cfg(windows)]
    {
        env::var_os("USERPROFILE")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(env::temp_dir)
    }
    #[cfg(not(windows))]
    {
        env::var_os("HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"))
    }
}

/// Create `path` (and parents) and verify it is a real private directory owned by the current user.
pub fn ensure_private_dir(path: &Path) -> io::Result<PathBuf> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("Refusing symlinked directory: {}", path.display()),
            ));
        }
    }
    fs::create_dir_all(path)?;
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is not a real directory", path.display()),
        ));
    }
    #[cfg(unix)]
    {
        if meta.uid() != current_uid() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{} is not owned by the current user", path.display()),
            ));
        }
        if (meta.mode() & 0o777) != PRIVATE_DIR_MODE {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(PRIVATE_DIR_MODE));
        }
    }
    Ok(path.to_path_buf())
}

/// Enforce that an existing file is not a symlink and (on Unix) owned by current UID with `0600`.
pub fn enforce_private_file(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if meta.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("Refusing symlinked file: {}", path.display()),
        ));
    }
    #[cfg(unix)]
    {
        if meta.uid() != current_uid() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{} is not owned by the current user", path.display()),
            ));
        }
        if (meta.mode() & 0o777) != PRIVATE_FILE_MODE {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(PRIVATE_FILE_MODE));
        }
    }
    Ok(())
}

/// Write `payload` directly while refusing symlinks (with `O_NOFOLLOW | 0600` on Unix).
pub fn write_private_bytes(path: &Path, payload: &[u8]) -> io::Result<()> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("Refusing symlinked target: {}", path.display()),
            ));
        }
    }
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        opts.mode(PRIVATE_FILE_MODE).custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = opts.open(path)?;
    if let Err(e) = file.write_all(payload) {
        let _ = fs::remove_file(path);
        return Err(e);
    }
    enforce_private_file(path)?;
    Ok(())
}

/// Join a stored basename onto `folder`, refusing path traversal or symlinks.
pub fn safe_child(folder: &Path, name: &str) -> Option<PathBuf> {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
        || name == "."
        || name == ".."
    {
        return None;
    }
    let target = folder.join(name);
    if let Ok(meta) = fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() {
            return None;
        }
    }
    Some(target)
}

pub fn config_dir() -> io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let base = xdg_dir("XDG_CONFIG_HOME", home_dir().join(".config"));
        return ensure_private_dir(&base.join(APP_ID));
    }
    #[cfg(target_os = "macos")]
    {
        return ensure_private_dir(&home_dir().join("Library").join("Application Support").join(APP_NAME));
    }
    #[cfg(target_os = "windows")]
    {
        let base = env::var_os("APPDATA")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join("AppData").join("Roaming"));
        return ensure_private_dir(&base.join(APP_NAME));
    }
}

pub fn data_dir() -> io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let base = xdg_dir("XDG_DATA_HOME", home_dir().join(".local").join("share"));
        return ensure_private_dir(&base.join(APP_ID));
    }
    #[cfg(target_os = "macos")]
    {
        return ensure_private_dir(&home_dir().join("Library").join("Application Support").join(APP_NAME));
    }
    #[cfg(target_os = "windows")]
    {
        let base = env::var_os("LOCALAPPDATA")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join("AppData").join("Local"));
        return ensure_private_dir(&base.join(APP_NAME));
    }
}

pub fn cache_dir() -> io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let base = xdg_dir("XDG_CACHE_HOME", home_dir().join(".cache"));
        return ensure_private_dir(&base.join(APP_ID));
    }
    #[cfg(target_os = "macos")]
    {
        return ensure_private_dir(&home_dir().join("Library").join("Caches").join(APP_NAME));
    }
    #[cfg(target_os = "windows")]
    {
        return ensure_private_dir(&data_dir()?.join("cache"));
    }
}

pub fn images_dir() -> io::Result<PathBuf> {
    ensure_private_dir(&data_dir()?.join("images"))
}

pub fn thumbnails_dir() -> io::Result<PathBuf> {
    ensure_private_dir(&data_dir()?.join("thumbnails"))
}

pub fn database_path() -> io::Result<PathBuf> {
    Ok(data_dir()?.join("history.db"))
}

pub fn config_file_path() -> io::Result<PathBuf> {
    Ok(config_dir()?.join("settings.json"))
}

pub fn font_cache_path() -> io::Result<PathBuf> {
    Ok(cache_dir()?.join("fonts.json"))
}

#[cfg(target_os = "linux")]
pub fn autostart_file_path() -> PathBuf {
    let base = xdg_dir("XDG_CONFIG_HOME", home_dir().join(".config"));
    base.join("autostart").join(format!("{APP_ID}.desktop"))
}

pub fn runtime_dir() -> io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(raw) = env::var("XDG_RUNTIME_DIR") {
            let trimmed = raw.trim();
            let base = PathBuf::from(trimmed);
            if !trimmed.is_empty() && base.is_absolute() {
                if let Ok(meta) = fs::symlink_metadata(&base) {
                    if meta.is_dir() && !meta.file_type().is_symlink() && meta.uid() == current_uid() {
                        return ensure_private_dir(&base.join(APP_ID));
                    }
                }
            }
        }
        let fallback = env::temp_dir().join(format!("{APP_ID}-{}", current_uid()));
        return ensure_private_dir(&fallback);
    }
    #[cfg(target_os = "macos")]
    {
        let fallback = env::temp_dir().join(format!("{APP_ID}-{}", current_uid()));
        return ensure_private_dir(&fallback);
    }
    #[cfg(target_os = "windows")]
    {
        let user = env::var("USERNAME").unwrap_or_else(|_| "user".into());
        let safe: String = user.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
        return ensure_private_dir(&env::temp_dir().join(format!("{APP_ID}-{safe}")));
    }
}

pub fn ipc_socket_path() -> io::Result<PathBuf> {
    #[cfg(windows)]
    {
        let user = env::var("USERNAME").unwrap_or_else(|_| "user".into());
        let safe: String = user.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
        return Ok(PathBuf::from(format!(r"\\.\pipe\clipdeck-{safe}")));
    }
    #[cfg(not(windows))]
    {
        Ok(runtime_dir()?.join("ipc.sock"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_safe_child_blocks_traversal_and_symlinks() {
        let dir = env::temp_dir().join(format!("clipdeck-paths-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        ensure_private_dir(&dir).unwrap();
        assert_eq!(safe_child(&dir, "../../etc/passwd"), None);
        assert_eq!(safe_child(&dir, "/etc/passwd"), None);
        assert_eq!(safe_child(&dir, ".."), None);
        assert_eq!(safe_child(&dir, "."), None);
        assert_eq!(safe_child(&dir, ""), None);
        assert_eq!(safe_child(&dir, "abc.png"), Some(dir.join("abc.png")));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.join("evil.png");
            symlink("/etc/hosts", &link).unwrap();
            assert_eq!(safe_child(&dir, "evil.png"), None);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn test_private_dir_tightens_loose_permissions() {
        let dir = env::temp_dir().join(format!("clipdeck-perm-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        ensure_private_dir(&dir).unwrap();
        let mode = fs::symlink_metadata(&dir).unwrap().mode() & 0o777;
        assert_eq!(mode, 0o700);
        let _ = fs::remove_dir_all(&dir);
    }
}
