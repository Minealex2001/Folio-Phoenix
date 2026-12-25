//! API keys of the cloud connections (Mistral, OpenAI, Claude, Gemini, Meta, DeepSeek): in the system keyring,
//! one entry per connection, `quill/connection/<id>` (decided in docs/QUILL_ARQUITECTURA.md). Before there were
//! several connections (until 2026-12-14) the entry was per provider, `quill/provider/<kind>`: a migrated
//! connection (`legacy_key`) reads that one the first time and moves it to its own entry. Without a keyring,
//! only in memory for this session, and the interface says so («Solo en esta sesión»). Never in preferences,
//! logs or errors.
//!
//! Keyring calls can block (a locked keyring may ask): run them off the UI thread.

use std::sync::{Arc, Mutex, OnceLock};

use folio_llm::ProviderKind;
use folio_secrets::{MemoryStore, SecretStore, SystemKeyring};
use zeroize::Zeroizing;

use crate::acct_secrets::{KeyringState, probe_keyring};

/// Where a connection's key is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPlace {
    Keyring,
    /// No keyring: in memory until Folio closes.
    Session,
}

/// Which key: the connection's id, its provider and whether it may still be in the old per-provider entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRef {
    /// Empty: only the old per-provider entry (a set-up with no connection, never saved).
    pub id: String,
    pub kind: ProviderKind,
    pub legacy: bool,
}

impl KeyRef {
    pub fn of(c: &super::prefs::Connection) -> Self {
        Self { id: c.id.clone(), kind: c.kind, legacy: c.legacy_key }
    }
}

struct Shared {
    keyring: Arc<SystemKeyring>,
    session: Arc<MemoryStore>,
    /// Which connections have a key, as last seen (so the UI never has to block to know).
    known: Mutex<Vec<(String, KeyPlace)>>,
}

fn shared() -> &'static Shared {
    static S: OnceLock<Shared> = OnceLock::new();
    S.get_or_init(|| Shared {
        keyring: Arc::new(SystemKeyring::new(folio_update::identity().bundle_id)),
        session: Arc::new(MemoryStore::new()),
        known: Mutex::new(Vec::new()),
    })
}

/// The keyring entry of a connection.
pub fn entry(id: &str) -> String {
    format!("quill/connection/{id}")
}

/// The entry of before connections (one per provider).
pub fn legacy_entry(kind: ProviderKind) -> String {
    format!("quill/provider/{}", kind.id())
}

/// The entries taken away on purpose since Folio started: a key that is only missing is not one of them.
static GONE: Mutex<std::collections::BTreeSet<String>> = Mutex::new(std::collections::BTreeSet::new());
type Tell = Box<dyn Fn() + Send>;
static TELL: Mutex<Option<Tell>> = Mutex::new(None);

pub(crate) fn taken_away() -> std::collections::BTreeSet<String> {
    GONE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Call `f`, on whatever thread, when a key is saved or taken away (`cloud/prefs_sync.rs`).
pub(crate) fn on_change(f: impl Fn() + Send + 'static) {
    *TELL.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
}

fn changed(name: &str, gone: bool) {
    {
        let mut g = GONE.lock().unwrap_or_else(|e| e.into_inner());
        if gone { g.insert(name.to_string()) } else { g.remove(name) };
    }
    if gone && let Some(id) = name.strip_prefix("quill/connection/") {
        remember(id, None);
    }
    if let Some(f) = &*TELL.lock().unwrap_or_else(|e| e.into_inner()) {
        f();
    }
}

fn keyring_ok() -> bool {
    probe_keyring() == KeyringState::Available
}

fn remember(id: &str, place: Option<KeyPlace>) {
    let mut k = shared().known.lock().unwrap_or_else(|e| e.into_inner());
    k.retain(|(p, _)| p != id);
    if let Some(pl) = place {
        k.push((id.to_string(), pl));
    }
}

/// Where the key of connection `id` is, as last read or written (does not block).
pub fn known(id: &str) -> Option<KeyPlace> {
    shared().known.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(p, _)| p == id).map(|x| x.1)
}

fn put(name: &str, key: &str) -> Result<KeyPlace, String> {
    let s = shared();
    let place = if keyring_ok() {
        match s.keyring.put(name, key.as_bytes()) {
            Ok(()) => KeyPlace::Keyring,
            Err(e) => {
                crate::diag::warn("keyring: could not save key, kept in session only", &[("entry", crate::diag::text(name_kind(name))), ("error", crate::diag::err(&e))]);
                s.session.put(name, key.as_bytes()).map_err(|e| {
                    crate::diag::warn("keyring: could not save in session either", &[("error", crate::diag::err(&e))]);
                    folio_i18n::tr!("quillui-misc-key-save-failed")
                })?;
                KeyPlace::Session
            }
        }
    } else {
        crate::diag::debug("keyring: no system keyring, key kept in session only", &[("entry", crate::diag::text(name_kind(name)))]);
        s.session.put(name, key.as_bytes()).map_err(|e| {
            crate::diag::warn("keyring: could not save key in session", &[("error", crate::diag::err(&e))]);
            folio_i18n::tr!("quillui-misc-key-save-failed")
        })?;
        KeyPlace::Session
    };
    // Only one copy: a key saved in the keyring replaces a session one.
    if place == KeyPlace::Keyring {
        let _ = s.session.delete(name); // memory only: nothing to report
    }
    changed(name, false);
    Ok(place)
}

/// The kind of an entry name for the log (`quill/connection`, `quill/provider`, `quill/mcp-server`…): never the id.
fn name_kind(name: &str) -> String {
    name.rsplit_once('/').map(|(k, _)| k).unwrap_or("-").to_string()
}

fn read(name: &str) -> Option<(Zeroizing<String>, KeyPlace)> {
    let s = shared();
    let from = |st: &dyn SecretStore| match st.get(name) {
        Ok(v) => v.and_then(|b| String::from_utf8(b.to_vec()).ok()).map(Zeroizing::new),
        Err(e) => {
            crate::diag::warn("keyring: could not read a key", &[("entry", crate::diag::text(name_kind(name))), ("error", crate::diag::err(&e))]);
            None
        }
    };
    if let Some(k) = from(s.session.as_ref()) {
        return Some((k, KeyPlace::Session));
    }
    if keyring_ok()
        && let Some(k) = from(s.keyring.as_ref())
    {
        return Some((k, KeyPlace::Keyring));
    }
    None
}

fn erase(name: &str) {
    let s = shared();
    let _ = s.session.delete(name); // memory only: nothing to report
    if keyring_ok()
        && let Err(e) = s.keyring.delete(name)
    {
        crate::diag::warn("keyring: could not delete a key", &[("entry", crate::diag::text(name_kind(name))), ("error", crate::diag::err(&e))]);
    }
    changed(name, true);
}

/// Save any secret of Quill under its own entry name (blocking): external MCP servers (`ext_mcp.rs`).
pub fn put_named(name: &str, value: &str) -> Result<KeyPlace, String> {
    let place = put(name, value)?;
    if let Some(id) = name.strip_prefix("quill/connection/") {
        remember(id, Some(place));
    }
    Ok(place)
}

/// Read a secret saved with [`put_named`] (blocking).
pub fn read_named(name: &str) -> Option<(Zeroizing<String>, KeyPlace)> {
    read(name)
}

/// Remove a secret saved with [`put_named`] everywhere (blocking).
pub fn erase_named(name: &str) {
    erase(name)
}

/// Save a connection's key (blocking). Returns where it went. A migrated connection's old entry is removed: the
/// new key replaces it.
pub fn save(r: &KeyRef, key: &str) -> Result<KeyPlace, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err(folio_i18n::tr!("quillui-misc-key-empty"));
    }
    let name = if r.id.is_empty() { legacy_entry(r.kind) } else { entry(&r.id) };
    let place = put(&name, key)?;
    if r.legacy && !r.id.is_empty() {
        erase(&legacy_entry(r.kind));
    }
    remember(&r.id, Some(place));
    crate::diag::info("quill: key saved", &[("provider", crate::diag::Value::Word(r.kind.id())), ("place", match place { KeyPlace::Keyring => "keyring", KeyPlace::Session => "session" }.into())]);
    Ok(place)
}

/// Read a connection's key (blocking). A migrated connection's key still in the old per-provider entry is moved
/// to the connection's own entry now.
pub fn load(r: &KeyRef) -> Option<Zeroizing<String>> {
    if !r.id.is_empty()
        && let Some((k, place)) = read(&entry(&r.id))
    {
        remember(&r.id, Some(place));
        return Some(k);
    }
    if r.legacy || r.id.is_empty() {
        let old = legacy_entry(r.kind);
        if let Some((k, place)) = read(&old) {
            if r.id.is_empty() {
                remember(&r.id, Some(place));
                return Some(k);
            }
            // Move it: written to the new entry first, the old one is removed only once that worked.
            let place = match put(&entry(&r.id), &k) {
                Ok(p) => {
                    erase(&old);
                    crate::diag::info("quill: key moved to its connection", &[("provider", crate::diag::Value::Word(r.kind.id()))]);
                    p
                }
                Err(e) => {
                    crate::diag::warn("quill: could not move key to its connection", &[("provider", crate::diag::Value::Word(r.kind.id())), ("error", crate::diag::text(&e))]);
                    place
                }
            };
            remember(&r.id, Some(place));
            return Some(k);
        }
    }
    remember(&r.id, None);
    None
}

/// Remove a connection's key everywhere (blocking), the old per-provider entry too for a migrated one.
pub fn delete(r: &KeyRef) {
    if !r.id.is_empty() {
        erase(&entry(&r.id));
    }
    if r.legacy || r.id.is_empty() {
        erase(&legacy_entry(r.kind));
    }
    remember(&r.id, None);
    crate::diag::info("quill: key removed", &[("provider", crate::diag::Value::Word(r.kind.id()))]);
}

/// Read which connections have a key (blocking; fills [`known`]).
pub fn refresh_all(refs: Vec<KeyRef>) {
    for r in refs.iter().filter(|r| r.kind.needs_key()) {
        let _ = load(r);
    }
}

/// «Solo en esta sesión» or the keyring's name, for Ajustes.
pub fn place_text(p: KeyPlace) -> String {
    match p {
        KeyPlace::Keyring => folio_i18n::tr!("quillui-misc-key-keyring", store = crate::wording::key_store().to_string().as_str()),
        KeyPlace::Session => folio_i18n::tr!("quillui-misc-key-session"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(id: &str, kind: ProviderKind, legacy: bool) -> KeyRef {
        KeyRef { id: id.into(), kind, legacy }
    }

    #[test]
    fn entries_are_per_connection() {
        assert_eq!(entry("abc"), "quill/connection/abc");
        assert_ne!(entry("a"), entry("b"));
        assert_eq!(legacy_entry(ProviderKind::OpenAi), "quill/provider/openai");
    }

    #[test]
    fn without_a_keyring_the_key_lives_only_in_the_session() {
        // SAFETY: tests of this module are the only readers of this variable in this process.
        unsafe { std::env::set_var("FOLIO_TEST_NO_KEYRING", "1") };
        if probe_keyring() != KeyringState::Missing {
            return; // another test probed a real keyring first; nothing to check here
        }
        let a = r("test-conn-a", ProviderKind::Gemini, false);
        let b = r("test-conn-b", ProviderKind::Gemini, false);
        assert_eq!(save(&a, "  clave-de-prueba  ").unwrap(), KeyPlace::Session);
        assert_eq!(load(&a).as_deref().map(|s| s.as_str()), Some("clave-de-prueba"));
        assert_eq!(known("test-conn-a"), Some(KeyPlace::Session));
        // Two connections of the same provider keep their own keys.
        assert!(load(&b).is_none());
        save(&b, "otra").unwrap();
        assert_eq!(load(&a).as_deref().map(|s| s.as_str()), Some("clave-de-prueba"));
        delete(&a);
        assert!(load(&a).is_none());
        assert_eq!(load(&b).as_deref().map(|s| s.as_str()), Some("otra"));
        delete(&b);
        assert!(save(&a, "   ").is_err());
    }

    /// The single set-up's key (per provider) moves to the migrated connection's entry on first read; another
    /// connection of the same provider never takes it.
    #[test]
    fn a_migrated_key_moves_to_its_connection() {
        // SAFETY: as above.
        unsafe { std::env::set_var("FOLIO_TEST_NO_KEYRING", "1") };
        if probe_keyring() != KeyringState::Missing {
            return;
        }
        let kind = ProviderKind::DeepSeek;
        shared().session.put(&legacy_entry(kind), b"clave-antigua").unwrap();
        let other = r("test-conn-new", kind, false);
        assert!(load(&other).is_none(), "a new connection must not take the old key");
        let migrated = r("test-conn-mig", kind, true);
        assert_eq!(load(&migrated).as_deref().map(|s| s.as_str()), Some("clave-antigua"));
        assert!(shared().session.get(&legacy_entry(kind)).unwrap().is_none(), "the old entry is gone");
        assert!(shared().session.get(&entry("test-conn-mig")).unwrap().is_some());
        assert_eq!(load(&migrated).as_deref().map(|s| s.as_str()), Some("clave-antigua"));
        delete(&migrated);
        assert!(load(&migrated).is_none());
    }
}
