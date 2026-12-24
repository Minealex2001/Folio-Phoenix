//! The landscape behind the first use (and the one inside the small Folio), as a view of its own: the rest
//! of the scene moves at the screen's rate and reuses this picture, which is redrawn only as often as Home's.
//!
//! Like `home_header.rs`, only the frame drawn asks for the one after it: out of sight, in the background
//! or with nothing left to move, the clock stops by itself.

use std::cell::Cell;
use std::rc::Rc;
use web_time::{Duration, Instant};

use folio_ui::hero::{Ambient, Landscape, Look, Scene, Tint};
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{Context, Pixels, Render, Subscription, Window, canvas, div, px};

/// Between frames of the ambient motion, and while something travels or the pointer is followed.
const FRAME: Duration = Duration::from_millis(50);
const FRAME_FAST: Duration = Duration::from_millis(25);
/// One scene turns into another in this long (s).
const MORPH: f32 = 1.1;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The whole window.
    Window,
    /// Home of the small Folio.
    Small,
}

pub struct Backdrop {
    place: Place,
    scene: Scene,
    from: Scene,
    mix: f32,
    tint: Tint,
    /// Where the sun is, and where it is going.
    hour: f32,
    target: f32,
    motion: bool,
    radius: Pixels,
    ambient: Ambient,
    stepped: Instant,
    ticking: bool,
    /// Painted since the last step (a hidden one stops).
    painted: Rc<Cell<bool>>,
    active: Option<Subscription>,
}

impl Backdrop {
    pub fn new(place: Place, hour: f32) -> Self {
        Self {
            place,
            scene: Scene::default(),
            from: Scene::default(),
            mix: 1.,
            tint: Tint::default(),
            hour,
            target: hour,
            motion: true,
            radius: px(0.),
            // (the clouds are not at the edge of their way)
            ambient: Ambient { time: 20., pointer: (0., 0.) },
            stepped: Instant::now(),
            ticking: false,
            painted: Rc::default(),
            active: None,
        }
    }

    /// What it shows. The first time it is already there.
    pub fn show(&mut self, scene: Scene, tint: Tint, hour: f32, motion: bool, first: bool, cx: &mut Context<Self>) {
        if first {
            (self.scene, self.from, self.mix, self.hour) = (scene, scene, 1., hour);
        }
        if (scene, tint, hour, motion) == (self.scene, self.tint, self.target, self.motion) {
            return;
        }
        if scene != self.scene {
            (self.from, self.scene, self.mix) = (self.scene, scene, 0.);
        }
        (self.tint, self.target, self.motion) = (tint, hour, motion);
        cx.notify();
    }

    #[cfg(target_arch = "wasm32")]
    pub fn colors(&self, t: &folio_ui::Tokens) -> folio_ui::hero::LandscapeColors {
        folio_ui::hero::LandscapeColors::new(t, Look { scene: self.scene, tint: self.tint, hour: self.hour })
    }

    /// The corners of the box it fills (the small one, which grows into the window).
    pub fn set_radius(&mut self, radius: Pixels, cx: &mut Context<Self>) {
        if radius != self.radius {
            self.radius = radius;
            cx.notify();
        }
    }

    fn pointer(&self, window: &Window) -> (f32, f32) {
        if !self.motion {
            return (0., 0.);
        }
        let (m, v) = (window.mouse_position(), window.viewport_size());
        let on = |a: Pixels, whole: Pixels| (f32::from(a) / f32::from(whole).max(1.) * 2. - 1.).clamp(-1., 1.);
        (on(m.x, v.width), on(m.y, v.height))
    }

    fn travelling(&self) -> bool {
        self.mix < 1. || (self.target - self.hour).abs() > 0.004
    }

    fn step(&mut self, window: &Window) {
        let dt = self.stepped.elapsed().as_secs_f32().clamp(0.001, 0.1);
        self.stepped = Instant::now();
        self.hour += (self.target - self.hour) * (1. - (-dt * 1.6).exp());
        self.mix = (self.mix + dt / MORPH).min(1.);
        if self.motion {
            self.ambient.time += dt;
        }
        let to = self.pointer(window);
        let k = 1. - (-dt * 3.).exp();
        let near = |a: f32, b: f32| if (b - a).abs() < 0.005 { b } else { a + (b - a) * k };
        self.ambient.pointer = (near(self.ambient.pointer.0, to.0), near(self.ambient.pointer.1, to.1));
    }

    fn schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ticking = true;
        self.painted.set(false);
        let follows = self.motion && self.pointer(window) != self.ambient.pointer;
        let wait = if self.travelling() || follows { FRAME_FAST } else { FRAME };
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update_in(cx, |this, window, cx| {
                this.ticking = false;
                if window.is_window_active() && this.painted.get() {
                    this.step(window);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}

impl Render for Backdrop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.active.is_none() {
            self.active = Some(cx.observe_window_activation(window, |this, _, cx| {
                this.stepped = Instant::now();
                cx.notify();
            }));
        }
        let still = tokens(cx).reduce_motion;
        if still || !window.is_window_active() {
            // (in the background it is already there: nothing keeps time for it)
            (self.hour, self.mix) = (self.target, 1.);
        } else if !self.ticking && (self.motion || self.travelling()) {
            self.schedule(window, cx);
        }
        if (self.target - self.hour).abs() <= 0.004 {
            self.hour = self.target;
        }
        let mut look = Look { scene: self.scene, tint: self.tint, hour: self.hour };
        let art = match self.place {
            Place::Window => Landscape::window("onb-landscape", look),
            Place::Small => {
                // Inside the small Folio it is already day.
                look.hour = look.hour.max(11.5);
                Landscape::new("onb-small-landscape", look).radius(self.radius)
            }
        };
        let painted = self.painted.clone();
        div()
            .relative()
            .size_full()
            .child(art.ambient(self.ambient).morphing(self.from, self.mix * self.mix * (3. - 2. * self.mix)))
            .child(canvas(|_, _, _| {}, move |_, _, _, _| painted.set(true)).absolute().size_full())
    }
}
