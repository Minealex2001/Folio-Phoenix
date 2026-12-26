//! The event sheet on the calendar screen (`cal_sheet.rs`): opening it for a new or an existing event,
//! storing what it saves, and asking «Solo este / Este y los siguientes / Todos» for a series
//! (`folio_core::calendar::series`). Every change offers «Deshacer».
//!
//! A child module of `calendar_view` (it reads the screen's state directly).

use folio_i18n::tr;
use folio_core::calendar::series::{self, Scope};
use folio_core::calendar::{ItemData, OwnEvent, Wall, When, WriteOp};
use folio_ui::motion::Presence;
use folio_ui::overlays::Dialog;
use folio_ui::prelude::*;
use folio_ui::{Tokens, tokens};
use gpui::{AnyElement, AppContext as _, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div, px};

use super::{CalEvent, CalUndo, CalendarScreen};
use crate::cal_data;
use crate::cal_model::{CalItem, Origin};
use crate::cal_sheet::{EventSheet, SheetEvent, SheetInput};

/// A change to one occurrence of a series, waiting for its scope.
#[derive(Clone)]
enum Pending {
    /// `drag`: the change comes from dragging or stretching an occurrence: (dialog title, undo message).
    Save { id: String, calendar_id: String, data: ItemData, occ: Wall, rule_changed: bool, account: Option<String>, drag: Option<(String, String)> },
    Delete { id: String, occ: Wall, title: String, account: Option<String> },
}

pub(super) struct Edit {
    sheet: Option<Entity<EventSheet>>,
    presence: Presence,
    subs: Vec<Subscription>,
    pending: Option<Pending>,
    scope_presence: Presence,
    /// A new event to open the sheet for at the next frame (from the composer).
    pub queued: Option<(ItemData, String)>,
    /// The calendar of an account the open sheet edits an event of (its source id).
    account: Option<String>,
    /// The occurrence the open sheet edits, as a meeting comes from it («Crear reunión desde este evento»).
    meet_ev: Option<crate::cal_meet::EventRef>,
}

impl Default for Edit {
    fn default() -> Self {
        Self { sheet: None, presence: Presence::new(false), subs: Vec::new(), pending: None, scope_presence: Presence::new(false), queued: None, account: None, meet_ev: None }
    }
}

impl Edit {
    pub fn busy(&self) -> bool {
        self.presence.is_open() || self.scope_presence.is_open()
    }
}

/// A moment of the same kind as `like` at the local `wall` time.
pub fn at_wall(like: When, wall: Wall) -> When {
    match like {
        When::Date(_) => When::Date(wall.day),
        When::Floating(_) => When::Floating(wall),
        When::Instant(_) => {
            let ms = wall.to_ms();
            let guess = ms - cal_data::offset_at(ms);
            When::Instant(ms - cal_data::offset_at(guess))
        }
    }
}

/// `d` with a new start and end (wall times of the display zone), each of the same kind as before. With
/// `keep_open` an event that had no end keeps having none.
pub fn retime(d: &ItemData, start: Wall, end: Wall, keep_open: bool) -> ItemData {
    let mut out = d.clone();
    out.start = at_wall(d.start, start);
    out.end = if keep_open && d.end.is_none() { None } else { Some(at_wall(d.end.unwrap_or(d.start), end)) };
    out
}

/// The series' data with the start and end of one of its occurrences (what the sheet shows).
pub fn occurrence_data(master: &ItemData, start: Wall, end: Wall) -> ItemData {
    let mut d = master.clone();
    d.start = at_wall(master.start, start);
    d.end = Some(at_wall(master.end.unwrap_or(master.start), end));
    d
}

impl CalendarScreen {
    /// Open the sheet for an own event shown on screen (an occurrence of a series edits that occurrence).
    pub(super) fn open_sheet_for(&mut self, item: &CalItem, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked || !item.editable || !self.sheet_free(cx) {
            return;
        }
        if item.origin == Origin::External {
            self.open_account_sheet(item, window, cx);
            return;
        }
        if item.origin != Origin::Event {
            return;
        }
        self.edit.meet_ev = self.event_ref(item);
        self.close_detail(cx);
        self.close_composer(cx);
        let (db, id, start, end, recurring) = (self.db.clone(), item.id.clone(), item.start, item.end, item.recurring);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_spawn(async move { crate::opener::open_reader(&db)?.cal_get_event(&id) }).await;
            let _ = this.update_in(cx, move |this, window, cx| match res {
                Ok(Some(ev)) => {
                    let occ = (recurring && ev.data.rrule.is_some()).then_some(start);
                    let data = if occ.is_some() { occurrence_data(&ev.data, start, end) } else { ev.data.clone() };
                    this.show_sheet(Some(ev.id), ev.calendar_id, data, occ, window, cx);
                }
                Ok(None) => cx.emit(CalEvent::Error(tr!("cal-edit-gone"))),
                Err(e) => cx.emit(CalEvent::Error(tr!("cal-edit-open-failed", detail = format!("{e:#}")))),
            });
        })
        .detach();
    }

    /// The sheet for an event of an account's calendar (its cached copy).
    fn open_account_sheet(&mut self, item: &CalItem, window: &mut Window, cx: &mut Context<Self>) {
        self.edit.meet_ev = self.event_ref(item);
        self.close_detail(cx);
        self.close_composer(cx);
        let (db, src, id, start, end, recurring) = (self.db.clone(), item.group.clone(), item.id.clone(), item.start, item.end, item.recurring);
        cx.spawn_in(window, async move |this, cx| {
            let s2 = src.clone();
            let res = cx.background_spawn(async move { crate::cal_accounts::cached_item(&db, &s2, &id) }).await;
            let _ = this.update_in(cx, move |this, window, cx| match res {
                Ok(Some(it)) => {
                    let occ = (recurring && it.data.rrule.is_some()).then_some(start);
                    let data = if occ.is_some() { occurrence_data(&it.data, start, end) } else { it.data.clone() };
                    this.show_sheet(Some(it.external_id), src, data, occ, window, cx);
                }
                Ok(None) => cx.emit(CalEvent::Error(tr!("cal-edit-gone"))),
                Err(e) => cx.emit(CalEvent::Error(tr!("cal-edit-open-failed", detail = format!("{e:#}")))),
            });
        })
        .detach();
    }

    /// Open the sheet for a new event (from the composer's «Más opciones» or the keyboard).
    pub(super) fn open_new_sheet(&mut self, data: ItemData, calendar_id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked || !self.sheet_free(cx) {
            return;
        }
        let cals = self.target_calendars();
        let Some(cal) = calendar_id.filter(|c| cals.iter().any(|x| &x.id == c)).or_else(|| cals.iter().find(|c| c.visible).or(cals.first()).map(|c| c.id.clone())) else {
            cx.emit(CalEvent::Error(tr!("cal-edit-need-calendar")));
            return;
        };
        self.close_detail(cx);
        self.close_composer(cx);
        self.edit.meet_ev = None;
        self.show_sheet(None, cal, data, None, window, cx);
    }

    /// The calendar can be used with the sheet open: with changes in it, another one waits and it asks.
    pub(super) fn sheet_free(&mut self, cx: &mut Context<Self>) -> bool {
        match self.edit.sheet.clone().filter(|_| self.edit.presence.is_open()) {
            Some(s) => s.update(cx, |s, cx| {
                let free = !s.dirty(cx);
                if !free {
                    s.try_close(cx);
                }
                free
            }),
            None => true,
        }
    }

    fn show_sheet(&mut self, id: Option<String>, calendar_id: String, data: ItemData, occurrence: Option<Wall>, window: &mut Window, cx: &mut Context<Self>) {
        // An event stays in its kind of calendar: own ones, or the account's calendar it is in.
        let account = self.account_source(&calendar_id);
        let calendars = match (&id, &account) {
            (Some(_), Some(src)) => vec![super::source_as_calendar(src)],
            (Some(_), None) => self.data.as_ref().map(|d| d.calendars.clone()).unwrap_or_default(),
            (None, _) => self.target_calendars(),
        };
        let repeat_note = match account.as_ref().filter(|_| id.is_some()).map(|s| s.provider.as_str()) {
            Some("microsoft") => Some(folio_i18n::tr_static!("cal-edit-repeat-note")),
            Some("google") => Some(folio_i18n::tr_static!("cal-edit-repeat-note-google")),
            _ => None,
        };
        let one_alarm = self.data.as_ref().map(|d| d.sources.iter().filter(|s| s.provider == "microsoft").map(|s| s.id.clone()).collect()).unwrap_or_default();
        let services = self.data.as_ref().map(|d| d.sources.iter().filter(|s| crate::cal_accounts::writable(s)).map(|s| (s.id.clone(), service_of(&s.provider).to_string())).collect()).unwrap_or_default();
        self.edit.account = if id.is_some() { account.map(|s| s.id) } else { None };
        // «Crear reunión desde este evento» (phase 3): offered for every saved event (a new one says it
        // needs saving first); «Abrir notas de la reunión» once it has them.
        if id.is_none() {
            self.edit.meet_ev = None;
        }
        let has_meeting = self.edit.meet_ev.as_ref().is_some_and(|e| crate::cal_meet::links(cx).notes.find(e).is_some());
        let offer_meeting = id.is_none() || self.edit.meet_ev.is_some();
        let input = SheetInput { id, calendar_id, data, occurrence, calendars, has_meeting, offer_meeting, week_start: self.week_start, repeat_note, one_alarm, services };
        let sheet = cx.new(|cx| EventSheet::new(input, window, cx));
        self.edit.subs = vec![cx.subscribe_in(&sheet, window, |this, _, ev: &SheetEvent, window, cx| this.on_sheet(ev, window, cx))];
        self.edit.sheet = Some(sheet);
        let hold = tokens(cx).motion_base;
        self.edit.presence.set(true, hold, cx);
        self.sync_sheet(cx);
    }

    fn sync_sheet(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.edit.sheet.clone() else { return };
        let (leaving, epoch) = (!self.edit.presence.is_open(), self.edit.presence.epoch());
        s.update(cx, |s, cx| s.set_presence(leaving, epoch, cx));
    }

    pub(super) fn close_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.presence.is_open() {
            let hold = tokens(cx).motion_base;
            self.edit.presence.set(false, hold, cx);
            self.sync_sheet(cx);
            window.focus(&self.focus, cx);
        }
    }

    fn on_sheet(&mut self, ev: &SheetEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            SheetEvent::Close => self.close_sheet(window, cx),
            SheetEvent::Save { id: None, calendar_id, data, .. } if self.account_source(calendar_id).is_some() => {
                let (src, data) = (calendar_id.clone(), data.clone());
                self.close_sheet(window, cx);
                let msg = tr!("cal-edit-created", title = data.title.as_str());
                self.change_account(src.clone(), msg, move |w| crate::cal_accounts::local_change(w, &src, WriteOp::Create { id: crate::ids::uuid_v4(), data }), cx);
            }
            SheetEvent::Save { id: Some(id), data, occurrence: None, .. } if self.edit.account.is_some() => {
                let (src, id, data) = (self.edit.account.clone().unwrap_or_default(), id.clone(), data.clone());
                self.close_sheet(window, cx);
                let msg = tr!("cal-edit-saved", title = data.title.as_str());
                self.change_account(src.clone(), msg, move |w| crate::cal_accounts::local_change(w, &src, WriteOp::Update { id, etag: None, data, scope: Scope::All }), cx);
            }
            SheetEvent::Delete { id, occurrence: None } if self.edit.account.is_some() => {
                let (src, id) = (self.edit.account.clone().unwrap_or_default(), id.clone());
                self.close_sheet(window, cx);
                self.change_account(src.clone(), tr!("cal-edit-deleted"), move |w| crate::cal_accounts::local_change(w, &src, WriteOp::Delete { id, etag: None, scope: Scope::All }), cx);
            }
            SheetEvent::Save { id: None, calendar_id, data, .. } => {
                let ev = OwnEvent { id: format!("ev_{}", crate::ids::uuid_v4()), calendar_id: calendar_id.clone(), data: data.clone() };
                let (id, title) = (ev.id.clone(), ev.data.title.clone());
                self.close_sheet(window, cx);
                self.write_undoable(
                    tr!("cal-edit-created", title = title.as_str()),
                    Some(id.clone()),
                    move |w| {
                        cal_data::put_event(w, ev)?;
                        Ok(Some(CalUndo::Events { put: vec![], remove: vec![id] }))
                    },
                    cx,
                );
            }
            SheetEvent::Save { id: Some(id), calendar_id, data, occurrence: None, .. } => {
                let (cal, data) = (calendar_id.clone(), data.clone());
                self.close_sheet(window, cx);
                self.change_event(id.clone(), tr!("cal-edit-saved", title = data.title.as_str()), move |e| Some(OwnEvent { calendar_id: cal, data, ..e.clone() }), cx);
            }
            SheetEvent::Save { id: Some(id), calendar_id, data, occurrence: Some(occ), rule_changed } => {
                let account = self.edit.account.clone();
                self.ask_scope(Pending::Save { id: id.clone(), calendar_id: calendar_id.clone(), data: data.clone(), occ: *occ, rule_changed: *rule_changed, account, drag: None }, cx);
            }
            SheetEvent::Delete { id, occurrence: None } => {
                self.close_sheet(window, cx);
                self.delete_event(id.clone(), cx);
            }
            SheetEvent::Delete { id, occurrence: Some(occ) } => {
                let title = self.edit.sheet.as_ref().map(|_| String::new()).unwrap_or_default();
                let account = self.edit.account.clone();
                self.ask_scope(Pending::Delete { id: id.clone(), occ: *occ, title, account }, cx);
            }
            SheetEvent::Meeting { .. } => {
                let Some(ev) = self.edit.meet_ev.clone() else { return };
                self.close_sheet(window, cx);
                match crate::cal_meet::links(cx).notes.find(&ev) {
                    Some(n) => cx.emit(CalEvent::OpenMeetingNotes { page_id: n.page_id.clone() }),
                    None => cx.emit(CalEvent::MeetingNotes(ev)),
                }
            }
        }
    }

    /// Delete one occurrence of a series (the detail card's «Eliminar»): asks the scope first.
    pub(super) fn delete_occurrence(&mut self, item: &CalItem, cx: &mut Context<Self>) {
        self.close_detail(cx);
        let account = (item.origin == Origin::External).then(|| item.group.clone());
        self.ask_scope(Pending::Delete { id: item.id.clone(), occ: item.start, title: item.title.clone(), account }, cx);
    }

    fn ask_scope(&mut self, p: Pending, cx: &mut Context<Self>) {
        self.edit.pending = Some(p);
        let hold = tokens(cx).motion_base;
        self.edit.scope_presence.set(true, hold, cx);
    }

    pub(super) fn close_scope(&mut self, cx: &mut Context<Self>) {
        if self.edit.scope_presence.is_open() {
            let hold = tokens(cx).motion_base;
            self.edit.scope_presence.set(false, hold, cx);
        }
    }

    /// The scope question was dismissed: nothing changes, and a dragged item goes back to its place with its animation.
    pub(super) fn cancel_scope(&mut self, cx: &mut Context<Self>) {
        if let Some(Pending::Save { id, drag: Some(_), .. }) = self.edit.pending.take() {
            self.settle(id);
        }
        self.close_scope(cx);
    }

    /// The keys, when what had them is gone.
    pub(crate) fn take_keys(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    /// Escape from the app, when nothing here has the keyboard.
    pub(crate) fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.edit_escape(window, cx) || self.own_escape(window, cx)
    }

    /// Escape: the scope question, then the sheet's own handling. Returns whether it was used.
    pub(super) fn edit_escape(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.edit.scope_presence.is_open() {
            self.cancel_scope(cx);
            return true;
        }
        if !self.edit.presence.is_open() {
            return false;
        }
        // With the keyboard, the sheet handles its own keys; else (the calendar was clicked) it closes from here.
        if let Some(s) = self.edit.sheet.clone().filter(|s| !s.read(cx).has_keyboard(window, cx)) {
            s.update(cx, |s, cx| s.try_close(cx));
        }
        true
    }

    /// The sheet closes without taking the keyboard back.
    pub(super) fn leave_sheet(&mut self, cx: &mut Context<Self>) {
        if self.edit.presence.is_open() {
            let hold = tokens(cx).motion_base;
            self.edit.presence.set(false, hold, cx);
            self.sync_sheet(cx);
        }
    }

    fn apply_scope(&mut self, scope: Scope, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.edit.pending.take() else { return };
        self.close_scope(cx);
        self.close_sheet(window, cx);
        let (id, msg) = match &p {
            Pending::Save { id, drag: Some((_, msg)), .. } => (id.clone(), msg.clone()),
            Pending::Save { id, data, .. } => (id.clone(), tr!("cal-edit-saved", title = data.title.as_str())),
            Pending::Delete { id, .. } => (id.clone(), String::new()),
        };
        let what = match scope {
            Scope::One => tr!("cal-edit-scope-one"),
            Scope::Following => tr!("cal-edit-scope-following"),
            Scope::All => tr!("cal-edit-scope-all"),
        };
        let message = match &p {
            Pending::Save { .. } => tr!("cal-edit-msg-scope", msg = msg.as_str(), what = what.as_str()),
            Pending::Delete { .. } => tr!("cal-edit-deleted-scope", what = what.as_str()),
        };
        if let Pending::Save { account: Some(src), .. } | Pending::Delete { account: Some(src), .. } = &p {
            // An account's series: the same split as an own one, sent as changes to the server (a
            // time taken out of the series becomes an event of its own).
            let (db, src) = (self.db.clone(), src.clone());
            self.change_account(
                src.clone(),
                message,
                move |w| {
                    let Some(master) = crate::cal_accounts::cached_item(&db, &src, &id)? else { return Ok(vec![]) };
                    let edit = match p {
                        Pending::Save { data, occ, .. } => series::edit_occurrence(&master.data, occ, &data, scope, &cal_data::offset_at),
                        Pending::Delete { occ, .. } => series::delete_occurrence(&master.data, occ, scope, &cal_data::offset_at),
                    };
                    let mut undo = Vec::new();
                    if let Some(extra) = edit.extra {
                        undo.extend(crate::cal_accounts::local_change(w, &src, WriteOp::Create { id: crate::ids::uuid_v4(), data: extra })?);
                    }
                    let op = match edit.master {
                        Some(data) => WriteOp::Update { id: master.external_id.clone(), etag: None, data, scope: Scope::All },
                        None => WriteOp::Delete { id: master.external_id.clone(), etag: None, scope: Scope::All },
                    };
                    undo.extend(crate::cal_accounts::local_change(w, &src, op)?);
                    Ok(undo)
                },
                cx,
            );
            return;
        }
        let settle = matches!(p, Pending::Save { .. }).then(|| id.clone());
        self.write_undoable(
            message,
            settle,
            move |w| {
                let new_id = format!("ev_{}", crate::ids::uuid_v4());
                cal_data::apply_series(w, id, new_id, move |master, cal| match p {
                    Pending::Save { calendar_id, data, occ, .. } => {
                        let edit = series::edit_occurrence(master, occ, &data, scope, &cal_data::offset_at);
                        // The calendar goes where the change goes: the whole series, or the new event.
                        let master_cal = if scope == Scope::All { calendar_id.clone() } else { cal.to_string() };
                        (edit, master_cal, calendar_id)
                    }
                    Pending::Delete { occ, .. } => (series::delete_occurrence(master, occ, scope, &cal_data::offset_at), cal.to_string(), cal.to_string()),
                })
            },
            cx,
        );
    }

    /// An event (or occurrence of a series) was dragged or stretched to `start`..`end`. A series asks
    /// «Solo este / Este y los siguientes / Todos» first (cancelling changes nothing); Microsoft and Google change one
    /// occurrence on its own, without asking. `title` heads the question and `message` is what «Deshacer» offers.
    pub(super) fn commit_drag(&mut self, it: CalItem, start: Wall, end: Wall, keep_open: bool, title: String, message: String, cx: &mut Context<Self>) {
        let account = (it.origin == Origin::External).then(|| self.account_source(&it.group)).flatten();
        if it.origin == Origin::External && account.is_none() {
            return;
        }
        let one_by_one = account.as_ref().is_some_and(|s| crate::cal_accounts::is_oauth(&s.provider));
        if !it.recurring || one_by_one {
            self.change_one(&it, account.map(|s| s.id), start, end, keep_open, message, cx);
            return;
        }
        // An occurrence of a series: read the series to see whether it really repeats (and for the question).
        let (db, id, group, occ) = (self.db.clone(), it.id.clone(), it.group.clone(), it.start);
        let acct = account.map(|s| s.id);
        let src = acct.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    match &src {
                        Some(src) => Ok(crate::cal_accounts::cached_item(&db, src, &id)?.map(|i| (i.data, group))),
                        None => Ok::<_, anyhow::Error>(crate::opener::open_reader(&db)?.cal_get_event(&id)?.map(|e| (e.data, e.calendar_id))),
                    }
                })
                .await;
            let _ = this.update(cx, move |this, cx| match res {
                Ok(Some((master, calendar_id))) if master.rrule.is_some() => {
                    let data = occurrence_data(&master, start, end);
                    this.ask_scope(Pending::Save { id: it.id.clone(), calendar_id, data, occ, rule_changed: false, account: acct, drag: Some((title, message)) }, cx);
                }
                Ok(Some(_)) => this.change_one(&it, acct, start, end, keep_open, message, cx),
                Ok(None) => cx.emit(CalEvent::Error(tr!("cal-edit-gone"))),
                Err(e) => cx.emit(CalEvent::Error(tr!("cal-edit-read-failed", detail = format!("{e:#}")))),
            });
        })
        .detach();
    }

    /// Retime one event that is not a series (or one occurrence Microsoft keeps apart).
    #[allow(clippy::too_many_arguments)]
    fn change_one(&mut self, it: &CalItem, account: Option<String>, start: Wall, end: Wall, keep_open: bool, message: String, cx: &mut Context<Self>) {
        if account.is_some() {
            self.change_account_item(it, message, move |d| Some(retime(d, start, end, keep_open)), cx);
        } else {
            self.change_event(it.id.clone(), message, move |e| Some(OwnEvent { data: retime(&e.data, start, end, keep_open), ..e.clone() }), cx);
        }
    }

    pub(super) fn render_sheet(&self) -> Option<AnyElement> {
        if !self.edit.presence.mounted() {
            return None;
        }
        let s = self.edit.sheet.clone()?;
        Some(div().absolute().top_0().left_0().size_full().child(s).into_any_element())
    }

    pub(super) fn render_scope(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.edit.scope_presence.mounted() {
            return None;
        }
        let p = self.edit.pending.as_ref()?;
        let (title, rule_changed, delete) = match p {
            Pending::Save { drag: Some((title, _)), .. } => (title.clone(), false, false),
            Pending::Save { data, rule_changed, .. } => (tr!("cal-edit-save-title", title = data.title.as_str()), *rule_changed, false),
            Pending::Delete { title, .. } => (if title.is_empty() { tr!("cal-edit-delete-event") } else { tr!("cal-edit-delete-title", title = title.as_str()) }, false, true),
        };
        let opt = |id: &'static str, label: String, sub: String, scope: Scope, cx: &mut Context<Self>| {
            let hover = t.surface_hover;
            folio_ui::tap(id)
                .flex()
                .flex_col()
                .gap(px(2.))
                .px(t.space_3)
                .py(t.space_2_5)
                .rounded(t.radius_md)
                .border_1()
                .border_color(t.border)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(if delete { t.danger_text } else { t.text }).child(label))
                .child(div().text_size(t.text_xs).text_color(t.text_faint).child(sub))
                .on_click(cx.listener(move |this, _, window, cx| this.apply_scope(scope, window, cx)))
        };
        let mut list = div().flex().flex_col().gap(t.space_2);
        if !rule_changed {
            list = list.child(opt("sc-one", tr!("cal-edit-opt-one"), tr!("cal-edit-opt-one-sub"), Scope::One, cx));
        }
        list = list
            .child(opt("sc-following", tr!("cal-edit-opt-following"), tr!("cal-edit-opt-following-sub"), Scope::Following, cx))
            .child(opt("sc-all", tr!("cal-edit-opt-all"), tr!("cal-edit-opt-all-sub"), Scope::All, cx));
        let dlg = Dialog::new(SharedString::from(title))
            .subtitle(if rule_changed { tr!("cal-edit-rule-changed") } else { tr!("cal-edit-repeats") })
            .icon(IconName::RefreshCw, delete)
            .width(px(340.))
            .layer(true)
            .beside()
            .leaving(!self.edit.scope_presence.is_open())
            .epoch(self.edit.scope_presence.epoch())
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.cancel_scope(cx)))
            .child(list)
            .action(Button::new("sc-cancel", tr!("common-cancel")).outline().on_click(cx.listener(|this, _, _, cx| this.cancel_scope(cx))));
        Some(div().absolute().top_0().left_0().size_full().child(dlg).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cal_edit_retime_keeps_the_kind_of_time() {
        let d = ItemData::new("Viaje", When::Date(100), Some(When::Date(103)));
        let r = retime(&d, Wall::new(110, 0), Wall::new(112, 0), true);
        assert_eq!((r.start, r.end), (When::Date(110), Some(When::Date(112))));
        let t = ItemData::new("Cita", When::Floating(Wall::new(100, 600)), Some(When::Floating(Wall::new(100, 660))));
        let r = retime(&t, Wall::new(101, 630), Wall::new(101, 720), false);
        assert_eq!((r.start, r.end), (When::Floating(Wall::new(101, 630)), Some(When::Floating(Wall::new(101, 720)))));
        // No end stays open when moving, and gets one when stretching.
        let open = ItemData::new("Aviso", When::Floating(Wall::new(100, 600)), None);
        assert_eq!(retime(&open, Wall::new(100, 700), Wall::new(100, 760), true).end, None);
        assert_eq!(retime(&open, Wall::new(100, 600), Wall::new(100, 700), false).end, Some(When::Floating(Wall::new(100, 700))));
        // An instant keeps being an instant.
        let i = ItemData::new("Vuelo", When::Instant(utc_day_ms(100, 10)), Some(When::Instant(utc_day_ms(100, 12))));
        let r = retime(&i, Wall::new(101, 600), Wall::new(101, 720), false);
        assert!(matches!(r.start, When::Instant(_)) && matches!(r.end, Some(When::Instant(_))));
    }

    fn utc_day_ms(day: i64, hour: i64) -> i64 {
        (day * 24 + hour) * 3_600_000
    }

    #[test]
    fn cal_edit_occurrence_data_keeps_the_kind_of_time() {
        let mut m = ItemData::new("Clase", When::Floating(Wall::new(100, 600)), Some(When::Floating(Wall::new(100, 660))));
        m.rrule = Some("FREQ=WEEKLY".into());
        let d = occurrence_data(&m, Wall::new(107, 600), Wall::new(107, 660));
        assert_eq!(d.start, When::Floating(Wall::new(107, 600)));
        assert_eq!(d.end, Some(When::Floating(Wall::new(107, 660))));
        assert_eq!(d.rrule, m.rrule);
        let a = ItemData::new("Viaje", When::Date(100), Some(When::Date(102)));
        let d = occurrence_data(&a, Wall::new(107, 0), Wall::new(109, 0));
        assert_eq!((d.start, d.end), (When::Date(107), Some(When::Date(109))));
    }
}

/// The service an account calendar is on, as the event sheet says it.
fn service_of(provider: &str) -> &'static str {
    match provider {
        "microsoft" => "Outlook",
        "icloud" => "iCloud",
        "google" => "Google Calendar",
        _ => "CalDAV",
    }
}
