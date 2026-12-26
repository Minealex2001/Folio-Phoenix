//! What two devices changed at once and a person has to settle, in words: the store finds them
//! (`folio_store::CrdtConflict`), and here they say what each one is and what there is to choose from.

use anyhow::Result;
use folio_core::Block;
use folio_core::database::{Database, PropType as DbType, value as db_value};
use folio_i18n::tr;
use folio_store::{ConflictKind, ConflictSide, ConflictValue, CrdtConflict, Store};
use serde_json::Value;

use crate::dates::day_short;
use crate::props::{HeaderMeta, Prop, multi_values};
use crate::task_block;

/// When and where it is read: a day is told without its year in that year.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub offset_ms: i64,
    pub year: i64,
}

/// One of the values to choose from.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// «Aquí», or the device's name.
    pub who: String,
    pub label: String,
    pub value: Value,
}

/// A conflict in words, ready to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub id: i64,
    pub kind: ConflictKind,
    pub page_id: String,
    pub block_id: Option<String>,
    pub title: String,
    pub page_title: String,
    /// The card's sentence.
    pub text: String,
    /// For two values.
    pub choices: Vec<Choice>,
}


/// The conflicts with their words. Those of pages in the trash wait there.
pub fn read(s: &mut Store, now: Now) -> Result<Vec<Shown>> {
    let mut out = Vec::new();
    let me = s.actor().device;
    let mut page: Option<(String, Option<folio_core::PageMeta>, Vec<Block>)> = None;
    let mut found = s.crdt_conflicts()?;
    found.sort_by(|a, b| (&a.page_id, a.id).cmp(&(&b.page_id, b.id)));
    for c in found {
        if page.as_ref().is_none_or(|p| p.0 != c.page_id) {
            page = Some((c.page_id.clone(), s.page_meta(&c.page_id)?, s.load_blocks(&c.page_id)?));
        }
        let (_, Some(meta), blocks) = page.as_ref().expect("just read") else { continue };
        if meta.trashed_at.is_some() {
            continue;
        }
        let block = c.block_id.as_ref().and_then(|id| blocks.iter().find(|b| &b.id == id));
        if c.block_id.is_some() && block.is_none() {
            continue;
        }
        out.push(words(&c, meta, block, blocks, &me, now));
    }
    Ok(out)
}

fn who(side: Option<&ConflictSide>) -> String {
    side.and_then(|s| s.name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| tr!("cloud-conflict-other"))
}

/// `me`: this device, which may be the one that deleted.
fn words(c: &CrdtConflict, meta: &folio_core::PageMeta, block: Option<&Block>, blocks: &[Block], me: &str, now: Now) -> Shown {
    let by = if c.other.as_ref().is_some_and(|o| o.device == me) { tr!("cloud-conflict-this") } else { who(c.other.as_ref()) };
    let name = block.and_then(|b| name_of(b, c.item.as_deref()));
    let mut choices = Vec::new();
    let (title, text) = match c.kind {
        ConflictKind::Block => (tr!("cloud-conflict-block-title", who = by.as_str()), tr!("cloud-conflict-block-text", who = by.as_str())),
        ConflictKind::Page => (tr!("cloud-conflict-page-title", who = by.as_str()), tr!("cloud-conflict-page-text", who = by.as_str())),
        ConflictKind::Item => match &name {
            Some(n) => (
                tr!("cloud-conflict-item-named-title", name = n.as_str(), who = by.as_str()),
                tr!("cloud-conflict-item-named-text", name = n.as_str(), who = by.as_str()),
            ),
            None => (tr!("cloud-conflict-item-title", who = by.as_str()), tr!("cloud-conflict-item-text", who = by.as_str())),
        },
        ConflictKind::Value => {
            let key = c.field.as_deref().unwrap_or("");
            let field = Field::of(key, meta, block, blocks);
            let (here, there): (Vec<_>, Vec<_>) = c.values.iter().partition(|v| v.here);
            choices = here.into_iter().chain(there).map(|v| choice(v, &field, now)).collect();
            match &name {
                Some(n) => (
                    tr!("cloud-conflict-value-named-title", field = field.label.as_str(), name = n.as_str()),
                    tr!("cloud-conflict-value-named-text", field = field.label.as_str(), name = n.as_str()),
                ),
                None => (tr!("cloud-conflict-value-title", field = field.label.as_str()), tr!("cloud-conflict-value-text", field = field.label.as_str())),
            }
        }
    };
    let page_title = if meta.title.trim().is_empty() { tr!("cloud-conflict-empty") } else { meta.title.trim().to_string() };
    Shown {
        id: c.id,
        kind: c.kind,
        page_id: c.page_id.clone(),
        block_id: c.block_id.clone(),
        title,
        page_title,
        text,
        choices,
    }
}

fn choice(v: &ConflictValue, f: &Field, now: Now) -> Choice {
    let who = if v.here { tr!("cloud-conflict-here") } else { who(v.by.first()) };
    let mut first = who.chars();
    let who: String = first.next().map(|c| c.to_uppercase().chain(first).collect()).unwrap_or_default();
    let label = f.display(&v.value, now).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| tr!("cloud-conflict-empty"));
    Choice { who, label, value: v.value.clone() }
}

/// The parts of an item's path (`rows/<id>`), unescaped.
fn path(item: &str) -> Vec<String> {
    item.split('/').map(|p| p.replace("~1", "/").replace("~0", "~")).collect()
}

/// The text a person knows the thing by: a task's title, a database row's, the first words of a block.
fn name_of(b: &Block, item: Option<&str>) -> Option<String> {
    let name = if let Some(item) = item {
        let p = path(item);
        let id = p.last()?;
        if let Some(db) = Some(b).filter(|b| b.kind == "database").and_then(|b| Database::parse(&b.text)) {
            match p[0].as_str() {
                "rows" => db.row_title(db.row(id)?),
                "properties" => db.property(id)?.name.clone(),
                "views" => db.view(id)?.name.clone(),
                _ => return None,
            }
        } else if let Some(t) = task_block::parse(&b.text).filter(|_| b.kind == "task") {
            t.subtasks.iter().find(|s| &s.id == id)?.title.clone()
        } else {
            return None;
        }
    } else if b.kind == "task" {
        task_block::parse(&b.text)?.title
    } else if b.kind == "todo" {
        b.text.clone()
    } else {
        return None;
    };
    let flat: String = plain(&name);
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = flat.chars().take(48).collect();
    let short = if short.len() < flat.len() { format!("{}…", short.trim_end()) } else { short };
    (!short.is_empty()).then_some(short)
}

/// Text without its marks (`**`, links…), as the page shows it.
fn plain(s: &str) -> String {
    folio_core::parse_inline(s).into_iter().map(|s| s.text).collect()
}

/// A field's name and how its values read.
struct Field {
    label: String,
    how: How,
}

enum How {
    Plain,
    Date,
    Minutes,
    Priority,
    Repeat,
    /// The card's column: the titles of the page's board.
    Column(Vec<(String, String)>),
    /// Things with an id nobody reads: how many.
    Count,
    Prop(Box<Prop>),
}

impl Field {
    fn of(key: &str, meta: &folio_core::PageMeta, block: Option<&Block>, blocks: &[Block]) -> Field {
        let f = |label: String, how: How| Field { label, how };
        let Some(b) = block else {
            if key == "tags" {
                return f(tr!("cloud-conflict-field-tags"), How::Plain);
            }
            return match HeaderMeta::from_extra(&meta.extra).props.into_iter().find(|p| p.id == key) {
                Some(p) => f(if p.name.trim().is_empty() { p.ty.label().to_string() } else { p.name.clone() }, How::Prop(Box::new(p))),
                None => f(tr!("cloud-conflict-field-other"), How::Plain),
            };
        };
        if b.kind == "database" {
            let Some(p) = Database::parse(&b.text).and_then(|d| d.property(key).cloned()) else { return f(tr!("cloud-conflict-field-other"), How::Plain) };
            let how = match p.ty {
                DbType::Date => How::Date,
                DbType::Relation | DbType::Files => How::Count,
                _ => How::Plain,
            };
            return f(if p.name.trim().is_empty() { p.ty.label().to_string() } else { p.name }, how);
        }
        match key {
            "columnId" | "status" => {
                let board = blocks.iter().find(|b| b.kind == "kanban").map(|b| crate::kanban::parse_config(&b.text)).unwrap_or_default();
                f(tr!("cloud-conflict-field-column"), How::Column(board.columns.iter().map(|c| (c.id.clone(), c.label())).collect()))
            }
            "priority" => f(tr!("cloud-conflict-field-priority"), How::Priority),
            "dueDate" => f(tr!("cloud-conflict-field-due"), How::Date),
            "startDate" => f(tr!("cloud-conflict-field-start"), How::Date),
            "assignee" => f(tr!("cloud-conflict-field-assignee"), How::Plain),
            "tags" => f(tr!("cloud-conflict-field-tags"), How::Plain),
            "recurrence" | "recurringRule" => f(tr!("cloud-conflict-field-repeat"), How::Repeat),
            "estimatedMinutes" => f(tr!("cloud-conflict-field-estimate"), How::Minutes),
            "timeSpentMinutes" => f(tr!("cloud-conflict-field-spent"), How::Minutes),
            "storyPoints" => f(tr!("cloud-conflict-field-points"), How::Plain),
            _ => f(tr!("cloud-conflict-field-other"), How::Plain),
        }
    }

    /// `None`: nothing there.
    fn display(&self, v: &Value, now: Now) -> Option<String> {
        if v.is_null() {
            return None;
        }
        Some(match &self.how {
            How::Plain => match v {
                Value::Number(n) => crate::props::format_number(n.as_f64()?),
                v => db_value::display(v),
            },
            How::Date => {
                let Some(day) = db_value::day_of(v) else { return Some(db_value::display(v)) };
                let time = v.as_str().and_then(|s| task_block::split_stamp(Some(s)).1);
                let day = day_short(day);
                time.map_or(day.clone(), |t| format!("{day}, {t}"))
            }
            How::Minutes => task_block::fmt_minutes(v.as_i64()?),
            How::Priority => match v.as_str().and_then(folio_store::TaskPriority::parse) {
                Some(p) => task_block::priority_label(p).to_string(),
                None => return None,
            },
            How::Repeat => match v.as_str()? {
                "none" | "" => return None,
                r => task_block::recurrence_label(r).to_string(),
            },
            How::Column(cols) => {
                let of = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
                let status = task_block::Status::parse(of("status").unwrap_or(""));
                let id = of("columnId").unwrap_or(status.stored());
                match cols.iter().find(|c| c.0 == id) {
                    Some(c) => c.1.clone(),
                    None => status.label().to_string(),
                }
            }
            How::Count => {
                let n = v.as_array().map_or(1, Vec::len);
                if n == 0 {
                    return None;
                }
                tr!("cloud-conflict-items", count = n)
            }
            How::Prop(p) => {
                let p = Prop { value: v.clone(), ..(**p).clone() };
                match p.ty {
                    crate::props::PropType::MultiSelect => multi_values(v).join(", "),
                    _ => p.display(now.offset_ms, now.year)?,
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_store::StoreOptions;
    use serde_json::json;

    const NOW: Now = Now { offset_ms: 0, year: 2026 };

    fn task(json: &str) -> Block {
        Block { id: "t".into(), kind: "task".into(), text: json.into(), depth: 0, checked: None, extra: Default::default() }
    }

    /// Two copies of a notebook with a task, each on its own.
    fn two(dir: &tempfile::TempDir) -> (Store, Store, String) {
        let open = |n: &str| Store::create(&dir.path().join(n), StoreOptions { device: Some(n.to_string()), ..Default::default() }).unwrap();
        let (mut a, mut b) = (open("a"), open("b"));
        let p = a.create_page(None, "Informe").unwrap().id;
        a.insert_block(&p, None, None, &task(r#"{"title":"Enviar **el** informe","status":"todo"}"#)).unwrap();
        b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
        b.set_device_name("Portátil").unwrap();
        (a, b, p)
    }

    #[test]
    fn a_date_set_twice_reads_like_the_mockup() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b, p) = two(&dir);
        let set = |s: &mut Store, day: &str| s.update_block_text(&p, "t", &format!(r#"{{"title":"Enviar **el** informe","status":"todo","dueDate":"{day}"}}"#)).unwrap();
        set(&mut a, "2026-12-23");
        set(&mut b, "2026-12-27");
        a.crdt_import(&b.crdt_export_all().unwrap()).unwrap();
        let l = read(&mut a, NOW).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].title.as_str(), l[0].page_title.as_str()), ("Fecha de «Enviar el informe»", "Informe"));
        let c: Vec<_> = l[0].choices.iter().map(|c| (c.who.to_string(), c.label.to_string())).collect();
        assert!(c.contains(&("Aquí".into(), day_short(20810))), "{c:?}");
        assert!(c.contains(&("Portátil".into(), day_short(20814))), "{c:?}");
        assert!(a.resolve_value_conflict(l[0].id, &json!("2026-12-27")).unwrap());
        assert!(read(&mut a, NOW).unwrap().is_empty());
    }

    #[test]
    fn a_deleted_block_says_where() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b, p) = two(&dir);
        b.delete_block(&p, "t").unwrap();
        a.update_block_text(&p, "t", r#"{"title":"Enviar ya el informe","status":"todo"}"#).unwrap();
        a.crdt_import(&b.crdt_export_all().unwrap()).unwrap();
        let l = read(&mut a, NOW).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].text.as_str(), "Este bloque se borró en Portátil.");
        assert_eq!(l[0].block_id.as_deref(), Some("t"));
        // And where it was deleted, it says so.
        b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
        assert_eq!(read(&mut b, NOW).unwrap()[0].text.as_str(), "Este bloque se borró en este equipo.");
        a.trash_page(&p).unwrap();
        assert!(read(&mut a, NOW).unwrap().is_empty());
    }

    #[test]
    fn values_read_as_a_person_does() {
        let f = |how| Field { label: String::new(), how };
        assert_eq!(f(How::Plain).display(&json!(["a", "b"]), NOW).as_deref(), Some("a, b"));
        assert_eq!(f(How::Date).display(&json!("2026-12-23T10:30"), NOW), Some(format!("{}, 10:30", day_short(20810))));
        assert_eq!(f(How::Date).display(&Value::Null, NOW), None);
        let col = f(How::Column(vec![("c1".into(), "Revisión".into())]));
        assert_eq!(col.display(&json!({"columnId": "c1", "status": "todo"}), NOW).as_deref(), Some("Revisión"));
        assert_eq!(col.display(&json!({"columnId": null, "status": "done"}), NOW).as_deref(), Some(task_block::Status::Done.label()));
    }
}
