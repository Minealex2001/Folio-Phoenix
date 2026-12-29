//! What a database reads and changes outside of its own cells, on the phone: the databases its relations point at, the
//! row a page is of, forms, maps, people, places and dates with an end.

use anyhow::{Context as _, Result as Res};
use folio_core::Block;
use folio_core::database::geo::Place;
use folio_core::database::map::{self, Camera, project};
use folio_core::database::value::{DateTime, When};
use folio_core::database::{Condition, Database, FilterOp, LOCAL, PropType, View, filter};
use folio_core::database::form::{Field, asks};
use folio_store::{BlockPatch, SYNC_GROUP, Store, related};
use serde_json::{Map, Value};

use crate::Result;
use crate::data::{Data, DataChoice, ctx, data, read};
use crate::notebook::Notebook;
use crate::rich::block_of;

/// A place on the map, in the unit square of the world (north up).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataPin {
    pub row: String,
    pub name: String,
    pub x: f64,
    pub y: f64,
}

/// What a form says and asks.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataForm {
    pub title: String,
    pub intro: String,
    pub thanks: String,
    pub closed: bool,
    pub asks: Vec<DataAsk>,
    /// Properties it could ask and does not.
    pub more: Vec<DataChoice>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataAsk {
    pub prop: String,
    /// As it reads, and as it was written (nothing: the name of the property).
    pub ask: String,
    pub own: String,
    pub help: String,
    pub must: bool,
}

/// An answer: one value, or several.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataAnswer {
    pub prop: String,
    pub text: String,
    pub list: Vec<String>,
    pub on: bool,
}

/// The row a page is of, with its table.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataOfPage {
    pub page: String,
    pub block: String,
    pub row: String,
    pub data: Data,
}

/// A date with its time and its end: `YYYY-MM-DD` and `HH:MM`, empty if it has none.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct DataWhen {
    pub day: String,
    pub time: String,
    pub end_day: String,
    pub end_time: String,
}

/// What is seen of the map: its middle in the unit square, and the zoom.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct DataCamera {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

pub(crate) fn pins(db: &Database, v: &View, rows: &[usize]) -> (Vec<DataPin>, Vec<DataChoice>) {
    let (pins, lost) = db.pins(v, rows, ctx());
    let name = |i: usize, p: &Place| Some(db.row_title(&db.rows[i])).filter(|t| !t.is_empty()).unwrap_or_else(|| p.label());
    (
        pins.iter()
            .filter_map(|p| {
                let (x, y) = p.place.at.map(|a| project(a.0, a.1))?;
                Some(DataPin { row: db.rows[p.row].id.clone(), name: name(p.row, &p.place), x, y })
            })
            .collect(),
        lost.iter().map(|p| DataChoice { id: db.rows[p.row].id.clone(), name: format!("{} · {}", db.row_title(&db.rows[p.row]), p.place.label()) }).collect(),
    )
}

pub(crate) fn form(db: &Database, v: &View) -> DataForm {
    let all = db.questions(v);
    let own = |p: &str| v.form.fields.iter().find(|f| f.prop == p).map(|f| f.ask.clone()).unwrap_or_default();
    DataForm {
        title: if v.form.title.is_empty() { v.name.clone() } else { v.form.title.clone() },
        intro: v.form.intro.clone(),
        thanks: v.form.thanks.clone(),
        closed: v.form.closed,
        more: db.properties.iter().filter(|p| asks(p.ty) && !all.iter().any(|q| q.prop.id == p.id)).map(|p| DataChoice { id: p.id.clone(), name: p.name.clone() }).collect(),
        asks: all.into_iter().map(|q| DataAsk { own: own(&q.prop.id), prop: q.prop.id, ask: q.ask, help: q.help, must: q.must }).collect(),
    }
}

/// Change what the form of a view asks.
pub(crate) fn ask(db: &mut Database, view: &str, prop: &str, own: &str, help: &str, must: bool) -> Res<bool> {
    let all = db.form_fields(view).context("the view is gone")?;
    let f = match all.iter_mut().find(|f| f.prop == prop) {
        Some(f) => f,
        None => {
            all.push(Field::new(prop));
            all.last_mut().context("just added")?
        }
    };
    (f.ask, f.help, f.must) = (own.trim().into(), help.trim().into(), must);
    Ok(true)
}

/// Move a question so many places, or take it out (`by`: `None`).
pub(crate) fn move_ask(db: &mut Database, view: &str, prop: &str, by: Option<i32>) -> Res<bool> {
    let all = db.form_fields(view).context("the view is gone")?;
    let at = all.iter().position(|f| f.prop == prop).context("the question is gone")?;
    let f = all.remove(at);
    if let Some(by) = by {
        let to = (at as i64 + i64::from(by)).clamp(0, all.len() as i64) as usize;
        all.insert(to, f);
    }
    Ok(true)
}

/// The values a condition can be compared with (`None`: it is written).
pub(crate) fn values(db: &Database, c: &Condition) -> Option<Vec<DataChoice>> {
    let p = db.property(&c.property_id)?;
    filter::choices(db, p, c).map(|all| all.into_iter().map(|(id, name)| DataChoice { id, name }).collect())
}

fn save(s: &mut Store, page: &str, b: &Block, before: &Database, mut db: Database) -> Res<()> {
    let who = s.me()?.into_iter().next();
    db.stamp(before, ctx().now_ms, who.as_deref());
    s.edit_block_text(page, &b.id, &b.text, &db.encode())?;
    Ok(())
}

/// Do something to a database and keep it, with who changed what.
pub(crate) fn with(s: &mut Store, page: &str, block: &str, f: impl FnOnce(&mut Database) -> Res<bool>) -> Res<()> {
    let b = block_of(s, page, block)?;
    let before = read(s, &b)?;
    let mut db = before.clone();
    if f(&mut db)? { save(s, page, &b, &before, db) } else { Ok(()) }
}

fn group(b: &Block) -> Option<String> {
    b.extra.get(SYNC_GROUP).and_then(Value::as_str).filter(|g| !g.is_empty()).map(str::to_string)
}

#[uniffi::export]
impl Notebook {
    /// The databases of the notebook a relation of this one can point at: first itself. Those that are chosen say so
    /// with what `relation` calls them.
    pub fn data_tables(&self, page: String, block: String) -> Result<Vec<DataChoice>> {
        self.read(|s| {
            let b = block_of(s, &page, &block)?;
            let mine = group(&b);
            let mut out = vec![DataChoice { id: LOCAL.into(), name: folio_i18n::tr!("editor-db-ui-this-database") }];
            for d in s.databases()?.into_iter().filter(|d| d.block != block && (d.key.is_none() || d.key != mine)) {
                let name = if d.page_title.is_empty() || d.page_title == d.name { d.name } else { format!("{} · {}", d.name, d.page_title) };
                out.push(DataChoice { id: d.key.unwrap_or(format!("{}/{}", d.page, d.block)), name });
            }
            Ok(out)
        })
    }

    /// Point a relation at one of [`Notebook::data_tables`].
    pub fn data_relate(&self, page: String, block: String, prop: String, to: String) -> Result<()> {
        self.change(&page, None, |s| {
            let key = match to.split_once('/') {
                Some((p, b)) => s.name_database(p, b)?,
                None => to.clone(),
            };
            with(s, &page, &block, |db| Ok(db.set_target(&prop, &key)))
        })
    }

    /// Show a relation in the other database too, or stop doing it.
    pub fn data_both(&self, page: String, block: String, prop: String, on: bool) -> Result<()> {
        self.change(&page, None, |s| {
            let mut b = block_of(s, &page, &block)?;
            let db = read(s, &b)?;
            let target = db.property(&prop).context("the property is gone")?.relation_target.clone().unwrap_or_default();
            let name = b.extra.get(folio_core::database::TITLE).and_then(Value::as_str).filter(|t| !t.trim().is_empty()).map_or_else(|| folio_i18n::tr!("editor-db-ui-related-rows"), str::to_string);
            let back = if !on {
                None
            } else if related::is_itself(&target) {
                return with(s, &page, &block, |db| Ok(db.reflect_here(&prop, &name)));
            } else {
                let own = match group(&b) {
                    Some(g) => g,
                    None => {
                        let g = folio_store::new_sync_group();
                        b.extra.insert(SYNC_GROUP.into(), g.clone().into());
                        s.update_block_fields(&page, &block, &BlockPatch { extra: Some(b.extra.clone()), ..Default::default() })?;
                        g
                    }
                };
                let who = s.me()?.into_iter().next();
                Some(s.reflect(&target, &own, &db, &prop, &name, ctx().now_ms, who.as_deref())?)
            };
            with(s, &page, &block, |db| Ok(db.property_mut(&prop).map(|p| p.back_relation = back).is_some()))
        })
    }

    /// The rows a relation can point at.
    pub fn data_related(&self, page: String, block: String, prop: String) -> Result<Vec<DataChoice>> {
        self.read(|s| {
            let db = read(s, &block_of(s, &page, &block)?)?;
            let p = db.property(&prop).context("the property is gone")?;
            let of = db.related(p).context(folio_i18n::tr!("editor-db-ui-that-database-is-gone"))?;
            Ok(of.rows.iter().map(|r| of.linked_row(r)).map(|l| DataChoice { id: l.id, name: l.title }).collect())
        })
    }

    /// The page of a row, made if it has none.
    pub fn data_page(&self, page: String, block: String, row: String) -> Result<String> {
        self.change(&page, None, |s| s.open_row(&page, &block, &row, ctx().now_ms))
    }

    /// A row more in the database a relation points at, linked to `row`.
    pub fn data_related_new(&self, page: String, block: String, prop: String, row: String, title: String) -> Result<()> {
        self.change(&page, None, |s| {
            let db = read(s, &block_of(s, &page, &block)?)?;
            let target = db.property(&prop).context("the property is gone")?.relation_target.clone().unwrap_or_default();
            let add = |db: &mut Database| {
                let t = db.title_property().id.clone();
                db.add_row_with(&[(t.as_str(), Value::String(title.trim().into()))])
            };
            if related::is_itself(&target) {
                return with(s, &page, &block, |db| {
                    let new = add(db);
                    db.link(&row, &prop, &new, true);
                    Ok(true)
                });
            }
            let (who, mut new) = (s.me()?.into_iter().next(), String::new());
            s.change_database(&target, ctx().now_ms, who.as_deref(), |db| {
                new = add(db);
                true
            })?;
            with(s, &page, &block, |db| Ok(db.link(&row, &prop, &new, true)))
        })
    }

    /// The columns a rollup can take from the rows of a relation, and what each lets it do.
    pub fn data_takes(&self, page: String, block: String, relation: String) -> Result<Vec<DataTakes>> {
        self.read(|s| {
            let db = read(s, &block_of(s, &page, &block)?)?;
            let Some(of) = db.property(&relation).and_then(|p| db.related(p)) else { return Ok(Vec::new()) };
            Ok(of
                .properties
                .iter()
                .map(|p| DataTakes {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    kind: p.ty.stored().into(),
                    does: folio_core::database::rollup_ops().into_iter().filter(|(o, _)| folio_core::database::rollup::rollup_fits(o, p)).map(|(id, name)| DataChoice { id: id.into(), name: name.into() }).collect(),
                })
                .collect())
        })
    }

    /// The row a page is of. `None`: it is of none.
    pub fn page_row(&self, page: String) -> Result<Option<DataOfPage>> {
        self.read(|s| {
            let Some(m) = s.page_meta(&page)? else { return Ok(None) };
            // (whatever its views leave out)
            let bare = |mut db: Database| {
                db.views = vec![View::new("row", "", folio_core::database::ViewType::Table)];
                db
            };
            Ok(s.row_of(&m.extra)?.map(|r| DataOfPage { data: Data { title: r.name, ..data(&bare(r.db), None, "") }, page: r.page, block: r.block.id, row: r.row }))
        })
    }

    /// This name is the reader's own.
    pub fn data_me(&self, page: String, name: String) -> Result<()> {
        self.change(&page, None, |s| s.add_me(&name))
    }

    /// Send a form. Gives the properties that need an answer and have none.
    pub fn data_answer(&self, page: String, block: String, view: String, answers: Vec<DataAnswer>) -> Result<Vec<String>> {
        let mut missing = Vec::new();
        self.change(&page, None, |s| {
            with(s, &page, &block, |db| {
                let all: Map<String, Value> = answers
                    .iter()
                    .filter_map(|a| {
                        let ty = db.property(&a.prop)?.ty;
                        let v = if ty.is_list() {
                            Value::from(a.list.clone())
                        } else if ty == PropType::Checkbox {
                            Value::Bool(a.on)
                        } else if ty == PropType::Number {
                            Value::String(a.text.replace(',', "."))
                        } else {
                            Value::String(a.text.clone())
                        };
                        Some((a.prop.clone(), v))
                    })
                    .collect();
                Ok(match db.answer(&view, &all) {
                    Ok(_) => true,
                    Err(m) => {
                        missing = m;
                        false
                    }
                })
            })
        })?;
        Ok(missing)
    }

    /// What a filter can be compared with, to choose from; `None`, it is written.
    pub fn data_values(&self, page: String, block: String, prop: String, op: String) -> Result<Option<Vec<DataChoice>>> {
        self.read(|s| {
            let db = read(s, &block_of(s, &page, &block)?)?;
            Ok(values(&db, &Condition::new(&prop, FilterOp::from_stored(&op).context("not a comparison")?, None)))
        })
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataTakes {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub does: Vec<DataChoice>,
}

/// Cities by what is written, and what a cell of a place keeps of each. The first one is what was written, if it says
/// something: a point, or only a name.
#[uniffi::export]
pub fn data_places(text: String) -> Vec<DataChoice> {
    let typed = Place::typed(&text);
    let own = (!text.trim().is_empty()).then(|| DataChoice { id: typed.encode(), name: typed.label() });
    let all = folio_weather::find(&text, 6).into_iter().map(|c| DataChoice { id: Place::new(&c.name, Some((c.lat, c.lon))).encode(), name: c.whereabouts() });
    own.into_iter().chain(all).collect()
}

/// Its page in OpenStreetMap, and how it reads.
#[uniffi::export]
pub fn data_place(raw: String) -> Option<DataChoice> {
    Place::parse(&raw).map(|p| DataChoice { id: p.url(), name: p.label() })
}

fn hour(d: DateTime) -> String {
    let m = d.ms_of_day() / 60_000;
    format!("{:02}:{:02}", m / 60, m % 60)
}

#[uniffi::export]
pub fn data_when(raw: String) -> Option<DataWhen> {
    let w = When::parse(&raw)?;
    let time = |d: DateTime| if w.timed { hour(d) } else { String::new() };
    Some(DataWhen { day: w.at.iso_date(), time: time(w.at), end_day: w.end.map(|e| e.iso_date()).unwrap_or_default(), end_time: w.end.map(time).unwrap_or_default() })
}

/// What a cell keeps of it. An end before the start is the start.
#[uniffi::export]
pub fn data_when_raw(w: DataWhen) -> String {
    let at = |day: &str, time: &str| if w.time.is_empty() { day.to_string() } else { format!("{day}T{}", if time.is_empty() { &w.time } else { time }) };
    let from = at(&w.day, &w.time);
    let s = if w.end_day.is_empty() { from } else { format!("{from}/{}", at(&w.end_day, &w.end_time).max(from.clone())) };
    When::parse(&s).map(When::iso).unwrap_or_default()
}

/// The outlines of the world seen in a map of this size, each as x and y one after another.
#[uniffi::export]
pub fn map_land(c: DataCamera, width: f64, height: f64) -> Vec<Vec<f32>> {
    Camera { x: c.x, y: c.y, zoom: c.zoom }.outlines(width, height).into_iter().map(|r| r.into_iter().flat_map(|p| [p.0, p.1]).collect()).collect()
}

/// To see all these places in a map of this size.
#[uniffi::export]
pub fn map_fit(pins: Vec<DataPin>, width: f64, height: f64) -> DataCamera {
    let at: Vec<(f64, f64)> = pins.iter().map(|p| map::unproject(p.x, p.y)).collect();
    let c = Camera::fit(&at, width, height);
    DataCamera { x: c.x, y: c.y, zoom: c.zoom }
}

/// Moved so many pixels, then closer (or farther) with what is at `px`, `py` staying there.
#[uniffi::export]
pub fn map_moved(c: DataCamera, dx: f64, dy: f64, by: f64, px: f64, py: f64, width: f64, height: f64) -> DataCamera {
    let c = Camera { x: c.x, y: c.y, zoom: c.zoom }.moved(dx, dy).zoomed(by, (px, py), width, height);
    DataCamera { x: c.x, y: c.y, zoom: c.zoom }
}

/// How to use what is written in a formula besides its functions.
#[uniffi::export]
pub fn data_formula_help() -> String {
    folio_i18n::tr!("editor-db-ui-formula-operators")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_with_an_end() {
        let w = |d: &str, t: &str, e: &str, f: &str| DataWhen { day: d.into(), time: t.into(), end_day: e.into(), end_time: f.into() };
        assert_eq!(data_when_raw(w("2026-05-06", "", "", "")), "2026-05-06");
        assert_eq!(data_when_raw(w("2026-05-06", "10:30", "2026-05-07", "")), "2026-05-06T10:30/2026-05-07T10:30");
        assert_eq!(data_when_raw(w("2026-05-06", "", "2026-05-01", "")), "2026-05-06/2026-05-06");
        assert_eq!(data_when("2026-05-06T10:30/2026-05-07T12:00".into()), Some(w("2026-05-06", "10:30", "2026-05-07", "12:00")));
        assert_eq!(data_when("nada".into()), None);
    }

    #[test]
    fn a_map_and_a_form() {
        let mut db = Database::empty();
        let p = db.add_property("Sitio", PropType::Place);
        let t = db.title_property().id.clone();
        db.add_row_with(&[(t.as_str(), "Obra".into()), (p.as_str(), "geo:40.4168,-3.7038?q=Madrid".into())]);
        db.add_row_with(&[(t.as_str(), "Taller".into()), (p.as_str(), "Calle Mayor".into())]);
        let mut v = View::new("m", "Mapa", folio_core::database::ViewType::Map);
        v.map_by = Some(p.clone());
        let (pins, lost) = pins(&db, &v, &[0, 1]);
        assert_eq!((pins.len(), pins[0].name.as_str(), lost[0].name.as_str()), (1, "Obra", "Taller · Calle Mayor"));
        let c = map_fit(pins.clone(), 400., 300.);
        assert!(!map_land(c, 400., 300.).is_empty());
        assert!((c.x - pins[0].x).abs() < 1e-9 && map_moved(c, 0., 0., 1., 200., 150., 400., 300.).zoom > c.zoom);
        db.views.push(View::new("f", "Pide", folio_core::database::ViewType::Form));
        ask(&mut db, "f", &p, "¿Dónde?", "", true).unwrap();
        move_ask(&mut db, "f", &p, Some(-10)).unwrap();
        let f = form(&db, db.view("f").unwrap());
        assert_eq!((f.asks[0].ask.as_str(), f.asks[0].must, f.title.as_str()), ("¿Dónde?", true, "Pide"));
        move_ask(&mut db, "f", &p, None).unwrap();
        assert!(form(&db, db.view("f").unwrap()).more.iter().any(|m| m.id == p));
    }
}
