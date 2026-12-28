//! A server of one's own (`folio-cloud home`, docs/FOLIO_CLOUD_PROPIO.md): one container that starts with
//! nothing filled in. The panel's wizard asks for a password and the rest has a value already; everything can be
//! changed later in its settings. Folio's own server runs the same program without any of this.

pub(crate) mod acme;
pub(crate) mod cloudflare;
pub(crate) mod routes;
pub mod settings;
pub mod start;
pub mod tls;
pub(crate) mod tunnel;
pub(crate) mod web;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use anyhow::Result;
use folio_cloud_proto::Uuid;
use folio_update::UpdateError;
use rusqlite::params;

use crate::App;
use crate::admin::db::DAY_MS;
use crate::admin::disk;
use crate::db::{Db, now_ms};
use crate::mail::{DevMail, Lang, Mail, MailError, Mailer, SmtpConfig};
pub use cloudflare::At as CloudflareAt;
use settings::{Check, Every, Settings, To, Way};
use tls::Certs;

/// The people of the free edition for families (decided by the owner of Folio, docs/PLAN_FOLIO_CLOUD.md 9.2).
pub const SEATS: usize = 6;
/// The one administrator, who comes in with a password and has no address.
pub const ADMIN: &str = "admin";
const PASSWORD: &str = "home_password";
/// Which key file the database goes with.
const KEY_TAG: &str = "home_key";
/// The address the panel was last opened at from the network: the server cannot see its own from a container.
const HOST: &str = "home_host";
const VERSION: &str = "home_version";
const CHECKED: &str = "home_backup_checked";
const BAD_LOGINS: &str = "home_bad_logins";

/// The parts of the running server only this edition has.
pub(crate) struct Home {
    settings: RwLock<Settings>,
    pub(crate) certs: Arc<Certs>,
    codes: Arc<PanelMailer>,
    /// The server is to start again with other settings.
    pub(crate) again: tokio::sync::Notify,
    restarting: AtomicBool,
    /// Wrong passwords in a row, per address, and until when it waits.
    tries: Mutex<HashMap<String, (u32, Instant)>>,
    /// The code that changes a forgotten password, until when, and the wrong tries it has left.
    forgot: Mutex<Option<(String, Instant, u32)>>,
    /// One certificate asked for at a time.
    asking: tokio::sync::Mutex<()>,
    pub(crate) key_tag: String,
    /// What Folio made in Cloudflare, what is wrong with it, and to look at it now.
    cloudflare: RwLock<cloudflare::Kept>,
    cloudflare_wrong: Mutex<Option<&'static str>>,
    cloudflare_now: tokio::sync::Notify,
    tunnel_down: Arc<AtomicBool>,
    /// The pages have another name: its certificate is wanted now.
    pub(crate) pages_now: tokio::sync::Notify,
}

impl Home {
    pub(crate) fn new(s: Settings, certs: Arc<Certs>, codes: Arc<PanelMailer>, key_tag: String, cloudflare: cloudflare::Kept) -> Home {
        Home {
            settings: RwLock::new(s),
            certs,
            codes,
            again: tokio::sync::Notify::new(),
            restarting: AtomicBool::new(false),
            tries: Default::default(),
            forgot: Default::default(),
            asking: Default::default(),
            key_tag,
            cloudflare: RwLock::new(cloudflare),
            cloudflare_wrong: Default::default(),
            cloudflare_now: Default::default(),
            pages_now: Default::default(),
            tunnel_down: Default::default(),
        }
    }

    pub(crate) fn settings(&self) -> Settings {
        self.settings.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// It answers still, but is about to start again: whoever waits for it has to go on waiting.
    pub(crate) fn restarting(&self) -> bool {
        self.restarting.load(Ordering::SeqCst)
    }

    /// Start again once the answer in hand has gone out.
    fn restart(self: &Arc<Self>) {
        if self.restarting.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            me.again.notify_one();
        });
    }
}

/// For whoever sees the server's log, in the Docker app: it proves that the server is theirs, with no terminal.
pub(crate) fn say_code(code: &str) {
    println!("\n  Código para el panel (vale 15 minutos) / Code for the panel (good for 15 minutes):  {code}\n");
}

pub(crate) fn smtp(m: &settings::Mail) -> SmtpConfig {
    SmtpConfig {
        host: m.host.clone(),
        port: m.port,
        user: (!m.user.is_empty()).then(|| m.user.clone()),
        password: (!m.user.is_empty()).then(|| m.password.clone()),
        password_file: None,
        from: m.from.clone(),
    }
}

/// A name for the key file that says nothing about it.
pub(crate) fn key_tag(k: &crate::setup_key::SetupKey) -> String {
    folio_cloud_proto::crypto::hex(&folio_cloud_proto::crypto::hkdf32(&k.code_key[..], b"folio-cloud home", &[b"tag"])[..16])
}

// ------------------------------------------------------------------ without mail

/// A server that sends no mail: the codes wait in the panel, for whoever runs it to tell them.
#[derive(Default)]
pub(crate) struct PanelMailer(Mutex<HashMap<String, (String, Instant)>>);

impl PanelMailer {
    /// (address, code, until).
    fn waiting(&self, ttl: Duration) -> Vec<(String, String, i64)> {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        m.retain(|_, (_, at)| at.elapsed() < ttl);
        let mut v: Vec<_> = m.iter().map(|(e, (c, at))| (e.clone(), c.clone(), now_ms() + (ttl - at.elapsed().min(ttl)).as_millis() as i64)).collect();
        v.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
        v
    }
}

impl Mailer for PanelMailer {
    fn send(&self, to: &str, mail: &Mail, _: &str, _: &str) -> Result<(), MailError> {
        if let Mail::Code { code } | Mail::ChangeCode { code } = mail {
            self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(to.into(), (code.to_string(), Instant::now()));
        }
        Ok(())
    }

    fn sent(&self, _: &str) -> Vec<DevMail> {
        Vec::new()
    }
}

// ------------------------------------------------------------------ the database's part

impl Db {
    pub fn has_password(&self) -> Result<bool> {
        Ok(self.setting(PASSWORD)?.is_some())
    }

    /// Set the administrator's password, already hashed ([`hash`]). False: `first` and there was one.
    fn set_password(&mut self, hashed: &str, first: bool) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let sql = if first { "INSERT OR IGNORE INTO settings(key, value) VALUES (?1, ?2)" } else { "INSERT OR REPLACE INTO settings(key, value) VALUES (?1, ?2)" };
        if tx.execute(sql, [PASSWORD, hashed])? == 0 {
            return Ok(false);
        }
        tx.execute("INSERT OR IGNORE INTO admins(id, email, created_at) VALUES (?1, ?2, ?3)", params![Uuid::new_v4().to_string(), ADMIN, now_ms()])?;
        tx.commit()?;
        Ok(true)
    }

    fn password_hash(&self) -> Result<Option<String>> {
        self.setting(PASSWORD)
    }

    fn password_session(&self) -> Result<String> {
        let token = folio_cloud_proto::crypto::hex(&folio_cloud_proto::crypto::random::<32>()[..]);
        self.conn.execute(
            "INSERT INTO admin_sessions(token_hash, admin_id, cred_id, last_used) SELECT ?1, id, 'password', ?2 FROM admins WHERE email = ?3",
            params![crate::db::token_hash(&token), now_ms(), ADMIN],
        )?;
        Ok(token)
    }

    fn end_other_sessions(&self, mine: &[u8]) -> Result<usize> {
        Ok(self.conn.execute("DELETE FROM admin_sessions WHERE token_hash <> ?1", [mine])?)
    }

    /// Whoever was in the panel when a backup was made has to come in again.
    fn end_sessions(&self) -> Result<()> {
        self.conn.execute("DELETE FROM admin_sessions", [])?;
        Ok(())
    }

    fn admin_sessions(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM admin_sessions WHERE last_used > ?1", [now_ms() - self.policy.session_ms], |r| r.get(0))?)
    }

    /// Accounts, and the invitations that may still become one.
    pub(crate) fn seats_taken(&self) -> Result<usize> {
        let n: i64 = self.conn.query_row(
            "SELECT (SELECT COUNT(*) FROM accounts WHERE deleted_at IS NULL) + (SELECT COUNT(*) FROM invites i WHERE accepted_at IS NULL AND at > ?1 AND NOT EXISTS(SELECT 1 FROM accounts a WHERE a.email = i.email AND a.deleted_at IS NULL))",
            [now_ms() - self.policy.invite_ms],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as usize)
    }
}

// ------------------------------------------------------------------ the password

fn argon(password: &str, salt: &[u8]) -> Result<[u8; 32]> {
    let mut out = [0u8; 32];
    argon2::Argon2::default().hash_password_into(password.as_bytes(), salt, &mut out).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(out)
}

/// Argon2id with the crate's defaults (OWASP's: 19 MiB, two passes). Slow on purpose: on a blocking thread.
fn hash(password: &str) -> Result<String> {
    use folio_cloud_proto::crypto::{hex, random};
    let salt = random::<16>();
    Ok(format!("a1${}${}", hex(&salt[..]), hex(&argon(password, &salt[..])?)))
}

fn is_password(hashed: &str, password: &str) -> bool {
    let unhex = folio_cloud_proto::crypto::unhex;
    let mut p = hashed.split('$');
    let (Some("a1"), Some(salt), Some(h)) = (p.next(), p.next().and_then(unhex), p.next().and_then(unhex)) else { return false };
    argon(password, &salt).is_ok_and(|got| folio_cloud_proto::crypto::ct_eq(&got, &h))
}

/// `folio-cloud home password`: whoever has the server's terminal gets a new one.
pub fn new_password(data: &Path) -> Result<()> {
    let at = data.join(start::DB_FILE);
    anyhow::ensure!(at.exists(), "there is no server in {}", data.display());
    let password = folio_cloud_proto::crypto::hex(&folio_cloud_proto::crypto::random::<10>()[..]);
    let mut db = Db::open(&at)?;
    db.set_password(&hash(&password)?, false)?;
    db.end_sessions()?;
    println!("{password}");
    eprintln!("Contraseña nueva del panel. Cámbiala en Ajustes › Seguridad. / New password of the panel. Change it in Settings › Security.");
    Ok(())
}

// ------------------------------------------------------------------ every so often

/// Is a backup due? In the owner's hour, every day or every week.
pub(crate) fn backup_due(s: &Settings, last_ms: Option<i64>, now: i64) -> bool {
    if !s.backup.on || !s.ready {
        return false;
    }
    let Some(last) = last_ms else { return true };
    let days = if s.backup.every == Every::Day { 1 } else { 7 };
    let (since, hour) = (now - last, (now + i64::from(s.tz) * 60_000).rem_euclid(DAY_MS) / (DAY_MS / 24));
    // A little early, so that it does not slip an hour every time; late, whatever the hour.
    since > days * DAY_MS + DAY_MS / 12 || (since > days * DAY_MS - DAY_MS / 6 && hour == i64::from(s.backup.hour))
}

/// How old the last backup may be before it is a problem.
pub(crate) fn backup_old_ms(s: &Settings) -> i64 {
    if s.backup.every == Every::Day { 2 * DAY_MS } else { 9 * DAY_MS }
}

/// Read the last backup whole, when its time comes.
fn check_backup(app: &App, s: &Settings) -> Result<()> {
    let every = match s.backup.check {
        Check::Week => 7 * DAY_MS,
        Check::Month => 30 * DAY_MS,
        Check::Never => return Ok(()),
    };
    let Some(c) = app.copies.as_ref().filter(|_| s.backup.on) else { return Ok(()) };
    let db = || app.db.lock().unwrap_or_else(|e| e.into_inner());
    let last = db().setting(CHECKED)?.and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    if now_ms() - last < every {
        return Ok(());
    }
    let Some(b) = c.store.list()?.into_iter().next() else { return Ok(()) };
    let ok = c.store.check(&b.id)?;
    let db = db();
    db.set_setting(CHECKED, &now_ms().to_string())?;
    db.log_admin("server", "srv", "backup_check", serde_json::json!({ "ok": ok }))?;
    if !ok {
        db.set_setting("backup_failed", "1")?;
        db.add_error("backup", None, "check")?;
    }
    Ok(())
}

fn look_for_versions(app: &App) -> Result<()> {
    let db = || app.db.lock().unwrap_or_else(|e| e.into_inner());
    let last = db().setting(VERSION)?.and_then(|v| v.split_once(' ')?.0.parse::<i64>().ok()).unwrap_or(0);
    if now_ms() - last < DAY_MS {
        return Ok(());
    }
    Ok(find_version(app)?)
}

/// Asks now, and notes down when and what: the version, `=` (this is the last one), `-` (nothing published) or nothing
/// (it could not be known).
fn find_version(app: &App) -> Result<(), UpdateError> {
    let found = web::look(&app.cfg.data_dir, crate::version(), None);
    let db = app.db.lock().unwrap_or_else(|e| e.into_inner());
    let known = match &found {
        Ok(web::Found::Newer(v)) => v.clone(),
        Ok(web::Found::Latest) => "=".into(),
        Ok(web::Found::Nothing) => "-".into(),
        // One already known is still there.
        Err(_) => known_version(&db).ok().and_then(|k| k.latest).unwrap_or_default(),
    };
    // Also when it failed: once a day is enough.
    db.set_setting(VERSION, &format!("{} {known}", now_ms())).map_err(|e| UpdateError::Io(std::io::Error::other(e)))?;
    found.map(drop)
}

#[derive(Default)]
struct Known {
    checked: Option<i64>,
    /// The version published that is later than this one.
    latest: Option<String>,
    /// `new`, `ok`, `none` or `failed`; without it, it was never asked.
    state: Option<&'static str>,
}

fn known_version(db: &Db) -> Result<Known> {
    let Some(v) = db.setting(VERSION)? else { return Ok(Known::default()) };
    let (at, v) = v.split_once(' ').unwrap_or((&v, ""));
    let latest = Some(v.to_string()).filter(|v| web::newer(v, crate::version()));
    let state = match v {
        _ if latest.is_some() => "new",
        "" => "failed",
        "-" => "none",
        _ => "ok",
    };
    Ok(Known { checked: at.parse().ok(), latest, state: Some(state) })
}

/// On a blocking thread, with the rest of what the server does every few minutes.
pub(crate) fn every_so_often(app: &App) -> Result<()> {
    let s = app.settings();
    if !s.ready {
        return Ok(());
    }
    if s.versions {
        if let Err(e) = look_for_versions(app) {
            folio_log::info("home: no news of versions", &[("error", folio_log::err(&e))]);
        }
    }
    check_backup(app, &s)
}

/// Renew the certificates of the server's name and of the pages', or get the first if there is none.
pub(crate) async fn renew(app: Arc<App>) {
    let Some(h) = app.home.clone() else { return };
    let mut wait = Duration::from_secs(60);
    loop {
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = h.pages_now.notified() => {}
        }
        wait = Duration::from_secs(12 * 3600);
        let s = h.settings();
        for name in [&s.domain, &s.pages].into_iter().filter(|n| s.way == Way::Domain && !n.is_empty()) {
            if h.certs.until(name).is_none_or(|u| u - now_ms() < acme::RENEW_MS) {
                let _one = h.asking.lock().await;
                let _ = acme::obtain(&h.certs, &app.cfg.data_dir.join("tls"), name, app.cfg.acme_directory.as_deref()).await;
            }
        }
    }
}

/// The problems only this edition tells about, to add to the server's.
pub(crate) fn own_problems(app: &App, s: &Settings, mut problems: Vec<String>) -> Result<Vec<String>> {
    let a = &s.alerts;
    problems.retain(|p| match p.as_str() {
        "disk" => a.disk,
        "backup" => a.backup,
        _ => true,
    });
    let db = app.db.lock().unwrap_or_else(|e| e.into_inner());
    if a.version && known_version(&db)?.latest.is_some() {
        problems.push("version".into());
    }
    let bad = db.setting(BAD_LOGINS)?.and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    if a.login && now_ms() - bad < DAY_MS / 24 {
        problems.push("login".into());
    }
    Ok(problems)
}

/// Where the panel was last opened from the network.
pub(crate) fn panel_url(app: &App) -> Option<String> {
    let host = app.db.lock().unwrap_or_else(|e| e.into_inner()).setting(HOST).ok().flatten();
    host.map(|h| format!("http://{h}"))
}

/// Tell the owner, where they chose. `false`: it could not be, and is to be tried again.
pub(crate) fn tell(app: &App, s: &Settings, mail: &Mail) -> bool {
    let (title, text) = mail.text(Lang::parse(&s.lang), "");
    let r = match s.alerts.to {
        To::None => return true,
        To::Mail if s.mail.on => return app.mail_now(&s.mail.from.parse::<lettre::message::Mailbox>().map_or_else(|_| s.mail.from.clone(), |m| m.email.to_string()), mail).is_ok(),
        To::Mail => return true,
        To::Ntfy | To::Webhook => web::notify(&s.alerts.url, s.alerts.to == To::Ntfy, &title, &text),
    };
    if let Err(e) = &r {
        folio_log::warn("home: a notice was not sent", &[("error", folio_log::err(e))]);
    }
    r.is_ok()
}

/// Are both folders in the same disk? Then a broken one takes the backups too.
pub(crate) fn same_disk(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if let (Ok(a), Ok(b)) = (std::fs::metadata(a), std::fs::metadata(b)) {
            if a.dev() == b.dev() {
                return true;
            }
        }
    }
    // Parts of one disk (Btrfs, as many NAS have) are the same size and as full.
    matches!((disk::space(a), disk::space(b)), (Ok(a), Ok(b)) if a.total == b.total && a.free.abs_diff(b.free) < 64 << 20)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_only_itself() {
        let pw = folio_cloud_proto::crypto::hex(&folio_cloud_proto::crypto::random::<8>()[..]);
        let h = hash(&pw).unwrap();
        assert!(is_password(&h, &pw) && !is_password(&h, "") && !is_password(&h, &format!("{pw} ")) && !is_password("", &pw));
        assert_ne!(h, hash(&pw).unwrap());
    }

    #[test]
    fn backups_come_at_the_owners_hour() {
        let h = DAY_MS / 24;
        let mut s = Settings { ready: true, tz: 60, ..Default::default() };
        let day = 20_000 * DAY_MS;
        let four = day + 3 * h; // 4:00, an hour ahead of UTC
        assert!(backup_due(&s, None, day));
        assert!(backup_due(&s, Some(four - DAY_MS), four));
        assert!(!backup_due(&s, Some(four), four + h / 2), "the one just made");
        assert!(!backup_due(&s, Some(four - DAY_MS), four - h));
        assert!(backup_due(&s, Some(four - DAY_MS), four + 3 * h), "late");
        s.backup.every = Every::Week;
        assert!(!backup_due(&s, Some(four - DAY_MS), four) && backup_due(&s, Some(four - 7 * DAY_MS), four));
        s.backup.on = false;
        assert!(!backup_due(&s, None, day));
    }

    #[test]
    fn a_folder_is_in_its_own_disk() {
        let d = tempfile::tempdir().unwrap();
        assert!(same_disk(d.path(), d.path()));
    }
}
