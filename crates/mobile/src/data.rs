//! The databases of a page, as on the desktop: `folio_core::database` says what each view shows and does what is
//! asked of it. The chart views are in `chart.rs`.

use anyhow::{Context as _, Result as Res, ensure};
use folio_core::database::chart::{Agg, Mark, Step, What};
use folio_core::database::{Card, TITLE, layout};
use folio_store::{BlockPatch, Store};
use folio_core::database::{BarDrag, Condition, filter, rollup_ops, Database, FilterOp, Group, Logic, PropType, Property, SortSpec, View, ViewType, Zoom, formula, query, value};
use folio_interop::cell_files as files;
use folio_store::attachments::attachment_hash_from_path;
use serde_json::Value;

use crate::Result;
use crate::chart::ChartMark;
use crate::notebook::Notebook;
use crate::data_more::{self as more, DataForm, DataPin};
use crate::page;
use crate::rich::block_of;

/// A database as one of its views shows it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Data {
    /// Its name in the page.
    pub title: String,
    pub views: Vec<DataView>,
    /// The one shown.
    pub view: String,
    /// Its name and its kind: it may be of a panel, and have no tab.
    pub name: String,
    pub kind: String,
    /// The panel it is in, and how much of its twelve columns it takes.
    pub panel: Option<String>,
    pub wide: u32,
    /// What it shows, if it is a panel: row by row; and where there is no room for that.
    pub tiles: Vec<DataTiles>,
    pub narrow: Vec<DataTiles>,
    /// The view was locked by somebody: it is only read.
    pub locked: bool,
    pub props: Vec<DataProp>,
    pub rows: Vec<DataRow>,
    /// In a board, its columns; in a timeline, what its rows are told apart by; in a table, a list or a gallery, their
    /// groups, if they are in some.
    pub groups: Vec<DataGroup>,
    pub look: DataLook,
    /// What the view works out of all its rows.
    pub totals: Vec<DataTotal>,
    /// The first is that of the view; the others are inside of it, in the order they are read.
    pub filter: Vec<DataTests>,
    pub sorts: Vec<DataSort>,
    /// Rows without the filter nor the search.
    pub total: u32,
    /// Of a map: the rows that say where they are, and those whose place is not known.
    pub pins: Vec<DataPin>,
    pub lost: Vec<DataChoice>,
    /// Of a form.
    pub form: Option<DataForm>,
    /// Everybody named in it, and the names of the reader.
    pub people: Vec<String>,
    pub me: Vec<String>,
}

/// A row of a panel.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataTiles {
    pub all: Vec<DataTile>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataTile {
    pub view: DataView,
    pub wide: u32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataView {
    pub id: String,
    pub name: String,
    /// `table`, `list`, `board`, `calendar`, `gallery`, `timeline` or `chart`.
    pub kind: String,
}

/// The properties a view is made with.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataLook {
    pub group: Option<String>,
    pub date: Option<String>,
    pub image: Option<String>,
    pub title: Option<String>,
    /// What the rows are put together by, and, if they are dates, how far each group goes (`day`, `week`…).
    pub rows_by: Option<String>,
    pub step: String,
    pub hide_empty: bool,
    /// `small`, `medium` or `large`.
    pub card: String,
    /// The picture is seen whole.
    pub whole: bool,
    pub wrap: bool,
    /// What is worked out of each property.
    pub sums: Vec<DataChoice>,
    pub start: Option<String>,
    pub end: Option<String>,
    pub lanes: Option<String>,
    /// The property of place of a map.
    pub map: Option<String>,
    /// `day`, `week` or `month`.
    pub zoom: String,
    /// The start and the end of a bar can be dragged: they are written, not worked out.
    pub start_moves: bool,
    pub end_moves: bool,
}

/// Which of [`DataLook`].
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum DataPart {
    Group,
    Date,
    Image,
    Title,
    Start,
    End,
    Lanes,
    Rows,
    Map,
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
    /// What its numbers are of («€»), if they are of something; of an identifier, what goes before it.
    pub unit: Option<String>,
    /// It works itself out: nobody writes it.
    pub computed: bool,
    /// The view shows it.
    pub shown: bool,
    pub formula: Option<String>,
    /// Of a summary: the relation it follows, what it takes from each row, and what it does with it.
    pub follows: Option<String>,
    pub takes: Option<String>,
    pub does: Option<String>,
    /// Of a relation: what it points at ([`Notebook::data_tables`]), and whether the other side shows it too.
    pub target: Option<String>,
    pub both: bool,
    /// Its cells hold a list of people, dates, or things that can be opened.
    pub people: bool,
    pub date: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataRow {
    pub id: String,
    pub title: String,
    /// The page its title goes to.
    pub page: Option<String>,
    /// One for each of [`Data::props`].
    pub cells: Vec<DataCell>,
    /// Its first and its last day in a calendar or in its bar, `YYYY-MM-DD`.
    pub day: Option<String>,
    pub until: Option<String>,
    /// The picture of its card: in the notebook, or an address.
    pub picture: Option<String>,
    pub picture_at: Option<String>,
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
    /// Of a cell of files, one for each of `list`.
    pub files: Vec<DataFile>,
    /// Of a relation, what each points at (of a rollup, its links): `id` is a page, if it has one.
    pub links: Vec<DataLink>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataLink {
    pub name: String,
    pub page: Option<String>,
    /// An address, if it is not a page.
    pub way: Option<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataFile {
    pub name: String,
    pub hash: Option<String>,
    pub way: Option<String>,
    pub image: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataGroup {
    pub key: String,
    pub name: String,
    pub rows: Vec<String>,
    pub folded: bool,
    /// What a row added to it starts with; `None`, none can be.
    pub starts: Option<String>,
    pub totals: Vec<DataTotal>,
}

/// «Suma», «1.204 €».
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataTotal {
    pub prop: String,
    pub what: String,
    pub value: String,
}

/// What is asked together, of the rows that are shown.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataTests {
    /// From the first one, which of those inside.
    pub path: Vec<u32>,
    /// One is enough; otherwise, all of them.
    pub any: bool,
    pub tests: Vec<DataTest>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataTest {
    pub prop: String,
    /// `equals`, `contains`…
    pub op: String,
    /// It is compared with something.
    pub takes: bool,
    pub value: String,
    pub list: Vec<String>,
    pub on: bool,
    /// What it is compared with, as it reads.
    pub says: String,
    /// What there is to choose from; `None`, it is written.
    pub values: Option<Vec<DataChoice>>,
    /// Over what a summary shows: `any`, `every` or `none` of it. Nothing where it makes no difference.
    pub each: Option<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataSort {
    pub prop: String,
    pub down: bool,
}

/// Something to choose: what it is and what it is called.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DataChoice {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum DataPull {
    Bar,
    Start,
    End,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum DataAct {
    /// Any of one value. An option that did not exist is made.
    Text { row: String, prop: String, text: String },
    Check { row: String, prop: String, on: bool },
    Many { row: String, prop: String, list: Vec<String> },
    /// A row called `title`, with `value` in `prop` (that of the column of a board or the day of a calendar it is
    /// added to) and what the filter of `view` asks for.
    AddRow {
        title: String,
        prop: Option<String>,
        value: String,
        #[uniffi(default = None)]
        view: Option<String>,
    },
    CopyRow { row: String },
    /// Before `at`, or after it.
    MoveRow { row: String, at: String, before: bool },
    DropRow { row: String },
    /// So many days, in a timeline.
    Pull { view: String, row: String, what: DataPull, days: i32 },
    /// `kind`: as in [`DataProp::kind`].
    AddProp { name: String, kind: String },
    RenameProp { prop: String, name: String },
    KindProp { prop: String, kind: String },
    /// So many places.
    MoveProp { prop: String, by: i32 },
    DropProp { prop: String },
    Formula { prop: String, text: String },
    Sums { prop: String, follows: Option<String>, takes: Option<String>, does: String },
    /// `unit`: nothing to take it away.
    Unit { prop: String, unit: String },
    AddOption { prop: String, name: String },
    RenameOption { prop: String, was: String, name: String },
    MoveOption { prop: String, name: String, by: i32 },
    DropOption { prop: String, name: String },
    AddView { kind: String },
    /// One more view in a panel (`view`), and how much of it one of them takes.
    AddTile { view: String, kind: String },
    Widen { view: String, wide: u32 },
    RenameView { view: String, name: String },
    KindView { view: String, kind: String },
    CopyView { view: String },
    MoveView { view: String, by: i32 },
    DropView { view: String },
    LockView { view: String, on: bool },
    Show { view: String, prop: String, on: bool },
    Look { view: String, part: DataPart, prop: Option<String> },
    /// Its name in the page.
    Name { title: String },
    Step { view: String, step: String },
    HideEmpty { view: String, on: bool },
    Fold { view: String, key: String },
    /// `what`: nothing to take it away.
    Total { view: String, prop: String, what: Option<String> },
    Card { view: String, size: String },
    Whole { view: String, on: bool },
    Wrap { view: String, on: bool },
    Zoom { view: String, zoom: String },
    /// One of [`crate::chart::ChartOption`].
    Chart { view: String, what: String, to: String },
    ChartWords { view: String, caption: String, marks: Vec<ChartMark> },
    Sort { view: String, by: Vec<DataSort> },
    /// `prop`: the first one, if `None`.
    AddTest { view: String, path: Vec<u32>, prop: Option<String> },
    AddTests { view: String, path: Vec<u32> },
    Any { view: String, path: Vec<u32>, on: bool },
    /// Another property forgets the rest.
    Test { view: String, path: Vec<u32>, at: u32, test: DataTest },
    DropTest { view: String, path: Vec<u32>, at: u32 },
    DropTests { view: String, path: Vec<u32> },
    /// `any`, `every` or `none`.
    TestEach { view: String, path: Vec<u32>, at: u32, each: String },
    FormWords { view: String, title: String, intro: String, thanks: String, closed: bool },
    /// Ask for a property, or change how it is asked.
    Ask { view: String, prop: String, ask: String, help: String, must: bool },
    /// So many places; `None`, it is not asked any more.
    MoveAsk { view: String, prop: String, by: Option<i32> },
}

pub(crate) fn ctx() -> value::Ctx {
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    value::Ctx { now_ms, offset_ms: crate::calendar::offset_at(now_ms) }
}

fn iso(day: i64) -> String {
    value::DateTime::from_day(day).iso_date()
}

fn way(a: &str) -> Option<String> {
    Some(a.to_string()).filter(|a| a.starts_with("http://") || a.starts_with("https://"))
}

fn tests(db: &Database, g: &Group, path: Vec<u32>, out: &mut Vec<DataTests>) {
    out.push(DataTests {
        path: path.clone(),
        any: g.logical == Logic::Or,
        tests: g
            .conditions
            .iter()
            .map(|c| DataTest {
                prop: c.property_id.clone(),
                op: c.op.stored().into(),
                takes: c.op.takes_value(),
                value: c.value.as_ref().map(value::display).unwrap_or_default(),
                list: c.value.as_ref().map(value::list_of).unwrap_or_default(),
                on: db.property(&c.property_id).is_some_and(|p| value::sanitize(p, c.value.as_ref()) == Value::Bool(true)),
                says: db.property(&c.property_id).map(|p| filter::value_label(db, p, c)).unwrap_or_default(),
                values: more::values(db, c),
                each: db.property(&c.property_id).filter(|p| p.ty == PropType::Rollup && matches!(p.rollup_op.as_deref(), Some("show_original" | "show_unique"))).map(|_| c.extra.get(filter::EACH).and_then(Value::as_str).unwrap_or("any").to_string()),
            })
            .collect(),
    });
    for (i, inner) in g.groups.iter().enumerate() {
        let mut p = path.clone();
        p.push(i as u32);
        tests(db, inner, p, out);
    }
}

fn totals(db: &Database, v: &View, rows: &[usize], ctx: value::Ctx) -> Vec<DataTotal> {
    layout::totals(db, v, rows, ctx).into_iter().map(|t| DataTotal { prop: t.prop, what: t.what.into(), value: t.value }).collect()
}

pub(crate) fn data(db: &Database, view: Option<&str>, find: &str) -> Data {
    let ctx = ctx();
    let v = view.and_then(|v| db.view(v)).unwrap_or_else(|| db.active_view());
    let shown: Vec<&str> = db.visible_properties(v).iter().map(|p| p.id.as_str()).collect();
    let rows = query::view_rows(db, v, ctx, find);
    let by = match v.ty {
        ViewType::Board => v.group_by.as_deref(),
        ViewType::Timeline => v.timeline_group_by.as_deref(),
        _ => None,
    };
    let ids = |rows: &[usize]| rows.iter().map(|&i| db.rows[i].id.clone()).collect::<Vec<_>>();
    let groups: Vec<DataGroup> = match layout::sections(db, v, &rows, ctx) {
        Some(all) => {
            let p = v.rows_by.as_deref().and_then(|p| db.property(p));
            all.into_iter().map(|s| DataGroup { rows: ids(&s.rows), totals: totals(db, v, &s.rows, ctx), starts: p.and_then(|p| layout::value_for(p, &s.key)).map(|x| value::display(&x)), key: s.key, name: s.name, folded: s.folded }).collect()
        }
        None => {
            let all = by.and_then(|g| db.property(g)).map(|p| query::board_columns(db, p, &rows)).unwrap_or_default();
            all.into_iter().map(|c| DataGroup { rows: ids(&c.rows), folded: false, starts: Some(c.key.clone()), totals: Vec::new(), key: c.key, name: c.label }).collect()
        }
    };
    let bars = if v.ty == ViewType::Timeline { query::timeline_bars(db, v, &rows, ctx) } else { Vec::new() };
    let image = v.gallery_image.as_deref().filter(|_| matches!(v.ty, ViewType::Gallery | ViewType::Board)).and_then(|p| db.property(p));
    let named = v.gallery_title.as_deref().filter(|_| v.ty == ViewType::Gallery).and_then(|p| db.property(p)).filter(|p| p.id != db.title_property().id);
    let (start_moves, end_moves) = db.timeline_draggable(v);
    let mut filter = Vec::new();
    if let Some(g) = &v.filter {
        tests(db, g, Vec::new(), &mut filter);
    }
    let panel = db.panel_of(&v.id);
    let seen = |v: &View| DataView { id: v.id.clone(), name: v.name.clone(), kind: v.ty.stored().into() };
    let tiles = |narrow| db.panel_rows(&v.id, narrow).into_iter().map(|r| DataTiles { all: r.into_iter().map(|(wide, v)| DataTile { view: seen(v), wide: wide.into() }).collect() }).collect();
    let (pins, lost) = if v.ty == ViewType::Map { more::pins(db, v, &rows) } else { Default::default() };
    Data {
        pins,
        lost,
        form: (v.ty == ViewType::Form).then(|| more::form(db, v)),
        people: db.people(),
        me: db.around.me.clone(),
        title: String::new(),
        totals: totals(db, v, &rows, ctx),
        views: db.tabs().into_iter().map(seen).collect(),
        view: v.id.clone(),
        name: v.name.clone(),
        kind: v.ty.stored().into(),
        wide: panel.and_then(|p| p.panel.iter().find(|t| t.view == v.id)).map_or(0, |t| t.wide.into()),
        panel: panel.map(|p| p.id.clone()),
        tiles: tiles(false),
        narrow: tiles(true),
        locked: v.locked,
        props: db
            .properties
            .iter()
            .map(|p| DataProp {
                id: p.id.clone(),
                name: p.name.clone(),
                kind: p.ty.stored().into(),
                says: p.ty.label().into(),
                options: p.options.clone(),
                unit: p.unit.clone(),
                computed: p.ty.is_fixed(),
                shown: shown.contains(&p.id.as_str()),
                formula: p.formula.clone(),
                follows: p.rollup_relation.clone(),
                takes: p.rollup_target.clone(),
                does: p.rollup_op.clone(),
                target: p.relation_target.clone().filter(|t| !t.is_empty()),
                both: p.back_relation.is_some(),
                people: p.ty.is_people(),
                date: p.ty.is_date(),
            })
            .collect(),
        groups,
        rows: rows
            .iter()
            .map(|&i| {
                let r = &db.rows[i];
                let cells = db.properties.iter().map(|p| cell(db, r, p, ctx)).collect();
                let bar = bars.iter().find(|b| b.row == i);
                let days = match v.ty {
                    ViewType::Calendar => v.calendar_date.as_deref().and_then(|p| query::row_days(db, r, p, ctx)),
                    _ => bar.map(|b| (b.start, b.end)),
                };
                let picture = image.and_then(|p| files::picture_of(&query::resolve(db, r, p, ctx).ok()?, p.ty));
                DataRow {
                    id: r.id.clone(),
                    title: named.map_or_else(|| db.row_title(r), |p| page::plain(&query::cell_text(db, r, p, ctx))),
                    page: db.row_page(r),
                    cells,
                    day: days.map(|d| iso(d.0)),
                    until: days.map(|d| iso(d.1)),
                    picture: picture.as_deref().and_then(attachment_hash_from_path),
                    picture_at: picture.as_deref().and_then(way),
                }
            })
            .collect(),
        look: DataLook {
            group: v.group_by.clone(),
            date: v.calendar_date.clone(),
            image: v.gallery_image.clone(),
            title: v.gallery_title.clone(),
            rows_by: v.rows_by.clone(),
            step: v.rows_step.stored().into(),
            hide_empty: v.hide_empty,
            card: v.card().stored().into(),
            whole: v.whole_picture,
            wrap: v.wrap,
            sums: v.totals.iter().map(|(p, a)| DataChoice { id: p.clone(), name: a.stored().into() }).collect(),
            start: v.timeline_start.clone(),
            end: v.timeline_end.clone(),
            lanes: v.timeline_group_by.clone(),
            map: v.map_by.clone(),
            zoom: v.timeline_zoom.stored().into(),
            start_moves,
            end_moves,
        },
        filter,
        sorts: v.sorts.iter().map(|s| DataSort { prop: s.property_id.clone(), down: s.desc }).collect(),
        total: db.rows.len() as u32,
    }
}

fn cell(db: &Database, r: &folio_core::database::Row, p: &Property, ctx: value::Ctx) -> DataCell {
    let is = value::sanitize(p, r.values.get(&p.id));
    let list = if p.ty.is_list() { value::list_of(&is) } else { Vec::new() };
    let files = if p.ty == PropType::Files {
        list.iter()
            .map(|e| {
                let (name, at) = files::file_entry(e);
                DataFile { name, hash: attachment_hash_from_path(&at), way: way(&at), image: files::is_picture(&at) }
            })
            .collect()
    } else {
        Vec::new()
    };
    let links = match p.ty {
        PropType::Relation => db.linked(r, p).into_iter().map(|l| DataLink { name: l.title, page: l.page, way: None }).collect(),
        // Those of the texts of others it shows.
        PropType::Rollup | PropType::Formula => query::computed(db, r, p, ctx)
            .map(|v| v.spans().into_iter().filter_map(|s| s.link.map(|to| DataLink { name: s.text, page: folio_core::database::page_of_uri(&to), way: way(&to) })).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let text = if p.ty == PropType::Files { files.iter().map(|f: &DataFile| f.name.as_str()).collect::<Vec<_>>().join(", ") } else { page::plain(&query::cell_text(db, r, p, ctx)) };
    DataCell { text, raw: value::display(&is), list, on: is == Value::Bool(true), files, links }
}

fn path(p: &[u32]) -> Vec<usize> {
    p.iter().map(|&i| i as usize).collect()
}

fn kind_of(k: &str) -> Res<PropType> {
    PropType::from_stored(k).context("not a kind of property")
}

fn look_of(k: &str) -> Res<ViewType> {
    ViewType::from_stored(k).context("not a kind of view")
}

/// A filter just added.
fn condition(prop: &str, ty: PropType) -> Condition {
    let mut c = Condition::new(prop, FilterOp::Equals, None);
    c.set_op(FilterOp::first_of(ty));
    c
}

/// Whether the block changed.
fn act(db: &mut Database, a: DataAct) -> Res<bool> {
    fn seen<'a>(db: &'a mut Database, view: &str) -> Res<&'a mut View> {
        db.view_mut(view).context("the view is gone")
    }
    fn group<'a>(db: &'a mut Database, view: &str, at: &[u32]) -> Res<&'a mut Group> {
        db.filter_mut(view).context("the view is gone")?.at_mut(&path(at)).context("the filter is gone")
    }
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
        DataAct::AddRow { title, prop, value, view } => {
            let mut with = view.and_then(|v| db.view(&v)).map(|v| db.defaults(v)).unwrap_or_default();
            with.push((db.title_property().id.clone(), Value::String(title)));
            if let Some(p) = prop {
                with.push((p, Value::String(value)));
            }
            db.add_row_with(&with.iter().map(|(p, v)| (p.as_str(), v.clone())).collect::<Vec<_>>());
            true
        }
        DataAct::CopyRow { row } => db.duplicate_row(&row).is_some(),
        DataAct::MoveRow { row, at, before } => db.move_row(&row, &at, before),
        DataAct::DropRow { row } => db.delete_row(&row),
        DataAct::Pull { view, row, what, days } => {
            let what = match what {
                DataPull::Bar => BarDrag::Move,
                DataPull::Start => BarDrag::Start,
                DataPull::End => BarDrag::End,
            };
            db.drag_bar(&view, &row, what, days.into())
        }
        DataAct::AddProp { name, kind } => {
            db.add_property(&name, kind_of(&kind)?);
            true
        }
        DataAct::RenameProp { prop, name } => db.rename_property(&prop, &name),
        DataAct::KindProp { prop, kind } => db.set_type(&prop, kind_of(&kind)?),
        DataAct::MoveProp { prop, by } => db.move_property(&prop, by),
        DataAct::DropProp { prop } => db.remove_property(&prop),
        DataAct::Formula { prop, text } => {
            db.property_mut(&prop).context("the property is gone")?.formula = Some(text);
            true
        }
        DataAct::Sums { prop, follows, takes, does } => {
            ensure!(rollup_ops().iter().any(|(o, _)| *o == does), "not a calculation");
            let p = db.property_mut(&prop).context("the property is gone")?;
            (p.rollup_relation, p.rollup_target, p.rollup_op) = (follows, takes, Some(does));
            true
        }
        DataAct::Unit { prop, unit } => {
            let unit = Some(unit.trim().to_string()).filter(|u| !u.is_empty());
            let p = db.property_mut(&prop).context("the property is gone")?;
            std::mem::replace(&mut p.unit, unit.clone()) != unit
        }
        DataAct::AddOption { prop, name } => db.add_option(&prop, &name),
        DataAct::RenameOption { prop, was, name } => db.rename_option(&prop, &was, &name),
        DataAct::MoveOption { prop, name, by } => db.move_option(&prop, &name, by),
        DataAct::DropOption { prop, name } => db.remove_option(&prop, &name),
        DataAct::AddView { kind } => {
            db.add_view(look_of(&kind)?);
            true
        }
        DataAct::AddTile { view, kind } => db.add_tile(&view, look_of(&kind)?).is_some(),
        DataAct::Widen { view, wide } => {
            let panel = db.panel_of(&view).context("it is in no panel")?.id.clone();
            db.widen_tile(&panel, &view, wide.min(12) as u8)
        }
        DataAct::RenameView { view, name } => db.rename_view(&view, &name),
        DataAct::KindView { view, kind } => db.set_view_type(&view, look_of(&kind)?),
        DataAct::CopyView { view } => db.duplicate_view(&view).is_some(),
        DataAct::MoveView { view, by } => db.move_view(&view, by),
        DataAct::DropView { view } => db.delete_view(&view),
        DataAct::LockView { view, on } => std::mem::replace(&mut seen(db, &view)?.locked, on) != on,
        DataAct::Show { view, prop, on } => db.set_visible(&view, &prop, on),
        DataAct::Look { view, part, prop } => {
            let v = seen(db, &view)?;
            *match part {
                DataPart::Group => &mut v.group_by,
                DataPart::Date => &mut v.calendar_date,
                DataPart::Image => &mut v.gallery_image,
                DataPart::Title => &mut v.gallery_title,
                DataPart::Start => &mut v.timeline_start,
                DataPart::End => &mut v.timeline_end,
                DataPart::Lanes => &mut v.timeline_group_by,
                DataPart::Map => &mut v.map_by,
                DataPart::Rows => {
                    v.folded.clear();
                    &mut v.rows_by
                }
            } = prop;
            true
        }
        // (it is of the block, not of what it holds: `data_act`)
        DataAct::Name { .. } => false,
        DataAct::Step { view, step } => {
            let v = seen(db, &view)?;
            v.folded.clear();
            v.rows_step = Step::from_stored(&step).context("not a step")?;
            true
        }
        DataAct::HideEmpty { view, on } => std::mem::replace(&mut seen(db, &view)?.hide_empty, on) != on,
        DataAct::Fold { view, key } => {
            seen(db, &view)?.fold(&key);
            true
        }
        DataAct::Total { view, prop, what } => {
            let what = what.map(|w| Agg::from_stored(&w).context("not a sum")).transpose()?;
            seen(db, &view)?.set_total(&prop, what);
            true
        }
        DataAct::Card { view, size } => {
            seen(db, &view)?.card_size = Some(Card::from_stored(&size).context("not a size")?);
            true
        }
        DataAct::Whole { view, on } => std::mem::replace(&mut seen(db, &view)?.whole_picture, on) != on,
        DataAct::Wrap { view, on } => std::mem::replace(&mut seen(db, &view)?.wrap, on) != on,
        DataAct::Zoom { view, zoom } => {
            seen(db, &view)?.timeline_zoom = Zoom::from_stored(&zoom).context("not a scale")?;
            true
        }
        DataAct::Chart { view, what, to } => db.set_chart_option(&view, What::from_stored(&what).context("not an option")?, &to),
        DataAct::ChartWords { view, caption, marks } => {
            let c = &mut seen(db, &view)?.chart;
            c.caption = caption.trim().into();
            c.marks = marks.into_iter().map(|m| Mark { value: m.value, label: m.label.trim().into() }).collect();
            true
        }
        DataAct::Sort { view, by } => {
            let v = seen(db, &view)?;
            // What another device wrote in one that stays is kept.
            let was = std::mem::take(&mut v.sorts);
            v.sorts = by
                .into_iter()
                .map(|s| {
                    let mut to = was.iter().find(|w| w.property_id == s.prop).cloned().unwrap_or_else(|| SortSpec::new(&s.prop, s.down));
                    to.desc = s.down;
                    to
                })
                .collect();
            true
        }
        DataAct::AddTest { view, path, prop } => {
            let p = prop.and_then(|p| db.property(&p)).unwrap_or(&db.properties[0]);
            let c = condition(&p.id, p.ty);
            group(db, &view, &path)?.conditions.push(c);
            true
        }
        DataAct::AddTests { view, path } => {
            let p = &db.properties[0];
            let c = condition(&p.id, p.ty);
            let g = group(db, &view, &path)?;
            let mut inner = Group::new(if g.logical == Logic::And { Logic::Or } else { Logic::And });
            inner.conditions.push(c);
            g.groups.push(inner);
            true
        }
        DataAct::Any { view, path, on } => {
            group(db, &view, &path)?.logical = if on { Logic::Or } else { Logic::And };
            true
        }
        DataAct::Test { view, path, at, test } => {
            let ty = db.property(&test.prop).context("the property is gone")?.ty;
            let op = FilterOp::from_stored(&test.op).context("not a comparison")?;
            let c = group(db, &view, &path)?.conditions.get_mut(at as usize).context("the filter is gone")?;
            if c.property_id != test.prop {
                *c = condition(&test.prop, ty);
            } else if c.op != op {
                c.set_op(op);
            } else {
                c.value = Some(match op {
                    FilterOp::InList | FilterOp::NotInList => Value::from(test.list),
                    _ if ty == PropType::Checkbox => Value::Bool(test.on),
                    _ => Value::String(test.value),
                });
            }
            true
        }
        DataAct::DropTest { view, path, at } => {
            let g = group(db, &view, &path)?;
            ensure!((at as usize) < g.conditions.len(), "the filter is gone");
            g.conditions.remove(at as usize);
            db.tidy_filter(&view);
            true
        }
        DataAct::TestEach { view, path, at, each } => {
            ensure!(["any", "every", "none"].contains(&each.as_str()), "not a way to look at a list");
            group(db, &view, &path)?.conditions.get_mut(at as usize).context("the filter is gone")?.extra.insert(filter::EACH.into(), each.into());
            true
        }
        DataAct::FormWords { view, title, intro, thanks, closed } => {
            let f = &mut seen(db, &view)?.form;
            (f.title, f.intro, f.thanks, f.closed) = (title.trim().into(), intro.trim().into(), thanks.trim().into(), closed);
            true
        }
        DataAct::Ask { view, prop, ask, help, must } => more::ask(db, &view, &prop, &ask, &help, must)?,
        DataAct::MoveAsk { view, prop, by } => more::move_ask(db, &view, &prop, by)?,
        DataAct::DropTests { view, path } => {
            match path.split_last() {
                None => seen(db, &view)?.filter = None,
                Some((&last, up)) => {
                    let g = group(db, &view, up)?;
                    ensure!((last as usize) < g.groups.len(), "the filter is gone");
                    g.groups.remove(last as usize);
                    db.tidy_filter(&view);
                }
            }
            true
        }
    })
}

/// With what its relations point at.
pub(crate) fn read(s: &Store, b: &folio_core::Block) -> Res<Database> {
    if b.text.trim().is_empty() { Ok(Database::empty()) } else { s.database(b)?.context(folio_i18n::tr!("editor-db-ui-couldnt-read-this-database")) }
}

fn choices<T: Copy>(all: &[T], id: impl Fn(T) -> &'static str, name: impl Fn(T) -> &'static str) -> Vec<DataChoice> {
    all.iter().map(|&t| DataChoice { id: id(t).into(), name: name(t).into() }).collect()
}

#[uniffi::export]
pub fn data_kinds() -> Vec<DataChoice> {
    choices(PropType::ALL, PropType::stored, PropType::label)
}

#[uniffi::export]
pub fn data_looks() -> Vec<DataChoice> {
    choices(ViewType::ALL, ViewType::stored, ViewType::label)
}

/// How a property of this kind can be compared.
#[uniffi::export]
pub fn data_ops(kind: String) -> Vec<DataChoice> {
    let ty = PropType::from_stored(&kind).unwrap_or(PropType::Text);
    choices(&FilterOp::ALL.iter().copied().filter(|o| o.fits(ty)).collect::<Vec<_>>(), FilterOp::stored, FilterOp::label)
}

/// What can be worked out of a column of this kind.
#[uniffi::export]
pub fn data_totals(kind: String) -> Vec<DataChoice> {
    choices(&layout::totals_for(PropType::from_stored(&kind).unwrap_or(PropType::Text)).collect::<Vec<_>>(), Agg::stored, Agg::label)
}

/// How far a group of dates can go.
#[uniffi::export]
pub fn data_steps() -> Vec<DataChoice> {
    choices(layout::steps(), Step::stored, Step::label)
}

/// The sizes of a card.
#[uniffi::export]
pub fn data_cards() -> Vec<DataChoice> {
    choices(&Card::ALL, Card::stored, Card::label)
}

/// The functions of a formula: what is written, and how they are used.
#[uniffi::export]
pub fn data_functions() -> Vec<DataChoice> {
    formula::FUNCTIONS.iter().map(|(name, _, _, usage)| DataChoice { id: format!("{}(", usage.split('(').next().unwrap_or(name)), name: formula::usage_text(usage) }).collect()
}

#[uniffi::export]
impl Notebook {
    /// `view`: the one it was left in, if `None`.
    pub fn data(&self, page: String, block: String, view: Option<String>, find: String) -> Result<Data> {
        self.read(|s| {
            let b = block_of(s, &page, &block)?;
            let title = b.extra.get(TITLE).and_then(Value::as_str).map(page::plain).unwrap_or_default();
            Ok(Data { title, ..data(&read(s, &b)?, view.as_deref(), &find) })
        })
    }

    pub fn data_act(&self, page: String, block: String, what: DataAct) -> Result<()> {
        self.change(&page, None, |s| {
            let mut b = block_of(s, &page, &block)?;
            if let DataAct::Name { title } = &what {
                let title = title.trim();
                if title.is_empty() { b.extra.remove(TITLE) } else { b.extra.insert(TITLE.into(), title.into()) };
                s.update_block_fields(&page, &block, &BlockPatch { extra: Some(b.extra), ..Default::default() })?;
                return Ok(());
            }
            more::with(s, &page, &block, |db| act(db, what))
        })
    }

    /// What `text` gives in the first row, or what is wrong with it.
    pub fn data_try(&self, page: String, block: String, text: String) -> Result<String> {
        self.read(|s| {
            let db = read(s, &block_of(s, &page, &block)?)?;
            Ok(match db.rows.first() {
                None => folio_i18n::tr!("editor-db-ui-no-rows-to-test-the-formula-on"),
                Some(r) => match formula::evaluate(&text, &db, r, ctx(), 0) {
                    Ok(v) if v.text().is_empty() => folio_i18n::tr!("editor-db-ui-first-row", value = folio_i18n::tr!("editor-db-ui-empty-value")),
                    Ok(v) => folio_i18n::tr!("editor-db-ui-first-row", value = v.text()),
                    Err(e) => folio_i18n::tr!("editor-db-ui-error", detail = e),
                },
            })
        })
    }

    /// The file at `path` goes into the notebook, and into a cell of files.
    pub fn data_file(&self, page: String, block: String, row: String, prop: String, path: String) -> Result<()> {
        self.change(&page, None, |s| {
            let b = block_of(s, &page, &block)?;
            let db = read(s, &b)?;
            let p = db.property(&prop).filter(|p| p.ty == PropType::Files).context("the property is gone")?;
            let mut list = value::list_of(&value::sanitize(p, db.row(&row).context("the row is gone")?.values.get(&prop)));
            let (name, at, _) = crate::rich::keep_file(s, std::path::Path::new(&path))?;
            if let Some(h) = attachment_hash_from_path(&at) {
                s.add_attachment_ref(&h, &page, &block)?;
            }
            list.push(files::attachment_entry(&name, &at));
            more::with(s, &page, &block, |db| Ok(db.set_value(&row, &prop, Value::from(list))))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(title: &str, prop: Option<&str>, value: &str) -> DataAct {
        DataAct::AddRow { title: title.into(), prop: prop.map(Into::into), value: value.into(), view: None }
    }

    #[test]
    fn a_database_is_read_and_written() {
        let mut db = Database::empty();
        assert!(act(&mut db, row("Regar", Some("p_status"), "Hecho")).unwrap());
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
    fn a_chart_is_set_up_and_its_unit_is_read() {
        let mut db = Database::with_chart();
        let (v, tag) = (db.active_view().id.clone(), db.properties[1].options[0].clone());
        act(&mut db, DataAct::AddRow { title: "Luz".into(), prop: Some("p_tag".into()), value: tag, view: None }).unwrap();
        let r = db.rows[0].id.clone();
        act(&mut db, DataAct::Text { row: r, prop: "p_amount".into(), text: "1200,5".into() }).unwrap();
        assert!(act(&mut db, DataAct::Unit { prop: "p_amount".into(), unit: " € ".into() }).unwrap());
        assert!(act(&mut db, DataAct::Chart { view: v.clone(), what: "kind".into(), to: "bar".into() }).unwrap());
        assert!(!act(&mut db, DataAct::Chart { view: v.clone(), what: "kind".into(), to: "bar".into() }).unwrap());
        act(&mut db, DataAct::ChartWords { view: v.clone(), caption: " Casa ".into(), marks: vec![ChartMark { value: 900., label: "Tope".into() }] }).unwrap();
        let c = &db.view(&v).unwrap().chart;
        assert_eq!((c.kind.stored(), c.caption.as_str(), c.marks.len()), ("bar", "Casa", 1));
        let d = data(&db, None, "");
        assert_eq!((d.props[2].unit.as_deref(), d.rows[0].cells[2].text.as_str(), d.rows[0].cells[2].raw.as_str()), (Some("€"), "1.200,50\u{a0}€", "1200.5"));
        assert!(act(&mut db, DataAct::Chart { view: v, what: "nope".into(), to: "bar".into() }).is_err());
    }

    #[test]
    fn views_filters_and_orders() {
        let mut db = Database::empty();
        for (t, s) in [("Regar", "Hecho"), ("Podar", "Pendiente"), ("Abonar", "Pendiente")] {
            act(&mut db, row(t, Some("p_status"), s)).unwrap();
        }
        act(&mut db, DataAct::AddProp { name: "Empieza".into(), kind: "date".into() }).unwrap();
        act(&mut db, DataAct::AddProp { name: "Acaba".into(), kind: "date".into() }).unwrap();
        let d = data(&db, None, "");
        let id = |n: &str| d.props.iter().find(|p| p.name == n).unwrap().id.clone();
        let (from, to, name) = (id("Empieza"), id("Acaba"), d.props[0].id.clone());
        let who = |t: &str| d.rows.iter().find(|r| r.title == t).unwrap().id.clone();
        let water = who("Regar");
        let mut text = |row: &str, prop: &str, text: &str| assert!(act(&mut db, DataAct::Text { row: row.into(), prop: prop.into(), text: text.into() }).unwrap());
        text(&water, &from, "2026-03-02");
        text(&water, &to, "2026-03-04");

        // A timeline finds its dates, and a bar is pulled.
        act(&mut db, DataAct::AddView { kind: "timeline".into() }).unwrap();
        let line = data(&db, None, "").view;
        act(&mut db, DataAct::Look { view: line.clone(), part: DataPart::Start, prop: Some(from.clone()) }).unwrap();
        act(&mut db, DataAct::Look { view: line.clone(), part: DataPart::End, prop: Some(to.clone()) }).unwrap();
        assert!(data(&db, None, "").look.end_moves);
        let bar = |db: &Database| data(db, Some(&line), "").rows.iter().find(|r| r.id == water).map(|r| (r.day.clone().unwrap(), r.until.clone().unwrap())).unwrap();
        assert_eq!(bar(&db), ("2026-03-02".into(), "2026-03-04".into()));
        act(&mut db, DataAct::Pull { view: line.clone(), row: water.clone(), what: DataPull::End, days: 3 }).unwrap();
        act(&mut db, DataAct::Pull { view: line.clone(), row: water.clone(), what: DataPull::Bar, days: -1 }).unwrap();
        assert_eq!(bar(&db), ("2026-03-01".into(), "2026-03-06".into()));

        // Only those to be done, by name, and a new one is one of them.
        act(&mut db, DataAct::AddView { kind: "list".into() }).unwrap();
        let v = data(&db, None, "").view;
        act(&mut db, DataAct::AddTest { view: v.clone(), path: vec![], prop: Some("p_status".into()) }).unwrap();
        let mut t = data(&db, Some(&v), "").filter[0].tests[0].clone();
        assert_eq!((t.op.as_str(), t.takes), ("equals", true));
        t.value = "Pendiente".into();
        act(&mut db, DataAct::Test { view: v.clone(), path: vec![], at: 0, test: t.clone() }).unwrap();
        act(&mut db, DataAct::Sort { view: v.clone(), by: vec![DataSort { prop: name.clone(), down: false }] }).unwrap();
        act(&mut db, DataAct::AddRow { title: "Barrer".into(), prop: None, value: String::new(), view: Some(v.clone()) }).unwrap();
        let titles = |db: &Database| data(db, Some(&v), "").rows.into_iter().map(|r| r.title).collect::<Vec<_>>();
        assert_eq!(titles(&db), ["Abonar", "Barrer", "Podar"]);

        // Or that one inside: any of two things, and then nothing again.
        act(&mut db, DataAct::AddTests { view: v.clone(), path: vec![] }).unwrap();
        let d = data(&db, Some(&v), "");
        assert_eq!((d.filter.len(), d.filter[1].path.as_slice(), d.filter[1].any), (2, [0u32].as_slice(), true));
        act(&mut db, DataAct::DropTests { view: v.clone(), path: vec![0] }).unwrap();
        act(&mut db, DataAct::DropTest { view: v.clone(), path: vec![], at: 0 }).unwrap();
        assert!(data(&db, Some(&v), "").filter.is_empty());
        assert_eq!(titles(&db).len(), 4);

        // A formula and a summary.
        act(&mut db, DataAct::AddProp { name: "Alto".into(), kind: "formula".into() }).unwrap();
        let p = data(&db, None, "").props.last().unwrap().id.clone();
        act(&mut db, DataAct::Formula { prop: p, text: "upper(Nombre)".into() }).unwrap();
        assert_eq!(data(&db, Some(&v), "").rows[0].cells.last().unwrap().text, "ABONAR");
        assert!(act(&mut db, DataAct::Sums { prop: "x".into(), follows: None, takes: None, does: "nope".into() }).is_err());
        assert!(data_ops("checkbox".into()).iter().all(|o| o.id != "contains"));
    }
}
