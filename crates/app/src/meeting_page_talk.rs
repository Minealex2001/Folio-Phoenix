//! «Quién habló»: how long each one talked, their questions and their longest turn, from the transcript.

use folio_core::meeting::{Talk, clock, talk};
use folio_i18n::tr;
use folio_ui::Tokens;
use folio_ui::motion::{fade_in, replay_id};
use gpui::prelude::*;
use gpui::{AnyElement, div, px, relative};

use super::MeetingPage;
use crate::meetings_ui::{speaker_chip, speaker_colors};

/// The figures under a name: those there are.
fn facts(x: &Talk) -> String {
    let mut f = vec![tr!("meet-page-talk-turns", count = x.turns as i64)];
    f.extend(x.longest_ms.filter(|_| x.turns > 1).map(|ms| tr!("meet-page-talk-longest", time = clock(ms))));
    f.extend((x.questions > 0).then(|| tr!("meet-page-talk-questions", count = x.questions as i64)));
    f.extend(x.pace().map(|n| tr!("meet-page-talk-pace", count = n as i64)));
    f.join(" · ")
}

impl MeetingPage {
    /// Nothing with one voice: there is nothing to compare.
    pub(super) fn talk_section(&self, t: &Tokens) -> Vec<AnyElement> {
        let Some(m) = self.meeting.as_ref() else { return Vec::new() };
        let l = talk(&m.segments);
        if l.len() < 2 {
            return Vec::new();
        }
        let speakers = m.speakers();
        let colors = speaker_colors(t, &speakers);
        let mut card = self.card(t).gap(t.space_4);
        for x in &l {
            let color = speakers.iter().position(|s| *s == x.speaker).and_then(|k| colors.get(k).copied()).unwrap_or(t.text_faint);
            let share = tr!("meet-page-talk-share", pct = (x.share * 100.).round() as i64);
            let much = x.ms.map_or(share.clone(), |ms| format!("{} · {share}", clock(ms)));
            card = card.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(t.space_1_5)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(t.space_3)
                            .child(div().min_w_0().flex().overflow_hidden().child(speaker_chip(t, &x.speaker, color)))
                            .child(div().flex_none().text_size(t.text_sm).text_color(t.text_strong).child(much)),
                    )
                    .child(div().w_full().h(px(6.)).rounded_full().bg(t.chip).child(div().h_full().w(relative(x.share.max(0.01))).rounded_full().bg(color)))
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child(facts(x))),
            );
        }
        vec![
            self.section_title(t, folio_i18n::tr_static!("meet-page-talk"), None, None),
            fade_in(card, replay_id("meet-talk", l.len()), t).into_any_element(),
        ]
    }
}
