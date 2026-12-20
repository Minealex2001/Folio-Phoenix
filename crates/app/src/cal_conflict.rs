//! The conflict notice on the calendar screen (mockup `integraciones`, frame 7): a change made here
//! to an account's event that the server refused because someone changed the event there first.
//! The server's version stays (owner's rule) and Folio says so: «Ver mi versión» compares both,
//! «Recuperarla» applies the change again on top of the server's current version, the cross
//! forgets it.
//!
//! A child module of `calendar_view` (it reads the screen's state directly).

use folio_i18n::tr;
use folio_core::calendar::{ItemData, WriteOp};
use folio_ui::motion::{Edge, Presence, present};
use folio_ui::prelude::*;
use folio_ui::{Tokens, tokens};
use gpui::prelude::FluentBuilder as _;
use gpui::{AnyElement, AppContext as _, Context, FontWeight, InteractiveElement, ParentElement, SharedString, Styled, div, px};

use super::{CalEvent, CalendarScreen};
use crate::cal_data;
use crate::cal_model::{day_title, hm};

/// A change the server refused (one row of `cal_conflicts`), as the notice shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    pub seq: i64,
    pub source_id: String,
    /// The calendar's name and, after it, the account's («Trabajo · iCloud»).
    pub where_: String,
    /// The service the other version is on («iCloud», the server's name).
    pub service: String,
    /// What the user had made (`None`: they had deleted it).
    pub mine: Option<ItemData>,
    /// What the server has now (`None`: it was deleted there).
    pub server: Option<ItemData>,
}

impl Conflict {
    pub fn title(&self) -> String {
        self.mine.as_ref().or(self.server.as_ref()).map(|d| d.title.clone()).unwrap_or_else(|| tr!("cal-conflict-event"))
    }
}

/// The service an account is on, in words.
pub fn service_name(provider: &str, display: &str) -> String {
    match provider {
        "icloud" => "iCloud".into(),
        "microsoft" => "Outlook".into(),
        "google" => "Google Calendar".into(),
        _ => {
            // A CalDAV account is known by its server.
            let host = display.rsplit('@').next().unwrap_or(display);
            if host.is_empty() || host == display { tr!("cal-conflict-server") } else { host.to_string() }
        }
    }
}

/// «de iCloud», «del servidor».
pub fn of_service(service: &str) -> String {
    let generic = [folio_i18n::Lang::Es, folio_i18n::Lang::En].iter().any(|l| folio_i18n::tr_in(*l, "cal-conflict-server", None) == service);
    if generic { tr!("cal-conflict-of-server") } else { tr!("cal-conflict-of", service = service) }
}

/// The conflicts of the notebook, oldest first (read on the background executor).
pub fn load(store: &folio_store::Store) -> anyhow::Result<Vec<Conflict>> {
    let mut out = Vec::new();
    let sources = store.cal_sources()?;
    let accounts = store.cal_accounts()?;
    for e in store.cal_conflicts(None)? {
        let src = sources.iter().find(|s| s.id == e.source_id);
        let link = store.cal_source_link(&e.source_id)?;
        let acct = link.as_ref().and_then(|l| accounts.iter().find(|a| a.account.id == l.account_id));
        let service = acct.map(|a| service_name(&a.account.provider, &a.account.display)).unwrap_or_else(|| tr!("cal-conflict-server"));
        let where_ = match (src, acct) {
            (Some(s), Some(a)) => format!("{} · {}", s.name, a.account.display),
            (Some(s), None) => s.name.clone(),
            _ => String::new(),
        };
        let server = store.cal_source_item(&e.source_id, &e.external_id)?.map(|(it, _)| it.data);
        let mine = match &e.op {
            WriteOp::Create { data, .. } | WriteOp::Update { data, .. } => Some(data.clone()),
            WriteOp::Delete { .. } => None,
        };
        out.push(Conflict { seq: e.seq, source_id: e.source_id, where_, service, mine, server });
    }
    Ok(out)
}

/// When an event is, in one line («jueves, 10 de diciembre · 16:00–17:00»).
pub fn when_text(d: &ItemData) -> String {
    let s = d.start.to_wall(&cal_data::offset_at);
    if d.start.is_date() {
        return day_title(s.day);
    }
    let e = d.end.map(|e| e.to_wall(&cal_data::offset_at));
    match e {
        Some(e) if e.day == s.day => format!("{} · {}–{}", day_title(s.day), hm(s.min), hm(e.min)),
        Some(e) => format!("{} {} – {} {}", day_title(s.day), hm(s.min), day_title(e.day), hm(e.min)),
        None => format!("{} · {}", day_title(s.day), hm(s.min)),
    }
}

/// One side of the comparison: what is different is what the user needs to see.
pub fn version_text(d: Option<&ItemData>, other: Option<&ItemData>) -> String {
    match (d, other) {
        (None, _) => tr!("cal-conflict-deleted"),
        (Some(d), Some(o)) if d.title != o.title => tr!("cal-conflict-title-when", title = d.title.as_str(), when = when_text(d)),
        (Some(d), _) => {
            let mut s = when_text(d);
            if !d.location.is_empty() {
                s.push_str(&format!(" · {}", d.location));
            }
            s
        }
    }
}

/// The notice's state on the screen.
pub(super) struct ConflictUi {
    pub list: Vec<Conflict>,
    pub presence: Presence,
    pub compare: bool,
    /// The conflict being answered (its buttons wait for the write).
    pub busy: Option<i64>,
    /// The last one shown, kept on screen while the notice leaves.
    pub last_shown: Option<Conflict>,
}

impl Default for ConflictUi {
    fn default() -> Self {
        Self { list: Vec::new(), presence: Presence::new(false), compare: false, busy: None, last_shown: None }
    }
}

impl CalendarScreen {
    /// New list after a reload: shows or hides the notice.
    pub(super) fn set_conflicts(&mut self, list: Vec<Conflict>, cx: &mut Context<Self>) {
        let first_changed = self.conflicts.list.first().map(|c| c.seq) != list.first().map(|c| c.seq);
        if first_changed {
            self.conflicts.compare = false;
        }
        if let Some(c) = list.first() {
            self.conflicts.last_shown = Some(c.clone());
        }
        self.conflicts.list = list;
        let open = !self.conflicts.list.is_empty();
        if open != self.conflicts.presence.is_open() {
            let hold = tokens(cx).motion_base;
            self.conflicts.presence.set(open, hold, cx);
        }
    }

    fn conflict_answer(&mut self, c: Conflict, recover: bool, cx: &mut Context<Self>) {
        if self.conflicts.busy.is_some() {
            return;
        }
        self.conflicts.busy = Some(c.seq);
        cx.notify();
        let (writer, seq, src) = (self.writer.clone(), c.seq, c.source_id.clone());
        let title = c.title();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    writer
                        .run_job_now("calendar", move |s| if recover { s.cal_conflict_reapply(seq, &crate::ids::uuid_v4()).map(|_| ()) } else { s.cal_conflict_dismiss(seq) })
                        .recv_timeout(std::time::Duration::from_secs(20))
                        .map_err(|_| tr!("cal-conflict-timeout"))?
                })
                .await;
            this.update(cx, |this, cx| {
                this.conflicts.busy = None;
                match res {
                    Ok(()) if recover => {
                        cx.emit(CalEvent::Info(tr!("cal-conflict-reapplied", title = title.as_str(), service = c.service.as_str())));
                        this.sync_now(src, cx);
                    }
                    Ok(()) => cx.emit(CalEvent::Info(tr!("cal-conflict-kept", of = of_service(&c.service)))),
                    Err(e) => cx.emit(CalEvent::Error(tr!("cal-conflict-failed", detail = e.to_string()))),
                }
                this.reload(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn render_conflict(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.conflicts.presence.mounted() {
            return None;
        }
        // While leaving, the last one shown stays on screen.
        let c = self.conflicts.list.first().cloned().or_else(|| self.conflicts.last_shown.clone())?;
        let more = self.conflicts.list.len().saturating_sub(1);
        let busy = self.conflicts.busy.is_some();
        let title = c.title();
        let text = match (&c.mine, &c.server) {
            (None, _) => tr!("cal-conflict-not-deleted", title = title.as_str(), service = c.service.as_str()),
            (Some(_), None) => tr!("cal-conflict-not-saved-deleted", title = title.as_str(), service = c.service.as_str()),
            _ => tr!("cal-conflict-not-saved-changed", title = title.as_str(), service = c.service.as_str()),
        };
        let recover_label = if c.mine.is_some() && c.server.is_none() { tr!("cal-conflict-recreate") } else { tr!("cal-conflict-recover") };
        let (c1, c2, c3) = (c.clone(), c.clone(), c.clone());
        let row = div()
            .flex()
            .items_center()
            .gap(t.space_2_5)
            .px(t.space_3)
            .py(t.space_2)
            .rounded(t.radius_md)
            .bg(t.warning_soft)
            .border_1()
            .border_color(t.warning_border)
            .child(Icon::new(IconName::CircleAlert).size(t.icon_sm).color(t.warning))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_size(t.text_sm).text_color(t.text_strong).child(text))
                    .when(more > 0, |d| d.child(div().text_size(t.text_xs).text_color(t.text_muted).child(tr!("cal-conflict-more", n = more)))),
            )
            .child(
                Button::new("cf-mine", if self.conflicts.compare { tr!("cal-conflict-hide") } else { tr!("cal-conflict-view-mine") }).sm().outline().disabled(busy).on_click(cx.listener(|this, _, _, cx| {
                    this.conflicts.compare = !this.conflicts.compare;
                    cx.notify();
                })),
            )
            .child(Button::new("cf-recover", recover_label).sm().primary().disabled(busy).on_click(cx.listener(move |this, _, _, cx| this.conflict_answer(c1.clone(), true, cx))))
            .child(IconButton::new("cf-dismiss", IconName::X).sm().tooltip(tr!("cal-conflict-keep-tip", of = of_service(&c.service))).disabled(busy).on_click(cx.listener(move |this, _, _, cx| this.conflict_answer(c2.clone(), false, cx))));
        let compare = self.conflicts.compare.then(|| {
            let side = |label: String, value: String, strong: bool| {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .px(t.space_3)
                    .py(t.space_2)
                    .rounded(t.radius_md)
                    .border_1()
                    .border_color(if strong { t.accent } else { t.border })
                    .child(div().text_size(t.text_xs).text_color(t.text_faint).child(label))
                    .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(value))
            };
            let card = div()
                .id(SharedString::from(format!("cf-cmp-{}", c3.seq)))
                .flex()
                .flex_col()
                .gap(t.space_2)
                .pt(t.space_2)
                .child(
                    div()
                        .flex()
                        .gap(t.space_2)
                        .child(side(tr!("cal-conflict-yours"), version_text(c3.mine.as_ref(), c3.server.as_ref()), false))
                        .child(side(tr!("cal-conflict-now-on", service = c3.service.as_str()), version_text(c3.server.as_ref(), c3.mine.as_ref()), true)),
                )
                .child(div().text_size(t.text_xs).text_color(t.text_muted).child(format!(
                    "{}{}",
                    tr!("cal-conflict-wins", of = of_service(&c3.service)),
                    if c3.where_.is_empty() { String::new() } else { format!(" {}", tr!("cal-conflict-calendar-note", name = c3.where_.as_str())) }
                )));
            folio_ui::motion::slide_in(card, folio_ui::motion::replay_id("cf-cmp", c3.seq as usize), t, Edge::Top, px(4.), t.motion_base)
        });
        let el = div().id("cal-conflict").flex_none().px(t.space_4).pt(t.space_2).flex().flex_col().child(row).children(compare);
        present(&self.conflicts.presence, el, "cal-conflict", t, Edge::Top, px(6.), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::calendar::{Wall, When};

    #[test]
    fn conflicts_name_the_service_and_show_what_differs() {
        assert_eq!(service_name("icloud", "ana@icloud.com"), "iCloud");
        assert_eq!(service_name("caldav", "ana@cal.example.org"), "cal.example.org");
        assert_eq!(service_name("caldav", "ana"), "el servidor");
        assert_eq!(of_service("el servidor"), "del servidor");
        assert_eq!(of_service("iCloud"), "de iCloud");
        let a = ItemData::new("Revisión", When::Floating(Wall::new(100, 960)), Some(When::Floating(Wall::new(100, 1020))));
        let mut b = a.clone();
        b.start = When::Floating(Wall::new(100, 900));
        b.end = Some(When::Floating(Wall::new(100, 960)));
        assert!(version_text(Some(&a), Some(&b)).ends_with("16:00–17:00"));
        assert!(version_text(Some(&b), Some(&a)).ends_with("15:00–16:00"));
        assert_eq!(version_text(None, Some(&a)), "Eliminado");
        let mut c = a.clone();
        c.title = "Otra".into();
        assert!(version_text(Some(&c), Some(&a)).starts_with("«Otra»"));
    }
}
