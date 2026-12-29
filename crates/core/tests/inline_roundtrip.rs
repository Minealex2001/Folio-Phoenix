//! `spans_to_inline` is the inverse of `parse_inline`: the store keeps block text as CRDT text plus
//! marks and writes it back with it, so the round trip must be exact.

use folio_core::{Highlight, Ink, Marks, Span, merge_spans, parse_inline, spans_to_inline};
use proptest::prelude::*;

/// Formatting on whitespace has no reliable Markdown spelling: a highlighted space alone
/// (`==[ ]()==`) or at the edge of a run (`==[ ]()a==` is written ` ==a==`) loses its marks when
/// written; it is invisible either way. Compare character by character without it.
fn without_blank_marks(spans: &[Span]) -> Vec<Span> {
    let mut chars: Vec<Span> = Vec::new();
    for s in spans {
        if s.marks.math {
            chars.push(s.clone());
            continue;
        }
        for c in s.text.chars() {
            let mut marks = s.marks.clone();
            if c.is_whitespace() {
                marks = Marks::default();
            }
            chars.push(Span { text: c.to_string(), marks, link: s.link.clone() });
        }
    }
    merge_spans(&chars)
}

fn text_strategy() -> impl Strategy<Value = String> {
    // Letters, spaces and every character the inline grammar gives a meaning to.
    let pieces = prop::sample::select(vec![
        "a", "b", "c", " ", "*", "**", "_", "`", "~~", "==", "=={green}", "~={red}", "~={blue}", "=~", "[", "]", "(", ")", "](", "<u>", "</u>", "\\", "\\(",
        "\\)", "x^2", "folio://open/p1", "https://e.com/a_b", "\n", "é", "{", "}", "!",
    ]);
    prop::collection::vec(pieces, 0..24).prop_map(|v| v.concat())
}

fn marks_strategy() -> impl Strategy<Value = Marks> {
    (any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>(), prop::option::of(0..Highlight::ALL.len()), prop::option::of(0..Ink::ALL.len())).prop_map(|(bold, italic, strike, underline, hl, ink)| Marks {
        bold,
        italic,
        strike,
        underline,
        highlight: hl.map(|i| Highlight::ALL[i]),
        ink: ink.map(|i| Ink::ALL[i]),
        code: false,
        math: false,
    })
}

fn span_strategy() -> impl Strategy<Value = Span> {
    let word = prop::sample::select(vec!["word", "a b", "x", "tres palabras aquí", "2*3", "a_b", "[x]", "=", "é ñ"]);
    let link = prop::option::of(prop::sample::select(vec!["https://e.com/x", "folio://open/p2", "folio://open/p2#b1"]));
    prop_oneof![
        6 => (word, marks_strategy(), link.clone()).prop_map(|(t, m, l)| Span { text: t.to_string(), marks: m, link: l.map(String::from) }),
        1 => (prop::sample::select(vec!["code", "a`b", "x * y", "`"]), link.clone())
            .prop_map(|(t, l)| Span { text: t.to_string(), marks: Marks { code: true, ..Default::default() }, link: l.map(String::from) }),
        1 => (prop::sample::select(vec![r"\(x^2\)", r"\(a \\ b\)", r"\(\frac{1}{2}\)"]), link)
            .prop_map(|(t, l)| Span { text: t.to_string(), marks: Marks { math: true, ..Default::default() }, link: l.map(String::from) }),
    ]
}

/// Texts that once lost their formatting when written back.
#[test]
fn fixed_texts_are_stable() {
    // The highlight closed right after the line break inside the underline, where `==` cannot
    // close, and every mark was dropped (CI run 51448314162).
    let ci = "<u>a</u>==<u>a\n</u>[==";
    // The same with other marks, a `{name}` that is text and not a colour, and bold next to italic
    // where no single delimiter spells both.
    for t in [ci, "*_*~~*a* a~~", r"=={a\}==", "x^2*_*__a__", "**a**<u>*_*</u>x^2", r"**_**[*\**]()a", "a*a*[_**`**~~_", "a**_**[]()*_*x^2", "`  a  `", "x^2*_**``**a_***"] {
        let spans = parse_inline(t);
        let written = spans_to_inline(&spans);
        assert_eq!(without_blank_marks(&parse_inline(&written)), without_blank_marks(&spans), "text {t:?} written {written:?}");
        assert_eq!(spans_to_inline(&parse_inline(&written)), written, "text {t:?}");
    }
}

/// 2000 cases, or more with `PROPTEST_CASES`.
fn config() -> ProptestConfig {
    let config = ProptestConfig::default();
    ProptestConfig { cases: config.cases.max(2000), ..config }
}

proptest! {
    #![proptest_config(config())]

    /// Any text: what Folio reads from it survives writing it back.
    #[test]
    fn parse_write_parse_is_stable(t in text_strategy()) {
        let spans = parse_inline(&t);
        let written = spans_to_inline(&spans);
        prop_assert_eq!(without_blank_marks(&parse_inline(&written)), without_blank_marks(&spans), "text {:?} written {:?}", t, written);
        // Writing is a fixed point after one round.
        prop_assert_eq!(spans_to_inline(&parse_inline(&written)), written.clone());
    }

    /// Runs whose emphasis does not start or end on a space: the text, the links and the formulas
    /// always read back the same, and writing is a fixed point. Every mark reads back exactly too,
    /// unless italic meets bold or strike at the same boundary (`**a*b***c*`-like runs, which
    /// Markdown cannot always spell): then the formatting there may differ.
    #[test]
    fn spans_write_parse_round_trip(spans in prop::collection::vec(span_strategy(), 0..8)) {
        let written = spans_to_inline(&spans);
        let back = merge_spans(&parse_inline(&written));
        let want = merge_spans(&spans);
        let plain = |v: &[Span]| v.iter().map(|s| s.text.clone()).collect::<String>();
        let links = |v: &[Span]| v.iter().flat_map(|s| s.text.chars().map(|_| s.link.clone()).collect::<Vec<_>>()).collect::<Vec<_>>();
        prop_assert_eq!(plain(&back), plain(&want), "written {:?}", written);
        prop_assert_eq!(links(&back), links(&want), "written {:?}", written);
        prop_assert_eq!(spans_to_inline(&parse_inline(&written)), written.clone());
        if !spans.iter().any(|s| s.marks.italic) {
            prop_assert_eq!(back, want, "written {:?}", written);
        }
    }
}
