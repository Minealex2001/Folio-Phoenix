//! Offset helpers on UTF-8 strings. All functions take and return byte
//! offsets, never panic on out-of-range or mid-character offsets, and return
//! grapheme-cluster boundaries where it matters for the user (cursor moves,
//! deletion, hit-testing).

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// Clamp to `0..=len` and round down to a char boundary.
pub fn clamp_char(text: &str, offset: usize) -> usize {
    let mut o = offset.min(text.len());
    while o > 0 && !text.is_char_boundary(o) {
        o -= 1;
    }
    o
}

/// Nearest grapheme-cluster boundary at or before `offset`.
pub fn snap_down(text: &str, offset: usize) -> usize {
    let o = clamp_char(text, offset);
    if o == 0 || o == text.len() {
        return o;
    }
    let mut best = 0;
    for (i, _) in text.grapheme_indices(true) {
        if i > o {
            break;
        }
        best = i;
    }
    best
}

/// Nearest grapheme boundary (ties go down).
pub fn snap_nearest(text: &str, offset: usize) -> usize {
    let lo = snap_down(text, offset);
    let o = clamp_char(text, offset);
    if lo == o {
        return lo;
    }
    let hi = next_grapheme(text, lo);
    if hi - o < o - lo { hi } else { lo }
}

/// Previous grapheme boundary strictly before `offset` (0 at the start).
pub fn prev_grapheme(text: &str, offset: usize) -> usize {
    let o = clamp_char(text, offset);
    text.grapheme_indices(true)
        .rev()
        .find_map(|(i, _)| (i < o).then_some(i))
        .unwrap_or(0)
}

/// Next grapheme boundary strictly after `offset` (`len` at the end).
pub fn next_grapheme(text: &str, offset: usize) -> usize {
    let o = clamp_char(text, offset);
    text.grapheme_indices(true)
        .find_map(|(i, _)| (i > o).then_some(i))
        .unwrap_or(text.len())
}

/// Range of the word (or run of spaces/punctuation) under `offset`.
pub fn word_range(text: &str, offset: usize) -> Range<usize> {
    if text.is_empty() {
        return 0..0;
    }
    let o = clamp_char(text, offset);
    let mut last = 0..0;
    for (i, w) in text.split_word_bound_indices() {
        let range = i..i + w.len();
        // A boundary between two segments belongs to the one that starts there,
        // except at the very end of the text.
        if o < range.end || range.end == text.len() && o == text.len() {
            if o >= range.start {
                return range;
            }
        }
        last = range;
    }
    last
}

/// Start of the previous word, for Ctrl+Left.
pub fn word_left(text: &str, offset: usize) -> usize {
    let o = clamp_char(text, offset);
    let mut best = 0;
    for (i, w) in text.split_word_bound_indices() {
        if i >= o {
            break;
        }
        if w.chars().any(char::is_alphanumeric) {
            best = i;
        }
    }
    best
}

/// End of the next word, for Ctrl+Right.
pub fn word_right(text: &str, offset: usize) -> usize {
    let o = clamp_char(text, offset);
    for (i, w) in text.split_word_bound_indices() {
        let end = i + w.len();
        if end > o && w.chars().any(char::is_alphanumeric) {
            return end;
        }
    }
    text.len()
}

/// Start of the hard line (after the previous `\n`) containing `offset`.
pub fn line_start(text: &str, offset: usize) -> usize {
    let o = clamp_char(text, offset);
    text[..o].rfind('\n').map(|i| i + 1).unwrap_or(0)
}

/// End of the hard line containing `offset` (before the next `\n`).
pub fn line_end(text: &str, offset: usize) -> usize {
    let o = clamp_char(text, offset);
    text[o..].find('\n').map(|i| o + i).unwrap_or(text.len())
}

pub fn offset_to_utf16(text: &str, offset: usize) -> usize {
    let mut utf16 = 0;
    let mut utf8 = 0;
    for ch in text.chars() {
        if utf8 >= offset {
            break;
        }
        utf8 += ch.len_utf8();
        utf16 += ch.len_utf16();
    }
    utf16
}

pub fn offset_from_utf16(text: &str, offset: usize) -> usize {
    let mut utf8 = 0;
    let mut utf16 = 0;
    for ch in text.chars() {
        if utf16 >= offset {
            break;
        }
        utf16 += ch.len_utf16();
        utf8 += ch.len_utf8();
    }
    utf8
}

/// Whether the block text is blank (empty or only whitespace/newlines).
pub fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAMILY: &str = "a👨‍👩‍👧b"; // ZWJ family emoji
    const COMBINING: &str = "e\u{301}x"; // e + combining acute

    #[test]
    fn graphemes_move_whole_clusters() {
        let fam_end = 1 + "👨‍👩‍👧".len();
        assert_eq!(next_grapheme(FAMILY, 1), fam_end);
        assert_eq!(prev_grapheme(FAMILY, fam_end), 1);
        assert_eq!(next_grapheme(COMBINING, 0), 3);
        assert_eq!(prev_grapheme(COMBINING, 3), 0);
        assert_eq!(next_grapheme("", 0), 0);
        assert_eq!(prev_grapheme("", 0), 0);
        assert_eq!(next_grapheme("ab", 2), 2);
    }

    #[test]
    fn snapping_never_lands_mid_cluster() {
        for t in [FAMILY, COMBINING, "日本語", "x", ""] {
            for o in 0..t.len() + 3 {
                let d = snap_down(t, o);
                let n = snap_nearest(t, o);
                assert!(t.is_char_boundary(d) && t.is_char_boundary(n));
                assert!(d <= o.min(t.len()));
                let bounds: Vec<usize> = t
                    .grapheme_indices(true)
                    .map(|(i, _)| i)
                    .chain([t.len()])
                    .collect();
                assert!(bounds.contains(&d), "{t:?} {o} -> {d}");
                assert!(bounds.contains(&n), "{t:?} {o} -> {n}");
            }
        }
    }

    #[test]
    fn clamp_handles_mid_char() {
        assert_eq!(clamp_char("é", 1), 0);
        assert_eq!(clamp_char("é", 99), 2);
    }

    #[test]
    fn words() {
        let t = "hello big-world  ok";
        assert_eq!(&t[word_range(t, 1)], "hello");
        assert_eq!(&t[word_range(t, 5)], " "); // boundary belongs to what follows
        assert_eq!(&t[word_range(t, 7)], "big");
        assert_eq!(&t[word_range(t, t.len())], "ok");
        assert_eq!(word_range("", 0), 0..0);
        assert_eq!(&"日本語"[word_range("日本語", 3)], "本");
        assert_eq!(word_left(t, 9), 6);
        assert_eq!(word_right(t, 0), 5);
        assert_eq!(word_right(t, t.len()), t.len());
        assert_eq!(word_left(t, 0), 0);
    }

    #[test]
    fn lines() {
        let t = "ab\ncd\n";
        assert_eq!(line_start(t, 4), 3);
        assert_eq!(line_end(t, 4), 5);
        assert_eq!(line_start(t, 6), 6);
        assert_eq!(line_end(t, 0), 2);
    }

    #[test]
    fn utf16_roundtrip() {
        let t = "a😀é";
        for (b, u) in [(0, 0), (1, 1), (5, 3), (7, 4)] {
            assert_eq!(offset_to_utf16(t, b), u);
            assert_eq!(offset_from_utf16(t, u), b);
        }
    }
}
