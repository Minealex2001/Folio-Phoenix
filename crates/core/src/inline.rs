//! Folio's Markdown-inline subset parser. Never panics; unbalanced markers
//! stay literal.

use crate::{Marks, Span};

const MAX_DEPTH: usize = 32;

pub(crate) fn parse(text: &str) -> Vec<Span> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<Span> = Vec::new();
    parse_range(&chars, 0, chars.len(), Marks::default(), None, &mut out, 0);
    out
}

fn push(out: &mut Vec<Span>, text: String, marks: Marks, link: &Option<String>) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.marks == marks && last.link == *link && !marks.math {
            last.text.push_str(&text);
            return;
        }
    }
    out.push(Span {
        text,
        marks,
        link: link.clone(),
    });
}

fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation()
}

fn run_len(chars: &[char], i: usize, end: usize, c: char) -> usize {
    let mut j = i;
    while j < end && chars[j] == c {
        j += 1;
    }
    j - i
}

/// Closing backtick run of exactly `n` backticks; returns (content_end, after).
fn find_code_close(chars: &[char], start: usize, n: usize, end: usize) -> Option<(usize, usize)> {
    let mut j = start + n;
    while j < end {
        if chars[j] == '`' {
            let r = run_len(chars, j, end, '`');
            if r == n {
                return Some((j, j + r));
            }
            j += r;
        } else {
            j += 1;
        }
    }
    None
}

/// For `\(` at `i`: the index just past the closing `\)` of an inline formula `\( … \)` (on one
/// line, not blank). Inside, `\\` is skipped as a pair, so `\\)` does not close it. Same rule as
/// the editor's `markup::find_math_close`.
pub(crate) fn find_math_close(chars: &[char], i: usize, end: usize) -> Option<usize> {
    if i + 1 >= end || chars[i] != '\\' || chars[i + 1] != '(' {
        return None;
    }
    let mut j = i + 2;
    while j + 1 < end {
        match chars[j] {
            // A code span binds tighter: `\(a` b\)` is no formula.
            '\n' | '`' => return None,
            '\\' if chars[j + 1] == ')' => {
                return chars[i + 2..j].iter().any(|c| !c.is_whitespace()).then_some(j + 2);
            }
            '\\' => j += 2,
            _ => j += 1,
        }
    }
    None
}

/// If `i` starts an inline formula, an escape or a code span, the index just past it.
fn skip_special(chars: &[char], i: usize, end: usize) -> Option<usize> {
    match chars[i] {
        '\\' if find_math_close(chars, i, end).is_some() => find_math_close(chars, i, end),
        '\\' if i + 1 < end && is_punct(chars[i + 1]) => Some(i + 2),
        '`' => {
            let n = run_len(chars, i, end, '`');
            match find_code_close(chars, i, n, end) {
                Some((_, after)) => Some(after),
                None => Some(i + n),
            }
        }
        _ => None,
    }
}

fn matches_ci(chars: &[char], i: usize, end: usize, pat: &str) -> bool {
    let mut k = i;
    for p in pat.chars() {
        if k >= end || chars[k].to_ascii_lowercase() != p {
            return false;
        }
        k += 1;
    }
    true
}

/// Closer search for an emphasis run of `n` markers `m`, from `from`.
/// Returns the index where the closing markers begin.
fn find_emph_close(chars: &[char], from: usize, end: usize, m: char, n: usize) -> Option<usize> {
    let mut j = from;
    while j < end {
        if let Some(next) = skip_special(chars, j, end) {
            j = next;
            continue;
        }
        if chars[j] == m {
            let r = run_len(chars, j, end, m);
            let after = j + r;
            let usable = j > from
                && !chars[j - 1].is_whitespace()
                && (m != '_' || after >= end || !chars[after].is_alphanumeric());
            if usable {
                match n {
                    1 if r == 1 => return Some(j),
                    1 if r >= 3 => return Some(after - 1),
                    2 if r >= 2 => return Some(after - 2),
                    3 if r >= 3 => return Some(after - 3),
                    _ => {}
                }
            }
            j = after;
            continue;
        }
        j += 1;
    }
    None
}

/// For `==` at `i`: where the highlighted text starts (after `==` and an optional `{name}`) and its
/// colour, if what follows can start a highlight (not a space). Same rule as the editor's
/// `markup::highlight_open`.
pub fn highlight_open(chars: &[char], i: usize, end: usize) -> Option<(usize, crate::Highlight)> {
    let mut inner = i + 2;
    let mut colour = crate::Highlight::Yellow;
    if inner < end && chars[inner] == '{' {
        let name: String = chars[inner + 1..end].iter().take_while(|c| c.is_ascii_lowercase()).take(16).collect();
        let close = inner + 1 + name.len();
        if !name.is_empty() && close < end && chars[close] == '}' {
            colour = crate::Highlight::from_name(&name);
            inner = close + 1;
        }
    }
    (inner < end && !chars[inner].is_whitespace()).then_some((inner, colour))
}

fn find_pair_close(chars: &[char], from: usize, end: usize, c: char) -> Option<usize> {
    let mut j = from;
    while j < end {
        if let Some(next) = skip_special(chars, j, end) {
            j = next;
            continue;
        }
        if chars[j] == c && j + 1 < end && chars[j + 1] == c && j > from && !chars[j - 1].is_whitespace() {
            return Some(j);
        }
        j += 1;
    }
    None
}

fn find_u_close(chars: &[char], from: usize, end: usize) -> Option<usize> {
    let mut j = from;
    while j < end {
        if let Some(next) = skip_special(chars, j, end) {
            j = next;
            continue;
        }
        if chars[j] == '<' && matches_ci(chars, j, end, "</u>") {
            return Some(j);
        }
        j += 1;
    }
    None
}

/// For `[` at `i`: (label_end, url_text_start, url_text_end, after).
fn find_link(chars: &[char], i: usize, end: usize) -> Option<(usize, usize, usize, usize)> {
    let mut depth = 0usize;
    let mut j = i + 1;
    let mut close = None;
    while j < end {
        if let Some(next) = skip_special(chars, j, end) {
            j = next;
            continue;
        }
        match chars[j] {
            '[' => depth += 1,
            ']' => {
                if depth == 0 {
                    close = Some(j);
                    break;
                }
                depth -= 1;
            }
            _ => {}
        }
        j += 1;
    }
    let close = close?;
    if close + 1 >= end || chars[close + 1] != '(' {
        return None;
    }
    let us = close + 2;
    let mut pd = 0usize;
    let mut k = us;
    while k < end {
        match chars[k] {
            '\\' if k + 1 < end && is_punct(chars[k + 1]) => {
                k += 2;
                continue;
            }
            '(' => pd += 1,
            ')' => {
                if pd == 0 {
                    return Some((close, us, k, k + 1));
                }
                pd -= 1;
            }
            _ => {}
        }
        k += 1;
    }
    None
}

fn clean_url(raw: &[char]) -> String {
    let s: String = raw.iter().collect();
    let mut s = s.trim().to_string();
    if s.starts_with('<') {
        if let Some(p) = s.find('>') {
            s = s[1..p].to_string();
        }
    } else if let Some(p) = s.find(char::is_whitespace) {
        let rest = s[p..].trim_start();
        if rest.starts_with(['"', '\'', '(']) {
            s.truncate(p);
        }
    }
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' {
            if let Some(&n) = it.peek() {
                if is_punct(n) {
                    out.push(n);
                    it.next();
                    continue;
                }
            }
        }
        out.push(c);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn parse_range(
    chars: &[char],
    start: usize,
    end: usize,
    marks: Marks,
    link: Option<String>,
    out: &mut Vec<Span>,
    depth: usize,
) {
    let mut lit = String::new();
    let mut i = start;
    macro_rules! flush {
        () => {
            push(out, std::mem::take(&mut lit), marks, &link)
        };
    }
    if depth > MAX_DEPTH {
        let s: String = chars[start..end].iter().collect();
        push(out, s, marks, &link);
        return;
    }
    while i < end {
        let c = chars[i];
        match c {
            '\\' if find_math_close(chars, i, end).is_some() => {
                let after = find_math_close(chars, i, end).unwrap_or(i + 2);
                flush!();
                let mut m = marks;
                m.math = true;
                push(out, chars[i..after].iter().collect(), m, &link);
                i = after;
            }
            '\\' if i + 1 < end && is_punct(chars[i + 1]) => {
                lit.push(chars[i + 1]);
                i += 2;
            }
            '`' => {
                let n = run_len(chars, i, end, '`');
                if let Some((ce, after)) = find_code_close(chars, i, n, end) {
                    flush!();
                    let mut content: String = chars[i + n..ce].iter().collect();
                    if content.len() > 2
                        && content.starts_with(' ')
                        && content.ends_with(' ')
                        && content.chars().any(|c| c != ' ')
                    {
                        content = content[1..content.len() - 1].to_string();
                    }
                    let mut m = marks;
                    m.code = true;
                    push(out, content, m, &link);
                    i = after;
                } else {
                    for _ in 0..n {
                        lit.push('`');
                    }
                    i += n;
                }
            }
            '*' | '_' => {
                let k = run_len(chars, i, end, c);
                let prev_ok = c != '_' || i == 0 || !chars[i - 1].is_alphanumeric();
                let mut done = false;
                if prev_ok {
                    for n in [3usize, 2, 1] {
                        if n > k {
                            continue;
                        }
                        let inner_start = i + n;
                        if inner_start >= end || chars[inner_start].is_whitespace() {
                            continue;
                        }
                        if let Some(cs) = find_emph_close(chars, inner_start, end, c, n) {
                            flush!();
                            let mut m = marks;
                            if n >= 2 {
                                m.bold = true;
                            }
                            if n != 2 {
                                m.italic = true;
                            }
                            parse_range(chars, inner_start, cs, m, link.clone(), out, depth + 1);
                            i = cs + n;
                            done = true;
                            break;
                        }
                    }
                }
                if !done {
                    lit.push(c);
                    i += 1;
                }
            }
            '~' if i + 2 < end && chars[i + 1] == '~' && !chars[i + 2].is_whitespace() => {
                if let Some(cs) = find_pair_close(chars, i + 2, end, '~') {
                    flush!();
                    let mut m = marks;
                    m.strike = true;
                    parse_range(chars, i + 2, cs, m, link.clone(), out, depth + 1);
                    i = cs + 2;
                } else {
                    lit.push('~');
                    i += 1;
                }
            }
            '=' if i + 2 < end && chars[i + 1] == '=' && highlight_open(chars, i, end).is_some() => {
                let (inner, colour) = highlight_open(chars, i, end).unwrap_or((i + 2, crate::Highlight::Yellow));
                if let Some(cs) = find_pair_close(chars, inner, end, '=') {
                    flush!();
                    let mut m = marks;
                    m.highlight = Some(colour);
                    parse_range(chars, inner, cs, m, link.clone(), out, depth + 1);
                    i = cs + 2;
                } else {
                    lit.push('=');
                    i += 1;
                }
            }
            '<' if matches_ci(chars, i, end, "<u>") => {
                if let Some(cs) = find_u_close(chars, i + 3, end).filter(|&cs| cs > i + 3) {
                    flush!();
                    let mut m = marks;
                    m.underline = true;
                    parse_range(chars, i + 3, cs, m, link.clone(), out, depth + 1);
                    i = cs + 4;
                } else {
                    lit.push('<');
                    i += 1;
                }
            }
            '[' if link.is_none() => {
                if let Some((le, us, ue, after)) = find_link(chars, i, end) {
                    flush!();
                    let url = clean_url(&chars[us..ue]);
                    let target = if url.is_empty() { None } else { Some(url) };
                    if le == i + 1 {
                        if let Some(u) = target {
                            push(out, u.clone(), marks, &Some(u));
                        }
                    } else {
                        parse_range(chars, i + 1, le, marks, target, out, depth + 1);
                    }
                    i = after;
                } else {
                    lit.push('[');
                    i += 1;
                }
            }
            _ => {
                lit.push(c);
                i += 1;
            }
        }
    }
    flush!();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maths(text: &str) -> Vec<String> {
        parse(text).into_iter().filter(|s| s.marks.math).map(|s| s.text).collect()
    }

    #[test]
    fn highlight_pairs() {
        let s = parse("a ==hola **x**== b");
        let hl: String = s.iter().filter(|s| s.marks.highlight.is_some()).map(|s| s.text.as_str()).collect();
        assert_eq!(hl, "hola x");
        assert!(s.iter().any(|s| s.marks.highlight == Some(crate::Highlight::Yellow) && s.marks.bold));
        // Colours: `=={name}`; unknown names are yellow; `{…}` that is no name is text.
        for h in crate::Highlight::ALL {
            let t = format!("a {}x y== b", h.opener());
            let s = parse(&t);
            assert_eq!(s.iter().find(|s| s.marks.highlight.is_some()).map(|s| (s.text.as_str(), s.marks.highlight)), Some(("x y", Some(h))), "{t}");
        }
        assert_eq!(parse("=={violeta}v==")[0].marks.highlight, Some(crate::Highlight::Yellow));
        assert_eq!(parse("=={violeta}v==")[0].text, "v");
        assert_eq!(parse("=={x y}z==")[0].text, "{x y}z");
        assert!(parse("=={green} x==").iter().all(|s| s.marks.highlight.is_none()));
        // Nearest colour of foreign highlights.
        use crate::Highlight as H;
        assert_eq!(H::from_css("#FFF3A3A6"), Some(H::Yellow));
        assert_eq!(H::from_css("#BBFABBA6;"), Some(H::Green));
        assert_eq!(H::from_css("#FF5582"), Some(H::Pink));
        assert_eq!(H::from_css("#ABF7F7A6"), Some(H::Blue));
        assert_eq!(H::from_css("rgba(255, 184, 108, 0.6)"), Some(H::Orange));
        assert_eq!(H::from_css("#CACFD9"), Some(H::Yellow));
        assert_eq!(H::from_css("#006400"), Some(H::Green));
        assert_eq!(H::from_css("nope"), None);
        // Comparisons and unbalanced pairs stay literal.
        for t in ["a == b", "x ==y", "== y==", "a ==b ==", "`==c==`"] {
            assert!(parse(t).iter().all(|s| s.marks.highlight.is_none()), "{t}");
        }
        assert_eq!(parse("a == b").iter().map(|s| s.text.as_str()).collect::<String>(), "a == b");
    }

    #[test]
    fn inline_maths_are_whole_spans() {
        assert_eq!(maths(r"a \(x^2\) b"), [r"\(x^2\)"]);
        // One that would close inside a code span is no formula.
        assert!(maths(r"\(x + `\(no\)`").is_empty());
        // Several on a line, side by side: never merged.
        assert_eq!(maths(r"\(a\)\(b\) y \(c\)"), [r"\(a\)", r"\(b\)", r"\(c\)"]);
        // `\\` inside is a pair: `\\)` does not close.
        assert_eq!(maths(r"\(a \\ b\)"), [r"\(a \\ b\)"]);
        assert!(maths(r"\(a\\)").is_empty());
        // Unclosed, blank, across a line break, escaped backslash: not maths (escapes as before).
        assert!(maths(r"\(x").is_empty());
        assert_eq!(parse(r"\(x").iter().map(|s| s.text.as_str()).collect::<String>(), "(x");
        assert!(maths(r"\( \)").is_empty());
        assert!(maths("\\(a\nb\\)").is_empty());
        assert!(maths(r"\\(x\)").is_empty());
        // Inside code it is code.
        assert!(maths(r"`\(x\)`").is_empty());
        // Mixed with bold and links: the formula keeps the marks around it and hides its `*`.
        let s = parse(r"**b \(a*b*c\) d** [l \(y\)](u)");
        let m: Vec<_> = s.iter().filter(|s| s.marks.math).collect();
        assert_eq!(m.len(), 2);
        assert!(m[0].marks.bold && m[0].text == r"\(a*b*c\)");
        assert_eq!(m[1].link.as_deref(), Some("u"));
        // A `]` inside a formula does not end a link label.
        let s = parse(r"[x \(]\) y](u)");
        assert!(s.iter().all(|s| s.link.as_deref() == Some("u")), "{s:?}");
    }
}
