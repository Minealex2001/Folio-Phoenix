//! Folio's inline Markdown (the block `text`): writing formatted runs back into it, and rewriting
//! the link addresses inside it.

use folio_core::{Marks, Span, parse_inline};

/// Folio inline text for `spans`. The plain spelling is used when Folio reads it back as the same
/// runs; otherwise the markup characters inside the text are escaped.
pub fn to_folio(spans: &[Span]) -> String {
    let spans = merge(spans);
    let plain = write(&spans, false);
    if same(&parse_inline(&plain), &spans) {
        return plain;
    }
    let esc = write(&spans, true);
    if same(&parse_inline(&esc), &spans) {
        return esc;
    }
    // Emphasis cannot start or end on a space (`**b* c***`): move the spaces at the edges of a
    // run out to the marks its neighbours share. Only the spaces change formatting.
    let shifted = merge(&shift_spaces(&spans));
    let plain = write(&shifted, false);
    if same(&parse_inline(&plain), &shifted) { plain } else { write(&shifted, true) }
}

fn common(a: &Marks, b: &Marks) -> Marks {
    Marks { bold: a.bold && b.bold, italic: a.italic && b.italic, strike: a.strike && b.strike, underline: a.underline && b.underline, highlight: a.highlight && b.highlight, code: false, math: false }
}

fn shift_spaces(spans: &[Span]) -> Vec<Span> {
    let none = Marks::default();
    let mut out = Vec::new();
    for (i, s) in spans.iter().enumerate() {
        if s.marks.code || s.marks.math || s.marks == none {
            out.push(s.clone());
            continue;
        }
        let prev = if i > 0 && spans[i - 1].link == s.link { spans[i - 1].marks } else { none };
        let next = spans.get(i + 1).filter(|n| n.link == s.link).map(|n| n.marks).unwrap_or(none);
        let body = s.text.trim_start();
        let lead = &s.text[..s.text.len() - body.len()];
        let mid = body.trim_end();
        let tail = &body[mid.len()..];
        for (t, m) in [(lead, common(&prev, &s.marks)), (mid, s.marks), (tail, common(&s.marks, &next))] {
            if !t.is_empty() {
                out.push(Span { text: t.to_string(), marks: m, link: s.link.clone() });
            }
        }
    }
    out
}

fn merge(spans: &[Span]) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    for s in spans {
        if s.text.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(l) if l.marks == s.marks && l.link == s.link => l.text.push_str(&s.text),
            _ => out.push(s.clone()),
        }
    }
    out
}

fn same(a: &[Span], b: &[Span]) -> bool {
    merge(a) == merge(b)
}

#[derive(Clone, Copy, PartialEq)]
enum M {
    Bold,
    Italic,
    Strike,
    Mark,
    Under,
}

fn has(m: &Marks, k: M) -> bool {
    match k {
        M::Bold => m.bold,
        M::Italic => m.italic,
        M::Strike => m.strike,
        M::Mark => m.highlight,
        M::Under => m.underline,
    }
}

fn open(k: M) -> &'static str {
    match k {
        M::Bold => "**",
        M::Italic => "*",
        M::Strike => "~~",
        M::Mark => "==",
        M::Under => "<u>",
    }
}

fn close(k: M) -> &'static str {
    match k {
        M::Under => "</u>",
        other => open(other),
    }
}

fn escape(t: &str) -> String {
    let mut o = String::with_capacity(t.len());
    for c in t.chars() {
        if matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '~' | '=' | '<') {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

fn code(t: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in t.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat(longest + 1);
    let pad = if t.starts_with('`') || t.ends_with('`') { " " } else { "" };
    format!("{fence}{pad}{t}{pad}{fence}")
}

fn write(spans: &[Span], esc: bool) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < spans.len() {
        let link = spans[i].link.clone();
        let mut j = i;
        while j < spans.len() && spans[j].link == link {
            j += 1;
        }
        let inner = write_marks(&spans[i..j], esc);
        match link {
            Some(url) => {
                out.push('[');
                out.push_str(&inner);
                out.push_str("](");
                out.push_str(&url);
                out.push(')');
            }
            None => out.push_str(&inner),
        }
        i = j;
    }
    out
}

fn write_marks(spans: &[Span], esc: bool) -> String {
    let mut out = String::new();
    let mut stack: Vec<M> = Vec::new();
    for s in spans {
        while stack.iter().any(|k| !has(&s.marks, *k)) {
            let k = stack.pop().unwrap();
            out.push_str(close(k));
        }
        for k in [M::Bold, M::Italic, M::Strike, M::Mark, M::Under] {
            if has(&s.marks, k) && !stack.contains(&k) {
                out.push_str(open(k));
                stack.push(k);
            }
        }
        if s.marks.math {
            // The formula's source as written (\( … \)): escaping it would turn it into text.
            out.push_str(&s.text);
        } else if s.marks.code {
            out.push_str(&code(&s.text));
        } else if esc {
            out.push_str(&escape(&s.text));
        } else {
            out.push_str(&s.text);
        }
    }
    while let Some(k) = stack.pop() {
        out.push_str(close(k));
    }
    out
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
        assert_eq!(merge(&parse_inline(&t)), merge(&shift_spaces(&spans)), "{t}");
        assert_eq!(plain(&t), "a b cd");
        // Literal markup characters stay plain when Folio would read them as text anyway.
        assert_eq!(to_folio(&[sp("2*3 = 6", false, false, None)]), "2*3 = 6");
        // ...and are escaped when it would not.
        let t = to_folio(&[sp("*no italic*", false, false, None)]);
        assert_eq!(plain(&t), "*no italic*");
    }

    #[test]
    fn writes_highlight() {
        let hl = Span { text: "hola".into(), marks: Marks { highlight: true, bold: true, ..Default::default() }, link: None };
        let t = to_folio(&[sp("di ", false, false, None), hl.clone()]);
        assert_eq!(t, "di **==hola==**");
        assert_eq!(merge(&parse_inline(&t)), vec![sp("di ", false, false, None), hl]);
        // A literal `==x==` is escaped.
        assert_eq!(plain(&to_folio(&[sp("==x==", false, false, None)])), "==x==");
    }

    #[test]
    fn rewrites_link_addresses_but_not_code() {
        let t = "see [a](folio://open/x) and `[b](folio://open/y)` and [c](q(1))";
        let r = rewrite_links(t, |u| u.starts_with("folio://").then(|| "A.md".to_string()));
        assert_eq!(r, "see [a](A.md) and `[b](folio://open/y)` and [c](q(1))");
    }
}
