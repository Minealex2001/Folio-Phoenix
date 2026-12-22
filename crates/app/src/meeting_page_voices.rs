//! «Voces conocidas» on the meeting page (mockup `crates/ui/mockup/reuniones/voces/`, sections 1, 2 and 5): the
//! «Voces» card over the transcript, the speakers' chips in their three states (recognised, «¿Marta Gil?» to
//! confirm, «Hablante N»), «Recordar esta voz» in the rename menu and the names arriving after processing. A child
//! module of `meeting_page.rs` (it reads the page's fields); the store work is done by the app (`voices.rs`).

use std::time::{Duration, Instant};

use folio_meeting::proto::is_generic_speaker;
use folio_store::{MeetingVoice, VOICE_KNOWN, VOICE_PROPOSED, VOICE_SHORT};
use folio_ui::motion::{Edge, pulse, replay_id, slide_in, stagger};
use folio_ui::prelude::*;
use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px};

use super::{MeetingEvent, MeetingPage, Pop};
use crate::meeting_live::{Live, VoicesStep};
use crate::meetings_ui::speaker_colors;

/// «Reconociendo voces conocidas…» stays this long before the names come in (not with «Reducir movimiento»).
const ARRIVE_WAIT: Duration = Duration::from_millis(700);
/// The names' entrance: one line after another.
const ARRIVE_STEP: Duration = Duration::from_millis(45);
const ARRIVE_DUR: Duration = Duration::from_millis(400);
/// After this, a chip shown again does not replay its entrance.
const ARRIVE_KEEP: Duration = Duration::from_millis(1_800);

/// How a speaker of the card stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    /// Named by its voice, without asking.
    Recognised,
    /// «¿Es Marta Gil?».
    Proposed,
    /// Named by hand or confirmed, its voice remembered.
    Confirmed,
    /// Named by hand, not remembered.
    Named,
    /// «Hablante N».
    Unnamed,
}

fn look(r: &MeetingVoice) -> Look {
    if r.state == VOICE_PROPOSED && r.voice_name.is_some() && is_generic_speaker(&r.label) {
        Look::Proposed
    } else if is_generic_speaker(&r.label) {
        Look::Unnamed
    } else if r.state == VOICE_KNOWN {
        Look::Recognised
    } else if r.voice_id.is_some() {
        Look::Confirmed
    } else {
        Look::Named
    }
}

/// «Ana» for «Ana Ruiz», unless another of `all` has the same first name.
fn short_name(name: &str, all: &[String]) -> String {
    let first = name.split_whitespace().next().unwrap_or(name);
    let clash = all.iter().filter(|o| o.split_whitespace().next() == Some(first)).count() > 1;
    if clash { name.to_string() } else { first.to_string() }
}

impl MeetingPage {
    /// The app gives the speakers' voices of the meeting shown (after it opens, a change, or the recognition).
    pub fn set_voices(&mut self, v: crate::voices::PageVoices, cx: &mut Context<Self>) {
        if v.meeting != self.voices.meeting {
            self.voices_unfold = None;
            self.voice_arrive = None;
            self.remember = crate::meeting_prefs::get(cx).voices_remember;
        }
        let reduce = folio_ui::tokens(cx).reduce_motion;
        if v.arriving && v.rows.iter().any(|r| look(r) == Look::Recognised) {
            self.voice_epoch += 1;
            if !reduce {
                self.voice_arrive = Some(Instant::now() + ARRIVE_WAIT);
                cx.spawn(async move |this, cx| {
                    for wait in [ARRIVE_WAIT, ARRIVE_KEEP] {
                        cx.background_executor().timer(wait).await;
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            return;
                        }
                    }
                })
                .detach();
            }
        }
        if self.voices != v {
            self.voices = v;
            cx.notify();
        }
    }

    /// Lines labelled `from` take `to` (an undone naming): saved like any rename, without telling the voices.
    pub fn rename_lines(&mut self, from: &str, to: &str, cx: &mut Context<Self>) {
        let Some(mut b) = self.block.clone() else { return };
        if crate::meeting::rename_speaker(&mut b, from, to) {
            self.set_block_and_save(b, cx);
        }
    }

    fn voice_row(&self, label: &str) -> Option<(usize, &MeetingVoice)> {
        self.voices.rows.iter().enumerate().find(|(_, r)| r.label == label)
    }

    /// The rename menu offers «Recordar esta voz» for this speaker.
    pub(super) fn can_remember(&self, label: &str, cx: &gpui::App) -> bool {
        crate::meeting_prefs::get(cx).voices_recognise && self.voice_row(label).is_some_and(|(_, r)| r.state != VOICE_SHORT && !r.vector.is_empty())
    }

    /// Lines labelled `old` were renamed `new` (by hand, a card name, a merge or Quill's names): the voices follow.
    pub(super) fn voice_renamed(&mut self, old: &str, new: &str, cx: &mut Context<Self>) {
        let remember = self.remember && self.can_remember(old, cx);
        let Some(ix) = self.voices.rows.iter().position(|r| r.label == old) else {
            if !self.voices.rows.is_empty() {
                cx.emit(MeetingEvent::VoiceRelabel { old: old.to_string(), new: new.to_string() });
            }
            return;
        };
        // (shown at once; the app gives the rows again when the store has it)
        let speaker = self.voices.rows[ix].speaker.clone();
        self.voices.rows[ix].label = new.to_string();
        if is_generic_speaker(new) || folio_meeting::proto::is_you(new) {
            // merged into another «Hablante N» (or the microphone): not a name for a voice
            cx.emit(MeetingEvent::VoiceRelabel { old: old.to_string(), new: new.to_string() });
        } else {
            self.voices.rows[ix].state = if remember { folio_store::VOICE_NAMED.into() } else { self.voices.rows[ix].state.clone() };
            cx.emit(MeetingEvent::VoiceNamed { speaker, name: new.to_string(), remember });
        }
        cx.notify();
    }

    /// «Sí» on «¿Es Marta Gil?».
    fn voice_confirm(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(r) = self.voices.rows.get(ix).cloned() else { return };
        let (Some(id), Some(name)) = (r.voice_id, r.voice_name.clone()) else { return };
        self.rename_lines(&r.label, &name, cx);
        self.voices.rows[ix].label = name;
        self.voices.rows[ix].state = folio_store::VOICE_NAMED.into();
        cx.emit(MeetingEvent::VoiceConfirm { speaker: r.speaker, voice_id: id });
        cx.notify();
    }

    /// «No» on a proposal, «No es Ana» on a recognised speaker: back to «Hablante N».
    fn voice_reject(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(r) = self.voices.rows.get(ix).cloned() else { return };
        self.pop = Pop::None;
        if r.label != r.speaker {
            self.rename_lines(&r.label, &r.speaker, cx);
        }
        self.voices.rows[ix].label = r.speaker.clone();
        self.voices.rows[ix].state = folio_store::VOICE_NEW.into();
        self.voices.rows[ix].voice_id = None;
        self.voices.rows[ix].voice_name = None;
        cx.emit(MeetingEvent::VoiceReject { speaker: r.speaker });
        cx.notify();
    }

    /// ▶ of a speaker: its few seconds from the meeting's audio (again: stop).
    fn play_voice_sample(&mut self, speaker: &str, from: i64, to: i64, cx: &mut Context<Self>) {
        if self.voice_play.as_ref().is_some_and(|(s, ..)| s == speaker) {
            self.voice_play = None;
            if let Some(p) = self.player.as_ref() {
                p.pause();
            }
            cx.notify();
            return;
        }
        let Some(p) = self.player.as_ref() else { return };
        p.seek_ms(from);
        let playing = p.is_playing();
        self.voice_play = Some((speaker.to_string(), from, to));
        if !playing {
            self.toggle_play(cx);
        }
        cx.notify();
    }

    /// While playing: a speaker's sample stops at its end (or when playback stopped some other way).
    pub(super) fn voice_sample_tick(&mut self) {
        let Some((_, _, to)) = self.voice_play else { return };
        match self.player.as_ref() {
            Some(p) if p.is_playing() && p.position_ms() < to => {}
            Some(p) => {
                p.pause();
                self.voice_play = None;
            }
            None => self.voice_play = None,
        }
    }

    /// The names are not shown yet («Reconociendo voces conocidas…»).
    fn names_waiting(&self) -> bool {
        self.voice_arrive.is_some_and(|at| Instant::now() < at)
    }

    /// The names are coming in (their entrance plays).
    fn names_arriving(&self) -> bool {
        self.voice_arrive.is_some_and(|at| Instant::now() < at + ARRIVE_KEEP)
    }

    /// A speaker's chip (header, transcript): «¿Marta Gil?» outlined while it waits for «Sí», the engine's label while
    /// the recognised names have not arrived, and the name fading in when they do.
    pub(super) fn voice_chip(&self, t: &folio_ui::Tokens, label: &str, color: gpui::Hsla, ix: usize) -> gpui::Div {
        let Some((k, r)) = self.voice_row(label) else { return crate::meetings_ui::speaker_chip(t, label, color) };
        match look(r) {
            Look::Proposed => {
                let name = r.voice_name.clone().unwrap_or_default();
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space_1_5)
                    .px(t.space_2)
                    .py(px(0.))
                    .rounded(t.radius_full)
                    .border_1()
                    .border_color(color)
                    .text_color(folio_ui::mix(color, t.text_strong, 0.7))
                    .text_size(t.text_xs)
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(div().size(px(6.)).rounded_full().border_1().border_color(color))
                    .child(SharedString::from(folio_i18n::tr!("meet-page-voices-maybe", name = name.as_str())))
            }
            Look::Recognised if self.names_waiting() => crate::meetings_ui::speaker_chip(t, &r.speaker, color),
            Look::Recognised if self.names_arriving() => {
                let chip = crate::meetings_ui::speaker_chip(t, "", color);
                chip.child(stagger(div().child(SharedString::from(label.to_string())), replay_id(SharedString::from(format!("vc-arr-{ix}")), self.voice_epoch), t, k, ARRIVE_STEP, ARRIVE_DUR))
            }
            _ => crate::meetings_ui::speaker_chip(t, label, color),
        }
    }

    /// The names under «Reconocer voces conocidas» once it is done, coming in one by one.
    pub(super) fn voices_step_names(&self, t: &folio_ui::Tokens, l: &Live) -> Option<AnyElement> {
        let VoicesStep::Done(a) = &l.voices else { return None };
        let names: Vec<&str> = a.iter().filter_map(|x| if let folio_meeting::voices::Verdict::Known { name, .. } = &x.verdict { Some(name.as_str()) } else { None }).collect();
        if names.is_empty() {
            return None;
        }
        let all: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        let colors = speaker_colors(t, &all);
        Some(
            div()
                .flex()
                .flex_wrap()
                .gap(t.space_1_5)
                .children(names.iter().enumerate().map(|(i, n)| stagger(crate::meetings_ui::speaker_chip(t, n, colors[i]), replay_id("proc-voice", i), t, i, ARRIVE_STEP, ARRIVE_DUR)))
                .into_any_element(),
        )
    }

    /// «Reconocer voces está apagado»: in place of the card, for a meeting with unnamed speakers.
    fn voices_off_line(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let line = div()
            .mx(t.space_4)
            .flex()
            .flex_col()
            .gap(t.space_1)
            .px(t.space_3)
            .py(t.space_2)
            .rounded(t.radius_md)
            .border_1()
            .border_dashed()
            .border_color(t.border)
            .text_size(t.text_sm)
            .text_color(t.text_muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(Icon::new(IconName::Activity).size(t.icon_sm).color(t.text_faint))
                    .child(div().flex_1().min_w_0().child(folio_i18n::tr!("meet-page-voices-off"))),
            )
            .child(div().flex().child(Button::new("voices-turn-on", folio_i18n::tr!("meet-page-voices-turn-on")).ghost().sm().on_click(cx.listener(|_, _, _, cx| cx.emit(MeetingEvent::VoicesTurnOn)))));
        slide_in(line, "voices-off-in", t, Edge::Top, px(6.), t.motion_base).into_any_element()
    }

    /// What goes over the transcript about the speakers' voices: the card, the «apagado» line, or nothing.
    pub(super) fn voices_card(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.meeting.as_ref()?;
        let speakers = m.speakers();
        let prefs = crate::meeting_prefs::get(cx);
        if self.voices.rows.is_empty() || self.voices.meeting != self.block.as_ref().map(|b| b.id.as_str()).unwrap_or_default() {
            // a meeting recorded with recognition off (none recorded before this existed either)
            let unnamed = speakers.iter().any(|s| is_generic_speaker(s));
            return (unnamed && !prefs.voices_recognise && prefs.speakers).then(|| self.voices_off_line(t, cx));
        }
        let rows = &self.voices.rows;
        let looks: Vec<Look> = rows.iter().map(look).collect();
        let all_named = looks.iter().all(|l| !matches!(l, Look::Proposed | Look::Unnamed));
        let open = self.voices_unfold.unwrap_or(!all_named);
        let waiting = self.names_waiting();
        let known = looks.iter().filter(|l| matches!(l, Look::Recognised | Look::Confirmed)).count();
        let unnamed = looks.iter().filter(|l| **l == Look::Unnamed).count();
        let sub = if waiting {
            folio_i18n::tr!("meet-page-voices-recognising")
        } else if all_named {
            folio_i18n::tr!("meet-page-voices-all-named")
        } else if looks.iter().any(|l| matches!(l, Look::Recognised | Look::Proposed)) {
            folio_i18n::tr!("meet-page-voices-recognised-of", known = known as i64, total = rows.len() as i64)
        } else if known > 0 || looks.contains(&Look::Named) {
            folio_i18n::tr!("meet-page-voices-named-of", named = (rows.len() - unnamed) as i64, total = rows.len() as i64)
        } else {
            let n = folio_i18n::tr!("meet-page-voices-unnamed", count = unnamed as i64);
            if speakers.iter().any(|s| folio_meeting::proto::is_you(s)) { folio_i18n::tr!("meet-page-voices-you-mic", n = n.as_str()) } else { n }
        };
        let colors = speaker_colors(t, &speakers);
        let color_of = |label: &str| speakers.iter().position(|s| s == label).map(|k| colors[k]).unwrap_or(t.text_muted);
        let head = folio_ui::tap("voices-head")
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_3)
            .py(t.space_2)
            .cursor_pointer()
            .child(pulse_if(waiting, Icon::new(IconName::Activity).size(t.icon_sm).color(t.accent), t))
            .child(div().flex_none().font_weight(gpui::FontWeight::SEMIBOLD).text_size(t.text_sm).text_color(t.text_strong).child(folio_i18n::tr!("meet-page-voices-title")))
            .child(div().flex_1().min_w_0().truncate().text_size(t.text_xs).text_color(t.text_muted).child(SharedString::from(sub)))
            .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size(t.icon_sm).color(t.text_faint))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.voices_unfold = Some(!open);
                this.voice_epoch += 1;
                cx.notify();
            }));
        let mut card = div().mx(t.space_4).flex().flex_col().rounded(t.radius_md).border_1().border_color(t.border).bg(t.surface).overflow_hidden().child(head);
        if !open {
            // folded: one line with the names
            let names = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(t.space_1_5)
                .px(t.space_3)
                .pb(t.space_2)
                .when(all_named, |d| d.child(Icon::new(IconName::CircleCheck).size(t.icon_sm).color(t.accent)))
                .children(rows.iter().enumerate().map(|(i, r)| self.voice_chip(t, &r.label, color_of(&r.label), 10_000 + i)));
            card = card.child(slide_in(names, replay_id("voices-fold", self.voice_epoch), t, Edge::Top, px(4.), t.motion_base));
        } else if waiting {
            card = card.child(
                div()
                    .px(t.space_3)
                    .pb(t.space_3)
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .text_size(t.text_sm)
                    .text_color(t.text_muted)
                    .child(pulse(div().flex_none().child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.accent)), "voices-wait", t, 0.35))
                    .child(folio_i18n::tr!("meet-page-voices-comparing")),
            );
        } else {
            let shares = crate::meeting::speaker_shares(self.segments());
            let mut list = div().flex().flex_col();
            for (i, r) in rows.iter().enumerate() {
                let share = shares.iter().find(|(s, _)| *s == r.label).map(|x| x.1).unwrap_or(0.);
                let row = self.voice_card_row(t, i, r, looks[i], color_of(&r.label), share, &speakers, cx);
                // a row that changes state comes in again with its new look
                list = list.child(stagger(row, replay_id(SharedString::from(format!("voice-row-{i}-{:?}", looks[i])), self.voice_epoch), t, i, Duration::from_millis(35), t.motion_base));
            }
            card = card.child(list).child(self.voices_footer(t, prefs.voices_recognise, cx));
        }
        let card = slide_in(card, "voices-card-in", t, Edge::Top, px(6.), t.motion_base);
        let legend = (open && !waiting && looks.iter().any(|l| matches!(l, Look::Recognised | Look::Proposed))).then(|| {
            let dot = |filled: bool| div().w(px(14.)).h(px(8.)).rounded_full().when(filled, |d| d.bg(t.chip)).when(!filled, |d| d.border_1().border_color(t.text_faint));
            div()
                .mx(t.space_4)
                .px(t.space_1)
                .flex()
                .items_center()
                .gap(t.space_3)
                .text_size(t.text_xs)
                .text_color(t.text_faint)
                .child(div().flex().items_center().gap(t.space_1).child(dot(true)).child(folio_i18n::tr!("meet-page-voices-legend-known")))
                .child(div().flex().items_center().gap(t.space_1).child(dot(false)).child(folio_i18n::tr!("meet-page-voices-legend-confirm")))
                .child(div().flex().items_center().gap(t.space_1).child(dot(true).opacity(0.5)).child(folio_i18n::tr!("meet-page-voices-legend-unnamed")))
        });
        Some(div().flex().flex_col().gap(t.space_2).child(card).children(legend).into_any_element())
    }

    #[allow(clippy::too_many_arguments)]
    fn voice_card_row(&self, t: &folio_ui::Tokens, i: usize, r: &MeetingVoice, lk: Look, color: gpui::Hsla, share: f32, speakers: &[String], cx: &mut Context<Self>) -> gpui::Div {
        let label = r.label.clone();
        let status: Option<(bool, String)> = match lk {
            Look::Recognised => Some((true, folio_i18n::tr!("meet-page-voices-st-recognised"))),
            Look::Confirmed => Some((true, folio_i18n::tr!("meet-page-voices-st-confirmed"))),
            Look::Named => Some((false, folio_i18n::tr!("meet-page-voices-st-named"))),
            Look::Unnamed if r.state == VOICE_SHORT => Some((false, folio_i18n::tr!("meet-page-voices-st-short"))),
            Look::Unnamed if self.voices.saved > 0 => Some((false, folio_i18n::tr!("meet-page-voices-st-new"))),
            Look::Unnamed => Some((false, folio_i18n::tr!("meet-page-voices-st-unnamed"))),
            Look::Proposed => None,
        };
        let has_audio = self.player.is_some() && matches!(self.audio, super::AudioState::Ready);
        let playing = self.voice_play.as_ref().is_some_and(|(s, ..)| *s == r.speaker);
        let sample = r.sample.filter(|(a, b)| b > a);
        let play: AnyElement = {
            let speaker = r.speaker.clone();
            let b = IconButton::new(SharedString::from(format!("voice-play-{i}")), if playing { IconName::Pause } else { IconName::Play })
                .sm()
                .selected(playing)
                .disabled(sample.is_none() || !has_audio)
                .tooltip(match (sample.is_some(), has_audio) {
                    (false, _) => folio_i18n::tr!("meet-page-voices-tip-nosample"),
                    (true, false) if self.meeting.as_ref().is_some_and(|m| m.audio.is_none()) => folio_i18n::tr!("meet-page-voices-tip-deleted"),
                    (true, false) if self.audio == super::AudioState::Elsewhere => folio_i18n::tr!("meet-page-audio-elsewhere"),
                    (true, false) if matches!(self.audio, super::AudioState::Error(_)) => folio_i18n::tr!("meet-page-voices-tip-error"),
                    (true, false) => folio_i18n::tr!("meet-page-voices-tip-loading"),
                    _ if playing => folio_i18n::tr!("meet-page-voices-tip-stop"),
                    _ => folio_i18n::tr!("meet-page-voices-tip-listen"),
                });
            let b = match sample {
                Some((from, to)) => b.on_click(cx.listener(move |this, _, _, cx| this.play_voice_sample(&speaker, from, to, cx))),
                None => b,
            };
            let bars = playing.then(|| {
                let (from, to) = sample.unwrap_or((0, 1));
                let pos = self.player.as_ref().map(|p| p.position_ms()).unwrap_or(from);
                let f = ((pos - from) as f32 / (to - from).max(1) as f32).clamp(0., 1.);
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1)
                    .child(pulse(div().flex_none().child(Icon::new(IconName::Activity).size(t.icon_sm).color(t.accent)), "voice-bars", t, 0.4))
                    .child(div().w(px(28.)).h(px(3.)).rounded_full().bg(t.border_subtle).child(div().h_full().w(px(28. * f)).rounded_full().bg(t.accent)))
            });
            div().flex().items_center().gap(t.space_1).children(bars).child(b).into_any_element()
        };
        let menu = matches!(lk, Look::Recognised | Look::Confirmed | Look::Named).then(|| {
            let speaker = r.speaker.clone();
            IconButton::new(SharedString::from(format!("voice-more-{i}")), IconName::Ellipsis).sm().tooltip(folio_i18n::tr!("common-more")).on_click(cx.listener(move |this, _, _, cx| {
                this.pop = if this.pop == Pop::VoiceMenu(speaker.clone()) { Pop::None } else { Pop::VoiceMenu(speaker.clone()) };
                cx.notify();
            }))
        });
        let top = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .child(self.voice_chip(t, &label, color, 20_000 + i))
            .children(status.map(|(icon, s)| {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(t.space_1)
                    .text_size(t.text_xs)
                    .text_color(t.text_muted)
                    .when(icon, |d| d.child(Icon::new(IconName::Activity).size(t.icon_xs).color(t.accent)))
                    .child(div().truncate().child(SharedString::from(s)))
            }))
            .when(lk == Look::Proposed, |d| d.child(div().flex_1()))
            .child(play)
            .child(div().w(px(34.)).flex_none().text_right().font_family(t.mono.clone()).text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(format!("{} %", (share * 100.).round() as i32))))
            .children(menu);
        let mut row = div().relative().flex().flex_col().gap(t.space_2).px(t.space_3).py(t.space_2).border_t_1().border_color(t.border_subtle);
        if lk == Look::Proposed {
            row = row.bg(t.accent_soft);
        }
        row = row.child(top);
        match lk {
            Look::Proposed => {
                let name = r.voice_name.clone().unwrap_or_default();
                row = row
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_2)
                            .text_size(t.text_sm)
                            .text_color(t.text_secondary)
                            .child(Icon::new(IconName::Activity).size(t.icon_sm).color(t.accent))
                            .child(div().flex().flex_1().min_w_0().gap(t.space_1).child(folio_i18n::tr!("meet-page-voices-is-it")).child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).child(SharedString::from(folio_i18n::tr!("meet-page-voices-is-it-name", name = name.as_str())))))
                            .child(Button::new(SharedString::from(format!("voice-yes-{i}")), folio_i18n::tr!("meet-page-voices-yes")).outline().sm().icon(IconName::Check).on_click(cx.listener(move |this, _, _, cx| this.voice_confirm(i, cx))))
                            .child(Button::new(SharedString::from(format!("voice-no-{i}")), folio_i18n::tr!("meet-page-voices-no")).ghost().sm().on_click(cx.listener(move |this, _, _, cx| this.voice_reject(i, cx)))),
                    )
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child(folio_i18n::tr!("meet-page-voices-close-match")));
            }
            Look::Unnamed => {
                // the event's people not used yet, a click away; «Otro…» opens the rename menu
                let free: Vec<String> = self.attendees.iter().filter(|a| !speakers.contains(a)).cloned().collect();
                let mut names = div().flex().flex_wrap().gap(t.space_1_5);
                for (j, a) in free.iter().enumerate() {
                    let me = cx.entity();
                    let (from, to) = (label.clone(), a.clone());
                    names = names.child(Chip::new(short_name(a, &free)).icon(IconName::User).on_click(SharedString::from(format!("voice-ppl-{i}-{j}")), move |_, _, app| {
                        me.update(app, |this, cx| this.rename_to(&from, &to, cx));
                    }));
                }
                let me = cx.entity();
                let l2 = label.clone();
                names = names.child(Chip::new(folio_i18n::tr!("meet-page-voices-other")).icon(IconName::Pencil).on_click(SharedString::from(format!("voice-other-{i}")), move |_, window, app| {
                    me.update(app, |this, cx| {
                        this.pop = if this.pop == Pop::VoiceRename(l2.clone()) { Pop::None } else { Pop::VoiceRename(l2.clone()) };
                        this.rename.update(cx, |f, cx| {
                            f.set_value(&l2, cx);
                            f.select_all(cx);
                        });
                        if this.pop != Pop::None {
                            this.rename.update(cx, |f, cx| f.focus(window, cx));
                        }
                        cx.notify();
                    })
                }));
                row = row.child(names);
            }
            _ => {}
        }
        if self.pop == Pop::VoiceRename(label.clone()) {
            // (absolute: an extra child in flow would add the row's gap and make it grow)
            row = row.child(div().absolute().top_full().mt(px(-26.)).left(t.space_3).child(self.speaker_pop(t, &label, 1_000 + i, speakers, "pop-voice-rename", cx)));
        }
        if self.pop == Pop::VoiceMenu(r.speaker.clone()) {
            let mut p = self.popover(t, "pop-voice-menu", 220.);
            if let (Some(_), Some(name)) = (r.voice_id, r.voice_name.clone().or_else(|| (lk != Look::Named).then(|| label.clone()))) {
                p = p.child(self.menu_item(t, SharedString::from(format!("voice-not-{i}")), &folio_i18n::tr!("meet-page-voices-not", name = name.as_str()), Some(IconName::X), move |this, cx| this.voice_reject(i, cx), cx));
            }
            let l2 = label.clone();
            p = p.child(self.menu_item_w(t, SharedString::from(format!("voice-ren-{i}")), &folio_i18n::tr!("meet-page-voices-rename"), Some(IconName::Pencil), move |this, window, cx| {
                this.pop = Pop::VoiceRename(l2.clone());
                this.rename.update(cx, |f, cx| {
                    f.set_value(&l2, cx);
                    f.select_all(cx);
                });
                this.rename.update(cx, |f, cx| f.focus(window, cx));
                cx.notify();
            }, cx));
            row = row.child(div().absolute().top_full().right(t.space_3).child(gpui::deferred(div().absolute().top(px(-6.)).right_0().child(folio_ui::motion::pop_in(p, replay_id("pop-voice-menu", i), t))).with_priority(2)));
        }
        row
    }

    fn voices_footer(&self, t: &folio_ui::Tokens, recognise: bool, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity();
        let q = &self.quill;
        let ask = q.configured.then(|| {
            Button::new("voices-ask-quill", "Pedir nombres a Quill")
                .ghost()
                .sm()
                .icon(IconName::Sparkles)
                .disabled(!q.ready || q.names_off)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(MeetingEvent::NameSpeakers)))
        });
        div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_3)
            .py(t.space_2)
            .border_t_1()
            .border_color(t.border_subtle)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .when(recognise, |d| {
                        d.child(Checkbox::new("voices-remember", self.remember).label(crate::voices::text::remember_card()).on_change(move |v, _, app| {
                            me.update(app, |this, cx| {
                                this.remember = v;
                                cx.notify();
                            })
                        }))
                        .child(div().pl(px(26.)).text_size(t.text_xs).text_color(t.text_faint).child(crate::voices::text::remember_card_sub()))
                    }),
            )
            .children(ask)
            .into_any_element()
    }
}

/// The card's icon breathes while the names are being compared.
fn pulse_if(on: bool, icon: Icon, t: &folio_ui::Tokens) -> AnyElement {
    if on { pulse(div().flex_none().child(icon), "voices-head-pulse", t, 0.35).into_any_element() } else { div().flex_none().child(icon).into_any_element() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(label: &str, state: &str, voice: Option<(i64, &str)>) -> MeetingVoice {
        MeetingVoice {
            meeting: "m".into(),
            speaker: "Hablante 1".into(),
            page: "p".into(),
            label: label.into(),
            model: "campp".into(),
            vector: vec![1.],
            speech_ms: 10_000,
            sample: None,
            state: state.into(),
            voice_id: voice.map(|v| v.0),
            voice_name: voice.map(|v| v.1.to_string()),
            rejected: vec![],
            can_undo: false,
        }
    }

    #[test]
    fn each_speaker_has_one_of_the_states_of_the_mockup() {
        assert_eq!(look(&row("Ana Ruiz", VOICE_KNOWN, Some((1, "Ana Ruiz")))), Look::Recognised);
        assert_eq!(look(&row("Hablante 1", VOICE_PROPOSED, Some((2, "Marta Gil")))), Look::Proposed);
        assert_eq!(look(&row("Hablante 1", folio_store::VOICE_NEW, None)), Look::Unnamed);
        assert_eq!(look(&row("Jorge", folio_store::VOICE_NAMED, Some((3, "Jorge")))), Look::Confirmed);
        assert_eq!(look(&row("Jorge", folio_store::VOICE_NAMED, None)), Look::Named);
        // a proposal renamed by hand is no longer a question
        assert_ne!(look(&row("Luis", VOICE_PROPOSED, Some((2, "Marta Gil")))), Look::Proposed);
    }

    #[test]
    fn first_names_unless_two_people_share_one() {
        let all = vec!["Ana Ruiz".to_string(), "Luis Prieto".to_string(), "Ana Gil".to_string()];
        assert_eq!(short_name("Luis Prieto", &all), "Luis");
        assert_eq!(short_name("Ana Ruiz", &all), "Ana Ruiz");
    }
}
