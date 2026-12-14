//! Quill's preferences: whether it is on, which provider and model it uses, which cloud providers the user
//! accepted to send passages to, and whether the index uses local embeddings. Kept in `quill.json` next to
//! the app settings (they are of this installation, not of a notebook). API keys never go here: they live in
//! the system keyring (`keys.rs`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use folio_llm::ProviderKind;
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
    /// Cloud providers the user agreed to send passages to (ids). Revocable in Ajustes.
    pub consent: Vec<String>,
    /// Build vectors of the notebook with a local embedding model when the computer can (FTS always).
    pub local_embeddings: bool,
}

impl Default for QuillPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: None,
            base_url: String::new(),
            models: BTreeMap::new(),
            consent: Vec::new(),
            local_embeddings: true,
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
            consent: v
                .get("consent")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default(),
            local_embeddings: b("localEmbeddings", d.local_embeddings),
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "enabled": self.enabled,
            "provider": self.provider.map(|p| p.id()),
            "baseUrl": self.base_url,
            "models": self.models,
            "consent": self.consent,
            "localEmbeddings": self.local_embeddings,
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

    /// The server address for `kind` (the user's, or the provider's default).
    pub fn base_url_for(&self, kind: ProviderKind) -> String {
        if matches!(kind, ProviderKind::Ollama | ProviderKind::LmStudio) && !self.base_url.trim().is_empty() {
            self.base_url.trim().trim_end_matches('/').to_string()
        } else {
            kind.default_base_url().to_string()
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
        assert_eq!(back.base_url_for(ProviderKind::OpenAi), "https://api.openai.com/v1");
        // No key field ever: keys are in the keyring.
        assert!(!p.to_json().to_string().to_lowercase().contains("key\""));
        let dir = tempfile::tempdir().unwrap();
        p.save(dir.path()).unwrap();
        assert_eq!(QuillPrefs::load(dir.path()), p);
        assert_eq!(QuillPrefs::load(&dir.path().join("nope")), QuillPrefs::default());
    }
}
