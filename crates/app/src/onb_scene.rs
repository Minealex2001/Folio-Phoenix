//! What surrounds the steps of the first use: the landscape over the whole window, Quill guiding with a
//! line of text, and at the right the thing being decided (the notebook, a small Folio, a sample meeting, a
//! sample chat). Reference: `crates/ui/mockup/onboarding/quill.html`.
//!
//! The steps (`onboarding.rs`) own every decision and only describe it here: `Scene::set` with the whole
//! state, `Scene::say` for a line of Quill, and `Scene::compose` to place their card. Nothing here writes
//! a preference, and everything shown at the right is sample text.
//!
//! - `backdrop.rs`: the landscape, a view of its own that is redrawn only as often as Home's.
//! - `notebook.rs`: the notebook, its padlock, the sheet of the key and the copies.
//! - `small_app.rs`: Folio in small, which at the end ([`Scene::farewell`]) grows into the window.
//! - `samples.rs`: a meeting and a conversation.
//! - `glide.rs`: how all of it travels. A frame is asked for only while something does.

mod backdrop;
mod glide;
mod notebook;
#[cfg(debug_assertions)]
pub mod preview;
mod samples;
mod small_app;

use std::cell::Cell;
use std::rc::Rc;
use web_time::{Duration, Instant};

use folio_ui::motion::{fade_in, replay_id};
use folio_ui::prelude::*;
use folio_ui::{Appearance, hero, tokens};
use gpui::prelude::*;
use gpui::{
    AnyElement, BoxShadow, Context, Div, Entity, FontWeight, HighlightStyle, SharedString, StyleRefinement, StyledText, Window, canvas, div,
    point, px, relative,
};

use self::backdrop::{Backdrop, Place};
use self::glide::{Curve, Glide, How, hop, out, since, spring};
use self::notebook::{Facts, Notebook};
use self::small_app::SmallApp;
use crate::prefs::Settings;
use crate::quill::mascot::{Gesture, Mascot, Mode};

/// Where the flow is, as the scene sees it. Tabs are counted from 0.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Part {
    /// «Bienvenido a Folio»: Quill sleeps on the hill; the content is centred, without a card.
    #[default]
    Welcome,
    /// «Hola, soy Quill»: Quill large at the left, the content at the right, without a card.
    Hello,
    Import,
    Resume,
    Name,
    Protection,
    Password,
    Key,
    /// «Lista» of a new notebook (not in the first use).
    Done,
    /// 0 Color, 1 Forma, 2 Paisaje, 3 Detalles.
    Look(usize),
    Device(DevicePane),
    Cloud,
    /// 0 Transcribir, 1 Audio, 2 Avisos.
    Meet(usize),
    /// 0 Cerebro, 1 Memoria, 2 Permisos.
    Quill(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DevicePane {
    Copies,
    Lock,
    System,
    /// The search engine of «Buscar en…».
    Search,
}

/// What was chosen in «Folio Cloud».
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CloudPick {
    /// «Solo en este equipo».
    #[default]
    Here,
    Create,
    SignIn,
}

/// What a skill of the introduction shows with Quill's body.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Skill {
    Find,
    Remember,
    Act,
    Listen,
}

/// Answer of a permission row.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Rule {
    #[default]
    Ask,
    Always,
    Never,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Act {
    #[default]
    Create,
    Edit,
    Tasks,
    Organise,
}

/// Everything the scene needs to draw. The steps build it again on every change.
#[derive(Clone, Default, PartialEq)]
pub struct SceneState {
    pub part: Part,
    pub settings: Settings,
    pub name: SharedString,
    pub icon: &'static str,
    pub encrypted: bool,
    /// The two passwords are good and equal (the padlock closes).
    pub password_ok: bool,
    /// A password field has the focus: Quill closes its eyes unless `password_shown`.
    pub password_focus: bool,
    pub password_shown: bool,
    /// The recovery key is on screen (a sheet comes out of the notebook). Never the key itself.
    pub key_sheet: bool,
    pub skill: Option<Skill>,
    // En tu equipo
    pub copies: bool,
    pub copies_every_minutes: u32,
    /// Folio stays in the tray or menu bar, or starts with the session.
    pub stays: bool,
    // Folio Cloud
    pub cloud: CloudPick,
    /// The account is there.
    pub cloud_account: bool,
    // Reuniones
    pub meeting_model: SharedString,
    /// "auto" or a language code.
    pub meeting_language: SharedString,
    pub meeting_speakers: bool,
    /// What happens with the audio, as a sentence («El audio se borra a los 90 días; el texto se queda»).
    pub meeting_keep: SharedString,
    pub meeting_detect: bool,
    pub meeting_float: bool,
    // Quill
    /// Foot of the sample answer («En este equipo · Qwen3.5 4B», «Mistral · UE»).
    pub brain_label: SharedString,
    /// The answer leaves this computer.
    pub brain_cloud: bool,
    pub learn_notes: bool,
    pub learn_meetings: bool,
    pub learn_chats: bool,
    pub act: Act,
    pub rule: Rule,
}

/// Quill over the corner of the card (px), and the composition's widest.
const GUIDE: f32 = 96.;
const WIDEST: f32 = 1440.;
/// How long the small Folio takes to become the window.
const GROW_MS: u64 = 760;
/// The pause before Quill greets, once it has woken up.
const GREET_MS: u64 = 420;
/// Frames of the sample meeting's voice.
const WAVE: Duration = Duration::from_millis(33);

/// The soft shadow of what floats over the landscape.
fn card_shadow(t: &Tokens) -> Vec<BoxShadow> {
    // (the ink of the light theme's shadow is its text's, not black)
    let dark = t.appearance == Appearance::Dark;
    let ink = if dark { gpui::black() } else { t.text };
    let one = |a, y, blur| BoxShadow { color: ink.opacity(a), offset: point(px(0.), px(y)), blur_radius: px(blur), spread_radius: px(0.), inset: false };
    if dark { vec![one(0.5, 24., 35.), one(0.3, 2., 4.)] } else { vec![one(0.22, 24., 35.), one(0.1, 2., 4.)] }
}

/// What is at the right of a part.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Object {
    None,
    Notebook,
    App,
    Samples,
}

impl Part {
    fn object(self) -> Object {
        match self {
            Part::Welcome | Part::Hello => Object::None,
            Part::Look(_) => Object::App,
            Part::Meet(_) | Part::Quill(_) => Object::Samples,
            _ => Object::Notebook,
        }
    }

    /// The hour of the landscape: each step moves the day on.
    fn hour(self) -> f32 {
        match self {
            Part::Welcome => 5.2,
            Part::Hello => 5.8,
            Part::Import | Part::Resume => 6.1,
            Part::Name => 6.5,
            Part::Protection => 7.4,
            Part::Password => 7.7,
            Part::Key => 8.1,
            Part::Look(_) => 9.,
            Part::Device(_) => 9.8,
            Part::Cloud => 10.3,
            Part::Meet(_) => 10.8,
            Part::Quill(_) => 11.6,
            Part::Done => 12.5,
        }
    }

    fn has_card(self) -> bool {
        !matches!(self, Part::Welcome | Part::Hello)
    }
}

/// Where everything goes in a window of `w` x `h` (px).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    w: f32,
    h: f32,
    /// The composition: left edge and width.
    x0: f32,
    bw: f32,
    /// The card: left, width, and the tallest it may be.
    card_x: f32,
    card_w: f32,
    card_max: f32,
    /// On a phone the card is a sheet on the bottom edge, and Quill sits on it.
    sheet: bool,
    /// The object at the right: left and width.
    obj_x: f32,
    obj_w: f32,
}

/// Narrower than this the scene is a phone's.
const PHONE: f32 = 600.;
/// The round corners of its sheet.
const SHEET: f32 = 26.;

impl Layout {
    fn new(w: f32, h: f32) -> Self {
        // There is no room for the object: `beside` is false.
        if w < PHONE {
            return Self { w, h, x0: 0., bw: w, card_x: 0., card_w: w, card_max: (h - GUIDE - 30.).max(120.), sheet: true, obj_x: w, obj_w: 200. };
        }
        let small = w < 1100.;
        let card_w = if small { 396. } else { 430. };
        let bw = w.min(WIDEST);
        let x0 = (w - bw) / 2.;
        let card_x = x0 + if small { 28. } else { (bw * 0.055).max(44.) };
        let gap = if small { 24. } else { 48. };
        let obj_x = card_x + card_w + gap;
        Self { w, h, x0, bw, card_x, card_w, card_max: (h - GUIDE - 30.).max(120.), sheet: false, obj_x, obj_w: (x0 + bw - obj_x - gap).max(200.) }
    }

    /// There is room for the object beside the card.
    fn beside(&self) -> bool {
        self.obj_x < self.w
    }

    fn card_y(&self, card_h: f32) -> f32 {
        if self.sheet {
            return self.h - card_h;
        }
        ((self.h - card_h + GUIDE) / 2.).max(GUIDE + 14.)
    }

    /// Quill standing on the nearest hill: `share` of the composition from its left, `size` px.
    fn on_the_hill(&self, scene: hero::Scene, share: f32, size: f32) -> [f32; 3] {
        let x = self.x0 + self.bw * share;
        [x - size / 2., hero::ground(scene, self.w, self.h, x) - size * 0.86, size]
    }

    fn guide(&self, part: Part, scene: hero::Scene, card_h: f32) -> [f32; 3] {
        match part {
            _ if self.sheet => {
                // Sitting on its edge: in the middle and as big as the sky lets it while it introduces itself.
                let y = self.card_y(card_h);
                let size = if part.has_card() { GUIDE } else { (y * 0.62).clamp(GUIDE, 190.) };
                [if part.has_card() { 14. } else { (self.w - size) / 2. }, y - size * 0.87, size]
            }
            Part::Welcome => self.on_the_hill(scene, 0.8, if self.h < 660. { 112. } else { (self.h * 0.2).min(170.) }),
            Part::Hello => self.on_the_hill(scene, 0.2, 330f32.min(self.h * 0.42).min(self.bw * 0.28)),
            _ => [self.card_x + 10., self.card_y(card_h) - GUIDE * 0.9, GUIDE],
        }
    }

    /// How much the notebook is enlarged.
    fn desk(&self) -> f32 {
        1.25f32.min((self.h - 230.) / 370.).min(self.obj_w / 400.)
    }

    /// The small Folio: left, top, its own width and height, and scale.
    fn app(&self) -> [f32; 5] {
        let aw = self.obj_w.clamp(620., 860.);
        let k = self.obj_w / aw;
        let ah = (aw * 0.72).min((self.h - 80.) / k);
        [self.obj_x, (self.h - ah * k) / 2., aw, ah, k]
    }
}

/// The landscape, Quill and the object at the right.
pub struct Scene {
    state: SceneState,
    /// `set` was called at least once, and the first frame was drawn.
    told: bool,
    drawn: bool,
    line: SharedString,
    line_at: Instant,
    land: Entity<Backdrop>,
    small_land: Entity<Backdrop>,
    guide: Entity<Mascot>,
    /// Quill in the small Folio and in the sample conversation.
    small_guide: Entity<Mascot>,
    answering: Entity<Mascot>,
    notebook: Notebook,
    app: SmallApp,
    /// The small Folio shows a note, not Home.
    page_open: bool,
    /// Quill lives in the right-hand bar (its own preference, followed here).
    in_rail: bool,
    /// How much of the notebook, the small Folio and the samples is seen.
    shown: [Glide<1>; 3],
    samples_at: Instant,
    samples_key: String,
    samples_swap: usize,
    wave_from: Instant,
    waving: bool,
    card_h: Glide<1>,
    card_shown: Glide<1>,
    /// Counts the arrivals of text without a card (it fades in).
    free_epoch: usize,
    /// Height of the content, as it was last laid out.
    natural: Rc<Cell<f32>>,
    guide_at: Glide<3>,
    say_shown: Glide<1>,
    leaf: Glide<1>,
    tray: Glide<1>,
    window: (f32, f32),
    /// What the keyboard on the screen covers.
    under: f32,
    /// The small Folio is growing since then.
    leaving: Option<Instant>,
    app_at: Glide<5>,
}

impl Scene {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // The notebook's writing needs the fonts; they load while the welcome is read.
        crate::canvas_raster::warm_up();
        let now = Instant::now();
        let hour = Part::Welcome.hour();
        let guide = cx.new(|cx| {
            let mut m = Mascot::new(GUIDE);
            m.set_mode(Mode::Sleeping, cx);
            m
        });
        let z = Glide::new([0.]);
        Self {
            state: SceneState::default(),
            told: false,
            drawn: false,
            line: SharedString::default(),
            line_at: now,
            land: cx.new(|_| Backdrop::new(Place::Window, hour)),
            small_land: cx.new(|_| Backdrop::new(Place::Small, hour)),
            guide,
            small_guide: cx.new(|_| Mascot::new(37.)),
            answering: cx.new(|_| Mascot::new(30.)),
            notebook: Notebook::new(),
            app: SmallApp::new(),
            page_open: false,
            in_rail: false,
            shown: [z; 3],
            samples_at: now,
            samples_key: String::new(),
            samples_swap: 0,
            wave_from: now,
            waving: false,
            card_h: Glide::new([420.]),
            card_shown: z,
            free_epoch: 0,
            natural: Rc::new(Cell::new(0.)),
            guide_at: Glide::new([0.; 3]),
            say_shown: z,
            leaf: z,
            tray: z,
            window: (0., 0.),
            under: 0.,
            leaving: None,
            app_at: Glide::new([0.; 5]),
        }
    }

    /// The state changed (cheap to call with the same one).
    pub fn set(&mut self, state: SceneState, cx: &mut Context<Self>) {
        if self.told && state == self.state {
            return;
        }
        let first = !std::mem::replace(&mut self.told, true);
        let old = std::mem::replace(&mut self.state, state);
        let part = self.state.part;
        let moved = first || old.part != part;
        let now = Instant::now();

        // The small Folio shows a note while what is being chosen is only seen there.
        let (a, b) = (&old.settings, &self.state.settings);
        if let Part::Look(tab) = part {
            if moved {
                self.page_open = tab == 3;
            } else if a.format_bar != b.format_bar {
                self.page_open = true;
            } else if a.nav != b.nav || a.week_start != b.week_start || a.home != b.home {
                self.page_open = false;
            }
        }
        if moved && !part.has_card() {
            self.free_epoch += 1;
        }
        if part.object() == Object::Samples {
            let key = samples::key(&self.state);
            if first || old.part.object() != Object::Samples {
                (self.samples_at, self.samples_swap) = (now, 0);
            } else if key != self.samples_key {
                self.samples_swap += 1;
            }
            self.samples_key = key;
        }

        // Quill
        if moved && part == Part::Hello && self.state.skill.is_none() {
            let wait = if tokens(cx).reduce_motion { 0 } else { GREET_MS };
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(wait)).await;
                this.update(cx, |s, cx| {
                    if s.state.part == Part::Hello && s.state.skill.is_none() {
                        s.guide.update(cx, |m, cx| m.play(Gesture::Hello, cx));
                    }
                })
                .ok();
            })
            .detach();
        }
        let mode = match (part, self.state.skill) {
            (Part::Welcome, _) => Mode::Sleeping,
            (Part::Hello, Some(Skill::Find)) => Mode::Thinking,
            (Part::Hello, Some(Skill::Act)) => Mode::Writing,
            (Part::Hello, Some(Skill::Listen)) => Mode::Listening,
            (Part::Hello, _) => Mode::Idle,
            _ if self.state.password_focus && !self.state.password_shown => Mode::Shy,
            _ => Mode::Idle,
        };
        let recalls = part == Part::Hello && self.state.skill == Some(Skill::Remember) && old.skill != Some(Skill::Remember);
        self.guide.update(cx, |m, cx| {
            m.set_mode(mode, cx);
            if recalls {
                m.play(Gesture::Happy, cx);
            }
        });

        let home = &self.state.settings.home;
        let (scene, tint, motion, hour) = (home.scene, home.tint, home.motion, part.hour());
        for land in [&self.land, &self.small_land] {
            land.update(cx, |l, cx| l.show(scene, tint, hour, motion, first, cx));
        }
        cx.notify();
    }

    /// Quill says this, with a gesture. Replaces the line before.
    pub fn say(&mut self, line: impl Into<SharedString>, gesture: Option<Gesture>, cx: &mut Context<Self>) {
        self.line = line.into();
        self.line_at = Instant::now();
        if let Some(g) = gesture {
            self.guide.update(cx, |m, cx| m.play(g, cx));
        }
        cx.notify();
    }

    /// The end: the small Folio grows until it is the window and Quill goes to its corner. Returns how long
    /// it takes; the real one can then fade in over it. With «Reducir movimiento» nothing grows.
    #[allow(dead_code)]
    pub fn farewell(&mut self, cx: &mut Context<Self>) -> Duration {
        if tokens(cx).reduce_motion {
            return Duration::ZERO;
        }
        if self.leaving.is_none() {
            self.leaving = Some(Instant::now());
            self.page_open = false;
            self.guide.update(cx, |m, cx| {
                m.set_mode(Mode::Idle, cx);
                m.play(Gesture::Happy, cx);
            });
            cx.notify();
        }
        Duration::from_millis(GROW_MS + 140)
    }

    fn shown_name(&self) -> SharedString {
        let name = self.state.name.trim();
        if name.is_empty() { crate::onboarding::default_name().into() } else { SharedString::from(name.to_string()) }
    }

    fn facts(&self) -> Facts {
        let s = &self.state;
        let part = s.part;
        // From the key on, the notebook exists and is locked.
        let made = matches!(part, Part::Key | Part::Device(_) | Part::Cloud | Part::Done | Part::Resume);
        let strap = s.encrypted && !matches!(part, Part::Name | Part::Import);
        Facts {
            name: self.shown_name(),
            icon: crate::onboarding::icon_for(s.icon),
            note: match part {
                Part::Name | Part::Import => "",
                _ if !s.encrypted => folio_i18n::tr_static!("onb-scene-unencrypted"),
                _ if made || s.password_ok => folio_i18n::tr_static!("onb-scene-locked"),
                _ => "",
            },
            strap,
            shut: strap && (made || s.password_ok),
            sheet: part == Part::Key && s.key_sheet,
            fan: part == Part::Device(DevicePane::Copies) && s.copies,
            dates: notebook::copy_dates(s.copies_every_minutes),
            loose: part == Part::Protection && !s.encrypted,
        }
    }

    /// Give everything its place for this frame.
    fn arrange(&mut self, at: &Layout, still: bool, now: Instant) {
        fn go<const N: usize>(g: &mut Glide<N>, to: [f32; N], how: How, jump: bool, now: Instant) {
            if jump { g.jump(to) } else { g.go(to, how, now) }
        }
        let part = self.state.part;
        let first = !std::mem::replace(&mut self.drawn, true);
        // A window that changes size takes everything with it at once.
        let jump = still || first || self.window != (at.w, at.h);
        self.window = (at.w, at.h);
        let on = |b: bool| [if b { 1. } else { 0. }];
        let fade = out(if still { 90 } else { 260 });
        let leaving = self.leaving.is_some();

        // Until the content has been laid out once its height is not known: it does not grow from a guess.
        let natural = self.natural.get();
        let known = natural > 0.;
        let card_h = if known { natural.min(at.card_max) } else { self.card_h.at(now)[0] };
        let hidden = self.card_shown.at(now)[0] < 0.01;
        go(&mut self.card_h, [card_h], out(460), jump || hidden, now);
        let has_card = part.has_card() || at.sheet;
        let card = has_card && known && !leaving;
        go(&mut self.card_shown, on(card), fade, false, now);
        go(&mut self.say_shown, on(card && part.has_card() && !self.line.is_empty()), fade, false, now);

        let guide = if leaving { [at.w - 61., at.h - 62., 38.] } else { at.guide(part, self.state.settings.home.scene, card_h) };
        go(&mut self.guide_at, guide, hop(760), jump, now);

        let object = part.object();
        for (g, o) in self.shown.iter_mut().zip([Object::Notebook, Object::App, Object::Samples]) {
            go(g, on(if leaving { o == Object::App } else { object == o }), fade, false, now);
        }
        if object == Object::Notebook {
            let facts = self.facts();
            self.notebook.set(facts, still, now);
        }
        let device = matches!(part, Part::Device(_));
        go(&mut self.tray, on(device || part == Part::Cloud), out(if still { 90 } else { 620 }), false, now);
        go(&mut self.leaf, on(device && self.state.stays), spring(260), jump, now);

        if object == Object::App || leaving {
            self.app.set(&self.state.settings, self.in_rail, self.page_open && !leaving, still, now);
        }
        let app = if leaving { [0., 0., at.w, at.h, 1.] } else { at.app() };
        let away = self.shown[1].at(now)[0] < 0.01 && !leaving;
        go(&mut self.app_at, app, out(GROW_MS), jump || away, now);
    }

    fn moving(&self, now: Instant) -> bool {
        let lately = |at: Instant, ms: u64| now.saturating_duration_since(at) < Duration::from_millis(ms);
        self.shown.iter().chain([&self.card_h, &self.card_shown, &self.say_shown, &self.leaf, &self.tray]).any(|g| g.moving(now))
            || self.guide_at.moving(now)
            || self.app_at.moving(now)
            || self.notebook.moving(now)
            || self.app.moving(now)
            || lately(self.line_at, 240 + 26 * self.line.split(' ').count() as u64)
            || (self.state.part.object() == Object::Samples && lately(self.samples_at, 900))
            || self.leaving.is_some_and(|l| lately(l, GROW_MS + 200))
    }

    /// The whole window: landscape, object, Quill with its line, and `content` (the card of the step, or
    /// the free text of the welcome and of Quill's introduction) where `Part` puts it.
    pub fn compose(&mut self, content: AnyElement, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let t = &t;
        let now = Instant::now();
        let v = window.viewport_size();
        // (over the keyboard of a phone or a tablet)
        let part = self.state.part;
        self.under = if part.has_card() || f32::from(v.width) < PHONE { f32::from(folio_ui::touch::keyboard_height(window)) } else { 0. };
        let at = Layout::new(f32::from(v.width), f32::from(v.height) - self.under);

        let rail = crate::quill::prefs::get(cx).corner.in_rail;
        if rail != self.in_rail {
            self.in_rail = rail;
            self.page_open = matches!(part, Part::Look(_)) && self.drawn;
        }
        if self.guide.read(cx).mode() == Mode::Listening {
            // Nobody speaks here: a voice that rises and falls.
            let s = now.saturating_duration_since(self.wave_from).as_secs_f32();
            let level = 0.45 + 0.3 * (s * 5.1).sin() * (s * 1.7).sin() + 0.15 * (s * 11.3).sin();
            self.guide.update(cx, |m, _| m.set_level(level));
        }
        self.arrange(&at, t.reduce_motion, now);
        if self.moving(now) {
            window.request_animation_frame();
        }
        self.keep_waving(t.reduce_motion, window, cx);

        let grown = self.leaving.map_or(0., |l| since(l, 0, GROW_MS, Curve::Out, now));
        let mut root = div().id("onb-scene").size_full().relative().overflow_hidden().bg(t.bg_window);
        if grown < 1. {
            // Under a sheet it would not be seen: its land ends where the sheet begins.
            let high = if at.sheet && self.leaving.is_none() { at.card_y(self.card_h.at(now)[0]) + SHEET } else { f32::from(v.height) };
            #[cfg(target_arch = "wasm32")]
            {
                let c = self.land.read(cx).colors(t);
                crate::web::bars(c.sky.0, if at.sheet { t.surface } else { c.land[3] });
            }
            root = root.child(self.land.clone().cached(StyleRefinement::default().absolute().top_0().left_0().w_full().h(px(high.round()))));
        }
        let mut content = Some(content);
        if !part.has_card() && !at.sheet {
            root = root.children(content.take().map(|c| self.free(&at, part, c, t)));
        }
        if at.beside() {
            root = root.children(self.desk(&at, t, now, window, cx)).children(self.sample(&at, t, now));
        }
        let app = if at.beside() { self.small(grown, t, now, window, cx) } else { None };
        let card = content.map(|c| self.card(&at, c, t, now));
        if self.leaving.is_none() {
            root = root.children(app).children(card).children(self.bubble(&at, t, now));
        } else {
            // It covers the card, which fades where it was.
            root = root.children(card).children(app);
        }
        root.children(self.guide(grown, t, now, cx)).into_any_element()
    }

    /// The meeting's voice moves by its own slow clock while it is on screen.
    fn keep_waving(&mut self, still: bool, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = matches!(self.state.part, Part::Meet(_)) && !still && self.leaving.is_none() && window.is_window_active();
        if !wanted || self.waving {
            return;
        }
        self.waving = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(WAVE).await;
            this.update(cx, |s, cx| {
                s.waving = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Text without a card: in the middle for the welcome, at the right for Quill's introduction.
    fn free(&self, at: &Layout, part: Part, content: AnyElement, t: &Tokens) -> AnyElement {
        let id = replay_id("onb-free", self.free_epoch);
        if part == Part::Welcome {
            let top = if at.h < 660. { 40. } else if at.h < 860. { at.w * 0.055 } else { at.w * 0.11 };
            let col = div().w_full().flex().flex_col().items_center().child(content);
            return div().absolute().top_0().left_0().size_full().pt(px(top.min(at.h * 0.17))).px(px(40.)).child(fade_in(col, id, t)).into_any_element();
        }
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(40f32.max(at.w / 2. - 640.)))
            .w(px(600f32.min(at.w * 0.54)))
            .pb(px(at.bw * 0.09))
            .flex()
            .flex_col()
            .justify_center()
            .child(fade_in(div().w_full().child(content), id, t))
            .into_any_element()
    }

    /// The card of the step. Its height follows its content, up to what fits under Quill.
    fn card(&self, at: &Layout, content: AnyElement, t: &Tokens, now: Instant) -> AnyElement {
        let [shown] = self.card_shown.at(now);
        let [h] = self.card_h.at(now);
        let natural = self.natural.clone();
        let probe = canvas(
            move |b, window, _| {
                // (the border is outside what is measured)
                let h = f32::from(b.size.height) + 2.;
                if (natural.get() - h).abs() > 0.5 {
                    natural.set(h);
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let inner = div()
            .absolute()
            .top_0()
            .left_0()
            .w(px(at.card_w - 2.))
            .max_h(px(at.card_max - 2.))
            .flex()
            .flex_col()
            .child(div().id("onb-card-scroll").w_full().min_h_0().flex().flex_col().overflow_y_scroll().child(content))
            .child(probe);
        let y = at.card_y(h) + if t.reduce_motion { 0. } else { 18. * (1. - shown) };
        div()
            .id("onb-card")
            .absolute()
            .left(px(at.card_x.round()))
            .top(px(y.round()))
            .w(px(at.card_w))
            // (no landscape shows under it while it comes up)
            .h(px(if at.sheet { h + 18. } else { h }))
            .map(|d| if at.sheet { d.rounded_t(px(SHEET)) } else { d.rounded(px(18.)) })
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .shadow(card_shadow(t))
            .opacity(shown)
            .overflow_hidden()
            .child(inner)
            .into_any_element()
    }

    /// Quill's line, beside it and above the card.
    fn bubble(&self, at: &Layout, t: &Tokens, now: Instant) -> Option<AnyElement> {
        let [shown] = self.say_shown.at(now);
        if shown < 0.01 || self.line.is_empty() {
            return None;
        }
        // Word by word; the text is laid out whole from the beginning, so nothing jumps.
        let mut words = Vec::new();
        let mut from = 0;
        for (i, w) in self.line.split_inclusive(' ').enumerate() {
            let to = from + w.len();
            let v = if t.reduce_motion { since(self.line_at, 0, 90, Curve::Out, now) } else { since(self.line_at, i as u64 * 26, 240, Curve::Out, now) };
            if v < 1. {
                words.push((from..to, HighlightStyle { color: Some(t.text_strong.opacity(v)), ..Default::default() }));
            }
            from = to;
        }
        let bottom = at.card_y(self.card_h.at(now)[0]) - 12.;
        let shade = BoxShadow {
            color: gpui::black().opacity(if t.appearance == Appearance::Dark { 0.28 } else { 0.14 }),
            offset: point(px(0.), px(10.)),
            blur_radius: px(15.),
            spread_radius: px(0.),
            inset: false,
        };
        Some(
            div()
                .absolute()
                .left(px((at.card_x + GUIDE + 22.).round()))
                .when(at.sheet, |d| d.max_w(px(at.w - GUIDE - 34.)))
                .bottom(px((at.h + self.under - bottom).round()))
                .w(px(at.card_w - GUIDE - 22.))
                .px(px(15.))
                .py(px(10.))
                .rounded(px(16.))
                .rounded_bl(px(5.))
                .bg(t.surface_raised)
                .border_1()
                .border_color(t.border_strong)
                .shadow(vec![shade])
                .font_family(t.serif.clone())
                .text_size(t.text_body)
                .line_height(relative(1.4))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_strong)
                .opacity(shown)
                .child(StyledText::new(self.line.clone()).with_highlights(words))
                .into_any_element(),
        )
    }

    /// Quill, with the shade under it.
    fn guide(&self, grown: f32, t: &Tokens, now: Instant, cx: &mut Context<Self>) -> Option<AnyElement> {
        if grown >= 1. {
            return None;
        }
        let [x, y, size] = self.guide_at.at(now);
        let (from, to) = self.guide_at.ends();
        let largest = if self.guide_at.moving(now) { from[2].max(to[2]) } else { to[2] };
        self.guide.update(cx, |m, _| m.travel(size, largest));
        let shade = BoxShadow {
            color: gpui::black().opacity(if t.appearance == Appearance::Dark { 0.3 } else { 0.18 }),
            offset: point(px(0.), px(0.)),
            blur_radius: px(size * 0.035),
            spread_radius: px(size * 0.015),
            inset: false,
        };
        Some(
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .size(px(size))
                .child(div().absolute().left(px(size * 0.2)).top(px(size * 0.885)).w(px(size * 0.6)).h(px(size * 0.04)).rounded_full().shadow(vec![shade]))
                .child(self.guide.clone())
                .into_any_element(),
        )
    }

    /// The notebook, and the computer's bar under it.
    fn desk(&mut self, at: &Layout, t: &Tokens, now: Instant, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let [shown] = self.shown[0].at(now);
        if shown < 0.01 {
            return None;
        }
        let k = at.desk();
        let p = |v: f32| px(v * k);
        let book = self.notebook.element(k, t, now, window, cx);
        let ([tray], [leaf]) = (self.tray.at(now), self.leaf.at(now));
        let bar = (tray > 0.01).then(|| {
            // Folio pops up in it when it is there to stay.
            let icon = Icon::new(IconName::Leaf).size(p((8. + 8. * leaf).max(1.))).color(t.accent);
            let icon = div().w(p(18. * leaf.max(0.))).h(p(16.)).opacity(leaf.clamp(0., 1.)).flex().justify_center().items_center().child(div().relative().top(p(14. * (1. - leaf))).child(icon));
            let content = if self.state.part == Part::Cloud {
                let (icon, text) = match (self.state.cloud, self.state.cloud_account) {
                    (_, true) => (IconName::CloudCheck, folio_i18n::tr_static!("onb-scene-cloud-ready")),
                    (CloudPick::Here, _) => (IconName::Monitor, folio_i18n::tr_static!("onb-cloud-here")),
                    _ => (IconName::Cloud, folio_i18n::tr_static!("onb-title-cloud")),
                };
                let color = if icon == IconName::Monitor { t.text_muted } else { t.accent };
                let row = div().flex().items_center().gap(p(12.)).child(text).child(Icon::new(icon).size(p(16.)).color(color));
                fade_in(row, SharedString::from(format!("onb-tray-{text}")), t).into_any_element()
            } else {
                div().flex().items_center().gap(p(12.)).child(folio_i18n::tr_static!("onb-scene-your-computer")).child(icon).child("9:41").into_any_element()
            };
            let rise = if t.reduce_motion { 0. } else { 18. * (1. - tray) };
            div().absolute().left(p(notebook::W / 2. - 150.)).top(p(notebook::H + 34. + rise)).w(p(300.)).flex().justify_center().opacity(tray.clamp(0., 1.)).child(
                div()
                    .h(p(40.))
                    .px(p(16.))
                    .flex()
                    .items_center()
                    .gap(p(12.))
                    .rounded(p(12.))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.border)
                    .shadow(card_shadow(t))
                    .text_size(p(12.5))
                    .text_color(t.text_secondary)
                    .child(content),
            )
        });
        Some(self.right_side(at).opacity(shown).child(div().relative().flex_none().child(book).children(bar)).into_any_element())
    }

    /// The room for the object, which goes in its middle.
    fn right_side(&self, at: &Layout) -> Div {
        div().absolute().left(px(at.obj_x)).top(px(20.)).w(px(at.obj_w)).h(px(at.h - 40.)).flex().items_center().justify_center()
    }

    fn small(&mut self, grown: f32, t: &Tokens, now: Instant, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let [shown] = self.shown[1].at(now);
        if shown < 0.01 {
            return None;
        }
        let [x, y, w, h, k] = self.app_at.at(now);
        let radius = px(14. * k * (1. - grown));
        let corner = px((13. * k).round());
        self.small_land.update(cx, |l, cx| l.set_radius(corner, cx));
        let frame = small_app::Frame {
            w,
            k,
            grown,
            radius,
            name: self.shown_name(),
            icon: crate::onboarding::icon_for(self.state.icon),
            settings: &self.state.settings,
            land: &self.small_land,
            mascot: &self.small_guide,
            face: self.leaving.is_none() || grown >= 1.,
        };
        let el = self.app.element(frame, t, now, window, cx);
        Some(
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w * k))
                .h(px(h * k))
                .rounded(radius)
                .when(grown < 1., |d| d.border_1().border_color(t.border_strong).shadow(card_shadow(t)))
                .opacity(shown)
                .child(el)
                .into_any_element(),
        )
    }

    fn sample(&self, at: &Layout, t: &Tokens, now: Instant) -> Option<AnyElement> {
        let [shown] = self.shown[2].at(now);
        if shown < 0.01 || self.state.part.object() != Object::Samples {
            return None;
        }
        let time = now.saturating_duration_since(self.wave_from).as_secs_f32();
        let cards = samples::samples(&self.state, &self.answering, (self.samples_at, self.samples_swap), time, t, now);
        Some(self.right_side(at).opacity(shown).child(cards).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARTS: [Part; 17] = [
        Part::Welcome,
        Part::Hello,
        Part::Import,
        Part::Resume,
        Part::Name,
        Part::Protection,
        Part::Password,
        Part::Key,
        Part::Look(0),
        Part::Look(3),
        Part::Device(DevicePane::Copies),
        Part::Device(DevicePane::System),
        Part::Cloud,
        Part::Meet(0),
        Part::Meet(2),
        Part::Quill(1),
        Part::Done,
    ];

    #[test]
    fn everything_fits_from_the_smallest_window_to_a_wide_one() {
        for (w, h) in [(944., 561.), (960., 600.), (1099., 700.), (1280., 800.), (1920., 1040.), (3440., 1400.)] {
            let p = Layout::new(w, h);
            assert!(p.card_x >= 28. && p.card_x + p.card_w < p.obj_x, "{w}x{h}");
            assert!(p.obj_x + p.obj_w <= w - 20., "{w}x{h}: {p:?}");
            // The card, as tall as it may be, with Quill over it and its line at the side.
            let y = p.card_y(p.card_max);
            assert!(y >= GUIDE + 14. && y + p.card_max <= h, "{w}x{h}: {y}");
            for part in PARTS {
                for scene in hero::Scene::ALL {
                    let [x, y, size] = p.guide(part, scene, 480f32.min(p.card_max));
                    assert!(x >= 0. && y >= 0. && x + size <= w && y + size * 0.9 <= h, "{part:?} {w}x{h}: {x} {y} {size}");
                }
            }
            // The notebook with its bar, and the small Folio.
            let k = p.desk();
            assert!(k > 0.85 && (notebook::H / 2. + 76.) * k < h / 2., "{w}x{h}: {k}");
            let [ax, ay, aw, ah, ak] = p.app();
            assert!(ay >= 39. && ax + aw * ak <= w && ay + ah * ak <= h - 39., "{w}x{h}");
        }
    }

    #[test]
    fn on_a_phone_everything_is_over_the_sheet() {
        // (the last one, with the keyboard up)
        for (w, h) in [(360., 640.), (390., 664.), (412., 839.), (412., 500.)] {
            let p = Layout::new(w, h);
            for card in [200., p.card_max] {
                assert_eq!(p.card_y(card) + card, h);
                for part in PARTS {
                    let [x, y, size] = p.guide(part, hero::Scene::default(), card);
                    assert!(x >= 0. && x + size <= w && y >= 0. && y + size > p.card_y(card), "{part:?} {w}x{h}: {x} {y} {size}");
                }
            }
        }
    }

    #[test]
    fn the_day_only_moves_forward() {
        let order = [Part::Welcome, Part::Hello, Part::Import, Part::Name, Part::Protection, Part::Password, Part::Key, Part::Look(0), Part::Device(DevicePane::Copies), Part::Cloud, Part::Meet(0), Part::Quill(0), Part::Done];
        assert!(order.windows(2).all(|p| p[0].hour() < p[1].hour()));
    }
}
