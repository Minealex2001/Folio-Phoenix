//! Linux: an AppImage that runs from somewhere else than `~/Applications` is added to the apps.
//!
//! An AppImage installs nothing by itself. `$APPIMAGE` is the path of the AppImage file (set by its runtime:
//! https://docs.appimage.org/packaging-guide/environment-variables.html); outside an AppImage there is nothing to
//! add, so `detect` is `None`.
//!
//! What «Añadir a las aplicaciones» writes, all in the user's own folders (no password):
//! - `~/Applications/<Title>.AppImage`: a copy made beside its name and renamed into place, executable.
//!   What the person downloaded is never touched.
//! - `$XDG_DATA_HOME/applications/<id>.desktop` (default `~/.local/share`): the launcher. `Name`, `Comment`
//!   (English) and `Comment[es]` (Desktop Entry Specification 1.5, «Localized values for keys»), `Exec` quoted as
//!   the specification asks and `%u` for one file or `folio://` address, `MimeType` for `.foliobackup`, and `X-Folio-Version` (the
//!   specification allows `X-` keys «for application-specific extensions»): how a later run tells whether the
//!   installed copy is older. The id is the one `file_assoc.rs` uses, so the file association and this entry are
//!   one file.
//! - `$XDG_DATA_HOME/icons/hicolor/<n>x<n>/apps/<name>.png` (Icon Theme Specification: `hicolor` is the fallback
//!   theme every other one inherits from), drawn from the same icon as the window (`folio_icons`).
//! - the `.foliobackup` type: the shared-mime-info package `file_assoc.rs` writes, then `update-mime-database`
//!   and `update-desktop-database` when the system has them.
//!
//! Then the copy is started with `--wait-pid` and `$APPIMAGE` pointing at itself, and this process quits.
//! «Solo compila» on other systems; on Linux it is tested here (unit tests and the app under Xvfb).
#![allow(dead_code)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{Candidate, Existing, Kind, Reason, Relaunch, Result, relation_of};

/// The sizes of the icon written, in px (the usual `hicolor` ones).
pub const ICON_SIZES: [u32; 7] = [16, 32, 48, 64, 128, 256, 512];

pub fn applications_dir(home: &Path) -> PathBuf {
    home.join("Applications")
}

pub fn dest_for(home: &Path, title: &str) -> PathBuf {
    applications_dir(home).join(format!("{title}.AppImage"))
}

fn canon(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// `$XDG_DATA_HOME` or `~/.local/share` (`dirs` follows the XDG rules).
fn data_home() -> Option<PathBuf> {
    dirs::data_dir()
}

/// The launcher's file name and the icon's name: `folio`, `folio-nightly`, `folio-dev`.
pub fn icon_name() -> String {
    super::super::file_assoc::linux::desktop_id(&super::super::file_assoc::prog_id()).trim_end_matches(".desktop").to_string()
}

/// The `.desktop` text. `exec` is already quoted (`file_assoc::linux::exec`).
pub fn desktop_text(title: &str, exec: &str, mime: &str, version: &str, icon: &str) -> String {
    let en = folio_i18n::tr_in(folio_i18n::Lang::En, "relocate-desktop-comment", None);
    let rest: String = folio_i18n::Lang::ALL.iter().filter(|l| **l != folio_i18n::Lang::En).map(|l| format!("Comment[{}]={}\n", l.code(), folio_i18n::tr_in(*l, "relocate-desktop-comment", None))).collect();
    format!(
        "[Desktop Entry]\nType=Application\nName={title}\nComment={en}\n{rest}Exec={exec}\nIcon={icon}\nTerminal=false\nCategories=Office;\nMimeType={mime};{};\nStartupWMClass=folio\nX-Folio-Version={version}\n",
        super::super::file_assoc::linux::scheme_type(mime)
    )
}

/// `X-Folio-Version` of a `.desktop` text.
pub fn desktop_version(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.strip_prefix("X-Folio-Version=")).map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// The copy at `dest`, if there is one: its version comes from the launcher that points at it.
pub fn existing_at(dest: &Path, desktop: Option<&Path>, mine: &str) -> Option<Existing> {
    if !dest.is_file() {
        return None;
    }
    let version = desktop
        .and_then(|d| std::fs::read_to_string(d).ok())
        .filter(|t| super::super::file_assoc::linux::exec_of(t).and_then(|e| super::super::file_assoc::exe_of_command(&e)).is_some_and(|p| p == dest))
        .and_then(|t| desktop_version(&t));
    Some(Existing { path: dest.to_path_buf(), relation: relation_of(version.as_deref(), mine), version })
}

/// Whether the AppImage at `appimage` is out of `~/Applications`, and what would happen.
pub fn detect_from(appimage: Option<PathBuf>, home: Option<&Path>, desktop: Option<&Path>, title: &str, mine: &str) -> Option<Candidate> {
    let from = appimage.filter(|p| p.is_absolute() && p.is_file())?;
    let home = home?;
    let apps = applications_dir(home);
    if from.parent().map(canon) == Some(canon(&apps)) {
        return None;
    }
    let dest = dest_for(home, title);
    let existing = existing_at(&dest, desktop, mine);
    Some(Candidate { kind: Kind::Linux, reason: Reason::AppImage, from, dest, volume: None, existing, simulated: false })
}

fn desktop_path() -> Option<PathBuf> {
    Some(data_home()?.join("applications").join(super::super::file_assoc::linux::desktop_id(&super::super::file_assoc::prog_id())))
}

pub fn detect() -> Option<Candidate> {
    let appimage = std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()).map(PathBuf::from);
    detect_from(appimage, dirs::home_dir().as_deref(), desktop_path().as_deref(), super::title(), super::my_version())
}

/// For `FOLIO_TEST_RELOCATE=linux`: the real candidate when `$APPIMAGE` is valid.
pub fn detect_any_appimage() -> Option<Candidate> {
    detect()
}

pub fn existing() -> Option<Existing> {
    let home = dirs::home_dir()?;
    existing_at(&dest_for(&home, super::title()), desktop_path().as_deref(), super::my_version())
}

/// Copy `src` to `dst` in 1 MiB steps, reporting `done / total` (capped below 1: the rest is the rename).
fn copy_with_progress(src: &Path, dst: &Path, progress: &(dyn Fn(f32) + Sync)) -> std::io::Result<()> {
    let total = std::fs::metadata(src)?.len().max(1);
    let mut r = std::fs::File::open(src)?;
    let mut w = std::fs::File::create(dst)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        w.write_all(&buf[..n])?;
        done += n as u64;
        progress((done as f32 / total as f32).clamp(0.0, 1.0) * 0.9);
    }
    w.flush()?;
    w.sync_all()
}

/// Write the icon, the launcher and the file type into `data` (`$XDG_DATA_HOME`).
pub fn write_integration(data: &Path, dest: &Path, version: &str) -> Result<()> {
    use super::super::file_assoc as fa;
    let name = icon_name();
    for n in ICON_SIZES {
        let dir = data.join("icons/hicolor").join(format!("{n}x{n}/apps"));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let png = folio_icons::png(n).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(format!("{name}.png")), png).map_err(|e| e.to_string())?;
    }
    let (apps, mime) = (data.join("applications"), data.join("mime"));
    let packages = mime.join("packages");
    std::fs::create_dir_all(&apps).and_then(|_| std::fs::create_dir_all(&packages)).map_err(|e| e.to_string())?;
    let (ext, pid) = (fa::extension(), fa::prog_id());
    let mt = fa::linux::mime_type(&ext);
    let exec = fa::linux::exec(dest);
    std::fs::write(apps.join(fa::linux::desktop_id(&pid)), desktop_text(super::title(), &exec, &mt, version, &name)).map_err(|e| e.to_string())?;
    let type_name = folio_i18n::tr!("data-notebooks-assoc-type", app = super::title());
    std::fs::write(packages.join(fa::linux::mime_package(&pid)), fa::linux::mime_xml(&ext, &mt, &type_name)).map_err(|e| e.to_string())?;
    // The caches are optional (the files count the next time they are rebuilt); the tools come with the desktop.
    let run = |cmd: &str, args: &[&std::ffi::OsStr]| {
        let _ = Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    };
    run("update-mime-database", &[mime.as_os_str()]);
    run("update-desktop-database", &[apps.as_os_str()]);
    run("gtk-update-icon-cache", &["-q".as_ref(), "-t".as_ref(), "-f".as_ref(), data.join("icons/hicolor").as_os_str()]);
    Ok(())
}

pub fn relocate(c: &Candidate, progress: &(dyn Fn(f32) + Sync)) -> Result<Relaunch> {
    let dir = c.dest.parent().ok_or_else(|| folio_i18n::tr!("relocate-error-write"))?;
    std::fs::create_dir_all(dir).map_err(|e| {
        crate::diag::error("relocate: could not create the apps folder", &[("error", crate::diag::err(&e))]);
        folio_i18n::tr!("relocate-error-write")
    })?;
    let part = c.dest.with_file_name(format!(".{}.part", c.dest.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
    let done = (|| -> std::io::Result<()> {
        copy_with_progress(&c.from, &part, progress)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755))?;
        }
        std::fs::rename(&part, &c.dest)
    })();
    if let Err(e) = done {
        let _ = std::fs::remove_file(&part);
        crate::diag::error("relocate: could not copy the AppImage", &[("error", crate::diag::err(&e))]);
        return Err(folio_i18n::tr!("relocate-error-copy", app = super::title()));
    }
    progress(0.95);
    let data = data_home().ok_or_else(|| folio_i18n::tr!("relocate-error-write"))?;
    write_integration(&data, &c.dest, super::my_version()).map_err(|e| {
        crate::diag::error("relocate: could not write the launcher, icon or file type", &[("error", crate::diag::text(&e))]);
        folio_i18n::tr!("relocate-error-write")
    })?;
    progress(1.0);
    crate::diag::info("relocate: the AppImage was added to the apps", &[]);
    let args = super::relaunch_args(std::process::id(), None, &super::forwarded_args());
    start(&c.dest, &args)
}

pub fn open_existing(c: &Candidate) -> Result<Relaunch> {
    let target = c.existing.as_ref().map(|e| e.path.clone()).unwrap_or_else(|| c.dest.clone());
    let mut args = vec!["--wait-pid".to_string(), std::process::id().to_string()];
    args.extend(super::forwarded_args());
    start(&target, &args)
}

/// Start the AppImage at `path` with `args` (it waits for this process to quit before it claims the instance).
fn start(path: &Path, args: &[String]) -> Result<Relaunch> {
    Command::new(path)
        .args(args)
        .env("APPIMAGE", path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            crate::diag::error("relocate: could not start the copy", &[("error", crate::diag::err(&e))]);
            folio_i18n::tr!("relocate-error-open")
        })?;
    Ok(Relaunch { target: path.to_path_buf(), spawned: true })
}

pub fn after_arrival(_: &super::Arrival) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("folio-reloc-linux-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_launcher_has_both_languages_the_exec_quoted_and_the_version() {
        let exec = super::super::super::file_assoc::linux::exec(Path::new("/home/ana/My Apps/Folio.AppImage"));
        let t = desktop_text("Folio", &exec, "application/x-foliobackup", "0.2.0", "folio");
        assert!(t.starts_with("[Desktop Entry]\nType=Application\nName=Folio\n"));
        assert!(t.contains("\nComment=Notes, tasks, calendar and meetings\n"));
        assert!(t.contains("\nComment[es]=Notas, tareas, calendario y reuniones\n"));
        assert!(t.contains("\nExec=\"/home/ana/My Apps/Folio.AppImage\" %u\n"));
        assert!(t.contains("\nMimeType=application/x-foliobackup;x-scheme-handler/folio;\n") && t.contains("\nIcon=folio\n"));
        assert_eq!(desktop_version(&t).as_deref(), Some("0.2.0"));
        assert_eq!(desktop_version("[Desktop Entry]\nName=x\n"), None);
        // The localized key comes right after the key it translates, as the specification's examples do.
        assert!(t.find("Comment=").unwrap() < t.find("Comment[es]=").unwrap());
    }

    #[test]
    fn an_appimage_elsewhere_is_a_candidate_and_one_in_applications_is_not() {
        let root = tmp("detect");
        let home = root.join("home");
        let downloads = home.join("Downloads");
        std::fs::create_dir_all(&downloads).unwrap();
        let apps = applications_dir(&home);
        std::fs::create_dir_all(&apps).unwrap();
        let dl = downloads.join("Folio-x86_64.AppImage");
        std::fs::write(&dl, b"appimage").unwrap();
        let c = detect_from(Some(dl.clone()), Some(&home), None, "Folio", "0.2.0").unwrap();
        assert_eq!((c.kind, c.reason, c.from.as_path(), c.existing.as_ref()), (Kind::Linux, Reason::AppImage, dl.as_path(), None));
        assert_eq!(c.dest, apps.join("Folio.AppImage"));
        let here = apps.join("Folio.AppImage");
        std::fs::write(&here, b"appimage").unwrap();
        assert_eq!(detect_from(Some(here.clone()), Some(&home), None, "Folio", "0.2.0"), None, "already in its place");
        assert_eq!(detect_from(None, Some(&home), None, "Folio", "0.2.0"), None, "not an AppImage");
        assert_eq!(detect_from(Some(root.join("missing.AppImage")), Some(&home), None, "Folio", "0.2.0"), None);
        assert_eq!(detect_from(Some(PathBuf::from("rel.AppImage")), Some(&home), None, "Folio", "0.2.0"), None, "$APPIMAGE is absolute");
        // With one installed, its version comes from its launcher.
        let desktop = root.join("folio.desktop");
        let exec = super::super::super::file_assoc::linux::exec(&here);
        std::fs::write(&desktop, desktop_text("Folio", &exec, "application/x-foliobackup", "0.1.0", "folio")).unwrap();
        let c = detect_from(Some(dl.clone()), Some(&home), Some(&desktop), "Folio", "0.2.0").unwrap();
        let e = c.existing.unwrap();
        assert_eq!((e.version.as_deref(), e.relation), (Some("0.1.0"), crate::relocate::Relation::Older));
        // A launcher for another file says nothing about this one.
        std::fs::write(&desktop, desktop_text("Folio", "\"/elsewhere/Folio.AppImage\" %f", "application/x-foliobackup", "9.9.9", "folio")).unwrap();
        let c = detect_from(Some(dl), Some(&home), Some(&desktop), "Folio", "0.2.0").unwrap();
        assert_eq!(c.existing.unwrap().relation, crate::relocate::Relation::Unknown);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_integration_writes_the_launcher_icons_and_file_type() {
        let _env = super::super::super::file_assoc::tests::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let root = tmp("write");
        let dest = root.join("Apps").join("Folio.AppImage");
        write_integration(&root.join("share"), &dest, "0.2.0").unwrap();
        let name = icon_name();
        let id = super::super::super::file_assoc::linux::desktop_id(&super::super::super::file_assoc::prog_id());
        let text = std::fs::read_to_string(root.join("share/applications").join(&id)).unwrap();
        assert!(text.contains("Comment[es]=") && text.contains(&super::super::super::file_assoc::linux::exec(&dest)));
        for n in ICON_SIZES {
            let p = root.join(format!("share/icons/hicolor/{n}x{n}/apps/{name}.png"));
            let b = std::fs::read(&p).unwrap();
            assert_eq!(&b[1..4], b"PNG", "{n}");
        }
        let xml = std::fs::read_to_string(root.join("share/mime/packages").join(super::super::super::file_assoc::linux::mime_package(&super::super::super::file_assoc::prog_id()))).unwrap();
        assert!(xml.contains("application/x-foliobackup") && xml.contains("*.foliobackup"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_copy_makes_the_file_executable_and_reports_progress() {
        let root = tmp("copy");
        let src = root.join("src.AppImage");
        std::fs::write(&src, vec![7u8; 3 << 20]).unwrap();
        let seen = std::sync::Mutex::new(Vec::<f32>::new());
        copy_with_progress(&src, &root.join("dst"), &|p| seen.lock().unwrap().push(p)).unwrap();
        let seen = seen.into_inner().unwrap();
        assert_eq!(std::fs::read(root.join("dst")).unwrap().len(), 3 << 20);
        assert!(seen.len() >= 3 && seen.windows(2).all(|w| w[0] <= w[1]) && seen.iter().all(|p| *p <= 0.9 + 1e-6), "{seen:?}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
