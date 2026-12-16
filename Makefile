.PHONY: help build test dev restart toggle status stop bench install install-dev uninstall screenshots icons clean

CARGO ?= $(shell command -v cargo 2>/dev/null || echo "$(HOME)/.cargo/bin/cargo")
BIN := $(HOME)/.local/bin/clipdeck
REL := target/release/clipdeck

help:
	@echo "ClipDeck 2.0 (Pure Rust Feather Engine) Commands:"
	@echo "  make build        Build optimized standalone release binary (target/release/clipdeck)"
	@echo "  make test         Run all Rust unit tests"
	@echo "  make bench        Run live hardware, AVX2 search & memory benchmark suite"
	@echo "  make dev          Build and run ClipDeck in the foreground"
	@echo "  make restart      Rebuild and restart background ClipDeck daemon"
	@echo "  make toggle       Toggle the floating clipboard card"
	@echo "  make status       Show running daemon status"
	@echo "  make stop         Stop running daemon"
	@echo "  make install      Build and install ClipDeck for current user (~/.local/bin/clipdeck)"
	@echo "  make install-dev  Link ~/.local/bin/clipdeck to ./target/release/clipdeck"
	@echo "  make uninstall    Uninstall ClipDeck (preserves history & settings)"
	@echo "  make screenshots  Regenerate English README screenshots in assets/screenshots/"
	@echo "  make icons        Regenerate hicolor PNG + SVG icons from assets/clipdeck.svg"
	@echo "  make clean        Remove Cargo build artifacts"

build:
	$(CARGO) build --release

test:
	$(CARGO) test

bench: build
	./$(REL) --bench

dev: build
	./$(REL)

restart: build
	./scripts/dev.sh --restart

toggle:
	@if [ -x "$(BIN)" ]; then "$(BIN)" --toggle; else ./$(REL) --toggle; fi

status:
	@if [ -x "$(BIN)" ]; then "$(BIN)" --status; else ./$(REL) --status; fi

stop:
	@if [ -x "$(BIN)" ]; then "$(BIN)" --quit; else ./$(REL) --quit; fi

install:
	./install.sh

install-dev:
	./install.sh --dev

uninstall:
	./uninstall.sh

screenshots: build
	./$(REL) --render-readme-screenshots assets/screenshots

icons: build
	./$(REL) --render-icons assets/icons/hicolor

clean:
	$(CARGO) clean
