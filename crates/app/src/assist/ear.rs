//! «Oye Quill»: the meetings worker waits for the phrase with the microphone chosen for it, also with Folio in the tray. It learns
//! too the voice of its owner ([`teach`]), to answer to nobody else.
//!
//! The sound never leaves the memory of that process. While something else wants the microphone (a meeting, a dictation, the
//! pill) or the session of the system is locked, there is no process at all. What ends by itself is started again, each time
//! later (`Turn`).

use std::cell::RefCell;
use std::path::PathBuf;

use folio_i18n::tr;
use folio_meeting::models::ModelSpec;
use folio_meeting::proto::{ProblemKind, Source};
use folio_meeting::wake::{self, LessonAt};
use gpui::App;
use web_time::{Duration, Instant};

use super::likes::{self, Whose};
use crate::engine_worker::{Ear, Listener};
use crate::meeting_models::{self as models, ModelState};

pub mod voice;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Off,
    /// The model is not here yet ([`coming`] says how it goes).
    Model,
    /// It is learning a voice ([`lesson`]).
    Learning,
    Starting,
    Listening,
    /// A meeting has the microphone.
    Meeting,
    /// A dictation or the pill have it, or the session is locked.
    Aside,
    NoMic,
    Denied,
    NoWorker,
    OldWorker,
    Failed,
}

/// How the model comes.
#[derive(Debug, PartialEq)]
pub enum Coming {
    /// Bytes, of how many.
    On(u64, u64),
    Stopped(String),
}

/// The learning of a voice.
#[derive(Clone, Debug, PartialEq)]
pub enum Lesson {
    /// The models are on their way.
    Model,
    Opening,
    /// The last time that does not count says why for a while.
    Going(LessonAt),
    /// It is being kept.
    Keeping,
    Trouble(String),
}

/// When to try again.
#[derive(Default)]
struct Turn {
    fails: u32,
    next: Option<Instant>,
}

impl Turn {
    /// 5 s, 10, 20… up to five minutes; a microphone that is not there is looked for each half a minute at most.
    fn failed(&mut self, mic: bool) -> Duration {
        self.fails += 1;
        let wait = Duration::from_secs((5 << (self.fails - 1).min(6)).min(if mic { 30 } else { 300 }));
        self.next = Some(Instant::now() + wait);
        wait
    }
    fn soon(&mut self) {
        self.next = Some(Instant::now() + Duration::from_secs(1));
    }
    fn due(&self) -> bool {
        self.next.is_none_or(|n| Instant::now() >= n)
    }
}

#[derive(Default)]
struct Hearing {
    state: State,
    listener: Option<Listener>,
    turn: Turn,
    /// The microphone is open since.
    open: Option<Instant>,
    /// It was said, until it is known that nobody locked the session meanwhile.
    heard: bool,
    locked: bool,
    asked: Option<Instant>,
    /// The wall clock at the last look: a jump is a computer that was asleep.
    wall: i64,
    mic: String,
    running: bool,
    lesson: Option<Lesson>,
    teacher: Option<Listener>,
    /// Until when the reason of [`Lesson::Going`] is said.
    why: Option<Instant>,
    /// It opened the microphone, or heard the phrase, for the last time: it does not stay open for nobody.
    since: Option<Instant>,
    /// The keyring is being asked for the voice.
    seeking: bool,
}

thread_local! {
    static HEARING: RefCell<Hearing> = RefCell::default();
}

/// A lesson in which nobody says anything ends.
const NOBODY: Duration = Duration::from_secs(60);
/// A lock is noticed in this time.
const LOOK: Duration = Duration::from_secs(2);
const ASLEEP_MS: i64 = 10_000;
/// After this long with the microphone open, what failed before is forgotten.
const WELL: Duration = Duration::from_secs(60);

pub fn install(cx: &mut App) {
    if likes::get(cx).oye {
        run(cx);
    }
}

pub fn on(cx: &App) -> Option<bool> {
    let l = likes::get(cx);
    (l.on && crate::engine_worker::worker_exe().is_some()).then_some(l.oye)
}

pub fn toggle(cx: &mut App) {
    set(!likes::get(cx).oye, cx);
}

pub fn set(on: bool, cx: &mut App) {
    likes::change(cx, |l| l.oye = on);
    crate::diag::info("assistant: wake phrase", &[("on", on.into())]);
    if on {
        models::download_after(wake::model());
        if likes::get(cx).whose == Whose::Mine {
            models::download_after(std::slice::from_ref(wake::voice_model()));
        }
        HEARING.with_borrow_mut(|h| h.turn = Turn::default());
        run(cx);
    } else {
        stop_teaching(cx);
        crate::threads::spawn(|| models::drop_download(wake::model()));
    }
}

pub fn lesson(_: &App) -> Option<Lesson> {
    HEARING.with_borrow(|h| h.lesson.clone())
}

/// It learns the voice of whoever says «Oye Quill» now, instead of the one it knew once it ends.
pub fn teach(cx: &mut App) {
    models::download_after(wake::model());
    models::download_after(std::slice::from_ref(wake::voice_model()));
    HEARING.with_borrow_mut(|h| h.lesson = Some(Lesson::Model));
    crate::diag::info("assistant: learning a voice", &[]);
    super::settings::refresh(cx);
    run(cx);
}

/// What it knew goes on being good.
pub fn stop_teaching(cx: &mut App) {
    let Some((was, t)) = HEARING.with_borrow_mut(|h| h.lesson.take().map(|l| (l, h.teacher.take()))) else { return };
    t.map(Listener::close);
    // (the meetings may want it too: then it comes with the other one of theirs)
    if was == Lesson::Model && models::speaker_models().is_none() && !models::queued(&folio_meeting::models::SPEAKER_MODELS[0]) {
        crate::threads::spawn(|| models::drop_download(std::slice::from_ref(wake::voice_model())));
    }
    super::settings::refresh(cx);
}

/// It answers to anybody: what it learnt is deleted.
pub fn anybody(cx: &mut App) {
    stop_teaching(cx);
    if likes::get(cx).whose != Whose::Mine {
        return likes::change(cx, |l| l.whose = Whose::Any);
    }
    cx.spawn(async move |cx| {
        let done = cx.background_executor().spawn(async { voice::forget() }).await;
        cx.update(|cx| {
            if done {
                likes::change(cx, |l| l.whose = Whose::Any);
                crate::diag::info("assistant: the voice was forgotten", &[]);
                shut(State::Starting, cx);
            } else {
                HEARING.with_borrow_mut(|h| h.lesson = Some(Lesson::Trouble(tr!("assist-pc-mine-stays"))));
            }
            super::settings::refresh(cx);
        });
    })
    .detach();
}

/// The learning, a step further.
fn study(cx: &mut App) {
    let Some(now) = lesson(cx) else { return };
    let mut next = None;
    match now {
        Lesson::Model => {
            // (it is the asking that begins the next file)
            coming();
            let (Some(exe), Some(dir)) = (crate::engine_worker::worker_exe(), models::dir()) else {
                return tell(Lesson::Trouble(tr!("assist-pc-oye-no-engine")), cx);
            };
            if !wake::ready(&dir) || !wake::voice_ready(&dir) || HEARING.with_borrow(|h| h.listener.is_some()) {
                return super::settings::refresh(cx);
            }
            if held(true, cx).is_some_and(|s| s != State::Learning) {
                return tell(Lesson::Trouble(tr!("assist-pc-mine-busy")), cx);
            }
            let Some(source) = source(&likes::get(cx).mic) else { return };
            match Listener::start(&exe, dir, source, None, true) {
                Ok(l) => {
                    HEARING.with_borrow_mut(|h| (h.teacher, h.since) = (Some(l), Some(Instant::now())));
                    next = Some(Lesson::Opening);
                }
                Err(e) => {
                    crate::diag::warn("assistant: the worker did not start", &[("error", crate::diag::err(&e))]);
                    next = Some(Lesson::Trouble(tr!("assist-pc-mine-failed")));
                }
            }
        }
        Lesson::Opening | Lesson::Going(_) => {
            let nobody = HEARING.with_borrow(|h| h.locked || h.since.is_some_and(|s| s.elapsed() >= NOBODY));
            if nobody || !super::enabled() {
                return stop_teaching(cx);
            }
            let trouble = |why: Option<ProblemKind>| {
                Some(Lesson::Trouble(match why {
                    Some(ProblemKind::NoMic | ProblemKind::MicLost) => tr!("assist-pc-oye-no-mic"),
                    Some(ProblemKind::MicPermission) => tr!("assist-pc-oye-denied"),
                    _ => tr!("assist-pc-mine-failed"),
                }))
            };
            for e in HEARING.with_borrow_mut(|h| h.teacher.as_mut().map(Listener::poll).unwrap_or_default()) {
                match e {
                    Ear::Lesson(mut at) => {
                        let (heard, was) = match next.take().or_else(|| lesson(cx)) {
                            Some(Lesson::Going(l)) => (l.heard, l.again),
                            _ => (0, None),
                        };
                        HEARING.with_borrow_mut(|h| {
                            if at.heard != heard || at.again.is_some() {
                                h.since = Some(Instant::now());
                            }
                            if at.heard != heard {
                                h.why = None;
                            }
                            if at.again.is_some() {
                                h.why = Some(Instant::now() + Duration::from_secs(4));
                            } else if h.why.is_some_and(|w| Instant::now() < w) {
                                at.again = was;
                            }
                        });
                        next = Some(Lesson::Going(at));
                    }
                    Ear::Learnt(v) => {
                        next = Some(Lesson::Keeping);
                        keep(v, cx);
                        break;
                    }
                    Ear::Shut(why) => {
                        next = trouble(why);
                        break;
                    }
                    Ear::Old => {
                        next = Some(Lesson::Trouble(tr!("assist-pc-oye-old-engine")));
                        break;
                    }
                    Ear::Dead => {
                        next = trouble(None);
                        break;
                    }
                    Ear::Open => next = Some(Lesson::Going(LessonAt { of: wake::TIMES, ..Default::default() })),
                    Ear::Heard => {}
                }
            }
        }
        Lesson::Keeping | Lesson::Trouble(_) => {}
    }
    if let Some(n) = next {
        tell(n, cx);
    }
}

fn tell(l: Lesson, cx: &mut App) {
    let done = matches!(l, Lesson::Keeping | Lesson::Trouble(_));
    let t = HEARING.with_borrow_mut(|h| {
        h.lesson = Some(l);
        done.then(|| h.teacher.take()).flatten()
    });
    t.map(Listener::close);
    super::settings::refresh(cx);
}

fn keep(v: wake::Voice, cx: &mut App) {
    cx.spawn(async move |cx| {
        let kept = cx.background_executor().spawn(async move { voice::keep(v) }).await;
        cx.update(|cx| {
            crate::diag::info("assistant: a voice was learnt", &[("kept", kept.into())]);
            if !kept {
                return tell(Lesson::Trouble(tr!("assist-mine-not-kept")), cx);
            }
            HEARING.with_borrow_mut(|h| (h.lesson, h.turn) = (None, Turn::default()));
            likes::change(cx, |l| l.whose = Whose::Mine);
            super::settings::refresh(cx);
        });
    })
    .detach();
}

pub fn state(_: &App) -> State {
    HEARING.with_borrow(|h| h.state)
}

pub fn coming() -> Coming {
    let (mut done, mut total) = (0, 0);
    let mut stopped = None;
    for m in needed() {
        total += m.bytes;
        match models::state(m) {
            ModelState::Ready | ModelState::Verifying => done += m.bytes,
            ModelState::Downloading(a, _) => done += a,
            _ if models::queued(m) => {}
            ModelState::DiskLow(need, free) => stopped = stopped.or(Some(tr!("meet-lib-disk-low", need = need as i64, free = free as i64))),
            ModelState::Failed(_) => stopped = Some(tr!("assist-pc-oye-no-model")),
            ModelState::Missing | ModelState::Paused(..) => stopped = stopped.or(Some(tr!("assist-pc-oye-model"))),
        }
    }
    // (the one that comes says how it goes, though another has not begun)
    match stopped {
        Some(why) if !models::downloading() => Coming::Stopped(why),
        _ => Coming::On(done, total),
    }
}

/// The files that what is being done needs.
fn needed() -> impl Iterator<Item = &'static ModelSpec> {
    let voices = HEARING.with_borrow(|h| h.lesson.is_some()) || voice::known().flatten().is_some();
    wake::model().iter().chain(voices.then(wake::voice_model))
}

/// The only loop there is, while it is on.
fn run(cx: &mut App) {
    if HEARING.with_borrow_mut(|h| std::mem::replace(&mut h.running, true)) {
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            let Some(quick) = cx.update(look) else { break };
            cx.background_executor().timer(Duration::from_millis(if quick { 150 } else { 1000 })).await;
        }
    })
    .detach();
}

/// `None`: it is off. `Some(true)`: to look again soon.
fn look(cx: &mut App) -> Option<bool> {
    let l = likes::get(cx);
    if !l.oye {
        shut(State::Off, cx);
        HEARING.with_borrow_mut(|h| *h = Hearing::default());
        return None;
    }
    let mic = l.mic.clone();
    let (slept, other_mic, ask) = HEARING.with_borrow_mut(|h| {
        let wall = crate::clock::Clock::now().now_ms;
        let slept = h.wall != 0 && (wall - h.wall).abs() > ASLEEP_MS;
        h.wall = wall;
        let ask = h.asked.is_none_or(|a| a.elapsed() >= LOOK);
        if ask {
            h.asked = Some(Instant::now());
        }
        (slept, h.listener.is_some() && h.mic != mic, ask)
    });
    if ask && l.on {
        cx.spawn(async move |cx| {
            let locked = cx.background_executor().spawn(async { locked() }).await;
            HEARING.with_borrow_mut(|h| h.locked = locked);
        })
        .detach();
    }
    if slept || other_mic {
        if slept {
            crate::diag::info("assistant: the computer was asleep, listening again", &[]);
        }
        shut(State::Starting, cx);
        HEARING.with_borrow_mut(|h| h.turn = Turn::default());
    }
    if l.whose == Whose::Mine && voice::known().is_none() && !HEARING.with_borrow_mut(|h| std::mem::replace(&mut h.seeking, true)) {
        cx.spawn(async move |cx| {
            cx.background_executor().spawn(async { voice::load() }).await;
            HEARING.with_borrow_mut(|h| h.seeking = false);
        })
        .detach();
    }
    study(cx);
    if let Some(s) = held(l.on, cx) {
        shut(s, cx);
        return Some(s == State::Learning);
    }
    if HEARING.with_borrow(|h| h.listener.is_some()) {
        poll(cx);
    } else if HEARING.with_borrow(|h| h.turn.due() && !h.heard) {
        start(mic, cx);
    }
    Some(HEARING.with_borrow(|h| h.listener.is_some()))
}

/// Why nobody listens now.
fn held(on: bool, cx: &mut App) -> Option<State> {
    if !on {
        return Some(State::Off);
    }
    if crate::engine_worker::worker_exe().is_none() {
        return Some(State::NoWorker);
    }
    // (one that is no longer in the keyring: it answers to anybody, and its row says so)
    let mine = if likes::get(cx).whose == Whose::Mine { voice::known() } else { Some(None) };
    if HEARING.with_borrow(|h| h.lesson.as_ref().is_none_or(|l| matches!(l, Lesson::Trouble(_)))) {
        if mine.is_none() {
            return Some(State::Starting);
        }
        if models::dir().is_none_or(|d| !wake::ready(&d) || (mine.flatten().is_some() && !wake::voice_ready(&d))) {
            // (it is the asking that begins the next file)
            coming();
            return Some(State::Model);
        }
    }
    if crate::shell::main_window(cx).and_then(|m| m.read(cx).ok()).is_some_and(|a| a.meet.busy()) {
        return Some(State::Meeting);
    }
    if HEARING.with_borrow(|h| h.heard) {
        return None;
    }
    let dictating = crate::quill::inline_view::hub(cx).is_some_and(|h| h.read(cx).dictation.active());
    if dictating || super::occupied(cx) || HEARING.with_borrow(|h| h.locked) {
        return Some(State::Aside);
    }
    HEARING.with_borrow(|h| h.lesson.as_ref().is_some_and(|l| !matches!(l, Lesson::Trouble(_)))).then_some(State::Learning)
}

fn start(mic: String, cx: &mut App) {
    let (Some(exe), Some(dir)) = (crate::engine_worker::worker_exe(), models::dir()) else { return };
    let Some(source) = source(&mic) else { return become_(State::Listening, cx) };
    let only = if likes::get(cx).whose == Whose::Mine { voice::known().flatten() } else { None };
    match Listener::start(&exe, dir, source, only, false) {
        Ok(l) => {
            HEARING.with_borrow_mut(|h| (h.listener, h.mic) = (Some(l), mic));
            become_(State::Starting, cx);
        }
        Err(e) => {
            crate::diag::warn("assistant: the worker did not start", &[("error", crate::diag::err(&e))]);
            HEARING.with_borrow_mut(|h| h.turn.failed(false));
            become_(State::Failed, cx);
        }
    }
}

fn poll(cx: &mut App) {
    let all = HEARING.with_borrow_mut(|h| h.listener.as_mut().map(Listener::poll).unwrap_or_default());
    for e in all {
        match e {
            Ear::Open => {
                HEARING.with_borrow_mut(|h| h.open = Some(Instant::now()));
                become_(State::Listening, cx);
            }
            Ear::Heard => return woken(cx),
            Ear::Lesson(_) | Ear::Learnt(_) => {}
            Ear::Old => {
                HEARING.with_borrow_mut(|h| h.turn.failed(false));
                return shut(State::OldWorker, cx);
            }
            // (nobody took what was heard, or a test's sound ended)
            Ear::Shut(None) => {
                HEARING.with_borrow_mut(|h| h.turn.soon());
                return shut(State::Starting, cx);
            }
            Ear::Shut(Some(why)) => return again(why, cx),
            Ear::Dead => return again(ProblemKind::Unexpected, cx),
        }
    }
}

fn again(why: ProblemKind, cx: &mut App) {
    let state = match why {
        ProblemKind::NoMic | ProblemKind::MicLost => State::NoMic,
        ProblemKind::MicPermission => State::Denied,
        _ => State::Failed,
    };
    let wait = HEARING.with_borrow_mut(|h| {
        if h.open.is_some_and(|o| o.elapsed() >= WELL) {
            h.turn.fails = 0;
        }
        h.turn.failed(state != State::Failed)
    });
    crate::diag::warn("assistant: not listening for the wake phrase, to try again", &[("kind", crate::diag::text(format!("{why:?}"))), ("in_s", wait.as_secs().into())]);
    shut(state, cx);
}

/// It was said: never over a locked session, and the pill goes on with what was said after.
fn woken(cx: &mut App) {
    let Some(l) = HEARING.with_borrow_mut(|h| {
        h.heard = true;
        h.turn = Turn::default();
        h.open = None;
        h.listener.take()
    }) else {
        return;
    };
    cx.spawn(async move |cx| {
        let locked = cx.background_executor().spawn(async { locked() }).await;
        cx.update(|cx| {
            HEARING.with_borrow_mut(|h| (h.heard, h.locked) = (false, locked));
            let free = likes::get(cx).oye && !locked && held(super::enabled(), cx).is_none();
            crate::diag::info("assistant: heard its name", &[("opens", free.into())]);
            become_(State::Aside, cx);
            match free {
                true => super::open(Some(l), cx),
                false => l.close(),
            }
        });
    })
    .detach();
}

fn become_(s: State, cx: &mut App) {
    let was = HEARING.with_borrow_mut(|h| std::mem::replace(&mut h.state, s));
    if was != s {
        crate::diag::debug("assistant: wake phrase", &[("state", crate::diag::text(format!("{s:?}")))]);
    }
    if was != s || s == State::Model {
        super::settings::refresh(cx);
    }
}

/// Without the process: `s` says why.
fn shut(s: State, cx: &mut App) {
    if let Some(l) = HEARING.with_borrow_mut(|h| {
        h.open = None;
        h.listener.take()
    }) {
        l.close();
    }
    become_(s, cx);
}

/// `None`: nothing to hear yet (tests).
fn source(mic: &str) -> Option<Source> {
    if let Some(f) = crate::quill::service::debug_env("FOLIO_WAKE_WAV").map(PathBuf::from) {
        let used = f.with_extension("used.wav");
        std::fs::rename(&f, &used).ok()?;
        return Some(Source::Files { mic: Some(used), system: None, speed: 1. });
    }
    Some(Source::Devices { mic: Some(mic.to_string()), system: None })
}

fn locked() -> bool {
    match crate::quill::service::debug_env("FOLIO_ASSIST_LOCKED") {
        Some(f) => std::path::Path::new(&f).exists(),
        None => folio_hands::locked(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_fails_is_tried_each_time_later() {
        let mut t = Turn::default();
        assert!(t.due());
        let waits: Vec<u64> = (0..9).map(|_| t.failed(false).as_secs()).collect();
        assert_eq!(waits, [5, 10, 20, 40, 80, 160, 300, 300, 300]);
        assert!(!t.due());
        let mut t = Turn::default();
        assert_eq!((0..5).map(|_| t.failed(true).as_secs()).collect::<Vec<_>>(), [5, 10, 20, 30, 30]);
    }
}
