//! The pill: Quill in his ring of light, what was asked and what came of it. It follows the approved mockup
//! (`crates/ui/mockup/asistente/`, «En el PC») and does the same as the phone's (`android/…/ui/Assistant.kt`).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use folio_hands::{Chime, Sound};
use folio_i18n::tr;
use folio_music::system::Order as Tune;
use folio_quill::Citation;
use folio_quill::orders::{MediaKey, Order, Reply, reply};
use folio_quill::tools::{Action, Decision, Rule};
use folio_quill::wide::Why;
use folio_web::engines::BrowserEngine;
use folio_ui::{Tap, Tokens, tap};
use folio_ui::mascot::rig::{self, Hues, Pose, Prop, Rig};
use folio_ui::motion::cubic_bezier;
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt, AnyElement, App, BoxShadow, Context, Corners, ElementId, Entity, FontWeight, HighlightStyle, Hsla, RenderImage, ScrollHandle, SharedString, Pixels, StyledText, Subscription, Task, Window, WindowHandle, canvas, div, point, px,
    relative,
};
use web_time::Instant;

use super::brain::{Act, Asks, Brain, Deed, Do, Done, Hand, Known, Letter, Note, Seen, Way};
use super::hands::{self, Hands};
use super::likes::{self, Aloud};
use super::place::{EDGE, FULL, Grip, W};
use super::voice::Mouth;
use super::{bells, work};
use crate::app::{Dest, FolioApp};
use crate::engine_worker::Listener;
use crate::field::FieldEvent;
use crate::quill::answer_text::{self, Para, ParaKind};
use crate::quill::changes::{ChangeState, LiveBody};
use crate::quill::chat::{Place, egress_label};
use crate::quill::dictation::DictState;
use crate::quill::permission_card;
use crate::quill::service::{AfterConsent, QuillEvent, QuillHub, Surface, TurnState, UiTurn, short_label};
use crate::textarea::TextArea;

mod draw;

/// The card, and the bar at its foot.
const CARD: f32 = 430.;
const BAR: f32 = 63.;
const RING: f32 = 1.5;
/// How long it waits to be told that something heard was said to him, and how often it looks (ms).
/// With nothing on it and the keyboard in another window, in ms.
const ALONE: u64 = 8_000;
const UNANSWERED: u64 = 8000;
const STEP: u64 = 250;
/// Where his box begins (`rig::BOX`), and the words: 10 px after the farthest that anything of his goes.
const HIM: f32 = 2.;
const TEXT: f32 = HIM + rig::BOX.0 + 10.;
/// What of a copied text is seen, and what of it goes.
const PEEK: usize = 160;
const COPIED: usize = 24_000;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Rest,
    Listen,
    Think,
    Speak,
}

pub struct Pill {
    pub(super) brain: Brain,
    pub(super) hands: Arc<dyn Hands>,
    main: WindowHandle<FolioApp>,
    hub: Option<Entity<QuillHub>>,
    input: Entity<TextArea>,
    hint: String,
    top: bool,
    clear: bool,
    grip: Option<Grip>,
    cut: (i32, i32, i32, i32),

    // what moves
    rig: Rig,
    last: Instant,
    age: f32,
    going: Option<f32>,
    level: f32,
    ring: f32,
    turned: f32,
    high: f32,
    want: Rc<Cell<f32>>,
    bar: Rc<Cell<f32>>,
    ticking: bool,
    pics: [Option<Arc<RenderImage>>; 3],
    act: (Pose, Option<Prop>),
    /// Which of several things done he is showing.
    showing: Instant,
    was: Option<Seen>,
    epoch: usize,
    scroll: ScrollHandle,

    // what goes on
    pub(super) mouth: Mouth,
    after: Option<After>,
    /// The answer that is seen, in the hub.
    turn: Option<u64>,
    /// A conversation of its own was begun.
    begun: bool,
    /// Quill was busy with another question: this one waits.
    waiting: Option<(String, bool)>,
    /// It has to be allowed before it goes out of the computer.
    consent: bool,
    copied: Option<String>,
    paper: Option<(folio_quill::actions::Plan, Done)>,
    told: bool,
    held: Option<Instant>,
    offer: bool,
    looking: Option<Arc<AtomicBool>>,
    missing: bool,
    seen_active: bool,
    /// Another window has the keyboard: it goes if it has nothing on it.
    alone: Option<Task<()>>,
    /// Opened by «Oye Quill», with nothing asked yet.
    woken: bool,
    /// Opened by «Oye Quill», and nobody has said yet that it was meant: before a question leaves the computer it asks.
    doubt: bool,
    /// Without an answer to that, in ms (`None`: it is not asking).
    unanswered: Option<u64>,
    /// It asked, and was told something else.
    twice: bool,
    /// The card already said aloud.
    called: Option<String>,
    soon: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

/// Once it has been said.
#[derive(Clone, Copy, PartialEq)]
enum After {
    Hear,
}

pub fn scale(t: &Tokens) -> f32 {
    f32::from(t.content_max_width) / 760.
}

impl Pill {
    pub fn new(main: WindowHandle<FolioApp>, top: bool, clear: bool, offer: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = main.read(cx).ok().map(|a| a.quill.hub.clone());
        let input = cx.new(|cx| TextArea::new("assist-input", &tr!("assist-pc-hint"), cx).chat().bare().max_lines(4));
        input.update(cx, |i, cx| i.focus(window, cx));
        let mut subs = vec![cx.subscribe_in(&input, window, Self::on_input)];
        if let Some(h) = &hub {
            subs.push(cx.observe(h, |this, _, cx| this.on_hub(cx)));
        }
        subs.push(cx.observe_window_activation(window, |this, window, cx| {
            let on = window.is_window_active();
            // (X11 tells it too when a shortcut of the desktop is pressed: the keyboard is still here)
            let here = this.grip.as_ref().is_some_and(Grip::has_it);
            if on {
                this.alone = None;
            } else if this.seen_active && !here {
                this.left_alone(cx);
            }
            this.seen_active |= on;
            cx.notify();
        }));
        let grip = Grip::take(crate::shell::hwnd_of(window));
        Self {
            brain: Brain::default(),
            hands: hands::hands(),
            main,
            hub,
            input,
            hint: String::new(),
            top,
            clear,
            grip,
            cut: (0, 0, 0, 0),
            rig: Rig::new(web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(7, |d| d.subsec_nanos())),
            last: Instant::now(),
            age: 0.,
            going: None,
            level: 0.05,
            ring: 0.,
            turned: 0.,
            high: 0.,
            want: Rc::default(),
            bar: Rc::default(),
            ticking: false,
            pics: Default::default(),
            act: (Pose::Idle, None),
            showing: Instant::now(),
            was: None,
            epoch: 0,
            scroll: ScrollHandle::new(),
            mouth: Mouth::default(),
            after: None,
            turn: None,
            begun: false,
            waiting: None,
            consent: false,
            copied: None,
            paper: None,
            told: false,
            held: None,
            offer,
            looking: None,
            missing: false,
            seen_active: false,
            alone: None,
            woken: false,
            doubt: false,
            unanswered: None,
            twice: false,
            called: None,
            soon: None,
            _subs: subs,
        }
    }

    // -- in and out

    /// It goes, whatever it was doing. An answer goes on in Folio.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.going.is_some() {
            return;
        }
        self.going = Some(0.);
        self.mouth.hush();
        self.after = None;
        self.stop_hearing(cx);
        if let Some(l) = self.looking.take() {
            l.store(true, Ordering::Relaxed);
        }
        if self.offer {
            likes::change(cx, |l| l.offered = true);
        }
        if let Some(g) = &self.grip {
            g.give_back();
        }
        cx.notify();
    }

    /// Nothing is going on, and there is nothing to read or to answer.
    fn idle(&self, cx: &App) -> bool {
        let short = matches!(self.brain.seen, Seen::Idle | Seen::Done(_) | Seen::Failed { .. }) && !self.brain.seen.tall();
        short && self.brain.kept.is_none() && self.input.read(cx).value().is_empty() && !self.occupied(cx) && !self.hub.as_ref().is_some_and(|h| h.read(cx).dictation.aside && h.read(cx).dictation.active())
    }

    /// A press on another window does not close it (dueño, 2026-12-29: «es muy sensible»): with something on it, it stays until it is
    /// closed; with nothing, it goes after a while.
    fn left_alone(&mut self, cx: &mut Context<Self>) {
        self.alone = Some(cx.spawn(async move |this, cx| {
            let mut ms = 0;
            while ms < ALONE {
                cx.background_executor().timer(Duration::from_millis(STEP)).await;
                let Ok(idle) = this.update(cx, |this, cx| this.idle(cx)) else { return };
                ms = if idle { ms + STEP } else { 0 };
            }
            this.update(cx, |this, cx| this.close(cx)).ok();
        }));
    }

    pub fn is_going(&self) -> bool {
        self.going.is_some()
    }

    fn stop_hearing(&mut self, cx: &mut Context<Self>) {
        if let Some(h) = &self.hub {
            h.update(cx, |h, cx| {
                if h.dictation.aside && h.dictation.active() {
                    h.dictation_cancel(cx);
                }
            });
        }
    }

    fn on_input(&mut self, input: &Entity<TextArea>, ev: &FieldEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            FieldEvent::Changed => {
                let n = input.read(cx).value().chars().count();
                if n > 0 {
                    // (nobody writes by mistake)
                    self.doubt = false;
                    self.mouth.hush();
                    self.after = None;
                    if self.brain.seen == Seen::Listening {
                        self.stop_hearing(cx);
                    }
                    self.brain.typing();
                    self.rig.typed(n);
                } else if self.brain.seen == Seen::Typing {
                    self.brain.quiet();
                }
            }
            FieldEvent::Submit => self.send(window, cx),
            FieldEvent::Escape => self.close(cx),
        }
        cx.notify();
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.input.update(cx, |i, cx| i.clear(cx));
        self.hear(text, false, window, cx);
    }

    /// Said or written: whatever was going on is over.
    fn hear(&mut self, text: String, spoken: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.mouth.hush();
        self.after = None;
        self.soon = None;
        self.copied = None;
        self.waiting = None;
        self.missing = false;
        if self.asks_first(cx) {
            self.unanswered = Some(0);
            // Twice something else: they are talking, and not to him.
            if !matches!(reply(&text), Reply::Yes | Reply::No) && std::mem::replace(&mut self.twice, true) {
                return self.not_for_me(cx);
            }
        }
        if self.consent && !matches!(reply(&text), Reply::Yes | Reply::No) {
            self.consent = false;
            self.with_hub(cx, |h, cx| h.consent_answer(false, cx));
        }
        self.know(cx);
        self.brain.hear(&text, spoken);
        self.run(window, cx);
    }

    fn know(&mut self, cx: &mut Context<Self>) {
        let l = likes::get(cx);
        self.brain.known = Known {
            reach: self.hub.as_ref().map(|h| h.read(cx).prefs.reach.clone()).unwrap_or_default(),
            here: l.here,
            by_saying: l.by_saying,
            notebook: self.hub.as_ref().is_some_and(|h| h.read(cx).nb.is_some() && !h.read(cx).locked),
            prefix: folio_i18n::system_locale().as_deref().and_then(super::brain::prefix_of).or_else(|| match folio_i18n::lang() {
                // (a system that does not say its country)
                folio_i18n::Lang::Pt => Some("55"),
                folio_i18n::Lang::En | folio_i18n::Lang::Es => None,
                _ => Some("34"),
            }),
            confirm: self.doubt.then(|| self.hub.as_ref()?.read(cx).apart_goes_to()).flatten().map(|k| short_label(k).to_string()),
            engine: self.doubt.then(|| browser(cx).0.name().to_string()),
        };
    }

    // -- «Oye Quill», heard by mistake

    /// A yes: it is kept, and not asked again. Whether there was a doubt.
    fn sure(&mut self, cx: &mut Context<Self>) -> bool {
        let was = std::mem::take(&mut self.doubt);
        if was {
            likes::change(cx, |l| l.oye_sends = true);
        }
        was
    }

    /// It is asking whether it goes on, and it is not known whether anybody is there.
    fn asks_first(&self, cx: &App) -> bool {
        self.doubt && (self.brain.unsure() || self.consent || self.asks_web(cx).is_some())
    }

    /// The card of the internet that waits.
    fn asks_web(&self, cx: &App) -> Option<String> {
        live(self.turn_of(cx)?).filter(|(_, b)| matches!(b, LiveBody::Web(_))).map(|(id, _)| id.to_string())
    }

    /// Nobody answers: it goes in silence.
    fn count(&mut self, cx: &mut Context<Self>) {
        if self.unanswered.is_some() || !self.asks_first(cx) {
            return;
        }
        self.unanswered = Some(0);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(STEP)).await;
                let on = this.update(cx, |this, cx| {
                    if this.going.is_some() || !this.asks_first(cx) {
                        this.unanswered = None;
                        return false;
                    }
                    let busy = this.mouth.on() || this.brain.seen == Seen::Typing || this.hub.as_ref().is_some_and(|h| h.read(cx).dictation.takes_words());
                    let ms = if busy { 0 } else { this.unanswered.unwrap_or(0) + STEP };
                    this.unanswered = Some(ms);
                    if ms >= UNANSWERED {
                        this.not_for_me(cx);
                    }
                    ms < UNANSWERED
                });
                if !on.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Nothing was sent, and what was heard goes with the window.
    fn not_for_me(&mut self, cx: &mut Context<Self>) {
        crate::diag::info("assistant: it was not for him", &[]);
        if std::mem::take(&mut self.consent) {
            self.with_hub(cx, |h, cx| h.consent_answer(false, cx));
        } else if self.asks_web(cx).is_some() {
            self.answer_card(Decision::No, cx);
        }
        self.close(cx);
    }

    /// A card that is said, and waits for its answer.
    fn call(&mut self, text: String, listens: bool, cx: &mut Context<Self>) {
        self.mouth.hush();
        let listens = listens && self.brain.spoke;
        self.after = listens.then_some(After::Hear);
        if self.aloud(cx) {
            self.say(text, cx);
        } else if listens {
            self.wait_to_hear(cx);
        }
    }

    fn wait_to_hear(&mut self, cx: &mut Context<Self>) {
        self.soon = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(900)).await;
            this.update(cx, |this, cx| this.said(cx)).ok();
        }));
    }

    fn with_hub<R>(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut QuillHub, &mut Context<QuillHub>) -> R) -> Option<R> {
        Some(self.hub.as_ref()?.update(cx, f))
    }

    // -- what has to be done

    pub(super) fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while !self.brain.out.is_empty() {
            let d = self.brain.out.remove(0);
            self.perform(d, window, cx);
        }
        self.count(cx);
        cx.notify();
    }

    /// What takes its time, off the window's thread, and back.
    fn work<T: Send + 'static>(&mut self, window: &Window, cx: &mut Context<Self>, f: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static) {
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_spawn(async move { f() }).await;
            this.update_in(cx, |this, window, cx| {
                if this.going.is_none() {
                    then(this, r, window, cx);
                    this.run(window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn after_ms(&mut self, ms: u64, window: &Window, cx: &mut Context<Self>, f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static) {
        self.soon = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(ms)).await;
            this.update_in(cx, |this, window, cx| {
                f(this, window, cx);
                this.run(window, cx);
            })
            .ok();
        }));
    }

    fn aloud(&self, cx: &App) -> bool {
        match likes::get(cx).aloud {
            Aloud::Always => true,
            Aloud::Never => false,
            Aloud::Spoken => self.brain.spoke,
        }
    }

    fn perform(&mut self, d: Do, window: &mut Window, cx: &mut Context<Self>) {
        match d {
            Do::Say { text: Some(t), listens } => self.call(t, listens, cx),
            Do::Say { text: None, listens } => {
                self.mouth.hush();
                self.after = (listens && self.brain.spoke).then_some(After::Hear);
                if self.after.is_some() {
                    self.wait_to_hear(cx);
                }
            }
            Do::Chime(c) => self.chime(c, cx),
            Do::Next(ms) => self.after_ms(ms, window, cx, |this, _, _| this.brain.next()),
            Do::Quick(all) => self.quick(all, window, cx),
            Do::Open(name) => {
                let (h, nb, wide) = (self.hands.clone(), self.notebook(cx), super::all_notebooks(cx));
                self.work(
                    window,
                    cx,
                    move || {
                        let all = super::programs(&h);
                        let program = folio_hands::best(&all, &name).cloned();
                        let page = if program.is_none() { nb.and_then(|nb| work::pages(&nb, wide, &name, 1).pop()) } else { None };
                        (name, program, page)
                    },
                    |this, (name, program, page), _, _| this.brain.opened(&name, program, page),
                );
            }
            Do::Listen(what) => {
                let h = self.hands.clone();
                self.work(
                    window,
                    cx,
                    move || super::programs(&h).iter().any(|p| p.name.eq_ignore_ascii_case("spotify")),
                    move |this, spotify, window, cx| {
                        let q = super::brain::enc(&what);
                        let url = if spotify { format!("spotify:search:{q}") } else { format!("https://music.youtube.com/search?q={q}") };
                        this.part(Hand::Url(url), window, cx);
                    },
                );
            }
            Do::Look(what, line) => {
                let (Some(nb), look) = (self.notebook(cx), crate::quill::host::appearance_now(cx)) else { return self.brain.shut() };
                let page = crate::capture_into::chosen(cx).map(|p| p.0);
                let today = crate::clock::Clock::now().today();
                self.work(window, cx, move || work::look(&nb, what, &line, today, page, look), move |this, p, _, cx| {
                    let rule = this.hub.as_ref().map_or(Rule::Ask, |h| h.read(cx).prefs.rule(kind(what)));
                    let item = p.map(|p| {
                        this.paper = Some((p.plan, p.item.clone()));
                        p.item
                    });
                    this.brain.note(what, rule, item);
                });
            }
            Do::Write => {
                let (Some((plan, item)), Some(nb)) = (self.paper.take(), self.notebook(cx)) else { return self.brain.failed(tr!("assist-pc-failed")) };
                let always = self.hub.as_ref().is_some_and(|h| h.read(cx).prefs.rule(plan.action) == Rule::Always);
                self.work(window, cx, move || work::write(&nb, plan, if always { "always" } else { "once" }), move |this, w, _, cx| this.wrote(w, item, cx));
            }
            Do::Rule(what, r) => drop(self.with_hub(cx, |h, cx| h.change_prefs(|p| p.set_rule(kind(what), r), cx))),
            Do::Find { what, said } => {
                let Some(nb) = self.notebook(cx) else { return self.brain.shut() };
                let stop = Arc::new(AtomicBool::new(false));
                self.looking = Some(stop.clone());
                let (h, wide) = (self.hands.clone(), super::all_notebooks(cx));
                self.work(
                    window,
                    cx,
                    move || {
                        let mut rows: Vec<Way> = work::pages(&nb, wide, &what, 4)
                            .into_iter()
                            .map(|p| Way { icon: IconName::FileText, title: p.title, sub: Some(format!("Folio · «{}»", p.book)), act: Act::Out(Hand::Page { id: p.id, notebook: p.far }) })
                            .collect();
                        rows.extend(h.files(&what, &stop).into_iter().take(4).map(|p| Way {
                            icon: IconName::File,
                            title: p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                            sub: p.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()),
                            act: Act::Out(Hand::File(p)),
                        }));
                        (rows, said)
                    },
                    |this, (rows, said), _, cx| {
                        if !rows.is_empty() {
                            this.chime(Chime::Done, cx);
                        }
                        this.brain.found(rows, said);
                    },
                );
            }
            Do::Copied(ask) => {
                let text = cx.read_from_clipboard().and_then(|c| c.text()).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
                let Some(text) = text else { return self.brain.failed(tr!("assist-pc-nothing-copied")) };
                let peek: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
                self.copied = Some(if peek.chars().count() > PEEK { peek.chars().take(PEEK).chain(['…']).collect() } else { peek });
                let text: String = text.chars().take(COPIED).collect();
                self.ask(format!("{ask}\n\n{text}"), true, cx);
            }
            Do::Ask(said) => self.ask(said, false, cx),
            Do::Reach(r) => drop(self.with_hub(cx, |h, cx| h.change_prefs(|p| folio_quill::reach::put(&mut p.reach, r), cx))),
            Do::Here(who, by) => likes::change(cx, |l| {
                l.here.insert(who, by);
            }),
            Do::Part(h) => self.part(h, window, cx),
            Do::Out(h) => self.out(h, window, cx),
            Do::Act(a) => self.act(a, window, cx),
            Do::Hear => self.listen(cx),
            Do::Type(text) => {
                self.input.update(cx, |i, cx| {
                    i.set_value(&text, cx);
                    i.focus(window, cx);
                });
                self.brain.typing();
            }
            Do::Card(yes) => self.answer_card(if yes { Decision::AllowOnce } else { Decision::No }, cx),
            Do::Sure => drop(self.sure(cx)),
            Do::Close => self.not_for_me(cx),
        }
    }

    fn chime(&self, c: Chime, cx: &App) {
        if likes::get(cx).sounds {
            self.hands.chime(c);
        }
    }

    fn notebook(&self, cx: &App) -> Option<crate::quill::service::NbCtx> {
        let h = self.hub.as_ref()?.read(cx);
        h.nb.clone().filter(|_| !h.locked)
    }

    /// Volume, music and timers: done at once, in the order they were said.
    fn quick(&mut self, all: Vec<Order>, window: &mut Window, cx: &mut Context<Self>) {
        let mut out: Vec<Option<Result<Done, String>>> = Vec::new();
        let mut slow: Vec<(usize, Order)> = Vec::new();
        for (i, o) in all.into_iter().enumerate() {
            out.push(match o {
                Order::Timer { seconds } => {
                    let b = bells::timer(seconds, cx);
                    let mut d = Done::new(IconName::Timer, tr!("assist-a-timer"), Prop::Timer).undo(tr!("assist-stop"), Act::StopTimer(b.id));
                    d.until = Some(b.at);
                    Some(Ok(d))
                }
                Order::Alarm { hour, minute } => {
                    let b = bells::alarm(hour, minute, cx);
                    Some(Ok(Done::new(IconName::Clock, bells::hm(b.at), Prop::Alarm).sub(tr!("assist-an-alarm")).undo(tr!("assist-pc-undo"), Act::StopTimer(b.id))))
                }
                Order::Media { what } => match press(what, cx) {
                    true => Some(Ok(media(what))),
                    false => {
                        slow.push((i, o));
                        None
                    }
                },
                o => {
                    slow.push((i, o));
                    None
                }
            });
        }
        let h = self.hands.clone();
        self.work(
            window,
            cx,
            move || {
                for (i, o) in slow {
                    out[i] = Some(at_once(&*h, o));
                }
                out.into_iter().flatten().collect::<Vec<_>>()
            },
            |this, all, _, _| this.brain.quick(all),
        );
    }

    fn wrote(&mut self, w: Option<work::Written>, item: Done, cx: &mut Context<Self>) {
        let Some(w) = w else { return self.brain.failed(tr!("assist-pc-failed")) };
        self.with_hub(cx, |_, cx| cx.emit(QuillEvent::Changed { page_id: w.page, tree_changed: w.tree }));
        self.brain.wrote(item.undo(tr!("assist-pc-undo"), Act::Undo(w.change)));
    }

    fn act(&mut self, a: Act, window: &mut Window, cx: &mut Context<Self>) {
        match a {
            Act::StopTimer(id) => {
                bells::stop(id, cx);
                self.brain.short(Done::new(IconName::Timer, tr!("assist-pc-timer-stopped"), None));
            }
            // (of the answer that is seen: its row says it)
            Act::Undo(id) if self.turn_of(cx).is_some_and(|t| t.acts.changes.iter().any(|c| c.id == id)) => {
                let turn = self.turn.unwrap_or_default();
                self.with_hub(cx, |h, cx| h.undo_changes(turn, vec![id], false, cx));
            }
            Act::Undo(id) => {
                let (Some(nb), look) = (self.notebook(cx), crate::quill::host::appearance_now(cx)) else { return self.brain.shut() };
                self.work(window, cx, move || work::undo(&nb, id, look), |this, r, _, cx| match r {
                    Some((page_id, tree_changed)) => {
                        this.with_hub(cx, |_, cx| cx.emit(QuillEvent::Changed { page_id, tree_changed }));
                        this.brain.short(Done::new(IconName::Undo2, tr!("assist-pc-undone"), None));
                    }
                    None => this.brain.failed(tr!("assist-pc-failed")),
                });
            }
            Act::Unmute => {
                let h = self.hands.clone();
                self.work(window, cx, move || h.volume(Sound::Unmute), |this, r, _, _| {
                    this.brain.quick(vec![r.map(volume).map_err(|f| hands::why(&f))])
                });
            }
            Act::Download => {
                self.missing = false;
                self.with_hub(cx, |h, cx| h.dictation_download(cx));
                self.brain.rest();
            }
            Act::Keep { task } => {
                let look = crate::quill::host::appearance_now(cx);
                let (Some(nb), Some(text)) = (self.notebook(cx), self.turn_of(cx).map(|t| t.text.clone())) else { return };
                let plain: Vec<Para> = answer_text::parse(&text);
                let first = plain.first().map(|p| p.text.clone()).unwrap_or_default();
                let mut title: String = first.split(['.', '\n']).next().unwrap_or("").chars().take(80).collect();
                if title.trim().is_empty() {
                    title = tr!("assist-pc-the-copied");
                }
                let page = crate::capture_into::chosen(cx).map(|p| p.0);
                let item = if task { Done::new(IconName::CircleCheck, title.clone(), Prop::Check) } else { Done::new(IconName::FileText, tr!("assist-pc-kept"), Prop::Book).sub(title.clone()) };
                self.work(window, cx, move || work::write(&nb, work::keep(&nb, task, title.trim(), &text, page, look)?, "once"), move |this, w, _, cx| this.wrote(w, item, cx));
            }
            Act::AllowFar => {
                let (Some(nb), Some(t)) = (self.notebook(cx), self.turn_of(cx).cloned()) else { return };
                let Some(prefs) = self.hub.as_ref().map(|h| h.read(cx).prefs.clone()) else { return };
                let Some(kind) = crate::quill::learn::task_kind(&prefs, crate::quill::prefs::Task::Chat) else { return };
                let ids: Vec<String> = t.shut.iter().filter(|(_, w)| *w == Why::Provider).map(|(f, _)| f.id.clone()).collect();
                self.brain.seen = Seen::Thinking;
                self.work(window, cx, move || crate::quill::others::allow(&nb.db, &ids, &prefs, kind), move |this, _, _, cx| this.ask(t.question, this.copied.is_some(), cx));
            }
            _ => {}
        }
    }

    // -- leaving

    /// Once it has been seen what goes.
    fn part(&mut self, h: Hand, window: &mut Window, cx: &mut Context<Self>) {
        let ms = if tokens(cx).reduce_motion { 250 } else { 750 };
        self.after_ms(ms, window, cx, move |this, window, cx| this.out(h, window, cx));
    }

    fn out(&mut self, h: Hand, window: &mut Window, cx: &mut Context<Self>) {
        crate::diag::info("assistant: leaves for", &[("what", what(&h).into())]);
        match h {
            Hand::Program(p) => {
                let hands = self.hands.clone();
                return self.work(window, cx, move || hands.open(&p), |this, r, _, cx| this.left(r, cx));
            }
            Hand::Power(p) => {
                let hands = self.hands.clone();
                return self.work(window, cx, move || hands.power(hands::power_of(p)), |this, r, _, cx| this.left(r, cx));
            }
            Hand::Url(u) => self.hands.link(&u, cx),
            Hand::Web(q) => {
                let url = web(&q, cx);
                self.hands.link(&url, cx);
            }
            Hand::File(p) => self.hands.show(p, false, cx),
            Hand::Folder(p) => self.hands.show(p, true, cx),
            Hand::Copy(t) => self.hands.copy(t, cx),
            Hand::Page { id, notebook: Some(n) } => {
                crate::deep_link::go(&id, Some(n), None);
                cx.defer(crate::shell::show_main);
            }
            Hand::Page { id, .. } => {
                let main = self.main;
                cx.defer(move |cx| {
                    crate::shell::show_main(cx);
                    main.update(cx, |app, _, cx| app.go_to(&id, Dest::Current, None, false, cx)).ok();
                });
            }
            Hand::Folio => cx.defer(crate::shell::show_main),
            Hand::Choose => self.in_folio(cx, |h, cx| h.open_setup(None, cx)),
            Hand::Permissions => self.in_folio(cx, |h, cx| h.open_permissions(cx)),
            Hand::Talk => {
                self.with_hub(cx, |h, cx| h.show_apart(cx));
                self.in_folio(cx, |h, cx| h.go_full(cx));
            }
        }
        self.close(cx);
    }

    fn left(&mut self, r: Result<(), folio_hands::Failed>, cx: &mut Context<Self>) {
        match r {
            Ok(()) => self.close(cx),
            Err(f) => self.brain.failed(hands::why(&f)),
        }
    }

    fn in_folio(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut QuillHub, &mut Context<QuillHub>) + 'static) {
        let Some(h) = self.hub.clone() else { return };
        cx.defer(move |cx| {
            crate::shell::show_main(cx);
            h.update(cx, f);
        });
    }

    // -- hearing

    pub(super) fn listen(&mut self, cx: &mut Context<Self>) {
        self.woken = false;
        self.listen_to(None, cx);
    }

    pub(super) fn occupied(&self, cx: &App) -> bool {
        let thinks = self.turn_of(cx).is_some_and(|t| !matches!(t.state, TurnState::Done { .. } | TurnState::Failed { .. } | TurnState::Cancelled));
        self.is_going() || self.mouth.on() || thinks
    }

    /// «Oye Quill» has just been said to it. `opened` by that: with nothing asked, it closes.
    pub(super) fn woken(&mut self, l: Listener, opened: bool, cx: &mut Context<Self>) {
        self.woken = opened;
        self.doubt |= opened && !likes::get(cx).oye_sends;
        self.listen_to(Some(l), cx);
    }

    fn listen_to(&mut self, woken: Option<Listener>, cx: &mut Context<Self>) {
        self.mouth.hush();
        self.after = None;
        self.soon = None;
        self.input.update(cx, |i, cx| i.clear(cx));
        let Some(h) = self.hub.clone() else {
            return woken.map(Listener::close).unwrap_or_default();
        };
        h.update(cx, |h, cx| h.dictation_aside(woken, cx));
        if h.read(cx).dictation.aside && h.read(cx).dictation.listening() {
            if likes::get(cx).sounds {
                h.update(cx, |h, _| h.dictation_chimes());
            }
            self.chime(Chime::Listen, cx);
            self.brain.listening();
        }
        self.on_hub(cx);
        cx.notify();
    }

    /// What was being said is over.
    pub(super) fn said(&mut self, cx: &mut Context<Self>) {
        match self.after.take() {
            Some(After::Hear) if self.going.is_none() => self.listen(cx),
            _ => {}
        }
        cx.notify();
    }

    // -- the question

    fn turn_of<'a>(&self, cx: &'a App) -> Option<&'a UiTurn> {
        self.hub.as_ref()?.read(cx).turn(self.turn?)
    }

    /// `copied`: with a text of another program in it.
    fn ask(&mut self, q: String, copied: bool, cx: &mut Context<Self>) {
        let Some(h) = self.hub.clone() else { return self.brain.shut() };
        let hub = h.read(cx);
        if hub.nb.is_none() || hub.locked {
            return self.brain.shut();
        }
        if !hub.prefs.enabled || !hub.prefs.configured() {
            return self.brain.nobody();
        }
        if hub.busy() {
            // Its own answer, not finished: another question takes its place. Somebody else's: it waits for it.
            match self.turn_of(cx).is_some_and(|t| matches!(t.state, TurnState::Working(_) | TurnState::Streaming)) {
                true => h.update(cx, |h, cx| h.cancel(cx)),
                false => {
                    self.waiting = Some((q, copied));
                    self.brain.seen = Seen::Thinking;
                    return;
                }
            }
        }
        // In a conversation of its own: what is open in Folio's chat stays as it is.
        let fresh = !std::mem::replace(&mut self.begun, true);
        self.told = false;
        self.scroll.set_offset(point(px(0.), px(0.)));
        let doubt = self.doubt;
        self.turn = h.update(cx, |h, cx| h.ask_apart(q, fresh, copied, doubt, cx));
        if self.turn.is_none() {
            if !h.read(cx).consent.as_ref().is_some_and(|c| matches!(c.then, AfterConsent::Apart(_))) {
                return self.brain.nobody();
            }
            self.consent = true;
        }
        self.goes_on(cx);
        self.brain.asking();
        if self.consent {
            self.brain.card(Some((true, true)));
            // (this card is also the one that asks whether it was meant)
            if self.doubt
                && let Some(k) = h.read(cx).consent.as_ref().map(|c| c.kind)
            {
                self.call(tr!("assist-pc-allow-title", name = k.label()), true, cx);
                self.count(cx);
            }
        }
    }

    /// Once it has answered, it listens again.
    fn goes_on(&mut self, cx: &App) {
        self.after = (likes::get(cx).goes_on && self.brain.spoke).then_some(After::Hear);
    }

    fn agree(&mut self, yes: bool, cx: &mut Context<Self>) {
        let Some(h) = self.hub.clone() else { return };
        if !yes && self.doubt {
            return self.not_for_me(cx);
        }
        self.sure(cx);
        self.consent = false;
        h.update(cx, |h, cx| h.consent_answer(yes, cx));
        if yes {
            self.turn = h.read(cx).apart.as_ref().and_then(|c| c.turns.last()).map(|t| t.id);
            self.brain.asking();
            self.goes_on(cx);
        } else {
            self.brain.rest();
        }
        cx.notify();
    }

    fn answer_card(&mut self, d: Decision, cx: &mut Context<Self>) {
        if self.consent {
            return self.agree(d == Decision::AllowOnce, cx);
        }
        let Some((id, call)) = self.turn_of(cx).and_then(|t| Some((t.id, live(t)?.0.to_string()))) else { return };
        if self.asks_web(cx).is_some() && d != Decision::No && self.sure(cx) {
            self.goes_on(cx);
        }
        self.with_hub(cx, |h, cx| h.answer_card(id, &call, d, cx));
    }

    /// Something changed in the hub: what was dictated, the answer, its cards.
    fn on_hub(&mut self, cx: &mut Context<Self>) {
        if self.going.is_some() {
            return;
        }
        let Some(h) = self.hub.clone() else { return };
        if h.read(cx).dictation.aside && h.read(cx).dictation.heard.is_some() {
            let heard = h.update(cx, |h, _| h.dictation.heard.take()).unwrap_or(Ok(String::new()));
            self.missing = heard.is_err() && h.read(cx).dictation_model.is_some();
            let me = cx.entity().downgrade();
            // (from the window, which is not here)
            cx.defer(move |cx| super::with_pill(cx, move |window, cx| drop(me.update(cx, |this, cx| this.heard(heard, window, cx)))));
        }
        if let Some((q, copied)) = self.waiting.take_if(|_| !h.read(cx).busy()) {
            self.ask(q, copied, cx);
        }
        let Some(t) = self.turn_of(cx) else { return cx.notify() };
        let card = live(t).map(|(_, body)| match body {
            LiveBody::Plan(p) => (p.action.can_always(), true),
            LiveBody::External(e) => (!e.destructive, true),
            LiveBody::Web(_) => (true, true),
        });
        let over = matches!(t.state, TurnState::Done { .. } | TurnState::Failed { .. } | TurnState::Cancelled);
        let failed = matches!(t.state, TurnState::Failed { .. });
        let text = t.text.clone();
        if !self.consent {
            self.brain.card(card);
        }
        if self.doubt
            && let Some(id) = self.asks_web(cx).filter(|id| self.called.as_ref() != Some(id))
        {
            self.called = Some(id);
            self.call(tr!("quillcore-web-ask"), true, cx);
            self.count(cx);
        }
        if !self.told && self.brain.seen == Seen::Answer {
            if self.aloud(cx) && card.is_none() {
                self.say_answer(&text, over, cx);
            }
            if over {
                self.told = true;
                self.chime(if failed { Chime::Fail } else { Chime::Done }, cx);
                if !self.mouth.on() {
                    match self.brain.spoke && !failed && likes::get(cx).aloud == Aloud::Never {
                        true => self.after = None,
                        false => self.said(cx),
                    }
                }
            }
        }
        cx.notify();
    }

    fn heard(&mut self, heard: Result<String, String>, window: &mut Window, cx: &mut Context<Self>) {
        // It was not said to him: he goes as he came. (Two letters are what is left of his name.)
        if std::mem::take(&mut self.woken) && heard.as_ref().is_ok_and(|t| t.chars().filter(|c| c.is_alphanumeric()).count() < 3) {
            crate::diag::info("assistant: nobody asked for anything", &[]);
            return self.close(cx);
        }
        match heard {
            // (what was asked goes on being seen, until its time is over)
            Err(_) if self.asks_first(cx) => {
                if self.brain.seen == Seen::Listening {
                    self.brain.quiet();
                }
            }
            Ok(t) if t.trim().is_empty() && self.asks_first(cx) => return self.not_for_me(cx),
            Ok(t) if !t.trim().is_empty() => self.hear(t, true, window, cx),
            Ok(_) => self.brain.quiet(),
            Err(why) if self.missing => {
                self.brain.spoke = false;
                self.brain.failed(why);
                if let Seen::Failed { deed, .. } = &mut self.brain.seen {
                    *deed = Some(Deed { name: tr!("quillui-chat-download"), act: Act::Download, main: true });
                }
                self.run(window, cx);
            }
            Err(why) => {
                self.brain.failed(why);
                self.run(window, cx);
            }
        }
        cx.notify();
    }
}

/// The card of a turn that waits.
fn live(t: &UiTurn) -> Option<(&str, &LiveBody)> {
    t.acts.steps.iter().find_map(|s| Some((s.call_id.as_str(), &s.card.as_ref()?.live.as_ref()?.body)))
}

fn kind(n: Note) -> Action {
    match n {
        Note::Task => Action::Tasks,
        Note::Event => Action::Calendar,
    }
}

fn what(h: &Hand) -> &'static str {
    match h {
        Hand::Program(_) => "program",
        Hand::Url(_) => "address",
        Hand::Web(_) => "search",
        Hand::File(_) => "file",
        Hand::Folder(_) => "folder",
        Hand::Page { .. } => "page",
        Hand::Folio | Hand::Choose | Hand::Permissions | Hand::Talk => "folio",
        Hand::Copy(_) => "clipboard",
        Hand::Power(_) => "power",
    }
}

/// With the browser's search engine chosen in Folio; if none was, the one most people have.
fn web(q: &str, cx: &App) -> String {
    let (e, server) = browser(cx);
    e.url(q, server.as_deref()).unwrap_or_default()
}

fn browser(cx: &App) -> (BrowserEngine, Option<String>) {
    let p = cx.try_global::<crate::prefs::PrefsGlobal>().and_then(|g| Some((g.0.browser_engine()?, g.0.browser_search_server.clone())));
    p.filter(|(e, server)| e.url("a", server.as_deref()).is_some()).unwrap_or((BrowserEngine::Google, None))
}

fn volume(n: u8) -> Done {
    Done::new(IconName::Volume2, tr!("assist-pc-volume", n = n as i64), Prop::Speaker)
}

fn media(what: MediaKey) -> Done {
    let (icon, title) = match what {
        MediaKey::Play => (IconName::Play, tr!("assist-pc-playing")),
        MediaKey::Pause => (IconName::Pause, tr!("assist-pc-paused")),
        MediaKey::Next => (IconName::SkipForward, tr!("assist-pc-skipped")),
        MediaKey::Previous => (IconName::SkipBack, tr!("assist-pc-skipped")),
    };
    Done::new(icon, title, Prop::Music)
}

/// What Folio's own player shows; if it shows nothing, whatever sounds in the computer is looked for.
fn press(what: MediaKey, cx: &mut App) -> bool {
    let Some(m) = crate::music::music(cx) else { return false };
    let (play, skip) = match what {
        MediaKey::Play => (Some(true), None),
        MediaKey::Pause => (Some(false), None),
        MediaKey::Next => (None, Some(true)),
        MediaKey::Previous => (None, Some(false)),
    };
    m.update(cx, |m, cx| m.press(play, skip, cx))
}

fn at_once(h: &dyn Hands, o: Order) -> Result<Done, String> {
    let said = |r: Result<u8, folio_hands::Failed>| r.map_err(|f| hands::why(&f));
    match o {
        Order::Silent { on: true } | Order::Volume { steps: -100 } => {
            said(h.volume(Sound::Mute))?;
            Ok(Done::new(IconName::VolumeX, tr!("assist-pc-silent"), Prop::Mute).undo(tr!("assist-pc-sound"), Act::Unmute))
        }
        Order::Silent { on: false } => said(h.volume(Sound::Unmute)).map(volume),
        Order::Volume { steps: 100 } => said(h.volume(Sound::Set(100))).map(volume),
        Order::Volume { steps } => {
            let one = if steps > 0 { Sound::Up } else { Sound::Down };
            let mut n = said(h.volume(one))?;
            for _ in 1..steps.unsigned_abs().min(10) {
                n = said(h.volume(one))?;
            }
            Ok(volume(n))
        }
        Order::Media { what } => {
            let t = match what {
                MediaKey::Play => Tune::Play,
                MediaKey::Pause => Tune::Pause,
                MediaKey::Next => Tune::Next,
                MediaKey::Previous => Tune::Previous,
            };
            if h.tune(t) { Ok(media(what)) } else { Err(tr!("assist-pc-no-media")) }
        }
        _ => Err(tr!("assist-pc-failed")),
    }
}

