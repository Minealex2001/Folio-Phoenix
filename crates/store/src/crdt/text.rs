//! Block text as CRDT text plus marks, and back.
//!
//! A block of a text kind (paragraph, headings, lists, quote, callout, toggle) keeps its text
//! as a `LoroText` without any markup characters; the formatting lives in Loro's rich-text marks
//! (`folio_core::parse_inline` reads the block string into runs, `folio_core::spans_to_inline`
//! writes it back). Kinds whose text is a JSON document (tasks, databases, canvases…) are structure
//! (`json.rs`). Any other kind (code, Mermaid, equation, a JSON kind whose text does not read as
//! JSON…) keeps its text as is, without marks ("raw").
//!
//! Marks:
//! - `bold`, `italic`, `code`, `strike`, `underline`: `true`, expand after (typing at the end of a
//!   bold word stays bold, as in the editor).
//! - `highlight`: the colour id (`yellow`, `green`…), `link`: the address (mentions are
//!   `folio://…` links in the text format, so they are links here too). Both expand none: text typed
//!   next to them is not part of them.
//! - `ink`: the colour of the letters (`red`, `blue`…), added on 2026-12-29; it expands none like the
//!   highlight. A Folio from before does not know the key: it reads the text without that colour and
//!   leaves the mark where it is, also when it edits the text around it.
//! - `math`: an inline formula is ONE character, U+FFFC, whose `math` mark holds the whole source
//!   `\( … \)`. Concurrent edits cannot split it: deleting the character removes the whole formula,
//!   nothing can be typed inside it, and two edits of the same formula are two writes of one mark
//!   value (the later wins, both are whole formulas). Each formula is marked on its own character,
//!   so two equal formulas side by side stay two.

use folio_core::{Highlight, Ink, Marks, Span};
use loro::{ExpandType, LoroText, LoroValue, StyleConfig, StyleConfigMap, TextDelta, UpdateOptions, UpdateTimeoutError};

/// The character that stands for an inline formula in the CRDT text.
pub(crate) const PLACEHOLDER: char = '\u{FFFC}';

const BOOL_KEYS: [&str; 5] = ["bold", "italic", "code", "strike", "underline"];
const VALUE_KEYS: [&str; 4] = ["highlight", "link", "math", "ink"];

/// Every mark key, in a fixed order.
pub(crate) const KEYS: [&str; 9] = ["bold", "italic", "code", "strike", "underline", "highlight", "link", "math", "ink"];

/// The style configuration every page document uses (the expansion of a mark is recorded in its
/// operation, so all devices must agree on it).
pub(crate) fn styles() -> StyleConfigMap {
    let mut m = StyleConfigMap::new();
    for k in BOOL_KEYS {
        m.insert(k.into(), StyleConfig { expand: ExpandType::After });
    }
    for k in VALUE_KEYS {
        m.insert(k.into(), StyleConfig { expand: ExpandType::None });
    }
    m
}

/// Kinds whose `text` is Folio's Markdown-inline (the editor's `Kind::is_text` and its aliases). Not
/// `task`: its text is a JSON document (C1b took it for inline text, which could rewrite it into
/// invalid JSON on another device: the inline parser drops the backslash of `\"` and escapes `[`).
pub(crate) fn is_rich_kind(kind: &str) -> bool {
    matches!(
        kind,
        "paragraph"
            | "text"
            | "h1"
            | "h2"
            | "h3"
            | "heading1"
            | "heading2"
            | "heading3"
            | "bullet"
            | "bulleted"
            | "numbered"
            | "todo"
            | "checkbox"
            | "quote"
            | "callout"
            | "toggle"
    )
}

/// A mark value: `true` for the flags, a string for highlight, link, math and ink.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum V {
    On,
    S(String),
}

impl V {
    fn to_loro(&self) -> LoroValue {
        match self {
            V::On => LoroValue::Bool(true),
            V::S(s) => LoroValue::String(s.clone().into()),
        }
    }

    fn from_loro(v: &LoroValue) -> Option<V> {
        match v {
            LoroValue::Bool(true) => Some(V::On),
            LoroValue::String(s) => Some(V::S(s.to_string())),
            _ => None,
        }
    }
}

/// Text without markup plus, per mark key, the value of each character.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Content {
    pub plain: String,
    /// `marks[k][i]`: value of key `KEYS[k]` on character `i`.
    pub marks: Vec<Vec<Option<V>>>,
}

impl Content {
    fn empty_marks(n: usize) -> Vec<Vec<Option<V>>> {
        (0..KEYS.len()).map(|_| vec![None; n]).collect()
    }

    /// A raw text: the characters as they are, no marks.
    pub fn raw(text: &str) -> Content {
        let n = text.chars().count();
        Content { plain: text.to_string(), marks: Self::empty_marks(n) }
    }

    /// The runs Folio reads from a block string.
    pub fn from_spans(spans: &[Span]) -> Content {
        let mut plain = String::new();
        let mut marks: Vec<Vec<Option<V>>> = (0..KEYS.len()).map(|_| Vec::new()).collect();
        for s in spans {
            let chars: Vec<char> = if s.marks.math { vec![PLACEHOLDER] } else { s.text.chars().collect() };
            for c in chars {
                plain.push(c);
                let m = &s.marks;
                let vals = [
                    m.bold.then_some(V::On),
                    m.italic.then_some(V::On),
                    m.code.then_some(V::On),
                    m.strike.then_some(V::On),
                    m.underline.then_some(V::On),
                    m.highlight.map(|h| V::S(h.id().to_string())),
                    s.link.clone().map(V::S),
                    m.math.then(|| V::S(s.text.clone())),
                    m.ink.map(|i| V::S(i.id().to_string())),
                ];
                for (k, v) in vals.into_iter().enumerate() {
                    marks[k].push(v);
                }
            }
        }
        Content { plain, marks }
    }

    /// The content of a block string for a block of kind `rich` or not.
    pub fn of_block_text(text: &str, rich: bool) -> Content {
        if rich { Content::from_spans(&folio_core::parse_inline(text)) } else { Content::raw(text) }
    }

    /// Read a `LoroText` (marks included).
    pub fn read(t: &LoroText) -> Content {
        let mut plain = String::new();
        let mut marks: Vec<Vec<Option<V>>> = (0..KEYS.len()).map(|_| Vec::new()).collect();
        for d in t.to_delta() {
            let TextDelta::Insert { insert, attributes } = d else { continue };
            let vals: Vec<Option<V>> =
                KEYS.iter().map(|k| attributes.as_ref().and_then(|a| a.get(*k)).and_then(V::from_loro)).collect();
            for c in insert.chars() {
                plain.push(c);
                for (k, v) in vals.iter().enumerate() {
                    marks[k].push(v.clone());
                }
            }
        }
        Content { plain, marks }
    }

    /// The runs this content stands for (inverse of [`Content::from_spans`]).
    pub fn spans(&self) -> Vec<Span> {
        let chars: Vec<char> = self.plain.chars().collect();
        let mut out: Vec<Span> = Vec::new();
        let flag = |k: usize, i: usize| self.marks[k][i].is_some();
        let s_val = |k: usize, i: usize| match &self.marks[k][i] {
            Some(V::S(s)) => Some(s.clone()),
            _ => None,
        };
        for (i, &c) in chars.iter().enumerate() {
            let math = if c == PLACEHOLDER { s_val(7, i) } else { None };
            let marks = Marks {
                bold: flag(0, i),
                italic: flag(1, i),
                code: flag(2, i),
                strike: flag(3, i),
                underline: flag(4, i),
                highlight: s_val(5, i).map(|id| Highlight::ALL.into_iter().find(|h| h.id() == id).unwrap_or_default()),
                ink: s_val(8, i).and_then(|id| Ink::from_name(&id)),
                math: math.is_some(),
            };
            let link = s_val(6, i);
            if let Some(src) = math {
                out.push(Span { text: src, marks, link });
                continue;
            }
            match out.last_mut() {
                Some(l) if !l.marks.math && l.marks == marks && l.link == link => l.text.push(c),
                _ => out.push(Span { text: c.to_string(), marks, link }),
            }
        }
        out
    }

    /// The block string this content stands for: Folio inline text for a rich block, the
    /// characters for a raw one.
    pub fn to_block_text(&self, rich: bool) -> String {
        if rich { folio_core::spans_to_inline(&self.spans()) } else { self.plain.clone() }
    }
}

/// Changes with more characters than this on both sides together are given a time limit.
const SMALL_CHANGE: usize = 8 * 1024;

/// How long the search for the fewest changes may take in a bigger one, by characters and then by lines.
const DIFF_MS: f64 = 100.;

/// Make `t` say `want` changing as little of it as can be found quickly. Loro's `update` finds the fewest
/// changes, but its cost grows with the square of how many there are: replacing 500 KB with one line took
/// more than a minute. Past the limit, whole lines are compared instead of characters, and then
/// everything between the common start and end is replaced. (A diff that ran out of time has made the
/// changes it had found, each at its place, so the next one goes on from there.)
pub(crate) fn update(t: &LoroText, want: &str) -> anyhow::Result<()> {
    let failed = |e| anyhow::anyhow!("text update: {e:?}");
    let have = t.to_string();
    let (_, old, new) = changed(&have, want);
    if old == 0 && new == 0 {
        return Ok(());
    }
    if old == 0 || new == 0 || old + new <= SMALL_CHANGE {
        return t.update(want, UpdateOptions::default()).map_err(failed);
    }
    let limit = || UpdateOptions { timeout_ms: Some(DIFF_MS), ..Default::default() };
    match t.update(want, limit()) {
        Err(UpdateTimeoutError::Timeout) => {}
        r => return r.map_err(failed),
    }
    match t.update_by_line(want, limit()) {
        Err(UpdateTimeoutError::Timeout) => {}
        r => return r.map_err(failed),
    }
    let have = t.to_string();
    let (start, old, new) = changed(&have, want);
    if old > 0 {
        t.delete(start, old)?;
    }
    if new > 0 {
        t.insert(start, &want.chars().skip(start).take(new).collect::<String>())?;
    }
    Ok(())
}

/// Where two texts start to differ and how long the part that differs is in each, in characters.
fn changed(a: &str, b: &str) -> (usize, usize, usize) {
    let start: usize = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let (na, nb) = (a.chars().count() - start, b.chars().count() - start);
    let end = a.chars().rev().zip(b.chars().rev()).take(na.min(nb)).take_while(|(x, y)| x == y).count();
    (start, na - end, nb - end)
}

/// Make `t` say `want`, with the fewest changes: a character diff of the plain text
/// ([`update`]), then, per mark key, `mark`/`unmark` over the ranges whose value differs. Math marks
/// go one character at a time (see the module comment).
pub(crate) fn apply(t: &LoroText, want: &Content) -> anyhow::Result<()> {
    update(t, &want.plain)?;
    let cur = Content::read(t);
    debug_assert_eq!(cur.plain, want.plain);
    let n = want.plain.chars().count();
    for (k, key) in KEYS.iter().enumerate() {
        let (a, b) = (&cur.marks[k], &want.marks[k]);
        let mut i = 0;
        while i < n {
            if a[i] == b[i] {
                i += 1;
                continue;
            }
            let mut j = i + 1;
            if *key != "math" {
                while j < n && a[j] != b[j] && b[j] == b[i] {
                    j += 1;
                }
            }
            match &b[i] {
                Some(v) => t.mark(i..j, key, v.to_loro())?,
                None => t.unmark(i..j, key)?,
            }
            i = j;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use loro::LoroDoc;

    fn doc() -> LoroDoc {
        let d = LoroDoc::new();
        d.config_text_style(styles());
        d
    }

    #[test]
    fn block_text_round_trips_through_the_crdt() {
        let d = doc();
        let t = d.get_text("t");
        for s in [
            "plain",
            "a **bold** and *italic* [link](https://e.com/x) ==mark== =={green}g== `code` ~~s~~ <u>u</u>",
            r"formula \(x^2\) and \(x^2\)\(y\) here",
            "[mention](folio://open/p1#b2) end",
            "~={red}a **b** ==c===~ =={purple}d== [~={blue}l=~](https://e.com)",
            r"~={green}\(x\)=~",
            "",
        ] {
            apply(&t, &Content::of_block_text(s, true)).unwrap();
            d.commit();
            let back = Content::read(&t).to_block_text(true);
            assert_eq!(back, s, "{s}");
        }
    }

    /// Between a Folio that knows the letter colours and one that does not: the old one reads and
    /// edits the text without them, and they are still there for the new one.
    #[test]
    fn an_older_folio_keeps_the_letter_colours() {
        let new = doc();
        new.set_peer_id(1).unwrap();
        let tn = new.get_text("t");
        apply(&tn, &Content::of_block_text("a ~={red}red word=~ here", true)).unwrap();
        new.commit();

        let old = LoroDoc::new();
        old.set_peer_id(2).unwrap();
        let mut styles = StyleConfigMap::new();
        for k in BOOL_KEYS {
            styles.insert(k.into(), StyleConfig { expand: ExpandType::After });
        }
        for k in ["highlight", "link", "math"] {
            styles.insert(k.into(), StyleConfig { expand: ExpandType::None });
        }
        old.config_text_style(styles);
        old.import(&new.export(loro::ExportMode::Snapshot).unwrap()).unwrap();
        let to = old.get_text("t");
        assert_eq!(to.to_string(), "a red word here");
        let known = to.to_delta();
        assert!(known.iter().any(|d| matches!(d, TextDelta::Insert { insert, .. } if insert == "red word")));
        // What it does with an edit: a diff of the text and marks of the keys it knows.
        update(&to, "a red big word here!").unwrap();
        to.mark(0..1, "bold", true).unwrap();
        old.commit();
        let snapshot = old.export(loro::ExportMode::Snapshot).unwrap();
        new.import(&old.export(loro::ExportMode::updates(&new.oplog_vv())).unwrap()).unwrap();
        assert_eq!(Content::read(&tn).to_block_text(true), "**a** ~={red}red big word=~ here!");
        // Also from a whole document it saved.
        let again = doc();
        again.import(&snapshot).unwrap();
        assert_eq!(Content::read(&again.get_text("t")).to_block_text(true), "**a** ~={red}red big word=~ here!");
    }

    #[test]
    fn minimal_changes_keep_concurrent_edits() {
        let a = doc();
        a.set_peer_id(1).unwrap();
        let ta = a.get_text("t");
        apply(&ta, &Content::of_block_text("see the word here", true)).unwrap();
        a.commit();
        let b = doc();
        b.set_peer_id(2).unwrap();
        b.import(&a.export(loro::ExportMode::all_updates()).unwrap()).unwrap();
        let tb = b.get_text("t");
        // A links "word"; B types inside it.
        apply(&ta, &Content::of_block_text("see the [word](https://x) here", true)).unwrap();
        apply(&tb, &Content::of_block_text("see the woXYrd here", true)).unwrap();
        a.commit();
        b.commit();
        let (ua, ub) = (a.export(loro::ExportMode::all_updates()).unwrap(), b.export(loro::ExportMode::all_updates()).unwrap());
        a.import(&ub).unwrap();
        b.import(&ua).unwrap();
        let (sa, sb) = (Content::read(&ta).to_block_text(true), Content::read(&tb).to_block_text(true));
        assert_eq!(sa, sb);
        assert_eq!(sa, "see the [woXYrd](https://x) here");
    }

    /// Replacing a very long text (or most of it) takes no more than a moment.
    #[test]
    fn a_long_text_changes_quickly() {
        let words = |n: usize, mut x: u64| -> String {
            (0..n)
                .map(|i| {
                    x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                    if i % 60 == 59 { '\n' } else { char::from(b'a' + (x >> 40) as u8 % 26) }
                })
                .collect()
        };
        let long = words(500_000, 1);
        let kept = format!("{}A new line.\n{}", &long[..60_000], &long[60_000..]).replacen(&long[300_000..300_020], "é", 1);
        for want in ["short 😀 text".to_string(), words(400_000, 2), kept, "x\n".repeat(200_000), String::new()] {
            let d = doc();
            let t = d.get_text("t");
            update(&t, &long).unwrap();
            let start = web_time::Instant::now();
            update(&t, &want).unwrap();
            let took = start.elapsed();
            assert!(t.to_string() == want, "{} characters", want.len());
            assert!(took.as_secs() < 10, "{} characters took {took:?}", want.len());
        }
    }

    #[test]
    fn a_small_change_in_a_long_text_stays_small() {
        let d = doc();
        let t = d.get_text("t");
        let long = "The quick brown fox jumps over the lazy dog.\n".repeat(5_000);
        update(&t, &long).unwrap();
        d.commit();
        let before = d.oplog_vv();
        update(&t, &format!("> {long}end").replacen("dog.\nThe", "cat.\nThe", 1)).unwrap();
        d.commit();
        let bytes = d.export(loro::ExportMode::updates(&before)).unwrap().len();
        assert!(bytes < 1_000, "{bytes} bytes");
    }

    #[test]
    fn a_formula_is_one_character() {
        let d = doc();
        let t = d.get_text("t");
        apply(&t, &Content::of_block_text(r"a \(x+1\) b", true)).unwrap();
        assert_eq!(t.to_string().chars().count(), 5);
        // Editing the formula changes the mark, not the text.
        apply(&t, &Content::of_block_text(r"a \(x+2\) b", true)).unwrap();
        assert_eq!(t.to_string(), format!("a {PLACEHOLDER} b"));
        assert_eq!(Content::read(&t).to_block_text(true), r"a \(x+2\) b");
    }

    #[test]
    fn raw_text_has_no_marks() {
        let d = doc();
        let t = d.get_text("t");
        apply(&t, &Content::of_block_text("fn a() { *x* }", false)).unwrap();
        assert_eq!(Content::read(&t).to_block_text(false), "fn a() { *x* }");
        assert!(Content::read(&t).marks.iter().all(|m| m.iter().all(Option::is_none)));
    }
}
