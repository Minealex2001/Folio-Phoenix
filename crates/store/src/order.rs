//! Fractional-index order keys (base-62 strings).
//!
//! A key is a string over `0-9A-Za-z` (ASCII order == digit order) read as the
//! base-62 fraction `0.d1d2d3...`. Keys never end in `'0'`, so between any two
//! distinct keys `a < b` there is always another key. SQLite compares TEXT with
//! BINARY collation (memcmp), so `ORDER BY ord` is the intended order. Every key
//! ever written by an older build is still valid; nothing was re-encoded.
//!
//! # Generation scheme
//!
//! Plain midpoints (the well known Figma / rocicorp algorithm) make a key grow
//! by about one bit per insert when you keep inserting at the same spot. That is
//! exactly what typing does ("insert after the block I just created"), so the
//! generator recognises runs and switches to *counters*:
//!
//! * **Ascending run** (append, or "after the previous insert"): the new key is
//!   `a` + an ascending tail `[head 1-9][head-many letters a-z]`; the next one
//!   increments the letters like an odometer, and when they overflow the head
//!   digit (the length class) goes up by one. A class-`c` tail holds `26^c`
//!   values, so `n` inserts need a tail of only `log26(n)` letters.
//! * **Descending run** (prepend, or "before the previous insert"): the mirror
//!   image, anchored just below the upper neighbour (`pred(b)` + a descending
//!   tail `[head I..A][letters]` whose value counts *down*).
//! * Anything else: the midpoint of the two neighbours.
//!
//! Tails are recognised again from the key alone (the letters run, then a head
//! character whose value equals the run length), so a run survives restarts.
//! Misrecognition can only cost quality, never correctness: every candidate is
//! checked against `a < key < b` and falls back to the midpoint.
//!
//! Guarantees: appending `n` blocks one after another (or prepending, or
//! inserting after/before the previous insert) grows a key by at most
//! `1 + ceil(log26(n))` characters, whatever `n` is. Random inserts add at most
//! one character per midpoint. When a key would still exceed [`MAX_KEY_LEN`],
//! the store re-keys a small window around the hot spot (see
//! [`spread_between`]).

use anyhow::{Result, bail};

const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// A key longer than this makes the store re-key a window of its neighbourhood.
/// Stored keys never exceed it (see `Store::insert_block_between`).
pub const MAX_KEY_LEN: usize = 48;

/// Keys up to this long are considered "short": a local rebalance extends its
/// window outwards until it meets a short key, and re-spreads everything in
/// between from there.
pub const SHORT_KEY_LEN: usize = 16;

fn idx(c: u8) -> usize {
    match c {
        b'0'..=b'9' => (c - b'0') as usize,
        b'A'..=b'Z' => (c - b'A') as usize + 10,
        b'a'..=b'z' => (c - b'a') as usize + 36,
        _ => panic!("invalid order key digit"),
    }
}

/// Is `k` a well-formed order key (non-empty, alphanumeric, no trailing `'0'`)?
pub fn is_valid_key(k: &str) -> bool {
    !k.is_empty() && !k.ends_with('0') && k.bytes().all(|c| c.is_ascii_alphanumeric())
}

/// Deterministic pseudo-random source (SplitMix64) for key jitter.
#[derive(Debug, Clone)]
pub struct Jitter(u64);

impl Jitter {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

/// What the caller knows about the access pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    /// No information: split the gap in the middle.
    None,
    /// The lower neighbour was the previous insert: keep counting upwards.
    Ascending,
    /// The upper neighbour was the previous insert: keep counting downwards.
    Descending,
}

fn midpoint(a: &[u8], b: Option<&[u8]>, jit: &mut Option<&mut Jitter>) -> Vec<u8> {
    if let Some(b) = b {
        // common prefix, treating `a` as padded with zeros
        let mut n = 0;
        while n < b.len() && a.get(n).copied().unwrap_or(b'0') == b[n] {
            n += 1;
        }
        if n > 0 {
            let mut out = b[..n].to_vec();
            let a_rest: &[u8] = if a.len() > n { &a[n..] } else { &[] };
            out.extend(midpoint(a_rest, Some(&b[n..]), jit));
            return out;
        }
    }
    let da = a.first().map(|&c| idx(c)).unwrap_or(0);
    let db = b.map(|b| idx(b[0])).unwrap_or(62);
    if db - da > 1 {
        let d = match jit.as_deref_mut() {
            Some(j) => {
                // anywhere in the middle half of the free digits
                let (lo, hi) = (da + 1, db - 1);
                let q = (hi - lo) / 4;
                let (l, h) = (lo + q, hi - q);
                l + j.below((h - l + 1) as u64) as usize
            }
            None => (da + db + 1) / 2,
        };
        vec![DIGITS[d]]
    } else if let Some(b) = b.filter(|b| b.len() > 1) {
        vec![b[0]]
    } else {
        let mut out = vec![DIGITS[da]];
        let a_rest: &[u8] = if a.len() > 1 { &a[1..] } else { &[] };
        out.extend(midpoint(a_rest, None, jit));
        out
    }
}

// ------------------------------------------------------------------- tails

const MAX_CLASS: usize = 9;
const ASC_FIRST: u8 = b'1'; // class c has head ASC_FIRST + c - 1
const DESC_HEADS: &[u8; MAX_CLASS] = b"IHGFEDCBA"; // class c has head DESC_HEADS[c - 1]

fn pow26(c: usize) -> u64 {
    26u64.pow(c as u32)
}

fn payload(v: u64, c: usize) -> impl Iterator<Item = u8> {
    (0..c).rev().map(move |i| b'a' + ((v / pow26(i)) % 26) as u8)
}

/// Split a key into (prefix length, class, value) if it ends in a tail of the given direction.
fn parse_tail(key: &[u8], asc: bool) -> Option<(usize, usize, u64)> {
    let k = key.iter().rev().take_while(|c| c.is_ascii_lowercase()).count();
    if k == 0 || k > MAX_CLASS || key.len() < k + 1 {
        return None;
    }
    let head = key[key.len() - k - 1];
    let want = if asc { ASC_FIRST + k as u8 - 1 } else { DESC_HEADS[k - 1] };
    if head != want {
        return None;
    }
    let v = key[key.len() - k..].iter().fold(0u64, |v, &c| v * 26 + (c - b'a') as u64);
    Some((key.len() - k - 1, k, v))
}

fn tail(head: u8, c: usize, v: u64) -> Vec<u8> {
    std::iter::once(head).chain(payload(v, c)).collect()
}

/// The digit before `d` (callers guarantee `d != '0'`).
fn dec_digit(d: u8) -> u8 {
    DIGITS[idx(d) - 1]
}

/// Smallest-step successor of `a` in an ascending run.
fn asc_next(a: &[u8], jit: &mut Option<&mut Jitter>) -> Vec<u8> {
    if let Some((p, c, v)) = parse_tail(a, true) {
        let mut out = a[..p].to_vec();
        if v + 1 < pow26(c) {
            out.extend(tail(ASC_FIRST + c as u8 - 1, c, v + 1));
            return out;
        }
        if c < MAX_CLASS {
            out.extend(tail(ASC_FIRST + c as u8, c + 1, 0));
            return out;
        }
    }
    let start = jit.as_deref_mut().map_or(0, |j| j.below(13));
    let mut out = a.to_vec();
    out.extend(tail(ASC_FIRST, 1, start));
    out
}

/// A key just below `b` that starts a descending run.
fn desc_start(b: &[u8], jit: &mut Option<&mut Jitter>) -> Vec<u8> {
    let mut out = b[..b.len() - 1].to_vec();
    out.push(dec_digit(b[b.len() - 1]));
    let v = 25 - jit.as_deref_mut().map_or(0, |j| j.below(13));
    out.extend(tail(DESC_HEADS[0], 1, v));
    out
}

/// Predecessor of `b` in a descending run.
fn desc_next(b: &[u8], jit: &mut Option<&mut Jitter>) -> Vec<u8> {
    if let Some((p, c, v)) = parse_tail(b, false) {
        let mut out = b[..p].to_vec();
        if v > 0 {
            out.extend(tail(DESC_HEADS[c - 1], c, v - 1));
            return out;
        }
        if c < MAX_CLASS {
            out.extend(tail(DESC_HEADS[c], c + 1, pow26(c + 1) - 1));
            return out;
        }
    }
    desc_start(b, jit)
}

fn fits(x: &[u8], a: Option<&str>, b: Option<&str>) -> bool {
    let Ok(x) = std::str::from_utf8(x) else { return false };
    is_valid_key(x) && a.is_none_or(|a| a < x) && b.is_none_or(|b| x < b)
}

/// A key strictly between `a` and `b` (`None` = open end). Appending
/// (`b = None`) and prepending (`a = None`) use counters, so repeated appends
/// grow the key logarithmically instead of by a character every few inserts.
pub fn key_between(a: Option<&str>, b: Option<&str>) -> Result<String> {
    key_between_with(a, b, Run::None, None)
}

/// Like [`key_between`], with knowledge of the access pattern (`run`) and
/// optional deterministic jitter.
pub fn key_between_with(a: Option<&str>, b: Option<&str>, run: Run, mut jit: Option<&mut Jitter>) -> Result<String> {
    if let (Some(a), Some(b)) = (a, b) {
        if a >= b {
            bail!("order keys out of order: {a:?} >= {b:?}");
        }
    }
    for k in [a, b].into_iter().flatten() {
        if !is_valid_key(k) {
            bail!("invalid order key {k:?}");
        }
    }
    let run = match (a, b) {
        (Some(_), None) => Run::Ascending,
        (None, Some(_)) => Run::Descending,
        (None, None) => Run::None,
        _ => run,
    };
    let cand = match run {
        Run::Ascending => Some(asc_next(a.expect("ascending run has a lower key").as_bytes(), &mut jit)),
        Run::Descending => Some(desc_next(b.expect("descending run has an upper key").as_bytes(), &mut jit)),
        Run::None => None,
    };
    if let Some(c) = cand.filter(|c| fits(c, a, b)) {
        return Ok(String::from_utf8(c).expect("ascii"));
    }
    let m = midpoint(a.unwrap_or("").as_bytes(), b.map(str::as_bytes), &mut jit);
    debug_assert!(fits(&m, a, b));
    Ok(String::from_utf8(m).expect("ascii"))
}

// ------------------------------------------------------------------ spread

fn encode(mut v: u64, width: u32) -> String {
    let mut buf = vec![b'0'; width as usize];
    for i in (0..width as usize).rev() {
        buf[i] = DIGITS[(v % 62) as usize];
        v /= 62;
    }
    String::from_utf8(buf).expect("ascii")
}

/// `n` evenly spaced, increasing keys of equal width with at least 4096 free
/// slots between neighbours (so ~12 bits of room before a key must grow).
pub fn spread(n: usize) -> Vec<String> {
    if n == 0 {
        return Vec::new();
    }
    let mut w = 2u32;
    while 62u64.pow(w) < (n as u64 + 1) * 4096 {
        w += 1;
    }
    let step = 62u64.pow(w) / (n as u64 + 1);
    (1..=n as u64)
        .map(|i| {
            let mut v = i * step;
            if v % 62 == 0 {
                v += 1; // never end in '0'
            }
            encode(v, w)
        })
        .collect()
}

/// Minimum spacing (in units of the last digit) `spread_between` leaves.
const SPREAD_SLACK: u64 = 256;

fn pad(s: &[u8], w: usize) -> Vec<u8> {
    let mut v: Vec<u8> = s.iter().map(|&c| idx(c) as u8).collect();
    v.resize(w, 0);
    v
}

fn big_sub(b: &[u8], a: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; b.len()];
    let mut borrow = 0i16;
    for i in (0..b.len()).rev() {
        let mut d = b[i] as i16 - a[i] as i16 - borrow;
        borrow = i16::from(d < 0);
        if d < 0 {
            d += 62;
        }
        out[i] = d as u8;
    }
    out
}

fn big_div_small(x: &[u8], d: u64) -> Vec<u8> {
    let mut out = vec![0u8; x.len()];
    let mut rem = 0u64;
    for (i, &digit) in x.iter().enumerate() {
        let cur = rem * 62 + digit as u64;
        out[i] = (cur / d) as u8;
        rem = cur % d;
    }
    out
}

fn big_add(x: &mut [u8], y: &[u8]) {
    let mut carry = 0u8;
    for i in (0..x.len()).rev() {
        let s = x[i] + y[i] + carry;
        carry = u8::from(s >= 62);
        x[i] = if s >= 62 { s - 62 } else { s };
    }
    debug_assert_eq!(carry, 0);
}

fn big_ge_small(x: &[u8], k: u64) -> bool {
    let mut v = 0u64;
    for &d in x {
        v = v.saturating_mul(62).saturating_add(d as u64);
        if v >= k {
            return true;
        }
    }
    false
}

/// `n` increasing keys strictly between `a` and `b` (`None` = open end), evenly
/// spaced with room for at least ~4000 more keys between neighbours. The keys
/// are as short as that allows. Used to re-key a window of a page.
pub fn spread_between(a: Option<&str>, b: Option<&str>, n: usize) -> Result<Vec<String>> {
    if n == 0 {
        return Ok(Vec::new());
    }
    if let (Some(a), Some(b)) = (a, b) {
        if a >= b {
            bail!("order keys out of order: {a:?} >= {b:?}");
        }
    }
    for k in [a, b].into_iter().flatten() {
        if !is_valid_key(k) {
            bail!("invalid order key {k:?}");
        }
    }
    let (ab, bb) = (a.unwrap_or("").as_bytes(), b.map(str::as_bytes));
    // strip the common prefix (a padded with zeros)
    let mut np = 0;
    if let Some(bb) = bb {
        while np < bb.len() && ab.get(np).copied().unwrap_or(b'0') == bb[np] {
            np += 1;
        }
    }
    let prefix: Vec<u8> = bb.map_or(Vec::new(), |bb| bb[..np].to_vec());
    let a_rest: &[u8] = if ab.len() > np { &ab[np..] } else { &[] };
    let b_rest: Option<&[u8]> = bb.map(|bb| &bb[np..]);
    let mut d = a_rest.len().max(b_rest.map_or(1, <[u8]>::len)).max(1);
    loop {
        // one extra leading digit holds the integer part (so that 1.0 is representable)
        let w = d + 1;
        let mut lo = vec![0u8];
        lo.extend(pad(a_rest, d));
        let hi = match b_rest {
            Some(r) => {
                let mut v = vec![0u8];
                v.extend(pad(r, d));
                v
            }
            None => {
                let mut v = vec![0u8; w];
                v[0] = 1;
                v
            }
        };
        let diff = big_sub(&hi, &lo);
        let step = big_div_small(&diff, n as u64 + 1);
        if big_ge_small(&step, SPREAD_SLACK) {
            let mut cur = lo;
            let mut out = Vec::with_capacity(n);
            for _ in 0..n {
                big_add(&mut cur, &step);
                let mut digits: Vec<u8> = cur[1..].iter().map(|&x| DIGITS[x as usize]).collect();
                while digits.last() == Some(&b'0') {
                    digits.pop();
                }
                let mut key = prefix.clone();
                key.extend(digits);
                out.push(String::from_utf8(key).expect("ascii"));
            }
            return Ok(out);
        }
        d += 1;
        if d > 4096 {
            bail!("cannot spread keys between {a:?} and {b:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rng(seed: &mut u64) -> usize {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*seed >> 33) as usize
    }

    #[test]
    fn between_is_strictly_between() {
        let mut seed = 12345u64;
        let mut keys: Vec<String> = Vec::new();
        for _ in 0..2000 {
            let pos = if keys.is_empty() { 0 } else { rng(&mut seed) % (keys.len() + 1) };
            let lo = if pos == 0 { None } else { Some(keys[pos - 1].clone()) };
            let hi = keys.get(pos).cloned();
            let k = key_between(lo.as_deref(), hi.as_deref()).unwrap();
            assert!(!k.ends_with('0'));
            if let Some(l) = &lo {
                assert!(l.as_str() < k.as_str());
            }
            if let Some(h) = &hi {
                assert!(k.as_str() < h.as_str());
            }
            keys.insert(pos, k);
        }
        assert!(keys.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn spread_is_sorted_and_valid() {
        for n in [1, 2, 40, 8101, 200_000] {
            let k = spread(n);
            assert_eq!(k.len(), n);
            assert!(k.windows(2).all(|w| w[0] < w[1]));
            assert!(k.iter().all(|s| !s.ends_with('0')));
        }
        let k = spread(40);
        let mid = key_between(Some(&k[3]), Some(&k[4])).unwrap();
        assert!(k[3] < mid && mid < k[4]);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(key_between(Some("b"), Some("a")).is_err());
        assert!(key_between(Some("a0"), None).is_err());
        assert!(spread_between(Some("b"), Some("a"), 3).is_err());
    }

    #[test]
    fn append_and_prepend_grow_logarithmically() {
        for start in ["V", "0k3x", "zzzz", "1", "Az"] {
            let mut last = start.to_string();
            for _ in 0..100_000 {
                let k = key_between(Some(&last), None).unwrap();
                assert!(k > last);
                last = k;
            }
            assert!(last.len() <= start.len() + 1 + 4, "append from {start}: {}", last.len());

            let mut first = start.to_string();
            for _ in 0..100_000 {
                let k = key_between(None, Some(&first)).unwrap();
                assert!(k < first && is_valid_key(&k));
                first = k;
            }
            assert!(first.len() <= start.len() + 1 + 4, "prepend before {start}: {}", first.len());
        }
    }

    #[test]
    fn runs_inside_a_gap_stay_short() {
        // ascending: always after the previous insert, upper neighbour fixed
        let hi = "k".to_string();
        let mut last = "V".to_string();
        for _ in 0..50_000 {
            let k = key_between_with(Some(&last), Some(&hi), Run::Ascending, None).unwrap();
            assert!(last < k && k < hi);
            last = k;
        }
        assert!(last.len() <= 1 + 1 + 4, "{last}");
        // descending: lower neighbour fixed, always before the previous insert
        let lo = "V".to_string();
        let mut first = "k".to_string();
        for _ in 0..50_000 {
            let k = key_between_with(Some(&lo), Some(&first), Run::Descending, None).unwrap();
            assert!(lo < k && k < first);
            first = k;
        }
        assert!(first.len() <= 1 + 1 + 4, "{first}");
    }

    #[test]
    fn jitter_is_deterministic_and_valid() {
        let run = |seed| {
            let mut j = Jitter::new(seed);
            let mut keys: Vec<String> = Vec::new();
            let mut s = 5u64;
            for _ in 0..500 {
                let pos = if keys.is_empty() { 0 } else { rng(&mut s) % (keys.len() + 1) };
                let lo = (pos > 0).then(|| keys[pos - 1].clone());
                let hi = keys.get(pos).cloned();
                let run = if pos % 3 == 0 { Run::Ascending } else { Run::None };
                let k = key_between_with(lo.as_deref(), hi.as_deref(), run, Some(&mut j)).unwrap();
                keys.insert(pos, k);
            }
            assert!(keys.windows(2).all(|w| w[0] < w[1]));
            keys
        };
        assert_eq!(run(1), run(1));
        assert_ne!(run(1), run(2));
    }

    #[test]
    fn spread_between_is_sorted_and_inside() {
        let cases: &[(Option<&str>, Option<&str>)] = &[
            (None, None),
            (Some("k"), None),
            (None, Some("k")),
            (Some("k"), Some("l")),
            (Some("kzzzz"), Some("l")),
            (Some("abc"), Some("abd")),
            (Some("abcdefghijklmnopqrstuvwxyz1"), Some("abcdefghijklmnopqrstuvwxyz2")),
            (Some("A"), Some("A1")),
            (Some("zzzzzzzz"), None),
            (None, Some("1")),
        ];
        for &(a, b) in cases {
            for n in [1usize, 2, 7, 300] {
                let ks = spread_between(a, b, n).unwrap();
                assert_eq!(ks.len(), n);
                assert!(ks.iter().all(|k| is_valid_key(k)), "{a:?} {b:?} {n}");
                assert!(ks.windows(2).all(|w| w[0] < w[1]), "{a:?} {b:?} {n}");
                assert!(a.is_none_or(|a| a < ks[0].as_str()));
                assert!(b.is_none_or(|b| ks[n - 1].as_str() < b));
                // room left between neighbours
                for w in ks.windows(2) {
                    let m = key_between(Some(&w[0]), Some(&w[1])).unwrap();
                    assert!(w[0] < m && m < w[1]);
                }
            }
        }
        // random bounds taken from real midpoints
        let mut s = 77u64;
        let mut keys: Vec<String> = Vec::new();
        for _ in 0..400 {
            let pos = if keys.is_empty() { 0 } else { rng(&mut s) % (keys.len() + 1) };
            let lo = (pos > 0).then(|| keys[pos - 1].clone());
            let hi = keys.get(pos).cloned();
            let k = key_between(lo.as_deref(), hi.as_deref()).unwrap();
            keys.insert(pos, k);
        }
        for _ in 0..300 {
            let i = rng(&mut s) % keys.len();
            let j = i + 1 + rng(&mut s) % (keys.len() - i).min(20);
            let (a, b) = (Some(keys[i].as_str()), keys.get(j).map(String::as_str));
            let n = 1 + rng(&mut s) % 30;
            let ks = spread_between(a, b, n).unwrap();
            assert!(ks.windows(2).all(|w| w[0] < w[1]));
            assert!(a.is_none_or(|a| a < ks[0].as_str()) && b.is_none_or(|b| ks[n - 1].as_str() < b));
        }
    }
}
