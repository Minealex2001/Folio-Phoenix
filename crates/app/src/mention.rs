//! `@` mentions of pages. Pure logic, no GPUI types.
//!
//! # Stored format (identical to the Flutter app)
//!
//! `[@Título](folio://open/<pageId>) ` as written by
//! `_applyInlineMentionChoice` in `lib/features/workspace/editor/block_editor/block_editor_state.dart`
//! (note the trailing space) with the URI of `folioPageLinkUri` in `lib/data/folio_internal_link.dart`:
//! `folio://open/` + `Uri.encodeComponent(pageId)`. An untitled page is written as `@Sin título`.
//! Reading follows `folioPageIdFromFolioUri`: scheme `folio`, host `open`, exactly one path
//! segment, percent-decoded.
//!
//! The label inside the brackets is only a cache of the title at the time of writing; when the
//! page is shown the live title replaces it (see [`substitute`]), so a rename is followed
//! without touching the stored text.

use folio_i18n::tr;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use crate::model::InlineRun;
use crate::slash::fold;

/// Most characters between the `@` and the caret before the menu gives up.
const MAX_QUERY: usize = 40;
/// Entries the menu shows at most.
pub const MAX_HITS: usize = 40;

/// One page of the notebook, as the mention menu and the chips know it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    /// As stored (may be empty).
    pub title: String,
    pub emoji: Option<String>,
    /// `fold(title)`, computed once so a keystroke does not fold thousands of titles.
    folded: String,
}

impl Entry {
    pub fn new(id: impl Into<String>, title: impl Into<String>, emoji: Option<String>) -> Self {
        let title = title.into();
        let shown = if title.trim().is_empty() { folio_i18n::tr_static!("common-untitled") } else { title.trim() };
        Self { id: id.into(), folded: fold(shown), title, emoji }
    }

    /// What the UI calls the page.
    pub fn display_title(&self) -> &str {
        if self.title.trim().is_empty() { folio_i18n::tr_static!("common-untitled") } else { self.title.trim() }
    }
}

/// The non-trashed pages of the open notebook. Cheap to share (`Arc`) with a background search.
#[derive(Default, Debug)]
pub struct Directory {
    entries: Vec<Entry>,
    by_id: HashMap<String, usize>,
}

/// What the menu shows for one match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub id: String,
    pub title: String,
    pub emoji: Option<String>,
}

impl Directory {
    pub fn new(entries: Vec<Entry>) -> Self {
        let by_id = entries.iter().enumerate().map(|(i, e)| (e.id.clone(), i)).collect();
        Self { entries, by_id }
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.by_id.get(id).map(|&i| &self.entries[i])
    }

    /// Pages whose title contains `query` (accents and case ignored), best first: exact, then
    /// prefix, then contains; ties alphabetical (the old app's order). At most `limit`.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        let q = fold(query.trim());
        let mut hits: Vec<(u8, &Entry)> = self
            .entries
            .iter()
            .filter_map(|e| {
                if q.is_empty() {
                    Some((0, e))
                } else if e.folded == q {
                    Some((0, e))
                } else if e.folded.starts_with(&q) {
                    Some((1, e))
                } else if e.folded.contains(&q) {
                    Some((2, e))
                } else {
                    None
                }
            })
            .collect();
        let key = |&(s, e): &(u8, &Entry)| (s, e.folded.clone());
        if hits.len() > limit {
            // Only the best `limit` need ordering.
            hits.select_nth_unstable_by_key(limit, key);
            hits.truncate(limit);
        }
        hits.sort_by_key(key);
        hits.into_iter().map(|(_, e)| Hit { id: e.id.clone(), title: e.title.clone(), emoji: e.emoji.clone() }).collect()
    }
}

/// A `@` that starts a mention and ends at `caret`: the byte offset of the `@` and the text typed
/// after it. The `@` must start the text or follow whitespace (so e-mail addresses do not open
/// the menu); the query may hold spaces (titles do) but no line break or bracket.
///
/// Difference from the Flutter app: there the query cannot contain a space at all.
pub fn trigger(text: &str, caret: usize) -> Option<(usize, String)> {
    let caret = caret.min(text.len());
    if !text.is_char_boundary(caret) {
        return None;
    }
    let before = &text[..caret];
    let mut chars = 0;
    for (i, c) in before.char_indices().rev() {
        match c {
            '@' => {
                let ok_start = before[..i].chars().next_back().is_none_or(char::is_whitespace);
                let query = &before[i + 1..];
                if !ok_start || query.starts_with(char::is_whitespace) {
                    return None;
                }
                return Some((i, query.to_string()));
            }
            '\n' | '\r' | '[' | ']' | '(' | ')' => return None,
            _ => {}
        }
        chars += 1;
        if chars > MAX_QUERY {
            return None;
        }
    }
    None
}

/// `Uri.encodeComponent` of Dart: everything but `A-Z a-z 0-9 - _ . ! ~ * ' ( )` is escaped.
pub(crate) fn encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(crate) fn decode_component(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `folio://open/<id>` for a page id.
pub fn page_uri(page_id: &str) -> String {
    format!("folio://open/{}", encode_component(page_id))
}

/// The page id of a `folio://open/<id>` address (`folioPageIdFromFolioUri`), else `None`.
pub fn page_id_of(href: &str) -> Option<String> {
    let h = href.trim();
    let rest = h.get(..13).filter(|p| p.eq_ignore_ascii_case("folio://open/")).map(|_| &h[13..])?;
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    if rest.is_empty() || rest.contains('/') {
        return None;
    }
    decode_component(rest)
}

/// `folio://open/<page>#<block>`: a link to one block of a page (a heading too: no separate syntax).
pub fn block_uri(page_id: &str, block_id: &str) -> String {
    format!("{}#{}", page_uri(page_id), encode_component(block_id))
}

/// The page and, for a link to one of its blocks, the block of a `folio://open/…` address.
pub fn target_of(href: &str) -> Option<(String, Option<String>)> {
    let page = page_id_of(href)?;
    let block = href.trim().split_once('#').map(|(_, b)| b).filter(|b| !b.is_empty()).and_then(decode_component);
    Some((page, block))
}

/// The label a pasted block link gets: «Página › start of the block…» (the block's plain text, cut).
pub fn block_label(page_title: &str, block_text: &str) -> String {
    const MAX: usize = 40;
    let page = if page_title.trim().is_empty() { folio_i18n::tr_static!("common-untitled") } else { page_title.trim() };
    let text: String = block_text.split_whitespace().collect::<Vec<_>>().join(" ");
    let part = match text.char_indices().nth(MAX) {
        Some((i, _)) => format!("{}…", text[..i].trim_end()),
        None if text.is_empty() => folio_i18n::tr!("views-mention-block").to_string(),
        None => text,
    };
    format!("{page} › {part}")
}

/// `Título#parte` or `Título › parte` in the `@` menu: (page part, block part). `None`: a plain page query.
pub fn split_block_query(q: &str) -> Option<(&str, &str)> {
    let i = q.find(['#', '›'])?;
    let c = q[i..].chars().next()?;
    let page = q[..i].trim();
    (!page.is_empty()).then(|| (page, q[i + c.len_utf8()..].trim()))
}

/// A block the `@` menu offers once a page is chosen with `#`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockHit {
    pub id: String,
    /// Its text on one line, without marks.
    pub text: String,
    /// 1..=3 for a heading.
    pub heading: Option<u8>,
}

/// The blocks of a page the `@` menu offers for `q` (in page order, headings and text blocks only: a canvas or a
/// table has no line to show), at most [`MAX_HITS`] × 3.
pub fn block_choices(blocks: &[folio_core::Block], q: &str) -> Vec<BlockHit> {
    let q = crate::slash::fold(q);
    blocks
        .iter()
        .filter(|b| !b.id.is_empty() && !b.text.trim_start().starts_with(['{', '[']))
        .filter_map(|b| {
            let text = crate::tasks::plain_text(&b.text).split_whitespace().collect::<Vec<_>>().join(" ");
            let ok = !text.is_empty() && (q.is_empty() || crate::slash::fold(&text).contains(&q));
            ok.then(|| BlockHit { id: b.id.clone(), text, heading: crate::page_embed_data::heading_level(&b.kind) })
        })
        .take(MAX_HITS * 3)
        .collect()
}

/// The Markdown a chosen page is stored as, trailing space included.
pub fn markdown(title: &str, page_id: &str) -> String {
    let t = title.trim();
    let label = format!("@{}", if t.is_empty() { tr!("common-untitled") } else { t.to_string() });
    format!("[{label}]({}) ", page_uri(page_id))
}

/// A mention inside a displayed text after the live titles were substituted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionSpan {
    /// Where the label was in the displayed text of the stored Markdown.
    pub orig: Range<usize>,
    /// Where the chip text is in the displayed text that is drawn.
    pub new: Range<usize>,
    pub page: String,
    /// A link to this block of the page (it keeps its own label: the page's title alone would not say which).
    pub block: Option<String>,
    /// The page is not in the notebook (deleted or in the trash).
    pub missing: bool,
}

/// What a block shows with the live titles in: display text, runs with shifted ranges and the
/// mention spans. With no mentions (the usual case) the inputs are returned untouched.
pub fn substitute(
    display: &Arc<str>,
    runs: &[InlineRun],
    dir: Option<&Directory>,
) -> (Arc<str>, Vec<InlineRun>, Vec<MentionSpan>) {
    if !runs.iter().any(|r| r.mention.is_some()) {
        return (display.clone(), runs.to_vec(), Vec::new());
    }
    let mut out = String::with_capacity(display.len() + 16);
    let mut new_runs = Vec::with_capacity(runs.len());
    let mut spans = Vec::new();
    let mut at = 0;
    for r in runs {
        out.push_str(&display[at..r.range.start]);
        let start = out.len();
        match r.mention.as_deref() {
            Some(id) => {
                let entry = dir.and_then(|d| d.get(id));
                match (dir, entry) {
                    (Some(_), Some(_)) if r.block.is_some() => out.push_str(&display[r.range.clone()]),
                    (Some(_), Some(e)) => match folio_core::icon::text(e.emoji.as_deref()) {
                        Some(em) => out.push_str(&format!("{em} {}", e.display_title())),
                        None => out.push_str(&format!("@{}", e.display_title())),
                    },
                    _ => out.push_str(&display[r.range.clone()]),
                }
                let missing = dir.is_some() && entry.is_none();
                spans.push(MentionSpan { orig: r.range.clone(), new: start..out.len(), page: id.to_string(), block: r.block.clone(), missing });
            }
            None => out.push_str(&display[r.range.clone()]),
        }
        let mut nr = r.clone();
        nr.range = start..out.len();
        new_runs.push(nr);
        at = r.range.end;
    }
    out.push_str(&display[at..]);
    (Arc::from(out), new_runs, spans)
}

/// The mention under a character index of the drawn text.
pub fn hit(spans: &[MentionSpan], idx: usize) -> Option<&MentionSpan> {
    spans.iter().find(|s| idx >= s.new.start && idx < s.new.end)
}

/// Index in the stored display text for an index of the drawn text (a click in a chip lands at
/// the start of the label).
pub fn map_back(spans: &[MentionSpan], idx: usize) -> usize {
    let mut delta: isize = 0;
    for s in spans {
        if idx >= s.new.end {
            delta += s.new.len() as isize - s.orig.len() as isize;
        } else if idx >= s.new.start {
            return s.orig.start;
        } else {
            break;
        }
    }
    (idx as isize - delta).max(0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::Marks;

    fn dir() -> Directory {
        Directory::new(vec![
            Entry::new("a", "Plan de viaje", Some("✈".into())),
            Entry::new("b", "Viaje a Madrid", None),
            Entry::new("c", "Ideas", None),
            Entry::new("d", "", None),
            Entry::new("e", "viaje", None),
            Entry::new("f", "Árbol de decisión", None),
        ])
    }

    fn titles(h: &[Hit]) -> Vec<&str> {
        h.iter().map(|h| h.title.as_str()).collect()
    }

    #[test]
    fn exact_beats_prefix_beats_contains_and_accents_do_not_matter() {
        assert_eq!(titles(&dir().search("viaje", 10)), ["viaje", "Viaje a Madrid", "Plan de viaje"]);
        assert_eq!(titles(&dir().search("ARBOL", 10)), ["Árbol de decisión"]);
        assert_eq!(titles(&dir().search("sin", 10)), [""], "untitled pages answer to their shown name");
        assert!(dir().search("zzz", 10).is_empty());
        assert_eq!(dir().search("", 10).len(), 6);
        assert_eq!(dir().search("", 2).len(), 2);
        assert_eq!(titles(&dir().search("v", 1)), ["viaje"]);
    }

    #[test]
    fn search_is_fast_on_a_big_notebook() {
        let entries = (0..50_000).map(|i| Entry::new(format!("id{i}"), format!("Página número {i} de prueba"), None)).collect();
        let d = Directory::new(entries);
        let t = web_time::Instant::now();
        let h = d.search("numero 4999", 40);
        assert!(!h.is_empty());
        assert!(t.elapsed().as_millis() < 500, "{:?}", t.elapsed());
    }

    #[test]
    fn the_menu_opens_on_an_at_after_whitespace_only() {
        assert_eq!(trigger("@", 1), Some((0, String::new())));
        assert_eq!(trigger("ver @pla", 8), Some((4, "pla".into())));
        assert_eq!(trigger("ver @plan de v", 14), Some((4, "plan de v".into())));
        assert_eq!(trigger("a@b.com", 7), None, "an e-mail address");
        assert_eq!(trigger("@ hola", 6), None, "a space right after the @ closes it");
        assert_eq!(trigger("[@x](folio://open/a)", 3), None, "inside a link");
        assert_eq!(trigger("@a\nb", 4), None);
        assert_eq!(trigger("sin arroba", 5), None);
        assert_eq!(trigger("ñ @é", "ñ @é".len()), Some((3, "é".into())));
        let long = format!("@{}", "x".repeat(60));
        assert_eq!(trigger(&long, long.len()), None);
    }

    #[test]
    fn stored_format_matches_the_flutter_app() {
        assert_eq!(markdown("Plan", "abc"), "[@Plan](folio://open/abc) ");
        assert_eq!(markdown("  Plan  ", "abc"), "[@Plan](folio://open/abc) ");
        assert_eq!(markdown("", "abc"), "[@Sin título](folio://open/abc) ");
        // `Uri.encodeComponent`: space and slash escaped, `-_.!~*'()` kept.
        assert_eq!(page_uri("a b/c-d_e.f"), "folio://open/a%20b%2Fc-d_e.f");
        assert_eq!(page_uri("ñ"), "folio://open/%C3%B1");
    }

    #[test]
    fn ids_are_read_like_folio_page_id_from_folio_uri() {
        assert_eq!(page_id_of("folio://open/abc"), Some("abc".into()));
        assert_eq!(page_id_of(" folio://open/a%20b "), Some("a b".into()));
        assert_eq!(page_id_of("folio://open/%C3%B1"), Some("ñ".into()));
        assert_eq!(page_id_of("FOLIO://open/x"), Some("x".into()));
        assert_eq!(page_id_of("folio://open/"), None);
        assert_eq!(page_id_of("folio://open/a/b"), None);
        assert_eq!(page_id_of("folio://other/a"), None);
        assert_eq!(page_id_of("https://open/a"), None);
        assert_eq!(page_id_of("folio://open/%zz"), None);
        // Round trip.
        for id in ["abc", "a b", "ñ/ü", "x(1)"] {
            assert_eq!(page_id_of(&page_uri(id)), Some(id.to_string()));
        }
    }

    #[test]
    fn block_links_round_trip_and_keep_page_links() {
        assert_eq!(block_uri("p 1", "b#2"), "folio://open/p%201#b%232");
        assert_eq!(target_of(&block_uri("p 1", "b#2")), Some(("p 1".into(), Some("b#2".into()))));
        assert_eq!(target_of("folio://open/abc"), Some(("abc".into(), None)));
        assert_eq!(target_of("folio://open/abc#"), Some(("abc".into(), None)));
        assert_eq!(page_id_of(&block_uri("abc", "x")), Some("abc".into()));
        assert_eq!(target_of("https://e.com/#x"), None);
        assert_eq!(block_label("Plan", "  hola\n mundo "), "Plan › hola mundo");
        assert_eq!(block_label("", ""), "Sin título › bloque");
        let long = "a".repeat(60);
        assert_eq!(block_label("P", &long), format!("P › {}…", "a".repeat(40)));
    }

    #[test]
    fn block_queries_and_choices() {
        assert_eq!(split_block_query("Plan#det"), Some(("Plan", "det")));
        assert_eq!(split_block_query("Plan de obra › "), Some(("Plan de obra", "")));
        assert_eq!(split_block_query("Plan"), None);
        assert_eq!(split_block_query("#x"), None);
        let b = |id: &str, kind: &str, text: &str| folio_core::Block { id: id.into(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: Default::default() };
        let blocks = vec![b("h", "h2", "Detalle"), b("p", "paragraph", "Un **párrafo**\nlargo"), b("c", "canvas", "{}"), b("e", "paragraph", "")];
        let all = block_choices(&blocks, "");
        assert_eq!(all.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["h", "p"]);
        assert_eq!(all[0].heading, Some(2));
        assert_eq!(all[1].text, "Un párrafo largo");
        assert_eq!(block_choices(&blocks, "parrafo").len(), 1);
    }

    fn run(range: Range<usize>, mention: Option<&str>) -> InlineRun {
        InlineRun { range, marks: Marks::default(), link: true, mention: mention.map(String::from), block: None }
    }

    #[test]
    fn live_titles_replace_labels_and_ranges_shift() {
        let d = dir();
        // "ver @Plan antiguo hoy": the label is 12 bytes at 4..16.
        let display: Arc<str> = Arc::from("ver @Plan antiguo hoy");
        let runs = vec![run(4..17, Some("a"))];
        let (text, runs2, spans) = substitute(&display, &runs, Some(&d));
        assert_eq!(&*text, "ver ✈ Plan de viaje hoy");
        assert_eq!(&text[runs2[0].range.clone()], "✈ Plan de viaje");
        assert_eq!(spans.len(), 1);
        assert!(!spans[0].missing);
        // A page without emoji keeps the "@".
        let (t, _, _) = substitute(&Arc::from("@old"), &[run(0..4, Some("c"))], Some(&d));
        assert_eq!(&*t, "@Ideas");
        // Untitled.
        let (t, _, _) = substitute(&Arc::from("@old"), &[run(0..4, Some("d"))], Some(&d));
        assert_eq!(&*t, "@Sin título");
    }

    #[test]
    fn missing_pages_keep_their_label_and_are_flagged() {
        let (t, _, spans) = substitute(&Arc::from("a @Borrada b"), &[run(2..10, Some("zz"))], Some(&dir()));
        assert_eq!(&*t, "a @Borrada b");
        assert!(spans[0].missing);
        // Directory not loaded yet: nothing is flagged.
        let (_, _, spans) = substitute(&Arc::from("a @Borrada b"), &[run(2..10, Some("zz"))], None);
        assert!(!spans[0].missing);
    }

    #[test]
    fn blocks_without_mentions_are_untouched() {
        let display: Arc<str> = Arc::from("hola");
        let (t, r, s) = substitute(&display, &[run(0..4, None)], Some(&dir()));
        assert_eq!(&*t, "hola");
        assert_eq!(r.len(), 1);
        assert!(s.is_empty());
    }

    #[test]
    fn clicks_map_back_to_the_stored_text_and_find_the_chip() {
        let d = dir();
        let display: Arc<str> = Arc::from("ab @Plan antiguo cd");
        let (text, _, spans) = substitute(&display, &[run(3..16, Some("a"))], Some(&d));
        assert_eq!(&*text, "ab ✈ Plan de viaje cd");
        let chip = &spans[0];
        assert!(hit(&spans, 1).is_none());
        assert_eq!(hit(&spans, chip.new.start).map(|s| s.page.as_str()), Some("a"));
        assert_eq!(hit(&spans, chip.new.end - 1).map(|s| s.page.as_str()), Some("a"));
        assert!(hit(&spans, chip.new.end).is_none());
        // Before the chip: same index. Inside: the start of the label. After: shifted back.
        assert_eq!(map_back(&spans, 1), 1);
        assert_eq!(map_back(&spans, chip.new.start + 3), 3);
        let after = text.len() - 1;
        assert_eq!(map_back(&spans, after), display.len() - 1);
    }
}
