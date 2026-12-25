//! The finger, the same on every system. GPUI already turns a touch into a tap or a scroll; this adds what an
//! app made for a mouse does not have for a finger:
//!
//! - **Held still**, it lifts what is under it (a ring shows it). Let go without moving, it is the right button.
//!   Moved, it is a drag with the left button. So everything that has a menu or can be dragged works with a
//!   finger without knowing it.
//! - **[`direct`]** areas (a slider, a canvas) follow the finger from the first moment instead of scrolling.
//! - A **swipe** to a side and a **pull** down, told to whoever puts the [`layer`] in the window.
//!
//! Whoever needs to know that a press is a finger's asks [`lifted`], [`finger`] or [`active`]. What a pen draws
//! arrives as a mouse; [`pen_seen`] says that there is one, and then a finger does not draw.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use web_time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, DispatchPhase, HitboxBehavior, LongPressEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PinchEvent, PlatformInput, Point, ScrollDelta, ScrollEvent, ScrollSource,
    TouchDragEvent, TouchEvent, TouchId, TouchPhase, Window, canvas, point, px, size,
};

/// How far a finger can go and still be in its place.
const STILL: f32 = 10.;
/// How long until a finger on a [`direct`] area is held (GPUI's own for the rest).
const HOLD: Duration = Duration::from_millis(500);
/// Two taps are a double one within this time and distance.
const TWICE: (Duration, f32) = (Duration::from_millis(400), 24.);
/// A swipe: at least this far, much more to a side than up or down, and quick.
const SWIPE: f32 = 60.;
const QUICK: Duration = Duration::from_millis(600);

static ACTIVE: AtomicBool = AtomicBool::new(false);
static PEN: AtomicBool = AtomicBool::new(false);
static OURS: AtomicBool = AtomicBool::new(false);
static LIFTED: AtomicBool = AtomicBool::new(false);
static DIRECT: AtomicBool = AtomicBool::new(false);
static CANCELLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static NOW: RefCell<Now> = RefCell::default();
}

/// The last thing used was a finger: what only shows under a pointer has to show always.
pub fn active() -> bool {
    ACTIVE.load(Relaxed)
}

/// The press being handled is of a finger that was held and then moved.
pub fn lifted() -> bool {
    LIFTED.load(Relaxed)
}

/// The press being handled is of a finger, held or in a [`direct`] area.
pub fn finger() -> bool {
    DIRECT.load(Relaxed) || lifted()
}

/// The release being handled is not one: the system took the finger away, and what it was doing is undone.
pub fn cancelled() -> bool {
    CANCELLED.load(Relaxed)
}

/// There is a pen: fingers move the drawing and the pen draws.
pub fn pen_seen() -> bool {
    PEN.load(Relaxed)
}

pub fn saw_pen() {
    PEN.store(true, Relaxed);
}

/// What the keyboard on the screen covers at the bottom of the window. A browser does not say it as the others do: it
/// says how much of the page is seen (and its own bars, that come and go, are not a keyboard).
pub fn keyboard_height(window: &Window) -> Pixels {
    let told = window.insets().ime.bottom;
    if told > px(0.) || !cfg!(target_arch = "wasm32") {
        return told;
    }
    let seen = window.fully_visible_bounds();
    let under = window.viewport_size().height - seen.bottom();
    if under > px(100.) { under } else { px(0.) }
}

/// The strip at the bottom where the system has its own gesture (nothing while the keyboard is over it).
pub fn home_bar(window: &Window) -> Pixels {
    if keyboard_height(window) > px(0.) { px(0.) } else { window.insets().safe_area.bottom }
}

/// What the system covers: the notch, the bar at the bottom, the keyboard.
pub fn covered(window: &Window) -> gpui::Edges<Pixels> {
    let mut all = window.insets().effective();
    all.bottom = all.bottom.max(keyboard_height(window));
    all
}

/// For what is hidden until the pointer is over it: always there for a finger.
pub fn hidden<E: Styled>(e: E) -> E {
    if active() { e } else { e.invisible() }
}

/// Something wider than its place, that slides sideways. GPUI also slides it when what moves is up or down; under a
/// finger that is the page going down, and the two moved at once.
pub fn sideways<E: gpui::StatefulInteractiveElement>(e: E) -> E {
    let e = e.overflow_x_scroll();
    if active() { e.restrict_scroll_to_axis() } else { e }
}

/// The same for what is transparent until then.
pub fn faint() -> f32 {
    if active() { 1. } else { 0. }
}

/// What a finger did that is not of a mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    /// It started at `at` and went `dx` to a side.
    Swipe { at: Point<Pixels>, dx: f32 },
    /// It started at `at` and is `dy` below (0 or less: it went back up).
    Pull { at: Point<Pixels>, dy: f32 },
    /// It let go after pulling `dy`.
    Pulled { at: Point<Pixels>, dy: f32 },
    /// It lifted something: the moment to vibrate.
    Lifted,
}

/// What is sent as if it were a mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Out {
    Down(Point<Pixels>, usize),
    Move(Point<Pixels>),
    Up(Point<Pixels>),
    /// The up of a finger the system took away.
    Drop(Point<Pixels>),
    Right(Point<Pixels>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Press {
    start: Point<Pixels>,
    at: Point<Pixels>,
    since: Instant,
    moved: bool,
}

impl Press {
    fn new(at: Point<Pixels>, since: Instant) -> Self {
        Self { start: at, at, since, moved: false }
    }

    fn goes(&mut self, to: Point<Pixels>) -> bool {
        self.at = to;
        let first = !self.moved && (to - self.start).magnitude() > f64::from(STILL);
        self.moved |= first;
        first
    }
}

#[derive(Default)]
struct Now {
    held: Option<Press>,
    direct: Option<Press>,
    tap: Option<(Point<Pixels>, Instant, usize)>,
    /// A scroll of a finger: where and when it started, and how far it has gone.
    pan: Option<(Point<Pixels>, Instant, Point<Pixels>)>,
}

impl Now {
    fn held(&mut self, phase: TouchPhase, start: Point<Pixels>, at: Point<Pixels>, now: Instant) -> Vec<Out> {
        match phase {
            TouchPhase::Started => {
                self.held = Some(Press::new(start, now));
                Vec::new()
            }
            TouchPhase::Moved => match self.held.as_mut().map(|p| (p.goes(at), *p)) {
                Some((true, p)) => vec![Out::Down(p.start, 1), Out::Move(at)],
                Some((false, p)) if p.moved => vec![Out::Move(at)],
                _ => Vec::new(),
            },
            TouchPhase::Ended => match self.held.take() {
                Some(p) if p.moved => vec![Out::Move(at), Out::Up(at)],
                Some(p) => vec![Out::Right(p.start)],
                None => Vec::new(),
            },
            // Back to where it was, so that nothing is left somewhere by chance.
            TouchPhase::Cancelled => match self.held.take() {
                Some(p) if p.moved => vec![Out::Move(p.start), Out::Drop(p.start)],
                _ => Vec::new(),
            },
        }
    }

    fn direct(&mut self, phase: TouchPhase, start: Point<Pixels>, at: Point<Pixels>, now: Instant) -> Vec<Out> {
        match phase {
            TouchPhase::Started => {
                let count = match self.tap {
                    Some((p, t, n)) if now.duration_since(t) <= TWICE.0 && (start - p).magnitude() <= f64::from(TWICE.1) => n + 1,
                    _ => 1,
                };
                self.tap = Some((start, now, count));
                self.direct = Some(Press::new(start, now));
                vec![Out::Move(start), Out::Down(start, count)]
            }
            TouchPhase::Moved => match self.direct.as_mut() {
                Some(p) => {
                    p.goes(at);
                    if p.moved {
                        self.tap = None;
                        vec![Out::Move(at)]
                    } else {
                        Vec::new()
                    }
                }
                None => Vec::new(),
            },
            TouchPhase::Ended => match self.direct.take() {
                Some(p) if p.moved => vec![Out::Move(at), Out::Up(at)],
                Some(p) if now.duration_since(p.since) >= HOLD => {
                    self.tap = None;
                    vec![Out::Drop(p.start), Out::Right(p.start)]
                }
                Some(p) => vec![Out::Up(p.start)],
                None => Vec::new(),
            },
            TouchPhase::Cancelled => {
                self.tap = None;
                self.direct.take().map(|p| Out::Drop(p.start)).into_iter().collect()
            }
        }
    }

    fn pan(&mut self, phase: TouchPhase, at: Point<Pixels>, by: Point<Pixels>, now: Instant) -> Option<Gesture> {
        if phase == TouchPhase::Started {
            self.pan = Some((at, now, Point::default()));
        }
        let (start, since, total) = self.pan.as_mut()?;
        *total += by;
        let (at, since, dx, dy) = (*start, *since, f32::from(total.x), f32::from(total.y));
        match phase {
            TouchPhase::Started | TouchPhase::Moved => (dx.abs() < dy.abs()).then_some(Gesture::Pull { at, dy }),
            TouchPhase::Ended => {
                self.pan = None;
                if dx.abs() > SWIPE && dx.abs() > 2. * dy.abs() {
                    (now.duration_since(since) < QUICK).then_some(Gesture::Swipe { at, dx })
                } else {
                    Some(Gesture::Pulled { at, dy })
                }
            }
            TouchPhase::Cancelled => {
                self.pan = None;
                Some(Gesture::Pulled { at, dy: 0. })
            }
        }
    }
}

/// Send `out` to the window as a mouse would, after what is being handled.
fn send(out: Vec<Out>, held: bool, window: &mut Window, cx: &mut App) {
    if out.is_empty() {
        return;
    }
    window.defer(cx, move |window, cx| {
        let mark = if held { &LIFTED } else { &DIRECT };
        let modifiers = Modifiers::default();
        let up = |button, position, click_count| PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count });
        let down = |button, position, click_count| PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count, first_mouse: false });
        for o in out {
            let events = match o {
                Out::Down(p, n) => vec![down(MouseButton::Left, p, n)],
                Out::Move(p) => {
                    let pressed = held || NOW.with_borrow(|n| n.direct.is_some());
                    vec![PlatformInput::MouseMove(MouseMoveEvent { position: p, pressed_button: pressed.then_some(MouseButton::Left), modifiers })]
                }
                Out::Up(p) | Out::Drop(p) => vec![up(MouseButton::Left, p, 1)],
                Out::Right(p) => vec![down(MouseButton::Right, p, 1), up(MouseButton::Right, p, 1)],
            };
            mark.store(true, Relaxed);
            CANCELLED.store(matches!(o, Out::Drop(_)), Relaxed);
            OURS.store(true, Relaxed);
            for e in events {
                window.dispatch_event(e, cx);
            }
            OURS.store(false, Relaxed);
            CANCELLED.store(false, Relaxed);
            mark.store(false, Relaxed);
        }
    });
}

/// Two fingers around `at`: `by` farther apart than before (0.1 is a tenth), and moved `go`.
pub fn pinch(at: Point<Pixels>, by: f32, go: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let modifiers = Modifiers::default();
    if by != 0. {
        window.dispatch_event(PlatformInput::Pinch(PinchEvent { position: at, delta: by, modifiers, phase: TouchPhase::Moved }), cx);
    }
    if go != Point::default() {
        let delta = ScrollDelta::Pixels(go);
        window.dispatch_event(PlatformInput::Scroll(ScrollEvent { position: at, delta, modifiers, touch_phase: TouchPhase::Moved, source: ScrollSource::Touch }), cx);
    }
}

/// What the finger did has been used: stop the scroll that GPUI keeps going when it leaves, which would take the next
/// touch as the one that stops it.
pub fn still(window: &mut Window, cx: &mut App) {
    window.defer(cx, |window, cx| {
        for phase in [TouchPhase::Started, TouchPhase::Cancelled] {
            Hand::Touch(u64::MAX, phase, Point::default()).send(window, cx);
        }
    });
}

/// The fingers on a window, for the systems whose fingers GPUI does not know (`crates/app/src/fingers.rs`): one is
/// a touch, and two are a pinch. (In a browser GPUI knows the first and the page puts together the two.)
#[derive(Default)]
pub struct Hands {
    on: Vec<(u64, Point<Pixels>)>,
    /// How two were: the point between them and how far apart. While it is there, none is a touch.
    two: Option<(Point<Pixels>, f32)>,
}

/// What [`Hands`] made of a finger.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hand {
    Touch(u64, TouchPhase, Point<Pixels>),
    Pinch { at: Point<Pixels>, by: f32, go: Point<Pixels> },
}

impl Hands {
    pub fn finger(&mut self, id: u64, phase: TouchPhase, at: Point<Pixels>) -> Option<Hand> {
        match phase {
            TouchPhase::Started => {
                self.on.retain(|(i, _)| *i != id);
                self.on.push((id, at));
                match self.on[..] {
                    [_] => Some(Hand::Touch(id, phase, at)),
                    [(first, was), _] if self.two.is_none() => {
                        self.two = self.between();
                        Some(Hand::Touch(first, TouchPhase::Cancelled, was))
                    }
                    _ => None,
                }
            }
            TouchPhase::Moved => {
                let f = self.on.iter_mut().find(|(i, _)| *i == id)?;
                f.1 = at;
                let Some((was, far)) = self.two else { return Some(Hand::Touch(id, phase, at)) };
                let (is, now) = self.between()?;
                self.two = Some((is, now));
                Some(Hand::Pinch { at: is, by: now / far - 1., go: is - was })
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                let i = self.on.iter().position(|(i, _)| *i == id)?;
                // One taken away (another window has it) does not say where it was.
                let was = self.on.remove(i).1;
                let at = if phase == TouchPhase::Cancelled { was } else { at };
                let two = self.two.is_some();
                if self.on.is_empty() {
                    self.two = None;
                }
                (!two).then_some(Hand::Touch(id, phase, at))
            }
        }
    }

    fn between(&self) -> Option<(Point<Pixels>, f32)> {
        let [(_, a), (_, b)] = self.on[..] else { return None };
        Some((point((a.x + b.x) / 2., (a.y + b.y) / 2.), ((a - b).magnitude() as f32).max(1.)))
    }
}

impl Hand {
    pub fn send(self, window: &mut Window, cx: &mut App) {
        match self {
            Hand::Pinch { at, by, go } => pinch(at, by, go, window, cx),
            Hand::Touch(id, phase, position) => {
                window.dispatch_event(PlatformInput::Touch(TouchEvent { id: TouchId(id), phase, position, predicted_position: None, force: None }), cx);
            }
        }
    }
}

/// Goes last in the root of a window: it is what makes fingers work in it.
pub fn layer(on: impl Fn(Gesture, &mut Window, &mut App) + 'static) -> AnyElement {
    let on = std::rc::Rc::new(on);
    canvas(
        |_, _, _| (),
        move |_, _, window, cx| {
            ring(window, cx);
            let tell = on.clone();
            window.on_mouse_event(move |ev: &LongPressEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                cx.stop_propagation();
                let started = ev.phase == TouchPhase::Started;
                let out = NOW.with_borrow_mut(|n| n.held(ev.phase, ev.start_position, ev.position, Instant::now()));
                if started {
                    window.prevent_default();
                    tell(Gesture::Lifted, window, cx);
                }
                window.refresh();
                send(out, true, window, cx);
            });
            window.on_mouse_event(move |ev: &TouchDragEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                if ev.phase == TouchPhase::Started {
                    if !ACTIVE.swap(true, Relaxed) {
                        window.refresh();
                    }
                    return;
                }
                cx.stop_propagation();
                let out = NOW.with_borrow_mut(|n| n.direct(ev.phase, ev.start_position, ev.position, Instant::now()));
                send(out, false, window, cx);
            });
            window.on_mouse_event(|_: &MouseMoveEvent, phase, window, _| {
                if phase == DispatchPhase::Capture && !OURS.load(Relaxed) && ACTIVE.swap(false, Relaxed) {
                    window.refresh();
                }
            });
            let tell = on.clone();
            window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && ev.source == ScrollSource::Touch {
                    let by = ev.delta.pixel_delta(px(20.));
                    if let Some(g) = NOW.with_borrow_mut(|n| n.pan(ev.touch_phase, ev.position, by, Instant::now())) {
                        let tell = tell.clone();
                        window.defer(cx, move |window, cx| tell(g, window, cx));
                    }
                }
            });
        },
    )
    .absolute()
    .size_0()
    .into_any_element()
}

/// The ring around a finger that is holding something.
fn ring(window: &mut Window, cx: &mut App) {
    const POP: f32 = 0.16;
    let Some(p) = NOW.with_borrow(|n| n.held) else { return };
    let t = crate::tokens(cx);
    let (color, still) = (t.accent, t.reduce_motion);
    let v = if still { 1. } else { (p.since.elapsed().as_secs_f32() / POP).min(1.) };
    if v < 1. {
        window.request_animation_frame();
    }
    let r = px(18. + 14. * v);
    let bounds = gpui::Bounds::new(p.at - point(r, r), size(r * 2., r * 2.));
    window.paint_quad(gpui::quad(bounds, r, color.opacity(0.12 * v), px(2.), color.opacity(0.7 * v), gpui::BorderStyle::Solid));
}

/// Over an area that a finger moves by itself, from the first moment: a slider, a canvas. It goes inside it, last;
/// it fills it and lets everything else through. A finger held still in it is still the right button.
pub fn direct() -> AnyElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        |_, hitbox, window, _| {
            window.on_mouse_event(move |ev: &TouchDragEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && ev.phase == TouchPhase::Started && hitbox.is_hovered(window) {
                    window.prevent_default();
                    cx.stop_propagation();
                    let out = NOW.with_borrow_mut(|n| n.direct(ev.phase, ev.start_position, ev.position, Instant::now()));
                    send(out, false, window, cx);
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    #[test]
    fn held_still_is_the_right_button() {
        let (mut n, t) = (Now::default(), Instant::now());
        let p = at(50., 50.);
        assert!(n.held(TouchPhase::Started, p, p, t).is_empty());
        assert!(n.held(TouchPhase::Moved, p, at(54., 53.), t).is_empty());
        assert_eq!(n.held(TouchPhase::Ended, p, at(54., 53.), t), [Out::Right(p)]);
        assert!(n.held(TouchPhase::Ended, p, p, t).is_empty());
    }

    #[test]
    fn held_and_moved_is_a_drag_from_where_it_started() {
        let (mut n, t) = (Now::default(), Instant::now());
        let p = at(50., 50.);
        n.held(TouchPhase::Started, p, p, t);
        assert_eq!(n.held(TouchPhase::Moved, p, at(50., 70.), t), [Out::Down(p, 1), Out::Move(at(50., 70.))]);
        // Back near the start it is still a drag.
        assert_eq!(n.held(TouchPhase::Moved, p, at(50., 52.), t), [Out::Move(at(50., 52.))]);
        assert_eq!(n.held(TouchPhase::Ended, p, at(50., 90.), t), [Out::Move(at(50., 90.)), Out::Up(at(50., 90.))]);
    }

    #[test]
    fn a_finger_the_system_takes_away_undoes_the_drag() {
        let (mut n, t) = (Now::default(), Instant::now());
        let p = at(50., 50.);
        n.held(TouchPhase::Started, p, p, t);
        n.held(TouchPhase::Moved, p, at(50., 90.), t);
        assert_eq!(n.held(TouchPhase::Cancelled, p, at(50., 90.), t), [Out::Move(p), Out::Drop(p)]);
        n.held(TouchPhase::Started, p, p, t);
        assert!(n.held(TouchPhase::Cancelled, p, p, t).is_empty());
    }

    #[test]
    fn a_direct_area_follows_the_finger_and_counts_taps() {
        let (mut n, t) = (Now::default(), Instant::now());
        let p = at(5., 5.);
        assert_eq!(n.direct(TouchPhase::Started, p, p, t), [Out::Move(p), Out::Down(p, 1)]);
        assert_eq!(n.direct(TouchPhase::Ended, p, p, t), [Out::Up(p)]);
        let soon = t + Duration::from_millis(200);
        assert_eq!(n.direct(TouchPhase::Started, p, p, soon), [Out::Move(p), Out::Down(p, 2)]);
        assert_eq!(n.direct(TouchPhase::Moved, p, at(40., 5.), soon), [Out::Move(at(40., 5.))]);
        assert_eq!(n.direct(TouchPhase::Ended, p, at(40., 5.), soon).len(), 2);
        // After a drag it is a first tap again.
        assert_eq!(n.direct(TouchPhase::Started, p, p, soon), [Out::Move(p), Out::Down(p, 1)]);
        // Held: what it pressed is let go of, and the menu opens.
        assert_eq!(n.direct(TouchPhase::Ended, p, p, soon + HOLD), [Out::Drop(p), Out::Right(p)]);
    }

    #[test]
    fn two_fingers_are_a_pinch_until_both_leave() {
        let mut h = Hands::default();
        use TouchPhase::*;
        assert_eq!(h.finger(1, Started, at(100., 100.)), Some(Hand::Touch(1, Started, at(100., 100.))));
        assert_eq!(h.finger(1, Moved, at(100., 104.)), Some(Hand::Touch(1, Moved, at(100., 104.))));
        assert_eq!(h.finger(2, Started, at(200., 104.)), Some(Hand::Touch(1, Cancelled, at(100., 104.))));
        assert_eq!(h.finger(2, Moved, at(250., 104.)), Some(Hand::Pinch { at: at(175., 104.), by: 0.5, go: at(25., 0.) }));
        assert_eq!(h.finger(3, Started, at(0., 0.)), None);
        assert_eq!(h.finger(3, Ended, at(0., 0.)), None);
        assert_eq!(h.finger(1, Ended, at(100., 104.)), None);
        assert_eq!(h.finger(2, Ended, at(250., 104.)), None);
        assert_eq!(h.finger(4, Started, at(9., 9.)), Some(Hand::Touch(4, Started, at(9., 9.))));
        // A finger never seen (it was already down when the window opened).
        assert_eq!(h.finger(8, Moved, at(9., 9.)), None);
    }

    #[test]
    fn a_swipe_is_quick_and_to_a_side() {
        let (mut n, t) = (Now::default(), Instant::now());
        let p = at(200., 300.);
        let zero = Point::default();
        n.pan(TouchPhase::Started, p, at(-20., 0.), t);
        n.pan(TouchPhase::Moved, p, at(-60., 0.), t);
        assert_eq!(n.pan(TouchPhase::Ended, p, zero, t + Duration::from_millis(200)), Some(Gesture::Swipe { at: p, dx: -80. }));
        // What is left of its speed is not another one.
        assert_eq!(n.pan(TouchPhase::Moved, p, at(-300., 0.), t), None);
        assert_eq!(n.pan(TouchPhase::Ended, p, zero, t), None);
        n.pan(TouchPhase::Started, p, at(-80., 0.), t);
        assert_eq!(n.pan(TouchPhase::Ended, p, zero, t + Duration::from_secs(2)), None);
    }

    #[test]
    fn a_pull_is_told_as_it_goes() {
        let (mut n, t) = (Now::default(), Instant::now());
        let p = at(200., 60.);
        assert_eq!(n.pan(TouchPhase::Started, p, at(0., 10.), t), Some(Gesture::Pull { at: p, dy: 10. }));
        assert_eq!(n.pan(TouchPhase::Moved, p, at(0., 90.), t), Some(Gesture::Pull { at: p, dy: 100. }));
        assert_eq!(n.pan(TouchPhase::Ended, p, at(0., 0.), t), Some(Gesture::Pulled { at: p, dy: 100. }));
        n.pan(TouchPhase::Started, p, at(0., 100.), t);
        assert_eq!(n.pan(TouchPhase::Cancelled, p, at(0., 0.), t), Some(Gesture::Pulled { at: p, dy: 0. }));
    }
}
