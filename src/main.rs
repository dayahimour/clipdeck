#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

//! ClipDeck 2.0 Feather Engine — Native Rust CLI & Entry Point.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use clipdeck::config::AppConfig;
use clipdeck::ipc::send_ipc_command;
use clipdeck::linkclean::clean_single_link;
use clipdeck::physics::Spring;
use clipdeck::platform::{read_self_memory, tune_allocator};
use clipdeck::qoi::{encode_png, encode_qoi};
use clipdeck::render::icons::{render_brand_logo_rgba, BRAND_SVG};
use clipdeck::render::popup_view::{
    ConfirmKind, EditorState, PopupView, CARD_HEIGHT, CARD_WIDTH, SHADOW_MARGIN,
};
use clipdeck::render::sdf::render_card_backdrop;
use clipdeck::render::settings_view::{SettingsDropdown, SettingsTab, ShortcutField};
use clipdeck::render::{Canvas, GRAPHITE, PAPER};
use clipdeck::search::HotSearchIndex;
use clipdeck::storage::{unix_now, ClipStorage};

fn print_help() {
    println!(
        "ClipDeck {} (Feather Rust Engine)\n\n\
         Usage: clipdeck [OPTIONS]\n\n\
         Options:\n  \
           --toggle               Toggle the floating clipboard card\n  \
           --show                 Show and focus the clipboard card\n  \
           --background           Start silently in the background (zero UI RAM)\n  \
           --settings             Open ClipDeck directly on the Settings view\n  \
           --pause                Pause or resume clipboard recording\n  \
           --status               Print running instance status and exit\n  \
           --quit                 Gracefully stop a running ClipDeck instance\n  \
           --bench                       Run full native hardware & memory benchmark suite\n  \
           --render-preview DIR          Render full bilingual UI verification screenshots to DIR\n  \
           --render-readme-screenshots D Render English-only README screenshots to DIR\n  \
           --render-icons DIR            Regenerate hicolor PNG + SVG icons into DIR\n  \
           --version                     Show version\n  \
           --help                        Show this help",
        env!("CARGO_PKG_VERSION")
    );
}

fn run_benchmark() {
    let t_boot = Instant::now();
    let dir = env::temp_dir().join(format!("clipdeck-rust-bench-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let storage = ClipStorage::open(dir.join("h.db"), dir.join("img"), dir.join("th")).unwrap();

    // Seed EXACT same 2,000-item bilingual workload used in Python baseline
    let urls = [
        "https://x.com/dayahimour/status/1867000000000000000?s=20&t=abc123XYZ",
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ&si=tracker123&t=42",
        "https://www.instagram.com/reel/Cx1234567/?igsh=MWx5abc=&img_index=2",
        "https://www.google.com/url?q=https://github.com/dayahimour/clipdeck?utm_source=x&utm_medium=social",
    ];
    let ar_samples = [
        "مرحبا بك في كليب ديك مدير الحافظة الذكي والسريع للينكس",
        "ملاحظات الاجتماع: مراجعة أداء الذاكرة وسرعة البحث الفوري في السجل",
        "تنظيف الروابط تلقائياً بدون اتصال بالإنترنت وحماية الخصوصية",
    ];
    let code_samples = [
        "fn main() { println!(\"hello clipdeck\"); }\n// rust core benchmark",
        "SELECT id, preview_text FROM clips WHERE pinned = 1 ORDER BY updated_at DESC;",
        "docker compose up -d --build && systemctl --user restart clipdeck.service",
    ];

    let now = unix_now();
    for i in 0..2000usize {
        let payload = if i % 400 == 0 {
            format!("def process_item_{i}(x):\n    return x * 2  # benchmark payload\n").repeat(400)
        } else if i % 4 == 0 {
            format!("{}&n={i}", urls[i % urls.len()])
        } else if i % 4 == 1 {
            format!("{} رقم {i}", ar_samples[i % ar_samples.len()])
        } else if i % 4 == 2 {
            format!("{} // #{i}", code_samples[i % code_samples.len()])
        } else {
            format!("Meeting note #{i}: deploy clipdeck release v2.0 with zero latency and AVX2 search")
        };
        let _ = storage.add_text(&payload, 2500, Some(now - (2000 - i) as f64 * 10.0), None, 0);
    }

    let items = storage.list_summaries(2500).unwrap();
    let idx = HotSearchIndex::build(&items, now);

    println!("=== CLIPDECK 2.0 RUST FEATHER ENGINE — LIVE HARDWARE BENCHMARK ===");
    println!("CPU AVX2 detected: {}", {
        #[cfg(target_arch = "x86_64")]
        { is_x86_feature_detected!("avx2") }
        #[cfg(not(target_arch = "x86_64"))]
        { false }
    });

    // 1. L1-cache 128-bit AVX2 + Arabic search
    for q in ["clipdeck", "الحافظة", "الحافظه", "انترنت", "benchmark", "zzzznotfound", "docker restart"] {
        let mut times = Vec::with_capacity(200);
        let mut hits = 0;
        for _ in 0..200 {
            let t0 = Instant::now();
            let res = idx.query(q, "all", &[], &items);
            times.push(t0.elapsed().as_secs_f64() * 1_000_000.0);
            hits = res.len();
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "Rust 128-bit AVX2 search({q:<15}): median={:6.2} us ({:.4} ms) | p95={:6.2} us | hits={hits:4}",
            times[100],
            times[100] / 1000.0,
            times[190]
        );
    }

    // 2. Zero-regex linear link cleaner
    let t0 = Instant::now();
    let n_lc = 20_000usize;
    let mut changed_total = 0usize;
    for i in 0..n_lc {
        if let Some(r) = clean_single_link(urls[i & 3]) {
            if r.changed {
                changed_total += 1;
            }
        }
    }
    let lc_us = t0.elapsed().as_secs_f64() * 1_000_000.0 / (n_lc as f64);
    println!("Rust clean_single_link ({n_lc} calls): {lc_us:.3} us/link (changed={changed_total})");

    // 3. AVX2 Analytic SDF + erf Shadow
    let w = CARD_WIDTH + 2 * SHADOW_MARGIN;
    let h = CARD_HEIGHT + 2 * SHADOW_MARGIN;
    let mut fb = vec![0u32; w * h];
    let mut sdf_times = Vec::with_capacity(60);
    for _ in 0..60 {
        let t0 = Instant::now();
        render_card_backdrop(&mut fb, w, h, SHADOW_MARGIN as f32, 12.0, 7.5, &GRAPHITE, true);
        sdf_times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    sdf_times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "Rust AVX2 Analytic SDF + Shadow (476x596): median={:.3} ms | min={:.3} ms ({:.1}x headroom vs 60 Hz)",
        sdf_times[30],
        sdf_times[0],
        16.63 / sdf_times[30]
    );

    // 4. Full Virtualized Popup Frame Paint (with Shaped-Line Cache!)
    let mut cfg = AppConfig::default();
    cfg.language = "ar".into();
    let mut view = PopupView::new(GRAPHITE, true);
    let vis = idx.query("", "all", &[], &items);
    view.rebuild_layout(&items, &vis, now, true);
    let t_cold = Instant::now();
    view.paint(&mut fb, &items, &vis, &storage, &cfg, now);
    let cold_paint_ms = t_cold.elapsed().as_secs_f64() * 1000.0;

    let mut frame_times = Vec::with_capacity(60);
    for f in 0..60 {
        view.selected_rank = f % 8;
        let t0 = Instant::now();
        view.paint(&mut fb, &items, &vis, &storage, &cfg, now);
        frame_times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    frame_times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "Rust PopupView full paint (cold first frame={:.2} ms | warm median={:.3} ms = {:.0} FPS!)",
        cold_paint_ms,
        frame_times[30],
        1000.0 / frame_times[30]
    );

    // 5. Critically-Damped Spring ODE
    let mut s = Spring::ui(0.0);
    s.set_target(250.0);
    let mut frames = 0;
    while s.step(1.0 / 60.11) {
        frames += 1;
    }
    println!("Rust Spring ODE (zeta=1, omega0=66): 250px settles in {frames} frames -> 0% CPU");

    // 6. QOI vs PNG on 1366x768 screenshot
    let sw = 1366u32;
    let sh = 768u32;
    let mut img = vec![255u8; (sw * sh * 4) as usize];
    for y in 0..sh {
        for x in 0..sw {
            let o = ((y * sw + x) * 4) as usize;
            img[o] = (28 + (x >> 5)) as u8;
            img[o + 1] = (27 + (y >> 5)) as u8;
            img[o + 2] = 30;
        }
    }
    let t0 = Instant::now();
    let qoi_bytes = encode_qoi(sw, sh, &img);
    let qoi_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let t0 = Instant::now();
    let png_bytes = encode_png(sw, sh, &img).unwrap();
    let png_ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!(
        "Rust 1366x768 Codec: QOI={:.2} ms ({:.1} KB) | PNG-fdeflate={:.2} ms ({:.1} KB)",
        qoi_ms,
        qoi_bytes.len() as f64 / 1024.0,
        png_ms,
        png_bytes.len() as f64 / 1024.0
    );

    let (rss, pss, uss, anon, threads) = read_self_memory();
    println!(
        "Rust Process Memory (with 2000-item DB + Hot Index + PopupView + Caches): RSS={:.2} MB | PSS={:.2} MB | USS={:.2} MB | Anon={:.2} MB | Threads={threads}",
        rss as f64 / 1024.0,
        pss as f64 / 1024.0,
        uss as f64 / 1024.0,
        anon as f64 / 1024.0
    );

    // Hibernate caches and re-measure!
    view.release_hibernate_caches();
    drop(fb);
    drop(img);
    drop(qoi_bytes);
    drop(png_bytes);
    storage.shrink_memory();
    clipdeck::platform::trim_process_memory();
    let (rss, pss, uss, anon, threads) = read_self_memory();
    println!(
        "Rust Process Memory (HIBERNATED): RSS={:.2} MB | PSS={:.2} MB | USS={:.2} MB | Anon={:.2} MB | Threads={threads} | total bench={:.0} ms",
        rss as f64 / 1024.0,
        pss as f64 / 1024.0,
        uss as f64 / 1024.0,
        anon as f64 / 1024.0,
        t_boot.elapsed().as_secs_f64() * 1000.0
    );

    let _ = fs::remove_dir_all(&dir);
}

fn render_verification_screenshots(out_dir: &PathBuf) {
    fs::create_dir_all(out_dir).unwrap();
    let tmp = env::temp_dir().join(format!("clipdeck-rust-shots-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let storage = ClipStorage::open(tmp.join("h.db"), tmp.join("img"), tmp.join("th")).unwrap();
    let now = unix_now();

    // Create a crisp demo gradient image item
    let mut grad = vec![0u8; 320 * 180 * 4];
    for y in 0..180u32 {
        for x in 0..320u32 {
            let o = ((y * 320 + x) * 4) as usize;
            let dx = (x as f32 - 220.0) / 140.0;
            let dy = (y as f32 - 90.0) / 100.0;
            let glow = (-1.6 * (dx * dx + dy * dy)).exp();
            grad[o] = (34.0 + 206.0 * glow).min(255.0) as u8;
            grad[o + 1] = (42.0 + 86.0 * glow).min(255.0) as u8;
            grad[o + 2] = (58.0 + 30.0 * glow).min(255.0) as u8;
            grad[o + 3] = 255;
        }
    }
    let png_bytes = encode_png(320, 180, &grad).unwrap();
    let qoi_thumb = encode_qoi(320, 180, &grad);

    // Seed realistic bilingual demo items
    let p1 = storage
        .add_text("ssh -p 2222 deploy@203.0.113.24", 100, Some(now - 3600.0 * 72.0), None, 0)
        .unwrap()
        .unwrap();
    let _ = storage.toggle_pin(p1.id, Some(now - 10.0));
    let img_item = storage
        .add_image(&png_bytes, 1280, 720, Some((&qoi_thumb, "qoi")), 100, Some(now - 900.0))
        .unwrap()
        .unwrap();
    let _ = storage
        .add_text(
            "https://x.com/clipdeck/status/1867000000000000000",
            100,
            Some(now - 600.0),
            Some("https://x.com/clipdeck/status/1867000000000000000?s=20&t=AbCdEf"),
            2,
        )
        .unwrap();
    let _ = storage.add_text("#F0764F", 100, Some(now - 300.0), None, 0).unwrap();
    let yt = storage
        .add_text(
            "https://youtu.be/dQw4w9WgXcQ?t=42",
            100,
            Some(now - 120.0),
            Some("https://youtu.be/dQw4w9WgXcQ?si=tracker99&t=42"),
            1,
        )
        .unwrap()
        .unwrap();
    let top = storage
        .add_text(
            "مرحباً بك في محرك ClipDeck 2.0 Rust فائق الخفة — بحث فوري وتنظيف روابط\nالسطر الثاني: تحرير فوري مع حفظ التراجع Undo",
            100,
            Some(now - 5.0),
            None,
            0,
        )
        .unwrap()
        .unwrap();

    let items = storage.list_summaries(100).unwrap();
    let idx = HotSearchIndex::build(&items, now);
    let vis = idx.query("", "all", &[], &items);
    let stats = storage.get_stats().unwrap_or_default();

    let save_shot = |fname: &str, pal: clipdeck::render::Palette, lang: &str, configure: &dyn Fn(&mut PopupView, &AppConfig)| {
        let mut cfg = AppConfig::default();
        cfg.language = lang.into();
        let mut view = PopupView::new(pal, true);
        view.session_label = "X11 · XFCE".into();
        view.refresh_hz = 60.11;
        view.active_clipboard_hash = Some(top.content_hash.clone());
        view.rebuild_layout(&items, &vis, now, true);
        view.select_rank(1, false);
        view.springs.selection_y.snap(view.springs.selection_y.target);
        configure(&mut view, &cfg);
        let mut fb = vec![0u32; view.width * view.height];
        view.paint(&mut fb, &items, &vis, &storage, &cfg, now);
        let canvas = Canvas::new(view.width, view.height, &mut fb);
        let out_png = canvas.to_png_bytes().unwrap();
        let dest = out_dir.join(fname);
        fs::write(&dest, out_png).unwrap();
        println!("Rendered {}", dest.display());
    };

    save_shot("rust-popup-dark-ar.png", GRAPHITE, "ar", &|_, _| {});
    save_shot("rust-popup-light-ar.png", PAPER, "ar", &|_, _| {});
    save_shot("rust-popup-dark-en.png", GRAPHITE, "en", &|_, _| {});
    save_shot("rust-preview-link-dark-ar.png", GRAPHITE, "ar", &|v, _| {
        v.preview_clip_id = Some(yt.id);
    });
    save_shot("rust-preview-image-dark-ar.png", GRAPHITE, "ar", &|v, _| {
        v.preview_clip_id = Some(img_item.id);
    });
    save_shot("rust-editor-dark-ar.png", GRAPHITE, "ar", &|v, _| {
        v.preview_clip_id = Some(top.id);
        let full = top.text_content.as_deref().unwrap_or("");
        v.editor = Some(EditorState::open(top.id, full));
    });
    save_shot("rust-context-menu-dark-ar.png", GRAPHITE, "ar", &|v, _| {
        v.ctrl_held = true;
        v.context_menu = Some((yt.id, 210, 250));
    });
    save_shot("rust-confirm-dark-ar.png", GRAPHITE, "ar", &|v, _| {
        v.confirm = Some(ConfirmKind::ClearUnpinned);
    });
    save_shot("rust-settings-general-dark-ar.png", GRAPHITE, "ar", &|v, cfg| {
        v.settings.open_with(cfg, stats.clone());
        v.settings.tab = SettingsTab::General;
    });
    save_shot("rust-settings-dropdown-dark-ar.png", GRAPHITE, "ar", &|v, cfg| {
        v.settings.open_with(cfg, stats.clone());
        v.settings.tab = SettingsTab::General;
        v.settings.open_dropdown = Some(SettingsDropdown::Language);
        v.settings.dropdown_index = 1;
    });
    save_shot("rust-settings-dropdown-light-en.png", PAPER, "en", &|v, cfg| {
        v.settings.open_with(cfg, stats.clone());
        v.settings.tab = SettingsTab::General;
        v.settings.open_dropdown = Some(SettingsDropdown::Theme);
    });
    save_shot("rust-confirm-quit-dark-ar.png", GRAPHITE, "ar", &|v, _| {
        v.confirm = Some(ConfirmKind::Quit);
    });
    save_shot("rust-settings-shortcuts-dark-ar.png", GRAPHITE, "ar", &|v, cfg| {
        v.settings.open_with(cfg, stats.clone());
        v.settings.tab = SettingsTab::Shortcuts;
        v.settings.recording_shortcut = Some(ShortcutField::PinItem);
    });
    save_shot("rust-settings-privacy-light-en.png", PAPER, "en", &|v, cfg| {
        v.settings.open_with(cfg, stats.clone());
        v.settings.tab = SettingsTab::Privacy;
    });
    save_shot("rust-settings-about-dark-ar.png", GRAPHITE, "ar", &|v, cfg| {
        v.settings.open_with(cfg, stats.clone());
        v.settings.tab = SettingsTab::About;
    });
    save_shot("rust-hover-preview-dark-ar.png", GRAPHITE, "ar", &|v, _| {
        v.hover_preview_clip_id = Some(top.id);
        v.hover_preview_anchor_y = 228;
    });

    let _ = fs::remove_dir_all(&tmp);
}

fn render_readme_screenshots(out_dir: &PathBuf) {
    fs::create_dir_all(out_dir).unwrap();
    let tmp = env::temp_dir().join(format!("clipdeck-readme-shots-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let storage = ClipStorage::open(tmp.join("h.db"), tmp.join("img"), tmp.join("th")).unwrap();
    let now = unix_now();

    let mut grad = vec![0u8; 320 * 180 * 4];
    for y in 0..180u32 {
        for x in 0..320u32 {
            let o = ((y * 320 + x) * 4) as usize;
            let dx = (x as f32 - 220.0) / 140.0;
            let dy = (y as f32 - 90.0) / 100.0;
            let glow = (-1.6 * (dx * dx + dy * dy)).exp();
            grad[o] = (34.0 + 206.0 * glow).min(255.0) as u8;
            grad[o + 1] = (42.0 + 86.0 * glow).min(255.0) as u8;
            grad[o + 2] = (58.0 + 30.0 * glow).min(255.0) as u8;
            grad[o + 3] = 255;
        }
    }
    let png_bytes = encode_png(320, 180, &grad).unwrap();
    let qoi_thumb = encode_qoi(320, 180, &grad);

    // Strictly English demo data for README media (per AGENTS.md)
    let p1 = storage
        .add_text("ssh -p 2222 deploy@203.0.113.24", 100, Some(now - 3600.0 * 72.0), None, 0)
        .unwrap()
        .unwrap();
    let _ = storage.toggle_pin(p1.id, Some(now - 10.0));
    let _ = storage
        .add_image(&png_bytes, 1280, 720, Some((&qoi_thumb, "qoi")), 100, Some(now - 900.0))
        .unwrap();
    let _ = storage
        .add_text(
            "https://x.com/clipdeck/status/1867000000000000000",
            100,
            Some(now - 600.0),
            Some("https://x.com/clipdeck/status/1867000000000000000?s=20&t=AbCdEf"),
            2,
        )
        .unwrap();
    let _ = storage.add_text("#F0764F", 100, Some(now - 300.0), None, 0).unwrap();
    let yt = storage
        .add_text(
            "https://youtu.be/dQw4w9WgXcQ?t=42",
            100,
            Some(now - 120.0),
            Some("https://youtu.be/dQw4w9WgXcQ?si=tracker99&t=42"),
            1,
        )
        .unwrap()
        .unwrap();
    let top = storage
        .add_text(
            "ClipDeck 2.0 — instant search, clean links, zero idle CPU",
            100,
            Some(now - 5.0),
            None,
            0,
        )
        .unwrap()
        .unwrap();

    let items = storage.list_summaries(100).unwrap();
    let idx = HotSearchIndex::build(&items, now);
    let vis = idx.query("", "all", &[], &items);
    let stats = storage.get_stats().unwrap_or_default();

    let save_shot = |fname: &str, pal: clipdeck::render::Palette, configure: &dyn Fn(&mut PopupView, &AppConfig)| {
        let mut cfg = AppConfig::default();
        cfg.language = "en".into();
        cfg.theme = if pal.is_dark { "dark".into() } else { "light".into() };
        let mut view = PopupView::new(pal, true);
        view.session_label = "X11 · XFCE".into();
        view.refresh_hz = 60.0;
        view.active_clipboard_hash = Some(top.content_hash.clone());
        view.rebuild_layout(&items, &vis, now, true);
        view.select_rank(1, false);
        view.springs.selection_y.snap(view.springs.selection_y.target);
        configure(&mut view, &cfg);
        let mut fb = vec![0u32; view.width * view.height];
        view.paint(&mut fb, &items, &vis, &storage, &cfg, now);
        let canvas = Canvas::new(view.width, view.height, &mut fb);
        let out_png = canvas.to_png_bytes().unwrap();
        let dest = out_dir.join(fname);
        fs::write(&dest, out_png).unwrap();
        println!("Rendered {}", dest.display());
    };

    save_shot("popup-dark.png", GRAPHITE, &|_, _| {});
    save_shot("popup-light.png", PAPER, &|_, _| {});
    save_shot("preview-link-dark.png", GRAPHITE, &|v, _| {
        v.preview_clip_id = Some(yt.id);
    });
    save_shot("preview-link-light.png", PAPER, &|v, _| {
        v.preview_clip_id = Some(yt.id);
    });
    save_shot("settings-general.png", GRAPHITE, &|v, cfg| {
        v.settings.open_with(cfg, stats.clone());
        v.settings.tab = SettingsTab::General;
    });
    save_shot("settings-privacy.png", GRAPHITE, &|v, cfg| {
        v.settings.open_with(cfg, stats.clone());
        v.settings.tab = SettingsTab::Privacy;
    });
    save_shot("settings-shortcuts.png", GRAPHITE, &|v, cfg| {
        v.settings.open_with(cfg, stats.clone());
        v.settings.tab = SettingsTab::Shortcuts;
    });

    let _ = fs::remove_dir_all(&tmp);
}

fn render_hicolor_icons(hicolor_dir: &PathBuf) {
    let sizes = [16u32, 22, 24, 32, 48, 64, 128, 256, 512];
    for sz in sizes {
        let dir = hicolor_dir.join(format!("{sz}x{sz}")).join("apps");
        fs::create_dir_all(&dir).unwrap();
        let rgba = render_brand_logo_rgba(sz);
        let png = encode_png(sz, sz, &rgba).unwrap();
        let dest = dir.join("clipdeck.png");
        fs::write(&dest, png).unwrap();
        println!("Rendered {}", dest.display());
    }
    let scalable = hicolor_dir.join("scalable").join("apps");
    fs::create_dir_all(&scalable).unwrap();
    let dest_svg = scalable.join("clipdeck.svg");
    fs::write(&dest_svg, BRAND_SVG).unwrap();
    println!("Rendered {}", dest_svg.display());
}

fn main() -> ExitCode {
    tune_allocator();
    let args: Vec<String> = env::args().skip(1).collect();

    #[cfg(all(target_os = "windows", not(debug_assertions)))]
    {
        // Attach to parent console only for CLI invocations so GUI launches never flash a console window.
        let wants_console = args.iter().any(|a| {
            matches!(
                a.as_str(),
                "--help" | "-h" | "--version" | "-V" | "--status" | "--quit" | "--pause" | "--bench"
                    | "--render-preview" | "--render-readme-screenshots" | "--render-icons"
            )
        });
        if wants_console {
            unsafe {
                windows_sys::Win32::System::Console::AttachConsole(
                    windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
                );
            }
        }
    }

    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("ClipDeck {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--bench") {
        run_benchmark();
        return ExitCode::SUCCESS;
    }
    if let Some(pos) = args.iter().position(|a| a == "--render-preview") {
        let dir = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        render_verification_screenshots(&dir);
        return ExitCode::SUCCESS;
    }
    if let Some(pos) = args.iter().position(|a| a == "--render-readme-screenshots") {
        let dir = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("assets/screenshots"));
        render_readme_screenshots(&dir);
        return ExitCode::SUCCESS;
    }
    if let Some(pos) = args.iter().position(|a| a == "--render-icons") {
        let dir = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("assets/icons/hicolor"));
        render_hicolor_icons(&dir);
        return ExitCode::SUCCESS;
    }

    for a in &args {
        if a.starts_with('-')
            && !matches!(
                a.as_str(),
                "--toggle" | "--show" | "--background" | "--settings" | "--pause" | "--status" | "--quit" | "--no-autostart"
            )
        {
            eprintln!("Unknown option: {a}\nRun `clipdeck --help` for usage.");
            return ExitCode::from(2);
        }
    }

    if args.iter().any(|a| a == "--status") {
        if let Some(reply) = send_ipc_command("status", None) {
            println!("{reply}");
            return ExitCode::SUCCESS;
        }
        println!("ClipDeck is not running.");
        return ExitCode::FAILURE;
    }
    if args.iter().any(|a| a == "--quit") {
        if send_ipc_command("quit", None).is_some() {
            println!("ClipDeck stopped.");
        } else {
            println!("ClipDeck is not running.");
        }
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--pause") {
        if send_ipc_command("pause", None).is_some() {
            return ExitCode::SUCCESS;
        }
        eprintln!("ClipDeck is not running.");
        return ExitCode::FAILURE;
    }

    #[cfg(target_os = "windows")]
    let grant_foreground = || unsafe {
        // Transfer our foreground-activation privilege (e.g. when launched from Windows Start Menu)
        // to the running ClipDeck background daemon before sending the IPC wake command.
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(0xFFFF_FFFF);
    };
    #[cfg(not(target_os = "windows"))]
    let grant_foreground = || {};

    let open_settings = args.iter().any(|a| a == "--settings");
    if open_settings {
        grant_foreground();
        if send_ipc_command("settings", None).is_some() {
            return ExitCode::SUCCESS;
        }
    }

    let background = args.iter().any(|a| a == "--background");
    let toggle = args.iter().any(|a| a == "--toggle");
    let show_only = args.iter().any(|a| a == "--show");
    if !open_settings {
        if toggle {
            grant_foreground();
            if send_ipc_command("toggle", None).is_some() {
                return ExitCode::SUCCESS;
            }
        } else if show_only || !background {
            grant_foreground();
            if send_ipc_command("show", None).is_some() {
                return ExitCode::SUCCESS;
            }
        } else if send_ipc_command("ping", None).is_some() {
            return ExitCode::SUCCESS;
        }
    }

    #[cfg(target_os = "linux")]
    let res = clipdeck::platform::epoll_loop::run_native_app(!background, open_settings);
    #[cfg(target_os = "windows")]
    let res = clipdeck::platform::windows::run_native_app(!background, open_settings);
    #[cfg(target_os = "macos")]
    let res = clipdeck::platform::macos::run_native_app(!background, open_settings);

    if let Err(e) = res {
        eprintln!("ClipDeck error: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
