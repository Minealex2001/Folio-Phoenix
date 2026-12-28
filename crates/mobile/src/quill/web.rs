//! What Quill may do with the web (the desktop's Ajustes › Quill › Web): the same preferences and keys, and the same
//! searches (`folio_quill::web_turn`).

use folio_i18n::tr;
use folio_llm::ProviderKind;
use folio_quill::web_turn::{self, PROVIDER, key_entry};
use folio_web::engines::{Engine, Group, Needs};
use zeroize::Zeroizing;

use super::{Prefs, keep, web_key, web_mark};
use crate::{Folio, Problem, Result};

/// What it can search with.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillEngine {
    /// `None`: it only reads the links it is given.
    pub id: Option<String>,
    pub name: String,
    pub about: String,
    /// «Europa», «Privacidad»; `None` for the first two, that are not search engines.
    pub group: Option<String>,
    pub eu: bool,
    pub needs_key: bool,
    pub needs_url: bool,
    /// Its key is in the phone.
    pub ready: bool,
    /// Where a key is asked for, or what it needs is told.
    pub site: Option<String>,
    /// It can be chosen.
    pub usable: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillWeb {
    pub on: bool,
    /// It was said yes or no. Until then, the first question that needs it asks (`QuillCard::action`, `web`).
    pub asked: bool,
    pub engine: Option<String>,
    pub url: String,
    pub engines: Vec<QuillEngine>,
}

#[uniffi::export]
impl Folio {
    pub fn quill_web(&self) -> QuillWeb {
        let p = Prefs::read(&self.0);
        let native = p.provider.and_then(|k| Some((k, web_turn::native_name(k)?)));
        let about = match &native {
            None => tr!("quillset-webset-provider-no-search"),
            Some((ProviderKind::Gemini, _)) if web_turn::search_refused(&web_mark(&p, ProviderKind::Gemini)) => tr!("quillset-webset-gemini-refused"),
            Some((ProviderKind::Gemini, n)) => tr!("quillset-webset-gemini-billing", name = n.as_str()),
            Some((_, n)) => tr!("quillset-webset-no-extra-key", name = n.as_str()),
        };
        let plain = |id: Option<&str>, name, about, usable| QuillEngine { id: id.map(str::to_string), name, about, group: None, eu: false, needs_key: false, needs_url: false, ready: true, site: None, usable };
        let mut engines = vec![
            plain(None, tr!("quillset-webset-read-only"), tr!("quillset-webset-read-only-desc"), true),
            plain(Some(PROVIDER), tr!("quillset-webset-provider-search"), about, native.is_some()),
        ];
        for g in Group::ALL {
            engines.extend(Engine::in_group(g).map(|e| QuillEngine {
                id: Some(e.id().into()),
                name: e.name().into(),
                about: if e.country().is_empty() { e.blurb().into() } else { format!("{} · {}", e.country(), e.blurb()) },
                group: Some(g.label().into()),
                eu: e.eu(),
                needs_key: e.needs() == Needs::Key,
                needs_url: e.needs() == Needs::Url,
                ready: e.needs() != Needs::Key || web_key(&self.0, e).is_some(),
                site: (e.needs() != Needs::Nothing).then(|| e.signup_url().to_string()),
                usable: true,
            }));
        }
        QuillWeb { on: p.web.enabled, asked: p.web.asked, engine: p.web.engine, url: p.web.searxng_url, engines }
    }

    /// `key`: the one just typed, for the engine chosen; it goes to the phone's Keystore.
    pub fn set_quill_web(&self, on: bool, engine: Option<String>, url: String, key: Option<String>) -> Result<()> {
        let me = &self.0;
        let key = key.map(|k| Zeroizing::new(k.trim().to_string())).filter(|k| !k.is_empty());
        if let (Some(e), Some(k)) = (engine.as_deref().and_then(Engine::from_id), key) {
            me.place.secrets.put(&key_entry(e), k.as_bytes()).map_err(|_| Problem::Other { text: tr!("mobile-quill-key-not-kept") })?;
        }
        keep(me, |p| {
            p.web.enabled = on;
            p.web.asked = true;
            let engine = engine.filter(|e| e == PROVIDER || Engine::from_id(e).is_some());
            p.web.basic &= on && engine == p.web.engine;
            p.web.engine = engine;
            p.web.searxng_url = url.trim().to_string();
        })?;
        me.settings_sync();
        Ok(())
    }

    /// Search one thing with the engine chosen: how many results came. Slow.
    pub fn quill_web_try(&self) -> Result<u32> {
        let p = Prefs::read(&self.0);
        let Some(cfg) = web_turn::search_config(&p.web, |e| web_key(&self.0, e)) else {
            let text = if p.web.engine().is_some_and(|e| e.needs() == Needs::Url) { tr!("quillset-webset-need-url") } else { tr!("quillset-webset-need-key") };
            return Err(Problem::Other { text });
        };
        folio_web::search::search(&cfg, "Folio", 3, &|| false).map(|l| l.len() as u32).map_err(|e| Problem::Other { text: e.message() })
    }
}
