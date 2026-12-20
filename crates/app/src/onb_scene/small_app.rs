//! Folio in small, at the right of «Hazlo tuyo»: it wears every choice as it is made. At the end it is the
//! one that grows until it is the window. GPUI cannot scale an element, so everything here is laid out
//! with its sizes multiplied.

use std::time::Instant;

use folio_ui::prelude::*;
use folio_ui::{TitleFont, mix};
use gpui::prelude::*;
use gpui::{AnyElement, Div, Entity, FontWeight, HighlightStyle, Pixels, SharedString, StyleRefinement, StyledText, Window, div, px, relative};

use super::backdrop::Backdrop;
use super::glide::{Glide, How, lerp, out, spring};
use super::notebook::Measure;
use crate::prefs::{FormatBar, Settings};
use crate::quill::mascot::Mascot;

pub struct SmallApp {
    /// The navigation as a list (0 a row).
    list: Glide<1>,
    /// A note is open (0 Home).
    page: Glide<1>,
    top_bar: Glide<1>,
    float_bar: Glide<1>,
    /// Quill: from the right, from the bottom, side.
    quill: Glide<3>,
    ready: bool,
}

/// What it is drawn with in this frame.
pub struct Frame<'a> {
    /// Its width, in its own units, and the scale.
    pub w: f32,
    pub k: f32,
    /// How far it is from being the window (1).
    pub grown: f32,
    pub radius: Pixels,
    pub name: SharedString,
    pub icon: IconName,
    pub settings: &'a Settings,
    pub land: &'a Entity<Backdrop>,
    pub mascot: &'a Entity<Mascot>,
    /// Quill's button shows its face (at the end, only once the guide has reached it).
    pub face: bool,
}

fn nav_items() -> [(IconName, &'static str); 4] {
    [
        (IconName::House, folio_i18n::tr_static!("onb-scene-nav-home")),
        (IconName::SquareCheck, folio_i18n::tr_static!("onb-scene-nav-tasks")),
        (IconName::Calendar, folio_i18n::tr_static!("onb-scene-nav-calendar")),
        (IconName::Video, folio_i18n::tr_static!("onb-scene-nav-meetings")),
    ]
}

/// The sample note of the small Folio.
fn note() -> &'static str {
    folio_i18n::tr_static!("onb-scene-note")
}

/// The words of the note the format bar floats under (byte range).
fn marked() -> (usize, usize) {
    let words = folio_i18n::tr_static!("onb-scene-note-marked");
    let at = note().find(words).unwrap_or(0);
    (at, at + words.len())
}

impl SmallApp {
    pub fn new() -> Self {
        let z = Glide::new([0.]);
        Self { list: z, page: z, top_bar: z, float_bar: Glide::new([1.]), quill: Glide::new([16., 16., 52.]), ready: false }
    }

    pub fn set(&mut self, s: &Settings, rail: bool, page: bool, still: bool, now: Instant) {
        let jump = still || !self.ready;
        self.ready = true;
        let go = |g: &mut Glide<1>, on: bool, how: How| {
            let to = [if on { 1. } else { 0. }];
            if jump { g.jump(to) } else { g.go(to, how, now) }
        };
        go(&mut self.list, s.nav == NavLayout::List, out(420));
        go(&mut self.page, page, out(260));
        go(&mut self.top_bar, s.format_bar != FormatBar::Float, out(260));
        go(&mut self.float_bar, s.format_bar != FormatBar::Top, spring(260));
        let at = match (page, rail) {
            (false, _) => [16., 16., 52.],
            (true, false) => [60., 16., 52.],
            (true, true) => [5., 10., 34.],
        };
        if jump { self.quill.jump(at) } else { self.quill.go(at, spring(480), now) }
    }

    pub fn moving(&self, now: Instant) -> bool {
        self.quill.moving(now) || [&self.list, &self.page, &self.top_bar, &self.float_bar].iter().any(|g| g.moving(now))
    }

    pub fn element(&self, f: Frame, t: &Tokens, now: Instant, window: &mut Window, cx: &mut gpui::App) -> AnyElement {
        let k = f.k;
        let p = move |v: f32| px(v * k);
        let titles = if f.settings.title_font == TitleFont::Serif { t.serif.clone() } else { t.sans.clone() };
        let side = lerp(208., 256., f.grown);
        let main_w = f.w - side;
        let [page] = self.page.at(now);
        let pane = |shown: f32| div().absolute().top_0().left(p(20. * (1. - shown))).w(p(main_w)).h_full().opacity(shown.clamp(0., 1.));
        div()
            .size_full()
            .flex()
            .bg(t.bg_content)
            .rounded(f.radius)
            .overflow_hidden()
            .text_size(p(13.))
            .line_height(relative(t.line_normal))
            .text_color(t.text)
            .child(self.sidebar(&f, side, t, now))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h_full()
                    .overflow_hidden()
                    .children((page < 0.999).then(|| pane(1. - page).child(self.home(&f, main_w, &titles, t))))
                    .children((page > 0.001).then(|| pane(page).child(self.note(&f, main_w, &titles, t, now, window))))
                    .child(self.quill_button(&f, page, t, now, cx)),
            )
            .into_any_element()
    }

    fn sidebar(&self, f: &Frame, side: f32, t: &Tokens, now: Instant) -> Div {
        let k = f.k;
        let p = move |v: f32| px(v * k);
        let list = self.list.at(now)[0];
        let inner = side - 21.;
        let unit = (inner - 6.) / 5.5;
        let mut nav = div().relative().w(p(inner)).h(p(lerp(34., 136., list)));
        let mut x = 0.;
        for (i, (icon, label)) in nav_items().into_iter().enumerate() {
            let on = i == 0;
            let w = if on { unit * 2.5 } else { unit };
            // In a row the icon is in the middle (with its name, the open one); in a list, at the left.
            let content = if on { 62. } else { 16. };
            let pad = lerp((w - content) / 2., 10., list);
            nav = nav.child(
                div()
                    .absolute()
                    .left(p(lerp(x, 0., list)))
                    .top(p(lerp(0., i as f32 * 34., list)))
                    .w(p(lerp(w, inner, list)))
                    .h(p(lerp(34., 32., list)))
                    .pl(p(pad))
                    .flex()
                    .items_center()
                    .gap(p(8.))
                    .rounded(p(9.))
                    .overflow_hidden()
                    .when(on, |d| d.bg(t.accent_soft))
                    .text_color(if on { t.text_strong } else { t.text_secondary })
                    .child(Icon::new(icon).size(p(16.)).color(if on { t.accent } else { t.text_secondary }))
                    .child(div().flex_none().whitespace_nowrap().opacity(if on { 1. } else { (list * 1.6 - 0.6).clamp(0., 1.) }).child(label)),
            );
            x += w + 2.;
        }
        let tree = [folio_i18n::tr_static!("onb-scene-page-start"), folio_i18n::tr_static!("onb-scene-page-trip"), folio_i18n::tr_static!("onb-scene-page-reading")].map(|name| {
            div().flex().items_center().gap(p(8.)).h(p(28.)).px(p(8.)).whitespace_nowrap().child(Icon::new(IconName::FileText).size(p(16.)).color(t.text_secondary)).child(name)
        });
        div()
            .flex_none()
            .w(p(side))
            .h_full()
            .rounded_l(f.radius)
            .bg(t.bg_chrome)
            .border_r_1()
            .border_color(t.border_subtle)
            .px(p(10.))
            .py(p(12.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(p(8.))
                    .px(p(8.))
                    .pt(p(2.))
                    .pb(p(10.))
                    .font_family(t.serif.clone())
                    .text_size(p(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_strong)
                    .child(Icon::new(f.icon).size(p(16.)).color(t.accent))
                    .child(div().flex_1().min_w_0().truncate().child(f.name.clone())),
            )
            .child(nav)
            .child(
                div()
                    .mt(p(14.))
                    .text_color(t.text_secondary)
                    .child(div().px(p(8.)).pb(p(4.)).text_size(p(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.text_faint).child(folio_i18n::tr_static!("onb-scene-notes")))
                    .children(tree),
            )
    }

    fn task(k: f32, text: &'static str, t: &Tokens) -> Div {
        let p = move |v: f32| px(v * k);
        div()
            .flex()
            .items_center()
            .gap(p(10.))
            .h(p(34.))
            .border_b_1()
            .border_color(t.border_subtle)
            .child(div().size(p(16.)).border(p(1.5)).border_color(t.text_faint).rounded(p(5.)))
            .child(text)
    }

    fn home(&self, f: &Frame, w: f32, titles: &SharedString, t: &Tokens) -> Div {
        let k = f.k;
        let p = move |v: f32| px(v * k);
        let g = |a: f32, b: f32| p(lerp(a, b, f.grown));
        div().size_full().px(g(24., 32.)).py(g(20., 24.)).flex().flex_col().items_center().child(
            div()
                .w_full()
                .max_w(p(1016.))
                .child(
                    div()
                        .relative()
                        .w(p((w - lerp(48., 64., f.grown)).min(1016.)))
                        .h(g(150., 212.))
                        .child(f.land.clone().cached(StyleRefinement::default().absolute().top_0().left_0().size_full()))
                        .child(
                            div()
                                .absolute()
                                .left(g(22., 28.))
                                .top(g(18., 26.))
                                .font_family(titles.clone())
                                .text_size(g(29., 36.))
                                .line_height(relative(1.1))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_strong)
                                .child(folio_i18n::tr_static!("onb-scene-greeting")),
                        )
                        .child(div().absolute().left(g(22., 28.)).top(g(54., 74.)).w(g(196., 226.)).text_size(g(13., 15.)).child(folio_i18n::tr_static!("onb-scene-today-summary"))),
                )
                .child(div().mt(p(18.)).mb(p(6.)).font_family(titles.clone()).text_size(p(17.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr_static!("onb-scene-today")))
                .child(Self::task(k, folio_i18n::tr_static!("onb-scene-task-train"), t))
                .child(Self::task(k, folio_i18n::tr_static!("onb-scene-task-bookshop"), t)),
        )
    }

    fn format_bar(k: f32, list: bool, t: &Tokens) -> Div {
        let p = move |v: f32| px(v * k);
        div()
            .flex()
            .items_center()
            .gap(p(11.))
            .text_color(t.text_secondary)
            .child(div().font_weight(FontWeight::BOLD).child("B"))
            .child(div().italic().child("I"))
            .child(div().underline().child("U"))
            .child(Icon::new(IconName::Link).size(p(14.)).color(t.text_secondary))
            .children(list.then(|| Icon::new(IconName::List).size(p(14.)).color(t.text_secondary)))
    }

    fn note(&self, f: &Frame, w: f32, titles: &SharedString, t: &Tokens, now: Instant, window: &Window) -> Div {
        let k = f.k;
        let p = move |v: f32| px(v * k);
        let (top, float) = (self.top_bar.at(now)[0], self.float_bar.at(now)[0]);
        let down = lerp(26., 60., top);
        // The bar floats under the marked words.
        let m = Measure { family: t.sans.clone(), window };
        let (note, marked) = (note(), marked());
        let mark_at = 24. + m.width(&note[..marked.0], 14., 400) + m.width(&note[marked.0..marked.1], 14., 400) / 2.;
        let text_w = (w - 24. - 84.).min(382.);
        let text = StyledText::new(note).with_highlights([(marked.0..marked.1, HighlightStyle { background_color: Some(mix(t.accent, t.bg_content, 0.30)), ..Default::default() })]);
        let bar = div()
            .absolute()
            .top(p(down + 46.8 + 25. + 8. * (1. - float)))
            .left(p(mark_at - 80.))
            .w(p(160.))
            .flex()
            .justify_center()
            .opacity(float.clamp(0., 1.))
            .child(Self::format_bar(k, false, t).px(p(12.)).py(p(6.)).rounded(p(9.)).bg(t.surface_raised).border_1().border_color(t.border_strong).shadow(t.shadow_raised()));
        let rail = [IconName::Layers, IconName::History, IconName::BookOpen].map(|i| Icon::new(i).size(p(16.)).color(t.text_muted));
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .absolute()
                    .left(p(24.))
                    .top(p(down))
                    .w(p(w - 24. - 84.))
                    .child(div().mb(p(10.)).font_family(titles.clone()).text_size(p(32.)).line_height(relative(1.15)).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr_static!("onb-scene-page-trip")))
                    .child(div().w(p(text_w)).text_size(p(14.)).child(text))
                    .child(div().mt(p(18.)).mb(p(6.)).font_family(titles.clone()).text_size(p(17.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr_static!("onb-scene-to-decide")))
                    .child(Self::task(k, folio_i18n::tr_static!("onb-scene-task-hotel"), t)),
            )
            .children((float > 0.01).then_some(bar))
            .children((top > 0.01).then(|| {
                Self::format_bar(k, true, t).absolute().left_0().top(p(34. * (top - 1.))).w(p(w - 44.)).h(p(34.)).px(p(24.)).bg(t.bg_content).border_b_1().border_color(t.border_subtle).opacity(top.clamp(0., 1.))
            }))
            .child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(p(44.))
                    .rounded_r(f.radius)
                    .bg(t.bg_chrome)
                    .border_l_1()
                    .border_color(t.border_subtle)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(p(18.))
                    .pt(p(16.))
                    .children(rail),
            )
    }

    fn quill_button(&self, f: &Frame, page: f32, t: &Tokens, now: Instant, cx: &mut gpui::App) -> Div {
        let k = f.k;
        let p = move |v: f32| px(v * k);
        let [right, bottom, side] = self.quill.at(now);
        let (from, to) = self.quill.ends();
        f.mascot.update(cx, |m, _| m.travel(side * 0.72 * k, from[2].max(to[2]) * 0.72 * k));
        let docked = page > 0.5 && right < 12.;
        div()
            .absolute()
            .right(p(right))
            .bottom(p(bottom))
            .size(p(side))
            .rounded_full()
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border_strong)
            .flex()
            .items_center()
            .justify_center()
            .when(!docked, |d| d.shadow(t.shadow_raised()))
            .children(f.face.then(|| f.mascot.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marked_words_are_the_ones_meant() {
        let (n, m) = (note(), marked());
        assert_eq!(&n[m.0..m.1], "sin prisa");
        let en = folio_i18n::tr_in(folio_i18n::Lang::En, "onb-scene-note", None);
        let words = folio_i18n::tr_in(folio_i18n::Lang::En, "onb-scene-note-marked", None);
        assert!(en.contains(&words));
    }
}
