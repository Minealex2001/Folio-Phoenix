//! Before the server of one's own opens a port: whose the folders are, a backup waiting to take the place of
//! what there is, and what the settings make of the options.

use std::path::Path;

use anyhow::{Context, Result};

use super::settings::{Settings, Way};
use crate::Config;
use crate::db::Db;

/// Where a backup is put together before it takes its place at the next start.
pub(super) const WAITING: &str = "restored";
/// Written last: what is in the folder is whole.
pub(super) const WHOLE: &str = "whole";
pub(super) const DB_FILE: &str = "folio-cloud.db";
pub(super) const KEY_FILE: &str = "server-setup.key";
const EDITION: &str = "home_edition";
/// Folio's server and the domain its passkeys are of, which its web shares. Changing it would lose every passkey.
const FOLIO: &str = "api.folio.com.es";
const FOLIO_PASSKEYS: &str = "folio.com.es";
/// Without a limit: more than any disk, and still a number the page can write.
const NO_LIMIT: u64 = (1 << 53) - 1;

/// Docker starts the container as root, with folders of root's: make them this program's and stop being root.
/// If the folder is already somebody's, the server works as them. Before any other thread exists.
#[cfg(target_os = "linux")]
pub fn give_up_root(data: &Path, backups: Option<&Path>) -> Result<()> {
    use std::os::unix::fs::MetadataExt as _;
    use rustix::thread as th;
    const OWN: u32 = 10001;
    if !rustix::process::geteuid().is_root() {
        return Ok(());
    }
    std::fs::create_dir_all(data).with_context(|| format!("creating {}", data.display()))?;
    let m = std::fs::metadata(data)?;
    let (uid, gid) = if m.uid() == 0 { (OWN, OWN) } else { (m.uid(), m.gid()) };
    for d in std::iter::once(data).chain(backups) {
        std::fs::create_dir_all(d).with_context(|| format!("creating {}", d.display()))?;
        own(d, uid, gid).with_context(|| format!("making {} this server's", d.display()))?;
    }
    let (u, g) = (rustix::process::Uid::from_raw(uid), rustix::process::Gid::from_raw(gid));
    th::set_thread_groups(&[]).context("giving up root's groups")?;
    th::set_thread_res_gid(g, g, g).context("giving up root's group")?;
    th::set_thread_res_uid(u, u, u).context("giving up root")?;
    anyhow::ensure!(!rustix::process::geteuid().is_root() && th::set_thread_uid(rustix::process::Uid::ROOT).is_err(), "still root");
    let _ = th::set_no_new_privs(true);
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn give_up_root(_: &Path, _: Option<&Path>) -> Result<()> {
    Ok(())
}

/// What root has in `p`, for `uid`. What is somebody else's stays theirs; links are not followed.
#[cfg(target_os = "linux")]
fn own(p: &Path, uid: u32, gid: u32) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt as _;
    let m = std::fs::symlink_metadata(p)?;
    if m.uid() == 0 {
        std::os::unix::fs::lchown(p, Some(uid), Some(gid))?;
    }
    if m.is_dir() {
        for e in std::fs::read_dir(p)? {
            own(&e?.path(), uid, gid)?;
        }
    }
    Ok(())
}

/// Put the backup the wizard restored in its place. It goes on where it was if it is cut short.
fn finish_restore(data: &Path) -> Result<()> {
    let from = data.join(WAITING);
    if !from.join(WHOLE).exists() {
        if from.exists() {
            std::fs::remove_dir_all(&from).context("a restore that was cut short")?;
        }
        return Ok(());
    }
    if from.join(DB_FILE).exists() {
        for end in ["", "-wal", "-shm"] {
            let f = data.join(format!("{DB_FILE}{end}"));
            if f.exists() {
                std::fs::remove_file(f)?;
            }
        }
        std::fs::rename(from.join(DB_FILE), data.join(DB_FILE))?;
    }
    if from.join("blobs").exists() {
        if data.join("blobs").exists() {
            std::fs::remove_dir_all(data.join("blobs"))?;
        }
        std::fs::rename(from.join("blobs"), data.join("blobs"))?;
    }
    if from.join(KEY_FILE).exists() {
        std::fs::rename(from.join(KEY_FILE), data.join(KEY_FILE))?;
    }
    std::fs::remove_dir_all(&from)?;
    folio_log::info("home: a backup was restored", &[]);
    Ok(())
}

/// The options, as the settings leave them. Run at every start.
pub(crate) fn configure(cfg: &mut Config) -> Result<Settings> {
    std::fs::create_dir_all(&cfg.data_dir).with_context(|| format!("creating {}", cfg.data_dir.display()))?;
    let restored = cfg.data_dir.join(WAITING).join(WHOLE).exists();
    finish_restore(&cfg.data_dir)?;
    let mut db = Db::open(&cfg.data_dir.join(DB_FILE))?;
    if restored {
        crate::license::own::another_server(&db)?;
    }
    // Started as the other edition, one's own would write over Folio's plans.
    let edition = if cfg.folio { "folio" } else { "own" };
    match db.setting(EDITION)? {
        Some(e) => anyhow::ensure!(e == edition, "this folder is of the other kind of server ({e})"),
        None => db.set_setting(EDITION, edition)?,
    }
    let s = db.home(cfg)?;
    db.set_home(&s, cfg.folio)?;
    if !cfg.folio {
        cfg.quota_bytes = NO_LIMIT;
    }
    (cfg.public_url, cfg.rp_id) = (None, None);
    cfg.trusted_proxies = Default::default();
    if s.way != Way::Home {
        cfg.public_url = Some(format!("https://{}", s.domain));
    }
    if cfg.folio && s.domain == FOLIO {
        cfg.rp_id = Some(FOLIO_PASSKEYS.into());
    }
    if s.way == Way::Proxy {
        cfg.trusted_proxies = crate::proxy::Trusted::parse("private")?;
    }
    if s.way == Way::Tunnel {
        // Its program is a child of this one: what comes from this computer, and nobody else, says who calls.
        cfg.trusted_proxies = crate::proxy::Trusted::cloudflare();
    }
    cfg.smtp = s.mail.on.then(|| super::smtp(&s.mail));
    if cfg.smtp.is_none() {
        // Someone reads the code in the panel and tells it.
        cfg.code_ttl = std::time::Duration::from_secs(1800);
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_a_tunnel_folios_server_keeps_its_passkeys() {
        let d = tempfile::tempdir().unwrap();
        let mut cfg = Config { home: true, folio: true, ..Config::new(d.path().into()) };
        let s = Settings { way: Way::Tunnel, domain: FOLIO.into(), ..Default::default() };
        Db::open(&d.path().join(DB_FILE)).unwrap().set_home(&s, true).unwrap();
        configure(&mut cfg).unwrap();
        assert_eq!((cfg.public_url.as_deref(), cfg.rp_id.as_deref()), (Some("https://api.folio.com.es"), Some(FOLIO_PASSKEYS)));
        assert_eq!(cfg.trusted_proxies, crate::proxy::Trusted::cloudflare());
    }

    #[test]
    fn a_whole_restore_takes_the_place_of_what_there_was_and_half_of_one_does_not() {
        let d = tempfile::tempdir().unwrap();
        let (data, from) = (d.path(), d.path().join(WAITING));
        let put = |p: std::path::PathBuf, s: &str| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, s).unwrap();
        };
        let read = |p: &str| std::fs::read_to_string(data.join(p)).ok();
        put(data.join(DB_FILE), "old");
        put(data.join("folio-cloud.db-wal"), "old");
        put(data.join("blobs/a"), "old");
        put(data.join(KEY_FILE), "old");
        put(from.join(DB_FILE), "new");
        finish_restore(data).unwrap();
        assert!(read(DB_FILE).unwrap() == "old" && !from.exists());

        put(from.join(DB_FILE), "new");
        put(from.join("blobs/b"), "new");
        put(from.join(WHOLE), "");
        finish_restore(data).unwrap();
        assert_eq!([DB_FILE, "folio-cloud.db-wal", "blobs/a", "blobs/b", KEY_FILE].map(read), [Some("new".into()), None, None, Some("new".into()), Some("old".into())]);
        assert!(!from.exists());

        // Cut short after the database.
        put(from.join("blobs/c"), "newer");
        put(from.join(WHOLE), "");
        finish_restore(data).unwrap();
        assert_eq!([DB_FILE, "blobs/b", "blobs/c"].map(read), [Some("new".into()), None, Some("newer".into())]);
    }
}
