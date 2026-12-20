//! What a meeting and a conversation with Quill look like with what is being chosen. Sample text only.

use std::time::Instant;

use folio_ui::motion::{fade_in, replay_id};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, Bounds, Corners, Div, Entity, FontWeight, SharedString, canvas, div, fill, point, px, size};

use super::glide::{Curve, since};
use super::{Act, Part, Rule, SceneState, card_shadow};
use crate::quill::mascot::Mascot;

/// Widest a sample gets.
pub const WIDTH: f32 = 430.;

/// Three lines of a meeting in the language being chosen.
fn lines(language: &str) -> [&'static str; 3] {
    match language {
        "ca" => ["Doncs ho ensenyem dijous.", "D’acord, jo preparo la demo.", "Perfecte."],
        "gl" => ["Entón ensinámolo o xoves.", "Vale, eu preparo a demo.", "Perfecto."],
        "eu" => ["Orduan ostegunean erakutsiko dugu.", "Ados, nik prestatuko dut demoa.", "Ederki."],
        "en" => ["So we show it on Thursday.", "OK, I’ll get the demo ready.", "Perfect."],
        "fr" => ["Alors on le montre jeudi.", "D’accord, je prépare la démo.", "Parfait."],
        "de" => ["Dann zeigen wir es am Donnerstag.", "Gut, ich bereite die Demo vor.", "Perfekt."],
        "it" => ["Allora lo mostriamo giovedì.", "Va bene, preparo io la demo.", "Perfetto."],
        "pt" => ["Então mostramos na quinta-feira.", "Está bem, eu preparo a demo.", "Perfeito."],
        _ if folio_i18n::lang() == folio_i18n::Lang::En => ["So we show it on Thursday.", "OK, I’ll get the demo ready.", "Perfect."],
        _ => ["Entonces lo enseñamos el jueves.", "Vale, yo preparo la demo.", "Perfecto."],
    }
}

/// What distinguishes one picture from another: when it changes, the new text fades in.
pub fn key(s: &SceneState) -> String {
    match s.part {
        Part::Meet(tab) => format!("m{tab}{}{}{}{}{}{}", s.meeting_model, s.meeting_language, s.meeting_speakers, if tab == 1 { &s.meeting_keep } else { "" }, tab == 2 && s.meeting_detect, tab == 2 && s.meeting_float),
        Part::Quill(0) => format!("q0{}{}", s.brain_label, s.brain_cloud),
        Part::Quill(1) => format!("q1{}{}{}", s.learn_notes, s.learn_meetings, s.learn_chats),
        Part::Quill(_) => format!("q2{:?}{:?}", s.act, s.rule),
        _ => String::new(),
    }
}

/// A height of the wave, always the same for each bar.
fn loud(i: usize) -> f32 {
    let s = (i as f32 * 127.1 + 11.7).sin() * 43758.547;
    0.25 + 0.75 * (s - s.floor())
}

/// The voice of the meeting. `time` seconds of motion; `None`, still.
fn wave(bars: usize, height: f32, time: Option<f32>, t: &Tokens) -> impl IntoElement {
    let color = t.accent;
    canvas(
        |_, _, _| {},
        move |b: Bounds<gpui::Pixels>, _, window, _| {
            let gap = 3.;
            let w = (f32::from(b.size.width) - gap * (bars - 1) as f32) / bars as f32;
            for i in 0..bars {
                let tall = match time {
                    None => loud(i),
                    Some(s) => {
                        // To and fro, each bar a little behind the one before.
                        let u = (s + i as f32 * 0.137) / 1.1;
                        let u = if u.rem_euclid(2.) < 1. { u.rem_euclid(1.) } else { 1. - u.rem_euclid(1.) };
                        0.15 + (loud(i) - 0.15) * u * u * (3. - 2. * u)
                    }
                };
                let h = (height * tall).max(w.min(3.));
                let at = b.origin + point(px(i as f32 * (w + gap)), px((height - h) / 2.));
                window.paint_quad(fill(Bounds::new(at, size(px(w), px(h))), color).corner_radii(Corners::all(px((w / 2.).min(h / 2.)))));
            }
        },
    )
    .w_full()
    .h(px(height))
}

fn card(t: &Tokens) -> Div {
    div().px(px(18.)).py(px(16.)).rounded(px(16.)).bg(t.surface).border_1().border_color(t.border).shadow(card_shadow(t)).text_size(t.text_md).line_height(gpui::relative(t.line_normal)).text_color(t.text)
}

fn head(icon: IconName, text: &'static str, t: &Tokens) -> Div {
    div().flex().items_center().gap(px(8.)).mb(px(10.)).text_size(t.text_sm).font_weight(FontWeight::BOLD).text_color(t.text_strong).child(Icon::new(icon).size(t.icon_md).color(t.text_strong)).child(text)
}

fn clock(t: &Tokens) -> Div {
    div().text_size(t.text_meta).font_weight(FontWeight::SEMIBOLD).text_color(t.danger).child("12:04")
}

/// What a button looks like (nobody can press these).
fn button(label: &'static str, icon: Option<IconName>, main: bool, quiet: bool, t: &Tokens) -> Div {
    let d = div().h(px(30.)).px(px(12.)).flex().items_center().gap(px(8.)).rounded(px(8.)).border_1().text_size(t.text_sm).font_weight(FontWeight::MEDIUM);
    let d = if main {
        d.bg(t.accent).border_color(t.accent).text_color(t.on_accent).font_weight(FontWeight::SEMIBOLD)
    } else if quiet {
        d.border_color(gpui::transparent_black()).text_color(t.text_secondary)
    } else {
        d.bg(t.surface).border_color(t.border_strong).text_color(t.text_strong)
    };
    d.children(icon.map(|i| Icon::new(i).size(t.icon_md).color(t.text_strong))).child(label)
}

fn foot(icon: IconName, text: SharedString, warn: bool, t: &Tokens) -> Div {
    div()
        .mt(px(13.))
        .pt(px(11.))
        .border_t_1()
        .border_color(t.border_subtle)
        .flex()
        .items_center()
        .gap(px(7.))
        .text_size(t.text_xs)
        .text_color(t.text_muted)
        .child(Icon::new(icon).size(px(13.)).color(if warn { t.warning } else { t.accent }))
        .child(div().flex_1().min_w_0().child(text))
}

fn said(who: &'static str, what: &'static str, t: &Tokens) -> Div {
    div()
        .mt(px(5.))
        .flex()
        .text_size(t.text_sm)
        .text_color(t.text_secondary)
        .child(div().flex_none().mr(px(4.)).font_weight(FontWeight::BOLD).text_color(t.text_strong).child(format!("{who}.")))
        .child(div().flex_1().min_w_0().child(what))
}

/// The samples of the current step, one under another. `since_in`: when the
/// first of them appeared; `swap` counts the changes since.
pub fn samples(s: &SceneState, quill: &Entity<Mascot>, (since_in, swap): (Instant, usize), time: f32, t: &Tokens, now: Instant) -> AnyElement {
    let cards: Vec<(Div, f32)> = match s.part {
        Part::Meet(tab) => meeting(s, tab, (!t.reduce_motion).then_some(time), t),
        Part::Quill(tab) => vec![(conversation(s, tab, quill, t), 0.)],
        _ => Vec::new(),
    };
    let mut col = div().w_full().max_w(px(WIDTH)).flex().flex_col().gap(px(16.));
    for (i, (c, left)) in cards.into_iter().enumerate() {
        let (v, y) = if t.reduce_motion {
            (since(since_in, 0, 90, Curve::Out, now), 0.)
        } else {
            let v = since(since_in, i as u64 * 120, 620, Curve::Out, now);
            (v, 18. * (1. - v))
        };
        // (a change of tab or of a choice fades in over the card, which stays)
        let body = if swap == 0 { c.into_any_element() } else { div().child(fade_in(c, replay_id(format!("onb-sample-{i}"), swap), t)).into_any_element() };
        col = col.child(div().relative().top(px(y)).opacity(v).when(left > 0., |d| d.ml(px(left))).when(left < 0., |d| d.flex().justify_end()).child(body));
    }
    col.into_any_element()
}

fn meeting(s: &SceneState, tab: usize, time: Option<f32>, t: &Tokens) -> Vec<(Div, f32)> {
    let mut out = Vec::new();
    if tab == 2 {
        let call = card(t)
            .child(head(IconName::Video, folio_i18n::tr_static!("onb-scene-call-title"), t))
            .child(folio_i18n::tr_static!("onb-scene-call-ask"))
            .child(div().flex().gap(px(8.)).mt(px(10.)).child(button(folio_i18n::tr_static!("onb-scene-call-record"), None, true, false, t)).child(button(folio_i18n::tr_static!("onb-scene-call-no"), None, false, false, t)));
        out.push((if s.meeting_detect { call } else { call.opacity(0.35) }, 0.));
    }
    let [a, b, c] = lines(&s.meeting_language);
    let (one, two) = if s.meeting_speakers { ("Marta", folio_i18n::tr_static!("onb-scene-speaker-2")) } else { (folio_i18n::tr_static!("onb-scene-others"), folio_i18n::tr_static!("onb-scene-others")) };
    let note = if tab == 1 {
        foot(IconName::History, s.meeting_keep.clone(), false, t)
    } else {
        foot(IconName::Lock, folio_i18n::tr!("onb-scene-written-locally", model = s.meeting_model.as_str()).into(), false, t)
    };
    let main = card(t)
        .child(head(IconName::Mic, folio_i18n::tr_static!("onb-scene-meeting-title"), t).child(div().flex_1()).child(clock(t)))
        .child(div().mb(px(8.)).child(wave(34, 30., time, t)))
        .child(said(one, a, t))
        .child(said(two, b, t))
        .child(said(folio_i18n::tr_static!("onb-scene-you"), c, t))
        .child(note);
    out.push((main, if tab == 2 { 34. } else { 0. }));
    if tab == 2 && s.meeting_float {
        let mini = div()
            .w(px(190.))
            .px(px(14.))
            .py(px(8.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded_full()
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .shadow(card_shadow(t))
            .child(div().flex_1().child(wave(12, 18., time, t)))
            .child(clock(t));
        out.push((mini, -1.));
    }
    out
}

fn conversation(s: &SceneState, tab: usize, quill: &Entity<Mascot>, t: &Tokens) -> Div {
    let asked = |text: &'static str| {
        div().flex().justify_end().mb(px(9.)).child(div().px(px(12.)).py(px(7.)).rounded(px(13.)).rounded_br(px(4.)).bg(t.accent_soft).text_color(t.text_strong).child(text))
    };
    let answer = |body: Div| div().flex().gap(px(10.)).child(div().flex_none().mt(px(-2.)).child(quill.clone())).child(body.flex_1().min_w_0());
    let quote = |icon: IconName, text: &'static str| {
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .px(px(8.))
            .py(px(2.))
            .rounded(px(6.))
            .bg(t.chip)
            .text_size(t.text_xs)
            .text_color(t.text_strong)
            .child(Icon::new(icon).size(t.icon_xs).color(t.accent))
            .child(text)
    };
    match tab {
        0 => card(t)
            .child(asked(folio_i18n::tr_static!("onb-scene-q-pending")))
            .child(answer(
                div()
                    .child(folio_i18n::tr_static!("onb-scene-a-pending"))
                    .child(div().flex().flex_wrap().gap(px(5.)).mt(px(7.)).child(quote(IconName::FileText, folio_i18n::tr_static!("onb-scene-page-trip"))).child(quote(IconName::Mic, folio_i18n::tr_static!("onb-scene-call-with")))),
            ))
            .child(foot(if s.brain_cloud { IconName::Upload } else { IconName::Lock }, s.brain_label.clone(), s.brain_cloud, t)),
        1 => {
            let facts = [
                (s.learn_notes, IconName::FileText, folio_i18n::tr_static!("onb-scene-fact-trip"), folio_i18n::tr_static!("onb-scene-from-note")),
                (s.learn_meetings, IconName::Mic, folio_i18n::tr_static!("onb-scene-fact-hotel"), folio_i18n::tr_static!("onb-scene-from-meeting")),
                (s.learn_chats, IconName::MessageSquare, folio_i18n::tr_static!("onb-scene-fact-trains"), folio_i18n::tr_static!("onb-scene-from-chat")),
            ];
            let none = facts.iter().all(|f| !f.0);
            card(t)
                .child(head(IconName::Brain, folio_i18n::tr_static!("onb-scene-remember"), t))
                .children(facts.into_iter().filter(|f| f.0).map(|(_, icon, text, from)| {
                    div()
                        .flex()
                        .gap(px(10.))
                        .py(px(9.))
                        .border_t_1()
                        .border_color(t.border_subtle)
                        .child(div().mt(px(2.)).child(Icon::new(icon).size(px(15.)).color(t.accent)))
                        .child(div().flex_1().min_w_0().child(text).child(div().text_size(t.text_xs).text_color(t.text_muted).child(from)))
                        .child(div().mt(px(2.)).child(Icon::new(IconName::Pencil).size(px(15.)).color(t.text_faint)))
                }))
                .children(none.then(|| div().text_size(t.text_sm).text_color(t.text_secondary).child(folio_i18n::tr_static!("onb-scene-remember-none"))))
        }
        _ => {
            let (ask, wants, what) = match s.act {
                Act::Create => (folio_i18n::tr_static!("onb-scene-act-create-ask"), folio_i18n::tr_static!("onb-scene-act-create-wants"), folio_i18n::tr_static!("onb-scene-act-create-what")),
                Act::Edit => (folio_i18n::tr_static!("onb-scene-act-edit-ask"), folio_i18n::tr_static!("onb-scene-act-edit-wants"), folio_i18n::tr_static!("onb-scene-act-edit-what")),
                Act::Tasks => (folio_i18n::tr_static!("onb-scene-act-task-ask"), folio_i18n::tr_static!("onb-scene-act-task-wants"), folio_i18n::tr_static!("onb-scene-act-task-what")),
                Act::Organise => (folio_i18n::tr_static!("onb-scene-act-move-ask"), folio_i18n::tr_static!("onb-scene-act-move-wants"), folio_i18n::tr_static!("onb-scene-act-move-what")),
            };
            let frame = || div().px(px(14.)).py(px(13.)).rounded(t.radius_lg).border_1().border_color(t.border_strong).bg(t.bg_content);
            let title = || div().flex().items_center().gap(px(7.)).font_weight(FontWeight::BOLD).text_color(t.text_strong);
            let row = || div().flex().flex_wrap().gap(px(8.)).mt(px(10.));
            let c = card(t).child(asked(ask));
            match s.rule {
                Rule::Ask => c.child(
                    frame()
                        .child(title().child(wants))
                        .child(what)
                        .child(row().child(button(folio_i18n::tr_static!("onb-scene-allow-once"), None, true, false, t)).child(button(folio_i18n::tr_static!("onb-scene-allow-always"), None, false, false, t)).child(button(folio_i18n::tr_static!("onb-scene-allow-never"), None, false, true, t))),
                ),
                Rule::Always => c.child(
                    frame()
                        .border_color(t.accent)
                        .child(title().child(Icon::new(IconName::Check).size(t.icon_md).color(t.accent)).child(folio_i18n::tr_static!("onb-scene-done")))
                        .child(what)
                        .child(row().child(button(folio_i18n::tr_static!("onb-scene-undo"), Some(IconName::Undo2), false, false, t))),
                ),
                Rule::Never => c.child(answer(div().child(folio_i18n::tr_static!("onb-scene-no-permission")))),
            }
        }
    }
}
