//! The server without Docker: a service of the computer it is in, that starts with it (`folio-cloud install`). The same
//! program and the same panel; only where things are changes. Installing it again is updating it.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as system;
#[cfg(windows)]
pub mod windows;
#[cfg(windows)]
use windows as system;

/// The port of the panel, where the rest is done.
const PANEL: &str = "http://localhost:23651";

/// When this is the one installed as a service, whose panel says other things than in Docker: what to type for a new
/// password.
pub fn password_command() -> Option<String> {
    #[cfg(any(target_os = "linux", windows))]
    {
        system::folders()?;
        let p = system::places().ok()?.program;
        (std::env::current_exe().ok()? == p).then(|| if cfg!(windows) { format!("\"{}\" home password", p.display()) } else { "sudo folio-cloud home password".into() })
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    None
}

/// The data of the service there is.
pub fn data() -> Option<PathBuf> {
    #[cfg(any(target_os = "linux", windows))]
    return system::folders()?.0;
    #[cfg(not(any(target_os = "linux", windows)))]
    None
}

/// Where it all goes. The folders of the data stay when it is uninstalled.
pub struct Places {
    pub program: PathBuf,
    /// Folio for the browser, if it came next to the program.
    pub web: PathBuf,
    pub data: PathBuf,
    pub copies: PathBuf,
}

#[cfg(any(target_os = "linux", windows))]
pub fn install(data: Option<PathBuf>, copies: Option<PathBuf>) -> Result<()> {
    let mut p = system::places()?;
    // Those of the first time, unless others are said.
    let (was_data, was_copies) = system::folders().unwrap_or_default();
    p.data = whole(data.or(was_data).unwrap_or(p.data))?;
    p.copies = whole(copies.or(was_copies).unwrap_or(p.copies))?;
    system::check()?;
    let me = std::env::current_exe().context("where this program is")?;
    system::stop()?;
    if me != p.program {
        put(&me, &p.program)?;
        // For who has the name in Cloudflare (`home/tunnel.rs`).
        let tunnel = format!("cloudflared{}", std::env::consts::EXE_SUFFIX);
        if me.with_file_name(&tunnel).is_file() {
            put(&me.with_file_name(&tunnel), &p.program.with_file_name(&tunnel))?;
        }
        let web = me.with_file_name("web");
        if web.join("index.html").is_file() {
            let next = p.web.with_extension("new");
            let _ = std::fs::remove_dir_all(&next);
            copy_dir(&web, &next)?;
            let _ = std::fs::remove_dir_all(&p.web);
            std::fs::rename(&next, &p.web).with_context(|| format!("writing {}", p.web.display()))?;
        }
    }
    for d in [&p.data, &p.copies] {
        std::fs::create_dir_all(d).with_context(|| format!("creating {}", d.display()))?;
    }
    system::register(&p)?;
    answering().context("it is installed, but it does not answer; its log says why")?;
    println!("Folio Cloud is running, and starts with this computer.\n\n  Panel:    {PANEL}\n  Data:     {}\n  Backups:  {}\n\nTo update it, run a newer folio-cloud install. To remove it, folio-cloud uninstall.", p.data.display(), p.copies.display());
    Ok(())
}

#[cfg(any(target_os = "linux", windows))]
pub fn uninstall() -> Result<()> {
    system::check()?;
    let p = system::places()?;
    let (data, copies) = system::folders().unwrap_or_default();
    system::remove()?;
    let _ = std::fs::remove_dir_all(&p.web);
    // On Windows a program that is running cannot be deleted: it goes with its folder by hand.
    let _ = std::fs::remove_file(&p.program);
    println!("Folio Cloud is no longer a service. Nothing of what it keeps was deleted:\n\n  {}\n  {}", data.unwrap_or(p.data).display(), copies.unwrap_or(p.copies).display());
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn install(_: Option<PathBuf>, _: Option<PathBuf>) -> Result<()> {
    anyhow::bail!("only on Linux and Windows; elsewhere, with Docker")
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn uninstall() -> Result<()> {
    anyhow::bail!("only on Linux and Windows")
}

#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
fn whole(p: PathBuf) -> Result<PathBuf> {
    std::path::absolute(&p).with_context(|| format!("{}: not a folder", p.display()))
}

/// Whole or not at all: next to it first.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
fn put(from: &Path, to: &Path) -> Result<()> {
    let dir = to.parent().context("no folder")?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let next = to.with_extension("new");
    std::fs::copy(from, &next).with_context(|| format!("writing {}", next.display()))?;
    std::fs::rename(&next, to).with_context(|| format!("writing {}", to.display()))
}

#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let dest = to.join(e.file_name());
        // Links are not followed: what is copied is what came.
        match e.file_type()? {
            t if t.is_dir() => copy_dir(&e.path(), &dest)?,
            t if t.is_file() => std::fs::copy(e.path(), &dest).map(drop)?,
            _ => {}
        }
    }
    Ok(())
}

#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
fn answering() -> Result<()> {
    let from = std::time::Instant::now();
    loop {
        match crate::health("127.0.0.1:23650".parse().expect("an address")) {
            Ok(()) => return Ok(()),
            Err(e) if from.elapsed().as_secs() > 40 => return Err(e),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(500)),
        }
    }
}

/// Something of the system's, that has to go well. What it says when it does not is shown.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
fn run(program: &str, args: &[&str]) -> Result<()> {
    let out = std::process::Command::new(program).args(args).output().with_context(|| format!("running {program}"))?;
    if !out.status.success() {
        let said = [out.stderr, out.stdout].map(|b| String::from_utf8_lossy(&b).trim().to_string()).join("\n");
        anyhow::bail!("{program} {}: {}", args.join(" "), said.trim());
    }
    Ok(())
}
