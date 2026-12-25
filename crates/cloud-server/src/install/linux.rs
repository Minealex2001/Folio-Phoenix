//! A systemd service. It starts as root only to make the folders its own, and gives root up at once (`give_up_root`).

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};

use super::{Places, run};

const UNIT: &str = "/etc/systemd/system/folio-cloud.service";

pub(super) fn places() -> Result<Places> {
    Ok(Places {
        program: "/usr/local/bin/folio-cloud".into(),
        web: "/usr/local/share/folio-cloud/web".into(),
        data: "/var/lib/folio-cloud".into(),
        copies: "/var/backups/folio-cloud".into(),
    })
}

pub(super) fn check() -> Result<()> {
    ensure!(rustix::process::geteuid().is_root(), "it needs the administrator: sudo ./folio-cloud install");
    ensure!(Path::new("/run/systemd/system").is_dir(), "this Linux has no systemd; use Docker");
    Ok(())
}

/// Those of the service there is.
pub(super) fn folders() -> Option<(Option<PathBuf>, Option<PathBuf>)> {
    Some(folders_of(&std::fs::read_to_string(UNIT).ok()?))
}

fn folders_of(unit: &str) -> (Option<PathBuf>, Option<PathBuf>) {
    let of = |k: &str| unit.lines().find_map(|l| Some(PathBuf::from(l.strip_prefix(&format!("# {k}: "))?)));
    (of("data"), of("copies"))
}

/// As systemd reads an argument between quotes: `%` and `$` mean something to it.
fn quoted(p: &Path) -> Result<String> {
    let s = p.to_str().context("a folder whose name is not text")?;
    ensure!(!s.chars().any(char::is_control), "a folder with a line break in its name");
    Ok(format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%").replace('$', "$$")))
}

/// systemd.exec(5): the program sees the system as read-only, but for its folders.
fn unit(p: &Places) -> Result<String> {
    // A path of `ReadWritePaths` is no command: `$` is only itself.
    let (data, copies) = (quoted(&p.data)?, quoted(&p.copies)?);
    let web = if p.web.join("index.html").is_file() { format!(" --web-dir {}", quoted(&p.web)?) } else { String::new() };
    Ok(format!(
        "# data: {}\n# copies: {}\n[Unit]\nDescription=Folio Cloud\nDocumentation=https://github.com/Minealex2001/Folio-Phoenix\nWants=network-online.target\nAfter=network-online.target\n\n\
         [Service]\nExecStart={} home --data-dir {data} --backup-dir {copies}{web}\nRestart=always\nRestartSec=5\nTimeoutStopSec=60\n\
         ProtectSystem=strict\nReadWritePaths={} {}\nProtectHome=read-only\nPrivateTmp=yes\nNoNewPrivileges=yes\nProtectKernelTunables=yes\nProtectKernelModules=yes\nProtectControlGroups=yes\n\
         RestrictSUIDSGID=yes\nCapabilityBoundingSet=CAP_CHOWN CAP_DAC_OVERRIDE CAP_FOWNER CAP_SETGID CAP_SETUID\n\n[Install]\nWantedBy=multi-user.target\n",
        p.data.display(),
        p.copies.display(),
        quoted(&p.program)?,
        data.replace("$$", "$"),
        copies.replace("$$", "$"),
    ))
}

pub(super) fn stop() -> Result<()> {
    if Path::new(UNIT).exists() { run("systemctl", &["stop", "folio-cloud"]) } else { Ok(()) }
}

pub(super) fn register(p: &Places) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&p.program, std::fs::Permissions::from_mode(0o755))?;
    std::fs::write(UNIT, unit(p)?).with_context(|| format!("writing {UNIT}"))?;
    run("systemctl", &["daemon-reload"])?;
    run("systemctl", &["enable", "--quiet", "folio-cloud"])?;
    run("systemctl", &["restart", "folio-cloud"])
}

pub(super) fn remove() -> Result<()> {
    ensure!(Path::new(UNIT).exists(), "it is not installed");
    run("systemctl", &["disable", "--quiet", "--now", "folio-cloud"])?;
    std::fs::remove_file(UNIT)?;
    run("systemctl", &["daemon-reload"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_says_its_folders_and_escapes_them() {
        let p = Places { data: "/mnt/50% \"mine\"/$x".into(), copies: "/copies".into(), ..places().unwrap() };
        let u = unit(&p).unwrap();
        assert!(u.contains(r#"--data-dir "/mnt/50%% \"mine\"/$$x" --backup-dir "/copies""#) && u.contains(r#"ReadWritePaths="/mnt/50%% \"mine\"/$x" "/copies""#), "{u}");
        assert_eq!(folders_of(&u), (Some(p.data.clone()), Some(p.copies.clone())));
        assert!(unit(&Places { data: "/a\nExecStartPre=/bin/sh".into(), ..p }).is_err());
    }
}
