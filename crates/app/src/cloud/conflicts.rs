//! What two devices changed at once and a person has to settle (deleted here and edited there, or two
//! values in one field): the open notebook's list, for the cards in the page (`conflict_ui.rs`) and the
//! sync popover ([`FolioApp::cloud_conflicts`], [`FolioApp::cloud_open_conflict`]).
//!
//! The store finds them (`folio_store::CrdtConflict`); `folio_interop::conflicts` gives them their words. Read on the writer's
//! thread: when changes arrive, when the state of sync says so, and after one is settled.

use std::path::PathBuf;
use std::rc::Rc;
use web_time::{Duration, Instant};

use folio_i18n::tr;
use folio_store::{ConflictKind, Resolution};
use gpui::{App, AppContext as _, BorrowAppContext as _, Context, Global, SharedString, WeakEntity};
use serde_json::Value;

use crate::app::{Dest, FolioApp};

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

/// A conflict in words, ready to draw.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    said: folio_interop::conflicts::Shown,
    /// Settled: its card is folding away.
    pub leaving: bool,
}

impl std::ops::Deref for Shown {
    type Target = folio_interop::conflicts::Shown;
    fn deref(&self) -> &Self::Target {
        &self.said
    }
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
            .map(|c| CloudConflict { id: c.id, title: c.title.clone().into(), detail: c.page_title.clone().into(), page_id: c.page_id.clone() })
            .collect()
    }

    /// «Ver»: go to its card.
    pub(crate) fn cloud_open_conflict(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(c) = cx.try_global::<Conflicts>().and_then(|g| g.list.iter().find(|c| c.id == id).cloned()) else { return };
        self.go_to(&c.page_id, Dest::Current, c.block_id.clone(), false, cx);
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
        let clock = crate::clock::Clock::now();
        let now = folio_interop::conflicts::Now { offset_ms: clock.offset_ms, year: folio_store::queries::civil_from_days(clock.today()).0 };
        let rx = w.run_job_now("conflicts", move |s| {
            let may = s.may(folio_store::Action::Edit);
            if let Some(n) = name.filter(|_| may) {
                s.set_device_name(&n)?;
            }
            Ok((may, folio_interop::conflicts::read(s, now)?.into_iter().map(|said| Shown { said, leaving: false }).collect::<Vec<_>>()))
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

#[cfg(test)]
mod tests {
    #[test]
    fn this_computer_has_a_name() {
        assert!(super::device_name().is_none_or(|n| !n.is_empty()));
    }
}
