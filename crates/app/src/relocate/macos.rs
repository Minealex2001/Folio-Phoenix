//! macOS: Folio opened from a disk image, from Descargas or from a path macOS made up goes to Applications.
//!
//! The logic is plain std (paths, text, `ditto` and `hdiutil` as programs), so it is compiled and tested on every
//! system; only the pieces that need macOS to mean anything (`detect`'s use of the running bundle, `ditto`,
//! `hdiutil`, `open`) are reached from `relocate.rs` on macOS alone. Without a Mac to try it on, this is
//! «solo compila» + tested pure parts (`docs/INSTALADOR.md`).
//!
//! - Where from: `/Volumes/<disk>/Folio.app` (the DMG), `…/AppTranslocation/<uuid>/d/Folio.app` (Gatekeeper's path
//!   randomization of a quarantined app that was not moved by its user) or `~/Downloads/Folio.app`.
//! - Where to: `/Applications/<Title>.app` when the user may write there (every administrator may: the folder is
//!   group-writable by `admin`), else `~/Applications`. An installed copy of this same app (same
//!   `CFBundleIdentifier`) is replaced where it is.
//! - How: `/usr/bin/ditto <app> <hidden sibling>` (copies the bundle with its resource forks, permissions and
//!   extended attributes, `ditto(1)`), then the updater's atomic swap (`renamex_np(RENAME_SWAP)`,
//!   `folio_update::apply::swap_dirs`), then the old one is removed. The copy is never half-installed: the real
//!   name only ever holds a whole bundle.
//! - Then: `open <app> --args --wait-pid <pid> --relocated --eject <disk>`; this process quits; the new one waits for
//!   it, shows «Listo» and runs `/usr/bin/hdiutil detach <disk>` (`hdiutil(1)`: «detach» unmounts and ejects an
//!   image given its mount point) in the background; a refusal (a busy disk) is only logged.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{Candidate, Existing, Kind, Reason, Relaunch, Result, relation_of};

/// The Applications folders, in the order they are looked at: the system's first.
pub fn application_roots(home: Option<&Path>) -> Vec<PathBuf> {
    let mut v = vec![PathBuf::from("/Applications")];
    if let Some(h) = home {
        v.push(h.join("Applications"));
    }
    v
}

/// `…/Folio.app` from the executable inside it (`…/Folio.app/Contents/MacOS/folio`).
pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    (macos.file_name()? == "MacOS" && contents.file_name()? == "Contents" && app.extension()? == "app").then(|| app.to_path_buf())
}

/// Why the bundle at `app` is out of its place (see the module's notes); `None` when it is in a good one.
pub fn reason_of(app: &Path, home: Option<&Path>) -> Option<Reason> {
    let text = app.to_string_lossy();
    if text.contains("/AppTranslocation/") {
        return Some(Reason::Translocated);
    }
    if let Some(rest) = text.strip_prefix("/Volumes/") {
        // `/Volumes/<disk>/Applications/…` is another disk's Applications folder, chosen by the user: in its place.
        let mut parts = rest.split('/');
        let _disk = parts.next();
        return if parts.next() == Some("Applications") { None } else { Some(Reason::Volume) };
    }
    if home.is_some_and(|h| app.starts_with(h.join("Downloads"))) {
        return Some(Reason::Downloads);
    }
    None
}

/// `/Volumes/<disk>` of a path on a mounted disk.
pub fn volume_of(app: &Path) -> Option<PathBuf> {
    let rest = app.to_string_lossy().strip_prefix("/Volumes/")?.to_string();
    let disk = rest.split('/').next().filter(|d| !d.is_empty())?;
    Some(PathBuf::from("/Volumes").join(disk))
}

/// `CFBundleShortVersionString` and `CFBundleIdentifier` of an `Info.plist` in XML form (what
/// `tools/macos/bundle.sh` writes).
pub fn plist_value(text: &str, key: &str) -> Option<String> {
    let after = text.split(&format!("<key>{key}</key>")).nth(1)?;
    let s = after.trim_start().strip_prefix("<string>")?.split("</string>").next()?;
    Some(s.trim().to_string())
}

/// An installed copy of this app: `<root>/<title>.app` whose bundle id is `bundle_id`.
pub fn existing_in(roots: &[PathBuf], title: &str, bundle_id: &str, mine: &str) -> Option<Existing> {
    roots.iter().find_map(|root| {
        let path = root.join(format!("{title}.app"));
        let plist = std::fs::read_to_string(path.join("Contents/Info.plist")).ok()?;
        (plist_value(&plist, "CFBundleIdentifier")? == bundle_id).then(|| {
            let version = plist_value(&plist, "CFBundleShortVersionString");
            Existing { relation: relation_of(version.as_deref(), mine), path, version }
        })
    })
}

/// Where the copy goes: where the installed one is, else `/Applications` when it is writable, else `~/Applications`.
pub fn pick_dest(title: &str, existing: Option<&Existing>, home: Option<&Path>, writable: &dyn Fn(&Path) -> bool) -> PathBuf {
    if let Some(e) = existing {
        return e.path.clone();
    }
    let apps = Path::new("/Applications");
    let root = if writable(apps) { apps.to_path_buf() } else { home.map(|h| h.join("Applications")).unwrap_or_else(|| apps.to_path_buf()) };
    root.join(format!("{title}.app"))
}

#[cfg(unix)]
fn writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
    // SAFETY: a null-terminated path; access(2) only reads the permissions.
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

#[cfg(not(unix))]
fn writable(dir: &Path) -> bool {
    std::fs::metadata(dir).map(|m| !m.permissions().readonly()).unwrap_or(false)
}

pub fn detect() -> Option<Candidate> {
    let exe = std::env::current_exe().ok()?;
    let app = bundle_of(&exe)?;
    let home = dirs::home_dir();
    let reason = reason_of(&app, home.as_deref())?;
    let id = folio_update::identity();
    let existing = existing_in(&application_roots(home.as_deref()), id.display_name, id.bundle_id, super::my_version());
    let dest = pick_dest(id.display_name, existing.as_ref(), home.as_deref(), &writable);
    Some(Candidate { kind: Kind::Mac, reason, volume: volume_of(&app), from: app, dest, existing, simulated: false })
}

pub fn existing() -> Option<Existing> {
    let home = dirs::home_dir();
    let id = folio_update::identity();
    existing_in(&application_roots(home.as_deref()), id.display_name, id.bundle_id, super::my_version())
}

/// The hidden sibling the copy is made in (same folder, so the swap is one step on one volume).
pub fn staging_path(dest: &Path) -> PathBuf {
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Folio.app".into());
    dest.with_file_name(format!(".{name}.folio-new"))
}

/// Total size of the files under `p` (for the progress: `ditto` says nothing while it works).
pub fn dir_size(p: &Path) -> u64 {
    let Ok(md) = std::fs::symlink_metadata(p) else { return 0 };
    if md.is_dir() {
        std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| dir_size(&e.path())).sum()).unwrap_or(0)
    } else {
        md.len()
    }
}

/// Put the bundle `src` at `dest` in one step: `copy` makes it beside `dest`, then it takes `dest`'s place (an
/// installed one is swapped out and removed). Whatever fails, `dest` is either the old bundle or the new one,
/// never a half; the hidden copy is removed.
pub fn install_bundle(src: &Path, dest: &Path, copy: &dyn Fn(&Path, &Path) -> Result<()>) -> Result<()> {
    let stage = staging_path(dest);
    if stage.exists() {
        let _ = std::fs::remove_dir_all(&stage);
    }
    let result = (|| {
        copy(src, &stage)?;
        if dest.exists() {
            folio_update::apply::swap_dirs(&stage, dest).map_err(|e| e.to_string())?;
            // `stage` now holds what was installed before.
            std::fs::remove_dir_all(&stage).map_err(|e| e.to_string())
        } else {
            std::fs::rename(&stage, dest).map_err(|e| e.to_string())
        }
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&stage);
    }
    result
}

/// `ditto <src> <dst>` with progress by the size that has appeared.
fn ditto(src: &Path, dst: &Path, progress: &(dyn Fn(f32) + Sync)) -> Result<()> {
    let total = dir_size(src).max(1);
    let mut child = Command::new("/usr/bin/ditto")
        .arg(src)
        .arg(dst)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ditto: {e}"))?;
    loop {
        match child.try_wait() {
            Ok(Some(st)) if st.success() => return Ok(()),
            Ok(Some(st)) => {
                let mut err = String::new();
                if let Some(mut e) = child.stderr.take() {
                    use std::io::Read;
                    let _ = e.read_to_string(&mut err);
                }
                return Err(format!("ditto exited with {st}: {}", err.trim()));
            }
            Ok(None) => {
                progress((dir_size(dst) as f32 / total as f32).clamp(0.0, 0.98));
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => return Err(format!("ditto: {e}")),
        }
    }
}

pub fn relocate(c: &Candidate, progress: &(dyn Fn(f32) + Sync)) -> Result<Relaunch> {
    let parent = c.dest.parent().ok_or_else(|| folio_i18n::tr!("relocate-error-write"))?;
    if !writable(parent) {
        return Err(folio_i18n::tr!("relocate-error-write"));
    }
    install_bundle(&c.from, &c.dest, &|s, d| ditto(s, d, progress)).map_err(|e| {
        crate::diag::error("relocate: could not copy the app to Applications", &[("error", crate::diag::text(&e))]);
        folio_i18n::tr!("relocate-error-copy", app = super::title())
    })?;
    progress(1.0);
    crate::diag::info("relocate: the app is in Applications", &[]);
    open(&c.dest, c.volume.as_deref())
}

pub fn open_existing(c: &Candidate) -> Result<Relaunch> {
    let target = c.existing.as_ref().map(|e| e.path.clone()).unwrap_or_else(|| c.dest.clone());
    open(&target, c.volume.as_deref())
}

/// Open the bundle at `app` once this process is gone (`open <app> --args …`; it returns at once).
fn open(app: &Path, volume: Option<&Path>) -> Result<Relaunch> {
    let args = super::relaunch_args(std::process::id(), volume, &super::forwarded_args());
    Command::new("/usr/bin/open")
        .arg(app)
        .arg("--args")
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            crate::diag::error("relocate: could not open the copy in Applications", &[("error", crate::diag::err(&e))]);
            folio_i18n::tr!("relocate-error-open")
        })?;
    Ok(Relaunch { target: app.to_path_buf(), spawned: true })
}

/// The new copy ejects the disk the old one ran from, a few times (the disk is busy until the old process is gone).
pub fn after_arrival(a: &super::Arrival) {
    let Some(vol) = a.eject.clone() else { return };
    std::thread::Builder::new()
        .name("folio-eject".into())
        .spawn(move || {
            for attempt in 1u32..=6 {
                let ok = Command::new("/usr/bin/hdiutil")
                    .arg("detach")
                    .arg(&vol)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
                if ok {
                    crate::diag::info("relocate: the disk image was ejected", &[("attempt", attempt.into())]);
                    return;
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            crate::diag::warn("relocate: could not eject the disk image, it stays mounted", &[]);
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("folio-reloc-mac-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn paths_that_are_out_of_place() {
        let home = Path::new("/Users/ana");
        let r = |p: &str| reason_of(Path::new(p), Some(home));
        assert_eq!(r("/Volumes/Folio/Folio.app"), Some(Reason::Volume));
        assert_eq!(r("/Volumes/Folio 0.2.0/Folio.app"), Some(Reason::Volume));
        assert_eq!(r("/private/var/folders/zz/abc/T/AppTranslocation/6F1E-77/d/Folio.app"), Some(Reason::Translocated));
        assert_eq!(r("/Users/ana/Downloads/Folio.app"), Some(Reason::Downloads));
        assert_eq!(r("/Users/ana/Downloads/Folio 2/Folio.app"), Some(Reason::Downloads));
        assert_eq!(r("/Applications/Folio.app"), None);
        assert_eq!(r("/Users/ana/Applications/Folio.app"), None);
        assert_eq!(r("/Volumes/Datos/Applications/Folio.app"), None, "another disk's Applications folder");
        assert_eq!(r("/Users/ana/Desktop/Folio.app"), None, "not one of the three places");
        assert_eq!(reason_of(Path::new("/Users/ana/Downloads/Folio.app"), None), None);
        assert_eq!(volume_of(Path::new("/Volumes/Folio/Folio.app")), Some(PathBuf::from("/Volumes/Folio")));
        assert_eq!(volume_of(Path::new("/Applications/Folio.app")), None);
    }

    #[test]
    fn the_bundle_is_found_from_the_executable() {
        assert_eq!(bundle_of(Path::new("/Volumes/Folio/Folio.app/Contents/MacOS/folio")), Some(PathBuf::from("/Volumes/Folio/Folio.app")));
        assert_eq!(bundle_of(Path::new("/Users/x/target/debug/folio")), None);
        assert_eq!(bundle_of(Path::new("/a/Folio.app/Contents/Resources/folio")), None);
    }

    #[test]
    fn the_installed_copy_is_read_from_its_plist_and_must_be_this_app() {
        let root = tmp("existing");
        let plist = |id: &str, v: &str| format!("<plist><dict><key>CFBundleIdentifier</key>\n<string>{id}</string><key>CFBundleShortVersionString</key><string>{v}</string></dict></plist>");
        let app = root.join("Folio.app/Contents");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("Info.plist"), plist("app.folio", "0.1.0")).unwrap();
        let roots = vec![root.clone()];
        let e = existing_in(&roots, "Folio", "app.folio", "0.2.0").unwrap();
        assert_eq!((e.version.as_deref(), e.relation), (Some("0.1.0"), crate::relocate::Relation::Older));
        assert_eq!(e.path, root.join("Folio.app"));
        assert_eq!(existing_in(&roots, "Folio", "app.folio.nightly", "0.2.0"), None, "another app with the same name is not ours");
        assert_eq!(existing_in(&roots, "Folio Nightly", "app.folio.nightly", "0.2.0"), None);
        assert_eq!(existing_in(&roots, "Folio", "app.folio", "0.1.0").unwrap().relation, crate::relocate::Relation::Same);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_destination_is_applications_or_the_users_own() {
        let home = Some(Path::new("/Users/ana"));
        assert_eq!(pick_dest("Folio", None, home, &|_| true), PathBuf::from("/Applications/Folio.app"));
        assert_eq!(pick_dest("Folio", None, home, &|_| false), PathBuf::from("/Users/ana/Applications/Folio.app"));
        let e = Existing { path: PathBuf::from("/Users/ana/Applications/Folio.app"), version: None, relation: crate::relocate::Relation::Unknown };
        assert_eq!(pick_dest("Folio", Some(&e), home, &|_| true), e.path, "an installed copy is replaced where it is");
        assert_eq!(staging_path(Path::new("/Applications/Folio.app")), PathBuf::from("/Applications/.Folio.app.folio-new"));
    }

    /// The swap itself, with a plain recursive copy in place of `ditto` (the swap works on Linux too).
    #[cfg(unix)]
    #[test]
    fn an_older_bundle_is_swapped_for_the_new_one_in_one_step() {
        let root = tmp("swap");
        let write = |p: &Path, text: &str| {
            std::fs::create_dir_all(p.join("Contents")).unwrap();
            std::fs::write(p.join("Contents/marker"), text).unwrap();
        };
        let src = root.join("disk/Folio.app");
        write(&src, "new");
        let dest = root.join("apps/Folio.app");
        write(&dest, "old");
        let cp = |s: &Path, d: &Path| -> Result<()> {
            let st = Command::new("cp").arg("-R").arg(s).arg(d).status().map_err(|e| e.to_string())?;
            st.success().then_some(()).ok_or_else(|| "cp failed".to_string())
        };
        install_bundle(&src, &dest, &cp).unwrap();
        assert_eq!(std::fs::read_to_string(dest.join("Contents/marker")).unwrap(), "new");
        assert!(!staging_path(&dest).exists(), "the old one is gone with the staging folder");
        assert_eq!(std::fs::read_to_string(src.join("Contents/marker")).unwrap(), "new", "what the person downloaded is untouched");

        // A copy that fails leaves what is installed alone and cleans up.
        write(&dest, "keep");
        let bad = |_: &Path, d: &Path| -> Result<()> {
            std::fs::create_dir_all(d).unwrap();
            Err("disk full".into())
        };
        assert!(install_bundle(&src, &dest, &bad).is_err());
        assert_eq!(std::fs::read_to_string(dest.join("Contents/marker")).unwrap(), "keep");
        assert!(!staging_path(&dest).exists());

        // No installed copy: it is just renamed into place.
        let fresh = root.join("apps/Fresh.app");
        install_bundle(&src, &fresh, &cp).unwrap();
        assert_eq!(std::fs::read_to_string(fresh.join("Contents/marker")).unwrap(), "new");
        assert!(dir_size(&fresh) > 0);
        let _ = std::fs::remove_dir_all(&root);
    }
}
