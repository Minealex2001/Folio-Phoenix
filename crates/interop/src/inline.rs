//! Folio's inline Markdown (the block `text`): writing formatted runs back into it, and rewriting
//! the link addresses inside it.

use folio_core::{Highlight, Span, parse_inline};
#[cfg(test)]
use folio_core::{Marks, merge_spans as merge};

/// Folio inline text for `spans`. The plain spelling is used when Folio reads it back as the same
/// runs; otherwise the markup characters inside the text are escaped. (The writer lives in
/// `folio_core::spans_to_inline`, so the store can use it too.)
pub fn to_folio(spans: &[Span]) -> String {
    folio_core::spans_to_inline(spans)
}

/// A block text for a Markdown file: the same, except that highlights in a colour other than yellow
/// (`=={green}…==`, which only Folio reads) are written as `<mark style="background: #RRGGBBA6;">…</mark>`,
/// the way Obsidian's Highlightr plugin writes them. Yellow stays `==…==`.
pub fn to_markdown(text: &str) -> String {
    let spans = parse_inline(text);
    if !spans.iter().any(|s| s.marks.highlight.is_some_and(|h| h != Highlight::Yellow)) {
        return text.to_string();
    }
    folio_core::spans_to_markdown_inline(&spans)
}

/// `md` without the markers of its letter colours (`~={red}a=~` is `a`): for a text file.
pub(crate) fn without_inks(md: &str) -> std::borrow::Cow<'_, str> {
    if !md.contains("~={") {
        return md.into();
    }
    let chars: Vec<char> = md.chars().collect();
    let mut out = String::with_capacity(md.len());
    let (mut i, mut close) = (0, None);
    while i < chars.len() {
        if close == Some(i) {
            i += 2;
            close = None;
        } else if chars[i] == '\\' {
            out.extend(chars[i..].iter().take(2));
            i += 2;
        } else if let Some((inner, after)) = folio_core::ink_open(&chars, i, chars.len()).and_then(|(inner, _)| Some((inner, folio_core::skip_ink(&chars, i, chars.len())?))) {
            close = Some(after - 2);
            i = inner;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out.into()
}

/// Rewrite every `](address)` of a Folio inline text. `f` returns the new address or `None` to keep
/// it. Code spans are left alone.
pub fn rewrite_links(text: &str, mut f: impl FnMut(&str) -> Option<String>) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut last = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'`' => {
                let n = b[i..].iter().take_while(|&&c| c == b'`').count();
                let fence = &text[i..i + n];
                match text[i + n..].find(fence) {
                    Some(p) => i = i + n + p + n,
                    None => i += n,
                }
            }
            b']' if b.get(i + 1) == Some(&b'(') => {
                let start = i + 2;
                let mut depth = 1;
                let mut k = start;
                while k < b.len() {
                    match b[k] {
                        b'\\' => k += 1,
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    k += 1;
                }
                if k >= b.len() {
                    break;
                }
                if let Some(new) = f(&text[start..k]) {
                    out.push_str(&text[last..start]);
                    out.push_str(&new);
                    last = k;
                }
                i = k + 1;
            }
            _ => i += 1,
        }
    }
    out.push_str(&text[last.min(text.len())..]);
    out
}

/// The displayed text of a Folio inline text (markup removed).
pub fn plain(text: &str) -> String {
    parse_inline(text).into_iter().map(|s| s.text).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sp(t: &str, b: bool, i: bool, link: Option<&str>) -> Span {
        Span { text: t.into(), marks: Marks { bold: b, italic: i, ..Default::default() }, link: link.map(Into::into) }
    }

    #[test]
    fn writes_runs_that_read_back_the_same() {
        let spans = vec![sp("a ", false, false, None), sp("b", true, false, None), sp(" c", true, true, None), sp("d", false, false, Some("https://x.org"))];
        let t = to_folio(&spans);
        // Only the space before "c" loses its italic (emphasis cannot start on a space).
        let mut want = spans.clone();
        want[2].text = "c".into();
        want.insert(2, sp(" ", true, false, None));
        assert_eq!(merge(&parse_inline(&t)), merge(&want), "{t}");
        assert_eq!(plain(&t), "a b cd");
        // Literal markup characters stay plain when Folio would read them as text anyway.
        assert_eq!(to_folio(&[sp("2*3 = 6", false, false, None)]), "2*3 = 6");
        // ...and are escaped when it would not.
        let t = to_folio(&[sp("*no italic*", false, false, None)]);
        assert_eq!(plain(&t), "*no italic*");
    }

    #[test]
    fn writes_highlight() {
        let hl = |h: Highlight| Span { text: "hola".into(), marks: Marks { highlight: Some(h), bold: true, ..Default::default() }, link: None };
        let t = to_folio(&[sp("di ", false, false, None), hl(Highlight::Yellow)]);
        assert_eq!(t, "di **==hola==**");
        assert_eq!(merge(&parse_inline(&t)), vec![sp("di ", false, false, None), hl(Highlight::Yellow)]);
        // Every colour round-trips; two colours side by side stay two highlights.
        for h in Highlight::ALL {
            let t = to_folio(&[sp("di ", false, false, None), hl(h)]);
            assert_eq!(merge(&parse_inline(&t)), vec![sp("di ", false, false, None), hl(h)], "{t}");
        }
        let two = [Span { text: "a".into(), marks: Marks { highlight: Some(Highlight::Green), ..Default::default() }, link: None }, Span { text: "b".into(), marks: Marks { highlight: Some(Highlight::Pink), ..Default::default() }, link: None }];
        assert_eq!(to_folio(&two), "=={green}a===={pink}b==");
        assert_eq!(merge(&parse_inline(&to_folio(&two))), two.to_vec());
        // For a Markdown file: yellow stays `==`, the others go to Highlightr's `<mark style=…>`.
        assert_eq!(to_markdown("a ==y== =={green}g== b"), "a ==y== <mark style=\"background: #BBFABBA6;\">g</mark> b");
        assert_eq!(to_markdown("sin ==nada== más"), "sin ==nada== más");
        // A literal `==x==` is escaped.
        assert_eq!(plain(&to_folio(&[sp("==x==", false, false, None)])), "==x==");
    }

    #[test]
    fn letter_colours_stay_in_markdown() {
        for t in ["~={red}a **b**=~ c", "=={red}~={blue}x=~=="] {
            let md = to_markdown(t);
            assert!(md.contains("=~") && md.contains(&t[t.find("~={").unwrap()..][..6]), "{md}");
        }
        assert_eq!(without_inks(r"~={red}a *b*=~ `~={red}c=~`"), r"a *b* `~={red}c=~`".replace("~={red}c=~", "c"));
    }

    #[test]
    fn rewrites_link_addresses_but_not_code() {
        let t = "see [a](folio://open/x) and `[b](folio://open/y)` and [c](q(1))";
        let r = rewrite_links(t, |u| u.starts_with("folio://").then(|| "A.md".to_string()));
        assert_eq!(r, "see [a](A.md) and `[b](folio://open/y)` and [c](q(1))");
    }
}
