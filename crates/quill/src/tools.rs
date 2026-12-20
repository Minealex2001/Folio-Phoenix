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
    /// For the model: what it does and when to use it (Spanish is fine; models read both).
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
    /// This turn read a web page or search results (`leer_web`, `buscar_web`).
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

/// Theme of the app (`cambiar_apariencia`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    Dark,
    Light,
    System,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::Dark, ThemeChoice::Light, ThemeChoice::System];
    /// The value the model writes.
    pub fn arg(self) -> &'static str {
        match self {
            Self::Dark => "oscuro",
            Self::Light => "claro",
            Self::System => "sistema",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => folio_i18n::tr_static!("quillcore-tools-theme-dark"),
            Self::Light => folio_i18n::tr_static!("quillcore-tools-theme-light"),
            Self::System => folio_i18n::tr_static!("quillcore-tools-theme-system"),
        }
    }
    pub fn from_arg(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.arg() == fold_arg(s))
    }
}

/// Accent colour (the app's `prefs::Accent`; [`AccentChoice::key`] is its stored key).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentChoice {
    Green,
    Amber,
    Blue,
    Violet,
}

impl AccentChoice {
    pub const ALL: [AccentChoice; 4] = [AccentChoice::Green, AccentChoice::Amber, AccentChoice::Blue, AccentChoice::Violet];
    pub fn arg(self) -> &'static str {
        match self {
            Self::Green => "lima",
            Self::Amber => "ambar",
            Self::Blue => "azul",
            Self::Violet => "violeta",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Green => folio_i18n::tr_static!("quillcore-tools-accent-green"),
            Self::Amber => folio_i18n::tr_static!("quillcore-tools-accent-amber"),
            Self::Blue => folio_i18n::tr_static!("quillcore-tools-accent-blue"),
            Self::Violet => folio_i18n::tr_static!("quillcore-tools-accent-violet"),
        }
    }
    /// The key the app stores (`green`, `amber`, `blue`, `violet`).
    pub fn key(self) -> &'static str {
        match self {
            Self::Green => "green",
            Self::Amber => "amber",
            Self::Blue => "blue",
            Self::Violet => "violet",
        }
    }
    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.key() == s)
    }
    pub fn from_arg(s: &str) -> Option<Self> {
        let s = fold_arg(s);
        Self::ALL.into_iter().find(|a| a.arg() == s || a.key() == s || (s == "verde" && *a == Self::Green))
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

// ------------------------------------------------------------------ registry

pub const T_BUSCAR: &str = "buscar";
pub const T_LEER_PAGINA: &str = "leer_pagina";
pub const T_LISTAR_PAGINAS: &str = "listar_paginas";
pub const T_LISTAR_TAREAS: &str = "listar_tareas";
pub const T_LISTAR_EVENTOS: &str = "listar_eventos";
pub const T_RECORDAR: &str = "recordar";
pub const T_GUARDAR_RECUERDO: &str = "guardar_recuerdo";
pub const T_OLVIDAR_RECUERDO: &str = "olvidar_recuerdo";

/// Tools that write Quill's memory (not the notebook): they never show a card, but only what the user says
/// in the chat may use them (a turn that read a meeting or a web page cannot), and MCP clients don't get them.
pub fn is_memory_write(name: &str) -> bool {
    name == T_GUARDAR_RECUERDO || name == T_OLVIDAR_RECUERDO
}
pub const T_ANADIR_BLOQUES: &str = "anadir_bloques";
pub const T_EDITAR_BLOQUE: &str = "editar_bloque";
pub const T_BORRAR_BLOQUES: &str = "borrar_bloques";
pub const T_CREAR_PAGINA: &str = "crear_pagina";
pub const T_RENOMBRAR_PAGINA: &str = "renombrar_pagina";
pub const T_MOVER_PAGINA: &str = "mover_pagina";
pub const T_CAMBIAR_ICONO: &str = "cambiar_icono";
pub const T_CREAR_TAREA: &str = "crear_tarea";
pub const T_ACTUALIZAR_TAREA: &str = "actualizar_tarea";
pub const T_MOVER_A_PAPELERA: &str = "mover_a_papelera";
pub const T_BORRAR_PARA_SIEMPRE: &str = "borrar_para_siempre";
pub const T_VACIAR_PAPELERA: &str = "vaciar_papelera";
pub const T_CAMBIAR_APARIENCIA: &str = "cambiar_apariencia";
// reads and changes added later (read_more.rs, actions_more.rs)
pub const T_LISTAR_PAPELERA: &str = "listar_papelera";
pub const T_ENLACES_PAGINA: &str = "enlaces_pagina";
pub const T_HISTORIAL_PAGINA: &str = "historial_pagina";
pub const T_LISTAR_CALENDARIOS: &str = "listar_calendarios";
pub const T_MOVER_BLOQUES: &str = "mover_bloques";
pub const T_CAMBIAR_TIPO_BLOQUE: &str = "cambiar_tipo_bloque";
pub const T_RESTAURAR_PAGINA: &str = "restaurar_pagina";
pub const T_CAMBIAR_PROPIEDADES: &str = "cambiar_propiedades_pagina";
pub const T_RESTAURAR_VERSION: &str = "restaurar_version";
pub const T_CREAR_EVENTO: &str = "crear_evento";
pub const T_EDITAR_EVENTO: &str = "editar_evento";
pub const T_BORRAR_EVENTO: &str = "borrar_evento";

/// Values of `cambiar_tipo_bloque.tipo` (the text kinds of the editor's «Convertir en»).
pub const BLOCK_TYPES: [&str; 11] = ["parrafo", "titulo1", "titulo2", "titulo3", "lista", "lista_numerada", "casilla", "cita", "aviso", "desplegable", "codigo"];
/// Values of `alcance` for an event of a series.
pub const EVENT_SCOPES: [&str; 3] = ["serie", "solo_esta", "esta_y_siguientes"];
/// Values of `crear_evento.repetir`.
pub const REPEATS: [&str; 6] = ["no", "diaria", "laborables", "semanal", "mensual", "anual"];

/// Values of `listar_tareas.filtro`.
pub const TASK_FILTERS: [&str; 7] = ["pendientes", "hechas", "todas", "hoy", "atrasadas", "proximos_7_dias", "sin_fecha"];
/// Values of `prioridad`.
pub const PRIORITIES: [&str; 5] = ["urgente", "alta", "media", "baja", "muy_baja"];
/// Values of `estado` of a task.
pub const TASK_STATES: [&str; 3] = ["pendiente", "en_curso", "hecha"];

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

const DAY: &str = "AAAA-MM-DD.";
const HOUR: &str = "HH:MM.";
const EVENT_ARG: &str = "Id (evento=… de listar_eventos).";

const PAGE_ARG: &str = "Id de la página, o su título exacto si es único.";

fn build() -> Vec<ToolDef> {
    vec![
        // ---------------------------------------------------------------- reads
        ToolDef {
            name: T_BUSCAR,
            description: "Busca en toda la libreta (páginas, tareas, reuniones y eventos) por palabras o por significado. \
Devuelve fragmentos con el id de su página y de sus bloques: úsala si las fuentes no bastan o para encontrar lo que quieras cambiar.",
            parameters: obj(json!({"consulta": s("Qué buscar, en lenguaje natural o con palabras clave."), "limite": int("1-20; 8 por defecto.")}), &["consulta"]),
            action: None,
        },
        ToolDef {
            name: T_LEER_PAGINA,
            description: "Lee una página entera: su título y cada bloque con su id, su tipo y su texto, en orden. Si la página es larga \
devuelve un trozo y dice desde qué bloque seguir.",
            parameters: obj(json!({"pagina": s(PAGE_ARG), "desde": int("Primer bloque a leer (0 = el principio), para seguir una página larga.")}), &["pagina"]),
            action: None,
        },
        ToolDef {
            name: T_LISTAR_PAGINAS,
            description: "Lista páginas con su id: sin «pagina», el árbol de toda la libreta; con «pagina», solo sus subpáginas directas.",
            parameters: obj(json!({"pagina": s("Id o título de la página cuyas subpáginas quieres ver. Vacío: toda la libreta.")}), &[]),
            action: None,
        },
        ToolDef {
            name: T_LISTAR_TAREAS,
            description: "Lista las tareas de la libreta (las casillas sueltas de una lista no son tareas) con su id de bloque, su página, si están hechas y su fecha.",
            parameters: obj(
                json!({
                    "filtro": en("Qué tareas: pendientes (por defecto), hechas, todas, hoy, atrasadas, proximos_7_dias o sin_fecha.", &TASK_FILTERS),
                    "pagina": s("Solo las de esta página (id o título). Vacío: todas."),
                    "limite": int("1-100; 30 por defecto."),
                }),
                &[],
            ),
            action: None,
        },
        ToolDef {
            name: T_LISTAR_EVENTOS,
            description: "Lista los eventos del calendario entre dos fechas (ambas incluidas), con su hora.",
            parameters: obj(
                json!({"desde": s("Primer día, AAAA-MM-DD."), "hasta": s("Último día, AAAA-MM-DD (por defecto, 7 días después de «desde»).")}),
                &["desde"],
            ),
            action: None,
        },
        ToolDef {
            name: T_RECORDAR,
            description: "Busca en la memoria de Quill (lo que ha aprendido del usuario en chats, notas y reuniones).",
            parameters: obj(json!({"consulta": s("De qué quieres acordarte."), "limite": int("1-20; 8 por defecto.")}), &["consulta"]),
            action: None,
        },
        ToolDef {
            name: T_GUARDAR_RECUERDO,
            description: "Guarda en la memoria de Quill algo que el usuario te cuenta de sí mismo o te pide que recuerdes \
(dónde vive, a qué se dedica, gustos, personas, preferencias). Una frase corta en tercera persona, por ejemplo «Vive en Madrid». \
Un recuerdo de perfil (restricción, preferencia o dato) sustituye al que ya haya con el mismo tema; si pone al día otro recuerdo \
concreto, pasa su id en «sustituye» en vez de guardar uno nuevo.",
            parameters: obj(
                json!({
                    "texto": s("El recuerdo, una frase corta en tercera persona, completa (si sustituye a otro, con lo que siga siendo verdad)."),
                    "tipo": {"type": "string", "description": "restriccion: salud, alergias, dieta, límites como un presupuesto. preferencia: cómo quiere las cosas (estilo y formato de las respuestas, idioma, herramientas). dato: algo vigente de él (ciudad, trabajo, equipos, personas, mascotas). episodio: algo que pasó.", "enum": ["restriccion", "preferencia", "dato", "episodio"]},
                    "tema": s("Si no es un episodio: tema corto y genérico (ciudad, sistema operativo, lenguaje de programación, presupuesto, alergias, estilo de respuesta, mascota…)."),
                    "sustituye": int("Id de un recuerdo que este pone al día (en el perfil o atributo recuerdo=… de una fuente de memoria). Vacío: uno nuevo.")
                }),
                &["texto", "tipo"],
            ),
            action: None,
        },
        ToolDef {
            name: T_OLVIDAR_RECUERDO,
            description: "Olvida un recuerdo de la memoria de Quill porque el usuario lo pide o porque ya no es cierto y no hay nada que lo sustituya.",
            parameters: obj(json!({"id": int("Id del recuerdo (atributo recuerdo=… de una fuente de memoria).")}), &["id"]),
            action: None,
        },
        ToolDef {
            name: T_LISTAR_PAPELERA,
            description: "Lista la papelera: id de cada página y cuándo se tiró.",
            parameters: obj(json!({}), &[]),
            action: None,
        },
        ToolDef {
            name: T_ENLACES_PAGINA,
            description: "Qué páginas enlazan a una página y a cuáles enlaza ella.",
            parameters: obj(json!({"pagina": s(PAGE_ARG)}), &["pagina"]),
            action: None,
        },
        ToolDef {
            name: T_HISTORIAL_PAGINA,
            description: "Versiones guardadas de una página, de la más nueva a la más antigua, con su id (para restaurar_version).",
            parameters: obj(json!({"pagina": s(PAGE_ARG), "limite": int("1-50; 20 por defecto.")}), &["pagina"]),
            action: None,
        },
        ToolDef {
            name: T_LISTAR_CALENDARIOS,
            description: "Lista los calendarios con su id y si Quill puede cambiar sus eventos.",
            parameters: obj(json!({}), &[]),
            action: None,
        },
        // ---------------------------------------------------------------- changes
        ToolDef {
            name: T_ANADIR_BLOQUES,
            description: "Añade contenido a una página existente. El contenido va en Markdown: párrafos, # títulos, - listas, \
1. listas numeradas, - [ ] casillas, > citas, tablas con |, ``` código (```mermaid para diagramas) y --- separadores. Por defecto se añade al final.",
            parameters: obj(
                json!({
                    "pagina": s(PAGE_ARG),
                    "markdown": s("El contenido a añadir, en Markdown sencillo."),
                    "despues_de": s("Id del bloque tras el que insertar. Vacío: al final de la página."),
                }),
                &["pagina", "markdown"],
            ),
            action: Some(Action::EditPage),
        },
        ToolDef {
            name: T_EDITAR_BLOQUE,
            description: "Cambia el texto de un bloque de texto (párrafo, título, elemento de lista, casilla, cita, código). Para tareas usa actualizar_tarea.",
            parameters: obj(json!({"bloque": s("Id del bloque."), "texto": s("El texto nuevo completo del bloque (Markdown en línea: **negrita**, *cursiva*, `código`).")}), &["bloque", "texto"]),
            action: Some(Action::EditPage),
        },
        ToolDef {
            name: T_BORRAR_BLOQUES,
            description: "Quita bloques de una página (todos de la misma página).",
            parameters: obj(json!({"bloques": {"type": "array", "items": {"type": "string"}, "description": "Ids de los bloques a quitar."}}), &["bloques"]),
            action: Some(Action::EditPage),
        },
        ToolDef {
            name: T_CREAR_PAGINA,
            description: "Crea una página nueva con su contenido. El título debe describir el contenido.",
            parameters: obj(
                json!({
                    "titulo": plain("string"),
                    "markdown": s("Contenido inicial en Markdown sencillo (puede ir vacío)."),
                    "padre": s("Id o título de la página madre. Vacío: la raíz."),
                    "icono": s("Un emoji para la página (opcional)."),
                }),
                &["titulo"],
            ),
            action: Some(Action::CreatePage),
        },
        ToolDef {
            name: T_RENOMBRAR_PAGINA,
            description: "Cambia el título de una página.",
            parameters: obj(json!({"pagina": s(PAGE_ARG), "titulo": plain("string")}), &["pagina", "titulo"]),
            action: Some(Action::OrganizePages),
        },
        ToolDef {
            name: T_MOVER_PAGINA,
            description: "Mueve una página (con sus subpáginas) dentro de otra o a la raíz.",
            parameters: obj(
                json!({
                    "pagina": s(PAGE_ARG),
                    "destino": s("Id o título de la nueva página madre. Vacío: la raíz."),
                    "despues_de": s("Id de la página hermana tras la que colocarla. Vacío: al final."),
                }),
                &["pagina"],
            ),
            action: Some(Action::OrganizePages),
        },
        ToolDef {
            name: T_CAMBIAR_ICONO,
            description: "Pone o quita el icono (un emoji) de una página.",
            parameters: obj(json!({"pagina": s(PAGE_ARG), "icono": s("Un solo emoji. Vacío: quita el icono.")}), &["pagina", "icono"]),
            action: Some(Action::OrganizePages),
        },
        ToolDef {
            name: T_CREAR_TAREA,
            description: "Crea una tarea en una página (al final, o tras un bloque).",
            parameters: obj(
                json!({
                    "pagina": s(PAGE_ARG),
                    "titulo": s("Qué hay que hacer."),
                    "vence": s("Fecha límite, AAAA-MM-DD (opcional)."),
                    "prioridad": plain_enum(&PRIORITIES),
                    "descripcion": s("Detalles (opcional)."),
                    "despues_de": s("Id del bloque tras el que insertarla. Vacío: al final."),
                }),
                &["pagina", "titulo"],
            ),
            action: Some(Action::Tasks),
        },
        ToolDef {
            name: T_ACTUALIZAR_TAREA,
            description: "Cambia una tarea o casilla: marcarla hecha o pendiente, cambiar su título, su fecha o su prioridad. Solo cambia lo que indiques.",
            parameters: obj(
                json!({
                    "bloque": s("Id del bloque de la tarea o casilla."),
                    "hecha": {"type": "boolean", "description": "true: hecha; false: pendiente."},
                    "estado": en("Estado de una tarea (en_curso solo para tareas, no casillas).", &TASK_STATES),
                    "titulo": plain("string"),
                    "vence": s("AAAA-MM-DD; vacía: quitar la fecha."),
                    "prioridad": {"type": "string", "description": "Prioridad nueva; «ninguna» la quita.", "enum": ["urgente", "alta", "media", "baja", "muy_baja", "ninguna"]},
                }),
                &["bloque"],
            ),
            action: Some(Action::Tasks),
        },
        ToolDef {
            name: T_MOVER_A_PAPELERA,
            description: "Mueve una página y sus subpáginas a la papelera (se pueden recuperar).",
            parameters: obj(json!({"pagina": s(PAGE_ARG)}), &["pagina"]),
            action: Some(Action::Trash),
        },
        ToolDef {
            name: T_BORRAR_PARA_SIEMPRE,
            description: "Borra para siempre una página y sus subpáginas (esté o no en la papelera). No se puede deshacer: úsala solo si el usuario lo pide así.",
            parameters: obj(json!({"pagina": s("Id de la página (también de una que esté en la papelera).")}), &["pagina"]),
            action: Some(Action::DeleteForever),
        },
        ToolDef {
            name: T_VACIAR_PAPELERA,
            description: "Borra para siempre todo lo que hay en la papelera. No se puede deshacer.",
            parameters: obj(json!({}), &[]),
            action: Some(Action::DeleteForever),
        },
        ToolDef {
            name: T_CAMBIAR_APARIENCIA,
            description: "Cambia la apariencia de Folio: tema, color de acento o letra de los títulos. Nada más: ningún otro ajuste se puede cambiar.",
            parameters: obj(
                json!({
                    "tema": plain_enum(&["oscuro", "claro", "sistema"]),
                    "acento": plain_enum(&["lima", "ambar", "azul", "violeta"]),
                    "letra_titulos": en("Letra de los títulos de página: serif (con serifa) o sans (sin serifa).", &["serif", "sans"]),
                }),
                &[],
            ),
            action: Some(Action::Appearance),
        },
        ToolDef {
            name: T_MOVER_BLOQUES,
            description: "Cambia de sitio bloques dentro de su página, en el orden en que estaban.",
            parameters: obj(
                json!({
                    "bloques": strings("Ids, de la misma página."),
                    "despues_de": s("Id del bloque tras el que ponerlos, o principio, o final (por defecto)."),
                }),
                &["bloques"],
            ),
            action: Some(Action::EditPage),
        },
        ToolDef {
            name: T_CAMBIAR_TIPO_BLOQUE,
            description: "Convierte un bloque de texto en otro tipo conservando su texto.",
            parameters: obj(json!({"bloque": s("Id del bloque."), "tipo": plain_enum(&BLOCK_TYPES)}), &["bloque", "tipo"]),
            action: Some(Action::EditPage),
        },
        ToolDef {
            name: T_RESTAURAR_PAGINA,
            description: "Saca una página de la papelera (con sus subpáginas) y la devuelve a su sitio.",
            parameters: obj(json!({"pagina": s("Id (de listar_papelera).")}), &["pagina"]),
            action: Some(Action::Trash),
        },
        ToolDef {
            name: T_CAMBIAR_PROPIEDADES,
            description: "Cambia la cabecera de una página: descripción (vacía: quitarla), etiquetas, ancho completo o valores de sus propiedades.",
            parameters: obj(
                json!({
                    "pagina": s(PAGE_ARG),
                    "descripcion": plain("string"),
                    "anadir_etiquetas": plain_strings(),
                    "quitar_etiquetas": plain_strings(),
                    "ancho_completo": plain("boolean"),
                    "propiedades": {
                        "type": "array",
                        "description": "Propiedades que ya tiene. Casilla: sí/no; fecha: AAAA-MM-DD; varias opciones: con comas.",
                        "items": obj(json!({"nombre": plain("string"), "valor": plain("string")}), &["nombre", "valor"]),
                    },
                }),
                &["pagina"],
            ),
            action: Some(Action::OrganizePages),
        },
        ToolDef {
            name: T_RESTAURAR_VERSION,
            description: "Devuelve una página a una versión (id de historial_pagina); la de ahora queda guardada.",
            parameters: obj(json!({"version": plain("integer")}), &["version"]),
            action: Some(Action::EditPage),
        },
        ToolDef {
            name: T_CREAR_EVENTO,
            description: "Crea un evento en un calendario propio. Sin horas: todo el día (fecha_fin si dura varios); sin hora_fin: una hora.",
            parameters: obj(
                json!({
                    "titulo": plain("string"),
                    "fecha": s(DAY),
                    "hora_inicio": s(HOUR),
                    "hora_fin": s(HOUR),
                    "fecha_fin": s(DAY),
                    "calendario": s("Id o nombre; por defecto, el primero."),
                    "lugar": plain("string"),
                    "notas": plain("string"),
                    "repetir": plain_enum(&REPEATS),
                }),
                &["titulo", "fecha"],
            ),
            action: Some(Action::Calendar),
        },
        ToolDef {
            name: T_EDITAR_EVENTO,
            description: "Cambia un evento de un calendario propio; solo lo que indiques (vacío quita lugar o notas). Si se repite, alcance es \
obligatorio y, si no es la serie, repeticion dice qué día.",
            parameters: obj(
                json!({
                    "evento": s(EVENT_ARG),
                    "alcance": plain_enum(&EVENT_SCOPES),
                    "repeticion": s(DAY),
                    "titulo": plain("string"),
                    "fecha": s(DAY),
                    "hora_inicio": s(HOUR),
                    "hora_fin": s(HOUR),
                    "todo_el_dia": plain("boolean"),
                    "lugar": plain("string"),
                    "notas": plain("string"),
                    "calendario": s("Id o nombre."),
                }),
                &["evento"],
            ),
            action: Some(Action::Calendar),
        },
        ToolDef {
            name: T_BORRAR_EVENTO,
            description: "Borra un evento de un calendario propio. Si se repite, alcance y repeticion como en editar_evento.",
            parameters: obj(json!({"evento": s(EVENT_ARG), "alcance": plain_enum(&EVENT_SCOPES), "repeticion": s(DAY)}), &["evento"]),
            action: Some(Action::Calendar),
        },
    ]
}

/// Every tool of the registry, reads first.
pub fn all() -> &'static [ToolDef] {
    static ALL: OnceLock<Vec<ToolDef>> = OnceLock::new();
    ALL.get_or_init(build)
}

/// A tool by name (`None`: not in the registry, so it never runs).
pub fn find(name: &str) -> Option<&'static ToolDef> {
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
    T_BUSCAR,
    T_LEER_PAGINA,
    T_LISTAR_PAGINAS,
    T_LISTAR_TAREAS,
    T_LISTAR_EVENTOS,
    T_RECORDAR,
    T_GUARDAR_RECUERDO,
    T_OLVIDAR_RECUERDO,
    T_ANADIR_BLOQUES,
    T_EDITAR_BLOQUE,
    T_BORRAR_BLOQUES,
    T_CREAR_PAGINA,
    T_RENOMBRAR_PAGINA,
    T_MOVER_PAGINA,
    T_CAMBIAR_ICONO,
    T_CREAR_TAREA,
    T_ACTUALIZAR_TAREA,
    T_CREAR_EVENTO,
    T_MOVER_A_PAPELERA,
    T_BORRAR_PARA_SIEMPRE,
    T_VACIAR_PAPELERA,
    T_CAMBIAR_APARIENCIA,
    T_LISTAR_CALENDARIOS,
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
    let p = arg_str(call, "pagina");
    match call.name.as_str() {
        T_BUSCAR => tr!("quillcore-tools-search", q = quoted(arg_str(call, "consulta")).as_str()),
        T_LEER_PAGINA => tr!("quillcore-tools-read-page"),
        T_LISTAR_TAREAS => tr!("quillcore-tools-list-tasks"),
        T_LISTAR_EVENTOS => tr!("quillcore-tools-list-events"),
        T_RECORDAR => tr!("quillcore-tools-recall", q = quoted(arg_str(call, "consulta")).as_str()),
        T_GUARDAR_RECUERDO => tr!("quillcore-tools-remember", q = quoted(arg_str(call, "texto")).as_str()),
        T_OLVIDAR_RECUERDO => tr!("quillcore-tools-forget"),
        T_ANADIR_BLOQUES => tr!("quillcore-tools-add-blocks"),
        T_EDITAR_BLOQUE => tr!("quillcore-tools-edit-block"),
        T_BORRAR_BLOQUES => tr!("quillcore-tools-delete-blocks"),
        T_CREAR_PAGINA => tr!("quillcore-tools-create-page", q = quoted(arg_str(call, "titulo")).as_str()),
        T_RENOMBRAR_PAGINA => tr!("quillcore-tools-rename-page", q = quoted(arg_str(call, "titulo")).as_str()),
        T_MOVER_PAGINA => tr!("quillcore-tools-move-page"),
        T_CAMBIAR_ICONO => tr!("quillcore-tools-change-icon"),
        T_CREAR_TAREA => tr!("quillcore-tools-create-task", q = quoted(arg_str(call, "titulo")).as_str()),
        T_ACTUALIZAR_TAREA => tr!("quillcore-tools-update-task"),
        T_MOVER_A_PAPELERA => tr!("quillcore-tools-trash"),
        T_BORRAR_PARA_SIEMPRE => tr!("quillcore-tools-delete-forever"),
        T_VACIAR_PAPELERA => tr!("quillcore-tools-empty-trash"),
        T_CAMBIAR_APARIENCIA => tr!("quillcore-tools-appearance"),
        T_LISTAR_PAPELERA => tr!("quillcore-tools-list-trash"),
        T_ENLACES_PAGINA => tr!("quillcore-tools-page-links"),
        T_HISTORIAL_PAGINA => tr!("quillcore-tools-page-history"),
        T_LISTAR_CALENDARIOS => tr!("quillcore-tools-list-calendars"),
        T_MOVER_BLOQUES => tr!("quillcore-tools-move-blocks"),
        T_CAMBIAR_TIPO_BLOQUE => tr!("quillcore-tools-block-type"),
        T_RESTAURAR_PAGINA => tr!("quillcore-tools-restore-page"),
        T_CAMBIAR_PROPIEDADES => tr!("quillcore-tools-page-props"),
        T_RESTAURAR_VERSION => tr!("quillcore-tools-restore-version"),
        T_CREAR_EVENTO => tr!("quillcore-tools-create-event", q = quoted(arg_str(call, "titulo")).as_str()),
        T_EDITAR_EVENTO => tr!("quillcore-tools-edit-event"),
        T_BORRAR_EVENTO => tr!("quillcore-tools-delete-event"),
        T_LISTAR_PAGINAS => if p.is_empty() { tr!("quillcore-tools-list-tree") } else { tr!("quillcore-tools-list-subpages") },
        n if crate::web::is_web(n) => crate::web::describe_call(call),
        _ => tr!("quillcore-tools-unknown"),
    }
}

/// What the model reads when the user said «Nunca» (or «No») to a change.
pub fn refused_message(action: Action, once: bool) -> String {
    if once {
        folio_i18n::tr!("quillcore-tools-refused-once", action = action.label())
    } else {
        folio_i18n::tr!("quillcore-tools-refused-never", action = action.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(names.len(), 33);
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
        assert_eq!(find(T_VACIAR_PAPELERA).unwrap().action, Some(Action::DeleteForever));
        assert!(find("delete_everything").is_none());
        assert_eq!(read_specs().len(), 10);
        // small contexts: a subset of the registry, the whole registry from 16K
        assert_eq!(specs_for_context(8192).len(), COMPACT_TOOLS.len());
        assert!(COMPACT_TOOLS.iter().all(|n| find(n).is_some()));
        assert_eq!(specs_for_context(FULL_TOOLS_MIN_CONTEXT).len(), all().len());
        assert_eq!(specs().len(), 33);
        assert_eq!(find(T_CREAR_EVENTO).unwrap().action, Some(Action::Calendar));
        assert_eq!(Action::from_id("calendar"), Some(Action::Calendar));
        assert!(Action::Calendar.can_always());
        for a in Action::ALL {
            assert_eq!(Action::from_id(a.id()), Some(a));
        }
        assert!(is_memory_write(T_GUARDAR_RECUERDO) && is_memory_write(T_OLVIDAR_RECUERDO) && !is_memory_write(T_RECORDAR));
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
        let c = ToolCall { id: "1".into(), name: T_BUSCAR.into(), arguments: json!({"consulta": "presupuesto"}), raw: String::new(), valid_json: true };
        assert_eq!(describe_call(&c), "Buscando «presupuesto»");
        // every tool of the registry has its own line
        for t in all() {
            let c = ToolCall { id: "1".into(), name: t.name.into(), arguments: json!({}), raw: String::new(), valid_json: true };
            assert_ne!(describe_call(&c), "Herramienta desconocida", "{}", t.name);
        }
    }
}
