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

pub(crate) fn day(today: &str) -> i64 {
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

/// What can be drawn: an emoji, a letter or a picture of the notebook.
pub(crate) fn icon(i: Option<String>) -> Option<String> {
    i.filter(|i| folio_core::icon::text(Some(i)).is_some() || folio_store::attachments::attachment_hash_from_path(i).is_some())
}

pub(crate) fn cover(extra: &Map<String, Value>) -> Option<Cover> {
    let c = extra.get("cover")?;
    let v = c.get("value")?.as_str()?.to_string();
    Some(match c.get("kind")?.as_str()? {
        "color" => Cover { color: Some(v), picture: None },
        _ => Cover { color: None, picture: folio_store::attachments::attachment_hash_from_path(&v) },
    })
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

    /// To the end of `parent`; without one, to the side of the others at the top.
    pub fn move_page_to(&self, id: String, parent: Option<String>) -> Result<()> {
        self.write(|s| {
            let last = s.page_tree()?.into_iter().filter(|p| p.meta.parent_id == parent && p.meta.id != id).last().map(|p| p.meta.id);
            s.move_page(&id, parent.as_deref(), last.as_deref())
        })
    }

    /// One place up or down among its own.
    pub fn step_page(&self, id: String, up: bool) -> Result<()> {
        self.write(|s| {
            let tree = s.page_tree()?;
            let me = tree.iter().find(|p| p.meta.id == id).context("the page is gone")?;
            let own: Vec<&str> = tree.iter().filter(|p| p.meta.parent_id == me.meta.parent_id).map(|p| p.meta.id.as_str()).collect();
            let at = own.iter().position(|p| *p == id).context("the page is gone")?;
            let after = match up {
                true if at == 0 => return Ok(()),
                true => at.checked_sub(2).map(|i| own[i]),
                false => match own.get(at + 1) {
                    Some(n) => Some(*n),
                    None => return Ok(()),
                },
            };
            s.move_page(&id, me.meta.parent_id.as_deref(), after)
        })
    }

    pub fn create_folder(&self, parent: Option<String>, title: String) -> Result<String> {
        self.write(|s| Ok(s.create_folder(parent.as_deref(), title.trim())?.id))
    }

    /// A page that is a folder keeps what it had written, for when it is a page again.
    pub fn set_folder(&self, id: String, on: bool) -> Result<()> {
        self.write(|s| s.set_page_field(&id, "isFolder", Some(Value::Bool(on))).map(|_| ()))
    }

    /// The folder goes to the trash and what it holds, one level up.
    pub fn empty_folder(&self, id: String) -> Result<()> {
        self.write(|s| s.dissolve_folder(&id).map(|_| ()))
    }

    /// The first one takes in all the pages there are.
    pub fn create_section(&self, title: String) -> Result<String> {
        self.write(|s| {
            Ok(s.create_section(title.trim())?.id)
        })
    }

    /// Its pages go to the end of `to`, or to the trash with it.
    pub fn delete_section(&self, id: String, to: Option<String>) -> Result<()> {
        self.write(|s| s.delete_section(&id, to.as_deref()))
    }

    /// The last section there is goes, and its pages are at the top as before there was any.
    pub fn loose_section(&self, id: String) -> Result<()> {
        self.write(|s| {
            anyhow::ensure!(s.sections()?.iter().all(|x| x.id == id), "there are other sections");
            s.set_page_field(&id, "isSection", None)?;
            s.dissolve_folder(&id).map(|_| ())
        })
    }

    /// Nobody writes in it until it is opened again.
    pub fn lock_page(&self, id: String, on: bool) -> Result<()> {
        self.write(|s| s.set_page_field(&id, "locked", on.then_some(json!(true))).map(|_| ()))
    }

    /// The block says the same as another one, called `id`, at the end of `to`: writing in one writes in both.
    pub fn sync_block(&self, page: String, block: String, to: String, id: String) -> Result<()> {
        ensure_synced(self, &page, &block)?;
        self.change(&to, None, |s| {
            let mut b = s.load_blocks(&page)?.into_iter().find(|b| b.id == block).context("the block is gone")?;
            (b.id, b.depth) = (id, 0);
            let last = s.load_blocks(&to)?.last().map(|b| b.id.clone());
            s.insert_block_between(&to, last.as_deref(), None, &b)?;
            page::refer(s, &to, &b)
        })
    }

    /// It keeps what it says, and follows the others no longer.
    pub fn unsync_block(&self, page: String, block: String) -> Result<()> {
        self.change(&page, None, |s| {
            let mut b = s.load_blocks(&page)?.into_iter().find(|b| b.id == block).context("the block is gone")?;
            b.extra.remove(folio_store::SYNC_GROUP);
            s.update_block_fields(&page, &block, &folio_store::BlockPatch { extra: Some(b.extra), ..Default::default() })?;
            Ok(())
        })
    }

    /// The address of a page, or of one of its blocks, for another app.
    pub fn outside(&self, page: String, block: Option<String>) -> String {
        format!("folio://open/{page}?n={}{}", self.id(), block.map(|b| format!("#{b}")).unwrap_or_default())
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
    /// `with`: those folded inside it, which go along.
    pub fn place(&self, page: String, block: String, after: Option<String>, with: Vec<String>) -> Result<()> {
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
            let own = all.iter().find(|b| b.id == block).map_or(0, |b| b.depth);
            let out = own.saturating_sub(most);
            let mut last = block.clone();
            for b in all.iter().filter(|b| with.contains(&b.id)) {
                let now = s.load_blocks(&page)?;
                let next = now.iter().skip_while(|x| x.id != last).skip(1).find(|x| x.id != b.id).map(|x| x.id.clone());
                s.move_block(&page, &b.id, Some(&last), next.as_deref())?;
                if out > 0 {
                    s.update_block_fields(&page, &b.id, &BlockPatch { depth: Some(b.depth - out), ..Default::default() })?;
                }
                last = b.id.clone();
            }
            Ok(())
        })
    }

    /// A picture called `id` after `after`, or at the end.
    pub fn add_picture(&self, page: String, after: Option<String>, bytes: Vec<u8>, name: String, id: String) -> Result<()> {
        self.change(&page, None, |s| {
            let path = store_picture(s, &bytes, &name)?;
            page::put(s, &page, after.as_deref(), "image", &path, &id)?;
            crate::put::drop_empty(s, &page, after.as_deref())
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
            let now = crate::notebook::now_ms();
            if s.may(folio_store::roles::Action::Edit) {
                lock(&self.keeper).before_first_edit(s, page, now);
            }
            let before = s.load_blocks(page)?;
            let r = f(s)?;
            lock(&self.keeper).tracker.note_edit(page, now);
            lock(&self.steps).note(page, before, s.load_blocks(page)?, typed);
            Ok(r)
        })
    }
}

fn ensure_synced(n: &Notebook, page: &str, block: &str) -> Result<()> {
    n.change(page, None, |s| {
        let mut b = s.load_blocks(page)?.into_iter().find(|b| b.id == block).context("the block is gone")?;
        // As on the desktop: not what is one of a kind, nor what has a document of its own.
        anyhow::ensure!(page::TEXTS.contains(&b.kind.as_str()) || matches!(b.kind.as_str(), "image" | "table" | "divider" | "equation" | "mermaid" | "bookmark" | "file" | "audio" | "video" | "embed"), "it cannot be in two places");
        if b.extra.get(folio_store::SYNC_GROUP).and_then(Value::as_str).is_none_or(str::is_empty) {
            b.extra.insert(folio_store::SYNC_GROUP.into(), folio_store::new_sync_group().into());
            s.update_block_fields(page, block, &folio_store::BlockPatch { extra: Some(b.extra), ..Default::default() })?;
        }
        Ok(())
    })
}

/// Where a `folio://` address goes.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LinkTarget {
    pub page: String,
    pub notebook: Option<String>,
    pub block: Option<String>,
}

/// Anybody can write one, so it only ever navigates (on the desktop, `deep_link.rs`). `None`: it is not one of Folio's.
#[uniffi::export]
pub fn link_target(link: String) -> Option<LinkTarget> {
    const HEAD: &str = "folio://open/";
    let l = link.trim();
    let ok = |s: &&str| !s.is_empty() && s.len() <= 128 && s.chars().all(|c| c.is_alphanumeric() || "-_.:".contains(c)) && !s.contains("..");
    let rest = l.get(..HEAD.len()).filter(|h| h.eq_ignore_ascii_case(HEAD) && l.len() <= 512).map(|_| &l[HEAD.len()..])?;
    let (rest, block) = rest.split_once('#').map_or((rest, None), |(r, b)| (r, Some(b)));
    let (page, query) = rest.split_once('?').unwrap_or((rest, ""));
    let page = Some(page.trim_end_matches('/')).filter(ok)?;
    if block.is_some_and(|b| !ok(&b)) {
        return None;
    }
    let notebook = query.split('&').find_map(|p| p.strip_prefix("n=")).filter(ok);
    Some(LinkTarget { page: page.into(), notebook: notebook.map(String::from), block: block.map(String::from) })
}

/// Where the blocks say it is.
pub(crate) fn store_picture(s: &mut Store, bytes: &[u8], name: &str) -> Res<String> {
    let a = s.add_attachment_bytes(bytes, Some(name), None)?;
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric())).unwrap_or_else(|| "jpg".into());
    Ok(format!("attachments/{}.{ext}", a.hash))
}
