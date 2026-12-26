//! The command line (docs/INSTALADOR.md, «Línea de órdenes»), with the Inno Setup switches older Folio versions use
//! to update (`/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /FOLIORELAUNCH=1`). Inno's own switches
//! are case-insensitive and `/LOG=` takes a file: <https://jrsoftware.org/ishelp/topic_setupcmdline.htm>.

use std::path::PathBuf;

use folio_i18n::Lang;

/// What to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Install or update (the default).
    Install,
    /// Uninstall (`--uninstall`, or `uninstall.exe`).
    Uninstall,
    /// `--pack <folder> --out <file>`: make the installer that is published.
    Pack { src: PathBuf, out: PathBuf },
    /// `--help`.
    Help,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub action: Action,
    /// No window; the exit code says how it went ([`ExitCode`]).
    pub silent: bool,
    /// Start `folio.exe --updated` when done.
    pub relaunch: bool,
    pub dir: Option<PathBuf>,
    /// `Some(true)` with `--desktop-shortcut`; `None` keeps what the installation had (or the default: no).
    pub desktop: Option<bool>,
    /// `Some(false)` with `--no-start-menu`; `None` keeps what the installation had (or the default: yes).
    pub start_menu: Option<bool>,
    pub lang: Option<Lang>,
    pub log: Option<PathBuf>,
    /// Switches not understood (logged, never fatal: an old updater may pass more of Inno's).
    pub ignored: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            action: Action::Install,
            silent: false,
            relaunch: false,
            dir: None,
            desktop: None,
            start_menu: None,
            lang: None,
            log: None,
            ignored: Vec::new(),
        }
    }
}

/// Exit codes of `--silent` (docs/INSTALADOR.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitCode {
    Ok = 0,
    Error = 1,
    Cancelled = 2,
    /// Folio refused to close (recording a meeting, a backup…).
    Busy = 3,
}

pub const USAGE: &str = "folio-setup: Folio's installer for Windows.

  folio-setup [options]                install or update (with a window)
  folio-setup --silent [options]       without a window; exit 0 ok, 1 error, 2 cancelled, 3 Folio busy
  folio-setup --uninstall [--silent]   uninstall (what uninstall.exe does)
  folio-setup --pack <folder> --out <setup.exe>
                                       make the installer: this program plus <folder> as its payload

Options:
  --relaunch            open Folio (--updated) when done
  --dir <path>          installation folder (default %LOCALAPPDATA%\\Programs\\<name>)
  --desktop-shortcut    also a shortcut on the desktop
  --no-start-menu       no Start menu shortcut
  --lang <code>         es, en, ca, eu, gl or pt: language of the installer
  --log <file>          write the log there (English, no personal data)

Inno Setup's /VERYSILENT, /SILENT, /FOLIORELAUNCH=1 and /LOG=<file> are accepted; its other switches are ignored.
";

/// Parses the arguments after the program name. Errors are for the person typing them (English, like `USAGE`).
pub fn parse<I, S>(args: I) -> Result<Options, String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut o = Options::default();
    let mut pack_src: Option<PathBuf> = None;
    let mut pack_out: Option<PathBuf> = None;
    let mut uninstall = false;
    let mut help = false;
    let mut it = args.into_iter().map(Into::into);
    while let Some(a) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .filter(|v| !v.is_empty())
                .ok_or_else(|| format!("{name} needs a value"))
        };
        // `--opt=value` is accepted as well as `--opt value`.
        let (key, inline) = match a.split_once('=') {
            Some((k, v)) if a.starts_with("--") => (k.to_string(), Some(v.to_string())),
            _ => (a.clone(), None),
        };
        let mut take = |name: &str| match &inline {
            Some(v) if !v.is_empty() => Ok(v.clone()),
            Some(_) => Err(format!("{name} needs a value")),
            None => value(name),
        };
        match key.as_str() {
            "--silent" => o.silent = true,
            "--relaunch" => o.relaunch = true,
            "--uninstall" => uninstall = true,
            "--desktop-shortcut" => o.desktop = Some(true),
            "--no-desktop-shortcut" => o.desktop = Some(false),
            "--no-start-menu" => o.start_menu = Some(false),
            "--start-menu" => o.start_menu = Some(true),
            "--help" | "-h" | "/?" => help = true,
            "--dir" => o.dir = Some(PathBuf::from(take("--dir")?)),
            "--log" => o.log = Some(PathBuf::from(take("--log")?)),
            "--pack" => pack_src = Some(PathBuf::from(take("--pack")?)),
            "--out" => pack_out = Some(PathBuf::from(take("--out")?)),
            "--lang" => {
                let v = take("--lang")?;
                o.lang = Some(
                    Lang::from_code(&v)
                        .ok_or_else(|| format!("--lang: unknown language {v:?} (es or en)"))?,
                );
            }
            _ if a.starts_with('/') => inno(&a, &mut o),
            _ => return Err(format!("unknown option {a:?} (--help lists them)")),
        }
    }
    o.action = if help {
        Action::Help
    } else if let Some(src) = pack_src {
        let out = pack_out.ok_or("--pack needs --out <file>")?;
        Action::Pack { src, out }
    } else if pack_out.is_some() {
        return Err("--out goes with --pack".into());
    } else if uninstall {
        Action::Uninstall
    } else {
        Action::Install
    };
    Ok(o)
}

/// One of Inno Setup's switches (case-insensitive).
fn inno(a: &str, o: &mut Options) {
    let up = a.to_ascii_uppercase();
    let (k, v) = match up.split_once('=') {
        Some((k, _)) => (k.to_string(), Some(&a[k.len() + 1..])),
        None => (up.clone(), None),
    };
    match (k.as_str(), v) {
        ("/VERYSILENT" | "/SILENT", None) => o.silent = true,
        ("/FOLIORELAUNCH", Some(v)) => o.relaunch = v.trim() == "1",
        ("/LOG", Some(f)) if !f.is_empty() => o.log = Some(PathBuf::from(f.trim_matches('"'))),
        ("/DIR", Some(d)) if !d.is_empty() => o.dir = Some(PathBuf::from(d.trim_matches('"'))),
        // /SUPPRESSMSGBOXES, /NORESTART, /CLOSEAPPLICATIONS…: what they ask is what this installer always does.
        _ => o.ignored.push(a.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Options {
        parse(a.iter().copied()).unwrap()
    }

    #[test]
    fn no_arguments_is_the_interface() {
        let o = p(&[]);
        assert_eq!(o.action, Action::Install);
        assert!(!o.silent && !o.relaunch);
        assert_eq!((o.desktop, o.start_menu), (None, None));
    }

    #[test]
    fn the_documented_options() {
        let o = p(&[
            "--silent",
            "--relaunch",
            "--dir",
            r"D:\Apps\Folio",
            "--desktop-shortcut",
            "--no-start-menu",
            "--lang",
            "en",
            "--log",
            "x.log",
        ]);
        assert!(o.silent && o.relaunch);
        assert_eq!(o.dir, Some(PathBuf::from(r"D:\Apps\Folio")));
        assert_eq!((o.desktop, o.start_menu), (Some(true), Some(false)));
        assert_eq!(o.lang, Some(Lang::En));
        assert_eq!(o.log, Some(PathBuf::from("x.log")));
        assert_eq!(p(&["--uninstall", "--silent"]).action, Action::Uninstall);
        assert_eq!(p(&["--lang=es"]).lang, Some(Lang::Es));
        assert_eq!(p(&["--help"]).action, Action::Help);
    }

    #[test]
    fn pack() {
        assert_eq!(
            p(&["--pack", "dist/stage", "--out", "Folio-setup.exe"]).action,
            Action::Pack {
                src: "dist/stage".into(),
                out: "Folio-setup.exe".into()
            }
        );
        assert!(parse(["--pack", "dist/stage"]).is_err());
        assert!(parse(["--out", "x.exe"]).is_err());
    }

    #[test]
    fn what_inno_era_folio_passes_when_it_updates() {
        // crates/update/src/apply.rs of the versions installed with Inno Setup.
        let o = p(&[
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/CLOSEAPPLICATIONS",
            "/FOLIORELAUNCH=1",
        ]);
        assert_eq!(o.action, Action::Install);
        assert!(o.silent && o.relaunch);
        assert_eq!(
            o.ignored,
            vec!["/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"]
        );
        assert!(!p(&["/verysilent", "/FOLIORELAUNCH=0"]).relaunch);
        assert!(p(&["/Silent"]).silent);
        assert_eq!(
            p(&["/LOG=C:\\t\\setup.log"]).log,
            Some(PathBuf::from("C:\\t\\setup.log"))
        );
    }

    #[test]
    fn bad_input_says_why() {
        assert!(parse(["--lang", "fr"]).unwrap_err().contains("fr"));
        assert!(parse(["--dir"]).is_err());
        assert!(parse(["--bogus"]).is_err());
    }
}
