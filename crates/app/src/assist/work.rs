//! What it does in the notebook without asking a model: the task or the event as Quill would write them (`folio_quill`'s own
//! actions, so they are listed and undone like any other change), and what has a name.

use folio_llm::ToolCall;
use folio_quill::actions::{self, Op, Plan, PlanCtx, UndoCtx, UndoOutcome};
use folio_quill::tools::{self, AppearanceChange};
use folio_store::{CHANGE_UNDONE, QuillNewChange, Store, dateparse};
use folio_ui::IconName;
use folio_ui::mascot::rig::Prop;
use serde_json::{Value, json};

use super::brain::{Done, Note};
use crate::quill::service::NbCtx;

const LONG: web_time::Duration = web_time::Duration::from_secs(30);

/// What would be written, and as it is shown before.
pub struct Paper {
    pub plan: Plan,
    pub item: Done,
}

pub struct Written {
    pub change: i64,
    pub page: Option<String>,
    pub tree: bool,
}

fn call(name: &str, arguments: Value) -> ToolCall {
    ToolCall { id: "assist".into(), name: name.into(), raw: arguments.to_string(), arguments, valid_json: true }
}

/// «mañana, 10:00»
fn when(p: &dateparse::Parsed, today: i64) -> String {
    let day = p.due_day.map(|d| crate::clock::due_label(&folio_store::queries::iso_date(d), today));
    let time = p.time.map(|(h, m)| format!("{h}:{m:02}"));
    [day, time].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// Off the window's thread. `page`: where tasks go; none, the inbox.
pub fn look(nb: &NbCtx, what: Note, line: &str, today: i64, page: Option<String>, look: AppearanceChange) -> Option<Paper> {
    let p = dateparse::parse(line, today, &[]);
    let title = {
        let t = if p.title.trim().is_empty() { line.trim() } else { p.title.trim() };
        let mut c = t.chars();
        c.next().map(|f| f.to_uppercase().chain(c).collect::<String>())?
    };
    let ctx = PlanCtx { appearance: look };
    match what {
        Note::Task => {
            let page = page.or_else(|| inbox(nb))?;
            let store = crate::opener::open_reader(&nb.db).ok()?;
            let mut plan = actions::plan(&store, &call(tools::T_CREATE_TASK, json!({ "page": page, "title": title })), &ctx).ok()?;
            // (the tool only takes a day: this keeps the hour, the tags…)
            if let Op::AddBlocks { blocks, .. } = &mut plan.op
                && let Some(b) = blocks.first_mut()
            {
                b.text = p.task_json(&title);
            }
            Some(Paper { plan, item: Done::new(IconName::CircleCheck, title, Prop::Check).sub(when(&p, today)) })
        }
        Note::Event => {
            let store = crate::opener::open_reader(&nb.db).ok()?;
            let day = p.due_day.unwrap_or(today);
            let mut args = json!({ "title": title, "date": folio_store::queries::iso_date(day) });
            if let Some((h, m)) = p.time {
                args["start_time"] = json!(format!("{h:02}:{m:02}"));
            }
            let plan = actions::plan(&store, &call(tools::T_CREATE_EVENT, args), &ctx).ok()?;
            let p = dateparse::Parsed { due_day: Some(day), ..p };
            Some(Paper { plan, item: Done::new(IconName::Calendar, title, Prop::Calendar).sub(when(&p, today)) })
        }
    }
}

/// The page of the tasks that say no page, made the first time.
fn inbox(nb: &NbCtx) -> Option<String> {
    let found = {
        let store = crate::opener::open_reader(&nb.db).ok()?;
        crate::screens::inbox_titles().iter().find_map(|t| store.find_root_page_by_title(t).ok().flatten())
    };
    found.or_else(|| Some(nb.writer.create_page(None, &crate::screens::inbox_title()).recv_timeout(LONG).ok()?.ok()?.id))
}

/// The answer that is seen, made a page or a task: he pressed it, so it is not asked.
pub fn keep(nb: &NbCtx, task: bool, title: &str, text: &str, page: Option<String>, look: AppearanceChange) -> Option<Plan> {
    let c = if task {
        call(tools::T_CREATE_TASK, json!({ "page": page.or_else(|| inbox(nb))?, "title": title, "description": text }))
    } else {
        call(tools::T_CREATE_PAGE, json!({ "title": title, "markdown": text }))
    };
    let store = crate::opener::open_reader(&nb.db).ok()?;
    actions::plan(&store, &c, &PlanCtx { appearance: look }).ok()
}

/// Off the window's thread.
pub fn write(nb: &NbCtx, plan: Plan, permission: &'static str) -> Option<Written> {
    let started = web_time::Instant::now();
    let action = plan.action;
    let rx = nb.writer.run_job("quill-change", move |s| {
        let a = actions::apply(s, &plan).map_err(anyhow::Error::msg)?;
        let change = s.quill_change_insert(&QuillNewChange {
            conversation_id: None,
            message_id: None,
            client: None,
            action: plan.action.id().to_string(),
            tool: plan.tool.clone(),
            page_id: a.page_id.clone(),
            summary: a.summary.clone(),
            permission: permission.to_string(),
            undo: a.undo.to_json(),
            snapshot_id: a.snapshot_id,
        })?;
        Ok(Written { change, page: a.page_id, tree: a.tree_changed })
    });
    match rx.recv_timeout(LONG) {
        Ok(Ok(w)) => {
            crate::diag::info("assistant: change applied", &[("action", action.id().into()), ("change", w.change.into()), ("ms", crate::diag::since(started))]);
            Some(w)
        }
        Ok(Err(e)) => {
            crate::diag::warn("assistant: could not write it", &[("action", action.id().into()), ("message_chars", e.chars().count().into())]);
            None
        }
        Err(_) => {
            crate::diag::warn("assistant: the writer did not answer", &[("action", action.id().into())]);
            None
        }
    }
}

/// `None`: it could not be undone (it changed since).
pub fn undo(nb: &NbCtx, change: i64, look: AppearanceChange) -> Option<(Option<String>, bool)> {
    let rx = nb.writer.run_job("quill-undo", move |s| {
        let Some(row) = s.quill_change(change)? else { return Ok(None) };
        let Some(u) = actions::Undo::from_json(&row.undo) else { return Ok(None) };
        Ok(match actions::undo(s, &u, &UndoCtx { snapshot_id: row.snapshot_id, appearance: look }).map_err(anyhow::Error::msg)? {
            UndoOutcome::Done { page_id, tree_changed } => {
                s.quill_change_set_state(change, CHANGE_UNDONE)?;
                Some((page_id, tree_changed))
            }
            _ => None,
        })
    });
    rx.recv_timeout(LONG).ok()?.ok()?
}

/// A page found by its title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paged {
    pub id: String,
    pub title: String,
    /// The name of its notebook, and its id when it is not the open one.
    pub book: String,
    pub far: Option<String>,
}

/// Pages with these words in their title: those of the open notebook first, and the shortest of each. `all`: also those of the
/// notebooks without a password.
pub fn pages(nb: &NbCtx, all: bool, said: &str, most: usize) -> Vec<Paged> {
    let of = |db: &std::path::Path, book: &str, far: Option<&str>| {
        let Ok(s) = crate::opener::open_reader(db) else { return Vec::new() };
        titled(&s, said).into_iter().map(|(id, title)| Paged { id, title, book: book.into(), far: far.map(Into::into) }).collect()
    };
    let mut out = of(&nb.db, &nb.name, None);
    if all {
        for n in crate::quill::others::others(&nb.db).into_iter().filter(|n| !crate::keys::is_encrypted(&n.db)) {
            out.extend(of(&n.db, &n.name, Some(&n.id)));
        }
    }
    out.truncate(most);
    out
}

fn titled(s: &Store, said: &str) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = s
        .search(said, 40)
        .unwrap_or_default()
        .into_iter()
        .filter(|h| h.block_id.is_none() && !h.about)
        .filter_map(|h| s.quill_page_info(&h.page_id).ok().flatten().filter(|p| !p.trashed).map(|p| (p.id, p.title)))
        .collect();
    all.sort_by_key(|(_, t)| t.chars().count());
    all.dedup_by(|a, b| a.0 == b.0);
    all
}
