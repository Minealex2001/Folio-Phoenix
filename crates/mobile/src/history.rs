//! What a page was, and what joins it to the others.

use std::collections::HashMap;

use anyhow::Context as _;
use folio_core::Block;
use folio_store::history::SnapshotReason;
use folio_store::history_diff::{DiffCounts, RowMark, change_rows, label_said, merged_rows, reason_label};
use folio_store::links::TargetState;
use folio_store::roles::Action;

use crate::more::icon;
use crate::notebook::Notebook;
use crate::page::{self, BlockRow, plain};
use crate::{Folio, Result, lock};

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Version {
    /// Below 0: it is only in the cloud ([`Folio::bring_version`]).
    pub id: i64,
    pub at_ms: i64,
    /// Its own name, or the one Folio gave it.
    pub label: Option<String>,
    /// Why it was kept.
    pub reason: String,
    pub blocks: u32,
    /// How many blocks more or fewer than the one before.
    pub change: Option<String>,
    /// It is never cleared away.
    pub pinned: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum Against {
    /// The version alone.
    Nothing,
    /// The page as it is now.
    Now,
    /// The version before it.
    Before,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum VersionMark {
    Same,
    Added,
    Removed,
    Changed,
    Moved,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct VersionRow {
    pub row: BlockRow,
    pub mark: VersionMark,
    /// What it said before.
    pub before: Option<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct VersionLook {
    pub title: String,
    pub icon: Option<String>,
    pub at_ms: i64,
    pub rows: Vec<VersionRow>,
    /// How many of each kind of change; nothing to compare, empty.
    pub summary: String,
    /// The title that is not the same.
    pub other_title: Option<String>,
    /// There is a version before it.
    pub has_before: bool,
}

fn compare(old: &[Block], new: &[Block]) -> (Vec<VersionRow>, String) {
    let (blocks, marks) = merged_rows(old, new);
    let mut n = DiffCounts::default();
    for i in change_rows(&marks) {
        match &marks[i] {
            RowMark::Added => n.added += 1,
            RowMark::Removed => n.removed += 1,
            RowMark::Changed { .. } => n.changed += 1,
            RowMark::Moved => n.moved += 1,
            RowMark::Same => {}
        }
    }
    let mut of: HashMap<String, RowMark> = blocks.iter().map(|b| b.id.clone()).zip(marks).collect();
    let rows = page::rows(&blocks, false)
        .into_iter()
        .map(|row| {
            let (mark, before) = match of.remove(&row.id) {
                Some(RowMark::Added) => (VersionMark::Added, None),
                Some(RowMark::Removed) => (VersionMark::Removed, None),
                Some(RowMark::Moved) => (VersionMark::Moved, None),
                Some(RowMark::Changed { before, fields }) => {
                    // The text of the others is how Folio keeps them, not something to read.
                    let read = fields.contains(&"text") && !row.text.is_empty() && row.task.is_none();
                    (VersionMark::Changed, read.then(|| plain(&before).chars().take(240).collect::<String>()).filter(|b| !b.trim().is_empty()))
                }
                _ => (VersionMark::Same, None),
            };
            VersionRow { row, mark, before }
        })
        .collect();
    (rows, n.summary())
}

#[uniffi::export]
impl Notebook {
    /// The newest first, with those that are only in the cloud.
    pub fn versions(&self, id: String) -> Result<Vec<Version>> {
        self.read(|s| {
            let all = s.list_snapshots(&id)?;
            let before = (0..all.len()).map(|i| all.get(i + 1).map(|o| o.n_blocks)).collect::<Vec<_>>();
            Ok(all
                .into_iter()
                .zip(before)
                .map(|(v, before)| Version {
                    id: v.id,
                    at_ms: v.created_at_ms,
                    label: v.label.as_deref().map(str::trim).filter(|l| !l.is_empty()).map(label_said),
                    reason: reason_label(v.reason).to_owned(),
                    blocks: v.n_blocks as u32,
                    change: before.filter(|b| *b != v.n_blocks).and_then(|b| folio_store::history_diff::size_hint(v.n_blocks, Some(b))),
                    pinned: v.pinned,
                })
                .collect())
        })
    }

    pub fn version(&self, version: i64, against: Against) -> Result<VersionLook> {
        self.read(|s| {
            let snap = s.load_snapshot(version)?.with_context(|| folio_i18n::tr!("views-history-err-gone"))?;
            let page = snap.info.page_id.clone();
            let all = s.list_snapshots(&page)?;
            // One that is only in the cloud cannot be read here.
            let before = all.iter().position(|i| i.id == version).and_then(|p| all.get(p + 1)).map(|i| i.id).filter(|i| *i > 0);
            let title = snap.meta.title.clone();
            let mut other = None;
            let (rows, summary) = match (against, before) {
                (Against::Now, _) => {
                    let now = s.page_title(&page)?;
                    other = now.filter(|n| *n != title).map(|n| folio_i18n::tr!("views-history-title-now", title = plain(&n)));
                    compare(&snap.blocks, &s.load_blocks(&page)?)
                }
                (Against::Before, Some(b)) => {
                    let old = s.load_snapshot(b)?.with_context(|| folio_i18n::tr!("views-history-err-gone"))?;
                    other = (old.meta.title != title).then(|| folio_i18n::tr!("views-history-title-before", title = plain(&old.meta.title)));
                    compare(&old.blocks, &snap.blocks)
                }
                _ => (page::rows(&snap.blocks, false).into_iter().map(|row| VersionRow { row, mark: VersionMark::Same, before: None }).collect(), String::new()),
            };
            Ok(VersionLook { title: plain(&title), icon: icon(snap.meta.emoji), at_ms: snap.info.created_at_ms, rows, summary, other_title: other, has_before: before.is_some() })
        })
    }

    /// The page as it was. How it is now is kept as another version.
    pub fn restore_version(&self, version: i64) -> Result<()> {
        self.write(|s| s.restore_snapshot(version).map(|_| ()))
    }

    /// A version of the page as it is, if a while has passed since the last (the desktop does the same as it is used).
    pub fn keep_version(&self, id: String) -> Result<()> {
        if !self.read(|s| Ok(s.may(Action::Edit)))? {
            return Ok(());
        }
        self.write(|s| s.maybe_auto_snapshot(&id, std::time::Duration::from_secs(600)).map(|_| ()))
    }

    /// The page as it is, now, because the person says so.
    pub fn save_version(&self, id: String, label: Option<String>) -> Result<()> {
        let label = label.map(|l| l.trim().to_owned()).filter(|l| !l.is_empty());
        self.write(|s| s.create_snapshot(&id, SnapshotReason::Manual, label.as_deref()).map(|_| ()))
    }

    /// Empty: none.
    pub fn name_version(&self, version: i64, label: String) -> Result<()> {
        let label = Some(label.trim()).filter(|l| !l.is_empty());
        self.write(|s| s.set_snapshot_label(version, label).map(|_| ()))
    }

    pub fn pin_version(&self, version: i64, pinned: bool) -> Result<()> {
        self.write(|s| s.set_snapshot_pinned(version, pinned).map(|_| ()))
    }

    pub fn delete_version(&self, version: i64) -> Result<()> {
        self.write(|s| s.delete_snapshot(version).map(|_| ()))
    }
}

#[uniffi::export]
impl Folio {
    /// A version that is only in the cloud, brought here. What it is called now.
    pub fn bring_version(&self, version: i64) -> Result<i64> {
        let me = &self.0;
        let n = lock(&me.open).clone().context("no notebook is open")?;
        let engine = lock(&me.signed).as_ref().map(|s| s.engine.clone());
        let (Some(nb), Some(engine)) = (n.cloud(), engine) else {
            return Err(anyhow::anyhow!(folio_i18n::tr!("cloud-set-err-offline")).into());
        };
        let uid = n.read(|s| s.cloud_version_of(version))?.and_then(|u| u.parse().ok());
        let here = match uid {
            Some(u) => me.rt.block_on(engine.fetch_version(nb, u)).map_err(anyhow::Error::from)?,
            None => None,
        };
        Ok(here.with_context(|| folio_i18n::tr!("cloud-set-err-gone"))?)
    }
}

/// How many of each, at most; the desktop has the same.
const NAMED: usize = 500;
const UNTIED: usize = 40;

/// Where a page is named, or what it names.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Tie {
    /// The page it goes to; of a broken one, none.
    pub page: Option<String>,
    pub title: String,
    pub icon: Option<String>,
    /// The words around it.
    pub said: String,
    /// The block with those words.
    pub block: String,
    /// How many times that page names this one.
    pub times: u32,
    /// In [`Ties::untied`]: it can be made a link here.
    pub can: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Ties {
    /// The pages that name this one.
    pub here: Vec<Tie>,
    /// Those this one names.
    pub out: Vec<Tie>,
    /// Those that say its title without a link.
    pub untied: Vec<Tie>,
    /// Those of this page that go nowhere.
    pub broken: Vec<Tie>,
}

#[uniffi::export]
impl Notebook {
    pub fn ties(&self, id: String) -> Result<Ties> {
        self.here(|s| {
            crate::graph::index(s)?;
            let here = s
                .backlinks(&id, NAMED)?
                .into_iter()
                .filter(|g| !g.trashed)
                .map(|g| {
                    let first = g.links.first();
                    Tie {
                        page: Some(g.page_id.clone()),
                        title: plain(&g.title),
                        icon: icon(g.emoji.clone()),
                        said: first.map(|l| plain(&l.snippet)).unwrap_or_default(),
                        block: first.map(|l| l.block_id.clone()).unwrap_or_default(),
                        times: g.links.len() as u32,
                        can: false,
                    }
                })
                .collect();
            let mut out: Vec<Tie> = Vec::new();
            let mut broken = Vec::new();
            for l in s.outgoing(&id)? {
                let title = plain(l.title.as_deref().unwrap_or_default());
                let tie = Tie { page: Some(l.target.clone()), title, icon: icon(l.emoji), said: plain(&l.snippet), block: l.block_id, times: 1, can: false };
                match l.state {
                    TargetState::Live => match out.iter_mut().find(|t| t.page == tie.page) {
                        Some(t) => t.times += 1,
                        None => out.push(tie),
                    },
                    TargetState::Trashed => {
                        let title = if tie.title.trim().is_empty() { folio_i18n::tr!("common-untitled") } else { tie.title };
                        broken.push(Tie { page: None, title: folio_i18n::tr!("views-links-trashed", title = title), ..tie })
                    }
                    TargetState::Missing => broken.push(Tie { page: None, title: folio_i18n::tr!("views-links-gone"), ..tie }),
                }
            }
            let may = s.may(Action::Edit);
            let untied = s
                .unlinked_mentions(&id, UNTIED)?
                .into_iter()
                .map(|m| Tie { page: Some(m.page_id), title: plain(&m.title), icon: icon(m.emoji), said: plain(&m.snippet), block: m.block_id, times: 1, can: m.linkable && may })
                .collect();
            Ok(Ties { here, out, untied, broken })
        })
    }

    /// Make the words of a [`Ties::untied`] a link to `page`. Whether there was still something to do.
    pub fn tie(&self, block: String, page: String) -> Result<bool> {
        self.write(|s| s.link_unlinked_mention(&block, &page))
    }
}
