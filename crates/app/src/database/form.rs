//! A form (`folio_core::database::form`): it asks, and each time it is sent there is a row more. What is being answered
//! is a row of a database of its own that is not kept, so its cells are filled in as everywhere else.

use std::collections::HashMap;
use std::sync::Arc;

use folio_core::database::form::{self, Field, Form};
use folio_core::database::{Database, LOCAL, PropType, Property, Row, view_rows};
use folio_i18n::tr;
use folio_ui::motion::{self, Edge};
use folio_ui::prelude::{Button, Switch};
use folio_ui::{Icon, IconName, Tokens};
use gpui::{AnyElement, AppContext, Context, Entity, FontWeight, ParentElement, SharedString, Styled, Subscription, Task, Window, div, point, prelude::*, px};
use serde_json::Map;
use web_time::Duration;

use super::view::{DatabaseView, DbEvent, Pop};
use super::ui;
use crate::field::FieldEvent;
use crate::textarea::TextArea;

/// The row being filled in.
const DRAFT: &str = "r_draft";
/// What a relation of the draft calls the database it is of.
const OUTSIDE: &str = "form-of";
const WIDE: f32 = 620.;

#[derive(Default)]
pub(super) struct FormUi {
    draft: Option<(String, Entity<DatabaseView>, Subscription)>,
    /// In the draft: it shows its questions, and those that were left without their answer.
    asks: Option<Vec<form::Question>>,
    missing: Vec<String>,
    editing: bool,
    sent: bool,
    epoch: usize,
    fields: HashMap<String, (Entity<TextArea>, Subscription)>,
    saving: Option<Task<()>>,
}

impl DatabaseView {
    /// The database of the draft: the same columns and an empty row.
    fn draft_of(&self) -> Database {
        let me = self.db();
        let mut db = Database::empty();
        db.properties = me.properties.clone();
        for p in db.properties.iter_mut().filter(|p| p.ty == PropType::Relation) {
            let t = p.relation_target.as_deref().unwrap_or("");
            if t.is_empty() || t == LOCAL || self.around.own.iter().any(|o| o == t) {
                p.relation_target = Some(OUTSIDE.into());
            }
            p.back_relation = None;
        }
        db.rows = vec![Row::new(DRAFT)];
        for (p, v) in self.defaults_for_view() {
            db.set_value(DRAFT, &p, v);
        }
        db
    }

    fn draft_around(&self) -> folio_core::database::Around {
        let mut a = self.around.clone();
        let mut me = self.db().clone();
        me.around = Default::default();
        Arc::make_mut(&mut a.tables).insert(OUTSIDE.into(), Arc::new(me));
        a.own.clear();
        a
    }

    fn draft(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<DatabaseView> {
        let view = self.active().id.clone();
        let asks = self.db().questions(self.active());
        let (around, host) = (self.draft_around(), self.host.clone());
        if self.form.draft.as_ref().is_none_or(|d| d.0 != view) {
            let text = self.draft_of().encode();
            let e = cx.new(|cx| {
                let mut v = DatabaseView::new(&text, None, window, cx);
                v.show_only(DRAFT);
                v
            });
            let sub = cx.subscribe_in(&e, window, |this, e, ev: &DbEvent, _, cx| match ev {
                DbEvent::Write(_) => {
                    // What was missing and is there now stops being said.
                    let gone: Vec<String> = e.read(cx).form.missing.iter().filter(|p| e.read(cx).db().row(DRAFT).is_none_or(|r| r.values.get(*p).is_none_or(folio_core::database::value::is_empty_value))).cloned().collect();
                    e.update(cx, |v, _| v.form.missing = gone);
                    let _ = this;
                }
                DbEvent::OpenPage { page_id, block, new_tab } => cx.emit(DbEvent::OpenPage { page_id: page_id.clone(), block: block.clone(), new_tab: *new_tab }),
                _ => {}
            });
            self.form.draft = Some((view, e, sub));
        }
        let e = self.form.draft.as_ref().unwrap().1.clone();
        // (a column that has come since, or that is called something else)
        let props = self.draft_of().properties;
        e.update(cx, |v, cx| {
            v.set_host(host, cx);
            v.set_around(around, cx);
            if v.form.asks.as_ref() != Some(&asks) {
                v.form.asks = Some(asks);
                cx.notify();
            }
            let Some(db) = v.db.as_mut() else { return };
            // (the options it has been given while answering stay)
            let same = |a: &Property, b: &Property| a.id == b.id && a.ty == b.ty && a.name == b.name && b.options.iter().all(|o| a.options.contains(o));
            if db.properties.len() != props.len() || !db.properties.iter().zip(&props).all(|(a, b)| same(a, b)) {
                db.properties = props;
                cx.notify();
            }
        });
        e
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let Some((view, e, _)) = &self.form.draft else { return };
        let (view, e) = (view.clone(), e.clone());
        let said = e.update(cx, |v, cx| {
            v.commit_edit(cx);
            v.close_pop(cx);
            v.db.clone()
        });
        let Some(said) = said else { return };
        let values: Map<_, _> = said.row(DRAFT).map(|r| r.values.clone()).unwrap_or_default().into_iter().collect();
        let mut missing = None;
        self.change(cx, |db| {
            // (an option that was made while answering)
            for p in &said.properties {
                for o in &p.options {
                    if !db.property(&p.id).is_some_and(|q| q.options.contains(o)) {
                        db.add_option(&p.id, o);
                    }
                }
            }
            match db.answer(&view, &values) {
                Ok(_) => true,
                Err(m) => {
                    missing = Some(m);
                    false
                }
            }
        });
        self.form.epoch += 1;
        match missing {
            Some(m) => e.update(cx, |v, cx| {
                v.form.missing = m;
                v.form.epoch += 1;
                cx.notify();
            }),
            None => {
                self.form.sent = true;
                self.form.draft = None;
            }
        }
        cx.notify();
    }

    fn form_now(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Form)) {
        let id = self.active().id.clone();
        self.flush(cx);
        self.change(cx, |db| db.view_mut(&id).map(|v| f(&mut v.form)).is_some());
    }

    /// A text of the form, kept shortly after it is written.
    fn form_field(&mut self, key: String, now: &str, hint: &str, window: &mut Window, cx: &mut Context<Self>, set: impl Fn(&mut Database, &str, String) + 'static) -> Entity<TextArea> {
        let key = format!("{}/{key}", self.active().id);
        if let Some((f, _)) = self.form.fields.get(&key) {
            if f.read(cx).value() != now && !f.read(cx).is_focused(window) {
                f.update(cx, |f, cx| f.set_value(now, cx));
            }
            return f.clone();
        }
        let (id, view) = (format!("db-form-{}", self.next_id()), self.active().id.clone());
        let f = cx.new(|cx| {
            let mut f = TextArea::new(&id, hint, cx).multiline().bare().max_chars(2000).max_lines(12);
            if key.ends_with("/title") {
                f = f.heading();
            }
            f.set_value(now, cx);
            f
        });
        let sub = cx.subscribe_in(&f, window, move |this: &mut Self, f, ev: &FieldEvent, _, cx| {
            if matches!(ev, FieldEvent::Changed) {
                let text = f.read(cx).value().to_string();
                this.preview(cx, |db| set(db, &view, text));
                this.form.saving = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(500)).await;
                    this.update(cx, |v, cx| v.flush(cx)).ok();
                }));
            }
        });
        self.form.fields.insert(key, (f.clone(), sub));
        f
    }

    pub(super) fn render_form(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let form = self.active().form.clone();
        let editing = self.form.editing && !self.locked();
        let (inside, phase) = if editing {
            (self.form_editor(t, &form, window, cx), 1)
        } else if self.form.sent {
            (self.form_sent(t, &form, cx), 2)
        } else if form.closed {
            (vec![self.form_says(t, IconName::Lock, &tr!("editor-db-ui-form-closed"))], 3)
        } else {
            (self.form_asks(t, &form, window, cx), 0)
        };
        let edit = (!self.locked()).then(|| {
            let answers = view_rows(self.db(), self.active(), self.ctx, "").len();
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(tr!("editor-db-ui-rows-count", count = answers as i64))))
                .child(ui::tool(t, "db-form-edit", if editing { IconName::Check } else { IconName::Pencil }, Some(if editing { tr!("editor-db-ui-form-done") } else { tr!("editor-db-ui-form-edit") }), editing).on_click(cx.listener(|this, _, _, cx| {
                    this.flush(cx);
                    this.form.editing = !this.form.editing;
                    this.form.sent = false;
                    this.form.epoch += 1;
                    this.form.fields.clear();
                    cx.notify();
                })))
        });
        let card = div()
            .w_full()
            .max_w(px(WIDE))
            .p(if t.phone.is_some() { t.space_4 } else { t.space_6 })
            .flex()
            .flex_col()
            .gap(t.space_4)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border_subtle)
            .bg(t.surface)
            .children(edit)
            .children(inside);
        let id = motion::replay_id(SharedString::from(format!("db-form-{phase}")), self.form.epoch);
        let card = motion::slide_in(div().w_full().max_w(px(WIDE)).child(card), id, t, Edge::Bottom, px(8.), t.motion_base);
        div()
            .id("db-form")
            .w_full()
            .when(self.full, |d| d.size_full().overflow_y_scroll())
            .flex()
            .flex_col()
            .items_center()
            .py(t.space_2)
            .child(div().flex_none().w_full().flex().justify_center().child(card))
            .into_any_element()
    }

    fn form_name(&self, form: &Form) -> String {
        if form.title.trim().is_empty() { self.active().name.clone() } else { form.title.clone() }
    }

    fn form_asks(&mut self, t: &Tokens, form: &Form, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let draft = self.draft(window, cx);
        let mut head = div().flex().flex_col().gap(t.space_1).child(div().font_family(t.title_family()).text_size(t.text_h2).text_color(t.text_strong).child(SharedString::from(self.form_name(form))));
        if !form.intro.trim().is_empty() {
            head = head.child(div().text_size(t.text_sm).text_color(t.text_secondary).child(SharedString::from(form.intro.clone())));
        }
        let mut out = vec![head.into_any_element()];
        if self.db().questions(self.active()).is_empty() {
            out.push(self.form_says(t, IconName::ListChecks, &tr!("editor-db-ui-form-empty")));
            return out;
        }
        out.push(draft.into_any_element());
        // (one that is locked can be answered: what is locked is how it is)
        let can = self.host.block_id.is_empty() || self.host.writer.is_some();
        out.push(div().flex().child(Button::new("db-form-send", tr!("editor-db-ui-form-send")).primary().disabled(!can).on_click(cx.listener(|this, _, _, cx| this.send(cx)))).into_any_element());
        out
    }

    fn form_says(&self, t: &Tokens, icon: IconName, text: &str) -> AnyElement {
        div().py(t.space_6).flex().flex_col().items_center().gap(t.space_2).text_size(t.text_sm).text_color(t.text_secondary).child(Icon::new(icon).size(t.icon_xl).color(t.text_faint)).child(SharedString::from(text.to_string())).into_any_element()
    }

    fn form_sent(&self, t: &Tokens, form: &Form, cx: &Context<Self>) -> Vec<AnyElement> {
        let thanks = if form.thanks.trim().is_empty() { tr!("editor-db-ui-form-thanks") } else { form.thanks.clone() };
        let done = div().size(px(44.)).flex().items_center().justify_center().rounded_full().bg(t.accent).child(Icon::new(IconName::Check).size(t.icon_lg).color(t.on_accent));
        let done = motion::pop_in(done, motion::replay_id("db-form-ok", self.form.epoch), t);
        vec![
            div()
                .py(t.space_6)
                .flex()
                .flex_col()
                .items_center()
                .gap(t.space_4)
                .child(done)
                .child(div().text_center().text_size(t.text_md).text_color(t.text_strong).child(SharedString::from(thanks)))
                .child(Button::new("db-form-again", tr!("editor-db-ui-form-again")).ghost().on_click(cx.listener(|this, _, _, cx| {
                    this.form.sent = false;
                    this.form.epoch += 1;
                    cx.notify();
                })))
                .into_any_element(),
        ]
    }

    fn form_editor(&mut self, t: &Tokens, form: &Form, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let name = self.active().name.clone();
        let title = self.form_field("title".into(), &form.title, &name, window, cx, |db, v, s| {
            if let Some(v) = db.view_mut(v) {
                v.form.title = s;
            }
        });
        let intro = self.form_field("intro".into(), &form.intro, &tr!("editor-db-ui-form-intro"), window, cx, |db, v, s| {
            if let Some(v) = db.view_mut(v) {
                v.form.intro = s;
            }
        });
        let mut out = vec![div().flex().flex_col().gap(t.space_1).child(div().font_family(t.title_family()).text_size(t.text_h2).text_color(t.text_strong).child(title)).child(div().text_size(t.text_sm).text_color(t.text_secondary).child(intro)).into_any_element()];
        let asked = self.db().questions(self.active());
        let n = asked.len();
        for (i, q) in asked.iter().enumerate() {
            let id = q.prop.id.clone();
            let set = |id: String, f: fn(&mut Field, String)| {
                move |db: &mut Database, v: &str, s: String| {
                    if let Some(q) = db.form_fields(v).and_then(|l| l.iter_mut().find(|q| q.prop == id)) {
                        f(q, s);
                    }
                }
            };
            let own = if q.ask == q.prop.name { "" } else { q.ask.as_str() };
            let ask = self.form_field(format!("ask-{id}"), own, &q.prop.name, window, cx, set(id.clone(), |q, s| q.ask = s));
            let help = self.form_field(format!("help-{id}"), &q.help, &tr!("editor-db-ui-form-help"), window, cx, set(id.clone(), |q, s| q.help = s));
            let btn = |key: &str, icon: IconName, tip: String, f: fn(&mut Vec<Field>, usize)| {
                ui::tool(t, SharedString::from(format!("db-fq-{key}-{id}")), icon, None, false).tooltip(folio_ui::prelude::Tooltip::text(tip)).on_click(cx.listener(move |this, _, _, cx| {
                    let v = this.active().id.clone();
                    this.flush(cx);
                    this.change(cx, |db| db.form_fields(&v).map(|l| f(l, i)).is_some());
                }))
            };
            let must = {
                let (weak, id) = (cx.entity().downgrade(), id.clone());
                Switch::new(SharedString::from(format!("db-fq-must-{id}")), q.must).label(tr!("editor-db-ui-form-must")).on_change(move |on, _, cx| {
                    let id = id.clone();
                    weak.update(cx, |this, cx| {
                        let v = this.active().id.clone();
                        this.flush(cx);
                        this.change(cx, |db| db.form_fields(&v).and_then(|l| l.iter_mut().find(|q| q.prop == id)).map(|q| q.must = on).is_some());
                    })
                    .ok();
                })
            };
            out.push(
                div()
                    .p(t.space_3)
                    .flex()
                    .flex_col()
                    .gap(t.space_1)
                    .rounded(t.radius_md)
                    .border_1()
                    .border_color(t.border_subtle)
                    .bg(t.surface_raised)
                    .child(div().flex().items_start().gap(t.space_2).child(div().flex_none().pt(px(3.)).child(Icon::new(ui::prop_icon(q.prop.ty)).size(t.icon_sm).color(t.text_faint))).child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(div().text_size(t.text_md).text_color(t.text_strong).child(ask)).child(div().text_size(t.text_xs).text_color(t.text_secondary).child(help))))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .child(div().flex_1().text_size(t.text_xs).child(must))
                            .when(i > 0, |d| d.child(btn("up", IconName::ArrowUp, tr!("editor-db-ui-move-up"), |l, i| l.swap(i, i - 1))))
                            .when(i + 1 < n, |d| d.child(btn("down", IconName::ArrowDown, tr!("editor-db-ui-move-down"), |l, i| l.swap(i, i + 1))))
                            .when(n > 1, |d| d.child(btn("x", IconName::X, tr!("editor-db-ui-form-drop"), |l, i| drop(l.remove(i))))),
                    )
                    .into_any_element(),
            );
        }
        out.push(div().flex().child(ui::tool(t, "db-form-add", IconName::Plus, Some(tr!("editor-db-ui-form-add")), false).on_click(cx.listener(|this, ev: &gpui::ClickEvent, window, cx| this.open_pop(Pop::FormAdd, ev.position() + point(px(-10.), px(12.)), window, cx)))).into_any_element());
        let thanks = self.form_field("thanks".into(), &form.thanks, &tr!("editor-db-ui-form-thanks"), window, cx, |db, v, s| {
            if let Some(v) = db.view_mut(v) {
                v.form.thanks = s;
            }
        });
        let weak = cx.entity().downgrade();
        let open = Switch::new("db-form-open", !form.closed).label(tr!("editor-db-ui-form-open")).on_change(move |on, _, cx| {
            weak.update(cx, |this, cx| this.form_now(cx, |f| f.closed = !on)).ok();
        });
        out.push(
            div()
                .pt(t.space_3)
                .border_t_1()
                .border_color(t.border_subtle)
                .flex()
                .flex_col()
                .gap(t.space_2)
                .child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("editor-db-ui-form-after")))
                .child(div().text_size(t.text_sm).text_color(t.text).child(thanks))
                .child(open)
                .into_any_element(),
        );
        out
    }

    /// What a form does not ask yet.
    pub(super) fn pop_form_add(&self, t: &Tokens, cx: &Context<Self>) -> Vec<AnyElement> {
        let asked = self.db().questions(self.active());
        let rest: Vec<&Property> = self.db().properties.iter().filter(|p| form::asks(p.ty) && !asked.iter().any(|q| q.prop.id == p.id)).collect();
        let mut rows = vec![ui::label(t, &tr!("editor-db-ui-form-add"))];
        for p in rest {
            let id = p.id.clone();
            rows.push(self.item(t, format!("db-fadd-{id}"), Some(ui::prop_icon(p.ty)), &p.name, false, false, Box::new(move |this, _, _, cx| {
                let v = this.active().id.clone();
                let id = id.clone();
                this.close_pop(cx);
                this.change(cx, |db| db.form_fields(&v).map(|l| l.push(Field::new(&id))).is_some());
            }), cx));
        }
        rows.push(ui::sep(t));
        rows.push(self.item(t, "db-fadd-new".into(), Some(IconName::Plus), &tr!("editor-db-ui-form-new"), false, false, Box::new(|this, ev, window, cx| this.open_pop(Pop::AddProperty, ev.position, window, cx)), cx));
        rows
    }

    /// In the draft: its questions, each with its box. `None`: it is not the draft of a form.
    pub(super) fn render_questions(&self, t: &Tokens, row: &str, cx: &Context<Self>) -> Option<AnyElement> {
        let asks = self.form.asks.as_ref()?;
        let mut out = div().w_full().flex().flex_col().gap(t.space_4);
        for q in asks {
            let missing = self.form.missing.contains(&q.prop.id);
            let head = div()
                .flex()
                .items_center()
                .gap(t.space_1)
                .text_size(t.text_md)
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_strong)
                .child(div().min_w_0().child(SharedString::from(q.ask.clone())))
                .when(q.must, |d| d.child(div().flex_none().text_color(t.danger_text).child("*")));
            let one = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(t.space_1)
                .child(head)
                .when(!q.help.trim().is_empty(), |d| d.child(div().text_size(t.text_xs).text_color(t.text_secondary).child(SharedString::from(q.help.clone()))))
                .child(div().w_full().rounded(t.radius_md).border_1().border_color(if missing { t.danger } else { t.border }).bg(t.surface_raised).p(px(3.)).child(self.cell_box(t, row, &q.prop, cx)))
                .when(missing, |d| d.child(div().text_size(t.text_xs).text_color(t.danger_text).child(tr!("editor-db-ui-form-missing"))));
            out = out.child(if missing { motion::slide_in(one, motion::replay_id(SharedString::from(format!("db-q-{}", q.prop.id)), self.form.epoch), t, Edge::Left, px(10.), t.motion_base).into_any_element() } else { one.into_any_element() });
        }
        Some(out.into_any_element())
    }
}
