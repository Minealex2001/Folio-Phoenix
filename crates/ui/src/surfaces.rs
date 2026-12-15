//! Content-area surfaces: cards, callouts, page header, property bar, task and
//! list rows, inline code, quotes, empty states and the placeholder cover.
//!
//! Everything is stateless: data in, `on_click` out. Clickable pieces take an
//! element id through `.id(..)`; give each one a distinct id when several share a parent.

use std::ops::Range;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Corners, Element, ElementId, FontWeight, GlobalElementId, Hsla,
    InspectorElementId, InteractiveElement, IntoElement, LayoutId, ParentElement, PathBuilder, Pixels, RenderOnce,
    SharedString, StyleRefinement, Styled, StyledText, TextRun, Window, canvas, div, fill, point, prelude::*, px,
    relative, size,
};

use crate::interact::{Feel, Handler, handler, interactive, alive, lively};
use crate::motion::{blend, tween_bool};
use crate::primitives::{Button, Chip, Checkbox, IconButton, StatusChip};
use crate::{Icon, IconName, Tokens, mix, tokens};

type ClickHandler = Handler;

macro_rules! impl_styled {
    ($($t:ty),*) => {$(
        impl Styled for $t {
            fn style(&mut self) -> &mut StyleRefinement {
                &mut self.style
            }
        }
    )*};
}

macro_rules! impl_children {
    ($($t:ty),*) => {$(
        impl ParentElement for $t {
            fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
                self.children.extend(elements);
            }
        }
    )*};
}

fn default_id() -> ElementId {
    ElementId::Name("folio-surface".into())
}

fn heading_font(t: &Tokens) -> SharedString {
    t.title_family()
}

/// Half of the smallest spacing step (1 px): the inline-code vertical padding and side bleed.
/// No dedicated token exists for it.
fn hairline(t: &Tokens) -> Pixels {
    t.space_0_5 * 0.5
}

// ---------------------------------------------------------------------------
// RichText
// ---------------------------------------------------------------------------

enum Seg {
    Plain(SharedString),
    Code(SharedString),
    Strong(SharedString),
}

/// Wrapping text with inline-code and strong spans (callouts, activity lines).
/// Size and line height are inherited from the parent unless set here.
#[derive(IntoElement)]
pub struct RichText {
    segs: Vec<Seg>,
    color: Option<Hsla>,
    style: StyleRefinement,
}

impl RichText {
    /// An empty text; add spans with `text`, `code`, `strong`.
    pub fn new() -> Self {
        Self { segs: Vec::new(), color: None, style: StyleRefinement::default() }
    }
    /// Append plain text.
    pub fn text(mut self, s: impl Into<SharedString>) -> Self {
        self.segs.push(Seg::Plain(s.into()));
        self
    }
    /// Append an inline-code span (accent highlight, mono).
    pub fn code(mut self, s: impl Into<SharedString>) -> Self {
        self.segs.push(Seg::Code(s.into()));
        self
    }
    /// Append an emphasised span (semibold, strong colour).
    pub fn strong(mut self, s: impl Into<SharedString>) -> Self {
        self.segs.push(Seg::Strong(s.into()));
        self
    }
    /// Base text colour (default `tokens.text`).
    pub fn color(mut self, c: Hsla) -> Self {
        self.color = Some(c);
        self
    }
}

impl_styled!(RichText);

/// Padding glyph put just inside both ends of an inline-code span: a no-break space in the
/// body font. It gives the rounded chip its horizontal padding and cannot be a wrap point.
const CODE_PAD: &str = "\u{a0}";

impl RenderOnce for RichText {
    fn render(self, _w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let base = self.color.unwrap_or(t.text);
        let font = |family: &SharedString, weight: FontWeight| gpui::Font {
            family: family.clone(),
            features: Default::default(),
            fallbacks: None,
            weight,
            style: Default::default(),
        };
        let run = |len: usize, font: gpui::Font, color: Hsla| TextRun {
            len,
            font,
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let mut text = String::new();
        let mut runs = Vec::new();
        let mut code = Vec::new();
        for seg in &self.segs {
            match seg {
                Seg::Plain(s) => {
                    text.push_str(s);
                    runs.push(run(s.len(), font(&t.sans, FontWeight::NORMAL), base));
                }
                Seg::Strong(s) => {
                    text.push_str(s);
                    runs.push(run(s.len(), font(&t.sans, FontWeight::SEMIBOLD), t.text_strong));
                }
                Seg::Code(s) => {
                    let start = text.len();
                    text.push_str(CODE_PAD);
                    runs.push(run(CODE_PAD.len(), font(&t.sans, FontWeight::NORMAL), base));
                    text.push_str(s);
                    runs.push(run(s.len(), font(&t.mono, FontWeight::NORMAL), base));
                    text.push_str(CODE_PAD);
                    runs.push(run(CODE_PAD.len(), font(&t.sans, FontWeight::NORMAL), base));
                    code.push(start..text.len());
                }
            }
        }
        let text: SharedString = text.into();
        let spans = InlineChips {
            styled: StyledText::new(text.clone()).with_runs(runs),
            text,
            ranges: code,
            fill: t.accent_highlight,
            radius: t.radius_xs,
            pad_y: hairline(t),
            bleed: hairline(t),
        };
        let mut el = div().font_family(t.sans.clone()).text_color(base).child(spans);
        el.style().refine(&self.style);
        el
    }
}

/// A paragraph laid out by GPUI's text system with rounded chips behind some byte ranges.
///
/// GPUI text runs can only fill square backgrounds, so this element wraps a [`StyledText`] and,
/// right before it paints, reads the wrapped line layout and draws one rounded quad per visual
/// line fragment of every range. The text itself is untouched, so wrapping, shaping and
/// baselines are exactly GPUI's.
struct InlineChips {
    styled: StyledText,
    text: SharedString,
    ranges: Vec<Range<usize>>,
    fill: Hsla,
    radius: Pixels,
    /// Extra height above and below the font box (the mockup's 1 px).
    pad_y: Pixels,
    /// How far a chip pokes past its padding glyph at a true start or end.
    bleed: Pixels,
}

/// One chip rectangle in text-local coordinates (origin = text origin).
#[derive(Debug, PartialEq)]
struct Fragment {
    row: usize,
    x0: f32,
    x1: f32,
    open_left: bool,
    open_right: bool,
}

/// Split `ranges` over the visual rows of a wrapped paragraph.
///
/// `rows` holds each row's byte range, `x_of` maps a byte index to the x of its glyph in the
/// unwrapped line (so a row's local x is `x_of(i) - x_of(row.start)`). Trailing spaces left at a
/// soft wrap are not painted.
fn chip_fragments(
    text: &str,
    ranges: &[Range<usize>],
    rows: &[Range<usize>],
    x_of: &dyn Fn(usize) -> f32,
) -> Vec<Fragment> {
    let mut out = Vec::new();
    for range in ranges {
        for (row, r) in rows.iter().enumerate() {
            let lo = range.start.max(r.start);
            let mut hi = range.end.min(r.end);
            if lo >= hi {
                continue;
            }
            while hi > lo && text.as_bytes().get(hi - 1) == Some(&b' ') {
                hi -= 1;
            }
            if lo >= hi {
                continue;
            }
            let origin = x_of(r.start);
            out.push(Fragment {
                row,
                x0: x_of(lo) - origin,
                x1: x_of(hi) - origin,
                open_left: lo == range.start,
                open_right: hi == range.end,
            });
        }
    }
    out
}

impl InlineChips {
    fn paint_chips(&self, window: &mut Window) {
        if self.ranges.is_empty() {
            return;
        }
        let layout = self.styled.layout();
        let bounds = layout.bounds();
        let line_height = layout.line_height();
        let mut y = bounds.origin.y;
        let mut line_start = 0;
        for line in layout.line_layouts() {
            let unwrapped = &line.unwrapped_layout;
            // Row byte ranges, local to this line, built like GPUI's own `position_for_index`.
            let mut rows = Vec::new();
            let mut start = 0;
            for b in line.wrap_boundaries() {
                let end = unwrapped.runs[b.run_ix].glyphs[b.glyph_ix].index;
                rows.push(start..end);
                start = end;
            }
            rows.push(start..line.len());
            let shifted: Vec<Range<usize>> = rows.iter().map(|r| r.start + line_start..r.end + line_start).collect();
            let local = |i: usize| f32::from(unwrapped.x_for_index(i - line_start));
            let font_box = line.ascent() + line.descent();
            let top = (line_height - font_box) / 2. - self.pad_y;
            for f in chip_fragments(&self.text, &self.ranges, &shifted, &local) {
                let x0 = bounds.origin.x + px(f.x0) - if f.open_left { self.bleed } else { px(0.) };
                let x1 = bounds.origin.x + px(f.x1) + if f.open_right { self.bleed } else { px(0.) };
                let origin = point(x0, y + line_height * f.row as f32 + top);
                let chip = Bounds::new(origin, size(x1 - x0, font_box + self.pad_y * 2.));
                window.paint_quad(fill(chip, self.fill).corner_radii(Corners::all(self.radius)));
            }
            y += line.size(line_height).height;
            line_start += line.len() + 1;
        }
    }
}

impl Element for InlineChips {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        self.styled.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.styled.prepaint(id, inspector_id, bounds, state, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.paint_chips(window);
        self.styled.paint(id, inspector_id, bounds, state, prepaint, window, cx)
    }
}

/// Standalone inline code chip (accent highlight, mono), for use outside running text.
#[derive(IntoElement)]
pub struct InlineCode {
    text: SharedString,
}

impl InlineCode {
    /// Code text.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self { text: text.into() }
    }
}

impl RenderOnce for InlineCode {
    fn render(self, _w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .px(t.space_1_5)
            .py(hairline(t))
            .rounded(t.radius_xs)
            .bg(t.accent_highlight)
            .text_color(t.text)
            .font_family(t.mono.clone())
            .text_size(t.text_md)
            .child(self.text)
    }
}

// ---------------------------------------------------------------------------
// Card, FeatureCard, StatCard
// ---------------------------------------------------------------------------

/// Surface container with optional header (icon, title, trailing action).
#[derive(IntoElement)]
pub struct Card {
    id: ElementId,
    icon: Option<IconName>,
    title: Option<SharedString>,
    action: Option<AnyElement>,
    padding: Option<gpui::Pixels>,
    hoverable: bool,
    disabled: bool,
    on_click: Option<ClickHandler>,
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl Card {
    /// An empty card; add content with `.child(..)`.
    pub fn new() -> Self {
        Self {
            id: default_id(),
            icon: None,
            title: None,
            action: None,
            padding: None,
            hoverable: false,
            disabled: false,
            on_click: None,
            children: Vec::new(),
            style: StyleRefinement::default(),
        }
    }
    /// Element id (needed to be distinct when clickable).
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }
    /// Header title.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }
    /// Accent icon before the header title.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Element shown at the right end of the header.
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }
    /// Override the inner padding (default `space_4`).
    pub fn padding(mut self, p: gpui::Pixels) -> Self {
        self.padding = Some(p);
        self
    }
    /// Highlight the border on hover.
    pub fn hoverable(mut self, yes: bool) -> Self {
        self.hoverable = yes;
        self
    }
    /// Dim the card and ignore input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Make the whole card clickable (hover, pressed, focus ring, Enter/Space).
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

impl_styled!(Card);
impl_children!(Card);

impl RenderOnce for Card {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let static_hover = self.hoverable && self.on_click.is_none() && !self.disabled;
        let header = (self.icon.is_some() || self.title.is_some() || self.action.is_some()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(t.space_2_5)
                .mb(t.space_3)
                .children(self.icon.map(|i| Icon::new(i).size(t.icon_lg).color(t.accent)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(t.text_xl)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text_strong)
                        .children(self.title),
                )
                .children(self.action)
        });
        let el = div()
            .id(self.id)
            .flex()
            .flex_col()
            .p(self.padding.unwrap_or(t.space_4))
            .rounded(t.radius_lg)
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .text_color(t.text);
        // The caller's style first: the motion starts from the colours the card really has.
        let mut el = el;
        el.style().refine(&self.style);
        let (el, _) = if static_hover {
            let feel = Feel { active_bg: None, ..card_feel(t) };
            crate::interact::glow(el, t, feel, window, cx)
        } else {
            alive(el, t, self.disabled, self.on_click, card_feel(t), window, cx)
        };
        el.children(header).children(self.children)
    }
}

/// Hover and pressed look shared by the clickable cards.
fn card_feel(t: &Tokens) -> Feel {
    Feel { hover_bg: Some(t.surface_hover), hover_border: Some(t.border_strong), active_bg: Some(t.chip), ..Feel::none() }
}

/// Card with an accent icon, a title and a description.
#[derive(IntoElement)]
pub struct FeatureCard {
    id: ElementId,
    icon: IconName,
    title: SharedString,
    description: SharedString,
    disabled: bool,
    on_click: Option<ClickHandler>,
    style: StyleRefinement,
}

impl FeatureCard {
    /// Icon, title and description.
    pub fn new(icon: IconName, title: impl Into<SharedString>, description: impl Into<SharedString>) -> Self {
        Self {
            id: default_id(),
            icon,
            title: title.into(),
            description: description.into(),
            disabled: false,
            on_click: None,
            style: StyleRefinement::default(),
        }
    }
    /// Element id.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }
    /// Dim the card and ignore input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Make the card clickable (hover, pressed, focus ring, Enter/Space).
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

impl_styled!(FeatureCard);

impl RenderOnce for FeatureCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let el = div()
            .id(self.id)
            .flex()
            .flex_col()
            .gap(t.space_1_5)
            .px(t.space_4)
            .py(t.space_3_5)
            .rounded(t.radius_lg)
            .bg(t.surface)
            .border_1()
            .border_color(t.border);
        let mut el = el;
        el.style().refine(&self.style);
        let (el, live) = alive(el, t, self.disabled, self.on_click, card_feel(t), window, cx);
        el
            .child(lively(Icon::new(self.icon).size(t.icon_lg).color(t.accent), self.icon, live))
            .child(
                div().text_size(t.text_lg).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(self.title),
            )
            .child(
                div()
                    .text_size(t.text_sm)
                    .line_height(relative(t.line_normal))
                    .text_color(t.text_muted)
                    .child(self.description),
            )
    }
}

/// Dashboard tile: accent icon, big number and a label.
#[derive(IntoElement)]
pub struct StatCard {
    id: ElementId,
    icon: IconName,
    value: SharedString,
    label: SharedString,
    disabled: bool,
    on_click: Option<ClickHandler>,
    style: StyleRefinement,
}

impl StatCard {
    /// Icon, value (already formatted) and label.
    pub fn new(icon: IconName, value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: default_id(),
            icon,
            value: value.into(),
            label: label.into(),
            disabled: false,
            on_click: None,
            style: StyleRefinement::default(),
        }
    }
    /// Element id.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }
    /// Dim the tile and ignore input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Make the tile clickable (hover, pressed, focus ring, Enter/Space).
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

impl_styled!(StatCard);

impl RenderOnce for StatCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let el = div()
            .id(self.id)
            .flex()
            .flex_col()
            .gap(t.space_2_5)
            .p(t.space_4)
            .rounded(t.radius_lg)
            .bg(t.surface)
            .border_1()
            .border_color(t.border);
        let mut el = el;
        el.style().refine(&self.style);
        let (el, live) = alive(el, t, self.disabled, self.on_click, card_feel(t), window, cx);
        el
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2_5)
                    .child(lively(Icon::new(self.icon).size(t.icon_xl).color(t.accent), self.icon, live))
                    .child(
                        div()
                            .text_size(t.text_h2)
                            .line_height(relative(t.line_tight))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_strong)
                            .child(self.value),
                    ),
            )
            .child(div().text_size(t.text_md).text_color(t.text_muted).child(self.label))
    }
}

// ---------------------------------------------------------------------------
// Callout
// ---------------------------------------------------------------------------

/// Colour family of a [`Callout`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalloutTone {
    /// The user's accent colour.
    Accent,
    /// Informative (blue).
    Info,
    /// Caution (amber).
    Warning,
    /// Error or destructive (red).
    Danger,
}

impl CalloutTone {
    /// (fill, border, icon colour, default icon)
    fn palette(self, t: &Tokens) -> (Hsla, Hsla, Hsla, IconName) {
        match self {
            CalloutTone::Accent => (t.accent_faint, t.accent_border, t.accent, IconName::Zap),
            CalloutTone::Info => (t.info_soft, t.info_border, t.info, IconName::Info),
            CalloutTone::Warning => (t.warning_soft, t.warning_border, t.warning, IconName::TriangleAlert),
            CalloutTone::Danger => (t.danger_soft, t.danger_border, t.danger, IconName::TriangleAlert),
        }
    }
}

/// Highlighted block with a leading icon and a free content slot.
#[derive(IntoElement)]
pub struct Callout {
    tone: CalloutTone,
    icon: Option<IconName>,
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl Callout {
    /// An accent callout; add content with `.child(..)`.
    pub fn new() -> Self {
        Self { tone: CalloutTone::Accent, icon: None, children: Vec::new(), style: StyleRefinement::default() }
    }
    /// Pick the colour family.
    pub fn tone(mut self, tone: CalloutTone) -> Self {
        self.tone = tone;
        self
    }
    /// Replace the tone's default icon.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Plain text content.
    pub fn text(self, s: impl Into<SharedString>) -> Self {
        self.child(RichText::new().text(s))
    }
}

impl_styled!(Callout);
impl_children!(Callout);

impl RenderOnce for Callout {
    fn render(self, _w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let (fill, border, icon_color, default_icon) = self.tone.palette(t);
        let mut el = div()
            .flex()
            .items_start()
            .gap(t.space_3_5)
            .px(t.space_4)
            .py(t.space_3_5)
            .rounded(t.radius_lg)
            .bg(fill)
            .border_1()
            .border_color(border)
            .child(
                div()
                    .h(t.text_body * t.line_relaxed)
                    .flex()
                    .items_center()
                    .child(Icon::new(self.icon.unwrap_or(default_icon)).size(t.icon_lg).color(icon_color)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.space_1_5)
                    .text_size(t.text_body)
                    .line_height(relative(t.line_relaxed))
                    .text_color(t.text)
                    .children(self.children),
            );
        el.style().refine(&self.style);
        el
    }
}

// ---------------------------------------------------------------------------
// Cover placeholder and page header
// ---------------------------------------------------------------------------

// Hill outlines from the mockup's 760x130 cover: start, then cubic segments
// (control 1, control 2, end), all in that coordinate space.
const COVER_W: f32 = 760.;
const COVER_H: f32 = 130.;
type Hill = ((f32, f32), [((f32, f32), (f32, f32), (f32, f32)); 2]);
const HILLS: [Hill; 3] = [
    ((0., 84.), [((120., 40.), (210., 96.), (330., 66.)), ((450., 36.), (560., 30.), (760., 78.))]),
    ((0., 104.), [((140., 70.), (260., 116.), (400., 90.)), ((540., 64.), (640., 72.), (760., 100.))]),
    ((0., 120.), [((180., 100.), (320., 128.), (470., 112.)), ((620., 96.), (680., 104.), (760., 116.))]),
];

/// Decorative cover drawn only from token colours (sun and three hills, tinted by the accent).
#[derive(IntoElement)]
pub struct CoverPlaceholder {
    style: StyleRefinement,
}

impl CoverPlaceholder {
    /// A placeholder that fills its parent; size it with the `Styled` methods.
    pub fn new() -> Self {
        Self { style: StyleRefinement::default() }
    }
}

impl_styled!(CoverPlaceholder);

impl RenderOnce for CoverPlaceholder {
    fn render(self, _w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let radius = t.radius_lg;
        let sky = mix(t.accent, t.bg_content, 0.14);
        let sun = mix(t.accent, t.text_strong, 0.45).opacity(0.55);
        let hills = [mix(t.accent, t.bg_content, 0.34), mix(t.accent, t.bg_content, 0.22), mix(t.accent, t.bg_content, 0.12)];
        let mut el = div().relative().w_full().h(t.cover_height).rounded(t.radius_lg).overflow_hidden().child(
            canvas(
                |_, _, _| (),
                move |b, _, window, _| {
                    let (w, h) = (b.size.width, b.size.height);
                    let at = |(x, y): (f32, f32)| point(b.origin.x + w * (x / COVER_W), b.origin.y + h * (y / COVER_H));
                    window.paint_quad(fill(b, sky).corner_radii(Corners::all(radius)));
                    let r = h * (26. / COVER_H);
                    let c = at((590., 46.));
                    let sun_bounds = gpui::Bounds::new(point(c.x - r, c.y - r), gpui::size(r * 2., r * 2.));
                    window.paint_quad(fill(sun_bounds, sun).corner_radii(Corners::all(r)));
                    for (hill, color) in HILLS.iter().zip(hills) {
                        let mut p = PathBuilder::fill();
                        p.move_to(at(hill.0));
                        for (c1, c2, to) in hill.1 {
                            p.cubic_bezier_to(at(to), at(c1), at(c2));
                        }
                        // Bottom edge with rounded corners so the fill stays inside the card.
                        let bottom = b.origin.y + h;
                        let right = b.origin.x + w;
                        p.line_to(point(right, bottom - radius));
                        p.curve_to(point(right - radius, bottom), point(right, bottom));
                        p.line_to(point(b.origin.x + radius, bottom));
                        p.curve_to(point(b.origin.x, bottom - radius), point(b.origin.x, bottom));
                        p.close();
                        if let Ok(path) = p.build() {
                            window.paint_path(path, color);
                        }
                    }
                },
            )
            .size_full(),
        );
        el.style().refine(&self.style);
        el
    }
}

/// Page top: optional cover, title (title family) and optional subtitle.
#[derive(IntoElement)]
pub struct PageHeader {
    title: SharedString,
    subtitle: Option<SharedString>,
    cover: Option<AnyElement>,
    style: StyleRefinement,
}

impl PageHeader {
    /// A header with the given title.
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self { title: title.into(), subtitle: None, cover: None, style: StyleRefinement::default() }
    }
    /// Secondary line under the title.
    pub fn subtitle(mut self, s: impl Into<SharedString>) -> Self {
        self.subtitle = Some(s.into());
        self
    }
    /// Cover slot: any element; it is clipped to a rounded, fixed-height box.
    pub fn cover(mut self, cover: impl IntoElement) -> Self {
        self.cover = Some(cover.into_any_element());
        self
    }
    /// Use the built-in [`CoverPlaceholder`] as cover.
    pub fn placeholder_cover(self) -> Self {
        self.cover(CoverPlaceholder::new())
    }
}

impl_styled!(PageHeader);

impl RenderOnce for PageHeader {
    fn render(self, _w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let cover = self.cover.map(|c| {
            div().w_full().h(t.cover_height).flex_none().rounded(t.radius_lg).overflow_hidden().child(c)
        });
        let mut el = div()
            .flex()
            .flex_col()
            .gap(t.space_3_5)
            .children(cover)
            .child(
                div()
                    .child(
                        div()
                            .font_family(heading_font(t))
                            .text_size(t.text_title)
                            .line_height(relative(t.line_tight))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_strong)
                            .child(self.title),
                    )
                    .children(self.subtitle.map(|s| {
                        div().mt(t.space_1_5).text_size(t.text_xl).text_color(t.text_muted).child(s)
                    })),
            );
        el.style().refine(&self.style);
        el
    }
}

// ---------------------------------------------------------------------------
// PropertyBar
// ---------------------------------------------------------------------------

/// One entry of a [`PropertyBar`]: icon, label and a value.
#[derive(IntoElement)]
pub struct Property {
    icon: IconName,
    label: SharedString,
    value: Option<AnyElement>,
}

impl Property {
    /// Icon and label; set the value with `text`, `status`, `chips` or `value`.
    pub fn new(icon: IconName, label: impl Into<SharedString>) -> Self {
        Self { icon, label: label.into(), value: None }
    }
    /// Plain text value.
    pub fn text(mut self, s: impl Into<SharedString>) -> Self {
        let s: SharedString = s.into();
        self.value = Some(PropValue::Text(s).into_any_element());
        self
    }
    /// Accent-filled status chip value.
    pub fn status(mut self, s: impl Into<SharedString>) -> Self {
        self.value = Some(PropValue::Status(s.into()).into_any_element());
        self
    }
    /// A run of neutral chips (tags).
    pub fn chips<S: Into<SharedString>>(mut self, items: impl IntoIterator<Item = S>) -> Self {
        self.value = Some(PropValue::Chips(items.into_iter().map(Into::into).collect()).into_any_element());
        self
    }
    /// Any element as value.
    pub fn value(mut self, el: impl IntoElement) -> Self {
        self.value = Some(el.into_any_element());
        self
    }
}

#[derive(IntoElement)]
enum PropValue {
    Text(SharedString),
    Status(SharedString),
    Chips(Vec<SharedString>),
}

impl RenderOnce for PropValue {
    fn render(self, _w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        match self {
            PropValue::Text(s) => div().text_color(t.text_secondary).child(s).into_any_element(),
            PropValue::Status(s) => StatusChip::new(s).into_any_element(),
            PropValue::Chips(items) => div()
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .children(items.into_iter().map(Chip::new))
                .into_any_element(),
        }
    }
}

impl RenderOnce for Property {
    fn render(self, _w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .child(Icon::new(self.icon).size(t.icon_sm).color(t.text_faint))
            .when(!self.label.is_empty(), |d| d.child(div().text_color(t.text_faint).child(self.label)))
            .children(self.value)
    }
}

/// Single wrapping row of [`Property`] items between two subtle borders.
#[derive(IntoElement)]
pub struct PropertyBar {
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl PropertyBar {
    /// An empty bar; add `Property` children.
    pub fn new() -> Self {
        Self { children: Vec::new(), style: StyleRefinement::default() }
    }
}

impl_styled!(PropertyBar);
impl_children!(PropertyBar);

impl RenderOnce for PropertyBar {
    fn render(self, _w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let mut el = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(t.space_5)
            .gap_y(t.space_2)
            .py(t.space_2_5)
            .border_t_1()
            .border_b_1()
            .border_color(t.border_subtle)
            .text_size(t.text_meta)
            .text_color(t.text_faint)
            .children(self.children);
        el.style().refine(&self.style);
        el
    }
}

// ---------------------------------------------------------------------------
// SectionHeading, Quote, EmptyState
// ---------------------------------------------------------------------------

/// Level-2 heading in the title family with an optional accent icon.
#[derive(IntoElement)]
pub struct SectionHeading {
    text: SharedString,
    icon: Option<IconName>,
    style: StyleRefinement,
}

impl SectionHeading {
    /// Heading text.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self { text: text.into(), icon: None, style: StyleRefinement::default() }
    }
    /// Accent icon before the text.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
}

impl_styled!(SectionHeading);

impl RenderOnce for SectionHeading {
    fn render(self, _w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let mut el = div()
            .flex()
            .items_center()
            .gap(t.space_2_5)
            .font_family(heading_font(t))
            .text_size(t.text_h2)
            .line_height(relative(t.line_tight))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.text_strong)
            .children(self.icon.map(|i| Icon::new(i).size(t.icon_lg).color(t.accent)))
            .child(self.text);
        el.style().refine(&self.style);
        el
    }
}

/// Block quote: accent bar on the left, secondary text, free content.
#[derive(IntoElement)]
pub struct Quote {
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl Quote {
    /// An empty quote; add content with `.child(..)`.
    pub fn new() -> Self {
        Self { children: Vec::new(), style: StyleRefinement::default() }
    }
    /// Plain text content.
    pub fn text(self, s: impl Into<SharedString>) -> Self {
        self.child(s.into())
    }
}

impl_styled!(Quote);
impl_children!(Quote);

impl RenderOnce for Quote {
    fn render(self, _w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let mut el = div()
            .flex()
            .flex_col()
            .gap(t.space_1_5)
            .pl(t.space_4)
            .py(t.space_0_5)
            .border_l_2()
            .border_color(t.accent)
            .text_size(t.text_body)
            .line_height(relative(t.line_relaxed))
            .text_color(t.text_secondary)
            .children(self.children);
        el.style().refine(&self.style);
        el
    }
}

/// Centred placeholder for empty lists and pages.
#[derive(IntoElement)]
pub struct EmptyState {
    icon: IconName,
    title: SharedString,
    description: Option<SharedString>,
    action: Option<AnyElement>,
    style: StyleRefinement,
}

impl EmptyState {
    /// Icon and title.
    pub fn new(icon: IconName, title: impl Into<SharedString>) -> Self {
        Self { icon, title: title.into(), description: None, action: None, style: StyleRefinement::default() }
    }
    /// Explanatory line.
    pub fn description(mut self, s: impl Into<SharedString>) -> Self {
        self.description = Some(s.into());
        self
    }
    /// Action slot (usually a button).
    pub fn action(mut self, el: impl IntoElement) -> Self {
        self.action = Some(el.into_any_element());
        self
    }
}

impl_styled!(EmptyState);

impl RenderOnce for EmptyState {
    fn render(self, _w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let mut el = div()
            .flex()
            .flex_col()
            .items_center()
            .text_center()
            .gap(t.space_2)
            .px(t.space_6)
            .py(t.space_8)
            .child(
                div()
                    .size(t.control_lg + t.space_3)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(t.radius_lg)
                    .bg(t.accent_faint)
                    .border_1()
                    .border_color(t.accent_border)
                    .mb(t.space_1)
                    .child(Icon::new(self.icon).size(t.icon_xl).color(t.accent)),
            )
            .child(div().text_size(t.text_xl).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(self.title))
            .children(self.description.map(|d| {
                div().max_w(t.side_panel_width).text_size(t.text_sm).line_height(relative(t.line_normal)).text_color(t.text_muted).child(d)
            }))
            .children(self.action.map(|a| div().mt(t.space_2).child(a)));
        el.style().refine(&self.style);
        el
    }
}

// ---------------------------------------------------------------------------
// TaskRow, ListRow
// ---------------------------------------------------------------------------

/// Importance marker of a [`TaskRow`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    /// Amber bar.
    High,
    /// Blue bar.
    Medium,
    /// Neutral bar.
    Low,
}

/// Checkbox plus text; done = struck through and faint. Optional priority bar and due label.
#[derive(IntoElement)]
pub struct TaskRow {
    id: ElementId,
    text: SharedString,
    done: bool,
    priority: Option<Priority>,
    due: Option<SharedString>,
    disabled: bool,
    on_click: Option<ClickHandler>,
    style: StyleRefinement,
}

impl TaskRow {
    /// A pending task with this text.
    pub fn new(text: impl Into<SharedString>) -> Self {
        let text = text.into();
        Self {
            // Its checkbox keeps state, so rows left without an id must not share one.
            id: ElementId::from((default_id(), text.clone())),
            text,
            done: false,
            priority: None,
            due: None,
            disabled: false,
            on_click: None,
            style: StyleRefinement::default(),
        }
    }
    /// Element id.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }
    /// Whether the task is completed.
    pub fn done(mut self, done: bool) -> Self {
        self.done = done;
        self
    }
    /// Trailing priority bar.
    pub fn priority(mut self, p: Priority) -> Self {
        self.priority = Some(p);
        self
    }
    /// Trailing due label.
    pub fn due(mut self, s: impl Into<SharedString>) -> Self {
        self.due = Some(s.into());
        self
    }
    /// Dim the row and ignore input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Click handler for the whole row (typically toggles `done`); enables hover and focus.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

impl_styled!(TaskRow);

impl RenderOnce for TaskRow {
    fn render(self, _w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let bar = self.priority.map(|p| {
            let c = match p {
                Priority::High => t.warning,
                Priority::Medium => t.info,
                Priority::Low => t.text_faint,
            };
            div().w(t.space_4).h(t.space_1).flex_none().rounded(t.radius_full).bg(c)
        });
        let clickable = self.on_click.is_some();
        let check_id = ElementId::from((self.id.clone(), SharedString::from("check")));
        let el = div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(t.space_3)
            .h(t.control_md)
            .rounded(t.radius_sm)
            .text_size(t.text_body)
            // Padding compensated by a negative margin so the content stays aligned.
            .when(clickable, |d| d.px(t.space_2).mx(-t.space_2));
        let mut el = interactive(el, t, self.disabled, self.on_click, Feel::neutral(t))
            .child(Checkbox::new(check_id, self.done))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(if self.done { t.text_faint } else { t.text })
                    .when(self.done, |d| d.line_through())
                    .child(self.text),
            )
            .children(self.due.map(|d| div().flex_none().text_size(t.text_xs).text_color(t.text_faint).child(d)))
            .children(bar);
        el.style().refine(&self.style);
        el
    }
}

/// Row with leading icon, title, secondary line and trailing text/icon; selectable.
#[derive(IntoElement)]
pub struct ListRow {
    id: ElementId,
    icon: Option<IconName>,
    icon_color: Option<Hsla>,
    title: SharedString,
    rich_title: Option<AnyElement>,
    secondary: Option<SharedString>,
    trailing: Option<AnyElement>,
    selected: bool,
    disabled: bool,
    on_click: Option<ClickHandler>,
    style: StyleRefinement,
}

impl ListRow {
    /// A row with this title.
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            id: default_id(),
            icon: None,
            icon_color: None,
            title: title.into(),
            rich_title: None,
            secondary: None,
            trailing: None,
            selected: false,
            disabled: false,
            on_click: None,
            style: StyleRefinement::default(),
        }
    }
    /// Element id.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }
    /// Leading icon.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Leading icon colour (default secondary, accent when selected).
    pub fn icon_color(mut self, c: Hsla) -> Self {
        self.icon_color = Some(c);
        self
    }
    /// Replace the title text with an element (e.g. a [`RichText`]).
    pub fn rich_title(mut self, el: impl IntoElement) -> Self {
        self.rich_title = Some(el.into_any_element());
        self
    }
    /// Second, fainter line under the title.
    pub fn secondary(mut self, s: impl Into<SharedString>) -> Self {
        self.secondary = Some(s.into());
        self
    }
    /// Trailing element.
    pub fn trailing(mut self, el: impl IntoElement) -> Self {
        self.trailing = Some(el.into_any_element());
        self
    }
    /// Trailing faint text (a date, "Hace 5 min").
    pub fn trailing_text(self, s: impl Into<SharedString>) -> Self {
        let s: SharedString = s.into();
        self.trailing(TrailingText(s))
    }
    /// Trailing small icon (a pin, a chevron).
    pub fn trailing_icon(self, icon: IconName) -> Self {
        self.trailing(TrailingIcon(icon))
    }
    /// Selected state: accent-soft fill.
    pub fn selected(mut self, yes: bool) -> Self {
        self.selected = yes;
        self
    }
    /// Dim the row and ignore input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Click handler; enables hover, pressed, focus ring and the pointer cursor.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

#[derive(IntoElement)]
struct TrailingText(SharedString);

impl RenderOnce for TrailingText {
    fn render(self, _w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div().flex_none().text_size(t.text_xs).text_color(t.text_faint).child(self.0)
    }
}

#[derive(IntoElement)]
struct TrailingIcon(IconName);

impl RenderOnce for TrailingIcon {
    fn render(self, _w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        Icon::new(self.0).size(t.icon_sm).color(t.text_faint)
    }
}

impl_styled!(ListRow);

impl RenderOnce for ListRow {
    fn render(self, _w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let feel = if self.selected { Feel::bg(t.accent_soft, t.accent_highlight) } else { Feel::neutral(t) };
        let (soft, selected) = (t.accent_soft, self.selected);
        let sel_id = ElementId::from((self.id.clone(), SharedString::from("selected")));
        let icon_color = self.icon_color.unwrap_or(if self.selected { t.accent } else { t.text_secondary });
        let title = match self.rich_title {
            Some(el) => el,
            None => div()
                .truncate()
                .font_weight(if self.selected { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                .child(self.title)
                .into_any_element(),
        };
        let el = div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_2_5)
            .py(t.space_1_5)
            .min_h(t.control_lg)
            .rounded(t.radius_md);
        let mut el = interactive(el, t, self.disabled, self.on_click, feel)
            .children(self.icon.map(|i| Icon::new(i).size(t.icon_lg).color(icon_color)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(t.text_md)
                            .line_height(relative(t.line_normal))
                            .text_color(if self.selected { t.text_strong } else { t.text })
                            .child(title),
                    )
                    .children(self.secondary.map(|s| {
                        div().truncate().text_size(t.text_xs).line_height(relative(t.line_normal)).text_color(t.text_faint).child(s)
                    })),
            )
            .children(self.trailing);
        el.style().refine(&self.style);
        // The selected fill fades in and out; the hover and pressed fills still switch instantly.
        tween_bool(el, sel_id, t, selected, t.motion_fast, 0., move |d, v| {
            d.bg(blend(soft.opacity(0.), soft, v))
        })
    }
}

// ---------------------------------------------------------------------------
// Gallery
// ---------------------------------------------------------------------------

fn labeled(t: &Tokens, label: &'static str, el: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(t.space_1_5)
        .child(div().text_size(t.text_xs).text_color(t.text_faint).child(label))
        .child(el)
}

fn group(t: &Tokens, title: &'static str, content: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(t.space_3)
        .child(
            div()
                .pb(t.space_1_5)
                .border_b_1()
                .border_color(t.border_subtle)
                .text_size(t.text_sm)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text_secondary)
                .child(title),
        )
        .child(content)
}

fn icon_action(id: &'static str, icon: IconName) -> impl IntoElement {
    IconButton::new(id, icon).sm().tooltip("Añadir").on_click(|_, _, _| {})
}

fn link_action(id: &'static str, label: &'static str) -> impl IntoElement {
    Button::new(id, label).ghost().sm().trailing_icon(IconName::ArrowRight).on_click(|_, _, _| {})
}

fn principles(t: &Tokens) -> gpui::Div {
    let col = |c: FeatureCard| c.flex_1().min_w_0();
    div()
        .flex()
        .gap(t.space_3)
        .child(col(FeatureCard::new(IconName::Leaf, "Ligereza", "Arranque inmediato y poco consumo.")))
        .child(col(FeatureCard::new(IconName::Lock, "Privacidad", "Tus datos, en tu equipo y cifrados.")))
        .child(col(FeatureCard::new(IconName::Target, "Concentración", "Menos ruido, más escritura.")))
}

fn assembled_page(t: &Tokens) -> gpui::Div {
    div()
        .w(t.content_max_width)
        .flex()
        .flex_col()
        .gap(t.space_3_5)
        .child(PageHeader::new("Plan de migración a Rust").subtitle("Rediseño, rendimiento y una experiencia con alma propia.").placeholder_cover())
        .child(
            PropertyBar::new()
                .child(Property::new(IconName::CircleCheck, "Estado").status("En desarrollo"))
                .child(Property::new(IconName::Clock, "Editada").text("hoy, 09:42"))
                .child(Property::new(IconName::Tag, "").chips(["#producto", "#rust", "#diseño"])),
        )
        .child(
            Callout::new().child(
                RichText::new()
                    .text("Folio se reescribe en ")
                    .code("Rust")
                    .text(": local, privado y ligero, con una interfaz propia en lugar de Material Design."),
            ),
        )
        .child(SectionHeading::new("Objetivos").icon(IconName::Target).mt(t.space_1_5))
        .child(
            div()
                .flex()
                .flex_col()
                .child(TaskRow::new("Prototipo en GPUI con página de 10.000 bloques").done(true))
                .child(TaskRow::new("Almacén nativo en SQLite con búsqueda").done(true))
                .child(TaskRow::new("Transcripción local con GPU").done(true))
                .child(TaskRow::new("Sistema de diseño y galería de componentes")),
        )
        .child(SectionHeading::new("Principios de diseño").mt(t.space_1_5))
        .child(principles(t))
}

fn home_row(t: &Tokens) -> gpui::Div {
    let tasks = Card::new()
        .icon(IconName::CircleCheck)
        .title("Tareas de hoy")
        .action(icon_action("home-add", IconName::Plus))
        .flex_1()
        .min_w_0()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(t.space_1)
                .child(TaskRow::new("Revisar los cambios de Folio 2.0").done(true))
                .child(TaskRow::new("Preparar la reunión de producto").priority(Priority::High))
                .child(TaskRow::new("Actualizar la documentación").priority(Priority::Medium))
                .child(TaskRow::new("Planificar la próxima iteración").priority(Priority::Low)),
        );
    let recent = Card::new()
        .icon(IconName::FileText)
        .title("Notas recientes")
        .action(link_action("home-all", "Ver todo"))
        .padding(t.space_3)
        .flex_1()
        .min_w_0()
        .child(
            div()
                .flex()
                .flex_col()
                .child(
                    ListRow::new("Ideas para Folio 2.0")
                        .id("home-n1")
                        .icon(IconName::FileText)
                        .secondary("Ahora mismo")
                        .trailing_icon(IconName::Pin)
                        .selected(true)
                        .on_click(|_, _, _| {}),
                )
                .child(ListRow::new("Arquitectura en Rust").id("home-n2").icon(IconName::FileText).secondary("Hace 2 h").on_click(|_, _, _| {}))
                .child(ListRow::new("Diseño de la interfaz").id("home-n3").icon(IconName::FileText).secondary("Ayer").on_click(|_, _, _| {}))
                .child(ListRow::new("Roadmap").id("home-n4").icon(IconName::FileText).secondary("Ayer").on_click(|_, _, _| {})),
        );
    div()
        .flex()
        .flex_col()
        .gap(t.space_3)
        .child(
            div()
                .flex()
                .gap(t.space_3)
                .child(StatCard::new(IconName::CircleCheck, "3", "Tareas pendientes").flex_1())
                .child(StatCard::new(IconName::Calendar, "2", "Reuniones hoy").flex_1())
                .child(StatCard::new(IconName::FileText, "5", "Notas recientes").flex_1())
                .child(StatCard::new(IconName::Sparkles, "IA", "Asistente disponible").flex_1()),
        )
        .child(div().flex().gap(t.space_3).child(tasks).child(recent))
}

/// Everything this module offers, laid out for the gallery.
pub fn gallery(window: &mut Window, cx: &mut App) -> AnyElement {
    let toggle = window.use_keyed_state("surfaces-gallery-task", cx, |_, _| false);
    let toggled = *toggle.read(cx);
    let flip = toggle.clone();
    let t = tokens(cx).clone();
    let t = &t;

    let cards = group(
        t,
        "Tarjetas",
        div()
            .flex()
            .flex_wrap()
            .items_start()
            .gap(t.space_4)
            .child(labeled(
                t,
                "Card con cabecera y acción",
                Card::new()
                    .icon(IconName::Layers)
                    .title("Tareas de hoy")
                    .action(icon_action("gal-add", IconName::Plus))
                    .w(px(280.))
                    .child(div().text_size(t.text_sm).text_color(t.text_muted).child("Contenido libre de la tarjeta.")),
            ))
            .child(labeled(
                t,
                "Card sin cabecera",
                Card::new().w(px(220.)).child(div().text_size(t.text_sm).text_color(t.text_muted).child("Solo contenido.")),
            ))
            .child(labeled(
                t,
                "Card con hover (clicable)",
                Card::new()
                    .id("gal-card-hover")
                    .icon(IconName::Folder)
                    .title("Proyectos")
                    .w(px(240.))
                    .on_click(|_, _, _| {})
                    .child(div().text_size(t.text_sm).text_color(t.text_muted).child("Pasa el ratón por encima.")),
            ))
            .child(labeled(t, "FeatureCard", FeatureCard::new(IconName::Leaf, "Ligereza", "Arranque inmediato y poco consumo.").w(px(240.))))
            .child(labeled(
                t,
                "FeatureCard clicable",
                FeatureCard::new(IconName::Lock, "Privacidad", "Tus datos, en tu equipo y cifrados.").id("gal-feature").w(px(240.)).on_click(|_, _, _| {}),
            ))
            .child(labeled(
                t,
                "Card desactivada",
                Card::new().id("gal-card-off").icon(IconName::Folder).title("Archivo").w(px(200.)).disabled(true).on_click(|_, _, _| {}),
            ))
            .child(labeled(t, "StatCard", StatCard::new(IconName::CircleCheck, "3", "Tareas pendientes").w(px(190.))))
            .child(labeled(
                t,
                "StatCard clicable",
                StatCard::new(IconName::Calendar, "2", "Reuniones hoy").id("gal-stat").w(px(190.)).on_click(|_, _, _| {}),
            )),
    );

    let callouts = group(
        t,
        "Avisos (Callout)",
        div()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .max_w(t.content_max_width)
            .child(Callout::new().child(RichText::new().text("Acento: se reescribe en ").code("Rust").text(" con una interfaz propia.")))
            .child(Callout::new().tone(CalloutTone::Info).text("Información: la búsqueda se indexa en segundo plano."))
            .child(Callout::new().tone(CalloutTone::Warning).text("Aviso: la libreta aún no se ha sincronizado con el otro dispositivo."))
            .child(Callout::new().tone(CalloutTone::Danger).text("Peligro: esta acción mueve la nota a la papelera."))
            .child(Callout::new().icon(IconName::Sparkles).text("Con otro icono y varias líneas de contenido: el bloque crece con su texto y el icono se mantiene alineado con la primera línea, sin importar cuánto se alargue el mensaje.")),
    );

    let header = group(
        t,
        "Cabecera de página, propiedades y títulos",
        div()
            .flex()
            .flex_col()
            .gap(t.space_5)
            .max_w(t.content_max_width)
            .child(labeled(t, "PageHeader con portada", PageHeader::new("Plan de migración a Rust").subtitle("Rediseño, rendimiento y una experiencia con alma propia.").placeholder_cover()))
            .child(labeled(t, "PageHeader sin portada ni subtítulo", PageHeader::new("Notas de reunión")))
            .child(labeled(
                t,
                "PropertyBar",
                PropertyBar::new()
                    .child(Property::new(IconName::CircleCheck, "Estado").status("En desarrollo"))
                    .child(Property::new(IconName::Clock, "Editada").text("hoy, 09:42"))
                    .child(Property::new(IconName::Tag, "").chips(["#producto", "#rust", "#diseño"])),
            ))
            .child(labeled(t, "SectionHeading (con y sin icono)", div().flex().flex_col().gap(t.space_2).child(SectionHeading::new("Objetivos").icon(IconName::Target)).child(SectionHeading::new("Principios de diseño"))))
            .child(labeled(t, "CoverPlaceholder (alto reducido)", CoverPlaceholder::new().h(px(80.)))),
    );

    let rows = group(
        t,
        "Filas",
        div()
            .flex()
            .flex_wrap()
            .gap(t.space_8)
            .items_start()
            .child(labeled(
                t,
                "TaskRow: pendiente, hecha, prioridades, vencimiento",
                div()
                    .flex()
                    .flex_col()
                    .w(px(360.))
                    .child(TaskRow::new("Tarea pendiente"))
                    .child(TaskRow::new("Tarea completada").done(true))
                    .child(TaskRow::new("Prioridad alta, vence hoy").priority(Priority::High).due("Hoy"))
                    .child(TaskRow::new("Prioridad media").priority(Priority::Medium))
                    .child(TaskRow::new("Prioridad baja").priority(Priority::Low).due("Vie"))
                    .child(
                        TaskRow::new("Clicable: alterna al pulsar")
                            .id("gal-task")
                            .done(toggled)
                            .on_click(move |_, _, cx| flip.update(cx, |v, cx| {
                                *v = !*v;
                                cx.notify()
                            })),
                    )
                    .child(TaskRow::new("Desactivada").id("gal-task-off").disabled(true).on_click(|_, _, _| {})),
            ))
            .child(labeled(
                t,
                "ListRow: normal, hover, seleccionada, icono final",
                div()
                    .flex()
                    .flex_col()
                    .w(px(340.))
                    .child(ListRow::new("Arquitectura en Rust").icon(IconName::FileText).secondary("Hace 2 h"))
                    .child(ListRow::new("Con hover al pasar").id("gal-row1").icon(IconName::FileText).secondary("Ayer").on_click(|_, _, _| {}))
                    .child(ListRow::new("Ideas para Folio 2.0").id("gal-row2").icon(IconName::FileText).secondary("Ahora mismo").trailing_icon(IconName::Pin).selected(true).on_click(|_, _, _| {}))
                    .child(ListRow::new("Una sola línea").icon(IconName::Folder).trailing_icon(IconName::ChevronRight))
                    .child(ListRow::new("Desactivada").id("gal-row-off").icon(IconName::Lock).disabled(true).on_click(|_, _, _| {})),
            ))
            .child(labeled(
                t,
                "ListRow de actividad (texto enriquecido y hora)",
                div()
                    .flex()
                    .flex_col()
                    .w(px(420.))
                    .child(ListRow::new("").icon(IconName::FileText).rich_title(RichText::new().text("Has editado ").strong("Ideas para Folio 2.0")).trailing_text("Hace 5 min"))
                    .child(ListRow::new("").icon(IconName::CircleCheck).rich_title(RichText::new().text("Completaste ").strong("Diseñar el dashboard")).trailing_text("Hace 1 h"))
                    .child(ListRow::new("").icon(IconName::Calendar).rich_title(RichText::new().text("Nueva reunión: ").strong("Revisión de progreso")).trailing_text("Hoy, 17:00")),
            )),
    );

    let text_pieces = group(
        t,
        "Texto: código en línea, cita y estado vacío",
        div()
            .flex()
            .flex_wrap()
            .gap(t.space_8)
            .items_start()
            .child(labeled(t, "InlineCode (elemento suelto)", InlineCode::new("cargo build --release")))
            .child(labeled(
                t,
                "RichText con código y énfasis en línea",
                RichText::new().text("Usa ").code("folio_ui::tokens(cx)").text(" y nunca valores ").strong("literales").text(".").text_size(t.text_body).w(px(380.)),
            ))
            .child(labeled(
                t,
                "Quote",
                Quote::new().w(px(380.)).text("La simplicidad es la máxima sofisticación: menos ruido, más escritura."),
            ))
            .child(labeled(
                t,
                "EmptyState con acción",
                div().w(px(360.)).rounded(t.radius_lg).border_1().border_color(t.border_subtle).child(
                    EmptyState::new(IconName::Inbox, "Aún no hay notas")
                        .description("Crea tu primera nota o importa las que ya tienes en otra aplicación.")
                        .action(Button::new("gal-empty-new", "Nueva nota").primary().icon(IconName::Plus).on_click(|_, _, _| {})),
                ),
            ))
            .child(labeled(
                t,
                "EmptyState sin acción",
                div().w(px(320.)).rounded(t.radius_lg).border_1().border_color(t.border_subtle).child(
                    EmptyState::new(IconName::Search, "Sin resultados").description("Prueba con otra búsqueda."),
                ),
            )),
    );

    let page = group(t, "Ejemplo ensamblado: cuerpo de la página (ancho del contenido)", assembled_page(t));
    let home = group(t, "Ejemplo ensamblado: panel de inicio", home_row(t));

    div()
        .flex()
        .flex_col()
        .gap(t.space_8)
        .child(cards)
        .child(callouts)
        .child(header)
        .child(rows)
        .child(text_pieces)
        .child(page)
        .child(home)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chips_split_across_wrapped_rows() {
        // "ab cd ef" with code over "cd ef" (3..8), wrapped as rows "ab cd " / "ef".
        let text = "ab cd ef";
        let x = |i: usize| i as f32 * 10.;
        let frags = chip_fragments(text, &[3..8], &[0..6, 6..8], &x);
        assert_eq!(
            frags,
            vec![
                Fragment { row: 0, x0: 30., x1: 50., open_left: true, open_right: false },
                Fragment { row: 1, x0: 0., x1: 20., open_left: false, open_right: true },
            ]
        );
    }

    #[test]
    fn chips_skip_rows_outside_the_range() {
        let x = |i: usize| i as f32 * 10.;
        let frags = chip_fragments("aaaa bbbb", &[0..4], &[0..5, 5..9], &x);
        assert_eq!(frags.len(), 1);
        assert_eq!(frags[0].row, 0);
    }

    #[test]
    fn hills_stay_inside_the_cover() {
        let ok = |(x, y): (f32, f32)| (0. ..=COVER_W).contains(&x) && (0. ..=COVER_H).contains(&y);
        for (start, segs) in HILLS {
            assert!(ok(start));
            for (a, b, c) in segs {
                assert!(ok(a) && ok(b) && ok(c));
            }
            assert_eq!(segs[1].2.0, COVER_W);
        }
    }
}
