//! What a «Página incrustada» block (`pageEmbed`) stores, and the pure logic around it: which part
//! of the target page it shows, and when it must not show it (a loop, too deep). No GPUI types.
//!
//! # Stored format (fixed: the Obsidian importer writes it too)
//!
//! The block's `text` is a JSON object:
//!
//! * `{"pageId": "<id>"}`: the whole page; with `"heading": "<text>"` only that section (from the
//!   heading to the next heading of the same or a higher level), with `"blockId": "<id>"` only that
//!   block and its children;
//! * `"show": "link"` (or `"inside"`): this block overrides Ajustes › Editor › Páginas incrustadas;
//! * `"expanded": true`: a long page is shown whole instead of clipped;
//! * `{"missing": "<name>"}`: the import met `![[name]]` for a note that was not in the vault.
//!
//! Any other key is kept as it is when the block is written again. An empty or unreadable text is
//! a block that has no page yet (just made from `/`): it offers to choose one.

use folio_i18n::tr;
use std::ops::Range;

use folio_core::Block;
use serde_json::{Map, Value};

/// The block kind.
pub const KIND: &str = "pageEmbed";

/// Most embeds inside embeds shown live; deeper ones are a link card.
pub const MAX_DEPTH: usize = 4;

/// Which part of the page is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Whole,
    /// The section under the heading with this text.
    Heading(String),
    /// This block (by id) and its children.
    Block(String),
}

/// The block's JSON, with every key it had.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EmbedSpec {
    map: Map<String, Value>,
}

fn non_empty(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

impl EmbedSpec {
    pub fn parse(text: &str) -> Self {
        match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(map)) => Self { map },
            _ => Self::default(),
        }
    }

    pub fn for_page(page_id: &str, part: &Part) -> Self {
        let mut s = Self::default();
        s.set_page(page_id, part);
        s
    }

    pub fn encode(&self) -> String {
        Value::Object(self.map.clone()).to_string()
    }

    pub fn page_id(&self) -> Option<&str> {
        non_empty(self.map.get("pageId"))
    }

    /// The name of a note the import did not find (only when there is no page).
    pub fn missing(&self) -> Option<&str> {
        self.page_id().is_none().then(|| non_empty(self.map.get("missing"))).flatten()
    }

    pub fn part(&self) -> Part {
        if let Some(h) = non_empty(self.map.get("heading")) {
            return Part::Heading(h.to_string());
        }
        if let Some(b) = non_empty(self.map.get("blockId")) {
            return Part::Block(b.to_string());
        }
        Part::Whole
    }

    /// Point the block at `page_id` (no longer missing), showing `part`.
    pub fn set_page(&mut self, page_id: &str, part: &Part) {
        self.map.remove("missing");
        self.map.insert("pageId".into(), Value::from(page_id));
        self.set_part(part);
    }

    pub fn set_part(&mut self, part: &Part) {
        self.map.remove("heading");
        self.map.remove("blockId");
        match part {
            Part::Whole => {}
            Part::Heading(h) => {
                self.map.insert("heading".into(), Value::from(h.as_str()));
            }
            Part::Block(b) => {
                self.map.insert("blockId".into(), Value::from(b.as_str()));
            }
        }
    }

    /// This block's own choice: `Some(true)` as a link, `Some(false)` inside, `None` the setting's.
    pub fn show_link(&self) -> Option<bool> {
        match self.map.get("show").and_then(Value::as_str) {
            Some("link") => Some(true),
            Some("inside") => Some(false),
            _ => None,
        }
    }

    pub fn set_show_link(&mut self, v: Option<bool>) {
        match v {
            None => {
                self.map.remove("show");
            }
            Some(link) => {
                self.map.insert("show".into(), Value::from(if link { "link" } else { "inside" }));
            }
        }
    }

    /// Shown as a link, given the setting's choice.
    pub fn as_link(&self, setting_link: bool) -> bool {
        self.show_link().unwrap_or(setting_link)
    }

    pub fn expanded(&self) -> bool {
        self.map.get("expanded").and_then(Value::as_bool) == Some(true)
    }

    pub fn set_expanded(&mut self, on: bool) {
        if on {
            self.map.insert("expanded".into(), Value::Bool(true));
        } else {
            self.map.remove("expanded");
        }
    }
}

/// Level 1-3 of a heading kind (the stored names and their aliases).
pub fn heading_level(kind: &str) -> Option<u8> {
    match kind {
        "h1" | "heading1" => Some(1),
        "h2" | "heading2" => Some(2),
        "h3" | "heading3" => Some(3),
        _ => None,
    }
}

fn same_heading(text: &str, wanted: &str) -> bool {
    let norm = |s: &str| crate::slash::fold(crate::tasks::plain_text(s).trim());
    norm(text) == norm(wanted)
}

/// The blocks of `blocks` that `part` shows (`None`: that heading or block is not there).
pub fn part_range(blocks: &[Block], part: &Part) -> Option<Range<usize>> {
    match part {
        Part::Whole => Some(0..blocks.len()),
        Part::Heading(h) => {
            let start = blocks.iter().position(|b| heading_level(&b.kind).is_some() && same_heading(&b.text, h))?;
            let level = heading_level(&blocks[start].kind)?;
            let end = blocks[start + 1..].iter().position(|b| heading_level(&b.kind).is_some_and(|l| l <= level)).map_or(blocks.len(), |n| start + 1 + n);
            Some(start..end)
        }
        Part::Block(id) => {
            let start = blocks.iter().position(|b| &b.id == id)?;
            let depth = blocks[start].depth;
            let end = blocks[start + 1..].iter().position(|b| b.depth <= depth).map_or(blocks.len(), |n| start + 1 + n);
            Some(start..end)
        }
    }
}

/// Why an embed is drawn as a link card instead of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The page is already shown above (it embeds itself, or A embeds B embeds A).
    Loop,
    /// Too many embeds inside embeds.
    TooDeep,
}

/// `ancestors`: the pages shown around this embed, outermost first (the page being edited is the first).
pub fn stop(target: &str, ancestors: &[String]) -> Option<Stop> {
    if ancestors.iter().any(|a| a == target) {
        Some(Stop::Loop)
    } else if ancestors.len() >= MAX_DEPTH {
        Some(Stop::TooDeep)
    } else {
        None
    }
}

/// Headings in `blocks` (the «N secciones» of the link card).
pub fn section_count(blocks: &[Block]) -> usize {
    blocks.iter().filter(|b| heading_level(&b.kind).is_some()).count()
}

/// «Decisiones», or «un párrafo» / «una lista»… for a block part.
pub fn part_label(blocks: &[Block], part: &Part) -> Option<String> {
    match part {
        Part::Whole => None,
        Part::Heading(h) => Some(h.clone()),
        Part::Block(id) => Some(match blocks.iter().find(|b| &b.id == id).map(|b| b.kind.as_str()) {
            Some("paragraph" | "text") => tr!("editor-embed-part-paragraph"),
            Some("bullet" | "bulleted" | "numbered") => tr!("editor-embed-part-list"),
            Some("todo" | "checkbox" | "task") => tr!("editor-embed-part-task"),
            Some(k) if heading_level(k).is_some() => tr!("editor-embed-part-heading"),
            _ => tr!("editor-embed-part-block"),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn blk(id: &str, kind: &str, text: &str, depth: u32) -> Block {
        serde_json::from_value(json!({"id": id, "type": kind, "text": text, "depth": depth})).unwrap()
    }

    #[test]
    fn unknown_keys_survive_a_rewrite() {
        let mut s = EmbedSpec::parse(r#"{"pageId":"p1","heading":"Plan","alias":"x","n":3}"#);
        assert_eq!(s.page_id(), Some("p1"));
        assert_eq!(s.part(), Part::Heading("Plan".into()));
        s.set_show_link(Some(true));
        s.set_expanded(true);
        s.set_part(&Part::Whole);
        let v: Value = serde_json::from_str(&s.encode()).unwrap();
        assert_eq!(v, json!({"pageId":"p1","alias":"x","n":3,"show":"link","expanded":true}));
        s.set_show_link(None);
        s.set_expanded(false);
        let v: Value = serde_json::from_str(&s.encode()).unwrap();
        assert_eq!(v, json!({"pageId":"p1","alias":"x","n":3}));
    }

    #[test]
    fn missing_empty_and_block_parts() {
        let m = EmbedSpec::parse(r#"{"missing":"Ideas sueltas"}"#);
        assert_eq!((m.page_id(), m.missing()), (None, Some("Ideas sueltas")));
        let mut m2 = m.clone();
        m2.set_page("p9", &Part::Block("b1".into()));
        assert_eq!(m2.missing(), None);
        assert_eq!(m2.part(), Part::Block("b1".into()));
        for raw in ["", "{}", "roto", "[1]", r#"{"pageId":"  "}"#] {
            let e = EmbedSpec::parse(raw);
            assert_eq!((e.page_id(), e.missing()), (None, None), "{raw}");
        }
        assert_eq!(EmbedSpec::parse(r#"{"pageId":"a","show":"inside"}"#).as_link(true), false);
        assert!(EmbedSpec::parse(r#"{"pageId":"a"}"#).as_link(true));
    }

    #[test]
    fn a_section_runs_to_the_next_heading_of_its_level_or_higher() {
        let b = vec![
            blk("0", "h1", "Proyecto", 0),
            blk("1", "h2", "Objetivo", 0),
            blk("2", "paragraph", "texto", 0),
            blk("3", "h2", "**Decisiones**", 0),
            blk("4", "h3", "Detalle", 0),
            blk("5", "todo", "algo", 0),
            blk("6", "h2", "Pendiente", 0),
            blk("7", "h1", "Otro", 0),
        ];
        assert_eq!(part_range(&b, &Part::Heading("decisiones".into())), Some(3..6));
        assert_eq!(part_range(&b, &Part::Heading("Detalle".into())), Some(4..6));
        assert_eq!(part_range(&b, &Part::Heading("Pendiente".into())), Some(6..7));
        assert_eq!(part_range(&b, &Part::Heading("Proyecto".into())), Some(0..7));
        assert_eq!(part_range(&b, &Part::Heading("Otro".into())), Some(7..8));
        assert_eq!(part_range(&b, &Part::Heading("No está".into())), None);
        assert_eq!(part_range(&b, &Part::Whole), Some(0..8));
        assert_eq!(section_count(&b[3..6]), 2);
    }

    #[test]
    fn a_block_part_takes_its_children() {
        let b = vec![blk("a", "bullet", "uno", 0), blk("b", "bullet", "hijo", 1), blk("c", "bullet", "nieto", 2), blk("d", "bullet", "dos", 0)];
        assert_eq!(part_range(&b, &Part::Block("a".into())), Some(0..3));
        assert_eq!(part_range(&b, &Part::Block("b".into())), Some(1..3));
        assert_eq!(part_range(&b, &Part::Block("d".into())), Some(3..4));
        assert_eq!(part_range(&b, &Part::Block("z".into())), None);
        assert_eq!(part_label(&b, &Part::Block("a".into())).as_deref(), Some("una lista"));
    }

    #[test]
    fn loops_and_depth_stop_the_embed() {
        let up = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(stop("A", &up(&["A"])), Some(Stop::Loop));
        assert_eq!(stop("A", &up(&["A", "B"])), Some(Stop::Loop));
        assert_eq!(stop("B", &up(&["A"])), None);
        assert_eq!(stop("E", &up(&["A", "B", "C", "D"])), Some(Stop::TooDeep));
    }
}
