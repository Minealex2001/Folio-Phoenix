//! Extension points: what block types, `/` commands, importers and exporters exist.
//!
//! Folio's own features register here exactly as a future extension would, so the interface asks
//! the registry instead of keeping its own closed lists. Nothing here loads code: this is the
//! contract and its bookkeeping (see `docs/EXTENSIONES.md`).
//!
//! Rules the registry enforces:
//!
//! - Every contribution has a stable, namespaced id (`folio.command.h1`,
//!   `com.ejemplo.github.issues`). An extension only registers ids inside its own namespace
//!   (`<extension id>.`); the `folio` namespace is Folio's own and no extension can take it.
//! - Block types an extension adds are stored under a namespaced type name
//!   (`com.ejemplo.github.issue`); Folio's own keep the names notebooks already use (no dot).
//! - A batch is registered whole or not at all: one duplicate or foreign id and nothing changes.
//! - Unregistering an extension removes only what it registered; Folio's own cannot be removed.
//! - A block whose type is not registered is kept untouched (`Block::extra` keeps every field)
//!   and shown with an honest placeholder: removing an extension never makes a notebook unreadable.

mod builtin;

use std::fmt;
use std::sync::OnceLock;

/// Version of this contract. An extension states the version it was written against; a
/// different major version is refused rather than half understood.
pub const API_VERSION: u32 = 1;

/// The namespace (and extension id) of Folio's own contributions.
pub const BUILTIN: &str = "folio";

/// Who registered a contribution.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Origin {
    Builtin,
    /// An extension, by its id (`com.ejemplo.github`).
    Extension(String),
}

impl Origin {
    pub fn namespace(&self) -> &str {
        match self {
            Origin::Builtin => BUILTIN,
            Origin::Extension(id) => id,
        }
    }
}

// ------------------------------------------------------------------ descriptors

/// What a block stores in its `text` field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Payload {
    /// Nothing (divider, board, table of contents...).
    None,
    /// Markdown-inline text (paragraphs, headings, list items).
    Inline,
    /// Plain source text (code, LaTeX, Mermaid).
    Text,
    /// A JSON document (table, database, canvas, columns...).
    Json,
    /// A file or picture: `text` is a caption or name, the reference is in the extra fields.
    Attachment,
    /// A web address in the extra fields (bookmark, embed).
    Link,
    /// Data Folio does not interpret; kept as it is.
    Opaque,
}

/// What a block type can do. Hosts decide by these, not by the type's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockCaps {
    /// Its text is edited in place with the text editor.
    pub editable_text: bool,
    /// A list item (bullet, number, checkbox): Enter continues the list.
    pub list: bool,
    pub payload: Payload,
    /// A `/` command may create it.
    pub creatable: bool,
    /// Drawing it needs data the host prepares (attachments, boards, page tree...).
    pub host_ui: bool,
    /// Can live inside columns and template buttons.
    pub in_columns: bool,
}

impl BlockCaps {
    /// An opaque block: not editable, no host data, not creatable. The default for anything new.
    pub const OPAQUE: BlockCaps =
        BlockCaps { editable_text: false, list: false, payload: Payload::Opaque, creatable: false, host_ui: false, in_columns: false };
}

/// How a block is shown when nothing can draw it (the extension that knows it is missing or
/// disabled, or the host has no renderer for it yet). The data is never touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fallback {
    /// A card naming the type and saying that its data is kept.
    Placeholder,
    /// The block's `text`, read-only, under the placeholder's name.
    PlainText,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BlockTypeDesc {
    /// Contribution id (`folio.block.kanban`).
    pub id: String,
    /// The `type` written in `blocks.jsonl` (`kanban`; `com.ejemplo.github.issue` for an extension).
    pub type_name: String,
    /// Older spellings of the same type that notebooks may contain (`heading1` for `h1`).
    pub aliases: Vec<String>,
    /// Name shown to the user (in the interface language).
    pub label: String,
    pub description: String,
    pub keywords: Vec<String>,
    pub caps: BlockCaps,
    pub fallback: Fallback,
}

/// Where a command sits in the `/` menu (informative: the menu keeps registration order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandCategory {
    Text,
    List,
    Media,
    Advanced,
    Inline,
}

/// What a command does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandTarget {
    /// Turn the current block into (or insert after it) a block of this registered type.
    InsertBlock { type_name: String },
    /// Insert text at the caret (today's date...).
    Inline,
    /// Something else the host carries out (duplicate the previous block...).
    Action,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandDesc {
    /// Stable id (`folio.command.h1`): what recents and settings store.
    pub id: String,
    pub label: String,
    pub hint: String,
    /// Extra words the menu's search matches (Spanish and English).
    pub keywords: Vec<String>,
    pub category: CommandCategory,
    pub target: CommandTarget,
}

impl CommandDesc {
    /// The block type this command creates, if it creates one.
    pub fn block_type(&self) -> Option<&str> {
        match &self.target {
            CommandTarget::InsertBlock { type_name } => Some(type_name),
            _ => None,
        }
    }
}

/// Something that can be imported into a notebook.
#[derive(Debug, Clone, PartialEq)]
pub struct ImporterDesc {
    pub id: String,
    pub label: String,
    pub description: String,
    /// File extensions it reads, lowercase, without the dot (`md`, `zip`).
    pub extensions: Vec<String>,
    pub media_types: Vec<String>,
    /// It reads a folder (an Obsidian vault, an earlier export) rather than files.
    pub folders: bool,
}

impl ImporterDesc {
    /// Does it read a file with this name (by extension, any case)?
    pub fn reads_file(&self, name: &str) -> bool {
        let Some((_, ext)) = name.rsplit_once('.') else { return false };
        self.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext))
    }
}

/// A format pages can be exported to.
#[derive(Debug, Clone, PartialEq)]
pub struct ExporterDesc {
    pub id: String,
    pub label: String,
    pub description: String,
    /// Extension of the file written per page, lowercase, without the dot.
    pub extension: String,
    pub media_type: String,
}

/// One batch of contributions, registered whole or not at all.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Contributions {
    /// The [`API_VERSION`] the batch was written against.
    pub api_version: u32,
    pub block_types: Vec<BlockTypeDesc>,
    pub commands: Vec<CommandDesc>,
    pub importers: Vec<ImporterDesc>,
    pub exporters: Vec<ExporterDesc>,
}

impl Contributions {
    pub fn new() -> Self {
        Self { api_version: API_VERSION, ..Default::default() }
    }

    fn ids(&self) -> impl Iterator<Item = &str> {
        self.block_types
            .iter()
            .map(|b| b.id.as_str())
            .chain(self.commands.iter().map(|c| c.id.as_str()))
            .chain(self.importers.iter().map(|i| i.id.as_str()))
            .chain(self.exporters.iter().map(|e| e.id.as_str()))
    }
}

// ------------------------------------------------------------------ errors

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    /// Not a valid id (lowercase letters, digits, `-` and `_`, in dot-separated parts).
    BadId(String),
    /// The extension id is Folio's own, or an extension with it is already registered.
    ExtensionTaken(String),
    /// An id outside the extension's namespace.
    ForeignNamespace { extension: String, id: String },
    DuplicateId(String),
    DuplicateTypeName(String),
    /// A command creates a block type that is not registered.
    UnknownBlockType { command: String, type_name: String },
    /// A command creates a block type that is not creatable.
    NotCreatable { command: String, type_name: String },
    /// Written against another version of this contract.
    ApiVersion { wanted: u32, have: u32 },
    /// Folio's own contributions cannot be removed.
    Builtin,
    NotRegistered(String),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegistryError::BadId(id) => write!(f, "invalid id «{id}»"),
            RegistryError::ExtensionTaken(id) => write!(f, "extension id «{id}» is taken"),
            RegistryError::ForeignNamespace { extension, id } => write!(f, "«{id}» is outside the namespace of «{extension}»"),
            RegistryError::DuplicateId(id) => write!(f, "id «{id}» is already registered"),
            RegistryError::DuplicateTypeName(t) => write!(f, "block type «{t}» is already registered"),
            RegistryError::UnknownBlockType { command, type_name } => write!(f, "command «{command}» creates unknown block type «{type_name}»"),
            RegistryError::NotCreatable { command, type_name } => write!(f, "command «{command}» creates block type «{type_name}», which is not creatable"),
            RegistryError::ApiVersion { wanted, have } => write!(f, "written for extension API {wanted}, this Folio has {have}"),
            RegistryError::Builtin => write!(f, "Folio's own contributions cannot be unregistered"),
            RegistryError::NotRegistered(id) => write!(f, "extension «{id}» is not registered"),
        }
    }
}

impl std::error::Error for RegistryError {}

// ------------------------------------------------------------------ registry

#[derive(Debug, Clone)]
struct Owned<T> {
    origin: Origin,
    item: T,
}

/// Every contribution, in registration order (Folio's own first).
#[derive(Debug, Clone, Default)]
pub struct Registry {
    extensions: Vec<String>,
    block_types: Vec<Owned<BlockTypeDesc>>,
    commands: Vec<Owned<CommandDesc>>,
    importers: Vec<Owned<ImporterDesc>>,
    exporters: Vec<Owned<ExporterDesc>>,
}

/// Is `id` well formed: dot-separated parts of lowercase ASCII letters, digits, `-` and `_`,
/// each starting with a letter or digit?
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.split('.').all(|part| {
            part.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        })
}

/// Is `id` inside `namespace` (`namespace.` followed by at least one more part)?
fn in_namespace(id: &str, namespace: &str) -> bool {
    id.strip_prefix(namespace).and_then(|r| r.strip_prefix('.')).is_some_and(|r| !r.is_empty())
}

impl Registry {
    /// No contributions at all (tests; the app uses [`builtin`]).
    pub fn empty() -> Self {
        Self::default()
    }

    /// Folio's own contributions, registered through the same checks an extension goes through.
    pub fn with_builtins() -> Self {
        Self::with_builtins_in(folio_i18n::lang())
    }

    /// [`Registry::with_builtins`] with the names and descriptions written in `lang`.
    pub fn with_builtins_in(lang: folio_i18n::Lang) -> Self {
        let mut r = Self::empty();
        r.add(Origin::Builtin, builtin::contributions(lang)).expect("Folio's own contributions are consistent");
        r
    }

    /// Register an extension's contributions: all of them, or none if any is refused.
    pub fn register(&mut self, extension: &str, c: Contributions) -> Result<(), RegistryError> {
        if !valid_id(extension) {
            return Err(RegistryError::BadId(extension.to_string()));
        }
        // At least two parts (`com.ejemplo`), never Folio's namespace.
        if !extension.contains('.') || extension == BUILTIN || in_namespace(extension, BUILTIN) || self.extensions.iter().any(|e| e == extension) {
            return Err(RegistryError::ExtensionTaken(extension.to_string()));
        }
        self.add(Origin::Extension(extension.to_string()), c)
    }

    /// Remove everything an extension registered. Returns how many contributions went.
    pub fn unregister(&mut self, extension: &str) -> Result<usize, RegistryError> {
        if extension == BUILTIN {
            return Err(RegistryError::Builtin);
        }
        let Some(at) = self.extensions.iter().position(|e| e == extension) else {
            return Err(RegistryError::NotRegistered(extension.to_string()));
        };
        self.extensions.remove(at);
        let origin = Origin::Extension(extension.to_string());
        let before = self.len();
        self.block_types.retain(|o| o.origin != origin);
        self.commands.retain(|o| o.origin != origin);
        self.importers.retain(|o| o.origin != origin);
        self.exporters.retain(|o| o.origin != origin);
        Ok(before - self.len())
    }

    fn len(&self) -> usize {
        self.block_types.len() + self.commands.len() + self.importers.len() + self.exporters.len()
    }

    /// Validate the whole batch against itself and what is registered, then add it.
    fn add(&mut self, origin: Origin, c: Contributions) -> Result<(), RegistryError> {
        if c.api_version != API_VERSION {
            return Err(RegistryError::ApiVersion { wanted: c.api_version, have: API_VERSION });
        }
        let ns = origin.namespace().to_string();
        let mut ids: std::collections::HashSet<&str> = self.all_ids().collect();
        for id in c.ids() {
            if !valid_id(id) {
                return Err(RegistryError::BadId(id.to_string()));
            }
            if !in_namespace(id, &ns) {
                return Err(RegistryError::ForeignNamespace { extension: ns.clone(), id: id.to_string() });
            }
            if !ids.insert(id) {
                return Err(RegistryError::DuplicateId(id.to_string()));
            }
        }
        let mut names: std::collections::HashSet<String> = self.block_types.iter().flat_map(|o| o.item.names()).map(str::to_string).collect();
        for b in &c.block_types {
            for n in b.names() {
                let ok = match origin {
                    // Folio's own keep the plain names notebooks already contain.
                    Origin::Builtin => !n.is_empty() && !n.contains('.'),
                    Origin::Extension(_) => valid_id(n) && in_namespace(n, &ns),
                };
                if !ok {
                    return Err(RegistryError::ForeignNamespace { extension: ns.clone(), id: n.to_string() });
                }
                if !names.insert(n.to_string()) {
                    return Err(RegistryError::DuplicateTypeName(n.to_string()));
                }
            }
        }
        for cmd in &c.commands {
            let Some(t) = cmd.block_type() else { continue };
            let found = c.block_types.iter().find(|b| b.type_name == t).or_else(|| self.block_type(t));
            match found {
                None => return Err(RegistryError::UnknownBlockType { command: cmd.id.clone(), type_name: t.to_string() }),
                Some(b) if !b.caps.creatable => return Err(RegistryError::NotCreatable { command: cmd.id.clone(), type_name: t.to_string() }),
                Some(_) => {}
            }
        }
        // Everything checked: nothing below can fail.
        if let Origin::Extension(id) = &origin {
            self.extensions.push(id.clone());
        }
        let o = &origin;
        self.block_types.extend(c.block_types.into_iter().map(|item| Owned { origin: o.clone(), item }));
        self.commands.extend(c.commands.into_iter().map(|item| Owned { origin: o.clone(), item }));
        self.importers.extend(c.importers.into_iter().map(|item| Owned { origin: o.clone(), item }));
        self.exporters.extend(c.exporters.into_iter().map(|item| Owned { origin: o.clone(), item }));
        Ok(())
    }

    fn all_ids(&self) -> impl Iterator<Item = &str> {
        self.block_types
            .iter()
            .map(|o| o.item.id.as_str())
            .chain(self.commands.iter().map(|o| o.item.id.as_str()))
            .chain(self.importers.iter().map(|o| o.item.id.as_str()))
            .chain(self.exporters.iter().map(|o| o.item.id.as_str()))
    }

    /// Registered extensions (not Folio itself), in registration order.
    pub fn extensions(&self) -> &[String] {
        &self.extensions
    }

    /// Who registered the contribution with this id.
    pub fn origin_of(&self, id: &str) -> Option<&Origin> {
        self.block_types
            .iter()
            .find(|o| o.item.id == id)
            .map(|o| &o.origin)
            .or_else(|| self.commands.iter().find(|o| o.item.id == id).map(|o| &o.origin))
            .or_else(|| self.importers.iter().find(|o| o.item.id == id).map(|o| &o.origin))
            .or_else(|| self.exporters.iter().find(|o| o.item.id == id).map(|o| &o.origin))
    }

    pub fn block_types(&self) -> impl Iterator<Item = &BlockTypeDesc> {
        self.block_types.iter().map(|o| &o.item)
    }

    /// The type stored as `type_name` (or one of its older spellings).
    pub fn block_type(&self, type_name: &str) -> Option<&BlockTypeDesc> {
        self.block_types().find(|b| b.names().any(|n| n == type_name))
    }

    /// Name to show for a stored type: its label, or the stored name itself when nothing
    /// registered knows it.
    pub fn block_label<'a>(&'a self, type_name: &'a str) -> &'a str {
        self.block_type(type_name).map_or(type_name, |b| b.label.as_str())
    }

    /// `/` menu entries, in registration order.
    pub fn commands(&self) -> impl Iterator<Item = &CommandDesc> {
        self.commands.iter().map(|o| &o.item)
    }

    pub fn command(&self, id: &str) -> Option<&CommandDesc> {
        self.commands().find(|c| c.id == id)
    }

    pub fn importers(&self) -> impl Iterator<Item = &ImporterDesc> {
        self.importers.iter().map(|o| &o.item)
    }

    pub fn importer(&self, id: &str) -> Option<&ImporterDesc> {
        self.importers().find(|i| i.id == id)
    }

    /// The first importer that reads a file with this name.
    pub fn importer_for_file(&self, name: &str) -> Option<&ImporterDesc> {
        self.importers().find(|i| i.reads_file(name))
    }

    pub fn exporters(&self) -> impl Iterator<Item = &ExporterDesc> {
        self.exporters.iter().map(|o| &o.item)
    }

    pub fn exporter(&self, id: &str) -> Option<&ExporterDesc> {
        self.exporters().find(|e| e.id == id)
    }
}

impl BlockTypeDesc {
    /// The stored name and its older spellings.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.type_name.as_str()).chain(self.aliases.iter().map(String::as_str))
    }
}

/// Folio's own contributions, built once per interface language (the names and descriptions are written
/// in the language in force when it is asked: it follows a language change). (When extensions can be
/// installed, the app will keep its own [`Registry`] that starts from [`Registry::with_builtins`].)
pub fn builtin() -> &'static Registry {
    static REGS: [OnceLock<Registry>; folio_i18n::Lang::ALL.len()] = [const { OnceLock::new() }; folio_i18n::Lang::ALL.len()];
    let lang = folio_i18n::lang();
    REGS[lang as usize].get_or_init(|| Registry::with_builtins_in(lang))
}

/// Ids of Folio's own contributions the app refers to by name.
pub mod ids {
    pub const EXPORT_MARKDOWN: &str = "folio.export.markdown";
    pub const EXPORT_HTML: &str = "folio.export.html";
    pub const EXPORT_PDF: &str = "folio.export.pdf";
    pub const EXPORT_TEXT: &str = "folio.export.text";
    pub const IMPORT_MARKDOWN: &str = "folio.import.markdown";
    pub const IMPORT_FOLDER: &str = "folio.import.folder";
    pub const IMPORT_NOTION: &str = "folio.import.notion";
    pub const IMPORT_ONENOTE: &str = "folio.import.onenote";
    pub const IMPORT_EVERNOTE: &str = "folio.import.evernote";
    pub const IMPORT_WORD: &str = "folio.import.word";
    pub const IMPORT_KEEP: &str = "folio.import.keep";
    pub const IMPORT_TRELLO: &str = "folio.import.trello";
    pub const IMPORT_BACKUP: &str = "folio.import.backup";
}

#[cfg(test)]
mod tests;
