//! «Traer tareas de…»: where a board's tasks come from, in the right column (`ask::aside`), and the changes a board
//! asks for (its pill, the two buttons of a card in conflict).

use folio_connect::{Place, State, linked, sync};
use folio_core::Block;
use folio_i18n::tr;
use folio_interop::kanban::{self, Column};
use folio_ui::motion::{Edge, Presence, replay_id, slide_in};
use folio_ui::overlays::{Dialog, DialogButton, DialogButtonKind};
use folio_ui::prelude::*;
use folio_ui::primitives::Switch;
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, EventEmitter, FontWeight, SharedString, Subscription, Window, div, px};

use super::{Conn, Ctx, conns, job};
use crate::app::FolioApp;
use crate::field::{FieldEvent, TextField};

/// More places than these get a search field.
const MANY: usize = 8;
const MOST: usize = 60;

/// How the panel is asked to end.
pub enum LinkPanelEvent {
    /// The board is linked (or not any more): this page changed. `sync`: bring them now, with this connection.
    Saved { page: String, board: String, sync: Option<String> },
    Failed(String),
    /// To Ajustes › Integraciones: there is no connection yet.
    Connect,
    Close,
}

/// The list that is open under its button.
#[derive(Clone, PartialEq)]
enum Open {
    Conn,
    Place,
    Column(String),
}

enum Load<T> {
    Asking,
    Got(T),
    Failed(String),
}

pub struct LinkPanel {
    ctx: Ctx,
    page: String,
    board: String,
    columns: Vec<Column>,
    /// What the board has now.
    old: Option<linked::Link>,
    conns: Vec<Conn>,
    conn: Option<usize>,
    places: Load<Vec<Place>>,
    place: Option<Place>,
    states: Load<Vec<State>>,
    map: Vec<(String, String)>,
    pulls: bool,
    create: bool,
    count: Option<usize>,
    open: Option<Open>,
    open_epoch: usize,
    filter: Entity<TextField>,
    /// Answers to an older question are dropped.
    round: usize,
    saving: bool,
    presence: Presence,
    _sub: Subscription,
}

impl EventEmitter<LinkPanelEvent> for LinkPanel {}

impl LinkPanel {
    pub fn new(ctx: Ctx, page: String, board: String, text: &str, cx: &mut Context<Self>) -> Self {
        let old = linked::link(text);
        let conns = conns();
        let conn = match &old {
            Some(l) => conns.iter().position(|c| c.id == l.conn),
            None => (!conns.is_empty()).then_some(0),
        };
        let filter = cx.new(|cx| TextField::plain("lk-filter", &tr!("connect-panel-search"), cx).icon(IconName::Search).compact());
        let sub = cx.subscribe(&filter, |this: &mut Self, _, ev: &FieldEvent, cx| match ev {
            FieldEvent::Changed => cx.notify(),
            FieldEvent::Escape => this.toggle(None, cx),
            // The only one left.
            FieldEvent::Submit => {
                if let Some(p) = this.shown_places(cx).first().cloned() {
                    this.pick_place(p, cx);
                }
            }
        });
        let mut me = Self {
            ctx,
            page,
            board,
            columns: kanban::parse_config(text).columns,
            place: old.as_ref().map(|l| l.place.clone()),
            map: old.as_ref().map(|l| l.map.clone()).unwrap_or_default(),
            pulls: old.as_ref().is_some_and(|l| l.pulls),
            create: old.as_ref().is_some_and(|l| l.create),
            old,
            conns,
            conn,
            places: Load::Asking,
            states: Load::Asking,
            count: None,
            open: None,
            open_epoch: 0,
            filter,
            round: 0,
            saving: false,
            presence: Presence::new(false),
            _sub: sub,
        };
        let hold = tokens(cx).motion_base;
        me.presence.set(true, hold, cx);
        me.load_places(cx);
        if me.place.is_some() {
            me.load_states(cx);
        }
        me
    }

    pub fn is_open(&self) -> bool {
        self.presence.is_open()
    }

    pub fn busy(&self) -> bool {
        self.saving
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        cx.notify();
    }

    fn who(&self) -> Option<&Conn> {
        self.conns.get(self.conn?)
    }

    /// Ask the service something in the background, with the chosen connection.
    fn ask<T: Send + 'static>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&dyn folio_connect::tracker::Tracker) -> folio_connect::Result<T> + Send + 'static, then: impl FnOnce(&mut Self, Result<T, String>, &mut Context<Self>) + 'static) {
        let Some(conn) = self.who().cloned() else { return };
        let (ctx, round) = (self.ctx.clone(), self.round);
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(async move {
                    let secret = ctx.secret(&conn.id).ok_or_else(|| tr!("connect-no-key", name = conn.service.name()))?;
                    f(&*folio_connect::tracker::of(&conn.login(secret))).map_err(|e| {
                        crate::diag::warn("links: question not answered", &[("service", crate::diag::Value::Word(conn.service.id())), ("error", crate::diag::err(&e))]);
                        e.message()
                    })
                })
                .await;
            this.update(cx, |this, cx| {
                if this.round == round {
                    then(this, r, cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn load_places(&mut self, cx: &mut Context<Self>) {
        self.places = Load::Asking;
        self.ask(cx, |t| t.places(), |this, r, cx| {
            this.places = r.map_or_else(Load::Failed, Load::Got);
            if this.place.is_none()
                && let Load::Got(p) = &this.places
                && let [only] = p.as_slice()
            {
                let only = only.clone();
                this.pick_place(only, cx);
            }
        });
    }

    fn load_states(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.place.clone() else { return };
        self.states = Load::Asking;
        self.count = None;
        self.ask(cx, move |t| t.states(&place.id), |this, r, cx| {
            if let Ok(s) = &r {
                // What it had and still exists stays; the rest, the most likely.
                let guess = linked::guess(&this.columns, s);
                this.map.retain(|(_, x)| s.iter().any(|s| s.id == *x));
                for g in guess {
                    if this.old.is_none() && !this.map.iter().any(|(c, _)| *c == g.0) {
                        this.map.push(g);
                    }
                }
            }
            this.states = r.map_or_else(Load::Failed, Load::Got);
            this.load_count(cx);
        });
    }

    fn load_count(&mut self, cx: &mut Context<Self>) {
        self.count = None;
        if self.old.is_some() {
            return;
        }
        let (Some(link), Load::Got(states)) = (self.link(), &self.states) else { return };
        let states = states.clone();
        self.ask(cx, move |t| sync::count(t, &link, &states), |this, r, _| this.count = r.ok());
    }

    fn link(&self) -> Option<linked::Link> {
        let c = self.who()?;
        let place = self.place.clone()?;
        let same = self.old.as_ref().filter(|o| o.conn == c.id && o.place.id == place.id);
        Some(linked::Link {
            conn: c.id.clone(),
            service: c.service,
            place,
            pulls: self.pulls,
            create: self.create,
            map: self.map.clone(),
            // Pull requests are wanted now: those that are open already have to come too.
            since: same.filter(|o| o.pulls || !self.pulls).and_then(|o| o.since),
            apart: same.map(|o| o.apart.clone()).unwrap_or_default(),
        })
    }

    fn pick_conn(&mut self, i: usize, cx: &mut Context<Self>) {
        self.toggle(None, cx);
        if self.conn == Some(i) {
            return;
        }
        self.round += 1;
        self.conn = Some(i);
        self.place = None;
        self.map.clear();
        self.load_places(cx);
    }

    fn pick_place(&mut self, p: Place, cx: &mut Context<Self>) {
        self.toggle(None, cx);
        if self.place.as_ref() == Some(&p) {
            return;
        }
        self.place = Some(p);
        self.map.clear();
        self.load_states(cx);
    }

    fn pick_state(&mut self, column: &str, state: Option<String>, cx: &mut Context<Self>) {
        self.toggle(None, cx);
        self.map.retain(|(c, _)| c != column);
        if let Some(s) = state {
            self.map.push((column.to_string(), s));
        }
        self.load_count(cx);
    }

    fn toggle(&mut self, open: Option<Open>, cx: &mut Context<Self>) {
        self.open = if self.open == open { None } else { open };
        self.open_epoch += 1;
        self.filter.update(cx, |f, cx| f.clear(cx));
        cx.notify();
    }

    fn shown_places(&self, cx: &gpui::App) -> Vec<Place> {
        let Load::Got(all) = &self.places else { return Vec::new() };
        let q = crate::drive_data::fold(self.filter.read(cx).value().trim());
        all.iter().filter(|p| q.is_empty() || crate::drive_data::fold(&p.name).contains(&q)).take(MOST).cloned().collect()
    }

    /// Write the link in the board (or, `on` false, take it away and forget the service in every card).
    fn save(&mut self, on: bool, cx: &mut Context<Self>) {
        let link = if on { self.link() } else { None };
        if self.saving || on && link.is_none() {
            return;
        }
        self.saving = true;
        cx.notify();
        let (ctx, page, board, old) = (self.ctx.clone(), self.page.clone(), self.board.clone(), self.old.clone());
        let conn = link.as_ref().map(|l| l.conn.clone());
        cx.spawn(async move |this, cx| {
            let (p, b) = (page.clone(), board.clone());
            let r = cx.background_spawn(async move { job(&ctx, "links: board", move |s| write_link(s, &p, &b, old.as_ref(), link)) }).await;
            this.update(cx, |this, cx| {
                this.saving = false;
                match r {
                    Ok(()) => {
                        this.close(cx);
                        cx.emit(LinkPanelEvent::Saved { page, board, sync: conn });
                    }
                    Err(_) => cx.emit(LinkPanelEvent::Failed(tr!("connect-err-here"))),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // -------------------------------------------------------------- drawing

    /// A button that says what is chosen, with its list under it.
    fn choice(&self, t: &Tokens, id: &str, open: Open, text: String, chosen: bool, list: impl FnOnce(&Self, &mut Context<Self>) -> Vec<AnyElement>, search: bool, cx: &mut Context<Self>) -> AnyElement {
        let on = self.open.as_ref() == Some(&open);
        let button = folio_ui::tap(SharedString::from(format!("lk-{id}")))
            .w_full()
            .min_h(t.control_md)
            .px(t.space_2_5)
            .flex()
            .items_center()
            .gap(t.space_2)
            .rounded(t.radius_md)
            .border_1()
            .border_color(if on { t.accent_border } else { t.border })
            .bg(t.surface)
            .text_size(t.text_sm)
            .text_color(if chosen { t.text_strong } else { t.text_muted })
            .cursor_pointer()
            .hover(|s| s.border_color(t.border_strong))
            .child(div().flex_1().min_w_0().truncate().child(text))
            .child(Icon::new(IconName::ChevronDown).size(t.icon_xs).color(t.text_faint).rotate(if on { 0.5 } else { 0. }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.toggle(Some(open.clone()), cx);
                if this.open.is_some() && search {
                    let f = this.filter.clone();
                    f.update(cx, |f, cx| f.focus(window, cx));
                }
            }));
        let mut col = div().w_full().flex().flex_col().gap(t.space_1).child(button);
        if on {
            let rows = list(self, cx);
            let body = div()
                .w_full()
                .p(t.space_1)
                .flex()
                .flex_col()
                .rounded(t.radius_md)
                .border_1()
                .border_color(t.border)
                .bg(t.surface_raised)
                .children(search.then(|| div().flex_none().pb(t.space_1).child(self.filter.clone())))
                .child(
                    div().id(SharedString::from(format!("lk-list-{id}"))).max_h(px(220.)).overflow_y_scroll().flex().flex_col().child(div().flex_none().flex().flex_col().children(rows)),
                );
            col = col.child(slide_in(body, replay_id(format!("lk-open-{id}"), self.open_epoch), t, Edge::Top, px(6.), t.motion_base));
        }
        col.into_any_element()
    }

    fn row(&self, t: &Tokens, id: SharedString, text: String, on: bool, cx: &mut Context<Self>, act: impl Fn(&mut Self, &mut Context<Self>) + 'static) -> AnyElement {
        let hover = t.surface_raised_hover;
        folio_ui::tap(id)
            .min_h(t.tree_row)
            .px(t.space_2)
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_2)
            .rounded(t.radius_sm)
            .text_size(t.text_sm)
            .text_color(t.text)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(div().flex_1().min_w_0().truncate().child(text))
            .children(on.then(|| Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)))
            .on_click(cx.listener(move |this, _, _, cx| act(this, cx)))
            .into_any_element()
    }

    fn state_name(&self, column: &str) -> Option<String> {
        let id = &self.map.iter().find(|(c, _)| c == column)?.1;
        let Load::Got(all) = &self.states else { return None };
        all.iter().find(|s| s.id == *id).map(state_text)
    }

    fn waiting(t: &Tokens, text: String) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .py(t.space_2)
            .text_size(t.text_sm)
            .text_color(t.text_muted)
            .child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.text_muted).spin(true))
            .child(text)
            .into_any_element()
    }

    fn problem(t: &Tokens, id: &'static str, why: &str, cx: &mut Context<Self>, again: fn(&mut Self, &mut Context<Self>)) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_2_5)
            .py(t.space_2)
            .rounded(t.radius_md)
            .bg(t.danger_soft)
            .text_size(t.text_sm)
            .text_color(t.danger_text)
            .child(div().flex_1().min_w_0().child(why.to_string()))
            .child(Button::new(id, tr!("connect-retry")).outline().sm().on_click(cx.listener(move |this, _, _, cx| again(this, cx))))
            .into_any_element()
    }
}

/// «Etiqueta «doing»» for a label, or the state's own name.
fn state_text(s: &State) -> String {
    if s.id.starts_with("label:") { tr!("connect-state-label", name = s.name.as_str()) } else { s.name.clone() }
}

fn write_link(s: &mut folio_store::Store, page: &str, board: &str, old: Option<&linked::Link>, link: Option<linked::Link>) -> anyhow::Result<()> {
    let mut blocks = s.load_blocks(page)?;
    // Another place, or none: the cards of the old one stay, as tasks of this page only.
    let gone = old.filter(|o| link.as_ref().is_none_or(|l| l.conn != o.conn || l.place.id != o.place.id));
    for (id, base, text) in gone.map(|o| sync::forget(&blocks, o)).unwrap_or_default() {
        s.edit_block_text(page, &id, &base, &text)?;
        if let Some(b) = blocks.iter_mut().find(|b| b.id == id) {
            b.text = text;
        }
    }
    let Some(b) = blocks.iter().find(|b: &&Block| b.id == board) else { anyhow::bail!("the board is gone") };
    let base = b.text.clone();
    let link = link.map(|mut l| {
        if l.create && (gone.is_some() || old.is_none_or(|o| !o.create)) {
            sync::set_apart(&mut l, &blocks);
        }
        l
    });
    if let Some(text) = linked::with_link(&base, link.as_ref()).filter(|t| *t != base) {
        s.edit_block_text(page, board, &base, &text)?;
    }
    Ok(())
}

impl gpui::Render for LinkPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        let t = tokens(cx).clone();
        let label = |s: String| div().pb(t.space_1).text_size(t.text_xs).text_color(t.text_muted).child(s);
        let mut d = Dialog::new(match self.who() {
            Some(c) => tr!("connect-panel-title", name = c.service.name()),
            None => tr!("connect-panel-title-none"),
        })
        .width(px(400.))
        .leaving(!self.presence.is_open())
        .epoch(self.presence.epoch())
        .on_backdrop_click(cx.listener(|this, _, _, cx| {
            this.close(cx);
            cx.emit(LinkPanelEvent::Close);
        }));

        if self.conns.is_empty() || self.old.is_some() && self.conn.is_none() {
            // Nothing to ask with: either there is no connection yet, or it is another person's.
            let text = if self.old.is_some() { tr!("connect-panel-not-yours") } else { tr!("connect-panel-connect-first") };
            d = d.child(div().text_size(t.text_sm).text_color(t.text_muted).child(text));
            if self.old.is_none() {
                d = d.action(DialogButton::new(tr!("connect-panel-connect")).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| {
                    this.close(cx);
                    cx.emit(LinkPanelEvent::Connect);
                })));
            }
            return div().absolute().top_0().left_0().size_full().child(crate::ask::aside(d, true, &t)).into_any_element();
        }

        let mut body = div().w_full().flex().flex_col().gap(t.space_3_5);
        if self.conns.len() > 1 {
            let text = self.who().map(conn_text).unwrap_or_default();
            let list = |this: &Self, cx: &mut Context<Self>| {
                this.conns.iter().enumerate().map(|(i, c)| this.row(&t, format!("lk-c-{i}").into(), conn_text(c), this.conn == Some(i), cx, move |this, cx| this.pick_conn(i, cx))).collect()
            };
            body = body.child(div().child(label(tr!("connect-panel-conn"))).child(self.choice(&t, "conn", Open::Conn, text, true, list, false, cx)));
        }
        let place_word = match self.who().map(|c| c.service) {
            Some(folio_connect::Service::GitHub) => tr!("connect-panel-repo"),
            Some(folio_connect::Service::Trello) => tr!("connect-panel-board"),
            _ => tr!("connect-panel-project"),
        };
        body = body.child(div().child(label(place_word)).child(match &self.places {
            Load::Asking => Self::waiting(&t, tr!("connect-panel-asking")),
            Load::Failed(e) => Self::problem(&t, "lk-again-p", &e.clone(), cx, |this, cx| {
                this.load_places(cx);
                if matches!(this.states, Load::Failed(_)) {
                    this.load_states(cx);
                }
            }),
            Load::Got(all) if all.is_empty() => div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("connect-panel-no-places")).into_any_element(),
            Load::Got(all) => {
                let many = all.len() > MANY;
                let text = self.place.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| tr!("connect-panel-choose"));
                let list = |this: &Self, cx: &mut Context<Self>| {
                    let shown = this.shown_places(cx);
                    if shown.is_empty() {
                        return vec![div().p(t.space_2).text_size(t.text_sm).text_color(t.text_faint).child(tr!("connect-panel-none-found")).into_any_element()];
                    }
                    shown
                        .into_iter()
                        .map(|p| {
                            let on = this.place.as_ref().is_some_and(|x| x.id == p.id);
                            this.row(&t, format!("lk-p-{}", p.id).into(), p.name.clone(), on, cx, move |this, cx| this.pick_place(p.clone(), cx))
                        })
                        .collect()
                };
                self.choice(&t, "place", Open::Place, text, self.place.is_some(), list, many, cx)
            }
        }));
        let service = self.who().map(|c| c.service);
        if self.place.is_some() {
            match &self.states {
                Load::Asking => body = body.child(Self::waiting(&t, tr!("connect-panel-asking"))),
                // (the same is already said above)
                Load::Failed(_) if matches!(self.places, Load::Failed(_)) => {}
                Load::Failed(e) => body = body.child(Self::problem(&t, "lk-again-s", &e.clone(), cx, |this, cx| this.load_states(cx))),
                Load::Got(states) => {
                    let switch = |id: &'static str, text: String, on: bool, set: fn(&mut Self, bool), cx: &mut Context<Self>| {
                        let me = cx.weak_entity();
                        div().w_full().flex().items_center().gap(t.space_3).child(div().flex_1().min_w_0().text_size(t.text_sm).text_color(t.text).child(text)).child(Switch::new(id, on).on_change(move |v, _, cx| {
                            me.update(cx, |this, cx| {
                                set(this, v);
                                this.load_count(cx);
                                cx.notify();
                            })
                            .ok();
                        }))
                    };
                    let (gh, gl) = (service == Some(folio_connect::Service::GitHub), service == Some(folio_connect::Service::GitLab));
                    if gh || gl {
                        let text = if gh { tr!("connect-panel-pulls") } else { tr!("connect-panel-merges") };
                        body = body.child(switch("lk-pulls", text, self.pulls, |this, v| this.pulls = v, cx));
                    }
                    let mut cols = div().w_full().flex().flex_col().gap(t.space_2).child(label(tr!("connect-panel-columns", name = service.map(|s| s.name()).unwrap_or(""))));
                    for c in self.columns.iter().filter(|c| !c.hidden) {
                        let id = c.id.clone();
                        let text = self.state_name(&id).unwrap_or_else(|| tr!("connect-panel-nothing"));
                        let some = self.map.iter().any(|(x, _)| *x == id);
                        let cid = id.clone();
                        let states = states.clone();
                        let list = |this: &Self, cx: &mut Context<Self>| {
                            let now = this.map.iter().find(|(x, _)| *x == cid).map(|(_, s)| s.clone());
                            let c0 = cid.clone();
                            let mut rows = vec![this.row(&t, "lk-s-none".into(), tr!("connect-panel-nothing"), now.is_none(), cx, move |this, cx| this.pick_state(&c0, None, cx))];
                            for s in states {
                                let (c1, sid) = (cid.clone(), s.id.clone());
                                rows.push(this.row(&t, format!("lk-s-{}", s.id).into(), state_text(&s), now.as_ref() == Some(&s.id), cx, move |this, cx| this.pick_state(&c1, Some(sid.clone()), cx)));
                            }
                            rows
                        };
                        let pick = self.choice(&t, &format!("col-{id}"), Open::Column(id.clone()), text, some, list, false, cx);
                        cols = cols.child(
                            div()
                                .w_full()
                                .flex()
                                .items_start()
                                .gap(t.space_3)
                                .child(div().flex_1().min_w_0().h(t.control_md).flex().items_center().text_size(t.text_sm).text_color(t.text).child(div().truncate().child(c.label())))
                                .child(div().w(px(196.)).flex_none().child(pick)),
                        );
                    }
                    body = body.child(cols).child(switch("lk-create", tr!("connect-panel-create"), self.create, |this, v| this.create = v, cx));
                }
            }
        }
        if self.old.is_some() {
            body = body.child(
                div().pt(t.space_1).child(Button::new("lk-off", tr!("connect-panel-off")).ghost().sm().icon(IconName::Unlink).disabled(self.saving).on_click(cx.listener(|this, _, _, cx| this.save(false, cx)))),
            );
        }
        let ready = self.place.is_some() && matches!(self.states, Load::Got(_)) && !self.saving;
        let text = match (&self.old, self.count) {
            (Some(_), _) => tr!("common-save"),
            (None, Some(n)) => tr!("connect-panel-bring-n", n = n),
            (None, None) => tr!("connect-panel-bring"),
        };
        d = d
            .child(body)
            .action(DialogButton::new(tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| {
                this.close(cx);
                cx.emit(LinkPanelEvent::Close);
            })))
            .action(Button::new("lk-ok", text).primary().busy(self.saving).disabled(!ready).on_click(cx.listener(|this, _, _, cx| this.save(true, cx))));
        div().absolute().top_0().left_0().size_full().font_weight(FontWeight::NORMAL).child(crate::ask::aside(d, true, &t)).into_any_element()
    }
}

impl crate::kanban_board::BoardView {
    /// Where the tasks come from and when they last came: pressing it brings them now.
    pub(crate) fn link_pill(&self, t: &Tokens, cx: &Context<Self>) -> Option<AnyElement> {
        let b = self.data.link.as_ref()?;
        let l = b.link.as_ref()?;
        let mine = conns().iter().any(|c| c.id == l.conn);
        let st = super::links(cx).filter(|_| mine).map(|x| x.read(cx).status(&b.page, &b.block)).unwrap_or_default();
        let bad = st.error.is_some();
        let (fg, bg) = if bad { (t.danger_text, t.danger_soft) } else { (t.accent_text, t.accent_soft) };
        let place = if l.place.name.is_empty() { l.service.name().to_string() } else { l.place.name.clone() };
        let text = match st.at.filter(|_| !bad) {
            Some(at) => format!("{place} · {}", ago(super::now_ms() - at)),
            None if bad => format!("{place} · {}", tr!("connect-pill-bad")),
            None => place,
        };
        let tip = st.error.clone().unwrap_or_else(|| if mine { tr!("connect-pill-tip", name = l.service.name()) } else { tr!("connect-panel-not-yours") });
        let pill = folio_ui::tap("kb-link")
            .h(t.control_sm)
            .px(t.space_2_5)
            .flex()
            .min_w_0()
            .items_center()
            .gap(t.space_1_5)
            .rounded(t.radius_full)
            .bg(bg)
            .text_size(t.text_xs)
            .text_color(fg)
            .child(Icon::new(if bad { IconName::CircleAlert } else { IconName::RefreshCw }).size(t.icon_xs).color(fg).spin(st.running))
            .child(div().min_w_0().truncate().child(text))
            .tooltip(folio_ui::primitives::Tooltip::text(tip));
        let pill = if mine { pill.cursor_pointer().on_click(cx.listener(|_, _, _, cx| cx.emit(crate::kanban_board::BoardEvent::Sync))) } else { pill };
        Some(pill.into_any_element())
    }

    /// The line with the issue's key, and what to do when both sides changed the same.
    pub(crate) fn ext_els(&self, t: &Tokens, card: &kanban::Card, ghost: bool, cx: &Context<Self>) -> (Option<AnyElement>, Option<AnyElement>) {
        let Some(e) = self.data.link.as_ref().and_then(|l| l.exts.get(&card.key)) else { return (None, None) };
        let left = t.space_6 + t.space_0_5;
        let url = e.url.clone();
        let key = folio_ui::tap(SharedString::from(format!("kx-{}-{}", card.key, ghost as u8)))
            .flex()
            .items_center()
            .gap(t.space_1)
            .min_w_0()
            .text_size(t.text_xs)
            .text_color(t.text_faint)
            .cursor_pointer()
            .hover(|s| s.text_color(t.text_strong))
            .child(Icon::new(IconName::ExternalLink).size(t.icon_xs).color(t.text_faint))
            .child(div().truncate().child(if e.pull { tr!("connect-card-pull", key = e.key.as_str()) } else { e.key.clone() }))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                crate::kinds::open_url(cx, &url);
            });
        let line = div().pl(left).flex().items_center().gap(t.space_2).child(key).child(div().flex_1()).children(e.clash.is_some().then(|| {
            div().flex_none().px(t.space_2).py(px(1.)).rounded(t.radius_full).bg(t.danger_soft).text_size(t.text_xs).text_color(t.danger_text).child(tr!("connect-clash"))
        }));
        let Some(c) = e.clash.as_ref().filter(|_| !ghost) else { return (Some(line.into_any_element()), None) };
        let d = &card.data;
        let none = || tr!("common-none");
        let prio = |p: Option<folio_store::TaskPriority>| p.map(kanban::priority_key).and_then(|k| folio_interop::task_block::PRIORITY_CHOICES.iter().find(|(x, _)| *x == k)).map_or_else(none, |(_, l)| folio_i18n::tr_static(l).to_string());
        let mut two = Vec::new();
        if let Some(x) = &c.title {
            two.push((d.title.clone(), x.clone()));
        }
        if let Some((_, name)) = &c.state {
            let col = self.data.config.columns.get(kanban::column_of(card, &self.data.config.columns)).map(|c| c.label()).unwrap_or_default();
            two.push((col, name.clone()));
        }
        if let Some(p) = c.priority {
            two.push((prio(d.priority), prio(p)));
        }
        if let Some(x) = &c.due {
            two.push((d.due_date().unwrap_or_else(none), x.clone().unwrap_or_else(none)));
        }
        if c.body.is_some() {
            two.push((tr!("connect-clash-text"), tr!("connect-clash-other-text")));
        }
        let service = e.service.name();
        let (here, there): (Vec<String>, Vec<String>) = two.into_iter().unzip();
        let say = |s: String| div().text_size(t.text_xs).text_color(t.text_muted).child(s);
        let button = |id: &str, text: String, here: bool| {
            let key = card.key.clone();
            Button::new(SharedString::from(format!("kx-{id}-{key}")), text).outline().sm().on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(crate::kanban_board::BoardEvent::Settle { key: key.clone(), here });
            }))
        };
        let clash = div()
            .pl(left)
            .flex()
            .flex_col()
            .gap(t.space_0_5)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(say(tr!("connect-clash-here", text = here.join(" · "))))
            .child(say(tr!("connect-clash-there", name = service, text = there.join(" · "))))
            .child(div().pt(t.space_1_5).flex().gap(t.space_2).child(button("here", tr!("connect-clash-keep-here"), true)).child(button("there", service.to_string(), false)));
        let clash = slide_in(clash, SharedString::from(format!("kx-in-{}", card.key)), t, Edge::Top, px(4.), t.motion_base);
        (Some(line.into_any_element()), Some(clash.into_any_element()))
    }
}

fn ago(ms: i64) -> String {
    match ms.max(0) / 60_000 {
        0 => tr!("connect-ago-now"),
        m @ 1..60 => tr!("connect-ago-min", n = m),
        m => tr!("connect-ago-hours", n = m / 60),
    }
}

fn conn_text(c: &Conn) -> String {
    if c.name.is_empty() { c.service.name().to_string() } else { format!("{} · {}", c.service.name(), c.name) }
}

impl FolioApp {
    /// «Traer tareas de…» of a board of the open page.
    pub(crate) fn link_open(&mut self, board: String, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        let page = self.page.read(cx);
        let (Some(id), Some(text)) = (page.page_id().map(str::to_string), page.block_source(&board)) else { return };
        let Some(ctx) = self.links_ctx() else { return };
        self.only_flow(crate::ask::Flow::Link, cx);
        let panel = cx.new(|cx| LinkPanel::new(ctx, id, board, &text, cx));
        let sub = cx.subscribe(&panel, |this, _, ev: &LinkPanelEvent, cx| match ev {
            LinkPanelEvent::Saved { page, board, sync } => {
                this.on_links(&super::LinksEvent::Wrote { page: page.clone() }, cx);
                if let Some(conn) = sync {
                    this.connect.update(cx, |l, cx| l.sync_now(page, board, conn, cx));
                }
            }
            LinkPanelEvent::Failed(m) => this.toast_error(m.clone(), cx),
            LinkPanelEvent::Connect => this.open_integrations(cx),
            LinkPanelEvent::Close => {}
        });
        self.link_panel = Some((panel, sub));
        cx.notify();
    }

    pub(crate) fn link_panel_open(&self, cx: &gpui::App) -> bool {
        self.link_panel.as_ref().is_some_and(|(p, _)| p.read(cx).is_open())
    }

    pub(crate) fn link_panel_close(&mut self, cx: &mut Context<Self>) {
        if let Some((p, _)) = &self.link_panel {
            p.update(cx, |p, cx| p.close(cx));
        }
    }

    pub(crate) fn link_panel_busy(&self, cx: &gpui::App) -> bool {
        self.link_panel.as_ref().is_some_and(|(p, _)| p.read(cx).busy())
    }

    pub(crate) fn links_ctx(&self) -> Option<Ctx> {
        let c = self.integrations_ctx()?;
        Some(Ctx { db: c.db, writer: c.writer, encrypted: c.encrypted })
    }
}
