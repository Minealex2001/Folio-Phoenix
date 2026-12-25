//! What the owner of a server of their own chooses in its panel (docs/FOLIO_CLOUD_PROPIO.md): one JSON value in
//! the database. What a plan already does for Folio's server (space, history, backups of notebooks), here it is
//! the `free` plan that does it, so there is one way of enforcing it.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::plans::{FREE, Plan, Text};

const KEY: &str = "home";
/// The same of Folio's own server, where the plans say what each person has.
const RULES: &str = "rules";
/// What only a server of one's own chooses here.
const NOT_RULES: &[&str] = &["name", "way", "domain", "per_person", "history_days", "books", "lang"];
/// What the plans say on Folio's server.
const OF_PLANS: &[&str] = &["per_person", "history_days", "books"];
/// History that is kept for good: the longest a plan allows.
const ALWAYS_DAYS: u32 = 3650;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    /// At home: a certificate of its own, and the app checks its fingerprint.
    #[default]
    Home,
    /// A name of theirs, with a certificate of Let's Encrypt.
    Domain,
    /// Something in front has the certificate.
    Proxy,
    /// A tunnel of Cloudflare that this server made and runs ([`super::cloudflare`]).
    Tunnel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Every {
    Day,
    Week,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Check {
    Week,
    Month,
    Never,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum To {
    #[default]
    None,
    Mail,
    Ntfy,
    Webhook,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Backup {
    pub on: bool,
    pub every: Every,
    /// In the server's time zone.
    pub hour: u32,
    pub keep: usize,
    pub check: Check,
}

impl Default for Backup {
    fn default() -> Backup {
        Backup { on: true, every: Every::Day, hour: 4, keep: 14, check: Check::Week }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mail {
    pub on: bool,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub from: String,
    /// Kept in the database, like the rest of what the server needs to work; never sent back to the page.
    pub password: String,
}

impl Default for Mail {
    fn default() -> Mail {
        Mail { on: false, host: String::new(), port: 587, user: String::new(), from: String::new(), password: String::new() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Alerts {
    pub disk: bool,
    pub backup: bool,
    pub version: bool,
    pub login: bool,
    pub to: To,
    pub url: String,
}

impl Default for Alerts {
    fn default() -> Alerts {
        Alerts { disk: true, backup: true, version: true, login: true, to: To::None, url: String::new() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// The wizard is over.
    pub ready: bool,
    pub name: String,
    pub way: Way,
    pub domain: String,
    /// A name only for published pages. Empty: they are at the server's own address.
    pub pages: String,
    /// Of everything people keep here, in bytes. `None`: until the first start sees the disk.
    pub space_max: Option<u64>,
    pub per_person: Option<u64>,
    pub file_max: Option<u64>,
    pub warn_at: u32,
    /// 0: for good.
    pub history_days: u32,
    pub books: bool,
    pub log_days: u32,
    pub backup: Backup,
    pub invite_days: u32,
    pub mail: Mail,
    pub alerts: Alerts,
    pub versions: bool,
    pub session_hours: u32,
    pub lang: String,
    /// Minutes ahead of UTC.
    pub tz: i32,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            ready: false,
            name: "Folio".into(),
            way: Way::Home,
            domain: String::new(),
            pages: String::new(),
            space_max: None,
            per_person: Some(50_000_000_000),
            file_max: Some(2_000_000_000),
            warn_at: 80,
            history_days: 30,
            books: true,
            log_days: 90,
            backup: Backup::default(),
            invite_days: 14,
            mail: Mail::default(),
            alerts: Alerts::default(),
            versions: true,
            session_hours: 12,
            lang: "es".into(),
            tz: 0,
        }
    }
}

/// Is this change one that this server takes?
pub(crate) fn is_rule(app: &crate::App, field: &str) -> bool {
    app.is_own() || !(if app.home.is_some() { OF_PLANS } else { NOT_RULES }).contains(&field)
}

/// A name people can write: letters, digits and hyphens between dots.
pub fn is_domain(d: &str) -> bool {
    d.len() <= 253
        && d.contains('.')
        && d.parse::<std::net::IpAddr>().is_err()
        && d.split('.').all(|l| (1..=63).contains(&l.len()) && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
}

impl Settings {
    /// What cannot be, as the field's name.
    pub fn problem(&self) -> Option<&'static str> {
        const MB: u64 = 1_000_000;
        let one_of = |n: u32, all: &[u32]| all.contains(&n);
        let least = |v: Option<u64>, n: u64| v.is_none_or(|v| (n..1 << 53).contains(&v));
        if self.name.trim().is_empty() || self.name.chars().count() > 40 || self.name.chars().any(char::is_control) {
            return Some("name");
        }
        if (self.way != Way::Home || !self.domain.is_empty()) && !is_domain(&self.domain) {
            return Some("domain");
        }
        if !self.pages.is_empty() && (!is_domain(&self.pages) || self.pages == self.domain) {
            return Some("pages");
        }
        if !least(self.space_max, 1000 * MB) {
            return Some("space_max");
        }
        if !least(self.per_person, 100 * MB) {
            return Some("per_person");
        }
        if !least(self.file_max, MB) {
            return Some("file_max");
        }
        if !(50..=95).contains(&self.warn_at) {
            return Some("warn_at");
        }
        if self.history_days > ALWAYS_DAYS {
            return Some("history_days");
        }
        if !one_of(self.log_days, &[30, 90, 365]) {
            return Some("log_days");
        }
        if self.backup.hour > 23 || ![7, 14, 30].contains(&self.backup.keep) {
            return Some("backup");
        }
        if !(1..=30).contains(&self.invite_days) {
            return Some("invite_days");
        }
        let line = |s: &str| s.len() <= 300 && !s.chars().any(char::is_control);
        let m = &self.mail;
        if [&m.host, &m.user, &m.from, &m.password].iter().any(|s| !line(s)) || (m.on && (m.host.is_empty() || m.port == 0 || m.from.parse::<lettre::message::Mailbox>().is_err())) {
            return Some("mail");
        }
        let web = self.alerts.url.starts_with("https://") || self.alerts.url.starts_with("http://");
        if !line(&self.alerts.url) || (matches!(self.alerts.to, To::Ntfy | To::Webhook) && !web) {
            return Some("alerts");
        }
        if !(1..=24 * 30).contains(&self.session_hours) {
            return Some("session_hours");
        }
        if !matches!(self.lang.as_str(), "es" | "en") {
            return Some("lang");
        }
        if !(-14 * 60..=14 * 60).contains(&self.tz) {
            return Some("tz");
        }
        None
    }

    /// Whether going from `self` to `new` needs the server to start again.
    pub fn restarts(&self, new: &Settings) -> bool {
        self.way != new.way || self.domain != new.domain || self.mail != new.mail
    }

    /// Whether it deletes something people have here now.
    pub fn deletes(&self, new: &Settings) -> bool {
        let days = |d: u32| if d == 0 { ALWAYS_DAYS } else { d };
        days(new.history_days) < days(self.history_days) || new.log_days < self.log_days
    }

    fn plan(&self) -> Plan {
        Plan {
            name: Text { es: self.name.clone(), en: self.name.clone() },
            about: Text::default(),
            space: self.per_person,
            history_days: if self.history_days == 0 { ALWAYS_DAYS } else { self.history_days },
            backups: self.books,
            backup_keep: 7,
            backup_days: 14,
            // There is nothing to pay on a server of one's own.
            team: true,
            publish: true,
            ..Default::default()
        }
    }
}

/// What the database needs to know of the settings in every query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    /// Of all the accounts together.
    pub space_max: Option<u64>,
    pub file_max: Option<u64>,
    pub invite_ms: i64,
    pub session_ms: i64,
    pub log_ms: i64,
}

impl Default for Policy {
    fn default() -> Policy {
        use crate::admin::db::DAY_MS;
        Policy { space_max: None, file_max: None, invite_ms: 14 * DAY_MS, session_ms: DAY_MS / 2, log_ms: 365 * DAY_MS }
    }
}

impl From<&Settings> for Policy {
    fn from(s: &Settings) -> Policy {
        use crate::admin::db::DAY_MS;
        Policy {
            space_max: s.space_max,
            file_max: s.file_max,
            invite_ms: i64::from(s.invite_days) * DAY_MS,
            session_ms: i64::from(s.session_hours) * DAY_MS / 24,
            log_ms: i64::from(s.log_days) * DAY_MS,
        }
    }
}

impl Db {
    /// The settings of Folio's own server. Until somebody changes one, what its options say; no limit that was not asked for.
    pub fn rules(&self, cfg: &crate::Config) -> Result<Settings> {
        if let Some(s) = self.setting(RULES)? {
            return Ok(serde_json::from_str(&s)?);
        }
        let keep = self.setting("backup_keep")?.and_then(|k| k.parse().ok()).unwrap_or(30);
        Ok(Settings {
            ready: true,
            file_max: None,
            log_days: 365,
            backup: Backup { hour: cfg.backup_hour, keep, ..Default::default() },
            alerts: Alerts { to: To::Mail, version: false, login: false, ..Default::default() },
            versions: false,
            ..Default::default()
        })
    }

    pub fn set_rules(&mut self, s: &Settings) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("INSERT OR REPLACE INTO settings(key, value) VALUES (?1, ?2)", [RULES, &serde_json::to_string(s)?])?;
        tx.execute("INSERT OR REPLACE INTO settings(key, value) VALUES ('backup_keep', ?1)", [s.backup.keep.to_string()])?;
        tx.commit()?;
        self.policy = s.into();
        Ok(())
    }

    pub fn home(&self, cfg: &crate::Config) -> Result<Settings> {
        match self.setting(KEY)? {
            Some(s) => Ok(serde_json::from_str(&s)?),
            // One that was started with options until now keeps what its panel chose.
            None if cfg.folio && self.setting(RULES)?.is_some() => Ok(Settings { ready: false, ..self.rules(cfg)? }),
            None if cfg.folio => Ok(Settings { log_days: 365, ..Default::default() }),
            None => Ok(Settings::default()),
        }
    }

    /// Keep the settings, which rule from now on. `folio`: the plans are not theirs.
    pub fn set_home(&mut self, s: &Settings, folio: bool) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("INSERT OR REPLACE INTO settings(key, value) VALUES (?1, ?2)", [KEY, &serde_json::to_string(s)?])?;
        tx.execute("INSERT OR REPLACE INTO settings(key, value) VALUES ('backup_keep', ?1)", [s.backup.keep.to_string()])?;
        if !folio {
            tx.execute("UPDATE plans SET published = ?1, draft = NULL WHERE id = ?2", [&serde_json::to_string(&s.plan())?, FREE])?;
        }
        tx.commit()?;
        self.policy = s.into();
        Ok(())
    }

    /// A server of one's own from before there were teams has them too.
    pub fn teams_for_all(&self) -> Result<()> {
        self.conn.execute("UPDATE plans SET published = json_set(published, '$.team', json('true')) WHERE id = ?1 AND published IS NOT NULL", [FREE])?;
        Ok(())
    }

    /// Everything people keep here, in bytes: notebooks and their backups.
    pub fn all_used(&self) -> Result<u64> {
        let n: i64 = self.conn.query_row(
            "SELECT (SELECT COALESCE(SUM(bytes), 0) FROM notebooks WHERE deleted_at IS NULL) + (SELECT COALESCE(SUM(bytes), 0) FROM backups)",
            [],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_new_server_starts_with_is_right() {
        let s = Settings::default();
        assert_eq!(s.problem(), None);
        assert_eq!(s.plan().problem(), None);
        assert_eq!(Settings { history_days: 0, ..s.clone() }.plan().problem(), None);
        // What an earlier server wrote is read by one with more settings.
        assert_eq!(serde_json::from_str::<Settings>("{\"name\":\"x\"}").unwrap(), Settings { name: "x".into(), ..s });
    }

    #[test]
    fn what_cannot_be_is_named() {
        let bad = |f: fn(&mut Settings)| {
            let mut s = Settings::default();
            f(&mut s);
            s.problem()
        };
        assert_eq!(bad(|s| s.name = " ".into()), Some("name"));
        assert_eq!(bad(|s| s.way = Way::Domain), Some("domain"));
        assert_eq!(bad(|s| s.domain = "192.168.1.2".into()), Some("domain"));
        assert_eq!(bad(|s| s.space_max = Some(1)), Some("space_max"));
        assert_eq!(bad(|s| s.backup.keep = 0), Some("backup"));
        assert_eq!(bad(|s| s.mail.on = true), Some("mail"));
        assert_eq!(bad(|s| s.mail.from = "a\r\nBcc: b".into()), Some("mail"));
        assert_eq!(bad(|s| s.alerts.to = To::Ntfy), Some("alerts"));
        assert_eq!(bad(|s| s.tz = 9999), Some("tz"));
        assert_eq!(bad(|s| { s.way = Way::Domain; s.domain = "folio.example.org".into() }), None);
        for d in ["a", "-a.b", "a..b", "a.b/c", "A.b", "a.b:80", "ñ.es"] {
            assert!(!is_domain(d), "{d}");
        }
    }

    #[test]
    fn only_less_deletes_and_only_the_address_and_the_mail_start_again() {
        let s = Settings::default();
        assert!(s.deletes(&Settings { history_days: 7, ..s.clone() }));
        assert!(!s.deletes(&Settings { history_days: 0, ..s.clone() }));
        assert!(Settings { history_days: 0, ..s.clone() }.deletes(&s));
        assert!(!s.restarts(&Settings { name: "Casa".into(), space_max: Some(1 << 40), ..s.clone() }));
        assert!(s.restarts(&Settings { way: Way::Proxy, domain: "folio.example.org".into(), ..s.clone() }));
    }
}
