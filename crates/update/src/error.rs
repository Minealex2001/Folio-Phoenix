//! Why an update could not be checked, downloaded or applied, in words for the person: the app shows
//! `to_string()` as it is («Último error» in Ajustes › Actualizaciones).

use std::fmt;

use folio_i18n::tr;

#[derive(Debug)]
pub enum UpdateError {
    /// The real release public key is still the placeholder: this build cannot update itself.
    NoReleaseKey,
    /// A development build never updates itself.
    DevBuild,
    /// The signed index is malformed, cut short, or not an index at all.
    BadIndex(String),
    /// The signature does not match the index (tampered, or signed by another key).
    BadSignature,
    /// Signed by a key this build does not know.
    UnknownKey(String),
    /// The index is older than one already accepted (someone serves an old index).
    StaleIndex,
    /// The index says it is for another channel than the one asked for.
    WrongChannel { asked: &'static str, got: &'static str },
    /// No release for this system in the index.
    NoAssetForPlatform(String),
    /// A URL that is not HTTPS, or a host Folio does not download from.
    ForbiddenUrl(String),
    TooManyRedirects,
    /// The server answered with an HTTP error.
    Http(u16),
    /// No connection, timeout, TLS…
    Network(String),
    /// The download is bigger or smaller than the index says.
    WrongSize { expected: u64, got: u64 },
    /// The download's SHA-256 is not the one in the index.
    HashMismatch,
    Cancelled,
    /// Something Folio is doing must finish first (a meeting, a backup, an import).
    Busy(String),
    /// The backup of the notebooks before a newer notebook format failed: nothing is installed.
    BackupFailed { notebook: String, reason: String },
    /// This copy was not installed in a way it can replace by itself (not from the installer, not
    /// inside Folio.app, not an AppImage).
    NotInstalled(String),
    /// Replacing or starting the new version failed.
    Apply(String),
    Io(std::io::Error),
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use UpdateError::*;
        match self {
            NoReleaseKey => f.write_str(&tr!("store-update-err-no-release-key")),
            DevBuild => f.write_str(&tr!("store-update-err-dev-build")),
            BadIndex(why) => f.write_str(&tr!("store-update-err-bad-index", why = why.as_str())),
            BadSignature => f.write_str(&tr!("store-update-err-bad-signature")),
            UnknownKey(id) => f.write_str(&tr!("store-update-err-unknown-key", id = id.as_str())),
            StaleIndex => f.write_str(&tr!("store-update-err-stale-index")),
            WrongChannel { asked, got } => f.write_str(&tr!("store-update-err-wrong-channel", asked = asked.to_string(), got = got.to_string())),
            NoAssetForPlatform(p) => f.write_str(&tr!("store-update-err-no-asset", platform = p.to_string())),
            ForbiddenUrl(u) => f.write_str(&tr!("store-update-err-forbidden-url", url = u.to_string())),
            TooManyRedirects => f.write_str(&tr!("store-update-err-redirects")),
            Http(code) => f.write_str(&tr!("store-update-err-http", code = code.to_string())),
            Network(e) => f.write_str(&tr!("store-update-err-network", error = e.to_string())),
            WrongSize { expected, got } => f.write_str(&tr!("store-update-err-wrong-size", got = got.to_string(), expected = expected.to_string())),
            HashMismatch => f.write_str(&tr!("store-update-err-hash")),
            Cancelled => f.write_str(&tr!("store-update-err-cancelled")),
            Busy(what) => f.write_str(&tr!("store-update-err-busy", what = what.to_string())),
            BackupFailed { notebook, reason } => {
                f.write_str(&tr!("store-update-err-backup-failed", notebook = notebook.to_string(), reason = reason.to_string()))
            }
            NotInstalled(why) => f.write_str(&tr!("store-update-err-not-installed", why = why.to_string())),
            Apply(e) => f.write_str(&tr!("store-update-err-apply", error = e.to_string())),
            Io(e) => f.write_str(&tr!("store-update-err-io", error = e.to_string())),
        }
    }
}

impl std::error::Error for UpdateError {}

impl From<std::io::Error> for UpdateError {
    fn from(e: std::io::Error) -> Self {
        UpdateError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, UpdateError>;
