//! Who is a student: any, of a university anywhere, or of a school or vocational training. A code to the mail their school
//! gave them proves it, for a year.
//!
//! Most schools' domains are known (`data/`: the world's, from a public list, and those Spain's regions give their pupils).
//! A school with a domain of its own that nobody knows is not refused: the address is proved all the same, and the
//! administrator says once whether that domain is a school's, for all of its students.

use std::collections::HashSet;
use std::sync::OnceLock;

use anyhow::Result;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::crypto::ct_eq;
use rusqlite::{OptionalExtension as _, params};
use serde::Serialize;

use crate::admin::db::DAY_MS;
use crate::db::{Db, now_ms};

/// How long it is good for.
const YEAR_MS: i64 = 365 * DAY_MS;
pub(crate) const TRIES: i64 = 5;

/// The first that knows a domain is the one that says. «!»: not a school's; «?»: one whose addresses were misused.
static LISTS: [&str; 3] = [include_str!("../../data/not-academic.txt"), include_str!("../../data/academic-es.txt"), include_str!("../../data/academic.txt")];

fn lists() -> &'static [HashSet<&'static str>; 3] {
    static ALL: OnceLock<[HashSet<&str>; 3]> = OnceLock::new();
    ALL.get_or_init(|| LISTS.map(|l| l.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum School {
    Yes,
    No,
    /// Nobody knows it: the administrator says.
    Ask,
}

/// The domain and the ones it hangs from, but for the last word alone.
fn above(domain: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(domain), |d| d.split_once('.').map(|(_, r)| r)).filter(|d| d.contains('.'))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Student {
    pub email: String,
    /// `None`: its school waits for the administrator.
    pub until: Option<i64>,
}

/// A domain nobody knew, as the panel shows it.
#[derive(Clone, Debug, Serialize)]
pub struct SchoolRow {
    pub domain: String,
    pub ok: Option<bool>,
    /// Its students waiting, and those that already are.
    pub waiting: u32,
    pub students: u32,
}

impl Db {
    /// What the administrator said comes before the lists, and the closest domain before the ones above it.
    pub fn school(&self, domain: &str) -> Result<School> {
        let mut said = self.conn.prepare_cached("SELECT ok FROM schools WHERE domain = ?1 AND ok IS NOT NULL")?;
        for d in above(domain) {
            if let Some(ok) = said.query_row([d], |r| r.get::<_, bool>(0)).optional()? {
                return Ok(if ok { School::Yes } else { School::No });
            }
        }
        for l in lists() {
            for d in above(domain) {
                for (mark, says) in [("!", School::No), ("?", School::Ask), ("", School::Yes)] {
                    if l.contains(format!("{mark}{d}").as_str()) {
                        return Ok(says);
                    }
                }
            }
        }
        Ok(School::Ask)
    }

    pub fn is_free_mail(&self, domain: &str) -> bool {
        above(domain).any(|d| lists()[0].contains(format!("!{d}").as_str()))
    }

    pub fn put_student_code(&self, account: Uuid, email: &str, hash: &[u8], ttl_ms: i64) -> Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO student_codes(account_id, email, hash, until, tries) VALUES (?1, ?2, ?3, ?4, 0)", params![account.to_string(), email, hash, now_ms() + ttl_ms])?;
        Ok(())
    }

    /// The address the code was sent to, once. A wrong one spends a try.
    pub fn spend_student_code(&self, account: Uuid, hash: impl Fn(&str) -> Vec<u8>) -> Result<Option<String>> {
        let a = account.to_string();
        let row: Option<(String, Vec<u8>, i64, i64)> = self.conn.query_row("SELECT email, hash, until, tries FROM student_codes WHERE account_id = ?1", [&a], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
        let Some((email, kept, until, tries)) = row else { return Ok(None) };
        let good = until > now_ms() && tries < TRIES && ct_eq(&kept, &hash(&email));
        if good || until <= now_ms() || tries + 1 >= TRIES {
            self.conn.execute("DELETE FROM student_codes WHERE account_id = ?1", [&a])?;
        } else {
            self.conn.execute("UPDATE student_codes SET tries = tries + 1 WHERE account_id = ?1", [&a])?;
        }
        Ok(good.then_some(email))
    }

    pub fn student(&self, account: Uuid) -> Result<Option<Student>> {
        let s: Option<Student> = self.conn.query_row("SELECT email, until FROM students WHERE account_id = ?1", [account.to_string()], |r| Ok(Student { email: r.get(0)?, until: r.get(1)? })).optional()?;
        Ok(s.filter(|s| s.until.is_none_or(|u| u > now_ms())))
    }

    /// An address makes a student of one account, not of several.
    pub fn student_elsewhere(&self, account: Uuid, email: &str) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM students WHERE email = ?2 AND account_id <> ?1 AND (until IS NULL OR until > ?3))", params![account.to_string(), email, now_ms()], |r| r.get(0))?)
    }

    /// `email` is this account's. Until when it is a student, or `None` if its school has to be looked at.
    pub fn put_student(&self, account: Uuid, email: &str) -> Result<Option<i64>> {
        let domain = email.rsplit('@').next().unwrap_or_default();
        let until = match self.school(domain)? {
            School::Yes => Some(now_ms() + YEAR_MS),
            _ => {
                self.conn.execute("INSERT OR IGNORE INTO schools(domain, at) VALUES (?1, ?2)", params![domain, now_ms()])?;
                None
            }
        };
        self.conn.execute("INSERT OR REPLACE INTO students(account_id, email, domain, until, at) VALUES (?1, ?2, ?3, ?4, ?5)", params![account.to_string(), email, domain, until, now_ms()])?;
        Ok(until)
    }

    /// Those that waited come first.
    pub fn schools(&self) -> Result<Vec<SchoolRow>> {
        let mut st = self.conn.prepare(
            "SELECT domain, ok, (SELECT COUNT(*) FROM students s WHERE s.domain = d.domain AND until IS NULL), (SELECT COUNT(*) FROM students s WHERE s.domain = d.domain AND until > ?1)
             FROM schools d ORDER BY ok IS NOT NULL, at DESC, domain",
        )?;
        Ok(st.query_map([now_ms()], |r| Ok(SchoolRow { domain: r.get(0)?, ok: r.get(1)?, waiting: r.get(2)?, students: r.get(3)? }))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Is `domain` a school's? Those who waited for it, to be told.
    pub fn set_school(&mut self, domain: &str, ok: bool) -> Result<Vec<Uuid>> {
        let tx = self.conn.transaction()?;
        tx.execute("INSERT INTO schools(domain, ok, at) VALUES (?1, ?2, ?3) ON CONFLICT(domain) DO UPDATE SET ok = excluded.ok", params![domain, ok, now_ms()])?;
        let who: Vec<Uuid> = {
            let mut st = tx.prepare("SELECT account_id FROM students WHERE until IS NULL AND (domain = ?1 OR domain LIKE '%.' || ?1)")?;
            st.query_map([domain], |r| crate::db::uuid_of(r.get(0)?))?.collect::<rusqlite::Result<_>>()?
        };
        for a in &who {
            if ok {
                tx.execute("UPDATE students SET until = ?2 WHERE account_id = ?1", params![a.to_string(), now_ms() + YEAR_MS])?;
            } else {
                tx.execute("DELETE FROM students WHERE account_id = ?1", [a.to_string()])?;
            }
        }
        tx.commit()?;
        Ok(who)
    }

    /// As if nobody had said.
    pub fn forget_school(&self, domain: &str) -> Result<()> {
        self.conn.execute("DELETE FROM schools WHERE domain = ?1", [domain])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn universities_and_schools_everywhere() {
        let d = tempfile::tempdir().unwrap();
        let mut db = Db::open(&d.path().join("x.db")).unwrap();
        for ok in ["mit.edu", "ox.ac.uk", "alumnos.upm.es", "correo.ugr.es", "educa.madrid.org", "educa.jcyl.es", "educastur.es", "alu.edu.gva.es", "alumno.uned.es"] {
            assert_eq!(db.school(ok).unwrap(), School::Yes, "{ok}");
        }
        for no in ["gmail.com", "hotmail.es", "sub.yahoo.com", "edu.gva.es", "alum.mit.edu"] {
            assert_eq!(db.school(no).unwrap(), School::No, "{no}");
        }
        for ask in ["iesdemipueblo.test", "es", "com", "example.org"] {
            assert_eq!(db.school(ask).unwrap(), School::Ask, "{ask}");
        }
        // A school nobody knew.
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        assert_eq!(db.put_student(a, "ana@alumnos.iesdemipueblo.test").unwrap(), None);
        assert_eq!(db.student(a).unwrap().unwrap().until, None);
        assert!(db.student_elsewhere(b, "ana@alumnos.iesdemipueblo.test").unwrap());
        assert_eq!(db.set_school("iesdemipueblo.test", true).unwrap(), [a]);
        assert!(db.student(a).unwrap().unwrap().until.is_some());
        assert!(db.put_student(b, "leo@iesdemipueblo.test").unwrap().is_some());
        // The closest one says.
        db.set_school("profes.iesdemipueblo.test", false).unwrap();
        assert_eq!((db.school("profes.iesdemipueblo.test").unwrap(), db.school("iesdemipueblo.test").unwrap()), (School::No, School::Yes));
    }
}
