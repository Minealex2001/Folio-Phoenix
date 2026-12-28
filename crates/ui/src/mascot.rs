//! Quill, the character of the approved mockup (`crates/ui/mockup/quill/mascota.html`), as a view of its own:
//! `engine.rs` moves it (springs, poses, gestures), `render.rs` draws a frame (SVG → resvg → picture).
//!
//! Cost: the motion runs on GPUI's frame clock (`on_next_frame`), not by repainting the window. The window is
//! asked for a frame only when the picture really changes (numbers rounded to a fraction of a device pixel),
//! the picture is rasterised once per change, and the old one leaves GPUI's atlas. With the window in the
//! background or Quill asleep it runs at about 12 frames a second; with «Reducir movimiento» it sleeps between
//! blinks. Once it is no longer painted (the chrome counts the window's frames: [`frame_drawn`]) it stops.

pub mod engine;
pub mod render;
pub mod rig;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use web_time::{Duration, Instant};

use crate::{Appearance, tokens};
use gpui::prelude::*;
use gpui::{App, Bounds, Context, Corners, Global, Pixels, Point, RenderImage, Window, WindowId, canvas, div, px};

pub use engine::{Gesture, Mode};
use engine::{Engine, Frame};
use render::{Grid, Palette, VIEW};

/// Frames drawn per window, counted by the chrome's last element (so a mascot knows it is still on screen).
#[derive(Default)]
struct Drawn(HashMap<WindowId, u64>);
impl Global for Drawn {}

/// Call once per frame of the main window, from an element painted last.
pub fn frame_drawn(window: &Window, cx: &mut App) {
    *cx.default_global::<Drawn>().0.entry(window.window_handle().window_id()).or_default() += 1;
}

fn drawn(window: &Window, cx: &App) -> u64 {
    cx.try_global::<Drawn>().and_then(|d| d.0.get(&window.window_handle().window_id()).copied()).unwrap_or(0)
}

/// What the painting element tells the view.
#[derive(Default)]
struct Painted {
    /// The 200×200 box on screen (the eyes look from it).
    bounds: Cell<Option<Bounds<Pixels>>>,
    /// [`drawn`] when it was last painted.
    at: Cell<u64>,
}

/// The mascot: `size` logical px for its 200×200 box (the leaf, the pen and the magnifier stick out of it).
pub struct Mascot {
    engine: Engine,
    size: f32,
    /// Painted at this size while it grows or shrinks (the picture stays the one of `size`).
    shown: Option<f32>,
    /// Never moves (a small icon): one frame, no clock.
    still: bool,
    clock: Instant,
    last: f64,
    frame: Option<Frame>,
    /// The SVG of the frame drawn last time the clock ran (to know whether it changed).
    svg: String,
    pal: Palette,
    dpr: f32,
    image: Option<(String, u32, Arc<RenderImage>)>,
    stale: Vec<Arc<RenderImage>>,
    painted: Rc<Painted>,
    ticking: bool,
    epoch: u64,
    mouse: Option<Point<Pixels>>,
    mouse_at: f64,
    /// The last cue of the hub this mascot played (`Cue`).
    cue_seen: u64,
}

impl Mascot {
    pub fn new(size: f32) -> Self {
        let seed = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(7) ^ (size.to_bits() as u64) << 17;
        Self {
            engine: Engine::new(0., seed),
            size,
            shown: None,
            still: false,
            clock: Instant::now(),
            last: 0.,
            frame: None,
            svg: String::new(),
            pal: Palette::new(false),
            dpr: 1.,
            image: None,
            stale: Vec::new(),
            painted: Rc::new(Painted::default()),
            ticking: false,
            epoch: 0,
            mouse: None,
            mouse_at: -1e9,
            cue_seen: 0,
        }
    }

    /// A mascot that never moves (an icon).
    pub fn still(size: f32) -> Self {
        let mut m = Self::new(size);
        m.still = true;
        m.engine.reduce = true;
        m
    }

    fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64()
    }

    pub fn mode(&self) -> Mode {
        self.engine.mode()
    }

    /// Restart the clock now (a change should show at once, not at the next slow tick).
    fn wake(&mut self, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.ticking = false;
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if mode != self.engine.mode() {
            let now = self.now();
            self.engine.set_mode(mode, now);
            self.wake(cx);
        }
    }

    pub fn play(&mut self, g: Gesture, cx: &mut Context<Self>) {
        if self.still {
            return;
        }
        let now = self.now();
        self.engine.play(g, now);
        self.wake(cx);
    }

    /// The dictation level (0..1) for `Listening`.
    pub fn set_level(&mut self, level: f32) {
        self.engine.set_level(level);
    }

    /// (Part of the mascot's API; today every place keeps the size it was made with.)
    #[allow(dead_code)]
    pub fn set_size(&mut self, size: f32, cx: &mut Context<Self>) {
        if (size - self.size).abs() > 0.01 {
            self.size = size;
            cx.notify();
        }
    }

    /// The size while it travels: painted at `shown` px from the picture of the larger end (`largest`), which
    /// is drawn once; when both are the same it is drawn at its size again. For the frame being rendered:
    /// it does not ask for another one.
    pub fn travel(&mut self, shown: f32, largest: f32) {
        self.size = largest.max(1.);
        self.shown = ((shown - largest).abs() > 0.01).then_some(shown);
    }

    /// Play the hub's cue once (a gesture asked for in the last 1.5 s).
    pub fn take_cue(&mut self, seq: u64, cue: Option<(Gesture, Instant)>, cx: &mut Context<Self>) {
        if seq <= self.cue_seen {
            return;
        }
        self.cue_seen = seq;
        if let Some((g, at)) = cue
            && at.elapsed() < Duration::from_millis(1500)
        {
            self.play(g, cx);
        }
    }

    fn grid(&self) -> Grid {
        Grid::new(self.size, self.dpr)
    }

    /// Step the motion to now.
    fn advance(&mut self, window: &Window) {
        let now = self.now();
        let dt = (now - self.last) as f32;
        self.last = now;
        let m = window.mouse_position();
        match self.mouse {
            Some(old) if old != m => self.mouse_at = now,
            _ => {}
        }
        self.mouse = Some(m);
        let pointer = (now - self.mouse_at < 2.5).then(|| self.painted.bounds.get()).flatten().map(|b| {
            let cx = b.origin.x + b.size.width / 2.;
            let cy = b.origin.y + b.size.height * 0.56;
            (f32::from(m.x - cx), f32::from(m.y - cy))
        });
        let f = self.engine.step(now, dt, pointer);
        self.svg = render::svg(&f, &self.pal, &self.grid());
        self.frame = Some(f);
    }

    /// One tick of the clock: stop if no longer on screen; repaint only if the picture changed.
    fn tick(&mut self, epoch: u64, window: &mut Window, cx: &mut Context<Self>) {
        if epoch != self.epoch {
            return;
        }
        if drawn(window, cx) >= self.painted.at.get() + 2 {
            self.ticking = false;
            return;
        }
        let before = std::mem::take(&mut self.svg);
        self.advance(window);
        if self.svg != before {
            cx.notify();
        }
        self.schedule(window, cx);
    }

    fn schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ticking = true;
        let epoch = self.epoch;
        let now = self.now();
        let wait = match self.engine.still_until(now) {
            Some(at) => Some(Duration::from_secs_f64((at - now).clamp(0.03, 1.0))),
            None if !window.is_window_active() || self.engine.mode() == Mode::Sleeping => Some(Duration::from_millis(83)),
            None => None,
        };
        match wait {
            None => {
                let this = cx.entity().downgrade();
                window.on_next_frame(move |window, cx| {
                    this.update(cx, |m, cx| m.tick(epoch, window, cx)).ok();
                });
            }
            Some(d) => {
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(d).await;
                    this.update_in(cx, |m, window, cx| m.tick(epoch, window, cx)).ok();
                })
                .detach();
            }
        }
    }
}

impl Render for Mascot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        self.engine.reduce = t.reduce_motion || self.still;
        self.pal = Palette::new(t.appearance == Appearance::Light);
        self.dpr = window.scale_factor();
        if self.frame.is_none() {
            self.advance(window);
        }
        // the picture of the current frame (theme, size and density included)
        let svg = self.frame.as_ref().map(|f| render::svg(f, &self.pal, &self.grid())).unwrap_or_default();
        let side = self.size * VIEW.2 / 200.;
        let px_side = (side * self.dpr).ceil().max(1.) as u32;
        let fresh = !matches!(&self.image, Some((s, p, _)) if *s == svg && *p == px_side);
        if fresh {
            if let Some(img) = render::image(&svg, px_side) {
                if let Some((_, _, old)) = self.image.replace((svg, px_side, Arc::new(img))) {
                    self.stale.push(old);
                }
            }
        }
        for img in self.stale.drain(..) {
            let _ = window.drop_image(img);
        }
        if !self.ticking && !self.still {
            self.schedule(window, cx);
        }
        let image = self.image.as_ref().map(|i| i.2.clone());
        let painted = self.painted.clone();
        let size = self.shown.unwrap_or(self.size);
        let side = size * VIEW.2 / 200.;
        let (ox, oy) = (VIEW.0 / 200. * size, VIEW.1 / 200. * size);
        div().size(px(size)).flex_none().relative().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    painted.bounds.set(Some(Bounds::new(bounds.origin - gpui::point(px(ox), px(oy)), gpui::size(px(size), px(size)))));
                    painted.at.set(drawn(window, cx));
                    if let Some(img) = image {
                        let _ = window.paint_image(bounds, bounds, Corners::default(), img, 0, false);
                    }
                },
            )
            .absolute()
            .left(px(ox))
            .top(px(oy))
            .size(px(side)),
        )
    }
}
