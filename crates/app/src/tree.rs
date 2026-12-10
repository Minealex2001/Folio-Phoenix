//! Page-tree maths over the flat, depth-first list the store returns
//! (`depths[i]` is the nesting level of row `i`). Pure, unit-tested.

/// Whether row `ix` has children (the next row is deeper).
pub fn has_children(depths: &[u32], ix: usize) -> bool {
    match (depths.get(ix), depths.get(ix + 1)) {
        (Some(d), Some(next)) => next > d,
        _ => false,
    }
}

/// The rows to show: everything except the descendants of collapsed rows.
/// `expanded(ix)` says whether a row that has children is open.
pub fn visible_rows(depths: &[u32], expanded: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut out = Vec::with_capacity(depths.len());
    let mut hide_deeper_than: Option<u32> = None;
    for (ix, &d) in depths.iter().enumerate() {
        if let Some(limit) = hide_deeper_than {
            if d > limit {
                continue;
            }
            hide_deeper_than = None;
        }
        out.push(ix);
        if has_children(depths, ix) && !expanded(ix) {
            hide_deeper_than = Some(d);
        }
    }
    out
}

/// Rows of the ancestors of row `ix`, root first (the breadcrumb).
pub fn ancestors(depths: &[u32], ix: usize) -> Vec<usize> {
    let Some(&depth) = depths.get(ix) else { return Vec::new() };
    let mut out = Vec::new();
    let mut want = depth;
    for j in (0..ix).rev() {
        if want == 0 {
            break;
        }
        if depths[j] < want {
            out.push(j);
            want = depths[j];
        }
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // a            0
    //   b          1
    //     c        2
    //   d          1
    // e            0
    //   f          1
    const D: [u32; 6] = [0, 1, 2, 1, 0, 1];

    #[test]
    fn children_are_detected_from_the_next_depth() {
        let has: Vec<_> = (0..6).map(|i| has_children(&D, i)).collect();
        assert_eq!(has, [true, true, false, false, true, false]);
        assert!(!has_children(&D, 99));
    }

    #[test]
    fn collapsed_rows_hide_all_descendants() {
        assert_eq!(visible_rows(&D, |_| true), [0, 1, 2, 3, 4, 5]);
        assert_eq!(visible_rows(&D, |_| false), [0, 4]);
        // a open, b closed: c is hidden, d shown; e closed
        assert_eq!(visible_rows(&D, |i| i == 0), [0, 1, 3, 4]);
        assert_eq!(visible_rows(&[], |_| true), Vec::<usize>::new());
    }

    #[test]
    fn ancestors_walk_up_the_levels() {
        assert_eq!(ancestors(&D, 2), [0, 1]);
        assert_eq!(ancestors(&D, 3), [0]);
        assert_eq!(ancestors(&D, 5), [4]);
        assert!(ancestors(&D, 0).is_empty());
        assert!(ancestors(&D, 9).is_empty());
    }
}
