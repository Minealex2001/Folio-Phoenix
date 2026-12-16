//! Folded links in the block being edited.
//!
//! While a block is edited its Markdown source is drawn verbatim, except that every link
//! `[text](url)` and page mention `[@Title](folio://open/id)` is *folded*: only its label is
//! drawn (the `[` and the `](url)` are left out of the shaped text). A link unfolds while the
//! caret, or an end of the selection, is strictly inside its source range (after the `[` up to
//! before the `)`), and folds again when it leaves. The text itself never changes: the editor
//! shapes the *display* text and this module maps offsets between source and display.
//!
//! Positions: no caret is ever strictly inside a folded link (that would unfold it), so the
//! source offsets that matter for a folded link are its two outer edges, `full.start` and
//! `full.end`. Both are drawn at the edge of the label. Mapping a display offset back to the
//! source picks those outer edges, never the hidden inside.

use std::borrow::Cow;
use std::ops::Range;

use crate::markup::{LinkSpan, Seg};

#[derive(Debug, Clone, PartialEq)]
struct Hid {
    range: Range<usize>,
    /// The outer edge of the link this part belongs to (`full.start` for an opening, `full.end`
    /// for a closing part): where a display offset at this spot maps back to.
    outer: usize,
    close: bool,
    /// Source bytes hidden before `range.start`.
    before: usize,
}

impl Hid {
    fn disp_start(&self) -> usize {
        self.range.start - self.before
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Fold {
    /// The folded links, in source order.
    links: Vec<LinkSpan>,
    /// Their hidden parts, in source order.
    hid: Vec<Hid>,
    /// Inline formulas drawn folded (nothing of their source is hidden: `inline_math` swaps it for
    /// placeholder text of the same length), as spans with `\(` for `open` and `\)` for `close`.
    /// For the caret they are one unit like a folded link (`inside`, `ending_at`...).
    maths: Vec<LinkSpan>,
}

impl Fold {
    /// Fold every link except those with an anchor (caret, selection end, composition end)
    /// strictly inside.
    pub fn new(links: &[LinkSpan], anchors: &[usize]) -> Fold {
        let folded: Vec<LinkSpan> = links
            .iter()
            .filter(|l| !anchors.iter().any(|&a| l.full.start < a && a < l.full.end))
            .cloned()
            .collect();
        let mut hid = Vec::with_capacity(folded.len() * 2);
        let mut before = 0;
        for l in &folded {
            for (range, close, outer) in [(&l.open, false, l.full.start), (&l.close, true, l.full.end)] {
                hid.push(Hid { range: range.clone(), outer, close, before });
                before += range.len();
            }
        }
        Fold { links: folded, hid, maths: Vec::new() }
    }

    /// Also fold the inline formulas `maths` (whole source ranges) without an anchor strictly inside.
    pub fn with_maths(mut self, maths: &[Range<usize>], anchors: &[usize]) -> Fold {
        self.maths = maths
            .iter()
            .filter(|m| m.len() >= 4 && !anchors.iter().any(|&a| m.start < a && a < m.end))
            .map(|m| LinkSpan {
                full: m.clone(),
                open: m.start..m.start + 2,
                close: m.end - 2..m.end,
                url: m.start + 2..m.end - 2,
                mention: false,
            })
            .collect();
        self
    }

    /// The folded formulas (whole source ranges).
    pub fn maths(&self) -> impl Iterator<Item = &Range<usize>> {
        self.maths.iter().map(|m| &m.full)
    }

    /// Folded links and formulas: what the caret treats as one unit.
    fn units(&self) -> impl Iterator<Item = &LinkSpan> {
        self.links.iter().chain(&self.maths)
    }

    /// Nothing hidden (folded formulas hide nothing).
    pub fn is_empty(&self) -> bool {
        self.hid.is_empty()
    }

    #[cfg(test)]
    pub fn links(&self) -> &[LinkSpan] {
        &self.links
    }

    fn hidden_total(&self) -> usize {
        self.hid.last().map_or(0, |h| h.before + h.range.len())
    }

    /// Length of the display text of a source of `src_len` bytes.
    pub fn display_len(&self, src_len: usize) -> usize {
        src_len - self.hidden_total()
    }

    /// The text that is shaped: the source without the folded parts.
    pub fn display_text<'a>(&self, src: &'a str) -> Cow<'a, str> {
        if self.hid.is_empty() {
            return Cow::Borrowed(src);
        }
        let mut out = String::with_capacity(src.len());
        let mut at = 0;
        for h in &self.hid {
            out.push_str(&src[at..h.range.start]);
            at = h.range.end;
        }
        out.push_str(&src[at..]);
        Cow::Owned(out)
    }

    /// Display offset of a source offset (an offset inside a hidden part maps to where it starts).
    pub fn src_to_disp(&self, i: usize) -> usize {
        let k = self.hid.partition_point(|h| h.range.end <= i);
        let mut hidden = if k > 0 { self.hid[k - 1].before + self.hid[k - 1].range.len() } else { 0 };
        if let Some(h) = self.hid.get(k)
            && h.range.start < i
        {
            hidden += i - h.range.start;
        }
        i - hidden
    }

    /// Source offset of a display offset. Where hidden parts sit, the outer edge of the link is
    /// chosen (after a link: its end; before one: its start), never a spot inside it.
    pub fn disp_to_src(&self, d: usize) -> usize {
        let lo = self.hid.partition_point(|h| h.disp_start() < d);
        let hi = self.hid.partition_point(|h| h.disp_start() <= d);
        if lo == hi {
            let shift = if lo > 0 { self.hid[lo - 1].before + self.hid[lo - 1].range.len() } else { 0 };
            return d + shift;
        }
        let at = &self.hid[lo..hi];
        match at.iter().rev().find(|h| h.close) {
            Some(h) => h.outer,
            None => at[0].outer,
        }
    }

    pub fn map_range(&self, r: &Range<usize>) -> Range<usize> {
        self.src_to_disp(r.start)..self.src_to_disp(r.end)
    }

    /// The source segments cut to what is shown, with display offsets; labels of folded
    /// mentions get `chip`.
    pub fn display_segs(&self, segs: &[Seg]) -> Vec<Seg> {
        if self.hid.is_empty() {
            return segs.to_vec();
        }
        let mut out = Vec::with_capacity(segs.len());
        let push = |out: &mut Vec<Seg>, s: &Seg, a: usize, b: usize| {
            let r = self.src_to_disp(a)..self.src_to_disp(b);
            if r.start < r.end {
                let chip = s.link
                    && !s.marker
                    && self.links.iter().any(|l| l.mention && l.full.start <= a && b <= l.full.end);
                out.push(Seg { range: r, chip, ..s.clone() });
            }
        };
        let mut h = 0;
        for s in segs {
            let end = s.range.end;
            let mut a = s.range.start;
            while h < self.hid.len() && self.hid[h].range.end <= a {
                h += 1;
            }
            let mut k = h;
            while a < end {
                match self.hid.get(k) {
                    Some(hd) if hd.range.start < end => {
                        if hd.range.start > a {
                            push(&mut out, s, a, hd.range.start);
                        }
                        a = a.max(hd.range.end);
                        k += 1;
                    }
                    _ => {
                        push(&mut out, s, a, end);
                        a = end;
                    }
                }
            }
        }
        out
    }

    /// The folded link whose source strictly contains `i` (a target inside it is not a place the
    /// caret may stop at while the link is folded).
    pub fn inside(&self, i: usize) -> Option<&LinkSpan> {
        self.units().find(|l| l.full.start < i && i < l.full.end)
    }

    /// The folded link or formula that ends exactly at `i`.
    pub fn ending_at(&self, i: usize) -> Option<&LinkSpan> {
        self.units().find(|l| l.full.end == i)
    }

    /// The folded link or formula that starts exactly at `i`.
    pub fn starting_at(&self, i: usize) -> Option<&LinkSpan> {
        self.units().find(|l| l.full.start == i)
    }

    /// The folded link whose label covers display offset `d`.
    pub fn label_at(&self, d: usize) -> Option<&LinkSpan> {
        self.links.iter().find(|l| {
            let a = self.src_to_disp(l.open.end);
            let b = self.src_to_disp(l.close.start);
            a <= d && d < b
        })
    }

    /// `i` moved out of any folded link, to its edge on the side of `dir` (negative: start).
    pub fn snap_out(&self, i: usize, dir: i32) -> usize {
        match self.inside(i) {
            Some(l) if dir < 0 => l.full.start,
            Some(l) => l.full.end,
            None => i,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::parse;

    fn fold_of(src: &str, anchors: &[usize]) -> Fold {
        Fold::new(&parse(src).links, anchors)
    }

    /// A source offset a caret can be drawn at: not in the hidden parts, nor at the label's
    /// inner edges (those are drawn where the outer edges are).
    fn drawable(f: &Fold, s: usize) -> bool {
        f.hid.iter().all(|h| {
            !(h.range.start < s && s < h.range.end) && !(if h.close { s == h.range.start } else { s == h.range.end })
        })
    }

    fn shown(src: &str, anchors: &[usize]) -> String {
        fold_of(src, anchors).display_text(src).into_owned()
    }

    #[test]
    fn folds_links_and_mentions_only() {
        assert_eq!(shown("a [x.com](https://x.com/home) b", &[0]), "a x.com b");
        assert_eq!(shown("[@Plan](folio://open/abc) ", &[0]), "@Plan ");
        // Formatting markers stay.
        assert_eq!(shown("**b** [l](u) *i*", &[0]), "**b** l *i*");
        assert_eq!(shown("[**bold**](u)", &[0]), "**bold**");
        assert_eq!(shown("**[l](u)**", &[0]), "**l**");
        // Not links: no target, unbalanced, escaped.
        assert_eq!(shown("[x]() [y](", &[0]), "[x]() [y](");
        assert_eq!(shown(r"\[x](u)", &[0]), r"\[x](u)");
        // Empty label: the address is the label.
        assert_eq!(shown("[](https://a.b)", &[0]), "https://a.b");
        // A link across a line break stays as written.
        assert_eq!(shown("[a\nb](u)", &[0]), "[a\nb](u)");
        // Link inside a link label is not a link.
        assert_eq!(shown("[a [b](c) d](e)", &[0]), "a [b](c) d");
    }

    #[test]
    fn unfolds_when_an_anchor_is_strictly_inside() {
        let src = "ab [x](u) cd";
        // link = 3..9
        for (c, folded) in [(0, true), (3, true), (4, false), (5, false), (8, false), (9, true), (12, true)] {
            assert_eq!(shown(src, &[c]) != src, folded, "caret {c}");
        }
        // Selection: only ends count; covering the whole link keeps it folded.
        assert_eq!(shown(src, &[0, 12]), "ab x cd");
        assert_eq!(shown(src, &[3, 9]), "ab x cd");
        assert_eq!(shown(src, &[1, 5]), src);
        // Two links: only the one with the caret unfolds.
        let two = "[a](u) [b](v)";
        assert_eq!(shown(two, &[9]), "a [b](v)");
        assert_eq!(shown(two, &[2]), "[a](u) b");
    }

    #[test]
    fn mapping_round_trips_at_every_offset() {
        let srcs = [
            "a [x.com](https://x.com/home) b",
            "[a](u)[b](v)",
            "[a](u) [b](v) é😀 [日本](w)",
            "**[l](u)** and [](h.i) end",
            "plain",
            "",
            "[a](u)",
        ];
        for src in srcs {
            let f = fold_of(src, &[0]);
            let disp = f.display_text(src).into_owned();
            assert_eq!(f.display_len(src.len()), disp.len(), "{src:?}");
            // Every display char boundary maps to a source offset outside the links that maps back.
            for d in (0..=disp.len()).filter(|&d| disp.is_char_boundary(d)) {
                let s = f.disp_to_src(d);
                assert!(src.is_char_boundary(s), "{src:?} d={d} s={s}");
                assert!(drawable(&f, s), "{src:?} d={d} -> {s} lands in a hidden part");
                assert_eq!(f.src_to_disp(s), d, "{src:?} d={d} s={s}");
            }
            // Every source offset outside the links survives the round trip.
            for s in (0..=src.len()).filter(|&s| src.is_char_boundary(s) && drawable(&f, s)) {
                let d = f.src_to_disp(s);
                assert_eq!(f.disp_to_src(d), s, "{src:?} s={s} d={d}");
            }
        }
    }

    #[test]
    fn edges_of_a_link() {
        let src = "ab [x](u) cd"; // link 3..9, label 4..5
        let f = fold_of(src, &[0]);
        assert_eq!(f.display_text(src), "ab x cd");
        assert_eq!(f.src_to_disp(3), 3);
        assert_eq!(f.src_to_disp(9), 4);
        assert_eq!(f.disp_to_src(3), 3, "before the label: outside, before the link");
        assert_eq!(f.disp_to_src(4), 9, "after the label: outside, after the link");
        assert_eq!(f.disp_to_src(5), 10);
        assert_eq!(f.starting_at(3).map(|l| l.full.clone()), Some(3..9));
        assert_eq!(f.ending_at(9).map(|l| l.full.clone()), Some(3..9));
        assert!(f.ending_at(8).is_none());
        assert_eq!(f.snap_out(6, -1), 3);
        assert_eq!(f.snap_out(6, 1), 9);
        assert_eq!(f.snap_out(9, -1), 9);
    }

    #[test]
    fn adjacent_links_resolve_to_their_shared_edge() {
        let src = "[a](u)[b](v)"; // 0..6, 6..12
        let f = fold_of(src, &[0]);
        assert_eq!(f.display_text(src), "ab");
        assert_eq!(f.disp_to_src(0), 0);
        assert_eq!(f.disp_to_src(1), 6);
        assert_eq!(f.disp_to_src(2), 12);
        assert_eq!(f.src_to_disp(6), 1);
        // Caret at the shared edge keeps both folded; inside the second unfolds only it.
        assert_eq!(shown(src, &[6]), "ab");
        assert_eq!(shown(src, &[8]), "a[b](v)");
        assert_eq!(f.label_at(0).map(|l| l.full.clone()), Some(0..6));
        assert_eq!(f.label_at(1).map(|l| l.full.clone()), Some(6..12));
        assert!(f.label_at(2).is_none());
    }

    #[test]
    fn multibyte_text_around_links() {
        let src = "é😀 [日本語](https://例え.jp/é) ü";
        let f = fold_of(src, &[0]);
        assert_eq!(f.display_text(src), "é😀 日本語 ü");
        let link = &f.links()[0];
        let d_end = f.src_to_disp(link.full.end);
        assert_eq!(&f.display_text(src)[d_end..], " ü");
        assert_eq!(f.disp_to_src(d_end), link.full.end);
    }

    #[test]
    fn display_segs_cover_the_display_text_with_styles() {
        let src = "a **[b](u)** [@P](folio://open/x) [](h.i)";
        let p = parse(src);
        let f = Fold::new(&p.links, &[0]);
        let disp = f.display_text(src).into_owned();
        assert_eq!(disp, "a **b** @P h.i");
        let segs = f.display_segs(&p.segs);
        let mut pos = 0;
        for s in &segs {
            assert_eq!(s.range.start, pos, "gap");
            assert!(disp.is_char_boundary(s.range.start) && disp.is_char_boundary(s.range.end));
            pos = s.range.end;
        }
        assert_eq!(pos, disp.len());
        // The label of the link is styled as a link, the mention label as a chip.
        let seg_of = |t: &str| {
            let at = disp.find(t).unwrap();
            segs.iter().find(|s| s.range.start <= at && at < s.range.end).unwrap()
        };
        assert!(seg_of("b").link && !seg_of("b").marker && !seg_of("b").chip);
        assert!(seg_of("@P").link && seg_of("@P").chip);
        assert!(seg_of("h.i").link && !seg_of("h.i").chip);
        // `**` stays a dimmed marker.
        assert!(seg_of("**").marker);
        // Unfolded: untouched.
        let u = Fold::new(&p.links, &[6]);
        assert_ne!(u.display_text(src), disp);
    }

    #[test]
    fn formulas_are_units_for_the_caret_and_hide_nothing() {
        let src = r"ab \(x\) [l](u) cd"; // formula 3..8, link 9..15
        let p = parse(src);
        let f = Fold::new(&p.links, &[0]).with_maths(&p.maths, &[0]);
        assert_eq!(f.display_text(src), r"ab \(x\) l cd", "the formula's source stays (its placeholder has its length)");
        assert_eq!(f.maths().cloned().collect::<Vec<_>>(), vec![3..8]);
        assert_eq!(f.ending_at(8).map(|l| l.close.start), Some(6));
        assert_eq!(f.starting_at(3).map(|l| l.open.end), Some(5));
        assert_eq!(f.snap_out(5, -1), 3);
        assert_eq!(f.snap_out(5, 1), 8);
        // An anchor inside unfolds it; at its edges it stays folded.
        assert_eq!(Fold::default().with_maths(&p.maths, &[5]).maths().count(), 0);
        assert_eq!(Fold::default().with_maths(&p.maths, &[3, 8]).maths().count(), 1);
        assert!(Fold::default().with_maths(&p.maths, &[0]).is_empty());
    }

    #[test]
    fn nothing_folds_without_links() {
        let f = fold_of("just *text*", &[3]);
        assert!(f.is_empty());
        assert_eq!(f.src_to_disp(5), 5);
        assert_eq!(f.disp_to_src(5), 5);
    }

    #[test]
    fn wrapped_line_links_keep_one_line_of_text() {
        // A long link at a wrap point: the display text is what wraps; offsets still map.
        let src = format!("{} [{}](https://example.com/{}) tail", "word ".repeat(20), "label ".repeat(5), "p".repeat(80));
        let f = fold_of(&src, &[0]);
        let disp = f.display_text(&src);
        assert!(disp.len() < src.len() - 80);
        let l = &f.links()[0];
        let d0 = f.src_to_disp(l.full.start);
        assert!(disp[d0..].starts_with("label "));
        assert_eq!(f.disp_to_src(d0), l.full.start);
    }

    #[test]
    fn random_texts_never_panic_and_round_trip() {
        let alphabet: Vec<char> = "ab []()*\\\n😀é<>u/".chars().collect();
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..3000 {
            let mut s = String::new();
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            for _ in 0..(state >> 58) {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                s.push(alphabet[(state >> 40) as usize % alphabet.len()]);
            }
            let p = parse(&s);
            let f = Fold::new(&p.links, &[0]);
            let disp = f.display_text(&s).into_owned();
            assert_eq!(disp.len(), f.display_len(s.len()));
            let segs = f.display_segs(&p.segs);
            assert_eq!(segs.iter().map(|x| x.range.len()).sum::<usize>(), disp.len(), "{s:?}");
            for d in (0..=disp.len()).filter(|&d| disp.is_char_boundary(d)) {
                let o = f.disp_to_src(d);
                assert!(s.is_char_boundary(o) && drawable(&f, o), "{s:?} d={d} o={o}");
                assert_eq!(f.src_to_disp(o), d, "{s:?} d={d} o={o}");
            }
        }
    }
}
