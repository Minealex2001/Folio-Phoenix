//! Pure helpers of the `drive` block (no GPUI): the order of the listing, the files a clipboard
//! text names, the lasso, what «Desde la libreta» offers, where «Guardar copias» writes each
//! file, and removing the originals after an upload.

use folio_i18n::tr;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::drive_data::{DriveData, Entry, FileType, Folder};

// ---------------------------------------------------------------- order

/// What the listing is ordered by (the old app always listed by name; this is new).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Kind,
    Size,
    Added,
}

impl SortKey {
    pub const ALL: [SortKey; 4] = [SortKey::Name, SortKey::Kind, SortKey::Size, SortKey::Added];

    pub fn label(self) -> &'static str {
        match self {
            SortKey::Name => folio_i18n::tr_static!("views-drive-sort-name"),
            SortKey::Kind => folio_i18n::tr_static!("views-drive-sort-kind"),
            SortKey::Size => folio_i18n::tr_static!("views-drive-sort-size"),
            SortKey::Added => folio_i18n::tr_static!("views-drive-sort-added"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub key: SortKey,
    pub desc: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self { key: SortKey::Name, desc: false }
    }
}

impl Sort {
    /// Clicking a column: the same column flips the direction; another one starts with the
    /// natural direction (names A→Z, the largest and the newest first).
    pub fn toggled(self, key: SortKey) -> Sort {
        if self.key == key {
            Sort { key, desc: !self.desc }
        } else {
            Sort { key, desc: matches!(key, SortKey::Size | SortKey::Added) }
        }
    }
}

fn kind_rank(t: FileType) -> u8 {
    match t {
        FileType::Image => 0,
        FileType::Video => 1,
        FileType::Audio => 2,
        FileType::File => 3,
    }
}

/// Order files; ties (and missing sizes or dates, which go last) fall back to the name.
pub fn sort_entries(entries: &mut [&Entry], sort: Sort) {
    let name = |e: &Entry| e.name.to_lowercase();
    entries.sort_by(|a, b| {
        let primary = match sort.key {
            SortKey::Name => name(a).cmp(&name(b)),
            SortKey::Kind => kind_rank(a.file_type)
                .cmp(&kind_rank(b.file_type))
                .then_with(|| crate::file_block::extension(&a.name).cmp(&crate::file_block::extension(&b.name))),
            SortKey::Size => a.size.unwrap_or(0).cmp(&b.size.unwrap_or(0)),
            SortKey::Added => a.added_ms.unwrap_or(0).cmp(&b.added_ms.unwrap_or(0)),
        };
        let primary = if sort.desc { primary.reverse() } else { primary };
        primary.then_with(|| name(a).cmp(&name(b)))
    });
}

/// Folders always come first, by name (reversed only when ordering by name, descending).
pub fn sort_folders(folders: &mut [&Folder], sort: Sort) {
    folders.sort_by_key(|f| f.name.to_lowercase());
    if sort.key == SortKey::Name && sort.desc {
        folders.reverse();
    }
}

// ---------------------------------------------------------------- clipboard text

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A path from one line of a `text/uri-list` or of a plain-text copy of files: `file://` URIs
/// (percent-encoded, with an optional host) and absolute paths.
fn line_path(line: &str) -> Option<PathBuf> {
    let l = line.trim();
    if let Some(rest) = l.strip_prefix("file://") {
        // `file:///home/a` (empty host) or `file://localhost/home/a`.
        let path = if rest.starts_with('/') { rest.to_string() } else { format!("/{}", rest.split_once('/')?.1) };
        let decoded = percent_decode(&path)?;
        // `file:///C:/x` on Windows.
        let fixed = match decoded.as_bytes() {
            [b'/', d, b':', ..] if d.is_ascii_alphabetic() => decoded[1..].to_string(),
            _ => decoded,
        };
        return Some(PathBuf::from(fixed));
    }
    let p = Path::new(l);
    p.is_absolute().then(|| p.to_path_buf())
}

/// The files a copied text names, when every line names one that exists (a list copied from a
/// file manager); `None` for any other text. Lines starting with `#` are comments of a uri-list.
/// `x-special/gnome-copied-files` texts start with `copy` or `cut`, which is skipped.
pub fn paths_in_text(text: &str) -> Option<Vec<PathBuf>> {
    let mut out = Vec::new();
    for (i, line) in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).enumerate() {
        if i == 0 && (line == "copy" || line == "cut") {
            continue;
        }
        let p = line_path(line)?;
        if !folio_store::fs::exists(&p) {
            return None;
        }
        out.push(p);
    }
    (!out.is_empty()).then_some(out)
}

// ---------------------------------------------------------------- lasso

/// A rectangle as (left, top, right, bottom), from two corners in any order.
pub fn rect_from(a: (f32, f32), b: (f32, f32)) -> (f32, f32, f32, f32) {
    (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
}

pub fn intersects(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// The lasso only starts after the pointer moved this far (a plain click clears the selection).
pub const LASSO_MIN: f32 = 4.;

/// What a lasso selects: the items it touches, added to `base` (Ctrl/Mayús) or alone.
pub fn lasso_pick(rect: (f32, f32, f32, f32), items: &[(String, (f32, f32, f32, f32))], base: &[String]) -> Vec<String> {
    let mut out: Vec<String> = base.to_vec();
    for (id, b) in items {
        if intersects(rect, *b) && !out.contains(id) {
            out.push(id.clone());
        }
    }
    out
}

// ---------------------------------------------------------------- «Desde la libreta»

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
            let r = crate::image::resolve(&b.text, &b.extra);
            if r.caption.is_empty() { b.text.trim().to_string() } else { url.to_string() }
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
            let name = if b.kind != "image" && !shown.is_empty() && !shown.contains('/') { shown.to_string() } else { crate::file_block::name_of(&url) };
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

// ---------------------------------------------------------------- «Guardar copias»

/// `name`, or `name (2).ext`, `name (3).ext`… so no two files of one folder collide.
pub fn unique_name(taken: &mut HashSet<String>, name: &str) -> String {
    let clean = crate::attach::safe_name(name);
    let (stem, ext) = match clean.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (clean.clone(), String::new()),
    };
    let mut candidate = clean.clone();
    let mut n = 2;
    while !taken.insert(candidate.to_lowercase()) {
        candidate = format!("{stem} ({n}){ext}");
        n += 1;
    }
    candidate
}

/// Where each file of `ids` (files and folders, with everything inside them) goes, relative to the
/// chosen folder: folders become folders. Returns (relative path, entry id).
pub fn save_plan(d: &DriveData, ids: &[String]) -> Vec<(PathBuf, String)> {
    fn folder(d: &DriveData, id: &str, base: &Path, out: &mut Vec<(PathBuf, String)>, depth: usize, taken: &mut HashSet<String>) {
        let Some(f) = d.folder(id) else { return };
        let name = unique_name(taken, if f.name.is_empty() { folio_i18n::tr_static!("views-drive-no-name") } else { &f.name });
        let dir = base.join(name);
        let l = d.list(Some(id));
        let mut inner = HashSet::new();
        if depth < 32 {
            for sub in l.folders {
                folder(d, &sub.id, &dir, out, depth + 1, &mut inner);
            }
        }
        for e in l.entries {
            out.push((dir.join(unique_name(&mut inner, &e.name)), e.id.clone()));
        }
    }
    let mut out = Vec::new();
    let mut taken = HashSet::new();
    for id in ids {
        if d.folder(id).is_some() {
            folder(d, id, Path::new(""), &mut out, 0, &mut taken);
        }
    }
    for id in ids {
        if let Some(e) = d.entry(id) {
            out.push((PathBuf::from(unique_name(&mut taken, &e.name)), e.id.clone()));
        }
    }
    out
}

// ---------------------------------------------------------------- removing originals

/// After an upload with «Eliminar los originales al subir» on: delete the files that were stored,
/// then the dropped folders that are left empty (deepest first; a folder that still holds
/// anything, such as a hidden file that was not uploaded, stays). Returns the files removed.
pub fn remove_originals(files: &[PathBuf], dirs: &[PathBuf]) -> usize {
    let mut n = 0;
    for f in files {
        if folio_store::fs::is_file(&f) && folio_store::fs::remove_file(f).is_ok() {
            n += 1;
        }
    }
    let mut all: Vec<PathBuf> = Vec::new();
    for d in dirs {
        let mut stack = vec![d.clone()];
        while let Some(p) = stack.pop() {
            if let Ok(rd) = folio_store::fs::read_dir(&p) {
                stack.extend(rd.flatten().map(|e| e.path()).filter(|p| folio_store::fs::is_dir(&p) && !p.is_symlink()));
            }
            all.push(p);
        }
    }
    all.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    for d in all {
        let _ = folio_store::fs::remove_dir(&d);
    }
    n
}

/// What changed in a drive block between two versions, in words (the history's «Antes:» line).
/// `None` when the newer text is not a drive.
pub fn history_change(before: &str, now: &str) -> Option<String> {
    let now = DriveData::parse(now)?;
    if before.trim().is_empty() {
        return Some(folio_i18n::tr!("views-drive-hist-before-empty").into());
    }
    let Some(old) = DriveData::parse(before) else {
        return Some(folio_i18n::tr!("views-drive-hist-before-notdrive").into());
    };
    fn names<'a>(list: impl Iterator<Item = &'a str>) -> String {
        let all: Vec<&str> = list.collect();
        let mut s = all.iter().take(4).map(|n| tr!("views-drive-hist-name-quoted", name = *n)).collect::<Vec<_>>().join(", ");
        if all.len() > 4 {
            s = tr!("views-drive-hist-and-more", list = s.as_str(), count = all.len() - 4);
        }
        s
    }
    let mut parts = vec![tr!("views-drive-hist-before", what = old.summary())];
    let added: Vec<&str> = now.entries.iter().filter(|e| old.entry(&e.id).is_none()).map(|e| e.name.as_str()).collect();
    let removed: Vec<&str> = old.entries.iter().filter(|e| now.entry(&e.id).is_none()).map(|e| e.name.as_str()).collect();
    let renamed: Vec<String> = now
        .entries
        .iter()
        .filter_map(|e| old.entry(&e.id).filter(|o| o.name != e.name).map(|o| format!("{} → {}", o.name, e.name)))
        .collect();
    let moved = now.entries.iter().filter(|e| old.entry(&e.id).is_some_and(|o| old.entry_folder(o) != now.entry_folder(e))).count();
    let new_dirs: Vec<&str> = now.folders.iter().filter(|f| old.folder(&f.id).is_none()).map(|f| f.name.as_str()).collect();
    let gone_dirs: Vec<&str> = old.folders.iter().filter(|f| now.folder(&f.id).is_none()).map(|f| f.name.as_str()).collect();
    if !added.is_empty() {
        parts.push(tr!("views-drive-hist-added", names = names(added.into_iter())));
    }
    if !removed.is_empty() {
        parts.push(tr!("views-drive-hist-removed", names = names(removed.into_iter())));
    }
    if !renamed.is_empty() {
        parts.push(tr!("views-drive-hist-renamed", names = names(renamed.iter().map(|s| s.as_str()))));
    }
    if moved > 0 {
        parts.push(tr!("views-drive-hist-moved", count = moved));
    }
    if !new_dirs.is_empty() {
        parts.push(tr!("views-drive-hist-new-dirs", names = names(new_dirs.into_iter())));
    }
    if !gone_dirs.is_empty() {
        parts.push(tr!("views-drive-hist-gone-dirs", names = names(gone_dirs.into_iter())));
    }
    if parts.len() == 1 && old.view != now.view {
        parts.push(folio_i18n::tr!("views-drive-hist-view-changed").into());
    }
    Some(parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> DriveData {
        let mut d = DriveData::default();
        let f = d.add_folder(None, "Fotos");
        let mut a = Entry::new("b.png", "attachments/b.png", Some(f.clone()), Some(300), 30);
        a.id = "a".into();
        let mut b = Entry::new("a.pdf", "attachments/a.pdf", None, Some(100), 20);
        b.id = "b".into();
        let mut c = Entry::new("C.mp3", "attachments/c.mp3", None, None, 10);
        c.id = "c".into();
        let mut e = Entry::new("b.png", "attachments/b2.png", Some(f), Some(5), 40);
        e.id = "e".into();
        d.entries.extend([a, b, c, e]);
        d
    }

    #[test]
    fn sorting_by_each_column() {
        let d = data();
        let names = |s: Sort| {
            let mut v: Vec<&Entry> = d.entries.iter().collect();
            sort_entries(&mut v, s);
            v.iter().map(|e| e.id.as_str()).collect::<Vec<_>>().join("")
        };
        assert_eq!(names(Sort::default()), "baec");
        assert_eq!(names(Sort { key: SortKey::Size, desc: true }), "abec");
        assert_eq!(names(Sort { key: SortKey::Added, desc: true }), "eabc");
        assert_eq!(names(Sort { key: SortKey::Kind, desc: false }), "aecb");
        assert_eq!(Sort::default().toggled(SortKey::Name), Sort { key: SortKey::Name, desc: true });
        assert_eq!(Sort::default().toggled(SortKey::Size), Sort { key: SortKey::Size, desc: true });
    }

    #[test]
    fn clipboard_text_with_files() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("con espacio.txt");
        folio_store::fs::write(&a, "x").unwrap();
        // A real file URI: `file:///home/a` on Unix, `file:///C:/Users/a` on Windows.
        let fwd = a.display().to_string().replace('\\', "/").replace(' ', "%20");
        let uri = if fwd.starts_with('/') { format!("file://{fwd}") } else { format!("file:///{fwd}") };
        assert_eq!(paths_in_text(&uri), Some(vec![a.clone()]));
        assert_eq!(paths_in_text(&format!("copy\n{uri}\n")), Some(vec![a.clone()]));
        assert_eq!(paths_in_text(&format!("# comentario\r\n{}\r\n", a.display())), Some(vec![a.clone()]));
        assert_eq!(paths_in_text("hola mundo"), None);
        assert_eq!(paths_in_text(&format!("{}\nhola", a.display())), None);
        assert_eq!(paths_in_text("/no/existe/de/verdad.txt"), None);
        assert_eq!(paths_in_text(""), None);
        assert_eq!(line_path("file://localhost/tmp/x"), Some(PathBuf::from("/tmp/x")));
    }

    #[test]
    fn the_lasso_picks_what_it_touches() {
        let items = vec![("a".to_string(), (0., 0., 10., 10.)), ("b".to_string(), (20., 0., 30., 10.)), ("c".to_string(), (0., 20., 10., 30.))];
        let r = rect_from((25., 15.), (5., 5.));
        assert_eq!(lasso_pick(r, &items, &[]), vec!["a", "b"]);
        assert_eq!(lasso_pick(r, &items, &["c".to_string()]), vec!["c", "a", "b"]);
        assert!(lasso_pick(rect_from((11., 11.), (19., 19.)), &items, &[]).is_empty());
    }

    #[test]
    fn notebook_files_not_yet_in_the_drive() {
        let blk = |id: &str, kind: &str, text: &str, url: Option<&str>| {
            let mut b = folio_core::Block { id: id.into(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: Default::default() };
            if let Some(u) = url {
                b.extra.insert("url".into(), u.into());
            }
            b
        };
        let pages = vec![(
            "p1".to_string(),
            "".to_string(),
            vec![
                blk("b1", "image", "attachments/aa.png", None),
                blk("b2", "file", "Informe.pdf", Some("attachments/bb.pdf")),
                blk("b3", "video", "", Some("https://x.org/v.mp4")),
                blk("b4", "paragraph", "attachments/zz.png", None),
                blk("b5", "file", "", None),
            ],
        )];
        let mut d = DriveData::default();
        let mut e = Entry::new("x", "attachments/aa.png", None, None, 0);
        e.source_page = Some("p1".into());
        e.source_block = Some("b1".into());
        d.entries.push(e);
        let c = candidates(&pages, &d);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].name.as_str(), c[0].url.as_str(), c[0].page_title.as_str()), ("Informe.pdf", "attachments/bb.pdf", "Sin título"));
        assert_eq!(c[1].name, "v.mp4");
    }

    #[test]
    fn saving_keeps_folders_and_never_overwrites() {
        let d = data();
        let fid = d.folders[0].id.clone();
        let plan = save_plan(&d, &[fid, "b".into(), "c".into()]);
        let shown: Vec<PathBuf> = plan.iter().map(|(p, _)| p.clone()).collect();
        let want: Vec<PathBuf> = ["Fotos/b.png", "Fotos/b (2).png", "a.pdf", "C.mp3"].iter().map(|p| p.split('/').collect()).collect();
        assert_eq!(shown, want);
        let mut taken = HashSet::new();
        assert_eq!(unique_name(&mut taken, "x.tar.gz"), "x.tar.gz");
        assert_eq!(unique_name(&mut taken, "X.tar.gz"), "X.tar (2).gz");
    }

    #[test]
    fn removing_originals_leaves_what_was_not_uploaded() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().join("Carpeta");
        folio_store::fs::create_dir_all(top.join("vacía/más")).unwrap();
        folio_store::fs::create_dir_all(top.join("con-oculto")).unwrap();
        folio_store::fs::write(top.join("a.txt"), "a").unwrap();
        folio_store::fs::write(top.join("con-oculto/.x"), "x").unwrap();
        let loose = dir.path().join("suelto.txt");
        folio_store::fs::write(&loose, "s").unwrap();
        let n = remove_originals(&[loose.clone(), top.join("a.txt")], &[top.clone()]);
        assert_eq!(n, 2);
        assert!(!folio_store::fs::exists(&loose));
        assert!(!folio_store::fs::exists(&top.join("vacía")));
        assert!(folio_store::fs::exists(&top.join("con-oculto/.x")));
    }

    #[test]
    fn the_history_says_what_changed_in_words() {
        let old = r#"{"v":1,"viewType":"grid","folders":[{"id":"f1","name":"Fotos"}],"entries":[
            {"id":"e1","name":"a.png","url":"attachments/x","fileType":"image","folderId":"f1"},
            {"id":"e2","name":"b.txt","url":"attachments/y","fileType":"document"}]}"#;
        let now = r#"{"v":1,"viewType":"grid","folders":[{"id":"f2","name":"Viaje"}],"entries":[
            {"id":"e1","name":"playa.png","url":"attachments/x","fileType":"image"},
            {"id":"e3","name":"c.pdf","url":"attachments/z","fileType":"pdf"}]}"#;
        let s = history_change(old, now).unwrap();
        assert_eq!(
            s,
            "Antes: 2 archivos · 1 carpeta · añadidos «c.pdf» · quitados «b.txt» · renombrados «a.png → playa.png» · 1 movido de carpeta · carpetas nuevas «Viaje» · carpetas quitadas «Fotos»"
        );
        assert_eq!(history_change("", now).unwrap(), folio_i18n::tr!("views-drive-hist-before-empty"));
        assert!(history_change(old, "no").is_none());
        assert!(!s.contains('{'));
    }
}
