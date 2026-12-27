//! The head of Home: a landscape that follows the hour and moves a little, or a picture of the user's,
//! under the words of `home_hero.rs`; and the popover that changes it («Personalizar»).
//!
//! Cost: nothing here uses GPUI's frame clock. A timer asks for the next frame, and only the frame drawn
//! asks for the timer after it: when Home is not shown, is scrolled out of sight or the window is in the
//! background or minimised, the chain ends by itself. With «Movimiento» off or «Reducir movimiento» on it
//! never starts, and the sky takes the hour of whenever Home is next drawn.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use web_time::{Duration, Instant};

use folio_ui::hero::{Ambient, Landscape, Look, Picture, Scene, Tint};
use folio_ui::motion::{Edge, Presence, fade_in, replay_id, slide_in, tween_bool};
use folio_ui::overlays::floating_presence;
use folio_ui::prelude::*;
use gpui::{
    AnyElement, Bounds, Context, CursorStyle, EventEmitter, FocusHandle, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, RenderImage, SharedString, Styled, Subscription, Task, Window, canvas,
    div, point, prelude::*, px,
};
use serde_json::{Value, json};

use crate::app::FolioApp;
use crate::clock::Clock;
use crate::home_hero::{DayCounts, HomeWords, Target, hour_of, tabbable};
use crate::home_image;
use crate::prefs::PrefsGlobal;
use crate::screens::MainView;

/// Time between frames of the ambient motion, and while the scene follows the pointer.
const FRAME: Duration = Duration::from_millis(50);
const FRAME_FOLLOWING: Duration = Duration::from_millis(33);
/// Framing is stored in thousandths.
const WHOLE: u16 = 1000;

/// The head of Home as the user wants it (`homeHeader` in the settings file).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeHeaderPrefs {
    pub scene: Scene,
    pub tint: Tint,
    pub motion: bool,
    /// Our copy of the user's picture (a name inside `<data>/home/`), shown instead of the landscape.
    pub image: Option<String>,
    /// Which part of a tall picture is seen: 0 its top, 1000 its bottom.
    pub framing: u16,
}

impl Default for HomeHeaderPrefs {
    fn default() -> Self {
        Self { scene: Scene::default(), tint: Tint::default(), motion: true, image: None, framing: WHOLE / 2 }
    }
}

impl HomeHeaderPrefs {
    pub fn to_json(&self) -> Value {
        json!({"scene": self.scene.key(), "tint": self.tint.key(), "motion": self.motion, "image": self.image, "framing": self.framing})
    }

    /// Lenient: what is unknown or missing keeps its default.
    pub fn from_json(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(Value::as_str);
        let d = Self::default();
        Self {
            scene: s("scene").and_then(Scene::from_key).unwrap_or(d.scene),
            tint: s("tint").and_then(Tint::from_key).unwrap_or(d.tint),
            motion: v.get("motion").and_then(Value::as_bool).unwrap_or(d.motion),
            image: s("image").filter(|n| home_image::is_ours(n)).map(str::to_string),
            framing: v.get("framing").and_then(Value::as_u64).map_or(d.framing, |n| n.min(u64::from(WHOLE)) as u16),
        }
    }

    /// The one in force.
    pub fn current(cx: &gpui::App) -> Self {
        cx.try_global::<PrefsGlobal>().map(|g| g.0.home.clone()).unwrap_or_default()
    }

    /// The landscape of the small covers: the same scene and colours, at noon unless they follow the hour.
    pub fn cover_look(&self, clock: &Clock) -> Look {
        Look { scene: self.scene, tint: self.tint, hour: if self.tint == Tint::Hour { hour_of(clock) } else { 12. } }
    }
}

pub enum HeaderEvent {
    /// «Personalizar Inicio».
    Arrange,
    /// A figure of the sentence was clicked.
    Link(Target),
    /// The preferences changed: keep them.
    Save(HomeHeaderPrefs),
    /// Something to tell the user.
    Failed(&'static str),
}

/// What the painting tells the view.
#[derive(Default)]
struct Painted {
    bounds: Cell<Option<Bounds<Pixels>>>,
    in_sight: Cell<bool>,
}

/// Moving the picture up and down until «Listo».
struct Framing {
    at: u16,
    /// Where the press began and the framing then.
    drag: Option<(Pixels, u16)>,
}

pub struct HomeHeader {
    /// The clock of the words (Home's, so that the greeting and the day's list agree).
    clock: Clock,
    counts: Option<DayCounts>,
    epoch: usize,
    ambient: Ambient,
    stepped: Instant,
    ticking: bool,
    painted: Rc<Painted>,
    hovered: bool,
    pop: Presence,
    pop_at: Point<Pixels>,
    /// The popover was open when the pencil was pressed (the press itself closes it).
    pressed_open: bool,
    open_next: bool,
    framing: Option<Framing>,
    focus: FocusHandle,
    image: Option<(String, Arc<RenderImage>)>,
    loading: Option<(String, Task<()>)>,
    stale: Vec<Arc<RenderImage>>,
    copying: Option<Task<()>>,
    active_sub: Option<Subscription>,
}

impl EventEmitter<HeaderEvent> for HomeHeader {}

/// `FOLIO_TEST_HOME_HOUR=<hour>[,<hours per second>]` (debug builds): the sky at another hour.
fn forced_hour(since: f32) -> Option<f32> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let v = std::env::var("FOLIO_TEST_HOME_HOUR").ok()?;
    let (h, speed) = v.split_once(',').unwrap_or((&v, "0"));
    Some((h.parse::<f32>().ok()? + speed.parse::<f32>().ok()? * since).rem_euclid(24.))
}

/// One step of the pointer's share of the motion towards `target`: it gets there in about a second.
fn ease_towards(from: (f32, f32), target: (f32, f32), dt: f32) -> (f32, f32) {
    let k = 1. - (-dt * 6.).exp();
    let step = |a: f32, b: f32| if (b - a).abs() < 0.004 { b } else { a + (b - a) * k };
    (step(from.0, target.0), step(from.1, target.1))
}

/// Where `m` is inside `b`, from its centre: -1..=1 both ways; the centre when it is outside.
fn pointer_in(b: Option<Bounds<Pixels>>, m: Point<Pixels>) -> (f32, f32) {
    match b.filter(|b| b.contains(&m)) {
        Some(b) => {
            let c = b.center();
            (f32::from(m.x - c.x) / f32::from(b.size.width / 2.), f32::from(m.y - c.y) / f32::from(b.size.height / 2.))
        }
        None => (0., 0.),
    }
}

/// The framing after dragging a picture `dy` down, when `spare` px of its height are out of sight.
fn dragged(from: u16, dy: Pixels, spare: Pixels) -> u16 {
    if spare < px(1.) {
        return from;
    }
    (f32::from(from) - dy / spare * f32::from(WHOLE)).round().clamp(0., f32::from(WHOLE)) as u16
}

impl HomeHeader {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            clock: Clock::now(),
            counts: None,
            epoch: 0,
            ambient: Ambient::default(),
            stepped: Instant::now(),
            ticking: false,
            painted: Rc::default(),
            hovered: false,
            pop: Presence::new(false),
            pop_at: Point::default(),
            pressed_open: false,
            open_next: false,
            framing: None,
            focus: cx.focus_handle(),
            image: None,
            loading: None,
            stale: Vec::new(),
            copying: None,
            active_sub: None,
        }
    }

    /// What Home knows, given while it is being drawn (nothing to notify).
    pub fn set(&mut self, clock: Clock, counts: Option<DayCounts>, epoch: usize) {
        self.clock = clock;
        self.counts = counts;
        if epoch != self.epoch {
            // Home was left and shown again.
            self.epoch = epoch;
            self.pop = Presence::new(false);
            self.framing = None;
            self.hovered = false;
        }
    }

    /// Open «Personalizar» once the header is on screen (asked from Ajustes, which is still leaving).
    pub fn customise(&mut self, cx: &mut Context<Self>) {
        let wait = tokens(cx).motion_base + Duration::from_millis(80);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| {
                this.open_next = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn open_pop(&mut self, cx: &mut Context<Self>) {
        let Some(b) = self.painted.bounds.get() else { return };
        let t = tokens(cx);
        // Under the header, so that all of it is seen changing.
        self.pop_at = point(b.right() - pop_width(t), b.bottom() + t.space_1_5);
        self.framing = None;
        let hold = t.motion_base;
        self.pop.set(true, hold, cx);
    }

    fn close_pop(&mut self, cx: &mut Context<Self>) {
        if self.pop.is_open() {
            let hold = tokens(cx).motion_base;
            self.pop.set(false, hold, cx);
        }
    }

    fn change(&mut self, f: impl FnOnce(&mut HomeHeaderPrefs), cx: &mut Context<Self>) {
        let mut s = cx.try_global::<PrefsGlobal>().map(|g| g.0.clone()).unwrap_or_default();
        let before = s.home.clone();
        f(&mut s.home);
        if s.home == before {
            return;
        }
        let home = s.home.clone();
        cx.set_global(PrefsGlobal(s));
        cx.emit(HeaderEvent::Save(home));
        cx.notify();
    }

    // -- motion ---------------------------------------------------------------------------------

    /// Whether another frame is wanted.
    fn wants_frame(&self, picture: bool, window: &Window) -> bool {
        // A picture only follows the pointer: once there, it rests.
        window.is_window_active() && (!picture || (self.framing.is_none() && self.target(window) != self.ambient.pointer))
    }

    fn target(&self, window: &Window) -> (f32, f32) {
        pointer_in(self.painted.bounds.get(), window.mouse_position())
    }

    fn schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ticking = true;
        let wait = if self.target(window) == self.ambient.pointer { FRAME } else { FRAME_FOLLOWING };
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update_in(cx, |this, window, cx| {
                this.ticking = false;
                if window.is_window_active() && this.painted.in_sight.get() {
                    let dt = this.stepped.elapsed().as_secs_f32().min(0.1);
                    this.stepped = Instant::now();
                    this.ambient.time += dt;
                    this.ambient.pointer = ease_towards(this.ambient.pointer, this.target(window), dt);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    // -- the picture ----------------------------------------------------------------------------

    /// Have the picture of the settings decoded; the header goes back to the landscape if it cannot be.
    fn follow_image(&mut self, name: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if self.image.as_ref().map(|i| i.0.as_str()) != name
            && let Some((_, old)) = self.image.take()
        {
            self.stale.push(old);
        }
        let Some(name) = name else {
            self.loading = None;
            return;
        };
        if self.image.is_some() || self.loading.as_ref().is_some_and(|l| l.0 == name) {
            return;
        }
        let Some(dir) = crate::meeting_prefs::dir(cx) else { return };
        let width = (f32::from(tokens(cx).content_max_width) * 1.42 * window.scale_factor()).ceil() as u32;
        let (file, key) = (name.to_string(), name.to_string());
        let read = cx.background_spawn(async move { home_image::load(&dir, &file, width).map(|i| (file, i)) });
        let task = cx.spawn(async move |this, cx| {
            let res = read.await;
            this.update(cx, |this, cx| {
                match res {
                    Ok((name, img)) => this.image = Some((name, Arc::new(img))),
                    Err(e) => {
                        crate::diag::warn("home: could not show the header picture", &[("error", crate::diag::err(&e))]);
                        this.framing = None;
                        this.change(|h| h.image = None, cx);
                        cx.emit(HeaderEvent::Failed(folio_i18n::tr_static!("shell-home-image-open-failed")));
                    }
                }
                cx.notify();
            })
            .ok();
        });
        self.loading = Some((key, task));
    }

    fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.copying.is_some() {
            return;
        }
        if let Some(p) = crate::first_run::test_pick("FOLIO_TEST_PICK_HOME_IMAGE") {
            self.copy_in(p, cx);
            return;
        }
        let rx = crate::picker::paths(cx, gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(folio_i18n::tr!("shell-home-image-use").into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(path) = rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()) {
                this.update(cx, |this, cx| this.copy_in(path, cx)).ok();
            }
        })
        .detach();
    }

    fn copy_in(&mut self, from: PathBuf, cx: &mut Context<Self>) {
        let Some(dir) = crate::meeting_prefs::dir(cx) else {
            cx.emit(HeaderEvent::Failed(folio_i18n::tr_static!("shell-home-image-no-folder")));
            return;
        };
        let now = HomeHeaderPrefs::current(cx).image;
        let copy = cx.background_spawn(async move {
            home_image::clean(&dir, now.as_deref());
            home_image::copy_in(&dir, &from)
        });
        self.copying = Some(cx.spawn(async move |this, cx| {
            let res = copy.await;
            this.update(cx, |this, cx| {
                this.copying = None;
                match res {
                    Ok(name) => this.change(
                        |h| {
                            h.image = Some(name);
                            h.framing = WHOLE / 2;
                        },
                        cx,
                    ),
                    Err(e) => {
                        crate::diag::warn("home: could not take a header picture", &[("error", crate::diag::err(&e))]);
                        cx.emit(HeaderEvent::Failed(folio_i18n::tr_static!("shell-home-image-cannot-open")));
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Height of the picture that is out of sight.
    fn spare(&self) -> Pixels {
        match (&self.image, self.painted.bounds.get()) {
            (Some((_, img)), Some(b)) => Picture::spare(img, b.size.width, b.size.height),
            _ => px(0.),
        }
    }

    fn begin_framing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_pop(cx);
        self.framing = Some(Framing { at: HomeHeaderPrefs::current(cx).framing, drag: None });
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn end_framing(&mut self, keep: bool, cx: &mut Context<Self>) {
        if let Some(f) = self.framing.take()
            && keep
        {
            self.change(|h| h.framing = f.at, cx);
        }
        cx.notify();
    }

    fn framing_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(f) = &mut self.framing else { return };
        match ev.keystroke.key.as_str() {
            "up" => f.at = f.at.saturating_sub(WHOLE / 40),
            "down" => f.at = (f.at + WHOLE / 40).min(WHOLE),
            "enter" => self.end_framing(true, cx),
            "escape" => self.end_framing(false, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn drag_to(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let spare = self.spare();
        if let Some(Framing { at, drag: Some((from, was)) }) = &mut self.framing {
            *at = dragged(*was, y - *from, spare);
            cx.notify();
        }
    }

    // -- drawing --------------------------------------------------------------------------------

    /// Nothing to see: it measures the header and, while the picture is dragged, follows the mouse
    /// wherever it goes.
    fn probe(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (painted, view) = (self.painted.clone(), cx.entity());
        let (open, dragging) = (self.open_next, self.framing.as_ref().is_some_and(|f| f.drag.is_some()));
        canvas(
            |_, _, _| {},
            move |b, _, window, cx| {
                painted.bounds.set(Some(b));
                let seen = b.intersect(&window.content_mask().bounds);
                painted.in_sight.set(seen.size.width > px(0.) && seen.size.height > px(0.));
                if open {
                    let view = view.clone();
                    cx.defer(move |cx| {
                        view.update(cx, |v, cx| {
                            if std::mem::take(&mut v.open_next) {
                                v.open_pop(cx);
                            }
                        })
                    });
                }
                if dragging {
                    let (moved, up) = (view.clone(), view);
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                        if phase.capture() {
                            moved.update(cx, |v, cx| v.drag_to(ev.position.y, cx));
                        }
                    });
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase.capture() {
                            up.update(cx, |v, cx| {
                                if let Some(f) = &mut v.framing {
                                    f.drag = None;
                                }
                                cx.notify();
                            });
                        }
                    });
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    fn framing_layer(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.framing.as_ref()?;
        let bar = div()
            .absolute()
            .bottom(t.space_3)
            .right(t.space_3)
            .flex()
            .items_center()
            .gap(t.space_2)
            .p(t.space_1_5)
            .pl(t.space_3)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .text_size(t.text_sm)
            .text_color(t.text)
            .cursor_default()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(folio_i18n::tr!("shell-home-frame-hint"))
            .child(Button::new("home-framing-cancel", folio_i18n::tr!("common-cancel")).ghost().sm().on_click(cx.listener(|this, _, _, cx| this.end_framing(false, cx))))
            .child(Button::new("home-framing-done", folio_i18n::tr!("common-done")).primary().sm().on_click(cx.listener(|this, _, _, cx| this.end_framing(true, cx))));
        let layer = div()
            .id("home-framing")
            .track_focus(&self.focus)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .rounded(t.radius_lg)
            .border_2()
            .border_color(t.accent)
            .cursor(if f.drag.is_some() { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| this.framing_key(ev, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    if let Some(f) = &mut this.framing {
                        f.drag = Some((ev.position.y, f.at));
                        cx.notify();
                    }
                }),
            )
            .child(bar);
        Some(fade_in(layer, "home-framing-in", t).into_any_element())
    }

    fn pencil(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let shown = (self.hovered || self.pop.is_open()) && self.framing.is_none();
        let button = IconButton::new("home-customise", IconName::Pencil).tooltip(folio_i18n::tr!("shell-home-customise")).on_click(cx.listener(|this, _, _, cx| {
            // A press outside the popover closes it, and the pencil is outside.
            if !std::mem::take(&mut this.pressed_open) {
                this.open_pop(cx);
            }
            cx.notify();
        }));
        let wrap = div()
            .absolute()
            .top(t.space_3)
            .right(t.space_3)
            .rounded(t.radius_md)
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.pressed_open = this.pop.is_open()))
            .child(button);
        tween_bool(wrap, "home-customise-in", t, shown, t.motion_base, 0., |d, v| d.opacity(v.clamp(0., 1.))).into_any_element()
    }

    /// A thumbnail of `look` with its name, which applies `pick`. `big`: the name goes under it.
    fn tile(&self, tile: Tile, t: &Tokens, cx: &mut Context<Self>, pick: impl Fn(&mut HomeHeaderPrefs) + 'static) -> AnyElement {
        let Tile { id, look, label, on, big } = tile;
        let art = Landscape::thumb(SharedString::from(format!("{id}-art")), look).radius(if big { t.radius_md } else { t.radius_sm });
        let (w, h) = if big { (t.space_10 * 2., t.space_10 + t.space_2) } else { (t.space_8, t.space_5) };
        let art = div().relative().flex_none().w(w).h(h).child(art);
        let name = div().truncate().text_size(t.text_xs).text_color(if on { t.text_strong } else { t.text_muted }).child(label);
        let tile = div()
            .id(SharedString::from(id))
            .min_w_0()
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .p(t.space_1)
            .when(big, |d| d.flex_col())
            .rounded(t.radius_lg)
            .border_1()
            .border_color(if on { t.accent } else { gpui::transparent_black() })
            .when(on, |d| d.bg(t.accent_soft))
            .when(!on, |d| d.hover(|s| s.bg(t.surface_raised_hover)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.change(&pick, cx)))
            .child(art)
            .child(name);
        tabbable(tile, t).into_any_element()
    }

    fn customiser(&self, cfg: &HomeHeaderPrefs, hour: f32, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let where_: &'static str = folio_i18n::tr_static!("shell-home-image-stored");
        let title = |s: &'static str| div().text_size(t.text_meta).text_color(t.text_muted).child(s);
        let note = |s: &'static str| div().text_size(t.text_xs).text_color(t.text_faint).child(s);
        let copying = self.copying.is_some();
        let pick = Button::new("home-image-pick", if copying { folio_i18n::tr!("shell-home-image-copying") } else if cfg.image.is_some() { folio_i18n::tr!("shell-home-image-change") } else { folio_i18n::tr!("shell-home-image-own") })
            .outline()
            .sm()
            .icon(IconName::Image)
            .disabled(copying)
            .on_click(cx.listener(|this, _, window, cx| this.pick(window, cx)));
        let mut col = div().flex().flex_col().gap(t.space_2);
        if cfg.image.is_some() {
            // All of its height is seen: nothing to choose.
            let fits = self.image.is_some() && self.spare() < px(12.);
            let frame = Button::new("home-image-frame", folio_i18n::tr!("shell-home-frame"))
                .outline()
                .sm()
                .disabled(fits || self.image.is_none())
                .on_click(cx.listener(|this, _, window, cx| this.begin_framing(window, cx)));
            let back = Button::new("home-image-none", folio_i18n::tr!("shell-home-back-to-landscape"))
                .ghost()
                .sm()
                .disabled(copying)
                .on_click(cx.listener(|this, _, _, cx| this.change(|h| h.image = None, cx)));
            col = col
                .child(title(folio_i18n::tr_static!("shell-home-your-image")))
                .child(div().flex().flex_wrap().gap(t.space_2).child(frame).child(pick).child(back))
                .when(fits, |d| d.child(note(folio_i18n::tr_static!("shell-home-nothing-to-frame"))))
                .child(note(where_));
        } else {
            let mut scenes = div().grid().grid_cols(4).gap(t.space_1);
            for s in Scene::ALL {
                let look = Look { scene: s, tint: cfg.tint, hour };
                let tile = Tile { id: format!("home-scene-{}", s.key()), look, label: s.label(), on: s == cfg.scene, big: true };
                scenes = scenes.child(self.tile(tile, t, cx, move |h| h.scene = s));
            }
            let mut tints = div().grid().grid_cols(3).gap(t.space_1);
            for c in Tint::ALL {
                let look = Look { scene: cfg.scene, tint: c, hour };
                let tile = Tile { id: format!("home-tint-{}", c.key()), look, label: c.label(), on: c == cfg.tint, big: false };
                tints = tints.child(self.tile(tile, t, cx, move |h| h.tint = c));
            }
            col = col.child(title(folio_i18n::tr_static!("shell-home-scene"))).child(scenes).child(title(folio_i18n::tr_static!("shell-home-color"))).child(tints).child(div().flex().child(pick)).child(note(where_));
        }
        // The landscape's controls give way to the picture's, and back.
        let key = if cfg.image.is_some() { "home-pop-image" } else { "home-pop-scene" };
        let col = slide_in(col, key, t, Edge::Bottom, t.space_1, t.motion_base);
        let view = cx.entity();
        let says = if t.reduce_motion {
            folio_i18n::tr_static!("shell-home-motion-still")
        } else if cfg.image.is_some() {
            folio_i18n::tr_static!("shell-home-motion-image")
        } else {
            folio_i18n::tr_static!("shell-home-motion-landscape")
        };
        let parts = Button::new("home-arrange", folio_i18n::tr!("shell-home-arrange")).outline().sm().icon(IconName::LayoutGrid).on_click(cx.listener(|this, _, _, cx| {
            this.close_pop(cx);
            cx.emit(HeaderEvent::Arrange);
        }));
        let motion = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(t.space_3)
            .pt(t.space_2)
            .border_t_1()
            .border_color(t.border)
            .child(div().min_w_0().flex_1().flex().flex_col().child(folio_i18n::tr!("shell-home-motion")).child(note(says)))
            .child(
                Switch::new("home-motion", cfg.motion && !t.reduce_motion)
                    .disabled(t.reduce_motion)
                    .on_change(move |v, _, cx| view.update(cx, |this, cx| this.change(|h| h.motion = v, cx))),
            );
        div()
            .id("home-pop")
            // (focus theft: see CLAUDE.md)
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .child(Popover::new().width(pop_width(t)).child(col).child(motion).child(div().flex().child(parts)))
            .into_any_element()
    }
}

/// A choice of the popover.
struct Tile {
    id: String,
    look: Look,
    label: &'static str,
    on: bool,
    big: bool,
}

fn pop_width(t: &Tokens) -> Pixels {
    t.menu_width + t.space_10 * 4.5
}

impl Render for HomeHeader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let cfg = HomeHeaderPrefs::current(cx);
        if self.active_sub.is_none() {
            // Back in front: the clock, stopped in the background, starts again.
            self.active_sub = Some(cx.observe_window_activation(window, |_, _, cx| cx.notify()));
        }
        self.follow_image(cfg.image.as_deref(), window, cx);
        for img in self.stale.drain(..) {
            let _ = window.drop_image(img);
        }
        let moving = cfg.motion && !t.reduce_motion;
        let picture = cfg.image.is_some();
        if !moving {
            self.ambient = Ambient::default();
        } else if !self.ticking && self.wants_frame(picture, window) {
            self.schedule(window, cx);
        }

        let hour = forced_hour(self.ambient.time).unwrap_or_else(|| hour_of(&Clock::now()));
        let art = match (&cfg.image, &self.image) {
            (None, _) => {
                // Another scene rises like the first one did.
                let id = replay_id(format!("home-landscape-{}", cfg.scene.key()), self.epoch);
                Landscape::new(id, Look { scene: cfg.scene, tint: cfg.tint, hour }).ambient(self.ambient).animated().into_any_element()
            }
            (Some(_), Some((name, img))) => {
                let framing = self.framing.as_ref().map_or(cfg.framing, |f| f.at);
                let el = Picture::new(img.clone(), f32::from(framing) / f32::from(WHOLE)).pointer(self.ambient.pointer);
                let id = replay_id(format!("home-picture-{name}"), self.epoch);
                // (`slide_in` places what it moves: the box that fills the header goes around it)
                let shown = slide_in(div().size_full().child(el), id, &t, Edge::Bottom, px(0.), t.motion_slower);
                div().absolute().top_0().left_0().size_full().child(shown).into_any_element()
            }
            // Being read.
            (Some(_), None) => div().absolute().top_0().left_0().size_full().rounded(t.radius_lg).bg(t.surface_sunken).into_any_element(),
        };
        let view = cx.entity();
        let words = HomeWords::new(self.clock, self.counts, move |target, _, _, cx| view.update(cx, |_, cx| cx.emit(HeaderEvent::Link(target))));
        let popover = if self.pop.mounted() {
            let weak = cx.entity().downgrade();
            let body = self.customiser(&cfg, hour, &t, cx);
            floating_presence(
                self.pop_at,
                body,
                &self.pop,
                move |_, cx| {
                    weak.update(cx, |v, cx| v.close_pop(cx)).ok();
                },
                cx,
            )
        } else {
            None
        };
        div()
            .id("home-header")
            .relative()
            .w_full()
            .h(t.cover_height + t.space_10 * 2.)
            .on_hover(cx.listener(|this, on: &bool, _, cx| {
                this.hovered = *on;
                cx.notify();
            }))
            // A resting picture has no clock to see the pointer move.
            .when(picture && moving, |d| {
                d.on_mouse_move(cx.listener(|this, _, _, cx| {
                    if !this.ticking {
                        cx.notify();
                    }
                }))
            })
            .child(art)
            .child(self.probe(cx))
            .child(words)
            .child(self.pencil(&t, cx))
            .children(self.framing_layer(&t, cx))
            .children(popover)
    }
}

impl FolioApp {
    /// Keep the parts of Home and their order.
    pub(crate) fn save_home_parts(&mut self, parts: crate::home::parts::HomeParts, cx: &mut Context<Self>) {
        self.settings.home_parts = parts;
        self.save_home_prefs(cx);
    }

    pub(crate) fn save_home_look(&mut self, look: crate::home::more::HomeLook, cx: &mut Context<Self>) {
        self.settings.home_look = look;
        self.save_home_prefs(cx);
    }

    pub(crate) fn save_home_prefs(&mut self, cx: &mut Context<Self>) {
        cx.set_global(PrefsGlobal(self.settings.clone()));
        let Some(dir) = self.settings_dir.clone() else { return };
        if let Err(e) = self.settings.save(&dir) {
            crate::diag::error("settings: could not save the settings", &[("error", crate::diag::err(&e))]);
        }
    }

    /// The pages Home may list, and how the notebook is.
    pub(crate) fn home_shelf(&self, cx: &gpui::App) -> crate::home::parts::Shelf {
        use crate::home::parts::{Leaf, MOST_ROOTS, Shelf};
        let leaf = |r: &crate::app::SidebarRow| Leaf { id: r.id.clone(), title: r.title.clone(), emoji: r.emoji.clone(), folder: r.folder };
        let mut roots = Vec::new();
        let mut in_section = false;
        for r in &self.rows {
            if r.depth == 0 {
                in_section = r.section;
            }
            if !r.section && r.depth == u32::from(in_section) && roots.len() < MOST_ROOTS {
                roots.push(leaf(r));
            }
        }
        let favorites = crate::notebook_prefs::favorites();
        Shelf {
            favorites: favorites.iter().filter_map(|id| self.rows.iter().find(|r| r.id == *id)).map(leaf).collect(),
            roots,
            name: self.notebook_name.clone(),
            encrypted: self.current_is_encrypted(),
            synced: self.open_is_synced(cx),
            cloud: self.cloud_shelf(cx),
            quill: self.quill_available(cx),
            last_backup: self.bk.prefs.as_ref().and_then(|(_, p)| p.last.as_ref()).map(|l| l.ms),
        }
    }

    pub(crate) fn home_go(&mut self, what: crate::home::more::HomeGo, cx: &mut Context<Self>) {
        use crate::home::more::HomeGo as G;
        match what {
            G::Graph => self.open_graph(cx),
            G::Templates => self.show_templates(None, cx),
            G::Folder => self.new_folder(None, cx),
            G::Import => self.open_import(cx),
            G::Sync => self.cloud.clone().update(cx, |c, cx| c.sync_now(cx)),
            G::Lock => self.lock_now(cx),
            G::Settings => self.open_settings(cx),
            G::Cloud => self.open_cloud_settings(cx),
            G::Conflict(id) => self.cloud_open_conflict(id, cx),
            G::Quill(q) => self.quill_ask(q.unwrap_or_default(), cx),
            G::Music => self.show_music(cx),
            G::Links => self.open_integrations(cx),
            G::MusicSettings => self.show_music_settings(cx),
        }
    }

    /// Folio Cloud changed: Home says it, if it is seen.
    pub(crate) fn home_follow(&mut self, cx: &mut Context<Self>) {
        if self.screens.main == crate::screens::MainView::Home {
            let shelf = self.home_shelf(cx);
            self.screens.home.update(cx, |h, cx| h.set_shelf(shelf, cx));
        }
    }

    /// Put a page among the favourites, or take it out.
    pub(crate) fn toggle_favorite(&mut self, id: &str, cx: &mut Context<Self>) {
        crate::notebook_prefs::toggle_favorite(id);
        let shelf = self.home_shelf(cx);
        self.screens.home.update(cx, |h, cx| h.set_shelf(shelf, cx));
        cx.notify();
    }

    /// Keep what the user chose for the head of Home, and delete the picture it no longer uses.
    pub(crate) fn save_home_header(&mut self, home: HomeHeaderPrefs, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.settings.home, home).image;
        let Some(dir) = self.settings_dir.clone() else { return };
        if let Err(e) = self.settings.save(&dir) {
            // (the file still names the old picture: it stays)
            crate::diag::error("settings: could not save the settings", &[("error", crate::diag::err(&e))]);
            return;
        }
        if let Some(old) = old.filter(|o| Some(o) != self.settings.home.image.as_ref()) {
            cx.background_spawn(async move { home_image::forget(&dir, &old) }).detach();
        }
    }

    /// Ajustes › Apariencia › «Personalizar…».
    pub(crate) fn customise_home(&mut self, cx: &mut Context<Self>) {
        self.show_main(MainView::Home, cx);
        self.screens.home.update(cx, |h, cx| h.customise(cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_round_trip() {
        for scene in Scene::ALL {
            for tint in Tint::ALL {
                let h = HomeHeaderPrefs { scene, tint, motion: false, image: Some("header-0a1b.jpg".into()), framing: 130 };
                assert_eq!(HomeHeaderPrefs::from_json(&h.to_json()), h);
            }
        }
        let s = crate::prefs::Settings { home: HomeHeaderPrefs { scene: Scene::Sea, ..Default::default() }, ..Default::default() };
        assert_eq!(crate::prefs::Settings::from_json(&s.to_json()), s);
    }

    #[test]
    fn unknown_or_damaged_values_keep_the_defaults() {
        let d = HomeHeaderPrefs::default();
        assert!(d.motion && d.image.is_none());
        assert_eq!(HomeHeaderPrefs::from_json(&Value::Null), d);
        assert_eq!(HomeHeaderPrefs::from_json(&json!({"scene": "moon", "tint": 7, "motion": "yes", "image": "../../secret.png", "framing": -4})), d);
        assert_eq!(HomeHeaderPrefs::from_json(&json!({"framing": 90000})).framing, WHOLE);
        assert_eq!(crate::prefs::Settings::from_json(&json!({})).home, d);
    }

    #[test]
    fn dragging_down_shows_what_is_above() {
        assert_eq!(dragged(500, px(50.), px(200.)), 250);
        assert_eq!(dragged(500, px(-50.), px(200.)), 750);
        assert_eq!(dragged(500, px(900.), px(200.)), 0);
        assert_eq!(dragged(500, px(90.), px(0.)), 500, "nothing to move");
    }

    #[test]
    fn the_pointer_counts_only_inside_and_is_reached() {
        let b = Bounds::new(point(px(100.), px(50.)), gpui::size(px(200.), px(100.)));
        assert_eq!(pointer_in(Some(b), point(px(200.), px(100.))), (0., 0.));
        assert_eq!(pointer_in(Some(b), point(px(250.), px(75.))), (0.5, -0.5));
        assert_eq!(pointer_in(Some(b), point(px(10.), px(60.))), (0., 0.));
        let mut p = (0., 0.);
        for _ in 0..90 {
            p = ease_towards(p, (0.9, -0.8), 0.033);
        }
        assert_eq!(p, (0.9, -0.8), "it gets there, so a picture can stop asking for frames");
    }
}
