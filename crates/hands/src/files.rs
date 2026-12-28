//! The person's files by name: with the index of the system where there is one, or walking their folders.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime};

use crate::names::plain;

/// All of it, index and walk.
pub(crate) const TIME: Duration = Duration::from_secs(4);
const ENTRIES: usize = 400_000;
/// More than these say nothing: the name is too common.
pub(crate) const FOUND: usize = 2000;

#[rustfmt::skip]
const FILLER: &[&str] = &[
    "el", "la", "los", "las", "un", "una", "lo", "l", "els", "les", "o", "os", "as", "um", "uma", "unha", "the", "a", "an", "my", "mi", "mis", "meu", "minha", "de", "del", "d", "do", "da", "dos", "das", "of",
    "que", "se", "llama", "llamado", "llamada", "called", "named", "con", "with", "y", "and", "e", "i", "ultimo", "ultima", "last", "latest", "darrer", "darrera", "azken",
    "archivo", "archivos", "fichero", "ficheros", "documento", "documentos", "file", "files", "document", "documents", "fitxer", "fitxers", "ficheiro", "ficheiros", "arquivo", "arquivos", "fitxategia", "dokumentua",
];
const FOLDER: &[&str] = &["carpeta", "carpetas", "carpetes", "folder", "folders", "directorio", "directory", "cartafol", "karpeta"];
#[rustfmt::skip]
const KINDS: &[(&[&str], &[&str])] = &[
    (&["pdf", "pdfs"], &["pdf"]),
    (&["foto", "fotos", "imagen", "imagenes", "image", "images", "photo", "photos", "picture", "pictures", "imatge", "imatges", "imaxe", "imaxes", "imagem", "imagens", "argazkia", "argazkiak"], &["jpg", "jpeg", "png", "heic", "webp", "gif", "tif", "tiff", "bmp", "svg", "avif"]),
    (&["video", "videos", "pelicula", "movie", "bideoa"], &["mp4", "mkv", "mov", "avi", "webm", "m4v", "wmv"]),
    (&["audio", "audios", "cancion", "canco", "musica", "song", "grabacion", "recording"], &["mp3", "flac", "m4a", "wav", "ogg", "opus", "wma"]),
    (&["word"], &["doc", "docx", "odt", "rtf"]),
    (&["excel", "hoja", "spreadsheet"], &["xls", "xlsx", "xlsm", "ods", "csv", "numbers"]),
    (&["presentacion", "powerpoint", "presentation", "presentacio", "apresentacao", "aurkezpena"], &["ppt", "pptx", "odp", "key"]),
];
/// Folders with thousands of files that nobody asks for by name.
const SKIP: &[&str] = &["node_modules", "__pycache__", "lost+found", "$RECYCLE.BIN", "AppData", "Library", "snap", "site-packages"];

/// What is looked for.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Wanted {
    pub words: Vec<String>,
    /// The same ones with the accents that were heard.
    pub heard: Vec<String>,
    /// The words that say what kind of file it is, with the extensions they mean.
    pub kinds: Vec<(String, &'static [&'static str])>,
    pub folder: bool,
}

impl Wanted {
    pub fn new(said: &str) -> Option<Wanted> {
        let mut w = Wanted::default();
        let heard: Vec<String> = said.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|s| !s.is_empty()).map(str::to_string).collect();
        let said = plain(said);
        for (i, s) in said.split(' ').filter(|s| !s.is_empty()).enumerate() {
            // («pasta» is a folder in Portuguese, and something to eat in the middle of a phrase in Spanish)
            if FOLDER.contains(&s) || (i == 0 && s == "pasta" && said.contains(' ')) {
                w.folder = true;
            } else if let Some(k) = KINDS.iter().find(|k| k.0.contains(&s)) {
                w.kinds.push((s.to_string(), k.1));
            } else if !FILLER.contains(&s) {
                w.words.push(s.to_string());
            }
        }
        // «documentos» on its own is a name after all.
        if w.words.is_empty() && w.kinds.is_empty() {
            w.words = said.split(' ').filter(|s| s.len() > 3 && !FOLDER.contains(s)).map(str::to_string).collect();
        }
        w.heard = w.words.iter().map(|p| heard.iter().find(|h| plain(h) == *p).unwrap_or(p).clone()).collect();
        (!w.words.is_empty() || !w.kinds.is_empty()).then_some(w)
    }

    /// How well a name fits; `None`: it does not.
    pub fn fits(&self, name: &str, folder: bool) -> Option<u32> {
        if folder != self.folder {
            return None;
        }
        let (stem, ext) = match name.rsplit_once('.') {
            Some((s, e)) if !folder && !s.is_empty() => (s, e.to_ascii_lowercase()),
            _ => (name, String::new()),
        };
        let stem = plain(stem);
        let has: Vec<&str> = stem.split(' ').collect();
        let tight = stem.replace(' ', "");
        for (word, exts) in &self.kinds {
            if !exts.contains(&ext.as_str()) && !has.contains(&word.as_str()) {
                return None;
            }
        }
        let mut sum = 0u32;
        for w in &self.words {
            let near = |h: &&str| h.starts_with(w.as_str()) || (h.len() >= 4 && w.starts_with(*h) && w.len() - h.len() <= 2);
            sum += if has.contains(&w.as_str()) || *w == ext {
                3
            } else if has.iter().any(near) {
                2
            } else if w.len() >= 3 && tight.contains(w.as_str()) {
                1
            } else {
                return None;
            };
        }
        let whole = !self.words.is_empty() && self.words.concat() == tight;
        Some((sum * 100).checked_div(self.words.len() as u32).unwrap_or(0) + if whole { 100 } else { 0 })
    }
}

/// «facturas» also finds `factura`: how an index is asked.
#[cfg_attr(not(any(windows, target_os = "macos", test)), allow(dead_code))]
pub(crate) fn singular(w: &str) -> &str {
    w.strip_suffix('s').filter(|s| s.chars().count() >= 4).unwrap_or(w)
}

pub(crate) fn find(said: &str, most: usize, cancel: &AtomicBool) -> Vec<PathBuf> {
    let Some(wanted) = Wanted::new(said).filter(|_| most > 0) else { return Vec::new() };
    let start = Instant::now();
    let until = start + TIME;
    let home = home();
    let mut index = true;
    let found = crate::sys::index(&wanted, home.as_deref(), &|| cancel.load(Relaxed) || Instant::now() > until).unwrap_or_else(|| {
        index = false;
        walk(&roots(), &wanted, cancel, until)
    });
    let count = found.len();
    let out = if cancel.load(Relaxed) { Vec::new() } else { rank(found, &wanted, home.as_deref(), most) };
    folio_log::debug("hands: files", &[("index", index.into()), ("fit", count.into()), ("given", out.len().into()), ("took", folio_log::since(start))]);
    out
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn home() -> Option<PathBuf> {
    dirs::home_dir()
}
/// The folders where people keep things, first, and then the rest of their home.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn roots() -> Vec<PathBuf> {
    [dirs::desktop_dir(), dirs::document_dir(), dirs::download_dir(), dirs::picture_dir(), dirs::video_dir(), dirs::audio_dir(), dirs::home_dir()].into_iter().flatten().collect()
}
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn home() -> Option<PathBuf> {
    None
}
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn roots() -> Vec<PathBuf> {
    Vec::new()
}

/// By how well they fit, and then the newest.
fn rank(found: Vec<PathBuf>, w: &Wanted, home: Option<&Path>, most: usize) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut l: Vec<(u32, SystemTime, PathBuf)> = found
        .into_iter()
        .filter(|p| !out_of_sight(p, home) && seen.insert(p.clone()))
        .filter_map(|p| {
            let m = std::fs::metadata(&p).ok()?;
            Some((w.fits(&p.file_name()?.to_string_lossy(), m.is_dir())?, m.modified().unwrap_or(SystemTime::UNIX_EPOCH), p))
        })
        .collect();
    l.sort_by_key(|a| std::cmp::Reverse((a.0, a.1)));
    l.into_iter().take(most).map(|x| x.2).collect()
}

/// In a hidden folder, or in one of the system, from the person's own folder down.
fn out_of_sight(p: &Path, home: Option<&Path>) -> bool {
    let from = home.and_then(|h| p.strip_prefix(h).ok()).unwrap_or(p);
    from.components().any(|c| hidden(&c.as_os_str().to_string_lossy()))
}

fn hidden(name: &str) -> bool {
    name.starts_with('.') || SKIP.contains(&name)
}

/// Level by level, so that what is near comes first. It follows no links.
fn walk(roots: &[PathBuf], w: &Wanted, cancel: &AtomicBool, until: Instant) -> Vec<PathBuf> {
    let (mut found, mut done, mut count) = (Vec::new(), HashSet::new(), 0);
    for root in roots {
        let mut queue = VecDeque::from([root.clone()]);
        while let Some(dir) = queue.pop_front() {
            if !done.insert(dir.clone()) {
                continue;
            }
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                count += 1;
                if count > ENTRIES || found.len() >= FOUND || cancel.load(Relaxed) || Instant::now() > until {
                    return found;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                let Ok(kind) = e.file_type() else { continue };
                if kind.is_symlink() || hidden(&name) || crate::sys::hidden(&e) {
                    continue;
                }
                if w.fits(&name, kind.is_dir()).is_some() {
                    found.push(e.path());
                }
                if kind.is_dir() {
                    queue.push_back(e.path());
                }
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_asked_for() {
        let w = Wanted::new("el pdf del contrato").unwrap();
        assert_eq!((w.words.as_slice(), w.kinds[0].1, w.folder), (["contrato".to_string()].as_slice(), ["pdf"].as_slice(), false));
        assert!(Wanted::new("la carpeta de facturas").unwrap().folder);
        assert!(Wanted::new("pasta de faturas").unwrap().folder && !Wanted::new("receta de pasta").unwrap().folder);
        assert_eq!(Wanted::new("documentos").unwrap().words, ["documentos"]);
        assert_eq!(Wanted::new("El Camión").unwrap().heard, ["camión"]);
        assert_eq!((singular("facturas"), singular("gas")), ("factura", "gas"));
        assert!(Wanted::new("el").is_none() && Wanted::new(" ").is_none());
    }

    #[test]
    fn names_that_fit() {
        let fits = |said: &str, name: &str| Wanted::new(said).unwrap().fits(name, false);
        assert!(fits("el pdf del contrato", "Contrato alquiler.pdf").is_some());
        assert!(fits("el pdf del contrato", "Contrato alquiler.docx").is_none());
        assert!(fits("contrato.pdf", "contrato.pdf") > fits("contrato.pdf", "contrato viejo.pdf"));
        assert!(fits("factura de marzo", "facturas_Março-2026.pdf").is_none());
        assert!(fits("factura de marzo", "facturas_marzo-2026.pdf").is_some());
        assert!(fits("facturas marzo", "FacturaMarzo.pdf").is_none(), "one word is not two");
        assert!(fits("la foto del perro", "perro.HEIC").is_some());
        assert!(fits("camion", "Camión.txt").is_some());
        assert!(fits("contrato", "contrato") > fits("contrato", "precontrato"));
    }

    #[test]
    fn walking() {
        let d = std::env::temp_dir().join(format!("folio-hands-{}", std::process::id()));
        for f in ["a/b/Contrato.pdf", "Contrato viejo.pdf", ".secreto/contrato.pdf", "node_modules/contrato.pdf", "otra.pdf", "Contratos/x.txt"] {
            let p = d.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        }
        let run = |said: &str, cancel: bool| {
            let w = Wanted::new(said).unwrap();
            // The same folder twice: seen once.
            let l = walk(&[d.join("a"), d.clone()], &w, &AtomicBool::new(cancel), Instant::now() + TIME);
            rank(l, &w, Some(&d), 9).iter().map(|p| p.strip_prefix(&d).unwrap().to_string_lossy().replace('\\', "/")).collect::<Vec<_>>()
        };
        assert_eq!(run("contrato", false), ["a/b/Contrato.pdf", "Contrato viejo.pdf"]);
        assert_eq!(run("la carpeta contratos", false), ["Contratos"]);
        assert!(run("contrato", true).is_empty());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
