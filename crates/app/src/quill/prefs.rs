//! Quill's preferences: whether it is on, which provider and model it uses, which cloud providers the user
//! accepted to send passages to, and whether the index uses local embeddings. Kept in `quill.json` next to
//! the app settings (they are of this installation, not of a notebook). API keys never go here: they live in
//! the system keyring (`keys.rs`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use folio_llm::{ProviderKind, Region};
use gpui::{App, Global};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq)]
pub struct QuillPrefs {
    /// Off by default: with Quill off nothing of it starts with Folio.
    pub enabled: bool,
    /// The provider in use (`None`: not configured yet, the set-up flow shows).
    pub provider: Option<ProviderKind>,
    /// Address of the local server (Ollama / LM Studio); empty = the provider's default.
    pub base_url: String,
    /// The model chosen for each provider (`ProviderKind::id` → model name).
    pub models: BTreeMap<String, String>,
    /// The region chosen for providers that offer one (`ProviderKind::id` → `Region::id`). Missing: the provider's
    /// default (Mistral: EU; OpenAI: global). See `folio_llm::Region`.
    pub regions: BTreeMap<String, String>,
    /// «Avanzado › Dirección del servidor» of a provider with a key (`ProviderKind::id` → URL); missing or empty =
    /// the official address of the chosen region. Kept per provider so changing provider never carries an address
    /// to another one (the local servers' address stays in `base_url`).
    pub custom_urls: BTreeMap<String, String>,
    /// Cloud providers the user agreed to send passages to (ids). Revocable in Ajustes.
    pub consent: Vec<String>,
    /// Build vectors of the notebook with a local embedding model when the computer can (FTS always).
    pub local_embeddings: bool,
    /// The local MCP server (Ajustes › Quill › «Conectar otras apps (MCP)»): see `mcp_glue.rs`.
    pub mcp: super::mcp_glue::McpPrefs,
    /// Automatic memory: what Quill learns from (`learn.rs`).
    pub memory: super::learn::MemoryPrefs,
    /// Ajustes › Quill › Permisos: the rule per kind of change (`Action::id` → rule); missing = «Preguntar».
    pub rules: BTreeMap<String, folio_quill::tools::Rule>,
}

impl Default for QuillPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: None,
            base_url: String::new(),
            models: BTreeMap::new(),
            regions: BTreeMap::new(),
            custom_urls: BTreeMap::new(),
            consent: Vec::new(),
            local_embeddings: true,
            mcp: Default::default(),
            memory: Default::default(),
            rules: BTreeMap::new(),
        }
    }
}

impl QuillPrefs {
    const FILE: &'static str = "quill.json";

    pub fn load(dir: &Path) -> Self {
        let Ok(raw) = std::fs::read(dir.join(Self::FILE)) else { return Self::default() };
        let Ok(v) = serde_json::from_slice::<Value>(&raw) else { return Self::default() };
        Self::from_json(&v)
    }

    fn from_json(v: &Value) -> Self {
        let mut p = Self::from_json_raw(v);
        // Migration (2026-12-14): OpenAI's default became its EU endpoint, which only takes keys of projects with
        // European residency. Someone who already used OpenAI (a file from before regions) keeps the global
        // endpoint their key works with; switching to the EU is their choice in Ajustes.
        if v.get("regions").is_none() && (p.provider == Some(ProviderKind::OpenAi) || p.models.contains_key(ProviderKind::OpenAi.id())) {
            p.regions.insert(ProviderKind::OpenAi.id().to_string(), Region::Global.id().to_string());
        }
        p
    }

    fn from_json_raw(v: &Value) -> Self {
        let d = Self::default();
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let b = |k: &str, def: bool| v.get(k).and_then(Value::as_bool).unwrap_or(def);
        Self {
            enabled: b("enabled", d.enabled),
            // The fake provider is never a saved choice outside its debug test mode.
            provider: s("provider").and_then(|p| ProviderKind::from_id(&p)).filter(|k| *k != ProviderKind::Fake || super::service::fake_mode()),
            base_url: s("baseUrl").unwrap_or_default(),
            models: v
                .get("models")
                .and_then(Value::as_object)
                .map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
                .unwrap_or_default(),
            // Migration (2026-12-14): a cloud provider's address was never saved (only local servers'), and older
            // files have no `regions`; so a saved Mistral choice now resolves to Mistral's EU endpoint, its new
            // default. A saved custom address of a local server (Ollama / LM Studio) is kept as it was.
            regions: v
                .get("regions")
                .and_then(Value::as_object)
                .map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
                .unwrap_or_default(),
            custom_urls: v
                .get("customUrls")
                .and_then(Value::as_object)
                .map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
                .unwrap_or_default(),
            consent: v
                .get("consent")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default(),
            local_embeddings: b("localEmbeddings", d.local_embeddings),
            mcp: super::mcp_glue::McpPrefs::from_json(v.get("mcp")),
            memory: super::learn::MemoryPrefs::from_json(v.get("memory")),
            rules: v
                .get("permissions")
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| {
                            let a = folio_quill::tools::Action::from_id(k)?;
                            let r: folio_quill::tools::Rule = serde_json::from_value(v.clone()).ok()?;
                            // «Borrar para siempre» always asks, whatever a file says.
                            (a.can_always() && r != folio_quill::tools::Rule::Ask).then(|| (k.clone(), r))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "enabled": self.enabled,
            "provider": self.provider.map(|p| p.id()),
            "baseUrl": self.base_url,
            "models": self.models,
            "regions": self.regions,
            "customUrls": self.custom_urls,
            "consent": self.consent,
            "localEmbeddings": self.local_embeddings,
            "mcp": self.mcp.to_json(),
            "memory": self.memory.to_json(),
            "permissions": self.rules,
        })
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{}.tmp", Self::FILE));
        std::fs::write(&tmp, serde_json::to_vec_pretty(&self.to_json()).unwrap_or_default())?;
        std::fs::rename(tmp, dir.join(Self::FILE))
    }

    /// The model chosen for `kind` (empty: none yet).
    pub fn model_for(&self, kind: ProviderKind) -> String {
        self.models.get(kind.id()).cloned().unwrap_or_default()
    }

    /// The server address for `kind`: the user's local server, the endpoint of the chosen region, or the
    /// provider's default.
    pub fn base_url_for(&self, kind: ProviderKind) -> String {
        if matches!(kind, ProviderKind::Ollama | ProviderKind::LmStudio) && !self.base_url.trim().is_empty() {
            self.base_url.trim().trim_end_matches('/').to_string()
        } else if let Some(url) = self.custom_url(kind) {
            url
        } else {
            self.official_url(kind)
        }
    }

    /// The user's own address for a provider with a key, if any.
    pub fn custom_url(&self, kind: ProviderKind) -> Option<String> {
        self.custom_urls.get(kind.id()).map(|u| u.trim().trim_end_matches('/').to_string()).filter(|u| !u.is_empty())
    }

    /// The provider's official address for the chosen region (what «Restablecer» puts back).
    pub fn official_url(&self, kind: ProviderKind) -> String {
        if let Some(url) = self.region_for(kind).and_then(|r| kind.region_base_url(r)) {
            url.to_string()
        } else {
            kind.default_base_url().to_string()
        }
    }

    /// The region used for `kind`: the saved one if the provider offers it, else its default. `None`: the
    /// provider has a single endpoint.
    pub fn region_for(&self, kind: ProviderKind) -> Option<Region> {
        self.regions
            .get(kind.id())
            .and_then(|r| Region::from_id(r))
            .filter(|r| kind.regions().contains(r))
            .or_else(|| kind.default_region())
    }

    /// The rule for a kind of change in Quill's chat. «Borrar para siempre» always asks.
    pub fn rule(&self, action: folio_quill::tools::Action) -> folio_quill::tools::Rule {
        if !action.can_always() {
            return folio_quill::tools::Rule::Ask;
        }
        self.rules.get(action.id()).copied().unwrap_or_default()
    }

    pub fn set_rule(&mut self, action: folio_quill::tools::Action, rule: folio_quill::tools::Rule) {
        if !action.can_always() || rule == folio_quill::tools::Rule::Ask {
            self.rules.remove(action.id());
        } else {
            self.rules.insert(action.id().to_string(), rule);
        }
    }

    pub fn has_consent(&self, kind: ProviderKind) -> bool {
        self.consent.iter().any(|c| c == kind.id())
    }

    /// Quill can answer: switched on, with a provider and a model.
    pub fn configured(&self) -> bool {
        self.enabled
            && self.provider.is_some_and(|p| if p == ProviderKind::Fake { super::service::fake_mode() } else { !self.model_for(p).is_empty() })
    }
}

/// The preferences and where they are saved.
pub struct QuillPrefsGlobal {
    pub prefs: QuillPrefs,
    pub dir: Option<PathBuf>,
}

impl Global for QuillPrefsGlobal {}

pub fn init(dir: Option<PathBuf>, cx: &mut App) {
    let prefs = dir.as_deref().map(QuillPrefs::load).unwrap_or_default();
    // Quill's models go next to the transcription models (`<data dir>/models`, or `FOLIO_MODELS_DIR`); the
    // folder is otherwise only set when Meetings starts its engine (as Ajustes › Reuniones does).
    if let Some(d) = &dir
        && crate::meeting_models::dir().is_none()
    {
        crate::meeting_models::init(d);
    }
    cx.set_global(QuillPrefsGlobal { prefs, dir });
}

pub fn get(cx: &App) -> QuillPrefs {
    cx.try_global::<QuillPrefsGlobal>().map(|g| g.prefs.clone()).unwrap_or_default()
}

/// Change the preferences and write them (the file is small: written on the UI thread, like `meetings.json`).
pub fn update(cx: &mut App, f: impl FnOnce(&mut QuillPrefs)) -> QuillPrefs {
    if cx.try_global::<QuillPrefsGlobal>().is_none() {
        cx.set_global(QuillPrefsGlobal { prefs: QuillPrefs::default(), dir: None });
    }
    let g = cx.global_mut::<QuillPrefsGlobal>();
    f(&mut g.prefs);
    if let Some(dir) = &g.dir
        && let Err(e) = g.prefs.save(dir)
    {
        eprintln!("[folio] could not save Quill's preferences: {e}");
    }
    g.prefs.clone()
}

/// The host of a URL, lowercased, without port or credentials.
pub fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let authority = rest.split('/').next().unwrap_or("").rsplit('@').next().unwrap_or("");
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => authority.split(':').next().unwrap_or(""),
    };
    host.to_ascii_lowercase()
}

/// Whether `url` is one of the provider's official addresses (any region).
pub fn is_official(kind: ProviderKind, url: &str) -> bool {
    let h = host_of(url);
    h == host_of(kind.default_base_url()) || kind.regions().iter().filter_map(|r| kind.region_base_url(*r)).any(|u| host_of(u) == h)
}

/// Checks a server address typed in «Avanzado»: `https://` (or `http://` only on this computer), with a host.
/// Gives it back without the trailing slash, or a Spanish reason.
pub fn check_server_url(url: &str) -> Result<String, &'static str> {
    let u = url.trim().trim_end_matches('/');
    let lower = u.to_ascii_lowercase();
    let host = host_of(u);
    let loopback = host == "localhost" || host == "::1" || host.starts_with("127.");
    if !(lower.starts_with("https://") || (lower.starts_with("http://") && loopback)) {
        return Err("La dirección tiene que empezar por https:// (http:// solo vale para este equipo).");
    }
    if host.is_empty() || u.contains(char::is_whitespace) {
        return Err("Falta el servidor en la dirección.");
    }
    Ok(u.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_defaults() {
        let d = QuillPrefs::default();
        assert!(!d.enabled, "Quill starts off");
        assert!(d.local_embeddings);
        assert!(!d.configured());
        let mut p = d.clone();
        p.enabled = true;
        p.provider = Some(ProviderKind::Ollama);
        p.models.insert("ollama".into(), "qwen3:8b".into());
        p.consent.push("openai".into());
        p.base_url = "http://127.0.0.1:11500/v1/".into();
        let back = QuillPrefs::from_json(&p.to_json());
        assert_eq!(back, p);
        assert!(back.configured());
        assert!(back.has_consent(ProviderKind::OpenAi));
        assert!(!back.has_consent(ProviderKind::Gemini));
        assert_eq!(back.base_url_for(ProviderKind::Ollama), "http://127.0.0.1:11500/v1");
        assert_eq!(back.base_url_for(ProviderKind::OpenAi), "https://eu.api.openai.com/v1");
        assert_eq!(back.base_url_for(ProviderKind::Anthropic), "https://api.anthropic.com/v1");
        // No key field ever: keys are in the keyring.
        assert!(!p.to_json().to_string().to_lowercase().contains("key\""));
        let dir = tempfile::tempdir().unwrap();
        p.save(dir.path()).unwrap();
        assert_eq!(QuillPrefs::load(dir.path()), p);
        assert_eq!(QuillPrefs::load(&dir.path().join("nope")), QuillPrefs::default());
    }

    #[test]
    fn regions_and_the_mistral_migration() {
        // A file from before regions: Mistral saved with no address → the EU endpoint.
        let old = serde_json::json!({"enabled": true, "provider": "mistral", "baseUrl": "", "models": {"mistral": "mistral-medium-latest"}, "consent": ["mistral"]});
        let p = QuillPrefs::from_json(&old);
        assert_eq!(p.region_for(ProviderKind::Mistral), Some(Region::Eu));
        assert_eq!(p.base_url_for(ProviderKind::Mistral), "https://api.eu.mistral.ai/v1");
        // Every provider with an EU option defaults to it.
        assert_eq!(p.region_for(ProviderKind::OpenAi), Some(Region::Eu));
        assert_eq!(p.region_for(ProviderKind::Gemini), None);
        assert_eq!(p.region_for(ProviderKind::DeepSeek), None);
        assert_eq!(p.base_url_for(ProviderKind::DeepSeek), "https://api.deepseek.com");
        // A file from before regions that already used OpenAI keeps the global endpoint its key works with.
        let old = serde_json::json!({"provider": "openai", "models": {"openai": "gpt-6-luna"}});
        let p = QuillPrefs::from_json(&old);
        assert_eq!(p.base_url_for(ProviderKind::OpenAi), "https://api.openai.com/v1");
        assert_eq!(QuillPrefs::from_json(&p.to_json()), p);
        let old = serde_json::json!({"provider": "mistral", "models": {"openai": "gpt-6-luna"}});
        assert_eq!(QuillPrefs::from_json(&old).region_for(ProviderKind::OpenAi), Some(Region::Global));
        // A new file (with `regions`) never gets that.
        let new = serde_json::json!({"provider": "openai", "regions": {}});
        assert_eq!(QuillPrefs::from_json(&new).region_for(ProviderKind::OpenAi), Some(Region::Eu));
        // A local server's saved address is kept.
        let old = serde_json::json!({"provider": "ollama", "baseUrl": "http://192.168.1.5:11434/v1"});
        assert_eq!(QuillPrefs::from_json(&old).base_url_for(ProviderKind::Ollama), "http://192.168.1.5:11434/v1");
        // Choices round-trip; a region the provider does not offer falls back to its default.
        let mut p = QuillPrefs::default();
        p.regions.insert("mistral".into(), "global".into());
        p.regions.insert("openai".into(), "eu".into());
        p.regions.insert("anthropic".into(), "eu".into());
        let back = QuillPrefs::from_json(&p.to_json());
        assert_eq!(back, p);
        assert_eq!(back.base_url_for(ProviderKind::Mistral), "https://api.mistral.ai/v1");
        assert_eq!(back.base_url_for(ProviderKind::OpenAi), "https://eu.api.openai.com/v1");
        assert_eq!(back.region_for(ProviderKind::Anthropic), None);
        assert_eq!(back.base_url_for(ProviderKind::Anthropic), "https://api.anthropic.com/v1");
    }

    #[test]
    fn custom_addresses() {
        let mut p = QuillPrefs::default();
        assert_eq!(p.official_url(ProviderKind::OpenAi), "https://eu.api.openai.com/v1");
        p.custom_urls.insert("openai".into(), "https://proxy.empresa.com/v1/".into());
        assert_eq!(p.base_url_for(ProviderKind::OpenAi), "https://proxy.empresa.com/v1");
        // Never carried to another provider.
        assert_eq!(p.base_url_for(ProviderKind::Mistral), "https://api.eu.mistral.ai/v1");
        p.custom_urls.insert("openai".into(), "  ".into());
        assert_eq!(p.base_url_for(ProviderKind::OpenAi), "https://eu.api.openai.com/v1");
        assert_eq!(QuillPrefs::from_json(&p.to_json()), p);

        assert!(is_official(ProviderKind::Mistral, "https://api.mistral.ai/v1"));
        assert!(is_official(ProviderKind::Mistral, "https://api.eu.mistral.ai/v1"));
        assert!(is_official(ProviderKind::OpenAi, "https://eu.api.openai.com/v1"));
        assert!(!is_official(ProviderKind::OpenAi, "https://proxy.empresa.com/v1"));
        assert!(is_official(ProviderKind::Meta, "https://api.meta.ai/v1"));

        assert_eq!(check_server_url(" https://proxy.empresa.com/v1/ "), Ok("https://proxy.empresa.com/v1".to_string()));
        assert!(check_server_url("http://proxy.empresa.com/v1").is_err());
        assert!(check_server_url("http://127.0.0.1:8080/v1").is_ok());
        assert!(check_server_url("http://localhost:8080/v1").is_ok());
        assert!(check_server_url("http://[::1]:8080/v1").is_ok());
        assert!(check_server_url("proxy.empresa.com").is_err());
        assert!(check_server_url("https://").is_err());
        assert_eq!(host_of("https://user@Proxy.Empresa.com:8443/v1"), "proxy.empresa.com");
    }
}
