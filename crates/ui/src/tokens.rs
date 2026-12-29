//! Design tokens: every colour, font, size, radius and spacing value of Folio.
//! Derived from the validated mockup (2026-12-10). Components read these and
//! nothing else; there are no literal colours or pixel sizes elsewhere.

use web_time::Duration;

use crate::motion::Ease;
use gpui::{App, BoxShadow, Global, Hsla, Pixels, Rgba, SharedString, point, px};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Dark,
    Light,
}

/// Which family page titles and headings use (user preference).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleFont {
    Serif,
    Sans,
}

#[derive(Clone)]
pub struct Tokens {
    pub appearance: Appearance,

    // --- Surfaces, darkest/outermost first ---
    /// Behind everything (window edge, gallery background).
    pub bg_window: Hsla,
    /// Chrome: sidebar, tab strip, side panel.
    pub bg_chrome: Hsla,
    /// Where the page is written.
    pub bg_content: Hsla,
    /// Controls and cards sitting on chrome (notebook switcher, player, chat reply).
    pub surface_sunken: Hsla,
    /// Cards on the content area, toolbar buttons with a fill.
    pub surface: Hsla,
    /// Popovers, menus, dialogs.
    pub surface_raised: Hsla,
    /// Hovered or selected neutral row (tree row, menu item).
    pub surface_hover: Hsla,
    /// Hovered state of a raised surface (menu item, toast action).
    pub surface_raised_hover: Hsla,
    /// Chips, counters, keyboard hints.
    pub chip: Hsla,
    pub border_subtle: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    /// Dimming layer behind dialogs.
    pub backdrop: Hsla,

    // --- Text ---
    /// Titles and emphasised labels.
    pub text_strong: Hsla,
    pub text: Hsla,
    /// Navigation labels, toolbar icons.
    pub text_secondary: Hsla,
    /// Descriptions, secondary lines.
    pub text_muted: Hsla,
    /// Hints, metadata, placeholders (still 4.5:1 on the surfaces above).
    pub text_faint: Hsla,

    // --- Accent (user-selectable) ---
    pub accent: Hsla,
    /// Text or icon drawn on an accent fill.
    pub on_accent: Hsla,
    /// Selected navigation row, own chat bubble.
    pub accent_soft: Hsla,
    /// Callout background and its border, inline-code highlight.
    pub accent_faint: Hsla,
    pub accent_border: Hsla,
    pub accent_highlight: Hsla,
    /// Highlighter colours behind highlighted text, in the order of `folio_core::Highlight::ALL`. Muted
    /// in the dark theme so light text stays readable on them (text contrast 6.9–9.8:1 dark, 10.3–12.7:1
    /// light).
    pub highlighters: [Hsla; 9],
    /// Colours of letters, in the order of `folio_core::Ink::ALL`: at least 4.5:1 on the page and on
    /// a block with the background of any of them.
    pub inks: [Hsla; 9],
    pub selection: Hsla,
    /// Readable accent-tinted text or icon on `accent_soft` (avatar initial, player artwork).
    pub accent_text: Hsla,

    // --- Semantic ---
    pub danger: Hsla,
    pub danger_soft: Hsla,
    pub danger_border: Hsla,
    pub danger_text: Hsla,
    pub warning: Hsla,
    pub warning_soft: Hsla,
    pub warning_border: Hsla,
    pub info: Hsla,
    pub info_soft: Hsla,
    pub info_border: Hsla,
    pub success: Hsla,
    /// Fourth categorical hue (labels, avatars).
    pub violet: Hsla,

    // --- Fonts ---
    pub sans: SharedString,
    pub serif: SharedString,
    pub mono: SharedString,
    pub title_font: TitleFont,

    // --- Interaction ---
    /// Opacity of disabled controls.
    pub disabled_opacity: f32,
    /// Keyboard focus ring colour and width.
    pub focus_ring: Hsla,
    pub focus_ring_width: Pixels,
    /// When true, every animation collapses to an instant change; only opacity fades
    /// (at `motion_fast`) remain. Use [`crate::set_reduce_motion`] to change it.
    pub reduce_motion: bool,
    /// On a phone (a window this wide, and too narrow for the sidebar beside the page): see [`Tokens::set_phone`].
    pub phone: Option<Pixels>,
    /// Hover and press feedback.
    pub motion_fast: Duration,
    /// A control lighting up under the pointer.
    pub motion_hover: Duration,
    /// The same light going out: a little slower, so a pointer passing by leaves a soft trail.
    pub motion_leave: Duration,
    /// Toggles, tabs, selection.
    pub motion_base: Duration,
    /// Panels, dialogs, popovers.
    pub motion_slow: Duration,
    /// Page-level changes.
    pub motion_slower: Duration,
    /// Standard ease-out, for things entering.
    pub ease_out: Ease,
    /// Ease-in, for things leaving.
    pub ease_in: Ease,
    /// Ease-out with a slight overshoot, for small things (checkbox tick, switch thumb).
    pub ease_emphasized: Ease,

    // --- Type scale (px) ---
    pub text_2xs: Pixels, // 11   counters, avatars
    pub text_caption: Pixels, // 11.5 section labels, kbd hints, counters
    pub text_xs: Pixels,  // 12   status bar, metadata
    pub text_meta: Pixels, // 12.5 breadcrumb, property bar, player title, share
    pub text_sm: Pixels,  // 13   tree rows, tabs, toolbar
    pub text_md: Pixels,  // 13.5 navigation, buttons, chat
    pub text_lg: Pixels,  // 14.5 card titles
    pub text_body: Pixels, // 15  page text in components (callout, tasks)
    pub text_xl: Pixels,  // 16   page subtitle
    pub text_brand: Pixels, // 19  the "Folio" wordmark
    pub text_h2: Pixels,  // 22
    pub text_title: Pixels, // 38
    pub line_tight: f32,  // 1.15 titles
    pub line_normal: f32, // 1.45 UI text
    pub line_relaxed: f32, // 1.55 reading text

    // --- Spacing (4 px grid, with 2 px half steps) ---
    pub space_0_5: Pixels, // 2
    pub space_1: Pixels,   // 4
    pub space_1_5: Pixels, // 6
    pub space_2: Pixels,   // 8
    pub space_2_5: Pixels, // 10
    pub space_3: Pixels,   // 12
    pub space_3_5: Pixels, // 14
    pub space_4: Pixels,   // 16
    pub space_5: Pixels,   // 20
    pub space_6: Pixels,   // 24
    pub space_8: Pixels,   // 32
    pub space_10: Pixels,  // 40

    // --- Radii ---
    pub radius_xs: Pixels,   // 5  inline code, checkbox, kbd
    pub radius_sm: Pixels,   // 7  buttons, tree rows, chips
    pub radius_md: Pixels,   // 9  inputs, nav rows, tabs
    pub radius_lg: Pixels,   // 12 cards, callouts, bubbles
    pub radius_full: Pixels, // pills, avatars

    // --- Control sizes ---
    pub control_sm: Pixels, // 26 pill buttons, player buttons
    pub control_snug: Pixels, // 28 composer buttons
    pub control_md: Pixels, // 30 toolbar buttons
    pub control_field: Pixels, // 34 search button
    pub control_lg: Pixels, // 36 notebook switcher
    pub nav_row: Pixels,    // 32
    pub tree_row: Pixels,   // 28
    pub tree_indent: Pixels, // 16
    pub icon_xs: Pixels,    // 12
    pub icon_sm: Pixels,    // 14
    pub icon_md: Pixels,    // 16
    pub icon_lg: Pixels,    // 18
    pub icon_xl: Pixels,    // 22
    pub checkbox_size: Pixels, // 17
    pub switch_width: Pixels,  // 32
    pub switch_height: Pixels, // 18
    pub switch_thumb: Pixels,  // 14
    pub artwork_size: Pixels,  // 34 player artwork
    pub glyph_size: Pixels,    // 28 integration glyph
    pub cover_height: Pixels,  // 130
    pub progress_height: Pixels, // 3
    pub status_dot: Pixels,    // 7
    /// 1.5 px border (unchecked checkbox in the mockup).
    pub border_thick: Pixels,
    /// How far a control sinks while it is pressed.
    pub press_depth: Pixels, // 1
    pub slider_thumb: Pixels, // 16
    pub slider_track: Pixels, // 4

    // --- Layout ---
    pub sidebar_width: Pixels,     // 256, a measure for anything that wide
    pub side_panel_width: Pixels,  // 340, the same
    /// What the sidebar takes now: its own width, or the one the user gave it.
    pub sidebar: Pixels,
    /// What the side panel takes now, open.
    pub side_panel: Pixels,
    /// The widths the user gave them (sidebar, side panel).
    pub own_widths: (Option<f32>, Option<f32>),
    pub panel_rail_width: Pixels,  // 44  icon strip at the right edge (72 with names)
    /// The icons of the strip have their name below.
    pub rail_names: bool,
    pub density: Density,
    pub content_max_width: Pixels, // 760
    pub tab_strip_height: Pixels,  // 40
    pub toolbar_height: Pixels,    // 44
    pub status_bar_height: Pixels, // 28
    pub menu_width: Pixels,        // 236
    pub dialog_width: Pixels,      // 476
    pub toast_width: Pixels,       // 380
    pub palette_width: Pixels,     // 608
}

impl Global for Tokens {}

/// How big the letters, the rows and the buttons are. Every size of the tokens follows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Density {
    /// The sizes written in [`Tokens::new`]: small and close together.
    Compact,
    #[default]
    Normal,
    Large,
}

impl Density {
    fn scale(self) -> f32 {
        match self {
            Density::Compact => 1.,
            Density::Normal => 1.08,
            Density::Large => 1.2,
        }
    }
}

/// How narrow and how wide the user can make the sidebar.
pub const SIDEBAR_RANGE: (f32, f32) = (200., 480.);
/// The same for the side panel.
pub const PANEL_RANGE: (f32, f32) = (280., 900.);

const SERIF: &[&str] = &["Source Serif 4", "Source Serif 4 Variable", "Literata", "Newsreader", "Charter", "Georgia", "Cambria"];
const SANS: &[&str] = &["Inter Variable Text", "Inter Variable", "Inter", "Segoe UI Variable Text", "Segoe UI", "SF Pro Text", "Helvetica Neue", "Arial"];
const MONO: &[&str] = &["JetBrains Mono", "Cascadia Mono", "Cascadia Code", "Consolas", "Menlo", "Courier New"];

fn pick(installed: &[String], candidates: &[&str]) -> SharedString {
    // An empty list means there is no real text system (on macOS, gpui_platform built without its
    // `font-kit` feature; nothing is drawn then). Name the bundled family anyway, and the system's
    // monospace font.
    if installed.is_empty() {
        let mono = if cfg!(target_os = "macos") { "Menlo" } else { "Courier New" };
        let name = match candidates.first() {
            Some(c) if c.starts_with("Source Serif") => "Source Serif 4 Variable",
            Some(c) if c.starts_with("Inter") => "Inter Variable",
            _ => mono,
        };
        return SharedString::from(name);
    }
    let found = candidates.iter().find(|c| installed.iter().any(|f| f.eq_ignore_ascii_case(c)));
    SharedString::from(found.unwrap_or(candidates.last().unwrap()).to_string())
}

fn hex(v: u32) -> Hsla {
    gpui::rgb(v).into()
}

/// `t` of `a` over `base` (like CSS `color-mix(in srgb, a t%, base)`).
pub fn mix(a: Hsla, base: Hsla, t: f32) -> Hsla {
    let (a, b): (Rgba, Rgba) = (a.into(), base.into());
    let l = |x: f32, y: f32| x * t + y * (1. - t);
    Rgba { r: l(a.r, b.r), g: l(a.g, b.g), b: l(a.b, b.b), a: 1. }.into()
}

/// How much `a` and `b` differ, from 1 to 21 (WCAG 2).
pub fn contrast(a: Hsla, b: Hsla) -> f32 {
    let light = |c: Hsla| {
        let c: Rgba = c.into();
        let l = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * l(c.r) + 0.7152 * l(c.g) + 0.0722 * l(c.b)
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `t` of the way from `a` to `b`, the alpha included.
fn blend(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b): (Rgba, Rgba) = (a.into(), b.into());
    let l = |x: f32, y: f32| x + (y - x) * t;
    Rgba { r: l(a.r, b.r), g: l(a.g, b.g), b: l(a.b, b.b), a: l(a.a, b.a) }.into()
}

/// The colour of an ink on a dark page (on a light one it is `Ink::rgb`).
fn ink_on_dark(i: folio_core::Ink) -> u32 {
    use folio_core::Ink::*;
    match i {
        Gray => 0xa8a9a0,
        Brown => 0xcfa48c,
        Orange => 0xe8a068,
        Yellow => 0xdcbb62,
        Green => 0x8cc496,
        Blue => 0x88b9e6,
        Purple => 0xc0a2ea,
        Pink => 0xe895c1,
        Red => 0xf09088,
    }
}

impl Tokens {
    /// The background of a whole block in a highlighter colour: half of it, over the page.
    pub fn block_ground(&self, highlighter: Hsla) -> Hsla {
        blend(self.bg_content, highlighter, 0.5)
    }

    /// These tokens with their colours `t` of the way (0 to 1) from those of `from`: a change of theme or accent on
    /// its way. All else (sizes, fonts) is already the new.
    pub fn arriving(&self, from: &Tokens, t: f32) -> Tokens {
        let mut n = self.clone();
        macro_rules! colours {
            ($($f:ident),*) => { $( n.$f = blend(from.$f, self.$f, t); )* };
        }
        colours!(
            bg_window, bg_chrome, bg_content, surface_sunken, surface, surface_raised,
            surface_hover, surface_raised_hover, chip, border_subtle, border, border_strong,
            backdrop, text_strong, text, text_secondary, text_muted, text_faint,
            accent, on_accent, accent_soft, accent_faint, accent_border, accent_highlight,
            selection, accent_text, danger, danger_soft, danger_border, danger_text,
            warning, warning_soft, warning_border, info, info_soft, info_border,
            success, violet, focus_ring
        );
        for (n, (a, b)) in n.highlighters.iter_mut().zip(from.highlighters.iter().zip(&self.highlighters)) {
            *n = blend(*a, *b, t);
        }
        for (n, (a, b)) in n.inks.iter_mut().zip(from.inks.iter().zip(&self.inks)) {
            *n = blend(*a, *b, t);
        }
        n
    }

    /// The sizes of what has a width of its own, for a phone `w` wide (`None`: those of a computer).
    pub fn set_phone(&mut self, w: Option<Pixels>) {
        self.phone = w;
        let k = self.density.scale();
        // The columns beside the page grow half as much as the letters: the page needs the room.
        let half = 1. + (k - 1.) / 2.;
        let fit = |own: f32, gap: f32| w.map_or(px(own.round()), |w| px(own.round()).min(w - px(gap)));
        self.sidebar_width = if w.is_some() { fit(320., 56.) } else { fit(256. * half, 0.) };
        // A finger needs taller rows than a pointer.
        self.tree_row = px((if w.is_some() { 40. } else { 28. } * k).round());
        self.nav_row = px((if w.is_some() { 42. } else { 32. } * k).round());
        self.side_panel_width = fit(340. * half, 44.);
        self.dialog_width = fit(476. * k, 24.);
        self.toast_width = fit(380. * k, 24.);
        self.palette_width = fit(608. * k, 16.);
        let own = |own: Option<f32>, (min, max): (f32, f32), usual: Pixels| own.filter(|_| w.is_none()).map_or(usual, |o| px(o.clamp(min, max).round()));
        // The sidebar grows more than its text: with the same letters per row, a bigger size would cut more titles.
        let sidebar = match self.density {
            _ if w.is_some() => self.sidebar_width,
            Density::Compact => px(256.),
            Density::Normal => px(288.),
            Density::Large => px(320.),
        };
        self.sidebar = own(self.own_widths.0, SIDEBAR_RANGE, sidebar);
        self.side_panel = own(self.own_widths.1, PANEL_RANGE, self.side_panel_width);
        self.panel_rail_width = px((if self.rail_names { 72. } else { 44. } * k).round());
    }

    /// The widths the user gave the sidebar and the side panel (`None`: their own).
    pub fn set_widths(&mut self, sidebar: Option<f32>, panel: Option<f32>) {
        self.own_widths = (sidebar, panel);
        self.set_phone(self.phone);
    }

    /// How wide a window this wide would be for the same room beside the sidebar, had everything its compact
    /// size: what decides whether something fits compares this, not the window's width.
    pub fn plain_width(&self, window: Pixels) -> f32 {
        match self.phone {
            Some(_) => f32::from(window),
            None => f32::from(window - self.sidebar + px(256.)) / self.density.scale(),
        }
    }

    /// Names below the icons of the strip at the right edge.
    pub fn set_rail_names(&mut self, on: bool) {
        self.rail_names = on;
        self.set_phone(self.phone);
    }

    /// Scale the sizes. Only on tokens just made by [`Tokens::new`], which are those of [`Density::Compact`].
    pub fn set_density(&mut self, density: Density) {
        debug_assert_eq!(self.density, Density::Compact);
        self.density = density;
        let k = density.scale();
        // Letters go in half pixels, everything else in whole ones.
        for size in [
            &mut self.text_2xs, &mut self.text_caption, &mut self.text_xs, &mut self.text_meta, &mut self.text_sm, &mut self.text_md,
            &mut self.text_lg, &mut self.text_body, &mut self.text_xl, &mut self.text_brand, &mut self.text_h2, &mut self.text_title,
        ] {
            *size = px((f32::from(*size) * k * 2.).round() / 2.);
        }
        for size in [
            &mut self.control_sm, &mut self.control_snug, &mut self.control_md, &mut self.control_field, &mut self.control_lg, &mut self.tree_indent,
            &mut self.icon_xs, &mut self.icon_sm, &mut self.icon_md, &mut self.icon_lg, &mut self.icon_xl, &mut self.checkbox_size,
            &mut self.artwork_size, &mut self.glyph_size, &mut self.content_max_width, &mut self.tab_strip_height, &mut self.toolbar_height,
            &mut self.status_bar_height, &mut self.menu_width,
        ] {
            *size = px((f32::from(*size) * k).round());
        }
        self.set_phone(self.phone);
    }

    pub const DEFAULT_ACCENT_DARK: u32 = 0xa9c06a;
    pub const DEFAULT_ACCENT_LIGHT: u32 = 0x5f7a2e;

    pub fn new(appearance: Appearance, cx: &App) -> Self {
        let installed = cx.text_system().all_font_names();
        if std::env::var_os("FOLIO_DEBUG_FONTS").is_some() {
            let some: Vec<&String> = installed.iter().filter(|f| ["source", "inter", "georgia", "menlo", "helvetica"].iter().any(|k| f.to_lowercase().contains(k))).collect();
            eprintln!("[folio-ui] {} font families; matching: {some:?}", installed.len());
        }
        Self::with_fonts(appearance, &installed)
    }

    fn with_fonts(appearance: Appearance, installed: &[String]) -> Self {
        let dark = appearance == Appearance::Dark;
        let p = |d: u32, l: u32| hex(if dark { d } else { l });
        let mut t = Self {
            appearance,
            bg_window: p(0x111210, 0xe9e8e1),
            bg_chrome: p(0x141513, 0xf1f0ea),
            bg_content: p(0x181917, 0xfbfaf6),
            surface_sunken: p(0x1b1c19, 0xf7f6f1),
            surface: p(0x1e1f1c, 0xffffff),
            surface_raised: p(0x232421, 0xffffff),
            surface_hover: p(0x242522, 0xe6e5dd),
            surface_raised_hover: p(0x2c2d29, 0xf0efe8),
            chip: p(0x262724, 0xe4e3db),
            border_subtle: p(0x222320, 0xe2e1d9),
            border: p(0x2a2b27, 0xd8d7ce),
            border_strong: p(0x33342f, 0xc4c3b9),
            backdrop: gpui::rgba(if dark { 0x00000099 } else { 0x2b2c2766 }).into(),

            text_strong: p(0xf4f3ed, 0x191a16),
            text: p(0xecebe5, 0x23241f),
            text_secondary: p(0xb4b5ab, 0x4b4c45),
            text_muted: p(0xa3a49b, 0x5c5d55),
            text_faint: p(0x8a8b82, 0x6c6d64),

            accent: hex(0),
            on_accent: hex(0),
            accent_soft: hex(0),
            accent_faint: hex(0),
            accent_border: hex(0),
            accent_highlight: hex(0),
            selection: hex(0),
            accent_text: hex(0),
            highlighters: [p(0x5c4e12, 0xfbe98a), p(0x2e4b29, 0xc8edb4), p(0x582a47, 0xf8c8e2), p(0x24405f, 0xc6dafa), p(0x5e3719, 0xfbcfa0), p(0x3d3e39, 0xdedcd5), p(0x4a372b, 0xe8d3c4), p(0x412f5c, 0xdfd0f5), p(0x5f2a28, 0xfac5bf)],
            inks: folio_core::Ink::ALL.map(|i| {
                let (r, g, b) = i.rgb();
                p(ink_on_dark(i), u32::from_be_bytes([0, r, g, b]))
            }),

            danger: p(0xe5735f, 0xc2412d),
            danger_soft: p(0x2a1d1a, 0xfbe9e5),
            danger_border: p(0x4a2c26, 0xf0c4bb),
            danger_text: p(0xf0b3a6, 0x9a2f1f),
            warning: p(0xd9a066, 0xa86a1c),
            warning_soft: hex(0),
            warning_border: hex(0),
            info: p(0x8fb6d9, 0x2f6f9f),
            info_soft: hex(0),
            info_border: hex(0),
            success: p(0xa9c06a, 0x5f7a2e),
            violet: p(0xb9a5e6, 0x6b53b5),

            sans: pick(installed, SANS),
            serif: pick(installed, SERIF),
            mono: pick(installed, MONO),
            title_font: TitleFont::Serif,

            disabled_opacity: 0.45,
            focus_ring: hex(0),
            focus_ring_width: px(2.),
            reduce_motion: false,
            phone: None,
            motion_fast: Duration::from_millis(90),
            motion_hover: Duration::from_millis(120),
            motion_leave: Duration::from_millis(200),
            motion_base: Duration::from_millis(160),
            motion_slow: Duration::from_millis(240),
            motion_slower: Duration::from_millis(400),
            ease_out: Ease::Out,
            ease_in: Ease::In,
            ease_emphasized: Ease::Emphasized,

            text_2xs: px(11.),
            text_caption: px(11.5),
            text_xs: px(12.),
            text_meta: px(12.5),
            text_sm: px(13.),
            text_md: px(13.5),
            text_lg: px(14.5),
            text_body: px(15.),
            text_xl: px(16.),
            text_brand: px(19.),
            text_h2: px(22.),
            text_title: px(38.),
            line_tight: 1.15,
            line_normal: 1.45,
            line_relaxed: 1.55,

            space_0_5: px(2.),
            space_1: px(4.),
            space_1_5: px(6.),
            space_2: px(8.),
            space_2_5: px(10.),
            space_3: px(12.),
            space_3_5: px(14.),
            space_4: px(16.),
            space_5: px(20.),
            space_6: px(24.),
            space_8: px(32.),
            space_10: px(40.),

            radius_xs: px(5.),
            radius_sm: px(7.),
            radius_md: px(9.),
            radius_lg: px(12.),
            radius_full: px(999.),

            control_sm: px(26.),
            control_snug: px(28.),
            control_md: px(30.),
            control_field: px(34.),
            control_lg: px(36.),
            nav_row: px(32.),
            tree_row: px(28.),
            tree_indent: px(16.),
            icon_xs: px(12.),
            icon_sm: px(14.),
            icon_md: px(16.),
            icon_lg: px(18.),
            icon_xl: px(22.),
            checkbox_size: px(17.),
            switch_width: px(32.),
            switch_height: px(18.),
            switch_thumb: px(14.),
            artwork_size: px(34.),
            glyph_size: px(28.),
            cover_height: px(130.),
            progress_height: px(3.),
            status_dot: px(7.),
            border_thick: px(1.5),
            press_depth: px(1.),
            slider_thumb: px(16.),
            slider_track: px(4.),

            sidebar_width: px(256.),
            side_panel_width: px(340.),
            sidebar: px(256.),
            side_panel: px(340.),
            own_widths: (None, None),
            panel_rail_width: px(44.),
            rail_names: false,
            density: Density::Compact,
            content_max_width: px(760.),
            tab_strip_height: px(40.),
            toolbar_height: px(44.),
            status_bar_height: px(28.),
            menu_width: px(236.),
            dialog_width: px(476.),
            toast_width: px(380.),
            palette_width: px(608.),
        };
        t.set_accent(hex(if dark { Self::DEFAULT_ACCENT_DARK } else { Self::DEFAULT_ACCENT_LIGHT }));
        t
    }

    /// Change the accent; every derived accent colour follows.
    pub fn set_accent(&mut self, accent: Hsla) {
        let dark = self.appearance == Appearance::Dark;
        self.accent = accent;
        self.on_accent = hex(if dark { 0x161a0c } else { 0xffffff });
        self.accent_soft = mix(accent, self.bg_chrome, if dark { 0.20 } else { 0.18 });
        self.accent_faint = mix(accent, self.bg_content, 0.11);
        self.accent_border = mix(accent, self.bg_content, 0.32);
        self.accent_highlight = mix(accent, self.bg_content, 0.24);
        self.selection = mix(accent, self.bg_content, 0.30);
        self.accent_text = if dark { mix(accent, hex(0xffffff), 0.55) } else { mix(accent, hex(0x000000), 0.62) };
        self.focus_ring = accent;
        // Semantic hues keep their own soft and border tints, derived like the accent ones.
        let base = self.bg_content;
        self.warning_soft = mix(self.warning, base, 0.14);
        self.warning_border = mix(self.warning, base, 0.35);
        self.info_soft = mix(self.info, base, 0.14);
        self.info_border = mix(self.info, base, 0.35);
    }

    /// `rgb` (`0xRRGGBB`) as it reads here: lightened over dark and darkened over light, so that what is written with it
    /// and over it can be read (4.5 to 1).
    pub fn readable(&self, rgb: u32) -> Hsla {
        let dark = self.appearance == Appearance::Dark;
        let mut c = if dark { mix(hex(rgb), hex(0xffffff), 0.58) } else { hex(rgb) };
        let over = hex(if dark { 0x161a0c } else { 0xffffff });
        let by = if dark { 0.01 } else { -0.01 };
        while contrast(c, over).min(contrast(c, self.bg_content)) < 4.5 && c.l + by > 0. && c.l + by < 1. {
            c.l += by;
        }
        c
    }

    /// «OLED»: the dark look with its background off. What is raised over it still shows its edge.
    pub fn set_oled(&mut self) {
        self.bg_window = hex(0);
        self.bg_chrome = hex(0);
        self.bg_content = hex(0);
        self.surface_sunken = hex(0x0a0a09);
        self.surface = hex(0x0e0e0d);
        self.surface_raised = hex(0x151614);
        self.surface_hover = hex(0x1b1c19);
        self.surface_raised_hover = hex(0x242522);
        self.chip = hex(0x1e1f1c);
        self.set_accent(self.accent);
    }

    /// Family for page titles and headings, per the user's preference.
    pub fn title_family(&self) -> SharedString {
        match self.title_font {
            TitleFont::Serif => self.serif.clone(),
            TitleFont::Sans => self.sans.clone(),
        }
    }

    /// Shadow for popovers, menus and dialogs.
    pub fn shadow_raised(&self) -> Vec<BoxShadow> {
        let alpha = if self.appearance == Appearance::Dark { 0.45 } else { 0.16 };
        vec![BoxShadow {
            color: Hsla { h: 0., s: 0., l: 0., a: alpha },
            offset: point(px(0.), px(8.)),
            blur_radius: px(24.),
            spread_radius: px(0.),
            inset: false,
        }]
    }
}

/// Install the tokens. Call once at startup, before any window opens.
pub fn init(cx: &mut App, appearance: Appearance) {
    // The bundled Inter and Source Serif 4 must be known before the families are chosen.
    crate::assets::register_fonts(cx);
    let t = Tokens::new(appearance, cx);
    cx.set_global(t);
}

/// Switch between dark and light, keeping the accent only if it was customised
/// is the caller's business: this resets to that appearance's defaults.
pub fn set_appearance(cx: &mut App, appearance: Appearance) {
    let (title_font, reduce_motion, density) = {
        let old = cx.global::<Tokens>();
        (old.title_font, old.reduce_motion, old.density)
    };
    let mut t = Tokens::new(appearance, cx);
    t.set_density(density);
    t.title_font = title_font;
    t.reduce_motion = reduce_motion;
    cx.set_global(t);
    cx.refresh_windows();
}

pub fn tokens(cx: &App) -> &Tokens {
    cx.global::<Tokens>()
}

/// Turn reduced motion on or off for the whole app.
pub fn set_reduce_motion(cx: &mut App, reduce: bool) {
    cx.global_mut::<Tokens>().reduce_motion = reduce;
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_colour_can_be_read() {
        for look in [Appearance::Light, Appearance::Dark] {
            let t = Tokens::with_fonts(look, &[]);
            for rgb in [0x000000, 0xffffff, 0xffee00, 0x0000ff, 0x5e7a2e, 0x55574f, 0xff0000] {
                let mut t = t.clone();
                let c = t.readable(rgb);
                t.set_accent(c);
                assert!(contrast(c, t.bg_content) >= 4.4 && contrast(c, t.on_accent) >= 4.4, "{rgb:06x}");
            }
        }
        assert!((contrast(hex(0), hex(0xffffff)) - 21.).abs() < 0.01);
    }

    #[test]
    fn coloured_letters_can_be_read() {
        let mut oled = Tokens::with_fonts(Appearance::Dark, &[]);
        oled.set_accent(hex(Tokens::DEFAULT_ACCENT_DARK));
        oled.set_oled();
        for t in [Tokens::with_fonts(Appearance::Light, &[]), Tokens::with_fonts(Appearance::Dark, &[]), oled] {
            for (n, ink) in t.inks.into_iter().enumerate() {
                assert!(contrast(ink, t.bg_content) >= 4.5, "{:?} ink {n}", t.appearance);
                for h in t.highlighters {
                    assert!(contrast(ink, t.block_ground(h)) >= 4.5, "{:?} ink {n} on a block", t.appearance);
                }
            }
            for h in t.highlighters {
                assert!(contrast(t.text, h) >= 6.5 && contrast(t.text, t.block_ground(h)) >= 6.5);
            }
        }
    }

    #[test]
    fn sizes_grow_together() {
        let with = |d: Density| {
            let mut t = Tokens::with_fonts(Appearance::Light, &[]);
            t.set_density(d);
            t
        };
        let (small, normal, large) = (with(Density::Compact), with(Density::Normal), with(Density::Large));
        for size in [|t: &Tokens| t.text_sm, |t: &Tokens| t.text_body, |t: &Tokens| t.tree_row, |t: &Tokens| t.control_md, |t: &Tokens| t.sidebar, |t: &Tokens| t.dialog_width] {
            assert!(size(&small) < size(&normal) && size(&normal) < size(&large));
        }
        assert_eq!((small.text_sm, small.tree_row, small.sidebar), (px(13.), px(28.), px(256.)), "compact is what there was");
        assert_eq!(normal.text_sm, px(14.));
    }

    #[test]
    fn the_widths_of_the_user() {
        let mut t = Tokens::with_fonts(Appearance::Light, &[]);
        t.set_widths(Some(330.), Some(9000.));
        assert_eq!((t.sidebar, t.side_panel), (px(330.), px(PANEL_RANGE.1)));
        assert_eq!(t.sidebar_width, px(256.), "only the sidebar itself");
        t.set_phone(Some(px(400.)));
        assert!(t.sidebar <= px(344.) && t.side_panel <= px(356.), "a phone has its own");
        t.set_phone(None);
        t.set_widths(None, None);
        assert_eq!((t.sidebar, t.side_panel), (t.sidebar_width, t.side_panel_width));
    }
}
