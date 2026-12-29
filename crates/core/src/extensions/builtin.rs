//! Folio's own block types, `/` commands, importers and exporters. Registered through
//! [`super::Registry::with_builtins`], with the same checks as an extension's.
//!
//! The order of the commands is the `/` menu's (the old app's catalogue: basic text, lists,
//! media, commands). Labels and words follow `FEATURES.md` section 6.

use folio_i18n::Lang;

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

/// A message of this module in `lang`.
fn msg(lang: Lang, id: &str) -> String {
    folio_i18n::tr_in(lang, id, None)
}

/// The words the `/` menu's search matches: the fixed ones (Spanish and English, kept as written) plus the
/// name in every language Folio ships, so «heading» finds «Título 1» and «título» finds «Heading 1».
fn search_words(fixed: &str, label_id: &str) -> Vec<String> {
    let mut v = words(fixed);
    for lang in Lang::ALL {
        for w in msg(lang, label_id).to_lowercase().split_whitespace() {
            let w = w.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
            if !w.is_empty() && !v.contains(&w) {
                v.push(w);
            }
        }
    }
    v
}

fn block(lang: Lang, name: &str, aliases: &[&str], keywords: &str, caps: BlockCaps) -> BlockTypeDesc {
    let k = kebab(name);
    BlockTypeDesc {
        id: format!("folio.block.{k}"),
        type_name: name.into(),
        aliases: aliases.iter().map(|a| a.to_string()).collect(),
        label: msg(lang, &format!("shell-ext-block-{k}-label")),
        description: msg(lang, &format!("shell-ext-block-{k}-desc")),
        keywords: search_words(keywords, &format!("shell-ext-block-{k}-label")),
        caps,
        fallback: Fallback::Placeholder,
    }
}

fn block_types(lang: Lang) -> Vec<BlockTypeDesc> {
    use Payload::*;
    vec![
        block(lang, "paragraph", &["text"], "paragraph text parrafo", caps("tck", Inline)),
        block(lang, "h1", &["heading1"], "h1 heading titulo", caps("tck", Inline)),
        block(lang, "h2", &["heading2"], "h2 heading titulo", caps("tck", Inline)),
        block(lang, "h3", &["heading3"], "h3 heading titulo", caps("tck", Inline)),
        block(lang, "quote", &[], "quote cita", caps("tck", Inline)),
        block(lang, "divider", &[], "divider separador", caps("ck", None)),
        block(lang, "callout", &[], "callout aviso", caps("tck", Inline)),
        block(lang, "bullet", &["bulleted"], "bullet lista", caps("tlck", Inline)),
        block(lang, "numbered", &[], "numbered lista", caps("tlck", Inline)),
        block(lang, "todo", &["checkbox"], "todo checkbox", caps("tlck", Inline)),
        block(lang, "toggle", &[], "toggle desplegable", caps("tc", Inline)),
        block(lang, "image", &[], "image imagen", caps("c", Attachment)),
        block(lang, "code", &[], "code codigo", caps("tck", Text)),
        block(lang, "table", &[], "table tabla", caps("c", Json)),
        block(lang, "task", &[], "task tarea", caps("tc", Inline)),
        block(lang, "kanban", &[], "kanban tablero", caps("cu", None)),
        block(lang, "database", &[], "database base de datos", caps("cu", Json)),
        block(lang, "canvas", &[], "canvas lienzo", caps("cu", Json)),
        block(lang, "equation", &[], "equation ecuacion latex", caps("tck", Text)),
        block(lang, "mermaid", &[], "mermaid diagrama", caps("tc", Text)),
        block(lang, "bookmark", &[], "bookmark marcador", caps("cu", Link)),
        block(lang, "file", &[], "file archivo", caps("cu", Attachment)),
        block(lang, "audio", &[], "audio", caps("cu", Attachment)),
        block(lang, "video", &[], "video", caps("cu", Attachment)),
        block(lang, "embed", &[], "embed incrustado", caps("c", Link)),
        block(lang, "pageEmbed", &[], "page embed incrustada transclusion", caps("cu", Json)),
        block(lang, "drive", &[], "drive archivos", caps("cu", Json)),
        block(lang, "column_list", &[], "columns columnas", caps("cu", Json)),
        block(lang, "template_button", &[], "template plantilla", caps("cu", Json)),
        block(lang, "meeting_note", &[], "meeting reunion", caps("", Json)),
        block(lang, "child_page", &[], "page subpagina", caps("c", Opaque)),
        block(lang, "toc", &[], "toc indice", caps("cu", None)),
        block(lang, "breadcrumb", &[], "breadcrumb ruta", caps("cu", None)),
        block(lang, "spotify", &[], "spotify", caps("", Link)),
        block(lang, "systemMedia", &[], "media musica", caps("", Opaque)),
    ]
}

fn command(lang: Lang, name: &str, keywords: &str, category: CommandCategory, target: CommandTarget) -> CommandDesc {
    CommandDesc {
        id: format!("folio.command.{name}"),
        label: msg(lang, &format!("shell-ext-cmd-{name}-label")),
        hint: msg(lang, &format!("shell-ext-cmd-{name}-hint")),
        keywords: search_words(keywords, &format!("shell-ext-cmd-{name}-label")),
        category,
        target,
    }
}

fn insert(type_name: &str) -> CommandTarget {
    CommandTarget::InsertBlock { type_name: type_name.into() }
}

fn commands(lang: Lang) -> Vec<CommandDesc> {
    use CommandCategory::*;
    vec![
        command(lang, "paragraph", "paragraph text parrafo", Text, insert("paragraph")),
        command(lang, "h1", "h1 heading titulo encabezado", Text, insert("h1")),
        command(lang, "h2", "h2 heading titulo encabezado", Text, insert("h2")),
        command(lang, "h3", "h3 heading titulo encabezado", Text, insert("h3")),
        command(lang, "quote", "quote blockquote", Text, insert("quote")),
        command(lang, "divider", "divider rule linea hr", Text, insert("divider")),
        command(lang, "callout", "callout nota aviso", Text, insert("callout")),
        command(lang, "bullet", "bullet list lista vinetas", List, insert("bullet")),
        command(lang, "numbered", "numbered list ordered numerada", List, insert("numbered")),
        command(lang, "todo", "todo checkbox casilla checklist lista", List, insert("todo")),
        command(lang, "toggle", "toggle collapse plegable", List, insert("toggle")),
        command(lang, "image", "image picture foto imagen", Media, insert("image")),
        command(lang, "code", "code codigo snippet", Advanced, insert("code")),
        command(lang, "table", "table tabla grid", Advanced, insert("table")),
        command(lang, "task", "task tarea fecha date priority prioridad estado due vence", Advanced, insert("task")),
        command(lang, "board", "kanban board tablero columnas tareas trello", Advanced, insert("kanban")),
        command(lang, "database", "database base de datos tabla notion propiedades", Advanced, insert("database")),
        command(lang, "chart", "chart grafico pastel anillo tarta barras columnas linea donut pie graph estadistica", Advanced, insert("database")),
        command(lang, "canvas", "canvas lienzo pizarra whiteboard dibujo diagrama mapa", Advanced, insert("canvas")),
        command(lang, "equation", "equation ecuacion formula latex math matematicas tex katex", Advanced, insert("equation")),
        command(lang, "mermaid", "mermaid diagram diagrama flowchart flujo secuencia gantt grafico", Advanced, insert("mermaid")),
        command(lang, "bookmark", "bookmark marcador enlace link url web", Media, insert("bookmark")),
        command(lang, "file", "file archivo adjunto attachment pdf documento", Media, insert("file")),
        command(lang, "audio", "audio sonido musica mp3 wav", Media, insert("audio")),
        command(lang, "video", "video vídeo pelicula mp4", Media, insert("video")),
        command(lang, "embed", "embed incrustar youtube web iframe", Media, insert("embed")),
        command(lang, "page-embed", "page embed incrustada incrustar transclusion obsidian pagina dentro", Advanced, insert("pageEmbed")),
        command(lang, "drive", "drive archivos files carpetas folders adjuntos almacenamiento", Advanced, insert("drive")),
        command(lang, "columns", "columns columnas column_list layout lado", Advanced, insert("column_list")),
        command(lang, "template-button", "template button plantilla boton insertar repetir", Advanced, insert("template_button")),
        command(lang, "child-page", "page subpagina subpage pagina nueva hija", Advanced, insert("child_page")),
        command(lang, "synced", "synced sync sincronizado sincronizar bloque block mismo varias paginas copia", Advanced, CommandTarget::Action),
        command(lang, "toc", "toc indice contents contenidos tabla titulos", Advanced, insert("toc")),
        command(lang, "breadcrumb", "breadcrumb migas ruta navegacion path", Advanced, insert("breadcrumb")),
        command(lang, "mention-page", "mention mencionar pagina page enlace link", Inline, CommandTarget::Action),
        command(lang, "insert-date", "date fecha hoy today", Inline, CommandTarget::Inline),
        command(lang, "inline-equation", "inline equation ecuacion linea formula latex math matematicas tex katex", Inline, CommandTarget::Inline),
        command(lang, "duplicate-previous", "duplicate duplicar copiar", Inline, CommandTarget::Action),
        command(lang, "convert", "convert turn convertir cambiar tipo", Inline, CommandTarget::Action),
        // Quill inside the editor: the host offers them only while Quill is on.
        command(lang, "quill", "quill ia ai asistente escribir redactar", Advanced, CommandTarget::Action),
        command(lang, "quill-image", "quill imagen image crear create dibujar draw picture foto ia ai", Media, CommandTarget::Action),
        command(lang, "quill-translate-page", "quill traducir translate idioma ia ai pagina", Advanced, CommandTarget::Action),
    ]
}

fn importers(lang: Lang) -> Vec<ImporterDesc> {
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
            &msg(lang, "shell-ext-import-markdown-label"),
            &msg(lang, "shell-ext-import-markdown-desc"),
            &["md", "markdown", "txt", "html", "htm", "canvas"],
            &["text/markdown", "text/plain", "text/html"],
            false,
        ),
        imp(
            ids::IMPORT_FOLDER,
            &msg(lang, "shell-ext-import-folder-label"),
            &msg(lang, "shell-ext-import-folder-desc"),
            &[],
            &[],
            true,
        ),
        imp(
            ids::IMPORT_NOTION,
            &msg(lang, "shell-ext-import-notion-label"),
            &msg(lang, "shell-ext-import-notion-desc"),
            &["zip", "csv"],
            &["application/zip", "text/csv"],
            false,
        ),
        imp(
            ids::IMPORT_ONENOTE,
            &msg(lang, "shell-ext-import-onenote-label"),
            &msg(lang, "shell-ext-import-onenote-desc"),
            &["one", "onetoc2", "onepkg"],
            &["application/onenote", "application/msonenote"],
            false,
        ),
        imp(
            ids::IMPORT_EVERNOTE,
            &msg(lang, "shell-ext-import-evernote-label"),
            &msg(lang, "shell-ext-import-evernote-desc"),
            &["enex"],
            &["application/enex+xml"],
            false,
        ),
        imp(
            ids::IMPORT_WORD,
            &msg(lang, "shell-ext-import-word-label"),
            &msg(lang, "shell-ext-import-word-desc"),
            &["docx", "docm", "dotx"],
            &["application/vnd.openxmlformats-officedocument.wordprocessingml.document"],
            false,
        ),
        imp(
            ids::IMPORT_KEEP,
            &msg(lang, "shell-ext-import-keep-label"),
            &msg(lang, "shell-ext-import-keep-desc"),
            &["zip", "json"],
            &["application/zip", "application/json"],
            false,
        ),
        imp(
            ids::IMPORT_TRELLO,
            &msg(lang, "shell-ext-import-trello-label"),
            &msg(lang, "shell-ext-import-trello-desc"),
            &["json", "zip"],
            &["application/json", "application/zip"],
            false,
        ),
        imp(
            ids::IMPORT_BACKUP,
            &msg(lang, "shell-ext-import-backup-label"),
            &msg(lang, "shell-ext-import-backup-desc"),
            &["foliobackup"],
            &["application/x-foliobackup"],
            false,
        ),
    ]
}

fn exporters(lang: Lang) -> Vec<ExporterDesc> {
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
            &msg(lang, "shell-ext-export-markdown-label"),
            &msg(lang, "shell-ext-export-markdown-desc"),
            "md",
            "text/markdown",
        ),
        exp(ids::EXPORT_HTML, &msg(lang, "shell-ext-export-html-label"), &msg(lang, "shell-ext-export-html-desc"), "html", "text/html"),
        exp(ids::EXPORT_PDF, &msg(lang, "shell-ext-export-pdf-label"), &msg(lang, "shell-ext-export-pdf-desc"), "pdf", "application/pdf"),
        exp(ids::EXPORT_TEXT, &msg(lang, "shell-ext-export-text-label"), &msg(lang, "shell-ext-export-text-desc"), "txt", "text/plain"),
    ]
}

pub(super) fn contributions(lang: Lang) -> Contributions {
    Contributions {
        block_types: block_types(lang),
        commands: commands(lang),
        importers: importers(lang),
        exporters: exporters(lang),
        ..Contributions::new()
    }
}
