//! The `drive` block's data: what it stores in `block.text` and the operations on it. Pure
//! logic, no GPUI.
//!
//! The format is the old app's (`FolioFileDriveData`): a JSON object
//! `{"v":1,"viewType":"grid"|"list","folders":[{id,name,parentId?,colorValue?}],
//! "entries":[{id,name,url,fileType,folderId?,sizeBytes?,addedAtMs?,sourcePageId?,sourceBlockId?}]}`.
//! Folders are visual only (no child pages). An entry's `url` is the attachment path
//! (`attachments/<hash>.<ext>`), or an address.
//!
//! Anything this code does not know is kept: unknown keys of the root, of every folder and of
//! every entry, and the folders / entries the old app would have dropped on reading (no id or
//! no url) are written back as they were.

use folio_i18n::tr;
use serde_json::{Map, Number, Value};

/// The name in an address: what comes after its last slash.
pub fn name_of(addr: &str) -> String {
    let a = addr.split(['?', '#']).next().unwrap_or("");
    a.rsplit(['/', '\\']).next().unwrap_or("").to_string()
}

/// How the folder content is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewType {
    Grid,
    List,
}

impl ViewType {
    fn name(self) -> &'static str {
        match self {
            ViewType::Grid => "grid",
            ViewType::List => "list",
        }
    }
}

/// Type of an entry, by extension (`fileType` of the old app).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileType {
    File,
    Image,
    Video,
    Audio,
}

impl FileType {
    pub fn name(self) -> &'static str {
        match self {
            FileType::File => "file",
            FileType::Image => "image",
            FileType::Video => "video",
            FileType::Audio => "audio",
        }
    }

    fn from_name(n: Option<&str>) -> Self {
        match n {
            Some("image") => FileType::Image,
            Some("video") => FileType::Video,
            Some("audio") => FileType::Audio,
            _ => FileType::File,
        }
    }

    /// Spanish label of the type.
    pub fn label(self) -> &'static str {
        match self {
            FileType::File => folio_i18n::tr_static!("views-drive-type-file"),
            FileType::Image => folio_i18n::tr_static!("views-drive-type-image"),
            FileType::Video => folio_i18n::tr_static!("views-drive-type-video"),
            FileType::Audio => folio_i18n::tr_static!("views-drive-type-audio"),
        }
    }
}

/// `folioDriveFileTypeFromExtension` of the old app.
pub fn file_type_for(name: &str) -> FileType {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "heic" | "svg" => FileType::Image,
        "mp4" | "mov" | "avi" | "mkv" | "webm" | "m4v" | "flv" => FileType::Video,
        "mp3" | "wav" | "ogg" | "m4a" | "aac" | "flac" | "opus" => FileType::Audio,
        _ => FileType::File,
    }
}

/// Can GPUI draw a thumbnail of a file with this name?
pub fn has_thumbnail(name: &str) -> bool {
    {
        let n = name.to_ascii_lowercase();
        [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"].iter().any(|e| n.ends_with(e))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
    /// ARGB of the folder icon (`colorValue`).
    pub color: Option<i64>,
    extra: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub url: String,
    pub file_type: FileType,
    pub folder: Option<String>,
    pub size: Option<u64>,
    pub added_ms: Option<i64>,
    pub source_page: Option<String>,
    pub source_block: Option<String>,
    extra: Map<String, Value>,
}

impl Entry {
    pub fn new(name: &str, url: &str, folder: Option<String>, size: Option<u64>, added_ms: i64) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.to_string(),
            url: url.to_string(),
            file_type: file_type_for(name),
            folder,
            size,
            added_ms: Some(added_ms),
            source_page: None,
            source_block: None,
            extra: Map::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DriveData {
    pub v: i64,
    pub view: ViewType,
    pub folders: Vec<Folder>,
    pub entries: Vec<Entry>,
    extra: Map<String, Value>,
    stray_folders: Vec<Value>,
    stray_entries: Vec<Value>,
}

impl Default for DriveData {
    fn default() -> Self {
        Self { v: 1, view: ViewType::Grid, folders: Vec::new(), entries: Vec::new(), extra: Map::new(), stray_folders: Vec::new(), stray_entries: Vec::new() }
    }
}

/// A string field that is present with the right type (removed from `m`); a field of another
/// type stays in `m`, so it is written back untouched.
fn take_str(m: &mut Map<String, Value>, k: &str) -> Option<String> {
    if m.get(k).is_some_and(Value::is_string) {
        return m.remove(k).and_then(|v| v.as_str().map(str::to_string));
    }
    None
}

fn take_int(m: &mut Map<String, Value>, k: &str) -> Option<i64> {
    let v = m.get(k)?;
    let n = v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))?;
    m.remove(k);
    Some(n)
}

impl Folder {
    fn parse(v: &Value) -> Option<Folder> {
        let mut m = v.as_object()?.clone();
        let id = take_str(&mut m, "id").map(|s| s.trim().to_string()).filter(|s| !s.is_empty())?;
        let name = take_str(&mut m, "name").map(|s| s.trim().to_string()).unwrap_or_default();
        let parent = take_str(&mut m, "parentId");
        let color = take_int(&mut m, "colorValue");
        Some(Folder { id, name, parent, color, extra: m })
    }

    fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), self.id.clone().into());
        m.insert("name".into(), self.name.clone().into());
        if let Some(p) = &self.parent {
            m.insert("parentId".into(), p.clone().into());
        }
        if let Some(c) = self.color {
            m.insert("colorValue".into(), c.into());
        }
        merge_extra(&mut m, &self.extra);
        Value::Object(m)
    }
}

impl Entry {
    fn parse(v: &Value) -> Option<Entry> {
        let mut m = v.as_object()?.clone();
        let id = take_str(&mut m, "id").map(|s| s.trim().to_string()).filter(|s| !s.is_empty())?;
        let url = take_str(&mut m, "url").map(|s| s.trim().to_string()).filter(|s| !s.is_empty())?;
        let name = take_str(&mut m, "name").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| name_of(&url));
        let file_type = FileType::from_name(take_str(&mut m, "fileType").as_deref());
        let folder = take_str(&mut m, "folderId");
        let size = take_int(&mut m, "sizeBytes").map(|n| n.max(0) as u64);
        let added_ms = take_int(&mut m, "addedAtMs");
        let source_page = take_str(&mut m, "sourcePageId");
        let source_block = take_str(&mut m, "sourceBlockId");
        Some(Entry { id, name, url, file_type, folder, size, added_ms, source_page, source_block, extra: m })
    }

    fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), self.id.clone().into());
        m.insert("name".into(), self.name.clone().into());
        m.insert("url".into(), self.url.clone().into());
        m.insert("fileType".into(), self.file_type.name().into());
        if let Some(f) = &self.folder {
            m.insert("folderId".into(), f.clone().into());
        }
        if let Some(s) = self.size {
            m.insert("sizeBytes".into(), Value::Number(Number::from(s)));
        }
        if let Some(a) = self.added_ms {
            m.insert("addedAtMs".into(), a.into());
        }
        if let Some(p) = &self.source_page {
            m.insert("sourcePageId".into(), p.clone().into());
        }
        if let Some(b) = &self.source_block {
            m.insert("sourceBlockId".into(), b.clone().into());
        }
        merge_extra(&mut m, &self.extra);
        Value::Object(m)
    }
}

fn merge_extra(m: &mut Map<String, Value>, extra: &Map<String, Value>) {
    for (k, v) in extra {
        m.entry(k.clone()).or_insert_with(|| v.clone());
    }
}

/// Folders and entries in one folder, ready to show.
pub struct Listing<'a> {
    pub folders: Vec<&'a Folder>,
    pub entries: Vec<&'a Entry>,
}

impl DriveData {
    /// Read the block text: empty means a new drive, `None` means text that is not a drive.
    pub fn parse(text: &str) -> Option<DriveData> {
        if text.trim().is_empty() {
            return Some(DriveData::default());
        }
        let Value::Object(mut m) = serde_json::from_str::<Value>(text).ok()? else { return None };
        let v = take_int(&mut m, "v").unwrap_or(1);
        let view = match take_str(&mut m, "viewType").map(|s| s.trim().to_lowercase()).as_deref() {
            Some("list") => ViewType::List,
            _ => ViewType::Grid,
        };
        let (mut folders, mut stray_folders) = (Vec::new(), Vec::new());
        if let Some(Value::Array(a)) = m.remove("folders") {
            for f in a {
                match Folder::parse(&f) {
                    Some(f) => folders.push(f),
                    None => stray_folders.push(f),
                }
            }
        }
        let (mut entries, mut stray_entries) = (Vec::new(), Vec::new());
        if let Some(Value::Array(a)) = m.remove("entries") {
            for e in a {
                match Entry::parse(&e) {
                    Some(e) => entries.push(e),
                    None => stray_entries.push(e),
                }
            }
        }
        Some(DriveData { v, view, folders, entries, extra: m, stray_folders, stray_entries })
    }

    /// The JSON the block stores.
    pub fn encode(&self) -> String {
        let mut m = Map::new();
        m.insert("v".into(), self.v.into());
        m.insert("viewType".into(), self.view.name().into());
        let mut folders: Vec<Value> = self.folders.iter().map(Folder::to_value).collect();
        folders.extend(self.stray_folders.iter().cloned());
        m.insert("folders".into(), Value::Array(folders));
        let mut entries: Vec<Value> = self.entries.iter().map(Entry::to_value).collect();
        entries.extend(self.stray_entries.iter().cloned());
        m.insert("entries".into(), Value::Array(entries));
        merge_extra(&mut m, &self.extra);
        serde_json::to_string(&Value::Object(m)).unwrap_or_default()
    }

    pub fn folder(&self, id: &str) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }

    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// `id` when it names a folder that exists, else the root (a folder that was lost).
    pub fn valid_folder(&self, id: Option<&str>) -> Option<&str> {
        id.and_then(|i| self.folder(i)).map(|f| f.id.as_str())
    }

    fn parent_of(&self, f: &Folder) -> Option<&str> {
        self.valid_folder(f.parent.as_deref()).filter(|p| *p != f.id)
    }

    /// The folder an entry is shown in (root when its folder is gone).
    pub fn entry_folder(&self, e: &Entry) -> Option<&str> {
        self.valid_folder(e.folder.as_deref())
    }

    /// What `parent` (`None` = root) holds: folders by name, then files by name.
    pub fn list(&self, parent: Option<&str>) -> Listing<'_> {
        let mut folders: Vec<&Folder> = self.folders.iter().filter(|f| self.parent_of(f) == parent).collect();
        folders.sort_by_key(|f| f.name.to_lowercase());
        let mut entries: Vec<&Entry> = self.entries.iter().filter(|e| self.entry_folder(e) == parent).collect();
        entries.sort_by_key(|e| e.name.to_lowercase());
        Listing { folders, entries }
    }

    /// Folders from the root down to `id` (inclusive). Cycles in damaged data end the walk.
    pub fn path(&self, id: Option<&str>) -> Vec<&Folder> {
        let mut out = Vec::new();
        let mut cur = id.and_then(|i| self.folder(i));
        while let Some(f) = cur {
            if out.iter().any(|g: &&Folder| g.id == f.id) {
                break;
            }
            out.push(f);
            cur = self.parent_of(f).and_then(|p| self.folder(p));
        }
        out.reverse();
        out
    }

    /// "Carpeta / Subcarpeta" of a folder (empty for the root).
    pub fn path_label(&self, id: Option<&str>) -> String {
        self.path(id).iter().map(|f| display_folder(f)).collect::<Vec<_>>().join(" / ")
    }

    /// Search by name over every folder: matching folders and files (case and accent blind).
    pub fn search(&self, query: &str) -> Listing<'_> {
        let q = fold(query);
        let mut folders: Vec<&Folder> = self.folders.iter().filter(|f| fold(&f.name).contains(&q)).collect();
        folders.sort_by_key(|f| f.name.to_lowercase());
        let mut entries: Vec<&Entry> = self.entries.iter().filter(|e| fold(&e.name).contains(&q)).collect();
        entries.sort_by_key(|e| e.name.to_lowercase());
        Listing { folders, entries }
    }

    /// Would moving folder `id` under `new_parent` create a cycle?
    pub fn would_cycle(&self, id: &str, new_parent: Option<&str>) -> bool {
        let Some(mut cur) = new_parent else { return false };
        let mut guard = 0;
        loop {
            if cur == id {
                return true;
            }
            guard += 1;
            match self.folder(cur).and_then(|f| f.parent.as_deref()) {
                Some(p) if guard <= self.folders.len() + 1 => cur = p,
                _ => return false,
            }
        }
    }

    /// Number of files and folders directly inside `parent`.
    pub fn counts(&self, parent: Option<&str>) -> (usize, usize) {
        let l = self.list(parent);
        (l.entries.len(), l.folders.len())
    }

    // ---- changes (each returns whether anything changed)

    pub fn set_view(&mut self, view: ViewType) -> bool {
        std::mem::replace(&mut self.view, view) != view
    }

    /// A new folder; returns its id. An empty name becomes folio_i18n::tr!("views-drive-new-folder").
    pub fn add_folder(&mut self, parent: Option<&str>, name: &str) -> String {
        let name = name.trim();
        let id = uuid::Uuid::new_v4().to_string();
        self.folders.push(Folder {
            id: id.clone(),
            name: if name.is_empty() { folio_i18n::tr!("views-drive-new-folder").into() } else { name.to_string() },
            parent: self.valid_folder(parent).map(str::to_string),
            color: None,
            extra: Map::new(),
        });
        id
    }

    pub fn rename_folder(&mut self, id: &str, name: &str) -> bool {
        let name = name.trim();
        match self.folders.iter_mut().find(|f| f.id == id) {
            Some(f) if !name.is_empty() && f.name != name => {
                f.name = name.to_string();
                true
            }
            _ => false,
        }
    }

    pub fn set_folder_color(&mut self, id: &str, color: Option<i64>) -> bool {
        match self.folders.iter_mut().find(|f| f.id == id) {
            Some(f) if f.color != color => {
                f.color = color;
                true
            }
            _ => false,
        }
    }

    /// Delete a folder and its subfolders; their files go to the root (files are never lost
    /// this way, as in the old app). Returns the ids of the folders removed.
    pub fn delete_folder(&mut self, id: &str) -> Vec<String> {
        let mut gone: Vec<String> = Vec::new();
        if self.folder(id).is_none() {
            return gone;
        }
        gone.push(id.to_string());
        loop {
            let more: Vec<String> = self
                .folders
                .iter()
                .filter(|f| f.parent.as_deref().is_some_and(|p| gone.iter().any(|g| g == p)) && !gone.contains(&f.id))
                .map(|f| f.id.clone())
                .collect();
            if more.is_empty() {
                break;
            }
            gone.extend(more);
        }
        self.folders.retain(|f| !gone.contains(&f.id));
        for e in &mut self.entries {
            if e.folder.as_deref().is_some_and(|f| gone.iter().any(|g| g == f)) {
                e.folder = None;
            }
        }
        gone
    }

    pub fn move_folder(&mut self, id: &str, parent: Option<&str>) -> bool {
        if self.would_cycle(id, parent) || self.folder(id).is_none() {
            return false;
        }
        let parent = self.valid_folder(parent).map(str::to_string);
        match self.folders.iter_mut().find(|f| f.id == id) {
            Some(f) if f.parent != parent => {
                f.parent = parent;
                true
            }
            _ => false,
        }
    }

    pub fn rename_entry(&mut self, id: &str, name: &str) -> bool {
        let name = name.trim();
        match self.entries.iter_mut().find(|e| e.id == id) {
            Some(e) if !name.is_empty() && e.name != name => {
                e.name = name.to_string();
                e.file_type = file_type_for(name);
                true
            }
            _ => false,
        }
    }

    pub fn move_entry(&mut self, id: &str, folder: Option<&str>) -> bool {
        let folder = self.valid_folder(folder).map(str::to_string);
        match self.entries.iter_mut().find(|e| e.id == id) {
            Some(e) if e.folder != folder => {
                e.folder = folder;
                true
            }
            _ => false,
        }
    }

    pub fn delete_entry(&mut self, id: &str) -> bool {
        let n = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() != n
    }
}

fn display_folder(f: &Folder) -> &str {
    if f.name.is_empty() { folio_i18n::tr_static!("views-drive-no-name") } else { &f.name }
}

/// Lowercase without the common Spanish accents, for searching.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(|c| c.to_lowercase())
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            c => c,
        })
        .collect()
}

// ---------------------------------------------------------------- readable export

/// A node of the readable listing: a folder with its content, or a file.
pub enum Node<'a> {
    Folder { name: String, children: Vec<Node<'a>> },
    File(&'a Entry),
}

impl DriveData {
    /// The tree in display order (folders first, by name), what the exports print.
    pub fn tree(&self) -> Vec<Node<'_>> {
        fn walk<'a>(d: &'a DriveData, parent: Option<&str>, depth: usize) -> Vec<Node<'a>> {
            let l = d.list(parent);
            let mut out = Vec::new();
            if depth < 64 {
                for f in l.folders {
                    out.push(Node::Folder { name: display_folder(f).to_string(), children: walk(d, Some(&f.id), depth + 1) });
                }
            }
            out.extend(l.entries.into_iter().map(Node::File));
            out
        }
        walk(self, None, 0)
    }
}

impl DriveData {
    /// "3 archivos · 1 carpeta" over the whole drive.
    pub fn summary(&self) -> String {
        let (f, d) = (self.entries.len(), self.folders.len());
        tr!("views-drive-contains", files = f, folders = d)
    }

    /// The drive as indented plain text (what copying the block gives).
    pub fn outline(&self) -> String {
        fn walk(nodes: &[Node], depth: usize, out: &mut Vec<String>) {
            for n in nodes {
                match n {
                    Node::Folder { name, children } => {
                        out.push(format!("{}- {name}/", "  ".repeat(depth)));
                        walk(children, depth + 1, out);
                    }
                    Node::File(e) => out.push(format!("{}- {}", "  ".repeat(depth), e.name)),
                }
            }
        }
        let mut out = vec![folio_i18n::tr!("views-drive-summary-title").to_string()];
        walk(&self.tree(), 0, &mut out);
        out.join("\n")
    }
}

/// A file of the notebook that can be added to the drive (old app: «Importar de la libreta»).
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub page_id: String,
    pub page_title: String,
    pub block_id: String,
    /// file | image | video | audio
    pub kind: String,
    pub url: String,
    pub name: String,
}

/// Where a file, image, audio or video block keeps its address, as the old app reads it: images
/// in `text` (or `url` for a Notion import with a caption), the others in `url`.
pub fn block_address(b: &folio_core::Block) -> Option<String> {
    let url = b.extra.get("url").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
    let addr = match b.kind.as_str() {
        "image" => {
            let t = b.text.trim();
            // With an address of its own, a text that is not one is a caption.
            let is = ["http://", "https://", "attachments/"].iter().any(|s| t.starts_with(s));
            if url.is_empty() || is { t.to_string() } else { url.to_string() }
        }
        "file" | "video" | "audio" => url.to_string(),
        _ => return None,
    };
    (!addr.is_empty()).then_some(addr)
}

/// Every file block of the notebook (pages in tree order) that the drive does not hold yet.
pub fn candidates(pages: &[(String, String, Vec<folio_core::Block>)], drive: &DriveData) -> Vec<Candidate> {
    let mut out = Vec::new();
    for (pid, title, blocks) in pages {
        for b in blocks {
            let Some(url) = block_address(b) else { continue };
            if drive.entries.iter().any(|e| e.source_page.as_deref() == Some(pid) && e.source_block.as_deref() == Some(&b.id)) {
                continue;
            }
            let shown = b.text.trim();
            let name = if b.kind != "image" && !shown.is_empty() && !shown.contains('/') { shown.to_string() } else { name_of(&url) };
            out.push(Candidate {
                page_id: pid.clone(),
                page_title: if title.trim().is_empty() { folio_i18n::tr!("common-untitled").into() } else { title.clone() },
                block_id: b.id.clone(),
                kind: b.kind.clone(),
                url,
                name: if name.is_empty() { "archivo".into() } else { name },
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = r#"{"v":1,"viewType":"list","folders":[{"id":"f1","name":"Docs","colorValue":4283215696},{"id":"f2","name":"Sub","parentId":"f1","tag":"x"}],"entries":[{"id":"e1","name":"a.pdf","url":"attachments/1.pdf","fileType":"file","folderId":"f2","sizeBytes":10,"addedAtMs":5,"custom":[1]},{"id":"e2","name":"b.png","url":"attachments/2.png","fileType":"image"},{"name":"sin id","url":"x"}],"future":{"a":1}}"#;

    #[test]
    fn reads_the_old_format_and_writes_it_back_keeping_the_unknown() {
        let d = DriveData::parse(OLD).unwrap();
        assert_eq!(d.view, ViewType::List);
        assert_eq!(d.folders.len(), 2);
        assert_eq!(d.entries.len(), 2);
        assert_eq!(d.folders[0].color, Some(4283215696));
        let a: Value = serde_json::from_str(OLD).unwrap();
        let b: Value = serde_json::from_str(&d.encode()).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn empty_text_is_a_new_drive_and_garbage_is_refused() {
        assert_eq!(DriveData::parse("  ").unwrap(), DriveData::default());
        assert!(DriveData::parse("not json").is_none());
        assert!(DriveData::parse("[1]").is_none());
        let d = DriveData::parse("{}").unwrap();
        assert_eq!(d.view, ViewType::Grid);
        assert_eq!(d.encode(), r#"{"v":1,"viewType":"grid","folders":[],"entries":[]}"#);
    }

    #[test]
    fn types_by_extension() {
        assert_eq!(file_type_for("A.PNG"), FileType::Image);
        assert_eq!(file_type_for("x.heic"), FileType::Image);
        assert_eq!(file_type_for("x.mkv"), FileType::Video);
        assert_eq!(file_type_for("x.flac"), FileType::Audio);
        assert_eq!(file_type_for("x.zip"), FileType::File);
        assert_eq!(file_type_for("noext"), FileType::File);
    }

    #[test]
    fn listing_paths_and_orphans() {
        let mut d = DriveData::parse(OLD).unwrap();
        assert_eq!(d.list(None).folders.len(), 1);
        assert_eq!(d.list(None).entries.len(), 1);
        assert_eq!(d.list(Some("f2")).entries[0].name, "a.pdf");
        assert_eq!(d.path_label(Some("f2")), "Docs / Sub");
        // an entry whose folder is gone shows at the root
        d.entries[0].folder = Some("lost".into());
        assert_eq!(d.list(None).entries.len(), 2);
    }

    #[test]
    fn folder_operations_follow_the_old_app() {
        let mut d = DriveData::parse(OLD).unwrap();
        assert!(d.would_cycle("f1", Some("f2")));
        assert!(d.would_cycle("f1", Some("f1")));
        assert!(!d.move_folder("f1", Some("f2")));
        let id = d.add_folder(Some("f2"), " Nueva ");
        assert_eq!(d.folder(&id).unwrap().name, "Nueva");
        assert!(d.move_entry("e2", Some(&id)));
        assert!(!d.move_entry("e2", Some(&id)));
        // deleting a folder removes the subtree and sends the files to the root
        let gone = d.delete_folder("f1");
        assert_eq!(gone.len(), 3);
        assert!(d.folders.is_empty());
        assert!(d.entries.iter().all(|e| e.folder.is_none()));
        assert_eq!(d.entries.len(), 2);
    }

    #[test]
    fn renaming_updates_the_type_and_deleting_removes() {
        let mut d = DriveData::parse(OLD).unwrap();
        assert!(d.rename_entry("e1", "a.mp3"));
        assert_eq!(d.entry("e1").unwrap().file_type, FileType::Audio);
        assert!(!d.rename_entry("e1", "  "));
        assert!(d.delete_entry("e1"));
        assert!(!d.delete_entry("e1"));
    }

    #[test]
    fn search_ignores_case_and_accents() {
        let mut d = DriveData::default();
        d.entries.push(Entry::new("Informe Éxito.PDF", "attachments/a.pdf", None, None, 0));
        assert_eq!(d.search("exito").entries.len(), 1);
        assert_eq!(d.search("INFORME").entries.len(), 1);
        assert_eq!(d.search("zzz").entries.len(), 0);
    }


    #[test]
    fn summary_and_outline() {
        let d = DriveData::parse(OLD).unwrap();
        assert_eq!(d.summary(), "2 archivos · 2 carpetas");
        assert_eq!(d.outline(), "Archivos de Drive\n- Docs/\n  - Sub/\n    - a.pdf\n- b.png");
    }

    #[test]
    fn the_tree_lists_folders_first() {
        let d = DriveData::parse(OLD).unwrap();
        let t = d.tree();
        assert!(matches!(&t[0], Node::Folder { name, children } if name == "Docs" && children.len() == 1));
        assert!(matches!(&t[1], Node::File(e) if e.name == "b.png"));
    }
}
