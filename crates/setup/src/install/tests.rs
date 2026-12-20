//! Installing, updating, undoing and uninstalling against the pretend Windows (`sys::fake`).

use super::*;
use crate::identity::{MAIN, NIGHTLY};
use crate::sys::fake::Fake;

struct T {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    sys: Fake,
    exe: PathBuf,
    footer: Footer,
}

fn setup() -> T {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("win");
    let stage = tmp.path().join("stage");
    std::fs::create_dir_all(stage.join("llama")).unwrap();
    std::fs::write(stage.join("folio.exe"), b"new folio").unwrap();
    std::fs::write(stage.join("LICENSE.txt"), b"license").unwrap();
    std::fs::write(stage.join("folio-meeting-worker.exe"), b"worker").unwrap();
    std::fs::write(stage.join("llama").join("llama-server.exe"), b"llama").unwrap();
    let stub = tmp.path().join("stub.exe");
    std::fs::write(&stub, b"the installer program").unwrap();
    let exe = tmp.path().join("setup.exe");
    let footer = payload::pack(&stub, &stage, &exe, 1).unwrap();
    let sys = Fake::new(root.clone());
    T {
        _tmp: tmp,
        root,
        sys,
        exe,
        footer,
    }
}

impl T {
    fn env(&self) -> Env<'_> {
        Env {
            sys: &self.sys,
            id: &MAIN,
            exe: self.exe.clone(),
            footer: Some(self.footer.clone()),
        }
    }
    fn dir(&self) -> PathBuf {
        default_dir(&self.sys, &MAIN).unwrap()
    }
    fn plan(&self) -> Plan {
        Plan {
            dir: self.dir(),
            start_menu: true,
            desktop: false,
            lang: Lang::En,
            relaunch: false,
            existing: find_existing(&self.sys, &MAIN),
        }
    }
    fn start_lnk(&self) -> PathBuf {
        self.root
            .join("Roaming/Microsoft/Windows/Start Menu/Programs/Folio.lnk")
    }
    fn desk_lnk(&self) -> PathBuf {
        self.root.join("Desktop/Folio.lnk")
    }
    fn launched(&self) -> String {
        std::fs::read_to_string(self.root.join("launched.txt")).unwrap_or_default()
    }
    /// Everything there is under the fake root, but Temp and the bookkeeping files.
    fn snapshot(&self) -> Vec<String> {
        fn walk(root: &Path, d: &Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                let rel = p.strip_prefix(root).unwrap().display().to_string();
                if p.is_dir() {
                    out.push(format!("{rel}/"));
                    walk(root, &p, out);
                } else {
                    out.push(format!(
                        "{rel} {}",
                        std::fs::read(&p).map(|b| b.len()).unwrap_or(0)
                    ));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &self.root, &mut out);
        out.retain(|l| !l.starts_with("ran.txt") && !l.starts_with("launched.txt"));
        out.sort();
        out
    }
}

struct Steps(Vec<usize>, u64);
impl Report for Steps {
    fn step(&mut self, s: usize) {
        self.0.push(s);
    }
    fn bytes(&mut self, d: u64, _: u64) {
        self.1 = d;
    }
}

#[test]
fn a_fresh_install_leaves_what_the_document_lists() {
    let t = setup();
    assert_eq!(find_existing(&t.sys, &MAIN), None);
    let mut steps = Steps(Vec::new(), 0);
    let mut plan = t.plan();
    plan.desktop = true;
    install(&t.env(), &plan, &mut steps, &AtomicBool::new(false)).unwrap();
    let dir = t.dir();
    assert_eq!(steps.0, [0, 1, 2, 3, 4]);
    assert_eq!(steps.1, t.footer.unpacked);
    assert_eq!(std::fs::read(dir.join("folio.exe")).unwrap(), b"new folio");
    assert_eq!(
        std::fs::read(dir.join("uninstall.exe")).unwrap(),
        b"the installer program"
    );
    assert!(dir.join("llama/llama-server.exe").is_file());
    let j = InstallJson::read(&dir).unwrap();
    assert_eq!((j.channel.as_str(), j.lang.as_str()), ("main", "en"));
    assert_eq!(j.version, identity::version());
    assert!(
        j.files.contains(&"uninstall.exe".to_string())
            && j.files.contains(&"llama/llama-server.exe".to_string())
    );
    assert_eq!(j.shortcuts, vec![t.start_lnk(), t.desk_lnk()]);
    assert!(
        std::fs::read_to_string(t.start_lnk())
            .unwrap()
            .contains(&format!("target={}", dir.join("folio.exe").display()))
    );
    let v = t.sys.reg_read(&identity::uninstall_key(&MAIN)).unwrap();
    assert_eq!(v["DisplayName"], RegValue::Str("Folio".into()));
    assert_eq!(
        v["UninstallString"],
        RegValue::Str(format!(
            "\"{}\" --uninstall",
            dir.join("uninstall.exe").display()
        ))
    );
    assert_eq!(v["NoModify"], RegValue::Dword(1));
    for k in [
        "DisplayVersion",
        "Publisher",
        "DisplayIcon",
        "InstallLocation",
        "QuietUninstallString",
        "EstimatedSize",
        "NoRepair",
    ] {
        assert!(v.contains_key(k), "{k}");
    }
    // Nothing temporary is left next to it.
    assert_eq!(
        folder_entries(dir.parent().unwrap()),
        vec!["Folio".to_string()]
    );
    assert_eq!(t.launched(), "");

    // And it is found again, with its choices.
    let e = find_existing(&t.sys, &MAIN).unwrap();
    assert_eq!(
        (e.kind, e.lang, e.start_menu, e.desktop),
        (Kind::Ours, Some(Lang::En), true, true)
    );
}

#[test]
fn an_update_replaces_files_keeps_strangers_and_relaunches() {
    let t = setup();
    install(&t.env(), &t.plan(), &mut NoReport, &AtomicBool::new(false)).unwrap();
    let dir = t.dir();
    // A file of the previous version that the new one no longer has, and something that is not ours.
    std::fs::write(dir.join("old-only.dll"), b"x").unwrap();
    let mut j = InstallJson::read(&dir).unwrap();
    j.files.push("old-only.dll".into());
    std::fs::write(dir.join(INSTALL_JSON), serde_json::to_vec(&j).unwrap()).unwrap();
    std::fs::write(dir.join("notes-of-the-user.txt"), b"mine").unwrap();
    std::fs::write(dir.join("folio.exe"), b"old folio").unwrap();

    let mut plan = t.plan();
    assert!(plan.existing.is_some());
    plan.relaunch = true;
    install(&t.env(), &plan, &mut NoReport, &AtomicBool::new(false)).unwrap();
    assert_eq!(std::fs::read(dir.join("folio.exe")).unwrap(), b"new folio");
    assert!(!dir.join("old-only.dll").exists());
    assert_eq!(
        std::fs::read(dir.join("notes-of-the-user.txt")).unwrap(),
        b"mine"
    );
    assert!(t.launched().contains("folio.exe --updated"));
}

#[test]
fn cancelling_or_failing_leaves_everything_as_it_was() {
    let t = setup();
    install(&t.env(), &t.plan(), &mut NoReport, &AtomicBool::new(false)).unwrap();
    std::fs::write(t.dir().join("folio.exe"), b"old folio").unwrap();
    let before = t.snapshot();

    let f = install(&t.env(), &t.plan(), &mut NoReport, &AtomicBool::new(true)).unwrap_err();
    assert_eq!(f.kind, FailKind::Cancelled);
    assert_eq!(t.snapshot(), before);

    // A full disk: said before anything moves.
    std::fs::write(t.root.join("free-bytes"), "1000").unwrap();
    let f = install(&t.env(), &t.plan(), &mut NoReport, &AtomicBool::new(false)).unwrap_err();
    std::fs::remove_file(t.root.join("free-bytes")).unwrap();
    assert!(
        matches!(f.kind, FailKind::NoSpace { ref drive, free: 1000, .. } if drive == "C:"),
        "{f}"
    );
    assert_eq!(t.snapshot(), before);

    // A failure after the files moved into place (the desktop shortcut cannot be written): all moved back.
    std::fs::create_dir_all(t.desk_lnk()).unwrap();
    let before = t.snapshot();
    let mut plan = t.plan();
    plan.desktop = true;
    let f = install(&t.env(), &plan, &mut NoReport, &AtomicBool::new(false)).unwrap_err();
    assert_eq!(f.kind, FailKind::Folder, "{f}");
    assert_eq!(t.snapshot(), before);
    assert_eq!(
        std::fs::read(t.dir().join("folio.exe")).unwrap(),
        b"old folio"
    );
}

#[test]
fn folio_open_is_closed_or_refuses() {
    let t = setup();
    install(&t.env(), &t.plan(), &mut NoReport, &AtomicBool::new(false)).unwrap();
    let exe = t.dir().join("folio.exe");
    std::fs::write(
        t.root.join("running.txt"),
        format!("4242 {}\n", exe.display()),
    )
    .unwrap();
    std::fs::write(t.root.join("folio-busy"), b"").unwrap();
    let before = t.snapshot();
    let f = install(&t.env(), &t.plan(), &mut NoReport, &AtomicBool::new(false)).unwrap_err();
    assert_eq!(f.kind, FailKind::Busy);
    assert_eq!(t.snapshot(), before);

    std::fs::remove_file(t.root.join("folio-busy")).unwrap();
    install(&t.env(), &t.plan(), &mut NoReport, &AtomicBool::new(false)).unwrap();
    assert!(
        std::fs::read_to_string(t.root.join("ran.txt"))
            .unwrap()
            .contains("--quit-running")
    );
}

#[test]
fn an_inno_setup_installation_is_retired_and_replaced_in_place() {
    let t = setup();
    // What Inno Setup left: its folder, unins000.exe, its key and its Start menu group.
    let dir = t.root.join("LocalAppData/Programs/Folio");
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["folio.exe", "unins000.exe", "unins000.dat", "LICENSE.txt"] {
        std::fs::write(dir.join(f), b"inno").unwrap();
    }
    let group = t
        .root
        .join("Roaming/Microsoft/Windows/Start Menu/Programs/Folio");
    std::fs::create_dir_all(&group).unwrap();
    std::fs::write(group.join("Folio.lnk"), b"inno lnk").unwrap();
    std::fs::write(t.desk_lnk(), b"inno lnk").unwrap();
    let mut v = RegValues::new();
    v.insert("DisplayName".into(), RegValue::Str("Folio".into()));
    v.insert("DisplayVersion".into(), RegValue::Str("0.1.0".into()));
    v.insert(
        "InstallLocation".into(),
        RegValue::Str(format!("{}\\", dir.display())),
    );
    v.insert(
        "UninstallString".into(),
        RegValue::Str(format!("\"{}\"", dir.join("unins000.exe").display())),
    );
    t.sys.reg_write(&identity::inno_key(&MAIN), &v).unwrap();

    let e = find_existing(&t.sys, &MAIN).unwrap();
    assert_eq!(e.dir, dir);
    assert_eq!(e.version.as_deref(), Some("0.1.0"));
    assert!(matches!(e.kind, Kind::Inno { .. }) && e.start_menu && e.desktop);

    let plan = Plan {
        dir: e.dir.clone(),
        start_menu: e.start_menu,
        desktop: e.desktop,
        lang: Lang::Es,
        relaunch: true,
        existing: Some(e),
    };
    install(&t.env(), &plan, &mut NoReport, &AtomicBool::new(false)).unwrap();
    assert!(t.sys.reg_read(&identity::inno_key(&MAIN)).is_none());
    assert!(t.sys.reg_read(&identity::uninstall_key(&MAIN)).is_some());
    assert!(!dir.join("unins000.exe").exists());
    assert_eq!(std::fs::read(dir.join("folio.exe")).unwrap(), b"new folio");
    assert!(!group.exists());
    assert!(t.start_lnk().exists() && t.desk_lnk().exists());
    assert!(
        std::fs::read_to_string(t.root.join("ran.txt"))
            .unwrap()
            .contains("unins000.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART")
    );
    assert_eq!(find_existing(&t.sys, &MAIN).unwrap().kind, Kind::Ours);
}

#[test]
fn uninstall_removes_ours_and_only_registrations_that_point_here() {
    let t = setup();
    let mut plan = t.plan();
    plan.desktop = true;
    install(&t.env(), &plan, &mut NoReport, &AtomicBool::new(false)).unwrap();
    let dir = t.dir();
    let exe = dir.join("folio.exe");
    // What Folio writes itself (file_assoc.rs, autostart.rs), and the same for Folio Nightly elsewhere.
    let set = |k: &str, n: &str, v: &str| {
        let mut m = RegValues::new();
        m.insert(n.into(), RegValue::Str(v.into()));
        t.sys.reg_write(k, &m).unwrap();
    };
    set(r"Software\Classes\.foliobackup", "", "Folio.Backup");
    set(
        r"Software\Classes\.foliobackup\OpenWithProgids",
        "Folio.Backup",
        "",
    );
    set(
        r"Software\Classes\.foliobackup\OpenWithProgids",
        "Folio.Backup.Nightly",
        "",
    );
    set(
        r"Software\Classes\Folio.Backup\shell\open\command",
        "",
        &format!("\"{}\" \"%1\"", exe.display()),
    );
    set(
        r"Software\Classes\Folio.Backup.Nightly\shell\open\command",
        "",
        "\"C:\\Other\\Folio Nightly\\folio.exe\" \"%1\"",
    );
    set(
        r"Software\Microsoft\Windows\CurrentVersion\Run",
        "Folio",
        &format!("\"{}\" --background", exe.display()),
    );
    set(
        r"Software\Microsoft\Windows\CurrentVersion\Run",
        "Folio Nightly",
        "\"C:\\Other\\Folio Nightly\\folio.exe\" --background",
    );
    // Folio's data folder is never touched.
    let data = t.root.join("LocalAppData/Folio2");
    std::fs::create_dir_all(data.join("notebooks")).unwrap();
    std::fs::write(data.join("settings.json"), br#"{"language":"es"}"#).unwrap();
    assert_eq!(folio_lang(&t.sys, &MAIN), Some(Lang::Es));

    let mut steps = Steps(Vec::new(), 0);
    uninstall(&t.env(), &dir, &mut steps).unwrap();
    assert_eq!(steps.0, [0, 1, 2]);
    assert!(!dir.exists());
    assert!(!t.start_lnk().exists() && !t.desk_lnk().exists());
    assert!(t.sys.reg_read(&identity::uninstall_key(&MAIN)).is_none());
    assert!(
        t.sys
            .reg_read(r"Software\Classes\Folio.Backup\shell\open\command")
            .is_none()
    );
    let owp = t
        .sys
        .reg_read(r"Software\Classes\.foliobackup\OpenWithProgids")
        .unwrap();
    assert_eq!(owp.keys().collect::<Vec<_>>(), ["Folio.Backup.Nightly"]);
    assert!(
        !t.sys
            .reg_read(r"Software\Classes\.foliobackup")
            .unwrap()
            .contains_key("")
    );
    assert!(
        t.sys
            .reg_read(r"Software\Classes\Folio.Backup.Nightly\shell\open\command")
            .is_some()
    );
    let run = t
        .sys
        .reg_read(r"Software\Microsoft\Windows\CurrentVersion\Run")
        .unwrap();
    assert_eq!(run.keys().collect::<Vec<_>>(), ["Folio Nightly"]);
    assert!(data.join("settings.json").is_file() && data.join("notebooks").is_dir());
    assert!(folder_entries(dir.parent().unwrap()).is_empty());
}

#[test]
fn uninstall_needs_install_json() {
    let t = setup();
    let dir = t.root.join("somewhere");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("precious.txt"), b"x").unwrap();
    let f = uninstall(&t.env(), &dir, &mut NoReport).unwrap_err();
    assert_eq!(f.kind, FailKind::NotInstalled);
    assert!(dir.join("precious.txt").is_file());
}

#[test]
fn folio_and_nightly_sit_side_by_side() {
    let t = setup();
    install(&t.env(), &t.plan(), &mut NoReport, &AtomicBool::new(false)).unwrap();
    let env = Env {
        sys: &t.sys,
        id: &NIGHTLY,
        exe: t.exe.clone(),
        footer: Some(t.footer.clone()),
    };
    let dir = default_dir(&t.sys, &NIGHTLY).unwrap();
    assert!(dir.ends_with("Programs/Folio Nightly"));
    let plan = Plan {
        dir: dir.clone(),
        start_menu: true,
        desktop: false,
        lang: Lang::Es,
        relaunch: false,
        existing: find_existing(&t.sys, &NIGHTLY),
    };
    assert!(plan.existing.is_none());
    install(&env, &plan, &mut NoReport, &AtomicBool::new(false)).unwrap();
    assert!(
        t.root
            .join("Roaming/Microsoft/Windows/Start Menu/Programs/Folio Nightly.lnk")
            .exists()
    );
    uninstall(&env, &dir, &mut NoReport).unwrap();
    assert!(t.dir().join("folio.exe").is_file());
    assert!(t.start_lnk().exists());
    assert!(t.sys.reg_read(&identity::uninstall_key(&MAIN)).is_some());
}

#[test]
fn the_language() {
    let e = Existing {
        dir: "x".into(),
        version: None,
        kind: Kind::Ours,
        lang: Some(Lang::En),
        start_menu: true,
        desktop: false,
    };
    assert_eq!(
        pick_lang(Some(Lang::Es), Some(Lang::En), Some(&e), Lang::En),
        Lang::Es
    );
    assert_eq!(
        pick_lang(None, Some(Lang::Es), Some(&e), Lang::En),
        Lang::Es
    );
    assert_eq!(pick_lang(None, None, Some(&e), Lang::Es), Lang::En);
    assert_eq!(pick_lang(None, None, None, Lang::Es), Lang::Es);
}
