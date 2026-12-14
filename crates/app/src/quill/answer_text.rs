//! An answer's text as Quill draws it: paragraphs and list items, **bold**, and the `[n]` citation markers
//! (which become clickable). Plain data so it can be tested without GPUI.

use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParaKind {
    Text,
    Bullet,
    Numbered(String),
    Heading,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Para {
    pub kind: ParaKind,
    /// The visible text (markers of bold removed; citation markers kept as «[n]»).
    pub text: String,
    pub bold: Vec<Range<usize>>,
    /// Byte range of each «[n]» marker and its number.
    pub cites: Vec<(Range<usize>, u32)>,
}

/// Split an answer into paragraphs. Never fails: unknown markdown stays as text.
pub fn parse(answer: &str) -> Vec<Para> {
    let mut out: Vec<Para> = Vec::new();
    let mut buf: Vec<String> = Vec::new();
    let flush = |buf: &mut Vec<String>, out: &mut Vec<Para>| {
        if !buf.is_empty() {
            let joined = buf.join(" ");
            out.push(inline(ParaKind::Text, joined.trim()));
            buf.clear();
        }
    };
    for raw in answer.lines() {
        let line = raw.trim();
        if line.is_empty() {
            flush(&mut buf, &mut out);
            continue;
        }
        if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).or_else(|| line.strip_prefix("• ")) {
            flush(&mut buf, &mut out);
            out.push(inline(ParaKind::Bullet, rest.trim()));
            continue;
        }
        if let Some((n, rest)) = numbered(line) {
            flush(&mut buf, &mut out);
            out.push(inline(ParaKind::Numbered(n), rest.trim()));
            continue;
        }
        let hashes = line.chars().take_while(|c| *c == '#').count();
        if (1..=4).contains(&hashes) && line[hashes..].starts_with(' ') {
            flush(&mut buf, &mut out);
            out.push(inline(ParaKind::Heading, line[hashes..].trim()));
            continue;
        }
        buf.push(line.to_string());
    }
    flush(&mut buf, &mut out);
    out
}

fn numbered(line: &str) -> Option<(String, &str)> {
    let digits = line.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 || digits > 3 {
        return None;
    }
    let rest = &line[digits..];
    let rest = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))?;
    Some((line[..digits].to_string(), rest))
}

/// Bold (`**x**`) and citation markers (`[n]`, also `[1, 2]` → «[1][2]»).
fn inline(kind: ParaKind, src: &str) -> Para {
    let mut text = String::with_capacity(src.len());
    let mut bold = Vec::new();
    let mut cites = Vec::new();
    let mut bold_start: Option<usize> = None;
    let mut rest = src;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("**") {
            match bold_start.take() {
                Some(s) => {
                    if text.len() > s {
                        bold.push(s..text.len());
                    }
                }
                None => bold_start = Some(text.len()),
            }
            rest = r;
            continue;
        }
        if rest.starts_with('[') {
            if let Some(close) = rest.find(']') {
                let inner = &rest[1..close];
                let nums: Option<Vec<u32>> = inner.split(',').map(|p| p.trim().parse::<u32>().ok().filter(|n| *n > 0 && *n < 1000)).collect();
                if let Some(nums) = nums.filter(|v| !v.is_empty()) {
                    for n in nums {
                        let s = text.len();
                        text.push_str(&format!("[{n}]"));
                        cites.push((s..text.len(), n));
                    }
                    rest = &rest[close + 1..];
                    continue;
                }
            }
        }
        let ch = rest.chars().next().unwrap_or(' ');
        text.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    // An unclosed ** (while streaming): bold to the end.
    if let Some(s) = bold_start {
        if text.len() > s {
            bold.push(s..text.len());
        }
    }
    Para { kind, text, bold, cites }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_lists_bold_and_citations() {
        let a = "Lo decidisteis el **martes** [2].\nSigue aquí.\n\n- Mover la demo [1, 3]\n2. Revisar [x] y [4]\n## Resumen";
        let p = parse(a);
        assert_eq!(p.len(), 4);
        assert_eq!(p[0].kind, ParaKind::Text);
        assert_eq!(p[0].text, "Lo decidisteis el martes [2]. Sigue aquí.");
        assert_eq!(&p[0].text[p[0].bold[0].clone()], "martes");
        assert_eq!(p[0].cites.len(), 1);
        assert_eq!(&p[0].text[p[0].cites[0].0.clone()], "[2]");
        assert_eq!(p[1].kind, ParaKind::Bullet);
        assert_eq!(p[1].text, "Mover la demo [1][3]");
        assert_eq!(p[1].cites.iter().map(|c| c.1).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(p[2].kind, ParaKind::Numbered("2".into()));
        assert_eq!(p[2].text, "Revisar [x] y [4]");
        assert_eq!(p[2].cites.len(), 1);
        assert_eq!(p[3].kind, ParaKind::Heading);
    }

    #[test]
    fn half_written_markup_does_not_break() {
        let p = parse("Esto es **impor");
        assert_eq!(p[0].text, "Esto es impor");
        assert_eq!(p[0].bold, [8..13]);
        assert_eq!(parse("Fuente [1")[0].text, "Fuente [1");
        assert!(parse("").is_empty());
    }
}
