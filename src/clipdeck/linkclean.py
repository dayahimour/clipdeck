"""Offline link cleaning: strip tracking parameters without changing where a link goes.

Ported from the Link Cleaner on dayahimour.org (src/lib/clean-link.ts) and extended
for a clipboard manager:

* Platform-aware rules (X, YouTube, Instagram, TikTok, Facebook, Threads, LinkedIn,
  Reddit, Spotify). On *content* pages — a post, a video, a profile — the identity
  is the path, so the whole query goes (except a few keys that change what opens).
  Elsewhere only known trackers are removed.
* Redirect wrappers (google.com/url?q=…, l.facebook.com/l.php?u=…, …) are unwrapped
  offline: the real target is already inside the link.
* Generic trackers (utm_*, fbclid, gclid, …) are removed on *any* site, while the
  host, path and #fragment of unknown sites are left exactly as they were.
* Shorteners (t.co, vm.tiktok.com, …) are recognised but never followed: expanding
  them needs a network request, and ClipDeck never makes one.

Pure Python, no Qt — safe to unit-test and to call on every clipboard change.
"""

from __future__ import annotations

from bisect import bisect_right
import re
from dataclasses import dataclass, field
from typing import Callable
from urllib.parse import parse_qsl, unquote, urlsplit

_MAX_URL_LEN = 8192


@dataclass(frozen=True)
class Seg:
    text: str
    removed: bool


@dataclass(frozen=True)
class CleanResult:
    original: str
    clean: str
    #: "link" = supported platform · "short" = shortener (left as is) · "other" = any other site
    kind: str
    platform: str | None
    changed: bool
    #: the original split so a UI can strike through exactly what was removed
    segments: tuple[Seg, ...] = field(default_factory=tuple)
    #: number of query parameters / fragments dropped (unwrapping a redirect counts as one)
    removed_count: int = 0
    #: the redirect wrapper host that was unwrapped, if any (e.g. "google.com")
    unwrapped_from: str | None = None


# Parameters that identify the share / the app / the ad click, never the content.
GLOBAL_TRACKING = frozenset(
    {
        "fbclid", "gclid", "igshid", "twclid", "msclkid", "ttclid", "yclid", "dclid", "mc_eid",
        # Extended set, applied on every site (all widely documented ad/email trackers):
        "gclsrc", "gbraid", "wbraid", "srsltid", "mc_cid", "_hsenc", "_hsmi", "mkt_tok",
        "oly_anon_id", "oly_enc_id", "vero_id", "wickedid", "__s", "ga_source", "ga_medium",
        "ga_campaign", "ga_content", "ga_term", "rb_clickid", "s_cid", "_openstat", "spm",
    }
)


def _keys(*names: str) -> Callable[[str], bool]:
    s = frozenset(names)
    return lambda k: k in s


@dataclass(frozen=True)
class Platform:
    id: str
    name: str
    hosts: tuple[str, ...]
    out_host: Callable[[str], str]
    host_re: re.Pattern[str] | None = None
    shorts: tuple[str, ...] = ()
    trim_slash: bool = False
    content: Callable[[str], bool] | None = None
    keep: tuple[str, ...] = ()
    tracking: Callable[[str], bool] | None = None


# ---- X / Twitter ----
_H = r"[A-Za-z0-9_]{1,15}"
_TABS = "with_replies|media|likes|highlights|articles|followers|following|lists|superfollows"
_X_CONTENT = re.compile(
    rf"^/(?:i/(?:web/)?status/\d+(?:/.*)?|i/(?:lists|spaces)/[^/]+/?|{_H}/status(?:es)?/\d+(?:/.*)?|{_H}(?:/(?:{_TABS}))?/?)$"
)
_X_QUERY = re.compile(r"^/(?:search|intent|share|compose|i/flow|login|hashtag|oauth|i/oauth2)(?:/|$)", re.I)

# ---- Instagram ----
_IG_ID = r"[A-Za-z0-9_-]+"
_IG_USER = r"[A-Za-z0-9._]+"
_IG_CONTENT = re.compile(
    rf"^/(?:(?:p|reel|reels|tv)/{_IG_ID}|{_IG_USER}/(?:p|reel|tv)/{_IG_ID}|stories/{_IG_USER}(?:/\d+)?|share/(?:p|reel|r)/{_IG_ID}|{_IG_USER})/?$"
)

PLATFORMS: tuple[Platform, ...] = (
    Platform(
        id="x",
        name="X",
        hosts=("x.com", "twitter.com", "fxtwitter.com", "vxtwitter.com", "fixupx.com", "fixvx.com"),
        shorts=("t.co",),
        out_host=lambda h: "x.com" if h == "twitter.com" else h,
        trim_slash=True,
        content=lambda p: not _X_QUERY.search(p) and bool(_X_CONTENT.search(p)),
        tracking=_keys("a", "s", "t", "ref_src", "ref_url", "src", "cxt"),
    ),
    Platform(
        id="youtube",
        name="YouTube",
        hosts=("youtube.com", "music.youtube.com", "youtu.be"),
        out_host=lambda h: "www.youtube.com" if h == "youtube.com" else h,
        # si = share id. t (timestamp), list, index, lc (comment) stay: they change what opens.
        tracking=_keys("si", "feature", "pp", "source_ve_path"),
    ),
    Platform(
        id="instagram",
        name="Instagram",
        hosts=("instagram.com", "instagr.am"),
        out_host=lambda h: "www.instagram.com",
        content=lambda p: bool(_IG_CONTENT.search(p)),
        keep=("img_index",),  # which slide of a carousel
        tracking=_keys("igsh", "exln", "ig_rid"),
    ),
    Platform(
        id="tiktok",
        name="TikTok",
        hosts=("tiktok.com",),
        shorts=("vm.tiktok.com", "vt.tiktok.com"),
        out_host=lambda h: "www.tiktok.com",
        content=lambda p: bool(re.search(r"^/(?:@[^/]+(?:/(?:video|photo)/\d+|/live)?|t/[\w-]+)/?$", p)),
        tracking=_keys(
            "is_from_webapp", "sender_device", "web_id", "_r", "_t", "_d", "u_code", "share_app_id", "share_link_id",
            "share_item_id", "share_scene", "timestamp", "user_id", "sec_user_id", "social_share_type", "tt_from",
            "enable_checksum", "checksum", "is_copy_url", "refer", "app", "ug_btm",
        ),
    ),
    Platform(
        id="facebook",
        name="Facebook",
        hosts=("facebook.com", "web.facebook.com", "mbasic.facebook.com"),
        shorts=("fb.watch", "fb.me"),
        out_host=lambda h: "www.facebook.com",
        tracking=lambda k: k.startswith("__cft__")
        or k.startswith("__tn__")
        or k
        in {
            "mibextid", "rdid", "sfnsn", "__xts__", "ref", "refsrc", "ref_type", "_rdr", "paipv", "eav",
            "notif_id", "notif_t", "ref_notif_type",
        },
    ),
    Platform(
        id="threads",
        name="Threads",
        hosts=("threads.net", "threads.com"),
        out_host=lambda h: h,
        content=lambda p: bool(re.search(r"^/(?:@[\w.]+(?:/post/[\w-]+)?|t/[\w-]+)/?$", p)),
        tracking=_keys("xmt", "slof", "igsh"),
    ),
    Platform(
        id="linkedin",
        name="LinkedIn",
        hosts=("linkedin.com",),
        host_re=re.compile(r"^[a-z]{2,3}\.linkedin\.com$"),  # ar.linkedin.com, uk.linkedin.com …
        shorts=("lnkd.in",),
        out_host=lambda h: "www.linkedin.com",
        tracking=_keys(
            "rcm", "trk", "trkinfo", "trackingid", "lipi", "midtoken", "midsig", "otptoken", "refid", "trkemail",
            "lici", "originalsubdomain", "li_fat_id",
        ),
    ),
    Platform(
        id="reddit",
        name="Reddit",
        hosts=("reddit.com", "old.reddit.com", "new.reddit.com", "np.reddit.com"),
        shorts=("redd.it",),
        out_host=lambda h: "www.reddit.com" if h == "reddit.com" else h,
        tracking=lambda k: k.startswith("$")
        or k in {"share_id", "ref", "ref_source", "ref_campaign", "rdt", "correlation_id"},
    ),
    Platform(
        id="spotify",
        name="Spotify",
        hosts=("open.spotify.com",),
        shorts=("spotify.link",),
        out_host=lambda h: h,
        tracking=_keys("si", "nd", "dlsi", "context"),
    ),
)

PLATFORM_NAMES = {p.id: p.name for p in PLATFORMS}

_PREFIXES = ("www.", "mobile.", "m.")

# Redirect wrappers whose real target sits in a query parameter: (host test, path test, param names).
_REDIRECTS: tuple[tuple[Callable[[str], bool], Callable[[str], bool], tuple[str, ...]], ...] = (
    (lambda h: bool(re.fullmatch(r"google\.[a-z]{2,3}(?:\.[a-z]{2})?", h)), lambda p: p == "/url", ("q", "url")),
    (lambda h: h in ("l.facebook.com", "lm.facebook.com"), lambda p: p in ("/l.php", "/"), ("u",)),
    (lambda h: h == "l.instagram.com", lambda p: p in ("/", ""), ("u",)),
    (lambda h: h in ("l.threads.net", "l.threads.com"), lambda p: p in ("/", ""), ("u",)),
    (lambda h: h == "youtube.com", lambda p: p == "/redirect", ("q",)),
    (lambda h: h == "out.reddit.com", lambda p: True, ("url",)),
    (lambda h: h == "linkedin.com", lambda p: p.startswith("/safety/go"), ("url",)),
    (lambda h: h == "steamcommunity.com", lambda p: p.startswith("/linkfilter"), ("url", "u")),
    (lambda h: h == "t.umblr.com", lambda p: p == "/redirect", ("z",)),
)


def _strip_host(host: str) -> str:
    host = host.lower()
    for prefix in _PREFIXES:
        if host.startswith(prefix):
            return host[len(prefix):]
    return host


def _resolve_host(host: str) -> tuple[Platform, bool] | None:
    for p in PLATFORMS:
        if host in p.hosts or (p.host_re is not None and p.host_re.search(host)):
            return p, False
        if host in p.shorts:
            return p, True
    return None


def platform_of(url: str) -> str | None:
    """Platform id for a URL (or None), e.g. 'youtube'."""
    if not url or len(url) > _MAX_URL_LEN:
        return None
    try:
        parts = urlsplit(url if "://" in url else f"https://{url}")
        hit = _resolve_host(_strip_host(parts.hostname or ""))
    except ValueError:
        return None
    return hit[0].id if hit else None


def _split_original(original: str) -> tuple[str, list[str], str, bool]:
    """Split 'https://x.com/a?x=1&y=2#f' into head, query pairs and fragment, keeping the text."""
    h = original.find("#")
    no_hash = original if h == -1 else original[:h]
    frag = "" if h == -1 else original[h:]
    q = no_hash.find("?")
    head = no_hash if q == -1 else no_hash[:q]
    pairs = [] if q == -1 or q == len(no_hash) - 1 else [p for p in no_hash[q + 1:].split("&") if p]
    return head, pairs, frag, q != -1


def _safe_unquote(value: str) -> str:
    try:
        return unquote(value, errors="strict")
    except (UnicodeDecodeError, ValueError):
        return value


_SCHEME_RE = re.compile(r"^[a-z][a-z0-9+.-]*://", re.I)


def _parse(raw: str):
    if not raw or len(raw) > _MAX_URL_LEN:
        return None
    with_scheme = raw if _SCHEME_RE.match(raw) else f"https://{raw}"
    if any(c.isspace() for c in with_scheme):
        return None
    try:
        parts = urlsplit(with_scheme)
        host = parts.hostname
        _ = parts.port  # raises ValueError on garbage ports
    except ValueError:
        return None
    if parts.scheme.lower() not in ("http", "https") or not host or "." not in host:
        return None
    return parts


def _unwrap(parts) -> tuple[str, str] | None:
    """If `parts` is a known redirect wrapper, return (target_url, wrapper_host)."""
    host = _strip_host(parts.hostname or "")
    path = parts.path or "/"
    for host_ok, path_ok, params in _REDIRECTS:
        if host_ok(host) and path_ok(path):
            query = dict(parse_qsl(parts.query, keep_blank_values=False))
            for name in params:
                target = query.get(name, "").strip()
                if re.match(r"^https?://", target, re.I) and _parse(target) is not None:
                    return target, host
    return None


def _rebuild_segments(segments: list[Seg]) -> list[Seg]:
    """If the first pair was removed but a later one is kept, kept pairs must still read '?k=v&k2=v2'."""
    out = [segments[0]]
    first = True
    for seg in segments[1:]:
        text = seg.text
        if not seg.removed and text[:1] in ("?", "&"):
            text = ("?" if first else "&") + text[1:]
            first = False
        out.append(Seg(text, seg.removed))
    return out


def clean_url(raw: str, _depth: int = 0) -> CleanResult | None:
    """Clean a single link. Returns None when `raw` isn't an http(s) link."""
    parts = _parse(raw)
    if parts is None:
        return None

    # 1) Redirect wrappers: clean the real target instead (offline — it's in the query).
    if _depth < 3:
        unwrapped = _unwrap(parts)
        if unwrapped is not None:
            target, wrapper = unwrapped
            inner = clean_url(target, _depth + 1)
            if inner is not None:
                return CleanResult(
                    original=raw,
                    clean=inner.clean,
                    kind=inner.kind,
                    platform=inner.platform,
                    changed=True,
                    segments=(Seg(raw, True), Seg(inner.clean, False)),
                    removed_count=inner.removed_count + 1,
                    unwrapped_from=wrapper,
                )

    host = _strip_host(parts.hostname or "")
    hit = _resolve_host(host)
    head, pairs, frag, had_question = _split_original(raw)

    def untouched(kind: str) -> CleanResult:
        return CleanResult(raw, raw, kind, hit[0].id if hit else None, False, (Seg(raw, False),), 0)

    if hit is not None and hit[1]:
        return untouched("short")

    platform = hit[0] if hit else None
    is_content = bool(platform and platform.content and platform.content(parts.path or "/"))

    def should_remove(key: str) -> bool:
        k = key.lower()
        if is_content:
            return k not in platform.keep  # type: ignore[union-attr]
        if k.startswith("utm_") or k in GLOBAL_TRACKING:
            return True
        return bool(platform and platform.tracking and platform.tracking(k))

    kept: list[str] = []
    segments: list[Seg] = [Seg(head, False)]
    removed = 0
    for i, pair in enumerate(pairs):
        remove = should_remove(_safe_unquote(pair.split("=", 1)[0]))
        if remove:
            removed += 1
        else:
            kept.append(pair)
        segments.append(Seg(("?" if i == 0 else "&") + pair, remove))

    if platform is None:
        # Unknown site: only trackers go. Scheme, host, port, path and #fragment stay exactly as copied.
        if had_question and not pairs:
            segments.append(Seg("?", False))
        if frag:
            segments.append(Seg(frag, False))
        if removed == 0:
            return untouched("other")
        clean = head + (("?" + "&".join(kept)) if kept else "") + frag
        return CleanResult(raw, clean, "other", None, True, tuple(_rebuild_segments(segments)), removed)

    if had_question and not pairs:
        segments.append(Seg("?", True))
    if frag:
        segments.append(Seg(frag, True))
        removed += 1
    segments = _rebuild_segments(segments)

    path = parts.path or ""
    if platform.trim_slash:
        path = path.rstrip("/")
    clean = f"https://{platform.out_host(host)}{path}" + (("?" + "&".join(kept)) if kept else "")
    # Like the web tool: "changed" means something was removed. Pure host
    # normalisation (twitter.com → x.com) alone never rewrites the user's clipboard.
    changed = any(s.removed for s in segments)
    return CleanResult(raw, clean if changed else raw, "link", platform.id, changed, tuple(segments), removed)


# A scheme-less link: x.com/…, www.youtube.com/…, youtu.be/…, t.co/…
_HOST_AT_START = re.compile(r"^([a-z0-9-]+(?:\.[a-z0-9-]+)+)(?=[/?#]|$)", re.I)
# Stop at whitespace, quotes, angle brackets and Arabic letters/punctuation glued to the link.
_SCHEMED = re.compile(r"https?://[^\s<>\"'`؀-ۿ،؛؟]+", re.I)
# Linear-time tokenizer (a pattern like `[^\s]*\.[^\s]+` backtracks quadratically on long dot-less blobs).
_BARE_TOKEN_RE = re.compile(r"[^\s،؛]+")
_TRAILING = re.compile(r"[)\]}>.,;:!?'\"،؛؟…]+$")


def _find_links(text: str) -> list[tuple[int, str]]:
    """(position, raw) of every link in `text`, in order of appearance (O(N log M))."""
    found: list[tuple[int, str]] = []
    covered: list[tuple[int, int]] = []
    for m in _SCHEMED.finditer(text):
        start = m.start()
        # two links glued together ("…?s=20,https://…") are one regex match: split them apart
        for piece in re.split(r"(?=https?://)", m.group(0), flags=re.I):
            if piece:
                found.append((start, piece))
                start += len(piece)
        covered.append(m.span())

    covered_starts = [a for a, _ in covered]

    for m in _BARE_TOKEN_RE.finditer(text):
        pos = m.start()
        if covered_starts:
            idx = bisect_right(covered_starts, pos) - 1
            if idx >= 0 and pos < covered[idx][1]:
                continue
        tok = m.group(0)
        if len(tok) > _MAX_URL_LEN or "." not in tok:
            continue
        lead = len(tok) - len(tok.lstrip("([{<'\"`"))
        tok = tok[lead:]
        hm = _HOST_AT_START.match(tok)
        if hm and _resolve_host(_strip_host(hm.group(1))):
            found.append((pos + lead, tok))
    found.sort(key=lambda t: t[0])
    return [(pos, _TRAILING.sub("", raw)) for pos, raw in found]


def same_site(a: str, b: str) -> bool:
    """True when two links point at the same site: same platform (youtu.be ≡ youtube.com)
    or, for other sites, the same host ignoring www./m. prefixes."""
    pa, pb = platform_of(a), platform_of(b)
    if pa or pb:
        return pa == pb
    try:
        ha = urlsplit(a if "://" in a else f"https://{a}").hostname or ""
        hb = urlsplit(b if "://" in b else f"https://{b}").hostname or ""
    except ValueError:
        return False
    return bool(ha) and _strip_host(ha) == _strip_host(hb)


def has_cleanable_links(text: str, max_scan: int = 65_536) -> bool:
    """Fast early-exit check whether `text` contains at least one link with removable tracking."""
    if not text:
        return False
    sample = text[:max_scan] if len(text) > max_scan else text
    for _pos, raw in _find_links(sample):
        item = clean_url(raw)
        if item is not None and item.changed:
            return True
    return False


def extract_links(text: str) -> list[CleanResult]:
    """Every distinct link in `text`, cleaned, in the order it appears."""
    seen: set[str] = set()
    items: list[CleanResult] = []
    for _pos, raw in _find_links(text):
        item = clean_url(raw)
        if item is None or item.clean in seen:
            continue
        seen.add(item.clean)
        items.append(item)
    return items


def clean_single_link(text: str) -> CleanResult | None:
    """Clean `text` only if it is exactly one link (surrounding whitespace allowed)."""
    stripped = text.strip()
    if not stripped or any(c.isspace() for c in stripped) or len(stripped) > 8192:
        return None
    links = _find_links(stripped)
    if len(links) != 1 or links[0][1] != stripped:
        return None
    return clean_url(stripped)


def clean_links_in_text(text: str) -> tuple[str, int]:
    """Replace every link inside free text with its clean form. Returns (text, links_changed)."""
    out: list[str] = []
    last = 0
    changed = 0
    for pos, raw in _find_links(text):
        if pos < last:
            continue
        item = clean_url(raw)
        out.append(text[last:pos])
        if item is not None and item.changed:
            out.append(item.clean)
            changed += 1
        else:
            out.append(raw)
        last = pos + len(raw)
    out.append(text[last:])
    return "".join(out), changed
