//! The scene on its own, with filler where the steps go (debug builds only).
//!
//! `FOLIO_TEST_ONB_SCENE=<part>[:<tab>]` opens on a part: welcome, hello, import, name, protection, password,
//! key, look, device, cloud, meet, quill, done. Then, with the keyboard: right and left go through the parts, the
//! digits choose a tab (or a skill), and a letter changes something of the part:
//! `n` name, `e` encryption, `p` the password has the focus, `o` it is good, `t` theme, `a` accent, `s` scene,
//! `c` colours, `f` title font, `l` navigation, `b` format bar, `r` Quill in the bar, `v` how often copies are
//! made, `k` Folio stays, `g` language, `u` rule, `m` reduce motion, `w` the end.

use folio_ui::prelude::*;
use folio_ui::{TitleFont, hero, tokens};
use gpui::prelude::*;
use gpui::{App, Context, Entity, FocusHandle, FontWeight, KeyDownEvent, Render, Window, div, px};

use super::{Act, DevicePane, Part, Rule, Scene, SceneState, Skill};
use crate::prefs::{Accent, AppearancePref, FormatBar, Settings};
use crate::quill::mascot::Gesture;

pub struct Preview {
    scene: Entity<Scene>,
    state: SceneState,
    tab: usize,
    tall: bool,
    focus: FocusHandle,
}

const ORDER: [&str; 13] = ["welcome", "hello", "import", "name", "protection", "password", "key", "look", "device", "cloud", "meet", "quill", "done"];

fn part(name: &str, tab: usize) -> Part {
    match name {
        "hello" => Part::Hello,
        "import" => Part::Import,
        "name" => Part::Name,
        "protection" => Part::Protection,
        "password" => Part::Password,
        "key" => Part::Key,
        "look" => Part::Look(tab),
        "device" => Part::Device([DevicePane::Copies, DevicePane::Lock, DevicePane::System, DevicePane::Search][tab.min(3)]),
        "cloud" => Part::Cloud,
        "meet" => Part::Meet(tab),
        "quill" => Part::Quill(tab),
        "done" => Part::Done,
        _ => Part::Welcome,
    }
}

fn name_of(p: Part) -> &'static str {
    match p {
        Part::Welcome | Part::Resume => "welcome",
        Part::Hello => "hello",
        Part::Import => "import",
        Part::Name => "name",
        Part::Protection => "protection",
        Part::Password => "password",
        Part::Key => "key",
        Part::Look(_) => "look",
        Part::Device(_) => "device",
        Part::Cloud => "cloud",
        Part::Meet(_) => "meet",
        Part::Quill(_) => "quill",
        Part::Done => "done",
    }
}

fn line(p: Part) -> &'static str {
    match p {
        Part::Import => "¡No empezamos de cero, entonces! ¿De dónde vienes?",
        Part::Name => "Lo primero: ¿cómo se llama? Lo voy escribiendo en la tapa.",
        Part::Protection => "Yo le pondría candado. Pero decides tú.",
        Part::Password => "Elige una que recuerdes. Yo cierro los ojos, palabra.",
        Part::Key => "Esto es importante: si un día olvidas la contraseña, esta clave abre tu libreta.",
        Part::Look(_) => "Ahora lo divertido. Toca lo que quieras, que a la derecha se ve al momento.",
        Part::Device(_) => "Vamos a dejarlo todo a salvo. Con copias duermo más tranquilo.",
        Part::Cloud => "¿Tienes más de un equipo?",
        Part::Meet(_) => "Yo tomo nota mientras hablas. Dime cómo, o lo dejamos para otro día.",
        Part::Quill(_) => "Y ahora, yo. ¿Con qué quieres que piense?",
        _ => "",
    }
}

fn next<T: Copy + PartialEq>(all: &[T], now: T) -> T {
    let i = all.iter().position(|x| *x == now).unwrap_or(0);
    all[(i + 1) % all.len()]
}

#[derive(Default)]
struct Open(Option<Entity<Preview>>);
impl gpui::Global for Open {}

/// The preview asked for, if any, over the whole window.
pub fn overlay(window: &mut Window, cx: &mut App) -> Option<Entity<Preview>> {
    let v = std::env::var("FOLIO_TEST_ONB_SCENE").ok()?;
    if let Some(open) = cx.default_global::<Open>().0.clone() {
        return Some(open);
    }
    let (name, tab) = v.split_once(':').unwrap_or((v.as_str(), "0"));
    let (name, tab) = (name.to_string(), tab.parse().unwrap_or(0));
    let settings = cx.try_global::<crate::prefs::PrefsGlobal>().map(|g| g.0.clone()).unwrap_or_default();
    let view = cx.new(|cx| {
        let state = SceneState {
            part: part(&name, tab),
            settings,
            name: "Cuaderno de Marta".into(),
            icon: "leaf",
            encrypted: true,
            key_sheet: true,
            copies: true,
            copies_every_minutes: 1440,
            stays: true,
            meeting_model: "Whisper Small".into(),
            meeting_language: "auto".into(),
            meeting_speakers: true,
            meeting_keep: "El audio se borra a los 90 días; el texto se queda".into(),
            meeting_detect: true,
            meeting_float: true,
            brain_label: "En este equipo · Qwen3.5 4B".into(),
            learn_notes: true,
            learn_meetings: true,
            learn_chats: true,
            ..Default::default()
        };
        Preview { scene: cx.new(Scene::new), state, tab, tall: false, focus: cx.focus_handle() }
    });
    view.update(cx, |v, cx| {
        v.tell(true, cx);
        window.focus(&v.focus, cx);
    });
    cx.set_global(Open(Some(view.clone())));
    Some(view)
}

impl Preview {
    fn tell(&mut self, speak: bool, cx: &mut Context<Self>) {
        let (state, text) = (self.state.clone(), line(self.state.part));
        self.scene.update(cx, |s, cx| {
            s.set(state, cx);
            if speak {
                s.say(text, None, cx);
            }
        });
        cx.notify();
    }

    fn apply(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        change(&mut self.state.settings);
        let s = self.state.settings.clone();
        s.apply(folio_ui::Appearance::Dark, cx);
        cx.set_global(crate::prefs::PrefsGlobal(s));
    }

    fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let mut speak = false;
        match ev.keystroke.key.as_str() {
            k @ ("right" | "left") => {
                let i = ORDER.iter().position(|n| *n == name_of(self.state.part)).unwrap_or(0);
                let i = if k == "right" { (i + 1) % ORDER.len() } else { (i + ORDER.len() - 1) % ORDER.len() };
                (self.tab, self.state.skill, speak) = (0, None, true);
                self.state.part = part(ORDER[i], 0);
            }
            d @ ("0" | "1" | "2" | "3" | "4") => {
                let n: usize = d.parse().unwrap_or(0);
                self.tab = n;
                if self.state.part == Part::Hello {
                    self.state.skill = [None, Some(Skill::Find), Some(Skill::Remember), Some(Skill::Act), Some(Skill::Listen)][n];
                } else {
                    self.state.part = part(name_of(self.state.part), n);
                }
            }
            "n" => self.state.name = next(&["Cuaderno de Marta", "Cuaderno de viaje", "Diario", "Electroencefalografía"], &*self.state.name.clone()).into(),
            "i" => self.state.icon = next(&["leaf", "book-open", "star", "rocket"], self.state.icon),
            "e" => self.state.encrypted = !self.state.encrypted,
            "p" => self.state.password_focus = !self.state.password_focus,
            "o" => {
                self.state.password_ok = !self.state.password_ok;
                self.scene.update(cx, |s, cx| s.say("Cerrada. Buena contraseña.", Some(Gesture::Happy), cx));
            }
            "t" => self.apply(|s| s.appearance = if s.appearance == AppearancePref::Light { AppearancePref::Dark } else { AppearancePref::Light }, cx),
            "a" => self.apply(|s| s.accent = next(&Accent::ALL, s.accent), cx),
            "s" => self.apply(|s| s.home.scene = next(&hero::Scene::ALL, s.home.scene), cx),
            "c" => self.apply(|s| s.home.tint = next(&hero::Tint::ALL, s.home.tint), cx),
            "f" => self.apply(|s| s.title_font = if s.title_font == TitleFont::Serif { TitleFont::Sans } else { TitleFont::Serif }, cx),
            "l" => self.apply(|s| s.nav = if s.nav == NavLayout::List { NavLayout::Row } else { NavLayout::List }, cx),
            "b" => self.apply(|s| s.format_bar = next(&FormatBar::ALL, s.format_bar), cx),
            "r" => {
                crate::quill::prefs::update(cx, |q| q.corner.in_rail = !q.corner.in_rail);
            }
            "v" => self.state.copies_every_minutes = next(&[360, 1440, 10_080], self.state.copies_every_minutes),
            "k" => self.state.stays = !self.state.stays,
            "g" => self.state.meeting_language = next(&["auto", "ca", "en", "fr"], &*self.state.meeting_language.clone()).into(),
            "u" => {
                self.state.rule = next(&[Rule::Ask, Rule::Always, Rule::Never], self.state.rule);
                self.state.act = next(&[Act::Create, Act::Edit, Act::Tasks, Act::Organise], self.state.act);
            }
            "m" => self.apply(|s| s.reduce_motion = !s.reduce_motion, cx),
            "h" => self.tall = !self.tall,
            "w" => {
                self.scene.update(cx, |s, cx| s.farewell(cx));
            }
            _ => return,
        }
        self.tell(speak, cx);
    }

    /// Something as large as what a step puts there.
    fn filler(&self, t: &Tokens) -> gpui::Div {
        let p = self.state.part;
        let title = |text: &'static str, size: f32| div().font_family(t.serif.clone()).text_size(px(size)).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(text);
        match p {
            Part::Welcome => div().flex().flex_col().items_center().gap(px(16.)).child(title("Bienvenido a Folio", 54.)).child("Un sitio tranquilo para lo que piensas."),
            Part::Hello => div().flex().flex_col().gap(px(14.)).child(title("Hola, soy Quill", 48.)).child("Vivo en tu libreta y te echo una mano con ella."),
            _ => div()
                .px(px(22.))
                .py(px(20.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(title(name_of(p), 25.))
                .children((0..if self.tall { 12 } else { 4 + self.tab * 2 }).map(|_| div().h(px(40.)).rounded(px(11.)).bg(t.bg_content).border_1().border_color(t.border_strong))),
        }
    }
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let content = self.filler(&t).into_any_element();
        let el = self.scene.update(cx, |s, cx| s.compose(content, window, cx));
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .font_family(t.sans.clone())
            .text_size(t.text_md)
            .text_color(t.text)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| this.key(ev, cx)))
            .child(el)
    }
}
