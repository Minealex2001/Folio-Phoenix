//! «Buscar en la web con» (Ajustes › General, and the first use's «Buscador» tab): the engine the «Buscar en …»
//! buttons open a search with in the user's browser (`folio_web::engines::BrowserEngine`). Nothing is preselected:
//! the user picks it, like a browser's choice screen. SearXNG needs the address of the user's server
//! (`Settings::browser_search_server`). Folio only opens the results page in the browser; it never reads it.
//!
//! [`EnginePicker`] is the dropdown list, shared by Ajustes, the first use and Quill: a field that filters, the
//! sections Recomendados and Privacidad, and «Más buscadores», which opens Europa, Regionales and Con IA in place.
//! Each engine is listed once, in its first section. Keyboard: ↑ ↓, Intro, Esc.
//!
//! Motion: the list pops in and out (`floating_presence_passive`), «Más buscadores» slides its sections in and
//! out, the rows have animated hover and press (`folio_ui::tap`), the check and the chosen engine on the button
//! fade in, the SearXNG address fades in; «Reducir movimiento» shortens all of it through the tokens.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use folio_ui::forms::{SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{Edge, Presence, fade_in, present};
use folio_ui::prelude::*;
use folio_web::engines::{BrowserEngine, BrowserSection};
use gpui::prelude::*;
use gpui::{AnyElement, AppContext, Bounds, Context, Entity, EventEmitter, FontWeight, Global, ObjectFit, Pixels, Point, ScrollHandle, SharedString, Subscription, WeakEntity, Window, div, img, point, px};

use crate::field::{FieldEvent, TextField};
use crate::settings_view::SettingsView;

/// Fixed heights, so the keyboard can keep its row in sight.
const ROW_H: f32 = 30.;
const HEAD_H: f32 = 24.;
const LIST_H: f32 = 300.;
const LIST_PAD: f32 = 4.;
/// Width of the list.
pub const PICKER_W: f32 = 360.;

/// A search engine's logo (full colour, from folio-ui's assets) on a neutral tile, which is all that shows if the
/// file is missing.
pub fn logo(b: BrowserEngine, side: f32, t: &folio_ui::Tokens) -> gpui::Div {
    div()
        .flex_none()
        .size(px(side))
        .rounded(t.radius_md)
        .bg(t.surface_raised)
        .border_1()
        .border_color(t.border_subtle)
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .child(img(SharedString::from(b.logo())).size(px(side * 0.72)).object_fit(ObjectFit::Contain))
}

/// A tag as a tiny muted pill.
pub fn tag_pill(label: &'static str, t: &folio_ui::Tokens) -> gpui::Div {
    div().flex_none().px(px(5.)).rounded(t.radius_full).border_1().border_color(t.border_subtle).text_size(t.text_2xs).text_color(t.text_faint).whitespace_nowrap().child(label)
}

/// The engines shown at first sight (Recomendados and Privacidad), each once.
pub fn main_engines() -> Vec<BrowserEngine> {
    let mut out: Vec<BrowserEngine> = Vec::new();
    for s in BrowserSection::ALL.into_iter().filter(|s| s.main()) {
        for b in s.engines() {
            if !out.contains(b) {
                out.push(*b);
            }
        }
    }
    out
}

/// `main_engines` in a new random order (a choice screen shows no favourite).
pub fn shuffled_main() -> Vec<BrowserEngine> {
    use std::hash::{BuildHasher, Hasher};
    let mut v = main_engines();
    let mut seed = std::collections::hash_map::RandomState::new().build_hasher().finish() | 1;
    for i in (1..v.len()).rev() {
        // xorshift64
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        v.swap(i, (seed % (i as u64 + 1)) as usize);
    }
    v
}

/// Lower case without the accents a Spanish (or Vietnamese) name may have, for the filter.
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'ố' | 'ồ' | 'ơ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Row {
    Head(&'static str),
    Engine(BrowserEngine),
    More,
}

impl Row {
    fn height(self) -> f32 {
        if let Row::Head(_) = self { HEAD_H } else { ROW_H }
    }
}

/// The rows of the list: the main sections, «Más buscadores» and, if `more`, the others; with a filter, only the
/// matching engines (by name or tag).
fn rows(filter: &str, more: bool) -> Vec<Row> {
    let q = fold(filter.trim());
    if !q.is_empty() {
        return BrowserEngine::ALL.into_iter().filter(|b| fold(b.name()).contains(&q) || b.tags().iter().any(|t| fold(t.label()).contains(&q))).map(Row::Engine).collect();
    }
    let mut seen: Vec<BrowserEngine> = Vec::new();
    let mut out = Vec::new();
    let mut section = |s: BrowserSection, out: &mut Vec<Row>| {
        let new: Vec<_> = s.engines().iter().copied().filter(|b| !seen.contains(b)).collect();
        if !new.is_empty() {
            out.push(Row::Head(s.label()));
            seen.extend(&new);
            out.extend(new.into_iter().map(Row::Engine));
        }
    };
    for s in BrowserSection::ALL.into_iter().filter(|s| s.main()) {
        section(s, &mut out);
    }
    out.push(Row::More);
    if more {
        for s in BrowserSection::ALL.into_iter().filter(|s| !s.main()) {
            section(s, &mut out);
        }
    }
    out
}

/// Lives only under «Más buscadores».
fn only_in_more(b: BrowserEngine) -> bool {
    !main_engines().contains(&b)
}

/// What the picker tells its owner.
pub enum PickerEvent {
    Picked(BrowserEngine),
}

/// The dropdown list of engines. Render the entity anywhere (it floats; nothing shows while closed) and open it
/// with [`EnginePicker::open`] or [`EnginePicker::toggle`]; the choice comes as [`PickerEvent::Picked`] (the owner
/// saves it).
pub struct EnginePicker {
    presence: Presence,
    pos: Point<Pixels>,
    current: Option<BrowserEngine>,
    filter: Entity<TextField>,
    /// The filter's text (kept here so the rows can be worked out without the app).
    filter_value: String,
    more: Presence,
    /// The highlighted row (keyboard or pointer).
    hi: usize,
    scroll: ScrollHandle,
    /// When it last closed: the press on the trigger that closes it must not open it again.
    closed_at: Option<Instant>,
    _sub: Subscription,
}

impl EventEmitter<PickerEvent> for EnginePicker {}

impl EnginePicker {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| TextField::plain("browser-picker-filter", folio_i18n::tr_static!("shell-browser-filter-placeholder"), cx).icon(IconName::Search).compact().max_chars(40));
        let sub = cx.subscribe(&filter, |this: &mut Self, f, ev: &FieldEvent, cx| match ev {
            // (`open` clears the field: that queued event must not undo the row it put the highlight on)
            FieldEvent::Changed if f.read(cx).value() == this.filter_value => {}
            FieldEvent::Changed => {
                this.filter_value = f.read(cx).value().to_string();
                this.hi = this.first_selectable();
                this.scroll.set_offset(point(px(0.), px(0.)));
                cx.notify();
            }
            FieldEvent::Submit => this.activate(this.hi, cx),
            FieldEvent::Escape => this.close(cx),
        });
        Self { presence: Presence::new(false), pos: point(px(0.), px(0.)), current: None, filter, filter_value: String::new(), more: Presence::new(false), hi: 0, scroll: ScrollHandle::new(), closed_at: None, _sub: sub }
    }

    pub fn is_open(&self) -> bool {
        self.presence.is_open()
    }

    /// Its filter has the keyboard (an owner that takes the focus back after clicks must leave it there).
    pub fn has_focus(&self, window: &Window, cx: &gpui::App) -> bool {
        self.presence.is_open() && self.filter.read(cx).has_focus(window)
    }

    /// Open with its top-left corner at `at` (window coordinates), `current` checked.
    pub fn open(&mut self, at: Point<Pixels>, current: Option<BrowserEngine>, window: &mut Window, cx: &mut Context<Self>) {
        self.pos = at;
        self.current = current;
        self.filter.update(cx, |f, cx| f.clear(cx));
        self.filter_value.clear();
        // the chosen one is never hidden: if it lives under «Más buscadores», that opens too (without motion)
        self.more = Presence::new(current.is_some_and(only_in_more));
        let rows = self.rows();
        self.hi = current.and_then(|c| rows.iter().position(|r| *r == Row::Engine(c))).unwrap_or_else(|| self.first_selectable());
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.reveal();
        let hold = tokens(cx).motion_base;
        self.presence.set(true, hold, cx);
        self.filter.update(cx, |f, cx| f.focus(window, cx));
        cx.notify();
    }

    /// For a trigger: open under `anchor` (its bounds; the list's right edge on the trigger's when `right`), or close.
    pub fn toggle(&mut self, anchor: Bounds<Pixels>, right: bool, current: Option<BrowserEngine>, window: &mut Window, cx: &mut Context<Self>) {
        if self.presence.is_open() {
            self.close(cx);
            return;
        }
        // the press on the trigger already closed it (a press outside the list)
        if self.closed_at.is_some_and(|c| c.elapsed() < Duration::from_millis(250)) {
            return;
        }
        let x = if right { anchor.origin.x + anchor.size.width - px(PICKER_W) } else { anchor.origin.x };
        self.open(point(x, anchor.origin.y + anchor.size.height + px(4.)), current, window, cx);
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.presence.is_open() {
            return;
        }
        self.closed_at = Some(Instant::now());
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
    }

    fn rows(&self) -> Vec<Row> {
        rows(&self.filter_value, self.more.is_open())
    }

    fn first_selectable(&self) -> usize {
        self.rows().iter().position(|r| !matches!(r, Row::Head(_))).unwrap_or(0)
    }

    /// Keep the highlighted row in sight.
    fn reveal(&mut self) {
        let rows = self.rows();
        let Some(row) = rows.get(self.hi) else { return };
        let top = LIST_PAD + rows[..self.hi].iter().map(|r| r.height()).sum::<f32>();
        let bottom = top + row.height();
        let seen = -f32::from(self.scroll.offset().y);
        let to = if top < seen + LIST_PAD {
            (top - LIST_PAD).max(0.)
        } else if bottom > seen + LIST_H - LIST_PAD {
            bottom - LIST_H + LIST_PAD
        } else {
            return;
        };
        self.scroll.set_offset(point(px(0.), px(-to)));
    }

    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let rows = self.rows();
        let mut i = self.hi;
        loop {
            let next = if down { i + 1 } else { i.wrapping_sub(1) };
            match rows.get(next) {
                Some(Row::Head(_)) => i = next,
                Some(_) => {
                    self.hi = next;
                    break;
                }
                None => break,
            }
        }
        self.reveal();
        cx.notify();
    }

    fn activate(&mut self, ix: usize, cx: &mut Context<Self>) {
        match self.rows().get(ix).copied() {
            Some(Row::Engine(b)) => {
                self.current = Some(b);
                cx.emit(PickerEvent::Picked(b));
                self.close(cx);
            }
            Some(Row::More) => {
                let hold = tokens(cx).motion_base;
                self.more.toggle(hold, cx);
                self.hi = ix;
                cx.notify();
            }
            _ => {}
        }
    }

    fn engine_row(&self, ix: usize, b: BrowserEngine, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let on = self.current == Some(b);
        let lit = ix == self.hi;
        folio_ui::tap(SharedString::from(format!("browser-pick-{}", b.id())))
            .flex_none()
            .h(px(ROW_H))
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_2)
            .rounded(t.radius_sm)
            .cursor_pointer()
            .when(on, |d| d.bg(t.accent_soft))
            .when(lit && !on, |d| d.bg(t.surface_raised_hover))
            .child(img(SharedString::from(b.logo())).flex_none().size(px(18.)).object_fit(ObjectFit::Contain))
            .child(div().flex_none().text_size(t.text_sm).text_color(if on { t.text_strong } else { t.text }).whitespace_nowrap().child(b.name()))
            .child(div().flex_1().min_w_0().overflow_hidden().flex().items_center().gap(t.space_1).children(b.tags().iter().map(|tag| tag_pill(tag.label(), t))))
            .children(on.then(|| fade_in(div().flex_none().child(Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)), SharedString::from(format!("browser-pick-on-{}", b.id())), t)))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                if *over && this.hi != ix {
                    this.hi = ix;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.activate(ix, cx)))
            .into_any_element()
    }

    fn head_row(label: &'static str, t: &folio_ui::Tokens) -> AnyElement {
        div().flex_none().h(px(HEAD_H)).flex().items_end().px(t.space_2).pb(t.space_0_5).text_size(t.text_2xs).font_weight(FontWeight::SEMIBOLD).text_color(t.text_faint).child(label.to_uppercase()).into_any_element()
    }

    fn more_row(&self, ix: usize, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let open = self.more.is_open();
        let hidden = self.current.filter(|c| !open && only_in_more(*c));
        folio_ui::tap("browser-pick-more")
            .flex_none()
            .h(px(ROW_H))
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .px(t.space_2)
            .rounded(t.radius_sm)
            .cursor_pointer()
            .when(ix == self.hi, |d| d.bg(t.surface_raised_hover))
            .text_size(t.text_sm)
            .text_color(t.text_secondary)
            .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size(t.icon_sm).color(t.text_muted))
            .child(folio_i18n::tr_static!("shell-browser-more"))
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child(match hidden {
                Some(c) => folio_i18n::tr!("shell-browser-chosen", name = c.name()),
                None => folio_i18n::tr_static!("shell-browser-more-summary").into(),
            }))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                if *over && this.hi != ix {
                    this.hi = ix;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.activate(ix, cx)))
            .into_any_element()
    }
}

impl Render for EnginePicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        let t = tokens(cx).clone();
        // while «Más buscadores» closes, its sections stay for their way out
        let shown = rows(&self.filter_value, self.more.mounted());
        let split = shown.iter().position(|r| *r == Row::More).map(|i| i + 1).unwrap_or(shown.len());
        let mut list = div().id("browser-pick-list").flex().flex_col().max_h(px(LIST_H)).overflow_y_scroll().track_scroll(&self.scroll).p(px(LIST_PAD));
        let draw = |this: &Self, ix: usize, r: Row, cx: &mut Context<Self>| match r {
            Row::Head(l) => Self::head_row(l, &t),
            Row::Engine(b) => this.engine_row(ix, b, &t, cx),
            Row::More => this.more_row(ix, &t, cx),
        };
        for (ix, r) in shown[..split].iter().enumerate() {
            list = list.child(draw(self, ix, *r, cx));
        }
        if split < shown.len() || self.more.mounted() {
            let mut rest = div().flex_none().flex().flex_col();
            for (ix, r) in shown.iter().enumerate().skip(split) {
                rest = rest.child(draw(self, ix, *r, cx));
            }
            if let Some(el) = present(&self.more, rest, "browser-pick-more-list", &t, Edge::Top, px(6.), cx) {
                list = list.child(el);
            }
        }
        if shown.is_empty() {
            list = list.child(div().flex_none().h(px(ROW_H)).flex().items_center().px(t.space_2).text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("shell-browser-none-found")));
        }
        let note: SharedString = match shown.get(self.hi) {
            Some(Row::Engine(b)) => b.note().into(),
            Some(Row::More) => folio_i18n::tr_static!("shell-browser-more-note").into(),
            _ => "".into(),
        };
        let foot = div()
            .flex_none()
            .h(px(30.))
            .flex()
            .items_center()
            .px(t.space_3)
            .border_t_1()
            .border_color(t.border_subtle)
            .text_size(t.text_xs)
            .text_color(t.text_faint)
            .child(div().min_w_0().truncate().child(note));
        let card = div()
            .capture_any_mouse_down(|_, w, _| w.prevent_default())
            .capture_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| match ev.keystroke.key.as_str() {
                "up" | "down" => {
                    this.step(ev.keystroke.key == "down", cx);
                    cx.stop_propagation();
                }
                _ => {}
            }))
            .child(
                folio_ui::overlays::Popover::new()
                    .width(px(PICKER_W))
                    .padding(px(0.))
                    .child(div().flex_none().p(t.space_2).border_b_1().border_color(t.border_subtle).child(self.filter.clone()))
                    .child(list)
                    .child(foot),
            );
        let me = cx.entity().downgrade();
        folio_ui::overlays::floating_presence_passive(self.pos, card, &self.presence, move |_, cx| {
            me.update(cx, |this, cx| this.close(cx)).ok();
        })
        .unwrap_or_else(|| div().into_any_element())
    }
}

/// Where a trigger was last drawn (the list opens under it).
pub fn spot(at: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    gpui::canvas(move |b, _, _| at.set(b), |_, _, _, _| {}).absolute().size_full()
}

// ---------------------------------------------------------------------------------------------------------------
// Ajustes › General

pub struct BrowserSearch {
    view: WeakEntity<SettingsView>,
    f_server: Entity<TextField>,
    picker: Entity<EnginePicker>,
    at: Rc<Cell<Bounds<Pixels>>>,
    _subs: Vec<Subscription>,
}

struct Pane(Entity<BrowserSearch>);
impl Global for Pane {}

/// The section for Ajustes › General (made once, then kept).
pub fn section(server: Option<String>, cx: &mut Context<SettingsView>) -> AnyElement {
    let weak = cx.entity().downgrade();
    // Ajustes is made anew each time it opens: the kept pane must save into this one, not the closed one.
    if let Some(p) = cx.try_global::<Pane>().map(|p| p.0.clone()) {
        p.update(cx, |p, _| p.view = weak);
        return p.into_any_element();
    }
    let server = server.unwrap_or_default();
    let pane = cx.new(|cx| {
        let f_server = cx.new(|cx| TextField::plain("set-browser-server", "https://searx.example.org", cx).max_chars(400));
        f_server.update(cx, |f, cx| f.set_value(&server, cx));
        let picker = cx.new(EnginePicker::new);
        let subs = vec![
            cx.subscribe(&f_server, |this: &mut BrowserSearch, _, ev: &FieldEvent, cx| {
                if matches!(ev, FieldEvent::Submit | FieldEvent::Changed) {
                    this.save_server(cx);
                }
            }),
            cx.subscribe(&picker, |this: &mut BrowserSearch, _, ev: &PickerEvent, cx| {
                let PickerEvent::Picked(b) = ev;
                this.pick(*b, cx);
            }),
        ];
        BrowserSearch { view: weak, f_server, picker, at: Rc::default(), _subs: subs }
    });
    cx.set_global(Pane(pane.clone()));
    pane.into_any_element()
}

impl BrowserSearch {
    fn save_server(&mut self, cx: &mut Context<Self>) {
        let v = self.f_server.read(cx).value().trim().to_string();
        let v = (!v.is_empty()).then_some(v);
        if let Some(view) = self.view.upgrade() {
            view.update(cx, |s, cx| {
                if s.settings.browser_search_server != v {
                    s.change(|st| st.browser_search_server = v, cx);
                }
            });
        }
    }

    fn pick(&mut self, b: BrowserEngine, cx: &mut Context<Self>) {
        crate::diag::info("settings: browser search engine chosen", &[("engine", b.id().into())]);
        if let Some(view) = self.view.upgrade() {
            view.update(cx, |s, cx| s.change(|st| st.browser_search = Some(b.id().to_string()), cx));
        }
        cx.notify();
    }
}

/// The select button: logo and name of `current` (or «Elegir…») and a chevron.
pub fn trigger(id: &'static str, current: Option<BrowserEngine>, open: bool, at: Rc<Cell<Bounds<Pixels>>>, t: &folio_ui::Tokens) -> folio_ui::Tap {
    let shown = match current {
        Some(b) => fade_in(div().flex().flex_1().min_w_0().items_center().gap(t.space_2).child(img(SharedString::from(b.logo())).flex_none().size(px(16.)).object_fit(ObjectFit::Contain)).child(div().min_w_0().truncate().child(b.name())), SharedString::from(format!("{id}-{}", b.id())), t).into_any_element(),
        None => div().flex_1().text_color(t.text_muted).child(folio_i18n::tr_static!("shell-browser-choose")).into_any_element(),
    };
    folio_ui::tap(SharedString::from(id))
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(t.space_1_5)
        .w(px(200.))
        .h(px(30.))
        .px(t.space_2)
        .rounded(t.radius_md)
        .border_1()
        .border_color(if open { t.accent_border } else { t.border })
        .bg(if open { t.surface_hover } else { t.bg_content })
        .cursor_pointer()
        .hover(|s| s.bg(t.surface_hover))
        .text_size(t.text_sm)
        .text_color(t.text)
        .child(spot(at))
        .child(shown)
        .child(Icon::new(if open { IconName::ChevronUp } else { IconName::ChevronDown }).size(t.icon_xs).color(t.text_faint))
}

/// The SearXNG address field with its line and, if it is not http(s), the warning.
pub fn server_block(id: &'static str, field: Entity<TextField>, server: Option<&str>, t: &folio_ui::Tokens) -> impl IntoElement {
    let ok = BrowserEngine::Searxng.url("Folio", server).is_some();
    fade_in(
        div()
            .flex()
            .flex_col()
            .gap(t.space_1)
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr_static!("shell-browser-server-address")))
            .child(div().max_w(px(420.)).child(field))
            .when(!ok, |d| d.child(div().text_size(t.text_xs).text_color(t.warning).child(folio_i18n::tr_static!("shell-browser-server-invalid")))),
        id,
        t,
    )
}

impl Render for BrowserSearch {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let settings = self.view.upgrade().map(|v| v.read(cx).settings.clone()).unwrap_or_default();
        let current = settings.browser_engine();
        let open = self.picker.read(cx).is_open();
        let (picker, at) = (self.picker.clone(), self.at.clone());
        let button = trigger("set-browser-pick", current, open, self.at.clone(), &t).on_click(move |_, w, cx| {
            let b = at.get();
            picker.update(cx, |p, cx| p.toggle(b, true, current, w, cx));
        });
        let mut row = SettingsRow::new(folio_i18n::tr_static!("shell-browser-row-title"))
            .description(folio_i18n::tr_static!("shell-browser-row-detail"))
            .control(div().child(button).child(self.picker.clone()));
        if current.is_some_and(|b| b.needs_url()) {
            row = row.below(server_block("set-browser-server-in", self.f_server.clone(), settings.browser_search_server.as_deref(), &t));
        }
        SettingsSection::new(folio_i18n::tr_static!("shell-browser-section")).child(SettingsGroup::new().row(row))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_engine_is_listed_once_and_the_filter_finds_them() {
        let all = rows("", true);
        let engines: Vec<_> = all.iter().filter_map(|r| if let Row::Engine(b) = r { Some(*b) } else { None }).collect();
        assert_eq!(engines.len(), BrowserEngine::ALL.len());
        assert!(BrowserEngine::ALL.iter().all(|b| engines.contains(b)));
        let closed = rows("", false);
        assert_eq!(closed.last(), Some(&Row::More));
        assert_eq!(closed.iter().filter(|r| matches!(r, Row::Engine(_))).count(), main_engines().len());
        assert_eq!(rows("coc", false), vec![Row::Engine(BrowserEngine::CocCoc)]);
        assert_eq!(rows("responde", false).len(), 5);
        let mut s = shuffled_main();
        s.sort_by_key(|b| b.id());
        let mut m = main_engines();
        m.sort_by_key(|b| b.id());
        assert_eq!(s, m);
    }
}
