//! «Quién habló»: how long each one talked, their questions and their longest turn, from the transcript.

use folio_core::meeting::talk;
use folio_ui::Tokens;
use folio_ui::motion::{fade_in, replay_id};
use gpui::prelude::*;
use gpui::{AnyElement, div, px, relative};

use super::MeetingPage;
use crate::meetings_ui::{speaker_chip, speaker_colors};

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
                            .child(div().flex_none().text_size(t.text_sm).text_color(t.text_strong).child(x.much())),
                    )
                    .child(div().w_full().h(px(6.)).rounded_full().bg(t.chip).child(div().h_full().w(relative(x.share.max(0.01))).rounded_full().bg(color)))
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child(x.facts())),
            );
        }
        vec![
            self.section_title(t, folio_i18n::tr_static!("meet-page-talk"), None, None),
            fade_in(card, replay_id("meet-talk", l.len()), t).into_any_element(),
        ]
    }
}
