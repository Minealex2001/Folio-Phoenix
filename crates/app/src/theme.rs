//! All colours, fonts and sizes in one place, so a real design system can
//! replace this module later. Calm, editorial, paper-like dark theme.

use gpui::{
    App, Font, FontStyle, FontWeight, Global, Hsla, Pixels, SharedString, TextRun, Window, font, px, rgb, rgba,
};

/// User-visible product name; the only place UI text should take it from.
pub const APP_NAME: &str = "Folio";

/// Title of the main window: debug builds are marked so they cannot be mistaken
/// for the real app (they also use a different data folder, see `paths`).
pub const WINDOW_TITLE: &str = if cfg!(debug_assertions) { "Folio (dev)" } else { "Folio" };

pub struct Theme {
    // Surfaces
    pub bg: Hsla,
    pub sidebar_bg: Hsla,
    pub sidebar_hover: Hsla,
    pub sidebar_selected: Hsla,
    pub surface: Hsla,
    pub code_bg: Hsla,
    pub inline_code_bg: Hsla,
    pub callout_bg: Hsla,
    pub border: Hsla,
    pub divider: Hsla,
    pub scrollbar_thumb: Hsla,
    pub scrollbar_thumb_active: Hsla,
    pub editor_bg: Hsla,
    pub selection: Hsla,
    /// Dimming layer behind overlays (search, dialogs).
    pub backdrop: Hsla,
    pub overlay_bg: Hsla,

    // Text
    pub text: Hsla,
    pub text_muted: Hsla,
    pub text_faint: Hsla,
    /// Markdown markers shown dimmed while a block is edited.
    pub marker: Hsla,
    pub accent: Hsla,
    pub link: Hsla,
    pub error: Hsla,

    // Fonts (resolved against installed fonts at startup)
    pub serif: SharedString,
    pub sans: SharedString,
    pub mono: SharedString,

    // Sizes
    pub sidebar_width: Pixels,
    pub sidebar_row_height: Pixels,
    pub content_max_width: Pixels,
    pub content_pad_x: Pixels,
    pub indent_per_depth: Pixels,
    pub sidebar_indent_per_depth: Pixels,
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
    pub block_gap: Pixels,
    /// Hit area width of the page scrollbar (the visible thumb is thinner).
    pub scrollbar_width: Pixels,
    pub scrollbar_thumb_width: Pixels,
}

impl Global for Theme {}

const SERIF_CANDIDATES: &[&str] = &[
    "Source Serif 4",
    "Literata",
    "Newsreader",
    "Charter",
    "Iowan Old Style",
    "Georgia",
    "Constantia",
    "Cambria",
    "Palatino Linotype",
];
const SANS_CANDIDATES: &[&str] = &["Inter", "Segoe UI Variable Text", "Segoe UI", "Arial"];
const MONO_CANDIDATES: &[&str] = &[
    "JetBrains Mono",
    "Cascadia Mono",
    "Cascadia Code",
    "Consolas",
    "Courier New",
];

fn pick(installed: &[String], candidates: &[&str], fallback: &str) -> SharedString {
    for c in candidates {
        if installed.iter().any(|f| f.eq_ignore_ascii_case(c)) {
            return SharedString::from(c.to_string());
        }
    }
    SharedString::from(fallback.to_string())
}

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn ca(hex: u32) -> Hsla {
    rgba(hex).into()
}

impl Theme {
    pub fn dark(cx: &App) -> Self {
        let installed = cx.text_system().all_font_names();
        Self {
            bg: c(0x1a1917),
            sidebar_bg: c(0x211f1c),
            sidebar_hover: c(0x2a2724),
            sidebar_selected: c(0x34302b),
            surface: c(0x24221f),
            code_bg: c(0x201e1b),
            inline_code_bg: ca(0xffffff12),
            callout_bg: c(0x262320),
            border: c(0x34312c),
            divider: c(0x3a3631),
            scrollbar_thumb: ca(0xe8e4dc30),
            scrollbar_thumb_active: ca(0xe8e4dc60),
            editor_bg: c(0x22201d),
            selection: ca(0xc8956a40),
            backdrop: ca(0x00000099),
            overlay_bg: c(0x2b2825),

            text: c(0xe8e4dc),
            text_muted: c(0xa8a196),
            text_faint: c(0x6f695f),
            marker: c(0x6f695f),
            accent: c(0xc8956a),
            link: c(0xd9a57a),
            error: c(0xe07a6a),

            serif: pick(&installed, SERIF_CANDIDATES, "Georgia"),
            sans: pick(&installed, SANS_CANDIDATES, "Segoe UI"),
            mono: pick(&installed, MONO_CANDIDATES, "Consolas"),

            sidebar_width: px(260.),
            sidebar_row_height: px(28.),
            content_max_width: px(760.),
            content_pad_x: px(48.),
            indent_per_depth: px(24.),
            sidebar_indent_per_depth: px(14.),
            radius: px(7.),
            radius_small: px(4.),
            body_size: px(16.),
            small_size: px(12.5),
            code_size: px(14.),
            title_size: px(38.),
            h1_size: px(30.),
            h2_size: px(24.),
            h3_size: px(19.5),
            line_height: 1.6,
            heading_line_height: 1.3,
            block_gap: px(3.),
            scrollbar_width: px(14.),
            scrollbar_thumb_width: px(6.),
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
        for size in [self.body_size, self.small_size, self.body_size * 0.95] {
            shape(&self.sans, n, i, size);
        }
        shape(&self.sans, FontWeight::BOLD, i, self.body_size);
        shape(&self.sans, n, FontStyle::Italic, self.body_size);
        for size in [self.title_size, self.h1_size, self.h2_size, self.h3_size] {
            shape(&self.serif, FontWeight::SEMIBOLD, i, size);
        }
        shape(&self.mono, n, i, self.code_size);
        shape(&self.mono, n, i, self.body_size);
    }

    /// Layout constants for the row-height model (`heights.rs`).
    pub fn metrics(&self) -> crate::heights::Metrics {
        crate::heights::Metrics {
            body_size: f32::from(self.body_size),
            body_line_height: f32::from(self.body_line_height()),
            small_size: f32::from(self.small_size),
            code_size: f32::from(self.code_size),
            title_size: f32::from(self.title_size),
            heading_sizes: [f32::from(self.h1_size), f32::from(self.h2_size), f32::from(self.h3_size)],
            heading_line_height: self.heading_line_height,
            indent_per_depth: f32::from(self.indent_per_depth),
            block_gap: f32::from(self.block_gap),
            content_max_width: f32::from(self.content_max_width),
            content_pad_x: f32::from(self.content_pad_x),
        }
    }

    pub fn body_line_height(&self) -> Pixels {
        self.body_size * self.line_height
    }
}
