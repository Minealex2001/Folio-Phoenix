//! Which programs are capturing from a microphone right now, so Folio can notice a call starting (Teams, Zoom,
//! Meet in a browser...). This only asks the system who holds an input stream: it never opens, reads or keeps
//! audio, and it never looks at window titles.
//!
//! - Windows: WASAPI audio sessions on every active capture endpoint ([`win`]).
//! - macOS 14+: Core Audio process objects and their "running input" flag; older macOS only knows whether the
//!   default input device is in use somewhere ([`macos`]).
//! - Linux: PipeWire capture streams linked to a source node, not to a sink's monitor ([`linux`]).
//!
//! In debug builds `FOLIO_FAKE_MIC_USERS=<file>` replaces the system with a file read on every call (one line per
//! program: `exe pid name...`; a missing or empty file means nobody), to try the app without real calls.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod win;

/// A program capturing from a microphone right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MicUser {
    /// Its process id; 0 when the system does not say which program it is (see `exe`).
    pub pid: u32,
    /// The executable's file name without directory or extension, as the system has it
    /// (`ms-teams`, `Zoom`, `zoom.us`, `firefox`, `chrome`); empty when unknown.
    pub exe: String,
    /// The name the system or the program gives itself (`Microsoft Teams`, a macOS bundle id such as
    /// `us.zoom.xos`, PipeWire's `application.name`); empty when none.
    pub name: String,
}

/// The meetings worker's executable; it captures for Folio, so it never counts as somebody else.
const WORKER_EXE: &str = "folio-meeting-worker";

/// The programs capturing from any microphone now, Folio itself excluded. Blocking; called every few seconds
/// from a background thread, so it must be cheap (tens of ms) and leave nothing open between calls (or keep one
/// helper thread for the whole process, if the system needs a running loop). `Err` when the system cannot be
/// asked (no audio service, API missing): Folio then says detection is not available.
pub fn mic_users() -> Result<Vec<MicUser>, String> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("FOLIO_FAKE_MIC_USERS") {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        return Ok(own_excluded(parse_fake(&text)));
    }
    sys_mic_users().map(own_excluded)
}

#[cfg(windows)]
fn sys_mic_users() -> Result<Vec<MicUser>, String> {
    win::mic_users()
}

#[cfg(target_os = "macos")]
fn sys_mic_users() -> Result<Vec<MicUser>, String> {
    macos::mic_users()
}

#[cfg(target_os = "linux")]
fn sys_mic_users() -> Result<Vec<MicUser>, String> {
    linux::mic_users()
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn sys_mic_users() -> Result<Vec<MicUser>, String> {
    Err("microphone users are not known on this system".into())
}

/// Drops Folio (by pid) and its meetings worker (by executable), and repeats of the same program.
fn own_excluded(users: Vec<MicUser>) -> Vec<MicUser> {
    let me = std::process::id();
    let mut out: Vec<MicUser> = Vec::with_capacity(users.len());
    for u in users {
        if (u.pid != 0 && u.pid == me) || u.exe.eq_ignore_ascii_case(WORKER_EXE) {
            continue;
        }
        if !out.contains(&u) {
            out.push(u);
        }
    }
    out
}

/// The fake list: one program per line, `exe pid name...`; blank lines and `#` comments are skipped, and so is a
/// line whose pid is not a number. `-` as the exe means unknown (empty).
fn parse_fake(text: &str) -> Vec<MicUser> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(3, char::is_whitespace);
        let exe = parts.next().unwrap_or_default();
        let Some(Ok(pid)) = parts.next().map(|p| p.trim().parse::<u32>()) else {
            continue;
        };
        let name = parts.next().unwrap_or_default().trim();
        out.push(MicUser { pid, exe: if exe == "-" { String::new() } else { exe.to_string() }, name: name.to_string() });
    }
    out
}

/// The file name of an executable path; on Windows without its extension (`ms-teams.exe` → `ms-teams`). Elsewhere
/// the name is kept whole: `zoom.us` is a whole macOS executable name.
#[cfg_attr(not(any(windows, target_os = "macos", target_os = "linux")), allow(dead_code))]
fn exe_name(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    if cfg!(windows) {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".exe") {
            return name[..name.len() - 4].to_string();
        }
    }
    name.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(pid: u32, exe: &str, name: &str) -> MicUser {
        MicUser { pid, exe: exe.into(), name: name.into() }
    }

    #[test]
    fn fake_file_lines() {
        let text = "\n# a comment\nms-teams 4321 Microsoft Teams\nzoom.us 77 us.zoom.xos\nfirefox 12\n- 0\nbroken nope Name\n  chrome\t9  Google Chrome  \n";
        assert_eq!(
            parse_fake(text),
            vec![
                user(4321, "ms-teams", "Microsoft Teams"),
                user(77, "zoom.us", "us.zoom.xos"),
                user(12, "firefox", ""),
                user(0, "", ""),
                user(9, "chrome", "Google Chrome"),
            ]
        );
        assert!(parse_fake("").is_empty());
        assert!(parse_fake("   \n\n").is_empty());
    }

    #[test]
    fn folio_and_its_worker_are_not_users() {
        let me = std::process::id();
        let list = vec![
            user(me, "folio", "Folio"),
            user(55, "folio-meeting-worker", ""),
            user(56, "Folio-Meeting-Worker", ""),
            user(0, "", ""),
            user(7, "Zoom", "Zoom Meetings"),
            user(7, "Zoom", "Zoom Meetings"),
        ];
        assert_eq!(own_excluded(list), vec![user(0, "", ""), user(7, "Zoom", "Zoom Meetings")]);
    }

    #[test]
    fn executable_names() {
        assert_eq!(exe_name("/Applications/zoom.us.app/Contents/MacOS/zoom.us"), "zoom.us");
        assert_eq!(exe_name("/usr/lib/firefox/firefox"), "firefox");
        assert_eq!(exe_name(""), "");
        if cfg!(windows) {
            assert_eq!(exe_name(r"C:\Program Files\WindowsApps\MSTeams\ms-teams.exe"), "ms-teams");
            assert_eq!(exe_name(r"C:\x\Zoom.EXE"), "Zoom");
        } else {
            assert_eq!(exe_name("tool.exe"), "tool.exe");
        }
    }

    /// The real system: never panics, and Folio's test process is never in the list.
    #[test]
    fn asking_the_system_never_lists_ourselves() {
        if let Ok(list) = sys_mic_users().map(own_excluded) {
            assert!(list.iter().all(|u| u.pid != std::process::id()));
        }
    }
}
