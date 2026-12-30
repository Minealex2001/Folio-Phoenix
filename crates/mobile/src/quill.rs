//! Quill on the phone: the same chats, tools, permissions and undoing as on a computer (`folio-quill`), with the
//! provider of the user's key or with Gemini Nano, the model some phones keep ([`Nano`]). A chat is stored as the
//! desktop's `quill/backend.rs` does, so it is the same one on both.
//!
//! What it finds, it finds by words: the phone makes no vectors. It learns by itself only with a model
//! chosen for it in the cloud (`learn.rs`).

mod apps;
mod chat;
mod conns;
mod nano;
mod flows;
mod learn;
mod memory;
mod pictures;
mod reach;
mod run;
mod tasks;
mod web;
mod writer;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result as Res, bail};
use folio_i18n::{tr, tr_static};
use folio_llm::{ErrorKind, LlmError, ProviderConfig, ProviderKind, Region};
use folio_quill::providers::{self, chat_models, picker, region_suffix, short_label};
use folio_quill::{cloud, levels, usage};
use folio_quill::web_turn::{WebPrefs, key_entry};
use folio_web::engines::{Engine, Needs};
use folio_quill::tasks::Task;
use folio_quill::tools::{Action, Rule};
use folio_sync::settings::{Doc, Here, Mine, SECRET};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::{Folio, Inner, Notebook, Problem, Result, lock};

pub use apps::{AppDoor, QuillApp, QuillAppAs, QuillAppSign, QuillPasted, QuillTool};
pub use conns::{QuillConn, QuillLevel, QuillLevels};
pub use chat::{PlanLook, QuillHint, QuillPage, QuillPlan, QuillAnswer, QuillCard, QuillChange, QuillChat, QuillChatRow, QuillCite, QuillFar, QuillShut, ShutWhy, QuillEars, QuillLine, QuillMark, QuillStep, QuillTrouble, QuillTurn, StepLook};
pub use pictures::{DrawLook, QuillDraw, QuillPainter};
pub use flows::{QuillFlow, quill_flow_filled};
pub use learn::{QuillLearns, quill_learn_limits, quill_learnt_from};
pub(crate) use learn::Learning;
pub use memory::{MemoryGroup, QuillFact, QuillMemoryKind, QuillMemoryLook};
pub use reach::{QuillReach, city_near};
pub use web::{QuillEngine, QuillWeb};
pub use writer::{QuillWriter, WriterInk, WriterLook, WriterState, WriterWhat, writer_languages};
pub use tasks::{QuillOption, QuillTask, QuillUsage, TaskPick, thousands};

pub(crate) fn begin(data: &std::path::Path, secrets: &Arc<dyn folio_secrets::SecretStore>) {
    tasks::begin(data);
    apps::begin(secrets.clone());
}
pub use nano::{Nano, NanoAsk, NanoEnd, NanoInk, NanoTurn};

/// The least Gemini Nano is said to take, input and answer together.
const NANO_CONTEXT: usize = 4_000;

/// Where Quill can think.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillProvider {
    pub id: String,
    pub name: String,
    /// Where it processes what it is sent.
    pub note: String,
    pub recommended: bool,
    /// It is in the phone: no key, and nothing leaves.
    pub local: bool,
    /// The regions to choose from, the one in use first.
    pub regions: Vec<QuillRegion>,
    /// Its key is in the phone.
    pub ready: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillRegion {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillModel {
    pub id: String,
    /// «Rápido y barato»; empty when it is not a recommended one.
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillModels {
    pub models: Vec<QuillModel>,
    pub selected: String,
}

/// What Quill answers with.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillNow {
    pub provider: String,
    /// «Mistral», «Gemini Nano».
    pub name: String,
    /// The same with where it is: «Mistral AI (UE)».
    pub place: String,
    pub model: String,
    pub local: bool,
    /// A photograph may go with a question.
    pub sees: bool,
    /// Quill Cloud: who may answer, one per line, to be said before the first question.
    pub who: Vec<QuillWho>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillWho {
    pub name: String,
    /// «Unión Europea · no guarda nada».
    pub about: String,
}

/// Quill Cloud, with the account. Nothing is said of buying: in the phone nothing is sold.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillCloud {
    pub choices: Vec<QuillChoice>,
    pub selected: String,
    /// «Quedan 1.412 gotas de tinta».
    pub left: Option<String>,
    /// «El 1 de enero de 2027 tendrás 500 más.»
    pub more: Option<String>,
    pub eu: bool,
    /// Somebody is out of the European Union: it can be chosen.
    pub eu_matters: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillChoice {
    pub id: String,
    pub name: String,
    pub about: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum QuillMay {
    Ask,
    Always,
    Never,
}

impl QuillMay {
    fn of(r: Rule) -> Self {
        match r {
            Rule::Ask => Self::Ask,
            Rule::Always => Self::Always,
            Rule::Never => Self::Never,
        }
    }
}

/// A kind of change, and whether it is asked first.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillRule {
    pub id: String,
    pub name: String,
    pub may: QuillMay,
    /// `false`: it asks every time, whatever is chosen.
    pub can_always: bool,
}

/// What is chosen on this phone. The keys are not here.
#[derive(Clone, Debug, Default)]
struct Prefs {
    provider: Option<ProviderKind>,
    models: HashMap<String, String>,
    regions: HashMap<String, String>,
    rules: HashMap<Action, Rule>,
    /// The connection of each provider, as the desktop writes it (`crates/app/src/quill/prefs.rs`), by its id.
    conns: BTreeMap<String, Value>,
    /// Which one is used, of those of a provider.
    picks: HashMap<String, String>,
    /// Quill Cloud: not only the European Union.
    cloud_far: bool,
    /// The user's own instructions, written on a computer.
    own: String,
    web: WebPrefs,
    /// By what each person is written to.
    reach: Vec<folio_quill::reach::Reach>,
    /// The model of each thing, as the desktop writes it: "same", "off" or a connection and its model.
    tasks: BTreeMap<String, Value>,
    /// Tokens a month, by connection: to be told once.
    limits: BTreeMap<String, u64>,
    /// How much of its model's context each connection uses, 1 to 4 (`folio_quill::levels`).
    levels: BTreeMap<String, u32>,
    /// Those of the person, whichever notebook uses them ([`apps`]).
    apps: folio_quill::ext_mcp::ExtPrefs,
    /// What is being done was switched off ([`Prefs::of`]).
    off: bool,
}

/// Quill Cloud's connection, in every device (the desktop's `CLOUD_ID`).
const CLOUD_ID: &str = "cloud";

fn known(id: &str) -> Option<ProviderKind> {
    ProviderKind::from_id(id).filter(|k| k.needs_key() || matches!(k, ProviderKind::Nano | ProviderKind::Cloud) || (*k == ProviderKind::Fake && cfg!(debug_assertions)))
}

fn key_name(kind: ProviderKind) -> String {
    format!("quill/provider/{}", kind.id())
}

impl Prefs {
    fn read(me: &Inner) -> Prefs {
        let v: Value = std::fs::read(me.data.join("quill.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let words = |k: &str| v.get(k).and_then(Value::as_object).map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()).unwrap_or_default();
        let rules: HashMap<String, String> = words("rules");
        Prefs {
            provider: v.get("provider").and_then(Value::as_str).and_then(known),
            models: words("models"),
            regions: words("regions"),
            rules: rules
                .into_iter()
                .filter_map(|(a, r)| Some((Action::from_id(&a)?, match r.as_str() { "always" => Rule::Always, "never" => Rule::Never, _ => return None })))
                .collect(),
            conns: v.get("connections").and_then(Value::as_object).map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default(),
            picks: words("picks"),
            cloud_far: v.get("cloudFar").and_then(Value::as_bool).unwrap_or(false),
            own: v.get("own").and_then(Value::as_str).unwrap_or_default().to_string(),
            web: WebPrefs::from_json(v.get("web")),
            reach: folio_quill::reach::from_json(v.get("reach")),
            tasks: v.get("tasks").and_then(Value::as_object).map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default(),
            limits: v.get("limits").and_then(Value::as_object).map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_u64()?))).collect()).unwrap_or_default(),
            levels: v.get("contextLevels").and_then(Value::as_object).map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_u64()? as u32))).collect()).unwrap_or_default(),
            apps: folio_quill::ext_mcp::ExtPrefs::from_json(v.get("externalMcp")),
            off: false,
        }
    }

    /// The id of the connection of `kind`.
    fn conn(&self, kind: ProviderKind) -> Option<&String> {
        let of = |v: &Value| v["provider"] == kind.id();
        self.picks.get(kind.id()).filter(|id| self.conns.get(*id).is_some_and(of)).or_else(|| self.conns.iter().find(|(_, v)| of(v)).map(|(id, _)| id))
    }

    fn write(&self, me: &Inner) -> Res<()> {
        let rules: HashMap<&str, &str> = self.rules.iter().filter_map(|(a, r)| Some((a.id(), match r { Rule::Always => "always", Rule::Never => "never", Rule::Ask => return None }))).collect();
        let v = json!({ "provider": self.provider.map(ProviderKind::id), "models": self.models, "regions": self.regions, "rules": rules, "connections": self.conns, "picks": self.picks, "cloudFar": self.cloud_far, "own": self.own, "web": self.web.to_json(), "reach": folio_quill::reach::to_json(&self.reach), "tasks": self.tasks, "limits": self.limits, "contextLevels": self.levels, "externalMcp": self.apps.to_json() });
        let to = me.data.join("quill.json");
        let new = me.data.join("quill.json.new");
        std::fs::write(&new, serde_json::to_vec(&v)?)?;
        std::fs::rename(new, to)?;
        Ok(())
    }

    fn region(&self, kind: ProviderKind) -> Option<Region> {
        let of_conn = self.conn(kind).and_then(|id| self.conns.get(id)?["region"].as_str());
        of_conn.or(self.regions.get(kind.id()).map(String::as_str)).and_then(Region::from_id).filter(|r| kind.regions().contains(r)).or(kind.default_region())
    }

    fn model(&self, kind: ProviderKind) -> String {
        self.conn(kind).and_then(|id| self.models.get(id)).or_else(|| self.models.get(kind.id())).cloned().unwrap_or_default()
    }

    /// Of the connection of `kind` in use, if there is one: each has its own.
    fn set_model(&mut self, kind: ProviderKind, model: String) {
        let id = self.conn(kind).cloned();
        if let Some(id) = &id {
            self.models.insert(id.clone(), model.clone());
        }
        if id.is_none() || self.models.get(kind.id()).is_none() {
            self.models.insert(kind.id().into(), model);
        }
    }

    /// What `id` names: one of the connections, or a provider. The first is the one of its provider from now on.
    fn pick(&mut self, id: &str) -> Option<ProviderKind> {
        if let Some(kind) = self.conns.get(id).and_then(|c| known(c["provider"].as_str()?)) {
            self.picks.insert(kind.id().into(), id.into());
            return Some(kind);
        }
        if id == CLOUD_ID { Some(ProviderKind::Cloud) } else { known(id) }
    }

    /// How its model is asked.
    fn config(&self, me: &Inner, kind: ProviderKind, seconds: u64) -> ProviderConfig {
        ProviderConfig { kind, base_url: base_url(self, kind, self.region(kind)), model: self.model(kind), api_key: key_in(me, self, kind), timeout: Duration::from_secs(seconds) }
    }

    fn level(&self, kind: ProviderKind) -> Option<u32> {
        self.levels.get(self.conn(kind).map_or(if kind == ProviderKind::Cloud { CLOUD_ID } else { kind.id() }, String::as_str)).copied()
    }

    fn rule(&self, a: Action) -> Rule {
        self.rules.get(&a).copied().filter(|_| a.can_always()).unwrap_or_default()
    }
}

/// One change of the settings, whoever makes it.
fn keep(me: &Inner, f: impl FnOnce(&mut Prefs)) -> Res<()> {
    let _one = lock(&me.quill_prefs);
    let mut p = Prefs::read(me);
    f(&mut p);
    p.write(me)
}

fn base_url(p: &Prefs, kind: ProviderKind, region: Option<Region>) -> String {
    if let Some(u) = p.conn(kind).and_then(|id| p.conns.get(id)?["url"].as_str()).filter(|u| !u.is_empty()) {
        return u.to_string();
    }
    region.and_then(|r| kind.region_base_url(r)).unwrap_or(kind.default_base_url()).to_string()
}

fn conn_key(id: &str) -> String {
    format!("quill/connection/{id}")
}

fn key_of(me: &Inner, kind: ProviderKind) -> Option<Zeroizing<String>> {
    key_in(me, &Prefs::read(me), kind)
}

fn key_in(me: &Inner, p: &Prefs, kind: ProviderKind) -> Option<Zeroizing<String>> {
    let id = p.conn(kind).cloned();
    let of = |name: &str| me.place.secrets.get(name).ok().flatten();
    // (before they had an id of their own)
    let b = id.and_then(|id| of(&conn_key(&id))).or_else(|| of(&key_name(kind)))?;
    Some(Zeroizing::new(std::str::from_utf8(&b).ok()?.to_string()))
}

fn web_key(me: &Inner, e: Engine) -> Option<Zeroizing<String>> {
    let b = me.place.secrets.get(&key_entry(e)).ok().flatten()?;
    Some(Zeroizing::new(std::str::from_utf8(&b).ok()?.to_string()))
}

/// What the refusals of Google's search are remembered by.
fn web_mark(p: &Prefs, kind: ProviderKind) -> String {
    p.conn(kind).cloned().unwrap_or_else(|| kind.id().into())
}

fn place_of(kind: ProviderKind, region: Option<Region>) -> String {
    format!("{}{}", kind.label(), region_suffix(region))
}

/// What a failure is called, and what can be done about it.
fn said(e: &LlmError, kind: ProviderKind, region: Option<Region>) -> (String, String) {
    let name = short_label(kind);
    if kind == ProviderKind::Cloud && !matches!(e.kind, ErrorKind::ContextTooLong | ErrorKind::Cancelled) {
        let body = if e.kind == ErrorKind::Ink { cloud::now().and_then(|i| cloud::more_line(&i.ink?, day)).unwrap_or_else(|| tr!("quillcore-cloud-not-sent")) } else { String::new() };
        return (e.message.trim().to_string(), body);
    }
    match e.kind {
        // (nothing is chosen, or it was switched off: `setup`)
        ErrorKind::ModelNotFound if e.message == tr!("quillset-meet-task-off") || e.message == tr!("quillset-service-no-provider") => (e.message.clone(), String::new()),
        ErrorKind::Auth if kind == ProviderKind::OpenAi && region == Some(Region::Eu) => (tr!("quillui-chat-err-rejected-key", name = name), tr!("mobile-quill-eu-refused")),
        ErrorKind::Auth => (tr!("quillui-chat-err-rejected-key", name = name), tr!("mobile-quill-key-refused")),
        ErrorKind::Network => (tr!("quillui-chat-err-offline"), tr!("mobile-quill-offline", name = name)),
        ErrorKind::ModelNotFound => (tr!("quillui-chat-err-model-missing"), tr!("quillui-chat-err-model-missing-body", name = name)),
        ErrorKind::RateLimit if kind == ProviderKind::Nano => (tr!("quillui-chat-err-wait", name = name), tr!("mobile-quill-nano-wait")),
        ErrorKind::RateLimit => (tr!("quillui-chat-err-wait", name = name), tr!("quillui-chat-err-wait-body")),
        ErrorKind::ContextTooLong => (tr!("quillui-chat-err-too-big"), e.message.trim().to_string()),
        ErrorKind::Engine => (tr!("mobile-quill-nano-failed"), tr!("mobile-quill-nano-failed-body")),
        ErrorKind::Cancelled => (tr!("quillui-chat-err-cancelled"), String::new()),
        ErrorKind::Server | ErrorKind::BadRequest | ErrorKind::ToolsUnsupported | ErrorKind::Ink => (tr!("quillui-chat-err-returned", name = name), tr!("quillui-chat-err-returned-body")),
    }
}

/// The provider a question goes to, ready to be asked.
struct Setup {
    kind: ProviderKind,
    region: Option<Region>,
    model: String,
    context: usize,
    provider: Box<dyn folio_llm::ChatProvider>,
    /// With what it was made, of those with a key.
    asked: Option<ProviderConfig>,
}

/// A day as it is said here.
fn day(ms: i64) -> String {
    folio_i18n::date((ms + crate::calendar::offset_at(ms)).div_euclid(86_400_000))
}

/// `given`: what the notebook has said yes to ([`given`]).
fn setup(me: &Inner, task: Task, given: &[String]) -> std::result::Result<Setup, LlmError> {
    let p = Prefs::read(me).of(task);
    let Some(kind) = p.provider else { return Err(LlmError::new(ErrorKind::ModelNotFound, p.nobody())) };
    let region = p.region(kind);
    if kind == ProviderKind::Nano {
        let Some(n) = lock(&me.nano).clone() else { return Err(LlmError::new(ErrorKind::Engine, kind.label())) };
        // The letters are counted here and the pieces of words there: some room is left for the difference.
        let context = (n.limit() as usize).max(NANO_CONTEXT) * 9 / 10;
        let model = n.name();
        let provider = usage::Counting::wrap(Box::new(nano::Asked { nano: n, model: model.clone() }), &tasks::count_id(&p, kind), "");
        return Ok(Setup { kind, region, model, context, provider, asked: None });
    }
    if kind == ProviderKind::Cloud {
        let model = cloud_model(&p);
        let context = levels::tokens(cloud::context_of(&model).unwrap_or(levels::UNKNOWN_MAX))[levels::index(p.level(kind))] as usize;
        let provider = Box::new(cloud::Cloud::new(&model, !p.cloud_far, given));
        return Ok(Setup { kind, region: None, model, context, provider, asked: None });
    }
    let key = key_in(me, &p, kind);
    if key.is_none() && kind.needs_key() {
        return Err(LlmError::new(ErrorKind::Auth, kind.label()));
    }
    let asked = p.config(me, kind, 60);
    let context = levels::in_use(&asked, p.level(kind));
    let provider = usage::Counting::wrap(folio_llm::provider_for(asked.clone()), &tasks::count_id(&p, kind), &asked.base_url);
    Ok(Setup { kind, region, model: asked.model.clone(), context, provider, asked: Some(asked) })
}

/// Who answers with this chosen.
fn now_of(p: &Prefs) -> Option<QuillNow> {
    let k = p.provider?;
    if k == ProviderKind::Cloud {
        let i = cloud::now().unwrap_or_default();
        let who: Vec<QuillWho> = cloud::companies(&i, !p.cloud_far).into_iter().map(|w| QuillWho { name: w.name.clone(), about: cloud::about(w) }).collect();
        let model = cloud_model(p);
        return Some(QuillNow { provider: k.id().into(), name: k.label().into(), place: k.label().into(), model: cloud::name_of(&model), local: false, sees: cloud::sees(&model), who });
    }
    let model = if k == ProviderKind::Nano { String::new() } else { p.model(k) };
    Some(QuillNow { provider: k.id().into(), name: short_label(k).into(), place: place_of(k, p.region(k)), model, local: !k.is_cloud(), sees: k.sees_images(), who: Vec::new() })
}

#[uniffi::export]
impl Folio {
    /// How to ask Gemini Nano, on the phones that have it.
    pub fn set_nano(&self, nano: Arc<dyn Nano>) {
        *lock(&self.0.nano) = Some(nano);
    }

    /// The providers with a key, the recommended one first.
    pub fn quill_providers(&self) -> Vec<QuillProvider> {
        let p = Prefs::read(&self.0);
        providers::cloud_kinds()
            .into_iter()
            .map(|k| {
                let now = p.region(k);
                let mut regions: Vec<Region> = k.regions().to_vec();
                regions.sort_by_key(|r| Some(*r) != now);
                QuillProvider {
                    id: k.id().into(),
                    name: k.label().into(),
                    note: providers::provider_note(k, now).unwrap_or_default().into(),
                    recommended: k.recommended(),
                    local: false,
                    regions: regions.into_iter().map(|r| QuillRegion { id: r.id().into(), name: r.label().into() }).collect(),
                    ready: key_of(&self.0, k).is_some(),
                }
            })
            .collect()
    }

    /// What it answers with. `None`: nothing was chosen yet.
    pub fn quill_now(&self) -> Option<QuillNow> {
        now_of(&Prefs::read(&self.0))
    }

    /// Quill Cloud, where the account's server has it.
    pub fn quill_cloud(&self) -> Option<QuillCloud> {
        let p = Prefs::read(&self.0);
        let i = cloud::now()?;
        Some(QuillCloud {
            choices: cloud::choices(&i, !p.cloud_far).into_iter().map(|m| QuillChoice { id: m.id.clone(), name: cloud::model_name(m).into(), about: cloud::model_about(m).into() }).collect(),
            selected: cloud_model(&p),
            left: cloud::left_line(&i),
            more: i.ink.as_ref().filter(|k| cloud::is_low(k)).and_then(|k| cloud::more_line(k, day)),
            eu: !p.cloud_far,
            eu_matters: i.providers.iter().any(|w| w.place == cloud::Place::Other),
        })
    }

    /// Ask the server what there is and how much is left. Whether something changed.
    pub fn quill_cloud_look(&self) -> bool {
        self.0.rt.block_on(cloud::refresh()).unwrap_or_else(|e| {
            folio_log::info("phone: quill: cloud: not known what there is", &[("error", folio_log::err(&e))]);
            false
        })
    }

    pub fn set_quill_cloud_eu(&self, on: bool) -> Result<()> {
        keep(&self.0, |p| p.cloud_far = !on)?;
        self.0.settings_sync();
        Ok(())
    }

    /// The models of an account. `key`: the one just typed, or `None` for the one kept.
    pub fn quill_models(&self, provider: String, region: Option<String>, key: Option<String>) -> Result<QuillModels> {
        let me = &self.0;
        let mut p = Prefs::read(me);
        let Some(kind) = p.pick(&provider) else { return Err(Problem::again()) };
        if key.is_some() && !p.conns.contains_key(&provider) {
            // (one that is not there yet: nothing of the others is its)
            p.conns.retain(|_, c| c["provider"] != kind.id());
        }
        let region = region.and_then(|r| Region::from_id(&r)).or(p.region(kind));
        let key = key.map(|k| Zeroizing::new(k.trim().to_string())).filter(|k| !k.is_empty()).or_else(|| key_in(me, &p, kind));
        let asked = folio_llm::provider_for(ProviderConfig { kind, base_url: base_url(&p, kind, region), model: String::new(), api_key: key, timeout: Duration::from_secs(12) });
        let list = asked.list_models().map_err(|e| {
            folio_log::warn("phone: quill: no list of models", &[("provider", kind.id().into()), ("kind", providers::error_word(e.kind).into()), ("detail", e.detail.as_deref().map(folio_log::text).into())]);
            let (title, body) = said(&e, kind, region);
            Problem::Other { text: format!("{title}. {body}") }
        })?;
        let p = picker(kind, Some(&chat_models(kind, list)), &p.model(kind));
        let one = |id: &String, note: &str| QuillModel { id: id.clone(), note: note.into() };
        Ok(QuillModels { models: p.recommended.iter().map(|(m, n)| one(m, n)).chain(p.others.iter().map(|m| one(m, ""))).collect(), selected: p.selected })
    }

    /// Answer with this one from now on. The key goes to the phone's Keystore and nowhere else.
    pub fn quill_use(&self, provider: String, region: Option<String>, model: String, key: Option<String>) -> Result<()> {
        let me = &self.0;
        let mut kind = None;
        keep(me, |p| kind = p.pick(&provider))?;
        let Some(kind) = kind else { return Err(Problem::again()) };
        if let Some(k) = key.map(|k| Zeroizing::new(k.trim().to_string())).filter(|k| !k.is_empty()) {
            let id = give_id(me, kind)?;
            me.place.secrets.put(&conn_key(&id), k.as_bytes()).map_err(|_| Problem::Other { text: tr!("mobile-quill-key-not-kept") })?;
            let _ = me.place.secrets.delete(&key_name(kind));
        }
        keep(me, |p| {
            p.provider = Some(kind);
            let region = region.filter(|r| Region::from_id(r).is_some());
            if let Some(c) = p.conn(kind).cloned().and_then(|id| p.conns.get_mut(&id)) {
                if let Some(r) = &region {
                    c["region"] = json!(r);
                }
                if let Some(all) = c["models"].as_array_mut()
                    && !model.is_empty()
                    && !all.iter().any(|m| *m == model)
                {
                    all.push(json!(model));
                }
            }
            if !model.is_empty() {
                p.set_model(kind, model);
            }
            if let Some(r) = region {
                p.regions.insert(kind.id().into(), r);
            }
        })?;
        me.settings_sync();
        folio_log::info("phone: quill: provider chosen", &[("provider", kind.id().into())]);
        Ok(())
    }

    /// Forget its key, and stop using it.
    pub fn quill_drop(&self, provider: String) -> Result<()> {
        let me = &self.0;
        let was = Prefs::read(me);
        let one = was.conns.contains_key(&provider);
        let Some(kind) = was.clone().pick(&provider) else { return Ok(()) };
        let _ = me.place.secrets.delete(&key_name(kind));
        let ids: Vec<String> = was.conns.iter().filter(|(id, v)| if one { **id == provider } else { v["provider"] == kind.id() }).map(|(id, _)| id.clone()).collect();
        let in_use = !one || was.conn(kind) == Some(&provider);
        for id in &ids {
            let _ = me.place.secrets.delete(&conn_key(id));
        }
        keep(me, |p| {
            p.conns.retain(|id, _| !ids.contains(id));
            p.tasks.retain(|_, t| !t["connection"].as_str().is_some_and(|c| ids.iter().any(|id| id == c)));
            p.limits.retain(|id, _| !ids.contains(id));
            p.levels.retain(|id, _| !ids.contains(id));
            p.models.retain(|id, _| !ids.contains(id));
            if in_use {
                p.picks.remove(kind.id());
            }
            if in_use && p.provider == Some(kind) {
                p.provider = None;
            }
        })?;
        me.settings_sync();
        Ok(())
    }

    /// What Quill may do without asking.
    pub fn quill_rules(&self) -> Vec<QuillRule> {
        let p = Prefs::read(&self.0);
        Action::ALL.into_iter().filter(|a| *a != Action::Appearance).map(|a| QuillRule { id: a.id().into(), name: a.label().into(), may: QuillMay::of(p.rule(a)), can_always: a.can_always() }).collect()
    }

    /// The user's own instructions for the chat.
    pub fn quill_own(&self) -> String {
        Prefs::read(&self.0).own
    }

    pub fn set_quill_own(&self, text: String) -> Result<()> {
        let text: String = text.trim().chars().take(folio_quill::prompt::OWN_MAX).collect();
        keep(&self.0, |p| p.own = text)?;
        self.0.settings_sync();
        Ok(())
    }

    pub fn set_quill_rule(&self, id: String, may: QuillMay) -> Result<()> {
        let Some(a) = Action::from_id(&id).filter(|a| a.can_always()) else { return Ok(()) };
        keep_rule(&self.0, a, match may { QuillMay::Ask => Rule::Ask, QuillMay::Always => Rule::Always, QuillMay::Never => Rule::Never })?;
        self.0.settings_sync();
        Ok(())
    }
}

/// The choice of Quill Cloud in use: the first there is, before one is chosen.
fn cloud_model(p: &Prefs) -> String {
    let m = p.model(ProviderKind::Cloud);
    if !m.is_empty() {
        return m;
    }
    cloud::now().and_then(|i| cloud::choices(&i, !p.cloud_far).first().map(|m| m.id.clone())).unwrap_or_default()
}

/// The connection of `kind`, made if there is none.
fn give_id(me: &Inner, kind: ProviderKind) -> Res<String> {
    let mut id = String::new();
    keep(me, |p| {
        id = match p.conn(kind) {
            Some(id) => id.clone(),
            None => {
                let id = folio_cloud_proto::Uuid::new_v4().to_string();
                let models: Vec<&String> = p.models.get(kind.id()).into_iter().collect();
                let c = json!({ "id": id, "provider": kind.id(), "name": "", "region": p.region(kind).map(Region::id), "url": "", "models": models });
                p.conns.insert(id.clone(), c);
                id
            }
        };
    })?;
    Ok(id)
}

// ------------------------------------------------------------------ what the other devices have (settings.rs)

/// Every provider with a key has a connection, whose name the key has.
pub(crate) fn one_each(me: &Inner) -> Res<()> {
    for kind in providers::cloud_kinds() {
        if let Some(k) = me.place.secrets.get(&key_name(kind)).ok().flatten() {
            let id = give_id(me, kind)?;
            if me.place.secrets.put(&conn_key(&id), &k).is_ok() {
                let _ = me.place.secrets.delete(&key_name(kind));
            }
        }
    }
    Ok(())
}

pub(crate) fn shared(me: &Inner, out: &mut Here) {
    let p = Prefs::read(me);
    for (id, v) in &p.conns {
        out.insert(format!("quill/connections/{id}"), Mine::Is(v.to_string()));
        if let Some(k) = me.place.secrets.get(&conn_key(id)).ok().flatten()
            && let Ok(k) = std::str::from_utf8(&k)
        {
            out.insert(format!("{SECRET}{}", conn_key(id)), Mine::Is(k.to_string()));
        }
    }
    let active = match p.provider {
        None => Mine::Plain,
        Some(ProviderKind::Cloud) => Mine::Is(json!({ "connection": CLOUD_ID, "model": cloud_model(&p) }).to_string()),
        Some(k) => match p.conn(k) {
            Some(id) if k != ProviderKind::Nano => Mine::Is(json!({ "connection": id, "model": p.model(k) }).to_string()),
            _ => Mine::Held,
        },
    };
    out.insert("quill/active".into(), active);
    // (what was chosen for this phone's own model stays here)
    let here = |id: &str| id == CLOUD_ID || p.conns.contains_key(id);
    for (t, v) in &p.tasks {
        out.insert(format!("quill/tasks/{t}"), if v["connection"].as_str().is_none_or(here) { Mine::Is(v.to_string()) } else { Mine::Held });
    }
    for (id, l) in p.limits.iter().filter(|(id, _)| p.conns.contains_key(*id)) {
        out.insert(format!("quill/usageLimits/{id}"), Mine::Is(l.to_string()));
    }
    for (id, l) in p.levels.iter().filter(|(id, _)| p.conns.contains_key(*id)) {
        out.insert(format!("quill/contextLevels/{id}"), Mine::Is(l.to_string()));
    }
    // (their tools are asked for again wherever they arrive)
    for s in p.apps.to_json()["servers"].as_array().into_iter().flatten().filter(|s| s["transport"]["type"] == "remote") {
        if let Some(id) = s["id"].as_str() {
            out.insert(format!("quill/externalMcp/{id}"), Mine::Is(json!({ "id": id, "name": s["name"], "transport": s["transport"] }).to_string()));
        }
    }
    out.insert("quill/cloud/eu".into(), if p.cloud_far { Mine::Is("false".into()) } else { Mine::Plain });
    out.insert("quill/instructions".into(), if p.own.is_empty() { Mine::Plain } else { Mine::Is(json!(p.own).to_string()) });
    let web = &p.web;
    out.insert("quill/web/enabled".into(), if web.enabled { Mine::Is("true".into()) } else { Mine::Plain });
    out.insert("quill/web/asked".into(), if web.asked { Mine::Is("true".into()) } else { Mine::Plain });
    for r in &p.reach {
        out.insert(format!("quill/reach/{}", folio_quill::reach::key(&r.name)), Mine::Is(r.to_json().to_string()));
    }
    out.insert("quill/web/basic".into(), if web.basic { Mine::Is("true".into()) } else { Mine::Plain });
    out.insert("quill/web/engine".into(), web.engine.as_ref().map_or(Mine::Plain, |e| Mine::Is(json!(e).to_string())));
    out.insert("quill/web/searxngUrl".into(), if web.searxng_url.is_empty() { Mine::Plain } else { Mine::Is(json!(web.searxng_url).to_string()) });
    for e in Engine::ALL.into_iter().filter(|e| e.needs() == Needs::Key) {
        if let Some(k) = web_key(me, e) {
            out.insert(format!("{SECRET}{}", key_entry(e)), Mine::Is(k.to_string()));
        }
    }
    for (a, r) in &p.rules {
        let word = match r { Rule::Always => "always", Rule::Never => "never", Rule::Ask => continue };
        out.insert(format!("quill/permissions/{}", a.id()), Mine::Is(json!(word).to_string()));
    }
}

/// The same provider here and there, before sharing, is one connection: that of here takes the other's id.
pub(crate) fn same_ones(me: &Inner, doc: &Doc) -> Res<bool> {
    let p = Prefs::read(me);
    let mut any = false;
    for (id, v) in p.conns.iter().filter(|(id, _)| !doc.items.contains_key(&format!("quill/connections/{id}"))) {
        let same = doc.items.iter().filter_map(|(k, i)| Some((k.strip_prefix("quill/connections/")?, serde_json::from_str::<Value>(&i.now.v).ok()?))).find(|(to, w)| {
            w["provider"] == v["provider"] && w["url"].as_str().unwrap_or("") == v["url"].as_str().unwrap_or("") && !p.conns.contains_key(*to)
        });
        let Some((to, _)) = same else { continue };
        if let Some(k) = me.place.secrets.get(&conn_key(id)).ok().flatten() {
            me.place.secrets.put(&conn_key(to), &k).map_err(|_| anyhow::anyhow!("a key could not be kept"))?;
            let _ = me.place.secrets.delete(&conn_key(id));
        }
        keep(me, |p| {
            if let Some(mut c) = p.conns.remove(id) {
                c["id"] = json!(to);
                p.conns.insert(to.to_string(), c);
            }
            for t in p.tasks.values_mut().filter(|t| t["connection"] == id.as_str()) {
                t["connection"] = json!(to);
            }
            if let Some(l) = p.limits.remove(id) {
                p.limits.insert(to.to_string(), l);
            }
            if let Some(l) = p.levels.remove(id) {
                p.levels.insert(to.to_string(), l);
            }
            if let Some(m) = p.models.remove(id) {
                p.models.insert(to.to_string(), m);
            }
            for x in p.picks.values_mut().filter(|x| *x == id) {
                *x = to.to_string();
            }
        })?;
        any = true;
        break;
    }
    Ok(any)
}

/// Put what came here.
pub(crate) fn take(me: &Inner, came: &[(String, String)]) -> Res<()> {
    for (id, v) in came.iter().filter_map(|(k, v)| Some((k.strip_prefix(SECRET)?.strip_prefix("quill/connection/")?, v))) {
        if v.is_empty() {
            let _ = me.place.secrets.delete(&conn_key(id));
        } else {
            me.place.secrets.put(&conn_key(id), v.as_bytes()).map_err(|_| anyhow::anyhow!("a key could not be kept"))?;
        }
    }
    for (k, v) in came {
        let Some(k) = k.strip_prefix(SECRET).filter(|k| Engine::ALL.into_iter().any(|e| key_entry(e) == *k)) else { continue };
        if v.is_empty() {
            let _ = me.place.secrets.delete(k);
        } else {
            me.place.secrets.put(k, v.as_bytes()).map_err(|_| anyhow::anyhow!("a key could not be kept"))?;
        }
    }
    let came: Vec<(&str, Option<Value>)> = came.iter().filter_map(|(k, v)| Some((k.strip_prefix("quill/")?, serde_json::from_str(v).ok()))).collect();
    if came.is_empty() {
        return Ok(());
    }
    keep(me, |p| {
        for (k, v) in &came {
            match (k.split_once('/'), v) {
                (Some(("connections", id)), Some(v)) => {
                    if let (Some(kind), Some(r)) = (v["provider"].as_str(), v["region"].as_str()) {
                        p.regions.insert(kind.into(), r.into());
                    }
                    p.conns.insert(id.into(), v.clone());
                }
                (Some(("connections", id)), None) => {
                    let was = p.conns.remove(id).and_then(|v| known(v["provider"].as_str()?));
                    if was.is_some() && p.provider == was && p.conn(was.unwrap_or(ProviderKind::Nano)).is_none() {
                        p.provider = None;
                    }
                }
                (Some(("tasks", t)), Some(v)) => drop(p.tasks.insert(t.into(), v.clone())),
                (Some(("tasks", t)), None) => drop(p.tasks.remove(t)),
                (Some(("usageLimits", id)), Some(v)) if v.as_u64().is_some() => drop(p.limits.insert(id.into(), v.as_u64().unwrap_or_default())),
                (Some(("usageLimits", id)), _) => drop(p.limits.remove(id)),
                (Some(("contextLevels", id)), Some(v)) if v.as_u64().is_some() => drop(p.levels.insert(id.into(), v.as_u64().unwrap_or_default() as u32)),
                (Some(("contextLevels", id)), _) => drop(p.levels.remove(id)),
                (Some(("externalMcp", id)), Some(v)) => {
                    let Some(mut s) = folio_quill::ext_mcp::ExtPrefs::from_json(Some(&json!({ "servers": [v] }))).servers.pop().filter(|s| s.id == *id && s.is_remote()) else { continue };
                    match p.apps.get_mut(id) {
                        Some(was) => {
                            s.tools = std::mem::take(&mut was.tools);
                            *was = s;
                        }
                        None => p.apps.servers.push(s),
                    }
                }
                (Some(("externalMcp", id)), None) => p.apps.servers.retain(|s| s.id != *id || !s.is_remote()),
                (Some(("cloud", "eu")), v) => p.cloud_far = v.as_ref().and_then(Value::as_bool) == Some(false),
                (Some(("reach", who)), v) => {
                    folio_quill::reach::forget(&mut p.reach, who);
                    if let Some(r) = v.as_ref().and_then(folio_quill::reach::Reach::from_json) {
                        folio_quill::reach::put(&mut p.reach, r);
                    }
                }
                (Some(("web", f)), v) => {
                    let mut now = p.web.to_json();
                    now[f] = v.clone().unwrap_or_default();
                    p.web = WebPrefs::from_json(Some(&now));
                }
                (Some(("permissions", a)), v) => {
                    let Some(a) = Action::from_id(a) else { continue };
                    match v.as_ref().and_then(Value::as_str) {
                        Some("always") => p.rules.insert(a, Rule::Always),
                        Some("never") => p.rules.insert(a, Rule::Never),
                        _ => p.rules.remove(&a),
                    };
                }
                (None, v) if *k == "instructions" => p.own = v.as_ref().and_then(Value::as_str).unwrap_or_default().to_string(),
                _ => {}
            }
        }
        // (once its connection is here)
        if let Some((_, v)) = came.iter().find(|(k, _)| *k == "active") {
            let of = v.as_ref().and_then(|v| Some((v["connection"].as_str()?, v["model"].as_str()?)));
            match of {
                Some((CLOUD_ID, model)) => {
                    p.provider = Some(ProviderKind::Cloud);
                    p.models.insert(ProviderKind::Cloud.id().into(), model.into());
                }
                Some((id, model)) => {
                    if let Some(kind) = p.conns.get(id).and_then(|c| known(c["provider"].as_str()?)) {
                        p.provider = Some(kind);
                        p.picks.insert(kind.id().into(), id.into());
                        p.set_model(kind, model.into());
                    }
                }
                None => p.provider = None,
            }
        }
    })
}

fn keep_rule(me: &Inner, a: Action, r: Rule) -> Res<()> {
    keep(me, |p| {
        p.rules.insert(a, r);
    })
}

/// The day it is here, `YYYY-MM-DD`.
pub(crate) fn today_here() -> String {
    let now = crate::notebook::now_ms();
    folio_store::queries::iso_date((now + crate::calendar::offset_at(now)).div_euclid(86_400_000))
}

/// Suggestions and commitments of a meeting that goes on.
pub(crate) fn help_out(me: &Inner, nb: &Notebook, input: &folio_quill::meeting_ai::MeetingInput, agenda: &[(String, bool)], had: &folio_quill::meeting_ai::live::Help) -> Result<folio_quill::meeting_ai::live::Help> {
    let told = |e: LlmError, kind: ProviderKind, region| {
        let (title, body) = said(&e, kind, region);
        Problem::Other { text: format!("{title}. {body}").trim_end_matches(". ").to_string() }
    };
    let task = Task::MeetingQuestions;
    let set = setup(me, task, &nb.read(given)?).map_err(|e| told(e, Prefs::read(me).of(task).provider.unwrap_or(ProviderKind::Nano), None))?;
    if !nb.read(|s| allowed(me, s, set.kind))? {
        return Err(Problem::Other { text: tr!("mobile-meet-not-allowed", name = set.kind.label()) });
    }
    let chars = set.context.saturating_sub(700).max(1024) * 3;
    folio_quill::meeting_ai::live::help(set.provider.as_ref(), input, agenda, had, chars, &folio_llm::CancelToken::new()).map_err(|e| told(e, set.kind, set.region))
}

/// Summarise a meeting with what is chosen. `read` gives it and the name of its page.
pub(crate) fn sum_up(me: &Inner, nb: &Notebook, read: impl FnOnce(&folio_store::Store) -> Res<(folio_core::meeting::Meeting, String)>, cancel: &folio_llm::CancelToken, progress: &mut dyn FnMut(usize, usize)) -> Result<(folio_quill::meeting_ai::SummaryOut, folio_core::meeting::SummaryBy)> {
    use folio_quill::meeting_ai::{input_for, summarize};
    /// Kept for the answer, in pieces of words.
    const ANSWER: usize = 1400;
    let told = |e: LlmError, kind: ProviderKind, region| {
        let (title, body) = said(&e, kind, region);
        Problem::Other { text: format!("{title}. {body}").trim_end_matches(". ").to_string() }
    };
    let set = setup(me, Task::MeetingSummary, &nb.read(given)?).map_err(|e| told(e, Prefs::read(me).of(Task::MeetingSummary).provider.unwrap_or(ProviderKind::Nano), None))?;
    if !nb.read(|s| allowed(me, s, set.kind))? {
        return Err(Problem::Other { text: tr!("mobile-meet-not-allowed", name = set.kind.label()) });
    }
    let (m, page) = nb.read(read)?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    let offset = crate::calendar::offset_at(now);
    let today = folio_store::queries::iso_date((now + offset).div_euclid(86_400_000));
    let input = input_for(&m, &page, Vec::new(), offset, today);
    let chars = set.context.saturating_sub(ANSWER).max(1024) * 3;
    let out = summarize(set.provider.as_ref(), &input, chars, cancel, progress).map_err(|e| told(e, set.kind, set.region))?;
    let local = !set.kind.is_cloud();
    let label = if local { set.kind.label().to_string() } else { set.provider.answered_by().unwrap_or_else(|| place_of(set.kind, set.region)) };
    Ok((out, folio_core::meeting::SummaryBy { provider: set.kind.id().into(), label, local, at_ms: now }))
}

const CONSENT: &str = "consent";

/// Only the European Union, of Quill Cloud.
pub(crate) fn eu(me: &Inner) -> bool {
    !Prefs::read(me).cloud_far
}

/// Whether this notebook said yes to sending `what` to Quill Cloud.
pub(crate) fn may_send(me: &Inner, s: &folio_store::Store, what: cloud::What) -> Res<bool> {
    let given = given(s)?;
    Ok(cloud::now().is_none_or(|i| cloud::needed_of(&i, what, eu(me), &given).is_empty()))
}

pub(crate) fn let_send(me: &Inner, s: &mut folio_store::Store, what: cloud::What) -> Res<()> {
    let mut list = given(s)?;
    cloud::agree_to(what, eu(me), &mut list);
    let mut p = crate::more::prefs(s)?;
    p.insert(CONSENT.into(), json!(list));
    crate::more::set_prefs(s, &p)
}

/// Whether this notebook's words may go to `kind` (each notebook says it once per provider, for all the person's devices).
fn allowed(me: &Inner, s: &folio_store::Store, kind: ProviderKind) -> Res<bool> {
    let given = given(s)?;
    Ok(match kind {
        ProviderKind::Cloud => cloud::agreed(!Prefs::read(me).cloud_far, &given),
        _ => !kind.is_cloud() || given.iter().any(|x| x == kind.id()),
    })
}

pub(crate) fn given(s: &folio_store::Store) -> Res<Vec<String>> {
    Ok(crate::more::prefs(s)?.get(CONSENT).and_then(Value::as_array).map(|a| a.iter().filter_map(|x| Some(x.as_str()?.to_string())).collect()).unwrap_or_default())
}

#[uniffi::export]
impl Notebook {
    /// Whether what this notebook says may be sent to the provider in use.
    pub fn quill_allowed(&self) -> Result<bool> {
        self.quill_allowed_for(String::new())
    }

    /// The same for one of the things Quill does, whose model may be another.
    pub fn quill_allowed_for(&self, task: String) -> Result<bool> {
        let Some(me) = self.folio() else { return Ok(false) };
        let Some(kind) = Prefs::read(&me).of(tasks::task(&task)).provider else { return Ok(false) };
        self.read(|s| allowed(&me, s, kind))
    }

    pub fn quill_allow(&self) -> Result<()> {
        self.quill_allow_for(String::new())
    }

    pub fn quill_allow_for(&self, task: String) -> Result<()> {
        let Some(me) = self.folio() else { return Ok(()) };
        let Some(kind) = Prefs::read(&me).of(tasks::task(&task)).provider else { return Ok(()) };
        self.write(|s| {
            if allowed(&me, s, kind)? {
                return Ok(());
            }
            let mut p = crate::more::prefs(s)?;
            let mut list = given(s)?;
            if kind == ProviderKind::Cloud {
                cloud::agree(!Prefs::read(&me).cloud_far, &mut list);
            } else {
                list.push(kind.id().into());
            }
            p.insert(CONSENT.into(), json!(list));
            crate::more::set_prefs(s, &p)
        })
    }

    pub fn quill_chats(&self) -> Result<Vec<QuillChatRow>> {
        self.read(|s| Ok(s.quill_list_conversations(Some(chat::KIND), 200)?.into_iter().map(|c| QuillChatRow { id: c.id, title: c.title, at_ms: c.updated_at }).collect()))
    }

    pub fn quill_rename_chat(&self, id: String, title: String) -> Result<()> {
        self.write(|s| {
            if title.trim().is_empty() || !s.quill_rename_conversation(&id, title.trim())? {
                bail!("the chat was not renamed");
            }
            Ok(())
        })
    }

    pub fn quill_delete_chat(&self, id: String) -> Result<()> {
        self.write(|s| s.quill_delete_conversation(&id).map(|_| ()))
    }
}

/// The word for who answered when it is not known any more.
fn provider_name(kind: Option<ProviderKind>) -> &'static str {
    kind.map_or(tr_static!("quillset-provider-folio-engine"), |k| k.label())
}
