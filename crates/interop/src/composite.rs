//! Blocks that hold other blocks in their text: columns (`column_list`) and the template button
//! (`template_button`). Same JSON as the old app (`folio_columns_data.dart`,
//! `folio_template_button_data.dart`), so notebooks round-trip in both directions:
//!
//! * columns: `{"v":2,"columns":[{"blocks":[Block…]}, …]}`, 2 or 3 columns, at least one block in
//!   each, the ids of the inner blocks unique (repaired when loading);
//! * template button: `{"v":1,"label":"…","blocks":[Block…]}`.
//!
//! The inner blocks use the page's block JSON (`folio_core::Block`). Keys this code does not know
//! (at the top, in a column) are kept. No GPUI: the editor (`folio-app`) and the exporters share it.

use std::collections::HashSet;

use folio_core::Block;
use serde_json::{Map, Value};

pub const COLUMNS: &str = "column_list";
pub const TEMPLATE: &str = "template_button";

/// Kinds a column may hold (the old app's `_allowedTypes`, in its menu order).
pub const COLUMN_KINDS: [&str; 12] = ["paragraph", "h1", "h2", "h3", "bullet", "numbered", "todo", "quote", "callout", "code", "equation", "divider"];

/// Label of a template button with no label (the old app's Spanish default).
pub const DEFAULT_LABEL: &str = "Plantilla";
/// Text of the paragraph a new template button inserts (the old app's Spanish default).
pub const DEFAULT_TEMPLATE_TEXT: &str = "Texto de la plantilla…";

pub fn is_composite(kind: &str) -> bool {
    kind == COLUMNS || kind == TEMPLATE
}

/// Whether a column may hold a block of kind `kind` (older spellings included).
pub fn column_kind_ok(kind: &str) -> bool {
    column_kind_written(kind) || kind == "image"
}

/// Those of them made by writing: a picture gets in already made.
pub fn column_kind_written(kind: &str) -> bool {
    COLUMN_KINDS.contains(&canonical(kind))
}

/// What a picture says, without its address (`None`: only that).
fn caption(b: &Block) -> Option<&str> {
    (b.kind != "image" || b.extra.get("url").and_then(Value::as_str).is_some_and(|u| !u.is_empty())).then_some(b.text.as_str())
}

/// The addresses of the pictures inside, as `f` says (what is written, to its links, is of whoever asks).
pub fn rewrite_media(text: &str, f: &mut dyn FnMut(&str) -> String) -> String {
    fn walk(v: &mut Value, f: &mut dyn FnMut(&str) -> String, any: &mut bool) {
        match v {
            Value::Object(o) if o.get("type").is_some_and(|t| t == "image") => {
                let key = if o.get("url").and_then(Value::as_str).is_some_and(|u| !u.is_empty()) { "url" } else { "text" };
                if let Some(u) = o.get(key).and_then(Value::as_str).map(str::to_string) {
                    let new = f(&u);
                    *any |= new != u;
                    o.insert(key.into(), new.into());
                }
            }
            Value::Object(o) => o.values_mut().for_each(|v| walk(v, f, any)),
            Value::Array(a) => a.iter_mut().for_each(|v| walk(v, f, any)),
            _ => {}
        }
    }
    let Ok(mut v) = serde_json::from_str::<Value>(text) else { return text.to_string() };
    let mut any = false;
    walk(&mut v, f, &mut any);
    if any { v.to_string() } else { text.to_string() }
}

/// The canonical spelling of the kinds the old app also wrote differently.
pub fn canonical(kind: &str) -> &str {
    match kind {
        "text" => "paragraph",
        "heading1" => "h1",
        "heading2" => "h2",
        "heading3" => "h3",
        "bulleted" => "bullet",
        "checkbox" => "todo",
        k => k,
    }
}

/// A new inner block (id from `id`).
pub fn inner_block(id: String, kind: &str, text: &str) -> Block {
    Block { id, kind: kind.into(), text: text.into(), depth: 0, checked: (kind == "todo").then_some(false), extra: Map::new() }
}

fn blocks_of(v: Option<&Value>) -> Vec<Block> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter(|x| x.is_object()).filter_map(|x| serde_json::from_value::<Block>(x.clone()).ok()).collect())
        .unwrap_or_default()
}

/// Give every block of `lists` a unique, non-empty id (`fresh` makes new ones); contents untouched.
pub fn dedupe_ids<'a>(lists: impl IntoIterator<Item = &'a mut Vec<Block>>, fresh: &mut dyn FnMut() -> String) {
    let mut seen = HashSet::new();
    for list in lists {
        for b in list.iter_mut() {
            if b.id.is_empty() || !seen.insert(b.id.clone()) {
                let mut id = fresh();
                while seen.contains(&id) {
                    id = fresh();
                }
                seen.insert(id.clone());
                b.id = id;
            }
        }
    }
}

/// A new inner id in the old app's style.
pub fn new_inner_id(prefix: &str) -> String {
    format!("{prefix}_{}", uuid::Uuid::new_v4())
}

// ------------------------------------------------------------------ columns

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub blocks: Vec<Block>,
    /// Keys of the column object other than `blocks`.
    pub extra: Map<String, Value>,
}

impl Column {
    pub fn empty(fresh: &mut dyn FnMut() -> String) -> Self {
        Column { blocks: vec![inner_block(fresh(), "paragraph", "")], extra: Map::new() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Columns {
    pub columns: Vec<Column>,
    /// Top-level keys other than `v` and `columns`.
    pub extra: Map<String, Value>,
}

pub const MIN_COLUMNS: usize = 2;
pub const MAX_COLUMNS: usize = 3;

impl Columns {
    pub fn empty(fresh: &mut dyn FnMut() -> String) -> Self {
        Columns { columns: vec![Column::empty(fresh), Column::empty(fresh)], extra: Map::new() }
    }

    /// The old app's `tryParse`: `None` for blank or non-object text; an empty list gives two empty
    /// columns; a non-object entry becomes a paragraph with its text; one column gets an empty second,
    /// more than three are cut to three; empty columns get an empty paragraph; ids are made unique.
    pub fn parse(raw: &str, fresh: &mut dyn FnMut() -> String) -> Option<Self> {
        if raw.trim().is_empty() {
            return None;
        }
        let Value::Object(mut m) = serde_json::from_str::<Value>(raw).ok()? else { return None };
        let list = m.remove("columns");
        m.remove("v");
        let list = list.as_ref().and_then(Value::as_array).cloned().unwrap_or_default();
        if list.is_empty() {
            let mut c = Columns::empty(fresh);
            c.extra = m;
            return Some(c);
        }
        let mut cols: Vec<Column> = list
            .iter()
            .map(|e| match e {
                Value::Object(o) => {
                    let mut extra = o.clone();
                    let blocks = blocks_of(extra.remove("blocks").as_ref());
                    Column { blocks, extra }
                }
                other => {
                    let text = match other {
                        Value::String(s) => s.clone(),
                        v => v.to_string(),
                    };
                    Column { blocks: vec![inner_block(String::new(), "paragraph", &text)], extra: Map::new() }
                }
            })
            .collect();
        cols.truncate(MAX_COLUMNS);
        while cols.len() < MIN_COLUMNS {
            cols.push(Column { blocks: Vec::new(), extra: Map::new() });
        }
        for c in &mut cols {
            if c.blocks.is_empty() {
                c.blocks.push(inner_block(String::new(), "paragraph", ""));
            }
        }
        dedupe_ids(cols.iter_mut().map(|c| &mut c.blocks), fresh);
        Some(Columns { columns: cols, extra: m })
    }

    /// What the editor shows for any text: the parsed columns, or (text that is not ours) two
    /// columns with the old text as a paragraph of the first, so nothing typed before is lost.
    pub fn load(raw: &str, fresh: &mut dyn FnMut() -> String) -> Self {
        if let Some(c) = Self::parse(raw, fresh) {
            return c;
        }
        let mut c = Columns::empty(fresh);
        if !raw.trim().is_empty() {
            c.columns[0].blocks[0].text = raw.to_string();
        }
        c
    }

    pub fn encode(&self) -> String {
        let mut m = self.extra.clone();
        m.insert("v".into(), Value::from(2));
        let cols: Vec<Value> = self
            .columns
            .iter()
            .map(|c| {
                let mut o = c.extra.clone();
                o.insert("blocks".into(), Value::Array(c.blocks.iter().map(|b| serde_json::to_value(b).unwrap_or(Value::Null)).collect()));
                Value::Object(o)
            })
            .collect();
        m.insert("columns".into(), Value::Array(cols));
        Value::Object(m).to_string()
    }

    /// A third column (no-op at three).
    pub fn add_column(&mut self, fresh: &mut dyn FnMut() -> String) -> bool {
        if self.columns.len() >= MAX_COLUMNS {
            return false;
        }
        self.columns.push(Column::empty(fresh));
        true
    }

    /// Drop column `i` (no-op at two). Its blocks go with it, as in the old app.
    pub fn remove_column(&mut self, i: usize) -> bool {
        if self.columns.len() <= MIN_COLUMNS || i >= self.columns.len() {
            return false;
        }
        self.columns.remove(i);
        true
    }

    /// Every inner block, column after column.
    pub fn all_blocks(&self) -> impl Iterator<Item = &Block> {
        self.columns.iter().flat_map(|c| c.blocks.iter())
    }
}

// ------------------------------------------------------------------ template button

#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    pub label: String,
    pub blocks: Vec<Block>,
    /// Top-level keys other than `v`, `label` and `blocks`.
    pub extra: Map<String, Value>,
}

impl Template {
    /// A new button: «Plantilla» inserting one paragraph.
    pub fn default_new() -> Self {
        Template { label: folio_i18n::tr!("store-export-template-label"), blocks: vec![inner_block("_tpl".into(), "paragraph", &folio_i18n::tr!("store-export-template-text"))], extra: Map::new() }
    }

    /// The old app's `tryParse`: `None` for blank or non-object text; no label → «Plantilla»; no
    /// blocks → the default button (keeping the label is what the old app did NOT do: it reset it;
    /// here the label stays, the only content there was).
    pub fn parse(raw: &str) -> Option<Self> {
        if raw.trim().is_empty() {
            return None;
        }
        let Value::Object(mut m) = serde_json::from_str::<Value>(raw).ok()? else { return None };
        m.remove("v");
        let label = match m.remove("label") {
            Some(Value::String(s)) => s,
            _ => folio_i18n::tr!("store-export-template-label"),
        };
        let blocks = blocks_of(m.remove("blocks").as_ref());
        let blocks = if blocks.is_empty() { Template::default_new().blocks } else { blocks };
        Some(Template { label, blocks, extra: m })
    }

    /// Parsed, or the default button (text that is not ours becomes its paragraph).
    pub fn load(raw: &str) -> Self {
        if let Some(t) = Self::parse(raw) {
            return t;
        }
        let mut t = Template::default_new();
        if !raw.trim().is_empty() {
            t.blocks[0].text = raw.to_string();
        }
        t
    }

    pub fn encode(&self) -> String {
        let mut m = self.extra.clone();
        m.insert("v".into(), Value::from(1));
        m.insert("label".into(), Value::String(self.label.clone()));
        m.insert("blocks".into(), Value::Array(self.blocks.iter().map(|b| serde_json::to_value(b).unwrap_or(Value::Null)).collect()));
        Value::Object(m).to_string()
    }

    /// The label to show: the stored one, or «Plantilla» when blank.
    pub fn shown_label(&self) -> &str {
        if self.label.trim().is_empty() { folio_i18n::tr_static!("store-export-template-label") } else { &self.label }
    }
}

// ------------------------------------------------------------------ plain text

/// Plain text (inline Markdown markers left as typed) of the blocks a composite holds, one line
/// per inner block, for search snippets, copying and summaries. `None` for other kinds.
pub fn plain_lines(kind: &str, text: &str) -> Option<Vec<String>> {
    let mut no_ids = || String::new();
    match kind {
        COLUMNS => {
            let c = Columns::parse(text, &mut no_ids)?;
            Some(c.all_blocks().filter_map(caption).filter(|t| !t.trim().is_empty()).map(str::to_string).collect())
        }
        TEMPLATE => {
            let t = Template::parse(text)?;
            let mut v = vec![t.shown_label().to_string()];
            v.extend(t.blocks.iter().filter_map(caption).filter(|t| !t.trim().is_empty()).map(str::to_string));
            Some(v)
        }
        _ => None,
    }
}

/// Words of the text blocks a composite holds, counted as the page counts its own (code,
/// equations and dividers do not count; nor does a template's label, a button's caption). 0 for
/// other kinds.
pub fn word_count(kind: &str, text: &str) -> usize {
    let mut no_ids = String::new;
    let count = |blocks: &mut dyn Iterator<Item = &Block>| -> usize {
        blocks.filter(|b| !matches!(canonical(&b.kind), "code" | "equation" | "divider")).filter_map(caption).map(|t| t.split_whitespace().count()).sum()
    };
    match kind {
        COLUMNS => Columns::parse(text, &mut no_ids).map_or(0, |c| count(&mut c.all_blocks())),
        TEMPLATE => Template::parse(text).map_or(0, |t| count(&mut t.blocks.iter())),
        _ => 0,
    }
}

/// One inner block as a Markdown line (copying, history).
fn inner_line(b: &Block, num: u32) -> String {
    let t = &b.text;
    match canonical(&b.kind) {
        "h1" => format!("# {t}"),
        "h2" => format!("## {t}"),
        "h3" => format!("### {t}"),
        "bullet" => format!("- {t}"),
        "numbered" => format!("{num}. {t}"),
        "todo" => format!("- [{}] {t}", if b.checked == Some(true) { 'x' } else { ' ' }),
        "quote" | "callout" => format!("> {t}"),
        "divider" => "---".into(),
        "code" => format!("```{}\n{t}\n```", b.extra.get("codeLanguage").and_then(Value::as_str).unwrap_or("")),
        "equation" => format!("$$\n{t}\n$$"),
        "image" => match b.extra.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()) {
            Some(u) => format!("![{t}]({u})"),
            None => format!("![]({t})"),
        },
        _ => t.clone(),
    }
}

/// Inner blocks as Markdown, one text each.
pub fn inner_lines(blocks: &[Block]) -> Vec<String> {
    let mut num = 0;
    blocks
        .iter()
        .map(|b| {
            num = if canonical(&b.kind) == "numbered" { num + 1 } else { 0 };
            inner_line(b, num)
        })
        .collect()
}

/// Split `blocks` (the selected ones, in page order) into `n` columns as the old app does:
/// consecutive runs of `ceil(len / n)` blocks, an empty paragraph in a column left without any.
/// `None` when they cannot go into columns (fewer than `n`, or a kind a column does not hold).
pub fn group_plan(blocks: &[Block], n: usize, fresh: &mut dyn FnMut() -> String) -> Option<Columns> {
    if !(MIN_COLUMNS..=MAX_COLUMNS).contains(&n) || blocks.len() < n {
        return None;
    }
    if !blocks.iter().all(|b| column_kind_ok(&b.kind)) {
        return None;
    }
    let per = blocks.len().div_ceil(n);
    let mut columns = Vec::new();
    for i in 0..n {
        let mut part: Vec<Block> = blocks.iter().skip(i * per).take(per).cloned().collect();
        for b in &mut part {
            b.depth = 0;
            b.extra.remove("syncGroupId");
        }
        if part.is_empty() {
            columns.push(Column::empty(fresh));
        } else {
            columns.push(Column { blocks: part, extra: Default::default() });
        }
    }
    let mut c = Columns { columns, extra: Default::default() };
    dedupe_ids(c.columns.iter_mut().map(|c| &mut c.blocks), fresh);
    Some(c)
}

/// The blocks of a columns block, column after column (the old app's `ungroupColumnsBlock`);
/// empty columns' lone empty paragraph is left out. `None` for text that is not columns.
pub fn ungroup_blocks(source: &str) -> Option<Vec<Block>> {
    let c = Columns::parse(source, &mut String::new)?;
    let blocks: Vec<Block> = c
        .columns
        .into_iter()
        .flat_map(|col| {
            let lone_empty = col.blocks.len() == 1 && col.blocks[0].text.trim().is_empty() && canonical(&col.blocks[0].kind) == "paragraph";
            if lone_empty { Vec::new() } else { col.blocks }
        })
        .collect();
    if blocks.is_empty() { Some(vec![inner_block(String::new(), "paragraph", "")]) } else { Some(blocks) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_inside_count_like_the_page() {
        let c = r#"{"v":2,"columns":[{"blocks":[{"id":"a","type":"h2","text":"Pros y contras"},{"id":"b","type":"code","text":"let x = 1;"}]},{"blocks":[{"id":"c","type":"todo","text":"uno dos"},{"id":"d","type":"divider","text":""}]}]}"#;
        assert_eq!(word_count(COLUMNS, c), 5);
        let t = r#"{"v":1,"label":"Acta semanal","blocks":[{"id":"t","type":"paragraph","text":"Orden del día"},{"id":"e","type":"equation","text":"a + b"}]}"#;
        assert_eq!(word_count(TEMPLATE, t), 3);
        assert_eq!(word_count("paragraph", "a b"), 0);
        assert_eq!(word_count(COLUMNS, "no es json"), 0);
    }

    #[test]
    fn pictures_go_in_columns() {
        let c = r#"{"v":2,"columns":[{"blocks":[{"id":"a","type":"image","text":"1.png"}]},{"blocks":[{"id":"b","type":"image","text":"Un pie","url":"2.png"},{"id":"c","type":"paragraph","text":"image"}]}]}"#;
        let new = rewrite_media(c, &mut |u| format!("attachments/{u}"));
        let v = Columns::parse(&new, &mut ids()).unwrap();
        assert_eq!((v.columns[0].blocks[0].text.as_str(), &v.columns[1].blocks[0].extra["url"]), ("attachments/1.png", &Value::from("attachments/2.png")));
        assert_eq!(rewrite_media(c, &mut str::to_string), c);
        assert_eq!(word_count(COLUMNS, c), 3);
        assert_eq!(inner_lines(&v.columns[1].blocks), ["![Un pie](attachments/2.png)", "image"]);
        assert!(column_kind_ok("image") && !column_kind_written("image") && !column_kind_ok("database"));
    }

    fn ids() -> impl FnMut() -> String {
        let mut n = 0;
        move || {
            n += 1;
            format!("col_{n}")
        }
    }

    #[test]
    fn old_app_columns_round_trip() {
        let raw = r#"{"v":2,"columns":[{"blocks":[{"id":"a","type":"h2","text":"Uno"},{"id":"b","type":"todo","text":"t","checked":true}]},{"blocks":[{"id":"c","type":"paragraph","text":"Dos","richTextDeltaJson":"x"}]}]}"#;
        let c = Columns::parse(raw, &mut ids()).unwrap();
        assert_eq!(c.columns.len(), 2);
        assert_eq!(c.columns[0].blocks[1].checked, Some(true));
        assert_eq!(c.columns[1].blocks[0].extra.get("richTextDeltaJson"), Some(&Value::from("x")));
        let again = Columns::parse(&c.encode(), &mut ids()).unwrap();
        assert_eq!(again, c);
        // Same JSON as the old app writes (key order aside).
        let v: Value = serde_json::from_str(&c.encode()).unwrap();
        assert_eq!(v["v"], 2);
        assert_eq!(v["columns"][0]["blocks"][0]["type"], "h2");
        assert_eq!(v["columns"][0]["blocks"][0]["text"], "Uno");
    }

    #[test]
    fn columns_are_normalised_like_the_old_app() {
        let one = Columns::parse(r#"{"columns":[{"blocks":[]}]}"#, &mut ids()).unwrap();
        assert_eq!(one.columns.len(), 2);
        assert!(one.columns.iter().all(|c| c.blocks.len() == 1 && c.blocks[0].kind == "paragraph"));
        let four = Columns::parse(r#"{"columns":["a","b","c","d"]}"#, &mut ids()).unwrap();
        assert_eq!(four.columns.len(), 3);
        assert_eq!(four.columns[2].blocks[0].text, "c");
        assert_eq!(Columns::parse(r#"{"columns":[]}"#, &mut ids()).unwrap().columns.len(), 2);
        assert!(Columns::parse("", &mut ids()).is_none());
        assert!(Columns::parse("[1]", &mut ids()).is_none());
        // Text that is not JSON is kept as a paragraph when loading.
        assert_eq!(Columns::load("hola", &mut ids()).columns[0].blocks[0].text, "hola");
    }

    #[test]
    fn duplicate_and_empty_ids_are_replaced() {
        let raw = r#"{"columns":[{"blocks":[{"id":"x","type":"paragraph","text":"1"},{"id":"x","type":"paragraph","text":"2"}]},{"blocks":[{"type":"paragraph","text":"3"},{"id":"col_1","type":"paragraph","text":"4"}]}]}"#;
        let c = Columns::parse(raw, &mut ids()).unwrap();
        let all: Vec<_> = c.all_blocks().map(|b| b.id.clone()).collect();
        let set: HashSet<_> = all.iter().collect();
        assert_eq!(set.len(), 4, "{all:?}");
        assert_eq!(all[0], "x");
        assert_eq!(c.all_blocks().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["1", "2", "3", "4"]);
    }

    #[test]
    fn unknown_keys_survive() {
        let raw = r#"{"v":2,"w":[1,2],"columns":[{"blocks":[{"id":"a","type":"paragraph","text":""}],"width":0.3},{"blocks":[{"id":"b","type":"paragraph","text":""}]}]}"#;
        let c = Columns::parse(raw, &mut ids()).unwrap();
        let v: Value = serde_json::from_str(&c.encode()).unwrap();
        assert_eq!(v["w"], serde_json::json!([1, 2]));
        assert_eq!(v["columns"][0]["width"], 0.3);
    }

    #[test]
    fn adding_and_removing_columns_keeps_two_to_three() {
        let mut f = ids();
        let mut c = Columns::empty(&mut f);
        assert!(!c.remove_column(0));
        assert!(c.add_column(&mut f));
        assert!(!c.add_column(&mut f));
        assert_eq!(c.columns.len(), 3);
        assert!(c.remove_column(1));
        assert_eq!(c.columns.len(), 2);
    }

    #[test]
    fn template_parse_and_encode() {
        let raw = r#"{"v":1,"label":"Reunión","blocks":[{"id":"t1","type":"h2","text":"Asistentes"},{"id":"t2","type":"todo","text":"","checked":false}],"foo":1}"#;
        let t = Template::parse(raw).unwrap();
        assert_eq!(t.label, "Reunión");
        assert_eq!(t.blocks.len(), 2);
        let again = Template::parse(&t.encode()).unwrap();
        assert_eq!(again, t);
        let v: Value = serde_json::from_str(&t.encode()).unwrap();
        assert_eq!(v["v"], 1);
        assert_eq!(v["foo"], 1);
        let bare = Template::parse(r#"{"blocks":[]}"#).unwrap();
        assert_eq!(bare.label, "Plantilla");
        assert_eq!(bare.blocks[0].text, DEFAULT_TEMPLATE_TEXT);
        assert!(Template::parse("nope").is_none());
        assert_eq!(Template { label: "  ".into(), ..Template::default_new() }.shown_label(), "Plantilla");
    }

    #[test]
    fn plain_lines_of_both() {
        let c = r#"{"v":2,"columns":[{"blocks":[{"id":"a","type":"paragraph","text":"izq"}]},{"blocks":[{"id":"b","type":"paragraph","text":"der"}]}]}"#;
        assert_eq!(plain_lines(COLUMNS, c).unwrap(), ["izq", "der"]);
        let t = Template::default_new().encode();
        assert_eq!(plain_lines(TEMPLATE, &t).unwrap(), ["Plantilla", DEFAULT_TEMPLATE_TEXT]);
        assert!(plain_lines("paragraph", "x").is_none());
    }

    struct NoLinks;
    impl crate::mdout::Links for NoLinks {
        fn page(&self, id: &str) -> Option<String> {
            Some(format!("{id}.md"))
        }
        fn asset(&mut self, _: &str) -> Option<String> {
            None
        }
    }

    #[test]
    fn markdown_export_is_readable_and_imports_back() {
        let cols = r#"{"v":2,"columns":[{"blocks":[{"id":"a","type":"h2","text":"Izquierda"},{"id":"b","type":"bullet","text":"uno **dos**"}]},{"blocks":[{"id":"c","type":"todo","text":"hecho","checked":true},{"id":"d","type":"equation","text":"E = mc^2"}]}]}"#;
        let tpl = Template::default_new().encode();
        let blocks = vec![
            Block { id: String::new(), kind: COLUMNS.into(), text: cols.into(), depth: 0, checked: None, extra: Map::new() },
            Block { id: String::new(), kind: TEMPLATE.into(), text: tpl.clone(), depth: 0, checked: None, extra: Map::new() },
        ];
        let md = crate::mdout::render(&blocks, &mut NoLinks);
        for want in ["*Columna 1 de 2*", "## Izquierda", "- uno **dos**", "- [x] hecho", "$$\nE = mc^2\n$$", "**[Plantilla]**", "> Texto de la plantilla"] {
            assert!(md.contains(want), "{want:?} not in {md}");
        }
        let back = crate::mdin::parse(&md, &mut std::collections::HashMap::<String, String>::new()).blocks;
        assert_eq!(back.len(), 2, "{md}");
        assert_eq!((back[0].kind.as_str(), back[0].text.as_str()), (COLUMNS, cols));
        assert_eq!((back[1].kind.as_str(), back[1].text.as_str()), (TEMPLATE, tpl.as_str()));
    }

    #[test]
    fn html_and_pdf_exports_show_the_inner_text() {
        use crate::{ExportFormat, ExportOptions, ExportScope, Progress, export};
        let dir = tempfile::tempdir().unwrap();
        let mut s = folio_store::Store::create(dir.path().join("a.folio"), folio_store::StoreOptions::default()).unwrap();
        let cols = r#"{"v":2,"columns":[{"blocks":[{"id":"a","type":"h2","text":"Izquierda"},{"id":"b","type":"bullet","text":"uno"}]},{"blocks":[{"id":"c","type":"equation","text":"E = mc^2"}]}]}"#;
        let tpl = r#"{"v":1,"label":"Acta","blocks":[{"id":"t","type":"todo","text":"Orden del día"}]}"#;
        let blk = |kind: &str, text: &str| Block { id: String::new(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: Map::new() };
        s.insert_pages(&[folio_store::NewPage {
            id: "p".into(),
            parent: None,
            title: "Página".into(),
            emoji: None,
            extra: Map::new(),
            blocks: vec![blk(COLUMNS, cols), blk(TEMPLATE, tpl)],
            attachment_refs: Vec::new(),
        }], &|| false)
        .unwrap();
        let run = |format, dest: &std::path::Path| {
            export(&s, &ExportOptions { format, scope: ExportScope::Page("p".into()), dest: dest.to_path_buf(), zip: false, notebook_name: "L".into() }, &Progress::new()).unwrap()
        };
        let h = dir.path().join("p.html");
        run(ExportFormat::Html, &h);
        let html = std::fs::read_to_string(&h).unwrap();
        for want in ["Izquierda", "uno", "E = mc^2", "Acta", "Orden del día"] {
            assert!(html.contains(want), "{want:?} not in {html}");
        }
        assert!(!html.contains("\"columns\""), "raw JSON in {html}");
        let p = dir.path().join("p.pdf");
        run(ExportFormat::Pdf, &p);
        assert!(std::fs::read(&p).unwrap().starts_with(b"%PDF"));
    }
}
