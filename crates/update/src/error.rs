//! Why an update could not be checked, downloaded or applied, in words for the person: the app shows
//! `to_string()` as it is («Último error» in Ajustes › Actualizaciones).

use std::fmt;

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
            NoReleaseKey => write!(f, "Esta versión de Folio todavía no se actualiza sola. Descarga la última desde la página de versiones."),
            DevBuild => write!(f, "Las compilaciones de desarrollo no se actualizan solas."),
            BadIndex(why) => write!(f, "La lista de versiones no es válida ({why})."),
            BadSignature => write!(f, "La firma de la lista de versiones no es válida: no se instala nada."),
            UnknownKey(id) => write!(f, "La lista de versiones está firmada con una clave desconocida ({id}): no se instala nada."),
            StaleIndex => write!(f, "La lista de versiones recibida es más antigua que una ya vista: se ignora."),
            WrongChannel { asked, got } => write!(f, "Se pidió la lista del canal {asked} y llegó la de {got}: se ignora."),
            NoAssetForPlatform(p) => write!(f, "Esta versión no tiene instalador para este sistema ({p})."),
            ForbiddenUrl(u) => write!(f, "Folio no descarga de esta dirección: {u}"),
            TooManyRedirects => write!(f, "La descarga redirige demasiadas veces."),
            Http(code) => write!(f, "El servidor respondió con un error ({code})."),
            Network(e) => write!(f, "No se pudo conectar: {e}"),
            WrongSize { expected, got } => write!(f, "La descarga no tiene el tamaño esperado ({got} bytes en lugar de {expected}): se descarta."),
            HashMismatch => write!(f, "La descarga no coincide con la firmada (SHA-256 distinto): se descarta."),
            Cancelled => write!(f, "Cancelado."),
            Busy(what) => write!(f, "No se puede actualizar ahora: {what}."),
            BackupFailed { notebook, reason } => {
                write!(f, "No se pudo hacer la copia de seguridad de «{notebook}» antes de actualizar ({reason}). No se ha instalado nada.")
            }
            NotInstalled(why) => write!(f, "Esta copia de Folio no puede actualizarse sola: {why}"),
            Apply(e) => write!(f, "No se pudo aplicar la actualización: {e}"),
            Io(e) => write!(f, "Error de disco: {e}"),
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
