//! Highlighting and colouring a part of a block's text (`==…==`, `~={red}…=~`): what the buttons of the
//! desktop and of the phone do to the selection.

use std::ops::Range;

use crate::inline::{find_link, find_pair_close, highlight_open, ink_open, skip_special};
use crate::{Highlight, Ink, find_ink_close, parse_inline, Marks};

/// A colour that is put around a text: of the ground or of the letters.
pub trait Paint: Copy + PartialEq {
    const CLOSER: &'static str;
    fn opening(self) -> String;
    fn of(m: &Marks) -> Option<Self>;
    /// For an opener at `i`: where its text starts and ends, and the colour.
    fn at(chars: &[char], i: usize) -> Option<(usize, usize, Self)>;
}

impl Paint for Highlight {
    const CLOSER: &'static str = "==";
    fn opening(self) -> String {
        self.opener()
    }
    fn of(m: &Marks) -> Option<Self> {
        m.highlight
    }
    fn at(chars: &[char], i: usize) -> Option<(usize, usize, Self)> {
        if !chars[i..].starts_with(&['=', '=']) {
            return None;
        }
        let (inner, h) = highlight_open(chars, i, chars.len())?;
        Some((inner, find_pair_close(chars, inner, chars.len(), '=')?, h))
    }
}

impl Paint for Ink {
    const CLOSER: &'static str = "=~";
    fn opening(self) -> String {
        self.opener()
    }
    fn of(m: &Marks) -> Option<Self> {
        m.ink
    }
    fn at(chars: &[char], i: usize) -> Option<(usize, usize, Self)> {
        let (inner, ink) = ink_open(chars, i, chars.len())?;
        Some((inner, find_ink_close(chars, inner, chars.len())?, ink))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintOp<C> {
    /// The button: put this colour, or take the one there is away.
    Toggle(C),
    /// A colour of the menu: put it, or change the one the selection is in.
    Set(C),
    /// «Quitar resaltado», «Quitar color».
    Remove,
}

/// The markers of one painted text, in bytes, and its colour.
struct Painted<C> {
    open: Range<usize>,
    close: Range<usize>,
    colour: C,
}

fn painted<C: Paint>(text: &str) -> Vec<Painted<C>> {
    let chars: Vec<char> = text.chars().collect();
    let offs: Vec<usize> = text.char_indices().map(|(o, _)| o).chain([text.len()]).collect();
    let mut out = Vec::new();
    // What is not text: the address of a link, and the end of a highlight, that starts no other.
    let mut skip: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if let Some(&(_, after)) = skip.iter().find(|(from, _)| *from == i) {
            i = after;
        } else if let Some(after) = skip_special(&chars, i, chars.len()) {
            i = after;
        } else if let Some((inner, close, colour)) = C::at(&chars, i) {
            out.push(Painted { open: offs[i]..offs[inner], close: offs[close]..offs[close + 2], colour });
            skip.push((close, close + 2));
            i = inner;
        } else {
            if chars[i] == '['
                && let Some((label_end, _, _, after)) = find_link(&chars, i, chars.len())
            {
                skip.push((label_end, after));
            }
            i += 1;
        }
    }
    out
}

fn floor(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Apply `op` to the selection (in bytes). The painted text it touches (the caret inside, or any overlap)
/// is taken whole: recoloured or cleared, never split. Returns the new text and selection.
pub fn paint<C: Paint>(text: &str, sel: Range<usize>, op: PaintOp<C>) -> (String, Range<usize>) {
    let sel = floor(text, sel.start.min(sel.end))..floor(text, sel.start.max(sel.end));
    let inner = {
        let s = &text[sel.clone()];
        let (lead, trail) = (s.len() - s.trim_start().len(), s.len() - s.trim_end().len());
        if lead + trail >= s.len() { sel.clone() } else { sel.start + lead..sel.end - trail }
    };
    let all = painted::<C>(text);
    let hit = all.iter().find(|c| {
        if inner.is_empty() { c.open.end <= inner.start && inner.start <= c.close.start } else { inner.start < c.close.end && c.open.start < inner.end }
    });
    // Moves an offset of the old text past an edit that replaced `at` by `new_len` bytes.
    let shift = |o: usize, at: &Range<usize>, new_len: usize| -> usize {
        if o >= at.end { o - at.len() + new_len } else if o > at.start { at.start + new_len.min(o - at.start) } else { o }
    };
    let closer = C::CLOSER;
    match (hit, op) {
        (Some(c), PaintOp::Remove | PaintOp::Toggle(_)) => {
            let out = format!("{}{}{}", &text[..c.open.start], &text[c.open.end..c.close.start], &text[c.close.end..]);
            if sel.is_empty() {
                let o = shift(sel.start.min(c.close.start), &c.open, 0);
                return (out, o..o);
            }
            let start = c.open.start;
            (out, start..start + (c.close.start - c.open.end))
        }
        (Some(c), PaintOp::Set(new)) => {
            if c.colour == new {
                return (text.to_string(), sel);
            }
            let opener = new.opening();
            let out = format!("{}{}{}", &text[..c.open.start], opener, &text[c.open.end..]);
            (out, shift(sel.start, &c.open, opener.len())..shift(sel.end, &c.open, opener.len()))
        }
        (None, PaintOp::Remove) => (text.to_string(), sel),
        (None, PaintOp::Toggle(h) | PaintOp::Set(h)) => {
            let opener = h.opening();
            if inner.is_empty() {
                let c = inner.start;
                // The caret in an empty pair the button just made: take it away again.
                if matches!(op, PaintOp::Toggle(_)) && text[..c].ends_with(opener.as_str()) && text[c..].starts_with(closer) {
                    let out = format!("{}{}", &text[..c - opener.len()], &text[c + 2..]);
                    return (out, c - opener.len()..c - opener.len());
                }
                let out = format!("{}{opener}{closer}{}", &text[..c], &text[c..]);
                return (out, c + opener.len()..c + opener.len());
            }
            let out = format!("{}{opener}{}{closer}{}", &text[..inner.start], &text[inner.clone()], &text[inner.end..]);
            (out, inner.start + opener.len()..inner.end + opener.len())
        }
    }
}

/// The colour the selection is in, if any (the menu marks it).
pub fn paint_at<C: Paint>(text: &str, sel: Range<usize>) -> Option<C> {
    painted::<C>(text).iter().find(|c| c.open.start <= sel.start && sel.end <= c.close.end).map(|c| c.colour)
}

/// The whole text in one colour, whatever it had of that kind; without any if it was already so.
pub fn paint_whole<C: Paint>(text: &str, colour: Option<C>) -> String {
    let spans = parse_inline(text);
    let was = spans.iter().filter(|s| !s.text.trim().is_empty()).all(|s| C::of(&s.marks) == colour);
    let mut cuts: Vec<Range<usize>> = painted::<C>(text).into_iter().flat_map(|c| [c.open, c.close]).collect();
    cuts.sort_by_key(|r| r.start);
    let mut out = String::with_capacity(text.len() + 16);
    let mut from = 0;
    for r in cuts {
        out.push_str(&text[from..r.start.max(from)]);
        from = r.end.max(from);
    }
    out.push_str(&text[from..]);
    match colour {
        Some(c) if !was && !out.trim().is_empty() => {
            let all = 0..out.len();
            paint(&out, all, PaintOp::Set(c)).0
        }
        _ => out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_text_changes_colour() {
        let red = Some(Ink::Red);
        assert_eq!(paint_whole("a **b**", red), "~={red}a **b**=~");
        assert_eq!(paint_whole("~={red}a **b**=~", red), "a **b**");
        assert_eq!(paint_whole("a ~={blue}b=~ ==c ~={gray}d=~==", red), "~={red}a b ==c d===~");
        assert_eq!(paint_whole("~={red}==a===~", Some(Highlight::Blue)), "=={blue}~={red}a=~==");
        assert_eq!(paint_whole("~={red}a=~", None::<Ink>), "a");
        assert_eq!(paint_whole(" ", red), " ");
    }

    #[test]
    fn code_and_addresses_are_not_painted_texts() {
        let t = "`~={red}a=~` [x](https://e.com/?a==b==)";
        assert!(painted::<Ink>(t).is_empty() && painted::<Highlight>(t).is_empty());
        assert_eq!(paint_at::<Ink>("[~={red}a=~](u)", 8..9), Some(Ink::Red));
    }
}
