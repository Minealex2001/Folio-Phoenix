//! «Abrir Folio al iniciar Windows»: a value under HKCU `Software\Microsoft\Windows\CurrentVersion\Run`
//! that starts this executable hidden in the tray (`--background`). The switch shows what the registry
//! really says: missing, or pointing at another executable or data folder, reads as off.
//!
//! Each edition (Folio, Folio Nightly, development) has its own name from the build identity, and `FOLIO_AUTOSTART_NAME` overrides the name
//! (tests use it so they never touch the real entry).

use std::path::Path;

#[cfg(windows)]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// The registry value name for this build.
pub fn value_name() -> String {
    std::env::var("FOLIO_AUTOSTART_NAME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| folio_update::identity().autostart_name.to_string())
}

/// The command written to the registry: the executable, `--background`, and the data folder when
/// Folio was started with one (so autostart opens the same folder).
pub fn command_line(exe: &Path, data_dir: Option<&Path>) -> String {
    let mut s = format!("\"{}\" --background", exe.display());
    if let Some(d) = data_dir {
        s.push_str(&format!(" --data-dir \"{}\"", d.display()));
    }
    s
}

/// Whether a registry value starts this Folio the way `command_line` would (case and spacing aside).
pub fn is_ours(value: &str, expected: &str) -> bool {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    norm(value) == norm(expected)
}

fn expected(data_dir: Option<&Path>) -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    // Windows starts it from another working folder: a relative --data-dir must be made absolute.
    let dir = data_dir.map(|d| std::path::absolute(d).unwrap_or_else(|_| d.to_path_buf()));
    Some(command_line(&exe, dir.as_deref()))
}

/// What the registry says now.
pub fn is_enabled(data_dir: Option<&Path>) -> bool {
    #[cfg(windows)]
    if folio_update::store::packaged() {
        return packaged::is_enabled();
    }
    match (read(&value_name()), expected(data_dir)) {
        (Some(v), Some(e)) => is_ours(&v, &e),
        _ => false,
    }
}

/// Write or remove the value. Returns what the registry says afterwards.
pub fn set_enabled(on: bool, data_dir: Option<&Path>) -> bool {
    let name = value_name();
    crate::diag::info("autostart: change requested", &[("action", if on { "enable" } else { "disable" }.into())]);
    #[cfg(windows)]
    if folio_update::store::packaged() {
        return packaged::set_enabled(on);
    }
    if on {
        if let Some(cmd) = expected(data_dir)
            && let Err(e) = write(&name, &cmd)
        {
            crate::diag::error("autostart: could not enable", &[("error", crate::diag::err(&e))]);
        }
    } else if read(&name).is_some() {
        // Only our own entry is removed; a value of the same name pointing elsewhere is left alone.
        if expected(data_dir).is_some_and(|e| read(&name).is_some_and(|v| is_ours(&v, &e)))
            && let Err(e) = delete(&name)
        {
            crate::diag::error("autostart: could not disable", &[("error", crate::diag::err(&e))]);
        }
    }
    let now = is_enabled(data_dir);
    crate::diag::info("autostart: final state", &[("enabled", now.into()), ("requested", on.into())]);
    now
}

#[cfg(windows)]
fn read(name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let (key, val) = (crate::instance::wide(RUN_KEY), crate::instance::wide(name));
    let mut buf = vec![0u16; 2048];
    let mut bytes = (buf.len() * 2) as u32;
    // SAFETY: null-terminated strings, a buffer of `bytes` bytes and its size.
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut bytes) };
    if r != 0 {
        return None;
    }
    let n = (bytes as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..n.min(buf.len())]))
}

#[cfg(windows)]
fn write(name: &str, cmd: &str) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
    let (key, val, data) = (crate::instance::wide(RUN_KEY), crate::instance::wide(name), crate::instance::wide(cmd));
    // SAFETY: null-terminated strings; the data size includes the terminator, as REG_SZ expects.
    let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) };
    if r == 0 { Ok(()) } else { Err(format!("error {r}")) }
}

#[cfg(windows)]
fn delete(name: &str) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteKeyValueW};
    let (key, val) = (crate::instance::wide(RUN_KEY), crate::instance::wide(name));
    // SAFETY: null-terminated strings.
    let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr()) };
    if r == 0 { Ok(()) } else { Err(format!("error {r}")) }
}

/// Whether the system opened Folio with the session, and so without its window. In a package there is no `--background`
/// to say it: Windows tells which way it was started.
pub fn started_by_the_system() -> bool {
    #[cfg(windows)]
    if folio_update::store::packaged() {
        return packaged::started_by_the_system();
    }
    std::env::args().any(|a| a == "--background")
}

/// In a package (Microsoft Store) the Run value is of nobody else: the manifest declares a startup task
/// (https://learn.microsoft.com/uwp/api/windows.applicationmodel.startuptask) and Windows keeps whether it is on. If the
/// person turned it off in the Task Manager, only they can turn it on again.
#[cfg(windows)]
mod packaged {
    use windows::ApplicationModel::{Activation::ActivationKind, AppInstance, StartupTask, StartupTaskState};
    use windows::core::HSTRING;

    /// As in `deploy/msix/AppxManifest.xml`.
    const TASK: &str = "FolioStart";

    fn on(s: StartupTaskState) -> bool {
        s == StartupTaskState::Enabled || s == StartupTaskState::EnabledByPolicy
    }

    /// Its answers are waited for on a thread of its own: the one of the interface cannot stop.
    fn ask(f: impl FnOnce(StartupTask) -> windows::core::Result<bool> + Send + 'static) -> bool {
        let r = std::thread::spawn(move || StartupTask::GetAsync(&HSTRING::from(TASK)).and_then(|t| t.join()).and_then(f)).join();
        match r {
            Ok(Ok(on)) => on,
            Ok(Err(e)) => {
                crate::diag::error("autostart: the startup task did not answer", &[("error", crate::diag::err(&e))]);
                false
            }
            Err(_) => false,
        }
    }

    pub fn is_enabled() -> bool {
        ask(|t| Ok(on(t.State()?)))
    }

    pub fn set_enabled(want: bool) -> bool {
        ask(move |t| {
            if want {
                return Ok(on(t.RequestEnableAsync()?.join()?));
            }
            t.Disable()?;
            Ok(on(t.State()?))
        })
    }

    pub fn started_by_the_system() -> bool {
        AppInstance::GetActivatedEventArgs().and_then(|a| a.Kind()).is_ok_and(|k| k == ActivationKind::StartupTask)
    }
}

// macOS: a LaunchAgent, `~/Library/LaunchAgents/<label>.plist` (works for the bare binary and for the
// bundle; `SMAppService` would need a signed bundle). Linux: an XDG autostart entry,
// `$XDG_CONFIG_HOME/autostart/<file>.desktop`. Both hold the same command as on Windows, as arguments.

#[cfg_attr(windows, allow(unused_imports))]
pub use entry::*;

/// The entry files' content, kept pure so every system tests it.
#[cfg_attr(windows, allow(dead_code))]
mod entry {
    /// The arguments of a `command_line` (double-quoted parts kept together, quotes removed).
    pub fn split_args(cmd: &str) -> Vec<String> {
        let (mut out, mut cur, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
        for c in cmd.chars() {
            match c {
                '"' => (quoted, any) = (!quoted, true),
                c if c.is_whitespace() && !quoted => {
                    if any {
                        out.push(std::mem::take(&mut cur));
                    }
                    any = false;
                }
                c => {
                    cur.push(c);
                    any = true;
                }
            }
        }
        if any {
            out.push(cur);
        }
        out
    }

    /// Back to the `command_line` form: everything but the flags is quoted.
    pub fn join_args(args: &[String]) -> String {
        args.iter().map(|a| if a.starts_with("--") { a.clone() } else { format!("\"{a}\"") }).collect::<Vec<_>>().join(" ")
    }

    /// A file name from the value name: `Folio (desarrollo)` → `folio-desarrollo`.
    pub fn slug(name: &str) -> String {
        let s: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-")
    }

    fn xml_escape(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
    }

    fn xml_unescape(s: &str) -> String {
        s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
    }

    /// The LaunchAgent property list for `cmd`.
    pub fn launch_agent(label: &str, cmd: &str) -> String {
        let args: String = split_args(cmd).iter().map(|a| format!("\n        <string>{}</string>", xml_escape(a))).collect();
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n    <key>Label</key>\n    <string>{}</string>\n    <key>ProgramArguments</key>\n    <array>{args}\n    </array>\n    <key>RunAtLoad</key>\n    <true/>\n</dict>\n</plist>\n",
            xml_escape(label)
        )
    }

    /// The command a LaunchAgent written by [`launch_agent`] runs.
    pub fn launch_agent_command(plist: &str) -> Option<String> {
        let arr = plist.split("<key>ProgramArguments</key>").nth(1)?.split("</array>").next()?;
        let args: Vec<String> = arr.split("<string>").skip(1).filter_map(|p| p.split("</string>").next()).map(xml_unescape).collect();
        (!args.is_empty()).then(|| join_args(&args))
    }

    /// Quote one argument for a desktop entry's `Exec` key (freedesktop rules).
    fn exec_quote(a: &str) -> String {
        let mut s = String::from("\"");
        for c in a.chars() {
            if matches!(c, '"' | '`' | '$' | '\\') {
                s.push('\\');
            }
            s.push(c);
        }
        s.push('"');
        s.replace('%', "%%")
    }

    /// The XDG autostart entry for `cmd`.
    pub fn desktop_entry(name: &str, cmd: &str) -> String {
        let exec: Vec<String> = split_args(cmd).iter().map(|a| if a.starts_with("--") { a.clone() } else { exec_quote(a) }).collect();
        format!("[Desktop Entry]\nType=Application\nName={name}\nExec={}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n", exec.join(" "))
    }

    /// The command a desktop entry written by [`desktop_entry`] runs.
    pub fn desktop_entry_command(entry: &str) -> Option<String> {
        let exec = entry.lines().find_map(|l| l.strip_prefix("Exec="))?.replace("%%", "%");
        let (mut args, mut cur, mut quoted, mut esc, mut any) = (Vec::new(), String::new(), false, false, false);
        for c in exec.chars() {
            if esc {
                cur.push(c);
                esc = false;
            } else if quoted && c == '\\' {
                esc = true;
            } else if c == '"' {
                (quoted, any) = (!quoted, true);
            } else if c == ' ' && !quoted {
                if any {
                    args.push(std::mem::take(&mut cur));
                }
                any = false;
            } else {
                cur.push(c);
                any = true;
            }
        }
        if any {
            args.push(cur);
        }
        (!args.is_empty()).then(|| join_args(&args))
    }
}

#[cfg(not(windows))]
fn entry_path(name: &str) -> Option<std::path::PathBuf> {
    let home = std::path::PathBuf::from(std::env::var_os("HOME")?);
    Some(if cfg!(target_os = "macos") {
        home.join("Library").join("LaunchAgents").join(format!("app.folio.{}.plist", slug(name)))
    } else {
        let config = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).unwrap_or_else(|| home.join(".config"));
        config.join("autostart").join(format!("{}.desktop", slug(name)))
    })
}

#[cfg(not(windows))]
fn read(name: &str) -> Option<String> {
    let text = std::fs::read_to_string(entry_path(name)?).ok()?;
    if cfg!(target_os = "macos") { launch_agent_command(&text) } else { desktop_entry_command(&text) }
}

#[cfg(not(windows))]
fn write(name: &str, cmd: &str) -> Result<(), String> {
    let path = entry_path(name).ok_or("no HOME")?;
    let text = if cfg!(target_os = "macos") { launch_agent(&format!("app.folio.{}", slug(name)), cmd) } else { desktop_entry(name, cmd) };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, text).map_err(|e| e.to_string())
}

#[cfg(not(windows))]
fn delete(name: &str) -> Result<(), String> {
    match entry_path(name).map(std::fs::remove_file) {
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_command_starts_hidden_and_keeps_the_data_folder() {
        let exe = PathBuf::from(r"C:\Program Files\Folio\folio.exe");
        assert_eq!(command_line(&exe, None), r#""C:\Program Files\Folio\folio.exe" --background"#);
        assert_eq!(
            command_line(&exe, Some(Path::new(r"D:\datos folio"))),
            r#""C:\Program Files\Folio\folio.exe" --background --data-dir "D:\datos folio""#
        );
    }

    #[test]
    fn another_executable_or_folder_reads_as_off() {
        let exe = PathBuf::from(r"C:\Folio\folio.exe");
        let ours = command_line(&exe, None);
        assert!(is_ours(&ours, &ours));
        assert!(is_ours(&ours.to_uppercase().replace(' ', "  "), &ours));
        assert!(!is_ours(r#""C:\Otro\folio.exe" --background"#, &ours));
        assert!(!is_ours(&command_line(&exe, Some(Path::new(r"C:\x"))), &ours));
        assert!(!is_ours(r#""C:\Folio\folio.exe""#, &ours), "without --background the window would show");
    }

    #[test]
    fn macos_and_linux_entries_give_back_the_same_command() {
        let cmd = command_line(Path::new("/Applications/Folio.app/Contents/MacOS/folio"), Some(Path::new("/Users/x/datos & <folio> $1 50%")));
        assert_eq!(split_args(&cmd), ["/Applications/Folio.app/Contents/MacOS/folio", "--background", "--data-dir", "/Users/x/datos & <folio> $1 50%"]);
        assert_eq!(join_args(&split_args(&cmd)), cmd);
        let plist = launch_agent("app.folio.folio-desarrollo", &cmd);
        assert!(plist.contains("<key>RunAtLoad</key>") && plist.contains("&amp; &lt;folio&gt;"));
        assert_eq!(launch_agent_command(&plist).as_deref(), Some(cmd.as_str()));
        let entry = desktop_entry("Folio", &cmd);
        assert!(entry.contains(r#"Exec="/Applications/Folio.app/Contents/MacOS/folio" --background --data-dir "/Users/x/datos & <folio> \$1 50%%""#), "{entry}");
        assert_eq!(desktop_entry_command(&entry).as_deref(), Some(cmd.as_str()));
        assert_eq!(slug("Folio (desarrollo)"), "folio-desarrollo");
        assert!(is_ours(&launch_agent_command(&plist).unwrap(), &cmd));
    }

    #[test]
    fn editions_never_share_the_value_name_nor_the_entry_files() {
        use folio_update::channel::identity_of;
        use folio_update::Edition;
        let names: Vec<&str> = [Edition::Main, Edition::Nightly, Edition::Dev].iter().map(|e| identity_of(*e).autostart_name).collect();
        let slugs: std::collections::HashSet<String> = names.iter().map(|n| slug(n)).collect();
        assert_eq!(slugs.len(), 3, "LaunchAgent labels and XDG file names differ: {names:?}");
        assert_eq!(slug("Folio Nightly"), "folio-nightly");
        assert_eq!(slug("Folio"), "folio");
        // SAFETY of the env read: tests in this module never set the variable.
        if std::env::var("FOLIO_AUTOSTART_NAME").is_err() {
            let n = value_name();
            assert_eq!(n, folio_update::identity().autostart_name);
            if cfg!(debug_assertions) {
                assert_ne!(n, "Folio");
            }
        }
    }
}
