//! Folio's own block types, `/` commands, importers and exporters. Registered through
//! [`super::Registry::with_builtins`], with the same checks as an extension's.
//!
//! The order of the commands is the `/` menu's (the old app's catalogue: basic text, lists,
//! media, commands). Labels and words follow `FEATURES.md` section 6.

use super::{
    BlockCaps, BlockTypeDesc, CommandCategory, CommandDesc, CommandTarget, Contributions, ExporterDesc, Fallback, ImporterDesc,
    Payload, ids,
};

fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(str::to_string).collect()
}

/// Capabilities in one line: `t` editable text, `l` list, `c` creatable, `u` host UI, `k` in columns.
fn caps(flags: &str, payload: Payload) -> BlockCaps {
    let has = |c| flags.contains(c);
    BlockCaps { editable_text: has('t'), list: has('l'), payload, creatable: has('c'), host_ui: has('u'), in_columns: has('k') }
}

/// `column_list` → `column-list`, `systemMedia` → `system-media`.
fn kebab(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(if c == '_' { '-' } else { c });
        }
    }
    out
}

fn block(name: &str, aliases: &[&str], label: &str, description: &str, keywords: &str, caps: BlockCaps) -> BlockTypeDesc {
    BlockTypeDesc {
        id: format!("folio.block.{}", kebab(name)),
        type_name: name.into(),
        aliases: aliases.iter().map(|a| a.to_string()).collect(),
        label: label.into(),
        description: description.into(),
        keywords: words(keywords),
        caps,
        fallback: Fallback::Placeholder,
    }
}

fn block_types() -> Vec<BlockTypeDesc> {
    use Payload::*;
    vec![
        block("paragraph", &["text"], "Texto", "Párrafo de texto", "paragraph text parrafo", caps("tck", Inline)),
        block("h1", &["heading1"], "Título 1", "Encabezado grande", "h1 heading titulo", caps("tck", Inline)),
        block("h2", &["heading2"], "Título 2", "Encabezado mediano", "h2 heading titulo", caps("tck", Inline)),
        block("h3", &["heading3"], "Título 3", "Encabezado pequeño", "h3 heading titulo", caps("tck", Inline)),
        block("quote", &[], "Cita", "Cita con barra lateral", "quote cita", caps("tck", Inline)),
        block("divider", &[], "Separador", "Línea horizontal", "divider separador", caps("ck", None)),
        block("callout", &[], "Aviso", "Texto destacado con icono", "callout aviso", caps("tck", Inline)),
        block("bullet", &["bulleted"], "Lista", "Lista de viñetas", "bullet lista", caps("tlck", Inline)),
        block("numbered", &[], "Lista numerada", "Lista con números", "numbered lista", caps("tlck", Inline)),
        block("todo", &["checkbox"], "Casilla", "Lista de tareas con casilla", "todo checkbox", caps("tlck", Inline)),
        block("toggle", &[], "Desplegable", "Sección que se pliega", "toggle desplegable", caps("tc", Inline)),
        block("image", &[], "Imagen", "Imagen local o de una URL", "image imagen", caps("c", Attachment)),
        block("code", &[], "Código", "Bloque de código", "code codigo", caps("tck", Text)),
        block("table", &[], "Tabla", "Tabla editable", "table tabla", caps("c", Json)),
        block("task", &[], "Tarea", "Tarea con fecha, prioridad y estado", "task tarea", caps("tc", Inline)),
        block("kanban", &[], "Tablero Kanban", "Tablero con las tareas de la página", "kanban tablero", caps("cu", None)),
        block("database", &[], "Base de datos", "Filas con propiedades y varias vistas", "database base de datos", caps("cu", Json)),
        block("canvas", &[], "Lienzo infinito", "Notas, formas, conectores y dibujo", "canvas lienzo", caps("cu", Json)),
        block("equation", &[], "Ecuación", "Fórmula matemática en LaTeX", "equation ecuacion latex", caps("tck", Text)),
        block("mermaid", &[], "Diagrama Mermaid", "Diagrama de flujo, secuencia, Gantt…", "mermaid diagrama", caps("tc", Text)),
        block("bookmark", &[], "Marcador", "Tarjeta con un enlace", "bookmark marcador", caps("cu", Link)),
        block("file", &[], "Archivo", "Archivo adjunto", "file archivo", caps("cu", Attachment)),
        block("audio", &[], "Audio", "Archivo de audio adjunto", "audio", caps("cu", Attachment)),
        block("video", &[], "Vídeo", "Archivo de vídeo adjunto", "video", caps("cu", Attachment)),
        block("embed", &[], "Contenido incrustado", "Tarjeta de una página o vídeo web", "embed incrustado", caps("c", Link)),
        block("pageEmbed", &[], "Página incrustada", "Otra página de la libreta, aquí dentro y en vivo", "page embed incrustada transclusion", caps("cu", Json)),
        block("drive", &[], "Archivos de Drive", "Carpetas visuales con archivos adjuntos", "drive archivos", caps("cu", Json)),
        block("column_list", &[], "Columnas", "Bloques en 2 o 3 columnas", "columns columnas", caps("cu", Json)),
        block("template_button", &[], "Botón de plantilla", "Un botón que inserta bloques", "template plantilla", caps("cu", Json)),
        block("meeting_note", &[], "Nota de reunión", "Grabación, transcripción y resumen de una reunión", "meeting reunion", caps("", Json)),
        block("child_page", &[], "Subpágina", "Enlace a una subpágina", "page subpagina", caps("", Opaque)),
        block("toc", &[], "Tabla de contenidos", "Índice de los títulos de la página", "toc indice", caps("u", None)),
        block("breadcrumb", &[], "Ruta de navegación", "Las páginas por encima de esta", "breadcrumb ruta", caps("u", None)),
        block("spotify", &[], "Spotify", "Tarjeta de Spotify", "spotify", caps("", Link)),
        block("systemMedia", &[], "Pista del sistema", "Lo que suena en el equipo", "media musica", caps("", Opaque)),
    ]
}

fn command(name: &str, label: &str, hint: &str, keywords: &str, category: CommandCategory, target: CommandTarget) -> CommandDesc {
    CommandDesc { id: format!("folio.command.{name}"), label: label.into(), hint: hint.into(), keywords: words(keywords), category, target }
}

fn insert(type_name: &str) -> CommandTarget {
    CommandTarget::InsertBlock { type_name: type_name.into() }
}

fn commands() -> Vec<CommandDesc> {
    use CommandCategory::*;
    vec![
        command("paragraph", "Texto", "Párrafo de texto", "paragraph text parrafo", Text, insert("paragraph")),
        command("h1", "Título 1", "Encabezado grande", "h1 heading titulo encabezado", Text, insert("h1")),
        command("h2", "Título 2", "Encabezado mediano", "h2 heading titulo encabezado", Text, insert("h2")),
        command("h3", "Título 3", "Encabezado pequeño", "h3 heading titulo encabezado", Text, insert("h3")),
        command("quote", "Cita", "Cita con barra lateral", "quote blockquote", Text, insert("quote")),
        command("divider", "Separador", "Línea horizontal", "divider rule linea hr", Text, insert("divider")),
        command("callout", "Aviso", "Texto destacado con icono", "callout nota aviso", Text, insert("callout")),
        command("bullet", "Lista", "Lista de viñetas", "bullet list lista vinetas", List, insert("bullet")),
        command("numbered", "Lista numerada", "Lista con números", "numbered list ordered numerada", List, insert("numbered")),
        command("todo", "Casilla", "Elemento de una lista con casilla", "todo checkbox casilla checklist lista", List, insert("todo")),
        command("toggle", "Desplegable", "Sección que se pliega", "toggle collapse plegable", List, insert("toggle")),
        command("image", "Imagen", "Imagen local o de una URL", "image picture foto imagen", Media, insert("image")),
        command("code", "Código", "Bloque de código", "code codigo snippet", Advanced, insert("code")),
        command("table", "Tabla", "Tabla editable", "table tabla grid", Advanced, insert("table")),
        command(
            "task",
            "Tarea",
            "Tarea con descripción, fecha, prioridad y estado",
            "task tarea fecha date priority prioridad estado due vence",
            Advanced,
            insert("task"),
        ),
        command("board", "Tablero", "Tablero Kanban con las tareas de la página", "kanban board tablero columnas tareas trello", Advanced, insert("kanban")),
        command(
            "database",
            "Base de datos",
            "Filas con propiedades y vistas de tabla, tablero, calendario…",
            "database base de datos tabla notion propiedades",
            Advanced,
            insert("database"),
        ),
        command(
            "canvas",
            "Lienzo",
            "Lienzo infinito con notas, formas, conectores y dibujo",
            "canvas lienzo pizarra whiteboard dibujo diagrama mapa",
            Advanced,
            insert("canvas"),
        ),
        command(
            "equation",
            "Ecuación",
            "Fórmula matemática en LaTeX",
            "equation ecuacion formula latex math matematicas tex katex",
            Advanced,
            insert("equation"),
        ),
        command(
            "mermaid",
            "Diagrama Mermaid",
            "Diagrama de flujo, secuencia, Gantt…",
            "mermaid diagram diagrama flowchart flujo secuencia gantt grafico",
            Advanced,
            insert("mermaid"),
        ),
        command("bookmark", "Marcador", "Tarjeta con un enlace", "bookmark marcador enlace link url web", Media, insert("bookmark")),
        command("file", "Archivo", "Adjunta un archivo (PDF, documento...)", "file archivo adjunto attachment pdf documento", Media, insert("file")),
        command("audio", "Audio", "Adjunta un archivo de audio", "audio sonido musica mp3 wav", Media, insert("audio")),
        command("video", "Vídeo", "Adjunta un archivo de vídeo", "video vídeo pelicula mp4", Media, insert("video")),
        command("embed", "Incrustado", "Tarjeta de una página o vídeo web", "embed incrustar youtube web iframe", Media, insert("embed")),
        command(
            "page-embed",
            "Página incrustada",
            "Otra página, aquí dentro, en vivo",
            "page embed incrustada incrustar transclusion obsidian pagina dentro",
            Advanced,
            insert("pageEmbed"),
        ),
        command(
            "drive",
            "Archivos de Drive",
            "Carpetas visuales con archivos adjuntos",
            "drive archivos files carpetas folders adjuntos almacenamiento",
            Advanced,
            insert("drive"),
        ),
        command("columns", "Columnas", "Bloques en 2 o 3 columnas", "columns columnas column_list layout lado", Advanced, insert("column_list")),
        command(
            "template-button",
            "Botón de plantilla",
            "Un botón que inserta bloques",
            "template button plantilla boton insertar repetir",
            Advanced,
            insert("template_button"),
        ),
        command("insert-date", "Fecha de hoy", "Inserta la fecha actual", "date fecha hoy today", Inline, CommandTarget::Inline),
        command(
            "inline-equation",
            "Ecuación en línea",
            "Fórmula LaTeX dentro del texto",
            "inline equation ecuacion linea formula latex math matematicas tex katex",
            Inline,
            CommandTarget::Inline,
        ),
        command("duplicate-previous", "Duplicar bloque anterior", "Copia el bloque de arriba", "duplicate duplicar copiar", Inline, CommandTarget::Action),
        // Quill inside the editor: the host offers them only while Quill is on.
        command("quill", "Quill", "Pide que escriba aquí", "quill ia ai asistente escribir redactar", Advanced, CommandTarget::Action),
        command(
            "quill-translate-page",
            "Quill: traducir la página",
            "Cada bloque con su traducción debajo",
            "quill traducir translate idioma ia ai pagina",
            Advanced,
            CommandTarget::Action,
        ),
    ]
}

fn importers() -> Vec<ImporterDesc> {
    let imp = |id: &str, label: &str, description: &str, exts: &[&str], media: &[&str], folders: bool| ImporterDesc {
        id: id.into(),
        label: label.into(),
        description: description.into(),
        extensions: exts.iter().map(|e| e.to_string()).collect(),
        media_types: media.iter().map(|m| m.to_string()).collect(),
        folders,
    };
    vec![
        imp(
            ids::IMPORT_MARKDOWN,
            "Archivos Markdown",
            "Notas .md, .markdown o .txt, con sus imágenes y archivos enlazados, y lienzos .canvas de Obsidian.",
            &["md", "markdown", "txt", "canvas"],
            &["text/markdown", "text/plain"],
            false,
        ),
        imp(
            ids::IMPORT_FOLDER,
            "Una carpeta",
            "Una bóveda de Obsidian o una exportación de Folio: las carpetas se convierten en páginas y subpáginas.",
            &[],
            &[],
            true,
        ),
        imp(
            ids::IMPORT_NOTION,
            "Un ZIP de Notion",
            "La exportación «Markdown y CSV» de Notion; las bases de datos llegan como bases de datos de Folio, con una página por fila.",
            &["zip", "csv"],
            &["application/zip", "text/csv"],
            false,
        ),
        imp(
            ids::IMPORT_ONENOTE,
            "Una libreta de OneNote",
            "Un archivo .one (una sección), la carpeta de la libreta, su .onepkg o el ZIP que exporta OneNote para la web; la tinta llega como lienzo.",
            &["one", "onetoc2", "onepkg"],
            &["application/onenote", "application/msonenote"],
            false,
        ),
        imp(
            ids::IMPORT_BACKUP,
            "Una copia de Folio",
            "Un archivo .foliobackup se restaura como libreta nueva, con su cifrado.",
            &["foliobackup"],
            &["application/x-foliobackup"],
            false,
        ),
    ]
}

fn exporters() -> Vec<ExporterDesc> {
    let exp = |id: &str, label: &str, description: &str, ext: &str, media: &str| ExporterDesc {
        id: id.into(),
        label: label.into(),
        description: description.into(),
        extension: ext.into(),
        media_type: media.into(),
    };
    vec![
        exp(
            ids::EXPORT_MARKDOWN,
            "Markdown",
            "El formato de referencia: se puede volver a importar en Folio sin perder bloques. Los adjuntos van a la carpeta «adjuntos».",
            "md",
            "text/markdown",
        ),
        exp(ids::EXPORT_HTML, "HTML", "Una página web por página, con las imágenes dentro. Se abre en cualquier navegador.", "html", "text/html"),
        exp(ids::EXPORT_PDF, "PDF", "Un PDF por página, con texto seleccionable, enlaces e imágenes.", "pdf", "application/pdf"),
    ]
}

pub(super) fn contributions() -> Contributions {
    Contributions { block_types: block_types(), commands: commands(), importers: importers(), exporters: exporters(), ..Contributions::new() }
}
