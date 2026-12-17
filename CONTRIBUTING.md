# Contributing to ClipDeck

Thank you for considering contributing to **ClipDeck**!

## Development Setup

Install the Rust stable toolchain via [rustup.rs](https://rustup.rs), then clone and test:

```bash
git clone https://github.com/dayahimour/clipdeck.git
cd clipdeck
make test     # cargo test (all unit tests, < 1 s)
make build    # cargo build --release (fat-LTO standalone binary)
make bench    # run live AVX2 search, SDF & memory benchmarks
```

## Architecture & Guidelines

- **Pure Rust, zero runtime bloat:** on Linux, `ldd target/release/clipdeck` must link strictly `libc`, `libm`, and `libgcc_s`. Never add C dynamic library dependencies (`libgtk`, `libqt`, `libdbus`, `libEGL`, etc.).
- **Single OS thread & zero polling on Linux:** multiplex all fds (`X11`/`Wayland`, IPC, D-Bus tray, `signalfd`, on-demand `timerfd`) inside `src/platform/epoll_loop.rs`.
- **Cross-platform parity:** shared UI/storage/search logic lives in `src/app.rs`, `src/render/`, `src/storage.rs`, and `src/linkclean.rs`; OS-specific backends live in `src/platform/` (`x11.rs`, `wayland.rs`, `windows.rs`, `macos.rs`).
- **Bilingual (`en` / `ar`):** every user-visible string goes through `tr()` in `src/i18n.rs` with keys in both English and Arabic (enforced by unit tests).
- **Backward compatibility:** keep SQLite `content_hash` and `settings.json` 100% compatible with existing databases and configs.
- **Testing safety:** never touch a developer's live clipboard or `~/.local/share/clipdeck` in automated tests; use isolated temp directories.

## Submitting Pull Requests

1. Fork the repository and create a feature branch (`git checkout -b feat/my-feature`).
2. Run `make test` and `make build` (plus `ldd target/release/clipdeck` on Linux).
3. Open a Pull Request describing the motivation and changes clearly.
