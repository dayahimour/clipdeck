"""Link cleaning rules (ported from the dayahimour.org Link Cleaner, plus ClipDeck extras)."""

from __future__ import annotations

import pytest

from clipdeck.linkclean import (
    same_site,
    clean_links_in_text,
    clean_single_link,
    clean_url,
    extract_links,
    platform_of,
)


@pytest.mark.parametrize(
    ("raw", "expected"),
    [
        # X: post / profile = whole tail goes; twitter.com -> x.com
        ("https://x.com/user/status/123456789?a=xxxx&s=20", "https://x.com/user/status/123456789"),
        ("https://twitter.com/user/status/1?s=46&t=abc", "https://x.com/user/status/1"),
        ("https://mobile.twitter.com/user/?s=20", "https://x.com/user"),
        # X search keeps its query, only trackers go
        ("https://x.com/search?q=clipdeck&src=typed_query", "https://x.com/search?q=clipdeck"),
        # YouTube: si goes, t / list stay
        ("https://youtu.be/dQw4w9WgXcQ?si=AbCd&t=42", "https://youtu.be/dQw4w9WgXcQ?t=42"),
        ("https://m.youtube.com/watch?v=abc&list=PL1&si=zz&feature=share", "https://www.youtube.com/watch?v=abc&list=PL1"),
        # Instagram: content page = tail goes, but carousel slide stays
        ("https://www.instagram.com/reel/C9xYz/?igsh=MTIz&img_index=2", "https://www.instagram.com/reel/C9xYz/?img_index=2"),
        ("https://instagram.com/p/AbC123/?utm_source=ig_web_copy_link", "https://www.instagram.com/p/AbC123/"),
        # TikTok
        ("https://www.tiktok.com/@user/video/7300000000000000000?is_from_webapp=1&sender_device=pc", "https://www.tiktok.com/@user/video/7300000000000000000"),
        # Spotify
        ("https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC?si=abc123", "https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC"),
        # LinkedIn country subdomain + trk
        ("https://ar.linkedin.com/in/someone?trk=public_profile", "https://www.linkedin.com/in/someone"),
        # Facebook __cft__ / __tn__
        ("https://www.facebook.com/page/posts/123?__cft__[0]=AZX&__tn__=%2CO%2CP-R", "https://www.facebook.com/page/posts/123"),
        # Reddit $ params
        ("https://www.reddit.com/r/linux/comments/abc/title/?share_id=xyz&utm_medium=android_app", "https://www.reddit.com/r/linux/comments/abc/title/"),
    ],
)
def test_platform_rules(raw: str, expected: str):
    res = clean_url(raw)
    assert res is not None and res.changed
    assert res.clean == expected


def test_generic_sites_only_lose_trackers():
    res = clean_url("http://example.org:8080/a/b?id=7&utm_source=news&fbclid=XYZ#section-2")
    assert res is not None and res.changed and res.kind == "other"
    # scheme, port, path, real params and fragment are untouched
    assert res.clean == "http://example.org:8080/a/b?id=7#section-2"
    assert res.removed_count == 2


def test_clean_links_are_left_alone():
    for raw in ("https://example.com/page?id=3", "https://x.com/user/status/1", "https://www.youtube.com/watch?v=abc"):
        res = clean_url(raw)
        assert res is not None and not res.changed and res.clean == raw


def test_shorteners_are_recognised_not_followed():
    res = clean_url("https://t.co/AbCdEf?ssr=true")
    assert res is not None and res.kind == "short" and not res.changed and res.platform == "x"


def test_redirect_wrappers_are_unwrapped_offline():
    g = clean_url("https://www.google.com/url?sa=t&url=https%3A%2F%2Fyoutu.be%2Fabc%3Fsi%3Dzz&ved=2a")
    assert g is not None and g.clean == "https://youtu.be/abc" and g.unwrapped_from == "google.com"
    fb = clean_url("https://l.facebook.com/l.php?u=https%3A%2F%2Fexample.com%2Fx%3Futm_source%3Dfb&h=AT0")
    assert fb is not None and fb.clean == "https://example.com/x"
    # a wrapper that points at a non-http target is not unwrapped
    bad = clean_url("https://www.google.com/url?q=javascript:alert(1)")
    assert bad is not None and "javascript" not in bad.clean.split("?")[0]


def test_segments_strike_exactly_what_was_removed():
    res = clean_url("https://youtu.be/abc?si=zz&t=42")
    assert res is not None
    assert [(s.text, s.removed) for s in res.segments] == [
        ("https://youtu.be/abc", False),
        ("?si=zz", True),
        ("?t=42", False),
    ]


def test_single_link_detection():
    assert clean_single_link("  https://youtu.be/abc?si=1  \n").clean == "https://youtu.be/abc"
    assert clean_single_link("watch https://youtu.be/abc?si=1") is None
    assert clean_single_link("https://a.com https://b.com") is None
    assert clean_single_link("just some words") is None
    assert clean_single_link("youtu.be/abc?si=1").clean == "https://youtu.be/abc"


def test_extract_and_clean_links_in_text():
    text = "شاهد هذا: https://youtu.be/abc?si=1، وهذا x.com/u/status/9?s=20 (رائع)"
    items = extract_links(text)
    assert [i.clean for i in items] == ["https://youtu.be/abc", "https://x.com/u/status/9"]
    cleaned, n = clean_links_in_text(text)
    assert n == 2
    assert cleaned == "شاهد هذا: https://youtu.be/abc، وهذا https://x.com/u/status/9 (رائع)"


def test_non_links_and_garbage():
    for raw in ("", "not a url", "ftp://example.com/x", "https://", "javascript:alert(1)", "https://exa mple.com"):
        assert clean_url(raw) is None or not clean_url(raw).changed


def test_platform_of():
    assert platform_of("https://www.youtube.com/watch?v=1") == "youtube"
    assert platform_of("vm.tiktok.com/xyz") == "tiktok"
    assert platform_of("https://example.com") is None


def test_same_site():
    assert same_site("https://youtu.be/abc?t=42", "https://youtu.be/abc")
    assert same_site("https://www.youtube.com/watch?v=abc", "https://youtu.be/abc")  # same platform
    assert same_site("https://example.com/a", "https://www.example.com/b")
    assert not same_site("https://github.com/x", "https://youtu.be/abc")
    assert not same_site("https://example.com", "https://other.org")
    assert not same_site("not a link", "https://example.com")
