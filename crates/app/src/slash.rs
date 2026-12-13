//! The `/` menu: which block types it offers, how it filters them and when it
//! opens. Pure logic, no GPUI types (the menu itself is drawn by `page_ext.rs`).
//!
//! Behaviour follows the Flutter app (`FEATURES.md` section 6): the list is
//! filtered by what is typed after the `/`, types used recently come first,
//! arrows move, Enter confirms, Esc closes. It opens when a `/` is typed at the
//! start of a block or after a space.

use std::collections::HashMap;

use folio_ui::IconName;

/// What choosing an entry does.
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
    /// Two or three columns of blocks.
    Columns,
    /// A button that inserts a set of blocks.
    TemplateButton,
    /// Inline command: insert today's date as text.
    InsertDate,
    /// Inline command: duplicate the previous block.
    DuplicatePrev,
}

pub struct SlashItem {
    pub action: SlashAction,
    pub label: &'static str,
    pub hint: &'static str,
    /// Extra words the filter matches (Spanish and English, as the old app's keys).
    pub keywords: &'static str,
    pub icon: IconName,
}

/// Every entry, in the order of the old app's catalogue (basic text, lists, media, commands).
pub const ITEMS: &[SlashItem] = &[
    SlashItem { action: SlashAction::Paragraph, label: "Texto", hint: "Párrafo de texto", keywords: "paragraph text parrafo", icon: IconName::Type },
    SlashItem { action: SlashAction::H1, label: "Título 1", hint: "Encabezado grande", keywords: "h1 heading titulo encabezado", icon: IconName::Heading1 },
    SlashItem { action: SlashAction::H2, label: "Título 2", hint: "Encabezado mediano", keywords: "h2 heading titulo encabezado", icon: IconName::Heading2 },
    SlashItem { action: SlashAction::H3, label: "Título 3", hint: "Encabezado pequeño", keywords: "h3 heading titulo encabezado", icon: IconName::Heading3 },
    SlashItem { action: SlashAction::Quote, label: "Cita", hint: "Cita con barra lateral", keywords: "quote blockquote", icon: IconName::Quote },
    SlashItem { action: SlashAction::Divider, label: "Separador", hint: "Línea horizontal", keywords: "divider rule linea hr", icon: IconName::Minus },
    SlashItem { action: SlashAction::Callout, label: "Aviso", hint: "Texto destacado con icono", keywords: "callout nota aviso", icon: IconName::Info },
    SlashItem { action: SlashAction::Bullet, label: "Lista", hint: "Lista de viñetas", keywords: "bullet list lista vinetas", icon: IconName::List },
    SlashItem { action: SlashAction::Numbered, label: "Lista numerada", hint: "Lista con números", keywords: "numbered list ordered numerada", icon: IconName::ListOrdered },
    SlashItem { action: SlashAction::Todo, label: "Tarea", hint: "Lista de tareas con casilla", keywords: "todo task checkbox tarea", icon: IconName::SquareCheck },
    SlashItem { action: SlashAction::Toggle, label: "Desplegable", hint: "Sección que se pliega", keywords: "toggle collapse plegable", icon: IconName::ChevronRight },
    SlashItem { action: SlashAction::Image, label: "Imagen", hint: "Imagen local o de una URL", keywords: "image picture foto imagen", icon: IconName::Image },
    SlashItem { action: SlashAction::Code, label: "Código", hint: "Bloque de código", keywords: "code codigo snippet", icon: IconName::Code },
    SlashItem { action: SlashAction::Table, label: "Tabla", hint: "Tabla editable", keywords: "table tabla grid", icon: IconName::Table },
    SlashItem { action: SlashAction::Task, label: "Tarea con fecha", hint: "Tarea con fecha, prioridad y estado", keywords: "task tarea fecha date priority prioridad estado due vence", icon: IconName::ListChecks },
    SlashItem { action: SlashAction::Board, label: "Tablero", hint: "Tablero Kanban con las tareas de la página", keywords: "kanban board tablero columnas tareas trello", icon: IconName::LayoutGrid },
    SlashItem { action: SlashAction::Database, label: "Base de datos", hint: "Filas con propiedades y vistas de tabla, tablero, calendario…", keywords: "database base de datos tabla notion propiedades", icon: IconName::Table },
    SlashItem { action: SlashAction::Canvas, label: "Lienzo", hint: "Lienzo infinito con notas, formas, conectores y dibujo", keywords: "canvas lienzo pizarra whiteboard dibujo diagrama mapa", icon: IconName::Pencil },
    SlashItem { action: SlashAction::Equation, label: "Ecuación", hint: "Fórmula matemática en LaTeX", keywords: "equation ecuacion formula latex math matematicas tex katex", icon: IconName::Hash },
    SlashItem { action: SlashAction::Mermaid, label: "Diagrama Mermaid", hint: "Diagrama de flujo, secuencia, Gantt…", keywords: "mermaid diagram diagrama flowchart flujo secuencia gantt grafico", icon: IconName::GitBranch },
    SlashItem { action: SlashAction::Bookmark, label: "Marcador", hint: "Tarjeta con un enlace", keywords: "bookmark marcador enlace link url web", icon: IconName::Link },
    SlashItem { action: SlashAction::File, label: "Archivo", hint: "Adjunta un archivo (PDF, documento...)", keywords: "file archivo adjunto attachment pdf documento", icon: IconName::Paperclip },
    SlashItem { action: SlashAction::Audio, label: "Audio", hint: "Adjunta un archivo de audio", keywords: "audio sonido musica mp3 wav", icon: IconName::Music },
    SlashItem { action: SlashAction::Video, label: "Vídeo", hint: "Adjunta un archivo de vídeo", keywords: "video vídeo pelicula mp4", icon: IconName::Video },
    SlashItem { action: SlashAction::Embed, label: "Incrustado", hint: "Tarjeta de una página o vídeo web", keywords: "embed incrustar youtube web iframe", icon: IconName::ExternalLink },
    SlashItem { action: SlashAction::Drive, label: "Archivos de Drive", hint: "Carpetas visuales con archivos adjuntos", keywords: "drive archivos files carpetas folders adjuntos almacenamiento", icon: IconName::FolderOpen },
    SlashItem { action: SlashAction::Columns, label: "Columnas", hint: "Bloques en 2 o 3 columnas", keywords: "columns columnas column_list layout lado", icon: IconName::PanelLeft },
    SlashItem { action: SlashAction::TemplateButton, label: "Botón de plantilla", hint: "Un botón que inserta bloques", keywords: "template button plantilla boton insertar repetir", icon: IconName::Layers },
    SlashItem { action: SlashAction::InsertDate, label: "Fecha de hoy", hint: "Inserta la fecha actual", keywords: "date fecha hoy today", icon: IconName::Calendar },
    SlashItem { action: SlashAction::DuplicatePrev, label: "Duplicar bloque anterior", hint: "Copia el bloque de arriba", keywords: "duplicate duplicar copiar", icon: IconName::Copy },
];

/// Lowercase and drop the common Spanish accents, so "titulo" finds "Título".
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// Entries matching `query`, most recently used first (then catalogue order).
pub fn filter(query: &str, recent: &HashMap<SlashAction, u32>) -> Vec<&'static SlashItem> {
    let q = fold(query.trim());
    let mut hits: Vec<(usize, &SlashItem)> = ITEMS
        .iter()
        .enumerate()
        .filter(|(_, it)| {
            q.is_empty()
                || fold(it.label).contains(&q)
                || fold(it.keywords).split_whitespace().any(|k| k.starts_with(&q))
        })
        .collect();
    hits.sort_by_key(|(i, it)| {
        let prefix = q.is_empty() || fold(it.label).starts_with(&q);
        (std::cmp::Reverse(recent.get(&it.action).copied().unwrap_or(0)), !prefix, *i)
    });
    hits.into_iter().map(|(_, it)| it).collect()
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
    const MONTHS: [&str; 12] = [
        "enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre",
    ];
    let (y, m, d) = civil_from_days(unix_secs.div_euclid(86_400));
    format!("{d} de {} de {y}", MONTHS[(m - 1) as usize])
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
        let labels = |q: &str| filter(q, &none).iter().map(|i| i.label).collect::<Vec<_>>();
        assert_eq!(labels("").len(), ITEMS.len());
        assert_eq!(labels("tabla")[0], "Tabla");
        assert!(labels("table").contains(&"Tabla"));
        assert_eq!(labels("kanban"), vec!["Tablero"]);
        assert!(labels("titulo").starts_with(&["Título 1", "Título 2", "Título 3"]));
        assert_eq!(labels("TÍTULO 2"), vec!["Título 2"]);
        assert!(labels("img").is_empty() || labels("img").contains(&"Imagen"));
        assert_eq!(labels("image"), vec!["Imagen"]);
        assert!(labels("zzzz").is_empty());
    }

    #[test]
    fn recent_types_come_first_and_ties_keep_catalogue_order() {
        let mut recent = HashMap::new();
        recent.insert(SlashAction::Table, 3);
        recent.insert(SlashAction::Todo, 1);
        let all = filter("", &recent);
        assert_eq!(all[0].action, SlashAction::Table);
        assert_eq!(all[1].action, SlashAction::Todo);
        assert_eq!(all[2].action, SlashAction::Paragraph);
    }

    #[test]
    fn every_action_has_exactly_one_entry() {
        let mut seen = std::collections::HashSet::new();
        assert!(ITEMS.iter().all(|i| seen.insert(i.action)));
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
