//! The signed release index of a channel.
//!
//! One small file per channel, `folio-update-<channel>.json`, published next to the releases:
//!
//! ```json
//! { "format": "folio-update-signed", "key": "<key id>", "signature": "<base64>", "index": "<base64>" }
//! ```
//!
//! `index` is the exact bytes of a JSON [`ReleaseIndex`]; `signature` is Ed25519 over
//! `SIGNING_CONTEXT ‖ those bytes`, checked with `verify_strict` against a public key built into the
//! app. Carrying the index as base64 means nothing is re-serialised before checking: the bytes
//! signed are the bytes verified. Only after the signature holds is the JSON parsed and checked.

use folio_i18n::tr;
use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::channel::Channel;
use crate::error::{Result, UpdateError};
use crate::version::Version;

pub const SIGNED_FORMAT: &str = "folio-update-signed";
pub const INDEX_FORMAT: &str = "folio-update-index";
pub const INDEX_FORMAT_VERSION: u32 = 1;
/// Domain separation: a signature over an index can never be valid for anything else.
pub const SIGNING_CONTEXT: &[u8] = b"folio-update-index-v1\0";
/// A signed index is a few KB; anything far bigger is not one.
pub const MAX_SIGNED_LEN: usize = 1 << 20;

/// The real public key of Folio's releases, base64 of its 32 bytes.
///
/// **The owner fills this in** with the output of `folio-sign keygen` (docs/ACTUALIZACIONES.md).
/// While it is the placeholder, the app refuses to update ([`UpdateError::NoReleaseKey`]).
pub const RELEASE_PUBLIC_KEY: &str = "DLh9Z349sFrmJvV7MvEziN8g3PZIbssgunA8qvUJeu8=";

/// A public key used only by the tests and the fixture `tests/fixtures/folio-update-nightly.json`.
/// Its private half was thrown away after signing the fixture; it is never trusted by the app.
pub const TEST_PUBLIC_KEY: &str = "mFNY7OUUto1Fidw0FTeeDW9OcvJQYpIVwGSRKzgtGXM=";

/// One downloadable file of a release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    /// HTTPS URL (checked again at download time against the allowed hosts).
    pub url: String,
    pub size: u64,
    /// Lowercase hex.
    pub sha256: String,
}

/// What a channel offers now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseIndex {
    pub format: String,
    pub format_version: u32,
    pub channel: Channel,
    /// SemVer: `0.2.0`, `0.2.0-beta.1`, `0.2.0-nightly.202612110400`.
    pub version: String,
    /// Publication time, RFC 3339 UTC (`2026-12-11T04:00:00Z`): shown to the person.
    pub date: String,
    /// Publication time in ms since the epoch: an index older than one already accepted is refused.
    pub published_ms: i64,
    /// Release notes (plain text or light Markdown, Spanish).
    #[serde(default)]
    pub notes: String,
    /// The notebook schema version this release writes (`folio_store::schema::latest_version()`).
    /// Higher than the installed one → every notebook is backed up before applying.
    pub notebook_format: i64,
    /// Per platform (`windows-x86_64`, `macos-aarch64`, `linux-x86_64`, `android-aarch64`, see [`current_platform`]).
    pub assets: BTreeMap<String, Asset>,
}

impl ReleaseIndex {
    pub fn parsed_version(&self) -> Result<Version> {
        Version::parse(&self.version).ok_or_else(|| UpdateError::BadIndex(tr!("store-update-index-version", version = self.version.as_str())))
    }

    /// Checks everything that does not need the network: format, version, hashes, sizes, URLs.
    pub fn validate(&self) -> Result<()> {
        if self.format != INDEX_FORMAT {
            return Err(UpdateError::BadIndex(tr!("store-update-index-not-list")));
        }
        if self.format_version > INDEX_FORMAT_VERSION {
            return Err(UpdateError::BadIndex(tr!("store-update-index-newer-format")));
        }
        self.parsed_version()?;
        if self.assets.is_empty() {
            return Err(UpdateError::BadIndex(tr!("store-update-index-no-files")));
        }
        for (platform, a) in &self.assets {
            if !is_sha256_hex(&a.sha256) {
                return Err(UpdateError::BadIndex(tr!("store-update-index-sha", platform = platform.to_string())));
            }
            if a.size == 0 {
                return Err(UpdateError::BadIndex(tr!("store-update-index-size", platform = platform.to_string())));
            }
            // Tests (and the debug-only test hook of the app) serve files from 127.0.0.1 over plain HTTP; a release
            // build only ever accepts HTTPS. Debug builds never update themselves (`UpdateError::DevBuild`).
            let test_loopback = (cfg!(test) || cfg!(debug_assertions)) && a.url.starts_with("http://127.0.0.1:");
            if !a.url.starts_with("https://") && !test_loopback {
                return Err(UpdateError::ForbiddenUrl(a.url.clone()));
            }
        }
        Ok(())
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).expect("serialisable")
    }
}

pub fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The platform key of this build in an index.
pub fn current_platform() -> String {
    let os = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "android") {
        "android"
    } else {
        "linux"
    };
    format!("{os}-{}", std::env::consts::ARCH)
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    format: String,
    key: String,
    signature: String,
    index: String,
}

/// A public key with its short id (first 8 bytes of its SHA-256, hex).
#[derive(Clone, Debug)]
pub struct PublicKey {
    key: VerifyingKey,
    pub id: String,
}

impl PublicKey {
    /// From base64 of the 32 key bytes.
    pub fn from_base64(s: &str) -> Option<PublicKey> {
        let b = B64.decode(s.trim()).ok()?;
        let arr: [u8; 32] = b.try_into().ok()?;
        let key = VerifyingKey::from_bytes(&arr).ok()?;
        Some(PublicKey { id: key_id(&arr), key })
    }

    pub fn to_base64(&self) -> String {
        B64.encode(self.key.as_bytes())
    }
}

fn key_id(bytes: &[u8; 32]) -> String {
    Sha256::digest(bytes)[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// The keys an index may be signed with.
#[derive(Clone, Debug)]
pub struct TrustedKeys(Vec<PublicKey>);

impl TrustedKeys {
    /// The release key built into the app; an error while it is the placeholder.
    pub fn release() -> Result<TrustedKeys> {
        Self::from_constant(RELEASE_PUBLIC_KEY)
    }

    pub fn from_constant(s: &str) -> Result<TrustedKeys> {
        PublicKey::from_base64(s).map(|k| TrustedKeys(vec![k])).ok_or(UpdateError::NoReleaseKey)
    }

    pub fn new(keys: Vec<PublicKey>) -> TrustedKeys {
        TrustedKeys(keys)
    }

    /// `signature` is of `context` and `body` together, by the key called `id`, which is one of these.
    pub(crate) fn check(&self, id: &str, context: &[u8], body: &[u8], signature: &[u8]) -> Result<()> {
        let key = self.0.iter().find(|k| k.id == id).ok_or_else(|| UpdateError::UnknownKey(id.to_string()))?;
        let sig: [u8; 64] = signature.try_into().map_err(|_| UpdateError::BadSignature)?;
        key.key.verify_strict(&[context, body].concat(), &Signature::from_bytes(&sig)).map_err(|_| UpdateError::BadSignature)
    }
}

/// A private signing key (only the `folio-sign` tool and tests hold one). Wiped on drop.
pub struct SecretKey(SigningKey);

impl SecretKey {
    /// A new random key pair.
    pub fn generate() -> SecretKey {
        let mut seed = Zeroizing::new([0u8; 32]);
        getrandom::fill(seed.as_mut()).expect("system random numbers");
        SecretKey(SigningKey::from_bytes(&seed))
    }

    /// From base64 of the 32-byte seed (the format `folio-sign keygen` writes).
    pub fn from_base64(s: &str) -> Option<SecretKey> {
        let b = Zeroizing::new(B64.decode(s.trim()).ok()?);
        let arr: [u8; 32] = b.as_slice().try_into().ok()?;
        let arr = Zeroizing::new(arr);
        Some(SecretKey(SigningKey::from_bytes(&arr)))
    }

    pub fn to_base64(&self) -> Zeroizing<String> {
        Zeroizing::new(B64.encode(self.0.to_bytes()))
    }

    pub(crate) fn signature(&self, context: &[u8], body: &[u8]) -> [u8; 64] {
        self.0.sign(&[context, body].concat()).to_bytes()
    }

    pub fn public(&self) -> PublicKey {
        let key = self.0.verifying_key();
        PublicKey { id: key_id(key.as_bytes()), key }
    }
}

/// Sign the exact bytes of an index (after checking they are a valid index).
pub fn sign(index_json: &[u8], secret: &SecretKey) -> Result<Vec<u8>> {
    let idx: ReleaseIndex = serde_json::from_slice(index_json).map_err(|e| UpdateError::BadIndex(e.to_string()))?;
    idx.validate()?;
    let env = Envelope {
        format: SIGNED_FORMAT.into(),
        key: secret.public().id,
        signature: B64.encode(secret.signature(SIGNING_CONTEXT, index_json)),
        index: B64.encode(index_json),
    };
    Ok(serde_json::to_vec_pretty(&env).expect("serialisable"))
}

/// Check a signed index and return what it says. Nothing in it is used before the signature holds.
pub fn verify(signed: &[u8], keys: &TrustedKeys) -> Result<ReleaseIndex> {
    if signed.len() > MAX_SIGNED_LEN {
        return Err(UpdateError::BadIndex(tr!("store-update-index-too-big")));
    }
    let env: Envelope = serde_json::from_slice(signed).map_err(|_| UpdateError::BadIndex(tr!("store-update-index-unreadable")))?;
    if env.format != SIGNED_FORMAT {
        return Err(UpdateError::BadIndex(tr!("store-update-index-not-signed")));
    }
    if !keys.0.iter().any(|k| k.id == env.key) {
        return Err(UpdateError::UnknownKey(env.key));
    }
    let sig = B64.decode(env.signature.trim()).map_err(|_| UpdateError::BadSignature)?;
    let index_bytes = B64.decode(env.index.trim()).map_err(|_| UpdateError::BadIndex(tr!("store-update-index-unreadable")))?;
    keys.check(&env.key, SIGNING_CONTEXT, &index_bytes, &sig)?;
    let idx: ReleaseIndex = serde_json::from_slice(&index_bytes).map_err(|e| UpdateError::BadIndex(e.to_string()))?;
    idx.validate()?;
    Ok(idx)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn sample(channel: Channel, version: &str, published_ms: i64) -> ReleaseIndex {
        let mut assets = BTreeMap::new();
        assets.insert(
            current_platform(),
            Asset { url: "https://github.com/Minealex2001/Folio-Phoenix/releases/download/x/f".into(), size: 3, sha256: "ab".repeat(32) },
        );
        ReleaseIndex {
            format: INDEX_FORMAT.into(),
            format_version: 1,
            channel,
            version: version.into(),
            date: "2026-12-11T04:00:00Z".into(),
            published_ms,
            notes: "Notas".into(),
            notebook_format: folio_store::schema::latest_version(),
            assets,
        }
    }

    fn keys_of(s: &SecretKey) -> TrustedKeys {
        TrustedKeys::new(vec![s.public()])
    }

    #[test]
    fn a_valid_signature_is_accepted() {
        let sk = SecretKey::generate();
        let idx = sample(Channel::Beta, "0.2.0-beta.1", 1);
        let signed = sign(&idx.to_json(), &sk).unwrap();
        assert_eq!(verify(&signed, &keys_of(&sk)).unwrap(), idx);
    }

    #[test]
    fn a_tampered_index_is_refused() {
        let sk = SecretKey::generate();
        let idx = sample(Channel::Beta, "0.2.0", 1);
        let signed = sign(&idx.to_json(), &sk).unwrap();
        let mut env: serde_json::Value = serde_json::from_slice(&signed).unwrap();
        let mut evil = idx.clone();
        evil.assets.values_mut().next().unwrap().url = "https://github.com/evil/evil/releases/download/x/f".into();
        env["index"] = B64.encode(evil.to_json()).into();
        let r = verify(&serde_json::to_vec(&env).unwrap(), &keys_of(&sk));
        assert!(matches!(r, Err(UpdateError::BadSignature)), "{r:?}");
    }

    #[test]
    fn an_invalid_signature_is_refused() {
        let sk = SecretKey::generate();
        let signed = sign(&sample(Channel::Beta, "0.2.0", 1).to_json(), &sk).unwrap();
        let mut env: serde_json::Value = serde_json::from_slice(&signed).unwrap();
        let mut sig = B64.decode(env["signature"].as_str().unwrap()).unwrap();
        sig[10] ^= 1;
        env["signature"] = B64.encode(&sig).into();
        assert!(matches!(verify(&serde_json::to_vec(&env).unwrap(), &keys_of(&sk)), Err(UpdateError::BadSignature)));
        env["signature"] = "not base64 !!".into();
        assert!(matches!(verify(&serde_json::to_vec(&env).unwrap(), &keys_of(&sk)), Err(UpdateError::BadSignature)));
    }

    #[test]
    fn a_truncated_signature_or_file_is_refused() {
        let sk = SecretKey::generate();
        let signed = sign(&sample(Channel::Beta, "0.2.0", 1).to_json(), &sk).unwrap();
        let mut env: serde_json::Value = serde_json::from_slice(&signed).unwrap();
        let sig = B64.decode(env["signature"].as_str().unwrap()).unwrap();
        env["signature"] = B64.encode(&sig[..63]).into();
        assert!(matches!(verify(&serde_json::to_vec(&env).unwrap(), &keys_of(&sk)), Err(UpdateError::BadSignature)));
        // The file itself cut short.
        for cut in [0, 10, signed.len() / 2, signed.len() - 2] {
            assert!(matches!(verify(&signed[..cut], &keys_of(&sk)), Err(UpdateError::BadIndex(_))), "cut at {cut}");
        }
    }

    #[test]
    fn a_signature_by_another_key_is_refused() {
        let ours = SecretKey::generate();
        let theirs = SecretKey::generate();
        let signed = sign(&sample(Channel::Beta, "0.2.0", 1).to_json(), &theirs).unwrap();
        assert!(matches!(verify(&signed, &keys_of(&ours)), Err(UpdateError::UnknownKey(_))));
        // Even when the envelope claims our key id, the signature does not hold.
        let mut env: serde_json::Value = serde_json::from_slice(&signed).unwrap();
        env["key"] = ours.public().id.into();
        assert!(matches!(verify(&serde_json::to_vec(&env).unwrap(), &keys_of(&ours)), Err(UpdateError::BadSignature)));
    }

    #[test]
    fn the_placeholder_key_refuses_to_update() {
        assert!(matches!(TrustedKeys::from_constant("PENDIENTE-CLAVE-PUBLICA-DE-FOLIO"), Err(UpdateError::NoReleaseKey)));
        if RELEASE_PUBLIC_KEY.starts_with("PENDIENTE") {
            assert!(matches!(TrustedKeys::release(), Err(UpdateError::NoReleaseKey)));
        }
        assert!(TrustedKeys::from_constant(TEST_PUBLIC_KEY).is_ok());
        assert_ne!(RELEASE_PUBLIC_KEY, TEST_PUBLIC_KEY, "the test key must never be the release key");
    }

    #[test]
    fn invalid_indexes_are_refused_even_when_signed() {
        let sk = SecretKey::generate();
        let mut idx = sample(Channel::Beta, "0.2.0", 1);
        idx.assets.values_mut().next().unwrap().url = "http://github.com/x".into();
        assert!(sign(&idx.to_json(), &sk).is_err());
        let mut idx = sample(Channel::Beta, "no-version", 1);
        assert!(sign(&idx.to_json(), &sk).is_err());
        idx.version = "0.2.0".into();
        idx.assets.values_mut().next().unwrap().sha256 = "AB".repeat(32);
        assert!(sign(&idx.to_json(), &sk).is_err());
    }

    #[test]
    fn secret_keys_round_trip() {
        let sk = SecretKey::generate();
        let again = SecretKey::from_base64(&sk.to_base64()).unwrap();
        assert_eq!(sk.public().to_base64(), again.public().to_base64());
        assert_eq!(PublicKey::from_base64(&sk.public().to_base64()).unwrap().id, sk.public().id);
        assert!(SecretKey::from_base64("short").is_none());
    }
}
