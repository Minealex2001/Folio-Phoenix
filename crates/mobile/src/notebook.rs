//! The open notebook: a connection for the person, and another for the engine.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use anyhow::{Context as _, Result as Res};
use folio_cloud_proto::Uuid;
use folio_store::maintenance::{MaintenanceConfig, Runner};
use folio_store::notebooks::NotebookInfo;
use folio_store::{Dek, Store, StoreOptions, Synchronous};
use folio_sync::{Engine, account};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use zeroize::Zeroizing;

use crate::page::{self, BlockRow, Reminder, Spot, Task};
use crate::{Inner, Problem, Result, lock};

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

pub(crate) fn opts(actor: &str) -> StoreOptions {
    StoreOptions { synchronous: Synchronous::Normal, actor: actor.into(), cache_kib: 8 * 1024, ..Default::default() }
}

/// What the desktop writes too (`crates/app/src/cloud/notebooks.rs`): which of the cloud's a notebook is, readable
/// without opening it.
pub(crate) fn read_link(dir: &Path) -> Option<Uuid> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("cloud.json")).ok()?).ok()?;
    v.get("notebook")?.as_str()?.parse().ok()
}

pub(crate) fn write_link(dir: &Path, id: Uuid) {
    if read_link(dir) != Some(id)
        && let Err(e) = std::fs::write(dir.join("cloud.json"), serde_json::json!({ "notebook": id.to_string() }).to_string())
    {
        folio_log::warn("phone: could not note which notebook this is", &[("error", folio_log::err(&e))]);
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PageRow {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub parent: Option<String>,
    pub depth: u32,
    pub section: bool,
    /// It holds pages and has nothing to write in.
    pub folder: bool,
    pub children: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Recent {
    pub page: String,
    pub title: String,
    pub icon: Option<String>,
    pub at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Found {
    pub page: String,
    pub title: String,
    pub icon: Option<String>,
    /// `None`: the title matched.
    pub block: Option<String>,
    pub around: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PageView {
    pub title: String,
    pub icon: Option<String>,
    /// It can be written in: it is not locked, and this person may.
    pub writable: bool,
    pub locked: bool,
    /// This person may lock it, or open it again.
    pub may_lock: bool,
    pub cover: Option<crate::more::Cover>,
    pub description: Option<String>,
    pub props: Vec<crate::props::PropRow>,
    pub edited_ms: Option<i64>,
    pub favorite: bool,
    /// The canvas that is the whole page when it opens.
    pub whole: Option<String>,
    pub rows: Vec<BlockRow>,
}

/// The engine's part, running.
struct Going {
    stop: oneshot::Sender<()>,
    done: JoinHandle<()>,
}

#[derive(uniffi::Object)]
pub struct Notebook {
    folio: Weak<Inner>,
    info: NotebookInfo,
    store: Mutex<Store>,
    key: Option<Dek>,
    /// The password just given: the cloud's keys of this notebook may need it once.
    pub(crate) typed: Mutex<Option<Zeroizing<String>>>,
    /// A recovery key just made, until it opens the notebook in the cloud too.
    pub(crate) fresh: Mutex<Option<folio_cloud_proto::recovery::RecoveryKey>>,
    cloud: Mutex<Option<Uuid>>,
    trouble: Mutex<Option<Problem>>,
    going: Mutex<Option<Going>>,
    pub(crate) steps: Mutex<crate::undo::Steps>,
    /// Its versions, what is thrown away for good after a while and the files of nobody.
    pub(crate) keeper: Mutex<Runner>,
    pub(crate) said: crate::inner::Said,
    pub(crate) learning: Mutex<crate::quill::Learning>,
}

/// In the folder of a notebook that is not in the cloud any more, until it is opened.
const GONE: &str = "gone";
/// In the folder of one that stays on this phone alone.
const OUT: &str = "alone";

/// The notebook of `dir`, which is shut, is of nobody's cloud any more, and does not go up by itself.
pub(crate) fn gone(dir: &std::path::Path) {
    for f in [GONE, OUT] {
        if let Err(e) = std::fs::write(dir.join(f), "") {
            folio_log::warn("phone: could not note that a notebook left the cloud", &[("error", folio_log::err(&e))]);
        }
    }
    let _ = std::fs::remove_file(dir.join("cloud.json"));
}

/// It is in Folio Cloud.
pub(crate) fn is_linked(n: &Notebook) -> bool {
    lock(&n.cloud).is_some()
}

impl Notebook {
    pub(crate) fn open(folio: &Arc<Inner>, info: NotebookInfo, mut store: Store, password: Option<Zeroizing<String>>) -> Result<Arc<Notebook>> {
        let key = store.is_encrypted().then(|| store.data_key()).transpose()?;
        // It was deleted from the cloud, or left, while it was shut: from now on it is only of this phone.
        let gone = info.dir.join(GONE);
        let left = gone.exists();
        if left {
            store.sync_unlink()?;
            let _ = std::fs::remove_file(gone);
        }
        let cloud = account::linked_notebook(&store)?;
        let n = Arc::new(Notebook {
            folio: Arc::downgrade(folio),
            info,
            store: Mutex::new(store),
            key,
            typed: Mutex::new(password),
            fresh: Mutex::new(None),
            cloud: Mutex::new(cloud),
            trouble: Mutex::new(None),
            going: Mutex::new(None),
            steps: Mutex::default(),
            keeper: Mutex::new(Runner::new(MaintenanceConfig::default(), now_ms())),
            said: Mutex::default(),
            learning: Mutex::default(),
        });
        if left {
            n.see_role();
        }
        Ok(n)
    }

    pub(crate) fn info(&self) -> &NotebookInfo {
        &self.info
    }

    pub(crate) fn store(&self) -> MutexGuard<'_, Store> {
        lock(&self.store)
    }

    pub(crate) fn cloud(&self) -> Option<Uuid> {
        *lock(&self.cloud)
    }

    pub(crate) fn trouble(&self) -> Option<Problem> {
        lock(&self.trouble).clone()
    }

    pub(crate) fn folio(&self) -> Option<Arc<Inner>> {
        self.folio.upgrade()
    }

    fn engine_store(&self) -> Res<Store> {
        self.open_store("folio-sync")
    }

    pub(crate) fn typed(&self) -> Option<Zeroizing<String>> {
        lock(&self.typed).clone()
    }

    pub(crate) fn key(&self) -> Option<&folio_store::Dek> {
        self.key.as_ref()
    }

    pub(crate) fn open_store(&self, by: &str) -> Res<Store> {
        match &self.key {
            Some(k) => Store::open_with_dek(&self.info.db, opts(by), k),
            None => Store::open(&self.info.db, opts(by)),
        }
    }

    fn out_file(&self) -> std::path::PathBuf {
        self.info.dir.join(OUT)
    }

    /// Its person left the notebook it was of: it does not go up again by itself.
    pub(crate) fn stay_out(&self) {
        if let Err(e) = std::fs::write(self.out_file(), "") {
            folio_log::warn("phone: could not note that a notebook stays here", &[("error", folio_log::err(&e))]);
        }
    }

    pub(crate) fn come_in(&self) {
        let _ = std::fs::remove_file(self.out_file());
    }

    pub(crate) fn is_out(&self) -> bool {
        self.out_file().exists()
    }

    /// It is of nobody's cloud any more. The engine does not have it.
    pub(crate) async fn unlink(&self, account: &folio_sync::Account) -> Res<()> {
        account.unlink(Arc::new(Mutex::new(self.engine_store()?))).await?;
        *lock(&self.cloud) = None;
        *lock(&self.trouble) = None;
        let _ = std::fs::remove_file(self.info.dir.join("cloud.json"));
        self.see_role();
        Ok(())
    }

    /// Read again who this person is in it and what they may do: both change under a store that was open already.
    /// Whether what they may do changed.
    pub(crate) fn see_role(&self) -> bool {
        let new = match self.open_store("folio-phone") {
            Ok(s) => s,
            Err(e) => {
                folio_log::warn("phone: could not read the role", &[("error", folio_log::err(&e))]);
                return false;
            }
        };
        let mut s = lock(&self.store);
        let was = std::mem::replace(&mut *s, new);
        s.role() != was.role()
    }

    /// Give it to the engine, putting it in the cloud first if it is not there. With no connection it is tried again.
    pub(crate) fn sync(self: &Arc<Self>) {
        let Some(folio) = self.folio.upgrade() else { return };
        let Some((account, engine)) = lock(&folio.signed).as_ref().map(|s| (s.account.clone(), s.engine.clone())) else { return };
        let mut going = lock(&self.going);
        if going.is_some() || self.is_out() {
            return;
        }
        let me = self.clone();
        let (stop, mut stopped) = oneshot::channel();
        let weak = Arc::downgrade(&folio);
        let done = folio.rt.spawn(async move {
            let store = match me.engine_store() {
                Ok(s) => Arc::new(Mutex::new(s)),
                Err(e) => return folio_log::error("phone: could not open the notebook to sync it", &[("error", folio_log::err(&e))]),
            };
            loop {
                let t = engine.ticket();
                let r = tokio::select! {
                    biased;
                    _ = &mut stopped => {
                        if let Some(id) = me.cloud() {
                            let _ = engine.detach_as(id, t).await;
                        }
                        break;
                    }
                    r = me.give(&account, &engine, t, &store) => r,
                };
                let again = match r {
                    Ok(id) => {
                        *lock(&me.cloud) = Some(id);
                        *lock(&me.trouble) = None;
                        write_link(&me.info.dir, id);
                        engine.set_open(Some(id));
                        None
                    }
                    Err(e) => {
                        let p = Problem::from(e);
                        let again = p.is_offline();
                        *lock(&me.trouble) = Some(p);
                        again.then_some(Duration::from_secs(10))
                    }
                };
                if let Some(f) = weak.upgrade() {
                    f.listener.sync(f.look());
                }
                let Some(wait) = again else {
                    let _ = stopped.await;
                    if let Some(id) = me.cloud() {
                        engine.set_open(None);
                        let _ = engine.detach_as(id, t).await;
                    }
                    break;
                };
                tokio::select! {
                    _ = &mut stopped => break,
                    _ = tokio::time::sleep(wait) => {}
                }
            }
            // Whatever was reading it on another thread ends by itself.
            while Arc::strong_count(&store) > 1 {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        });
        *going = Some(Going { stop, done });
    }

    async fn give(&self, account: &folio_sync::Account, engine: &Engine, t: folio_sync::Ticket, store: &Arc<Mutex<Store>>) -> Res<Uuid> {
        if self.cloud().is_none() {
            // The cloud learns of the password of its own that it has here.
            let typed = lock(&self.typed).clone();
            let (id, _, _) = account.publish(store.clone(), typed.as_ref().map(|p| p.as_bytes()), false).await?;
            *lock(&self.cloud) = Some(id);
            account.name_notebook(id, &self.info.name).await?;
        }
        if let Err(e) = self.settle_password(account, store).await {
            if e.is::<folio_sync::Unreachable>() {
                return Err(e);
            }
            folio_log::warn("phone: the notebook keeps its old password in the cloud", &[("error", folio_log::err(&e))]);
        }
        match account.attach_boxed(engine, t, store.clone(), None, Some(&self.info.dir)).await {
            // The keys of this one were never opened on this phone.
            Err(e) if matches!(e.downcast_ref(), Some(folio_sync::AccountError::NeedsNotebookPassword | folio_sync::AccountError::OpensAnotherWay)) => {
                let typed = lock(&self.typed).clone().ok_or(e)?;
                account.attach_as(engine, engine.ticket(), store.clone(), Some(folio_sync::Unlock::Password(typed.as_bytes()))).await
            }
            r => r,
        }
    }

    /// The engine has it.
    pub(crate) fn syncing(&self) -> bool {
        lock(&self.going).is_some()
    }

    /// When it returns, the engine does not have the notebook.
    pub(crate) async fn let_go(&self, engine: &Engine) {
        let Some(g) = lock(&self.going).take() else { return };
        let _ = g.stop.send(());
        let _ = g.done.await;
        engine.set_open(None);
    }

    /// It locks: what goes on arriving and leaving does it sealed, in a mailbox ([`folio_sync::mailbox`]). The engine
    /// does not have it by now.
    pub(crate) async fn box_up(&self, account: &folio_sync::Account, engine: &Engine) {
        let done = async {
            anyhow::ensure!(!account::is_of_another(&*lock(&self.store), account.account)?, "it is of another account");
            let store = Arc::new(Mutex::new(self.engine_store()?));
            let r = account.box_up(engine, store.clone(), &self.info.dir).await;
            while Arc::strong_count(&store) > 1 {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            r
        };
        match tokio::time::timeout(Duration::from_secs(4), done).await {
            Ok(Ok(())) => folio_log::info("phone: a notebook locks and goes on syncing", &[]),
            Ok(Err(e)) => folio_log::warn("phone: no mailbox for a notebook that locks", &[("error", folio_log::err(&e))]),
            Err(_) => folio_log::warn("phone: leaving a mailbox took too long", &[]),
        }
    }

    /// Every so often, what is due: a version of what was written, the trash of a month ago.
    pub(crate) fn tidy(self: &Arc<Self>) {
        let Some(folio) = self.folio.upgrade() else { return };
        let me = Arc::downgrade(self);
        folio.rt.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                let Some(n) = me.upgrade() else { return };
                let done = tokio::task::spawn_blocking(move || {
                    let mut s = lock(&n.store);
                    lock(&n.keeper).poll(&mut s, now_ms(), true, &|_| false);
                });
                if done.await.is_err() {
                    return;
                }
            }
        });
    }

    /// It is being closed: what was written since the last version is one more.
    pub(crate) fn last_versions(&self) {
        let mut s = lock(&self.store);
        lock(&self.keeper).on_stop(&mut s, now_ms());
    }

    pub(crate) fn read<T>(&self, f: impl FnOnce(&Store) -> Res<T>) -> Result<T> {
        Ok(f(&lock(&self.store))?)
    }

    /// To write what is only of this phone: there is nothing to synchronise.
    pub(crate) fn here<T>(&self, f: impl FnOnce(&mut Store) -> Res<T>) -> Result<T> {
        Ok(f(&mut lock(&self.store))?)
    }

    pub(crate) fn write<T>(&self, f: impl FnOnce(&mut Store) -> Res<T>) -> Result<T> {
        let r = f(&mut lock(&self.store))?;
        if let Some(folio) = self.folio.upgrade()
            && let Some(s) = &*lock(&folio.signed)
        {
            s.engine.nudge();
        }
        Ok(r)
    }
}

#[uniffi::export]
impl Notebook {
    pub fn id(&self) -> String {
        self.info.id.clone()
    }

    pub fn name(&self) -> String {
        self.info.name.clone()
    }

    pub fn tree(&self) -> Result<Vec<PageRow>> {
        self.read(|s| {
            let t = s.page_tree()?;
            Ok(t.iter()
                .enumerate()
                .map(|(i, e)| PageRow {
                    id: e.meta.id.clone(),
                    title: page::plain(&e.meta.title),
                    icon: crate::more::icon(e.meta.emoji.clone()),
                    parent: e.meta.parent_id.clone(),
                    depth: e.depth,
                    section: e.meta.extra.get("isSection").and_then(serde_json::Value::as_bool) == Some(true),
                    folder: e.meta.extra.get("isFolder").and_then(serde_json::Value::as_bool) == Some(true),
                    children: t.get(i + 1).is_some_and(|n| n.depth > e.depth),
                })
                .collect())
        })
    }

    pub fn page(&self, id: String) -> Result<PageView> {
        self.read(|s| {
            let m = s.page_tree()?.into_iter().find(|p| p.meta.id == id).context("the page is gone")?.meta;
            let may_lock = s.may(folio_store::roles::Action::Edit);
            let locked = m.extra.get("locked").and_then(serde_json::Value::as_bool) == Some(true);
            let writable = may_lock && !locked;
            let favorite = crate::more::favorites(s)?.contains(&id);
            let blocks = s.load_blocks(&id)?;
            Ok(PageView { whole: blocks.iter().find(|b| crate::draw::whole(b)).map(|b| b.id.clone()), cover: crate::more::cover(&m.extra), description: m.extra.get("description").and_then(serde_json::Value::as_str).filter(|d| !d.trim().is_empty()).map(Into::into), props: crate::props::rows(&m.extra), edited_ms: s.page_last_edit_ms(&id)?, favorite, title: m.title, icon: crate::more::icon(m.emoji), writable, locked, may_lock, rows: page::rows_of(s, &blocks, writable)? })
        })
    }

    pub fn recent(&self, limit: u32) -> Result<Vec<Recent>> {
        self.read(|s| Ok(s.recent_pages(limit as usize)?.into_iter().map(|r| Recent { page: r.page_id, title: page::plain(&r.title), icon: crate::more::icon(r.emoji), at_ms: r.last_edit_ms }).collect()))
    }

    /// Tasks still to do (or done), those with a date first. `today`: `YYYY-MM-DD`.
    pub fn tasks(&self, done: bool, today: String) -> Result<Vec<Task>> {
        use folio_store::queries::TaskFilter;
        self.read(|s| Ok(s.tasks(if done { TaskFilter::Done } else { TaskFilter::Open }, &today, Some(500))?.into_iter().map(Task::of).collect()))
    }

    /// The tasks still to do and the events that are to be told, from `today` on.
    pub fn reminders(&self, today: String) -> Result<Vec<Reminder>> {
        use folio_store::queries::TaskFilter;
        self.read(|s| {
            let secret = self.key.is_some();
            let mut all: Vec<Reminder> = s.tasks(TaskFilter::Open, &today, None)?.iter().filter_map(|t| Reminder::of(t, secret)).filter(|r| r.day >= today).collect();
            all.extend(crate::calendar::reminders(s, folio_core::calendar::date::parse_iso(&today).unwrap_or_default(), secret)?);
            Ok(all)
        })
    }

    /// It has a password: nothing of what it says is written outside.
    pub fn private(&self) -> bool {
        self.key.is_some()
    }

    pub fn search(&self, text: String) -> Result<Vec<Found>> {
        self.read(|s| {
            let tree = s.page_tree()?;
            Ok(s.search(&folio_store::search::as_you_type(&text), 60)?
                .into_iter()
                .filter_map(|h| {
                    let p = tree.iter().find(|p| p.meta.id == h.page_id)?;
                    let around = if h.block_id.is_some() { page::plain(&folio_store::search::split_hits(&h.snippet).0) } else { String::new() };
                    Some(Found { page: h.page_id, title: page::plain(&p.meta.title), icon: crate::more::icon(p.meta.emoji.clone()), block: h.block_id, around })
                })
                .collect())
        })
    }

    /// The bytes of a picture. `None`: it has not come from the cloud yet.
    pub fn picture(&self, hash: String) -> Result<Option<Vec<u8>>> {
        self.read(|s| match s.attachment_info(&hash)? {
            Some(_) => Ok(s.read_attachment(&hash).ok()),
            None => Ok(None),
        })
    }

    pub fn create_page(&self, parent: Option<String>, title: String) -> Result<String> {
        self.write(|s| {
            let id = s.create_page(parent.as_deref(), &title)?.id;
            if s.load_blocks(&id)?.is_empty() {
                page::add(s, &id, None, "paragraph", "", None, &Uuid::new_v4().to_string())?;
            }
            Ok(id)
        })
    }

    pub fn rename_page(&self, id: String, title: String) -> Result<()> {
        self.write(|s| s.rename_page(&id, title.trim()).map(|_| ()))
    }

    /// To the notebook's trash, with the pages in it.
    pub fn trash_page(&self, id: String) -> Result<()> {
        self.write(|s| s.trash_page(&id).map(|_| ()))
    }

    /// Save what was written in a block from `base`: what others changed in it meanwhile stays.
    pub fn write_text(&self, page: String, block: String, base: String, text: String) -> Result<()> {
        self.change(&page, Some(&block), |s| page::write(s, &page, &block, &base, &text))
    }

    /// Enter in a block. `id`: what the new one is called (a UUID made by the app, which shows it already).
    pub fn split(&self, page: String, block: String, base: String, before: String, rest: String, id: String) -> Result<()> {
        self.change(&page, None, |s| page::split(s, &page, &block, &base, &before, &rest, &id))
    }

    /// Backspace at the start of a block, whose text is saved already. Where the cursor goes.
    pub fn back(&self, page: String, block: String, text: String) -> Result<Spot> {
        self.change(&page, None, |s| page::back(s, &page, &block, &text))
    }

    pub fn set_done(&self, page: String, block: String, done: bool) -> Result<()> {
        self.change(&page, None, |s| page::set_done(s, &page, &block, done))
    }

    pub fn set_kind(&self, page: String, block: String, kind: String) -> Result<()> {
        self.change(&page, None, |s| page::set_kind(s, &page, &block, &kind))
    }

    pub fn indent(&self, page: String, block: String, by: i32) -> Result<()> {
        self.change(&page, None, |s| page::indent(s, &page, &block, by))
    }

    pub fn shift(&self, page: String, block: String, by: i32) -> Result<()> {
        self.change(&page, None, |s| page::shift(s, &page, &block, by))
    }

    pub fn delete_block(&self, page: String, block: String) -> Result<()> {
        self.change(&page, None, |s| s.delete_block(&page, &block).map(|_| ()))
    }

    /// A block called `id` after `after`, or at the end.
    pub fn add(&self, page: String, after: Option<String>, kind: String, text: String, due: Option<String>, id: String) -> Result<()> {
        self.change(&page, None, |s| page::add(s, &page, after.as_deref(), &kind, &text, due.as_deref(), &id))
    }
}
