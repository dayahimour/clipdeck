#!/usr/bin/env python3
"""Render the ClipDeck app icon into hicolor PNG sizes (assets/icons/hicolor/...)."""

from __future__ import annotations

import os
import shutil
from pathlib import Path

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from PyQt6.QtWidgets import QApplication

from clipdeck.ui.theme import render_logo_pixmap

SIZES = (16, 22, 24, 32, 48, 64, 128, 256, 512)


def main() -> None:
    root = Path(__file__).resolve().parent.parent
    svg = root / "src" / "clipdeck" / "resources" / "clipdeck.svg"
    out = root / "assets" / "icons" / "hicolor"
    _app = QApplication(["clipdeck"])
    for size in SIZES:
        target = out / f"{size}x{size}" / "apps" / "clipdeck.png"
        target.parent.mkdir(parents=True, exist_ok=True)
        render_logo_pixmap(size, 1.0).save(str(target), "PNG")
    scalable = out / "scalable" / "apps" / "clipdeck.svg"
    scalable.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(svg, scalable)
    shutil.copyfile(svg, root / "assets" / "clipdeck.svg")
    print(f"Icons written to {out}")


if __name__ == "__main__":
    main()
