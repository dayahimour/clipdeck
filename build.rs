//! Pure-Rust zero-dependency Windows application icon embedder.
//!
//! On Windows MSVC targets (`x86_64-pc-windows-msvc`, `aarch64-pc-windows-msvc`), converts
//! `assets/icons/clipdeck.ico` into a spec-compliant Win32 `.res` resource file (`RT_ICON` +
//! `RT_GROUP_ICON` ID 1) and passes it to `link.exe` so `clipdeck.exe`, Explorer, Taskbar,
//! and Start Menu shortcuts natively display the official ClipDeck logo.

use std::env;
use std::fs;
use std::path::PathBuf;

fn write_res_entry(out: &mut Vec<u8>, res_type: u16, res_id: u16, mem_flags: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes()); // DataSize
    out.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_type.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&mem_flags.to_le_bytes());
    out.extend_from_slice(&0x0409u16.to_le_bytes()); // LanguageId (en-US)
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

fn ico_to_win32_res(ico: &[u8]) -> Option<Vec<u8>> {
    if ico.len() < 6 {
        return None;
    }
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let ico_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    if reserved != 0 || ico_type != 1 || count == 0 || ico.len() < 6 + count * 16 {
        return None;
    }

    let mut res = Vec::with_capacity(ico.len() + 512);
    // Mandatory 32-byte empty Win32 32-bit .res header
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    res.extend_from_slice(&0xFFFFu16.to_le_bytes());
    res.extend_from_slice(&0x0000u16.to_le_bytes());
    res.extend_from_slice(&0xFFFFu16.to_le_bytes());
    res.extend_from_slice(&0x0000u16.to_le_bytes());
    res.extend_from_slice(&[0u8; 16]);

    let mut group_data = Vec::with_capacity(6 + count * 14);
    group_data.extend_from_slice(&ico[0..6]);

    for i in 0..count {
        let dir_off = 6 + i * 16;
        let bytes_in_res = u32::from_le_bytes(ico[dir_off + 8..dir_off + 12].try_into().ok()?) as usize;
        let img_off = u32::from_le_bytes(ico[dir_off + 12..dir_off + 16].try_into().ok()?) as usize;
        let img_data = ico.get(img_off..img_off.checked_add(bytes_in_res)?)?;
        let icon_id = (i + 1) as u16;
        write_res_entry(&mut res, 3 /* RT_ICON */, icon_id, 0x1010, img_data);
        group_data.extend_from_slice(&ico[dir_off..dir_off + 12]);
        group_data.extend_from_slice(&icon_id.to_le_bytes());
    }

    write_res_entry(&mut res, 14 /* RT_GROUP_ICON */, 1, 0x1030, &group_data);
    Some(res)
}

fn main() {
    println!("cargo:rerun-if-changed=assets/icons/clipdeck.ico");
    println!("cargo:rerun-if-changed=build.rs");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os != "windows" || target_env != "msvc" {
        return;
    }

    let ico_path = PathBuf::from("assets/icons/clipdeck.ico");
    let Ok(ico_bytes) = fs::read(&ico_path) else {
        println!("cargo:warning=assets/icons/clipdeck.ico not found; skipping Windows icon embed");
        return;
    };
    let Some(res_bytes) = ico_to_win32_res(&ico_bytes) else {
        println!("cargo:warning=Invalid assets/icons/clipdeck.ico; skipping Windows icon embed");
        return;
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let res_path = out_dir.join("clipdeck.res");
    fs::write(&res_path, res_bytes).expect("failed to write clipdeck.res");
    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}
