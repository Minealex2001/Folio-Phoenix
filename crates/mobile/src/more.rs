//! The rest of a notebook on the phone: what a page has besides its text, its trash, favourites, versions, and what
//! is caught in a line.

use anyhow::{Context as _, Result as Res, ensure};
use folio_store::queries::{days_from_civil, iso_date};
use folio_store::{BlockPatch, Store, dateparse};
use serde_json::{Map, Value, json};
use folio_cloud_proto::Uuid;

use crate::notebook::{Notebook, PageRow};
use crate::page::{self, plain};
use crate::{Result, lock};

/// Each person's own settings of the notebook (`crates/app/src/notebook_prefs.rs`): they go to their other devices.
const PREFS: &str = "settings.notebook";
const FAVORITES: &str = "favorites";

/// What is drawn over a page: one of the colours of the desktop, or a picture.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Cover {
    pub color: Option<String>,
    pub picture: Option<String>,
}

/// A page named somewhere else.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Link {
    pub page: String,
    pub title: String,
    pub icon: Option<String>,
}

/// A page small, as in the tabs.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Glance {
    pub page: String,
    pub title: String,
    pub icon: Option<String>,
    pub cover: Option<Cover>,
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Version {
    pub id: i64,
    pub at_ms: i64,
    pub title: String,
    pub blocks: u32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Trashed {
    pub page: String,
    pub title: String,
    pub icon: Option<String>,
    pub at_ms: Option<i64>,
    /// Pages in it.
    pub below: u32,
}

/// What a line says: «Llamar al dentista mañana a las 10».
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Understood {
    pub title: String,
    /// `YYYY-MM-DD`.
    pub day: Option<String>,
    pub minute: Option<u32>,
    pub priority: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct UndoLook {
    pub undo: bool,
    pub redo: bool,
}

fn day(today: &str) -> i64 {
    let n = |r: std::ops::Range<usize>| today.get(r).and_then(|s| s.parse::<i64>().ok());
    match (n(0..4), n(5..7), n(8..10)) {
        (Some(y), Some(m), Some(d)) => days_from_civil(y, m, d),
        _ => 0,
    }
}

/// What is understood in `line`, `today` being `YYYY-MM-DD`.
#[uniffi::export]
pub fn understood(line: String, today: String) -> Understood {
    let p = dateparse::parse(&line, day(&today), &[]);
    Understood {
        title: if p.title.is_empty() { line.trim().into() } else { p.title.clone() },
        day: p.due_day.map(iso_date),
        minute: p.time.map(|(h, m)| h * 60 + m),
        priority: p.priority.map(|p| dateparse::priority_name(p).into()),
        tags: p.tags,
    }
}

/// Something written down from what was said, and where it is.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Told {
    /// Empty: it is in no page.
    pub page: String,
    pub id: String,
    pub title: String,
    pub day: Option<String>,
    pub minute: Option<u32>,
    /// The name of its page or calendar.
    pub into: String,
}

/// As text: a picture used as an icon is not shown on the phone.
pub(crate) fn icon(i: Option<String>) -> Option<String> {
    i.filter(|i| folio_core::icon::text(Some(i)).is_some())
}

pub(crate) fn cover(extra: &Map<String, Value>) -> Option<Cover> {
    let c = extra.get("cover")?;
    let v = c.get("value")?.as_str()?.to_string();
    Some(match c.get("kind")?.as_str()? {
        "color" => Cover { color: Some(v), picture: None },
        _ => Cover { color: None, picture: folio_store::attachments::attachment_hash_from_path(&v) },
    })
}

/// The properties with a value, in words, as the desktop's line under the title (`page_props.rs`).
pub(crate) fn properties(extra: &Map<String, Value>) -> Vec<String> {
    let of = |p: &Value| -> Option<String> {
        if p.get("visibility").and_then(Value::as_str) == Some("hidden") {
            return None;
        }
        let v = p.get("value").filter(|v| !v.is_null())?;
        let name = p.get("name").and_then(Value::as_str).unwrap_or_default();
        let words = match p.get("type").and_then(Value::as_str)? {
            "checkbox" => return (v.as_bool() == Some(true)).then(|| format!("✓ {name}")),
            "date" => {
                let ms = v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))?;
                // A day is kept as its midnight where it was written: the nearest one is that day.
                iso_date((ms + 43_200_000).div_euclid(86_400_000))
            }
            "multi_select" => v.as_array()?.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
            _ => v.as_str().map_or_else(|| v.to_string(), str::to_string),
        };
        (!words.trim().is_empty()).then(|| format!("{name}: {}", words.trim()))
    };
    extra.get("properties").and_then(Value::as_array).map(|a| a.iter().filter_map(of).collect()).unwrap_or_default()
}

pub(crate) fn tags(extra: &Map<String, Value>) -> Vec<String> {
    extra.get("tags").and_then(Value::as_array).map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

pub(crate) fn prefs(s: &Store) -> Res<Map<String, Value>> {
    Ok(s.kv_get(PREFS)?.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default())
}

pub(crate) fn set_prefs(s: &mut Store, p: &Map<String, Value>) -> Res<()> {
    s.kv_set(PREFS, &serde_json::to_vec(p)?)
}

pub(crate) fn favorites(s: &Store) -> Res<Vec<String>> {
    Ok(prefs(s)?.get(FAVORITES).and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default())
}

/// The page where what is caught goes: the desktop's «Inbox» (`crates/app/src/screens.rs`), whatever language it was made in.
pub(crate) fn inbox(s: &mut Store) -> Res<String> {
    let id = "shell-misc-inbox-title";
    let here = folio_i18n::tr(id);
    for t in std::iter::once(here.clone()).chain(folio_i18n::Lang::ALL.into_iter().map(|l| folio_i18n::tr_in(l, id, None))) {
        if let Some(p) = s.find_root_page_by_title(&t)? {
            return Ok(p);
        }
    }
    Ok(s.create_page(None, &here)?.id)
}

fn task(s: &Store, page: &str, block: &str) -> Res<()> {
    ensure!(s.load_blocks(page)?.iter().any(|b| b.id == block && b.kind == "task"), "not a task");
    Ok(())
}

#[uniffi::export]
impl Notebook {
    // -- pages

    /// The pages that name this one.
    pub fn links(&self, id: String) -> Result<Vec<Link>> {
        self.here(|s| {
            crate::graph::index(s)?;
            Ok(s.backlinks(&id, 100)?.into_iter().filter(|g| !g.trashed).map(|g| Link { page: g.page_id, title: plain(&g.title), icon: icon(g.emoji) }).collect())
        })
    }

    /// `None`: it is gone.
    pub fn glance(&self, id: String) -> Result<Option<Glance>> {
        self.read(|s| {
            let Some(m) = s.page_meta(&id)?.filter(|m| m.trashed_at.is_none()) else { return Ok(None) };
            let lines = page::rows(&s.load_blocks(&id)?, false)
                .into_iter()
                .map(|r| if r.text.is_empty() { r.label } else { plain(&r.text) })
                .filter(|t| !t.trim().is_empty())
                .take(7)
                .map(|t| t.chars().take(80).collect())
                .collect();
            Ok(Some(Glance { page: id.clone(), title: plain(&m.title), icon: icon(m.emoji), cover: cover(&m.extra), lines }))
        })
    }

    pub fn set_icon(&self, id: String, icon: Option<String>) -> Result<()> {
        self.write(|s| s.set_page_icon(&id, icon.as_deref().filter(|i| !i.trim().is_empty())).map(|_| ()))
    }

    /// One of the desktop's colours; `None` takes the cover away.
    pub fn set_cover(&self, id: String, color: Option<String>) -> Result<()> {
        self.write(|s| s.set_page_field(&id, "cover", color.map(|c| json!({ "kind": "color", "value": c }))).map(|_| ()))
    }

    pub fn set_cover_picture(&self, id: String, bytes: Vec<u8>, name: String) -> Result<()> {
        self.write(|s| {
            let path = store_picture(s, &bytes, &name)?;
            s.set_page_field(&id, "cover", Some(json!({ "kind": "image", "value": path }))).map(|_| ())
        })
    }

    pub fn set_tags(&self, id: String, tags: Vec<String>) -> Result<()> {
        self.write(|s| s.set_page_field(&id, "tags", Some(json!(tags))).map(|_| ()))
    }

    /// The favourites there still are, in their order.
    pub fn favorites(&self) -> Result<Vec<PageRow>> {
        let tree = self.tree()?;
        let f = self.read(favorites)?;
        Ok(f.iter().filter_map(|id| tree.iter().find(|p| p.id == *id).cloned()).collect())
    }

    pub fn set_favorite(&self, id: String, on: bool) -> Result<()> {
        self.write(|s| {
            let mut f = favorites(s)?;
            f.retain(|x| *x != id);
            if on {
                f.push(id.clone());
            }
            let mut p = prefs(s)?;
            p.insert(FAVORITES.into(), json!(f));
            set_prefs(s, &p)
        })
    }

    /// Those of this phone's notebook, the newest first.
    pub fn versions(&self, id: String) -> Result<Vec<Version>> {
        self.read(|s| Ok(s.list_snapshots(&id)?.into_iter().filter(|v| v.id > 0).map(|v| Version { id: v.id, at_ms: v.created_at_ms, title: plain(&v.title), blocks: v.n_blocks as u32 }).collect()))
    }

    /// The page as it was. How it is now is kept as another version.
    pub fn restore_version(&self, version: i64) -> Result<()> {
        self.write(|s| s.restore_snapshot(version).map(|_| ()))
    }

    /// A version of the page as it is, if a while has passed since the last (the desktop does the same as it is used).
    pub fn keep_version(&self, id: String) -> Result<()> {
        if !self.read(|s| Ok(s.may(folio_store::roles::Action::Edit)))? {
            return Ok(());
        }
        self.write(|s| s.maybe_auto_snapshot(&id, std::time::Duration::from_secs(600)).map(|_| ()))
    }

    pub fn trash(&self) -> Result<Vec<Trashed>> {
        self.read(|s| Ok(s.list_trashed_pages()?.into_iter().map(|t| Trashed { page: t.id, title: plain(&t.title), icon: icon(t.emoji), at_ms: t.trashed_at_ms, below: t.child_count as u32 }).collect()))
    }

    pub fn untrash(&self, id: String) -> Result<()> {
        self.write(|s| s.restore_trashed_page(&id).map(|_| ()))
    }

    /// For good.
    pub fn purge(&self, id: String) -> Result<()> {
        self.write(|s| s.purge_trashed_page(&id).map(|_| ()))
    }

    /// Everything in the trash, for good.
    pub fn empty_trash(&self) -> Result<()> {
        self.write(|s| s.empty_trash().map(|_| ()))
    }

    // -- tasks

    /// A task from a line, with what is understood in it, at the end of the inbox or of `page`.
    pub fn catch_task(&self, line: String, today: String, page: Option<String>) -> Result<()> {
        self.tell_task(line, today, page).map(|_| ())
    }

    /// The same, and what came of it. A `page` that is not there any more is the inbox.
    pub fn tell_task(&self, line: String, today: String, page: Option<String>) -> Result<Told> {
        self.write(|s| {
            let line = line.trim();
            ensure!(!line.is_empty(), "nothing to add");
            let p = dateparse::parse(line, day(&today), &[]);
            let text = p.task_json(if p.title.is_empty() { line } else { &p.title });
            let page = match page {
                Some(p) if s.page_tree()?.iter().any(|e| e.meta.id == p) => p,
                _ => inbox(s)?,
            };
            let id = page::append(s, &page, "task", &text)?;
            let into = s.page_tree()?.iter().find(|e| e.meta.id == page).map(|e| page::plain(&e.meta.title)).unwrap_or_default();
            let title = if p.title.is_empty() { line.to_string() } else { p.title.clone() };
            Ok(Told { page, id, title, day: p.due_day.map(iso_date), minute: p.time.map(|(h, m)| h * 60 + m), into })
        })
    }

    /// What another app shares: a block for each paragraph at the end of `page`, or of the inbox. Says which page.
    pub fn keep_text(&self, page: Option<String>, text: String) -> Result<String> {
        let page = page.map_or_else(|| self.inbox_page(), Ok)?;
        self.change(&page, None, |s| {
            for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
                page::append(s, &page, "paragraph", l)?;
            }
            Ok(())
        })?;
        Ok(page)
    }

    pub fn keep_picture(&self, page: Option<String>, bytes: Vec<u8>, name: String) -> Result<String> {
        let page = page.map_or_else(|| self.inbox_page(), Ok)?;
        self.change(&page, None, |s| {
            let path = store_picture(s, &bytes, &name)?;
            page::append(s, &page, "image", &path)
        })?;
        Ok(page)
    }

    /// The page for what is caught.
    pub fn inbox_page(&self) -> Result<String> {
        self.write(inbox)
    }

    /// `due`: `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`; `None` takes it away.
    pub fn plan_task(&self, page: String, block: String, due: Option<String>) -> Result<()> {
        self.change(&page, None, |s| page::task_field(s, &page, &block, "dueDate", due.as_deref()))
    }

    pub fn set_priority(&self, page: String, block: String, priority: Option<String>) -> Result<()> {
        self.change(&page, None, |s| page::task_field(s, &page, &block, "priority", priority.as_deref()))
    }

    /// `todo`, `in_progress` or `done`.
    pub fn set_status(&self, page: String, block: String, status: String) -> Result<()> {
        self.change(&page, None, |s| {
            task(s, &page, &block)?;
            page::set_status(s, &page, &block, &status)
        })
    }

    // -- blocks

    pub fn duplicate(&self, page: String, blocks: Vec<String>) -> Result<()> {
        self.change(&page, None, |s| {
            let all = s.load_blocks(&page)?;
            for b in all.iter().filter(|b| blocks.contains(&b.id)) {
                let mut n = b.clone();
                n.id = Uuid::new_v4().to_string();
                s.insert_block_between(&page, Some(&b.id), None, &n)?;
                page::refer(s, &page, &n)?;
            }
            Ok(())
        })
    }

    pub fn delete_blocks(&self, page: String, blocks: Vec<String>) -> Result<()> {
        self.change(&page, None, |s| {
            for b in &blocks {
                s.delete_block(&page, b)?;
            }
            Ok(())
        })
    }

    /// To the end of another page.
    pub fn move_blocks(&self, page: String, blocks: Vec<String>, to: String) -> Result<()> {
        self.change(&page, None, |s| {
            ensure!(page != to, "it is there already");
            let all = s.load_blocks(&page)?;
            for b in all.iter().filter(|b| blocks.contains(&b.id)) {
                let mut n = b.clone();
                n.id = Uuid::new_v4().to_string();
                n.depth = 0;
                let last = s.load_blocks(&to)?.last().map(|b| b.id.clone());
                s.insert_block_between(&to, last.as_deref(), None, &n)?;
                page::refer(s, &to, &n)?;
                s.delete_block(&page, &b.id)?;
            }
            Ok(())
        })
    }

    /// Dragged: right after `after`, or first.
    pub fn place(&self, page: String, block: String, after: Option<String>) -> Result<()> {
        self.change(&page, None, |s| {
            let all = s.load_blocks(&page)?;
            let others: Vec<&str> = all.iter().map(|b| b.id.as_str()).filter(|b| *b != block).collect();
            let at = match &after {
                Some(a) => others.iter().position(|b| b == a).context("the block is gone")? + 1,
                None => 0,
            };
            s.move_block(&page, &block, after.as_deref(), others.get(at).copied())?;
            // Never further in than one below the one before it.
            let most = at.checked_sub(1).and_then(|i| all.iter().find(|b| b.id == others[i])).map_or(0, |b| b.depth + 1);
            if let Some(b) = all.iter().find(|b| b.id == block).filter(|b| b.depth > most) {
                s.update_block_fields(&page, &b.id, &BlockPatch { depth: Some(most), ..Default::default() })?;
            }
            Ok(())
        })
    }

    /// A picture called `id` after `after`, or at the end.
    pub fn add_picture(&self, page: String, after: Option<String>, bytes: Vec<u8>, name: String, id: String) -> Result<()> {
        self.change(&page, None, |s| {
            let path = store_picture(s, &bytes, &name)?;
            page::put(s, &page, after.as_deref(), "image", &path, &id)
        })
    }

    pub fn undo(&self, page: String) -> Result<bool> {
        self.turn_back(&page, false)
    }

    pub fn redo(&self, page: String) -> Result<bool> {
        self.turn_back(&page, true)
    }

    pub fn undo_look(&self, page: String) -> UndoLook {
        let (undo, redo) = lock(&self.steps).can(&page);
        UndoLook { undo, redo }
    }
}

impl Notebook {
    fn turn_back(&self, page: &str, again: bool) -> Result<bool> {
        self.write(|s| lock(&self.steps).back(s, page, again))
    }

    /// Something done to the blocks of `page`, that can be undone. `typed`: what was written in this block.
    pub(crate) fn change<T>(&self, page: &str, typed: Option<&str>, f: impl FnOnce(&mut Store) -> Res<T>) -> Result<T> {
        self.write(|s| {
            let before = s.load_blocks(page)?;
            let r = f(s)?;
            lock(&self.steps).note(page, before, s.load_blocks(page)?, typed);
            Ok(r)
        })
    }
}

/// Where the blocks say it is.
pub(crate) fn store_picture(s: &mut Store, bytes: &[u8], name: &str) -> Res<String> {
    let a = s.add_attachment_bytes(bytes, Some(name), None)?;
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric())).unwrap_or_else(|| "jpg".into());
    Ok(format!("attachments/{}.{ext}", a.hash))
}
