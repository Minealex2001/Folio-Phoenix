//! Ajustes › Quill › «En el ordenador»: whether it is there, how it is called, how it speaks and how it writes to people.

use folio_hands::Voice;
use folio_i18n::tr;
use folio_ui::forms::{Segmented, SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::Dropdown;
use folio_ui::motion::fade_in;
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Global, SharedString, Window, div, px};

use super::ear::{self, Coming, Lesson, State};
use super::likes::{self, Aloud, Likes, Whose};
use super::voice::speeds;
use crate::cloud::prefs_sync::only_here;

struct Pane(Entity<AssistSettings>);
impl Global for Pane {}

pub struct AssistSettings {
    /// Those of the language of the interface, once they are known.
    voices: Option<Vec<Voice>>,
    asked: bool,
    speaker: folio_hands::Speaker,
}

pub fn install(cx: &mut App) {
    let p = cx.new(|_| AssistSettings { voices: None, asked: false, speaker: Default::default() });
    cx.set_global(Pane(p));
}

/// What the row of «Oye Quill» says has changed.
pub(super) fn refresh(cx: &mut App) {
    if let Some(p) = cx.try_global::<Pane>().map(|p| p.0.clone()) {
        p.update(cx, |_, cx| cx.notify());
    }
}

pub fn section(cx: &App) -> AnyElement {
    match cx.try_global::<Pane>() {
        Some(p) => p.0.clone().into_any_element(),
        None => div().into_any_element(),
    }
}

fn change(f: impl FnOnce(&mut Likes) + 'static) -> impl FnOnce(&mut App) {
    move |cx| likes::change(cx, f)
}

fn seg<T: Copy + PartialEq + 'static>(id: &'static str, all: Vec<(T, String)>, now: T, set: fn(&mut Likes, T)) -> Segmented {
    let at = all.iter().position(|(v, _)| *v == now).unwrap_or(0);
    let values: Vec<T> = all.iter().map(|(v, _)| *v).collect();
    Segmented::new(id, all.into_iter().map(|(_, n)| (n.into(), None)).collect(), at).on_select(move |i, _, cx| {
        let v = values[i];
        change(move |l| set(l, v))(cx)
    })
}

fn switch(id: &'static str, on: bool, set: fn(&mut Likes, bool)) -> Switch {
    Switch::new(id, on).on_change(move |on, _, cx| change(move |l| set(l, on))(cx))
}

impl AssistSettings {
    /// What the computer has takes a moment to be known.
    fn look(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.asked, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let all = cx.background_spawn(async { folio_hands::voices() }).await;
            this.update(cx, |this, cx| {
                this.voices = Some(all);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for AssistSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.look(cx);
        let t = tokens(cx).clone();
        let l = likes::get(cx);
        let mut main = SettingsGroup::new().row(only_here(SettingsRow::new(tr!("assist-pc-on")).control(switch("assist-on", l.on, |l, v| l.on = v)), cx));
        if !l.on {
            return div().w_full().child(main);
        }
        if crate::global_keys::available() {
            let key = super::key_of(cx);
            let mut row = SettingsRow::new(tr!("assist-pc-keys"));
            match crate::global_keys::status("quill") {
                Err(why) if key.on => row = row.description(why),
                Ok(Some(given)) if key.on => row = row.description(tr!("keys-given", keys = given)),
                _ => {}
            }
            let caps = div().flex().items_center().gap(t.space_1).children(crate::keymap::caps(&key.keys).into_iter().map(Kbd::new));
            let control = div().flex().items_center().gap(t.space_3).child(caps).child(Switch::new("assist-keys", key.on).on_change(|on, _, cx| super::set_key(on, cx)));
            main = main.row(row.control(control));
        }
        main = main.row(only_here(oye_row(&l, &t, cx), cx));
        if l.oye {
            main = main.row(only_here(mine_row(&l, &t, cx), cx));
            let says = if l.oye_sends { tr!("assist-oye-ask-off") } else { tr!("assist-oye-ask-on") };
            main = main.row(only_here(SettingsRow::new(tr!("assist-oye-ask")).description(says).control(switch("assist-oye-ask", !l.oye_sends, |l, v| l.oye_sends = !v)), cx));
        }
        if crate::engine_worker::worker_exe().is_some() {
            main = main.row(only_here(SettingsRow::new(tr!("assist-pc-mic")).control(mic_control(&l)), cx));
        }
        main = main.row(only_here(SettingsRow::new(tr!("assist-books")).control(seg("assist-books", vec![(false, tr!("assist-books-last")), (true, tr!("assist-books-all"))], l.all, |l, v| l.all = v)), cx));
        main = main.row(only_here(SettingsRow::new(tr!("assist-pc-where")).control(seg("assist-where", vec![(false, tr!("assist-pc-bottom")), (true, tr!("assist-pc-top"))], l.top, |l, v| l.top = v)), cx));

        let aloud = vec![(Aloud::Spoken, tr!("assist-aloud-spoken")), (Aloud::Always, tr!("assist-aloud-always")), (Aloud::Never, tr!("assist-aloud-never"))];
        let mut voice = SettingsGroup::new().row(only_here(SettingsRow::new(tr!("assist-aloud")).control(seg("assist-aloud", aloud, l.aloud, |l, v| l.aloud = v)), cx));
        let lang = folio_i18n::lang().code();
        let mine: Vec<Voice> = self.voices.iter().flatten().filter(|v| v.lang.split(['-', '_']).next() == Some(lang)).cloned().collect();
        if l.aloud != Aloud::Never {
            if self.voices.is_some() && mine.is_empty() {
                voice = voice.row(SettingsRow::new(tr!("assist-voice")).description(tr!("assist-pc-voice-none")));
            } else if !mine.is_empty() {
                voice = voice.row(only_here(SettingsRow::new(tr!("assist-voice")).control(self.voice_control(&mine, &l, cx)), cx));
                voice = voice.row(only_here(SettingsRow::new(tr!("assist-pace")).control(seg("assist-pace", speeds().to_vec(), l.speed, |l, v| l.speed = v)), cx));
            }
        }
        voice = voice.row(only_here(SettingsRow::new(tr!("assist-goes-on")).description(tr!("assist-goes-on-sub")).control(switch("assist-goes-on", l.goes_on, |l, v| l.goes_on = v)), cx));
        voice = voice.row(only_here(SettingsRow::new(tr!("assist-sounds")).control(switch("assist-sounds", l.sounds, |l, v| l.sounds = v)), cx));

        let mut messages = SettingsGroup::new().row(only_here(
            SettingsRow::new(tr!("assist-send")).control(seg("assist-by", vec![(true, tr!("assist-by-saying")), (false, tr!("assist-by-pressing"))], l.by_saying, |l, v| l.by_saying = v)),
            cx,
        ));
        messages = messages.row(SettingsRow::new(tr!("assist-reach")).control(
            Button::new("assist-reach", tr!("assist-reach-each")).sm().ghost().on_click(|_, _, cx| crate::quill::set_settings_page(crate::quill::SettingsPage::Memory, cx)),
        ));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space_6)
            .child(main)
            .child(SettingsSection::new(tr!("assist-set-voice")).child(voice))
            .child(SettingsSection::new(tr!("assist-set-messages")).child(messages))
    }
}

/// «Oye Quill»: what it is doing goes under its name.
fn oye_row(l: &Likes, t: &Tokens, cx: &App) -> SettingsRow {
    let state = if l.oye { ear::state(cx) } else { State::Off };
    let says = match state {
        State::Off | State::Model | State::Starting | State::Aside | State::Learning => tr!("assist-pc-oye-sub"),
        State::Listening => tr!("assist-pc-oye-on"),
        State::Meeting => tr!("assist-pc-oye-meeting"),
        State::NoMic => tr!("assist-pc-oye-no-mic"),
        State::Denied => tr!("assist-pc-oye-denied"),
        State::NoWorker => tr!("assist-pc-oye-no-engine"),
        State::OldWorker => tr!("assist-pc-oye-old-engine"),
        State::Failed => tr!("assist-pc-oye-failed"),
    };
    let row = SettingsRow::new(tr!("assist-pc-oye")).description(says).control(Switch::new("assist-oye", l.oye).on_change(|on, _, cx| ear::set(on, cx)));
    if state != State::Model {
        return row;
    }
    row.below(fade_in(coming(t, |cx| ear::set(false, cx), |cx| ear::set(true, cx)), "assist-oye-coming", t))
}

fn small(s: String, t: &Tokens) -> gpui::Div {
    div().flex_none().text_size(t.text_sm).text_color(t.text_muted).child(SharedString::from(s))
}

/// How its models come.
fn coming(t: &Tokens, stop: fn(&mut App), again: fn(&mut App)) -> gpui::Div {
    let line = div().w_full().flex().flex_wrap().items_center().gap(t.space_3);
    match ear::coming() {
        Coming::On(done, total) => line
            .child(div().flex_1().min_w(px(80.)).child(ProgressBar::new(done as f32 / total.max(1) as f32).tone(Tone::Accent).animated("assist-oye-model")))
            .child(small(tr!("meet-glue-dl-progress", done = crate::meeting_models::size_label(done), total = crate::meeting_models::size_label(total)), t))
            .child(Button::new("assist-oye-cancel", tr!("common-cancel")).sm().ghost().on_click(move |_, _, cx| stop(cx))),
        Coming::Stopped(why) => line
            .child(small(why, t).flex_1().min_w_0())
            .child(Button::new("assist-oye-again", tr!("meet-glue-dl-retry")).sm().outline().on_click(move |_, _, cx| again(cx))),
    }
}

/// The microphone of the assistant: here, in its settings, and in its pill. Not that of Reuniones.
pub fn mic(cx: &App) -> String {
    likes::get(cx).mic
}

fn mic_control(l: &Likes) -> Dropdown {
    if let Some(exe) = crate::engine_worker::worker_exe() {
        crate::engine_worker::look_again(exe);
    }
    let mics = crate::engine_worker::info().status.map(|s| s.mics).unwrap_or_default();
    // (the system's first, as the worker lists them)
    let own = mics.first().map_or_else(|| tr!("assist-pc-mic-own"), |m| tr!("meet-settings-default-device", name = m.name.as_str()));
    let mut all = vec![(String::new(), own)];
    all.extend(mics.into_iter().map(|m| (m.name.clone(), m.name)));
    // one that is not plugged now goes on being the chosen one
    if !all.iter().any(|(n, _)| *n == l.mic) {
        all.push((l.mic.clone(), l.mic.clone()));
    }
    let at = all.iter().position(|(n, _)| *n == l.mic).unwrap_or(0);
    let names: Vec<String> = all.iter().map(|(n, _)| n.clone()).collect();
    Dropdown::new("assist-mic", all.into_iter().map(|(_, n)| n.into()).collect(), at).icon(IconName::Mic).width(px(260.)).on_select(move |i, _, cx| {
        let m = names[i].clone();
        likes::change(cx, |l| l.mic = m)
    })
}

/// «Solo mi voz»: to teach it, how the teaching goes, and to forget it.
fn mine_row(l: &Likes, t: &Tokens, cx: &App) -> SettingsRow {
    let lesson = ear::lesson(cx);
    let busy = lesson.as_ref().is_some_and(|l| !matches!(l, Lesson::Trouble(_)));
    let says = match (&lesson, l.whose) {
        (Some(Lesson::Trouble(why)), _) => why.clone(),
        (_, Whose::Unasked) => tr!("assist-pc-mine-offer", n = folio_meeting::wake::TIMES),
        (_, Whose::Any) => tr!("assist-pc-mine-any"),
        (_, Whose::Mine) if ear::voice::known() == Some(None) => tr!("assist-pc-mine-lost"),
        (_, Whose::Mine) if ear::voice::passing() => tr!("assist-pc-mine-passing"),
        (_, Whose::Mine) => tr!("assist-pc-mine-sub"),
    };
    let row = SettingsRow::new(tr!("assist-mine")).description(says);
    if !busy {
        let mut two = div().flex().flex_wrap().items_center().gap(t.space_2);
        two = match l.whose {
            Whose::Unasked => two.child(Button::new("assist-mine-any", tr!("assist-mine-any")).sm().ghost().on_click(|_, _, cx| ear::anybody(cx))),
            Whose::Any => two,
            Whose::Mine => two.child(Button::new("assist-mine-forget", tr!("assist-mine-forget")).sm().ghost().on_click(|_, _, cx| ear::anybody(cx))),
        };
        let (name, look) = if l.whose == Whose::Mine { (tr!("assist-mine-again"), false) } else { (tr!("assist-pc-mine-learn"), l.whose == Whose::Unasked) };
        let learn = Button::new("assist-mine-learn", name).sm().on_click(|_, _, cx| ear::teach(cx));
        return row.control(two.child(if look { learn } else { learn.outline() }));
    }
    let cancel = || Button::new("assist-mine-cancel", tr!("common-cancel")).sm().ghost().on_click(|_, _, cx| ear::stop_teaching(cx));
    let (key, inside) = match lesson {
        Some(Lesson::Model) => ("assist-mine-coming", coming(t, ear::stop_teaching, ear::teach)),
        Some(Lesson::Going(at)) => {
            let what = at.again.map_or_else(|| tr!("assist-mine-say"), folio_meeting::wake::Again::text);
            let dots = div().flex().flex_none().items_center().gap(t.space_1).children((0..at.of).map(|i| dot(i, i < at.heard, t)));
            let line = div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(t.space_3)
                .child(crate::meetings_ui::level_bars(t, at.level, 12, if at.again.is_some() { Tone::Warning } else { Tone::Accent }, px(16.)))
                .child(fade_in(div().flex_1().min_w(px(120.)).child(SharedString::from(what)), SharedString::from(format!("assist-mine-what-{:?}", at.again)), t))
                .child(dots)
                .child(cancel());
            ("assist-mine-going", line)
        }
        _ => ("assist-mine-opening", div().w_full().flex().items_center().gap(t.space_3).child(small(tr!("assist-pc-moment"), t).flex_1()).child(cancel())),
    };
    row.below(fade_in(inside, key, t))
}

/// One of the times it has to be said.
fn dot(i: u32, on: bool, t: &Tokens) -> impl IntoElement {
    let d = div().size(px(8.)).rounded_full();
    if on { folio_ui::motion::pop_in(d.bg(t.accent), SharedString::from(format!("assist-mine-dot-{i}")), t).into_any_element() } else { d.bg(t.border_strong).into_any_element() }
}

impl AssistSettings {
    /// The computer's own, or one of those it has; and to hear it.
    fn voice_control(&self, mine: &[Voice], l: &Likes, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let mut options: Vec<(Option<String>, String)> = vec![(None, tr!("assist-pc-voice-auto"))];
        options.extend(mine.iter().map(|v| (Some(v.id.clone()), v.name.clone())));
        let at = options.iter().position(|(id, _)| *id == l.voice).unwrap_or(0);
        let ids: Vec<Option<String>> = options.iter().map(|(id, _)| id.clone()).collect();
        let pick = Dropdown::new("assist-voice", options.into_iter().map(|(_, n)| n.into()).collect(), at).on_select(move |i, _, cx| {
            let id = ids[i].clone();
            likes::change(cx, |l| l.voice = id)
        });
        let try_it = IconButton::new("assist-try", IconName::Play).sm().tooltip(tr!("assist-pc-voice-try")).on_click(cx.listener(|this, _, _, cx| {
            let l = likes::get(cx);
            let text = tr!("assist-voice-try");
            if !super::hands::hands().mute(&text) {
                let how = folio_hands::How { voice: l.voice, lang: folio_i18n::lang().code().to_string(), speed: l.speed };
                this.speaker.say(&text, &how, |_| ()).ok();
            }
        }));
        div().flex().items_center().gap(t.space_2).child(try_it).child(pick).into_any_element()
    }
}
