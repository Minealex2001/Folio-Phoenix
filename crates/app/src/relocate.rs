//! Folio outside its place: «Mover a Aplicaciones» (macOS) and «Añadir a las aplicaciones» (Linux).
//! Contract in `docs/INSTALADOR.md`, «Lo que pone Folio»; the screens are `relocate_ui.rs`.
//!
//! What lives here is the same on every system: the types, what the first start asks of the platform
//! (`candidate`, `existing`, `relocate`, `open_existing`), the command line of the copy that takes over
//! (`--wait-pid`, `--relocated`, `--eject`), the language the installer left in `install.json`, and the
//! version comparison. The system's part is in `relocate/`:
//!
//! - `macos.rs`: a `.app` opened from a disk image (`/Volumes/…`), from a path macOS made up for it
//!   (App Translocation, `/AppTranslocation/`) or from Descargas → copy with `ditto` to `/Applications`
//!   (or `~/Applications`), replace an older one with the updater's atomic swap, open the copy, eject the disk.
//! - `linux.rs`: an AppImage (`$APPIMAGE`) outside `~/Applications` → copy it there, desktop entry, icons and
//!   the `.foliobackup` type.
//! - `none.rs`: Windows (the installer does it) and other systems: nothing to move. That is design, not a gap.
//!
//! Nothing here deletes what the user downloaded.
//!
//! Sources read for this (not from memory):
//! - Apple, `ditto(1)` and `hdiutil(1)` (`man ditto`, `man hdiutil`: «detach»).
//! - Apple, «Technical Note TN2206» / WWDC 2015 «Your Apps and Gatekeeper»: the path randomization of
//!   Gatekeeper (App Translocation) runs a quarantined app from `/private/var/folders/…/AppTranslocation/<uuid>/d/`.
//! - freedesktop.org, Desktop Entry Specification 1.5 («Localized values», «Extending the format»), Icon
//!   Theme Specification 0.13 (`hicolor/<n>x<n>/apps/`), Shared MIME-info Database.
//! - AppImage, «Environment variables» (`$APPIMAGE`: the path of the AppImage file itself, set by the runtime):
//!   https://docs.appimage.org/packaging-guide/environment-variables.html

use std::path::{Path, PathBuf};

mod linux;
mod macos;
mod none;

#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "macos")]
use macos as sys;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use none as sys;

pub use folio_update::Version;

/// Which screens: the macOS ones or the Linux ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mac,
    Linux,
}

/// Why this copy is out of its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Opened from a mounted disk image.
    Volume,
    /// macOS runs the app from a randomized read-only path (App Translocation).
    Translocated,
    /// In the Downloads folder.
    Downloads,
    /// An AppImage somewhere else than `~/Applications`.
    AppImage,
}

/// How the copy already installed compares with this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    /// Older than this one: it is replaced.
    Older,
    /// The same version.
    Same,
    /// Newer than this one.
    Newer,
    /// Its version could not be read: it counts as replaceable.
    Unknown,
}

impl Relation {
    /// The installed copy is as good as this one or better: the screen offers to open it.
    pub fn keep_installed(self) -> bool {
        matches!(self, Relation::Same | Relation::Newer)
    }
}

/// A copy of this app that is already in its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Existing {
    pub path: PathBuf,
    pub version: Option<String>,
    pub relation: Relation,
}

/// This copy is out of its place; where it would go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub kind: Kind,
    pub reason: Reason,
    /// What runs now: the `.app` or the AppImage.
    pub from: PathBuf,
    /// Where the copy goes.
    pub dest: PathBuf,
    /// The mounted disk to eject afterwards (`/Volumes/<name>`), when it came from one.
    pub volume: Option<PathBuf>,
    pub existing: Option<Existing>,
    /// Only to see the screens (`FOLIO_TEST_RELOCATE`): nothing is copied, the progress is made up.
    pub simulated: bool,
}

/// The copy that took over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relaunch {
    pub target: PathBuf,
    /// False for a simulated run: nothing was started, this process stays.
    pub spawned: bool,
}

pub type Result<T> = std::result::Result<T, String>;

/// The name the app copies get: «Folio», «Folio Nightly».
pub fn title() -> &'static str {
    folio_update::identity().display_name
}

/// The version of this copy, as text.
pub fn my_version() -> &'static str {
    folio_update::version::current_version_text()
}

/// Whether `installed` is older, the same or newer than `mine` (SemVer, pre-releases before their release).
pub fn relation_of(installed: Option<&str>, mine: &str) -> Relation {
    match (installed.and_then(Version::parse), Version::parse(mine)) {
        (Some(i), Some(m)) => match i.cmp(&m) {
            std::cmp::Ordering::Less => Relation::Older,
            std::cmp::Ordering::Equal => Relation::Same,
            std::cmp::Ordering::Greater => Relation::Newer,
        },
        _ => Relation::Unknown,
    }
}

// -- what the first start asks ------------------------------------------------------------------------------

/// Whether this copy is out of its place, and where it would go. `None`: it is in its place, or this system
/// has nothing to move. `FOLIO_TEST_RELOCATE` (debug builds) pretends, see [`test_mode`].
pub fn candidate() -> Option<Candidate> {
    if let Some(c) = test_candidate() {
        return Some(c);
    }
    sys::detect()
}

/// The copy already installed in its place, whether or not this one is out of it.
#[allow(dead_code)]
pub fn existing() -> Option<Existing> {
    sys::existing()
}

/// Copy this app to its place (blocking: run it off the UI thread). `progress` gets 0..=1. On success the
/// copy was started with `--wait-pid` and this process should quit; a simulated run starts nothing.
pub fn relocate(c: &Candidate, progress: &(dyn Fn(f32) + Sync)) -> Result<Relaunch> {
    if c.simulated {
        return simulate(c, progress);
    }
    sys::relocate(c, progress)
}

/// «Abrir el de Aplicaciones»: the installed copy is as new as this one, so it opens (and the disk goes) instead.
pub fn open_existing(c: &Candidate) -> Result<Relaunch> {
    if c.simulated {
        return Ok(Relaunch { target: c.dest.clone(), spawned: false });
    }
    sys::open_existing(c)
}

/// Whether the offer was declined for this version («Ahora no»).
pub fn declined(settings_value: Option<&str>) -> bool {
    settings_value == Some(my_version())
}

/// Made up progress, for the screens (`FOLIO_TEST_RELOCATE`).
fn simulate(c: &Candidate, progress: &(dyn Fn(f32) + Sync)) -> Result<Relaunch> {
    for i in 0..=20 {
        progress(i as f32 / 20.0);
        std::thread::sleep(std::time::Duration::from_millis(90));
    }
    Ok(Relaunch { target: c.dest.clone(), spawned: false })
}

// -- the copy that takes over -------------------------------------------------------------------------------

/// What the command line of the copy that took over says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arrival {
    /// `--relocated`: this process was started by a move; show «Listo».
    pub relocated: bool,
    /// `--eject <volume>`: the disk image the old copy ran from.
    pub eject: Option<PathBuf>,
}

/// The arrival flags in `args` (without the program name). `--wait-pid` is read in `main`.
pub fn arrival_from(args: &[String]) -> Arrival {
    let mut a = Arrival::default();
    let mut it = args.iter();
    while let Some(x) = it.next() {
        match x.as_str() {
            "--relocated" => a.relocated = true,
            "--eject" => a.eject = it.next().map(PathBuf::from).filter(|p| p.starts_with("/Volumes/") && p.components().count() >= 3),
            _ => {}
        }
    }
    a
}

pub fn arrival() -> Arrival {
    let args: Vec<String> = std::env::args().skip(1).collect();
    arrival_from(&args)
}

/// The arguments the new copy gets: wait for this process, say it came from a move, eject the disk, keep the
/// data folder. Pure, so it is tested.
pub fn relaunch_args(pid: u32, volume: Option<&Path>, forwarded: &[String]) -> Vec<String> {
    let mut v = vec!["--wait-pid".to_string(), pid.to_string(), "--relocated".to_string()];
    if let Some(vol) = volume {
        v.push("--eject".into());
        v.push(vol.to_string_lossy().into_owned());
    }
    v.extend(forwarded.iter().cloned());
    v
}

/// What of this process's command line the new copy keeps: the data folder (one Folio runs per folder).
pub fn forwarded_args() -> Vec<String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = Vec::new();
    if let Some(i) = args.iter().position(|a| a == "--data-dir")
        && let Some(d) = args.get(i + 1)
    {
        out.push("--data-dir".to_string());
        out.push(d.clone());
    }
    out
}

/// Work the new copy does once it is up, after the old one is gone: eject the disk image (macOS).
pub fn after_arrival(a: &Arrival) {
    sys::after_arrival(a);
}

// -- the language the installer left ------------------------------------------------------------------------

/// `lang` of the `install.json` that sits next to the executable (the Windows installer writes it; see
/// `docs/INSTALADOR.md`): the language the person chose there, which Folio takes as its own if it has none yet.
pub fn install_json_lang(dir: &Path) -> Option<folio_i18n::Lang> {
    let text = std::fs::read(dir.join("install.json")).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&text).ok()?;
    v.get("lang").and_then(|l| l.as_str()).and_then(folio_i18n::Lang::from_code)
}

/// The language to store at startup: the one in `install.json` when nothing is stored yet. `stored` is the
/// setting's value; `None` is returned when there is nothing to change.
pub fn language_to_store(stored: Option<&str>, exe_dir: Option<&Path>) -> Option<&'static str> {
    if stored.is_some() {
        return None;
    }
    install_json_lang(exe_dir?).map(|l| l.code())
}

// -- `FOLIO_TEST_RELOCATE` -----------------------------------------------------------------------------------

/// `FOLIO_TEST_RELOCATE=mac|linux[:older|:newer|:same]` (debug builds only) pretends that this copy is out of
/// its place so the screens can be seen on any system; the suffix pretends that a copy already installed is
/// older, newer or the same.
pub fn test_mode() -> Option<(Kind, Option<Relation>)> {
    if !cfg!(debug_assertions) {
        return None;
    }
    parse_test_mode(&std::env::var("FOLIO_TEST_RELOCATE").ok()?)
}

fn parse_test_mode(v: &str) -> Option<(Kind, Option<Relation>)> {
    let (k, rel) = v.split_once(':').map(|(a, b)| (a, Some(b))).unwrap_or((v, None));
    let kind = match k.trim() {
        "mac" => Kind::Mac,
        "linux" => Kind::Linux,
        _ => return None,
    };
    let rel = match rel.map(str::trim) {
        Some("older") => Some(Relation::Older),
        Some("newer") => Some(Relation::Newer),
        Some("same") => Some(Relation::Same),
        _ => None,
    };
    Some((kind, rel))
}

/// The pretended candidate. When the real thing is possible (Linux with a valid `$APPIMAGE`) it is real; this
/// never happens in a copy that was started by a move (`--relocated`).
fn test_candidate() -> Option<Candidate> {
    let (kind, rel) = test_mode()?;
    if arrival().relocated {
        return None;
    }
    let real = if kind == Kind::Linux { linux::detect_any_appimage() } else { None };
    let mut c = real.unwrap_or_else(|| {
        let from = std::env::current_exe().unwrap_or_default();
        let (reason, dest) = match kind {
            Kind::Mac => (Reason::Volume, PathBuf::from("/Applications").join(format!("{}.app", title()))),
            Kind::Linux => (Reason::AppImage, PathBuf::from("~/Applications").join(format!("{}.AppImage", title()))),
        };
        let volume = (kind == Kind::Mac).then(|| PathBuf::from("/Volumes").join(title()));
        Candidate { kind, reason, from, dest: dest.clone(), volume, existing: None, simulated: true }
    });
    if let Some(r) = rel {
        let version = match r {
            Relation::Older => "0.0.1",
            Relation::Newer => "99.0.0",
            _ => my_version(),
        };
        c.existing = Some(Existing { path: c.dest.clone(), version: Some(version.into()), relation: r });
    }
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_semver() {
        assert_eq!(relation_of(Some("0.1.0"), "0.2.0"), Relation::Older);
        assert_eq!(relation_of(Some("0.2.0"), "0.2.0"), Relation::Same);
        assert_eq!(relation_of(Some("0.10.0"), "0.9.0"), Relation::Newer, "numbers, not text");
        assert_eq!(relation_of(Some("0.2.0-beta.1"), "0.2.0"), Relation::Older, "a pre-release is before its release");
        assert_eq!(relation_of(Some("0.2.0-nightly.202612110400"), "0.2.0-nightly.202612120400"), Relation::Older);
        assert_eq!(relation_of(Some("v0.3.0"), "0.2.0"), Relation::Newer);
        assert_eq!(relation_of(None, "0.2.0"), Relation::Unknown);
        assert_eq!(relation_of(Some("rare"), "0.2.0"), Relation::Unknown);
        assert!(Relation::Same.keep_installed() && Relation::Newer.keep_installed());
        assert!(!Relation::Older.keep_installed() && !Relation::Unknown.keep_installed());
    }

    #[test]
    fn the_new_copy_waits_for_this_process_and_knows_where_it_came_from() {
        let a = relaunch_args(4242, Some(Path::new("/Volumes/Folio")), &["--data-dir".into(), "/tmp/d".into()]);
        assert_eq!(a, ["--wait-pid", "4242", "--relocated", "--eject", "/Volumes/Folio", "--data-dir", "/tmp/d"]);
        assert_eq!(relaunch_args(1, None, &[]), ["--wait-pid", "1", "--relocated"]);
        let back = arrival_from(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(back, Arrival { relocated: true, eject: Some(PathBuf::from("/Volumes/Folio")) });
        assert_eq!(arrival_from(&[]), Arrival::default());
    }

    #[test]
    fn only_a_mounted_disk_is_ejected() {
        for bad in ["/", "/Volumes", "/Volumes/", "/etc", "/Users/x/Downloads"] {
            assert_eq!(arrival_from(&["--eject".into(), bad.into()]).eject, None, "{bad}");
        }
        assert_eq!(arrival_from(&["--eject".into(), "/Volumes/Folio 0.2".into()]).eject, Some(PathBuf::from("/Volumes/Folio 0.2")));
    }

    #[test]
    fn the_test_variable_picks_the_screens() {
        assert_eq!(parse_test_mode("mac"), Some((Kind::Mac, None)));
        assert_eq!(parse_test_mode("linux:older"), Some((Kind::Linux, Some(Relation::Older))));
        assert_eq!(parse_test_mode("mac:newer"), Some((Kind::Mac, Some(Relation::Newer))));
        assert_eq!(parse_test_mode("windows"), None);
    }

    #[test]
    fn install_json_gives_the_initial_language_only_when_none_is_stored() {
        let dir = std::env::temp_dir().join(format!("folio-install-json-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("install.json"), r#"{"version":"0.2.0","channel":"main","lang":"en","files":[],"shortcuts":[]}"#).unwrap();
        assert_eq!(install_json_lang(&dir), Some(folio_i18n::Lang::En));
        assert_eq!(language_to_store(None, Some(&dir)), Some("en"));
        assert_eq!(language_to_store(Some("es"), Some(&dir)), None, "a language already chosen wins");
        std::fs::write(dir.join("install.json"), r#"{"lang":"fr"}"#).unwrap();
        assert_eq!(install_json_lang(&dir), None, "a language Folio does not ship");
        std::fs::write(dir.join("install.json"), "not json").unwrap();
        assert_eq!(install_json_lang(&dir), None);
        assert_eq!(language_to_store(None, Some(&dir.join("missing"))), None);
        assert_eq!(language_to_store(None, None), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
