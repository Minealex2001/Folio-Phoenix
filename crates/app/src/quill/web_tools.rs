//! Quill and the web on the computer: the engine keys in the keychain (`quill/web/<engine>`) and checking Google's
//! search again. What a question does with the web is in `folio_quill::web_turn`.

use folio_i18n::tr;
use folio_llm::CancelToken;
use folio_quill::web as qweb;
pub use folio_quill::web_turn::*;
use folio_web::engines::Engine;
use folio_web::search::SearchConfig;

/// Save an engine's key (blocking).
pub fn save_key(e: Engine, key: &str) -> Result<super::keys::KeyPlace, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err(tr!("quillset-webtool-empty-key"));
    }
    let r = super::keys::put_named(&key_entry(e), key);
    crate::diag::info("quill: web: engine key saved", &[("engine", e.id().into()), ("ok", r.is_ok().into())]);
    r
}

/// Read an engine's key (blocking).
pub fn load_key(e: Engine) -> Option<zeroize::Zeroizing<String>> {
    super::keys::read_named(&key_entry(e)).map(|(k, _)| k)
}

/// [`folio_quill::web_turn::search_config`] with the key of this computer (blocking).
pub fn search_config(p: &WebPrefs) -> Option<SearchConfig> {
    folio_quill::web_turn::search_config(p, load_key)
}

/// «Comprobar de nuevo» in Ajustes › Quill › Web: one grounded search with the chat's connection.
/// `Ok` clears the mark; `Err` is the reason in the interface language (and keeps or sets the mark).
pub async fn recheck_search(setup: super::backend::ProviderSetup) -> Result<(), String> {
    let started = web_time::Instant::now();
    let provider = super::backend::counted_remote_provider(&setup).map_err(|e| e.message)?;
    let r = qweb::research_later(provider.as_ref(), "Folio", &CancelToken::new()).await;
    crate::diag::info("quill: web: gemini search rechecked", &[("ok", r.is_ok().into()), ("ms", crate::diag::since(started))]);
    match r {
        Ok(_) => {
            clear_refused(&setup.key.id);
            Ok(())
        }
        Err(e) if is_no_grounding(setup.kind, &e) => {
            mark_refused(&setup.key.id);
            Err(tr!("quillset-web-gemini-no-grounding"))
        }
        Err(e) => Err(e.message),
    }
}
