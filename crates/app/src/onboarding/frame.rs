//! The card every step shares: the progress bar, what the step holds (it scrolls when the window is low), and
//! the buttons, always in sight; and the corner of the window, with the way out and the downloads that go on.

use folio_ui::Tokens;
use folio_ui::forms::Segmented;
use folio_ui::motion::{glided, slide_in};
use gpui::{FontWeight, relative};

use super::*;

/// What the card has around its body: padding, progress bar, buttons.
const PAD_TOP: f32 = 20.;
const PAD_X: f32 = 22.;
const PAD_BOTTOM: f32 = 16.;
const TRAIL: f32 = 6.;
const GAP: f32 = 16.;
const FOOT: f32 = 36.;
/// Height of the window the card never takes: Quill and its line stand over it.
const ABOVE: f32 = 126.;

/// How the pane of a tab is drawn while its step stays.
#[derive(Clone, Copy)]
enum Turn {
    /// The step itself is entering or leaving: the pane goes with it.
    Still,
    /// This tab leaves.
    Out(usize),
    /// The current one came in.
    In,
}

/// A download in sight while the steps go on.
pub(super) struct Pill {
    pub title: SharedString,
    pub detail: SharedString,
    pub state: PillState,
}

pub(super) enum PillState {
    /// How much of it, 0 to 1.
    Running(f32),
    Done,
    Stopped,
}

impl Onboarding {
    /// The free text of the welcome and the introduction, or the card of the step.
    pub(super) fn content(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match self.step {
            // On a phone they are on the sheet the steps have.
            Step::Welcome if self.phone.is_some() => {
                let body = self.welcome_body(t, cx);
                self.sheet(body, t, window)
            }
            Step::Hello if self.phone.is_some() => {
                let body = self.hello_body(t, window, cx);
                let body = slide_in(div().w_full().child(body), replay_id("onb-hello", self.entry), t, self.edges().1, px(24.), Duration::from_millis(240)).into_any_element();
                self.sheet(body, t, window)
            }
            Step::Welcome => self.welcome_body(t, cx),
            Step::Hello => slide_in(div().child(self.hello_body(t, window, cx)), replay_id("onb-hello", self.entry), t, self.edges().1, px(24.), Duration::from_millis(240)).into_any_element(),
            _ => self.card(t, window, cx),
        }
    }

    fn sheet(&self, body: AnyElement, t: &Tokens, window: &Window) -> AnyElement {
        div().w_full().px(px(PAD_X)).pt(t.space_6).pb(px(PAD_BOTTOM) + folio_ui::touch::home_bar(window)).child(body).into_any_element()
    }

    /// The room inside the card.
    pub(super) fn inner_w(&self) -> Pixels {
        px(if let Some(w) = self.phone { w } else if self.narrow { 396. } else { 430. } - 2. * PAD_X - 2.)
    }

    /// Where the old content leaves to and the new one comes from.
    fn edges(&self) -> (Edge, Edge) {
        if self.forward { (Edge::Left, Edge::Right) } else { (Edge::Right, Edge::Left) }
    }

    fn card(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // The old step leaves first. (What had no card just goes.)
        let was = self.leaving.filter(|(s, _, until)| Instant::now() < *until && !matches!(s, Step::Welcome | Step::Hello));
        let (out_edge, in_edge) = self.edges();
        let body = match was {
            Some((step, tab, _)) if step != self.step => {
                let b = self.step_body(step, tab, Turn::Still, t, cx);
                leave(div().w_full().child(b), replay_id("onb-out", self.epoch), t, out_edge, px(24.)).into_any_element()
            }
            _ => {
                // Turning a tab moves what is under the tabs, not the title.
                let turn = match was {
                    Some((_, tab, _)) => Turn::Out(tab),
                    None if self.epoch != self.entry => Turn::In,
                    None => Turn::Still,
                };
                let b = self.step_body(self.step, self.tab, turn, t, cx);
                slide_in(div().w_full().child(b), replay_id("onb-in", self.entry), t, in_edge, px(24.), Duration::from_millis(240)).into_any_element()
            }
        };
        // The scene draws the card itself and follows its height; here only what it holds. When it does not fit
        // in the window the body scrolls, so that the buttons stay in sight.
        let max = (f32::from(window.viewport_size().height - folio_ui::touch::keyboard_height(window)) - ABOVE - 2.).max(258.);
        let trail = self.trail(t, window, cx);
        div()
            .w_full()
            .max_h(px(max))
            .flex()
            .flex_col()
            .pt(px(PAD_TOP))
            .pb(px(PAD_BOTTOM) + if self.phone.is_some() { folio_ui::touch::home_bar(window) } else { px(0.) })
            .children(trail.map(|tr| div().flex_none().px(px(PAD_X)).pb(px(GAP)).child(tr)))
            .child(
                div()
                    .id("onb-scroll")
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .px(px(PAD_X))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(div().flex_none().w_full().child(body)),
            )
            .child(div().flex_none().px(px(PAD_X)).pt(px(GAP)).child(self.foot(t, cx)))
            .into_any_element()
    }

    /// The steps of the path, the current one filling with its tabs.
    fn trail(&self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.path();
        step_counter(&p, self.step)?;
        let at = p.iter().position(|s| *s == self.step)?;
        let tabs = self.tabs().len();
        let bars: Vec<_> = p
            .iter()
            .filter(|s| **s != Step::Done)
            .enumerate()
            .map(|(i, s)| {
                // Named by its step: choosing «Sin cifrar» takes stretches out of the middle.
                let full = glided(SharedString::from(format!("onb-trail-{}", s.key())), t, stretch(i, at, self.tab, tabs), t.motion_slow, 0., window, cx);
                div().flex_1().h(px(TRAIL)).rounded(t.radius_full).overflow_hidden().bg(t.chip).child(div().h_full().w(relative(full.clamp(0., 1.))).rounded(t.radius_full).bg(t.accent))
            })
            .collect();
        Some(div().flex().gap(t.space_1_5).children(bars).into_any_element())
    }

    fn step_body(&mut self, step: Step, tab: usize, turn: Turn, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        if !step.is_settings() {
            return match step {
                Step::Resume => self.resume_body(t, cx),
                Step::Import => self.import_body(t, cx),
                Step::Name => self.name_body(t, cx),
                Step::Protection => self.protection_body(t, cx),
                Step::Password => self.password_body(t, cx),
                Step::Key => self.key_body(t, cx),
                _ => self.done_body(t, cx),
            };
        }
        let names = self.tabs_of(step);
        let title = match step {
            Step::Look => folio_i18n::tr_static!("onb-title-look"),
            Step::Device => folio_i18n::tr_static!("onb-title-device"),
            Step::Cloud => folio_i18n::tr_static!("onb-title-cloud"),
            Step::Meet => folio_i18n::tr_static!("onb-title-meet"),
            _ => folio_i18n::tr_static!("onb-title-quill"),
        };
        let mut col = div().flex().flex_col().w_full().child(parts::title(t, title));
        if names.len() > 1 {
            let tabs = Segmented::new(SharedString::from(format!("onb-tabs-{}", step.key())), names.into_iter().map(|n| (n.into(), None)).collect(), tab).width(self.inner_w()).on_select(parts::select(cx, |this, i, cx| this.turn_to(i, cx)));
            col = col.child(div().flex().pt(t.space_2_5).child(tabs));
        }
        let shown = if let Turn::Out(old) = turn { old } else { tab };
        let pane = match step {
            Step::Look => self.look_pane(self.look_page(shown), t, cx),
            Step::Device => self.device_body(shown, t, cx),
            Step::Cloud => self.cloud_body(t, cx),
            Step::Meet => self.meet_body(shown, t, cx),
            _ => self.quill_body(shown, t, cx),
        };
        let (out_edge, in_edge) = self.edges();
        let pane = div().w_full().child(pane);
        let pane = match turn {
            Turn::Out(_) => leave(pane, replay_id("onb-pane-out", self.epoch), t, out_edge, px(24.)).into_any_element(),
            Turn::In => slide_in(pane, replay_id("onb-pane-in", self.epoch), t, in_edge, px(24.), Duration::from_millis(220)).into_any_element(),
            Turn::Still => pane.into_any_element(),
        };
        col.child(div().pt(t.space_4).child(pane)).children(self.error_line(t)).into_any_element()
    }

    pub(super) fn error_line(&self, t: &Tokens) -> Option<AnyElement> {
        self.error.clone().map(|e| fade_in(div().pt(t.space_3).child(parts::note(t, IconName::CircleAlert, t.danger, t.danger_text, e)), "onb-error", t).into_any_element())
    }

    /// What the large button says: it never promises what the step cannot do.
    fn next_label(&self, cx: &gpui::App) -> SharedString {
        if self.busy {
            return if self.step == Step::Resume { folio_i18n::tr_static!("onb-btn-checking") } else { folio_i18n::tr_static!("onb-btn-creating") }.into();
        }
        if turned(self.tab, self.tabs().len(), true).is_some() {
            return folio_i18n::tr_static!("common-continue").into();
        }
        match self.step {
            Step::Resume if self.resume == Some(Resume::AtKey) => folio_i18n::tr_static!("onb-btn-new-key").into(),
            Step::Protection if !self.encrypted => folio_i18n::tr_static!("onb-btn-create-notebook").into(),
            Step::Password => folio_i18n::tr_static!("onb-btn-create-notebook").into(),
            Step::Key if self.mode != Mode::FirstRun => folio_i18n::tr_static!("onb-btn-finish").into(),
            Step::Done => folio_i18n::tr_static!("onb-btn-open-notebook").into(),
            Step::Cloud => self.cloud_label(),
            Step::Meet => self.meeting_need(cx).button(),
            Step::Quill => self.quill_button(cx),
            _ => folio_i18n::tr_static!("common-continue").into(),
        }
    }

    fn foot(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (step, busy) = (self.step, self.busy);
        let in_import = step == Step::Import || (step == Step::Name && self.import_tab);
        let back = turned(self.tab, self.tabs().len(), false).is_some() || self.before().is_some();
        let no_password = step == Step::Resume && self.resume == Some(Resume::AtKey) && self.resume_pw.read(cx).value().is_empty();
        let quiet = |id: &'static str, label: &'static str| Button::new(id, label).ghost().disabled(busy);
        let skip = match step {
            Step::Key => Some(quiet("onb-skip", folio_i18n::tr_static!("onb-btn-not-now")).on_click(cx.listener(|this, _, _, cx| this.ask_skip_key(cx)))),
            Step::Look | Step::Device => Some(quiet("onb-asis", folio_i18n::tr_static!("onb-btn-as-is")).on_click(cx.listener(|this, _, _, cx| this.leave_as_is(cx)))),
            // (the account is there: nothing is left to skip)
            Step::Cloud if self.cloud_sync => None,
            Step::Cloud | Step::Meet | Step::Quill => Some(quiet("onb-asis", folio_i18n::tr_static!("onb-btn-not-now")).on_click(cx.listener(|this, _, _, cx| this.leave_as_is(cx)))),
            Step::Resume => Some(match self.resume {
                Some(Resume::BeforeNotebook) => quiet("onb-r-over", folio_i18n::tr_static!("onb-btn-start-over")).on_click(cx.listener(|this, _, _, cx| this.start_over(cx))),
                Some(Resume::AtKey) => quiet("onb-r-nokey", folio_i18n::tr_static!("onb-btn-no-key")).disabled(busy || no_password).on_click(cx.listener(|this, _, _, cx| this.open_skip_warning(cx))),
                _ => quiet("onb-r-enter", folio_i18n::tr_static!("onb-btn-enter-now")).on_click(cx.listener(|this, _, _, cx| this.finish(cx))),
            }),
            _ => None,
        };
        let next = (!in_import).then(|| {
            Button::new("onb-next", self.next_label(cx))
                .primary()
                .size(if self.phone.is_some() { ControlSize::Xl } else { ControlSize::Lg })
                .trailing_icon(IconName::ArrowRight)
                .busy(busy && !self.grown)
                .disabled(no_password || (!busy && !self.can_go_on(cx)))
                .on_click(cx.listener(|this, _, _, cx| this.next(cx)))
        });
        if self.phone.is_some() {
            // The big one takes the width, where the thumb is; the way back is only its arrow.
            let arrow = back.then(|| IconButton::new("onb-back", IconName::ArrowLeft).size(ControlSize::Xl).tooltip(folio_i18n::tr_static!("common-back")).disabled(busy).on_click(cx.listener(|this, _, _, cx| this.back(cx))));
            return div().flex().items_center().gap(t.space_1).children(arrow).children(skip.map(|s| s.size(ControlSize::Xl))).children(next.map(|n| n.wide())).into_any_element();
        }
        div()
            .flex()
            .items_center()
            .gap(t.space_1)
            .h(px(FOOT))
            .children(back.then(|| quiet("onb-back", folio_i18n::tr_static!("common-back")).icon(IconName::ArrowLeft).on_click(cx.listener(|this, _, _, cx| this.back(cx)))))
            .child(div().flex_1())
            .children(skip)
            .children(next)
            .into_any_element()
    }

    // -- the corner of the window -------------------------------------------------------------------

    /// Top right: the way out (not in the first use) and the downloads that go on.
    pub(super) fn corner(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let can_cancel = (self.can_cancel && self.created.is_none() && !self.busy) || self.mode == Mode::Replay;
        let trash = self.mode == Mode::NewNotebook && self.step == Step::Name && self.created.is_none() && !self.busy;
        let out = div()
            .flex()
            .gap(t.space_2)
            .children(trash.then(|| Button::new("onb-trash", folio_i18n::tr_static!("onb-btn-notebook-trash")).outline().sm().icon(IconName::Trash2).on_click(cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::NotebookTrash)))))
            .children(can_cancel.then(|| Button::new("onb-cancel", if self.mode == Mode::Replay { folio_i18n::tr_static!("common-close") } else { folio_i18n::tr_static!("common-cancel") }).outline().sm().icon(IconName::X).on_click(cx.listener(|this, _, _, cx| this.close(cx)))));
        div().absolute().top(t.space_4).right(t.space_4).flex().flex_col().items_end().gap(t.space_2).children(self.language_picker(t, cx)).child(out).children(self.meeting_pill(t, cx)).children(self.quill_pill(t, cx)).into_any_element()
    }

    pub(super) fn pill(&self, t: &Tokens, id: &'static str, p: Pill, action: Option<AnyElement>) -> AnyElement {
        let (icon, color) = match p.state {
            PillState::Running(_) => (IconName::Download, t.accent_text),
            PillState::Done => (IconName::CircleCheck, t.success),
            PillState::Stopped => (IconName::TriangleAlert, t.warning),
        };
        let bar = match p.state {
            PillState::Running(f) => Some(ProgressBar::new(f).tone(Tone::Accent).animated(SharedString::from(format!("{id}-bar")))),
            _ => None,
        };
        let el = div()
            .id(id)
            .w(px(268.))
            .flex()
            .flex_col()
            .gap(t.space_1_5)
            .px(t.space_3)
            .py(t.space_2)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .shadow(t.shadow_raised())
            .text_size(t.text_meta)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(Icon::new(icon).size(t.icon_sm).color(color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(p.title))
                            .children((!p.detail.is_empty()).then(|| div().text_size(t.text_2xs).text_color(t.text_muted).child(p.detail))),
                    )
                    .children(action),
            )
            .children(bar);
        slide_in(el, SharedString::from(format!("{id}-in")), t, Edge::Right, px(24.), Duration::from_millis(240)).into_any_element()
    }
}
