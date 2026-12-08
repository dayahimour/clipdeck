# ClipDeck Roadmap

Ideas and planned improvements for upcoming releases:

- [x] **Weigh (almost) nothing**: performance/hardening pass verified and committed (idle private RAM 66.7 → 57.7 MB, 12 → 3 threads, 0 % idle CPU); instant `Super+V` stays the priority over going under 10 MB. Plan: [PLAN-lightweight.md](PLAN-lightweight.md).
- [ ] **Edit a clip's text (any size)**: edit any saved text or code in the preview, save in place, with Undo. Plan: [PLAN-edit-text.md](PLAN-edit-text.md).
- [ ] **Windows & macOS**: only `platform/` needs new backends (hotkeys, paste, clipboard watch) — announced in the launch video.
- [ ] **Custom Categories / Tags**: Organize pinned snippets into custom groups (e.g., Work, Commands, Links).
- [ ] **Regex & Smart Search Filters**: Filter by date range or content type (`type:code`, `type:url`).
- [x] ~~Ignore copies from password managers~~ (shipped in 1.1.0 via secret MIME hints).
- [ ] **App Exclusion List**: Let users ignore copies from specific applications by window class.
- [ ] **Rich Text / HTML Paste Option**: Optional toggle to paste formatted HTML vs stripped plain text.
- [ ] **Flatpak / AppImage / `.deb` Packaging**: One-click release artifacts via GitHub Releases.
- [ ] **More UI Languages**: French, Spanish, German, and Turkish translations.
