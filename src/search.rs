//! L1-Cache 128-bit AVX2/SIMD Bit-Signature Search Engine + Arabic Orthographic Folding + Frecency.
//!
//! Mathematical design:
//! - Each item stores a 128-bit bigram Bloom signature (`[u64; 2]` = 16 bytes/item).
//! - For N = 2,000 items, the entire hot signature array is 31.25 KB -> fits 100% inside Intel L1d (32 KB)!
//! - Theoretical false-positive rate for a 7-bigram query (n ≈ 64 bigrams/item):
//!     p_fp = (1 - (1 - 1/128)^64)^7 ≈ 0.149% (28x tighter than 64-bit!)
//! - AVX2 vector loop (`_mm256_and_si256` + `_mm256_cmpeq_epi64`) tests 2 items (256 bits) per iteration.
//! - Arabic normalization folds `أ/إ/آ/ٱ -> ا`, `ة -> ه`, `ى -> ي` and strips tashkeel/tatweel in one pass.
//! - Ranking blends match tightness + exponential-decay frecency (`ln(1 + c) * 2^(-age_hours / 72)`).

use crate::storage::ClipItem;

const FRECENCY_HALF_LIFE_SECS: f64 = 72.0 * 3600.0;
const SIG_SAMPLE_BYTES: usize = 192;

/// Single-pass UTF-8 Arabic orthographic normalizer + ASCII lowercase folding.
pub fn normalize_search_text(src: &str) -> String {
    let mut out = String::with_capacity(src.len().min(1024));
    for ch in src.chars() {
        if ch.is_ascii() {
            out.push(ch.to_ascii_lowercase());
            continue;
        }
        let cp = ch as u32;
        // Strip Arabic diacritics (tashkeel: U+064B..=U+065F, U+0670) and tatweel (U+0640)
        if (0x064B..=0x065F).contains(&cp) || cp == 0x0670 || cp == 0x0640 {
            continue;
        }
        match ch {
            'أ' | 'إ' | 'آ' | 'ٱ' => out.push('ا'),
            'ة' => out.push('ه'),
            'ى' => out.push('ي'),
            _ => {
                for lc in ch.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    out
}

/// Compute 128-bit bigram Bloom signature `[lo, hi]` over normalized UTF-8 bytes.
#[inline]
pub fn compute_sig128(norm: &[u8]) -> [u64; 2] {
    if norm.is_empty() {
        return [0, 0];
    }
    if norm.len() == 1 {
        let b = ((norm[0] as u32).wrapping_mul(2654435761) >> 25) & 127;
        return if b < 64 { [1u64 << b, 0] } else { [0, 1u64 << (b - 64)] };
    }
    let mut lo = 0u64;
    let mut hi = 0u64;
    let limit = norm.len().min(SIG_SAMPLE_BYTES);
    for w in norm[..limit].windows(2) {
        let h = (w[0] as u32)
            .wrapping_mul(2654435761)
            ^ (w[1] as u32).wrapping_mul(2246822519);
        let bit = (h >> 25) & 127;
        if bit < 64 {
            lo |= 1u64 << bit;
        } else {
            hi |= 1u64 << (bit - 64);
        }
    }
    [lo, hi]
}

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub index: usize,
    pub score: f64,
}

/// Structure-of-Arrays (SoA) L1-cache-friendly hot search index.
pub struct HotSearchIndex {
    /// Contiguous `[lo, hi]` 128-bit signatures (16 bytes/item -> 31.25 KB for 2000 items!).
    sigs: Vec<[u64; 2]>,
    norm_heads: Vec<String>,
    subtypes: Vec<String>,
    kinds: Vec<String>,
    pinned: Vec<bool>,
    frecency: Vec<f64>,
}

impl HotSearchIndex {
    pub fn build(items: &[ClipItem], now: f64) -> Self {
        let n = items.len();
        let mut sigs = Vec::with_capacity(n + 2);
        let mut norm_heads = Vec::with_capacity(n);
        let mut subtypes = Vec::with_capacity(n);
        let mut kinds = Vec::with_capacity(n);
        let mut pinned = Vec::with_capacity(n);
        let mut frecency = Vec::with_capacity(n);

        for it in items {
            let source = it.text_content.as_deref().unwrap_or(&it.preview_text);
            let mut end = source.len().min(1024);
            while end > 0 && !source.is_char_boundary(end) {
                end -= 1;
            }
            let norm = normalize_search_text(&source[..end]);
            // If payload exceeds SIG_SAMPLE_BYTES, set full mask so long texts never false-negative.
            let mut sig = if norm.len() > SIG_SAMPLE_BYTES {
                [!0u64, !0u64]
            } else {
                compute_sig128(norm.as_bytes())
            };
            // Also mix subtype into signature so searching "code" or "url" passes filter immediately.
            let sub_sig = compute_sig128(it.subtype.as_bytes());
            sig[0] |= sub_sig[0];
            sig[1] |= sub_sig[1];

            let age_secs = (now - it.updated_at).max(0.0);
            let decay = (-age_secs / FRECENCY_HALF_LIFE_SECS).exp2();
            let frec = ((1.0 + (it.copy_count.max(1) as f64)).ln() * decay)
                + if it.pinned { 2.5 } else { 0.0 };

            sigs.push(sig);
            norm_heads.push(norm);
            subtypes.push(it.subtype.clone());
            kinds.push(it.kind.clone());
            pinned.push(it.pinned);
            frecency.push(frec);
        }

        Self {
            sigs,
            norm_heads,
            subtypes,
            kinds,
            pinned,
            frecency,
        }
    }

    pub fn len(&self) -> usize {
        self.sigs.len()
    }

    /// Filter and rank indices for `(query, kind_filter)` with zero debounce.
    /// When `query` is empty, preserves strict storage order (pinned first, newest first).
    pub fn query(&self, raw_query: &str, kind_filter: &str, excluded: &[i64], items: &[ClipItem]) -> Vec<usize> {
        let q_trimmed = raw_query.trim();
        let match_kind = |i: usize| -> bool {
            if !excluded.is_empty() && excluded.contains(&items[i].id) {
                return false;
            }
            match kind_filter {
                "pinned" => self.pinned[i],
                "text" => self.kinds[i] == "text",
                "image" => self.kinds[i] == "image",
                _ => true,
            }
        };

        if q_trimmed.is_empty() {
            return (0..self.len()).filter(|&i| match_kind(i)).collect();
        }

        let qnorm = normalize_search_text(q_trimmed);
        if qnorm.is_empty() {
            return (0..self.len()).filter(|&i| match_kind(i)).collect();
        }
        let qsig = compute_sig128(qnorm.as_bytes());
        let mut candidates = Vec::with_capacity(64);
        self.scan_signatures(qsig, &mut candidates);

        let mut hits: Vec<SearchHit> = Vec::with_capacity(candidates.len());
        for idx in candidates {
            if !match_kind(idx) {
                continue;
            }
            if let Some(m_score) = score_candidate(&self.norm_heads[idx], &self.subtypes[idx], &qnorm) {
                let total = m_score + self.frecency[idx] * 8.0;
                hits.push(SearchHit { index: idx, score: total });
            }
        }

        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.index.cmp(&b.index))
        });
        hits.into_iter().map(|h| h.index).collect()
    }

    #[inline]
    fn scan_signatures(&self, qsig: [u64; 2], out: &mut Vec<usize>) {
        #[cfg(target_arch = "x86_64")]
        {
            if is_x86_feature_detected!("avx2") {
                unsafe {
                    self.scan_signatures_avx2(qsig, out);
                }
                return;
            }
        }
        self.scan_signatures_scalar(qsig, out);
    }

    fn scan_signatures_scalar(&self, qsig: [u64; 2], out: &mut Vec<usize>) {
        let (ql, qh) = (qsig[0], qsig[1]);
        for (i, &[sl, sh]) in self.sigs.iter().enumerate() {
            if (sl & ql) == ql && (sh & qh) == qh {
                out.push(i);
            }
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn scan_signatures_avx2(&self, qsig: [u64; 2], out: &mut Vec<usize>) {
        use std::arch::x86_64::*;
        let n = self.sigs.len();
        // Pack [qlo, qhi, qlo, qhi] into a 256-bit register -> tests TWO 128-bit items per op!
        let vq = _mm256_setr_epi64x(qsig[0] as i64, qsig[1] as i64, qsig[0] as i64, qsig[1] as i64);
        let ptr = self.sigs.as_ptr() as *const __m256i;
        let pairs = n / 2;
        for p in 0..pairs {
            let vs = _mm256_loadu_si256(ptr.add(p));
            let eq = _mm256_cmpeq_epi64(_mm256_and_si256(vs, vq), vq);
            let mask = _mm256_movemask_pd(_mm256_castsi256_pd(eq));
            if (mask & 0b0011) == 0b0011 {
                out.push(p * 2);
            }
            if (mask & 0b1100) == 0b1100 {
                out.push(p * 2 + 1);
            }
        }
        if n % 2 == 1 {
            let last = n - 1;
            let [sl, sh] = self.sigs[last];
            if (sl & qsig[0]) == qsig[0] && (sh & qsig[1]) == qsig[1] {
                out.push(last);
            }
        }
    }
}

/// Score exact substring / word-boundary / subtype / fuzzy subsequence matches.
fn score_candidate(haystack: &str, subtype: &str, query: &str) -> Option<f64> {
    if subtype == query {
        return Some(75.0);
    }
    if let Some(pos) = haystack.find(query) {
        let mut score = 100.0;
        if pos == 0 {
            score += 30.0;
        } else {
            let prev = haystack.as_bytes()[pos - 1];
            if prev.is_ascii_whitespace() || matches!(prev, b'/' | b'.' | b'_' | b'-' | b':') {
                score += 18.0;
            }
        }
        // Prefer tighter/more concise matches
        score -= (pos.min(200) as f64) * 0.08;
        return Some(score);
    }
    // Multi-word AND match (e.g. "docker restart" matches "docker compose ... restart")
    if query.contains(' ') {
        let mut all_found = true;
        for tok in query.split_whitespace() {
            if !haystack.contains(tok) {
                all_found = false;
                break;
            }
        }
        if all_found {
            return Some(82.0);
        }
    }
    None
}

/// One-line UTF-8-safe snippet centered around the first match (preserves Arabic words cleanly).
pub fn search_snippet(text: &str, query: &str) -> String {
    let flat: String = text
        .chars()
        .take(2048)
        .filter(|&c| c != '\0')
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    let collapsed = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    let q = normalize_search_text(query.trim());
    if q.is_empty() {
        return collapsed;
    }
    let norm = normalize_search_text(&collapsed);
    let Some(byte_pos) = norm.find(&q) else {
        return collapsed;
    };
    let char_pos = norm[..byte_pos].chars().count();
    if char_pos <= 24 {
        return collapsed;
    }
    let start_char = char_pos.saturating_sub(24);
    let tail: String = collapsed.chars().skip(start_char).collect();
    format!("…{}", tail.trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::ClipStorage;

    #[test]
    fn test_arabic_orthographic_normalization_and_avx2_search() {
        assert_eq!(normalize_search_text("بِالْإِنْتَرْنِتّ"), "بالانترنت");
        assert_eq!(normalize_search_text("الحافظة"), normalize_search_text("الحافظه"));
        assert_eq!(normalize_search_text("مُصْطَفَى"), normalize_search_text("مصطفي"));

        let dir = std::env::temp_dir().join(format!("clipdeck-search-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let st = ClipStorage::open(dir.join("h.db"), dir.join("i"), dir.join("t")).unwrap();
        st.add_text("تنظيف الروابط تلقائياً بدون اتصال بالإنترنت", 100, Some(1000.0), None, 0).unwrap();
        st.add_text("مدير الحافظة الذكي والسريع", 100, Some(1001.0), None, 0).unwrap();
        st.add_text("docker compose up -d && systemctl restart", 100, Some(1002.0), None, 0).unwrap();

        let items = st.list_summaries(100).unwrap();
        let idx = HotSearchIndex::build(&items, 1010.0);

        // Arabic normalization: searching without hamza / with heh matches!
        assert_eq!(idx.query("انترنت", "all", &[], &items).len(), 1);
        assert_eq!(idx.query("الحافظه", "all", &[], &items).len(), 1);
        // Multi-word AND search
        assert_eq!(idx.query("docker restart", "all", &[], &items).len(), 1);
        // Zero false negatives on non-match
        assert_eq!(idx.query("zzzznotfound", "all", &[], &items).len(), 0);
        // Exact subtype search
        assert_eq!(idx.query("code", "all", &[], &items).len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
