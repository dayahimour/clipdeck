//! Zero-regex, linear-time offline link cleaner (100% parity with ClipDeck v1.2 `linkclean.py`).
//!
//! - Platform-aware rules for X, YouTube, Instagram, TikTok, Facebook, Threads, LinkedIn, Reddit, Spotify.
//! - Offline redirect wrapper unwrapping (Google, Facebook, Instagram, Threads, YouTube, Reddit, LinkedIn, Steam, Tumblr).
//! - Generic tracker scrubbing (`utm_*`, `fbclid`, `gclid`, ...) on any site without altering host/path/fragment.
//! - Recognizes shorteners (`t.co`, `vm.tiktok.com`, ...) without making any network request.
//! - Immune to ReDoS: strictly linear O(N) scanning, zero regex compilation overhead.

use std::collections::HashSet;

const MAX_URL_LEN: usize = 8192;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seg {
    pub text: String,
    pub removed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanResult {
    pub original: String,
    pub clean: String,
    /// `"link"` | `"short"` | `"other"`
    pub kind: &'static str,
    pub platform: Option<&'static str>,
    pub changed: bool,
    pub segments: Vec<Seg>,
    pub removed_count: usize,
    pub unwrapped_from: Option<String>,
}

pub fn platform_name(id: &str) -> &'static str {
    match id {
        "x" => "X",
        "youtube" => "YouTube",
        "instagram" => "Instagram",
        "tiktok" => "TikTok",
        "facebook" => "Facebook",
        "threads" => "Threads",
        "linkedin" => "LinkedIn",
        "reddit" => "Reddit",
        "spotify" => "Spotify",
        _ => "Link",
    }
}

fn is_global_tracking(k: &str) -> bool {
    if k.starts_with("utm_") {
        return true;
    }
    matches!(
        k,
        "fbclid" | "gclid" | "igshid" | "twclid" | "msclkid" | "ttclid" | "yclid" | "dclid" | "mc_eid"
            | "gclsrc" | "gbraid" | "wbraid" | "srsltid" | "mc_cid" | "_hsenc" | "_hsmi" | "mkt_tok"
            | "oly_anon_id" | "oly_enc_id" | "vero_id" | "wickedid" | "__s"
            | "ga_source" | "ga_medium" | "ga_campaign" | "ga_content" | "ga_term"
            | "rb_clickid" | "s_cid" | "_openstat" | "spm"
    )
}

fn strip_host(host: &str) -> String {
    let low = host.to_ascii_lowercase();
    for prefix in ["www.", "mobile.", "m."] {
        if let Some(rest) = low.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
    low
}

fn is_linkedin_cc_host(host: &str) -> bool {
    if let Some(sub) = host.strip_suffix(".linkedin.com") {
        (2..=3).contains(&sub.len()) && sub.bytes().all(|b| b.is_ascii_lowercase())
    } else {
        false
    }
}

fn is_google_host(host: &str) -> bool {
    let Some(tld) = host.strip_prefix("google.") else { return false };
    let parts: Vec<&str> = tld.split('.').collect();
    match parts.as_slice() {
        [a] => (2..=3).contains(&a.len()) && a.bytes().all(|b| b.is_ascii_lowercase()),
        [a, b] => {
            (2..=3).contains(&a.len())
                && b.len() == 2
                && a.bytes().all(|c| c.is_ascii_lowercase())
                && b.bytes().all(|c| c.is_ascii_lowercase())
        }
        _ => false,
    }
}

#[derive(Debug, Clone, Copy)]
struct PlatformMatch {
    id: &'static str,
    is_short: bool,
}

fn resolve_host(host: &str) -> Option<PlatformMatch> {
    match host {
        "x.com" | "twitter.com" | "fxtwitter.com" | "vxtwitter.com" | "fixupx.com" | "fixvx.com" => {
            Some(PlatformMatch { id: "x", is_short: false })
        }
        "t.co" => Some(PlatformMatch { id: "x", is_short: true }),
        "youtube.com" | "music.youtube.com" | "youtu.be" => {
            Some(PlatformMatch { id: "youtube", is_short: false })
        }
        "instagram.com" | "instagr.am" => Some(PlatformMatch { id: "instagram", is_short: false }),
        "tiktok.com" => Some(PlatformMatch { id: "tiktok", is_short: false }),
        "vm.tiktok.com" | "vt.tiktok.com" => Some(PlatformMatch { id: "tiktok", is_short: true }),
        "facebook.com" | "web.facebook.com" | "mbasic.facebook.com" => {
            Some(PlatformMatch { id: "facebook", is_short: false })
        }
        "fb.watch" | "fb.me" => Some(PlatformMatch { id: "facebook", is_short: true }),
        "threads.net" | "threads.com" => Some(PlatformMatch { id: "threads", is_short: false }),
        "linkedin.com" => Some(PlatformMatch { id: "linkedin", is_short: false }),
        "lnkd.in" => Some(PlatformMatch { id: "linkedin", is_short: true }),
        "reddit.com" | "old.reddit.com" | "new.reddit.com" | "np.reddit.com" => {
            Some(PlatformMatch { id: "reddit", is_short: false })
        }
        "redd.it" => Some(PlatformMatch { id: "reddit", is_short: true }),
        "open.spotify.com" => Some(PlatformMatch { id: "spotify", is_short: false }),
        "spotify.link" => Some(PlatformMatch { id: "spotify", is_short: true }),
        _ if is_linkedin_cc_host(host) => Some(PlatformMatch { id: "linkedin", is_short: false }),
        _ => None,
    }
}

fn out_host(platform_id: &str, host: &str) -> String {
    match platform_id {
        "x" => if host == "twitter.com" { "x.com".into() } else { host.into() },
        "youtube" => if host == "youtube.com" { "www.youtube.com".into() } else { host.into() },
        "instagram" => "www.instagram.com".into(),
        "tiktok" => "www.tiktok.com".into(),
        "facebook" => "www.facebook.com".into(),
        "linkedin" => "www.linkedin.com".into(),
        "reddit" => if host == "reddit.com" { "www.reddit.com".into() } else { host.into() },
        _ => host.into(),
    }
}

fn is_x_handle(s: &str) -> bool {
    (1..=15).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn is_ig_id(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_ig_user(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
}

fn is_platform_content(platform_id: &str, path: &str) -> bool {
    let trimmed = path.trim_end_matches('/');
    let segs: Vec<&str> = trimmed.strip_prefix('/').unwrap_or(trimmed).split('/').filter(|s| !s.is_empty()).collect();
    if segs.is_empty() {
        return false;
    }
    match platform_id {
        "x" => {
            let s0 = segs[0].to_ascii_lowercase();
            if matches!(
                s0.as_str(),
                "search" | "intent" | "share" | "compose" | "login" | "hashtag" | "oauth"
            ) {
                return false;
            }
            if s0 == "i" {
                if segs.len() >= 2 && matches!(segs[1].to_ascii_lowercase().as_str(), "flow" | "oauth2") {
                    return false;
                }
                if segs.len() >= 3 && segs[1] == "status" && is_digits(segs[2]) {
                    return true;
                }
                if segs.len() >= 4 && segs[1] == "web" && segs[2] == "status" && is_digits(segs[3]) {
                    return true;
                }
                if segs.len() == 3 && matches!(segs[1], "lists" | "spaces") {
                    return true;
                }
                return false;
            }
            if !is_x_handle(segs[0]) {
                return false;
            }
            if segs.len() == 1 {
                return true;
            }
            if segs.len() == 2
                && matches!(
                    segs[1],
                    "with_replies" | "media" | "likes" | "highlights" | "articles" | "followers" | "following" | "lists" | "superfollows"
                )
            {
                return true;
            }
            segs.len() >= 3 && matches!(segs[1], "status" | "statuses") && is_digits(segs[2])
        }
        "instagram" => match segs.as_slice() {
            [a, b] if matches!(*a, "p" | "reel" | "reels" | "tv") && is_ig_id(b) => true,
            [u, a, b] if is_ig_user(u) && matches!(*a, "p" | "reel" | "tv") && is_ig_id(b) => true,
            ["stories", u] if is_ig_user(u) => true,
            ["stories", u, id] if is_ig_user(u) && is_digits(id) => true,
            ["share", a, b] if matches!(*a, "p" | "reel" | "r") && is_ig_id(b) => true,
            [u] if is_ig_user(u) => true,
            _ => false,
        },
        "tiktok" => match segs.as_slice() {
            [u] if u.starts_with('@') && u.len() > 1 => true,
            [u, "live"] if u.starts_with('@') && u.len() > 1 => true,
            [u, k, id] if u.starts_with('@') && matches!(*k, "video" | "photo") && is_digits(id) => true,
            ["t", id] if is_ig_id(id) => true,
            _ => false,
        },
        "threads" => match segs.as_slice() {
            [u] if u.starts_with('@') && is_ig_user(&u[1..]) => true,
            [u, "post", id] if u.starts_with('@') && is_ig_user(&u[1..]) && is_ig_id(id) => true,
            ["t", id] if is_ig_id(id) => true,
            _ => false,
        },
        _ => false,
    }
}

fn is_platform_keep(platform_id: &str, k: &str) -> bool {
    platform_id == "instagram" && k == "img_index"
}

fn is_platform_tracking(platform_id: &str, k: &str) -> bool {
    match platform_id {
        "x" => matches!(k, "a" | "s" | "t" | "ref_src" | "ref_url" | "src" | "cxt"),
        "youtube" => matches!(k, "si" | "feature" | "pp" | "source_ve_path"),
        "instagram" => matches!(k, "igsh" | "exln" | "ig_rid"),
        "tiktok" => matches!(
            k,
            "is_from_webapp" | "sender_device" | "web_id" | "_r" | "_t" | "_d" | "u_code"
                | "share_app_id" | "share_link_id" | "share_item_id" | "share_scene" | "timestamp"
                | "user_id" | "sec_user_id" | "social_share_type" | "tt_from" | "enable_checksum"
                | "checksum" | "is_copy_url" | "refer" | "app" | "ug_btm"
        ),
        "facebook" => {
            k.starts_with("__cft__")
                || k.starts_with("__tn__")
                || matches!(
                    k,
                    "mibextid" | "rdid" | "sfnsn" | "__xts__" | "ref" | "refsrc" | "ref_type"
                        | "_rdr" | "paipv" | "eav" | "notif_id" | "notif_t" | "ref_notif_type"
                )
        }
        "threads" => matches!(k, "xmt" | "slof" | "igsh"),
        "linkedin" => matches!(
            k,
            "rcm" | "trk" | "trkinfo" | "trackingid" | "lipi" | "midtoken" | "midsig"
                | "otptoken" | "refid" | "trkemail" | "lici" | "originalsubdomain" | "li_fat_id"
        ),
        "reddit" => {
            k.starts_with('$')
                || matches!(k, "share_id" | "ref" | "ref_source" | "ref_campaign" | "rdt" | "correlation_id")
        }
        "spotify" => matches!(k, "si" | "nd" | "dlsi" | "context"),
        _ => false,
    }
}

#[derive(Debug)]
struct ParsedUrl {
    host: String,
    path: String,
    query: String,
}

fn has_scheme_prefix(s: &str) -> Option<&str> {
    let pos = s.find("://")?;
    let scheme = &s[..pos];
    let mut bytes = scheme.bytes();
    let first = bytes.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-')) {
        return None;
    }
    Some(scheme)
}

fn parse_http_url(raw: &str) -> Option<ParsedUrl> {
    if raw.is_empty() || raw.len() > MAX_URL_LEN || raw.chars().any(char::is_whitespace) {
        return None;
    }
    let with_scheme = if let Some(scheme) = has_scheme_prefix(raw) {
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        raw.to_string()
    } else {
        // Reject non-http schemes like javascript:alert(1)
        if let Some(colon) = raw.find(':') {
            let before = &raw[..colon];
            if !before.is_empty()
                && before.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
                && before.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-'))
                && !before.contains('.')
            {
                return None;
            }
        }
        format!("https://{raw}")
    };

    let after_scheme = with_scheme.split_once("://")?.1;
    let no_frag = after_scheme.split('#').next().unwrap_or(after_scheme);
    let (before_q, query) = match no_frag.split_once('?') {
        Some((a, b)) => (a, b),
        None => (no_frag, ""),
    };
    let (authority, path) = match before_q.find('/') {
        Some(idx) => (&before_q[..idx], &before_q[idx..]),
        None => (before_q, ""),
    };
    // Strip optional userinfo@
    let hostport = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
    let (host, port_opt) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (hostport, None),
    };
    if let Some(p) = port_opt {
        if !p.is_empty() && p.parse::<u16>().is_err() {
            return None;
        }
    }
    if host.is_empty() || !host.contains('.') || host.starts_with('.') || host.ends_with('.') {
        return None;
    }
    Some(ParsedUrl {
        host: host.to_ascii_lowercase(),
        path: path.to_string(),
        query: query.to_string(),
    })
}

fn percent_decode(s: &str, plus_as_space: bool) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let h1 = (bytes[i + 1] as char).to_digit(16);
            let h2 = (bytes[i + 2] as char).to_digit(16);
            if let (Some(a), Some(b)) = (h1, h2) {
                out.push(((a << 4) | b) as u8);
                i += 3;
                continue;
            }
        } else if plus_as_space && bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn unwrap_redirect(parts: &ParsedUrl) -> Option<(String, String)> {
    let host = strip_host(&parts.host);
    let path = if parts.path.is_empty() { "/" } else { parts.path.as_str() };
    let param_names: &[&str] = if is_google_host(&host) && path == "/url" {
        &["q", "url"]
    } else if matches!(host.as_str(), "l.facebook.com" | "lm.facebook.com") && matches!(path, "/l.php" | "/") {
        &["u"]
    } else if host == "l.instagram.com" && matches!(path, "/" | "") {
        &["u"]
    } else if matches!(host.as_str(), "l.threads.net" | "l.threads.com") && matches!(path, "/" | "") {
        &["u"]
    } else if host == "youtube.com" && path == "/redirect" {
        &["q"]
    } else if host == "out.reddit.com" {
        &["url"]
    } else if host == "linkedin.com" && path.starts_with("/safety/go") {
        &["url"]
    } else if host == "steamcommunity.com" && path.starts_with("/linkfilter") {
        &["url", "u"]
    } else if host == "t.umblr.com" && path == "/redirect" {
        &["z"]
    } else {
        return None;
    };

    for pair in parts.query.split('&').filter(|s| !s.is_empty()) {
        if let Some((k, v)) = pair.split_once('=') {
            let dk = percent_decode(k, true);
            if param_names.contains(&dk.as_str()) {
                let target = percent_decode(v, true).trim().to_string();
                let low = target.to_ascii_lowercase();
                if (low.starts_with("http://") || low.starts_with("https://"))
                    && parse_http_url(&target).is_some()
                {
                    return Some((target, host));
                }
            }
        }
    }
    None
}

fn split_original(original: &str) -> (&str, Vec<&str>, &str, bool) {
    let (no_hash, frag) = match original.find('#') {
        Some(h) => (&original[..h], &original[h..]),
        None => (original, ""),
    };
    match no_hash.find('?') {
        Some(q) => {
            let head = &no_hash[..q];
            let pairs = no_hash[q + 1..].split('&').filter(|p| !p.is_empty()).collect();
            (head, pairs, frag, true)
        }
        None => (no_hash, Vec::new(), frag, false),
    }
}

fn rebuild_segments(segments: Vec<Seg>) -> Vec<Seg> {
    if segments.is_empty() {
        return segments;
    }
    let mut out = Vec::with_capacity(segments.len());
    out.push(segments[0].clone());
    let mut first = true;
    for seg in segments.into_iter().skip(1) {
        let mut text = seg.text;
        if !seg.removed && (text.starts_with('?') || text.starts_with('&')) {
            let prefix = if first { '?' } else { '&' };
            text = format!("{prefix}{}", &text[1..]);
            first = false;
        }
        out.push(Seg { text, removed: seg.removed });
    }
    out
}

pub fn platform_of(url: &str) -> Option<&'static str> {
    let parsed = parse_http_url(url.trim())?;
    resolve_host(&strip_host(&parsed.host)).map(|m| m.id)
}

pub fn clean_url(raw: &str) -> Option<CleanResult> {
    clean_url_depth(raw, 0)
}

fn clean_url_depth(raw: &str, depth: u8) -> Option<CleanResult> {
    let parts = parse_http_url(raw)?;

    if depth < 3 {
        if let Some((target, wrapper)) = unwrap_redirect(&parts) {
            if let Some(inner) = clean_url_depth(&target, depth + 1) {
                return Some(CleanResult {
                    original: raw.to_string(),
                    clean: inner.clean.clone(),
                    kind: inner.kind,
                    platform: inner.platform,
                    changed: true,
                    segments: vec![
                        Seg { text: raw.to_string(), removed: true },
                        Seg { text: inner.clean, removed: false },
                    ],
                    removed_count: inner.removed_count + 1,
                    unwrapped_from: Some(wrapper),
                });
            }
        }
    }

    let host = strip_host(&parts.host);
    let hit = resolve_host(&host);
    let (head, pairs, frag, had_question) = split_original(raw);

    let untouched = |kind: &'static str| CleanResult {
        original: raw.to_string(),
        clean: raw.to_string(),
        kind,
        platform: hit.map(|h| h.id),
        changed: false,
        segments: vec![Seg { text: raw.to_string(), removed: false }],
        removed_count: 0,
        unwrapped_from: None,
    };

    if let Some(h) = hit {
        if h.is_short {
            return Some(untouched("short"));
        }
    }

    let platform_id = hit.map(|h| h.id);
    let p_path = if parts.path.is_empty() { "/" } else { parts.path.as_str() };
    let is_content = platform_id.is_some_and(|pid| is_platform_content(pid, p_path));

    let should_remove = |key: &str| -> bool {
        let k = key.to_ascii_lowercase();
        if is_content {
            return !platform_id.is_some_and(|pid| is_platform_keep(pid, &k));
        }
        if is_global_tracking(&k) {
            return true;
        }
        platform_id.is_some_and(|pid| is_platform_tracking(pid, &k))
    };

    let mut kept: Vec<&str> = Vec::new();
    let mut segments: Vec<Seg> = vec![Seg { text: head.to_string(), removed: false }];
    let mut removed = 0usize;

    for (i, pair) in pairs.iter().enumerate() {
        let raw_key = pair.split('=').next().unwrap_or("");
        let dec_key = percent_decode(raw_key, false);
        let rem = should_remove(&dec_key);
        if rem {
            removed += 1;
        } else {
            kept.push(pair);
        }
        let sep = if i == 0 { '?' } else { '&' };
        segments.push(Seg { text: format!("{sep}{pair}"), removed: rem });
    }

    let Some(pid) = platform_id else {
        if had_question && pairs.is_empty() {
            segments.push(Seg { text: "?".into(), removed: false });
        }
        if !frag.is_empty() {
            segments.push(Seg { text: frag.into(), removed: false });
        }
        if removed == 0 {
            return Some(untouched("other"));
        }
        let query_part = if kept.is_empty() { String::new() } else { format!("?{}", kept.join("&")) };
        let clean = format!("{head}{query_part}{frag}");
        return Some(CleanResult {
            original: raw.to_string(),
            clean,
            kind: "other",
            platform: None,
            changed: true,
            segments: rebuild_segments(segments),
            removed_count: removed,
            unwrapped_from: None,
        });
    };

    if had_question && pairs.is_empty() {
        segments.push(Seg { text: "?".into(), removed: true });
    }
    if !frag.is_empty() {
        segments.push(Seg { text: frag.into(), removed: true });
        removed += 1;
    }
    let segments = rebuild_segments(segments);

    let mut path = parts.path.as_str();
    if pid == "x" {
        path = path.trim_end_matches('/');
    }
    let query_part = if kept.is_empty() { String::new() } else { format!("?{}", kept.join("&")) };
    let clean_candidate = format!("https://{}{path}{query_part}", out_host(pid, &host));
    let changed = segments.iter().any(|s| s.removed);
    Some(CleanResult {
        original: raw.to_string(),
        clean: if changed { clean_candidate } else { raw.to_string() },
        kind: "link",
        platform: Some(pid),
        changed,
        segments,
        removed_count: removed,
        unwrapped_from: None,
    })
}

fn is_url_stop(c: char) -> bool {
    c.is_whitespace()
        || matches!(c, '<' | '>' | '"' | '\'' | '`' | '،' | '؛' | '؟')
        || ('\u{0600}'..='\u{06FF}').contains(&c)
}

fn is_trailing_punct(c: char) -> bool {
    matches!(
        c,
        ')' | ']' | '}' | '>' | '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' | '،' | '؛' | '؟' | '…'
    )
}

fn trim_trailing_punct(s: &str) -> &str {
    s.trim_end_matches(is_trailing_punct)
}

/// Linear O(N) finder for all schemed and known-platform bare links inside free text.
pub fn find_links(text: &str) -> Vec<(usize, String)> {
    let mut found: Vec<(usize, String)> = Vec::new();
    let mut covered: Vec<(usize, usize)> = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;

    // 1. Scan http:// and https:// linearly
    while i + 7 < bytes.len() {
        let is_http = bytes[i..].len() >= 7 && bytes[i..i + 7].eq_ignore_ascii_case(b"http://");
        let is_https = bytes[i..].len() >= 8 && bytes[i..i + 8].eq_ignore_ascii_case(b"https://");
        if is_http || is_https {
            let start = i;
            let scheme_len = if is_https { 8 } else { 7 };
            let mut end = start + scheme_len;
            while end < bytes.len() {
                // Split glued URLs like "...?s=20,https://..."
                if end > start + scheme_len
                    && ((bytes[end..].len() >= 7 && bytes[end..end + 7].eq_ignore_ascii_case(b"http://"))
                        || (bytes[end..].len() >= 8 && bytes[end..end + 8].eq_ignore_ascii_case(b"https://")))
                {
                    break;
                }
                let ch = text[end..].chars().next().unwrap();
                if is_url_stop(ch) {
                    break;
                }
                end += ch.len_utf8();
            }
            let raw = trim_trailing_punct(&text[start..end]);
            if !raw.is_empty() && raw.len() <= MAX_URL_LEN {
                found.push((start, raw.to_string()));
                covered.push((start, end));
            }
            i = end;
        } else {
            let ch = text[i..].chars().next().unwrap();
            i += ch.len_utf8();
        }
    }

    // 2. Scan bare tokens (e.g. "x.com/u/status/9?s=20", "youtu.be/abc?si=1")
    let mut tok_start: Option<usize> = None;
    for (idx, ch) in text.char_indices().chain(std::iter::once((text.len(), ' '))) {
        let sep = ch.is_whitespace() || matches!(ch, '،' | '؛');
        if sep {
            if let Some(s) = tok_start.take() {
                let is_cov = covered.iter().any(|&(a, b)| s >= a && s < b);
                if !is_cov {
                    let slice = &text[s..idx];
                    if slice.len() <= MAX_URL_LEN && slice.contains('.') {
                        let trimmed_lead = slice.trim_start_matches(['(', '[', '{', '<', '\'', '"', '`']);
                        let lead_offset = slice.len() - trimmed_lead.len();
                        let candidate = trim_trailing_punct(trimmed_lead);
                        let host_end = candidate.find(['/', '?', '#']).unwrap_or(candidate.len());
                        let host_part = &candidate[..host_end];
                        if host_part.contains('.')
                            && host_part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
                            && resolve_host(&strip_host(host_part)).is_some()
                        {
                            found.push((s + lead_offset, candidate.to_string()));
                        }
                    }
                }
            }
        } else if tok_start.is_none() {
            tok_start = Some(idx);
        }
    }

    found.sort_by_key(|(pos, _)| *pos);
    found
}

pub fn same_site(a: &str, b: &str) -> bool {
    let pa = platform_of(a);
    let pb = platform_of(b);
    if pa.is_some() || pb.is_some() {
        return pa == pb;
    }
    match (parse_http_url(a.trim()), parse_http_url(b.trim())) {
        (Some(ua), Some(ub)) => strip_host(&ua.host) == strip_host(&ub.host),
        _ => false,
    }
}

pub fn clean_single_link(text: &str) -> Option<CleanResult> {
    let stripped = text.trim();
    if stripped.is_empty() || stripped.len() > MAX_URL_LEN || stripped.chars().any(char::is_whitespace) {
        return None;
    }
    let links = find_links(stripped);
    if links.len() != 1 || links[0].1 != stripped {
        return None;
    }
    clean_url(stripped)
}

pub fn extract_links(text: &str) -> Vec<CleanResult> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut items = Vec::new();
    for (_pos, raw) in find_links(text) {
        if let Some(res) = clean_url(&raw) {
            if seen.insert(res.clean.clone()) {
                items.push(res);
            }
        }
    }
    items
}

pub fn clean_links_in_text(text: &str) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut changed = 0usize;
    for (pos, raw) in find_links(text) {
        if pos < last {
            continue;
        }
        out.push_str(&text[last..pos]);
        if let Some(res) = clean_url(&raw) {
            if res.changed {
                out.push_str(&res.clean);
                changed += 1;
            } else {
                out.push_str(&raw);
            }
        } else {
            out.push_str(&raw);
        }
        last = pos + raw.len();
    }
    out.push_str(&text[last..]);
    (out, changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_all_platform_rules_parity_with_python() {
        let cases = [
            ("https://x.com/user/status/123456789?a=xxxx&s=20", "https://x.com/user/status/123456789"),
            ("https://twitter.com/user/status/1?s=46&t=abc", "https://x.com/user/status/1"),
            ("https://mobile.twitter.com/user/?s=20", "https://x.com/user"),
            ("https://x.com/search?q=clipdeck&src=typed_query", "https://x.com/search?q=clipdeck"),
            ("https://youtu.be/dQw4w9WgXcQ?si=AbCd&t=42", "https://youtu.be/dQw4w9WgXcQ?t=42"),
            ("https://m.youtube.com/watch?v=abc&list=PL1&si=zz&feature=share", "https://www.youtube.com/watch?v=abc&list=PL1"),
            ("https://www.instagram.com/reel/C9xYz/?igsh=MTIz&img_index=2", "https://www.instagram.com/reel/C9xYz/?img_index=2"),
            ("https://instagram.com/p/AbC123/?utm_source=ig_web_copy_link", "https://www.instagram.com/p/AbC123/"),
            ("https://www.tiktok.com/@user/video/7300000000000000000?is_from_webapp=1&sender_device=pc", "https://www.tiktok.com/@user/video/7300000000000000000"),
            ("https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC?si=abc123", "https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC"),
            ("https://ar.linkedin.com/in/someone?trk=public_profile", "https://www.linkedin.com/in/someone"),
            ("https://www.facebook.com/page/posts/123?__cft__[0]=AZX&__tn__=%2CO%2CP-R", "https://www.facebook.com/page/posts/123"),
            ("https://www.reddit.com/r/linux/comments/abc/title/?share_id=xyz&utm_medium=android_app", "https://www.reddit.com/r/linux/comments/abc/title/"),
        ];
        for (raw, expected) in cases {
            let res = clean_url(raw).expect(raw);
            assert!(res.changed, "expected changed for {raw}");
            assert_eq!(res.clean, expected, "mismatch for {raw}");
        }
    }

    #[test]
    fn test_generic_shorteners_redirects_and_segments() {
        let g = clean_url("http://example.org:8080/a/b?id=7&utm_source=news&fbclid=XYZ#section-2").unwrap();
        assert_eq!(g.clean, "http://example.org:8080/a/b?id=7#section-2");
        assert_eq!(g.removed_count, 2);

        let sh = clean_url("https://t.co/AbCdEf?ssr=true").unwrap();
        assert_eq!(sh.kind, "short");
        assert!(!sh.changed);
        assert_eq!(sh.platform, Some("x"));

        let red = clean_url("https://www.google.com/url?sa=t&url=https%3A%2F%2Fyoutu.be%2Fabc%3Fsi%3Dzz&ved=2a").unwrap();
        assert_eq!(red.clean, "https://youtu.be/abc");
        assert_eq!(red.unwrapped_from.as_deref(), Some("google.com"));

        let bad = clean_url("https://www.google.com/url?q=javascript:alert(1)").unwrap();
        assert!(!bad.clean.split('?').next().unwrap().contains("javascript"));

        let segs = clean_url("https://youtu.be/abc?si=zz&t=42").unwrap();
        let pairs: Vec<(&str, bool)> = segs.segments.iter().map(|s| (s.text.as_str(), s.removed)).collect();
        assert_eq!(pairs, vec![("https://youtu.be/abc", false), ("?si=zz", true), ("?t=42", false)]);
    }

    #[test]
    fn test_arabic_free_text_and_single_link() {
        assert_eq!(clean_single_link("  https://youtu.be/abc?si=1  \n").unwrap().clean, "https://youtu.be/abc");
        assert!(clean_single_link("watch https://youtu.be/abc?si=1").is_none());
        assert_eq!(clean_single_link("youtu.be/abc?si=1").unwrap().clean, "https://youtu.be/abc");

        let text = "شاهد هذا: https://youtu.be/abc?si=1، وهذا x.com/u/status/9?s=20 (رائع)";
        let (cleaned, n) = clean_links_in_text(text);
        assert_eq!(n, 2);
        assert_eq!(cleaned, "شاهد هذا: https://youtu.be/abc، وهذا https://x.com/u/status/9 (رائع)");
        assert!(same_site("https://www.youtube.com/watch?v=abc", "https://youtu.be/abc"));
        assert!(!same_site("not a link", "https://example.com"));
    }
}
