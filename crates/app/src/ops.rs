//! Pure decisions for Notion-style block structure editing: what Enter,
//! Backspace-at-start and Tab do. No document state in here, so every rule is
//! easy to unit-test; `doc.rs` turns the plans into block-list splices.

use std::ops::Range;

use crate::markup;
use crate::model::Kind;

/// Deepest nesting level for list-like blocks.
pub const MAX_DEPTH: u32 = 6;

#[derive(Debug, Clone, PartialEq)]
pub enum EnterPlan {
    /// Empty list/todo item: becomes a paragraph instead of splitting.
    ToParagraph,
    /// Split at the cursor into `left` (stays) and `right` (a new block).
    Split {
        left: String,
        right: String,
        new_kind: Kind,
    },
}

/// Kind of the block created by Enter in a block of `kind`.
pub fn kind_after_enter(kind: &Kind) -> Kind {
    match kind {
        Kind::Bullet => Kind::Bullet,
        Kind::Numbered(_) => Kind::Numbered(0),
        Kind::Todo => Kind::Todo,
        _ => Kind::Paragraph,
    }
}

/// Enter with selection `sel` in `text`: a non-empty selection is replaced
/// first, as in any text field.
pub fn enter_plan(kind: &Kind, text: &str, sel: Range<usize>) -> EnterPlan {
    let (s, e) = (
        crate::text::clamp_char(text, sel.start.min(sel.end)),
        crate::text::clamp_char(text, sel.start.max(sel.end)),
    );
    let mut rest = String::with_capacity(text.len());
    rest.push_str(&text[..s]);
    rest.push_str(&text[e..]);
    if kind.is_list_like() && crate::text::is_blank(&rest) {
        return EnterPlan::ToParagraph;
    }
    let (left, right) = markup::split_text(&rest, s);
    EnterPlan::Split {
        left,
        right,
        new_kind: kind_after_enter(kind),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackspacePlan {
    /// Lists, todos, headings, quotes, ... first lose their formatting.
    ToParagraph,
    /// A paragraph joins the previous text block.
    MergeIntoPrevious,
}

pub fn backspace_plan(kind: &Kind) -> BackspacePlan {
    if matches!(kind, Kind::Paragraph) {
        BackspacePlan::MergeIntoPrevious
    } else {
        BackspacePlan::ToParagraph
    }
}

/// Join `first` and `second`; also returns the offset of the join (the caret).
pub fn merge_text(first: &str, second: &str) -> (String, usize) {
    let mut out = String::with_capacity(first.len() + second.len());
    out.push_str(first);
    out.push_str(second);
    (out, first.len())
}

/// New depth after Tab (`delta = 1`) / Shift+Tab (`delta = -1`), or `None`
/// when the block cannot move that way.
pub fn indent(_kind: &Kind, depth: u32, delta: i32) -> Option<u32> {
    let new = (depth as i64 + delta as i64).clamp(0, MAX_DEPTH as i64) as u32;
    (new != depth).then_some(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(kind: &Kind, text: &str, sel: Range<usize>) -> (String, String, Kind) {
        match enter_plan(kind, text, sel) {
            EnterPlan::Split {
                left,
                right,
                new_kind,
            } => (left, right, new_kind),
            p => panic!("unexpected {p:?}"),
        }
    }

    #[test]
    fn enter_splits_at_cursor() {
        let (l, r, k) = split(&Kind::Paragraph, "hello world", 5..5);
        assert_eq!((l.as_str(), r.as_str(), k), ("hello", " world", Kind::Paragraph));
    }

    #[test]
    fn enter_in_heading_makes_paragraph() {
        let (_, r, k) = split(&Kind::H2, "Title more", 5..5);
        assert_eq!(r, " more");
        assert_eq!(k, Kind::Paragraph);
    }

    #[test]
    fn enter_in_lists_keeps_kind() {
        assert_eq!(split(&Kind::Bullet, "a", 1..1).2, Kind::Bullet);
        assert_eq!(split(&Kind::Todo, "a", 0..0).2, Kind::Todo);
        assert_eq!(split(&Kind::Numbered(3), "ab", 0..1).2, Kind::Numbered(0));
        assert_eq!(split(&Kind::Quote, "a", 1..1).2, Kind::Paragraph);
        assert_eq!(split(&Kind::Toggle, "a", 1..1).2, Kind::Paragraph);
    }

    #[test]
    fn enter_on_empty_list_item_converts() {
        assert_eq!(enter_plan(&Kind::Bullet, "", 0..0), EnterPlan::ToParagraph);
        assert_eq!(enter_plan(&Kind::Todo, "  ", 1..1), EnterPlan::ToParagraph);
        // ... but an empty paragraph just splits into two empties.
        let (l, r, k) = split(&Kind::Paragraph, "", 0..0);
        assert_eq!((l.as_str(), r.as_str(), k), ("", "", Kind::Paragraph));
        // Replacing the whole text of a list item by Enter also counts as empty.
        assert_eq!(enter_plan(&Kind::Bullet, "abc", 0..3), EnterPlan::ToParagraph);
    }

    #[test]
    fn enter_replaces_selection() {
        let (l, r, _) = split(&Kind::Paragraph, "hello big world", 5..9);
        assert_eq!((l.as_str(), r.as_str()), ("hello", " world"));
        // Reversed selections are fine too.
        let (l, r, _) = split(&Kind::Paragraph, "abcd", 3..1);
        assert_eq!((l.as_str(), r.as_str()), ("a", "d"));
    }

    #[test]
    fn enter_handles_unicode_and_bad_offsets() {
        let (l, r, _) = split(&Kind::Paragraph, "日本語", 3..3);
        assert_eq!((l.as_str(), r.as_str()), ("日", "本語"));
        let (l, r, _) = split(&Kind::Paragraph, "é", 1..1); // mid-char -> clamped
        assert_eq!((l.as_str(), r.as_str()), ("", "é"));
        let (l, r, _) = split(&Kind::Paragraph, "ab", 99..99);
        assert_eq!((l.as_str(), r.as_str()), ("ab", ""));
    }

    #[test]
    fn enter_keeps_formatting_on_both_sides() {
        let (l, r, _) = split(&Kind::Paragraph, "**ab cd**", 4..4);
        assert_eq!((l.as_str(), r.as_str()), ("**ab**", " **cd**"));
    }

    #[test]
    fn backspace_rules() {
        assert_eq!(backspace_plan(&Kind::Paragraph), BackspacePlan::MergeIntoPrevious);
        for k in [Kind::H1, Kind::Bullet, Kind::Todo, Kind::Numbered(2), Kind::Quote, Kind::Toggle] {
            assert_eq!(backspace_plan(&k), BackspacePlan::ToParagraph);
        }
    }

    #[test]
    fn merge_reports_join_offset() {
        assert_eq!(merge_text("ab", "cd"), ("abcd".into(), 2));
        assert_eq!(merge_text("", "é"), ("é".into(), 0));
    }

    #[test]
    fn indent_bounds() {
        assert_eq!(indent(&Kind::Bullet, 0, 1), Some(1));
        assert_eq!(indent(&Kind::Bullet, 0, -1), None);
        assert_eq!(indent(&Kind::Todo, MAX_DEPTH, 1), None);
        assert_eq!(indent(&Kind::Numbered(1), 6, -1), Some(5));
        assert_eq!(indent(&Kind::Paragraph, 0, 1), Some(1));
        assert_eq!(indent(&Kind::H1, 2, -1), Some(1));
        assert_eq!(indent(&Kind::Paragraph, 0, -1), None);
    }
}
