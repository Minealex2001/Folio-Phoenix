//! «Ayuda», beside the transcript while the meeting is recorded (`quill/live_help.rs`).

use folio_i18n::{tr, tr_static};
use folio_ui::motion::{Edge, fade_in, replay_id, slide_in};
use folio_ui::primitives::{Button, Checkbox, IconButton};
use folio_ui::{Icon, IconName, Tokens};
use gpui::prelude::*;
use gpui::{AnyElement, Context, SharedString, div, px};

use super::{MeetingEvent, MeetingPage};
use crate::quill::live_help::HelpCmd;

impl MeetingPage {
    /// «Transcripción | Ayuda» while recording.
    pub(super) fn help_switch(&self, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity();
        folio_ui::forms::Segmented::new("meeting-help", vec![(tr_static!("meet-page-transcript").into(), None), (tr_static!("meet-page-help").into(), None)], self.help_tab as usize)
            .on_select(move |i, _, cx| {
                me.update(cx, |this, cx| {
                    this.help_tab = i == 1;
                    cx.notify();
                })
            })
            .into_any_element()
    }

    pub(super) fn help_body(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let h = &self.quill.help;
        let today = crate::clock::Clock::now().today();
        let quiet = |s: String| div().text_size(t.text_sm).text_color(t.text_muted).child(s);
        let title = |s: &'static str| div().flex_1().min_w_0().font_family(t.title_family()).text_size(t.text_xl).text_color(t.text_strong).child(s);
        let card = || div().w_full().flex().flex_col().gap(t.space_2).p(t.space_3).rounded(t.radius_md).border_1().border_color(t.border).bg(t.surface).text_size(t.text_md).text_color(t.text);

        // suggestions
        let ask = if self.quill.ask_off {
            None
        } else if !self.quill.configured {
            Some(Button::new("help-setup", tr_static!("meet-page-help-setup")).sm().outline().on_click(cx.listener(|_, _, _, cx| cx.emit(MeetingEvent::QuillSetup))))
        } else {
            let label = if h.running { tr_static!("meet-page-help-thinking") } else if h.asked { tr_static!("meet-page-help-more") } else { tr_static!("meet-page-help-ask") };
            Some(Button::new("help-ask", label).sm().outline().icon(IconName::Sparkles).disabled(h.running).on_click(cx.listener(|_, _, _, cx| cx.emit(MeetingEvent::Help(HelpCmd::Ask)))))
        };
        let mut sug = div().flex().flex_col().gap(t.space_2).child(div().flex().items_center().gap(t.space_2).child(title(tr_static!("meet-page-help-suggestions"))).children(ask));
        sug = if self.quill.ask_off {
            sug.child(quiet(tr!("meet-page-ask-off")))
        } else if let Some(e) = &h.failed {
            sug.child(div().text_size(t.text_sm).text_color(t.danger_text).child(e.clone()))
        } else if h.suggestions.is_empty() {
            sug.child(quiet(if h.asked && !h.running { tr!("meet-page-help-nothing") } else { tr!("meet-page-help-what") }))
        } else {
            sug.children(h.suggestions.iter().enumerate().map(|(i, s)| {
                slide_in(
                    card().child(div().flex().items_start().gap(t.space_2_5).child(div().flex_none().pt(px(2.)).child(Icon::new(IconName::MessageSquare).size(t.icon_md).color(t.accent_text))).child(div().flex_1().min_w_0().child(s.clone()))),
                    replay_id(SharedString::from(format!("help-sug-{i}")), h.epoch),
                    t,
                    Edge::Bottom,
                    px(6. + 4. * i as f32),
                    t.motion_slow,
                )
            }))
        };

        // commitments
        let mut com = div().flex().flex_col().gap(t.space_2).child(title(tr_static!("meet-page-help-commitments")));
        if h.commitments.is_empty() {
            com = com.child(quiet(tr!("meet-page-help-commitments-none")));
        }
        for (i, (c, made)) in h.commitments.iter().enumerate() {
            let day = c.due.as_deref().map(|d| crate::clock::due_label(d, today));
            let facts: Vec<String> = [c.assignee.clone(), day.map(|d| d.to_string()), c.at_ms.map(folio_core::meeting::clock)].into_iter().flatten().collect();
            let end: AnyElement = if *made {
                fade_in(div().flex().items_center().gap(t.space_1).text_size(t.text_sm).text_color(t.accent_text).child(Icon::new(IconName::Check).size(t.icon_sm).color(t.accent_text)).child(tr_static!("meet-page-task-created")), SharedString::from(format!("help-made-{i}")), t).into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1)
                    .child(IconButton::new(("help-drop", i), IconName::X).sm().tooltip(tr_static!("meet-page-help-drop")).on_click(cx.listener(move |_, _, _, cx| cx.emit(MeetingEvent::Help(HelpCmd::Drop(i))))))
                    .child(Button::new(("help-task", i), tr_static!("meet-page-create-task")).sm().outline().on_click(cx.listener(move |_, _, _, cx| cx.emit(MeetingEvent::Help(HelpCmd::Task(i))))))
                    .into_any_element()
            };
            com = com.child(slide_in(
                card().child(c.title.clone()).child(div().flex().items_center().gap(t.space_2).child(div().flex_1().min_w_0().truncate().text_size(t.text_sm).text_color(t.text_muted).child(facts.join(" · "))).child(end)),
                SharedString::from(format!("help-com-{}", c.title)),
                t,
                Edge::Bottom,
                t.space_2,
                t.motion_slow,
            ));
        }

        // the agenda of the page
        let mut plan = div().flex().flex_col().gap(t.space_1).child(title(tr_static!("cal-meet-agenda")));
        if self.quill.agenda.is_empty() {
            plan = plan.child(quiet(tr!("meet-page-help-agenda-none")));
        }
        for (i, (id, text, done)) in self.quill.agenda.iter().enumerate() {
            let b = id.clone();
            plan = plan.child(
                folio_ui::tap(SharedString::from(format!("help-point-{i}")))
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(t.space_2_5)
                    .px(t.space_1)
                    .py(t.space_1_5)
                    .rounded(t.radius_sm)
                    .cursor_pointer()
                    .text_size(t.text_md)
                    .text_color(if *done { t.text_faint } else { t.text })
                    .child(Checkbox::new(SharedString::from(format!("help-point-box-{i}")), *done))
                    .child(div().flex_1().min_w_0().child(text.clone()))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(MeetingEvent::Help(HelpCmd::Tick(b.clone()))))),
            );
        }
        fade_in(
            div().id("meeting-help-body").flex_1().min_h_0().w_full().overflow_y_scroll().child(div().flex().flex_col().gap(t.space_6).px(t.space_4).pt(t.space_2).pb(t.space_6).child(sug).child(com).child(plan)),
            "meeting-help-in",
            t,
        )
        .into_any_element()
    }
}
