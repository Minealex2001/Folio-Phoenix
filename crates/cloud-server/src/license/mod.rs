//! The licence of a company's own server (docs/FOLIO_CLOUD_LICENCIAS.md): what Folio signs, what that server makes of it
//! ([`own`]) and who gives them out ([`folio`]). One licence, one server. It is asked about only while its payment may
//! still be given back; then it is for good.

pub(crate) mod folio;
pub(crate) mod own;

use anyhow::{Result, ensure};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::crypto::{Ed25519Pair, b64url, hkdf32, unb64url, unhex, verify};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::admin::db::DAY_MS;
use crate::setup_key::SetupKey;

/// The licences this server takes: of its own major version.
pub const MAJOR: u32 = 1;
/// How long after it is bought a licence is asked about: what a card's payment may be disputed for.
pub const WATCHED_MS: i64 = 120 * DAY_MS;
/// Without a word from Folio in that time, the server stops after this long; it warns before.
pub const ALONE_MS: i64 = 30 * DAY_MS;
const CONTEXT: &[u8] = b"folio-cloud licence v1";
const KEYS: &str = include_str!("../../license-keys.txt");

/// `install`: the server it is for. `fixed`: it is never asked about again.
pub(crate) const SCHEMA_17: &str = "
ALTER TABLE licenses ADD COLUMN install TEXT;
ALTER TABLE licenses ADD COLUMN server TEXT;
ALTER TABLE licenses ADD COLUMN token BLOB;
ALTER TABLE licenses ADD COLUMN active_at INTEGER;
ALTER TABLE licenses ADD COLUMN seen_at INTEGER;
ALTER TABLE licenses ADD COLUMN fixed_at INTEGER;
ALTER TABLE licenses ADD COLUMN released_at INTEGER;
ALTER TABLE licenses ADD COLUMN move_asked INTEGER;
CREATE UNIQUE INDEX licenses_install ON licenses(install) WHERE install IS NOT NULL;
CREATE TABLE activations (
  code TEXT PRIMARY KEY, secret BLOB NOT NULL UNIQUE, install TEXT NOT NULL, name TEXT NOT NULL, version TEXT NOT NULL,
  major INTEGER NOT NULL, asked INTEGER NOT NULL, expires INTEGER NOT NULL, license TEXT
);
";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    pub id: Uuid,
    pub install: Uuid,
    pub major: u32,
    /// `None`: as many as they are.
    pub max_editors: Option<u32>,
    pub bought: i64,
    pub fixed: bool,
}

impl Signed {
    pub fn seal(&self, key: &Ed25519Pair) -> Result<String> {
        let body = serde_json::to_vec(self)?;
        Ok(format!("{}.{}", b64url(&body), b64url(&key.sign(CONTEXT, &body))))
    }

    /// Of one of `keys`, or nothing.
    pub fn open(text: &str, keys: &[[u8; 32]]) -> Result<Signed> {
        let (body, sig) = text.split_once('.').and_then(|(b, s)| Some((unb64url(b)?, unb64url(s)?))).ok_or_else(|| anyhow::anyhow!("not a licence"))?;
        ensure!(keys.iter().any(|k| verify(k, CONTEXT, &body, &sig).is_ok()), "the licence is not signed by Folio");
        Ok(serde_json::from_slice(&body)?)
    }
}

/// The one of this server, that comes out of its own secrets.
pub(crate) fn key_of(k: &SetupKey) -> Ed25519Pair {
    Ed25519Pair::from_seed(&hkdf32(&k.code_key[..], b"folio-cloud licences", &[b"sign"]))
}

/// The key a server in `data` signs with, for `license-keys.txt`.
pub fn public_key_in(data: &std::path::Path) -> Result<String> {
    let k = SetupKey::parse(&zeroize::Zeroizing::new(std::fs::read(data.join("server-setup.key"))?))?;
    Ok(folio_cloud_proto::crypto::hex(&key_of(&k).public()))
}

pub fn parse_key(s: &str) -> Option<[u8; 32]> {
    unhex(s.trim())?.try_into().ok()
}

/// Those whose signature is good, as built.
pub fn known_keys() -> Vec<[u8; 32]> {
    KEYS.lines().filter(|l| !l.starts_with('#')).filter_map(parse_key).collect()
}

/// One more person would edit than the licence is for.
#[derive(Debug)]
pub struct NoSeats;

impl std::fmt::Display for NoSeats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("nobody else can edit with this server's licence")
    }
}

impl std::error::Error for NoSeats {}

/// Who can write in some notebook, once each: not who only reads, is suspended or is leaving.
pub(crate) fn editors(c: &Connection) -> Result<u32> {
    Ok(c.query_row(
        "SELECT COUNT(DISTINCT m.account_id) FROM members m JOIN notebooks n ON n.id = m.notebook_id JOIN accounts a ON a.id = m.account_id
         WHERE m.role <> 'reader' AND n.deleted_at IS NULL AND a.deleted_at IS NULL AND a.suspended_at IS NULL AND a.delete_after IS NULL",
        [],
        |r| r.get(0),
    )?)
}

/// `change`, unless with it more people edit than `most`. Where there are more already, nobody loses anything.
pub(crate) fn within<T>(c: &Connection, most: Option<u32>, change: impl FnOnce() -> Result<T>) -> Result<T> {
    let Some(most) = most else { return change() };
    let before = editors(c)?;
    let out = change()?;
    let now = editors(c)?;
    if now > most && now > before {
        return Err(NoSeats.into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_licence_is_good_only_as_folio_signed_it() {
        let (k, other) = (Ed25519Pair::generate(), Ed25519Pair::generate());
        let l = Signed { id: Uuid::new_v4(), install: Uuid::new_v4(), major: 1, max_editors: Some(10), bought: 5, fixed: false };
        let t = l.seal(&k).unwrap();
        assert_eq!(Signed::open(&t, &[other.public(), k.public()]).unwrap(), l);
        assert!(Signed::open(&t, &[other.public()]).is_err() && Signed::open(&t, &[]).is_err());
        let more = b64url(&serde_json::to_vec(&Signed { max_editors: None, ..l }).unwrap());
        assert!(Signed::open(&format!("{more}.{}", t.split_once('.').unwrap().1), &[k.public()]).is_err());
        assert!(Signed::open("", &[k.public()]).is_err());
    }

    #[test]
    fn the_keys_of_the_file_are_keys() {
        assert_eq!(known_keys().len(), KEYS.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).count());
    }
}
