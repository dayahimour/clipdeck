"""ClipDeck visual language: palettes, typography, icon set, brand mark, and stylesheets.

Design principles
-----------------
* Content first: rows, not boxed cards. Hierarchy comes from type and spacing,
  not from borders and badges.
* Warm neutrals ("graphite" / "paper") with a single signature accent (coral).
  The accent is used sparingly — focus, the item currently in the clipboard,
  pinned markers and the primary action.
* Everything is drawn crisply at the exact pixel size it is shown at.
"""

from __future__ import annotations

from dataclasses import dataclass
from functools import lru_cache
from importlib import resources
import os
from pathlib import Path
import re

from PyQt6.QtCore import QByteArray, QRectF, Qt
from PyQt6.QtGui import (
    QColor,
    QFont,
    QGuiApplication,
    QIcon,
    QLinearGradient,
    QPainter,
    QPainterPath,
    QPixmap,
)
from PyQt6.QtSvg import QSvgRenderer


@dataclass(frozen=True)
class Palette:
    name: str
    is_dark: bool
    window_bg: str
    surface: str
    surface_raised: str
    row_hover: str
    row_selected: str
    hairline: str
    hairline_strong: str
    text_primary: str
    text_secondary: str
    text_muted: str
    text_faint: str
    accent: str
    accent_hover: str
    accent_text: str
    accent_soft: str
    danger: str
    danger_soft: str
    kbd_bg: str
    kbd_border: str
    scrollbar: str
    scrollbar_hover: str
    toast_bg: str
    toast_text: str
    shadow_alpha: int


GRAPHITE = Palette(
    name="dark",
    is_dark=True,
    window_bg="#1C1B1A",
    surface="#252422",
    surface_raised="#2B2A27",
    row_hover="rgba(255, 255, 255, 0.04)",
    row_selected="rgba(255, 255, 255, 0.075)",
    hairline="rgba(255, 255, 255, 0.065)",
    hairline_strong="rgba(255, 255, 255, 0.11)",
    text_primary="#EDEBE7",
    text_secondary="#ADA9A2",
    text_muted="#7E7A73",
    text_faint="#5A5650",
    accent="#F0764F",
    accent_hover="#F58B68",
    accent_text="#1C1410",
    accent_soft="rgba(240, 118, 79, 0.15)",
    danger="#EF6161",
    danger_soft="rgba(239, 97, 97, 0.14)",
    kbd_bg="rgba(255, 255, 255, 0.055)",
    kbd_border="rgba(255, 255, 255, 0.09)",
    scrollbar="rgba(255, 255, 255, 0.12)",
    scrollbar_hover="rgba(255, 255, 255, 0.22)",
    toast_bg="#EDEBE7",
    toast_text="#1C1B1A",
    shadow_alpha=150,
)

PAPER = Palette(
    name="light",
    is_dark=False,
    window_bg="#FAF9F7",
    surface="#F0EEEA",
    surface_raised="#FFFFFF",
    row_hover="rgba(28, 26, 23, 0.035)",
    row_selected="rgba(28, 26, 23, 0.065)",
    hairline="rgba(28, 26, 23, 0.075)",
    hairline_strong="rgba(28, 26, 23, 0.13)",
    text_primary="#1C1A17",
    text_secondary="#5C5852",
    text_muted="#8A857D",
    text_faint="#B5B0A8",
    accent="#DD5A30",
    accent_hover="#C94D25",
    accent_text="#FFFFFF",
    accent_soft="rgba(221, 90, 48, 0.11)",
    danger="#CF3E3E",
    danger_soft="rgba(207, 62, 62, 0.10)",
    kbd_bg="rgba(28, 26, 23, 0.045)",
    kbd_border="rgba(28, 26, 23, 0.10)",
    scrollbar="rgba(28, 26, 23, 0.16)",
    scrollbar_hover="rgba(28, 26, 23, 0.30)",
    toast_bg="#1C1B1A",
    toast_text="#F4F2EE",
    shadow_alpha=46,
)

# Backwards-compatible aliases
DARK_PALETTE = GRAPHITE
LIGHT_PALETTE = PAPER


def _detect_desktop_dark_from_configs() -> bool | None:
    """Lightweight dark-mode detection from standard Linux desktop configs (zero GTK3 load)."""
    gtk_env = os.environ.get("GTK_THEME", "").strip().lower()
    if gtk_env:
        if "dark" in gtk_env or "black" in gtk_env:
            return True
        if "light" in gtk_env:
            return False

    cfg_root = Path(os.environ.get("XDG_CONFIG_HOME") or (Path.home() / ".config"))

    # XFCE xsettings.xml (e.g. <property name="ThemeName" type="string" value="Greybird-dark"/>)
    xfce_xml = cfg_root / "xfce4" / "xfconf" / "xfce-perchannel-xml" / "xsettings.xml"
    if xfce_xml.is_file():
        try:
            raw = xfce_xml.read_text(encoding="utf-8", errors="ignore")[:8192]
            m = re.search(r'name="ThemeName"[^>]*value="([^"]+)"', raw)
            if m:
                val = m.group(1).lower()
                return ("dark" in val) or ("black" in val)
        except OSError:
            pass

    # GTK 4 / GTK 3 settings.ini
    for rel in ("gtk-4.0/settings.ini", "gtk-3.0/settings.ini"):
        ini = cfg_root / rel
        if ini.is_file():
            try:
                raw = ini.read_text(encoding="utf-8", errors="ignore")[:8192]
                m_pref = re.search(r"^\s*gtk-application-prefer-dark-theme\s*=\s*(\S+)", raw, re.M)
                if m_pref and m_pref.group(1).strip().lower() in ("1", "true", "yes"):
                    return True
                m_name = re.search(r"^\s*gtk-theme-name\s*=\s*(.+)$", raw, re.M)
                if m_name:
                    val = m_name.group(1).strip().lower()
                    if val:
                        return ("dark" in val) or ("black" in val)
            except OSError:
                pass

    # KDE kdeglobals
    kde = cfg_root / "kdeglobals"
    if kde.is_file():
        try:
            raw = kde.read_text(encoding="utf-8", errors="ignore")[:16384]
            m_cs = re.search(r"^\s*ColorScheme\s*=\s*(.+)$", raw, re.M)
            if m_cs:
                val = m_cs.group(1).strip().lower()
                if val:
                    return "dark" in val
        except OSError:
            pass

    return None


def system_prefers_dark() -> bool:
    """Best-effort detection of the desktop's dark/light preference."""
    app = QGuiApplication.instance()
    if app is not None:
        try:
            scheme = QGuiApplication.styleHints().colorScheme()
            if scheme == Qt.ColorScheme.Dark:
                return True
            if scheme == Qt.ColorScheme.Light:
                return False
        except AttributeError:
            pass

    cfg_pref = _detect_desktop_dark_from_configs()
    if cfg_pref is not None:
        return cfg_pref

    if app is not None:
        # Fall back to the window colour of the platform palette (ignore Qt's generic #efefef fallback).
        win = QGuiApplication.palette().window().color()
        if win.isValid() and win.alpha() > 0 and win.name().lower() != "#efefef":
            return win.lightness() < 128
    return True


def resolve_theme(theme: str) -> str:
    if theme in ("dark", "light"):
        return theme
    return "dark" if system_prefers_dark() else "light"


def get_palette(theme: str) -> Palette:
    return PAPER if resolve_theme(theme) == "light" else GRAPHITE


# --------------------------------------------------------------------------- type
def choose_ui_font(lang: str = "ar", point_size: float = 10) -> QFont:
    """Pick the cleanest installed UI font for Arabic RTL or English LTR without enumerating all system fonts."""
    if lang == "ar":
        candidates = [
            "IBM Plex Sans Arabic",
            "Noto Sans Arabic UI",
            "Noto Sans Arabic",
            "Rubik",
            "Ubuntu Sans",
            "DejaVu Sans",
            "Sans Serif",
        ]
    else:
        candidates = ["Inter", "Ubuntu Sans", "Noto Sans", "Cantarell", "Ubuntu", "DejaVu Sans", "Sans Serif"]
    font = QFont()
    font.setFamilies(candidates)
    font.setPointSizeF(point_size)
    font.setHintingPreference(QFont.HintingPreference.PreferVerticalHinting)
    font.setStyleStrategy(QFont.StyleStrategy.PreferAntialias)
    return font


def choose_mono_font(point_size: float = 9) -> QFont:
    font = QFont()
    font.setFamilies(["JetBrains Mono", "Ubuntu Sans Mono", "IBM Plex Mono", "Noto Sans Mono", "DejaVu Sans Mono", "Monospace"])
    font.setPointSizeF(point_size)
    font.setStyleHint(QFont.StyleHint.Monospace)
    return font


# --------------------------------------------------------------------------- icons
# Stroke icons in a single consistent 24px grid, 1.75px stroke.
_ICON_HEAD = (
    '<svg viewBox="0 0 24 24" fill="none" stroke="CURRENT" stroke-width="1.75" '
    'stroke-linecap="round" stroke-linejoin="round" xmlns="http://www.w3.org/2000/svg">'
)
_SVG_BODIES: dict[str, str] = {
    "search": '<circle cx="11" cy="11" r="6.5"/><path d="m20 20-4.2-4.2"/>',
    "pin": (
        '<path d="M12 17v4.5"/><path d="M9 4h6l-.8 5.2 2.9 2.7a1 1 0 0 1 .3.7V14a1 1 0 0 1-1 1H7.6a1 1 0 0 1-1-1v-1.4a1 1 0 0 1 .3-.7L9.8 9.2Z"/>'
    ),
    "pin_filled": (
        '<path d="M12 17v4.5"/><path fill="CURRENT" d="M9 4h6l-.8 5.2 2.9 2.7a1 1 0 0 1 .3.7V14a1 1 0 0 1-1 1H7.6a1 1 0 0 1-1-1v-1.4a1 1 0 0 1 .3-.7L9.8 9.2Z"/>'
    ),
    "copy": '<rect x="8.5" y="8.5" width="11" height="11" rx="2.2"/><path d="M15.5 8.5V6.2A1.7 1.7 0 0 0 13.8 4.5H6.2a1.7 1.7 0 0 0-1.7 1.7v7.6a1.7 1.7 0 0 0 1.7 1.7h2.3"/>',
    "check": '<path d="m5 12.5 4.5 4.5L19 7.5"/>',
    "external_link": '<path d="M14 4.5h5.5V10"/><path d="M19.5 4.5 11 13"/><path d="M17.5 13.5v4.3a1.7 1.7 0 0 1-1.7 1.7H6.2a1.7 1.7 0 0 1-1.7-1.7V8.2a1.7 1.7 0 0 1 1.7-1.7h4.3"/>',
    "eye": '<path d="M2.8 12S6.2 5.5 12 5.5 21.2 12 21.2 12 17.8 18.5 12 18.5 2.8 12 2.8 12Z"/><circle cx="12" cy="12" r="2.8"/>',
    "trash": '<path d="M4.5 7h15"/><path d="M9.5 7V5.3a.8.8 0 0 1 .8-.8h3.4a.8.8 0 0 1 .8.8V7"/><path d="m6.5 7 .8 11.3a1.6 1.6 0 0 0 1.6 1.5h6.2a1.6 1.6 0 0 0 1.6-1.5L17.5 7"/>',
    "settings": (
        '<path d="M10.3 4.3a1.7 1.7 0 0 1 3.4 0l.1.6a1.7 1.7 0 0 0 2.5 1l.5-.3a1.7 1.7 0 0 1 2.4 2.4l-.3.5a1.7 1.7 0 0 0 1 2.5l.6.1a1.7 1.7 0 0 1 0 3.4l-.6.1a1.7 1.7 0 0 0-1 2.5l.3.5a1.7 1.7 0 0 1-2.4 2.4l-.5-.3a1.7 1.7 0 0 0-2.5 1l-.1.6a1.7 1.7 0 0 1-3.4 0l-.1-.6a1.7 1.7 0 0 0-2.5-1l-.5.3a1.7 1.7 0 0 1-2.4-2.4l.3-.5a1.7 1.7 0 0 0-1-2.5l-.6-.1a1.7 1.7 0 0 1 0-3.4l.6-.1a1.7 1.7 0 0 0 1-2.5l-.3-.5a1.7 1.7 0 0 1 2.4-2.4l.5.3a1.7 1.7 0 0 0 2.5-1Z"/>'
        '<circle cx="12" cy="12" r="2.6"/>'
    ),
    "close": '<path d="M17.5 6.5l-11 11M6.5 6.5l11 11"/>',
    "more": '<circle cx="5.5" cy="12" r="1.1" fill="CURRENT"/><circle cx="12" cy="12" r="1.1" fill="CURRENT"/><circle cx="18.5" cy="12" r="1.1" fill="CURRENT"/>',
    "pause": '<path d="M9 5.5v13M15 5.5v13"/>',
    "play": '<path d="M8 5.8v12.4a.8.8 0 0 0 1.2.7l9.7-6.2a.8.8 0 0 0 0-1.4L9.2 5.1a.8.8 0 0 0-1.2.7Z"/>',
    "record": '<circle cx="12" cy="12" r="7.5"/><circle cx="12" cy="12" r="3" fill="CURRENT"/>',
    "lock": '<rect x="5.5" y="10.5" width="13" height="9.5" rx="2"/><path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5"/>',
    "window_pin": '<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M3.5 9h17"/>',
    "image": '<rect x="3.5" y="4.5" width="17" height="15" rx="2.5"/><circle cx="9" cy="10" r="1.6"/><path d="m20.5 15.5-4.6-4.6a1 1 0 0 0-1.4 0L5.5 19.5"/>',
    "link": '<path d="M10.2 13.8a3.8 3.8 0 0 0 5.4 0l3-3a3.8 3.8 0 0 0-5.4-5.4l-1 1"/><path d="M13.8 10.2a3.8 3.8 0 0 0-5.4 0l-3 3a3.8 3.8 0 0 0 5.4 5.4l1-1"/>',
    "code": '<path d="m8.5 7.5-4.5 4.5 4.5 4.5"/><path d="m15.5 7.5 4.5 4.5-4.5 4.5"/>',
    "text": '<path d="M5 6.5h14M5 12h14M5 17.5h8.5"/>',
    "mail": '<rect x="3.5" y="5.5" width="17" height="13" rx="2.5"/><path d="m4.5 7.5 7.5 5.5 7.5-5.5"/>',
    "palette": '<circle cx="12" cy="12" r="8.5"/><circle cx="12" cy="12" r="3.2"/>',
    "clipboard": '<rect x="5.5" y="5" width="13" height="16" rx="2.5"/><path d="M9 5V4.3c0-.4.3-.8.8-.8h4.4c.5 0 .8.4.8.8V5"/><path d="M9 11h6M9 15h4"/>',
    "keyboard": '<rect x="2.5" y="6" width="19" height="12" rx="2.5"/><path d="M6.5 10h.01M10 10h.01M14 10h.01M17.5 10h.01M8 14h8"/>',
    "shield": '<path d="M12 3.5 5.5 6v5.3c0 4.1 2.8 7.5 6.5 9.2 3.7-1.7 6.5-5.1 6.5-9.2V6Z"/>',
    "info": '<circle cx="12" cy="12" r="8.5"/><path d="M12 11v5.5M12 7.8h.01"/>',
    "sliders": '<path d="M4.5 7h9M17.5 7h2M4.5 17h3M11.5 17h8"/><circle cx="15.5" cy="7" r="2"/><circle cx="9.5" cy="17" r="2"/>',
    "folder": '<path d="M3.5 7.5a2 2 0 0 1 2-2h3.8l2 2.2h7.2a2 2 0 0 1 2 2v7.8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2Z"/>',
    "undo": '<path d="M9 14.5 4.5 10 9 5.5"/><path d="M4.5 10h10a5 5 0 0 1 0 10H12"/>',
    "edit": '<path d="M4.5 19.5h4L19 9a2.1 2.1 0 0 0-3-3L5.5 16.5Z"/><path d="m14 8 3 3"/>',
    "chevron_down": '<path d="m7 10 5 5 5-5"/>',
}


@lru_cache(maxsize=96)
def render_svg_pixmap(name: str, color: str = "#EDEBE7", size: int = 18, dpr: float = 0.0) -> QPixmap:
    body = _SVG_BODIES.get(name, _SVG_BODIES["text"])
    svg = (_ICON_HEAD + body + "</svg>").replace("CURRENT", color)
    if dpr <= 0:
        app = QGuiApplication.instance()
        dpr = max(2.0, app.devicePixelRatio() if app is not None else 2.0)
    renderer = QSvgRenderer(QByteArray(svg.encode("utf-8")))
    pix = QPixmap(int(size * dpr), int(size * dpr))
    pix.setDevicePixelRatio(dpr)
    pix.fill(Qt.GlobalColor.transparent)
    painter = QPainter(pix)
    painter.setRenderHint(QPainter.RenderHint.Antialiasing)
    renderer.render(painter, QRectF(0, 0, size, size))
    painter.end()
    return pix


def render_svg_icon(name: str, color: str = "#EDEBE7", size: int = 18) -> QIcon:
    return QIcon(render_svg_pixmap(name, color, size))


# --------------------------------------------------------------------------- brand
@lru_cache(maxsize=1)
def logo_svg_bytes() -> bytes:
    return resources.files("clipdeck.resources").joinpath("clipdeck.svg").read_bytes()


@lru_cache(maxsize=8)
def render_logo_pixmap(size: int = 64, dpr: float = 2.0) -> QPixmap:
    renderer = QSvgRenderer(QByteArray(logo_svg_bytes()))
    pix = QPixmap(int(size * dpr), int(size * dpr))
    pix.setDevicePixelRatio(dpr)
    pix.fill(Qt.GlobalColor.transparent)
    painter = QPainter(pix)
    painter.setRenderHint(QPainter.RenderHint.Antialiasing)
    painter.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)
    renderer.render(painter, QRectF(0, 0, size, size))
    painter.end()
    return pix


def app_icon() -> QIcon:
    """Multi-resolution application icon (window, dialogs, task switcher)."""
    icon = QIcon()
    for s in (16, 24, 32, 48, 64, 128):
        icon.addPixmap(render_logo_pixmap(s, 1.0))
    return icon


_TRAY_ACCENT_TOP = "#F7916B"
_TRAY_ACCENT_BOTTOM = "#E25D36"


def render_tray_pixmap(size: int, paused: bool = False) -> QPixmap:
    """Draw the panel icon natively at `size` px so it stays sharp at 16–24px.

    A solid rounded tile keeps it legible on both dark and light panels; the
    glyph is the same two-card "deck" as the app icon. Paused = neutral tile
    with pause bars, so the state reads at a glance.
    """
    pix = QPixmap(size, size)
    pix.fill(Qt.GlobalColor.transparent)
    p = QPainter(pix)
    p.setRenderHint(QPainter.RenderHint.Antialiasing)

    s = float(size)
    inset = max(0.5, round(s * 0.04))
    tile = QRectF(inset, inset, s - 2 * inset, s - 2 * inset)
    radius = tile.width() * 0.26

    grad = QLinearGradient(0, tile.top(), 0, tile.bottom())
    if paused:
        grad.setColorAt(0.0, QColor("#6B6761"))
        grad.setColorAt(1.0, QColor("#4A4743"))
    else:
        grad.setColorAt(0.0, QColor(_TRAY_ACCENT_TOP))
        grad.setColorAt(1.0, QColor(_TRAY_ACCENT_BOTTOM))
    p.setPen(Qt.PenStyle.NoPen)
    p.setBrush(grad)
    p.drawRoundedRect(tile, radius, radius)

    white = QColor("#FFFFFF")
    if paused:
        bar_w = max(2.0, round(s * 0.12))
        bar_h = round(s * 0.42)
        gap = max(2.0, round(s * 0.11))
        top = round((s - bar_h) / 2)
        left = round((s - (2 * bar_w + gap)) / 2)
        p.setBrush(white)
        r = bar_w / 2.5
        p.drawRoundedRect(QRectF(left, top, bar_w, bar_h), r, r)
        p.drawRoundedRect(QRectF(left + bar_w + gap, top, bar_w, bar_h), r, r)
        p.end()
        return pix

    # Back card (translucent), front card (solid white) — pixel-snapped.
    cw = round(s * 0.40)
    ch = round(s * 0.50)
    cr = max(1.5, s * 0.08)
    back = QRectF(round(s * 0.20), round(s * 0.31), cw, ch)
    front = QRectF(round(s * 0.38), round(s * 0.19), cw, ch)
    back_col = QColor(white)
    back_col.setAlphaF(0.45)
    p.setBrush(back_col)
    p.drawRoundedRect(back, cr, cr)
    p.setBrush(white)
    p.drawRoundedRect(front, cr, cr)

    if size >= 20:
        line_h = max(1.5, round(s * 0.07))
        p.setBrush(QColor(_TRAY_ACCENT_BOTTOM))
        lx = front.left() + round(s * 0.08)
        for i, frac in enumerate((0.62, 0.42)):
            ly = front.top() + round(s * 0.11) + i * round(s * 0.12)
            p.drawRoundedRect(QRectF(lx, ly, round(cw * frac), line_h), line_h / 2, line_h / 2)
    p.end()
    return pix


def tray_icon(paused: bool = False) -> QIcon:
    icon = QIcon()
    for s in (16, 20, 22, 24, 32, 48):
        icon.addPixmap(render_tray_pixmap(s, paused))
    return icon


def rounded_path(rect: QRectF, radius: float) -> QPainterPath:
    path = QPainterPath()
    path.addRoundedRect(rect, radius, radius)
    return path


def format_shortcut_display(shortcut: str) -> str:
    """Format a canonical shortcut for display (e.g. 'Super+Shift+V' -> 'Super Shift V')."""
    if not shortcut:
        return ""
    return shortcut.replace("Delete", "Del").replace("Return", "Enter")


# --------------------------------------------------------------------------- QSS
def build_app_qss(p: Palette) -> str:
    """App-wide polish: tooltips, context menus and scrollbars."""
    return f"""
    QToolTip {{
        background-color: {p.surface_raised};
        color: {p.text_primary};
        border: 1px solid {p.hairline_strong};
        border-radius: 6px;
        padding: 5px 8px;
        font-size: 12px;
    }}
    QMenu {{
        background-color: {p.surface_raised};
        color: {p.text_primary};
        border: 1px solid {p.hairline_strong};
        border-radius: 10px;
        padding: 5px;
        font-size: 13px;
    }}
    QMenu::item {{
        padding: 7px 14px 7px 12px;
        border-radius: 6px;
        background: transparent;
    }}
    QMenu::item:selected {{
        background-color: {p.row_selected};
    }}
    QMenu::item:disabled {{
        color: {p.text_muted};
    }}
    QMenu::separator {{
        height: 1px;
        background: {p.hairline};
        margin: 5px 6px;
    }}
    QMenu::icon {{
        padding-left: 6px;
    }}
    QMenu::indicator {{
        width: 14px;
        height: 14px;
        padding-left: 6px;
    }}
    QMenu::indicator:checked {{
        image: none;
        background-color: {p.accent};
        border-radius: 4px;
    }}
    QMenu::indicator:unchecked {{
        image: none;
        border: 1px solid {p.hairline_strong};
        border-radius: 4px;
    }}
    """


def _scrollbar_qss(p: Palette) -> str:
    return f"""
    QScrollBar:vertical {{
        background: transparent;
        width: 10px;
        margin: 4px 2px 4px 2px;
    }}
    QScrollBar::handle:vertical {{
        background: {p.scrollbar};
        border-radius: 3px;
        min-height: 32px;
        margin: 0px 1px;
    }}
    QScrollBar::handle:vertical:hover {{
        background: {p.scrollbar_hover};
    }}
    QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical,
    QScrollBar::add-page:vertical, QScrollBar::sub-page:vertical {{
        background: none;
        height: 0px;
        border: none;
    }}
    QScrollBar:horizontal {{
        background: transparent;
        height: 10px;
        margin: 2px 4px;
    }}
    QScrollBar::handle:horizontal {{
        background: {p.scrollbar};
        border-radius: 3px;
        min-width: 32px;
    }}
    QScrollBar::add-line:horizontal, QScrollBar::sub-line:horizontal,
    QScrollBar::add-page:horizontal, QScrollBar::sub-page:horizontal {{
        background: none;
        width: 0px;
        border: none;
    }}
    """


def build_popup_qss(p: Palette) -> str:
    return f"""
    QWidget#PopupRoot {{
        background: transparent;
    }}
    QWidget#PopupBody {{
        background: transparent;
        color: {p.text_primary};
    }}
    QLineEdit#SearchInput {{
        background: transparent;
        border: none;
        color: {p.text_primary};
        font-size: 15px;
        padding: 0px 2px;
        selection-background-color: {p.accent_soft};
        selection-color: {p.text_primary};
    }}
    QPushButton#GhostIconBtn {{
        background-color: transparent;
        border: none;
        border-radius: 7px;
        min-width: 28px; max-width: 28px;
        min-height: 28px; max-height: 28px;
        padding: 0px;
    }}
    QPushButton#GhostIconBtn:hover {{
        background-color: {p.row_hover};
    }}
    QPushButton#GhostIconBtn:pressed, QPushButton#GhostIconBtn[active="true"] {{
        background-color: {p.row_selected};
    }}
    QPushButton#GhostIconBtn::menu-indicator {{
        image: none;
        width: 0px;
    }}
    QFrame#Hairline {{
        background-color: {p.hairline};
        border: none;
        min-height: 1px; max-height: 1px;
    }}
    QPushButton#FilterTab {{
        background-color: transparent;
        color: {p.text_muted};
        border: none;
        border-radius: 6px;
        padding: 4px 10px;
        font-size: 12.5px;
        font-weight: 500;
    }}
    QPushButton#FilterTab:hover {{
        color: {p.text_primary};
    }}
    QPushButton#FilterTab[active="true"] {{
        background-color: {p.row_selected};
        color: {p.text_primary};
        font-weight: 600;
    }}
    QFrame#StatusStrip {{
        background-color: {p.accent_soft};
        border: none;
        border-radius: 8px;
    }}
    QLabel#StatusStripText {{
        color: {p.text_primary};
        font-size: 12px;
    }}
    QPushButton#InlineLinkBtn {{
        background: transparent;
        border: none;
        color: {p.accent};
        font-size: 12px;
        font-weight: 600;
        padding: 2px 4px;
    }}
    QPushButton#InlineLinkBtn:hover {{
        color: {p.accent_hover};
        text-decoration: underline;
    }}
    QScrollArea#ClipsScroll, QWidget#ClipsContainer {{
        background: transparent;
        border: none;
    }}
    {_scrollbar_qss(p)}
    QLabel#SectionHeader {{
        color: {p.text_muted};
        font-size: 11.5px;
        font-weight: 600;
        padding: 0px;
    }}
    QWidget#ClipRow {{
        background-color: transparent;
        border-radius: 8px;
    }}
    QWidget#ClipRow[hovered="true"] {{
        background-color: {p.row_hover};
    }}
    QWidget#ClipRow[selected="true"] {{
        background-color: {p.row_selected};
    }}
    QLabel#RowTile {{
        background-color: {p.surface};
        border-radius: 7px;
    }}
    QLabel#RowPrimary {{
        color: {p.text_primary};
        font-size: 13px;
    }}
    QLabel#RowMeta {{
        color: {p.text_muted};
        font-size: 11.5px;
    }}
    QLabel#RowMetaAccent {{
        color: {p.accent};
        font-size: 11.5px;
        font-weight: 600;
    }}
    QLabel#Keycap {{
        background-color: {p.kbd_bg};
        color: {p.text_secondary};
        border: 1px solid {p.kbd_border};
        border-radius: 4px;
        padding: 0px 5px;
        font-size: 11px;
        min-height: 16px;
        max-height: 16px;
    }}
    QLabel#KeycapLabel {{
        color: {p.text_muted};
        font-size: 11.5px;
    }}
    QPushButton#RowActionBtn {{
        background-color: transparent;
        border: none;
        border-radius: 6px;
        min-width: 26px; max-width: 26px;
        min-height: 26px; max-height: 26px;
        padding: 0px;
    }}
    QPushButton#RowActionBtn:hover {{
        background-color: {p.row_selected};
    }}
    QWidget#Footer {{
        background: transparent;
    }}
    QLabel#FooterStatus {{
        color: {p.text_muted};
        font-size: 11.5px;
    }}
    QFrame#Toast {{
        background-color: {p.toast_bg};
        border-radius: 9px;
    }}
    QLabel#ToastText {{
        color: {p.toast_text};
        font-size: 12.5px;
        font-weight: 500;
    }}
    QPushButton#ToastAction {{
        background: transparent;
        border: none;
        color: {"#C2471F" if p.is_dark else "#F58B68"};
        font-size: 12.5px;
        font-weight: 700;
        padding: 2px 4px;
    }}
    QPushButton#ToastAction:hover {{
        text-decoration: underline;
    }}
    QLabel#EmptyTitle {{
        color: {p.text_primary};
        font-size: 14px;
        font-weight: 600;
    }}
    QLabel#EmptySubtitle {{
        color: {p.text_muted};
        font-size: 12.5px;
    }}
    QLabel#LoadMore {{
        color: {p.text_faint};
        font-size: 11.5px;
    }}
    """


def build_dialog_qss(p: Palette) -> str:
    return f"""
    QDialog {{
        background-color: {p.window_bg};
        color: {p.text_primary};
    }}
    QWidget {{
        color: {p.text_primary};
    }}
    QLabel {{
        background: transparent;
    }}
    QLabel#PageTitle {{
        font-size: 18px;
        font-weight: 600;
    }}
    QLabel#PageSubtitle, QLabel#MutedLabel {{
        color: {p.text_muted};
        font-size: 12.5px;
    }}
    QLabel#GroupTitle {{
        color: {p.text_muted};
        font-size: 11.5px;
        font-weight: 600;
    }}
    QLabel#RowLabel {{
        font-size: 13px;
    }}
    QLabel#RowHint {{
        color: {p.text_muted};
        font-size: 11.5px;
    }}
    QLabel#MetaLabel {{
        color: {p.text_muted};
        font-size: 12px;
    }}
    QLabel#BigNumber {{
        font-size: 20px;
        font-weight: 600;
    }}
    QLabel#AboutName {{
        font-size: 20px;
        font-weight: 700;
    }}
    QFrame#Group {{
        background-color: {p.surface_raised if not p.is_dark else p.surface};
        border: 1px solid {p.hairline};
        border-radius: 10px;
    }}
    QFrame#GroupDivider, QFrame#Hairline {{
        background-color: {p.hairline};
        border: none;
        min-height: 1px; max-height: 1px;
    }}
    QFrame#VHairline {{
        background-color: {p.hairline};
        border: none;
        min-width: 1px; max-width: 1px;
    }}
    QWidget#Sidebar {{
        background-color: {p.surface if not p.is_dark else "#181716"};
    }}
    QPushButton#NavItem {{
        background: transparent;
        border: none;
        border-radius: 7px;
        color: {p.text_secondary};
        padding: 7px 10px;
        font-size: 13px;
        text-align: left;
    }}
    QPushButton#NavItem:hover {{
        background-color: {p.row_hover};
        color: {p.text_primary};
    }}
    QPushButton#NavItem[active="true"] {{
        background-color: {p.row_selected};
        color: {p.text_primary};
        font-weight: 600;
    }}
    QComboBox, QSpinBox, QLineEdit {{
        background-color: {p.window_bg if not p.is_dark else p.surface_raised};
        color: {p.text_primary};
        border: 1px solid {p.hairline_strong};
        border-radius: 7px;
        padding: 5px 10px;
        min-height: 20px;
        font-size: 13px;
        selection-background-color: {p.accent_soft};
        selection-color: {p.text_primary};
    }}
    QComboBox:hover, QSpinBox:hover {{
        border-color: {p.text_faint};
    }}
    QComboBox:focus, QSpinBox:focus, QLineEdit:focus {{
        border-color: {p.accent};
    }}
    QComboBox::drop-down {{
        subcontrol-origin: padding;
        subcontrol-position: center right;
        border: none;
        width: 22px;
    }}
    QComboBox[rtl="true"]::drop-down {{
        subcontrol-position: center left;
    }}
    QComboBox::down-arrow {{
        image: url(CHEVRON_PATH);
        width: 12px;
        height: 12px;
    }}
    QComboBox QAbstractItemView {{
        background-color: {p.surface_raised};
        color: {p.text_primary};
        border: 1px solid {p.hairline_strong};
        border-radius: 8px;
        padding: 4px;
        outline: none;
        selection-background-color: {p.row_selected};
        selection-color: {p.text_primary};
    }}
    QSpinBox::up-button, QSpinBox::down-button {{
        width: 0px;
        border: none;
    }}
    QPlainTextEdit {{
        background-color: {p.surface if p.is_dark else p.surface_raised};
        color: {p.text_primary};
        border: 1px solid {p.hairline};
        border-radius: 10px;
        padding: 10px 12px;
        font-size: 13px;
        selection-background-color: {p.accent_soft};
        selection-color: {p.text_primary};
    }}
    QScrollArea {{
        background: transparent;
        border: none;
    }}
    QScrollArea > QWidget > QWidget {{
        background: transparent;
    }}
    QWidget#ImageStage {{
        background-color: {p.surface};
        border-radius: 10px;
    }}
    {_scrollbar_qss(p)}
    QPushButton {{
        background-color: {p.surface_raised if not p.is_dark else p.surface};
        color: {p.text_primary};
        border: 1px solid {p.hairline_strong};
        border-radius: 7px;
        padding: 6px 14px;
        min-height: 18px;
        font-size: 13px;
        font-weight: 500;
    }}
    QPushButton:hover {{
        background-color: {p.surface_raised};
        border-color: {p.text_faint};
    }}
    QPushButton:pressed {{
        background-color: {p.row_selected};
    }}
    QPushButton:focus {{
        outline: none;
    }}
    QPushButton#PrimaryBtn {{
        background-color: {p.accent};
        color: {p.accent_text};
        border: 1px solid {p.accent};
        font-weight: 600;
    }}
    QPushButton#PrimaryBtn:hover {{
        background-color: {p.accent_hover};
        border-color: {p.accent_hover};
    }}
    QPushButton#DangerBtn {{
        background-color: transparent;
        color: {p.danger};
        border: 1px solid {p.hairline_strong};
    }}
    QPushButton#DangerBtn:hover {{
        background-color: {p.danger_soft};
        border-color: {p.danger};
    }}
    QPushButton#DangerSolidBtn {{
        background-color: {p.danger};
        color: #FFFFFF;
        border: 1px solid {p.danger};
        font-weight: 600;
    }}
    QPushButton#GhostBtn {{
        background: transparent;
        border: 1px solid transparent;
        color: {p.text_secondary};
    }}
    QPushButton#GhostBtn:hover {{
        background-color: {p.row_hover};
        color: {p.text_primary};
    }}
    QPushButton#ShortcutRecorder {{
        background-color: {p.window_bg if not p.is_dark else p.surface_raised};
        color: {p.text_primary};
        border: 1px solid {p.hairline_strong};
        border-radius: 7px;
        padding: 5px 12px;
        min-width: 150px;
        font-size: 12.5px;
        font-weight: 500;
    }}
    QPushButton#ShortcutRecorder:hover {{
        border-color: {p.text_faint};
    }}
    QPushButton#ShortcutRecorder[recording="true"] {{
        border: 1px solid {p.accent};
        background-color: {p.accent_soft};
        color: {p.text_primary};
    }}
    QPushButton#ShortcutRecorder[empty="true"] {{
        color: {p.text_muted};
    }}
    QPushButton#LinkBtn {{
        background: transparent;
        border: none;
        color: {p.accent};
        padding: 0px;
        font-weight: 600;
    }}
    QPushButton#LinkBtn:hover {{
        text-decoration: underline;
    }}
    """


@lru_cache(maxsize=8)
def chevron_icon_path(color: str) -> str:
    """Write a tiny chevron PNG for QComboBox arrows (QSS needs a file URL)."""
    import os
    import tempfile

    from clipdeck.paths import runtime_dir

    try:
        folder = runtime_dir()
    except OSError:
        folder = __import__("pathlib").Path(tempfile.mkdtemp(prefix="clipdeck-"))
    target = folder / f"chevron-{color.strip('#').lower()}.png"
    if not target.exists():
        render_svg_pixmap("chevron_down", color, 12, 2.0).save(str(target), "PNG")
    return target.as_posix() if os.path.exists(target) else ""


def dialog_qss(p: Palette) -> str:
    return build_dialog_qss(p).replace("CHEVRON_PATH", chevron_icon_path(p.text_muted))


@lru_cache(maxsize=24)
def render_platform_pixmap(platform: str, mono_color: str, size: int = 18, dpr: float = 2.0) -> QPixmap | None:
    """Brand mark for a link's platform (YouTube, X, …), crisp at `size` px."""
    from clipdeck.ui.platform_marks import MARKS, MONO_MARKS

    body = MARKS.get(platform)
    if body is None:
        return None
    body = body.replace("__G__", f"cd-{platform}")
    if platform in MONO_MARKS:
        body = body.replace('fill="#fff"', f'fill="{mono_color}"')
    svg = f'<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg">{body}</svg>'
    renderer = QSvgRenderer(QByteArray(svg.encode("utf-8")))
    pix = QPixmap(int(size * dpr), int(size * dpr))
    pix.setDevicePixelRatio(dpr)
    pix.fill(Qt.GlobalColor.transparent)
    painter = QPainter(pix)
    painter.setRenderHint(QPainter.RenderHint.Antialiasing)
    renderer.render(painter, QRectF(0, 0, size, size))
    painter.end()
    return pix

