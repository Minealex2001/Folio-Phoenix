//! Publishing pages in the web (C8; mockup `crates/ui/mockup/publicar/`): what the window keeps of it, reading the page
//! and sending it, and bringing what somebody else published. The panel is in `publish_ui.rs`; what a page is made of, in
//! `folio_interop::web`; the way to the server, in `folio_sync::pages`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use folio_cloud_proto::Uuid;
use folio_cloud_proto::page::{About, random_slug};
use folio_i18n::tr;
use folio_interop::web::{self, Asked};
use folio_sync::{Published, PublishedPages, ToPublish};
use gpui::{AppContext as _, Context, Entity, Task};
use web_time::{Duration, Instant};

use super::publish_ui::PublishPanel;
use super::sync_dialog::{error_text, is_offline};
use crate::app::{Dest, FolioApp, OpenAfter};

/// The right panel's «Publicar».
pub const TAB_PUBLISH: usize = 3;

/// From the last change to looking whether what is published is still the same.
const SETTLED: Duration = Duration::from_secs(2);
/// The same, to update one that updates by itself: not at every word.
const AUTO_AFTER: Duration = Duration::from_secs(25);
const RETRY: Duration = Duration::from_secs(10 * 60);
const RETRY_OFFLINE: Duration = Duration::from_secs(60);

/// How a page is published, or is to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Want {
    pub open: bool,
    pub slug: String,
    pub find: bool,
    pub subpages: bool,
    pub copy: bool,
    pub author: Option<String>,
    pub auto: bool,
}

impl Want {
    /// As it is now in the web.
    pub fn of(p: &Published, a: &About) -> Want {
        Want { open: p.open, slug: p.slug.clone(), find: p.find, subpages: a.subpages, copy: a.copy, author: a.author.clone(), auto: a.auto }
    }
}

#[derive(Default)]
pub struct PublishUi {
    panel: Option<Entity<PublishPanel>>,
    list: Option<Arc<PublishedPages>>,
    list_error: Option<String>,
    list_task: Option<Task<()>>,
    /// Open «Publicar» once the open notebook is in the cloud.
    when_synced: bool,
    /// The notebook changed then, and nobody has looked at its pages since.
    changed: Option<Instant>,
    /// The page of the panel is what is published (`None`: not known yet).
    same: Option<(Uuid, bool)>,
    look: Option<Task<()>>,
    job: Option<Job>,
    auto_wait: Option<Instant>,
}

struct Job {
    page: String,
    /// Files sent, of how many.
    done: Arc<AtomicU64>,
    all: Arc<AtomicU64>,
    _task: Task<()>,
}

/// The page read for the web, with the notebook it is from.
fn read(db: &std::path::Path, writer: Option<crate::writer::WriterHandle>, page: &str, w: &Want) -> anyhow::Result<(web::Ready, folio_store::Store)> {
    if let Some(w) = writer {
        w.flush(Duration::from_secs(20));
    }
    let store = crate::opener::open_reader(db)?;
    let ready = web::prepare(&store, &Asked { page, subpages: w.subpages, copy: w.copy, author: w.author.clone() })?;
    Ok((ready, store))
}

pub(super) fn publish_error(e: &anyhow::Error) -> String {
    match folio_sync::http_status(e) {
        Some(403) => tr!("cloud-pub-err-may-not"),
        _ => error_text(e),
    }
}

impl FolioApp {
    /// «Publicar…» of the page on screen. A notebook that is not in the cloud goes there first.
    pub(crate) fn publish_page_open(&mut self, cx: &mut Context<Self>) {
        if self.is_locked() || self.in_memory || self.db.is_none() || self.cloud_read_only(cx) {
            return;
        }
        let Some(nb) = self.open_in_cloud(cx) else {
            self.cloud_ui.publish.when_synced = self.cloud.read(cx).account().is_some();
            self.cloud_sync_toggle(true, cx);
            return;
        };
        self.set_panel_tab(TAB_PUBLISH, cx);
        if !self.panel.is_open() {
            self.set_panel(true, cx);
        }
        self.publish_panel_of(nb, cx);
        self.cloud_pages_load(cx);
        cx.notify();
    }

    fn open_in_cloud(&self, cx: &gpui::App) -> Option<Uuid> {
        let c = self.cloud.read(cx);
        c.account()?;
        c.open_notebook()?.cloud
    }

    /// The panel follows the page on screen.
    fn publish_panel_of(&mut self, nb: Uuid, cx: &mut Context<Self>) {
        let Some(page) = self.current_page_id().map(str::to_string) else { return };
        if self.cloud_ui.publish.panel.as_ref().is_some_and(|p| p.read(cx).is_of(nb, &page)) {
            return;
        }
        let ix = self.rows.iter().position(|r| r.id == page);
        let title = ix.map(|i| self.rows[i].title.to_string()).unwrap_or_default();
        let (app, cloud) = (cx.weak_entity(), self.cloud.clone());
        self.cloud_ui.publish.panel = Some(cx.new(|cx| PublishPanel::new(app, cloud, nb, page, title, cx)));
        self.cloud_ui.publish.same = None;
        self.cloud_ui.publish.changed = Some(Instant::now() - SETTLED);
        self.publish_tell(cx);
    }

    /// Give the panel what is known.
    fn publish_tell(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.cloud_ui.publish.panel.clone() else { return };
        let u = &self.cloud_ui.publish;
        let page = p.read(cx).page().to_string();
        let kids = self.rows.iter().position(|r| r.id == page).map_or(0, |i| self.rows[i + 1..].iter().take_while(|r| r.depth > self.rows[i].depth).count());
        let (list, error, same) = (u.list.clone(), u.list_error.clone(), u.same);
        let sending = u.job.as_ref().filter(|j| j.page == page).map(|j| (j.done.load(Ordering::Relaxed), j.all.load(Ordering::Relaxed)));
        p.update(cx, |p, cx| p.told(list, error, same, sending, kids, cx));
    }

    pub(crate) fn publish_panel(&self) -> Option<Entity<PublishPanel>> {
        self.cloud_ui.publish.panel.clone()
    }

    pub(crate) fn published_list(&self) -> (Option<Arc<PublishedPages>>, Option<String>) {
        (self.cloud_ui.publish.list.clone(), self.cloud_ui.publish.list_error.clone())
    }

    /// What this account has published of a page of the open notebook.
    fn published_page(&self, page: &str, cx: &gpui::App) -> Option<Published> {
        let nb = self.open_in_cloud(cx)?;
        let l = self.cloud_ui.publish.list.as_ref()?;
        l.pages.iter().find(|p| p.notebook == nb && p.about.as_ref().is_some_and(|a| a.page == page)).cloned()
    }

    /// Ask the server what is published.
    pub(crate) fn cloud_pages_load(&mut self, cx: &mut Context<Self>) {
        let t = self.cloud.update(cx, |c, cx| c.with_account(|a| async move { a.pages().await }, cx));
        self.cloud_ui.publish.list_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                match r {
                    Ok(l) => {
                        this.cloud_ui.publish.list = Some(Arc::new(l));
                        this.cloud_ui.publish.list_error = None;
                    }
                    Err(e) => {
                        crate::diag::info("cloud: could not read what is published", &[("error", crate::diag::err(&e))]);
                        this.cloud_ui.publish.list_error = Some(match folio_sync::http_status(&e) {
                            Some(404) => tr!("cloud-pub-err-server"),
                            _ => error_text(&e),
                        });
                    }
                }
                this.publish_listed(cx);
            })
            .ok();
        }));
    }

    fn publish_listed(&mut self, cx: &mut Context<Self>) {
        self.publish_tell(cx);
        self.publish_mark(cx);
        cx.notify();
    }

    /// The mark next to the title of a published page.
    pub(crate) fn publish_mark(&mut self, cx: &mut Context<Self>) {
        let on = self.current_page_id().and_then(|p| self.published_page(p, cx)).filter(|p| !p.withdrawn).map(|p| p.open);
        self.page.update(cx, |p, cx| p.set_published(on, cx));
    }

    pub(super) fn publish_follow(&mut self, cx: &mut Context<Self>) {
        if self.cloud_ui.publish.when_synced && self.cloud.read(cx).syncs_open() && !self.sec.busy {
            self.cloud_ui.publish.when_synced = false;
            self.publish_page_open(cx);
        }
        // A notebook that opened: its marks, and what updates by itself.
        if self.cloud_ui.publish.list.is_none() && self.cloud_ui.publish.list_task.is_none() && self.cloud.read(cx).syncs_open() {
            self.cloud_ui.publish.changed = Some(Instant::now());
            self.cloud_pages_load(cx);
        }
    }

    /// The window locks, another notebook opens or the session ends.
    pub(super) fn publish_leave(&mut self, cx: &mut Context<Self>) {
        self.cloud_ui.publish = PublishUi::default();
        if self.panel_tab == TAB_PUBLISH {
            self.set_panel_tab(0, cx);
        }
        self.publish_mark(cx);
    }

    /// The notebook changed, here or in another device.
    pub(crate) fn publish_changed(&mut self) {
        self.cloud_ui.publish.changed = Some(Instant::now());
    }

    pub(crate) fn publish_tick(&mut self, cx: &mut Context<Self>) {
        if self.cloud_ui.publish.job.is_some() {
            self.publish_tell(cx);
            return;
        }
        let shown = self.panel.is_open() && self.panel_tab == TAB_PUBLISH;
        if shown && let Some(nb) = self.open_in_cloud(cx) {
            self.publish_panel_of(nb, cx);
        }
        let Some(at) = self.cloud_ui.publish.changed.filter(|_| self.cloud_ui.publish.look.is_none()) else { return };
        if shown && at.elapsed() >= SETTLED && self.cloud_ui.publish.same.is_none_or(|s| s.1) && self.publish_look(cx) {
            return;
        }
        let u = &self.cloud_ui.publish;
        if at.elapsed() < AUTO_AFTER || u.auto_wait.is_some_and(|w| Instant::now() < w) || self.meet.busy() {
            return;
        }
        self.cloud_ui.publish.changed = None;
        self.publish_autos(cx);
    }

    /// Is the page of the panel what is published? Whether there was something to look at.
    fn publish_look(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(page) = self.current_page_id().map(str::to_string) else { return false };
        let Some((p, a)) = self.published_page(&page, cx).and_then(|p| Some((p.clone(), p.about?))) else { return false };
        // (known to be the same since the last change)
        if self.cloud_ui.publish.same == Some((p.id, true)) && self.cloud_ui.publish.changed.is_none() {
            return false;
        }
        let Some(db) = self.db.clone() else { return false };
        let (writer, want, seen) = (self.writer.clone(), Want::of(&p, &a), self.cloud_ui.publish.changed);
        let t = cx.background_spawn(async move { read(&db, writer, &a.page, &want).map(|(r, _)| r.sum[..] == a.sum[..]) });
        self.cloud_ui.publish.look = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                let u = &mut this.cloud_ui.publish;
                u.look = None;
                match r {
                    Ok(same) => u.same = Some((p.id, same)),
                    Err(e) => crate::diag::info("cloud: a published page cannot be compared", &[("error", crate::diag::err(&e))]),
                }
                // One that updates by itself still waits for its turn.
                if u.changed == seen && !u.list.iter().flat_map(|l| &l.pages).any(|p| p.about.as_ref().is_some_and(|a| a.auto)) {
                    u.changed = None;
                }
                this.publish_tell(cx);
            })
            .ok();
        }));
        // Asked once for each change.
        self.cloud_ui.publish.same = Some((p.id, self.cloud_ui.publish.same.is_none_or(|s| s.0 != p.id || s.1)));
        true
    }

    /// Update what updates by itself, one page at a time.
    fn publish_autos(&mut self, cx: &mut Context<Self>) {
        let Some(nb) = self.open_in_cloud(cx) else { return };
        let Some(l) = self.cloud_ui.publish.list.clone() else { return };
        let autos: Vec<Published> = l.pages.iter().filter(|p| p.notebook == nb && !p.withdrawn && p.about.as_ref().is_some_and(|a| a.auto)).cloned().collect();
        let Some(db) = self.db.clone().filter(|_| !autos.is_empty()) else { return };
        let writer = self.writer.clone();
        let t = cx.background_spawn(async move {
            let mut writer = writer;
            autos.into_iter().find(|p| {
                let Some(a) = &p.about else { return false };
                match read(&db, writer.take(), &a.page, &Want::of(p, a)) {
                    Ok((r, _)) => r.sum[..] != a.sum[..],
                    Err(e) => {
                        crate::diag::info("cloud: a published page is not updated", &[("error", crate::diag::err(&e))]);
                        false
                    }
                }
            })
        });
        self.cloud_ui.publish.look = Some(cx.spawn(async move |this, cx| {
            let next = t.await;
            this.update(cx, |this, cx| {
                this.cloud_ui.publish.look = None;
                if let Some((p, a)) = next.and_then(|p| Some((p.clone(), p.about?))) {
                    // The rest, when this one ends.
                    this.cloud_ui.publish.changed = Some(Instant::now());
                    this.cloud_publish(a.page.clone(), Some(p.id), Want::of(&p, &a), true, cx);
                }
            })
            .ok();
        }));
    }

    /// Publish a page of the open notebook, or another version of it (`id`). `quiet`: nobody asked for it.
    pub(crate) fn cloud_publish(&mut self, page: String, id: Option<Uuid>, want: Want, quiet: bool, cx: &mut Context<Self>) {
        let (Some(nb), Some(db), None) = (self.open_in_cloud(cx), self.db.clone(), &self.cloud_ui.publish.job) else { return };
        let old = id.and_then(|id| self.cloud_ui.publish.list.as_ref()?.pages.iter().find(|p| p.id == id).cloned());
        let writer = self.writer.clone();
        let (done, all) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let (d, n, of) = (done.clone(), all.clone(), page.clone());
        let title = self.rows.iter().find(|r| r.id == page).map(|r| r.title.to_string()).unwrap_or_default();
        let task = cx.spawn(async move |this, cx| {
            let t0 = Instant::now();
            let r = async {
                let (of2, w2) = (of.clone(), want.clone());
                let (ready, store) = cx.background_spawn(async move { read(&db, writer, &of2, &w2) }).await?;
                let left_out = ready.left_out;
                let (slug, key) = match (&old, want.open) {
                    (_, true) => (want.slug.clone(), Vec::new()),
                    (Some(p), false) if !p.open && p.about.as_ref().is_some_and(|a| a.key.len() == 32) => (p.slug.clone(), p.about.as_ref().map(|a| a.key.clone()).unwrap_or_default()),
                    _ => (random_slug(), folio_cloud_proto::crypto::random::<32>().to_vec()),
                };
                let about = About { title, page: of, subpages: want.subpages, copy: want.copy, author: want.author.clone(), auto: want.auto, sum: ready.sum.to_vec(), key };
                let p = ToPublish { id: id.unwrap_or_else(Uuid::new_v4), notebook: nb, slug, open: want.open, find: want.find && want.open, about, manifest: ready.manifest };
                let (store, files) = (Mutex::new(store), ready.files);
                let get: folio_sync::pages::Read = Arc::new(move |n| {
                    let f = files.get(n as usize - 1).ok_or_else(|| anyhow::anyhow!("no such file"))?;
                    f.read(&store.lock().unwrap_or_else(|e| e.into_inner()))
                });
                let told: folio_sync::space::Progress = Arc::new(move |a, b| {
                    d.store(a, Ordering::Relaxed);
                    n.store(b, Ordering::Relaxed);
                });
                this.update(cx, |this, cx| this.cloud.update(cx, |c, cx| c.with_account(move |a| async move { a.publish_page(p, get, told).await }, cx)))?.await?;
                anyhow::Ok(left_out)
            }
            .await;
            this.update(cx, |this, cx| {
                this.cloud_ui.publish.job = None;
                match r {
                    Ok(left_out) => {
                        crate::diag::info("cloud: page published", &[("kind", if quiet { "auto" } else { "manual" }.into()), ("ms", crate::diag::since(t0))]);
                        this.cloud_ui.publish.same = None;
                        this.cloud_ui.publish.changed.get_or_insert_with(Instant::now);
                        if !quiet {
                            this.toast_info(if id.is_some() { tr!("cloud-pub-updated") } else { tr!("cloud-pub-published") }, cx);
                        }
                        if left_out > 0 && !quiet {
                            this.toast_error(tr!("cloud-pub-left-out", count = left_out as i64), cx);
                        }
                        this.cloud.update(cx, |c, cx| c.refresh_info(cx));
                    }
                    Err(e) => {
                        crate::diag::warn("cloud: a page was not published", &[("kind", if quiet { "auto" } else { "manual" }.into()), ("error", crate::diag::err(&e)), ("ms", crate::diag::since(t0))]);
                        this.cloud_ui.publish.auto_wait = Some(Instant::now() + if is_offline(&e) { RETRY_OFFLINE } else { RETRY });
                        this.cloud_ui.publish.changed.get_or_insert_with(Instant::now);
                        if let Some(p) = this.cloud_ui.publish.panel.clone().filter(|_| !quiet) {
                            p.update(cx, |p, cx| p.failed(publish_error(&e), cx));
                        }
                    }
                }
                this.publish_tell(cx);
                this.cloud_pages_load(cx);
            })
            .ok();
        });
        self.cloud_ui.publish.job = Some(Job { page, done, all, _task: task });
        self.publish_tell(cx);
        cx.notify();
    }

    /// Something of a page that does not send it again; then the list, and the error if there is one.
    pub(crate) fn cloud_pages_do<F: Future<Output = anyhow::Result<()>> + Send + 'static>(&mut self, f: impl FnOnce(Arc<folio_sync::Account>) -> F, cx: &mut Context<Self>) -> Task<Option<String>> {
        let t = self.cloud.update(cx, |c, cx| c.with_account(f, cx));
        cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                this.cloud_pages_load(cx);
                r.err().map(|e| {
                    crate::diag::warn("cloud: a published page could not be changed", &[("error", crate::diag::err(&e))]);
                    publish_error(&e)
                })
            })
            .ok()
            .flatten()
        })
    }

    /// Put a page somebody published in the open notebook, and go to it.
    pub(crate) fn cloud_adopt(&mut self, copy: Vec<u8>, files: Vec<(u32, String, Vec<u8>)>, cx: &mut Context<Self>) -> Task<anyhow::Result<()>> {
        let Some(w) = self.writer.clone() else { return Task::ready(Err(anyhow::anyhow!("no notebook is open"))) };
        let t = cx.background_spawn(async move {
            let rx = w.run_job_now("copy of a published page", move |s| web::adopt(s, &copy, None, &files.into_iter().map(|(n, name, b)| (n, (name, b))).collect()));
            rx.recv_timeout(Duration::from_secs(300)).map_err(|_| anyhow::anyhow!("the notebook did not answer"))?.map_err(anyhow::Error::msg)
        });
        cx.spawn(async move |this, cx| {
            let id = t.await?;
            this.update(cx, |this, cx| {
                this.reload_tree(Some(OpenAfter { id, dest: Dest::NewTab, block: None, edit_title: false }), cx);
            })?;
            Ok(())
        })
    }
}
