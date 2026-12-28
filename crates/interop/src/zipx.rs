//! Extracting an untrusted ZIP into a fresh temporary folder: no entry may leave it (absolute
//! paths, `..`, drive letters and symbolic links are refused), and the number of entries, the
//! bytes actually decompressed (not the sizes the archive declares) and the folder depth are
//! capped. ZIPs at the top of an archive (Notion splits big exports into `…-Part-N.zip`) are
//! extracted too, one level deep.

use folio_i18n::tr;
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::Path;

use anyhow::{Result, anyhow, bail};

use crate::import::{FileKind, Limits, kind_of};
use crate::{Progress, Tally};

/// One path component as written to disk: valid on Windows, macOS and Linux. The importer
/// applies the same function to link targets, so links keep pointing at the renamed files.
pub fn component(c: &str) -> String {
    let s: String = c.chars().map(|c| if matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '-' } else { c }).collect();
    let mut s: String = s.chars().take(200).collect();
    while s.ends_with(['.', ' ']) && s != "." && s != ".." {
        s.pop();
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4 && stem.as_bytes()[3].is_ascii_digit())
    {
        s.insert(0, '_');
    }
    s
}

/// The components of an entry name, or an error for a name that tries to leave the folder.
fn safe_parts(name: &str, limits: &Limits) -> Result<Vec<String>> {
    if name.contains('\0') || name.starts_with(['/', '\\']) || name.get(1..2) == Some(":") {
        bail!("el ZIP contiene una ruta absoluta ({name})");
    }
    let mut parts = Vec::new();
    for c in name.split(['/', '\\']) {
        match c {
            "" | "." => {}
            ".." => bail!("el ZIP contiene una ruta que sale de la carpeta ({name})"),
            c => parts.push(component(c)),
        }
    }
    if parts.len() > limits.max_depth {
        bail!("el ZIP tiene carpetas demasiado anidadas");
    }
    Ok(parts)
}

pub struct Stats {
    pub entries: usize,
    pub bytes: u64,
}

/// Extract `zip` into `dest` (which must exist and be empty).
pub fn extract(zip: &Path, dest: &Path, limits: &Limits, progress: &Progress, notes: &mut Tally, nesting: usize, stats: &mut Stats) -> Result<()> {
    let f = File::open(zip)?;
    let mut ar = zip::ZipArchive::new(f).map_err(|e| anyhow!("{}", tr!("store-import-err-bad-zip", error = e.to_string())))?;
    if stats.entries + ar.len() > limits.max_files {
        bail!("{}", tr!("store-import-err-zip-many", max = limits.max_files));
    }
    progress.stage("Descomprimiendo", ar.len());
    for i in 0..ar.len() {
        progress.check()?;
        let mut e = ar.by_index(i)?;
        let name = e.name()?.into_owned();
        let parts = safe_parts(&name, limits)?;
        if e.encrypted() {
            bail!("{}", tr!("store-import-err-zip-password"));
        }
        if e.is_symlink() {
            notes.add(&tr!("store-import-note-zip-symlinks"), Some(&name));
            continue;
        }
        if e.size() > limits.max_file_bytes {
            bail!("un archivo del ZIP es demasiado grande ({name})");
        }
        if parts.is_empty() {
            continue;
        }
        let mut p = dest.to_path_buf();
        for c in &parts {
            p.push(c);
        }
        if e.is_dir() {
            fs::create_dir_all(&p)?;
            continue;
        }
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = match OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(f) => f,
            Err(_) => {
                notes.add(&tr!("store-import-note-zip-dupes"), Some(&name));
                continue;
            }
        };
        let room = (limits.max_total_bytes - stats.bytes).min(limits.max_file_bytes);
        let n = std::io::copy(&mut (&mut e).take(room + 1), &mut out)?;
        if n > room {
            bail!("{}", tr!("store-import-err-zip-size", mib = limits.max_total_bytes / (1024 * 1024)));
        }
        stats.bytes += n;
        stats.entries += 1;
        progress.step();
    }
    drop(ar);
    if nesting + 1 < limits.max_zip_nesting {
        let inner: Vec<_> = fs::read_dir(dest)?
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()) && e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("zip")))
            .map(|e| e.path())
            .collect();
        for (n, p) in inner.into_iter().enumerate() {
            // The parts of a split export hold pieces of one tree: merge them into `dest`.
            let tmp = dest.join(format!(".folio-part-{n}.zip"));
            fs::rename(&p, &tmp)?;
            extract(&tmp, dest, limits, progress, notes, nesting + 1, stats)?;
            fs::remove_file(&tmp)?;
        }
    }
    Ok(())
}

/// The files of a ZIP as they would be extracted (path components as written to disk, and kind), without
/// extracting anything: the central directory's names, plus, read as a stream, those of the ZIPs at its top
/// (Notion's `…-Part-N.zip`). A single top folder is the root, as in the importer. Unreadable inner ZIPs add
/// nothing.
pub fn names(zip: &Path, limits: &Limits) -> Result<Vec<(Vec<String>, FileKind)>> {
    let mut ar = zip::ZipArchive::new(File::open(zip)?).map_err(|e| anyhow!("{}", tr!("store-import-err-bad-zip", error = e.to_string())))?;
    let mut out: Vec<Vec<String>> = Vec::new();
    let push = |name: &str, out: &mut Vec<Vec<String>>| -> Result<()> {
        if name.ends_with(['/', '\\']) {
            return Ok(());
        }
        if let Ok(p) = safe_parts(name, limits)
            && !p.is_empty()
        {
            out.push(p);
        }
        if out.len() > limits.max_files {
            bail!("{}", tr!("store-import-err-zip-many", max = limits.max_files));
        }
        Ok(())
    };
    let all: Vec<String> = ar.file_names().filter_map(|n| n.ok().map(|n| n.into_owned())).collect();
    for name in &all {
        let parts = safe_parts(name, limits).unwrap_or_default();
        if parts.len() == 1 && name.to_ascii_lowercase().ends_with(".zip") && limits.max_zip_nesting > 1 {
            let mut e = ar.by_name(name)?;
            while let Ok(Some(f)) = zip::read::read_zipfile_from_stream(&mut e) {
                let n = f.name().map(|n| n.into_owned()).unwrap_or_default();
                push(&n, &mut out)?;
            }
        } else {
            push(name, &mut out)?;
        }
    }
    let visible: Vec<&Vec<String>> = out.iter().filter(|p| !p[0].starts_with('.')).collect();
    if visible.first().is_some_and(|f| visible.iter().all(|p| p.len() > 1 && p[0] == f[0])) {
        out = out.into_iter().filter(|p| p.len() > 1).map(|p| p[1..].to_vec()).collect();
    }
    let mut out: Vec<_> = out
        .into_iter()
        .map(|p| {
            let k = kind_of(p.last().unwrap());
            (p, k)
        })
        .collect();
    crate::import::settle(&mut out, false);
    Ok(out)
}

/// Read up to `max` bytes of a file (error beyond).
pub fn read_limited(p: &Path, max: u64) -> Result<Vec<u8>> {
    let f = File::open(p)?;
    let mut v = Vec::new();
    f.take(max + 1).read_to_end(&mut v)?;
    if v.len() as u64 > max {
        bail!("demasiado grande");
    }
    Ok(v)
}
