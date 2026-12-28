//! Linux: `.desktop` files, WirePlumber or PulseAudio, the session manager and logind over D-Bus, and Speech Dispatcher.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use zbus::blocking::{Connection, connection};

use crate::desktop::{self, Entry};
use crate::files::Wanted;
use crate::names::Role;
use crate::speech::{On, pick};
use crate::ssip::{self, Event};
use crate::{Failed, How, Level, Power, Program, Said, Speed, Voice};

fn other(e: impl std::fmt::Display) -> Failed {
    Failed::Other(e.to_string())
}

fn var(k: &str) -> String {
    std::env::var(k).unwrap_or_default()
}

// -- Programs

/// Where programs may be, the most important first. Flatpak and Snap put theirs in `XDG_DATA_DIRS`, but not in every
/// session.
fn data_dirs() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = dirs::data_dir().into_iter().collect();
    let l = var("XDG_DATA_DIRS");
    let l = if l.is_empty() { "/usr/local/share:/usr/share" } else { &l };
    out.extend(l.split(':').filter(|d| d.starts_with('/')).map(PathBuf::from));
    out.extend(dirs::data_dir().map(|d| d.join("flatpak/exports/share")));
    out.extend(["/var/lib/flatpak/exports/share", "/var/lib/snapd/desktop"].map(PathBuf::from));
    let mut seen = HashSet::new();
    out.retain(|d| seen.insert(d.clone()));
    out
}

/// The language of the messages, as in `setlocale`.
fn lang() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().map(var).find(|v| !v.is_empty()).unwrap_or_default()
}

fn read(file: &Path) -> Option<Entry> {
    let desktops = var("XDG_CURRENT_DESKTOP");
    desktop::parse(&std::fs::read_to_string(file).ok()?, &lang(), &desktops.split(':').filter(|d| !d.is_empty()).collect::<Vec<_>>())
}

/// Every entry with its id (`kde/a.desktop` is `kde-a.desktop`), the first of each id.
fn entries() -> Vec<(String, PathBuf)> {
    let (mut out, mut seen) = (Vec::new(), HashSet::new());
    for d in data_dirs() {
        let mut queue = vec![(d.join("applications"), String::new())];
        while let Some((dir, before)) = queue.pop() {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let name = format!("{before}{}", e.file_name().to_string_lossy());
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    if before.len() < 64 {
                        queue.push((e.path(), format!("{name}-")));
                    }
                } else if name.ends_with(".desktop") && seen.insert(name.clone()) {
                    out.push((name, e.path()));
                }
            }
        }
    }
    out
}

/// The program is there (`TryExec`, and the first word of `Exec`).
fn installed(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let runs = |p: &Path| p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    if program.contains('/') { runs(Path::new(program)) } else { std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|d| runs(&d.join(program))) }
}

pub fn apps() -> Vec<Program> {
    let there = |e: &Entry| (e.try_exec.is_empty() || installed(&e.try_exec)) && (e.dbus || e.command("").is_some_and(|c| installed(&c[0])));
    entries().into_iter().filter_map(|(id, file)| read(&file).filter(|e| !e.hidden && there(e)).map(|e| Program { name: e.name, id })).collect()
}

pub fn chosen(role: Role) -> Vec<String> {
    let mime = match role {
        Role::Browser => "x-scheme-handler/https",
        Role::Editor => "text/plain",
        Role::Files => "inode/directory",
        Role::Mail => "x-scheme-handler/mailto",
        Role::Photos => "image/jpeg",
        _ => return Vec::new(),
    };
    // The lists of the person before the ones of the system, and in each place the one of this desktop first.
    let desktops: Vec<String> = var("XDG_CURRENT_DESKTOP").split(':').filter(|d| !d.is_empty()).map(|d| format!("{}-mimeapps.list", d.to_lowercase())).chain(["mimeapps.list".into()]).collect();
    let conf = var("XDG_CONFIG_DIRS");
    let conf = if conf.is_empty() { "/etc/xdg" } else { &conf };
    let places = dirs::config_dir().into_iter().chain(conf.split(':').map(PathBuf::from)).chain(data_dirs().into_iter().map(|d| d.join("applications")));
    let all: HashSet<String> = entries().into_iter().map(|e| e.0).collect();
    places.flat_map(|p| desktops.iter().map(move |d| p.join(d))).filter_map(|f| std::fs::read_to_string(f).ok()).flat_map(|l| desktop::default_for(&l, mime)).filter(|d| all.contains(d)).collect()
}

/// How each terminal is told what to run; the first, the one chosen by the person
/// (`https://gitlab.freedesktop.org/terminal-wg/specifications`).
const TERMINALS: &[(&str, &[&str])] = &[
    ("xdg-terminal-exec", &[]),
    ("x-terminal-emulator", &["-e"]),
    ("gnome-terminal", &["--"]),
    ("ptyxis", &["--"]),
    ("konsole", &["-e"]),
    ("xfce4-terminal", &["-x"]),
    ("kitty", &[]),
    ("alacritty", &["-e"]),
    ("foot", &[]),
    ("xterm", &["-e"]),
];

pub fn open(p: &Program) -> Result<(), Failed> {
    let file = entries().into_iter().find(|e| e.0 == p.id).ok_or(Failed::NotHere)?.1;
    let e = read(&file).ok_or(Failed::NotHere)?;
    let Some(mut run) = e.command(&file.to_string_lossy()) else {
        return if e.dbus { activate(&p.id) } else { Err(other("no command")) };
    };
    if e.terminal {
        let (t, how) = TERMINALS.iter().find(|t| installed(t.0)).ok_or(Failed::NotHere)?;
        run.splice(0..0, [t].into_iter().chain(how.iter()).map(|s| s.to_string()));
    }
    let mut c = Command::new(&run[0]);
    c.args(&run[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // It is not Folio's: it lives on when Folio is closed, and Folio's AppImage is not its business.
    c.process_group(0);
    for k in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
        c.env_remove(k);
    }
    if let Some(d) = Some(PathBuf::from(&e.path)).filter(|d| d.is_dir()).or_else(dirs::home_dir) {
        c.current_dir(d);
    }
    let mut child = c.spawn().map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { Failed::NotHere } else { Failed::Other(e.kind().to_string()) })?;
    // One that cannot start says so at once.
    let end = Instant::now() + Duration::from_millis(400);
    while Instant::now() < end {
        match child.try_wait() {
            Ok(Some(s)) if !s.success() => return Err(other(format!("exit {}", s.code().unwrap_or(-1)))),
            Ok(Some(_)) => return Ok(()),
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let _ = std::thread::Builder::new().name("folio-opened".into()).spawn(move || child.wait());
    Ok(())
}

/// A program without a command, which the bus starts (`DBusActivatable`).
fn activate(id: &str) -> Result<(), Failed> {
    let name = id.trim_end_matches(".desktop");
    let path = format!("/{}", name.replace('.', "/").replace('-', "_"));
    let c = bus(false)?;
    let data: std::collections::HashMap<&str, zbus::zvariant::Value> = Default::default();
    c.call_method(Some(name), path.as_str(), Some("org.freedesktop.Application"), "Activate", &(data,)).map(drop).map_err(refused)
}

// -- Volume

/// A short command of the system, in English and with a limit.
fn run(program: &str, args: &[&str]) -> Result<String, Failed> {
    let mut child = Command::new(program).args(args).env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { Failed::NotHere } else { other(e) })?;
    let mut out = child.stdout.take().ok_or(Failed::NotHere)?;
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => break,
            Ok(Some(s)) => return Err(other(format!("{program} exit {}", s.code().unwrap_or(-1)))),
            _ if Instant::now() > end => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(other(format!("{program} does not answer")));
            }
            _ => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    let mut s = String::new();
    out.read_to_string(&mut s).map_err(other)?;
    Ok(s)
}

/// The output that is in use, through the tool of PipeWire (WirePlumber) or, without it, the one of PulseAudio.
pub enum Mixer {
    Wpctl,
    Pactl,
}

const WP: &str = "@DEFAULT_AUDIO_SINK@";
const PA: &str = "@DEFAULT_SINK@";

impl Mixer {
    pub fn new() -> Result<Self, Failed> {
        [Mixer::Wpctl, Mixer::Pactl].into_iter().find(|m| m.level().is_ok()).ok_or(Failed::NotHere)
    }

    pub fn level(&self) -> Result<Level, Failed> {
        match self {
            Mixer::Wpctl => wpctl_level(&run("wpctl", &["get-volume", WP])?),
            Mixer::Pactl => pactl_level(&run("pactl", &["get-sink-volume", PA])?, &run("pactl", &["get-sink-mute", PA])?),
        }
        .ok_or(Failed::NotHere)
    }

    pub fn set(&self, at: u8) -> Result<(), Failed> {
        match self {
            Mixer::Wpctl => run("wpctl", &["set-volume", WP, &format!("{at}%")]),
            Mixer::Pactl => run("pactl", &["set-sink-volume", PA, &format!("{at}%")]),
        }
        .map(drop)
    }

    pub fn mute(&self, on: bool) -> Result<(), Failed> {
        let on = if on { "1" } else { "0" };
        match self {
            Mixer::Wpctl => run("wpctl", &["set-mute", WP, on]),
            Mixer::Pactl => run("pactl", &["set-sink-mute", PA, on]),
        }
        .map(drop)
    }
}

/// `Volume: 0.40 [MUTED]`
fn wpctl_level(s: &str) -> Option<Level> {
    let v: f32 = s.trim().strip_prefix("Volume:")?.split_whitespace().next()?.parse().ok()?;
    Some(Level { at: (v * 100.).round().clamp(0., 100.) as u8, muted: s.contains("MUTED") })
}

/// `Volume: front-left: 26214 /  40% / -23.88 dB, …` and `Mute: no`
fn pactl_level(volume: &str, mute: &str) -> Option<Level> {
    let at: u32 = volume.split_whitespace().find_map(|w| w.strip_suffix('%')?.parse().ok())?;
    Some(Level { at: at.min(100) as u8, muted: mute.contains("yes") })
}

// -- Power

fn bus(system: bool) -> Result<Connection, Failed> {
    let b = if system { connection::Builder::system() } else { connection::Builder::session() };
    b.map_err(|_| Failed::NotHere)?.method_timeout(Duration::from_secs(10)).build().map_err(|_| Failed::NotHere)
}

fn refused(e: zbus::Error) -> Failed {
    match &e {
        zbus::Error::MethodError(n, _, _) if ["AccessDenied", "InteractiveAuthorizationRequired", "BlockedByInhibitorLock", "NotInRunning", "OperationInProgress"].iter().any(|x| n.ends_with(x)) => Failed::Refused,
        zbus::Error::MethodError(n, _, _) if n.ends_with("ServiceUnknown") || n.ends_with("NameHasNoOwner") => Failed::NotHere,
        // Only the name of the error: its text may have the name of a program.
        zbus::Error::MethodError(n, _, _) => other(n),
        e => other(e),
    }
}

fn owned(c: &Connection, name: &str) -> bool {
    c.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "NameHasOwner", &(name,)).ok().and_then(|m| m.body().deserialize().ok()).unwrap_or(false)
}

const LOGIND: &str = "org.freedesktop.login1";
const MANAGER: (&str, &str) = ("/org/freedesktop/login1", "org.freedesktop.login1.Manager");
const SESSION: (&str, &str) = ("/org/freedesktop/login1/session/auto", "org.freedesktop.login1.Session");

pub fn power(to: Power) -> Result<(), Failed> {
    match to {
        Power::Lock => lock(),
        Power::Sleep => logind("Suspend"),
        Power::Restart | Power::Off => leave(to == Power::Restart),
    }
}

/// logind, without asking for a password and without passing over who objects.
fn logind(what: &str) -> Result<(), Failed> {
    let c = bus(true)?;
    let can: String = c.call_method(Some(LOGIND), MANAGER.0, Some(MANAGER.1), format!("Can{what}"), &()).map_err(refused)?.body().deserialize().map_err(other)?;
    match can.as_str() {
        "yes" => c.call_method(Some(LOGIND), MANAGER.0, Some(MANAGER.1), what, &(false,)).map(drop).map_err(refused),
        "na" => Err(Failed::NotHere),
        _ => Err(Failed::Refused),
    }
}

/// The desktop closes the programs one by one and lets each one object; logind alone would not ask them. So logind is
/// only for the sessions without a manager.
fn leave(again: bool) -> Result<(), Failed> {
    bus(false).ok().and_then(|c| manager(&c, again)).unwrap_or_else(|| logind(if again { "Reboot" } else { "PowerOff" }))
}

/// The manager of the session, if it has one of those Folio knows.
fn manager(c: &Connection, again: bool) -> Option<Result<(), Failed>> {
    let call = |name: &str, path: &str, iface: &str, methods: &[&str], arg: bool| -> Result<(), Failed> {
        let mut last = Err(Failed::NotHere);
        for m in methods {
            let r = if arg { c.call_method(Some(name), path, Some(iface), *m, &(true,)) } else { c.call_method(Some(name), path, Some(iface), *m, &()) };
            last = match r {
                Ok(_) => return Ok(()),
                // It answers when the person has: the order is taken.
                Err(zbus::Error::InputOutput(e)) if e.kind() == std::io::ErrorKind::TimedOut => return Ok(()),
                Err(e) => Err(refused(e)),
            };
            if last == Err(Failed::Refused) {
                break;
            }
        }
        last
    };
    const GNOME: &str = "org.gnome.SessionManager";
    const KDE: &str = "org.kde.Shutdown";
    const XFCE: &str = "org.xfce.SessionManager";
    const LXQT: &str = "org.lxqt.session";
    if owned(c, GNOME) {
        // GNOME, Cinnamon, Budgie and Unity; MATE only has `RequestReboot`.
        Some(call(GNOME, "/org/gnome/SessionManager", GNOME, if again { &["Reboot", "RequestReboot"] } else { &["Shutdown", "RequestShutdown"] }, false))
    } else if owned(c, "org.kde.ksmserver") || owned(c, KDE) {
        Some(call(KDE, "/Shutdown", KDE, if again { &["logoutAndReboot"] } else { &["logoutAndShutdown"] }, false))
    } else if owned(c, XFCE) {
        // `true`: it may keep the session for the next time.
        Some(call(XFCE, "/org/xfce/SessionManager", "org.xfce.Session.Manager", if again { &["Restart"] } else { &["Shutdown"] }, true))
    } else if owned(c, LXQT) {
        Some(call(LXQT, "/LXQtSession", LXQT, if again { &["reboot"] } else { &["powerOff"] }, false))
    } else {
        None
    }
}

/// Who locks each desktop, and whether its order takes a text.
const LOCKERS: [(&str, &str, bool); 5] = [
    // GNOME also owns the name of freedesktop.org, but only KDE locks with it.
    ("org.gnome.ScreenSaver", "/org/gnome/ScreenSaver", false),
    ("org.cinnamon.ScreenSaver", "/org/cinnamon/ScreenSaver", true),
    ("org.mate.ScreenSaver", "/org/mate/ScreenSaver", false),
    ("org.xfce.ScreenSaver", "/org/xfce/ScreenSaver", false),
    ("org.freedesktop.ScreenSaver", "/org/freedesktop/ScreenSaver", false),
];

fn lock() -> Result<(), Failed> {
    if let Ok(c) = bus(false) {
        for (name, path, says) in LOCKERS {
            if owned(&c, name) {
                let done = if says { c.call_method(Some(name), path, Some(name), "Lock", &("",)) } else { c.call_method(Some(name), path, Some(name), "Lock", &()) };
                if done.is_ok() {
                    return Ok(());
                }
            }
        }
    }
    // The rest hear it from logind, if somebody is listening: it is only believed once they say that it is locked.
    let c = bus(true)?;
    c.call_method(Some(LOGIND), SESSION.0, Some(SESSION.1), "Lock", &()).map_err(refused)?;
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        if hinted(&c) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    Err(other("nobody said that it is locked"))
}

/// logind was told that it is locked.
fn hinted(c: &Connection) -> bool {
    let hint = c.call_method(Some(LOGIND), SESSION.0, Some("org.freedesktop.DBus.Properties"), "Get", &(SESSION.1, "LockedHint")).ok().and_then(|m| m.body().deserialize::<zbus::zvariant::OwnedValue>().ok());
    hint.is_some_and(|v| bool::try_from(v).unwrap_or(false))
}

pub fn locked() -> bool {
    // Asked every few seconds: the two connections are kept while they work.
    static KEPT: Mutex<[Option<Connection>; 2]> = Mutex::new([None, None]);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    for (i, c) in kept.iter_mut().enumerate() {
        if c.as_ref().is_some_and(|c| c.inner().is_closed()) {
            *c = None;
        }
        if c.is_none() {
            *c = bus(i == 1).ok();
        }
    }
    let active = |c: &Connection| {
        LOCKERS.iter().any(|(name, path, _)| owned(c, name) && c.call_method(Some(*name), *path, Some(*name), "GetActive", &()).ok().and_then(|m| m.body().deserialize().ok()).unwrap_or(false))
    };
    kept[1].as_ref().is_some_and(hinted) || kept[0].as_ref().is_some_and(active)
}

// -- Files

/// There is no index that every Linux has: the folders are walked.
pub fn index(_: &Wanted, _: Option<&Path>, _: &dyn Fn() -> bool) -> Option<Vec<PathBuf>> {
    None
}

pub fn hidden(_: &std::fs::DirEntry) -> bool {
    false
}

// -- Voice

trait Both: Read + Write + Send {}
impl<T: Read + Write + Send> Both for T {}

/// A conversation with Speech Dispatcher.
struct Talk {
    lines: BufReader<Box<dyn Both>>,
    /// To say «quiet» from another thread.
    also: Box<dyn Both>,
    /// What it told while it was being asked something else.
    early: Vec<(u16, Vec<String>)>,
}

/// `SPEECHD_ADDRESS` (`unix_socket:/path`, `inet_socket:host:port`) or its usual place.
fn connect() -> std::io::Result<Talk> {
    let a = var("SPEECHD_ADDRESS");
    if let Some(at) = a.strip_prefix("inet_socket") {
        let mut p = at.trim_start_matches(':').splitn(2, ':');
        let host = p.next().filter(|h| !h.is_empty()).unwrap_or("127.0.0.1");
        let s = std::net::TcpStream::connect((host, p.next().and_then(|n| n.parse().ok()).unwrap_or(6560)))?;
        return Ok(Talk { also: Box::new(s.try_clone()?), lines: BufReader::new(Box::new(s)), early: Vec::new() });
    }
    let path = a.strip_prefix("unix_socket:").filter(|p| !p.is_empty()).map(PathBuf::from).or_else(|| dirs::runtime_dir().or_else(dirs::cache_dir).map(|d| d.join("speech-dispatcher/speechd.sock")));
    let s = UnixStream::connect(path.ok_or(std::io::ErrorKind::NotFound)?)?;
    Ok(Talk { also: Box::new(s.try_clone()?), lines: BufReader::new(Box::new(s)), early: Vec::new() })
}

impl Talk {
    /// Starting it, as its own clients do, when it was not running.
    fn new() -> Result<Talk, Failed> {
        let mut t = match connect() {
            Ok(t) => t,
            Err(_) => {
                let s = Command::new("speech-dispatcher").arg("--spawn").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map_err(|_| Failed::NotHere)?;
                if !s.success() {
                    return Err(Failed::NotHere);
                }
                connect().map_err(|e| other(e.kind()))?
            }
        };
        t.ask("SET SELF CLIENT_NAME folio:folio:quill")?;
        Ok(t)
    }

    /// Writes a line and reads its answer, without its last line («OK …»). What is not between 200 and 299 is a no.
    fn ask(&mut self, line: &str) -> Result<Vec<String>, Failed> {
        self.lines.get_mut().write_all(format!("{line}\r\n").as_bytes()).map_err(|e| other(e.kind()))?;
        self.answer()
    }

    fn answer(&mut self) -> Result<Vec<String>, Failed> {
        loop {
            let (code, lines) = answer(&mut self.lines)?;
            match code {
                200..=299 => return Ok(lines),
                700..=799 => self.early.push((code, lines)),
                _ => return Err(other(format!("ssip {code}"))),
            }
        }
    }

    /// Those of each engine. The one called «dummy» only plays a recording that says that there is no other.
    fn voices(&mut self) -> Vec<Voice> {
        let mut out = Vec::new();
        for m in self.ask("LIST OUTPUT_MODULES").unwrap_or_default().into_iter().filter(|m| m != "dummy") {
            if self.ask(&format!("SET SELF OUTPUT_MODULE {m}")).is_ok() {
                out.extend(self.ask("LIST SYNTHESIS_VOICES").unwrap_or_default().iter().filter_map(|l| ssip::voice(l, &m)));
            }
        }
        out
    }
}

/// A whole answer: its code and its lines, without the last one.
fn answer(from: &mut impl BufRead) -> Result<(u16, Vec<String>), Failed> {
    let mut all = Vec::new();
    loop {
        let mut l = String::new();
        if from.read_line(&mut l).map_err(|e| other(e.kind()))? == 0 {
            return Err(other("ssip closed"));
        }
        let l = l.trim_end();
        let (Some(code), Some(rest)) = (l.get(..3).and_then(|c| c.parse().ok()), l.get(4..)) else { return Err(other("ssip answer")) };
        if l.as_bytes()[3] != b'-' {
            return Ok((code, all));
        }
        all.push(rest.to_string());
    }
}

pub fn voices() -> Vec<Voice> {
    Talk::new().map(|mut t| t.voices()).unwrap_or_default()
}

/// What is being said; empty once it is silenced.
type Now = Arc<Mutex<Option<Box<dyn Both>>>>;

#[derive(Default)]
pub struct Mouth(Mutex<Now>);

impl Mouth {
    pub fn say(&self, text: &str, how: &How, on: On) -> Result<(), Failed> {
        let mut t = Talk::new()?;
        let all = t.voices();
        let v = pick(&all, how, &lang().split('.').next().unwrap_or("").replace('_', "-")).ok_or(Failed::NotHere)?;
        let (module, name) = v.id.split_once('/').ok_or(Failed::NotHere)?;
        let rate = match how.speed {
            Speed::Slow => -30,
            Speed::Normal => 0,
            Speed::Fast => 35,
        };
        for l in [
            format!("SET SELF OUTPUT_MODULE {module}"),
            format!("SET SELF LANGUAGE {}", v.lang),
            format!("SET SELF SYNTHESIS_VOICE {name}"),
            format!("SET SELF RATE {rate}"),
            "SET SELF PUNCTUATION none".into(),
            "SET SELF SSML_MODE on".into(),
            "SET SELF NOTIFICATION ALL on".into(),
            "SET SELF PRIORITY text".into(),
        ] {
            t.ask(&l)?;
        }
        let (pieces, words) = ssip::messages(text);
        // In a block: loose, the last one would silence the rest.
        t.ask("BLOCK BEGIN")?;
        for p in &pieces {
            t.ask("SPEAK")?;
            t.lines.get_mut().write_all(p.as_bytes()).map_err(|e| other(e.kind()))?;
            t.answer()?;
        }
        t.ask("BLOCK END")?;
        let Talk { mut lines, also, early } = t;
        let now: Now = Arc::new(Mutex::new(Some(also)));
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = now.clone();
        std::thread::Builder::new()
            .name("folio-voice".into())
            .spawn(move || {
                let (mut early, mut left, mut next) = (early.into_iter(), pieces.len(), 0);
                while left > 0 {
                    let event = match early.next().map_or_else(|| answer(&mut lines), Ok) {
                        Ok((code, l)) => ssip::event(code, &l),
                        Err(_) => Event::Cut,
                    };
                    // Up to which word: also the ones whose mark got lost.
                    let upto = match event {
                        Event::Mark(i) => i + 1,
                        Event::End => {
                            left -= 1;
                            if left == 0 { words.len() } else { next }
                        }
                        Event::Cut => {
                            left = 0;
                            next
                        }
                        Event::Other => continue,
                    };
                    // Held while it is told: `stop` returns when nothing more can come.
                    let alive = now.lock().unwrap_or_else(|e| e.into_inner());
                    if alive.is_none() {
                        return;
                    }
                    for w in words.iter().take(upto).skip(next) {
                        on(Said::Word(w.clone()));
                    }
                    next = next.max(upto);
                }
                if let Some(mut s) = now.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    let _ = s.write_all(b"QUIT\r\n");
                    on(Said::End);
                }
            })
            .map_err(other)?;
        Ok(())
    }

    pub fn stop(&self) {
        let now = std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()));
        let s = now.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut s) = s {
            let _ = s.write_all(b"CANCEL SELF\r\nQUIT\r\n");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn levels() {
        assert_eq!(wpctl_level("Volume: 0.40 [MUTED]\n"), Some(Level { at: 40, muted: true }));
        assert_eq!(wpctl_level("Volume: 1.25\n"), Some(Level { at: 100, muted: false }));
        assert_eq!(wpctl_level("Translate ID error"), None);
        let v = "Volume: front-left: 26214 /  40% / -23.88 dB,   front-right: 26214 /  40% / -23.88 dB\n        balance 0.00\n";
        assert_eq!(pactl_level(v, "Mute: yes\n"), Some(Level { at: 40, muted: true }));
        assert_eq!(pactl_level("", "Mute: no"), None);
    }

    #[test]
    fn answers_of_speech_dispatcher() {
        let mut r = std::io::Cursor::new("249-a\tes\tnone\r\n249-b\ten\tnone\r\n249 OK\r\n700-1\r\n");
        assert_eq!(answer(&mut r).unwrap(), (249, vec!["a\tes\tnone".to_string(), "b\ten\tnone".to_string()]));
        assert!(answer(&mut r).is_err());
    }

    struct Session(mpsc::Sender<&'static str>);
    #[zbus::interface(name = "org.gnome.SessionManager")]
    impl Session {
        fn shutdown(&self) {
            self.0.send("off").unwrap();
        }
        /// As in MATE, there is no `Reboot`.
        fn request_reboot(&self) {
            self.0.send("restart").unwrap();
        }
    }

    /// Against a session manager made here, and only when it is asked for: with the real one it would be the end of the
    /// session. `FOLIO_TEST_FAKE_SESSION=1 dbus-run-session cargo test -p folio-hands`.
    #[test]
    fn a_session_manager_is_told() {
        if std::env::var_os("FOLIO_TEST_FAKE_SESSION").is_none() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        // It fails if there is another one.
        let _c = connection::Builder::session().unwrap().name("org.gnome.SessionManager").unwrap().serve_at("/org/gnome/SessionManager", Session(tx)).unwrap().build().unwrap();
        let c = bus(false).unwrap();
        assert_eq!((manager(&c, false), manager(&c, true)), (Some(Ok(())), Some(Ok(()))));
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), ["off", "restart"]);
    }
}
