//! API keys of the cloud providers (Mistral, OpenAI, Claude, Gemini, Meta): in the system keyring under
//! `quill/provider/<id>` (decided in docs/QUILL_ARQUITECTURA.md). Without a keyring, only in memory for
//! this session, and the interface says so («Solo en esta sesión»). Never in preferences, logs or errors.
//!
//! Keyring calls can block (a locked keyring may ask): run them off the UI thread.

use std::sync::{Arc, Mutex, OnceLock};

use folio_llm::ProviderKind;
use folio_secrets::{MemoryStore, SecretStore, SystemKeyring};
use zeroize::Zeroizing;

use crate::acct_secrets::{KeyringState, probe_keyring};

/// Where a provider's key is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPlace {
    Keyring,
    /// No keyring: in memory until Folio closes.
    Session,
}

struct Shared {
    keyring: Arc<SystemKeyring>,
    session: Arc<MemoryStore>,
    /// Which providers have a key, as last seen (so the UI never has to block to know).
    known: Mutex<Vec<(ProviderKind, KeyPlace)>>,
}

fn shared() -> &'static Shared {
    static S: OnceLock<Shared> = OnceLock::new();
    S.get_or_init(|| Shared {
        keyring: Arc::new(SystemKeyring::new(folio_update::identity().bundle_id)),
        session: Arc::new(MemoryStore::new()),
        known: Mutex::new(Vec::new()),
    })
}

/// The keyring entry of a provider.
pub fn entry(kind: ProviderKind) -> String {
    format!("quill/provider/{}", kind.id())
}

fn keyring_ok() -> bool {
    probe_keyring() == KeyringState::Available
}

fn remember(kind: ProviderKind, place: Option<KeyPlace>) {
    let mut k = shared().known.lock().unwrap_or_else(|e| e.into_inner());
    k.retain(|(p, _)| *p != kind);
    if let Some(pl) = place {
        k.push((kind, pl));
    }
}

/// Where the key of `kind` is, as last read or written (does not block).
pub fn known(kind: ProviderKind) -> Option<KeyPlace> {
    shared().known.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(p, _)| *p == kind).map(|x| x.1)
}

/// Save a key (blocking). Returns where it went.
pub fn save(kind: ProviderKind, key: &str) -> Result<KeyPlace, String> {
    let s = shared();
    let name = entry(kind);
    let key = key.trim();
    if key.is_empty() {
        return Err("La clave está vacía.".into());
    }
    let place = if keyring_ok() {
        match s.keyring.put(&name, key.as_bytes()) {
            Ok(()) => KeyPlace::Keyring,
            Err(_) => {
                s.session.put(&name, key.as_bytes()).map_err(|_| "No se pudo guardar la clave.".to_string())?;
                KeyPlace::Session
            }
        }
    } else {
        s.session.put(&name, key.as_bytes()).map_err(|_| "No se pudo guardar la clave.".to_string())?;
        KeyPlace::Session
    };
    // Only one copy: a key saved in the keyring replaces a session one and the other way round.
    match place {
        KeyPlace::Keyring => {
            let _ = s.session.delete(&name);
        }
        KeyPlace::Session => {}
    }
    remember(kind, Some(place));
    crate::diag::info("quill: clave guardada", &[("proveedor", crate::diag::Value::Word(kind.id()))]);
    Ok(place)
}

/// Read a key (blocking).
pub fn load(kind: ProviderKind) -> Option<Zeroizing<String>> {
    let s = shared();
    let name = entry(kind);
    let from = |st: &dyn SecretStore| st.get(&name).ok().flatten().and_then(|b| String::from_utf8(b.to_vec()).ok()).map(Zeroizing::new);
    if let Some(k) = from(s.session.as_ref()) {
        remember(kind, Some(KeyPlace::Session));
        return Some(k);
    }
    if keyring_ok()
        && let Some(k) = from(s.keyring.as_ref())
    {
        remember(kind, Some(KeyPlace::Keyring));
        return Some(k);
    }
    remember(kind, None);
    None
}

/// Remove a key everywhere (blocking).
pub fn delete(kind: ProviderKind) {
    let s = shared();
    let name = entry(kind);
    let _ = s.session.delete(&name);
    if keyring_ok() {
        let _ = s.keyring.delete(&name);
    }
    remember(kind, None);
    crate::diag::info("quill: clave quitada", &[("proveedor", crate::diag::Value::Word(kind.id()))]);
}

/// Read which cloud providers have a key (blocking; fills [`known`]).
pub fn refresh_all() {
    for k in super::service::cloud_kinds() {
        let _ = load(k);
    }
}

/// «Solo en esta sesión» or the keyring's name, for Ajustes.
pub fn place_text(p: KeyPlace) -> String {
    match p {
        KeyPlace::Keyring => format!("Guardada en {}. Folio no la vuelve a mostrar ni la copia a la libreta.", crate::wording::key_store()),
        KeyPlace::Session => "Solo en esta sesión: este equipo no tiene llavero, así que la clave se olvida al cerrar Folio.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_per_provider() {
        assert_eq!(entry(ProviderKind::OpenAi), "quill/provider/openai");
        assert_eq!(entry(ProviderKind::Anthropic), "quill/provider/anthropic");
        assert_ne!(entry(ProviderKind::Gemini), entry(ProviderKind::OpenAi));
    }

    #[test]
    fn without_a_keyring_the_key_lives_only_in_the_session() {
        // SAFETY: tests of this module are the only readers of this variable in this process.
        unsafe { std::env::set_var("FOLIO_TEST_NO_KEYRING", "1") };
        if probe_keyring() != KeyringState::Missing {
            return; // another test probed a real keyring first; nothing to check here
        }
        assert_eq!(save(ProviderKind::Gemini, "  clave-de-prueba  ").unwrap(), KeyPlace::Session);
        assert_eq!(load(ProviderKind::Gemini).as_deref().map(|s| s.as_str()), Some("clave-de-prueba"));
        assert_eq!(known(ProviderKind::Gemini), Some(KeyPlace::Session));
        delete(ProviderKind::Gemini);
        assert!(load(ProviderKind::Gemini).is_none());
        assert!(save(ProviderKind::Gemini, "   ").is_err());
    }
}
