//! Ajustes › Reuniones › «Voces conocidas» (mockup `crates/ui/mockup/reuniones/voces/`, sections 4 and 5): the three
//! switches, the voices of the open notebook (listen, rename, merge, forget, forget all) and what is stored where.
//!
//! An entity kept as a global ([`install`] once, from the app's tick); the app tells it which notebook is open and
//! whether it is locked ([`set_context`]) and that the voices changed ([`changed`]). Its work runs on the notebook's
//! writer. The log gets counts and ids only, never a name.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use folio_meeting::player::Player;
use folio_store::{Voice, VoicesUndo};
use folio_ui::forms::{SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{Edge, fade_in, pop_in, replay_id, slide_in, stagger};
use folio_ui::prelude::*;
use gpui::{AnyElement, App, AppContext as _, Context, Entity, EventEmitter, Global, InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Window, div, prelude::*, px};

use crate::field::{FieldEvent, TextField};
use crate::meeting_prefs;
use crate::voices::text;
use crate::writer::WriterHandle;

/// The open notebook, as the pane needs it.
#[derive(Clone)]
pub struct Nb {
    pub db: PathBuf,
    pub name: String,
    pub writer: WriterHandle,
}

/// What the pane asks of the app.
pub enum PaneEvent {
    /// «Desbloquear» (the notebook is locked).
    Unlock,
}

/// How long «Deshacer» stays after forgetting or merging.
const UNDO_FOR: Duration = Duration::from_secs(10);

pub struct VoicePane {
    nb: Option<Nb>,
    locked: bool,
    voices: Vec<Voice>,
    loaded: bool,
    error: Option<String>,
    rename: Entity<TextField>,
    renaming: Option<i64>,
    menu: Option<i64>,
    merging: bool,
    picked: Vec<i64>,
    keep: Option<i64>,
    confirm_forget: Option<i64>,
    confirm_all: bool,
    /// What «Deshacer» brings back, its message and until when.
    undo: Option<(VoicesUndo, String, Instant)>,
    player: Option<Player>,
    playing: Option<(i64, i64)>,
    tick: Option<gpui::Task<()>>,
    /// Bumped on every change (rows and confirmations replay their entrance).
    epoch: usize,
}

pub(crate) struct Pane(Entity<VoicePane>);
impl Global for Pane {}

impl EventEmitter<PaneEvent> for VoicePane {}

/// Make the pane (once); `on_event` gets what it asks of the app.
pub fn install(cx: &mut App, on_event: impl Fn(&PaneEvent, &mut App) + 'static) {
    if cx.try_global::<Pane>().is_some() {
        return;
    }
    let pane = cx.new(VoicePane::new);
    cx.subscribe(&pane, move |_, ev: &PaneEvent, cx| on_event(ev, cx)).detach();
    cx.set_global(Pane(pane));
}

/// The open notebook and whether it is locked (called every tick; does something only when it changed).
pub fn set_context(nb: Option<Nb>, locked: bool, cx: &mut App) {
    if let Some(p) = cx.try_global::<Pane>().map(|p| p.0.clone()) {
        p.update(cx, |p, cx| p.set_context(nb, locked, cx));
    }
}

/// The notebook's voices changed (a meeting was recognised, a speaker named): read them again.
pub fn changed(cx: &mut App) {
    if let Some(p) = cx.try_global::<Pane>().map(|p| p.0.clone()) {
        p.update(cx, |p, cx| p.reload(cx));
    }
}

/// The section, for Ajustes › Reuniones.
pub fn section(cx: &App) -> AnyElement {
    match cx.try_global::<Pane>() {
        Some(p) => p.0.clone().into_any_element(),
        None => div().into_any_element(),
    }
}

/// «hoy», «ayer», «hace 3 semanas»…
pub fn heard_label(heard_ms: i64, now_ms: i64) -> String {
    let days = ((now_ms - heard_ms).max(0) / 86_400_000) as i64;
    match days {
        0 => folio_i18n::tr!("meet-voices-heard-today"),
        1 => folio_i18n::tr!("meet-voices-heard-yesterday"),
        2..=13 => folio_i18n::tr!("meet-voices-heard-days", n = days),
        14..=59 => folio_i18n::tr!("meet-voices-heard-weeks", n = days / 7),
        60..=729 => folio_i18n::tr!("meet-voices-heard-months", n = days / 30),
        _ => folio_i18n::tr!("meet-voices-heard-years", n = days / 365),
    }
}

/// «9 reuniones · 14 min de voz».
pub fn stats_label(v: &Voice) -> String {
    let min = (v.speech_ms as f64 / 60_000.).round().max(if v.speech_ms > 0 { 1. } else { 0. }) as i64;
    folio_i18n::tr!("meet-voices-stats", meetings = v.meetings as i64, min = min)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl VoicePane {
    fn new(cx: &mut Context<Self>) -> Self {
        let rename = cx.new(|cx| TextField::plain("voice-rename", &folio_i18n::tr!("meet-voices-name-placeholder"), cx).max_chars(30));
        cx.subscribe(&rename, |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => {
                let v = f.read(cx).value().trim().to_string();
                this.commit_rename(v, cx);
            }
            FieldEvent::Escape => {
                this.renaming = None;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        Self {
            nb: None,
            locked: false,
            voices: Vec::new(),
            loaded: false,
            error: None,
            rename,
            renaming: None,
            menu: None,
            merging: false,
            picked: Vec::new(),
            keep: None,
            confirm_forget: None,
            confirm_all: false,
            undo: None,
            player: None,
            playing: None,
            tick: None,
            epoch: 0,
        }
    }

    fn set_context(&mut self, nb: Option<Nb>, locked: bool, cx: &mut Context<Self>) {
        let same = match (&self.nb, &nb) {
            (Some(a), Some(b)) => a.db == b.db,
            (None, None) => true,
            _ => false,
        };
        if same && self.locked == locked {
            return;
        }
        self.nb = nb;
        self.locked = locked;
        if !same || locked {
            // another notebook (or locked): nothing of the old one stays on screen
            self.voices.clear();
            self.loaded = false;
            self.undo = None;
            self.merging = false;
            self.picked.clear();
            self.confirm_forget = None;
            self.confirm_all = false;
            self.renaming = None;
            self.stop(cx);
        }
        self.reload(cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(nb) = self.nb.clone().filter(|_| !self.locked) else {
            cx.notify();
            return;
        };
        let db = nb.db.clone();
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { crate::opener::open_reader(&db).and_then(|s| s.voices_list()) }).await;
            this.update(cx, |this, cx| {
                if this.nb.as_ref().is_none_or(|n| n.db != nb.db) {
                    return;
                }
                match r {
                    Ok(v) => {
                        this.voices = v;
                        this.error = None;
                    }
                    Err(e) => {
                        crate::diag::warn("voices: could not read the notebook's voices", &[("error", crate::diag::err(&e))]);
                        this.error = Some(folio_i18n::tr!("meet-voices-err-read"));
                    }
                }
                this.loaded = true;
                this.picked.retain(|id| this.voices.iter().any(|v| v.id == *id));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Run `f` on the notebook's writer, then read the voices again; `done` gets its result.
    fn run<T: Send + 'static>(
        &mut self,
        what: &'static str,
        f: impl FnOnce(&mut folio_store::Store) -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(nb) = self.nb.clone() else { return };
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { crate::attach::on_writer(&nb.writer, f) }).await;
            this.update(cx, |this, cx| {
                match r {
                    Ok(v) => {
                        crate::diag::info("voices: settings change", &[("what", what.into())]);
                        done(this, v, cx);
                    }
                    Err(e) => {
                        crate::diag::warn("voices: settings change failed", &[("what", what.into()), ("error", crate::diag::err(&e))]);
                        this.error = Some(folio_i18n::tr!("meet-voices-err-save"));
                    }
                }
                this.epoch += 1;
                this.reload(cx);
            })
            .ok();
        })
        .detach();
    }

    fn start_rename(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = self.voices.iter().find(|v| v.id == id) else { return };
        let name = v.name.clone();
        self.menu = None;
        self.renaming = Some(id);
        self.rename.update(cx, |f, cx| {
            f.set_value(&name, cx);
            f.select_all(cx);
        });
        self.rename.update(cx, |f, cx| f.focus(window, cx));
        cx.notify();
    }

    fn commit_rename(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(id) = self.renaming else { return };
        if name.chars().count() < 2 || name.contains(':') {
            self.rename.update(cx, |f, cx| f.fail(cx));
            return;
        }
        self.renaming = None;
        self.run("rename", move |s| s.voices_rename(id, &name), |_, _, _| {}, cx);
    }

    fn forget(&mut self, id: i64, cx: &mut Context<Self>) {
        let name = self.voices.iter().find(|v| v.id == id).map(|v| v.name.clone()).unwrap_or_default();
        self.confirm_forget = None;
        self.menu = None;
        self.stop(cx);
        self.run("forget", move |s| s.voices_forget(id), move |this, u, _| this.undo = Some((u, folio_i18n::tr!("meet-voices-forgotten", name = name.as_str()), Instant::now() + UNDO_FOR)), cx);
    }

    fn forget_all(&mut self, cx: &mut Context<Self>) {
        self.confirm_all = false;
        self.undo = None;
        self.stop(cx);
        self.run("forget all", |s| s.voices_forget_all(), |_, (v, rows), _| crate::diag::info("voices: all forgotten", &[("voices", v.into()), ("prints", rows.into())]), cx);
    }

    fn merge(&mut self, cx: &mut Context<Self>) {
        let (Some(keep), Some(drop)) = (self.keep, self.picked.iter().copied().find(|id| Some(*id) != self.keep)) else { return };
        let Some(name) = self.voices.iter().find(|v| v.id == keep).map(|v| v.name.clone()) else { return };
        self.merging = false;
        self.picked.clear();
        self.keep = None;
        self.stop(cx);
        let n2 = name.clone();
        self.run("merge", move |s| s.voices_merge(keep, drop, &n2), move |this, u, _| this.undo = Some((u, folio_i18n::tr!("meet-voices-merged", name = name.as_str()), Instant::now() + UNDO_FOR)), cx);
    }

    fn undo_last(&mut self, cx: &mut Context<Self>) {
        let Some((u, ..)) = self.undo.take() else { return };
        self.run("undo", move |s| s.voices_restore(&u), |_, _, _| {}, cx);
    }

    fn toggle_pick(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(i) = self.picked.iter().position(|x| *x == id) {
            self.picked.remove(i);
        } else {
            if self.picked.len() == 2 {
                self.picked.remove(0);
            }
            self.picked.push(id);
        }
        // keep the one with more meetings unless chosen
        if self.keep.is_none_or(|k| !self.picked.contains(&k)) {
            self.keep = self.picked.iter().copied().max_by_key(|id| self.voices.iter().find(|v| v.id == *id).map(|v| v.meetings).unwrap_or(0));
        }
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.player.as_ref() {
            p.pause();
        }
        self.player = None;
        self.playing = None;
        self.tick = None;
        cx.notify();
    }

    /// ▶: the voice's sample from the audio of its last meeting (decrypted as it plays when the notebook is).
    fn listen(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.playing.is_some_and(|(p, _)| p == id) {
            self.stop(cx);
            return;
        }
        self.stop(cx);
        let Some(v) = self.voices.iter().find(|v| v.id == id) else { return };
        let (Some(page), Some(meeting), Some((from, to))) = (v.last_page.clone(), v.last_meeting.clone(), v.sample) else { return };
        let Some(nb) = self.nb.clone() else { return };
        self.playing = Some((id, to));
        cx.notify();
        self.tick = Some(cx.spawn(async move |this, cx| {
            enum Audio {
                File(PathBuf),
                Stream(Box<dyn folio_store::ReadSeek>),
            }
            let r = cx
                .background_spawn(async move {
                    let audio = crate::attach::on_writer(&nb.writer, move |s| {
                        let url = s
                            .load_blocks(&page)?
                            .into_iter()
                            .find(|b| b.id == meeting)
                            .and_then(|b| crate::meeting::Meeting::from_block(&b))
                            .and_then(|m| m.audio)
                            .ok_or_else(|| anyhow::anyhow!("the meeting has no audio"))?;
                        let h = crate::attach::resolve_hash(s, &crate::image::classify(&url))?;
                        if let Ok(Some(p)) = s.attachment_path(&h) {
                            return Ok(Audio::File(p));
                        }
                        Ok(Audio::Stream(s.open_attachment_seekable(&h)?))
                    })?;
                    let p = match audio {
                        Audio::File(p) => folio_meeting::player::open_file(&p, false),
                        Audio::Stream(r) => Player::open(r, None),
                    }?;
                    anyhow::Ok(p)
                })
                .await;
            let ok = this
                .update(cx, |this, cx| match r {
                    Ok(mut p) => {
                        p.seek_ms(from);
                        p.play();
                        this.player = Some(p);
                        cx.notify();
                        true
                    }
                    Err(e) => {
                        crate::diag::warn("voices: sample could not play", &[("error", crate::diag::err(&e))]);
                        this.playing = None;
                        this.error = Some(folio_i18n::tr!("meet-voices-sample-missing"));
                        cx.notify();
                        false
                    }
                })
                .unwrap_or(false);
            if !ok {
                return;
            }
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                let go = this
                    .update(cx, |this, cx| {
                        let end = this.playing.map(|p| p.1).unwrap_or(0);
                        let on = this.player.as_ref().is_some_and(|p| p.is_playing() && p.position_ms() < end);
                        if !on {
                            if let Some(p) = this.player.take() {
                                // no output device, or it went away: say so instead of stopping silently
                                if let Some(e) = p.error() {
                                    crate::diag::warn("voices: sample playback failed", &[("error", crate::diag::text(&e))]);
                                    this.error = Some(folio_i18n::tr!("meet-voices-err-play"));
                                }
                                p.pause();
                            }
                            this.playing = None;
                        }
                        cx.notify();
                        on
                    })
                    .unwrap_or(false);
                if !go {
                    break;
                }
            }
        }));
    }

    // ------------------------------------------------------------------ drawing

    fn switches(&self, t: &Tokens, separate: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = meeting_prefs::get(cx);
        let set = |f: fn(&mut meeting_prefs::MeetingPrefs, bool)| {
            move |v: bool, _: &mut Window, app: &mut App| {
                meeting_prefs::update(app, |p| f(p, v));
                if let Some(p) = app.try_global::<Pane>().map(|p| p.0.clone()) {
                    p.update(app, |_, cx| cx.notify());
                }
            }
        };
        let recognise_desc = if separate {
            folio_i18n::tr_static!("meet-voices-recognise-desc")
        } else {
            folio_i18n::tr_static!("meet-voices-needs-split")
        };
        SettingsGroup::new()
            .row(
                SettingsRow::new(folio_i18n::tr!("meet-voices-recognise"))
                    .badge(div().px(t.space_1_5).rounded(t.radius_sm).bg(t.chip).text_size(t.text_xs).text_color(t.text_muted).child(folio_i18n::tr!("meet-voices-on-default")))
                    .description(recognise_desc)
                    .control(div().when(!separate, |d| d.opacity(0.5)).child(Switch::new("voices-recognise", p.voices_recognise).on_change(set(|p, v| p.voices_recognise = v)))),
            )
            .row(
                SettingsRow::new(folio_i18n::tr!("meet-voices-offer"))
                    .description(folio_i18n::tr!("meet-voices-offer-desc"))
                    .control(Switch::new("voices-remember", p.voices_remember).on_change(set(|p, v| p.voices_remember = v))),
            )
            .row(
                SettingsRow::new(folio_i18n::tr!("meet-voices-attendees"))
                    .description(folio_i18n::tr!("meet-voices-attendees-desc"))
                    .control(
                        // only recognition uses it
                        div()
                            .when(!(separate && p.voices_recognise), |d| d.opacity(0.5))
                            .child(Switch::new("voices-attendees", p.voices_attendees_first).on_change(set(|p, v| p.voices_attendees_first = v))),
                    ),
            )
            .into_any_element()
    }

    fn list_head(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let n = self.voices.len();
        let nb = self.nb.as_ref().map(|n| n.name.clone()).unwrap_or_default();
        let count = match n {
            0 => folio_i18n::tr!("meet-voices-count-none"),
            n => folio_i18n::tr!("meet-voices-count", count = n as i64, nb = nb.as_str()),
        };
        let mut head = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_4)
            .py(t.space_2_5)
            .border_b_1()
            .border_color(t.border_subtle)
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_size(t.text_sm).text_color(t.text_strong).child(folio_i18n::tr!("meet-voices-in-notebook")))
            .child(div().flex_1().min_w_0().truncate().text_size(t.text_xs).text_color(t.text_muted).child(SharedString::from(count)));
        if n >= 2 {
            let merging = self.merging;
            head = head.child(Button::new("voices-merge", if merging { folio_i18n::tr!("common-cancel") } else { folio_i18n::tr!("meet-voices-merge") }).ghost().sm().icon(if merging { IconName::X } else { IconName::GitBranch }).on_click(cx.listener(move |this, _, _, cx| {
                this.merging = !merging;
                this.picked.clear();
                this.keep = None;
                this.epoch += 1;
                cx.notify();
            })));
        }
        if n >= 1 {
            head = head.child(Button::new("voices-forget-all", folio_i18n::tr!("meet-voices-forget-all")).outline().danger().sm().icon(IconName::Trash2).on_click(cx.listener(|this, _, _, cx| {
                this.confirm_all = !this.confirm_all;
                this.epoch += 1;
                cx.notify();
            })));
        }
        head.into_any_element()
    }

    fn confirm_all_bar(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let n = self.voices.len();
        let nb = self.nb.as_ref().map(|n| n.name.clone()).unwrap_or_default();
        let bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space_2)
            .px(t.space_4)
            .py(t.space_2_5)
            .bg(t.danger_soft)
            .border_b_1()
            .border_color(t.border_subtle)
            .text_size(t.text_sm)
            .text_color(t.text)
            .child(div().flex_1().min_w_0().child(SharedString::from(folio_i18n::tr!(
                "meet-voices-confirm-all",
                what = if n == 1 { folio_i18n::tr!("meet-voices-confirm-all-one") } else { folio_i18n::tr!("meet-voices-confirm-all-many", n = n as i64) },
                nb = nb.as_str()
            ))))
            .child(Button::new("voices-all-go", folio_i18n::tr!("meet-voices-forget-all")).danger().sm().on_click(cx.listener(|this, _, _, cx| this.forget_all(cx))))
            .child(Button::new("voices-all-no", folio_i18n::tr!("common-cancel")).ghost().sm().on_click(cx.listener(|this, _, _, cx| {
                this.confirm_all = false;
                cx.notify();
            })));
        fade_in(bar, replay_id("voices-all", self.epoch), t).into_any_element()
    }

    fn merge_bar(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let picked: Vec<&Voice> = self.picked.iter().filter_map(|id| self.voices.iter().find(|v| v.id == *id)).collect();
        let mut bar = div().flex().flex_wrap().items_center().gap(t.space_2).px(t.space_4).py(t.space_2_5).bg(t.accent_soft).border_b_1().border_color(t.border_subtle).text_size(t.text_sm);
        if picked.len() < 2 {
            bar = bar.child(div().text_color(t.text_muted).child(folio_i18n::tr!("meet-voices-pick-two")));
        } else {
            bar = bar.child(div().text_color(t.text_muted).child(folio_i18n::tr!("meet-voices-keep")));
            for v in &picked {
                let id = v.id;
                bar = bar.child(Chip::new(v.name.clone()).selected(self.keep == Some(id)).on_click(SharedString::from(format!("voices-keep-{id}")), {
                    let me = cx.entity();
                    move |_, _, app| {
                        me.update(app, |this, cx| {
                            this.keep = Some(id);
                            cx.notify();
                        })
                    }
                }));
            }
            bar = bar.child(div().flex_1()).child(Button::new("voices-merge-go", folio_i18n::tr!("meet-voices-merge")).primary().sm().on_click(cx.listener(|this, _, _, cx| this.merge(cx))));
        }
        slide_in(bar, replay_id("voices-merge-bar", self.epoch), t, Edge::Top, px(4.), t.motion_base).into_any_element()
    }

    fn row(&self, t: &Tokens, i: usize, v: &Voice, cx: &mut Context<Self>) -> AnyElement {
        let id = v.id;
        let playing = self.playing.is_some_and(|(p, _)| p == id);
        let mut row = div().relative().flex().items_center().gap(t.space_3).px(t.space_4).py(t.space_2_5).border_b_1().border_color(t.border_subtle);
        if self.merging {
            let on = self.picked.contains(&id);
            let me = cx.entity();
            row = row.child(slide_in(
                div().flex_none().child(Checkbox::new(SharedString::from(format!("voices-pick-{id}")), on).on_change(move |_, _, app| me.update(app, |this, cx| this.toggle_pick(id, cx)))),
                replay_id(SharedString::from(format!("voices-pick-in-{id}")), self.epoch),
                t,
                Edge::Left,
                px(8.),
                t.motion_base,
            ));
        }
        row = row.child(Avatar::new(v.name.clone()));
        let name: AnyElement = if self.renaming == Some(id) {
            div().w(px(220.)).child(self.rename.clone()).into_any_element()
        } else {
            div()
                .id(SharedString::from(format!("voices-name-{id}")))
                .flex()
                .items_center()
                .gap(t.space_2)
                .child(div().truncate().text_size(t.text_md).text_color(t.text_strong).child(SharedString::from(v.name.clone())))
                .children(v.learning().then(|| div().flex_none().px(t.space_1_5).rounded(t.radius_sm).bg(t.chip).text_size(t.text_xs).text_color(t.text_muted).child(folio_i18n::tr!("meet-voices-learning"))))
                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
                    if ev.click_count() >= 2 {
                        this.start_rename(id, window, cx);
                    }
                }))
                .into_any_element()
        };
        row = row.child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(t.space_0_5)
                .child(name)
                .child(div().text_size(t.text_xs).text_color(t.text_muted).child(SharedString::from(stats_label(v)))),
        );
        row = row.child(div().flex_none().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(folio_i18n::tr!("meet-voices-heard", when = heard_label(v.heard_at, now_ms())))));
        let can_listen = v.sample.is_some() && v.last_meeting.is_some();
        row = row.child(
            IconButton::new(SharedString::from(format!("voices-play-{id}")), if playing { IconName::Pause } else { IconName::Play })
                .sm()
                .selected(playing)
                .disabled(!can_listen)
                .tooltip(if can_listen { if playing { folio_i18n::tr!("meet-voices-stop") } else { folio_i18n::tr!("meet-voices-listen") } } else { folio_i18n::tr!("meet-voices-no-audio") })
                .on_click(cx.listener(move |this, _, _, cx| this.listen(id, cx))),
        );
        row = row.child(
            div().relative().child(IconButton::new(SharedString::from(format!("voices-more-{id}")), IconName::Ellipsis).sm().tooltip(folio_i18n::tr!("common-more")).on_click(cx.listener(move |this, _, _, cx| {
                this.menu = if this.menu == Some(id) { None } else { Some(id) };
                cx.notify();
            }))).children((self.menu == Some(id)).then(|| self.menu_pop(t, id, cx))),
        );
        let mut col = div().flex().flex_col().child(row);
        if self.confirm_forget == Some(id) {
            let bar = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(t.space_2)
                .px(t.space_4)
                .py(t.space_2)
                .bg(t.danger_soft)
                .border_b_1()
                .border_color(t.border_subtle)
                .text_size(t.text_sm)
                .child(div().flex_1().min_w_0().child(SharedString::from(folio_i18n::tr!("meet-voices-forget-one", name = v.name.as_str()))))
                .child(Button::new(SharedString::from(format!("voices-forget-go-{id}")), folio_i18n::tr!("meet-voices-forget")).danger().sm().on_click(cx.listener(move |this, _, _, cx| this.forget(id, cx))))
                .child(Button::new(SharedString::from(format!("voices-forget-no-{id}")), folio_i18n::tr!("common-cancel")).ghost().sm().on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_forget = None;
                    cx.notify();
                })));
            col = col.child(fade_in(bar, replay_id(SharedString::from(format!("voices-forget-bar-{id}")), self.epoch), t));
        }
        stagger(col, replay_id(SharedString::from(format!("voices-row-{id}")), self.epoch), t, i, Duration::from_millis(30), t.motion_base).into_any_element()
    }

    fn menu_pop(&self, t: &Tokens, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let item = |key: &str, label: &str, icon: IconName, danger: bool| {
            folio_ui::tap(SharedString::from(format!("{key}-{id}")))
                .flex()
                .items_center()
                .gap(t.space_2)
                .px(t.space_2)
                .py(t.space_1_5)
                .rounded(t.radius_sm)
                .text_size(t.text_sm)
                .text_color(if danger { t.danger_text } else { t.text })
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_hover))
                .child(Icon::new(icon).size(t.icon_sm).color(if danger { t.danger_text } else { t.text_muted }))
                .child(SharedString::from(label.to_string()))
        };
        let p = div()
            .id("voices-menu")
            .occlude()
            .w(px(210.))
            .flex()
            .flex_col()
            .p(t.space_1)
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_raised)
            .shadow_lg()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .child(item("voices-m-ren", folio_i18n::tr_static!("meet-voices-m-rename"), IconName::Pencil, false).on_click(cx.listener(move |this, _, window, cx| this.start_rename(id, window, cx))))
            .when(self.voices.len() >= 2, |d| {
                d.child(item("voices-m-merge", folio_i18n::tr_static!("meet-voices-m-merge"), IconName::GitBranch, false).on_click(cx.listener(move |this, _, _, cx| {
                    this.menu = None;
                    this.merging = true;
                    this.picked = vec![id];
                    this.keep = Some(id);
                    this.epoch += 1;
                    cx.notify();
                })))
            })
            .child(item("voices-m-forget", folio_i18n::tr_static!("meet-voices-m-forget"), IconName::Trash2, true).on_click(cx.listener(move |this, _, _, cx| {
                this.menu = None;
                this.confirm_forget = Some(id);
                this.epoch += 1;
                cx.notify();
            })));
        gpui::deferred(div().absolute().top(px(28.)).right_0().child(pop_in(p, replay_id("voices-menu-in", id as usize), t))).with_priority(3).into_any_element()
    }

    fn empty(&self, t: &Tokens) -> AnyElement {
        let body = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(t.space_2)
            .px(t.space_6)
            .py(t.space_6)
            .text_center()
            .child(div().size(px(48.)).rounded_full().bg(t.accent_soft).flex().items_center().justify_center().child(Icon::new(IconName::Activity).size(t.icon_md).color(t.accent)))
            .child(div().font_family(t.serif.clone()).text_size(t.text_lg).text_color(t.text_strong).child(folio_i18n::tr!("meet-voices-empty-title")))
            .child(div().max_w(px(420.)).text_size(t.text_sm).text_color(t.text_muted).child(folio_i18n::tr!("meet-voices-empty-body")));
        fade_in(body, "voices-empty", t).into_any_element()
    }

    fn locked_view(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let nb = self.nb.as_ref().map(|n| n.name.clone()).unwrap_or_default();
        let body = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(t.space_2)
            .px(t.space_6)
            .py(t.space_6)
            .text_center()
            .child(div().size(px(44.)).rounded_full().bg(t.chip).flex().items_center().justify_center().child(Icon::new(IconName::Lock).size(t.icon_md).color(t.text_muted)))
            .child(div().font_family(t.serif.clone()).text_size(t.text_lg).text_color(t.text_strong).child(SharedString::from(folio_i18n::tr!("meet-voices-locked", nb = nb.as_str()))))
            .child(div().text_size(t.text_sm).text_color(t.text_muted).child(folio_i18n::tr!("meet-voices-locked-body")))
            .child(Button::new("voices-unlock", folio_i18n::tr!("meet-voices-unlock")).primary().sm().icon(IconName::Lock).on_click(cx.listener(|_, _, _, cx| cx.emit(PaneEvent::Unlock))));
        fade_in(body, "voices-locked", t).into_any_element()
    }

    fn privacy(&self, t: &Tokens) -> AnyElement {
        let bullet = |s: &'static str| div().flex().gap(t.space_2).child(div().flex_none().child("•")).child(div().flex_1().min_w_0().child(s));
        div()
            .flex()
            .gap(t.space_3)
            .p(t.space_4)
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .text_size(t.text_sm)
            .text_color(t.text_muted)
            .child(div().flex_none().pt(px(2.)).child(Icon::new(IconName::ShieldCheck).size(t.icon_sm).color(t.accent)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.space_1_5)
                    .child(div().child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).child(text::privacy_title())).child(text::privacy_body()))
                    .child(bullet(text::privacy_biometric()))
                    .child(bullet(text::privacy_listen())),
            )
            .into_any_element()
    }
}

impl Render for VoicePane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = folio_ui::tokens(cx).clone();
        let separate = meeting_prefs::get(cx).speakers;
        if self.undo.as_ref().is_some_and(|(_, _, until)| *until <= Instant::now()) {
            self.undo = None;
        }
        let mut list = div().flex().flex_col().rounded(t.radius_md).border_1().border_color(t.border).bg(t.surface).overflow_hidden();
        match (&self.nb, self.locked) {
            (None, _) => list = list.child(div().px(t.space_4).py(t.space_4).text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr!("meet-voices-open-notebook"))),
            (Some(_), true) => list = list.child(self.locked_view(&t, cx)),
            (Some(_), false) => {
                list = list.child(self.list_head(&t, cx));
                if self.confirm_all {
                    list = list.child(self.confirm_all_bar(&t, cx));
                }
                if self.merging {
                    list = list.child(self.merge_bar(&t, cx));
                }
                if let Some((_, msg, _)) = &self.undo {
                    let bar = div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .px(t.space_4)
                        .py(t.space_2)
                        .border_b_1()
                        .border_color(t.border_subtle)
                        .text_size(t.text_sm)
                        .text_color(t.text_muted)
                        .child(Icon::new(IconName::Check).size(t.icon_sm).color(t.accent))
                        .child(div().flex_1().min_w_0().child(SharedString::from(msg.clone())))
                        .child(Button::new("voices-undo", folio_i18n::tr!("common-undo")).ghost().sm().icon(IconName::Undo2).on_click(cx.listener(|this, _, _, cx| this.undo_last(cx))));
                    list = list.child(slide_in(bar, replay_id("voices-undo-bar", self.epoch), &t, Edge::Top, px(4.), t.motion_base));
                }
                if let Some(e) = &self.error {
                    list = list.child(div().px(t.space_4).py(t.space_2).text_size(t.text_sm).text_color(t.danger_text).child(SharedString::from(e.clone())));
                }
                if self.loaded && self.voices.is_empty() {
                    list = list.child(self.empty(&t));
                } else {
                    let voices = self.voices.clone();
                    for (i, v) in voices.iter().enumerate() {
                        list = list.child(self.row(&t, i, v, cx));
                    }
                }
                if self.voices.iter().any(|v| v.sample.is_none()) && !self.voices.is_empty() {
                    list = list.child(
                        div()
                            .flex()
                            .gap(t.space_2)
                            .px(t.space_4)
                            .py(t.space_2_5)
                            .text_size(t.text_xs)
                            .text_color(t.text_faint)
                            .child(Icon::new(IconName::Info).size(t.icon_xs).color(t.text_faint))
                            .child(div().flex_1().min_w_0().child(folio_i18n::tr!("meet-voices-listen-note"))),
                    );
                }
            }
        }
        let body = div()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .child(div().text_size(t.text_sm).text_color(t.text_muted).child(text::section()))
            .child(self.switches(&t, separate, cx))
            .child(div().when(!separate, |d| d.opacity(0.55)).child(list))
            .child(self.privacy(&t));
        SettingsSection::new(folio_i18n::tr!("meet-voices-section-title")).child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_a_voice_was_heard_reads_like_a_person_would_say_it() {
        let now = 1_800_000_000_000;
        let day = 86_400_000;
        assert_eq!(heard_label(now - 3_600_000, now), "hoy");
        assert_eq!(heard_label(now - day, now), "ayer");
        assert_eq!(heard_label(now - 21 * day, now), "hace 3 semanas");
        assert_eq!(heard_label(now - 62 * day, now), "hace 2 meses");
    }

    #[test]
    fn stats_say_meetings_and_minutes() {
        let v = Voice {
            id: 1,
            name: "Ana".into(),
            model: "campp".into(),
            vector: vec![1.],
            weight_ms: 0,
            prints: 1,
            meetings: 1,
            speech_ms: 40_000,
            created_at: 0,
            heard_at: 0,
            last_meeting: None,
            last_page: None,
            sample: None,
        };
        assert_eq!(stats_label(&v), "1 reunión · 1 min de voz");
        let v = Voice { meetings: 9, speech_ms: 14 * 60_000, ..v };
        assert_eq!(stats_label(&v), "9 reuniones · 14 min de voz");
    }
}
