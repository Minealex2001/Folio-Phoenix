//! The state of sync in the status bar and its popover. Nothing shows while signed out or while the open
//! notebook is not synced.

use std::cell::Cell;
use std::rc::Rc;
use web_time::Duration;

use folio_cloud_proto::Uuid;
use folio_i18n::tr;
use folio_sync::{AccountError, SyncProblem, SyncState, SyncStatus};
use folio_ui::motion::{Edge, Presence, leave, pop_in, replay_id};
use folio_ui::navigation::StatusItem;
use folio_ui::overlays::Popover;
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, Divider};
use folio_ui::{Tokens, tap, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, App, Bounds, Context, Entity, EventEmitter, FocusHandle, FontWeight, Hsla, KeyDownEvent, MouseButton, Pixels, Render, SharedString, Subscription, Task, WeakEntity, Window, canvas, div, px};

use super::conflicts::CloudConflict;
use super::notebooks_dialog::Load;
use super::sync_dialog::{error_text, is_offline, problem_text};
use super::{Cloud, Session};
use crate::app::FolioApp;
use crate::notebooks::NotebookInfo;

/// How the sync of the open notebook goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum OpenState {
    UpToDate,
    /// On its way, with this many changes to send.
    Working(u64),
    Offline,
    /// Two people changed the same thing: someone has to choose.
    Conflicts(usize),
    /// It has its own password in the cloud, and this computer does not have its key.
    NeedsPassword,
    /// The sentence for the person.
    Failed(String),
    /// There is no room left in the cloud: what changes stays on this computer.
    Full,
    /// The server ended this device's session.
    Ended,
    /// Its owner took this person out of it.
    Out,
}

/// `None`: signed out, or the open notebook is not synced.
pub(super) fn open_state(c: &Cloud) -> Option<OpenState> {
    let o = c.open_notebook()?;
    let id = o.cloud?;
    match c.session() {
        Session::In(_) => {}
        Session::Ended { .. } => return Some(OpenState::Ended),
        Session::None | Session::Opening { .. } => return None,
    }
    if let Some(e) = &o.problem {
        return Some(match e.downcast_ref::<AccountError>() {
            Some(AccountError::NeedsNotebookPassword) => OpenState::NeedsPassword,
            _ if is_offline(e) => OpenState::Offline,
            _ => OpenState::Failed(error_text(e)),
        });
    }
    let s = c.status();
    if matches!(s.state, SyncState::Offline { .. }) {
        return Some(OpenState::Offline);
    }
    Some(notebook_state(s, id).unwrap_or(OpenState::Working(0)))
}

/// How a notebook the engine has is. `None`: it does not have it.
fn notebook_state(s: &SyncStatus, id: Uuid) -> Option<OpenState> {
    let n = s.notebooks.get(&id)?;
    let full = |p: Option<&SyncProblem>| matches!(p, Some(SyncProblem::NoSpace { .. }));
    Some(if n.problem == Some(SyncProblem::Removed) {
        OpenState::Out
    } else if n.error.is_some() && full(n.problem.as_ref()) {
        OpenState::Full
    } else if n.problem == Some(SyncProblem::OpensAnotherWay) {
        OpenState::Working(0)
    } else if n.error.is_some() {
        OpenState::Failed(problem_text(n.problem.as_ref()))
    } else if n.conflicts > 0 {
        OpenState::Conflicts(n.conflicts as usize)
    } else if n.pending_changes > 0 || !n.caught_up {
        OpenState::Working(n.pending_changes as u64)
    } else if let SyncState::Error { problem, .. } = &s.state
        // (what fails in another notebook is not this one's)
        && s.notebooks.values().all(|n| n.error.is_none())
    {
        OpenState::Failed(problem_text(Some(problem)))
    } else {
        OpenState::UpToDate
    })
}

/// The open notebook was deleted from the account on another computer, or this person is out of it.
pub(super) fn open_is_gone(c: &Cloud) -> bool {
    match open_state(c) {
        Some(OpenState::Out) => true,
        Some(OpenState::Failed(t)) => t == problem_text(Some(&SyncProblem::Deleted)),
        _ => false,
    }
}

impl OpenState {
    fn icon(&self) -> IconName {
        match self {
            OpenState::UpToDate => IconName::CloudCheck,
            OpenState::Working(_) => IconName::RefreshCw,
            OpenState::Offline | OpenState::Full | OpenState::Out => IconName::CloudOff,
            OpenState::Conflicts(_) => IconName::TriangleAlert,
            OpenState::NeedsPassword => IconName::Lock,
            OpenState::Failed(_) | OpenState::Ended => IconName::CircleAlert,
        }
    }

    fn color(&self, t: &Tokens) -> Option<Hsla> {
        match self {
            OpenState::Conflicts(_) | OpenState::NeedsPassword | OpenState::Out => Some(t.warning),
            OpenState::Failed(_) | OpenState::Full | OpenState::Ended => Some(t.danger),
            _ => None,
        }
    }

    /// In the status bar.
    fn short(&self) -> String {
        match self {
            OpenState::UpToDate => tr!("cloud-set-st-synced"),
            OpenState::Working(_) => tr!("cloud-set-st-working"),
            OpenState::Offline => tr!("cloud-set-st-offline"),
            OpenState::Conflicts(n) => tr!("cloud-set-st-conflicts", count = *n as i64),
            OpenState::NeedsPassword => tr!("cloud-set-st-password"),
            OpenState::Failed(_) => tr!("cloud-set-st-error"),
            OpenState::Full => tr!("cloud-set-st-full"),
            OpenState::Ended => tr!("cloud-set-st-ended"),
            OpenState::Out => tr!("cloud-share-out"),
        }
    }

    /// At the head of the popover.
    fn title(&self) -> String {
        match self {
            OpenState::UpToDate => tr!("cloud-set-pop-synced"),
            OpenState::Failed(_) => tr!("cloud-set-err-sync"),
            OpenState::Conflicts(_) => tr!("cloud-set-pop-conflicts"),
            _ => self.short(),
        }
    }

    /// Of one notebook, and under «Sincronizar esta libreta».
    pub(super) fn line(&self) -> String {
        match self {
            OpenState::UpToDate => tr!("cloud-set-nb-synced"),
            OpenState::Working(n) if *n > 0 => tr!("cloud-set-nb-uploading", count = *n as i64),
            OpenState::Failed(e) => e.clone(),
            OpenState::Full => tr!("cloud-set-nb-full"),
            _ => self.short(),
        }
    }
}

/// The way up of what is waiting: how much there was at most, and since when.
#[derive(Clone, Copy, Debug, Default)]
pub struct Climb {
    run: Option<(web_time::Instant, usize)>,
    left: usize,
}

impl Climb {
    /// Few changes are up before anybody looks.
    const WORTH: usize = 20;
    const SETTLED: web_time::Duration = web_time::Duration::from_secs(5);

    pub fn now(&mut self, left: usize, at: web_time::Instant) {
        self.run = match self.run {
            _ if left == 0 => None,
            Some((since, most)) if left <= most => Some((since, most)),
            // more came: what is done of it starts here
            _ => Some((at, left)),
        };
        self.left = left;
    }

    /// How much is done (0 to 1) and, once it can be told, the seconds left.
    pub fn seen(&self, at: web_time::Instant) -> Option<(f32, Option<u64>)> {
        let (since, most) = self.run.filter(|(_, most)| *most >= Self::WORTH)?;
        let done = most - self.left;
        let took = at.saturating_duration_since(since);
        let secs = (done > 0 && took >= Self::SETTLED).then(|| (took.as_secs_f64() * self.left as f64 / done as f64).ceil() as u64);
        Some((done as f32 / most as f32, secs))
    }
}

fn time_left(secs: u64) -> String {
    if secs < 60 { tr!("cloud-set-left-little") } else { tr!("cloud-set-left-minutes", count = secs.div_ceil(60) as i64) }
}

#[derive(Default)]
pub struct StatusUi {
    pop: Option<(Entity<StatusPopover>, Subscription)>,
    /// Where the item was drawn: the popover opens over it.
    at: Rc<Cell<Bounds<Pixels>>>,
}

impl StatusUi {
    pub(super) fn element(&self) -> Option<AnyElement> {
        self.pop.as_ref().map(|(v, _)| v.clone().into_any_element())
    }

    pub(super) fn drop_now(&mut self) {
        self.pop = None;
    }
}

impl FolioApp {
    /// What Home says of Folio Cloud.
    pub(crate) fn cloud_shelf(&self, cx: &App) -> crate::home::more::CloudShelf {
        let c = self.cloud.read(cx);
        let state = open_state(c);
        let size = super::sync_dialog::space_label;
        crate::home::more::CloudShelf {
            email: c.email(),
            conflicts: self.cloud_conflicts(cx).into_iter().map(|c| (c.id, c.title.to_string())).collect(),
            space: c.info.as_ref().map(|i| if i.quota_bytes > 0 { tr!("cloud-set-space-of", used = size(i.used_bytes).as_str(), total = size(i.quota_bytes).as_str()) } else { size(i.used_bytes) }),
            state: state.map(|s| (s.icon(), s.short())),
        }
    }

    /// The open notebook is in Folio Cloud too: the status bar says how that goes instead of «Guardado».
    pub(crate) fn open_is_synced(&self, cx: &App) -> bool {
        open_state(self.cloud.read(cx)).is_some()
    }

    /// What the status bar says of Folio Cloud, in place of «Guardado».
    pub(crate) fn cloud_status_item(&self, t: &Tokens, cx: &Context<Self>) -> Option<AnyElement> {
        let Some(s) = open_state(self.cloud.read(cx)) else {
            // In a browser, what is not in an account goes away with the browser's data: it is always said.
            let alone = cfg!(target_arch = "wasm32") && self.db.is_some();
            return alone.then(|| StatusItem::new(tr!("cloud-set-st-browser")).icon(IconName::TriangleAlert).color(t.warning).on_click(cx.listener(|this, _, _, cx| this.open_cloud_settings(cx))).into_any_element());
        };
        // What is not written here yet is not in the cloud either.
        let s = if s == OpenState::UpToDate && self.save_state != crate::writer::SaveState::Saved { OpenState::Working(0) } else { s };
        let cell = self.cloud_ui.notebooks.status.at.clone();
        let mut item = StatusItem::new(s.short()).icon(s.icon()).spin(matches!(s, OpenState::Working(_))).on_click(cx.listener(|this, _, _, cx| this.toggle_cloud_status(cx)));
        if let Some(c) = s.color(t) {
            item = item.color(c);
        }
        let ruler = canvas(move |b, _, _| cell.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full();
        let away = self.cloud.read(cx).is_away().then(|| StatusItem::new(tr!("cloud-set-st-away")).icon(IconName::EyeOff));
        Some(div().flex().flex_none().gap(t.space_4).child(div().relative().flex_none().child(ruler).child(item)).children(away).into_any_element())
    }

    fn toggle_cloud_status(&mut self, cx: &mut Context<Self>) {
        if let Some((v, _)) = &self.cloud_ui.notebooks.status.pop {
            v.update(cx, |v, cx| v.toggle(cx));
            return;
        }
        let (app, cloud, left) = (cx.weak_entity(), self.cloud.clone(), self.cloud_ui.notebooks.status.at.get().left());
        let v = cx.new(|cx| StatusPopover::new(app, cloud, left, cx));
        let sub = cx.subscribe(&v, |this, _, _: &PopoverEnd, cx| {
            this.cloud_ui.notebooks.status.pop = None;
            cx.notify();
        });
        self.cloud_ui.notebooks.status.pop = Some((v, sub));
        cx.notify();
    }

    /// Ajustes on Folio Cloud.
    pub(crate) fn open_cloud_settings(&mut self, cx: &mut Context<Self>) {
        self.open_settings(cx);
        if let Some(v) = self.sec.settings.clone() {
            v.update(cx, |v, cx| v.open_cloud(cx));
        }
    }

    /// Ajustes on «Ajustes» (those shared).
    pub(crate) fn open_cloud_prefs(&mut self, cx: &mut Context<Self>) {
        self.open_cloud_settings(cx);
        if let Some(v) = self.sec.settings.clone() {
            v.update(cx, |v, cx| v.open_prefs(cx));
        }
    }

    /// Ajustes on «Equipo».
    pub(crate) fn open_team_settings(&mut self, cx: &mut Context<Self>) {
        self.open_cloud_settings(cx);
        if let Some(v) = self.sec.settings.clone() {
            v.update(cx, |v, cx| v.open_team(cx));
        }
    }
}

struct PopoverEnd;

struct StatusPopover {
    app: WeakEntity<FolioApp>,
    cloud: Entity<Cloud>,
    left: Pixels,
    presence: Presence,
    focus: FocusHandle,
    focus_request: bool,
    /// What had the keyboard: it gets it back.
    before: Option<FocusHandle>,
    others: Load<Vec<(Uuid, NotebookInfo)>>,
    _load: Option<Task<()>>,
    task: Option<Task<()>>,
    _sub: Subscription,
}

impl EventEmitter<PopoverEnd> for StatusPopover {}

impl StatusPopover {
    fn new(app: WeakEntity<FolioApp>, cloud: Entity<Cloud>, left: Pixels, cx: &mut Context<Self>) -> Self {
        let copies = cloud.update(cx, |c, cx| c.local_copies(cx));
        let load = cx.spawn(async move |this, cx| {
            let l = copies.await;
            this.update(cx, |this, cx| {
                this.others = Load::Ready(l);
                cx.notify();
            })
            .ok();
        });
        let sub = cx.observe(&cloud, |this: &mut Self, cloud, cx| {
            if open_state(cloud.read(cx)).is_none() {
                this.close(cx);
            }
            cx.notify();
        });
        let mut presence = Presence::new(false);
        let hold = tokens(cx).motion_base;
        presence.set(true, hold, cx);
        Self { app, cloud, left, presence, focus: cx.focus_handle(), focus_request: true, before: None, others: Load::Waiting, _load: Some(load), task: None, _sub: sub }
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.presence.is_open() {
            return self.close(cx);
        }
        self.task = None;
        self.focus_request = true;
        let hold = tokens(cx).motion_base;
        self.presence.set(true, hold, cx);
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if !self.presence.is_open() {
            return;
        }
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(PopoverEnd)).ok();
        }));
        cx.notify();
    }

    /// Close and ask something of the app.
    fn then(&mut self, f: impl FnOnce(&mut FolioApp, &mut Context<FolioApp>) + 'static, cx: &mut Context<Self>) {
        self.close(cx);
        let app = self.app.clone();
        cx.defer(move |cx| {
            app.update(cx, f).ok();
        });
    }

    fn notebook_row(&self, name: SharedString, state: String, color: Option<Hsla>, t: &Tokens) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .child(Icon::new(IconName::BookOpen).size(t.icon_sm).color(t.text_faint))
            .child(div().flex_1().min_w_0().truncate().text_color(t.text).child(name))
            .child(div().flex_none().text_color(color.unwrap_or(t.text_muted)).child(state))
            .into_any_element()
    }

    /// A conflict: pressing it goes to its card.
    fn conflict_row(&self, c: CloudConflict, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let id = c.id;
        tap(("cst-conflict", id as usize))
            .flex_none()
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_2)
            .py(t.space_1)
            .rounded(t.radius_sm)
            .cursor_pointer()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_color(t.text).child(c.title))
                    .child(div().truncate().text_size(t.text_caption).text_color(t.text_faint).child(c.detail)),
            )
            .child(Icon::new(IconName::ChevronRight).size(t.icon_sm).color(t.text_faint))
            .on_click(cx.listener(move |this, _, _, cx| this.then(move |a, cx| a.cloud_open_conflict(id, cx), cx)))
            .into_any_element()
    }

    fn body(&self, s: &OpenState, t: &Tokens, cx: &mut Context<Self>) -> Popover {
        let id = self.cloud.read(cx).open_notebook().and_then(|o| o.cloud);
        let (name, conflicts) = self.app.read_with(cx, |a, cx| (a.notebook_name.clone(), a.cloud_conflicts(cx))).unwrap_or_default();
        let color = s.color(t);
        let mut p = Popover::new().width(px(300.)).child(
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .child(Icon::new(s.icon()).size(t.icon_md).color(color.unwrap_or(t.accent_text)).spin(matches!(s, OpenState::Working(_))))
                .child(div().flex_1().min_w_0().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(s.title())),
        );
        if matches!(s, OpenState::Working(_))
            && let Some((done, left)) = self.cloud.read(cx).climb.seen(web_time::Instant::now())
        {
            p = p.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_1)
                    .child(folio_ui::primitives::ProgressBar::new(done).animated("cst-climb"))
                    .children(left.map(|s| div().text_size(t.text_xs).text_color(t.text_muted).child(time_left(s)))),
            );
        }
        let open_line = match s {
            // Said in full under the title: the row stays short.
            OpenState::Failed(e) => {
                p = p.child(div().text_color(t.danger_text).child(e.clone()));
                tr!("common-error")
            }
            OpenState::Full => {
                p = p.child(div().text_color(t.danger_text).child(tr!("cloud-set-full-stay")));
                tr!("cloud-set-nb-not-up")
            }
            OpenState::Out => {
                p = p.child(div().text_color(t.text_muted).child(tr!("cloud-share-out-sub")));
                s.line()
            }
            s => s.line(),
        };
        let mut rows = div().id("cst-rows").flex().flex_col().gap(t.space_2).max_h(px(180.)).overflow_y_scroll();
        rows = rows.child(div().flex_none().child(self.notebook_row(name, open_line, color, t)));
        for (i, n) in self.others.ready().into_iter().flatten().filter(|(i, _)| Some(*i) != id) {
            let st = notebook_state(self.cloud.read(cx).status(), *i).map(|o| if matches!(s, OpenState::Offline) { OpenState::Offline } else { o });
            // Said short here: opening it says why.
            let line = match &st {
                Some(OpenState::Failed(_)) => tr!("common-error"),
                Some(OpenState::Full) => tr!("cloud-set-nb-not-up"),
                Some(o) => o.line(),
                None if !super::others::readable(&n.db) => self.cloud.read(cx).locked_line(&n.db),
                None => tr!("cloud-set-nb-on-open"),
            };
            rows = rows.child(div().flex_none().child(self.notebook_row(n.name.clone().into(), line, st.and_then(|o| o.color(t)), t)));
        }
        p = p.child(rows);
        if let Some(l) = self.cloud.read(cx).password_line() {
            p = p.child(div().flex().items_start().gap(t.space_1_5).text_size(t.text_xs).text_color(t.text_faint).child(div().flex_none().pt(t.space_0_5).child(Icon::new(IconName::KeyRound).size(t.icon_xs).color(t.text_faint))).child(div().flex_1().min_w_0().child(l)));
        }
        if !conflicts.is_empty() {
            p = p
                .child(Divider::horizontal())
                .child(div().text_size(t.text_caption).text_color(t.text_faint).child(tr!("cloud-set-pop-conflict-list").to_uppercase()))
                .child(div().id("cst-conflicts").mx(-t.space_2).flex().flex_col().max_h(px(180.)).overflow_y_scroll().children(conflicts.into_iter().map(|c| self.conflict_row(c, t, cx))));
        }
        let main = match s {
            OpenState::NeedsPassword => Button::new("cst-pw", tr!("cloud-set-open-go")).icon(IconName::Lock).on_click(cx.listener(|this, _, _, cx| this.then(|a, cx| a.cloud_unlock_open(cx), cx))),
            OpenState::Out => Button::new("cst-out", tr!("cloud-set-unlink-go")).on_click(cx.listener(|this, _, _, cx| this.then(|a, cx| a.cloud_sync_toggle(false, cx), cx))),
            OpenState::Ended => {
                Button::new("cst-in", tr!("cloud-set-sign-in")).on_click(cx.listener(|this, _, _, cx| this.then(|a, cx| a.open_cloud_account(super::ui::AccountFlow::SignIn, cx), cx)))
            }
            s => Button::new("cst-now", if matches!(s, OpenState::Failed(_) | OpenState::Offline) { tr!("common-retry") } else { tr!("cloud-set-pop-now") })
                .icon(IconName::RefreshCw)
                .on_click(cx.listener(|this, _, _, cx| this.cloud.update(cx, |c, cx| c.sync_now(cx)))),
        };
        p.child(Divider::horizontal()).child(
            div().flex().items_center().justify_between().child(main.sm()).child(
                Button::new("cst-set", tr!("common-settings")).sm().ghost().on_click(cx.listener(|this, _, _, cx| this.then(|a, cx| a.open_cloud_settings(cx), cx))),
            ),
        )
    }
}

impl Render for StatusPopover {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        let t = tokens(cx).clone();
        let Some(s) = open_state(self.cloud.read(cx)) else { return div().into_any_element() };
        if std::mem::take(&mut self.focus_request) {
            self.before = window.focused(cx);
            window.focus(&self.focus, cx);
        }
        let open = self.presence.is_open();
        if !open
            && self.focus.is_focused(window)
            && let Some(f) = self.before.take()
        {
            window.focus(&f, cx);
        }
        let card = div()
            .occlude()
            .track_focus(&self.focus)
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.close(cx);
                }
            }))
            .child(self.body(&s, &t, cx));
        let card = if open {
            pop_in(card, replay_id("cst-in", self.presence.epoch()), &t).into_any_element()
        } else {
            leave(card, replay_id("cst-out", self.presence.epoch()), &t, Edge::Bottom, px(6.)).into_any_element()
        };
        let left = (self.left - px(8.)).max(px(8.));
        let layer = div().absolute().top_0().left_0().size_full().child(div().absolute().left(left).bottom(t.status_bar_height + px(6.)).child(card));
        if !open {
            return layer.into_any_element();
        }
        // A click anywhere else closes it (and only that).
        layer.occlude().on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.close(cx))).on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| this.close(cx))).into_any_element()
    }
}

#[cfg(test)]
mod climb_tests {
    use super::*;

    #[test]
    fn what_is_left_is_told_by_what_went() {
        let t0 = web_time::Instant::now();
        let at = |s| t0 + web_time::Duration::from_secs(s);
        let mut c = Climb::default();
        c.now(3, at(0));
        assert_eq!(c.seen(at(60)), None, "so few are not worth a bar");
        c.now(100, at(10));
        assert_eq!(c.seen(at(11)), Some((0., None)));
        c.now(75, at(20));
        assert_eq!(c.seen(at(20)), Some((0.25, Some(30))));
        c.now(0, at(30));
        assert_eq!(c.seen(at(30)), None);
    }
}
