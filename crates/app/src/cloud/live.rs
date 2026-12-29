//! The open notebook in the window: other devices' changes, shown as they arrive. The engine says which
//! pages changed; the window reads the tree again and the open page takes in what changed in it, in place
//! and also while someone types in it (`page_live.rs`).

use std::collections::BTreeSet;
use web_time::Duration;

use folio_store::{StoreOptions, Synchronous};
use folio_sync::SyncEvent;
use gpui::AppContext as _;
use gpui::{AsyncApp, Context, WeakEntity};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use super::{Cloud, CloudEvent};
use crate::app::FolioApp;

/// Remote changes arriving close together are applied to the window at once.
const COALESCE: Duration = Duration::from_millis(120);

/// The engine's own connection to a notebook (default member: the file says which).
pub(super) fn store_opts() -> StoreOptions {
    StoreOptions { synchronous: Synchronous::Normal, actor: "folio-sync".into(), cache_kib: 8 * 1024, ..Default::default() }
}

/// Remote changes gathered for one refresh.
#[derive(Clone, Debug, Default)]
pub struct Pending {
    pub pages: BTreeSet<String>,
    pub tree: bool,
    /// The own calendars or their events, the calendar accounts or the subscriptions.
    pub calendar: bool,
    /// The notebook's settings of this person.
    pub settings: bool,
    /// This person's conversations with Quill, and its memory.
    pub chats: BTreeSet<String>,
    pub memory: bool,
    /// This person's known voices, or the speakers of their meetings.
    pub voices: bool,
    /// Somebody said something: a comment or the chat.
    pub talk: bool,
    /// Calendar accounts deleted elsewhere, and where this computer kept their password or token.
    pub accounts_gone: BTreeSet<(String, String)>,
    /// Attachments arrived.
    pub files: bool,
    /// Events were lost (a slow window): read everything again.
    pub all: bool,
}

impl Pending {
    /// Take in a change of a notebook; anything else comes back.
    fn add(&mut self, ev: SyncEvent) -> Option<SyncEvent> {
        match ev {
            SyncEvent::Applied { pages, tree, calendar, settings, chats, memory, voices, talk, accounts_gone, .. } => {
                self.pages.extend(pages);
                self.tree |= tree;
                self.calendar |= calendar;
                self.settings |= settings;
                self.chats.extend(chats);
                self.memory |= memory;
                self.voices |= voices;
                self.talk |= talk;
                self.accounts_gone.extend(accounts_gone);
                None
            }
            SyncEvent::Attachments { .. } => {
                self.files = true;
                None
            }
            ev => Some(ev),
        }
    }

    fn is_empty(&self) -> bool {
        self.pages.is_empty() && !self.tree && !self.calendar && !self.settings && self.chats.is_empty() && !self.memory && !self.voices && !self.talk && self.accounts_gone.is_empty() && !self.files && !self.all
    }
}

impl FolioApp {
    /// What Folio Cloud says. The screens watch the entity themselves.
    pub(crate) fn on_cloud_event(&mut self, ev: &CloudEvent, cx: &mut Context<Self>) {
        match ev {
            CloudEvent::Applied(p) => self.cloud_apply(p.clone(), cx),
            CloudEvent::Account => {
                self.cloud_sync_wanted(cx);
                self.cloud_share_account(cx);
                self.home_follow(cx);
                cx.notify();
            }
            CloudEvent::Status => {
                if let Some(w) = &self.writer {
                    w.set_live(self.cloud.read(cx).syncs_open());
                }
                self.cloud_conflicts_follow(cx);
                self.cloud_share_follow(cx);
                self.publish_follow(cx);
                self.home_follow(cx);
                cx.notify();
            }
            CloudEvent::LinkRequested(r) => self.cloud_link_requested(r.clone(), cx),
            CloudEvent::LinkEnded(link) => self.cloud_link_ended(*link, cx),
            CloudEvent::PasskeysChanged | CloudEvent::Settings => {}
            CloudEvent::SettingsCame(came) => self.settings_came(came, cx),
            CloudEvent::SettingsAsk => self.settings_ask(cx),
            CloudEvent::SettingsClash(key) => self.settings_clash(key, cx),
            CloudEvent::Presence { notebook, account, device, here } => self.cloud_presence(*notebook, *account, *device, here.clone(), cx),
            CloudEvent::Invites => self.cloud_invites_changed(cx),
            CloudEvent::Versions => self.history.update(cx, |h, cx| h.refresh(cx)),
            CloudEvent::RecoveryKeyEnded => {
                let make = std::rc::Rc::new(|this: &mut Self, cx: &mut Context<Self>| this.cloud_new_recovery_key(cx));
                let show = std::time::Duration::from_secs(60);
                self.toast_until_pressed(folio_i18n::tr!("cloud-set-key-ended"), folio_ui::IconName::KeyRound, folio_i18n::tr!("cloud-set-key-make"), make, show, cx);
            }
            CloudEvent::PasswordNotChanged => self.toast_error(folio_i18n::tr!("cloud-set-password-not-changed"), cx),
        }
    }

    /// Apply what other devices changed to the window.
    pub(crate) fn cloud_apply(&mut self, p: Pending, cx: &mut Context<Self>) {
        if self.db.is_none() {
            return;
        }
        self.publish_changed();
        if !p.pages.is_empty() || p.all {
            let who = self.cloud.read(cx).called();
            crate::database::around::saved(who, cx);
        }
        if p.files || p.all {
            // The views that could not find a file look again.
            crate::attach::arrived();
            self.meet_audio_arrived(cx);
            cx.refresh_windows();
        }
        if p.settings || p.all {
            self.notebook_prefs_reload(cx);
        }
        if p.calendar || p.all {
            // The calendar and Home read it again, as when an account brings something.
            self.screens.cal_sync.update(cx, |s, cx| {
                cx.emit(crate::cal_sync::CalSyncEvent::Changed);
                s.read_new(cx);
            });
            if let Some(v) = self.sec.integ.clone() {
                v.update(cx, |v, cx| v.reload(cx));
            }
        }
        if let (false, Some(db), Some(w)) = (p.accounts_gone.is_empty(), self.db.clone(), self.writer.clone()) {
            let gone = p.accounts_gone.clone();
            cx.background_spawn(async move { gone.iter().for_each(|(id, place)| crate::cal_accounts::forget_secret(&w, &db, id, place)) }).detach();
        }
        if p.talk || p.all {
            self.talk_reload(cx);
        }
        if p.voices || p.all {
            crate::voices_settings::changed(cx);
            self.voices_reload_page(false, cx);
        }
        self.quill.hub.update(cx, |q, cx| q.remote_changed(&p, cx));
        if !p.tree && !p.all && p.pages.is_empty() {
            return;
        }
        crate::diag::debug("sync: remote changes shown", &[("pages", p.pages.len().into()), ("tree", p.tree.into()), ("all", p.all.into())]);
        self.screens_dirty(cx);
        for id in &p.pages {
            // Embeds of the page elsewhere read it again.
            crate::page_embed::page_changed(id, None, cx);
        }
        // The tree says the open page's title, icon and fields may have changed too.
        let shown = self.page.read(cx).page_id().map(str::to_string);
        if shown.is_some_and(|id| p.all || p.tree || p.pages.contains(&id)) {
            self.page.update(cx, |v, cx| v.live_refresh(cx));
        }
        if p.tree || p.all {
            self.reload_tree(None, cx);
        }
        self.cloud_load_conflicts(cx);
    }
}

/// `FOLIO_TEST_REMOTE=<folder>` (debug): what another copy of the notebook wrote (`crdt_export_all`, as `*.crdt`
/// files) is merged as it appears there, with no account nor server; and the open notebook's own changes are
/// left in `out/` for that copy. With `FOLIO_TEST_REMOTE_OWN` both are the same person, with a test key, so Quill's
/// conversations and memory travel too. A `*.wav` there is an attachment that arrived. Files are taken in the order of their names and then removed.
#[cfg(debug_assertions)]
impl FolioApp {
    pub(crate) fn cloud_test_remote(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = std::env::var_os("FOLIO_TEST_REMOTE").map(std::path::PathBuf::from) else { return };
        let own = std::env::var_os("FOLIO_TEST_REMOTE_OWN").is_some();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                let mut files: Vec<_> = folio_store::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "crdt" || e == "wav")).collect();
                files.sort();
                let Some(f) = files.into_iter().next() else { continue };
                let Ok(bytes) = folio_store::fs::read(&f) else { continue };
                let Ok(Some(w)) = this.update(cx, |app, _| app.writer.clone()) else { continue };
                let _ = folio_store::fs::remove_file(&f);
                if f.extension().is_some_and(|e| e == "wav") {
                    let rx = w.run_job_now("test attachment", move |s| s.sync_put_attachment(&bytes, Some("m.wav"), Some("audio/wav")).map(|_| ()));
                    let _ = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(30)) }).await;
                    this.update(cx, |app, cx| app.cloud_apply(Pending { files: true, ..Default::default() }, cx)).ok();
                    continue;
                }
                // As the engine does: another connection's changes, without waiting for what is queued here.
                let rx = w.run_job_now("test remote", move |s| {
                    if own {
                        s.sync_apply_roster("test", &[folio_store::RosterEntry { member: "test".into(), role: folio_store::Role::Owner }])?;
                        s.sync_own([7; 32])?;
                    }
                    let r = s.crdt_import(&bytes)?;
                    Ok((r, s.crdt_export_all()?))
                });
                let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(30)) }).await;
                match r {
                    Ok(Ok((r, mine))) => {
                        let _ = folio_store::fs::create_dir_all(dir.join("out"));
                        let _ = folio_store::fs::write(dir.join("out").join("app.tmp"), mine).and_then(|()| folio_store::fs::rename(dir.join("out").join("app.tmp"), dir.join("out").join("app.bin")));
                        let p = Pending { pages: r.pages, tree: r.tree, calendar: r.calendar, settings: r.settings, chats: r.chats, memory: r.memory, voices: r.voices, talk: r.talk, accounts_gone: r.accounts_gone, files: false, all: false };
                        this.update(cx, |app, cx| app.cloud_apply(p, cx)).ok();
                    }
                    Ok(Err(e)) => crate::diag::error("sync: test changes refused", &[("error", crate::diag::text(&e))]),
                    Err(_) => {}
                }
            }
        })
        .detach();
    }
}

/// Forward the engine's events, the notebook's gathered into one refresh at most every [`COALESCE`].
/// Ends when the engine stops or the window goes.
pub(super) async fn pump(this: WeakEntity<Cloud>, mut rx: tokio::sync::broadcast::Receiver<SyncEvent>, cx: &mut AsyncApp) {
    loop {
        let mut p = Pending::default();
        let mut other = Vec::new();
        let mut take = |p: &mut Pending, ev: SyncEvent, cx: &mut AsyncApp| {
            // The window only cares for its own notebook.
            let ev = match this.update(cx, |this, cx| this.of_another(ev, cx)) {
                Ok(Some(ev)) => ev,
                Ok(None) | Err(_) => return,
            };
            other.extend(p.add(ev));
        };
        match rx.recv().await {
            Ok(ev) => take(&mut p, ev, cx),
            Err(RecvError::Lagged(_)) => p.all = true,
            Err(RecvError::Closed) => break,
        }
        if !p.is_empty() {
            cx.background_executor().timer(COALESCE).await;
        }
        let mut closed = false;
        loop {
            match rx.try_recv() {
                Ok(ev) => take(&mut p, ev, cx),
                Err(TryRecvError::Lagged(_)) => p.all = true,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Closed) => {
                    closed = true;
                    break;
                }
            }
        }
        let gone = this.update(cx, |this, cx| {
            for ev in other {
                this.on_event(ev, cx);
            }
            if !p.is_empty() {
                cx.emit(CloudEvent::Applied(p));
            }
        });
        if gone.is_err() || closed {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_cloud_proto::Uuid;

    #[test]
    fn pending_gathers_events() {
        let mut p = Pending::default();
        let nb = Uuid::new_v4();
        assert!(p.is_empty());
        assert!(p.add(SyncEvent::Applied { notebook: nb, pages: BTreeSet::from(["a".to_string()]), tree: false, calendar: false, settings: false, chats: BTreeSet::from(["c".to_string()]), memory: false, voices: true, talk: false, accounts_gone: BTreeSet::new() }).is_none());
        assert!(p.add(SyncEvent::Applied { notebook: nb, pages: BTreeSet::from(["b".to_string()]), tree: true, calendar: true, settings: false, chats: BTreeSet::new(), memory: true, voices: false, talk: false, accounts_gone: BTreeSet::from([("a".to_string(), "keyring".to_string())]) }).is_none());
        assert_eq!(p.pages.len(), 2);
        assert!(p.tree && p.calendar && !p.settings && !p.all && !p.is_empty());
        assert!(p.chats.contains("c") && p.memory && p.voices && p.accounts_gone.len() == 1 && !p.files);
        assert!(p.add(SyncEvent::Attachments { notebook: nb }).is_none());
        assert!(p.files);
        assert_eq!(p.add(SyncEvent::PasskeysChanged), Some(SyncEvent::PasskeysChanged));
    }
}
