//! Quill on the phone: the same chats, tools, permissions and undoing as on a computer (`folio-quill`), with the
//! provider of the user's key or with Gemini Nano, the model some phones keep ([`Nano`]). A chat is stored as the
//! desktop's `quill/backend.rs` does, so it is the same one on both.
//!
//! What it finds, it finds by words: the phone makes no vectors. Nothing here learns by itself; it uses what the
//! computer learnt, and saves what the user tells it to.

mod chat;
mod nano;
mod run;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result as Res, bail};
use folio_i18n::{tr, tr_static};
use folio_llm::{ErrorKind, LlmError, ProviderConfig, ProviderKind, Region};
use folio_quill::providers::{self, chat_models, picker, region_suffix, short_label};
use folio_quill::tools::{Action, Rule};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::{Folio, Inner, Notebook, Problem, Result, lock};

pub use chat::{QuillAnswer, QuillCard, QuillChange, QuillChat, QuillChatRow, QuillCite, QuillEars, QuillLine, QuillMark, QuillStep, QuillTrouble, QuillTurn, StepLook};
pub use nano::{Nano, NanoAsk, NanoEnd, NanoInk, NanoTurn};

/// What a cloud model is given (the desktop's «Normal» for one that takes 128K).
const CLOUD_CONTEXT: usize = 32_768;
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
}

fn known(id: &str) -> Option<ProviderKind> {
    ProviderKind::from_id(id).filter(|k| k.needs_key() || *k == ProviderKind::Nano || (*k == ProviderKind::Fake && cfg!(debug_assertions)))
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
        }
    }

    fn write(&self, me: &Inner) -> Res<()> {
        let rules: HashMap<&str, &str> = self.rules.iter().filter_map(|(a, r)| Some((a.id(), match r { Rule::Always => "always", Rule::Never => "never", Rule::Ask => return None }))).collect();
        let v = json!({ "provider": self.provider.map(ProviderKind::id), "models": self.models, "regions": self.regions, "rules": rules });
        let to = me.data.join("quill.json");
        let new = me.data.join("quill.json.new");
        std::fs::write(&new, serde_json::to_vec(&v)?)?;
        std::fs::rename(new, to)?;
        Ok(())
    }

    fn region(&self, kind: ProviderKind) -> Option<Region> {
        self.regions.get(kind.id()).and_then(|r| Region::from_id(r)).filter(|r| kind.regions().contains(r)).or(kind.default_region())
    }

    fn model(&self, kind: ProviderKind) -> String {
        self.models.get(kind.id()).cloned().unwrap_or_default()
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

fn base_url(kind: ProviderKind, region: Option<Region>) -> String {
    region.and_then(|r| kind.region_base_url(r)).unwrap_or(kind.default_base_url()).to_string()
}

fn key_of(me: &Inner, kind: ProviderKind) -> Option<Zeroizing<String>> {
    let b = me.place.secrets.get(&key_name(kind)).ok().flatten()?;
    Some(Zeroizing::new(std::str::from_utf8(&b).ok()?.to_string()))
}

fn place_of(kind: ProviderKind, region: Option<Region>) -> String {
    format!("{}{}", kind.label(), region_suffix(region))
}

/// What a failure is called, and what can be done about it.
fn said(e: &LlmError, kind: ProviderKind, region: Option<Region>) -> (String, String) {
    let name = short_label(kind);
    match e.kind {
        ErrorKind::Auth if kind == ProviderKind::OpenAi && region == Some(Region::Eu) => (tr!("quillui-chat-err-rejected-key", name = name), tr!("mobile-quill-eu-refused")),
        ErrorKind::Auth => (tr!("quillui-chat-err-rejected-key", name = name), tr!("mobile-quill-key-refused")),
        ErrorKind::Network => (tr!("quillui-chat-err-offline"), tr!("mobile-quill-offline", name = name)),
        ErrorKind::ModelNotFound => (tr!("quillui-chat-err-model-missing"), tr!("quillui-chat-err-model-missing-body", name = name)),
        ErrorKind::RateLimit if kind == ProviderKind::Nano => (tr!("quillui-chat-err-wait", name = name), tr!("mobile-quill-nano-wait")),
        ErrorKind::RateLimit => (tr!("quillui-chat-err-wait", name = name), tr!("quillui-chat-err-wait-body")),
        ErrorKind::ContextTooLong => (tr!("quillui-chat-err-too-big"), e.message.trim().to_string()),
        ErrorKind::Engine => (tr!("mobile-quill-nano-failed"), tr!("mobile-quill-nano-failed-body")),
        ErrorKind::Cancelled => (tr!("quillui-chat-err-cancelled"), String::new()),
        ErrorKind::Server | ErrorKind::BadRequest | ErrorKind::ToolsUnsupported => (tr!("quillui-chat-err-returned", name = name), tr!("quillui-chat-err-returned-body")),
    }
}

/// The provider a question goes to, ready to be asked.
struct Setup {
    kind: ProviderKind,
    region: Option<Region>,
    model: String,
    context: usize,
    provider: Box<dyn folio_llm::ChatProvider>,
}

fn setup(me: &Inner) -> std::result::Result<Setup, LlmError> {
    let p = Prefs::read(me);
    let Some(kind) = p.provider else { return Err(LlmError::new(ErrorKind::ModelNotFound, tr!("quillset-service-no-provider"))) };
    let region = p.region(kind);
    if kind == ProviderKind::Nano {
        let Some(n) = lock(&me.nano).clone() else { return Err(LlmError::new(ErrorKind::Engine, kind.label())) };
        // The letters are counted here and the pieces of words there: some room is left for the difference.
        let context = (n.limit() as usize).max(NANO_CONTEXT) * 9 / 10;
        let model = n.name();
        return Ok(Setup { kind, region, model: model.clone(), context, provider: Box::new(nano::Asked { nano: n, model }) });
    }
    let key = key_of(me, kind);
    if key.is_none() && kind.needs_key() {
        return Err(LlmError::new(ErrorKind::Auth, kind.label()));
    }
    let model = p.model(kind);
    let provider = folio_llm::provider_for(ProviderConfig { kind, base_url: base_url(kind, region), model: model.clone(), api_key: key, timeout: Duration::from_secs(60) });
    Ok(Setup { kind, region, model, context: CLOUD_CONTEXT, provider })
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
        let p = Prefs::read(&self.0);
        let k = p.provider?;
        let model = if k == ProviderKind::Nano { String::new() } else { p.model(k) };
        Some(QuillNow { provider: k.id().into(), name: short_label(k).into(), place: place_of(k, p.region(k)), model, local: !k.is_cloud() })
    }

    /// The models of an account. `key`: the one just typed, or `None` for the one kept.
    pub fn quill_models(&self, provider: String, region: Option<String>, key: Option<String>) -> Result<QuillModels> {
        let me = &self.0;
        let p = Prefs::read(me);
        let Some(kind) = known(&provider) else { return Err(Problem::again()) };
        let region = region.and_then(|r| Region::from_id(&r)).or(p.region(kind));
        let key = key.map(|k| Zeroizing::new(k.trim().to_string())).filter(|k| !k.is_empty()).or_else(|| key_of(me, kind));
        let asked = folio_llm::provider_for(ProviderConfig { kind, base_url: base_url(kind, region), model: String::new(), api_key: key, timeout: Duration::from_secs(12) });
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
        let Some(kind) = known(&provider) else { return Err(Problem::again()) };
        if let Some(k) = key.map(|k| Zeroizing::new(k.trim().to_string())).filter(|k| !k.is_empty()) {
            me.place.secrets.put(&key_name(kind), k.as_bytes()).map_err(|_| Problem::Other { text: tr!("mobile-quill-key-not-kept") })?;
        }
        keep(me, |p| {
            p.provider = Some(kind);
            if !model.is_empty() {
                p.models.insert(kind.id().into(), model);
            }
            if let Some(r) = region.filter(|r| Region::from_id(r).is_some()) {
                p.regions.insert(kind.id().into(), r);
            }
        })?;
        folio_log::info("phone: quill: provider chosen", &[("provider", kind.id().into())]);
        Ok(())
    }

    /// Forget its key, and stop using it.
    pub fn quill_drop(&self, provider: String) -> Result<()> {
        let me = &self.0;
        let Some(kind) = known(&provider) else { return Ok(()) };
        let _ = me.place.secrets.delete(&key_name(kind));
        keep(me, |p| {
            if p.provider == Some(kind) {
                p.provider = None;
            }
        })?;
        Ok(())
    }

    /// What Quill may do without asking.
    pub fn quill_rules(&self) -> Vec<QuillRule> {
        let p = Prefs::read(&self.0);
        Action::ALL.into_iter().filter(|a| *a != Action::Appearance).map(|a| QuillRule { id: a.id().into(), name: a.label().into(), may: QuillMay::of(p.rule(a)), can_always: a.can_always() }).collect()
    }

    pub fn set_quill_rule(&self, id: String, may: QuillMay) -> Result<()> {
        let Some(a) = Action::from_id(&id).filter(|a| a.can_always()) else { return Ok(()) };
        Ok(keep_rule(&self.0, a, match may { QuillMay::Ask => Rule::Ask, QuillMay::Always => Rule::Always, QuillMay::Never => Rule::Never })?)
    }
}

fn keep_rule(me: &Inner, a: Action, r: Rule) -> Res<()> {
    keep(me, |p| {
        p.rules.insert(a, r);
    })
}

/// Summarise a meeting with what is chosen. `read` gives it and the name of its page.
pub(crate) fn sum_up(me: &Inner, nb: &Notebook, read: impl FnOnce(&folio_store::Store) -> Res<(folio_core::meeting::Meeting, String)>, cancel: &folio_llm::CancelToken, progress: &mut dyn FnMut(usize, usize)) -> Result<(folio_quill::meeting_ai::SummaryOut, folio_core::meeting::SummaryBy)> {
    use folio_quill::meeting_ai::{input_for, summarize};
    /// Kept for the answer, in pieces of words.
    const ANSWER: usize = 1400;
    let told = |e: LlmError, kind: ProviderKind, region| {
        let (title, body) = said(&e, kind, region);
        Problem::Other { text: format!("{title}. {body}") }
    };
    let set = setup(me).map_err(|e| told(e, Prefs::read(me).provider.unwrap_or(ProviderKind::Nano), None))?;
    if !nb.read(|s| allowed(s, set.kind))? {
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
    let label = if local { set.kind.label().to_string() } else { place_of(set.kind, set.region) };
    Ok((out, folio_core::meeting::SummaryBy { provider: set.kind.id().into(), label, local, at_ms: now }))
}

const CONSENT: &str = "consent";

/// Whether this notebook's words may go to `kind` (each notebook says it once per provider, for all the person's devices).
fn allowed(s: &folio_store::Store, kind: ProviderKind) -> Res<bool> {
    Ok(!kind.is_cloud() || crate::more::prefs(s)?.get(CONSENT).and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x.as_str() == Some(kind.id()))))
}

#[uniffi::export]
impl Notebook {
    /// Whether what this notebook says may be sent to the provider in use.
    pub fn quill_allowed(&self) -> Result<bool> {
        let Some(me) = self.folio() else { return Ok(false) };
        let Some(kind) = Prefs::read(&me).provider else { return Ok(false) };
        self.read(|s| allowed(s, kind))
    }

    pub fn quill_allow(&self) -> Result<()> {
        let Some(kind) = self.folio().and_then(|me| Prefs::read(&me).provider) else { return Ok(()) };
        self.write(|s| {
            if allowed(s, kind)? {
                return Ok(());
            }
            let mut p = crate::more::prefs(s)?;
            let mut list = p.get(CONSENT).and_then(Value::as_array).cloned().unwrap_or_default();
            list.push(json!(kind.id()));
            p.insert(CONSENT.into(), Value::Array(list));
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
