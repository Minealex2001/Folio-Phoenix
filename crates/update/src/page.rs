//! The signed list of the files of Folio for the browser (`folio-web.json`, next to them; tools/web/build.sh). A page cannot
//! vouch for itself, so Folio on a computer checks what a server gives (Ajustes › Folio Cloud).

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::channel::Channel;
use crate::error::UpdateError;
use crate::index::{SecretKey, TrustedKeys, is_sha256_hex};

/// Its name at the root of the page.
pub const FILE: &str = "folio-web.json";
/// It can never pass for an index of the updater, signed with the same key.
const CONTEXT: &[u8] = b"folio-web-page-v1\0";
const FORMAT: &str = "folio-web-signed";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub version: String,
    pub channel: Channel,
    /// SHA-256 of each file, by its path.
    pub files: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    format: String,
    key: String,
    signature: String,
    page: String,
}

/// A path that stays inside the page's folder.
fn inside(p: &str) -> bool {
    !p.is_empty() && p.split('/').all(|c| !c.is_empty() && !c.starts_with('.') && c.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')))
}

impl Page {
    pub fn is(&self, file: &str, bytes: &[u8]) -> bool {
        let sum: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
        self.files.get(file) == Some(&sum)
    }

    fn valid(&self) -> bool {
        self.files.contains_key("index.html") && self.files.iter().all(|(p, s)| inside(p) && is_sha256_hex(s))
    }
}

pub fn sign(page: &Page, secret: &SecretKey) -> Result<Vec<u8>, UpdateError> {
    if !page.valid() {
        return Err(UpdateError::BadIndex("not a page of Folio".into()));
    }
    let body = serde_json::to_vec(page).expect("serialisable");
    let e = Envelope { format: FORMAT.into(), key: secret.public().id, signature: B64.encode(secret.signature(CONTEXT, &body)), page: B64.encode(&body) };
    Ok(serde_json::to_vec_pretty(&e).expect("serialisable"))
}

/// What is signed, if one of `keys` did. The files are still to be looked at ([`Page::is`]).
pub fn verify(signed: &[u8], keys: &TrustedKeys) -> Result<Page, UpdateError> {
    let bad = |_| UpdateError::BadSignature;
    let e: Envelope = serde_json::from_slice(signed).map_err(|_| UpdateError::BadSignature)?;
    if e.format != FORMAT {
        return Err(UpdateError::BadSignature);
    }
    let body = B64.decode(&e.page).map_err(bad)?;
    keys.check(&e.key, CONTEXT, &body, &B64.decode(&e.signature).map_err(bad)?)?;
    serde_json::from_slice::<Page>(&body).ok().filter(Page::valid).ok_or(UpdateError::BadSignature)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index;

    fn page() -> Page {
        let sum = |b: &[u8]| Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect::<String>();
        Page { version: "1.2.3".into(), channel: Channel::Beta, files: [("index.html".into(), sum(b"<p>")), ("snippets/a/b.js".into(), sum(b"x"))].into() }
    }

    #[test]
    fn only_what_was_signed_passes() {
        let key = SecretKey::generate();
        let keys = TrustedKeys::new(vec![key.public()]);
        let signed = sign(&page(), &key).unwrap();
        let p = verify(&signed, &keys).unwrap();
        assert_eq!(p, page());
        assert!(p.is("index.html", b"<p>") && !p.is("index.html", b"<p>!") && !p.is("other.js", b"x"));
        assert!(verify(&signed, &TrustedKeys::new(vec![SecretKey::generate().public()])).is_err());
        // Another list under the same signature.
        let mut e: Envelope = serde_json::from_slice(&signed).unwrap();
        let mut other = page();
        other.version = "1.2.4".into();
        e.page = B64.encode(serde_json::to_vec(&other).unwrap());
        assert!(verify(&serde_json::to_vec(&e).unwrap(), &keys).is_err());
        // Neither passes for the other's.
        assert!(index::verify(&signed, &keys).is_err());
    }

    #[test]
    fn paths_stay_in_the_page() {
        for bad in ["../x", "/x", "a//b", "a/../b", ".x", "a?b", "https://x/y", ""] {
            let mut p = page();
            p.files.insert(bad.into(), "a".repeat(64));
            assert!(sign(&p, &SecretKey::generate()).is_err(), "{bad}");
        }
    }
}
