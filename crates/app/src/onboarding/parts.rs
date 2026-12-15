//! The pieces the cards of the first use are made of.

use folio_ui::Tokens;
use folio_ui::Tap;
use folio_ui::prelude::*;
use folio_ui::tap;
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Div, FontWeight, SharedString, Window, div, px, relative};

use super::Onboarding;

/// What a control calls with its new value, to edit the flow.
pub(super) fn select<T: 'static>(cx: &Context<Onboarding>, f: impl Fn(&mut Onboarding, T, &mut Context<Onboarding>) + 'static) -> impl Fn(T, &mut Window, &mut App) + 'static {
    let me = cx.entity();
    move |v, _, app| me.update(app, |this, cx| f(this, v, cx))
}

/// An empty control: pointer, Tab stop and a ring when the keyboard is on it.
pub(super) fn control(t: &Tokens, id: impl Into<gpui::ElementId>) -> Tap {
    let ring = vec![gpui::BoxShadow { color: t.focus_ring, offset: gpui::point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: t.focus_ring_width, inset: true }];
    tap(id).focusable().tab_stop(true).cursor_pointer().focus_visible(move |s| s.shadow(ring.clone()))
}

pub(super) fn title(t: &Tokens, text: impl Into<SharedString>) -> Div {
    div().font_family(t.title_family()).text_size(px(25.)).line_height(relative(t.line_tight)).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(text.into())
}

pub(super) fn sub(t: &Tokens, text: impl Into<SharedString>) -> Div {
    div().text_size(t.text_md).line_height(relative(t.line_normal)).text_color(t.text_muted).child(text.into())
}

pub(super) fn label(t: &Tokens, text: impl Into<SharedString>) -> Div {
    div().text_size(t.text_meta).font_weight(FontWeight::SEMIBOLD).text_color(t.text_secondary).child(text.into())
}

/// A panel over the landscape, which shows a little through it.
pub(super) fn plate(t: &Tokens) -> Div {
    div().rounded(t.radius_lg).border_1().border_color(t.border_strong).bg(t.surface.opacity(0.86))
}

/// A label and what it names, close together.
pub(super) fn field(t: &Tokens, text: impl Into<SharedString>, el: impl IntoElement) -> Div {
    div().flex().flex_col().gap(t.space_1_5).child(label(t, text)).child(el)
}

/// The same for a slider: what it is worth now, at the end of the label's line.
pub(super) fn field_value(t: &Tokens, text: impl Into<SharedString>, value: impl Into<SharedString>, el: impl IntoElement) -> Div {
    let head = div().flex().items_center().justify_between().gap(t.space_2).child(label(t, text)).child(div().text_size(t.text_meta).text_color(t.text_muted).child(value.into()));
    div().flex().flex_col().gap(t.space_1_5).child(head).child(el)
}

/// A small note with its icon.
pub(super) fn tip(t: &Tokens, icon: IconName, text: impl Into<SharedString>) -> Div {
    note(t, icon, t.text_faint, t.text_muted, text)
}

pub(super) fn warn(t: &Tokens, text: impl Into<SharedString>) -> Div {
    note(t, IconName::TriangleAlert, t.warning, t.text_secondary, text)
}

pub(super) fn note(t: &Tokens, icon: IconName, icon_color: gpui::Hsla, color: gpui::Hsla, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_start()
        .gap(t.space_1_5)
        .text_size(t.text_meta)
        .line_height(relative(t.line_normal))
        .text_color(color)
        .child(div().flex_none().pt(px(2.)).child(Icon::new(icon).size(t.icon_sm).color(icon_color)))
        .child(div().flex_1().min_w_0().child(text.into()))
}

/// A switch with its title and a line; the whole row is the control.
pub(super) fn switch_row(t: &Tokens, id: &'static str, name: impl Into<SharedString>, detail: impl Into<SharedString>, on: bool, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Tap {
    control(t, id)
        .flex()
        .items_center()
        .gap(t.space_3)
        .w_full()
        .py(t.space_2)
        .rounded(t.radius_sm)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(name.into()))
                .child(div().text_size(t.text_meta).line_height(relative(t.line_normal)).text_color(t.text_muted).child(detail.into())),
        )
        .child(Switch::new(SharedString::from(format!("{id}-sw")), on))
        .on_click(move |_, w, cx| f(!on, w, cx))
}

/// Rows separated by a hair line.
pub(super) fn rows(t: &Tokens, items: impl IntoIterator<Item = AnyElement>) -> Div {
    let mut col = div().flex().flex_col();
    for (i, it) in items.into_iter().enumerate() {
        col = col.children((i > 0).then(|| div().h_px().bg(t.border_subtle))).child(it);
    }
    col
}

/// A choice with an icon, a title and a line (which may be empty). `radio`: the state of its dot (None: it is an action).
pub(super) fn option(t: &Tokens, id: impl Into<gpui::ElementId>, icon: IconName, name: impl Into<SharedString>, detail: impl Into<SharedString>, radio: Option<bool>, f: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static) -> Tap {
    let on = radio == Some(true);
    let (id, detail) = (id.into(), detail.into());
    let dot = gpui::ElementId::from((id.clone(), SharedString::from("dot")));
    control(t, id)
        .flex()
        .items_start()
        .gap(t.space_3)
        .w_full()
        .px(t.space_3_5)
        .py(t.space_2_5)
        .rounded(t.radius_lg)
        .border_1()
        .border_color(if on { t.accent } else { t.border })
        .bg(if on { t.accent_faint } else { t.bg_content })
        .hover(|s| s.border_color(if on { t.accent } else { t.border_strong }))
        .child(div().flex_none().pt(px(1.)).child(Icon::new(icon).size(t.icon_lg).color(if on { t.accent_text } else { t.text_muted })))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(name.into()))
                .children((!detail.is_empty()).then(|| div().text_size(t.text_meta).line_height(relative(t.line_normal)).text_color(t.text_muted).child(detail))),
        )
        .children(radio.map(|on| div().flex_none().pt(px(2.)).child(Radio::new(dot, on))))
        .on_click(f)
}

/// A picture to choose: a drawing over its name.
pub(super) fn pic(t: &Tokens, id: impl Into<gpui::ElementId>, name: impl Into<SharedString>, on: bool, art: impl IntoElement, art_h: f32, f: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static) -> Tap {
    control(t, id)
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(t.radius_lg)
        .border_1()
        .border_color(if on { t.accent } else { t.border })
        .bg(if on { t.accent_faint } else { t.bg_content })
        .hover(|s| s.border_color(if on { t.accent } else { t.border_strong }))
        .child(div().relative().flex().items_center().justify_center().w_full().h(px(art_h)).overflow_hidden().border_b_1().border_color(t.border_subtle).child(art))
        .child(
            div()
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .px(t.space_2_5)
                .py(t.space_1_5)
                .text_size(t.text_meta)
                .text_color(if on { t.text_strong } else { t.text_muted })
                .child(div().flex_1().min_w_0().truncate().child(name.into()))
                .children(on.then(|| Icon::new(IconName::Check).size(t.icon_xs).color(t.accent_text))),
        )
        .on_click(f)
}

/// Two per row.
pub(super) fn pairs(t: &Tokens, items: Vec<AnyElement>) -> Div {
    let mut col = div().flex().flex_col().gap(t.space_2);
    let mut it = items.into_iter();
    while let Some(a) = it.next() {
        col = col.child(div().flex().gap(t.space_2).child(a).child(it.next().unwrap_or_else(|| div().flex_1().into_any_element())));
    }
    col
}

pub(super) fn chips(t: &Tokens, items: impl IntoIterator<Item = AnyElement>) -> Div {
    div().flex().flex_wrap().gap(t.space_1_5).children(items)
}

/// Something picked elsewhere (a folder, a device, a picture): what it is now, and what the click does.
pub(super) fn path_row(t: &Tokens, id: impl Into<gpui::ElementId>, icon: IconName, text: impl Into<SharedString>, action: impl Into<SharedString>, f: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static) -> Tap {
    control(t, id)
        .flex()
        .items_center()
        .gap(t.space_2)
        .w_full()
        .h(t.control_lg)
        .px(t.space_3)
        .rounded(t.radius_md)
        .border_1()
        .border_color(t.border)
        .bg(t.bg_content)
        .hover(|s| s.border_color(t.border_strong))
        .text_size(t.text_meta)
        .text_color(t.text)
        .child(Icon::new(icon).size(t.icon_sm).color(t.text_muted))
        .child(div().flex_1().min_w_0().truncate().child(text.into()))
        .child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(t.accent_text).child(action.into()))
        .on_click(f)
}

/// One of a few short answers, as a pill.
pub(super) struct Choice<'a> {
    t: &'a Tokens,
    label: SharedString,
    icon: Option<IconName>,
    on: bool,
}

impl<'a> Choice<'a> {
    pub(super) fn new(t: &'a Tokens, label: impl Into<SharedString>) -> Self {
        Self { t, label: label.into(), icon: None, on: false }
    }

    pub(super) fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub(super) fn selected(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    pub(super) fn on_click(self, id: impl Into<gpui::ElementId>, f: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static) -> Tap {
        let (t, on) = (self.t, self.on);
        control(t, id)
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1_5)
            .h(t.control_md)
            .px(t.space_3)
            .rounded(t.radius_full)
            .border_1()
            .border_color(if on { t.accent } else { t.border })
            .bg(if on { t.accent_soft } else { t.bg_content })
            .hover(|s| s.bg(t.surface_hover))
            .text_size(t.text_meta)
            .text_color(if on { t.text_strong } else { t.text })
            .children(self.icon.map(|i| Icon::new(i).size(t.icon_xs).color(if on { t.accent_text } else { t.text_muted })))
            .child(self.label)
            .on_click(f)
    }
}
