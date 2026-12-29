//! «¿De dónde vienes?»: first the application the notes come from, and then only how to take them out of it
//! (mockup `crates/ui/mockup/importar/`, approved by the owner, 2026-12-28).
//!
//! The steps are the ones each application's own help gives (read 2026-12-28): Notion
//! <https://www.notion.com/help/export-your-content>, OneNote «Export OneNote notebooks» in support.microsoft.com,
//! Evernote «Export notes and notebooks as ENEX or HTML» in help.evernote.com, Obsidian <https://obsidian.md/help/data-storage>;
//! and (2026-12-29) Google Docs <https://support.google.com/docs/answer/49114>, Keep
//! <https://support.google.com/keep/answer/10017039>, Trello <https://support.atlassian.com/trello/docs/exporting-data-from-trello/>.

use folio_core::extensions::ids;
use folio_ui::tap;
use folio_ui::motion::fade_in;
use folio_ui::prelude::*;
use folio_ui::{Tokens, service_tile};
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, div};

use super::{ImpexView, Phase};
use crate::registry::registry;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Notion,
    OneNote,
    Evernote,
    Obsidian,
    Word,
    Keep,
    Trello,
    /// Loose files, a folder, a backup: they need no steps.
    Files,
}

impl Source {
    pub(super) const APPS: [Source; 7] = [Source::Notion, Source::OneNote, Source::Evernote, Source::Obsidian, Source::Word, Source::Keep, Source::Trello];

    /// The name of its logo (`crates/ui/assets/services`).
    pub(super) fn logo(self) -> &'static str {
        match self {
            Source::Notion => "notion",
            Source::OneNote => "onenote",
            Source::Evernote => "evernote",
            Source::Obsidian => "obsidian",
            Source::Word => "word",
            Source::Keep => "keep",
            Source::Trello => "trello",
            Source::Files => "",
        }
    }

    /// A trade mark: the same in every language.
    pub(super) fn name(self) -> &'static str {
        match self {
            Source::Notion => "Notion",
            Source::OneNote => "OneNote",
            Source::Evernote => "Evernote",
            Source::Obsidian => "Obsidian",
            Source::Word => "Word",
            Source::Keep => "Google Keep",
            Source::Trello => "Trello",
            Source::Files => "",
        }
    }

    fn detail(self) -> String {
        match self {
            Source::Notion if !CONNECT => folio_i18n::tr!("data-impex-from-notion-web"),
            Source::Notion => folio_i18n::tr!("data-impex-from-notion"),
            Source::OneNote => folio_i18n::tr!("data-impex-from-onenote"),
            Source::Evernote => ".enex".into(),
            Source::Obsidian => folio_i18n::tr!("data-impex-from-obsidian"),
            Source::Word => folio_i18n::tr!("data-impex-from-word"),
            Source::Keep => folio_i18n::tr!("data-impex-from-keep"),
            Source::Trello => folio_i18n::tr!("data-impex-from-trello"),
            Source::Files => String::new(),
        }
    }

    fn steps(self) -> Vec<String> {
        match self {
            Source::Notion => vec![folio_i18n::tr!("data-impex-notion-step-1"), folio_i18n::tr!("data-impex-notion-step-2"), folio_i18n::tr!("data-impex-notion-step-3")],
            Source::OneNote => vec![folio_i18n::tr!("data-impex-onenote-step-1"), folio_i18n::tr!("data-impex-onenote-step-2"), folio_i18n::tr!("data-impex-onenote-step-3")],
            Source::Evernote => vec![folio_i18n::tr!("data-impex-evernote-step-1"), folio_i18n::tr!("data-impex-evernote-step-2"), folio_i18n::tr!("data-impex-evernote-step-3")],
            Source::Obsidian => vec![folio_i18n::tr!("data-impex-obsidian-step-1"), folio_i18n::tr!("data-impex-obsidian-step-2")],
            Source::Word => vec![folio_i18n::tr!("data-impex-word-step-1"), folio_i18n::tr!("data-impex-word-step-2"), folio_i18n::tr!("data-impex-word-step-3")],
            Source::Keep => vec![folio_i18n::tr!("data-impex-keep-step-1"), folio_i18n::tr!("data-impex-keep-step-2"), folio_i18n::tr!("data-impex-keep-step-3")],
            Source::Trello => vec![folio_i18n::tr!("data-impex-trello-step-1"), folio_i18n::tr!("data-impex-trello-step-2"), folio_i18n::tr!("data-impex-trello-step-3")],
            Source::Files => Vec::new(),
        }
    }

    /// Its notes are a folder, not files.
    pub(super) fn folders(self) -> bool {
        self == Source::Obsidian
    }
}

/// «Conectar con Notion» can be offered (a browser cannot ask Notion).
const CONNECT: bool = cfg!(not(target_arch = "wasm32"));

/// The tile of a source that is not an application.
fn plain_tile(t: &Tokens, icon: IconName) -> gpui::Div {
    div().flex_none().size(t.control_lg).rounded(t.radius_md).bg(t.surface_sunken).border_1().border_color(t.border_subtle).flex().items_center().justify_center().child(Icon::new(icon).size(t.icon_md).color(t.accent_text))
}

pub(super) fn caption(t: &Tokens, text: String) -> gpui::Div {
    div().text_size(t.text_xs).font_weight(FontWeight::MEDIUM).text_color(t.text_muted).child(text.to_uppercase())
}

/// Numbered lines; the last thing of a line is what it has at its end (a button).
pub(super) fn numbered(t: &Tokens, lines: Vec<(String, Option<AnyElement>)>) -> AnyElement {
    let rows = lines.into_iter().enumerate().map(|(i, (text, end))| {
        let row = div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .min_h(t.control_lg)
            .py(t.space_1_5)
            .border_t_1()
            .border_color(t.border_subtle)
            .child(
                div()
                    .flex_none()
                    .size(t.control_sm)
                    .rounded_full()
                    .bg(t.accent_soft)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(t.text_sm)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.accent_text)
                    .child((i + 1).to_string()),
            )
            .child(div().flex_1().min_w_0().text_color(t.text).child(text))
            .children(end);
        fade_in(row, SharedString::from(format!("step-{i}")), t).into_any_element()
    });
    div().flex().flex_col().pb(t.space_2).children(rows).into_any_element()
}

impl ImpexView {
    pub(super) fn go(&mut self, phase: Phase, cx: &mut Context<Self>) {
        self.phase = phase;
        cx.notify();
    }

    /// What the steps of an application come after.
    pub(super) fn before_steps(&self) -> Phase {
        if self.source == Source::Notion && CONNECT { Phase::NotionWays } else { Phase::Choose }
    }

    pub(super) fn steps_title(&self) -> String {
        if self.source == Source::Notion { folio_i18n::tr!("data-impex-notion-zip-title") } else { self.source.name().to_string() }
    }

    fn pick_app(&mut self, app: Source, cx: &mut Context<Self>) {
        self.source = app;
        let to = if app == Source::Notion && CONNECT { Phase::NotionWays } else { Phase::Steps };
        self.go(to, cx);
    }

    pub(super) fn sources(&self, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        type Act = Box<dyn Fn(&mut ImpexView, &mut Context<ImpexView>)>;
        let card = |id: String, tile: gpui::Div, title: String, detail: String, act: Act, cx: &mut Context<Self>| {
            tap(SharedString::from(id))
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(t.space_3)
                .p(t.space_3)
                .rounded(t.radius_lg)
                .border_1()
                .border_color(t.border)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_hover))
                .on_click(cx.listener(move |this, _, _, cx| act(this, cx)))
                .child(tile)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_color(t.text_strong).font_weight(FontWeight::MEDIUM).child(title))
                        .child(div().text_size(t.text_sm).text_color(t.text_muted).child(detail)),
                )
                .into_any_element()
        };
        // Two in a row; one, on a phone.
        let grid = |cards: Vec<AnyElement>| {
            let n = if t.phone.is_some() { 1 } else { 2 };
            let mut rows = div().flex().flex_col().gap(t.space_2);
            let mut cards = cards.into_iter().peekable();
            while cards.peek().is_some() {
                let mut row = div().flex().gap(t.space_2);
                for _ in 0..n {
                    row = row.child(cards.next().unwrap_or_else(|| div().flex_1().p(t.space_3).border_1().border_color(gpui::transparent_black()).into_any_element()));
                }
                rows = rows.child(row);
            }
            rows.into_any_element()
        };
        let mut out = Vec::new();
        if self.data.is_some() && !cfg!(target_arch = "wasm32") {
            out.push(grid_one(card("imp-old".into(), plain_tile(t, IconName::Leaf), folio_i18n::tr!("data-impex-prev-folio"), folio_i18n::tr!("data-impex-from-old"), Box::new(|this, cx| this.open_old(cx)), cx)));
        }
        let apps = Source::APPS
            .into_iter()
            .map(|a| card(format!("imp-{}", a.logo()), service_tile(t, a.logo(), t.control_lg).unwrap_or_else(|| plain_tile(t, IconName::Puzzle)), a.name().into(), a.detail(), Box::new(move |this, cx| this.pick_app(a, cx)), cx))
            .collect();
        out.push(grid(apps));
        let pick = |folders: bool| -> Act {
            Box::new(move |this, cx| {
                this.source = Source::Files;
                this.pick_sources(folders, cx)
            })
        };
        let mut others = Vec::new();
        // What the registry has that is not one of those applications; an importer of an extension, with its own words.
        for i in registry().importers() {
            let (icon, title, detail, folders) = match i.id.as_str() {
                ids::IMPORT_NOTION | ids::IMPORT_ONENOTE | ids::IMPORT_EVERNOTE | ids::IMPORT_WORD | ids::IMPORT_KEEP | ids::IMPORT_TRELLO => continue,
                ids::IMPORT_MARKDOWN => (IconName::FileText, folio_i18n::tr!("data-impex-from-files"), folio_i18n::tr!("data-impex-from-files-detail"), false),
                ids::IMPORT_FOLDER => (IconName::Folder, folio_i18n::tr!("data-impex-from-folder"), folio_i18n::tr!("data-impex-from-folder-detail"), true),
                ids::IMPORT_BACKUP => (IconName::ShieldCheck, folio_i18n::tr!("data-impex-from-backup"), ".foliobackup".into(), false),
                _ => (IconName::Puzzle, i.label.clone(), i.description.clone(), false),
            };
            others.push(card(format!("imp-{}", i.id), plain_tile(t, icon), title, detail, pick(folders), cx));
        }
        out.push(caption(t, folio_i18n::tr!("data-impex-from-others")).pt(t.space_2).into_any_element());
        out.push(grid(others));
        out
    }

    pub(super) fn steps(&self, t: &Tokens) -> Vec<AnyElement> {
        let mut out = vec![
            numbered(t, self.source.steps().into_iter().map(|s| (s, None)).collect()),
        ];
        if self.source == Source::OneNote {
            out.push(div().text_size(t.text_sm).text_color(t.text_muted).child(folio_i18n::tr!("data-impex-onenote-note")).into_any_element());
        }
        out
    }

    pub(super) fn notion_ways(&self, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let way = |id: &'static str, title: String, detail: String, tag: Option<String>, to: Phase, cx: &mut Context<Self>| {
            tap(id)
                .flex()
                .flex_col()
                .gap(t.space_1)
                .p(t.space_4)
                .rounded(t.radius_lg)
                .border_1()
                .border_color(t.border)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_hover))
                .on_click(cx.listener(move |this, _, _, cx| if to == Phase::Connect { this.open_connect(cx) } else { this.go(to, cx) }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .child(div().flex_1().min_w_0().text_color(t.text_strong).font_weight(FontWeight::MEDIUM).child(title))
                        .children(tag.map(|s| div().flex_none().px(t.space_2).rounded(t.radius_sm).bg(t.accent_soft).text_size(t.text_xs).text_color(t.accent_text).child(s))),
                )
                .child(div().text_color(t.text_muted).child(detail))
                .into_any_element()
        };
        vec![
            way("notion-connect", folio_i18n::tr!("data-impex-notion-connect"), folio_i18n::tr!("data-impex-notion-connect-detail"), Some(folio_i18n::tr!("data-impex-notion-more")), Phase::Connect, cx),
            way("notion-zip", folio_i18n::tr!("data-impex-notion-zip"), folio_i18n::tr!("data-impex-notion-zip-detail"), None, Phase::Steps, cx),
        ]
    }
}

/// A card alone in its row.
fn grid_one(card: AnyElement) -> AnyElement {
    div().flex().child(card).into_any_element()
}
