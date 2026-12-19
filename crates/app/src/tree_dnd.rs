//! Drag and drop in the page tree: where a drop lands, as pure maths over the flat depth-first
//! list (`depths[i]` is the nesting level of row `i`, `visible` the rows shown, in order). Unit-tested;
//! the sidebar (`tree_ui.rs`) feeds it the pointer and draws what it answers.
//!
//! As in the previous Folio: dropping on the middle of a row nests the page inside it (at the end),
//! between two rows places it there among siblings, below the last row moves it to the end of the
//! root. A drop into the page itself or one of its descendants is refused (no indicator), and so is
//! one that would nest deeper than [`MAX_DEPTH`]. The level of a line between rows follows the
//! pointer's x when several levels are possible (after the last child of a group).
//!
//! In a notebook with sections (`sections = true`): a page never goes to the top level, a section header
//! takes the whole row as «inside» (the page goes at its end), and a dragged section only moves among the
//! top-level rows (a line before a top-level row or after the last one).

/// Deepest nesting allowed (the previous Folio stopped drawing at 64 levels).
pub const MAX_DEPTH: u32 = 64;

/// Share of a row's height, at its top and at its bottom, that means «between rows»; the middle
/// means «inside».
const EDGE: f32 = 0.25;

/// Where a drop puts the page: under `parent` (a row index, `None` the root), right after the
/// sibling `after` (`None`: first among its siblings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub parent: Option<usize>,
    pub after: Option<usize>,
}

/// What the sidebar draws for a drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Indicator {
    /// A line in the gap before visible row `gap` (`gap == visible.len()`: after the last), indented
    /// to `depth`.
    Line { gap: usize, depth: u32 },
    /// The visible row `v` is highlighted: the page goes inside it.
    Inside { v: usize },
}

/// What a row is, for the drop rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Page,
    /// Takes more of the row as «inside».
    Folder,
    /// A section header: all of the row is «inside», and it only moves among the top-level rows.
    Section,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropTarget {
    pub indicator: Indicator,
    pub place: Placement,
}

/// The row after the last row of `ix`'s subtree (`ix` itself and its descendants are `ix..end`).
pub fn subtree_end(depths: &[u32], ix: usize) -> usize {
    let Some(&d) = depths.get(ix) else { return ix };
    let mut end = ix + 1;
    while end < depths.len() && depths[end] > d {
        end += 1;
    }
    end
}

/// The parent row of `ix`.
pub fn parent_of(depths: &[u32], ix: usize) -> Option<usize> {
    let d = *depths.get(ix)?;
    if d == 0 {
        return None;
    }
    (0..ix).rev().find(|&j| depths[j] < d)
}

/// The row on `ix`'s ancestor chain (itself included) at `depth` (`depth <= depths[ix]`).
fn ancestor_at(depths: &[u32], ix: usize, depth: u32) -> Option<usize> {
    (0..=ix).rev().find(|&j| depths[j] <= depth).filter(|&j| depths[j] == depth)
}

/// The sibling just before `ix` under the same parent.
pub fn prev_sibling(depths: &[u32], ix: usize) -> Option<usize> {
    let d = *depths.get(ix)?;
    for j in (0..ix).rev() {
        if depths[j] == d {
            return Some(j);
        }
        if depths[j] < d {
            return None;
        }
    }
    None
}

/// The last direct child of `ix`.
pub fn last_child(depths: &[u32], ix: usize) -> Option<usize> {
    let d = *depths.get(ix)?;
    (ix + 1..subtree_end(depths, ix)).filter(|&j| depths[j] == d + 1).last()
}

/// The last row at the root.
pub fn last_root(depths: &[u32]) -> Option<usize> {
    depths.iter().rposition(|&d| d == 0)
}

/// Check a placement for `dragged`: no cycle, not where it already is, not too deep.
pub fn validate(depths: &[u32], dragged: usize, place: Placement) -> Option<Placement> {
    let end = subtree_end(depths, dragged);
    let inside_dragged = |r: usize| (dragged..end).contains(&r);
    if place.parent.is_some_and(inside_dragged) {
        return None;
    }
    if place.after == Some(dragged) {
        return None;
    }
    if place.parent == parent_of(depths, dragged) && place.after == prev_sibling(depths, dragged) {
        return None; // already there
    }
    let new_depth = place.parent.map(|p| depths[p] + 1).unwrap_or(0);
    let height = (dragged..end).map(|r| depths[r] - depths[dragged]).max().unwrap_or(0);
    if new_depth + height >= MAX_DEPTH {
        return None;
    }
    Some(place)
}

/// Placement of a line in the gap before visible row `gap`, at `depth` (already clamped).
fn gap_placement(depths: &[u32], visible: &[usize], gap: usize, depth: u32) -> Placement {
    let Some(&above) = gap.checked_sub(1).and_then(|i| visible.get(i)) else {
        return Placement { parent: None, after: None };
    };
    if depth > depths[above] {
        // The row below is the first child of the row above.
        return Placement { parent: Some(above), after: None };
    }
    let after = ancestor_at(depths, above, depth);
    let parent = if depth == 0 { None } else { ancestor_at(depths, above, depth - 1) };
    Placement { parent, after }
}

/// The levels a line in the gap before visible row `gap` can take.
fn gap_depths(depths: &[u32], visible: &[usize], gap: usize) -> (u32, u32) {
    let below = visible.get(gap).map(|&r| depths[r]);
    match gap.checked_sub(1).and_then(|i| visible.get(i)) {
        None => (0, 0),
        Some(&above) => {
            let a = depths[above];
            match below {
                Some(b) if b > a => (b, b),
                Some(b) => (b, a),
                None => (0, a),
            }
        }
    }
}

/// A page dropped inside the section at row `sec` (visible at `v`): at its end.
pub fn inside_section(depths: &[u32], dragged: usize, v: usize, sec: usize) -> Option<DropTarget> {
    let place = validate(depths, dragged, Placement { parent: Some(sec), after: last_child(depths, sec) })?;
    Some(DropTarget { indicator: Indicator::Inside { v }, place })
}

/// Where a drop at the pointer lands. `y_rows`: the pointer's height in the list measured in rows
/// (`1.5` is the middle of the second visible row; scroll already taken into account). `level`: the
/// pointer's x measured in indent steps from the first level. `sections`: the notebook has sections (see
/// the module doc). `kind(r)`: what row `r` is (a folder takes the whole row as «inside», except a thin
/// edge; a section all of it).
pub fn hit(
    depths: &[u32],
    visible: &[usize],
    dragged: usize,
    y_rows: f32,
    level: f32,
    sections: bool,
    kind: impl Fn(usize) -> Kind,
) -> Option<DropTarget> {
    let n = visible.len();
    if n == 0 || dragged >= depths.len() {
        return None;
    }
    let moving_section = kind(dragged) == Kind::Section;
    let y = y_rows.max(0.);
    let v = y.floor() as usize;
    if v >= n {
        // The empty area below the rows: the end of the root (with sections, only for a section).
        if sections && !moving_section {
            return None;
        }
        let place = validate(depths, dragged, Placement { parent: None, after: last_root(depths) })?;
        return Some(DropTarget { indicator: Indicator::Line { gap: n, depth: 0 }, place });
    }
    let frac = y - v as f32;
    let row = visible[v];
    if moving_section {
        // Before the top-level row under the pointer's upper half, else before the next top-level row.
        let gap = if depths[row] == 0 && frac < 0.5 { v } else { (v + 1..n).find(|&g| depths[visible[g]] == 0).unwrap_or(n) };
        let after = match gap.checked_sub(1) {
            Some(g) => Some(ancestor_at(depths, visible[g], 0)?),
            None => None,
        };
        let place = validate(depths, dragged, Placement { parent: None, after })?;
        return Some(DropTarget { indicator: Indicator::Line { gap, depth: 0 }, place });
    }
    let edge = match kind(row) {
        Kind::Section => 0.,
        Kind::Folder => EDGE * 0.8,
        Kind::Page => EDGE,
    };
    let gap = if frac < edge {
        Some(v)
    } else if frac > 1. - edge {
        Some(v + 1)
    } else {
        None
    };
    match gap {
        None => {
            let place = validate(depths, dragged, Placement { parent: Some(row), after: last_child(depths, row) })?;
            Some(DropTarget { indicator: Indicator::Inside { v }, place })
        }
        Some(gap) => {
            let (lo, hi) = gap_depths(depths, visible, gap);
            // With sections a page stays below the top level.
            let lo = if sections { lo.max(1) } else { lo };
            if lo > hi {
                return None;
            }
            let want = if level.is_finite() { level.floor().max(0.) as u32 } else { hi };
            let depth = want.clamp(lo, hi);
            let place = validate(depths, dragged, gap_placement(depths, visible, gap, depth))?;
            Some(DropTarget { indicator: Indicator::Line { gap, depth }, place })
        }
    }
}

/// Auto-scroll speed while dragging near the list's edges: rows per second, negative upwards.
/// `y` is the pointer's height inside the list's viewport, `height` the viewport's height.
pub fn edge_scroll(y: f32, height: f32, zone: f32) -> f32 {
    if height <= 0. || zone <= 0. {
        return 0.;
    }
    let zone = zone.min(height / 3.);
    if y < zone {
        -((zone - y) / zone).clamp(0., 1.) * 12.
    } else if y > height - zone {
        ((y - (height - zone)) / zone).clamp(0., 1.) * 12.
    } else {
        0.
    }
}

/// Whether the pointer moved far enough from the press to start a drag (clicks keep working).
pub fn past_threshold(dx: f32, dy: f32) -> bool {
    dx * dx + dy * dy >= 4.0 * 4.0
}

#[cfg(test)]
mod tests {
    use super::*;

    // 0 a            0
    // 1   b          1
    // 2     c        2
    // 3   d          1
    // 4 e            0
    // 5   f          1
    // 6 g            0
    const D: [u32; 7] = [0, 1, 2, 1, 0, 1, 0];
    const ALL: [usize; 7] = [0, 1, 2, 3, 4, 5, 6];

    fn no_folders(_: usize) -> Kind {
        Kind::Page
    }

    fn place(t: Option<DropTarget>) -> Option<(Option<usize>, Option<usize>)> {
        t.map(|t| (t.place.parent, t.place.after))
    }

    #[test]
    fn tree_helpers() {
        assert_eq!(subtree_end(&D, 0), 4);
        assert_eq!(subtree_end(&D, 1), 3);
        assert_eq!(subtree_end(&D, 6), 7);
        assert_eq!(parent_of(&D, 2), Some(1));
        assert_eq!(parent_of(&D, 3), Some(0));
        assert_eq!(parent_of(&D, 4), None);
        assert_eq!(prev_sibling(&D, 3), Some(1));
        assert_eq!(prev_sibling(&D, 1), None);
        assert_eq!(prev_sibling(&D, 4), Some(0));
        assert_eq!(last_child(&D, 0), Some(3));
        assert_eq!(last_child(&D, 2), None);
        assert_eq!(last_root(&D), Some(6));
        assert_eq!(ancestor_at(&D, 2, 0), Some(0));
        assert_eq!(ancestor_at(&D, 2, 1), Some(1));
        assert_eq!(ancestor_at(&D, 5, 1), Some(5));
    }

    #[test]
    fn the_middle_of_a_row_nests_at_the_end() {
        // g dragged onto the middle of e: inside e, after f
        let t = hit(&D, &ALL, 6, 4.5, 0., false, no_folders).unwrap();
        assert_eq!(t.indicator, Indicator::Inside { v: 4 });
        assert_eq!(t.place, Placement { parent: Some(4), after: Some(5) });
        // onto a leaf: first child
        assert_eq!(place(hit(&D, &ALL, 6, 2.5, 0., false, no_folders)), Some((Some(2), None)));
    }

    #[test]
    fn edges_of_a_row_reorder_among_siblings() {
        // g onto the top edge of e: between d's group and e, at the root (level 0)
        let t = hit(&D, &ALL, 6, 4.1, 0., false, no_folders).unwrap();
        assert_eq!(t.indicator, Indicator::Line { gap: 4, depth: 0 });
        assert_eq!(t.place, Placement { parent: None, after: Some(0) });
        // same gap, pointer further right: after d, inside a
        let t = hit(&D, &ALL, 6, 4.1, 1.5, false, no_folders).unwrap();
        assert_eq!(t.indicator, Indicator::Line { gap: 4, depth: 1 });
        assert_eq!(t.place, Placement { parent: Some(0), after: Some(3) });
        // the level is clamped to what the gap allows (c is at 2 but d's subtree ends at 1... level 2 is c's)
        let t = hit(&D, &ALL, 6, 4.1, 9., false, no_folders).unwrap();
        assert_eq!(t.indicator, Indicator::Line { gap: 4, depth: 1 });
        // very top: first at the root
        assert_eq!(place(hit(&D, &ALL, 6, 0.1, 3., false, no_folders)), Some((None, None)));
        // under an open parent: its first child
        let t = hit(&D, &ALL, 6, 0.9, 0., false, no_folders).unwrap();
        assert_eq!(t.indicator, Indicator::Line { gap: 1, depth: 1 });
        assert_eq!(t.place, Placement { parent: Some(0), after: None });
        // between b's child c and d, at level 2: after c inside b
        assert_eq!(place(hit(&D, &ALL, 6, 2.9, 2., false, no_folders)), Some((Some(1), Some(2))));
    }

    #[test]
    fn below_the_last_row_is_the_end_of_the_root() {
        let t = hit(&D, &ALL, 2, 9.0, 3., false, no_folders).unwrap();
        assert_eq!(t.indicator, Indicator::Line { gap: 7, depth: 0 });
        assert_eq!(t.place, Placement { parent: None, after: Some(6) });
        // the last root row itself dragged below: nothing changes, no indicator
        assert!(hit(&D, &ALL, 6, 9.0, 0., false, no_folders).is_none());
    }

    #[test]
    fn a_page_cannot_go_inside_itself_or_its_descendants() {
        // a onto itself, onto b, onto c
        for y in [0.5, 1.5, 2.5] {
            assert!(hit(&D, &ALL, 0, y, 0., false, no_folders).is_none(), "y {y}");
        }
        // a between its own children
        assert!(hit(&D, &ALL, 0, 1.9, 2., false, no_folders).is_none());
        // but b may leave a's subtree: after the a group at the root
        assert_eq!(place(hit(&D, &ALL, 1, 3.9, 0., false, no_folders)), Some((None, Some(0))));
    }

    #[test]
    fn dropping_where_it_already_is_shows_nothing() {
        // d right after b (where it is), and d's own edges
        assert!(hit(&D, &ALL, 3, 2.9, 1., false, no_folders).is_none());
        assert!(hit(&D, &ALL, 3, 3.1, 1., false, no_folders).is_none());
        assert!(hit(&D, &ALL, 3, 3.9, 1., false, no_folders).is_none());
        // d into a (its parent) when it is already the last child
        assert!(hit(&D, &ALL, 3, 0.5, 0., false, no_folders).is_none());
        // b into a: it is not last, so it moves to the end
        assert_eq!(place(hit(&D, &ALL, 1, 0.5, 0., false, no_folders)), Some((Some(0), Some(3))));
    }

    #[test]
    fn collapsed_rows_hide_their_children_from_the_maths() {
        // a collapsed: visible a, e, f, g
        let vis = [0, 4, 5, 6];
        // gap after a (before e): a is closed, so the line can only be at the root
        let t = hit(&D, &vis, 6, 0.9, 3., false, no_folders).unwrap();
        assert_eq!(t.indicator, Indicator::Line { gap: 1, depth: 0 });
        assert_eq!(t.place, Placement { parent: None, after: Some(0) });
        // inside a (collapsed): after its last child d
        assert_eq!(place(hit(&D, &vis, 6, 0.5, 0., false, no_folders)), Some((Some(0), Some(3))));
    }

    #[test]
    fn folders_take_more_of_the_row_as_inside() {
        let folder = |r: usize| if r == 4 { Kind::Folder } else { Kind::Page };
        assert!(matches!(hit(&D, &ALL, 6, 4.22, 0., false, folder).unwrap().indicator, Indicator::Inside { v: 4 }));
        assert!(matches!(hit(&D, &ALL, 6, 4.22, 0., false, no_folders).unwrap().indicator, Indicator::Line { .. }));
    }

    #[test]
    fn depth_limit_is_kept() {
        // a chain 64 deep, then a lone root page
        let mut d: Vec<u32> = (0..MAX_DEPTH).collect();
        d.push(0);
        let vis: Vec<usize> = (0..d.len()).collect();
        let lone = d.len() - 1;
        // into the deepest row: it would sit at level 64
        let deepest = (MAX_DEPTH - 1) as f32 + 0.5;
        assert!(hit(&d, &vis, lone, deepest, 0., false, no_folders).is_none());
        // one level up is fine
        assert!(hit(&d, &vis, lone, deepest - 1., 0., false, no_folders).is_some());
    }

    // With sections: S1 › a › b ; S2 › c ; S3 (empty)
    // 0 S1  0
    // 1   a 1
    // 2     b 2
    // 3 S2  0
    // 4   c 1
    // 5 S3  0
    const SD: [u32; 6] = [0, 1, 2, 0, 1, 0];
    const SALL: [usize; 6] = [0, 1, 2, 3, 4, 5];
    fn skind(r: usize) -> Kind {
        if matches!(r, 0 | 3 | 5) { Kind::Section } else { Kind::Page }
    }

    #[test]
    fn with_sections_a_page_goes_inside_a_section_never_at_the_top() {
        // c onto any part of S1's header: inside S1, at its end
        for y in [0.05, 0.5, 0.95] {
            let t = hit(&SD, &SALL, 4, y, 0., true, skind).unwrap();
            assert_eq!(t.indicator, Indicator::Inside { v: 0 }, "y {y}");
            assert_eq!(t.place, Placement { parent: Some(0), after: Some(1) });
        }
        // onto the empty S3: its first page
        assert_eq!(place(hit(&SD, &SALL, 4, 5.5, 1., true, skind)), Some((Some(5), None)));
        // between b and S2, pointer at the far left: the line stays at the pages' level (after a in S1)
        let t = hit(&SD, &SALL, 4, 2.9, 0., true, skind).unwrap();
        assert_eq!(t.indicator, Indicator::Line { gap: 3, depth: 1 });
        assert_eq!(t.place, Placement { parent: Some(0), after: Some(1) });
        // between S1's header and a: first page of S1
        assert_eq!(place(hit(&SD, &SALL, 4, 1.1, 1., true, skind)), Some((Some(0), None)));
        // below the last row: nowhere
        assert!(hit(&SD, &SALL, 4, 9., 0., true, skind).is_none());
        assert!(hit(&SD, &SALL, 1, 6.5, 0., true, skind).is_none());
        // without the sections rule the same gap could reach the root
        assert_eq!(place(hit(&SD, &SALL, 4, 2.9, 0., false, skind)), Some((None, Some(0))));
    }

    #[test]
    fn a_section_moves_only_among_the_top_rows() {
        // S3 over S1's upper half: first
        let t = hit(&SD, &SALL, 5, 0.3, 0., true, skind).unwrap();
        assert_eq!(t.indicator, Indicator::Line { gap: 0, depth: 0 });
        assert_eq!(t.place, Placement { parent: None, after: None });
        // S3 anywhere over S1's pages: right after S1 (before S2), never inside
        for y in [0.7, 1.5, 2.5] {
            let t = hit(&SD, &SALL, 5, y, 3., true, skind).unwrap();
            assert_eq!(t.indicator, Indicator::Line { gap: 3, depth: 0 }, "y {y}");
            assert_eq!(t.place, Placement { parent: None, after: Some(0) });
        }
        // S1 below everything: last
        assert_eq!(place(hit(&SD, &SALL, 0, 9., 0., true, skind)), Some((None, Some(5))));
        // S1 where it already is: nothing
        assert!(hit(&SD, &SALL, 0, 0.3, 0., true, skind).is_none());
        assert!(hit(&SD, &SALL, 0, 1.5, 0., true, skind).is_none());
        // S1 collapsed: visible S1, S2, c, S3; S3 dropped over S2's lower half goes after S2
        let vis = [0, 3, 4, 5];
        assert_eq!(place(hit(&SD, &vis, 5, 1.7, 0., true, skind)), None); // already after S2
        assert_eq!(place(hit(&SD, &vis, 0, 1.7, 0., true, skind)), Some((None, Some(3))));
    }

    #[test]
    fn the_hint_of_an_empty_section_takes_the_page() {
        let t = inside_section(&SD, 4, 5, 5).unwrap();
        assert_eq!(t.indicator, Indicator::Inside { v: 5 });
        assert_eq!(t.place, Placement { parent: Some(5), after: None });
        // a page into its own section when it is the last one: nothing changes
        assert!(inside_section(&SD, 4, 3, 3).is_none());
    }

    #[test]
    fn nothing_to_drop_on() {
        assert!(hit(&[], &[], 0, 0.5, 0., false, no_folders).is_none());
        assert!(hit(&D, &ALL, 99, 0.5, 0., false, no_folders).is_none());
    }

    #[test]
    fn edge_scroll_and_threshold() {
        assert_eq!(edge_scroll(100., 300., 30.), 0.);
        assert!(edge_scroll(0., 300., 30.) < -11.);
        assert!(edge_scroll(299., 300., 30.) > 11.);
        assert!(edge_scroll(20., 300., 30.) < 0. && edge_scroll(20., 300., 30.) > -12.);
        assert_eq!(edge_scroll(10., 0., 30.), 0.);
        assert!(!past_threshold(2., 2.));
        assert!(past_threshold(0., 4.));
    }
}
