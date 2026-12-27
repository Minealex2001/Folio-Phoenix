//! Glue between the window (`FolioApp`) and the history panel, the version preview, the
//! trash screen and the toasts: opening and closing them, restoring versions, undoing a trash.

use web_time::Duration;

use folio_ui::overlays::ToastTone;
use gpui::prelude::*;
use gpui::{Context, Window};

use crate::app::{Dest, FolioApp};
use crate::screens::MainView;
use crate::history_view::{HistoryEvent, PreviewEvent, PreviewView, REFRESH_EVERY};
use crate::toasts::ToastFn;
use crate::trash_view::{TrashEvent, TrashView, restore_message};

/// The right panel's history tab (the outline is tab 0).
pub const TAB_HISTORY: usize = 1;

impl FolioApp {
    // -- right panel tabs ------------------------------------------------------------------

    pub(crate) fn set_panel_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        if self.panel_tab != tab {
            self.panel_tab = tab;
            self.panel_tab_epoch += 1;
            self.sync_history_active(cx);
            cx.notify();
        }
    }

    /// The history list is only read while its tab is visible.
    pub(crate) fn sync_history_active(&mut self, cx: &mut Context<Self>) {
        let want = self.panel.is_open() && self.panel_tab == TAB_HISTORY;
        if want && !self.history.read(cx).is_active()
            && let Some(e) = self.cloud.read(cx).engine()
        {
            // Those of the other computers, now instead of when it is due.
            e.refresh();
        }
        self.history.update(cx, |h, cx| h.set_active(want, cx));
    }

    /// A version that is only in the cloud: bring it, then show it.
    fn open_cloud_version(&mut self, id: i64, cx: &mut Context<Self>) {
        let (Some(db), Some(engine), Some(nb)) = (self.db.clone(), self.cloud.read(cx).engine(), self.cloud.read(cx).open_notebook().and_then(|o| o.cloud)) else {
            self.toast_error(folio_i18n::tr!("cloud-set-err-offline"), cx);
            return;
        };
        self.history.update(cx, |h, cx| h.set_fetching(Some(id), cx));
        let of = db.clone();
        let get = self.cloud.update(cx, |c, cx| {
            c.run(
                async move {
                    let uid = tokio::task::spawn_blocking(move || crate::opener::open_reader(&of)?.cloud_version_of(id)).await??;
                    let Some(uid) = uid.and_then(|u| u.parse().ok()) else { return Ok(None) };
                    engine.fetch_version(nb, uid).await
                },
                cx,
            )
        });
        self.version_task = Some(cx.spawn(async move |this, cx| {
            let r = get.await;
            this.update(cx, |this, cx| {
                this.history.update(cx, |h, cx| {
                    h.set_fetching(None, cx);
                    h.refresh(cx);
                });
                if this.db.as_ref() != Some(&db) {
                    return;
                }
                match r {
                    Ok(Some(here)) => this.open_preview(here, cx),
                    Ok(None) => this.toast_error(folio_i18n::tr!("cloud-set-err-gone"), cx),
                    Err(e) => {
                        crate::diag::warn("history: could not bring a version from the cloud", &[("error", crate::diag::err(&e))]);
                        this.toast_error(crate::cloud::sync_dialog::error_text(&e), cx)
                    }
                }
            })
            .ok();
        }));
    }

    /// Called from the 120 ms tick: keeps the visible history list fresh.
    pub(crate) fn history_tick(&mut self, cx: &mut Context<Self>) {
        self.sync_history_active(cx);
        let due = self.history.read(cx).is_active() && self.history.read(cx).last_refresh.elapsed() >= REFRESH_EVERY;
        if due {
            self.history.update(cx, |h, cx| h.refresh(cx));
        }
    }

    pub(crate) fn on_history_event(&mut self, ev: &HistoryEvent, cx: &mut Context<Self>) {
        match ev {
            HistoryEvent::Open(id) if *id < 0 => self.open_cloud_version(*id, cx),
            HistoryEvent::Open(id) => self.open_preview(*id, cx),
            HistoryEvent::Notice(m) => self.toast_info(m.clone(), cx),
            HistoryEvent::Failed(m) => self.toast_error(m.clone(), cx),
            HistoryEvent::Deleted(id) => {
                if self.preview.as_ref().is_some_and(|p| p.read(cx).snapshot_id() == *id) {
                    self.close_preview(cx);
                }
            }
        }
    }

    // -- the version preview ---------------------------------------------------------------

    pub(crate) fn open_preview(&mut self, snapshot: i64, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        self.show_main(MainView::Preview, cx);
        // The page is not shown while previewing: leave block editing so it can be re-entered afterwards.
        self.page.update(cx, |p, cx| p.end_editing(None, cx));
        let writer = self.writer.clone();
        let view = cx.new(|cx| PreviewView::new(db, writer, snapshot, cx));
        self.preview_sub = Some(cx.subscribe(&view, |this, _, ev: &PreviewEvent, cx| match ev {
            PreviewEvent::Restore(id) => this.restore_version(*id, cx),
            PreviewEvent::Close => this.close_preview(cx),
        }));
        self.preview = Some(view);
        self.screens.main = MainView::Preview;
        self.history.update(cx, |h, cx| h.set_selected(Some(snapshot), cx));
        cx.notify();
    }

    pub(crate) fn close_preview(&mut self, cx: &mut Context<Self>) {
        if self.screens.main == MainView::Preview {
            self.show_main(MainView::Page, cx);
        }
    }

    /// Restore a version: pending edits are written first (the restore is queued behind them on
    /// the writer thread), the current state is kept as a "before restore" snapshot, the page reloads.
    pub(crate) fn restore_version(&mut self, snapshot: i64, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        let Some(w) = self.writer.clone() else { return };
        self.page.update(cx, |p, cx| p.end_editing(None, cx));
        let rx = w.run_job("restore-snapshot", move |s| s.restore_snapshot(snapshot));
        self.screen_task = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(60)) }).await;
            this.update(cx, |this, cx| match r {
                Ok(Ok(rep)) => {
                    this.close_preview(cx);
                    this.after_restore(cx);
                    let before = rep.before.id;
                    let undo: ToastFn = std::rc::Rc::new(move |this, cx| this.restore_version_silent(before, cx));
                    this.toast(
                        folio_i18n::tr!("shell-misc-version-restored"),
                        ToastTone::Success,
                        Some((folio_i18n::tr_static!("common-undo"), undo)),
                        cx,
                    );
                }
                Ok(Err(e)) => {
                    this.toast_error(folio_i18n::tr!("shell-misc-version-restore-failed", error = e.to_string()), cx);
                    if let Some(p) = &this.preview {
                        p.update(cx, |p, cx| p.set_busy(false, cx));
                    }
                }
                Err(_) => this.toast_error(folio_i18n::tr!("shell-misc-version-restore-timeout"), cx),
            })
            .ok();
        }));
    }

    /// The "Deshacer" of a restore: restores the before-restore snapshot.
    fn restore_version_silent(&mut self, snapshot: i64, cx: &mut Context<Self>) {
        let Some(w) = self.writer.clone() else { return };
        self.page.update(cx, |p, cx| p.end_editing(None, cx));
        let rx = w.run_job("undo-restore", move |s| s.restore_snapshot(snapshot));
        self.screen_task = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(60)) }).await;
            this.update(cx, |this, cx| match r {
                Ok(Ok(_)) => {
                    this.after_restore(cx);
                    this.toast_info(folio_i18n::tr!("shell-misc-restore-undone"), cx);
                }
                Ok(Err(e)) => this.toast_error(folio_i18n::tr!("shell-misc-undo-failed", error = e.to_string()), cx),
                Err(_) => this.toast_error(folio_i18n::tr!("shell-misc-undo-timeout"), cx),
            })
            .ok();
        }));
    }

    /// Reload the page (and the tree, the title may have changed) and the history list.
    // pub(crate): also after a change made by an MCP client (quill/mcp_glue.rs).
    pub(crate) fn after_restore(&mut self, cx: &mut Context<Self>) {
        self.after_tree.push(Box::new(|this, cx| this.reopen_current(cx)));
        self.reload_tree(None, cx);
        self.screens_dirty(cx);
        self.history.update(cx, |h, cx| h.refresh(cx));
    }

    pub(crate) fn reopen_current(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.current_page_id().map(str::to_string) else { return };
        if let Some(ix) = self.rows.iter().position(|r| r.id == id) {
            self.open_row(ix, None, false, None, cx);
        }
    }

    // -- trash ---------------------------------------------------------------------------------

    pub(crate) fn open_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(db), Some(writer)) = (self.db.clone(), self.writer.clone()) else { return };
        if self.screens.main == MainView::Trash {
            return;
        }
        self.show_main(MainView::Trash, cx);
        let view = cx.new(|cx| TrashView::new(db, writer, window, cx));
        self.trash_sub = Some(cx.subscribe(&view, |this, _, ev: &TrashEvent, cx| match ev {
            TrashEvent::Restored { title, restore } => {
                this.toast_info(restore_message(title, restore), cx);
                this.reload_tree(None, cx);
                this.screens_dirty(cx);
            }
            TrashEvent::Count(n) => {
                this.trash_count = *n;
                cx.notify();
            }
            TrashEvent::Notice(m) => this.toast_info(m.clone(), cx),
            TrashEvent::Failed(m) => this.toast_error(m.clone(), cx),
        }));
        self.trash_view = Some(view);
        cx.notify();
    }

    /// Leave the preview and the trash screen (a page is about to be shown).
    pub(crate) fn leave_screens(&mut self, cx: &mut Context<Self>) {
        if matches!(self.screens.main, MainView::Preview | MainView::Trash | MainView::Graph | MainView::Notebooks | MainView::Templates | MainView::Music | MainView::Settings) {
            self.show_main(MainView::Page, cx);
        }
    }

    /// Count of trashed pages for the sidebar entry, read off the UI thread.
    pub(crate) fn refresh_trash_count(&mut self, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        self.count_task = Some(cx.spawn(async move |this, cx| {
            let n = cx
                .background_spawn(async move { crate::opener::open_reader(&db).and_then(|s| s.count_trashed_roots()).ok() })
                .await;
            this.update(cx, |this, cx| {
                if let Some(n) = n.filter(|n| *n != this.trash_count) {
                    this.trash_count = n;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// A page went to the trash: say so, with a way back.
    pub(crate) fn after_trash(&mut self, ids: Vec<String>, title: gpui::SharedString, cx: &mut Context<Self>) {
        self.refresh_trash_count(cx);
        self.screens_dirty(cx);
        let Some(root) = ids.first().cloned() else { return };
        let undo: ToastFn = std::rc::Rc::new(move |this, cx| this.undo_trash(root.clone(), cx));
        self.toast(folio_i18n::tr!("shell-misc-moved-to-trash", title = title.to_string()), ToastTone::Neutral, Some((folio_i18n::tr_static!("common-undo"), undo)), cx);
    }

    fn undo_trash(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(w) = self.writer.clone() else { return };
        let pid = id.clone();
        let rx = w.run_job("undo-trash", move |s| s.restore_trashed_page(&pid));
        self.screen_task = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(30)) }).await;
            this.update(cx, |this, cx| match r {
                Ok(Ok(res)) => {
                    this.refresh_trash_count(cx);
                    this.screens_dirty(cx);
                    this.go_to(&id, Dest::Current, None, false, cx);
                    this.toast_info(if res.to_root { folio_i18n::tr!("shell-misc-page-restored-root") } else { folio_i18n::tr!("shell-misc-page-restored") }, cx);
                    if let Some(t) = &this.trash_view {
                        t.update(cx, |t, cx| t.reload(cx));
                    }
                }
                Ok(Err(e)) => this.toast_error(folio_i18n::tr!("shell-misc-restore-failed", error = e.to_string()), cx),
                Err(_) => this.toast_error(folio_i18n::tr!("shell-misc-restore-timeout"), cx),
            })
            .ok();
        }));
    }
}
