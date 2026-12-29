//! Thin adapter between the design system's `Tokens` and the page / editor code.
//!
//! `Tokens` (crate `folio-ui`) is the single source of style: every colour, font
//! and size below is derived from it, and `Theme` is rebuilt whenever the tokens
//! change (appearance, accent, title font). This is the only module of the app
//! that names colours, fonts or type scales.

use folio_ui::{Tokens, tokens};
use gpui::{
    App, Font, FontStyle, FontWeight, Global, Hsla, Pixels, SharedString, TextRun, Window, font,
};

/// User-visible product name; the only place UI text should take it from.
pub const APP_NAME: &str = "Folio";

/// Title of the main window: debug builds are marked so they cannot be mistaken
/// for the real app (they also use a different data folder, see `paths`).
pub const WINDOW_TITLE: &str = if cfg!(debug_assertions) { "Folio (dev)" } else { "Folio" };

/// The app's name for this build's identity: «Folio Nightly» in a Nightly, «Folio» otherwise (a
/// development build keeps showing «Folio»; only its window title and data folder tell it apart).
pub fn app_name() -> &'static str {
    if folio_update::identity().edition == folio_update::Edition::Nightly { folio_update::identity().display_name } else { APP_NAME }
}

/// Title of the main window (see [`WINDOW_TITLE`]; a Nightly says «Folio Nightly»).
pub fn window_title() -> &'static str {
    if folio_update::identity().edition == folio_update::Edition::Nightly { folio_update::identity().display_name } else { WINDOW_TITLE }
}

#[derive(Clone)]
pub struct Theme {
    /// The window is a phone: buttons over a block are icons, without their words.
    pub phone: bool,
    // Surfaces
    pub bg: Hsla,
    pub surface: Hsla,
    pub code_bg: Hsla,
    pub inline_code_bg: Hsla,
    /// Behind highlighted text, one per `folio_core::Highlight::ALL` colour.
    pub marks: [Hsla; 9],
    /// Behind a whole block, in the same order.
    pub grounds: [Hsla; 9],
    /// Letters, one per `folio_core::Ink::ALL` colour.
    pub inks: [Hsla; 9],
    pub callout_bg: Hsla,
    pub callout_border: Hsla,
    pub border: Hsla,
    pub divider: Hsla,
    pub scrollbar_thumb: Hsla,
    pub scrollbar_thumb_active: Hsla,
    pub editor_bg: Hsla,
    pub selection: Hsla,

    // Text
    pub text: Hsla,
    pub text_strong: Hsla,
    pub text_muted: Hsla,
    pub text_faint: Hsla,
    /// Markdown markers shown dimmed while a block is edited.
    pub marker: Hsla,
    pub accent: Hsla,
    pub link: Hsla,
    pub error: Hsla,
    /// Status colours for block appearance roles and task chips (see `appearance.rs`).
    pub danger_text: Hsla,
    pub warning: Hsla,
    pub info: Hsla,
    pub success: Hsla,
    pub violet: Hsla,
    pub accent_soft: Hsla,
    pub info_soft: Hsla,
    pub danger_soft: Hsla,
    pub warning_soft: Hsla,
    pub chip: Hsla,
    /// Syntax highlighting of code blocks (see `code.rs`).
    pub syn_keyword: Hsla,
    pub syn_string: Hsla,
    pub syn_number: Hsla,
    pub syn_comment: Hsla,
    pub syn_literal: Hsla,
    pub syn_type: Hsla,
    pub syn_removed: Hsla,

    // Fonts
    /// Family of the page title and headings (the user's title font).
    pub heading: SharedString,
    pub sans: SharedString,
    pub mono: SharedString,

    // Sizes
    pub content_max_width: Pixels,
    pub content_pad_x: Pixels,
    pub indent_per_depth: Pixels,
    pub radius: Pixels,
    pub radius_small: Pixels,
    pub body_size: Pixels,
    pub small_size: Pixels,
    pub code_size: Pixels,
    pub title_size: Pixels,
    pub h1_size: Pixels,
    pub h2_size: Pixels,
    pub h3_size: Pixels,
    /// Line height as a multiple of the font size.
    pub line_height: f32,
    pub heading_line_height: f32,
    pub title_line_height: f32,
    pub block_gap: Pixels,
    /// Hit area width of the page scrollbar (the visible thumb is thinner).
    pub scrollbar_width: Pixels,
    pub scrollbar_thumb_width: Pixels,
    /// Space above the heading levels.
    pub heading_top: [Pixels; 3],
    // Page header (breadcrumb, emoji, title).
    pub header_top: Pixels,
    pub crumb_height: Pixels,
    pub header_gap: Pixels,
    pub header_bottom: Pixels,
    pub emoji_size: Pixels,
    pub icon_size: Pixels,
    pub checkbox_size: Pixels,
    /// Space between a to-do checkbox and its text.
    pub todo_gap: Pixels,
}

impl Global for Theme {}

impl Theme {
    pub fn from_tokens(t: &Tokens) -> Self {
        Self {
            bg: t.bg_content,
            surface: t.surface,
            code_bg: t.surface_sunken,
            inline_code_bg: t.accent_highlight,
            marks: t.highlighters,
            grounds: t.highlighters.map(|h| t.block_ground(h)),
            inks: t.inks,
            callout_bg: t.accent_faint,
            callout_border: t.accent_border,
            border: t.border_subtle,
            divider: t.border,
            scrollbar_thumb: t.border_strong,
            scrollbar_thumb_active: t.text_faint,
            editor_bg: t.surface_sunken,
            selection: t.selection,

            text: t.text,
            text_strong: t.text_strong,
            text_muted: t.text_secondary,
            text_faint: t.text_faint,
            marker: t.text_faint,
            accent: t.accent,
            link: t.accent_text,
            error: t.danger,
            danger_text: t.danger_text,
            warning: t.warning,
            info: t.info,
            success: t.success,
            violet: t.violet,
            accent_soft: t.accent_soft,
            info_soft: t.info_soft,
            danger_soft: t.danger_soft,
            warning_soft: t.warning_soft,
            chip: t.chip,
            syn_keyword: t.violet,
            syn_string: t.success,
            syn_number: t.warning,
            syn_comment: t.text_faint,
            syn_literal: t.info,
            syn_type: t.accent_text,
            syn_removed: t.danger,

            heading: t.title_family(),
            sans: t.sans.clone(),
            mono: t.mono.clone(),

            content_max_width: t.content_max_width,
            phone: t.phone.is_some(),
            content_pad_x: if t.phone.is_some() { t.space_5 } else { t.space_10 },
            indent_per_depth: t.space_6,
            radius: t.radius_lg,
            radius_small: t.radius_xs,
            body_size: t.text_body,
            small_size: t.text_xs,
            code_size: t.text_md,
            title_size: t.text_title,
            h1_size: t.text_h2 * 1.2,
            h2_size: t.text_h2,
            h3_size: t.text_h2 * 0.82,
            line_height: t.line_relaxed,
            heading_line_height: t.line_tight + 0.1,
            title_line_height: t.line_tight,
            block_gap: t.space_0_5 * 1.5,
            scrollbar_width: t.space_3_5,
            scrollbar_thumb_width: t.space_1_5,
            heading_top: [t.space_5 + t.space_0_5, t.space_4, t.space_2_5],

            header_top: t.space_6,
            crumb_height: t.space_5,
            header_gap: t.space_3_5,
            header_bottom: t.space_5,
            emoji_size: t.icon_xl * 2.,
            icon_size: t.icon_md,
            checkbox_size: t.checkbox_size,
            todo_gap: t.space_2_5,
        }
    }

    /// Shape one short sample in every font/size/weight the first screen of a
    /// page uses, so font resolution and shaping caches are warm before the
    /// first page arrives (the first frame of a page is otherwise ~2x slower).
    /// Runs while the notebook opens in the background.
    pub fn warm_text(&self, window: &Window) {
        const SAMPLE: &str = "The quick brown fox jumps over the lazy dog 0123456789 \u{2022}\u{25e6}\u{25aa}\u{2713}\u{25b8}\u{25be} Untitled";
        let ts = window.text_system();
        let shape = |family: &SharedString, weight: FontWeight, style: FontStyle, size: Pixels| {
            let f: Font = Font { weight, style, ..font(family.clone()) };
            let run = TextRun {
                len: SAMPLE.len(),
                font: f,
                color: self.text,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            ts.shape_line(SharedString::from(SAMPLE), size, &[run], None);
        };
        let n = FontWeight::NORMAL;
        let i = FontStyle::Normal;
        for size in [self.body_size, self.small_size] {
            shape(&self.sans, n, i, size);
        }
        shape(&self.sans, FontWeight::BOLD, i, self.body_size);
        shape(&self.sans, n, FontStyle::Italic, self.body_size);
        for size in [self.title_size, self.h1_size, self.h2_size, self.h3_size] {
            shape(&self.heading, FontWeight::SEMIBOLD, i, size);
        }
        shape(&self.mono, n, i, self.code_size);
    }

    /// Colour of a highlighted code run.
    pub fn syntax_color(&self, tok: crate::code::Tok) -> Hsla {
        use crate::code::Tok;
        match tok {
            Tok::Keyword => self.syn_keyword,
            Tok::String => self.syn_string,
            Tok::Number => self.syn_number,
            Tok::Comment => self.syn_comment,
            Tok::Literal => self.syn_literal,
            Tok::Type => self.syn_type,
            Tok::Removed => self.syn_removed,
        }
    }

    /// Layout constants for the row-height model (`heights.rs`).
    pub fn metrics(&self) -> crate::heights::Metrics {
        let title_px = f32::from(self.title_size);
        crate::heights::Metrics {
            body_size: f32::from(self.body_size),
            body_line_height: f32::from(self.body_line_height()),
            small_size: f32::from(self.small_size),
            code_size: f32::from(self.code_size),
            title_size: title_px,
            title_line_height: title_px * self.title_line_height,
            heading_sizes: [f32::from(self.h1_size), f32::from(self.h2_size), f32::from(self.h3_size)],
            heading_line_height: self.heading_line_height,
            heading_top: self.heading_top.map(f32::from),
            indent_per_depth: f32::from(self.indent_per_depth),
            block_gap: f32::from(self.block_gap),
            content_max_width: f32::from(self.content_max_width),
            content_pad_x: f32::from(self.content_pad_x),
            header_fixed: f32::from(self.header_top + self.crumb_height + self.header_gap + self.header_bottom),
            header_emoji: f32::from(self.emoji_size + self.header_gap),
            todo_lead: f32::from(self.checkbox_size + self.todo_gap),
        }
    }

    pub fn body_line_height(&self) -> Pixels {
        self.body_size * self.line_height
    }
}

/// Rebuild the `Theme` whenever the tokens change. Call once at startup, after
/// `folio_ui::init`.
pub fn install(cx: &mut App) {
    let theme = Theme::from_tokens(tokens(cx));
    cx.set_global(theme);
    cx.observe_global::<Tokens>(|cx| {
        let theme = Theme::from_tokens(tokens(cx));
        cx.set_global(theme);
    })
    .detach();
}


/// The background of a highlight colour from a theme's `marks`.
pub fn mark(marks: &[Hsla; 9], h: folio_core::Highlight) -> Hsla {
    let i = folio_core::Highlight::ALL.iter().position(|x| *x == h).unwrap_or(0);
    marks[i]
}

/// The colour of an ink from a theme's `inks`.
pub fn ink(inks: &[Hsla; 9], i: folio_core::Ink) -> Hsla {
    let at = folio_core::Ink::ALL.iter().position(|x| *x == i).unwrap_or(0);
    inks[at]
}
