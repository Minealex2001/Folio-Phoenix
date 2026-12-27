//! «Plan» in Quill's chat: the switch of the composer, the card with the steps (written over, taken off, changed by
//! asking) and carrying them out (`folio_quill::plan`).

use folio_i18n::{tr, tr_static};
use folio_quill::plan::{PlanCard, PlanState};
use folio_ui::motion::{fade_in, replay_id, slide_in};
use folio_ui::primitives::{Button, IconButton, Tooltip};
use folio_ui::{Icon, IconName, Tokens};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, FontWeight, SharedString, Subscription, Window, div, px, relative};

use super::backend;
use super::service::{QuillHub, Surface, TurnState, UiTurn};
use crate::field::{FieldEvent, TextField};
use crate::textarea::TextArea;

/// What a question has to do with a plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlanTurn {
    #[default]
    None,
    /// It asks for the steps; nothing can be changed.
    Propose,
    /// It carries out the plan of that turn, which the user approved.
    Carry(u64),
}

impl PlanTurn {
    pub fn proposes(self) -> bool {
        self == PlanTurn::Propose
    }
    pub fn carries(self) -> bool {
        matches!(self, PlanTurn::Carry(_))
    }
}

/// The step being written over.
struct Editing {
    turn: u64,
    step: usize,
    field: Entity<TextArea>,
    _sub: Subscription,
}

/// What the hub keeps of plans.
#[derive(Default)]
pub struct Plans {
    /// The next question carries out this turn's plan.
    next: Option<u64>,
    /// Where the steps of the running one start (it may go on from the middle).
    base: usize,
    editing: Option<Editing>,
    /// «Pide un cambio…» of the last plan.
    change: Option<(u64, Entity<TextField>, Subscription)>,
}

impl QuillHub {
    pub(super) fn next_plan(&mut self) -> PlanTurn {
        match self.plans.next.take() {
            Some(of) => PlanTurn::Carry(of),
            None if self.compose.plan => PlanTurn::Propose,
            None => PlanTurn::None,
        }
    }

    fn plan_of(&mut self, turn: u64) -> Option<&mut PlanCard> {
        self.chat.turns.iter_mut().find(|t| t.id == turn)?.acts.plan.as_mut()
    }

    /// The steps to carry out, those not done yet; the plan starts.
    pub(super) fn start_plan(&mut self, turn: u64) -> Option<Vec<String>> {
        let p = self.plan_of(turn)?;
        p.state = PlanState::Running;
        let (base, steps) = (p.done, p.steps[p.done.min(p.steps.len())..].to_vec());
        self.plans.base = base;
        (!steps.is_empty()).then_some(steps)
    }

    /// The running `turn` finished the step `i` of those it was given.
    pub(super) fn plan_step(&mut self, turn: u64, i: usize) {
        let Some(PlanTurn::Carry(of)) = self.chat.turns.iter().find(|t| t.id == turn).map(|t| t.plan) else { return };
        let i = self.plans.base + i;
        if let Some(p) = self.plan_of(of) {
            p.step_done(i);
        }
    }

    /// `turn` ended: if it carried a plan out, so did the plan.
    pub(super) fn plan_ended(&mut self, turn: u64, well: bool, cx: &mut Context<Self>) {
        let Some(PlanTurn::Carry(of)) = self.chat.turns.iter().find(|t| t.id == turn).map(|t| t.plan) else { return };
        if let Some(p) = self.plan_of(of) {
            p.ended(well);
        }
        self.keep_plan(of, cx);
    }

    fn keep_plan(&mut self, turn: u64, cx: &mut Context<Self>) {
        cx.notify();
        let Some(nb) = self.nb.clone() else { return };
        let Some(t) = self.chat.turns.iter().find(|t| t.id == turn) else { return };
        let (Some(msg), Some(plan)) = (t.acts.msg_id, t.acts.plan.clone()) else { return };
        cx.background_spawn(async move {
            if let Err(e) = backend::save_plan(&nb.writer, msg, &plan) {
                crate::diag::warn("quill: could not save the plan", &[("error", crate::diag::err(&e))]);
            }
        })
        .detach();
    }

    pub(super) fn toggle_plan(&mut self, surface: Surface, window: &mut Window, cx: &mut Context<Self>) {
        self.compose.plan = !self.compose.plan;
        self.compose.drawing = false;
        self.input(surface).clone().update(cx, |f, cx| f.focus(window, cx));
        cx.notify();
    }

    fn change_plan(&mut self, turn: u64, f: impl FnOnce(&mut PlanCard), cx: &mut Context<Self>) {
        if let Some(p) = self.plan_of(turn) {
            f(p);
        }
        self.keep_plan(turn, cx);
    }

    /// What was being written over a step stays.
    fn end_step_edit(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.plans.editing.take() else { return };
        let text = e.field.read(cx).value().trim().to_string();
        self.change_plan(
            e.turn,
            |p| match p.steps.get_mut(e.step) {
                Some(s) if !text.is_empty() => *s = text,
                _ => {}
            },
            cx,
        );
    }

    fn edit_step(&mut self, turn: u64, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.end_step_edit(cx);
        let Some(text) = self.plan_of(turn).and_then(|p| p.steps.get(step).cloned()) else { return };
        let field = cx.new(|cx| TextArea::new("quill-plan-step", "", cx).max_chars(400));
        field.update(cx, |f, cx| {
            f.set_value(&text, cx);
            f.focus(window, cx);
        });
        let sub = cx.subscribe(&field, |this, _, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => this.end_step_edit(cx),
            FieldEvent::Escape => {
                this.plans.editing = None;
                cx.notify();
            }
            FieldEvent::Changed => {}
        });
        self.plans.editing = Some(Editing { turn, step, field, _sub: sub });
        cx.notify();
    }

    /// «Hacerlo» (or «Seguir»).
    fn carry_plan(&mut self, turn: u64, surface: Surface, cx: &mut Context<Self>) {
        self.end_step_edit(cx);
        if self.busy() {
            return;
        }
        self.plans.next = Some(turn);
        if !self.ask(tr!("quillui-chat-plan-go-question"), surface, cx) {
            self.plans.next = None;
        }
    }

    /// Another plan, with a change: this one goes.
    fn replan(&mut self, turn: u64, surface: Surface, cx: &mut Context<Self>) {
        let Some((_, field, _)) = self.plans.change.as_ref().filter(|(t, ..)| *t == turn) else { return };
        let text = field.read(cx).value().trim().to_string();
        if text.is_empty() || self.busy() {
            return;
        }
        self.compose.plan = true;
        if self.ask(text, surface, cx) {
            self.plans.change = None;
            self.change_plan(turn, |p| p.state = PlanState::Dropped, cx);
        }
    }

    fn change_field(&mut self, turn: u64, surface: Surface, cx: &mut Context<Self>) -> Entity<TextField> {
        if let Some((_, f, _)) = self.plans.change.as_ref().filter(|(t, ..)| *t == turn) {
            return f.clone();
        }
        let field = cx.new(|cx| TextField::plain("quill-plan-change", &tr!("quillui-chat-plan-change"), cx).max_chars(1000));
        let sub = cx.subscribe(&field, move |this, _, ev: &FieldEvent, cx| {
            if matches!(ev, FieldEvent::Submit) {
                this.replan(turn, surface, cx);
            }
        });
        self.plans.change = Some((turn, field.clone(), sub));
        field
    }

    /// The «Plan» chip of the composer.
    pub(super) fn plan_chip(&self, surface: Surface, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let on = self.compose.plan;
        let color = if on { t.accent_text } else { t.text_muted };
        folio_ui::tap(("quill-plan-chip", surface as usize))
            .flex_none()
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .ml(t.space_1)
            .px(t.space_2_5)
            .py(px(3.))
            .rounded(t.radius_full)
            .bg(if on { t.accent_soft } else { t.chip })
            .text_size(t.text_sm)
            .text_color(color)
            .cursor_pointer()
            .child(Icon::new(IconName::ListOrdered).size(t.icon_sm).color(color))
            .child(tr_static!("quillui-chat-plan"))
            .tooltip(Tooltip::text(tr_static!("quillui-chat-plan-tip")))
            .on_click(cx.listener(move |this, _, window, cx| this.toggle_plan(surface, window, cx)))
            .into_any_element()
    }

    /// The card of the plan `turn` proposes. `last`: nothing was asked after it.
    pub(super) fn render_plan(&mut self, turn: &UiTurn, last: bool, surface: Surface, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let plan = turn.acts.plan.clone()?;
        if !matches!(turn.state, TurnState::Done { .. }) {
            return None;
        }
        let (id, n) = (turn.id, plan.steps.len());
        let offered = plan.state == PlanState::Offered;
        let title = match plan.state {
            PlanState::Done => tr!("quillui-chat-plan-done"),
            PlanState::Dropped => tr!("quillui-chat-plan-dropped"),
            PlanState::Halted => tr!("quillui-chat-plan-halted"),
            _ => tr!("quillui-chat-plan"),
        };
        let count = match plan.state {
            PlanState::Offered => tr!("quillui-chat-plan-steps", count = n),
            PlanState::Running | PlanState::Halted => tr!("quillui-chat-plan-at", at = (plan.done + usize::from(plan.state == PlanState::Running)).min(n), count = n),
            _ => String::new(),
        };
        let mut card = div().flex().flex_col().w_full().rounded(t.radius_lg).border_1().border_color(t.border).bg(t.surface).child(
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .px(t.space_3_5)
                .py(t.space_2_5)
                .child(Icon::new(IconName::ListOrdered).size(t.icon_md).color(t.accent_text))
                .child(div().flex_1().min_w_0().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title))
                .child(div().flex_none().text_size(t.text_sm).text_color(t.text_muted).child(count)),
        );
        for (i, step) in plan.steps.iter().enumerate() {
            let done = i < plan.done;
            let now = plan.state == PlanState::Running && i == plan.done;
            let size = px(21.);
            let mark = div().flex_none().size(size).flex().items_center().justify_center().rounded(t.radius_full).text_size(t.text_xs);
            let mark = if done {
                mark.bg(t.accent).child(Icon::new(IconName::Check).size(t.icon_xs).color(t.on_accent))
            } else if now {
                mark.child(Icon::new(IconName::LoaderCircle).size(t.icon_md).color(t.accent_text).spin(true))
            } else {
                mark.border_1().border_color(t.border_strong).text_color(t.text_muted).child(format!("{}", i + 1))
            };
            let mark = folio_ui::motion::pop_in(mark, replay_id(SharedString::from(format!("quill-plan-mark-{id}-{i}")), usize::from(done) * 2 + usize::from(now)), t);
            let editing = self.plans.editing.as_ref().filter(|e| e.turn == id && e.step == i).map(|e| e.field.clone());
            let group = SharedString::from(format!("quill-plan-row-{id}-{i}"));
            let mut row = div().group(group.clone()).flex().items_start().gap(t.space_2_5).px(t.space_3_5).py(t.space_2).border_t_1().border_color(t.border_subtle).child(mark);
            row = match editing {
                Some(field) => row.child(div().flex_1().min_w_0().on_mouse_down_out(cx.listener(|this, _, _, cx| this.end_step_edit(cx))).child(field)),
                None => {
                    let text = div()
                        .id(SharedString::from(format!("quill-plan-text-{id}-{i}")))
                        .flex_1()
                        .min_w_0()
                        .pt(px(1.))
                        .text_size(t.text_md)
                        .line_height(relative(t.line_normal))
                        .text_color(if plan.state == PlanState::Dropped { t.text_faint } else { t.text })
                        .child(step.clone());
                    row.child(if offered { text.cursor_text().on_click(cx.listener(move |this, _, window, cx| this.edit_step(id, i, window, cx))) } else { text })
                }
            };
            if offered && n > 1 {
                let x = IconButton::new(SharedString::from(format!("quill-plan-x-{id}-{i}")), IconName::X).tooltip(tr_static!("common-remove")).on_click(cx.listener(move |this, _, _, cx| {
                    this.plans.editing = None;
                    this.change_plan(
                        id,
                        |p| {
                            if i < p.steps.len() {
                                p.steps.remove(i);
                            }
                        },
                        cx,
                    );
                }));
                row = row.child(folio_ui::touch::hidden(div().flex_none()).group_hover(group, |s| s.visible()).child(x));
            }
            card = card.child(fade_in(row, SharedString::from(format!("quill-plan-in-{id}-{i}")), t));
        }
        let foot = || div().flex().flex_wrap().items_center().justify_end().gap(t.space_2).px(t.space_3_5).py(t.space_2_5).border_t_1().border_color(t.border_subtle);
        let busy = self.busy() || self.busy_elsewhere();
        match plan.state {
            PlanState::Offered => {
                let mut f = foot();
                if last {
                    f = f.child(div().flex_1().min_w(px(180.)).child(self.change_field(id, surface, cx)));
                }
                card = card.child(
                    f.child(Button::new(("quill-plan-drop", id as usize), tr_static!("quillui-chat-plan-drop")).sm().outline().on_click(cx.listener(move |this, _, _, cx| this.change_plan(id, |p| p.state = PlanState::Dropped, cx))))
                        .child(Button::new(("quill-plan-go", id as usize), tr_static!("quillui-chat-plan-go")).primary().sm().disabled(busy).on_click(cx.listener(move |this, _, _, cx| this.carry_plan(id, surface, cx)))),
                );
            }
            PlanState::Halted if plan.done < n => {
                card = card.child(foot().child(Button::new(("quill-plan-on", id as usize), tr_static!("quillui-chat-plan-resume")).primary().sm().disabled(busy).on_click(cx.listener(move |this, _, _, cx| this.carry_plan(id, surface, cx)))));
            }
            PlanState::Dropped => {
                card = card.child(foot().child(Button::new(("quill-plan-back", id as usize), tr_static!("quillui-chat-plan-back")).sm().ghost().on_click(cx.listener(move |this, _, _, cx| this.change_plan(id, |p| p.state = PlanState::Offered, cx)))));
            }
            _ => {}
        }
        Some(slide_in(card, SharedString::from(format!("quill-plan-{id}")), t, folio_ui::motion::Edge::Bottom, px(6.), t.motion_slow).into_any_element())
    }
}
