//! What two devices changed at once and a person has to settle (deleted here and edited there, or two
//! values in one field): the open notebook's list, for the cards in the page (`conflict_ui.rs`) and the
//! sync popover ([`FolioApp::cloud_conflicts`], [`FolioApp::cloud_open_conflict`]).
//!
//! The store finds them (`folio_store::CrdtConflict`); here they get their words. Read on the writer's
//! thread: when changes arrive, when the state of sync says so, and after one is settled.

use std::path::PathBuf;
use std::rc::Rc;
use web_time::{Duration, Instant};

use anyhow::Result;
use folio_core::Block;
use folio_core::database::{Database, PropType as DbType, value as db_value};
use folio_i18n::tr;
use folio_store::Store;
use folio_store::{ConflictKind, ConflictSide, ConflictValue, CrdtConflict, Resolution};
use gpui::{App, AppContext as _, BorrowAppContext as _, Context, Global, SharedString, WeakEntity};
use serde_json::Value;

use crate::app::{Dest, FolioApp};
use crate::page_props::{HeaderMeta, Prop, multi_values};
use crate::task_block;

/// After the state of sync changes with conflicts listed, they are read again once in this long.
const FOLLOW: Duration = Duration::from_millis(1200);

/// A row of the popover.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CloudConflict {
    pub id: i64,
    /// «Bloque borrado en el portátil», «Fecha de «Enviar el informe»».
    pub title: SharedString,
    /// The page's title.
    pub detail: SharedString,
    pub page_id: String,
}

/// One of the values to choose from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Choice {
    /// «Aquí», or the device's name.
    pub who: SharedString,
    pub label: SharedString,
    pub value: Value,
}

/// A conflict in words, ready to draw.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    pub id: i64,
    pub kind: ConflictKind,
    pub page_id: String,
    pub block_id: Option<String>,
    pub title: SharedString,
    pub page_title: SharedString,
    /// The card's sentence.
    pub text: SharedString,
    /// For two values.
    pub choices: Vec<Choice>,
    /// Settled: its card is folding away.
    pub leaving: bool,
}

/// What a person answers.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Answer {
    Keep,
    Delete,
    Value(Value),
}

/// The open notebook's conflicts.
#[derive(Default)]
pub(crate) struct Conflicts {
    app: Option<WeakEntity<FolioApp>>,
    db: Option<PathBuf>,
    pub list: Rc<Vec<Shown>>,
    /// This person may settle them (a reader only sees them).
    pub may_edit: bool,
    /// Being read; read again when done.
    loading: bool,
    /// Read once at least.
    read: bool,
    again: bool,
    following: bool,
    /// This device's name is written in this notebook already.
    named: bool,
    /// What the engine last counted.
    counted: usize,
    /// Those that came while the page was open, and when: their cards unfold.
    came: Vec<(i64, Instant)>,
}

impl Global for Conflicts {}

impl Conflicts {
    pub fn just_came(&self, id: i64, within: Duration) -> bool {
        self.came.iter().any(|(i, at)| *i == id && at.elapsed() < within)
    }
}

/// The conflicts of `page` whose place is one of its blocks (`Some`) or the page itself (`None`).
pub(crate) fn of_page<'a>(cx: &'a App, page: Option<&'a str>) -> impl Iterator<Item = &'a Shown> + 'a {
    let list = cx.try_global::<Conflicts>().map(|c| c.list.as_slice()).unwrap_or_default();
    list.iter().filter(move |c| Some(c.page_id.as_str()) == page)
}

/// The card's button was pressed.
pub(crate) fn answer(id: i64, a: Answer, cx: &mut App) {
    let Some(app) = cx.try_global::<Conflicts>().and_then(|c| c.app.clone()) else { return };
    // The press comes from the page's own view: the app looks at it once that is over.
    cx.defer(move |cx| {
        app.update(cx, |app, cx| app.cloud_settle(id, a, cx)).ok();
    });
}

impl FolioApp {
    /// What is waiting for a person in the open notebook, for the sync popover.
    pub(crate) fn cloud_conflicts(&self, cx: &App) -> Vec<CloudConflict> {
        let Some(c) = cx.try_global::<Conflicts>().filter(|c| c.db == self.db) else { return Vec::new() };
        c.list
            .iter()
            .filter(|c| !c.leaving)
            .map(|c| CloudConflict { id: c.id, title: c.title.clone(), detail: c.page_title.clone(), page_id: c.page_id.clone() })
            .collect()
    }

    /// «Ver»: go to its card.
    pub(crate) fn cloud_open_conflict(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(c) = cx.try_global::<Conflicts>().and_then(|g| g.list.iter().find(|c| c.id == id).cloned()) else { return };
        self.go_to(&c.page_id, Dest::Current, c.block_id, false, cx);
    }

    /// The state of sync changed: another notebook is open, the engine counts other conflicts, or this
    /// device sent something that may have settled one.
    pub(super) fn cloud_conflicts_follow(&mut self, cx: &mut Context<Self>) {
        let count = self.cloud.read(cx).status().conflicts;
        let g = cx.default_global::<Conflicts>();
        if g.db != self.db || g.counted != count {
            g.counted = count;
            return self.cloud_load_conflicts(cx);
        }
        if g.list.is_empty() || std::mem::replace(&mut g.following, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FOLLOW).await;
            this.update(cx, |app, cx| {
                cx.default_global::<Conflicts>().following = false;
                app.cloud_load_conflicts(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Read the open notebook's conflicts again.
    pub(crate) fn cloud_load_conflicts(&mut self, cx: &mut Context<Self>) {
        let me = cx.weak_entity();
        let synced = self.cloud.read(cx).open_notebook().is_some_and(|o| o.cloud.is_some());
        let db = self.db.clone();
        let g = cx.default_global::<Conflicts>();
        g.app = Some(me);
        if g.db != db {
            // (none unfolds on the first reading: they were there)
            *g = Conflicts { app: g.app.take(), db: db.clone(), counted: g.counted, following: g.following, ..Default::default() };
        }
        let Some(w) = self.writer.clone().filter(|_| db.is_some()) else { return };
        if std::mem::replace(&mut g.loading, true) {
            g.again = true;
            return;
        }
        let name = (synced && !std::mem::replace(&mut g.named, true)).then(device_name).flatten();
        let rx = w.run_job_now("conflicts", move |s| {
            let may = s.may(folio_store::Action::Edit);
            if let Some(n) = name.filter(|_| may) {
                s.set_device_name(&n)?;
            }
            Ok((may, read(s)?))
        });
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(30)) }).await;
            this.update(cx, |app, cx| {
                let g = cx.default_global::<Conflicts>();
                if g.db != db {
                    // Another notebook since: its own reading is on its way.
                    return;
                }
                g.loading = false;
                let again = std::mem::take(&mut g.again);
                match r {
                    Ok(Ok((may, mut list))) => {
                        // Cards still folding away stay until they are done.
                        for old in g.list.iter().filter(|c| c.leaving) {
                            match list.iter_mut().find(|c| c.id == old.id) {
                                Some(c) => c.leaving = true,
                                None => list.push(old.clone()),
                            }
                        }
                        let first = !std::mem::replace(&mut g.read, true);
                        if !first {
                            let new: Vec<_> = list.iter().filter(|c| !g.list.iter().any(|o| o.id == c.id)).map(|c| (c.id, Instant::now())).collect();
                            g.came = new;
                        }
                        if g.may_edit != may || *g.list != list {
                            g.may_edit = may;
                            g.list = Rc::new(list);
                            app.conflicts_changed(cx);
                        }
                    }
                    Ok(Err(e)) => crate::diag::warn("sync: could not read the conflicts", &[("error", crate::diag::text(&e))]),
                    Err(e) => crate::diag::warn("sync: could not read the conflicts", &[("error", crate::diag::err(&e))]),
                }
                if again {
                    app.cloud_load_conflicts(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn conflicts_changed(&mut self, cx: &mut Context<Self>) {
        self.page.update(cx, |p, cx| p.conflicts_changed(cx));
        cx.notify();
    }

    /// Mark a card as folding away, or bring it back.
    fn conflict_leaves(&mut self, id: i64, leaving: bool, cx: &mut Context<Self>) {
        cx.update_global::<Conflicts, _>(|g, _| {
            let mut list = (*g.list).clone();
            list.iter_mut().filter(|c| c.id == id).for_each(|c| c.leaving = leaving);
            g.list = Rc::new(list);
        });
        self.conflicts_changed(cx);
    }

    fn cloud_settle(&mut self, id: i64, a: Answer, cx: &mut Context<Self>) {
        let Some(c) = cx.try_global::<Conflicts>().filter(|g| g.db == self.db && g.may_edit).and_then(|g| g.list.iter().find(|c| c.id == id && !c.leaving).cloned()) else { return };
        let Some(w) = self.writer.clone() else { return };
        self.conflict_leaves(id, true, cx);
        // After what is queued: the choice is about the page as the person sees it.
        let deletes = a == Answer::Delete;
        let rx = w.run_job("settle conflict", move |s| match a {
            Answer::Keep => s.resolve_conflict(id, Resolution::Keep),
            Answer::Delete => s.resolve_conflict(id, Resolution::Delete),
            Answer::Value(v) => s.resolve_value_conflict(id, &v),
        });
        let fold = folio_ui::tokens(cx).motion_slow;
        let db = self.db.clone();
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(30)) }).await;
            let ok = match r {
                Ok(Ok(_)) => true,
                Ok(Err(e)) => {
                    crate::diag::error("sync: could not settle a conflict", &[("error", crate::diag::text(&e))]);
                    false
                }
                Err(e) => {
                    crate::diag::error("sync: could not settle a conflict", &[("error", crate::diag::err(&e))]);
                    false
                }
            };
            if !ok {
                this.update(cx, |app, cx| {
                    if app.db == db {
                        app.conflict_leaves(id, false, cx);
                    }
                    app.toast(tr!("cloud-conflict-failed"), folio_ui::overlays::ToastTone::Danger, None, cx);
                })
                .ok();
                return;
            }
            if deletes {
                // What goes stays under its card until that has folded.
                cx.background_executor().timer(fold).await;
            }
            this.update(cx, |app, cx| {
                if app.db != db {
                    return;
                }
                app.screens_dirty(cx);
                crate::page_embed::page_changed(&c.page_id, None, cx);
                if c.kind == ConflictKind::Page || c.block_id.is_none() {
                    app.reload_tree(None, cx);
                }
                if app.page.read(cx).page_id() == Some(c.page_id.as_str()) {
                    app.page.update(cx, |p, cx| p.live_refresh(cx));
                }
            })
            .ok();
            if !deletes {
                cx.background_executor().timer(fold).await;
            }
            this.update(cx, |app, cx| {
                if app.db != db {
                    return;
                }
                cx.update_global::<Conflicts, _>(|g, _| {
                    g.list = Rc::new(g.list.iter().filter(|c| c.id != id).cloned().collect());
                });
                app.conflicts_changed(cx);
                app.cloud_load_conflicts(cx);
            })
            .ok();
        })
        .detach();
    }
}

/// What this computer calls itself, for the other devices to say who changed something.
fn device_name() -> Option<String> {
    #[cfg(windows)]
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    #[cfg(unix)]
    let name = {
        let mut buf = [0u8; 256];
        // SAFETY: gethostname writes at most `len` bytes into the buffer it is given; the last stays 0.
        let ok = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len() - 1) } == 0;
        ok.then(|| String::from_utf8_lossy(&buf[..buf.iter().position(|b| *b == 0).unwrap_or(0)]).into_owned())
    };
    #[cfg(target_arch = "wasm32")]
    let name = crate::web::browser();
    let name = name?;
    let name = name.trim().trim_end_matches(".local").trim_end_matches(".lan");
    (!name.is_empty()).then(|| name.to_string())
}

// ------------------------------------------------------------------ words

/// The conflicts with their words. Those of pages in the trash wait there.
fn read(s: &mut Store) -> Result<Vec<Shown>> {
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
        out.push(words(&c, meta, block, blocks, &me));
    }
    Ok(out)
}

fn who(side: Option<&ConflictSide>) -> String {
    side.and_then(|s| s.name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| tr!("cloud-conflict-other"))
}

/// `me`: this device, which may be the one that deleted.
fn words(c: &CrdtConflict, meta: &folio_core::PageMeta, block: Option<&Block>, blocks: &[Block], me: &str) -> Shown {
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
            choices = here.into_iter().chain(there).map(|v| choice(v, &field)).collect();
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
        title: title.into(),
        page_title: page_title.into(),
        text: text.into(),
        choices,
        leaving: false,
    }
}

fn choice(v: &ConflictValue, f: &Field) -> Choice {
    let who = if v.here { tr!("cloud-conflict-here") } else { who(v.by.first()) };
    let mut first = who.chars();
    let who: String = first.next().map(|c| c.to_uppercase().chain(first).collect()).unwrap_or_default();
    let label = f.display(&v.value).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| tr!("cloud-conflict-empty"));
    Choice { who: who.into(), label: label.into(), value: v.value.clone() }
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
    let p = crate::markup::parse(s);
    p.segs.iter().filter(|g| !g.marker).map(|g| &s[g.range.clone()]).collect()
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
    fn display(&self, v: &Value) -> Option<String> {
        if v.is_null() {
            return None;
        }
        Some(match &self.how {
            How::Plain => match v {
                Value::Number(n) => crate::page_props::format_number(n.as_f64()?),
                v => db_value::display(v),
            },
            How::Date => {
                let Some(day) = db_value::day_of(v) else { return Some(db_value::display(v)) };
                let time = v.as_str().and_then(|s| task_block::split_stamp(Some(s)).1);
                let day = crate::cal_model::day_short(day);
                time.map_or(day.clone(), |t| format!("{day}, {t}"))
            }
            How::Minutes => task_block::fmt_minutes(v.as_i64()?),
            How::Priority => match v.as_str().and_then(folio_store::TaskPriority::parse) {
                Some(p) => task_block::priority_label(p).to_string(),
                None => return None,
            },
            How::Repeat => match v.as_str()? {
                "none" | "" => return None,
                r => crate::task_view::recurrence_label(r).to_string(),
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
                let now = crate::clock::Clock::now();
                let p = Prop { value: v.clone(), ..(**p).clone() };
                match p.ty {
                    crate::page_props::PropType::MultiSelect => multi_values(v).join(", "),
                    _ => p.display(now.offset_ms, folio_store::queries::civil_from_days(now.today()).0)?,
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
        let l = read(&mut a).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].title.as_ref(), l[0].page_title.as_ref()), ("Fecha de «Enviar el informe»", "Informe"));
        let c: Vec<_> = l[0].choices.iter().map(|c| (c.who.to_string(), c.label.to_string())).collect();
        assert!(c.contains(&("Aquí".into(), crate::cal_model::day_short(20810))), "{c:?}");
        assert!(c.contains(&("Portátil".into(), crate::cal_model::day_short(20814))), "{c:?}");
        assert!(a.resolve_value_conflict(l[0].id, &json!("2026-12-27")).unwrap());
        assert!(read(&mut a).unwrap().is_empty());
    }

    #[test]
    fn a_deleted_block_says_where() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b, p) = two(&dir);
        b.delete_block(&p, "t").unwrap();
        a.update_block_text(&p, "t", r#"{"title":"Enviar ya el informe","status":"todo"}"#).unwrap();
        a.crdt_import(&b.crdt_export_all().unwrap()).unwrap();
        let l = read(&mut a).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].text.as_ref(), "Este bloque se borró en Portátil.");
        assert_eq!(l[0].block_id.as_deref(), Some("t"));
        // And where it was deleted, it says so.
        b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
        assert_eq!(read(&mut b).unwrap()[0].text.as_ref(), "Este bloque se borró en este equipo.");
        a.trash_page(&p).unwrap();
        assert!(read(&mut a).unwrap().is_empty());
    }

    #[test]
    fn values_read_as_a_person_does() {
        let f = |how| Field { label: String::new(), how };
        assert_eq!(f(How::Plain).display(&json!(["a", "b"])).as_deref(), Some("a, b"));
        assert_eq!(f(How::Date).display(&json!("2026-12-23T10:30")), Some(format!("{}, 10:30", crate::cal_model::day_short(20810))));
        assert_eq!(f(How::Date).display(&Value::Null), None);
        let col = f(How::Column(vec![("c1".into(), "Revisión".into())]));
        assert_eq!(col.display(&json!({"columnId": "c1", "status": "todo"})).as_deref(), Some("Revisión"));
        assert_eq!(col.display(&json!({"columnId": null, "status": "done"})).as_deref(), Some(task_block::Status::Done.label()));
        assert!(device_name().is_none_or(|n| !n.is_empty()));
    }
}
