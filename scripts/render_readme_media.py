#!/usr/bin/env python3
"""Render the README hero image and the animated link-cleaning demo (headless, demo data only).

Outputs:
  assets/readme/hero.png        — brand + both themes, 2x for crisp GitHub rendering
  assets/readme/demo.gif        — copy a tracked link → clean row → before/after preview
  assets/readme/link-clean.png  — the before/after preview on its own
"""

from __future__ import annotations

import os
import sys
import tempfile
import time
from pathlib import Path

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from PyQt6.QtCore import QPointF, QRectF, Qt
from PyQt6.QtGui import QColor, QFont, QImage, QLinearGradient, QPainter, QPainterPath, QRadialGradient
from PyQt6.QtWidgets import QApplication

sys.path.insert(0, str(Path(__file__).resolve().parent))

from render_screenshots import seed  # noqa: E402

from clipdeck.config import AppConfig  # noqa: E402
from clipdeck.linkclean import clean_url  # noqa: E402
from clipdeck.storage import ClipStorage  # noqa: E402
from clipdeck.ui.popup import ClipPopupWindow  # noqa: E402
from clipdeck.ui.preview_dialog import ClipPreviewDialog  # noqa: E402
from clipdeck.ui.theme import build_app_qss, choose_mono_font, get_palette, render_logo_pixmap  # noqa: E402

BG_TOP = QColor("#211F1D")
BG_BOTTOM = QColor("#121110")
CORAL = QColor("#F0764F")
INK = QColor("#EDEBE7")
MUTED = QColor("#9A958D")


def _ui_font(px: int, weight: QFont.Weight = QFont.Weight.Normal) -> QFont:
    font = QFont("Ubuntu Sans")
    if not font.exactMatch():
        font = QFont("Noto Sans")
    font.setPixelSize(px)
    font.setWeight(weight)
    return font


def _background(w: int, h: int) -> QImage:
    img = QImage(w, h, QImage.Format.Format_ARGB32_Premultiplied)
    p = QPainter(img)
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    grad = QLinearGradient(0, 0, 0, h)
    grad.setColorAt(0, BG_TOP)
    grad.setColorAt(1, BG_BOTTOM)
    p.fillRect(0, 0, w, h, grad)
    glow = QRadialGradient(QPointF(w * 0.78, h * 0.18), w * 0.55)
    c = QColor(CORAL)
    c.setAlpha(46)
    glow.setColorAt(0, c)
    c2 = QColor(CORAL)
    c2.setAlpha(0)
    glow.setColorAt(1, c2)
    p.fillRect(0, 0, w, h, glow)
    # Subtle dot grid
    dot = QColor(255, 255, 255, 10)
    p.setPen(Qt.PenStyle.NoPen)
    p.setBrush(dot)
    step = 28
    for y in range(step, h, step):
        for x in range(step, w, step):
            p.drawEllipse(QPointF(x, y), 1.1, 1.1)
    p.end()
    return img


def _flat_background(w: int, h: int) -> QImage:
    """Solid backdrop for GIF frames: gradients and glows band badly in 256 colours."""
    img = QImage(w, h, QImage.Format.Format_ARGB32_Premultiplied)
    img.fill(QColor("#171615"))
    return img


def _grab(widget, app) -> QImage:
    widget.show()
    app.processEvents()
    return widget.grab().toImage()


def _rounded(img: QImage, radius: float) -> QImage:
    out = QImage(img.size(), QImage.Format.Format_ARGB32_Premultiplied)
    out.fill(Qt.GlobalColor.transparent)
    p = QPainter(out)
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    path = QPainterPath()
    path.addRoundedRect(QRectF(0, 0, img.width(), img.height()), radius, radius)
    p.setClipPath(path)
    p.drawImage(0, 0, img)
    p.end()
    return out


def _shadowed(img: QImage, radius: float = 12, spread: int = 26) -> QImage:
    """Card with a soft painted shadow (for dialog screenshots that have none)."""
    w, h = img.width() + spread * 2, img.height() + spread * 2
    out = QImage(w, h, QImage.Format.Format_ARGB32_Premultiplied)
    out.fill(Qt.GlobalColor.transparent)
    p = QPainter(out)
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    p.setPen(Qt.PenStyle.NoPen)
    for i in range(spread, 0, -1):
        t = i / spread
        p.setBrush(QColor(0, 0, 0, int(150 * (1 - t) ** 2.2 / spread * 2.4)))
        r = QRectF(spread - i, spread - i * 0.7 + 6, img.width() + 2 * i, img.height() + 2 * i)
        p.drawRoundedRect(r, radius + i, radius + i)
    p.drawImage(spread, spread, _rounded(img, radius))
    p.setBrush(Qt.BrushStyle.NoBrush)
    p.setPen(QColor(255, 255, 255, 28))
    p.drawRoundedRect(QRectF(spread + 0.5, spread + 0.5, img.width() - 1, img.height() - 1), radius, radius)
    p.end()
    return out


def render_hero(app, st: ClipStorage, ids: dict[str, int], out: Path) -> None:
    scale = 2
    W, H = 1280, 640
    canvas = _background(W * scale, H * scale)
    canvas.setDevicePixelRatio(scale)
    p = QPainter(canvas)
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    p.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)

    # Brand block
    p.drawPixmap(72, 178, render_logo_pixmap(84, scale))
    p.setPen(INK)
    p.setFont(_ui_font(64, QFont.Weight.Bold))
    p.drawText(QRectF(72, 280, 560, 80), int(Qt.AlignmentFlag.AlignLeft | Qt.AlignmentFlag.AlignVCenter), "ClipDeck")
    p.setFont(_ui_font(23))
    p.setPen(INK)
    p.drawText(QRectF(74, 360, 520, 70), int(Qt.TextFlag.TextWordWrap), "The clipboard manager Linux deserved.")
    p.setPen(MUTED)
    p.setFont(_ui_font(17))
    p.drawText(
        QRectF(74, 416, 470, 80),
        int(Qt.TextFlag.TextWordWrap),
        "Fast, private, keyboard-first. Text & images, pins, instant search — and links cleaned of trackers.",
    )
    # Pills
    p.setFont(_ui_font(14, QFont.Weight.DemiBold))
    x = 74
    for label in ("Open source · MIT", "100% offline", "No telemetry"):
        wpx = p.fontMetrics().horizontalAdvance(label) + 26
        p.setPen(Qt.PenStyle.NoPen)
        p.setBrush(QColor(255, 255, 255, 18))
        p.drawRoundedRect(QRectF(x, 512, wpx, 30), 15, 15)
        p.setPen(QColor("#CFCAC2"))
        p.drawText(QRectF(x, 512, wpx, 30), int(Qt.AlignmentFlag.AlignCenter), label)
        x += wpx + 10

    # Windows: light (Arabic) behind, dark (English) in front
    st_hash = st.get_item(ids["text"]).content_hash  # type: ignore[union-attr]
    shots = []
    for lang, theme in (("en", "light"), ("en", "dark")):
        app.setStyleSheet(build_app_qss(get_palette(theme)))
        popup = ClipPopupWindow(st, AppConfig(language=lang, theme=theme))
        popup.set_active_clipboard_hash(st_hash)
        popup.show()
        app.processEvents()
        popup._set_selected_index(3, scroll=False)
        app.processEvents()
        img = popup.grab().toImage()
        popup.close()
        shots.append(img)
    back, front = shots
    p.setOpacity(0.92)
    p.drawImage(QRectF(842, 86, back.width() * 0.8, back.height() * 0.8), back)
    p.setOpacity(1.0)
    p.drawImage(QRectF(592, 40, front.width() * 0.95, front.height() * 0.95), front)
    p.end()
    canvas.save(str(out / "hero.png"))


def _caption_frame(base: QImage, step: str, title: str, sub: str, scale: int) -> QImage:
    frame = QImage(base)
    p = QPainter(frame)
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    p.scale(scale, scale)
    p.setPen(Qt.PenStyle.NoPen)
    p.setBrush(CORAL)
    p.drawRoundedRect(QRectF(40, 36, 30, 30), 15, 15)
    p.setPen(QColor("#1C1410"))
    p.setFont(_ui_font(15, QFont.Weight.Bold))
    p.drawText(QRectF(40, 36, 30, 30), int(Qt.AlignmentFlag.AlignCenter), step)
    p.setPen(INK)
    p.setFont(_ui_font(22, QFont.Weight.DemiBold))
    p.drawText(QRectF(84, 32, 900, 36), int(Qt.AlignmentFlag.AlignVCenter), title)
    p.setPen(MUTED)
    p.setFont(_ui_font(15))
    p.drawText(QRectF(84, 66, 900, 26), int(Qt.AlignmentFlag.AlignVCenter), sub)
    p.end()
    return frame


def render_demo(app, st: ClipStorage, ids: dict[str, int], out: Path) -> None:
    from PIL import Image

    scale = 1
    W, H = 960, 720
    dirty = "https://youtu.be/dQw4w9WgXcQ?si=Zk3ZqU8bW1xY2vN0&t=42"
    res = clean_url(dirty)
    assert res is not None

    app.setStyleSheet(build_app_qss(get_palette("dark")))
    frames: list[tuple[QImage, int]] = []

    # 1) The copied link, trackers highlighted
    f1 = _flat_background(W, H)
    p = QPainter(f1)
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    card = QRectF(80, 300, W - 160, 96)
    p.setPen(QColor(255, 255, 255, 30))
    p.setBrush(QColor("#252422"))
    p.drawRoundedRect(card, 14, 14)
    mono = choose_mono_font(10)
    mono.setPixelSize(19)
    p.setFont(mono)
    x = card.left() + 26
    for seg in res.segments:
        p.setPen(QColor("#EF6161") if seg.removed else INK)
        p.drawText(QPointF(x, card.center().y() + 7), seg.text)
        x += p.fontMetrics().horizontalAdvance(seg.text)
    p.end()
    frames.append((_caption_frame(f1, "1", "Copy a link from any share button", "The red part is a share ID — it tracks who shared what with whom.", scale), 2600))

    # 2) ClipDeck window: stored clean, platform recognised
    popup = ClipPopupWindow(st, AppConfig(language="en", theme="dark"))
    popup.show()
    app.processEvents()
    yt_index = next(i for i, r in enumerate(popup.rows) if r.item.id == ids["yt"])
    popup._set_selected_index(yt_index, scroll=True)
    app.processEvents()
    shot = popup.grab().toImage()
    popup.close()
    f2 = _flat_background(W, H)
    p = QPainter(f2)
    p.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)
    s = 0.92
    p.drawImage(QRectF((W - shot.width() * s) / 2, 104, shot.width() * s, shot.height() * s), shot)
    p.end()
    frames.append((_caption_frame(f2, "2", "Press Super+V — it's already clean", "Saved without the tracker, with the platform recognised. Your clipboard holds the clean link too.", scale), 3200))

    # 3) Before / after preview
    dlg = ClipPreviewDialog(st.get_item(ids["yt"]), image_path=None, palette=get_palette("dark"), lang="en", auto_paste=True)
    dlg.resize(760, 470)
    dshot = _shadowed(_grab(dlg, app))
    dlg.close()
    f3 = _flat_background(W, H)
    p = QPainter(f3)
    p.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)
    p.drawImage(QRectF((W - dshot.width()) / 2, 120, dshot.width(), dshot.height()), dshot)
    p.end()
    frames.append((_caption_frame(f3, "3", "See exactly what was removed", "Timestamps and playlists stay. The original is one click away. Nothing leaves your computer.", scale), 3600))
    dshot.save(str(out / "link-clean.png"))

    # Encode: short crossfades between steps, shared palette for a small, clean GIF.
    def to_pil(img: QImage) -> Image.Image:
        img = img.convertToFormat(QImage.Format.Format_RGBA8888)
        ptr = img.constBits()
        ptr.setsize(img.sizeInBytes())
        return Image.frombuffer("RGBA", (img.width(), img.height()), bytes(ptr), "raw", "RGBA", img.bytesPerLine(), 1).convert("RGB")

    pil_frames: list[Image.Image] = []
    durations: list[int] = []
    for i, (img, ms) in enumerate(frames):
        cur = to_pil(img)
        pil_frames.append(cur)
        durations.append(ms)
        nxt = to_pil(frames[(i + 1) % len(frames)][0])
        for k in (1, 2, 3):
            pil_frames.append(Image.blend(cur, nxt, k / 4))
            durations.append(70)
    # Per-frame palettes keep brand colours exact (YouTube red, tracker red, coral).
    quantized = [f.quantize(colors=256, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE) for f in pil_frames]
    quantized[0].save(
        out / "demo.gif",
        save_all=True,
        append_images=quantized[1:],
        duration=durations,
        loop=0,
        optimize=True,
        disposal=1,
    )


def main() -> None:
    root = Path(__file__).resolve().parent.parent
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else root / "assets" / "readme"
    out.mkdir(parents=True, exist_ok=True)
    app = QApplication(["clipdeck"])
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        st = ClipStorage(tmp / "demo.db", tmp / "img", tmp / "thumb")
        ids = seed(st, time.time())
        render_hero(app, st, ids, out)
        render_demo(app, st, ids, out)
        st.close()
    print(f"README media written to {out}")


if __name__ == "__main__":
    main()
