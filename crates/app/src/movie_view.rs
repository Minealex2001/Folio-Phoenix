//! A video or a recording that is played inside the page, with the system's own player (`folio-media`).

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use folio_i18n::tr_static;
use folio_media::{Frame, Movie, Problem, Source, State};
use folio_ui::primitives::{Button, IconButton, Tooltip};
use folio_ui::{Icon, IconName, Tokens, tokens};
use gpui::{AnyElement, Bounds, Context, EventEmitter, FocusHandle, Global, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, Pixels, Render, RenderImage, SharedString, Window, canvas, div, img, prelude::*, px};
use web_time::{Duration, Instant};

use crate::file_block::clock;
use crate::media_host::SeenEvent;

pub const AUDIO_H: f32 = 64.;
/// A guess until its shape is known.
pub const VIDEO_H: f32 = 380.;
const MAX_H: f32 = 560.;
const SPEEDS: [f32; 5] = [1., 1.25, 1.5, 2., 0.75];

/// The copies there are, for when Folio is closed with a page open.
static COPIES: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Folio is closing. What a player does not let go of is deleted the next time a notebook is opened.
pub fn drop_copies() {
    for p in std::mem::take(&mut *COPIES.lock().unwrap_or_else(|e| e.into_inner())) {
        folio_store::fs::remove_file(&p).ok();
    }
}

/// One thing plays at a time, and all of them as loud.
struct Now {
    who: Option<gpui::EntityId>,
    volume: f32,
    muted: bool,
}

impl Global for Now {}

fn now(cx: &mut gpui::App) -> &mut Now {
    if !cx.has_global::<Now>() {
        cx.set_global(Now { who: None, volume: 1., muted: false });
    }
    cx.global_mut::<Now>()
}

pub enum File {
    /// A copy of its own: it is deleted with the view.
    Copy(PathBuf),
    Bytes(Vec<u8>),
}

enum Stage {
    Loading,
    Open(Movie),
    Failed(&'static str),
}

pub struct MovieView {
    name: SharedString,
    video: bool,
    stage: Stage,
    copy: Option<PathBuf>,
    picture: Option<(Arc<RenderImage>, f32, f32)>,
    speed: usize,
    /// Of the web: nothing is asked of it until it is played.
    far: Option<String>,
    /// Told to play before it was open.
    wanted: bool,
    /// Where the bar is being dragged to, from 0 to 1.
    drag: Option<f32>,
    /// The mouse moved over it a moment ago: the controls are seen.
    moved: Instant,
    ticking: bool,
    track: Rc<Cell<Bounds<Pixels>>>,
    pub full: bool,
    pub root: Rc<Cell<Bounds<Pixels>>>,
    pub focus: FocusHandle,
}

impl EventEmitter<SeenEvent> for MovieView {}

impl MovieView {
    pub fn new(name: String, video: bool, cx: &mut Context<Self>) -> Self {
        Self {
            name: name.into(),
            video,
            stage: Stage::Loading,
            copy: None,
            picture: None,
            speed: 0,
            far: None,
            wanted: false,
            drag: None,
            moved: Instant::now(),
            ticking: false,
            track: Default::default(),
            full: false,
            root: Default::default(),
            focus: cx.focus_handle(),
        }
    }

    pub fn set_file(&mut self, file: Result<File, &'static str>, cx: &mut Context<Self>) {
        let source = match file {
            Ok(File::Copy(p)) => {
                self.copy = Some(p.clone());
                COPIES.lock().unwrap_or_else(|e| e.into_inner()).push(p.clone());
                Source::File(p)
            }
            Ok(File::Bytes(b)) => Source::Bytes(b),
            Err(why) => return self.fail(why, cx),
        };
        self.open(source, cx);
    }

    pub fn set_far(&mut self, url: String) {
        self.far = Some(url);
    }

    fn open(&mut self, source: Source, cx: &mut Context<Self>) {
        match Movie::open(source) {
            Ok(mut m) => {
                let n = now(cx);
                m.set_volume(if n.muted { 0. } else { n.volume });
                self.stage = Stage::Open(m);
                cx.notify();
            }
            Err(e) => self.refuse(e, cx),
        }
    }

    fn refuse(&mut self, e: Problem, cx: &mut Context<Self>) {
        crate::diag::warn("media: could not play a file", &[("problem", crate::diag::text(format!("{e:?}"))), ("video", self.video.into())]);
        self.fail(
            match e {
                Problem::NoPlayer if cfg!(target_os = "linux") => tr_static!("media-no-gstreamer"),
                Problem::NoPlayer => tr_static!("media-no-player"),
                Problem::Unknown => tr_static!("media-unknown"),
            },
            cx,
        );
    }

    fn fail(&mut self, why: &'static str, cx: &mut Context<Self>) {
        self.stage = Stage::Failed(why);
        cx.emit(SeenEvent::Resized);
        cx.notify();
    }

    pub fn set_full(&mut self, full: bool, cx: &mut Context<Self>) {
        if self.full != full {
            self.full = full;
            cx.notify();
        }
    }

    fn movie(&mut self) -> Option<&mut Movie> {
        match &mut self.stage {
            Stage::Open(m) => Some(m),
            _ => None,
        }
    }

    fn playing(&mut self) -> bool {
        self.wanted || self.movie().is_some_and(|m| m.is_playing())
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let play = !self.playing();
        if let Some(url) = self.far.take() {
            self.open(Source::Url(url), cx);
            self.wanted = matches!(self.stage, Stage::Open(_));
            self.moved = Instant::now();
            return cx.notify();
        }
        self.wanted = false;
        match &mut self.stage {
            Stage::Open(m) if !play => m.pause(),
            Stage::Open(m) => {
                m.play();
                now(cx).who = Some(cx.entity_id());
            }
            _ => self.wanted = play,
        }
        self.moved = Instant::now();
        cx.notify();
    }

    fn seek(&mut self, ms: i64, cx: &mut Context<Self>) {
        self.moved = Instant::now();
        if let Some(m) = self.movie() {
            m.seek_ms(ms);
            cx.notify();
        }
    }

    fn step(&mut self, by: i64, cx: &mut Context<Self>) {
        let at = self.movie().map_or(0, |m| m.position_ms());
        self.seek(at + by, cx);
    }

    fn mute(&mut self, cx: &mut Context<Self>) {
        let n = now(cx);
        n.muted = !n.muted;
        cx.notify();
    }

    fn louder(&mut self, by: f32, cx: &mut Context<Self>) {
        let n = now(cx);
        n.volume = (if n.muted { 0. } else { n.volume } + by).clamp(0., 1.);
        n.muted = n.volume == 0.;
        cx.notify();
    }

    fn faster(&mut self, cx: &mut Context<Self>) {
        self.speed = (self.speed + 1) % SPEEDS.len();
        let s = SPEEDS[self.speed];
        if let Some(m) = self.movie() {
            m.set_speed(s);
        }
        cx.notify();
    }

    fn along(&self, x: Pixels) -> f32 {
        let b = self.track.get();
        (f32::from(x - b.origin.x) / f32::from(b.size.width).max(1.)).clamp(0., 1.)
    }

    /// What has changed since the last time, and when to look again.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity_id();
        let n = now(cx);
        let (mine, volume) = (n.who == Some(me), if n.muted { 0. } else { n.volume });
        let (wanted, speed, video) = (self.wanted, SPEEDS[self.speed], self.video);
        let Some(m) = self.movie() else { return };
        let state = m.state();
        if let State::Failed(e) = state {
            return self.refuse(e, cx);
        }
        m.set_volume(volume);
        if state == State::Ready && wanted {
            m.set_speed(speed);
            m.play();
        }
        let playing = m.is_playing();
        if playing && !mine && !wanted {
            m.pause();
        }
        let frame = if video { m.frame() } else { None };
        if state == State::Ready && wanted {
            self.wanted = false;
            now(cx).who = Some(me);
        }
        if let Some(f) = frame {
            self.show(f, window, cx);
        }
        if playing && video {
            return cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        // Opening, or the picture of where it was sent is about to come: a look now and then.
        let soon = state == State::Loading || playing || (video && self.moved.elapsed() < Duration::from_secs(2));
        if soon && !self.ticking {
            self.ticking = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                this.update(cx, |v, cx| {
                    v.ticking = false;
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    fn show(&mut self, f: Frame, window: &mut Window, cx: &mut Context<Self>) {
        let (w, h) = (f.width as f32, f.height as f32);
        let Some(buf) = image::RgbaImage::from_raw(f.width, f.height, f.bgra) else { return };
        let new = Arc::new(RenderImage::new(smallvec::SmallVec::from_elem(image::Frame::new(buf), 1)));
        let old = self.picture.replace((new, w, h));
        if old.as_ref().is_none_or(|o| o.1 / o.2 != w / h) {
            cx.emit(SeenEvent::Resized);
        }
        if let Some((image, ..)) = old {
            cx.drop_image(image, Some(window));
        }
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.modifiers.modified() {
            return;
        }
        match ev.keystroke.key.as_str() {
            "space" | "k" => self.toggle(window, cx),
            "right" => self.step(5000, cx),
            "left" => self.step(-5000, cx),
            "up" => self.louder(0.1, cx),
            "down" => self.louder(-0.1, cx),
            "m" => self.mute(cx),
            "f" if self.video => cx.emit(SeenEvent::Full(!self.full)),
            "escape" if self.full => cx.emit(SeenEvent::Full(false)),
            _ => return,
        }
        cx.stop_propagation();
    }

    // -- looks

    fn times(&mut self) -> (i64, i64) {
        let drag = self.drag;
        self.movie().map_or((0, 0), |m| {
            let all = m.duration_ms();
            (drag.map_or_else(|| m.position_ms().min(all.max(0)), |d| (all as f32 * d) as i64), all)
        })
    }

    fn bar(&self, done: f32, color: Hsla, behind: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let track = self.track.clone();
        div()
            .id("movie-track")
            .relative()
            .flex_1()
            .min_w(px(40.))
            .h(px(20.))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(canvas(move |b, _, _| track.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(div().relative().w_full().h(px(4.)).rounded_full().bg(behind).child(div().h_full().rounded_full().bg(color).w(gpui::relative(done))))
            .child(div().absolute().left(gpui::relative(done)).ml(px(-5.)).size(px(10.)).rounded_full().bg(color))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    v.drag = Some(v.along(ev.position.x));
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    /// While the bar is dragged the mouse may go anywhere.
    fn dragging(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let me = cx.entity().downgrade();
        let on = self.drag.is_some();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                if !on {
                    return;
                }
                let (a, b) = (me.clone(), me);
                window.on_mouse_event(move |ev: &MouseMoveEvent, _, _, cx| {
                    a.update(cx, |v, cx| {
                        v.drag = Some(v.along(ev.position.x));
                        cx.notify();
                    })
                    .ok();
                });
                window.on_mouse_event(move |_: &gpui::MouseUpEvent, _, _, cx| {
                    b.update(cx, |v, cx| {
                        let to = v.times().0;
                        if v.drag.take().is_some() {
                            v.seek(to, cx);
                        }
                    })
                    .ok();
                });
            },
        )
        .absolute()
        .size_0()
    }

    fn sound(&self, id: &'static str, color: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let n = now(cx);
        let off = n.muted || n.volume == 0.;
        folio_ui::tap(id)
            .flex_none()
            .p(px(4.))
            .rounded_full()
            .cursor_pointer()
            .child(Icon::new(if off { IconName::VolumeX } else { IconName::Volume2 }).size(px(17.)).color(color))
            .tooltip(Tooltip::text(if off { tr_static!("media-unmute") } else { tr_static!("media-mute") }))
            .on_click(cx.listener(|v, _, _, cx| v.mute(cx)))
            .into_any_element()
    }

    fn render_audio(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let playing = self.playing();
        let (at, all) = self.times();
        let speed = folio_i18n::decimal(SPEEDS[self.speed].into(), 2);
        let speed = if speed.contains([',', '.']) { speed.trim_end_matches('0').trim_end_matches([',', '.']) } else { &speed };
        let small = |s: String| div().flex_none().text_size(t.text_xs).text_color(t.text_muted).child(SharedString::from(s));
        div()
            .size_full()
            .px(t.space_3)
            .flex()
            .items_center()
            .gap(t.space_3)
            .child(
                folio_ui::tap("audio-play")
                    .flex_none()
                    .size(px(36.))
                    .rounded_full()
                    .bg(t.accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(Icon::new(if playing { IconName::Pause } else { IconName::Play }).size(t.icon_md).color(t.on_accent))
                    .tooltip(Tooltip::text(if playing { tr_static!("media-pause") } else { tr_static!("media-play") }))
                    .on_click(cx.listener(|v, _, window, cx| v.toggle(window, cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().id("audio-name").truncate().text_size(t.text_sm).text_color(t.text_strong).child(self.name.clone()).tooltip(Tooltip::text(self.name.clone())))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_2)
                            .child(small(clock(at as u64 / 1000)))
                            .child(self.bar(if all > 0 { at as f32 / all as f32 } else { 0. }, t.accent, t.border, cx))
                            .child(small(clock(all as u64 / 1000))),
                    ),
            )
            .child(
                folio_ui::tap("audio-speed")
                    .flex_none()
                    .px(t.space_2)
                    .py(px(2.))
                    .rounded_full()
                    .bg(t.chip)
                    .cursor_pointer()
                    .text_size(t.text_xs)
                    .text_color(t.text_secondary)
                    .child(SharedString::from(format!("{speed}×")))
                    .tooltip(Tooltip::text(tr_static!("media-speed")))
                    .on_click(cx.listener(|v, _, _, cx| v.faster(cx))),
            )
            .child(self.sound("audio-sound", t.text_muted, cx))
            .child(self.more(cx))
            .into_any_element()
    }

    fn more(&self, cx: &mut Context<Self>) -> IconButton {
        IconButton::new("movie-more", IconName::Ellipsis).sm().tooltip(tr_static!("common-more")).on_click(cx.listener(|_, ev: &gpui::ClickEvent, _, cx| cx.emit(SeenEvent::Menu(ev.position()))))
    }

    fn render_video(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let playing = self.playing();
        let (at, all) = self.times();
        let white = gpui::white();
        // While it plays they go away with the mouse still.
        let calm = playing && self.drag.is_none() && self.moved.elapsed() > Duration::from_millis(2200);
        let seen = folio_ui::motion::glided_bool("movie-controls", t, !calm, t.motion_base, 0., window, cx);
        let small = |s: String| div().flex_none().text_size(t.text_xs).text_color(white).child(SharedString::from(s));
        let full = self.full;
        // Quill's button is over that corner.
        let quill = if full { crate::quill::inline_view::hub(cx).map_or(0., |h| h.read(cx).look.button_width()) } else { 0. };
        div()
            .id("movie")
            .relative()
            .size_full()
            .bg(gpui::black())
            .on_mouse_move(cx.listener(|v, _, _, cx| {
                v.moved = Instant::now();
                cx.notify();
            }))
            .on_click(cx.listener(|v, ev: &gpui::ClickEvent, window, cx| {
                if ev.click_count() == 2 {
                    cx.emit(SeenEvent::Full(!v.full));
                }
                v.toggle(window, cx);
            }))
            .children(self.picture.as_ref().map(|p| img(p.0.clone()).size_full().object_fit(ObjectFit::Contain)))
            .when(!playing, |d| {
                d.child(
                    div().absolute().size_full().top_0().left_0().flex().items_center().justify_center().child(
                        div().size(px(56.)).rounded_full().bg(gpui::black().opacity(0.5)).flex().items_center().justify_center().child(Icon::new(IconName::Play).size(px(24.)).color(white)),
                    ),
                )
            })
            .when(seen > 0.01, |d| {
                d.child(
                    div()
                        .id("movie-bar")
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .opacity(seen)
                        .pl(t.space_3)
                        .pr(t.space_3 + px(quill))
                        .pt(px(26.))
                        .pb(t.space_2)
                        .bg(gpui::linear_gradient(180., gpui::linear_color_stop(gpui::black().opacity(0.), 0.), gpui::linear_color_stop(gpui::black().opacity(0.65), 1.)))
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(small(clock(at as u64 / 1000)))
                        .child(self.bar(if all > 0 { at as f32 / all as f32 } else { 0. }, white, white.opacity(0.35), cx))
                        .child(small(clock(all as u64 / 1000)))
                        .child(self.sound("movie-sound", white, cx))
                        .child(
                            folio_ui::tap("movie-full")
                                .flex_none()
                                .p(px(4.))
                                .rounded_full()
                                .cursor_pointer()
                                .child(Icon::new(if full { IconName::Minimize2 } else { IconName::Maximize2 }).size(px(17.)).color(white))
                                .tooltip(Tooltip::text(if full { tr_static!("views-canvas-back-to-page") } else { tr_static!("views-canvas-fullscreen") }))
                                .on_click(cx.listener(|v, _, _, cx| cx.emit(SeenEvent::Full(!v.full)))),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_failed(&self, why: &'static str, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        div()
            .size_full()
            .px(t.space_3)
            .flex()
            .items_center()
            .gap(t.space_3)
            .child(Icon::new(if self.video { IconName::Video } else { IconName::Music }).size(t.icon_lg).color(t.text_faint))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_size(t.text_sm).text_color(t.text_strong).child(self.name.clone()))
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child(why)),
            )
            .child(Button::new("movie-open", tr_static!("editor-blocks-open")).sm().on_click(cx.listener(|_, _, _, cx| cx.emit(SeenEvent::Open))))
            .child(self.more(cx))
            .into_any_element()
    }
}

impl Drop for MovieView {
    fn drop(&mut self) {
        // The player lets go of the file first.
        self.stage = Stage::Loading;
        if let Some(p) = self.copy.take() {
            folio_store::fs::remove_file(&p).ok();
            COPIES.lock().unwrap_or_else(|e| e.into_inner()).retain(|c| *c != p);
        }
    }
}

impl Render for MovieView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        self.tick(window, cx);
        let failed = match &self.stage {
            Stage::Failed(why) => Some(*why),
            _ => None,
        };
        let video = self.video && failed.is_none();
        let body = match failed {
            Some(why) => self.render_failed(why, &t, cx),
            None if self.video => self.render_video(&t, window, cx),
            None => self.render_audio(&t, cx),
        };
        let shape = self.picture.as_ref().map_or(16. / 9., |p| p.1 / p.2);
        let (root, full) = (self.root.clone(), self.full);
        let frame = div()
            .relative()
            .w_full()
            .overflow_hidden()
            .bg(t.surface)
            .map(|d| match (full, video) {
                (true, _) => d.h_full(),
                // As wide as the page and as tall as its shape asks, up to a limit.
                (false, true) => d.aspect_ratio(shape).max_h(px(MAX_H)).rounded(t.radius_lg),
                _ => d.h(px(AUDIO_H)).rounded(t.radius_lg).border_1().border_color(t.border),
            })
            .child(canvas(move |b, _, _| if !full { root.set(b) }, |_, _, _, _| {}).absolute().size_full())
            .child(body)
            .child(self.dragging(cx));
        div()
            .id("movie-root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .w_full()
            .map(|d| if full { d.h_full() } else { d.my(px(4.)) })
            .child(frame)
            .when(video && !full, |d| d.child(div().pt(t.space_1).flex().items_center().gap(t.space_1).child(div().flex_1().min_w_0().truncate().text_size(t.text_xs).text_color(t.text_muted).child(self.name.clone())).child(self.more(cx))))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(SeenEvent::Menu(ev.position));
                }),
            )
    }
}
