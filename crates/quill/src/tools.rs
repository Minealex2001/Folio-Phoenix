//! The closed registry of Quill's tools (docs/QUILL_ARQUITECTURA.md, «Memoria, acciones y MCP»). The same list
//! serves Quill's chat and the local MCP server: nothing outside it can run, and nothing here touches security
//! settings, keys, Quill's own settings or anything outside the open notebook.
//!
//! Reading never asks. Every change belongs to one [`Action`]: the permission («Permitir siempre / una vez /
//! Nunca») is remembered per action, except [`Action::DeleteForever`], which always asks.

use std::sync::OnceLock;

use folio_llm::{ToolCall, ToolSpec};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Kinds of change, the unit of «Permitir siempre» and «Nunca» (Ajustes › Quill › Permisos).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Add, change or remove blocks in an existing page.
    EditPage,
    /// Create a page (with its first blocks).
    CreatePage,
    /// Rename, move, or change the icon of a page.
    OrganizePages,
    /// Create tasks, mark them done or not, change their date.
    Tasks,
    /// Move a page to the trash, or bring one back from it (it can always be restored).
    Trash,
    /// Delete for ever (a page in the trash, or empty the trash). Always asks; no «siempre», no «nunca» kept.
    DeleteForever,
    /// Appearance settings only: theme, accent, title font. Never security, accounts, keys or Quill's own.
    Appearance,
    /// Create, change or delete events of the notebook's own calendars (never an account's).
    Calendar,
}

impl Action {
    pub const ALL: [Action; 8] = [
        Action::EditPage,
        Action::CreatePage,
        Action::OrganizePages,
        Action::Tasks,
        Action::Calendar,
        Action::Trash,
        Action::DeleteForever,
        Action::Appearance,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Action::EditPage => "edit_page",
            Action::CreatePage => "create_page",
            Action::OrganizePages => "organize_pages",
            Action::Tasks => "tasks",
            Action::Trash => "trash",
            Action::DeleteForever => "delete_forever",
            Action::Appearance => "appearance",
            Action::Calendar => "calendar",
        }
    }

    pub fn from_id(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.id() == s)
    }

    /// Name, in the interface language, for cards and Ajustes ("Editar páginas").
    pub fn label(self) -> &'static str {
        match self {
            Action::EditPage => folio_i18n::tr_static!("quillcore-tools-action-edit-page"),
            Action::CreatePage => folio_i18n::tr_static!("quillcore-tools-action-create-page"),
            Action::OrganizePages => folio_i18n::tr_static!("quillcore-tools-action-organize-pages"),
            Action::Tasks => folio_i18n::tr_static!("quillcore-tools-action-tasks"),
            Action::Trash => folio_i18n::tr_static!("quillcore-tools-action-trash"),
            Action::DeleteForever => folio_i18n::tr_static!("quillcore-tools-action-delete-forever"),
            Action::Appearance => folio_i18n::tr_static!("quillcore-tools-action-appearance"),
            Action::Calendar => folio_i18n::tr_static!("quillcore-tools-action-calendar"),
        }
    }

    /// The action as the model reads it (English, whatever the interface language).
    pub fn model_name(self) -> &'static str {
        match self {
            Action::EditPage => "Edit pages",
            Action::CreatePage => "Create pages",
            Action::OrganizePages => "Organize pages",
            Action::Tasks => "Create and change tasks",
            Action::Trash => "Move pages to the Trash",
            Action::DeleteForever => "Delete permanently",
            Action::Appearance => "Change the appearance",
            Action::Calendar => "Change calendar events",
        }
    }

    /// «Permitir siempre» is offered (false only for deleting for ever).
    pub fn can_always(self) -> bool {
        self != Action::DeleteForever
    }
}

/// What the user decided for an action (kept per installation, Ajustes › Quill › Permisos).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    #[default]
    Ask,
    Always,
    Never,
}

/// The answer to one permission card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    AllowAlways,
    AllowOnce,
    /// Never for this action type (kept as [`Rule::Never`]).
    Never,
    /// Only this request (requests that came from a meeting's or a page's text, MCP «Denegar»).
    No,
}

/// One tool of the registry.
#[derive(Clone, Debug)]
pub struct ToolDef {
    pub name: &'static str,
    /// For the model: what it does and when to use it (English: only the model reads it).
    pub description: &'static str,
    /// JSON Schema of the arguments (the subset every provider accepts).
    pub parameters: Value,
    /// `None`: reads (never asks).
    pub action: Option<Action>,
}

/// Who is calling: Quill's chat, or an MCP client (by the name it gave in `initialize`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    Chat { conversation_id: Option<String> },
    Mcp { client: String },
}

/// Where the content that led to a call came from, so «Permitir siempre» does not apply when the turn read
/// text Quill does not trust to give orders (a meeting transcript, another app's data, a web page).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Taint {
    /// This turn read a meeting transcript (through search or a tool).
    pub meeting_text: bool,
    /// This turn read the result of an external MCP tool (another app's data: Jira, a company server…).
    pub external: bool,
    /// This turn read a web page or search results (`read_web`, `web_search`).
    pub web: bool,
}

impl Taint {
    pub const NONE: Taint = Taint { meeting_text: false, external: false, web: false };

    pub fn any(self) -> bool {
        self.meeting_text || self.external || self.web
    }

    /// Only a meeting transcript.
    pub fn meeting() -> Taint {
        Taint { meeting_text: true, ..Taint::NONE }
    }

    /// Only another app's data.
    pub fn app() -> Taint {
        Taint { external: true, ..Taint::NONE }
    }

    /// Only the web.
    pub fn web() -> Taint {
        Taint { web: true, ..Taint::NONE }
    }
}

impl Taint {
    /// Both taints together (what a turn read so far plus what one tool read).
    pub fn merge(self, other: Taint) -> Taint {
        Taint { meeting_text: self.meeting_text || other.meeting_text, external: self.external || other.external, web: self.web || other.web }
    }
}

impl ToolDef {
    /// A read (never asks).
    pub fn is_read(&self) -> bool {
        self.action.is_none() && !is_memory_write(self.name)
    }
}

// ------------------------------------------------------------------ appearance

/// Theme of the app (`set_appearance`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    Dark,
    Light,
    /// Dark on pure black.
    Oled,
    System,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 4] = [ThemeChoice::Dark, ThemeChoice::Light, ThemeChoice::Oled, ThemeChoice::System];
    /// The value the model writes.
    pub fn arg(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::Oled => "oled",
            Self::System => "system",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => folio_i18n::tr_static!("quillcore-tools-theme-dark"),
            Self::Light => folio_i18n::tr_static!("quillcore-tools-theme-light"),
            Self::Oled => folio_i18n::tr_static!("quillcore-tools-theme-oled"),
            Self::System => folio_i18n::tr_static!("quillcore-tools-theme-system"),
        }
    }
    pub fn from_arg(s: &str) -> Option<Self> {
        let s = fold_arg(s);
        Self::ALL.into_iter().find(|t| t.arg() == s).or(match s.as_str() {
            "oscuro" => Some(Self::Dark),
            "claro" => Some(Self::Light),
            "sistema" => Some(Self::System),
            _ => None,
        })
    }
}

/// Accent colour (the app's `prefs::Accent`; [`AccentChoice::key`] is its stored key).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentChoice {
    Green,
    Forest,
    Sea,
    Blue,
    Indigo,
    Violet,
    Plum,
    Rose,
    Brick,
    Amber,
    Graphite,
    System,
    /// One of the user's (`0xRRGGBB`): only Folio says it, never the model.
    Own(u32),
}

impl AccentChoice {
    pub const ALL: [AccentChoice; 12] = [
        AccentChoice::Green,
        AccentChoice::Forest,
        AccentChoice::Sea,
        AccentChoice::Blue,
        AccentChoice::Indigo,
        AccentChoice::Violet,
        AccentChoice::Plum,
        AccentChoice::Rose,
        AccentChoice::Brick,
        AccentChoice::Amber,
        AccentChoice::Graphite,
        AccentChoice::System,
    ];
    /// The value the model writes (the stored key).
    pub fn arg(self) -> &'static str {
        self.key()
    }
    /// Old Spanish values (before 2026-12-20).
    fn old_arg(self) -> &'static str {
        match self {
            Self::Green => "lima",
            Self::Amber => "ambar",
            Self::Blue => "azul",
            Self::Violet => "violeta",
            _ => "",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Green => folio_i18n::tr_static!("quillcore-tools-accent-green"),
            Self::Amber => folio_i18n::tr_static!("quillcore-tools-accent-amber"),
            Self::Blue => folio_i18n::tr_static!("quillcore-tools-accent-blue"),
            Self::Violet => folio_i18n::tr_static!("quillcore-tools-accent-violet"),
            Self::Forest => folio_i18n::tr_static!("quillcore-tools-accent-forest"),
            Self::Sea => folio_i18n::tr_static!("quillcore-tools-accent-sea"),
            Self::Indigo => folio_i18n::tr_static!("quillcore-tools-accent-indigo"),
            Self::Plum => folio_i18n::tr_static!("quillcore-tools-accent-plum"),
            Self::Rose => folio_i18n::tr_static!("quillcore-tools-accent-rose"),
            Self::Brick => folio_i18n::tr_static!("quillcore-tools-accent-brick"),
            Self::Graphite => folio_i18n::tr_static!("quillcore-tools-accent-graphite"),
            Self::System => folio_i18n::tr_static!("quillcore-tools-accent-system"),
            Self::Own(_) => folio_i18n::tr_static!("quillcore-tools-accent-own"),
        }
    }
    /// The key the app stores (`green`, `amber`, `blue`, `violet`).
    pub fn key(self) -> &'static str {
        match self {
            Self::Green => "green",
            Self::Amber => "amber",
            Self::Blue => "blue",
            Self::Violet => "violet",
            Self::Forest => "forest",
            Self::Sea => "sea",
            Self::Indigo => "indigo",
            Self::Plum => "plum",
            Self::Rose => "rose",
            Self::Brick => "brick",
            Self::Graphite => "graphite",
            Self::System => "system",
            Self::Own(_) => "own",
        }
    }
    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.key() == s)
    }
    pub fn from_arg(s: &str) -> Option<Self> {
        let s = fold_arg(s);
        Self::ALL.into_iter().find(|a| (!s.is_empty() && a.old_arg() == s) || a.key() == s || ((s == "verde" || s == "lime") && *a == Self::Green))
    }
}

/// Font of page titles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleFontChoice {
    Serif,
    Sans,
}

impl TitleFontChoice {
    pub fn arg(self) -> &'static str {
        match self {
            Self::Serif => "serif",
            Self::Sans => "sans",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Serif => folio_i18n::tr_static!("quillcore-tools-font-serif"),
            Self::Sans => folio_i18n::tr_static!("quillcore-tools-font-sans"),
        }
    }
    pub fn from_arg(s: &str) -> Option<Self> {
        match fold_arg(s).as_str() {
            "serif" | "serifa" | "con serifa" => Some(Self::Serif),
            "sans" | "sans serif" | "sin serifa" => Some(Self::Sans),
            _ => None,
        }
    }
}

/// The appearance Quill may change. As a *state* every field is set (what the app has now); as a *change*
/// `None` fields stay as they are. The app applies it; Quill only validates and describes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppearanceChange {
    pub theme: Option<ThemeChoice>,
    pub accent: Option<AccentChoice>,
    pub title_font: Option<TitleFontChoice>,
}

impl AppearanceChange {
    pub fn is_empty(&self) -> bool {
        self.theme.is_none() && self.accent.is_none() && self.title_font.is_none()
    }
    /// `self` with the fields set in `change` replaced.
    pub fn with(self, change: &AppearanceChange) -> AppearanceChange {
        AppearanceChange { theme: change.theme.or(self.theme), accent: change.accent.or(self.accent), title_font: change.title_font.or(self.title_font) }
    }
    /// Only the fields of `self` named in `change` (the «before» of a change).
    pub fn restricted_to(self, change: &AppearanceChange) -> AppearanceChange {
        AppearanceChange {
            theme: change.theme.and(self.theme),
            accent: change.accent.and(self.accent),
            title_font: change.title_font.and(self.title_font),
        }
    }
    /// Whether every field set in `self` has that value in `state`.
    pub fn holds_in(&self, state: &AppearanceChange) -> bool {
        self.theme.is_none_or(|t| state.theme == Some(t))
            && self.accent.is_none_or(|a| state.accent == Some(a))
            && self.title_font.is_none_or(|f| state.title_font == Some(f))
    }
}

fn fold_arg(s: &str) -> String {
    s.trim().to_lowercase().replace('á', "a").replace('é', "e").replace('í', "i").replace('ó', "o").replace('ú', "u")
}

/// What a tool is about, for whoever draws it: never in words.
pub fn step_kind(tool: &str) -> &'static str {
    match tool {
        crate::web::T_WEB_SEARCH => "web-search",
        crate::web::T_READ_WEB => "web-read",
        T_LIST_TASKS | T_CREATE_TASK | T_UPDATE_TASK => "tasks",
        T_LIST_EVENTS | T_LIST_CALENDARS | T_CREATE_EVENT | T_EDIT_EVENT | T_DELETE_EVENT => "calendar",
        T_SEARCH_MEMORY | T_SAVE_MEMORY | T_FORGET_MEMORY => "memory",
        T_SET_APPEARANCE => "other",
        t if find(t).is_some() => "notes",
        _ => "other",
    }
}

// ------------------------------------------------------------------ registry
//
// Everything here is read by the model only, so it is written in English whatever the interface language
// (owner, 2026-12-20). Old Spanish names and arguments are still understood: see [`normalize_call`].

pub const T_SEARCH: &str = "search";
pub const T_READ_PAGE: &str = "read_page";
pub const T_LIST_PAGES: &str = "list_pages";
pub const T_LIST_TASKS: &str = "list_tasks";
pub const T_LIST_EVENTS: &str = "list_events";
pub const T_SEARCH_MEMORY: &str = "search_memory";
pub const T_SAVE_MEMORY: &str = "save_memory";
pub const T_FORGET_MEMORY: &str = "forget_memory";

/// Tools that write Quill's memory (not the notebook): they never show a card, but only what the user says
/// in the chat may use them (a turn that read a meeting or a web page cannot), and MCP clients don't get them.
pub fn is_memory_write(name: &str) -> bool {
    name == T_SAVE_MEMORY || name == T_FORGET_MEMORY
}
pub const T_ADD_BLOCKS: &str = "add_blocks";
pub const T_EDIT_BLOCK: &str = "edit_block";
pub const T_DELETE_BLOCKS: &str = "delete_blocks";
pub const T_CREATE_PAGE: &str = "create_page";
pub const T_DUPLICATE_PAGE: &str = "duplicate_page";
pub const T_RENAME_PAGE: &str = "rename_page";
pub const T_MOVE_PAGE: &str = "move_page";
pub const T_SET_ICON: &str = "set_icon";
pub const T_CREATE_TASK: &str = "create_task";
pub const T_UPDATE_TASK: &str = "update_task";
pub const T_MOVE_TO_TRASH: &str = "move_to_trash";
pub const T_DELETE_FOREVER: &str = "delete_forever";
pub const T_EMPTY_TRASH: &str = "empty_trash";
pub const T_SET_APPEARANCE: &str = "set_appearance";
// reads and changes added later (read_more.rs, actions_more.rs)
pub const T_LIST_TRASH: &str = "list_trash";
pub const T_PAGE_LINKS: &str = "page_links";
pub const T_PAGE_HISTORY: &str = "page_history";
pub const T_LIST_CALENDARS: &str = "list_calendars";
pub const T_MOVE_BLOCKS: &str = "move_blocks";
pub const T_SET_BLOCK_TYPE: &str = "set_block_type";
pub const T_RESTORE_PAGE: &str = "restore_page";
pub const T_SET_PAGE_PROPERTIES: &str = "set_page_properties";
pub const T_RESTORE_VERSION: &str = "restore_version";
pub const T_CREATE_EVENT: &str = "create_event";
pub const T_EDIT_EVENT: &str = "edit_event";
pub const T_DELETE_EVENT: &str = "delete_event";

/// Values of `set_block_type.type` (the text kinds of the editor's «Convertir en»).
pub const BLOCK_TYPES: [&str; 11] = ["paragraph", "heading1", "heading2", "heading3", "bulleted_list", "numbered_list", "checkbox", "quote", "callout", "toggle", "code"];
/// Values of `scope` for an event of a series.
pub const EVENT_SCOPES: [&str; 3] = ["series", "this_one", "this_and_following"];
/// Values of `create_event.repeat`.
pub const REPEATS: [&str; 6] = ["none", "daily", "weekdays", "weekly", "monthly", "yearly"];

/// Values of `list_tasks.filter`.
pub const TASK_FILTERS: [&str; 7] = ["open", "done", "all", "today", "overdue", "next_7_days", "no_date"];
/// Values of `priority`.
pub const PRIORITIES: [&str; 5] = ["urgent", "high", "medium", "low", "lowest"];
/// Values of `status` of a task.
pub const TASK_STATES: [&str; 3] = ["todo", "in_progress", "done"];
/// Values of `save_memory.type`.
pub const MEMORY_TYPES: [&str; 4] = ["restriction", "preference", "fact", "episode"];

fn s(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}

fn int(desc: &str) -> Value {
    json!({"type": "integer", "description": desc})
}

fn en(desc: &str, values: &[&str]) -> Value {
    json!({"type": "string", "description": desc, "enum": values})
}

fn strings(desc: &str) -> Value {
    json!({"type": "array", "items": {"type": "string"}, "description": desc})
}

/// A parameter whose name says it all (no description: the schemas count against small contexts).
fn plain(ty: &str) -> Value {
    json!({"type": ty})
}

fn plain_enum(values: &[&str]) -> Value {
    json!({"type": "string", "enum": values})
}

fn plain_strings() -> Value {
    json!({"type": "array", "items": {"type": "string"}})
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required})
}

const DAY: &str = "YYYY-MM-DD.";
const HOUR: &str = "HH:MM.";
const EVENT_ARG: &str = "Id (event=… from list_events).";

const PAGE_ARG: &str = "Page id, or its exact title if unique.";

fn build() -> Vec<ToolDef> {
    vec![
        // ---------------------------------------------------------------- reads
        ToolDef {
            name: T_SEARCH,
            description: "Searches the whole notebook (pages, tasks, meetings and events) by keywords or meaning. \
Returns passages with the id of their page and blocks: use it when the sources are not enough or to find what you want to change.",
            parameters: obj(json!({"query": s("What to look for, in natural language or keywords."), "limit": int("1-20; default 8.")}), &["query"]),
            action: None,
        },
        ToolDef {
            name: T_READ_PAGE,
            description: "Reads a whole page: its title and every block with its id, type and text, in order. A long page comes \
in parts and the result says which block to continue from.",
            parameters: obj(json!({"page": s(PAGE_ARG), "from": int("First block to read (0 = the start), to continue a long page.")}), &["page"]),
            action: None,
        },
        ToolDef {
            name: T_LIST_PAGES,
            description: "Lists pages with their ids: without «page», the tree of the whole notebook; with «page», only its direct subpages.",
            parameters: obj(json!({"page": s("Id or title of the page whose subpages you want. Empty: the whole notebook.")}), &[]),
            action: None,
        },
        ToolDef {
            name: T_LIST_TASKS,
            description: "Lists the notebook's tasks (loose checkboxes in a list are not tasks) with their block id, page, whether they are done, and due date.",
            parameters: obj(
                json!({
                    "filter": en("Which tasks: open (default), done, all, today, overdue, next_7_days or no_date.", &TASK_FILTERS),
                    "page": s("Only the ones in this page (id or title). Empty: all."),
                    "limit": int("1-100; default 30."),
                }),
                &[],
            ),
            action: None,
        },
        ToolDef {
            name: T_LIST_EVENTS,
            description: "Lists the calendar events between two dates (both included), with their times.",
            parameters: obj(json!({"from": s("First day, YYYY-MM-DD."), "to": s("Last day, YYYY-MM-DD (default: 7 days after «from»).")}), &["from"]),
            action: None,
        },
        ToolDef {
            name: T_SEARCH_MEMORY,
            description: "Searches Quill's memory (what it has learnt about the user from chats, notes and meetings).",
            parameters: obj(json!({"query": s("What you want to remember."), "limit": int("1-20; default 8.")}), &["query"]),
            action: None,
        },
        ToolDef {
            name: T_SAVE_MEMORY,
            description: "Saves in Quill's memory something the user tells you about themselves or asks you to remember \
(where they live, their job, likes, people, preferences). One short sentence in the third person, in the user's language. \
A profile memory (restriction, preference or fact) replaces the one with the same topic; to update another specific \
memory, pass its id in «replaces» instead of saving a new one.",
            parameters: obj(
                json!({
                    "text": s("The memory: one short, complete sentence in the third person (if it replaces another, with whatever is still true)."),
                    "type": en("restriction: health, allergies, diet, limits such as a budget. preference: how they want things (answer style and format, language, tools). fact: something currently true about them (city, job, devices, people, pets). episode: something that happened.", &MEMORY_TYPES),
                    "topic": s("Unless it is an episode: a short, generic topic in the user's language (city, operating system, programming language, budget, allergies, answer style, pet…)."),
                    "replaces": int("Id of a memory this one updates (in the profile or the memory=… attribute of a memory source). Empty: a new one.")
                }),
                &["text", "type"],
            ),
            action: None,
        },
        ToolDef {
            name: T_FORGET_MEMORY,
            description: "Forgets a memory because the user asks you to, or because it is no longer true and nothing replaces it.",
            parameters: obj(json!({"id": int("Memory id (memory=… attribute of a memory source).")}), &["id"]),
            action: None,
        },
        ToolDef {
            name: T_LIST_TRASH,
            description: "Lists the trash: the id of each page and when it was thrown away.",
            parameters: obj(json!({}), &[]),
            action: None,
        },
        ToolDef {
            name: T_PAGE_LINKS,
            description: "Which pages link to a page and which pages it links to.",
            parameters: obj(json!({"page": s(PAGE_ARG)}), &["page"]),
            action: None,
        },
        ToolDef {
            name: T_PAGE_HISTORY,
            description: "Saved versions of a page, newest first, with their ids (for restore_version).",
            parameters: obj(json!({"page": s(PAGE_ARG), "limit": int("1-50; default 20.")}), &["page"]),
            action: None,
        },
        ToolDef {
            name: T_LIST_CALENDARS,
            description: "Lists the calendars with their ids and whether Quill can change their events.",
            parameters: obj(json!({}), &[]),
            action: None,
        },
        // ---------------------------------------------------------------- changes
        ToolDef {
            name: T_ADD_BLOCKS,
            description: "Adds content to an existing page. The content is Markdown: paragraphs, # headings, - lists, \
1. numbered lists, - [ ] checkboxes, > quotes, tables with |, ``` code (```mermaid for diagrams) and --- dividers. Added at the end by default.",
            parameters: obj(
                json!({
                    "page": s(PAGE_ARG),
                    "markdown": s("The content to add, in simple Markdown."),
                    "after": s("Id of the block to insert after. Empty: at the end of the page."),
                }),
                &["page", "markdown"],
            ),
            action: Some(Action::EditPage),
        },
        ToolDef {
            name: T_EDIT_BLOCK,
            description: "Changes the text of a text block (paragraph, heading, list item, checkbox, quote, code). For tasks use update_task.",
            parameters: obj(json!({"block": s("Block id."), "text": s("The whole new text of the block (inline Markdown: **bold**, *italic*, `code`).")}), &["block", "text"]),
            action: Some(Action::EditPage),
        },
        ToolDef {
            name: T_DELETE_BLOCKS,
            description: "Removes blocks from a page (all from the same page).",
            parameters: obj(json!({"blocks": {"type": "array", "items": {"type": "string"}, "description": "Ids of the blocks to remove."}}), &["blocks"]),
            action: Some(Action::EditPage),
        },
        ToolDef {
            name: T_CREATE_PAGE,
            description: "Creates a new page with its content. The title should describe the content.",
            parameters: obj(
                json!({
                    "title": plain("string"),
                    "markdown": s("Initial content in simple Markdown (may be empty)."),
                    "parent": s("Id or title of the parent page. Empty: the root."),
                    "icon": s("An emoji for the page (optional)."),
                    "folder": {"type": "boolean", "description": "Make it a folder: it holds pages and has no content."},
                }),
                &["title"],
            ),
            action: Some(Action::CreatePage),
        },
        ToolDef {
            name: T_DUPLICATE_PAGE,
            description: "Makes a copy of a page (without its subpages) right after it.",
            parameters: obj(json!({"page": s(PAGE_ARG), "title": s("Title of the copy. Empty: Folio chooses it.")}), &["page"]),
            action: Some(Action::CreatePage),
        },
        ToolDef {
            name: T_RENAME_PAGE,
            description: "Changes the title of a page.",
            parameters: obj(json!({"page": s(PAGE_ARG), "title": plain("string")}), &["page", "title"]),
            action: Some(Action::OrganizePages),
        },
        ToolDef {
            name: T_MOVE_PAGE,
            description: "Moves a page (with its subpages) into another page or to the root.",
            parameters: obj(
                json!({
                    "page": s(PAGE_ARG),
                    "target": s("Id or title of the new parent page. Empty: the root."),
                    "after": s("Id of the sibling page to place it after. Empty: at the end."),
                }),
                &["page"],
            ),
            action: Some(Action::OrganizePages),
        },
        ToolDef {
            name: T_SET_ICON,
            description: "Sets or removes the icon (an emoji) of a page.",
            parameters: obj(json!({"page": s(PAGE_ARG), "icon": s("A single emoji. Empty: remove the icon.")}), &["page", "icon"]),
            action: Some(Action::OrganizePages),
        },
        ToolDef {
            name: T_CREATE_TASK,
            description: "Creates a task in a page (at the end, or after a block).",
            parameters: obj(
                json!({
                    "page": s(PAGE_ARG),
                    "title": s("What has to be done."),
                    "due": s("Due date, YYYY-MM-DD (optional)."),
                    "priority": plain_enum(&PRIORITIES),
                    "description": s("Details (optional)."),
                    "after": s("Id of the block to insert it after. Empty: at the end."),
                }),
                &["page", "title"],
            ),
            action: Some(Action::Tasks),
        },
        ToolDef {
            name: T_UPDATE_TASK,
            description: "Changes a task or checkbox: mark it done or not, change its title, due date or priority. Only what you pass changes.",
            parameters: obj(
                json!({
                    "block": s("Id of the task or checkbox block."),
                    "done": {"type": "boolean", "description": "true: done; false: not done."},
                    "status": en("Status of a task (in_progress only for tasks, not checkboxes).", &TASK_STATES),
                    "title": plain("string"),
                    "due": s("YYYY-MM-DD; empty: remove the date."),
                    "priority": {"type": "string", "description": "New priority; «none» removes it.", "enum": ["urgent", "high", "medium", "low", "lowest", "none"]},
                }),
                &["block"],
            ),
            action: Some(Action::Tasks),
        },
        ToolDef {
            name: T_MOVE_TO_TRASH,
            description: "Moves a page and its subpages to the trash (they can be restored).",
            parameters: obj(json!({"page": s(PAGE_ARG)}), &["page"]),
            action: Some(Action::Trash),
        },
        ToolDef {
            name: T_DELETE_FOREVER,
            description: "Deletes a page and its subpages for ever (in the trash or not). Cannot be undone: use it only if the user asks for exactly that.",
            parameters: obj(json!({"page": s("Page id (also of a page in the trash).")}), &["page"]),
            action: Some(Action::DeleteForever),
        },
        ToolDef {
            name: T_EMPTY_TRASH,
            description: "Deletes everything in the trash for ever. Cannot be undone.",
            parameters: obj(json!({}), &[]),
            action: Some(Action::DeleteForever),
        },
        ToolDef {
            name: T_SET_APPEARANCE,
            description: "Changes Folio's appearance: theme, accent colour or title font. Nothing else: no other setting can be changed.",
            parameters: obj(
                json!({
                    "theme": plain_enum(&["dark", "light", "oled", "system"]),
                    "accent": plain_enum(&AccentChoice::ALL.map(AccentChoice::key)),
                    "title_font": en("Font of page titles: serif or sans (sans-serif).", &["serif", "sans"]),
                }),
                &[],
            ),
            action: Some(Action::Appearance),
        },
        ToolDef {
            name: T_MOVE_BLOCKS,
            description: "Moves blocks within their page, keeping their order.",
            parameters: obj(
                json!({
                    "blocks": strings("Ids, from the same page."),
                    "after": s("Id of the block to put them after, or start, or end (default)."),
                }),
                &["blocks"],
            ),
            action: Some(Action::EditPage),
        },
        ToolDef {
            name: T_SET_BLOCK_TYPE,
            description: "Turns a text block into another type, keeping its text.",
            parameters: obj(json!({"block": s("Block id."), "type": plain_enum(&BLOCK_TYPES)}), &["block", "type"]),
            action: Some(Action::EditPage),
        },
        ToolDef {
            name: T_RESTORE_PAGE,
            description: "Takes a page (with its subpages) out of the trash and puts it back where it was.",
            parameters: obj(json!({"page": s("Id (from list_trash).")}), &["page"]),
            action: Some(Action::Trash),
        },
        ToolDef {
            name: T_SET_PAGE_PROPERTIES,
            description: "Changes a page's header: description (empty: remove it), tags, full width or the values of its properties.",
            parameters: obj(
                json!({
                    "page": s(PAGE_ARG),
                    "description": plain("string"),
                    "add_tags": plain_strings(),
                    "remove_tags": plain_strings(),
                    "full_width": plain("boolean"),
                    "properties": {
                        "type": "array",
                        "description": "Properties the page already has. Checkbox: yes/no; date: YYYY-MM-DD; multiple options: comma-separated.",
                        "items": obj(json!({"name": plain("string"), "value": plain("string")}), &["name", "value"]),
                    },
                }),
                &["page"],
            ),
            action: Some(Action::OrganizePages),
        },
        ToolDef {
            name: T_RESTORE_VERSION,
            description: "Restores a page to a version (id from page_history); the current one stays saved.",
            parameters: obj(json!({"version": plain("integer")}), &["version"]),
            action: Some(Action::EditPage),
        },
        ToolDef {
            name: T_CREATE_EVENT,
            description: "Creates an event in one of the notebook's own calendars. No times: all day (end_date if it spans several days); no end_time: one hour.",
            parameters: obj(
                json!({
                    "title": plain("string"),
                    "date": s(DAY),
                    "start_time": s(HOUR),
                    "end_time": s(HOUR),
                    "end_date": s(DAY),
                    "calendar": s("Id or name; default: the first one."),
                    "location": plain("string"),
                    "notes": plain("string"),
                    "repeat": plain_enum(&REPEATS),
                }),
                &["title", "date"],
            ),
            action: Some(Action::Calendar),
        },
        ToolDef {
            name: T_EDIT_EVENT,
            description: "Changes an event of an own calendar; only what you pass (empty removes location or notes). If it repeats, scope is \
required and, unless it is the series, occurrence says which day.",
            parameters: obj(
                json!({
                    "event": s(EVENT_ARG),
                    "scope": plain_enum(&EVENT_SCOPES),
                    "occurrence": s(DAY),
                    "title": plain("string"),
                    "date": s(DAY),
                    "start_time": s(HOUR),
                    "end_time": s(HOUR),
                    "all_day": plain("boolean"),
                    "location": plain("string"),
                    "notes": plain("string"),
                    "calendar": s("Id or name."),
                }),
                &["event"],
            ),
            action: Some(Action::Calendar),
        },
        ToolDef {
            name: T_DELETE_EVENT,
            description: "Deletes an event of an own calendar. If it repeats, scope and occurrence as in edit_event.",
            parameters: obj(json!({"event": s(EVENT_ARG), "scope": plain_enum(&EVENT_SCOPES), "occurrence": s(DAY)}), &["event"]),
            action: Some(Action::Calendar),
        },
    ]
}

/// Every tool of the registry, reads first.
pub fn all() -> &'static [ToolDef] {
    static ALL: OnceLock<Vec<ToolDef>> = OnceLock::new();
    ALL.get_or_init(build)
}

/// A tool by name (`None`: not in the registry, so it never runs). Old Spanish names are found too.
pub fn find(name: &str) -> Option<&'static ToolDef> {
    let name = canonical_name(name);
    all().iter().find(|t| t.name == name)
}

/// The provider-facing description of a tool.
pub fn to_spec(t: &ToolDef) -> ToolSpec {
    ToolSpec { name: t.name.to_string(), description: t.description.to_string(), parameters: t.parameters.clone() }
}

/// Every tool as provider specs.
pub fn specs() -> Vec<ToolSpec> {
    all().iter().map(to_spec).collect()
}

/// From this context (tokens) a chat turn offers the whole registry; below it, [`COMPACT_TOOLS`] only.
pub const FULL_TOOLS_MIN_CONTEXT: usize = 16_000;

/// The tools a chat turn offers in a small context (8K): the reads and changes asked for most. Every schema costs
/// room that a small context needs for the conversation and the sources; the rest (history, links, trash, the
/// header, moving blocks, editing events…) comes from 16K. The MCP server always offers everything.
pub const COMPACT_TOOLS: [&str; 23] = [
    T_SEARCH,
    T_READ_PAGE,
    T_LIST_PAGES,
    T_LIST_TASKS,
    T_LIST_EVENTS,
    T_SEARCH_MEMORY,
    T_SAVE_MEMORY,
    T_FORGET_MEMORY,
    T_ADD_BLOCKS,
    T_EDIT_BLOCK,
    T_DELETE_BLOCKS,
    T_CREATE_PAGE,
    T_RENAME_PAGE,
    T_MOVE_PAGE,
    T_SET_ICON,
    T_CREATE_TASK,
    T_UPDATE_TASK,
    T_CREATE_EVENT,
    T_MOVE_TO_TRASH,
    T_DELETE_FOREVER,
    T_EMPTY_TRASH,
    T_SET_APPEARANCE,
    T_LIST_CALENDARS,
];

/// The tools a chat turn offers to a model with this context (tokens): everything from
/// [`FULL_TOOLS_MIN_CONTEXT`], [`COMPACT_TOOLS`] below.
pub fn specs_for_context(context_tokens: usize) -> Vec<ToolSpec> {
    if context_tokens >= FULL_TOOLS_MIN_CONTEXT {
        return specs();
    }
    all().iter().filter(|t| COMPACT_TOOLS.contains(&t.name)).map(to_spec).collect()
}

/// Only the reads (a turn where changes are off, e.g. an MCP client without write access).
pub fn read_specs() -> Vec<ToolSpec> {
    all().iter().filter(|t| t.is_read()).map(to_spec).collect()
}

// ------------------------------------------------------------------ old names

/// Tool names before they were English (until 2026-12-20): an old chat replayed, or an MCP client with a cached list.
const OLD_NAMES: [(&str, &str); 35] = [
    ("buscar", T_SEARCH),
    ("leer_pagina", T_READ_PAGE),
    ("listar_paginas", T_LIST_PAGES),
    ("listar_tareas", T_LIST_TASKS),
    ("listar_eventos", T_LIST_EVENTS),
    ("recordar", T_SEARCH_MEMORY),
    ("guardar_recuerdo", T_SAVE_MEMORY),
    ("olvidar_recuerdo", T_FORGET_MEMORY),
    ("anadir_bloques", T_ADD_BLOCKS),
    ("editar_bloque", T_EDIT_BLOCK),
    ("borrar_bloques", T_DELETE_BLOCKS),
    ("crear_pagina", T_CREATE_PAGE),
    ("renombrar_pagina", T_RENAME_PAGE),
    ("mover_pagina", T_MOVE_PAGE),
    ("cambiar_icono", T_SET_ICON),
    ("crear_tarea", T_CREATE_TASK),
    ("actualizar_tarea", T_UPDATE_TASK),
    ("mover_a_papelera", T_MOVE_TO_TRASH),
    ("borrar_para_siempre", T_DELETE_FOREVER),
    ("vaciar_papelera", T_EMPTY_TRASH),
    ("cambiar_apariencia", T_SET_APPEARANCE),
    ("listar_papelera", T_LIST_TRASH),
    ("enlaces_pagina", T_PAGE_LINKS),
    ("historial_pagina", T_PAGE_HISTORY),
    ("listar_calendarios", T_LIST_CALENDARS),
    ("mover_bloques", T_MOVE_BLOCKS),
    ("cambiar_tipo_bloque", T_SET_BLOCK_TYPE),
    ("restaurar_pagina", T_RESTORE_PAGE),
    ("cambiar_propiedades_pagina", T_SET_PAGE_PROPERTIES),
    ("restaurar_version", T_RESTORE_VERSION),
    ("crear_evento", T_CREATE_EVENT),
    ("editar_evento", T_EDIT_EVENT),
    ("borrar_evento", T_DELETE_EVENT),
    ("buscar_web", crate::web::T_WEB_SEARCH),
    ("leer_web", crate::web::T_READ_WEB),
];

/// Old argument names, for every tool (`tema` depends on the tool: see [`old_arg`]).
const OLD_ARGS: [(&str, &str); 37] = [
    ("consulta", "query"),
    ("limite", "limit"),
    ("pagina", "page"),
    ("desde", "from"),
    ("hasta", "to"),
    ("filtro", "filter"),
    ("texto", "text"),
    ("tipo", "type"),
    ("sustituye", "replaces"),
    ("despues_de", "after"),
    ("bloque", "block"),
    ("bloques", "blocks"),
    ("titulo", "title"),
    ("padre", "parent"),
    ("icono", "icon"),
    ("destino", "target"),
    ("vence", "due"),
    ("prioridad", "priority"),
    ("descripcion", "description"),
    ("hecha", "done"),
    ("estado", "status"),
    ("acento", "accent"),
    ("letra_titulos", "title_font"),
    ("anadir_etiquetas", "add_tags"),
    ("quitar_etiquetas", "remove_tags"),
    ("ancho_completo", "full_width"),
    ("propiedades", "properties"),
    ("fecha", "date"),
    ("hora_inicio", "start_time"),
    ("hora_fin", "end_time"),
    ("fecha_fin", "end_date"),
    ("calendario", "calendar"),
    ("lugar", "location"),
    ("notas", "notes"),
    ("repetir", "repeat"),
    ("evento", "event"),
    ("alcance", "scope"),
];

/// Old values of the arguments with a closed list, by (new) argument name.
const OLD_VALUES: [(&str, &str, &str); 46] = [
    ("filter", "pendientes", "open"),
    ("filter", "hechas", "done"),
    ("filter", "todas", "all"),
    ("filter", "hoy", "today"),
    ("filter", "atrasadas", "overdue"),
    ("filter", "proximos_7_dias", "next_7_days"),
    ("filter", "próximos_7_días", "next_7_days"),
    ("filter", "sin_fecha", "no_date"),
    ("priority", "urgente", "urgent"),
    ("priority", "alta", "high"),
    ("priority", "media", "medium"),
    ("priority", "baja", "low"),
    ("priority", "muy_baja", "lowest"),
    ("priority", "muy baja", "lowest"),
    ("priority", "ninguna", "none"),
    ("status", "pendiente", "todo"),
    ("status", "en_curso", "in_progress"),
    ("status", "hecha", "done"),
    ("type", "parrafo", "paragraph"),
    ("type", "titulo1", "heading1"),
    ("type", "titulo2", "heading2"),
    ("type", "titulo3", "heading3"),
    ("type", "lista", "bulleted_list"),
    ("type", "lista_numerada", "numbered_list"),
    ("type", "casilla", "checkbox"),
    ("type", "cita", "quote"),
    ("type", "aviso", "callout"),
    ("type", "desplegable", "toggle"),
    ("type", "codigo", "code"),
    ("type", "restriccion", "restriction"),
    ("type", "restricción", "restriction"),
    ("type", "preferencia", "preference"),
    ("type", "dato", "fact"),
    ("type", "episodio", "episode"),
    ("scope", "serie", "series"),
    ("scope", "solo_esta", "this_one"),
    ("scope", "esta_y_siguientes", "this_and_following"),
    ("repeat", "no", "none"),
    ("repeat", "diaria", "daily"),
    ("repeat", "laborables", "weekdays"),
    ("repeat", "semanal", "weekly"),
    ("repeat", "mensual", "monthly"),
    ("repeat", "anual", "yearly"),
    ("after", "principio", "start"),
    ("after", "final", "end"),
    ("theme", "sistema", "system"),
];

/// The current name of a tool given by an old (Spanish) name; any other name as it is.
pub fn canonical_name(name: &str) -> &str {
    OLD_NAMES.iter().find(|(old, _)| *old == name).map(|(_, new)| *new).unwrap_or(name)
}

/// The current name of an argument of `tool` (already canonical) given by its old name.
fn old_arg(tool: &str, key: &str) -> Option<&'static str> {
    match key {
        "tema" if tool == T_SET_APPEARANCE => Some("theme"),
        "tema" => Some("topic"),
        // `listar_paginas` and `leer_pagina` had no `destino`/`repeticion` clash; `repeticion` is the occurrence day.
        "repeticion" | "repetición" => Some("occurrence"),
        "todo_el_dia" => Some("all_day"),
        "nombre" => Some("name"),
        "valor" => Some("value"),
        _ => OLD_ARGS.iter().find(|(old, _)| *old == key).map(|(_, new)| *new),
    }
}

fn normalize_args(tool: &str, v: &mut Value) {
    let Some(m) = v.as_object_mut() else { return };
    let keys: Vec<String> = m.keys().cloned().collect();
    for k in keys {
        if let Some(new) = old_arg(tool, &k).filter(|n| !m.contains_key(*n)) {
            if let Some(val) = m.remove(&k) {
                m.insert(new.to_string(), val);
            }
        }
    }
    for (key, val) in m.iter_mut() {
        if let Value::String(s) = val {
            let low = s.trim().to_lowercase();
            if let Some((_, _, new)) = OLD_VALUES.iter().find(|(k, old, _)| k == key && *old == low) {
                *s = (*new).to_string();
            }
        }
    }
    // the items of `properties` (name, value)
    if let Some(Value::Array(items)) = m.get_mut("properties") {
        for it in items {
            normalize_args(tool, it);
        }
    }
}

/// A call as the registry knows it today: an old Spanish tool name, argument name or closed value (from before
/// 2026-12-20: an old conversation, an MCP client that kept the old list) becomes the English one. Called once where
/// calls come in (the chat's tool loop and the MCP server), so everything after reads only the current names.
pub fn normalize_call(call: &mut ToolCall) {
    let name = canonical_name(&call.name).to_string();
    if find(&name).is_none() && !crate::web::is_web(&name) {
        return; // another app's tool: never touched
    }
    call.name = name;
    normalize_args(&call.name.clone(), &mut call.arguments);
}

/// [`normalize_call`] on a copy.
pub fn normalized(call: &ToolCall) -> ToolCall {
    let mut c = call.clone();
    normalize_call(&mut c);
    c
}

// ------------------------------------------------------------------ what the user sees

fn arg_str<'a>(call: &'a ToolCall, k: &str) -> &'a str {
    call.arguments.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("")
}

fn quoted(s: &str) -> String {
    let s: String = s.chars().take(40).collect();
    folio_i18n::pick(format!("«{s}»"), format!("“{s}”"))
}

/// A short line, in the interface language, for the tool list in the chat («Buscando «demo»»). Never more than a title or a
/// few words of the arguments.
pub fn describe_call(call: &ToolCall) -> String {
    use folio_i18n::tr;
    let call = &normalized(call);
    let p = arg_str(call, "page");
    match call.name.as_str() {
        T_SEARCH => tr!("quillcore-tools-search", q = quoted(arg_str(call, "query")).as_str()),
        T_READ_PAGE => tr!("quillcore-tools-read-page"),
        T_LIST_TASKS => tr!("quillcore-tools-list-tasks"),
        T_LIST_EVENTS => tr!("quillcore-tools-list-events"),
        T_SEARCH_MEMORY => tr!("quillcore-tools-recall", q = quoted(arg_str(call, "query")).as_str()),
        T_SAVE_MEMORY => tr!("quillcore-tools-remember", q = quoted(arg_str(call, "text")).as_str()),
        T_FORGET_MEMORY => tr!("quillcore-tools-forget"),
        T_ADD_BLOCKS => tr!("quillcore-tools-add-blocks"),
        T_EDIT_BLOCK => tr!("quillcore-tools-edit-block"),
        T_DELETE_BLOCKS => tr!("quillcore-tools-delete-blocks"),
        T_CREATE_PAGE => tr!("quillcore-tools-create-page", q = quoted(arg_str(call, "title")).as_str()),
        T_DUPLICATE_PAGE => tr!("quillcore-tools-duplicate-page"),
        T_RENAME_PAGE => tr!("quillcore-tools-rename-page", q = quoted(arg_str(call, "title")).as_str()),
        T_MOVE_PAGE => tr!("quillcore-tools-move-page"),
        T_SET_ICON => tr!("quillcore-tools-change-icon"),
        T_CREATE_TASK => tr!("quillcore-tools-create-task", q = quoted(arg_str(call, "title")).as_str()),
        T_UPDATE_TASK => tr!("quillcore-tools-update-task"),
        T_MOVE_TO_TRASH => tr!("quillcore-tools-trash"),
        T_DELETE_FOREVER => tr!("quillcore-tools-delete-forever"),
        T_EMPTY_TRASH => tr!("quillcore-tools-empty-trash"),
        T_SET_APPEARANCE => tr!("quillcore-tools-appearance"),
        T_LIST_TRASH => tr!("quillcore-tools-list-trash"),
        T_PAGE_LINKS => tr!("quillcore-tools-page-links"),
        T_PAGE_HISTORY => tr!("quillcore-tools-page-history"),
        T_LIST_CALENDARS => tr!("quillcore-tools-list-calendars"),
        T_MOVE_BLOCKS => tr!("quillcore-tools-move-blocks"),
        T_SET_BLOCK_TYPE => tr!("quillcore-tools-block-type"),
        T_RESTORE_PAGE => tr!("quillcore-tools-restore-page"),
        T_SET_PAGE_PROPERTIES => tr!("quillcore-tools-page-props"),
        T_RESTORE_VERSION => tr!("quillcore-tools-restore-version"),
        T_CREATE_EVENT => tr!("quillcore-tools-create-event", q = quoted(arg_str(call, "title")).as_str()),
        T_EDIT_EVENT => tr!("quillcore-tools-edit-event"),
        T_DELETE_EVENT => tr!("quillcore-tools-delete-event"),
        T_LIST_PAGES => if p.is_empty() { tr!("quillcore-tools-list-tree") } else { tr!("quillcore-tools-list-subpages") },
        n if crate::pictures::is_picture(n) => tr!("quillcore-tools-picture"),
        n if crate::web::is_web(n) => crate::web::describe_call(call),
        _ => tr!("quillcore-tools-unknown"),
    }
}

/// What the model reads when the user said «Nunca» (or «No») to a change (English: only the model reads it).
pub fn refused_message(action: Action, once: bool) -> String {
    let what = action.model_name();
    if once {
        format!("The user did not allow this change ({what}). Do not try it again in this turn; tell them what you wanted to do.")
    } else {
        format!("The user does not allow Quill this kind of change (\"{what}\"). Do not try it; if needed, tell them they can change it in Settings › Quill › Permissions.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_is_about_something() {
        for (t, k) in [(T_SEARCH, "notes"), (T_CREATE_PAGE, "notes"), (T_LIST_EVENTS, "calendar"), (T_UPDATE_TASK, "tasks"), (T_SAVE_MEMORY, "memory"), (crate::web::T_WEB_SEARCH, "web-search"), (crate::web::T_READ_WEB, "web-read"), ("jira__search", "other")] {
            assert_eq!(step_kind(t), k, "{t}");
        }
    }

    fn check_schema(v: &Value, path: &str) {
        let o = v.as_object().unwrap_or_else(|| panic!("{path}: not an object"));
        for k in o.keys() {
            assert!(["type", "properties", "required", "enum", "items", "description"].contains(&k.as_str()), "{path}: key {k}");
        }
        if let Some(p) = o.get("properties") {
            for (k, sub) in p.as_object().unwrap() {
                assert!(k.is_ascii(), "{path}.{k}: argument names without accents");
                check_schema(sub, &format!("{path}.{k}"));
            }
            for r in o.get("required").and_then(Value::as_array).unwrap() {
                assert!(p.get(r.as_str().unwrap()).is_some(), "{path}: required {r} not a property");
            }
        }
        if let Some(i) = o.get("items") {
            check_schema(i, &format!("{path}[]"));
        }
    }

    #[test]
    fn registry_is_closed_and_well_formed() {
        let names: Vec<&str> = all().iter().map(|t| t.name).collect();
        assert_eq!(names.len(), 34);
        let mut dedup = names.clone();
        dedup.sort();
        dedup.dedup();
        assert_eq!(dedup.len(), names.len());
        for t in all() {
            assert!(t.name.chars().all(|c| c.is_ascii_lowercase() || c == '_'), "{}", t.name);
            assert_eq!(t.parameters["type"], "object");
            check_schema(&t.parameters, t.name);
            assert!(!t.description.is_empty());
            assert_eq!(to_spec(t).name, t.name);
        }
        assert_eq!(all().iter().filter(|t| t.is_read()).count(), 10);
        assert_eq!(find(T_EMPTY_TRASH).unwrap().action, Some(Action::DeleteForever));
        assert!(find("delete_everything").is_none());
        assert_eq!(read_specs().len(), 10);
        // small contexts: a subset of the registry, the whole registry from 16K
        assert_eq!(specs_for_context(8192).len(), COMPACT_TOOLS.len());
        assert!(COMPACT_TOOLS.iter().all(|n| find(n).is_some()));
        assert_eq!(specs_for_context(FULL_TOOLS_MIN_CONTEXT).len(), all().len());
        assert_eq!(specs().len(), 34);
        assert_eq!(find(T_CREATE_EVENT).unwrap().action, Some(Action::Calendar));
        assert_eq!(Action::from_id("calendar"), Some(Action::Calendar));
        assert!(Action::Calendar.can_always());
        for a in Action::ALL {
            assert_eq!(Action::from_id(a.id()), Some(a));
        }
        assert!(is_memory_write(T_SAVE_MEMORY) && is_memory_write(T_FORGET_MEMORY) && !is_memory_write(T_SEARCH_MEMORY));
        // everything the model reads is English: names, argument names, descriptions and closed values
        for t in all() {
            let text = format!("{} {} {}", t.name, t.description, t.parameters);
            assert!(!text.chars().any(|c| "áéíóúñ¿¡".contains(c)), "{}: {text}", t.name);
        }
        // every old name has a tool
        for (old, new) in OLD_NAMES {
            assert!(find(new).is_some() || crate::web::is_web(new), "{old} → {new}");
            assert_eq!(find(old).map(|t| t.name), find(new).map(|t| t.name));
        }
    }

    #[test]
    fn old_spanish_calls_are_understood() {
        let call = |name: &str, args: Value| {
            let mut c = ToolCall { id: "1".into(), name: name.into(), arguments: args, raw: String::new(), valid_json: true };
            normalize_call(&mut c);
            c
        };
        let c = call("buscar", json!({"consulta": "x", "limite": 3}));
        assert_eq!((c.name.as_str(), &c.arguments), (T_SEARCH, &json!({"query": "x", "limit": 3})));
        let c = call("listar_tareas", json!({"filtro": "Atrasadas", "pagina": "Plan"}));
        assert_eq!((c.name.as_str(), &c.arguments), (T_LIST_TASKS, &json!({"filter": "overdue", "page": "Plan"})));
        let c = call("listar_eventos", json!({"desde": "2026-12-01", "hasta": "2026-12-07"}));
        assert_eq!(c.arguments, json!({"from": "2026-12-01", "to": "2026-12-07"}));
        let c = call("guardar_recuerdo", json!({"texto": "Vive en Madrid.", "tipo": "dato", "tema": "ciudad", "sustituye": 4}));
        assert_eq!((c.name.as_str(), &c.arguments), (T_SAVE_MEMORY, &json!({"text": "Vive en Madrid.", "type": "fact", "topic": "ciudad", "replaces": 4})));
        let c = call("cambiar_apariencia", json!({"tema": "oscuro", "acento": "lima", "letra_titulos": "sans"}));
        assert_eq!(c.name, T_SET_APPEARANCE);
        assert_eq!((c.arguments["theme"].as_str(), c.arguments["accent"].as_str(), c.arguments["title_font"].as_str()), (Some("oscuro"), Some("lima"), Some("sans")));
        assert_eq!(ThemeChoice::from_arg("oscuro"), Some(ThemeChoice::Dark));
        assert_eq!(AccentChoice::from_arg("lima"), Some(AccentChoice::Green));
        let c = call("actualizar_tarea", json!({"bloque": "b1", "estado": "en_curso", "prioridad": "muy_baja", "vence": ""}));
        assert_eq!(c.arguments, json!({"block": "b1", "status": "in_progress", "priority": "lowest", "due": ""}));
        let c = call("cambiar_propiedades_pagina", json!({"pagina": "p", "propiedades": [{"nombre": "Estado", "valor": "Hecho"}], "anadir_etiquetas": ["a"]}));
        assert_eq!(c.arguments, json!({"page": "p", "properties": [{"name": "Estado", "value": "Hecho"}], "add_tags": ["a"]}));
        let c = call("editar_evento", json!({"evento": "e", "alcance": "solo_esta", "repeticion": "2026-12-01", "hora_inicio": "10:00", "todo_el_dia": false}));
        assert_eq!(c.arguments, json!({"event": "e", "scope": "this_one", "occurrence": "2026-12-01", "start_time": "10:00", "all_day": false}));
        let c = call("mover_bloques", json!({"bloques": ["a"], "despues_de": "principio"}));
        assert_eq!(c.arguments, json!({"blocks": ["a"], "after": "start"}));
        let c = call("cambiar_tipo_bloque", json!({"bloque": "a", "tipo": "lista_numerada"}));
        assert_eq!(c.arguments, json!({"block": "a", "type": "numbered_list"}));
        let c = call("leer_web", json!({"url": "https://example.com"}));
        assert_eq!(c.name, crate::web::T_READ_WEB);
        // new names and new arguments stay as they are; a new argument wins over an old one
        let c = call(T_READ_PAGE, json!({"page": "a", "pagina": "b"}));
        assert_eq!(c.arguments, json!({"page": "a", "pagina": "b"}));
        // another app's tool is never touched
        let c = call("Jira__buscar", json!({"consulta": "x"}));
        assert_eq!((c.name.as_str(), &c.arguments), ("Jira__buscar", &json!({"consulta": "x"})));
        assert_eq!(canonical_name("anadir_bloques"), T_ADD_BLOCKS);
        assert_eq!(canonical_name("otra"), "otra");
    }

    #[test]
    fn appearance_values() {
        assert_eq!(ThemeChoice::from_arg("Oscuro"), Some(ThemeChoice::Dark));
        assert_eq!(AccentChoice::from_arg("ámbar"), Some(AccentChoice::Amber));
        assert_eq!(AccentChoice::from_arg("verde"), Some(AccentChoice::Green));
        assert_eq!(TitleFontChoice::from_arg("sin serifa"), Some(TitleFontChoice::Sans));
        let state = AppearanceChange { theme: Some(ThemeChoice::Dark), accent: Some(AccentChoice::Green), title_font: Some(TitleFontChoice::Serif) };
        let ch = AppearanceChange { theme: Some(ThemeChoice::Light), ..Default::default() };
        let after = state.with(&ch);
        assert_eq!(after.theme, Some(ThemeChoice::Light));
        assert_eq!(state.restricted_to(&ch), AppearanceChange { theme: Some(ThemeChoice::Dark), ..Default::default() });
        assert!(ch.holds_in(&after) && !ch.holds_in(&state));
    }

    #[test]
    fn describing_calls_shows_little() {
        let c = ToolCall { id: "1".into(), name: T_SEARCH.into(), arguments: json!({"query": "presupuesto"}), raw: String::new(), valid_json: true };
        assert_eq!(describe_call(&c), "Buscando «presupuesto»");
        // an old call is described too
        let c = ToolCall { id: "1".into(), name: "buscar".into(), arguments: json!({"consulta": "presupuesto"}), raw: String::new(), valid_json: true };
        assert_eq!(describe_call(&c), "Buscando «presupuesto»");
        // every tool of the registry has its own line
        for t in all() {
            let c = ToolCall { id: "1".into(), name: t.name.into(), arguments: json!({}), raw: String::new(), valid_json: true };
            assert_ne!(describe_call(&c), "Herramienta desconocida", "{}", t.name);
        }
    }
}
