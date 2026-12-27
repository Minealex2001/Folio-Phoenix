//! Applying a verified download. The file is hashed again right before it is used, and on Windows
//! it stays open without write sharing from that check until the installer has started, so it
//! cannot be swapped in between.
//!
//! - Windows: Folio's own installer (`crates/setup`, docs/INSTALADOR.md) runs silently for this user
//!   with `--silent --relaunch`: it asks the running Folio to quit (`folio --quit-running`), copies the
//!   new files and starts `folio.exe --updated` when it is done. Folio quits. The installer also
//!   understands the options of the Inno Setup one that earlier versions sent
//!   (`/VERYSILENT … /FOLIORELAUNCH=1`), so an old Folio can update to a build made with it.
//! - macOS: the new `Folio.app` (a ZIP in the index) is unpacked next to the running one, its bundle
//!   id checked, and the two folders swapped in one step (`renamex_np(RENAME_SWAP)`); the old one is
//!   deleted and Folio starts again once this process has exited.
//! - Linux: the new AppImage is copied (and hashed while copying) next to the running one (`$APPIMAGE`,
//!   https://docs.appimage.org/packaging-guide/environment-variables.html) and renamed over it.
//!
//! «Install apart» (Nightly from Folio, or Folio from Nightly) never replaces this app: Windows runs
//! the other installer with its normal window; macOS puts `Folio Nightly.app` next to `Folio.app`;
//! Linux puts the other AppImage next to this one; and the other app is started.

use folio_i18n::tr;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::channel::{Identity, identity_of};
use crate::download::{VerifiedFile, hex};
use crate::error::{Result, UpdateError};
use crate::state::Target;

/// How this copy of Folio was installed, i.e. whether and how it can replace itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallKind {
    /// Installed by Folio's installer (`install.json` and `uninstall.exe` sit next to `folio.exe`) or by the
    /// Inno Setup one that came before it (`unins000.exe`).
    WindowsInstaller { app_dir: PathBuf },
    /// Running from inside a `.app` bundle.
    MacBundle { app: PathBuf },
    /// Running as an AppImage.
    AppImage { path: PathBuf },
    /// Anything else (a build folder, a copied exe…): no self-update, with the reason.
    Unsupported(String),
}

/// What happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Applied {
    /// The new version takes over: quit Folio now (it starts again by itself).
    QuitNow,
    /// The other app was installed apart and started; this one goes on.
    SideInstalled(PathBuf),
}

/// Detect how this process was installed.
pub fn detect_install() -> InstallKind {
    if crate::store::packaged() {
        return InstallKind::Unsupported(tr!("store-update-why-store"));
    }
    let Ok(exe) = std::env::current_exe() else { return InstallKind::Unsupported(tr!("store-update-why-unknown-exe")) };
    detect_install_from(&exe, std::env::var_os("APPIMAGE").map(PathBuf::from))
}

/// Whether `dir` (the folder of `folio.exe`) was made by an installer: Folio's own leaves `install.json` and
/// `uninstall.exe` (docs/INSTALADOR.md); the Inno Setup one of earlier versions left `unins000.exe`.
pub fn is_installer_dir(dir: &Path) -> bool {
    (dir.join("install.json").is_file() && dir.join("uninstall.exe").is_file()) || dir.join("unins000.exe").is_file()
}

pub fn detect_install_from(exe: &Path, appimage: Option<PathBuf>) -> InstallKind {
    if cfg!(windows) {
        let dir = exe.parent().unwrap_or(Path::new("."));
        return if is_installer_dir(dir) {
            InstallKind::WindowsInstaller { app_dir: dir.to_path_buf() }
        } else {
            InstallKind::Unsupported(tr!("store-update-why-not-installer"))
        };
    }
    if cfg!(target_os = "macos") {
        // …/Folio.app/Contents/MacOS/folio
        let app = exe.parent().and_then(Path::parent).and_then(Path::parent);
        return match app {
            Some(a) if a.extension().is_some_and(|e| e == "app") && exe.parent().is_some_and(|p| p.ends_with("Contents/MacOS")) => {
                InstallKind::MacBundle { app: a.to_path_buf() }
            }
            _ => InstallKind::Unsupported(tr!("store-update-why-not-bundle")),
        };
    }
    match appimage {
        Some(p) if p.is_absolute() && p.is_file() => InstallKind::AppImage { path: p },
        _ => InstallKind::Unsupported(tr!("store-update-why-not-appimage")),
    }
}

/// Apply `file` (verified against `target`) for this installation.
pub fn apply(file: &VerifiedFile, target: &Target, me: &Identity, kind: &InstallKind) -> Result<Applied> {
    let other = identity_of(target.channel.edition());
    let side = target.side_install;
    match kind {
        InstallKind::Unsupported(why) => Err(UpdateError::NotInstalled(why.clone())),
        #[cfg(windows)]
        InstallKind::WindowsInstaller { .. } => windows::run_installer(file, side),
        #[cfg(not(windows))]
        InstallKind::WindowsInstaller { .. } => Err(UpdateError::NotInstalled(tr!("store-update-apply-wrong-os-installer"))),
        InstallKind::MacBundle { app } => {
            let parent = app.parent().ok_or_else(|| UpdateError::Apply(tr!("store-update-apply-no-app-folder")))?;
            if side {
                let dest = parent.join(format!("{}.app", other.display_name));
                install_app_zip(file, &dest, other.bundle_id)?;
                launch_now(&dest)?;
                Ok(Applied::SideInstalled(dest))
            } else {
                install_app_zip(file, app, me.bundle_id)?;
                relaunch_after_exit(app)?;
                Ok(Applied::QuitNow)
            }
        }
        InstallKind::AppImage { path } => {
            let dir = path.parent().ok_or_else(|| UpdateError::Apply(tr!("store-update-apply-no-appimage-folder")))?;
            if side {
                let name = format!("{}-{}.AppImage", other.display_name.replace(' ', "-"), std::env::consts::ARCH);
                let dest = dir.join(name);
                replace_file(file, &dest)?;
                launch_now(&dest)?;
                Ok(Applied::SideInstalled(dest))
            } else {
                replace_file(file, path)?;
                relaunch_after_exit(path)?;
                Ok(Applied::QuitNow)
            }
        }
    }
}

/// Copy `file` to a temporary name beside `dest`, hashing what is written; if it is the verified
/// file, make it executable and rename it over `dest` (atomic on the same file system).
pub fn replace_file(file: &VerifiedFile, dest: &Path) -> Result<()> {
    let dir = dest.parent().ok_or_else(|| UpdateError::Apply(tr!("store-update-apply-no-dest-folder")))?;
    let tmp = dir.join(format!(".folio-update-{}.tmp", std::process::id()));
    let r = (|| -> Result<()> {
        let mut from = File::open(&file.path)?;
        let mut to = File::create(&tmp).map_err(|e| UpdateError::Apply(tr!("store-update-apply-cannot-write-dir", path = dir.display().to_string(), error = e.to_string())))?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 256 * 1024];
        let mut n = 0u64;
        loop {
            let k = from.read(&mut buf)?;
            if k == 0 {
                break;
            }
            h.update(&buf[..k]);
            to.write_all(&buf[..k])?;
            n += k as u64;
        }
        to.sync_all()?;
        drop(to);
        if n != file.size {
            return Err(UpdateError::WrongSize { expected: file.size, got: n });
        }
        if hex(&h.finalize()) != file.sha256 {
            return Err(UpdateError::HashMismatch);
        }
        set_executable(&tmp)?;
        fs::rename(&tmp, dest).map_err(|e| UpdateError::Apply(tr!("store-update-apply-cannot-replace", path = dest.display().to_string(), error = e.to_string())))?;
        Ok(())
    })();
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

#[cfg(unix)]
fn set_executable(p: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(p, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_executable(_: &Path) -> Result<()> {
    Ok(())
}

/// Unpack the `.app` in `file` (a ZIP holding `<Name>.app/…`, as `ditto -c -k --keepParent` makes it)
/// next to `dest`, check its bundle id, and swap it into `dest` in one step (or rename if `dest` is
/// not there yet). The old bundle is removed afterwards.
pub fn install_app_zip(file: &VerifiedFile, dest: &Path, bundle_id: &str) -> Result<()> {
    let parent = dest.parent().ok_or_else(|| UpdateError::Apply(tr!("store-update-apply-no-dest-folder")))?;
    let work = parent.join(format!(".folio-update-{}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| UpdateError::Apply(tr!("store-update-apply-cannot-write", path = parent.display().to_string(), error = e.to_string())))?;
    let r = (|| -> Result<()> {
        let app = extract_app_zip(file, &work)?;
        let found = bundle_id_of(&app)?;
        if found != bundle_id {
            return Err(UpdateError::Apply(tr!("store-update-apply-wrong-bundle", found = found.to_string(), expected = bundle_id.to_string())));
        }
        if !app.join("Contents/MacOS/folio").is_file() {
            return Err(UpdateError::Apply(tr!("store-update-apply-no-program")));
        }
        if dest.exists() {
            swap_dirs(&app, dest)?;
            // `app` now holds the old bundle.
        } else {
            fs::rename(&app, dest)?;
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&work);
    r
}

/// Unpack the ZIP into `into` (checking the hash of the archive as it is read first) and return the
/// single top-level `.app` folder.
pub fn extract_app_zip(file: &VerifiedFile, into: &Path) -> Result<PathBuf> {
    let f = File::open(&file.path)?;
    crate::download::reverify(&file.path, file.size, &file.sha256)?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| UpdateError::Apply(tr!("store-update-apply-zip-unreadable", error = e.to_string())))?;
    let mut top: Option<String> = None;
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| UpdateError::Apply(tr!("store-update-apply-zip-error", error = e.to_string())))?;
        let name = e.name().map(|n| n.into_owned()).map_err(|e| UpdateError::Apply(tr!("store-update-apply-zip-error", error = e.to_string())))?;
        // Skip the AppleDouble entries ditto adds for extended attributes.
        if name.starts_with("__MACOSX/") {
            continue;
        }
        let rel = e.enclosed_name().ok_or_else(|| UpdateError::Apply(tr!("store-update-apply-zip-bad-path", name = name.as_str())))?;
        let first = rel.components().next().and_then(|c| c.as_os_str().to_str()).unwrap_or("").to_string();
        if !first.ends_with(".app") {
            return Err(UpdateError::Apply(tr!("store-update-apply-zip-not-one-app", name = name.as_str())));
        }
        match &top {
            None => top = Some(first),
            Some(t) if *t != first => return Err(UpdateError::Apply(tr!("store-update-apply-many-apps"))),
            _ => {}
        }
        let out = into.join(&rel);
        let mode = e.unix_mode().unwrap_or(0o644);
        if e.is_dir() {
            fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(p) = out.parent() {
            fs::create_dir_all(p)?;
        }
        if mode & 0o170000 == 0o120000 {
            // A symlink: its target must stay inside the bundle.
            let mut target = String::new();
            e.read_to_string(&mut target)?;
            let resolved = out.parent().unwrap_or(into).join(&target);
            let norm = normalise(&resolved);
            if Path::new(&target).is_absolute() || !norm.starts_with(normalise(&into.join(top.as_deref().unwrap_or("")))) {
                return Err(UpdateError::Apply(tr!("store-update-apply-zip-bad-link", name = name.as_str())));
            }
            symlink(&target, &out)?;
            continue;
        }
        let mut w = File::create(&out)?;
        std::io::copy(&mut e, &mut w)?;
        w.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&out, fs::Permissions::from_mode(mode & 0o777))?;
        }
    }
    let top = top.ok_or_else(|| UpdateError::Apply(tr!("store-update-apply-empty-zip")))?;
    Ok(into.join(top))
}

fn normalise(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

#[cfg(unix)]
fn symlink(target: &str, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, at)
}

#[cfg(not(unix))]
fn symlink(_: &str, _: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other("symlinks are only expected in Folio.app"))
}

/// `CFBundleIdentifier` of a bundle's XML `Info.plist` (what `tools/macos/bundle.sh` writes).
pub fn bundle_id_of(app: &Path) -> Result<String> {
    let text = fs::read_to_string(app.join("Contents/Info.plist")).map_err(|e| UpdateError::Apply(format!("Info.plist: {e}")))?;
    let after = text.split("<key>CFBundleIdentifier</key>").nth(1).ok_or_else(|| UpdateError::Apply(tr!("store-update-apply-plist-no-id")))?;
    let s = after.trim_start().strip_prefix("<string>").and_then(|r| r.split("</string>").next());
    s.map(|s| s.trim().to_string()).ok_or_else(|| UpdateError::Apply(tr!("store-update-apply-plist-no-id")))
}

/// Exchange two paths in one step: `renamex_np(RENAME_SWAP)` on macOS
/// (https://keith.github.io/xcode-man-pages/rename.2.html), `renameat2(RENAME_EXCHANGE)` on Linux
/// (https://man7.org/linux/man-pages/man2/rename.2.html).
pub fn swap_dirs(a: &Path, b: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let ca = CString::new(a.as_os_str().as_bytes()).map_err(|_| UpdateError::Apply(tr!("store-update-apply-path")))?;
        let cb = CString::new(b.as_os_str().as_bytes()).map_err(|_| UpdateError::Apply(tr!("store-update-apply-path")))?;
        #[cfg(target_os = "macos")]
        let rc = unsafe { libc::renamex_np(ca.as_ptr(), cb.as_ptr(), libc::RENAME_SWAP) };
        #[cfg(target_os = "linux")]
        let rc = unsafe { libc::renameat2(libc::AT_FDCWD, ca.as_ptr(), libc::AT_FDCWD, cb.as_ptr(), libc::RENAME_EXCHANGE) };
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        let rc: i32 = {
            let _ = (&ca, &cb);
            -1
        };
        if rc != 0 {
            return Err(UpdateError::Apply(tr!("store-update-apply-swap-failed", path = b.display().to_string(), error = std::io::Error::last_os_error().to_string())));
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b);
        Err(UpdateError::Apply(tr!("store-update-apply-swap-unsupported")))
    }
}

/// Start `path` (an AppImage or a `.app`) once this process has exited, with `--updated`.
#[cfg(unix)]
fn relaunch_after_exit(path: &Path) -> Result<()> {
    use std::process::{Command, Stdio};
    let launch = if cfg!(target_os = "macos") { r#"exec /usr/bin/open "$2" --args --updated"# } else { r#"exec "$2" --updated"# };
    let script = format!(r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; {launch}"#);
    Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .arg("folio-relaunch")
        .arg(std::process::id().to_string())
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            folio_log::error("update: could not prepare the restart", &[("error", folio_log::err(&e))]);
            UpdateError::Apply(tr!("store-update-apply-restart-prepare", error = e.to_string()))
        })?;
    folio_log::info("update: restart prepared", &[]);
    Ok(())
}

#[cfg(not(unix))]
fn relaunch_after_exit(_: &Path) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
fn launch_now(path: &Path) -> Result<()> {
    use std::process::{Command, Stdio};
    let mut c = if cfg!(target_os = "macos") {
        let mut c = Command::new("/usr/bin/open");
        c.arg(path);
        c
    } else {
        Command::new(path)
    };
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c.spawn().map_err(|e| {
        folio_log::error("update: could not open the other install", &[("error", folio_log::err(&e))]);
        UpdateError::Apply(tr!("store-update-apply-open-failed", path = path.display().to_string(), error = e.to_string()))
    })?;
    Ok(())
}

#[cfg(not(unix))]
fn launch_now(_: &Path) -> Result<()> {
    Ok(())
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use std::process::Command;

    const FILE_SHARE_READ: u32 = 0x1;

    /// Hash the installer through a handle that denies writing and deleting, start it while that
    /// handle is still open, then let go.
    pub fn run_installer(file: &VerifiedFile, side: bool) -> Result<Applied> {
        let mut f = fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&file.path)?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 256 * 1024];
        let mut n = 0u64;
        loop {
            let k = f.read(&mut buf)?;
            if k == 0 {
                break;
            }
            h.update(&buf[..k]);
            n += k as u64;
        }
        if n != file.size {
            return Err(UpdateError::WrongSize { expected: file.size, got: n });
        }
        if hex(&h.finalize()) != file.sha256 {
            return Err(UpdateError::HashMismatch);
        }
        let mut cmd = Command::new(&file.path);
        if side {
            // The other app's installer, with its window: a new install the person sees.
        } else {
            cmd.args(["--silent", "--relaunch"]);
        }
        let child = cmd.spawn().map_err(|e| {
            folio_log::error("update: could not launch the installer", &[("error", folio_log::err(&e))]);
            UpdateError::Apply(tr!("store-update-apply-open-installer", error = e.to_string()))
        })?;
        folio_log::info("update: installer launched", &[("pid", child.id().into()), ("side_by_side", side.into())]);
        drop(f);
        Ok(if side { Applied::SideInstalled(file.path.clone()) } else { Applied::QuitNow })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::hash_file;

    fn verified(p: &Path) -> VerifiedFile {
        let (sha256, size) = hash_file(p).unwrap();
        VerifiedFile { path: p.to_path_buf(), size, sha256 }
    }

    fn plist(id: &str) -> String {
        format!("<?xml version=\"1.0\"?>\n<plist><dict>\n<key>CFBundleIdentifier</key>\n    <string>{id}</string>\n</dict></plist>\n")
    }

    fn make_app_zip(path: &Path, top: &str, id: &str, program: &[u8]) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.add_directory(format!("{top}/Contents/MacOS/"), o).unwrap();
        z.start_file(format!("{top}/Contents/Info.plist"), o).unwrap();
        z.write_all(plist(id).as_bytes()).unwrap();
        z.start_file(format!("{top}/Contents/MacOS/folio"), o.unix_permissions(0o755)).unwrap();
        z.write_all(program).unwrap();
        z.finish().unwrap();
    }

    // The swap is macOS (renamex_np) and Linux (renameat2, so it runs in CI here); Windows has no .app.
    #[cfg(unix)]
    #[test]
    fn a_new_app_bundle_replaces_the_old_one_in_one_step() {
        let d = tempfile::tempdir().unwrap();
        let app = d.path().join("Folio.app");
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::write(app.join("Contents/Info.plist"), plist("app.folio")).unwrap();
        fs::write(app.join("Contents/MacOS/folio"), b"old").unwrap();
        let zip = d.path().join("new.zip");
        make_app_zip(&zip, "Folio.app", "app.folio", b"new");
        install_app_zip(&verified(&zip), &app, "app.folio").unwrap();
        assert_eq!(fs::read(app.join("Contents/MacOS/folio")).unwrap(), b"new");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(app.join("Contents/MacOS/folio")).unwrap().permissions().mode() & 0o111, 0o111);
        }
        // Nothing left behind next to it.
        let names: Vec<_> = fs::read_dir(d.path()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
    }

    #[test]
    fn a_bundle_of_another_app_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let app = d.path().join("Folio.app");
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::write(app.join("Contents/MacOS/folio"), b"old").unwrap();
        let zip = d.path().join("new.zip");
        make_app_zip(&zip, "Folio Nightly.app", "app.folio.nightly", b"new");
        assert!(install_app_zip(&verified(&zip), &app, "app.folio").is_err());
        assert_eq!(fs::read(app.join("Contents/MacOS/folio")).unwrap(), b"old");
    }

    #[test]
    fn a_zip_escaping_its_folder_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let zip = d.path().join("evil.zip");
        let mut z = zip::ZipWriter::new(File::create(&zip).unwrap());
        z.start_file("../evil", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"x").unwrap();
        z.finish().unwrap();
        let out = d.path().join("out");
        fs::create_dir_all(&out).unwrap();
        assert!(extract_app_zip(&verified(&zip), &out).is_err());
        assert!(!d.path().join("evil").exists());
    }

    #[test]
    fn a_tampered_archive_is_not_unpacked() {
        let d = tempfile::tempdir().unwrap();
        let zip = d.path().join("new.zip");
        make_app_zip(&zip, "Folio.app", "app.folio", b"new");
        let mut v = verified(&zip);
        v.sha256 = "00".repeat(32);
        let out = d.path().join("out");
        fs::create_dir_all(&out).unwrap();
        assert!(matches!(extract_app_zip(&v, &out), Err(UpdateError::HashMismatch)));
        assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
    }

    #[test]
    fn an_appimage_is_replaced_only_by_the_verified_bytes() {
        let d = tempfile::tempdir().unwrap();
        let cur = d.path().join("Folio.AppImage");
        fs::write(&cur, b"old").unwrap();
        let new = d.path().join("dl");
        fs::write(&new, b"new appimage").unwrap();
        let mut v = verified(&new);
        replace_file(&v, &cur).unwrap();
        assert_eq!(fs::read(&cur).unwrap(), b"new appimage");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&cur).unwrap().permissions().mode() & 0o777, 0o755);
        }
        // The download changed after it was verified: refused, the current one stays.
        fs::write(&new, b"evil appimage").unwrap();
        v.sha256 = verified(&new).sha256.replace('a', "b");
        assert!(replace_file(&v, &cur).is_err());
        assert_eq!(fs::read(&cur).unwrap(), b"new appimage");
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 2);
    }

    #[test]
    fn install_kind_is_detected() {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("folio");
        fs::write(&exe, b"").unwrap();
        if cfg!(target_os = "linux") {
            let img = d.path().join("Folio.AppImage");
            fs::write(&img, b"").unwrap();
            assert_eq!(detect_install_from(&exe, Some(img.clone())), InstallKind::AppImage { path: img });
            assert!(matches!(detect_install_from(&exe, None), InstallKind::Unsupported(_)));
        }
        if cfg!(target_os = "macos") {
            let inner = d.path().join("Folio.app/Contents/MacOS");
            fs::create_dir_all(&inner).unwrap();
            let exe = inner.join("folio");
            assert_eq!(detect_install_from(&exe, None), InstallKind::MacBundle { app: d.path().join("Folio.app") });
        }
        if cfg!(windows) {
            assert!(matches!(detect_install_from(&exe, None), InstallKind::Unsupported(_)));
            // Folio's installer needs both files; one alone is not enough.
            fs::write(d.path().join("install.json"), b"{}").unwrap();
            assert!(matches!(detect_install_from(&exe, None), InstallKind::Unsupported(_)));
            fs::write(d.path().join("uninstall.exe"), b"").unwrap();
            assert!(matches!(detect_install_from(&exe, None), InstallKind::WindowsInstaller { .. }));
        }
    }

    #[test]
    fn installer_dir_is_recognised_on_every_system() {
        let d = tempfile::tempdir().unwrap();
        assert!(!is_installer_dir(d.path()));
        fs::write(d.path().join("install.json"), b"{}").unwrap();
        assert!(!is_installer_dir(d.path()));
        fs::write(d.path().join("uninstall.exe"), b"").unwrap();
        assert!(is_installer_dir(d.path()));
        // The Inno Setup installer of earlier versions.
        let old = tempfile::tempdir().unwrap();
        assert!(!is_installer_dir(old.path()));
        fs::write(old.path().join("unins000.exe"), b"").unwrap();
        assert!(is_installer_dir(old.path()));
    }
}
