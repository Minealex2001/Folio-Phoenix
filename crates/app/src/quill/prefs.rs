//! Quill's preferences: whether it is on, the saved connections (provider + key + region or address + the
//! models offered) and the active «connection + model», which cloud providers the user accepted to send
//! passages to, and whether the index uses local embeddings. Kept in `quill.json` next to the app settings
//! (they are of this installation, not of a notebook). API keys never go here: they live in the system
//! keyring, one entry per connection (`keys.rs`).
//!
//! The fields `provider`, `base_url`, `models`, `regions` and `custom_urls` are a view of the active connection
//! (what the rest of Quill read before there were several): `sync_view` fills them from `connections` +
//! `active`, and a change made through them in `update` is taken back into the active connection
//! (`absorb_view`). Code that knows about connections changes `connections` / `active` directly.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use folio_i18n::tr;
use folio_llm::{ProviderKind, Region};
use folio_quill::cloud;
use gpui::{App, Global};
use serde_json::{Value, json};

/// The built-in connection of Folio's engine (never saved: its models are the ones on disk).
pub const ENGINE_ID: &str = "engine";
/// Quill Cloud, which goes with the account: built in, and there while the server offers it.
pub const CLOUD_ID: &str = "cloud";
/// The test provider's connection (debug builds with `FOLIO_QUILL_FAKE` only).
pub const FAKE_ID: &str = "fake";

/// A saved way to reach a model: a provider, its key (in the keyring, under the connection's id), the region or
/// server address, a name, and the models offered for it in the chip.
#[derive(Clone, Debug, PartialEq)]
pub struct Connection {
    pub id: String,
    pub kind: ProviderKind,
    /// The name the user gave it; empty: [`Connection::default_name`].
    pub name: String,
    /// For providers that offer several; `None`: the provider's default.
    pub region: Option<Region>,
    /// Ollama / LM Studio: the server's address; providers with a key: the user's own address («Avanzado»).
    /// Empty: the default / the official address of the region.
    pub url: String,
    /// The models offered for this connection (cloud: the ones the user enabled; local servers: the ones picked).
    pub models: Vec<String>,
    /// Made from the single set-up of before (2026-12-14): its key may still be under `quill/provider/<kind>`
    /// and moves to the connection's own entry the first time it is read.
    pub legacy_key: bool,
}

/// Where what Quill sends goes with a connection (the hint next to it in the chip and Ajustes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Where {
    /// On this computer: nothing leaves it.
    Local,
    /// An official endpoint in the European Union.
    Eu,
    /// The provider gives no EU guarantee.
    OutsideEu,
    /// An address the user set (its host): Folio does not know where it is processed.
    Own(String),
}

impl Where {
    pub fn label(&self) -> &'static str {
        match self {
            Where::Local => folio_i18n::tr_static!("quillset-where-local"),
            Where::Eu => folio_i18n::tr_static!("quillset-where-eu"),
            Where::OutsideEu => folio_i18n::tr_static!("quillset-where-outside-eu"),
            Where::Own(_) => folio_i18n::tr_static!("quillset-where-own"),
        }
    }
}

impl Connection {
    /// A new connection of `kind` with a fresh id.
    pub fn new(kind: ProviderKind) -> Self {
        Self { id: new_id(), kind, name: String::new(), region: None, url: String::new(), models: Vec::new(), legacy_key: false }
    }

    /// Folio's engine, built in.
    pub fn engine() -> Self {
        Self { id: ENGINE_ID.into(), kind: ProviderKind::Embedded, name: String::new(), region: None, url: String::new(), models: Vec::new(), legacy_key: false }
    }

    /// Quill Cloud, with the choices there are now. `eu`: [`QuillPrefs::cloud_eu`].
    pub fn cloud(eu: bool) -> Self {
        let models = cloud::now().map(|i| cloud::choices(&i, eu).into_iter().map(|m| m.id.clone()).collect()).unwrap_or_default();
        Self { id: CLOUD_ID.into(), region: eu.then_some(Region::Eu), models, ..Self::new(ProviderKind::Cloud) }
    }

    /// The name shown when the user gave none: «Motor de Folio», «Gemini», «Mistral (UE)»…
    pub fn default_name(kind: ProviderKind, region: Option<Region>, custom: bool) -> String {
        match kind {
            ProviderKind::Embedded => tr!("quillset-provider-folio-engine"),
            ProviderKind::Fake => tr!("quillset-provider-fake"),
            ProviderKind::Ollama | ProviderKind::LmStudio => kind.label().into(),
            k => {
                let base = super::service::short_label(k);
                match region.filter(|_| !custom && !k.regions().is_empty()) {
                    Some(Region::Eu) => tr!("quillset-provider-eu-suffix", base = base),
                    _ => base.to_string(),
                }
            }
        }
    }

    pub fn display_name(&self) -> String {
        let n = self.name.trim();
        if n.is_empty() { Self::default_name(self.kind, self.region_for(), self.custom_url().is_some()) } else { n.to_string() }
    }

    pub fn is_local_server(&self) -> bool {
        matches!(self.kind, ProviderKind::Ollama | ProviderKind::LmStudio)
    }

    /// The region used: the saved one if the provider offers it, else its default.
    pub fn region_for(&self) -> Option<Region> {
        self.region.filter(|r| self.kind.regions().contains(r)).or_else(|| self.kind.default_region())
    }

    /// The user's own address for a provider with a key, if any.
    /// GitHub Copilot: the GitHub Enterprise host (`https://empresa.ghe.com`), if any.
    pub fn custom_url(&self) -> Option<String> {
        if !self.kind.needs_key() && self.kind != ProviderKind::Copilot {
            return None;
        }
        Some(self.url.trim().trim_end_matches('/').to_string()).filter(|u| !u.is_empty())
    }

    /// The official address of the chosen region (what «Restablecer» puts back).
    pub fn official_url(&self) -> String {
        match self.region_for().and_then(|r| self.kind.region_base_url(r)) {
            Some(u) => u.to_string(),
            None => self.kind.default_base_url().to_string(),
        }
    }

    /// The address requests go to.
    pub fn base_url(&self) -> String {
        if self.is_local_server() && !self.url.trim().is_empty() {
            self.url.trim().trim_end_matches('/').to_string()
        } else if let Some(u) = self.custom_url() {
            u
        } else {
            self.official_url()
        }
    }

    pub fn where_(&self) -> Where {
        if !self.kind.is_cloud() {
            return Where::Local;
        }
        if self.kind == ProviderKind::Copilot {
            return Where::OutsideEu;
        }
        if self.kind == ProviderKind::Cloud {
            let far = |i: &cloud::InkInfo| i.models.iter().filter(|m| self.models.contains(&m.id)).any(|m| i.providers.iter().any(|p| p.place == cloud::Place::Other && m.by.contains(&p.seal)));
            return if self.region != Some(Region::Eu) && cloud::now().is_some_and(|i| far(&i)) { Where::OutsideEu } else { Where::Eu };
        }
        if let Some(u) = self.custom_url().filter(|u| !is_official(self.kind, u)) {
            return Where::Own(host_of(&u));
        }
        match Region::of_url(&self.base_url()) {
            Some(Region::Eu) => Where::Eu,
            _ => Where::OutsideEu,
        }
    }
}

/// A fresh connection id (random, hex).
pub fn new_id() -> String {
    let mut b = [0u8; 12];
    if getrandom::fill(&mut b).is_err() {
        // No system randomness (never seen): the time is unique enough for a local list.
        let n = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        b[..12].copy_from_slice(&n.to_le_bytes()[..12]);
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The connection and model new questions use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Active {
    pub connection: String,
    pub model: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuillPrefs {
    /// Off by default: with Quill off nothing of it starts with Folio.
    pub enabled: bool,
    /// The saved connections (Folio's engine is built in and not listed here: see [`QuillPrefs::all_connections`]).
    pub connections: Vec<Connection>,
    /// What new questions use (`None`: not configured yet, the set-up flow shows).
    pub active: Option<Active>,
    /// View of the active connection: its provider.
    pub provider: Option<ProviderKind>,
    /// View: the active local server's address (Ollama / LM Studio); empty = the provider's default.
    pub base_url: String,
    /// View: the active model (`ProviderKind::id` → model name).
    pub models: BTreeMap<String, String>,
    /// View: the active connection's region (`ProviderKind::id` → `Region::id`). Missing: the provider's default.
    pub regions: BTreeMap<String, String>,
    /// View: the active connection's own address («Avanzado») for a provider with a key.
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
    /// Quill in the corner (`corner.rs`): shown at all, and the pages where the user hid it.
    pub corner: CornerPrefs,
    /// The context level chosen per connection (`context.rs`): tokens (4096, 8192, 16384 or 32768) for Folio's
    /// engine and Ollama; the level's number (1-4) for cloud models. Missing: the default.
    pub context_levels: BTreeMap<String, u32>,
    /// «Avisarme al pasar de N tokens al mes» per connection (`usage.rs`): a warning, never a block. Missing: off.
    pub usage_limits: BTreeMap<String, u64>,
    /// «Qué usa cada cosa»: the model chosen per task (`Task::id` → choice). Missing: [`QuillPrefs::default_choice`].
    /// The chat's own choice is `active`, never stored here.
    pub tasks: BTreeMap<Task, TaskChoice>,
    /// Ajustes › Quill › «Herramientas externas (MCP)»: other apps' MCP servers Quill may use (`ext_mcp.rs`).
    pub external: super::ext_mcp::ExtPrefs,
    /// GitHub Copilot: «Dejar que Copilot use herramientas» (off by default): it gets the external servers and
    /// Folio's local server, and every use asks (`setup_copilot.rs`, `folio_llm::acp`).
    pub copilot_tools: bool,
    /// Ajustes › Quill › Web (`web_tools.rs`): off by default.
    pub web: super::web_tools::WebPrefs,
    /// Quill Cloud: only providers of the European Union. On by default.
    pub cloud_eu: bool,
}

/// «Quill en la esquina»: on by default; «Ocultar siempre» turns it off, «Ocultar en esta página» lists the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CornerPrefs {
    pub shown: bool,
    /// Over a page the button rests at the foot of the side rail instead of floating.
    pub in_rail: bool,
    /// Page ids (never titles).
    pub hidden_pages: Vec<String>,
}

impl Default for CornerPrefs {
    fn default() -> Self {
        Self { shown: true, in_rail: false, hidden_pages: Vec::new() }
    }
}

impl CornerPrefs {
    fn from_json(v: Option<&Value>) -> Self {
        let d = Self::default();
        let Some(v) = v else { return d };
        Self {
            shown: v.get("shown").and_then(Value::as_bool).unwrap_or(d.shown),
            in_rail: v.get("inRail").and_then(Value::as_bool).unwrap_or(d.in_rail),
            hidden_pages: v.get("hiddenPages").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
        }
    }
    fn to_json(&self) -> Value {
        json!({ "shown": self.shown, "inRail": self.in_rail, "hiddenPages": self.hidden_pages })
    }
    /// Shown on this page (`None`: no page open).
    pub fn shown_on(&self, page: Option<&str>) -> bool {
        self.shown && !page.is_some_and(|p| self.hidden_pages.iter().any(|h| h == p))
    }
}

impl Default for QuillPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            connections: Vec::new(),
            active: None,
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
            corner: CornerPrefs::default(),
            context_levels: BTreeMap::new(),
            usage_limits: BTreeMap::new(),
            tasks: BTreeMap::new(),
            external: Default::default(),
            copilot_tools: false,
            web: Default::default(),
            cloud_eu: true,
        }
    }
}

/// The view fields, compared to know whether a change went through them.
type View = (Option<ProviderKind>, String, BTreeMap<String, String>, BTreeMap<String, String>, BTreeMap<String, String>);

fn parse_connection(v: &Value) -> Option<Connection> {
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let id = s("id").filter(|i| !i.trim().is_empty() && i != ENGINE_ID && i != CLOUD_ID)?;
    let kind = ProviderKind::from_id(&s("provider")?)?;
    if matches!(kind, ProviderKind::Embedded | ProviderKind::Cloud) || (kind == ProviderKind::Fake && !super::service::fake_mode()) {
        return None;
    }
    let mut models: Vec<String> = v.get("models").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
    models.retain(|m| !m.trim().is_empty());
    models.dedup();
    Some(Connection {
        id,
        kind,
        name: s("name").unwrap_or_default(),
        region: s("region").and_then(|r| Region::from_id(&r)),
        url: s("url").unwrap_or_default(),
        models,
        legacy_key: v.get("migrated").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn connection_json(c: &Connection) -> Value {
    json!({
        "id": c.id,
        "provider": c.kind.id(),
        "name": c.name,
        "region": c.region.map(|r| r.id()),
        "url": c.url,
        "models": c.models,
        "migrated": c.legacy_key,
    })
}

impl QuillPrefs {
    const FILE: &'static str = "quill.json";

    pub fn load(dir: &Path) -> Self {
        let Ok(raw) = folio_store::fs::read(dir.join(Self::FILE)) else { return Self::default() };
        let Ok(v) = serde_json::from_slice::<Value>(&raw) else { return Self::default() };
        Self::from_json(&v)
    }

    pub(crate) fn from_json(v: &Value) -> Self {
        let mut p = Self::from_json_raw(v);
        // Migration (2026-12-14): OpenAI's default became its EU endpoint, which only takes keys of projects with
        // European residency. Someone who already used OpenAI (a file from before regions) keeps the global
        // endpoint their key works with; switching to the EU is their choice in Ajustes.
        if v.get("regions").is_none() && (p.provider == Some(ProviderKind::OpenAi) || p.models.contains_key(ProviderKind::OpenAi.id())) {
            p.regions.insert(ProviderKind::OpenAi.id().to_string(), Region::Global.id().to_string());
        }
        match v.get("connections").and_then(Value::as_array) {
            Some(list) => {
                p.connections = list.iter().filter_map(parse_connection).collect();
                let mut seen = std::collections::HashSet::new();
                p.connections.retain(|c| seen.insert(c.id.clone()));
                p.active = v.get("active").and_then(|a| {
                    Some(Active { connection: a.get("connection")?.as_str()?.to_string(), model: a.get("model").and_then(Value::as_str).unwrap_or("").to_string() })
                });
                if p.active.as_ref().is_some_and(|a| p.connection(&a.connection).is_none()) {
                    p.active = None;
                }
            }
            // Migration (2026-12-14): one provider set-up → connections.
            None => p.migrate_single(),
        }
        p.sync_view();
        p
    }

    /// Turns the single set-up of before (the view fields as read from an old file) into connections: the
    /// provider in use becomes the first connection (active, with its model, region and address) and every other
    /// provider the user had finished setting up (it has a saved model) becomes one more, so no key is lost. Keys
    /// stay where they are until first read (`legacy_key`).
    fn migrate_single(&mut self) {
        let mut kinds: Vec<ProviderKind> = self.provider.into_iter().collect();
        for k in self.models.keys().filter_map(|k| ProviderKind::from_id(k)) {
            if !kinds.contains(&k) {
                kinds.push(k);
            }
        }
        for kind in kinds {
            let model = self.model_for(kind);
            let is_active = self.provider == Some(kind);
            let id = match kind {
                ProviderKind::Embedded => ENGINE_ID.to_string(),
                ProviderKind::Fake if !super::service::fake_mode() => continue,
                ProviderKind::Fake => FAKE_ID.to_string(),
                _ => {
                    let mut c = Connection::new(kind);
                    if kind.needs_key() {
                        c.region = (!kind.regions().is_empty()).then(|| self.region_for(kind)).flatten();
                        c.url = self.custom_url(kind).unwrap_or_default();
                        c.legacy_key = true;
                    } else if is_active && matches!(kind, ProviderKind::Ollama | ProviderKind::LmStudio) {
                        c.url = self.base_url.trim().to_string();
                    }
                    if !model.is_empty() {
                        c.models.push(model.clone());
                    }
                    let id = c.id.clone();
                    if is_active {
                        self.connections.insert(0, c);
                    } else {
                        self.connections.push(c);
                    }
                    id
                }
            };
            if kind == ProviderKind::Fake && !self.connections.iter().any(|c| c.id == FAKE_ID) {
                self.connections.insert(0, Connection { id: FAKE_ID.into(), kind, name: String::new(), region: None, url: String::new(), models: vec![model.clone()].into_iter().filter(|m| !m.is_empty()).collect(), legacy_key: false });
            }
            if is_active {
                self.active = Some(Active { connection: id, model });
            }
        }
    }

    fn from_json_raw(v: &Value) -> Self {
        let d = Self::default();
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let b = |k: &str, def: bool| v.get(k).and_then(Value::as_bool).unwrap_or(def);
        Self {
            enabled: b("enabled", d.enabled),
            connections: Vec::new(),
            active: None,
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
            corner: CornerPrefs::from_json(v.get("corner")),
            context_levels: v
                .get("contextLevels")
                .and_then(Value::as_object)
                .map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), u32::try_from(v.as_u64()?).ok()?))).collect())
                .unwrap_or_default(),
            usage_limits: v
                .get("usageLimits")
                .and_then(Value::as_object)
                .map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_u64().filter(|n| *n > 0)?))).collect())
                .unwrap_or_default(),
            tasks: v
                .get("tasks")
                .and_then(Value::as_object)
                .map(|m| m.iter().filter_map(|(k, v)| Some((Task::from_id(k).filter(|t| *t != Task::Chat)?, TaskChoice::from_json(v)?))).collect())
                .unwrap_or_default(),
            external: super::ext_mcp::ExtPrefs::from_json(v.get("externalMcp")),
            copilot_tools: b("copilotTools", false),
            web: super::web_tools::WebPrefs::from_json(v.get("web")),
            cloud_eu: v.pointer("/cloud/eu").and_then(Value::as_bool).unwrap_or(d.cloud_eu),
        }
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "enabled": self.enabled,
            "connections": self.connections.iter().map(connection_json).collect::<Vec<_>>(),
            "active": self.active.as_ref().map(|a| json!({"connection": a.connection, "model": a.model})),
            // The view of the active connection, as files had it before connections (an older Folio reads it).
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
            "corner": self.corner.to_json(),
            "contextLevels": self.context_levels,
            "usageLimits": self.usage_limits,
            "tasks": self.tasks.iter().map(|(t, c)| (t.id().to_string(), c.to_json())).collect::<serde_json::Map<String, Value>>(),
            "externalMcp": self.external.to_json(),
            "copilotTools": self.copilot_tools,
            "web": self.web.to_json(),
            "cloud": { "eu": self.cloud_eu },
        })
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        folio_store::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{}.tmp", Self::FILE));
        // the notebook's own fields go to the notebook (notebook_prefs.rs)
        folio_store::fs::write(&tmp, serde_json::to_vec_pretty(&crate::notebook_prefs::for_file(self).to_json()).unwrap_or_default())?;
        folio_store::fs::rename(tmp, dir.join(Self::FILE))
    }

    // -- connections -----------------------------------------------------------------------------

    /// A connection by id (Folio's engine included).
    pub fn connection(&self, id: &str) -> Option<Connection> {
        if id == ENGINE_ID {
            return Some(Connection::engine());
        }
        if id == CLOUD_ID {
            return Some(Connection::cloud(self.cloud_eu));
        }
        self.connections.iter().find(|c| c.id == id).cloned()
    }

    /// Every connection in the order the chip and Ajustes show them: Quill Cloud where there is one (or it is what is in
    /// use), Folio's engine, then the saved ones.
    pub fn all_connections(&self) -> Vec<Connection> {
        let engine = cfg!(not(target_arch = "wasm32")).then(Connection::engine);
        let cloud = Some(Connection::cloud(self.cloud_eu)).filter(|c| !c.models.is_empty() || cloud::now().is_some() || self.active.as_ref().is_some_and(|a| a.connection == CLOUD_ID));
        cloud.into_iter().chain(engine).chain(self.connections.iter().cloned()).collect()
    }

    /// The active connection, if it still exists.
    pub fn active_connection(&self) -> Option<Connection> {
        self.active.as_ref().and_then(|a| self.connection(&a.connection))
    }

    pub fn is_active(&self, connection: &str, model: &str) -> bool {
        self.active.as_ref().is_some_and(|a| a.connection == connection && a.model == model)
    }

    /// Use `model` of `connection` for the next questions (false: no such connection).
    pub fn set_active(&mut self, connection: &str, model: &str) -> bool {
        if self.connection(connection).is_none() {
            return false;
        }
        self.active = Some(Active { connection: connection.to_string(), model: model.to_string() });
        self.sync_view();
        true
    }

    /// Add a connection, or replace the one with its id. Returns its id.
    pub fn upsert_connection(&mut self, c: Connection) -> String {
        let id = c.id.clone();
        if id == ENGINE_ID || id == CLOUD_ID {
            return id;
        }
        match self.connections.iter_mut().find(|x| x.id == id) {
            Some(x) => *x = c,
            None => self.connections.push(c),
        }
        self.fix_active();
        self.sync_view();
        id
    }

    /// Remove a connection (not the engine). If it was active, the next one with a model becomes active.
    pub fn remove_connection(&mut self, id: &str) -> Option<Connection> {
        let i = self.connections.iter().position(|c| c.id == id)?;
        let gone = self.connections.remove(i);
        self.context_levels.remove(id);
        self.usage_limits.remove(id);
        // what each task used of it goes back to its default
        self.tasks.retain(|_, c| !matches!(c, TaskChoice::Use(a) if a.connection == id));
        self.fix_active();
        self.sync_view();
        Some(gone)
    }

    /// After an edit: the active model must still be offered by its connection; otherwise its first model, or the
    /// first connection that has one, or nothing.
    fn fix_active(&mut self) {
        let Some(a) = self.active.clone() else { return };
        match self.connection(&a.connection) {
            Some(c) if c.id == ENGINE_ID || c.id == CLOUD_ID || c.is_local_server() || c.kind == ProviderKind::Fake || c.models.contains(&a.model) => {}
            Some(c) if !c.models.is_empty() => self.active = Some(Active { connection: c.id.clone(), model: c.models[0].clone() }),
            _ => {
                self.active = self.connections.iter().find(|c| !c.models.is_empty()).map(|c| Active { connection: c.id.clone(), model: c.models[0].clone() });
            }
        }
    }

    /// Fill the view fields from the active connection.
    pub fn sync_view(&mut self) {
        self.provider = None;
        self.base_url.clear();
        self.models.clear();
        self.regions.clear();
        self.custom_urls.clear();
        let Some(a) = self.active.clone() else { return };
        let Some(c) = self.connection(&a.connection) else { return };
        let k = c.kind.id().to_string();
        self.provider = Some(c.kind);
        if !a.model.is_empty() {
            self.models.insert(k.clone(), a.model.clone());
        }
        if let Some(r) = c.region.filter(|r| c.kind.regions().contains(r)) {
            self.regions.insert(k.clone(), r.id().to_string());
        }
        if c.is_local_server() {
            self.base_url = c.url.trim().to_string();
        } else if let Some(u) = c.custom_url() {
            self.custom_urls.insert(k, u);
        }
        // Other providers read through the view (an earlier answer's error, say) see their first connection.
        for c in self.view_others() {
            let k = c.kind.id().to_string();
            if let Some(r) = c.region.filter(|r| c.kind.regions().contains(r)) {
                self.regions.insert(k.clone(), r.id().to_string());
            }
            if let Some(u) = c.custom_url() {
                self.custom_urls.insert(k, u);
            }
        }
    }

    /// The first connection of each cloud provider other than the active one's: what the view shows for them.
    fn view_others(&self) -> Vec<Connection> {
        let active = self.provider;
        let mut seen = Vec::new();
        let mut out = Vec::new();
        for c in &self.connections {
            if Some(c.kind) == active || !c.kind.needs_key() || seen.contains(&c.kind) {
                continue;
            }
            seen.push(c.kind);
            out.push(c.clone());
        }
        out
    }

    fn view(&self) -> View {
        (self.provider, self.base_url.clone(), self.models.clone(), self.regions.clone(), self.custom_urls.clone())
    }

    /// A change made through the view fields (code from before connections: «Usar la región Global» in the chat)
    /// goes into the active connection; another provider picks its first connection of that kind, or a new one.
    pub fn absorb_view(&mut self) {
        let Some(kind) = self.provider else {
            self.active = None;
            return;
        };
        let model = self.model_for(kind);
        let id = match self.active_connection().filter(|c| c.kind == kind) {
            Some(c) => c.id,
            None if kind == ProviderKind::Embedded => ENGINE_ID.to_string(),
            None if kind == ProviderKind::Cloud => CLOUD_ID.to_string(),
            None => match self.connections.iter().find(|c| c.kind == kind) {
                Some(c) => c.id.clone(),
                None => {
                    let c = if kind == ProviderKind::Fake { Connection { id: FAKE_ID.into(), ..Connection::new(kind) } } else { Connection::new(kind) };
                    let id = c.id.clone();
                    self.connections.push(c);
                    id
                }
            },
        };
        let region = self.regions.get(kind.id()).and_then(|r| Region::from_id(r));
        let url = if matches!(kind, ProviderKind::Ollama | ProviderKind::LmStudio) { self.base_url.trim().to_string() } else { self.custom_url(kind).unwrap_or_default() };
        if let Some(c) = self.connections.iter_mut().find(|c| c.id == id) {
            c.region = region;
            c.url = url;
            if !model.is_empty() && !c.models.contains(&model) {
                c.models.push(model.clone());
            }
        }
        self.active = Some(Active { connection: id, model });
        // A region or address changed through the view for another provider goes to its first connection.
        for o in self.view_others() {
            let region = self.regions.get(o.kind.id()).and_then(|r| Region::from_id(r));
            let url = self.custom_url(o.kind).unwrap_or_default();
            if let Some(c) = self.connections.iter_mut().find(|c| c.id == o.id) {
                c.region = region;
                c.url = url;
            }
        }
    }

    /// In the debug test mode: the test provider's connection is there (active when nothing else is).
    pub fn ensure_fake(&mut self) {
        if !self.connections.iter().any(|c| c.id == FAKE_ID) {
            let model = super::service::debug_env("FOLIO_QUILL_FAKE_MODEL").unwrap_or_else(|| "fake".into());
            self.connections.insert(0, Connection { id: FAKE_ID.into(), kind: ProviderKind::Fake, name: String::new(), region: None, url: String::new(), models: vec![model], legacy_key: false });
        }
        if self.active_connection().is_none() {
            let m = self.connections.iter().find(|c| c.id == FAKE_ID).and_then(|c| c.models.first().cloned()).unwrap_or_default();
            self.active = Some(Active { connection: FAKE_ID.into(), model: m });
        }
        self.enabled = true;
        self.sync_view();
    }

    // -- the view (the active connection) --------------------------------------------------------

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
        if kind == ProviderKind::Cloud {
            return cloud::agreed(self.cloud_eu, &self.consent);
        }
        self.consent.iter().any(|c| c == kind.id())
    }

    /// Quill can answer: switched on, with a provider and a model.
    pub fn configured(&self) -> bool {
        self.enabled
            && self.provider.is_some_and(|p| if p == ProviderKind::Fake { super::service::fake_mode() } else { !self.model_for(p).is_empty() })
    }
}

// -- the model of each task («Qué usa cada cosa») ---------------------------------------------------

/// What Quill does with a model (owner, 2026-12-15: «que en cada uno puedas elegir un modelo si quieres»).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Task {
    Chat,
    Editor,
    MeetingSummary,
    MeetingNames,
    MeetingQuestions,
    Memory,
}

impl Task {
    pub const ALL: [Task; 6] = [Task::Chat, Task::Editor, Task::MeetingSummary, Task::MeetingNames, Task::MeetingQuestions, Task::Memory];

    pub fn id(self) -> &'static str {
        match self {
            Task::Chat => "chat",
            Task::Editor => "editor",
            Task::MeetingSummary => "meetingSummary",
            Task::MeetingNames => "meetingNames",
            Task::MeetingQuestions => "meetingQuestions",
            Task::Memory => "memory",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            Task::Chat => folio_i18n::tr_static!("quillset-task-chat"),
            Task::Editor => folio_i18n::tr_static!("quillset-task-editor"),
            Task::MeetingSummary => folio_i18n::tr_static!("quillset-task-meeting-summary"),
            Task::MeetingNames => folio_i18n::tr_static!("quillset-task-meeting-names"),
            Task::MeetingQuestions => folio_i18n::tr_static!("quillset-task-meeting-questions"),
            Task::Memory => folio_i18n::tr_static!("quillset-task-memory"),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Task::Chat => folio_i18n::tr_static!("quillset-task-chat-desc"),
            Task::Editor => folio_i18n::tr_static!("quillset-task-editor-desc"),
            Task::MeetingSummary => folio_i18n::tr_static!("quillset-task-meeting-summary-desc"),
            Task::MeetingNames => folio_i18n::tr_static!("quillset-task-meeting-names-desc"),
            Task::MeetingQuestions => folio_i18n::tr_static!("quillset-task-meeting-questions-desc"),
            Task::Memory => folio_i18n::tr_static!("quillset-task-memory-desc"),
        }
    }

    /// Only models that run on this computer.
    pub fn local_only(self) -> bool {
        self == Task::Memory
    }

    /// A meeting's transcript goes to the model.
    pub fn is_meeting(self) -> bool {
        matches!(self, Task::MeetingSummary | Task::MeetingNames | Task::MeetingQuestions)
    }
}

/// The model a task uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskChoice {
    /// The chat's model (Memory: only when it runs on this computer).
    SameAsChat,
    /// Not used: its buttons say «Desactivado en Ajustes › Quill»; Memory does not learn.
    Off,
    Use(Active),
}

impl TaskChoice {
    fn from_json(v: &Value) -> Option<Self> {
        match v {
            Value::String(s) if s == "same" => Some(Self::SameAsChat),
            Value::String(s) if s == "off" => Some(Self::Off),
            Value::Object(o) => Some(Self::Use(Active { connection: o.get("connection")?.as_str()?.to_string(), model: o.get("model")?.as_str()?.to_string() })),
            _ => None,
        }
    }
    fn to_json(&self) -> Value {
        match self {
            Self::SameAsChat => json!("same"),
            Self::Off => json!("off"),
            Self::Use(a) => json!({"connection": a.connection, "model": a.model}),
        }
    }
}

/// The provider a connection really talks to (the debug stand-in may be playing a cloud one).
pub fn effective_kind_of(c: &Connection) -> ProviderKind {
    match c.kind {
        ProviderKind::Fake => super::backend::fake_as().unwrap_or(ProviderKind::Fake),
        k => k,
    }
}

/// The connection runs on this computer (Folio's engine, Ollama, LM Studio, the stand-in): what Memory accepts.
pub fn is_local_connection(c: &Connection) -> bool {
    super::learn::is_local(effective_kind_of(c))
}

impl QuillPrefs {
    /// The choice of `t` as stored, or its default (`engine`: the engine's models on disk). Chat: always
    /// `SameAsChat` (its model is `active`).
    pub fn task_choice_with(&self, t: Task, engine: &[String]) -> TaskChoice {
        if t == Task::Chat {
            return TaskChoice::SameAsChat;
        }
        self.tasks.get(&t).cloned().unwrap_or_else(|| self.default_choice(t, engine))
    }

    /// Every task follows the chat, except Memory, which only learns on this computer: the chat's model when it
    /// is local, else the first local model there is, else nothing.
    pub fn default_choice(&self, t: Task, engine: &[String]) -> TaskChoice {
        if !t.local_only() {
            return TaskChoice::SameAsChat;
        }
        if self.chat_target().is_some_and(|(c, _)| is_local_connection(&c)) {
            return TaskChoice::SameAsChat;
        }
        match self.local_models(engine).into_iter().next() {
            Some((c, m)) => TaskChoice::Use(Active { connection: c.id, model: m }),
            None => TaskChoice::Off,
        }
    }

    /// The models on this computer, by connection (the engine's on disk, each local server's saved ones).
    pub fn local_models(&self, engine: &[String]) -> Vec<(Connection, String)> {
        let mut out = Vec::new();
        for c in self.all_connections().into_iter().filter(|c| is_local_connection(c)) {
            let models: Vec<String> = if c.id == ENGINE_ID {
                engine.to_vec()
            } else if c.kind == ProviderKind::Fake && c.models.is_empty() {
                vec![String::new()]
            } else {
                c.models.clone()
            };
            out.extend(models.into_iter().map(|m| (c.clone(), m)));
        }
        out
    }

    /// The chat's connection and model (`None`: Quill off or without a model).
    fn chat_target(&self) -> Option<(Connection, String)> {
        if !self.configured() {
            return None;
        }
        let a = self.active.as_ref()?;
        Some((self.connection(&a.connection)?, a.model.clone()))
    }

    /// The model `a` is still offered by its connection.
    fn offered(&self, a: &Active, engine: &[String]) -> Option<Connection> {
        let c = self.connection(&a.connection)?;
        let ok = if c.id == ENGINE_ID {
            engine.contains(&a.model)
        } else {
            // (what Quill Cloud offers is not known while there is no connection)
            c.is_local_server() || c.kind == ProviderKind::Fake || (c.id == CLOUD_ID && c.models.is_empty()) || c.models.contains(&a.model)
        };
        ok.then_some(c)
    }

    /// The connection and model `t` uses (`None`: switched off, or nothing configured). A choice whose connection
    /// was removed or whose model is no longer offered follows the chat (Memory: does not learn); Memory never
    /// takes a model that is not on this computer.
    pub fn task_target(&self, t: Task) -> Option<(Connection, String)> {
        self.task_target_with(t, &super::connections::engine_models())
    }

    pub fn task_target_with(&self, t: Task, engine: &[String]) -> Option<(Connection, String)> {
        if !self.enabled {
            return None;
        }
        let target = match self.task_choice_with(t, engine) {
            TaskChoice::SameAsChat => self.chat_target(),
            TaskChoice::Off => None,
            TaskChoice::Use(a) => match self.offered(&a, engine) {
                Some(c) => Some((c, a.model)),
                None if t.local_only() => None,
                None => self.chat_target(),
            },
        };
        target.filter(|(c, _)| !t.local_only() || is_local_connection(c))
    }

    /// The models of Folio's engine some task uses (`engine`: the ones on disk). Not only the chat's: with a cloud
    /// chat, Memory still loads one.
    pub fn engine_models_used(&self, engine: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (c, m) in Task::ALL.into_iter().filter_map(|t| self.task_target_with(t, engine)) {
            if c.id == ENGINE_ID && !out.contains(&m) {
                out.push(m);
            }
        }
        out
    }

    /// The task runs with the chat's connection and model.
    pub fn task_is_chat(&self, t: Task) -> bool {
        t == Task::Chat || self.task_target(t).is_some_and(|(c, m)| self.is_active(&c.id, &m))
    }

    /// Choose `choice` for `t` (Chat: use its model, as the chat's chip does). Memory refuses a cloud model.
    pub fn set_task(&mut self, t: Task, choice: TaskChoice) -> bool {
        if t == Task::Chat {
            return match choice {
                TaskChoice::Use(a) => self.set_active(&a.connection, &a.model),
                _ => false,
            };
        }
        if let TaskChoice::Use(a) = &choice {
            match self.connection(&a.connection) {
                Some(c) if !t.local_only() || is_local_connection(&c) => {}
                _ => return false,
            }
        }
        self.tasks.insert(t, choice);
        true
    }
}

/// The preferences and where they are saved.
pub struct QuillPrefsGlobal {
    pub prefs: QuillPrefs,
    pub dir: Option<PathBuf>,
}

impl Global for QuillPrefsGlobal {}

/// What a browser cannot do: serve other apps, or run a model of its own.
fn in_a_browser(p: &mut QuillPrefs) {
    if cfg!(target_arch = "wasm32") {
        p.mcp.enabled = false;
        p.local_embeddings = false;
    }
}

pub fn init(dir: Option<PathBuf>, cx: &mut App) {
    let mut prefs = dir.as_deref().map(QuillPrefs::load).unwrap_or_default();
    in_a_browser(&mut prefs);
    if super::service::fake_mode() {
        // The test provider is one more connection (debug builds with `FOLIO_QUILL_FAKE` only).
        prefs.ensure_fake();
    }
    // Quill's models go next to the transcription models (`<data dir>/models`, or `FOLIO_MODELS_DIR`); the
    // folder is otherwise only set when Meetings starts its engine (as Ajustes › Reuniones does).
    if let Some(d) = &dir
        && crate::meeting_models::dir().is_none()
    {
        crate::meeting_models::init(d);
    }
    if let Some(d) = &dir {
        super::usage::init(d);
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
    g.prefs.sync_view();
    let before = g.prefs.view();
    f(&mut g.prefs);
    in_a_browser(&mut g.prefs);
    if g.prefs.view() != before {
        g.prefs.absorb_view();
    }
    g.prefs.sync_view();
    if let Some(dir) = &g.dir
        && let Err(e) = g.prefs.save(dir)
    {
        crate::diag::error("quill: could not save Quill preferences", &[("error", crate::diag::err(&e))]);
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
        return Err(folio_i18n::tr_static!("quillset-url-scheme"));
    }
    if host.is_empty() || u.contains(char::is_whitespace) {
        return Err(folio_i18n::tr_static!("quillset-url-host"));
    }
    Ok(u.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cloud(kind: ProviderKind, models: &[&str]) -> Connection {
        Connection { models: models.iter().map(|m| m.to_string()).collect(), ..Connection::new(kind) }
    }

    #[test]
    fn round_trip_and_defaults() {
        let d = QuillPrefs::default();
        assert!(!d.enabled, "Quill starts off");
        assert!(d.local_embeddings);
        assert!(!d.configured());
        assert!(d.connections.is_empty() && d.active.is_none());
        let mut p = d.clone();
        p.enabled = true;
        let mut o = Connection::new(ProviderKind::Ollama);
        o.url = "http://127.0.0.1:11500/v1/".into();
        o.models.push("qwen3:8b".into());
        let oid = p.upsert_connection(o);
        p.upsert_connection(cloud(ProviderKind::Anthropic, &["claude-x"]));
        assert!(p.set_active(&oid, "qwen3:8b"));
        p.consent.push("openai".into());
        // Quill in the corner: on by default; the pages where it was hidden are kept (ids only)
        assert!(d.corner.shown && d.corner.shown_on(Some("p1")));
        p.corner.hidden_pages.push("p1".into());
        // it floats unless the user puts it in the rail, and that is remembered
        assert!(!d.corner.in_rail);
        p.corner.in_rail = true;
        assert_eq!(CornerPrefs::from_json(Some(&p.corner.to_json())), p.corner);
        assert!(!p.corner.shown_on(Some("p1")) && p.corner.shown_on(Some("p2")) && p.corner.shown_on(None));
        let back = QuillPrefs::from_json(&p.to_json());
        assert_eq!(back, p);
        assert!(back.configured());
        assert!(back.has_consent(ProviderKind::OpenAi));
        assert!(!back.has_consent(ProviderKind::Gemini));
        // The view follows the active connection.
        assert_eq!(back.provider, Some(ProviderKind::Ollama));
        assert_eq!(back.model_for(ProviderKind::Ollama), "qwen3:8b");
        assert_eq!(back.base_url_for(ProviderKind::Ollama), "http://127.0.0.1:11500/v1");
        assert_eq!(back.base_url_for(ProviderKind::OpenAi), "https://eu.api.openai.com/v1");
        assert_eq!(back.base_url_for(ProviderKind::Anthropic), "https://api.anthropic.com/v1");
        // No key field ever: keys are in the keyring.
        assert!(!p.to_json().to_string().to_lowercase().contains("key\":"), "{}", p.to_json());
        assert!(!p.to_json().to_string().to_lowercase().contains("apikey"));
        let dir = tempfile::tempdir().unwrap();
        p.save(dir.path()).unwrap();
        assert_eq!(QuillPrefs::load(dir.path()), p);
        assert_eq!(QuillPrefs::load(&dir.path().join("nope")), QuillPrefs::default());
    }

    /// The single set-up of before becomes the first connection (active, with its model, region and address);
    /// every other provider the user had finished setting up becomes one more, with its key still to move.
    #[test]
    fn the_single_setup_migrates_to_connections() {
        let old = serde_json::json!({
            "enabled": true, "provider": "gemini", "baseUrl": "",
            "models": {"gemini": "gemini-3.5-flash-lite", "mistral": "mistral-medium-latest", "embedded": "qwen3.5-0.8b"},
            "regions": {"mistral": "global"},
            "consent": ["gemini"]
        });
        let p = QuillPrefs::from_json(&old);
        assert_eq!(p.connections.len(), 2, "{:?}", p.connections);
        let g = &p.connections[0];
        assert_eq!((g.kind, g.models.clone(), g.legacy_key), (ProviderKind::Gemini, vec!["gemini-3.5-flash-lite".to_string()], true));
        assert_eq!(p.active, Some(Active { connection: g.id.clone(), model: "gemini-3.5-flash-lite".into() }));
        let m = &p.connections[1];
        assert_eq!((m.kind, m.region, m.legacy_key), (ProviderKind::Mistral, Some(Region::Global), true));
        assert_eq!(m.display_name(), "Mistral");
        assert_eq!(m.base_url(), "https://api.mistral.ai/v1");
        // The view is as it was.
        assert!(p.configured());
        assert_eq!(p.provider, Some(ProviderKind::Gemini));
        assert_eq!(p.model_for(ProviderKind::Gemini), "gemini-3.5-flash-lite");
        assert!(p.has_consent(ProviderKind::Gemini));
        // Written and read back: the same, and never migrated twice.
        let again = QuillPrefs::from_json(&p.to_json());
        assert_eq!(again, p);
        // The engine was the provider: the built-in connection is active, nothing is added.
        let old = serde_json::json!({"enabled": true, "provider": "embedded", "models": {"embedded": "qwen3.5-0.8b"}});
        let p = QuillPrefs::from_json(&old);
        assert!(p.connections.is_empty());
        assert_eq!(p.active, Some(Active { connection: ENGINE_ID.into(), model: "qwen3.5-0.8b".into() }));
        assert_eq!(p.provider, Some(ProviderKind::Embedded));
        // A file with no provider: nothing.
        let p = QuillPrefs::from_json(&serde_json::json!({"enabled": false}));
        assert!(p.connections.is_empty() && p.active.is_none() && p.provider.is_none());
    }

    #[test]
    fn regions_and_the_mistral_migration() {
        // A file from before regions: Mistral saved with no address → the EU endpoint.
        let old = serde_json::json!({"enabled": true, "provider": "mistral", "baseUrl": "", "models": {"mistral": "mistral-medium-latest"}, "consent": ["mistral"]});
        let p = QuillPrefs::from_json(&old);
        assert_eq!(p.region_for(ProviderKind::Mistral), Some(Region::Eu));
        assert_eq!(p.base_url_for(ProviderKind::Mistral), "https://api.eu.mistral.ai/v1");
        assert_eq!(p.active_connection().unwrap().display_name(), "Mistral (UE)");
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
        let p = QuillPrefs::from_json(&old);
        let openai = p.connections.iter().find(|c| c.kind == ProviderKind::OpenAi).unwrap();
        assert_eq!(openai.region_for(), Some(Region::Global));
        // A new file (with `regions`) never gets that.
        let new = serde_json::json!({"provider": "openai", "regions": {}});
        assert_eq!(QuillPrefs::from_json(&new).region_for(ProviderKind::OpenAi), Some(Region::Eu));
        // A local server's saved address is kept.
        let old = serde_json::json!({"provider": "ollama", "baseUrl": "http://192.168.1.5:11434/v1"});
        assert_eq!(QuillPrefs::from_json(&old).base_url_for(ProviderKind::Ollama), "http://192.168.1.5:11434/v1");
        // A connection's region round-trips; one the provider does not offer falls back to its default.
        let mut p = QuillPrefs::default();
        let mut m = cloud(ProviderKind::Mistral, &["m"]);
        m.region = Some(Region::Global);
        let mid = p.upsert_connection(m);
        let mut a = cloud(ProviderKind::Anthropic, &["c"]);
        a.region = Some(Region::Eu);
        let aid = p.upsert_connection(a);
        let back = QuillPrefs::from_json(&p.to_json());
        assert_eq!(back, p);
        assert_eq!(back.connection(&mid).unwrap().base_url(), "https://api.mistral.ai/v1");
        assert_eq!(back.connection(&aid).unwrap().region_for(), None);
        assert_eq!(back.connection(&aid).unwrap().base_url(), "https://api.anthropic.com/v1");
    }

    #[test]
    fn custom_addresses() {
        let mut c = cloud(ProviderKind::OpenAi, &["gpt"]);
        assert_eq!(c.official_url(), "https://eu.api.openai.com/v1");
        c.url = "https://proxy.empresa.com/v1/".into();
        assert_eq!(c.base_url(), "https://proxy.empresa.com/v1");
        assert_eq!(c.where_(), Where::Own("proxy.empresa.com".into()));
        let mut p = QuillPrefs::default();
        let id = p.upsert_connection(c.clone());
        p.set_active(&id, "gpt");
        assert_eq!(p.base_url_for(ProviderKind::OpenAi), "https://proxy.empresa.com/v1");
        // Never carried to another provider.
        assert_eq!(p.base_url_for(ProviderKind::Mistral), "https://api.eu.mistral.ai/v1");
        c.url = "  ".into();
        assert_eq!(c.base_url(), "https://eu.api.openai.com/v1");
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

    /// Adding, changing and removing connections, and the active choice that survives a restart.
    #[test]
    fn add_edit_delete_and_the_active_choice() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = QuillPrefs { enabled: true, ..Default::default() };
        let g = p.upsert_connection(cloud(ProviderKind::Gemini, &["gemini-a", "gemini-b"]));
        let mut eu = cloud(ProviderKind::Mistral, &["mistral-medium-latest"]);
        eu.region = Some(Region::Eu);
        eu.name = "Trabajo".into();
        let m = p.upsert_connection(eu);
        // Two connections of the same provider are two connections.
        let g2 = p.upsert_connection(cloud(ProviderKind::Gemini, &["gemini-a"]));
        assert_ne!(g, g2);
        assert_eq!(p.connections.len(), 3);
        assert!(p.set_active(&g, "gemini-b"));
        assert!(!p.set_active("no-existe", "x"));
        assert_eq!(p.connection(&m).unwrap().display_name(), "Trabajo");
        p.save(dir.path()).unwrap();
        let back = QuillPrefs::load(dir.path());
        assert!(back.is_active(&g, "gemini-b"), "the active choice persists");
        assert_eq!(back.model_for(ProviderKind::Gemini), "gemini-b");
        // Changing: the active model is no longer offered → its connection's first model.
        let mut p = back;
        let mut c = p.connection(&g).unwrap();
        c.models = vec!["gemini-a".into()];
        p.upsert_connection(c);
        assert!(p.is_active(&g, "gemini-a"));
        // Removing the active connection: the next one with a model becomes active.
        let gone = p.remove_connection(&g).unwrap();
        assert_eq!(gone.kind, ProviderKind::Gemini);
        assert!(p.is_active(&m, "mistral-medium-latest"));
        assert_eq!(p.provider, Some(ProviderKind::Mistral));
        // The engine is built in: listed first, never removed or saved.
        assert!(p.remove_connection(ENGINE_ID).is_none());
        assert_eq!(p.all_connections()[0].id, ENGINE_ID);
        assert!(!p.to_json().to_string().contains("\"embedded\""));
        p.remove_connection(&m);
        p.remove_connection(&g2);
        assert!(p.active.is_none() && p.provider.is_none() && !p.configured());
    }

    /// Code from before connections changes the view (the chat's «Usar la región Global»): it lands in the
    /// active connection, not in a new one.
    #[test]
    fn a_change_through_the_view_goes_to_the_active_connection() {
        let mut p = QuillPrefs { enabled: true, ..Default::default() };
        let id = p.upsert_connection(cloud(ProviderKind::OpenAi, &["gpt-x"]));
        p.set_active(&id, "gpt-x");
        let before = p.view();
        p.regions.insert("openai".into(), "global".into());
        assert_ne!(p.view(), before);
        p.absorb_view();
        p.sync_view();
        assert_eq!(p.connections.len(), 1);
        assert_eq!(p.connection(&id).unwrap().region_for(), Some(Region::Global));
        assert_eq!(p.base_url_for(ProviderKind::OpenAi), "https://api.openai.com/v1");
        assert!(p.is_active(&id, "gpt-x"));
    }

    #[test]
    fn the_view_also_shows_the_other_providers() {
        let mut p = QuillPrefs { enabled: true, ..Default::default() };
        let mut openai = cloud(ProviderKind::OpenAi, &["gpt-x"]);
        openai.region = Some(Region::Global);
        let oa = p.upsert_connection(openai);
        let ms = p.upsert_connection(cloud(ProviderKind::Mistral, &["mistral-small-latest"]));
        p.set_active(&ms, "mistral-small-latest");
        // An answer that came from OpenAI before the switch still sees OpenAI's region.
        assert_eq!(p.base_url_for(ProviderKind::OpenAi), "https://api.openai.com/v1");
        // And «Usar la región Global» there changes OpenAI's connection, not the active one.
        p.connections.iter_mut().find(|c| c.id == oa).unwrap().region = Some(Region::Eu);
        p.sync_view();
        p.regions.insert("openai".into(), "global".into());
        p.absorb_view();
        p.sync_view();
        assert_eq!(p.connection(&oa).unwrap().region_for(), Some(Region::Global));
        assert!(p.is_active(&ms, "mistral-small-latest"));
        assert_eq!(p.connections.len(), 2);
    }

    // -- the model of each task -------------------------------------------------------------------

    fn local(id: &str, kind: ProviderKind, models: &[&str]) -> Connection {
        Connection { id: id.into(), models: models.iter().map(|m| m.to_string()).collect(), ..Connection::new(kind) }
    }

    /// Mistral (cloud) for the chat, an Ollama server with one model.
    fn pair() -> QuillPrefs {
        let mut p = QuillPrefs { enabled: true, ..Default::default() };
        p.connections.push(Connection { id: "m".into(), ..cloud(ProviderKind::Mistral, &["mistral-small-latest", "mistral-medium-latest"]) });
        p.connections.push(local("o", ProviderKind::Ollama, &["qwen3:8b"]));
        assert!(p.set_active("m", "mistral-small-latest"));
        p
    }

    fn ids(t: Option<(Connection, String)>) -> Option<(String, String)> {
        t.map(|(c, m)| (c.id, m))
    }

    #[test]
    fn tasks_follow_the_chat_by_default_but_memory_stays_local() {
        let p = pair();
        for t in [Task::Editor, Task::MeetingSummary, Task::MeetingNames, Task::MeetingQuestions] {
            assert_eq!(p.task_choice_with(t, &[]), TaskChoice::SameAsChat);
            assert_eq!(ids(p.task_target_with(t, &[])), Some(("m".into(), "mistral-small-latest".into())), "{t:?}");
        }
        assert_eq!(ids(p.task_target_with(Task::Chat, &[])), Some(("m".into(), "mistral-small-latest".into())));
        // the chat is in the cloud: memory takes the first model of this computer (the engine's first)
        assert_eq!(ids(p.task_target_with(Task::Memory, &[])), Some(("o".into(), "qwen3:8b".into())));
        assert_eq!(ids(p.task_target_with(Task::Memory, &["qwen3.5-2b".into()])), Some((ENGINE_ID.into(), "qwen3.5-2b".into())));
        // with no local model at all, memory does not learn
        let mut q = pair();
        q.remove_connection("o");
        assert_eq!(q.task_choice_with(Task::Memory, &[]), TaskChoice::Off);
        assert!(q.task_target_with(Task::Memory, &[]).is_none());
        // a local chat model: memory follows it
        let mut r = pair();
        assert!(r.set_active("o", "qwen3:8b"));
        assert_eq!(r.task_choice_with(Task::Memory, &[]), TaskChoice::SameAsChat);
        assert_eq!(ids(r.task_target_with(Task::Memory, &[])), Some(("o".into(), "qwen3:8b".into())));
        // Quill off: nothing runs
        r.enabled = false;
        assert!(Task::ALL.iter().all(|t| r.task_target_with(*t, &[]).is_none()));
    }

    #[test]
    fn the_engine_is_in_use_with_a_cloud_chat_while_memory_learns_with_it() {
        let disk = ["gemma".to_string()];
        let mut p = pair();
        assert_eq!(p.engine_models_used(&disk), vec!["gemma".to_string()], "memory's, with the chat in the cloud");
        assert!(p.engine_models_used(&[]).is_empty(), "its model was deleted");
        assert!(p.set_task(Task::Memory, TaskChoice::Off));
        assert!(p.engine_models_used(&disk).is_empty(), "«No aprender»: nothing loads it");
        assert!(p.set_task(Task::Editor, TaskChoice::Use(Active { connection: ENGINE_ID.into(), model: "gemma".into() })));
        assert_eq!(p.engine_models_used(&disk), vec!["gemma".to_string()]);
        p.enabled = false;
        assert!(p.engine_models_used(&disk).is_empty());
    }

    #[test]
    fn a_choice_that_is_gone_falls_back_and_memory_never_goes_to_the_cloud() {
        let mut p = pair();
        assert!(p.set_task(Task::MeetingSummary, TaskChoice::Use(Active { connection: "o".into(), model: "qwen3:8b".into() })));
        assert!(p.set_task(Task::Editor, TaskChoice::Use(Active { connection: "m".into(), model: "mistral-medium-latest".into() })));
        assert!(p.set_task(Task::MeetingQuestions, TaskChoice::Off));
        assert_eq!(ids(p.task_target_with(Task::MeetingSummary, &[])), Some(("o".into(), "qwen3:8b".into())));
        assert_eq!(ids(p.task_target_with(Task::Editor, &[])), Some(("m".into(), "mistral-medium-latest".into())));
        assert!(p.task_target_with(Task::MeetingQuestions, &[]).is_none());
        assert!(!p.task_is_chat(Task::Editor) && p.task_is_chat(Task::MeetingNames));
        // a model no longer offered: back to the chat's
        p.connections[0].models.retain(|m| m != "mistral-medium-latest");
        assert_eq!(ids(p.task_target_with(Task::Editor, &[])), Some(("m".into(), "mistral-small-latest".into())));
        // an engine model no longer on disk: the same
        p.tasks.insert(Task::MeetingNames, TaskChoice::Use(Active { connection: ENGINE_ID.into(), model: "qwen3.5-2b".into() }));
        assert_eq!(ids(p.task_target_with(Task::MeetingNames, &["qwen3.5-2b".into()])), Some((ENGINE_ID.into(), "qwen3.5-2b".into())));
        assert_eq!(ids(p.task_target_with(Task::MeetingNames, &[])), Some(("m".into(), "mistral-small-latest".into())));
        // memory refuses a cloud model, and a stored one (an edited file) does not learn
        assert!(!p.set_task(Task::Memory, TaskChoice::Use(Active { connection: "m".into(), model: "mistral-small-latest".into() })));
        p.tasks.insert(Task::Memory, TaskChoice::Use(Active { connection: "m".into(), model: "mistral-small-latest".into() }));
        assert!(p.task_target_with(Task::Memory, &[]).is_none());
        // «Igual que el chat» for memory with the chat in the cloud: no learning either
        p.tasks.insert(Task::Memory, TaskChoice::SameAsChat);
        assert!(p.task_target_with(Task::Memory, &[]).is_none());
        // removing a connection cleans what pointed at it; memory's then does not learn (no local model left)
        p.tasks.insert(Task::Memory, TaskChoice::Use(Active { connection: "o".into(), model: "qwen3:8b".into() }));
        p.remove_connection("o");
        assert!(!p.tasks.contains_key(&Task::MeetingSummary) && !p.tasks.contains_key(&Task::Memory));
        assert_eq!(ids(p.task_target_with(Task::MeetingSummary, &[])), Some(("m".into(), "mistral-small-latest".into())));
        assert!(p.task_target_with(Task::Memory, &[]).is_none());
        // the chat's own row changes the active model
        assert!(p.set_task(Task::Chat, TaskChoice::Use(Active { connection: "m".into(), model: "mistral-small-latest".into() })));
        assert!(!p.set_task(Task::Chat, TaskChoice::Off));
    }

    #[test]
    fn tasks_are_saved_and_read_back() {
        let mut p = pair();
        p.set_task(Task::MeetingSummary, TaskChoice::Use(Active { connection: "o".into(), model: "qwen3:8b".into() }));
        p.set_task(Task::Editor, TaskChoice::Off);
        p.set_task(Task::MeetingNames, TaskChoice::SameAsChat);
        let v = p.to_json();
        assert_eq!(v["tasks"]["editor"], "off");
        assert_eq!(v["tasks"]["meetingSummary"]["connection"], "o");
        let back = QuillPrefs::from_json(&v);
        assert_eq!(back.tasks, p.tasks);
        assert_eq!(back, p);
        // unknown ids, the chat (its model is `active`) and broken values are ignored
        let mut w = v.clone();
        w["tasks"]["dictado"] = json!("off");
        w["tasks"]["chat"] = json!("off");
        w["tasks"]["memory"] = json!(42);
        let back = QuillPrefs::from_json(&w);
        assert_eq!(back.tasks, p.tasks);
        // a file from before: every task at its default
        let mut old = v.clone();
        old.as_object_mut().unwrap().remove("tasks");
        assert!(QuillPrefs::from_json(&old).tasks.is_empty());
    }
}
