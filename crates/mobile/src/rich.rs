//! The blocks of a page that are more than words: files, tables, databases, columns and what is drawn from a source.

use std::io::copy;
use std::path::Path;

use anyhow::{Context as _, Result as Res, ensure};
use folio_core::Block;
use folio_core::database::{Database, PropType, query, value};
use folio_core::table::Table;
use folio_formula::{Lang, Palette, Rgba};
use folio_store::Store;
use folio_store::attachments::attachment_hash_from_path;
use serde_json::{Map, Value};

use crate::Result;
use crate::notebook::Notebook;
use crate::page::{self, BlockRow};

fn block_of(s: &Store, page: &str, block: &str) -> Res<Block> {
    s.load_blocks(page)?.into_iter().find(|b| b.id == block).context("the block is gone")
}

// ------------------------------------------------------------------------------------------------ files

/// The kind of block a file of this name is, as on the desktop.
fn kind_of(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => "image",
        "mp3" | "wav" | "ogg" | "oga" | "m4a" | "aac" | "flac" | "opus" | "wma" => "audio",
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" | "wmv" => "video",
        _ => "file",
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FileLook {
    pub bytes: u64,
    /// It is in this phone; otherwise it is still on its way.
    pub here: bool,
}

fn put_file(s: &mut Store, page: &str, after: Option<&str>, path: &Path, id: &str) -> Res<()> {
    let name = path.file_name().and_then(|n| n.to_str()).context("no name")?;
    let a = s.add_attachment_file(path)?;
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).filter(|e| !e.is_empty() && e.len() <= 8 && e.chars().all(|c| c.is_ascii_alphanumeric()));
    let at = ext.map_or_else(|| format!("attachments/{}", a.hash), |e| format!("attachments/{}.{e}", a.hash));
    match kind_of(name) {
        "image" => page::put(s, page, after, "image", &at, id),
        kind => page::put_with(s, page, after, kind, name, id, Map::from_iter([("url".to_string(), Value::from(at))])),
    }
}

// ------------------------------------------------------------------------------------------------ tables

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Grid {
    pub cols: u32,
    /// Every row has `cols` cells, with Folio's inline marks.
    pub rows: Vec<Vec<String>>,
    /// The first row is that of the names.
    pub header: bool,
}

/// What is done to a table besides writing in it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum GridAct {
    /// An empty one that becomes row `at`.
    AddRow { at: u32 },
    AddCol { at: u32 },
    DropRow { at: u32 },
    DropCol { at: u32 },
}

// --------------------------------------------------------------------------------------------- databases

/// A database as one of its views shows it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Data {
    pub views: Vec<DataView>,
    /// The one shown.
    pub view: String,
    /// The view was locked by somebody: it is only read.
    pub locked: bool,
    pub props: Vec<DataProp>,
    pub rows: Vec<DataRow>,
    /// In a board, its columns.
    pub groups: Vec<DataGroup>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataView {
    pub id: String,
    pub name: String,
    /// `table`, `list`, `board`, `calendar`, `gallery` or `timeline`.
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataProp {
    pub id: String,
    pub name: String,
    /// `text`, `number`, `select`…
    pub kind: String,
    /// The name of its kind, for people.
    pub says: String,
    pub options: Vec<String>,
    /// It works itself out: nobody writes it.
    pub computed: bool,
    /// The view shows it.
    pub shown: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataRow {
    pub id: String,
    pub title: String,
    /// The page its title goes to.
    pub page: Option<String>,
    /// One for each of [`Data::props`].
    pub cells: Vec<DataCell>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataCell {
    /// As it reads.
    pub text: String,
    /// As it is stored, to write it.
    pub raw: String,
    /// The things of a list.
    pub list: Vec<String>,
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataGroup {
    pub key: String,
    pub name: String,
    pub rows: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum DataAct {
    /// Any of one value. An option that did not exist is made.
    Text { row: String, prop: String, text: String },
    Check { row: String, prop: String, on: bool },
    Many { row: String, prop: String, list: Vec<String> },
    /// A row called `title`, with `value` in `prop` (that of the column of a board it is added to).
    AddRow { title: String, prop: Option<String>, value: String },
    DropRow { row: String },
    /// `kind`: as in [`DataProp::kind`].
    AddProp { name: String, kind: String },
    RenameProp { prop: String, name: String },
    DropProp { prop: String },
}

fn ctx() -> value::Ctx {
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    value::Ctx { now_ms, offset_ms: crate::calendar::offset_at(now_ms) }
}

fn data(db: &Database, view: Option<&str>, find: &str) -> Data {
    let ctx = ctx();
    let v = view.and_then(|v| db.view(v)).unwrap_or_else(|| db.active_view());
    let shown: Vec<&str> = db.visible_properties(v).iter().map(|p| p.id.as_str()).collect();
    let rows = query::view_rows(db, v, ctx, find);
    let groups = v.group_by.as_deref().filter(|_| v.ty.stored() == "board").and_then(|g| db.property(g)).map(|p| query::board_columns(db, p, &rows)).unwrap_or_default();
    Data {
        views: db.views.iter().map(|v| DataView { id: v.id.clone(), name: v.name.clone(), kind: v.ty.stored().into() }).collect(),
        view: v.id.clone(),
        locked: v.locked,
        props: db
            .properties
            .iter()
            .map(|p| DataProp { id: p.id.clone(), name: p.name.clone(), kind: p.ty.stored().into(), says: p.ty.label().into(), options: p.options.clone(), computed: p.ty.is_computed(), shown: shown.contains(&p.id.as_str()) })
            .collect(),
        groups: groups.into_iter().map(|c| DataGroup { key: c.key, name: c.label, rows: c.rows.iter().map(|&i| db.rows[i].id.clone()).collect() }).collect(),
        rows: rows
            .iter()
            .map(|&i| {
                let r = &db.rows[i];
                let cells = db
                    .properties
                    .iter()
                    .map(|p| {
                        let is = value::sanitize(p, r.values.get(&p.id));
                        DataCell { text: page::plain(&query::cell_text(db, r, p, ctx)), raw: value::display(&is), list: if p.ty.is_list() { value::list_of(&is) } else { Vec::new() }, on: is == Value::Bool(true) }
                    })
                    .collect();
                DataRow { id: r.id.clone(), title: db.row_title(r), page: db.row_page(r), cells }
            })
            .collect(),
    }
}

/// Whether the block changed.
fn act(db: &mut Database, a: DataAct) -> Res<bool> {
    Ok(match a {
        DataAct::Text { row, prop, text } => {
            let p = db.property(&prop).context("the property is gone")?;
            // The keyboard of numbers has the comma where people write it.
            let text = if p.ty == PropType::Number { text.replace(',', ".") } else { text };
            // An option that is new is one more of the property.
            if p.ty == PropType::Select && !text.trim().is_empty() && !p.options.contains(&text) {
                db.add_option(&prop, &text);
            }
            db.set_value(&row, &prop, Value::String(text))
        }
        DataAct::Check { row, prop, on } => db.set_value(&row, &prop, Value::Bool(on)),
        DataAct::Many { row, prop, list } => {
            if db.property(&prop).is_some_and(|p| p.ty == PropType::MultiSelect) {
                for o in &list {
                    db.add_option(&prop, o);
                }
            }
            db.set_value(&row, &prop, Value::Array(list.into_iter().map(Value::String).collect()))
        }
        DataAct::AddRow { title, prop, value } => {
            let named = db.title_property().id.clone();
            let mut with = vec![(named.as_str(), Value::String(title))];
            if let Some(p) = &prop {
                with.push((p, Value::String(value)));
            }
            db.add_row_with(&with);
            true
        }
        DataAct::DropRow { row } => db.delete_row(&row),
        DataAct::AddProp { name, kind } => {
            db.add_property(&name, PropType::from_stored(&kind).context("not a kind of property")?);
            true
        }
        DataAct::RenameProp { prop, name } => db.rename_property(&prop, &name),
        DataAct::DropProp { prop } => db.remove_property(&prop),
    })
}

// ----------------------------------------------------------------------------------------------- columns

/// The blocks inside each column. (Their own JSON: `{"columns":[{"blocks":[{"id","type","text","depth"…}]}]}`.)
fn columns(text: &str) -> Vec<Vec<Block>> {
    let v: Value = serde_json::from_str(text).unwrap_or_default();
    let list = |v: &Value, k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    list(&v, "columns")
        .iter()
        .map(|c| {
            list(c, "blocks")
                .into_iter()
                .filter_map(|b| {
                    let Value::Object(mut m) = b else { return None };
                    let mut said = |k: &str| m.remove(k).and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
                    let (id, kind, text) = (said("id"), said("type"), said("text"));
                    let depth = m.remove("depth").and_then(|v| v.as_u64()).unwrap_or(0).min(8) as u32;
                    let checked = m.remove("checked").and_then(|v| v.as_bool());
                    Some(Block { id, kind, text, depth, checked, extra: m })
                })
                .collect()
        })
        .collect()
}

// ------------------------------------------------------------------------------------------------- drawn

/// `0xAARRGGBB`, as Android says them.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Inks {
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub background: u32,
    pub surface: u32,
    pub border: u32,
    pub dark: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Drawing {
    pub png: Vec<u8>,
    /// Its size before the scale.
    pub width: f32,
    pub height: f32,
}

/// An equation (LaTeX) or a diagram (Mermaid). What is wrong with it, if it cannot be drawn.
#[uniffi::export]
pub fn draw_source(diagram: bool, source: String, em: f32, scale: f32, inks: Inks) -> Result<Drawing> {
    let c = |v: u32| Rgba::new((v >> 16) as u8, (v >> 8) as u8, v as u8, (v >> 24) as u8);
    let pal = Palette { text: c(inks.text), muted: c(inks.muted), accent: c(inks.accent), background: c(inks.background), surface: c(inks.surface), border: c(inks.border), dark: inks.dark };
    let lang = if diagram { Lang::Mermaid } else { Lang::Tex { display: true } };
    let src = folio_formula::clean_source(lang, &source);
    let (r, b) = folio_formula::render(lang, src, em, &pal, Some(scale)).map_err(|p| anyhow::anyhow!(p.summary()))?;
    let png = b.and_then(|b| b.to_png()).context("nothing to draw")?;
    Ok(Drawing { png, width: r.width, height: r.height })
}

#[uniffi::export]
impl Notebook {
    /// `None`: nobody knows of it here yet.
    pub fn file(&self, hash: String) -> Result<Option<FileLook>> {
        self.read(|s| Ok(s.attachment_info(&hash)?.map(|i| FileLook { bytes: i.size, here: s.open_attachment_reader(&hash).is_ok() })))
    }

    /// Written whole, and readable, at `path`: for another app to open.
    pub fn file_out(&self, hash: String, path: String) -> Result<()> {
        self.read(|s| {
            let mut from = s.open_attachment_reader(&hash)?;
            let mut to = std::fs::File::create(&path)?;
            copy(&mut from, &mut to)?;
            Ok(())
        })
    }

    /// The file at `path`, a block called `id` after `after` or at the end.
    pub fn add_file(&self, page: String, after: Option<String>, path: String, id: String) -> Result<()> {
        self.change(&page, None, |s| put_file(s, &page, after.as_deref(), Path::new(&path), &id))
    }

    /// The file at `path` that another app shared, at the end of `page` or of the inbox. Says which page.
    pub fn keep_file(&self, page: Option<String>, path: String) -> Result<String> {
        let page = page.map_or_else(|| self.inbox_page(), Ok)?;
        self.change(&page, None, |s| put_file(s, &page, None, Path::new(&path), &folio_cloud_proto::Uuid::new_v4().to_string()))?;
        Ok(page)
    }

    pub fn grid(&self, page: String, block: String) -> Result<Grid> {
        self.read(|s| {
            let t = Table::parse(&block_of(s, &page, &block)?.text);
            Ok(Grid { cols: t.cols as u32, header: t.header, rows: t.rows })
        })
    }

    /// A cell that said `base` says `text`.
    pub fn grid_write(&self, page: String, block: String, row: u32, col: u32, base: String, text: String) -> Result<()> {
        self.change(&page, Some(&format!("{block}/{row}/{col}")), |s| {
            let b = block_of(s, &page, &block)?;
            let mut t = Table::parse(&b.text);
            let now = t.cell(row as usize, col as usize).to_string();
            if t.set_cell(row as usize, col as usize, &folio_store::merge::merge_block_text("paragraph", &base, &now, &text)) {
                s.edit_block_text(&page, &block, &b.text, &t.encode())?;
            }
            Ok(())
        })
    }

    pub fn grid_act(&self, page: String, block: String, what: GridAct) -> Result<()> {
        self.change(&page, None, |s| {
            let b = block_of(s, &page, &block)?;
            let mut t = Table::parse(&b.text);
            match what {
                GridAct::AddRow { at } => t.insert_row(at as usize),
                GridAct::AddCol { at } => t.insert_col(at as usize),
                GridAct::DropRow { at } => ensure!(t.remove_row(at as usize), "the last row"),
                GridAct::DropCol { at } => ensure!(t.remove_col(at as usize), "the last column"),
            }
            s.edit_block_text(&page, &block, &b.text, &t.encode())?;
            Ok(())
        })
    }

    /// `view`: the one it was left in, if `None`.
    pub fn data(&self, page: String, block: String, view: Option<String>, find: String) -> Result<Data> {
        self.read(|s| {
            let text = block_of(s, &page, &block)?.text;
            let db = if text.trim().is_empty() { Database::empty() } else { Database::parse(&text).context("the database cannot be read")? };
            Ok(data(&db, view.as_deref(), &find))
        })
    }

    pub fn data_act(&self, page: String, block: String, what: DataAct) -> Result<()> {
        self.change(&page, None, |s| {
            let b = block_of(s, &page, &block)?;
            let mut db = if b.text.trim().is_empty() { Database::empty() } else { Database::parse(&b.text).context("the database cannot be read")? };
            if act(&mut db, what)? {
                s.edit_block_text(&page, &block, &b.text, &db.encode())?;
            }
            Ok(())
        })
    }

    /// What is inside each column, to be read.
    pub fn columns(&self, page: String, block: String) -> Result<Vec<Vec<BlockRow>>> {
        self.read(|s| Ok(columns(&block_of(s, &page, &block)?.text).iter().map(|c| page::rows(c, false)).collect()))
    }
}

/// The attachment a file, a sound or a film is.
pub fn file_of(b: &Block) -> Option<String> {
    if !matches!(b.kind.as_str(), "file" | "audio" | "video") {
        return None;
    }
    b.extra.get("url").and_then(Value::as_str).and_then(attachment_hash_from_path).or_else(|| attachment_hash_from_path(&b.text))
}

/// Where a block that is a way to somewhere goes.
pub fn way_of(b: &Block) -> Option<String> {
    if b.kind == "pageEmbed" {
        let v: Value = serde_json::from_str(&b.text).ok()?;
        return v.get("pageId")?.as_str().filter(|p| !p.trim().is_empty()).map(|p| format!("folio://open/{p}"));
    }
    if !matches!(b.kind.as_str(), "bookmark" | "embed" | "drive" | "spotify" | "file" | "audio" | "video") {
        return None;
    }
    b.extra.get("url").and_then(Value::as_str).filter(|u| u.starts_with("https://") || u.starts_with("http://")).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_is_read_and_written() {
        let mut db = Database::empty();
        assert!(act(&mut db, DataAct::AddRow { title: "Regar".into(), prop: Some("p_status".into()), value: "Hecho".into() }).unwrap());
        assert!(act(&mut db, DataAct::AddProp { name: "Litros".into(), kind: "number".into() }).unwrap());
        let d = data(&db, Some("v_board"), "");
        assert_eq!(d.rows[0].title, "Regar");
        let row = d.rows[0].id.clone();
        assert_eq!(d.groups.iter().find(|g| g.key == "Hecho").unwrap().rows, [row.clone()]);
        let litres = d.props.iter().find(|p| p.name == "Litros").unwrap().id.clone();
        assert!(act(&mut db, DataAct::Text { row: row.clone(), prop: litres.clone(), text: "2,5".into() }).unwrap());
        assert!(act(&mut db, DataAct::Text { row: row.clone(), prop: "p_status".into(), text: "Aplazado".into() }).unwrap());
        let d = data(&db, None, "");
        assert!(d.props[1].options.contains(&"Aplazado".to_string()), "a new option");
        assert_eq!(d.rows[0].cells[3].raw, "2.5");
        assert!(data(&db, None, "nada").rows.is_empty());
        assert!(act(&mut db, DataAct::DropRow { row }).unwrap());
        assert!(data(&db, None, "").rows.is_empty());
        assert!(act(&mut db, DataAct::AddProp { name: "x".into(), kind: "nope".into() }).is_err());
    }

    #[test]
    fn what_is_inside_the_columns() {
        let c = columns(r#"{"v":2,"columns":[{"blocks":[{"id":"a","type":"h2","text":"Pros"}]},{"blocks":[{"id":"c","type":"todo","text":"hecho","checked":true}]}]}"#);
        assert_eq!((c.len(), c[0][0].kind.as_str(), c[1][0].checked), (2, "h2", Some(true)));
        assert!(columns("roto").is_empty());
    }

    #[test]
    fn an_equation_is_drawn() {
        let inks = Inks { text: 0xFFFFFFFF, muted: 0xFF888888, accent: 0xFF8FA86E, background: 0xFF000000, surface: 0xFF111111, border: 0xFF333333, dark: true };
        let d = draw_source(false, r"\frac{a}{b}".into(), 18., 2., inks.clone()).unwrap();
        assert!(d.png.starts_with(b"\x89PNG") && d.width > 1.);
        assert!(draw_source(false, r"\frac{a".into(), 18., 2., inks.clone()).is_err());
        assert!(draw_source(true, "graph TD; A-->B".into(), 16., 2., inks).is_ok());
    }
}
