//! A callout holds the blocks under it (those with more depth), and its box is around them all. Every row paints the
//! piece of the box that goes behind it, because the page is a list and only draws the rows that are seen.

use std::collections::HashMap;

use folio_core::columns::Slot;
use gpui::prelude::*;
use gpui::{Hsla, Pixels, div, px};

use crate::model::{DocBlock, Kind};
use crate::theme::Theme;

/// Space at both sides of what is in the box, and under the last of it.
pub const PAD_X: f32 = 16.;
pub const PAD_Y: f32 = 12.;
/// Between the box and what is around it.
pub const MARGIN: f32 = 4.;

/// A callout behind a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shell {
    /// The block it is of.
    pub of: usize,
    pub depth: u32,
    /// The box starts, or ends, in this row.
    pub first: bool,
    pub last: bool,
}

/// The callouts behind each block that has any, the outer first. `shown`: the blocks that are seen, in order. A callout
/// with nothing under it is not here: it paints its own box.
pub fn shells(blocks: &[DocBlock], shown: &[usize], slots: &[Option<Slot>]) -> HashMap<usize, Vec<Shell>> {
    let mut out: HashMap<usize, Vec<Shell>> = HashMap::new();
    for (n, &i) in shown.iter().enumerate() {
        let c = &blocks[i];
        if !matches!(c.kind, Kind::Callout { .. }) {
            continue;
        }
        // (what is in columns inside of it is in the row of the columns)
        let place = |i: usize| slots.get(i).copied().flatten();
        let rows: Vec<usize> = shown[n + 1..].iter().copied().take_while(|&j| blocks[j].depth > c.depth).filter(|&j| place(j) == place(i)).collect();
        let Some(&end) = rows.last() else { continue };
        out.entry(i).or_default().push(Shell { of: i, depth: c.depth, first: true, last: false });
        for j in rows {
            out.entry(j).or_default().push(Shell { of: i, depth: c.depth, first: false, last: j == end });
        }
    }
    out
}

/// How much further right than its depth says what is in a callout starts: in line with the words of the callout.
pub fn lead(icon: f32, indent: f32) -> f32 {
    1. + PAD_X + icon + 8. + 12. - indent
}

/// The box of a shell, behind its row. `colors`: ground and line.
pub fn ground(s: &Shell, left: Pixels, right: Pixels, bottom: Pixels, colors: (Hsla, Hsla), t: &Theme) -> impl IntoElement + use<> {
    div()
        .absolute()
        .left(left)
        .right(right)
        .top(if s.first { t.block_gap + px(MARGIN) } else { px(0.) })
        .bottom(bottom)
        .bg(colors.0)
        .border_color(colors.1)
        .border_l_1()
        .border_r_1()
        .when(s.first, |d| d.border_t_1().rounded_t(t.radius))
        .when(s.last, |d| d.border_b_1().rounded_b(t.radius))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::prepare_blocks;

    fn page(items: &[(&str, u32)]) -> Vec<DocBlock> {
        prepare_blocks(items.iter().enumerate().map(|(i, (k, d))| folio_core::Block { id: format!("b{i}"), kind: (*k).into(), text: "x".into(), depth: *d, checked: None, extra: Default::default() }).collect())
    }

    #[test]
    fn a_box_goes_around_all_that_is_under_it() {
        let blocks = page(&[("callout", 0), ("bullet", 1), ("callout", 1), ("todo", 2), ("paragraph", 0), ("callout", 0)]);
        let shown: Vec<usize> = (0..blocks.len()).collect();
        let s = shells(&blocks, &shown, &[]);
        let at = |i: usize| s.get(&i).map(|v| v.iter().map(|s| (s.of, s.first, s.last)).collect::<Vec<_>>()).unwrap_or_default();
        assert_eq!(at(0), [(0, true, false)]);
        assert_eq!(at(1), [(0, false, false)]);
        assert_eq!(at(2), [(0, false, false), (2, true, false)]);
        assert_eq!(at(3), [(0, false, true), (2, false, true)]);
        assert!(at(4).is_empty() && at(5).is_empty(), "one with nothing under it draws its own");
        // With what is under it hidden, the box ends before.
        let s = shells(&blocks, &[0, 1, 4, 5], &[]);
        assert!(s[&1][0].last);
    }
}
