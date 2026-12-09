//! Fractional-index order keys (base-62 "LexoRank-like" strings).
//!
//! A key is a string over `0-9A-Za-z` (ASCII order == digit order) read as the
//! base-62 fraction `0.d1d2d3...`. Keys never end in `'0'`, so between any two
//! distinct keys `a < b` there is always another key. SQLite compares TEXT with
//! BINARY collation (memcmp), so `ORDER BY ord` is the intended order.
//!
//! The midpoint algorithm is the well known fractional-indexing one
//! (Figma / rocicorp), minus the integer head.

use anyhow::{Result, bail};

const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// Keys longer than this make the store renumber the page (see `Store::rebalance_page`).
pub const MAX_KEY_LEN: usize = 48;

fn idx(c: u8) -> usize {
    match c {
        b'0'..=b'9' => (c - b'0') as usize,
        b'A'..=b'Z' => (c - b'A') as usize + 10,
        b'a'..=b'z' => (c - b'a') as usize + 36,
        _ => panic!("invalid order key digit"),
    }
}

fn midpoint(a: &[u8], b: Option<&[u8]>) -> Vec<u8> {
    if let Some(b) = b {
        // common prefix, treating `a` as padded with zeros
        let mut n = 0;
        while n < b.len() && a.get(n).copied().unwrap_or(b'0') == b[n] {
            n += 1;
        }
        if n > 0 {
            let mut out = b[..n].to_vec();
            let a_rest: &[u8] = if a.len() > n { &a[n..] } else { &[] };
            out.extend(midpoint(a_rest, Some(&b[n..])));
            return out;
        }
    }
    let da = a.first().map(|&c| idx(c)).unwrap_or(0);
    let db = b.map(|b| idx(b[0])).unwrap_or(62);
    if db - da > 1 {
        vec![DIGITS[(da + db + 1) / 2]]
    } else if let Some(b) = b.filter(|b| b.len() > 1) {
        vec![b[0]]
    } else {
        let mut out = vec![DIGITS[da]];
        let a_rest: &[u8] = if a.len() > 1 { &a[1..] } else { &[] };
        out.extend(midpoint(a_rest, None));
        out
    }
}

/// A key strictly between `a` and `b` (`None` = open end).
pub fn key_between(a: Option<&str>, b: Option<&str>) -> Result<String> {
    if let (Some(a), Some(b)) = (a, b) {
        if a >= b {
            bail!("order keys out of order: {a:?} >= {b:?}");
        }
    }
    for k in [a, b].into_iter().flatten() {
        if k.is_empty() || k.ends_with('0') || !k.bytes().all(|c| c.is_ascii_alphanumeric()) {
            bail!("invalid order key {k:?}");
        }
    }
    let m = midpoint(a.unwrap_or("").as_bytes(), b.map(str::as_bytes));
    Ok(String::from_utf8(m).expect("ascii"))
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn between_is_strictly_between() {
        let mut lo: Option<String> = None;
        let mut hi: Option<String> = None;
        let mut seed = 12345u64;
        let mut keys: Vec<String> = Vec::new();
        for _ in 0..2000 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let pos = if keys.is_empty() { 0 } else { (seed >> 33) as usize % (keys.len() + 1) };
            lo = if pos == 0 { None } else { Some(keys[pos - 1].clone()) };
            hi = keys.get(pos).cloned();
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
        let _ = (lo, hi);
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
    }
}
