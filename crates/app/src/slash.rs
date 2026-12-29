//! The `/` menu: which commands it offers, how it filters them and when it opens. Pure logic,
//! no GPUI drawing (the menu itself is drawn by `page_ext.rs`). The commands come from the
//! extension registry (`folio_core::extensions`); this file only maps Folio's own to their
//! native action and icon.
//!
//! Behaviour follows the Flutter app (`FEATURES.md` section 6): the list is
//! filtered by what is typed after the `/`, types used recently come first,
//! arrows move, Enter confirms, Esc closes. It opens when a `/` is typed at the
//! start of a block or after a space.

use folio_i18n::tr;
use std::collections::HashMap;

use folio_core::extensions::{CommandDesc, Registry};
use folio_ui::IconName;

pub use crate::registry::registry;

/// How the page carries out Folio's own commands (see [`SlashAction::of_id`]). A command with
/// no native action (an extension's) that makes a block is inserted generically.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlashAction {
    Paragraph,
    H1,
    H2,
    H3,
    Quote,
    Divider,
    Callout,
    Bullet,
    Numbered,
    Todo,
    Toggle,
    Image,
    Code,
    Table,
    /// Rich task block (title, date, priority, status).
    Task,
    /// Kanban board block.
    Board,
    /// Database block (typed rows, several views).
    Database,
    /// A database that starts with its chart.
    Chart,
    /// Infinite canvas block.
    Canvas,
    /// LaTeX equation block.
    Equation,
    /// Mermaid diagram block.
    Mermaid,
    Bookmark,
    File,
    Audio,
    Video,
    Embed,
    /// Drive block: visual folders of attached files.
    Drive,
    /// Another page shown inside this one, live (`page_embed.rs`).
    PageEmbed,
    /// Two or three columns of blocks.
    Columns,
    /// A button that inserts a set of blocks.
    TemplateButton,
    /// A new page under this one, and the link to it here.
    ChildPage,
    /// This block, the same on other pages (`page_synced.rs`).
    Synced,
    /// The index of the page's headings.
    Toc,
    /// The pages above this one.
    Breadcrumb,
    /// Opens the `@` menu.
    MentionPage,
    /// Inline command: insert today's date as text.
    InsertDate,
    /// Inline command: an inline formula `\(\)` with the caret inside.
    InlineEquation,
    /// Inline command: duplicate the previous block.
    DuplicatePrev,
    /// Opens «Convertir en» for this block.
    Convert,
    /// Quill writes here (the prompt bar in the page).
    Quill,
    /// Quill draws a picture here.
    QuillImage,
    /// Quill translates the page, each block with its translation under it.
    QuillTranslatePage,
}

/// Folio's own commands: registry id, native action and icon.
const NATIVE: &[(&str, SlashAction, IconName)] = &[
    ("folio.command.paragraph", SlashAction::Paragraph, IconName::Type),
    ("folio.command.h1", SlashAction::H1, IconName::Heading1),
    ("folio.command.h2", SlashAction::H2, IconName::Heading2),
    ("folio.command.h3", SlashAction::H3, IconName::Heading3),
    ("folio.command.quote", SlashAction::Quote, IconName::Quote),
    ("folio.command.divider", SlashAction::Divider, IconName::Minus),
    ("folio.command.callout", SlashAction::Callout, IconName::Info),
    ("folio.command.bullet", SlashAction::Bullet, IconName::List),
    ("folio.command.numbered", SlashAction::Numbered, IconName::ListOrdered),
    ("folio.command.todo", SlashAction::Todo, IconName::SquareCheck),
    ("folio.command.toggle", SlashAction::Toggle, IconName::ChevronRight),
    ("folio.command.image", SlashAction::Image, IconName::Image),
    ("folio.command.code", SlashAction::Code, IconName::Code),
    ("folio.command.table", SlashAction::Table, IconName::Table),
    ("folio.command.task", SlashAction::Task, IconName::ListChecks),
    ("folio.command.board", SlashAction::Board, IconName::LayoutGrid),
    ("folio.command.database", SlashAction::Database, IconName::Table),
    ("folio.command.chart", SlashAction::Chart, IconName::ChartPie),
    ("folio.command.canvas", SlashAction::Canvas, IconName::Pencil),
    ("folio.command.equation", SlashAction::Equation, IconName::Hash),
    ("folio.command.mermaid", SlashAction::Mermaid, IconName::GitBranch),
    ("folio.command.bookmark", SlashAction::Bookmark, IconName::Link),
    ("folio.command.file", SlashAction::File, IconName::Paperclip),
    ("folio.command.audio", SlashAction::Audio, IconName::Music),
    ("folio.command.video", SlashAction::Video, IconName::Video),
    ("folio.command.embed", SlashAction::Embed, IconName::ExternalLink),
    ("folio.command.page-embed", SlashAction::PageEmbed, IconName::BookOpen),
    ("folio.command.drive", SlashAction::Drive, IconName::FolderOpen),
    ("folio.command.columns", SlashAction::Columns, IconName::PanelLeft),
    ("folio.command.template-button", SlashAction::TemplateButton, IconName::Layers),
    ("folio.command.child-page", SlashAction::ChildPage, IconName::FileText),
    ("folio.command.synced", SlashAction::Synced, IconName::Layers),
    ("folio.command.toc", SlashAction::Toc, IconName::List),
    ("folio.command.breadcrumb", SlashAction::Breadcrumb, IconName::ChevronRight),
    ("folio.command.mention-page", SlashAction::MentionPage, IconName::AtSign),
    ("folio.command.insert-date", SlashAction::InsertDate, IconName::Calendar),
    ("folio.command.inline-equation", SlashAction::InlineEquation, IconName::Sigma),
    ("folio.command.duplicate-previous", SlashAction::DuplicatePrev, IconName::Copy),
    ("folio.command.convert", SlashAction::Convert, IconName::RefreshCw),
    ("folio.command.quill", SlashAction::Quill, IconName::Quill),
    ("folio.command.quill-image", SlashAction::QuillImage, IconName::Image),
    ("folio.command.quill-translate-page", SlashAction::QuillTranslatePage, IconName::Languages),
];

/// Commands that need Quill switched on (the menu leaves them out otherwise).
pub fn needs_quill(id: &str) -> bool {
    matches!(SlashAction::of_id(id), Some(SlashAction::Quill | SlashAction::QuillImage | SlashAction::QuillTranslatePage))
}

impl SlashAction {
    /// The native action of one of Folio's own commands.
    pub fn of_id(id: &str) -> Option<SlashAction> {
        NATIVE.iter().find(|(i, ..)| *i == id).map(|(_, a, _)| *a)
    }
}

/// Icon of a command: Folio's own have theirs, anything else the generic puzzle piece.
pub fn icon(id: &str) -> IconName {
    NATIVE.iter().find(|(i, ..)| *i == id).map_or(IconName::Puzzle, |(.., ic)| *ic)
}

/// One entry of the menu: a registered command and its icon.
#[derive(Clone, Copy, Debug)]
pub struct SlashItem<'a> {
    pub cmd: &'a CommandDesc,
    pub icon: IconName,
}

impl<'a> SlashItem<'a> {
    pub fn id(&self) -> &'a str {
        &self.cmd.id
    }

    pub fn label(&self) -> &'a str {
        &self.cmd.label
    }
}

pub use folio_core::fold;

/// Does a command match `q` (already [`fold`]ed): its label contains it or one of its words
/// starts with it.
pub fn matches(cmd: &CommandDesc, q: &str) -> bool {
    q.is_empty() || fold(&cmd.label).contains(q) || cmd.keywords.iter().any(|k| fold(k).starts_with(q))
}

/// Entries matching `query`, most recently used first (then registration order). `recent`
/// counts uses by command id.
#[cfg_attr(not(test), allow(dead_code))]
pub fn filter<'a>(reg: &'a Registry, query: &str, recent: &HashMap<String, u32>) -> Vec<SlashItem<'a>> {
    filter_where(reg, query, recent, |_| true)
}

/// [`filter`] limited to the commands `keep` accepts (the menu inside columns).
pub fn filter_where<'a>(reg: &'a Registry, query: &str, recent: &HashMap<String, u32>, keep: impl Fn(&CommandDesc) -> bool) -> Vec<SlashItem<'a>> {
    let q = fold(query.trim());
    let mut hits: Vec<(usize, &CommandDesc)> = reg.commands().filter(|c| keep(c)).enumerate().filter(|(_, c)| matches(c, &q)).collect();
    hits.sort_by_key(|(i, c)| {
        let prefix = q.is_empty() || fold(&c.label).starts_with(&q);
        (std::cmp::Reverse(recent.get(&c.id).copied().unwrap_or(0)), !prefix, *i)
    });
    hits.into_iter().map(|(_, cmd)| SlashItem { cmd, icon: icon(&cmd.id) }).collect()
}

/// A `/` typed at the start of the text or after whitespace, with the caret
/// right behind what follows it (no whitespace in between): the byte offset of
/// the `/` and the text typed after it.
pub fn trigger(text: &str, caret: usize) -> Option<(usize, String)> {
    let caret = caret.min(text.len());
    if !text.is_char_boundary(caret) {
        return None;
    }
    let before = &text[..caret];
    let slash = before.rfind('/')?;
    let query = &before[slash + 1..];
    if query.chars().any(char::is_whitespace) {
        return None;
    }
    let ok_start = before[..slash].chars().next_back().is_none_or(char::is_whitespace);
    ok_start.then(|| (slash, query.to_string()))
}

/// The slice of `len` entries to show around `selected` when only `max` fit.
pub fn window(len: usize, selected: usize, max: usize) -> std::ops::Range<usize> {
    if len <= max {
        return 0..len;
    }
    let start = selected.saturating_sub(max / 2).min(len - max);
    start..start + max
}

/// Civil date `(year, month, day)` of a day count since 1970-01-01 (proleptic Gregorian).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Today's date as `10 de diciembre de 2026` (UTC day; the old app uses the locale's format).
pub fn date_text(unix_secs: i64) -> String {
    let (y, m, d) = civil_from_days(unix_secs.div_euclid(86_400));
    tr!("common-date-day-month-year", day = d as i64, month = crate::clock::month_names()[(m - 1) as usize], year = y as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_at_the_start_or_after_a_space_only() {
        assert_eq!(trigger("/", 1), Some((0, String::new())));
        assert_eq!(trigger("/ta", 3), Some((0, "ta".into())));
        assert_eq!(trigger("hola /ta", 8), Some((5, "ta".into())));
        assert_eq!(trigger("a/b", 3), None, "inside a word / a path");
        assert_eq!(trigger("http://x", 8), None);
        assert_eq!(trigger("/ta algo", 8), None, "a space after the query closes it");
        assert_eq!(trigger("sin barra", 4), None);
        // caret before the slash: nothing
        assert_eq!(trigger("/ta", 0), None);
        // multi-byte text before it
        assert_eq!(trigger("ñandú /t", "ñandú /t".len()), Some(("ñandú ".len(), "t".into())));
    }

    #[test]
    fn filter_matches_label_keywords_and_ignores_accents() {
        let none = HashMap::new();
        let labels = |q: &str| filter(registry(), q, &none).iter().map(|i| i.label()).collect::<Vec<_>>();
        assert_eq!(labels("").len(), registry().commands().count());
        assert_eq!(labels("tabla")[0], "Tabla");
        assert!(labels("table").contains(&"Tabla"));
        assert_eq!(labels("kanban"), vec!["Tablero"]);
        assert!(labels("titulo").starts_with(&["Título 1", "Título 2", "Título 3"]));
        assert_eq!(labels("TÍTULO 2"), vec!["Título 2"]);
        assert!(labels("img").is_empty() || labels("img").contains(&"Imagen"));
        assert_eq!(labels("image"), vec!["Imagen", "Crear una imagen con Quill"]);
        assert!(labels("zzzz").is_empty());
    }

    #[test]
    fn recent_types_come_first_and_ties_keep_catalogue_order() {
        let mut recent = HashMap::new();
        recent.insert("folio.command.table".to_string(), 3);
        recent.insert("folio.command.todo".to_string(), 1);
        let all = filter(registry(), "", &recent);
        assert_eq!(all[0].id(), "folio.command.table");
        assert_eq!(all[1].id(), "folio.command.todo");
        assert_eq!(all[2].id(), "folio.command.paragraph");
    }

    #[test]
    fn every_command_of_folio_has_exactly_one_native_action() {
        let mut seen = std::collections::HashSet::new();
        assert!(NATIVE.iter().all(|(_, a, _)| seen.insert(*a)));
        let ids: Vec<&str> = registry().commands().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, NATIVE.iter().map(|(i, ..)| *i).collect::<Vec<_>>(), "same commands, same order");
    }

    /// A new command (an extension's) shows up, filters and sorts with no change to the menu.
    #[test]
    fn a_registered_command_needs_no_menu_change() {
        use folio_core::extensions::{BlockCaps, BlockTypeDesc, CommandCategory, CommandTarget, Contributions, Fallback};
        let mut reg = Registry::with_builtins();
        let mut c = Contributions::new();
        c.block_types.push(BlockTypeDesc {
            id: "com.ejemplo.github.issue-block".into(),
            type_name: "com.ejemplo.github.issue".into(),
            aliases: Vec::new(),
            label: "Incidencia".into(),
            description: String::new(),
            keywords: Vec::new(),
            caps: BlockCaps { creatable: true, ..BlockCaps::OPAQUE },
            fallback: Fallback::Placeholder,
        });
        c.commands.push(folio_core::extensions::CommandDesc {
            id: "com.ejemplo.github.issues".into(),
            label: "Incidencia de GitHub".into(),
            hint: "Una incidencia enlazada".into(),
            keywords: vec!["github".into(), "issue".into()],
            category: CommandCategory::Advanced,
            target: CommandTarget::InsertBlock { type_name: "com.ejemplo.github.issue".into() },
        });
        reg.register("com.ejemplo.github", c).unwrap();
        let mut recent = HashMap::new();
        let hits = filter(&reg, "git", &recent);
        assert_eq!(hits.iter().map(|h| h.id()).collect::<Vec<_>>(), ["com.ejemplo.github.issues"]);
        assert_eq!(hits[0].icon, IconName::Puzzle);
        assert!(SlashAction::of_id(hits[0].id()).is_none());
        assert_eq!(filter(&reg, "incid", &recent)[0].label(), "Incidencia de GitHub");
        // Used once, it comes first.
        recent.insert("com.ejemplo.github.issues".to_string(), 1);
        assert_eq!(filter(&reg, "", &recent)[0].id(), "com.ejemplo.github.issues");
        reg.unregister("com.ejemplo.github").unwrap();
        assert!(filter(&reg, "github", &recent).is_empty());
    }

    #[test]
    fn window_follows_the_selection() {
        assert_eq!(window(5, 4, 9), 0..5);
        assert_eq!(window(20, 0, 9), 0..9);
        assert_eq!(window(20, 10, 9), 6..15);
        assert_eq!(window(20, 19, 9), 11..20);
    }

    #[test]
    fn dates_are_civil() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(date_text(1_796_860_800), "10 de diciembre de 2026");
        assert_eq!(date_text(951_782_400), "29 de febrero de 2000");
    }
}
