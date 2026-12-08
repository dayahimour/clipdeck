.PHONY: help dev restart toggle status stop test install install-dev uninstall screenshots icons clean

PYTHON ?= python3
BIN := $(HOME)/.local/bin/clipdeck

help:
	@echo "ClipDeck Development Commands:"
	@echo "  make dev          Run ClipDeck directly from ./src (foreground)"
	@echo "  make restart      Restart background ClipDeck daemon using latest ./src code"
	@echo "  make toggle       Toggle the floating card"
	@echo "  make status       Show running daemon status"
	@echo "  make stop         Stop running daemon"
	@echo "  make test         Run full pytest suite (headless)"
	@echo "  make install      Install ClipDeck for current user"
	@echo "  make install-dev  Install ClipDeck linked directly to ./src (live edits)"
	@echo "  make screenshots  Regenerate README preview PNGs in assets/screenshots/"
	@echo "  make icons        Re-render hicolor PNG icons from the SVG logo"
	@echo "  make clean        Remove build/cache artifacts"

dev:
	PYTHONPATH=src $(PYTHON) -m clipdeck

restart:
	./scripts/dev.sh --restart

toggle:
	@if [ -x "$(BIN)" ]; then "$(BIN)" --toggle; else PYTHONPATH=src $(PYTHON) -m clipdeck --toggle; fi

status:
	@if [ -x "$(BIN)" ]; then "$(BIN)" --status; else PYTHONPATH=src $(PYTHON) -m clipdeck --status; fi

stop:
	@if [ -x "$(BIN)" ]; then "$(BIN)" --quit; else PYTHONPATH=src $(PYTHON) -m clipdeck --quit; fi

test:
	QT_QPA_PLATFORM=offscreen PYTHONPATH=src pytest -v

install:
	./install.sh

install-dev:
	./install.sh --dev

uninstall:
	./uninstall.sh

screenshots:
	QT_QPA_PLATFORM=offscreen PYTHONPATH=src $(PYTHON) scripts/render_screenshots.py

icons:
	QT_QPA_PLATFORM=offscreen PYTHONPATH=src $(PYTHON) scripts/build_icons.py

clean:
	rm -rf build dist .pytest_cache src/*.egg-info
	find . -type d -name "__pycache__" -exec rm -rf {} +
