# Contributing to ClipDeck

Thank you for considering contributing to **ClipDeck**!

## Development Setup

```bash
git clone https://github.com/dayahimour/clipdeck.git
cd clipdeck
python3 -m venv --system-site-packages .venv
source .venv/bin/activate
pip install -e ".[dev]"
```

## Running Tests

```bash
QT_QPA_PLATFORM=offscreen PYTHONPATH=src pytest -v
```

## Code Style & Architecture Guidelines

- Keep external runtime dependencies minimal (`PyQt6` + Python standard library + system `libX11`/`libXtst` via `ctypes`).
- Respect XDG Base Directory paths (`src/clipdeck/paths.py`).
- Any user-visible text must be added to both `"en"` and `"ar"` dictionaries in `src/clipdeck/i18n.py` (enforced by `tests/test_i18n.py`).
- Keep UI interactions keyboard-first and snappy.
- Add unit tests in `tests/` for new storage, config, parsing, or UI behavior.

## Submitting Pull Requests

1. Fork the repository and create a feature branch (`git checkout -b feat/my-feature`).
2. Run the full test suite and verify on your desktop environment.
3. Open a Pull Request describing the motivation and changes clearly.
