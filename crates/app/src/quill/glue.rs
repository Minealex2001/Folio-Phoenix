//! What the window does for Quill: tell it the notebook, the open page, recording and lock state; carry
//! out what it asks (open a cited block or event, switch between panel and full screen, open Ajustes).

use folio_quill::OpenPage;
use folio_store::Store;
use gpui::{AppContext, Context};

use super::service::{NbCtx, QuillEvent};
use crate::app::{Dest, FolioApp};
use crate::screens::MainView;

impl FolioApp {
    /// Hook the hub's requests (call once, from `FolioApp::new`).
    pub(crate) fn quill_subscribe(&mut self, cx: &mut Context<Self>) {
        let hub = self.quill.hub.clone();
        cx.subscribe(&hub, |this, _, ev: &QuillEvent, cx| this.on_quill_event(ev, cx)).detach();
    }

    fn on_quill_event(&mut self, ev: &QuillEvent, cx: &mut Context<Self>) {
        match ev {
            QuillEvent::OpenBlock { page_id, block_id } => {
                if !self.rows.iter().any(|r| &r.id == page_id) {
                    self.toast_error(&folio_i18n::tr!("quillui-misc-page-gone"), cx);
                    return;
                }
                // A cited meeting opens on the meeting screen (from where it was asked about, too).
                if let Some(b) = block_id.clone() {
                    let p = page_id.clone();
                    self.quill_open_maybe_meeting(p, b, cx);
                    return;
                }
                self.quill_open_page_at(page_id, None, cx);
            }
            QuillEvent::OpenEvent { event_id } => self.quill_open_event(event_id.clone(), cx),
            QuillEvent::LiveHelp => self.live_help_cmd(&super::live_help::HelpCmd::Ask, cx),
            QuillEvent::RecordingAgreed(then) => self.meet_far_agreed(then.clone(), cx),
            QuillEvent::LearnStatus => cx.notify(),
            QuillEvent::GoFull => {
                self.show_main(MainView::Quill, cx);
                self.quill.hub.update(cx, |h, cx| h.want_focus(super::service::Surface::Full, cx));
            }
            QuillEvent::Pressed => self.quill_open(cx),
            QuillEvent::GoPanel => {
                self.quill_leave_full(cx);
                self.quill_show_tab(cx);
                self.quill.hub.update(cx, |h, cx| h.want_focus(super::service::Surface::Panel, cx));
            }
            QuillEvent::GoCorner => {
                self.quill_leave_full(cx);
                self.quill_hide_tab(cx);
                self.quill_tick(cx);
                self.quill_open(cx);
            }
            QuillEvent::Leave => {
                self.quill_leave_full(cx);
                self.quill_hide_tab(cx);
            }
            QuillEvent::OpenSettings => {
                self.open_settings(cx);
                if let Some(s) = self.sec.settings.clone() {
                    s.update(cx, |s, cx| s.open_quill(cx));
                }
            }
            QuillEvent::PageSaved { message, page_id } => {
                let id = page_id.clone();
                let f: crate::toasts::ToastFn = std::rc::Rc::new(move |this: &mut FolioApp, cx: &mut Context<FolioApp>| this.go_to(&id, Dest::Current, None, false, cx));
                self.toast(message.clone(), folio_ui::overlays::ToastTone::Neutral, Some((folio_i18n::tr_static!("quillui-misc-toast-open"), f)), cx);
            }
            QuillEvent::BrowserSearchChosen(b) => {
                let id = Some(b.id().to_string());
                self.settings.browser_search = id.clone();
                cx.set_global(crate::prefs::PrefsGlobal(self.settings.clone()));
                if let Some(dir) = &self.settings_dir
                    && let Err(e) = self.settings.save(dir)
                {
                    crate::diag::error("settings: could not save the settings", &[("error", crate::diag::err(&e))]);
                }
                // Ajustes, if open, keeps its own copy
                if let Some(s) = self.sec.settings.clone() {
                    s.update(cx, |s, cx| {
                        s.settings.browser_search = id;
                        cx.notify();
                    });
                }
            }
            QuillEvent::SetupShown => self.only_flow(crate::ask::Flow::Setup, cx),
            QuillEvent::Toast { message, error } => {
                if *error {
                    self.toast_error(message.clone(), cx);
                } else {
                    self.toast_info(message.clone(), cx);
                }
            }
            // actions (quill/host.rs, quill/changes.rs)
            QuillEvent::Changed { page_id, tree_changed } => {
                let current = self.current_page_id().map(str::to_string);
                if *tree_changed || (page_id.is_some() && *page_id == current) {
                    // As after restoring a version: the tree, then the page on screen.
                    self.after_restore(cx);
                } else {
                    // Calendar events, tasks of another page…: the side screens read them again.
                    self.screens_dirty(cx);
                }
            }
            QuillEvent::Appearance(ch) => {
                let mut s = self.settings.clone();
                super::mcp_glue::apply_appearance(&mut s, ch);
                let sys = crate::prefs::system_appearance(cx.window_appearance());
                self.apply_settings(s, sys, cx);
            }
            QuillEvent::OpenSettingsPage(page) => {
                self.open_settings(cx);
                if let Some(s) = self.sec.settings.clone() {
                    s.update(cx, |s, cx| {
                        s.open_quill(cx);
                        super::set_settings_page(*page, cx);
                        cx.notify();
                    });
                }
            }
            QuillEvent::MeetingSummary { page_id, block_id, out, by, part } => {
                self.quill_meeting_written(page_id.clone(), block_id.clone(), out.clone(), by.clone(), *part, cx);
            }
            QuillEvent::OpenHistory { page_id, snapshot_id } => {
                if !self.rows.iter().any(|r| &r.id == page_id) {
                    self.toast_error(&folio_i18n::tr!("quillui-misc-page-gone"), cx);
                    return;
                }
                let snap = *snapshot_id;
                if self.current_page_id() != Some(page_id.as_str()) {
                    self.go_to(page_id, Dest::Current, None, false, cx);
                }
                if !self.panel.is_open() {
                    self.set_panel(true, cx);
                }
                self.set_panel_tab(crate::side_screens::TAB_HISTORY, cx);
                self.open_preview(snap, cx);
            }
        }
    }

    /// Open a cited block: the meeting screen when it is a meeting, the page at the block otherwise.
    fn quill_open_maybe_meeting(&mut self, page_id: String, block_id: String, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        let (p2, b2) = (page_id.clone(), block_id.clone());
        let task = cx.background_spawn(async move {
            crate::opener::open_reader(&db).ok().and_then(|s| s.load_blocks(&p2).ok()).is_some_and(|bs| bs.iter().any(|b| b.id == b2 && b.kind == "meeting_note"))
        });
        cx.spawn(async move |this, cx| {
            let meeting = task.await;
            this.update(cx, |this, cx| {
                if meeting {
                    this.meet_open(&page_id, None, None, cx);
                } else {
                    this.quill_open_page_at(&page_id, Some(block_id), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn quill_open_page_at(&mut self, page_id: &str, block_id: Option<String>, cx: &mut Context<Self>) {
        // Next to the page the conversation stays where it is (current tab). From full size it moves to the
        // side, so that what it cites can be read with it; the page then gets a tab of its own.
        let from_full = self.screens.main == MainView::Quill;
        let dest = if from_full { Dest::NewTab } else { Dest::Current };
        self.go_to(page_id, dest, block_id, false, cx);
        if from_full {
            self.quill_show_tab(cx);
        }
    }

    /// Back from full size to what was shown before it.
    fn quill_leave_full(&mut self, cx: &mut Context<Self>) {
        if self.screens.main == MainView::Quill {
            let back = self.screens.before_quill;
            self.show_main(back, cx);
        }
    }

    /// Close the side column if Quill is in it.
    fn quill_hide_tab(&mut self, cx: &mut Context<Self>) {
        if self.panel.is_open() && self.panel_tab == super::TAB_QUILL {
            self.set_panel(false, cx);
        }
    }

    /// Quill can be used here: a notebook open and unlocked, and the user has not turned it off.
    pub(crate) fn quill_available(&self, cx: &gpui::App) -> bool {
        let h = self.quill.hub.read(cx);
        let turned_off = !h.prefs.enabled && h.prefs.provider.is_some();
        h.nb.is_some() && !self.is_locked() && !turned_off
    }

    /// Open Quill from anywhere (its button, Ctrl+J, Ctrl+K): the small chat, or beside the page while one of
    /// the page's panels is open (it takes its place) or the user hid the button.
    pub(crate) fn quill_open(&mut self, cx: &mut Context<Self>) {
        if !self.quill_available(cx) || self.screens.main == MainView::Quill {
            return;
        }
        if folio_ui::tokens(cx).phone.is_some() {
            return self.quill.hub.update(cx, |h, cx| h.go_full(cx));
        }
        if !self.quill.hub.read(cx).look.corner_mounted() {
            self.quill_show_tab(cx);
        } else {
            self.quill.hub.update(cx, |h, cx| h.open_corner_for(cx));
        }
        self.quill.hub.update(cx, |h, cx| h.want_focus(super::service::Surface::Panel, cx));
    }

    /// Ctrl+J: open Quill, or put it away if it is open.
    pub(crate) fn quill_toggle(&mut self, cx: &mut Context<Self>) {
        let beside = self.panel.is_open() && self.panel_tab == super::TAB_QUILL && self.side_panel_shown();
        if self.screens.main == MainView::Quill || beside {
            self.quill_leave_full(cx);
            self.quill_hide_tab(cx);
        } else if self.quill.hub.read(cx).corner_is_open() {
            self.quill.hub.update(cx, |h, cx| h.close_corner(cx));
        } else {
            self.quill_open(cx);
        }
    }

    /// «Preguntar a Quill» of the search.
    pub(crate) fn quill_ask(&mut self, question: String, cx: &mut Context<Self>) {
        self.quill_open(cx);
        self.quill.hub.update(cx, |h, cx| {
            if !question.is_empty() && h.prefs.configured() {
                h.ask(question, super::service::Surface::Panel, cx);
            }
        });
    }

    /// Open the panel on the Quill tab.
    pub(crate) fn quill_show_tab(&mut self, cx: &mut Context<Self>) {
        self.quill.hub.update(cx, |h, cx| h.close_corner(cx));
        if !self.panel.is_open() {
            self.set_panel(true, cx);
        }
        if self.panel_tab != super::TAB_QUILL {
            self.set_panel_tab(super::TAB_QUILL, cx);
        }
        self.quill.hub.update(cx, |h, cx| h.panel_shown(cx));
    }

    /// The notebook opened (or closed: `None`).
    pub(crate) fn quill_notebook(&mut self, cx: &mut Context<Self>) {
        let nb = match (&self.db, &self.writer, &self.notebook_id) {
            (Some(db), Some(w), Some(id)) if !self.in_memory => Some(NbCtx { db: db.clone(), id: id.clone(), name: self.notebook_name.to_string(), writer: w.clone() }),
            _ => None,
        };
        self.quill.hub.update(cx, |h, cx| h.set_notebook(nb, cx));
    }

    /// Every tick: the open page, whether a meeting records, whether the notebook is locked.
    pub(crate) fn quill_tick(&mut self, cx: &mut Context<Self>) {
        // The local MCP server (quill/mcp_glue.rs): notebook, lock, questions and applied changes.
        self.mcp_tick(cx);
        let page = if matches!(self.screens.main, MainView::Page) {
            self.current_page_id().and_then(|id| {
                let title = self.rows.iter().find(|r| r.id == id)?.display_title().to_string();
                Some(OpenPage { page_id: id.to_string(), title })
            })
        } else if matches!(self.screens.main, MainView::Meeting) {
            // the meeting screen: its page is the context (the corner's questions are about the meeting)
            let id = self.meet.page.read(cx).page_id().to_string();
            self.rows.iter().find(|r| r.id == id).map(|r| OpenPage { page_id: id.clone(), title: r.display_title().to_string() })
        } else {
            None
        };
        self.quill_meeting_tick(cx);
        // the meeting screen: questions about its meeting use the model of «Preguntas sobre una reunión»
        let meeting_page = (self.screens.main == MainView::Meeting).then(|| page.as_ref().map(|p| p.page_id.clone())).flatten();
        if self.quill.hub.read(cx).meeting_page != meeting_page {
            self.quill.hub.update(cx, |h, cx| {
                h.meeting_page = meeting_page;
                cx.notify();
            });
        }
        // actions: the appearance Quill plans and undoes against
        let look = super::mcp_glue::appearance_of(&self.settings);
        if cx.try_global::<super::host::AppearanceNow>().map(|a| a.0) != Some(look) {
            cx.set_global(super::host::AppearanceNow(look));
        }
        let recording = self.meet.is_recording();
        let locked = self.is_locked();
        let full = self.screens.main == MainView::Quill;
        // «Quill en la esquina» (corner.rs): on every screen but Quill's own, not while the panel shows Quill,
        // with a notebook open and unlocked, unless the user hid it (always or on this page) or turned Quill off.
        let corner = {
            let h = self.quill.hub.read(cx);
            let panel_quill = self.panel.is_open() && self.panel_tab == super::TAB_QUILL;
            let page_id = page.as_ref().map(|p| p.page_id.as_str());
            // (modo zen leaves only the page)
            self.quill_available(cx) && !full && !panel_quill && self.zen.is_none() && folio_ui::tokens(cx).phone.is_none() && h.prefs.corner.shown_on(page_id)
        };
        let inset = self.side_inset(cx);
        let docked = self.page_chrome() && self.quill.hub.read(cx).prefs.corner.in_rail;
        let h = self.quill.hub.read(cx);
        if h.look.docked != docked || h.look.inset != inset ||
            h.open_page != page || h.recording != recording || h.locked != locked || h.full != full || h.look.corner_mounted() != corner {
            self.quill.hub.update(cx, |h, cx| {
                h.set_context(page, recording, locked, cx);
                h.set_full(full, cx);
                h.look.inset = inset;
                h.look.docked = docked;
                h.set_corner_shown(corner, cx);
            });
            // the corner sits in the chrome's bottom-right column
            cx.notify();
        }
    }

    /// A cited event: the calendar on its next occurrence, with its card open.
    fn quill_open_event(&mut self, event_id: String, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        let task = cx.background_spawn(async move {
            let store = crate::opener::open_reader(&db)?;
            event_target(&store, &event_id)
        });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| match res {
                Ok(Some((day, key))) => this.open_calendar_at(day, key, cx),
                Ok(None) => this.toast_error(&folio_i18n::tr!("quillui-misc-event-gone"), cx),
                Err(e) => {
                    crate::diag::warn("quill: could not open the cited event", &[("error", crate::diag::err(&e))]);
                    this.toast_error(&folio_i18n::tr!("quillui-misc-event-open-failed"), cx);
                }
            })
            .ok();
        })
        .detach();
    }
}

/// (day, item key) of an event's next occurrence (or its last one), as the search opens it. `event_id` is
/// an own event's id or `source_id` + U+001F + `external_id` for an item of a calendar source.
fn event_target(store: &Store, event_id: &str) -> anyhow::Result<Option<(i64, String)>> {
    use crate::cal_model::{self as m, Origin};
    use folio_core::calendar as fc;
    let today = crate::clock::Clock::now().today();
    let (from, to) = (today - 366, today + 731);
    let offset = &crate::cal_data::offset_at;
    let pick = |items: Vec<m::CalItem>| items.iter().find(|i| i.days().1 >= today).or(items.last()).map(|i| (i.start.day, i.key.clone()));
    if let Some((sid, ext)) = event_id.split_once(folio_store::QUILL_ITEM_SEP) {
        for (s, it) in store.cal_source_items_all()? {
            if s == sid && it.external_id == ext {
                return Ok(pick(m::occurrence_items(Origin::External, &it.external_id, &s, "info", &it.data, it.kind, it.editable, &it.sync, from, to, offset)));
            }
        }
        return Ok(None);
    }
    for e in store.cal_all_events()? {
        if e.id == event_id {
            return Ok(pick(m::occurrence_items(Origin::Event, &e.id, &e.calendar_id, "info", &e.data, fc::ItemKind::Event, true, &fc::SyncStatus::Synced, from, to, offset)));
        }
    }
    Ok(None)
}
