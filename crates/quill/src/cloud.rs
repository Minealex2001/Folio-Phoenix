//! Quill Cloud (docs/QUILL_CLOUD.md): Quill asking the server of the Folio account, with no key of one's own. The same in a
//! computer, a browser and a phone.
//!
//! There is one account in Folio, so what its server offers is kept here for whoever asks ([`now`]); the app puts the
//! account ([`set_account`]) and brings it ([`refresh`]).
//!
//! **Permission.** What a person says yes to is each company that may answer, and the key of the server everything is sealed
//! for: [`needed`] says what is missing. What is written, what a meeting records and what is to be drawn are asked about
//! apart ([`What`]). It is kept with the other permissions of the notebook, as [`COMPANY`] and [`KEY`]
//! entries. Only those agreed to are ever told to the server as allowed, so nobody else can answer.
//!
//! No model is named anywhere here: a person chooses «Fast» or «Capable» (owner, 2026-12-25).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard};

use folio_cloud_proto::ink::{Ask, AskCall, AskMsg, AskPicture, AskTool, InkTool, InkUsed, No, PICTURE, Piece, Task, VOICE, Who};
use folio_i18n::{Lang, tr};
use folio_llm::{CancelToken, ChatDone, ChatEvent, ChatProvider, ChatRequest, Egress, ErrorKind, Later, LlmError, Message, ProviderKind, Role, ToolCall, Usage};
use folio_sync::Account;
use sha2::{Digest, Sha256};
use web_time::Instant;

pub use folio_cloud_proto::ink::{DROP, Draw, DrawShape, HEAR_MOST_MS, Hear, HearVoice, HeardBit, Ink, InkInfo, InkModel, InkProvider, Place};

/// A permission for one company ([`InkProvider::seal`]) and for the server's key, in the notebook's list.
pub const COMPANY: &str = "quill-cloud:";
pub const KEY: &str = "quill-cloud-key:";

/// What is sent: each has its own companies and its own permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Text,
    /// The recording of a meeting.
    Voice,
    /// What a picture is to be of.
    Picture,
}

impl What {
    const ALL: [What; 3] = [What::Text, What::Voice, What::Picture];

    fn prefix(self) -> &'static str {
        match self {
            What::Text => COMPANY,
            What::Voice => "quill-cloud-voice:",
            What::Picture => "quill-cloud-picture:",
        }
    }

    /// As the server calls it.
    fn id(self) -> &'static str {
        match self {
            What::Text => "",
            What::Voice => VOICE,
            What::Picture => PICTURE,
        }
    }
}

#[derive(Default)]
struct Shared {
    account: Option<Arc<Account>>,
    info: Option<InkInfo>,
}

fn shared() -> MutexGuard<'static, Shared> {
    static S: Mutex<Shared> = Mutex::new(Shared { account: None, info: None });
    S.lock().unwrap_or_else(|e| e.into_inner())
}

/// The account that is in, or nobody. What another one had is forgotten.
pub fn set_account(a: Option<Arc<Account>>) {
    *shared() = Shared { account: a, info: None };
}

/// What there is, as the server last said. `None`: nothing (or it is not known yet).
pub fn now() -> Option<InkInfo> {
    shared().info.clone()
}

/// Ask the server. Whether what is known changed.
pub async fn refresh() -> anyhow::Result<bool> {
    let Some(a) = shared().account.clone() else { return Ok(false) };
    let info = a.ink().await?;
    let mut s = shared();
    // Another account got in meanwhile.
    if !s.account.as_ref().is_some_and(|b| Arc::ptr_eq(&a, b)) || s.info == info {
        return Ok(false);
    }
    s.info = info;
    Ok(true)
}

fn english() -> bool {
    folio_i18n::lang() == Lang::En
}

/// «Fast». The words of whoever runs the server.
pub fn model_name(m: &InkModel) -> &str {
    if english() && !m.name_en.trim().is_empty() || m.name_es.trim().is_empty() { &m.name_en } else { &m.name_es }
}

pub fn model_about(m: &InkModel) -> &str {
    if english() && !m.about_en.trim().is_empty() || m.about_es.trim().is_empty() { &m.about_en } else { &m.about_es }
}

fn with_model<T>(id: &str, f: impl FnOnce(&InkModel) -> T) -> Option<T> {
    shared().info.as_ref()?.models.iter().find(|m| m.id == id).map(f)
}

/// The name of the choice `id`; Quill Cloud itself when it is not there any more.
pub fn name_of(id: &str) -> String {
    with_model(id, |m| model_name(m).to_string()).unwrap_or_else(|| ProviderKind::Cloud.label().into())
}

pub fn sees(id: &str) -> bool {
    with_model(id, |m| m.sees).unwrap_or(false)
}

/// Tokens it can be asked with.
pub fn context_of(id: &str) -> Option<u32> {
    with_model(id, |m| m.context).filter(|c| *c > 0)
}

/// A company as it is said: «Mistral AI (UE)».
pub fn who(p: &InkProvider) -> String {
    match p.place {
        Place::Eu => tr!("quillcore-cloud-in-eu", name = p.name.as_str()),
        Place::Home => tr!("quillcore-cloud-at-home", name = p.name.as_str()),
        Place::Other => p.name.clone(),
    }
}

/// Who may answer. `eu`: only those of the European Union, and the server's own.
pub fn companies(info: &InkInfo, eu: bool) -> Vec<&InkProvider> {
    companies_of(info, What::Text, eu)
}

pub fn companies_of(info: &InkInfo, what: What, eu: bool) -> Vec<&InkProvider> {
    let does = |seal: &String| match what {
        What::Text => info.models.iter().any(|m| m.by.contains(seal)),
        w => tool(info, w).is_some_and(|t| t.by.contains(seal)),
    };
    info.providers.iter().filter(|p| (!eu || p.place != Place::Other) && does(&p.seal)).collect()
}

fn tool(info: &InkInfo, what: What) -> Option<&InkTool> {
    match what {
        What::Text => None,
        What::Voice => info.voice.as_ref(),
        What::Picture => info.picture.as_ref(),
    }
}

/// Whether there is somebody to do it.
pub fn offers(info: &InkInfo, what: What, eu: bool) -> bool {
    !companies_of(info, what, eu).is_empty()
}

/// Whole drops it takes at most: so many milliseconds of recording, or one picture. `None`: nothing is counted.
pub fn takes(info: &InkInfo, what: What, ms: i64) -> Option<i64> {
    info.ink.as_ref()?;
    let each = tool(info, what)?.each;
    Some(drops(if what == What::Voice { (i128::from(each) * i128::from(ms.max(0)) / 60_000) as i64 } else { each }))
}

/// The choices somebody of [`companies`] can answer.
pub fn choices(info: &InkInfo, eu: bool) -> Vec<&InkModel> {
    let who = companies(info, eu);
    info.models.iter().filter(|m| who.iter().any(|p| m.by.contains(&p.seal))).collect()
}

fn key_entry(info: &InkInfo) -> String {
    let h = Sha256::digest(&info.key);
    KEY.chars().chain(h[..16].iter().flat_map(|b| format!("{b:02x}").chars().collect::<Vec<_>>())).collect()
}

/// The permissions that are missing among `given` to ask anybody of [`companies`].
pub fn needed(info: &InkInfo, eu: bool, given: &[String]) -> Vec<String> {
    needed_of(info, What::Text, eu, given)
}

pub fn needed_of(info: &InkInfo, what: What, eu: bool, given: &[String]) -> Vec<String> {
    let all = companies_of(info, what, eu).into_iter().map(|p| format!("{}{}", what.prefix(), p.seal)).chain([key_entry(info)]);
    all.filter(|e| !given.contains(e)).collect()
}

/// The server's key is another one than the one this person said yes to.
pub fn key_changed(info: &InkInfo, given: &[String]) -> bool {
    given.iter().any(|g| g.starts_with(KEY)) && !given.contains(&key_entry(info))
}

pub fn is_permission(entry: &str) -> bool {
    entry.starts_with(KEY) || What::ALL.iter().any(|w| entry.starts_with(w.prefix()))
}

/// Whether it can be asked with what `given` says. While it is not known who there is, whoever said yes once is not asked
/// again: only those agreed to can answer.
pub fn agreed(eu: bool, given: &[String]) -> bool {
    match &shared().info {
        Some(i) => needed(i, eu, given).is_empty(),
        None => given.iter().any(|g| g.starts_with(COMPANY)),
    }
}

/// `given`, with the permissions that are missing now; those that are of no use any more are dropped.
pub fn agree(eu: bool, given: &mut Vec<String>) {
    agree_to(What::Text, eu, given);
}

pub fn agree_to(what: What, eu: bool, given: &mut Vec<String>) {
    let Some(info) = now() else { return };
    let missing = needed_of(&info, what, eu, given);
    given.retain(|g| !g.starts_with(KEY) || *g == key_entry(&info));
    given.extend(missing);
}

/// Whole drops, as they are shown. What is left of one is one.
pub fn drops(units: i64) -> i64 {
    if units <= 0 { 0 } else { (units + DROP - 1) / DROP }
}

pub fn left(i: &Ink) -> i64 {
    i.month_left.max(0) + i.bought.max(0)
}

/// Little enough to say so.
pub fn is_low(i: &Ink) -> bool {
    left(i) < (i.month / 10).max(50 * DROP)
}

fn number(n: i64) -> String {
    let s = n.max(0).to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(folio_i18n::pick('.', ','));
        }
        out.push(c);
    }
    out
}

/// «Quedan 1.412 gotas de tinta», «Quedan 12 respuestas hoy». `None`: nothing is counted.
pub fn left_line(i: &InkInfo) -> Option<String> {
    match (&i.ink, i.left_today) {
        (Some(ink), _) => Some(match drops(left(ink)) {
            0 => tr!("quillcore-cloud-none"),
            n => tr!("quillcore-cloud-left", n = n, shown = number(n).as_str()),
        }),
        (None, Some(n)) => Some(tr!("quillcore-cloud-left-today", n = n)),
        _ => None,
    }
}

/// «El 1 de enero de 2027 tendrás 500 más.», for whom the plan gives some. `day`: how a day is said.
pub fn more_line(ink: &Ink, day: impl FnOnce(i64) -> String) -> Option<String> {
    (ink.month > 0 && ink.renews_ms > 0).then(|| tr!("quillcore-cloud-more", date = day(ink.renews_ms).as_str(), n = number(drops(ink.month)).as_str()))
}

/// Where it is and whether it keeps anything: «Unión Europea · no guarda nada».
pub fn about(p: &InkProvider) -> String {
    let place = match p.place {
        Place::Home => tr!("quillcore-cloud-home"),
        Place::Eu => tr!("quillcore-cloud-eu"),
        Place::Other => tr!("quillcore-cloud-out-eu"),
    };
    let keeps = if p.place == Place::Home || p.keeps_nothing { tr!("quillcore-cloud-keeps-nothing") } else { tr!("quillcore-cloud-keeps-some") };
    format!("{place} · {keeps}")
}

/// One answer more, until the server is asked again.
fn count(model: &str, cost: i64) {
    let mut s = shared();
    let Some(i) = &mut s.info else { return };
    if let Some(ink) = &mut i.ink {
        let month = cost.min(ink.month_left.max(0));
        ink.month_left -= month;
        ink.bought = (ink.bought - (cost - month)).max(0);
    }
    if let Some(n) = &mut i.left_today {
        *n = n.saturating_sub(1);
    }
    match i.used.iter_mut().find(|u| u.model == model) {
        Some(u) => {
            u.answers += 1;
            u.cost += cost;
        }
        None => i.used.push(InkUsed { model: model.into(), answers: 1, cost }),
    }
}

/// No ink left, or no answers today: until it is asked again it is not known when there will be.
fn ran_out(n: No) {
    let mut s = shared();
    let Some(i) = &mut s.info else { return };
    match (n, &mut i.ink) {
        // (a little may be left, not enough for a question)
        (No::Ink, Some(ink)) => (ink.month_left, ink.bought) = (ink.month_left.min(DROP - 1), ink.bought.min(DROP - 1)),
        (No::Today, _) => i.left_today = Some(0),
        _ => {}
    }
}

/// What a person is told.
fn said(n: No) -> LlmError {
    let (kind, message) = match n {
        No::Ink => (ErrorKind::Ink, tr!("quillcore-cloud-no-ink")),
        No::Today => (ErrorKind::RateLimit, tr!("quillcore-cloud-no-today")),
        No::Many => (ErrorKind::RateLimit, tr!("quillcore-cloud-no-many")),
        No::Busy => (ErrorKind::Server, tr!("quillcore-cloud-no-busy")),
        No::Eu => (ErrorKind::Server, tr!("quillcore-cloud-no-eu")),
        No::Allow => (ErrorKind::Server, tr!("quillcore-cloud-no-allow")),
        No::Long => (ErrorKind::ContextTooLong, tr!("quillcore-cloud-no-long")),
        No::Tools => (ErrorKind::ToolsUnsupported, tr!("quillcore-cloud-no-refused")),
        No::Model => (ErrorKind::ModelNotFound, tr!("quillcore-cloud-no-model")),
        No::Refused | No::Bad => (ErrorKind::BadRequest, tr!("quillcore-cloud-no-refused")),
        No::Cut => (ErrorKind::Server, tr!("quillcore-cloud-no-cut")),
    };
    LlmError::new(kind, message).with_detail(format!("quill cloud: {n:?}"))
}

fn failed(e: anyhow::Error) -> LlmError {
    let kind = match folio_sync::http_status(&e) {
        Some(401 | 403) => ErrorKind::Auth,
        Some(429) => ErrorKind::RateLimit,
        Some(_) => ErrorKind::Server,
        None if e.chain().any(|c| c.is::<folio_sync::Unreachable>()) => ErrorKind::Network,
        None => ErrorKind::Server,
    };
    let message = match kind {
        ErrorKind::Auth => tr!("quillcore-cloud-signed-out"),
        ErrorKind::Network => tr!("quillcore-cloud-offline"),
        ErrorKind::RateLimit => tr!("quillcore-cloud-no-many"),
        _ => tr!("quillcore-cloud-no-busy"),
    };
    LlmError::new(kind, message).with_detail(format!("{e:#}"))
}

fn message(m: &Message) -> AskMsg {
    AskMsg {
        who: match m.role {
            Role::System => Who::System,
            Role::User => Who::User,
            Role::Assistant => Who::Assistant,
            Role::Tool => Who::Tool,
        },
        text: m.content.clone(),
        calls: m.tool_calls.iter().map(|c| AskCall { id: c.id.clone(), name: c.name.clone(), args: if c.valid_json { c.arguments.to_string() } else { c.raw.clone() } }).collect(),
        answers: m.tool_call_id.clone(),
        pictures: m.images.iter().map(|i| AskPicture { mime: i.mime.clone(), data: i.data.to_vec() }).collect(),
    }
}

/// The same for a whole conversation and for no other, and it tells nothing of it: it is made with a secret of this run.
fn talk(messages: &[Message]) -> String {
    static SECRET: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let first = messages.iter().find(|m| m.role == Role::User).map(|m| m.content.as_str()).unwrap_or_default();
    let mut h = Sha256::new();
    h.update(SECRET.get_or_init(|| Ask::new().reply));
    h.update(first.as_bytes());
    h.finalize()[..16].iter().map(|b| format!("{b:02x}")).collect()
}

/// One of the choices, asked with the permissions of a notebook.
pub struct Cloud {
    model: String,
    eu: bool,
    given: Vec<String>,
    by: Mutex<BTreeSet<String>>,
}

impl Cloud {
    pub fn new(model: &str, eu: bool, given: &[String]) -> Self {
        Self { model: model.into(), eu, given: given.to_vec(), by: Mutex::default() }
    }

    async fn ask(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        let (account, info) = {
            let s = shared();
            (s.account.clone(), s.info.clone())
        };
        let account = account.ok_or_else(|| LlmError::new(ErrorKind::Auth, tr!("quillcore-cloud-signed-out")))?;
        let Some(info) = info else {
            return Err(LlmError::new(ErrorKind::Network, tr!("quillcore-cloud-offline")).with_detail("what there is is not known yet"));
        };
        if !choices(&info, self.eu).iter().any(|m| m.id == self.model) {
            return Err(said(if info.models.iter().any(|m| m.id == self.model) { No::Eu } else { No::Model }));
        }
        if !needed(&info, self.eu, &self.given).is_empty() {
            return Err(said(No::Allow));
        }
        let ask = Ask {
            talk: talk(&req.messages),
            model: self.model.clone(),
            eu: self.eu,
            allow: companies(&info, self.eu).into_iter().map(|p| p.seal.clone()).collect(),
            messages: req.messages.iter().map(message).collect(),
            tools: req.tools.iter().map(|t| AskTool { name: t.name.clone(), about: t.description.clone(), params: t.parameters.to_string() }).collect(),
            max_tokens: req.max_tokens,
            temperature: req.temperature,
            ..Ask::new()
        };
        let begun = Instant::now();
        let mut first = None;
        let stop = || cancel.is_cancelled();
        let mut answer = account.ink_ask(&info.key, &ask).map_err(failed)?;
        loop {
            match answer.next(&stop).await.map_err(failed)? {
                None => return Err(LlmError::cancelled()),
                Some(Piece::Text(t)) => {
                    first.get_or_insert_with(|| begun.elapsed().as_millis() as u64);
                    on_event(ChatEvent::Token(t));
                }
                Some(Piece::Think(t)) => on_event(ChatEvent::Reasoning(t)),
                Some(Piece::Heard(_) | Piece::Picture(_)) => {}
                Some(Piece::No(n)) => {
                    ran_out(n);
                    folio_log::warn("quill: cloud: no answer", &[("why", folio_log::text(format!("{n:?}")))]);
                    return Err(said(n));
                }
                Some(Piece::Done(d)) => {
                    count(&self.model, d.cost);
                    if let Some(p) = info.providers.iter().find(|p| p.seal == d.by) {
                        self.by.lock().unwrap_or_else(|e| e.into_inner()).insert(who(p));
                    }
                    folio_log::info("quill: cloud: answered", &[("tokens_in", d.tokens_in.into()), ("tokens_out", d.tokens_out.into()), ("ms", (begun.elapsed().as_millis() as i64).into())]);
                    let tool_calls = d
                        .calls
                        .into_iter()
                        .map(|c| {
                            let v = serde_json::from_str::<serde_json::Value>(&c.args).ok();
                            ToolCall { id: c.id, name: c.name, valid_json: v.is_some(), arguments: v.unwrap_or_default(), raw: c.args }
                        })
                        .collect();
                    return Ok(ChatDone {
                        usage: Some(Usage { prompt_tokens: d.tokens_in, completion_tokens: d.tokens_out, cached_tokens: 0 }),
                        ttft_ms: first,
                        truncated: d.truncated,
                        tool_calls,
                        ..Default::default()
                    });
                }
            }
        }
    }
}

/// What is said in `h`, and the company that heard it. `talk`: the same for all the pieces of a recording, so that the
/// same one hears them.
pub async fn hear(h: Hear, talk: &str, eu: bool, given: &[String], cancel: &CancelToken) -> Result<(Vec<HeardBit>, String), LlmError> {
    match done(What::Voice, Task::Hear(h), talk, eu, given, cancel).await? {
        (Piece::Heard(v), by) => Ok((v, by)),
        _ => Err(said(No::Cut)),
    }
}

/// The picture, and the company that drew it.
pub async fn draw(d: Draw, eu: bool, given: &[String], cancel: &CancelToken) -> Result<(AskPicture, String), LlmError> {
    match done(What::Picture, Task::Draw(d), "", eu, given, cancel).await? {
        (Piece::Picture(p), by) => Ok((p, by)),
        _ => Err(said(No::Cut)),
    }
}

async fn done(what: What, task: Task, talk: &str, eu: bool, given: &[String], cancel: &CancelToken) -> Result<(Piece, String), LlmError> {
    let (account, info) = {
        let s = shared();
        (s.account.clone(), s.info.clone())
    };
    let account = account.ok_or_else(|| LlmError::new(ErrorKind::Auth, tr!("quillcore-cloud-signed-out")))?;
    let Some(info) = info else {
        return Err(LlmError::new(ErrorKind::Network, tr!("quillcore-cloud-offline")).with_detail("what there is is not known yet"));
    };
    if !offers(&info, what, eu) {
        return Err(said(if tool(&info, what).is_some() { No::Eu } else { No::Model }));
    }
    if !needed_of(&info, what, eu, given).is_empty() {
        return Err(said(No::Allow));
    }
    let ask = Ask { talk: talk.into(), eu, allow: companies_of(&info, what, eu).into_iter().map(|p| p.seal.clone()).collect(), task: Some(task), ..Ask::new() };
    let begun = Instant::now();
    let stop = || cancel.is_cancelled();
    let mut answer = account.ink_ask(&info.key, &ask).map_err(failed)?;
    let mut got = None;
    loop {
        match answer.next(&stop).await.map_err(failed)? {
            None => return Err(LlmError::cancelled()),
            Some(Piece::No(n)) => {
                ran_out(n);
                folio_log::warn("quill: cloud: not done", &[("what", folio_log::text(what.id())), ("why", folio_log::text(format!("{n:?}")))]);
                return Err(said(n));
            }
            Some(Piece::Done(d)) => {
                count(what.id(), d.cost);
                folio_log::info("quill: cloud: done", &[("what", folio_log::text(what.id())), ("ms", (begun.elapsed().as_millis() as i64).into())]);
                let by = info.providers.iter().find(|p| p.seal == d.by).map(who).unwrap_or_default();
                return got.map(|g| (g, by)).ok_or_else(|| said(No::Cut));
            }
            Some(p @ (Piece::Heard(_) | Piece::Picture(_))) => got = Some(p),
            Some(_) => {}
        }
    }
}

impl ChatProvider for Cloud {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Cloud
    }
    fn egress(&self) -> Egress {
        Egress::Cloud { provider: ProviderKind::Cloud }
    }
    fn model(&self) -> &str {
        &self.model
    }
    fn chat(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        folio_llm::now(self.ask(req, cancel, on_event))
    }
    fn chat_later<'a>(&'a self, req: &'a ChatRequest, cancel: &'a CancelToken, on_event: &'a mut dyn FnMut(ChatEvent)) -> Later<'a, ChatDone> {
        Box::pin(self.ask(req, cancel, on_event))
    }
    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        Ok(now().map(|i| i.models.into_iter().map(|m| m.id).collect()).unwrap_or_default())
    }
    fn model_context_max(&self) -> Result<Option<u32>, LlmError> {
        Ok(context_of(&self.model))
    }
    fn answered_by(&self) -> Option<String> {
        let by = self.by.lock().unwrap_or_else(|e| e.into_inner());
        (!by.is_empty()).then(|| by.iter().cloned().collect::<Vec<_>>().join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> InkInfo {
        let p = |seal: &str, place| InkProvider { seal: seal.into(), name: seal.to_uppercase(), place, keeps_nothing: false };
        let m = |id: &str, by: &[&str]| InkModel { id: id.into(), name_es: "Rápida".into(), name_en: "Fast".into(), by: by.iter().map(|b| b.to_string()).collect(), ..Default::default() };
        InkInfo { key: vec![7; 32], models: vec![m("fast", &["eu", "far"]), m("far", &["far"])], providers: vec![p("eu", Place::Eu), p("far", Place::Other)], ..Default::default() }
    }

    #[test]
    fn whoever_is_new_is_asked_about_and_so_is_another_key() {
        let mut i = info();
        assert_eq!(choices(&i, true).len(), 1, "nobody of the EU has the other one");
        assert_eq!(choices(&i, false).len(), 2);
        let given = needed(&i, true, &[]);
        assert_eq!(given.len(), 2, "one company and the key");
        assert!(needed(&i, true, &given).is_empty() && !key_changed(&i, &given));
        assert_eq!(needed(&i, false, &given), [format!("{COMPANY}far")]);
        i.key = vec![8; 32];
        assert!(key_changed(&i, &given) && needed(&i, true, &given).len() == 1);
        assert!(!key_changed(&i, &[]), "the first one is not another one");
    }

    #[test]
    fn each_thing_has_its_own_companies_and_its_own_permission() {
        let mut i = info();
        assert!(!offers(&i, What::Voice, false));
        i.providers.push(InkProvider { seal: "ears".into(), place: Place::Eu, ..Default::default() });
        i.voice = Some(InkTool { by: vec!["ears".into()], each: 3400 });
        let text = needed(&i, false, &[]);
        assert_eq!(text.len(), 3, "who only hears is not asked about to write");
        assert_eq!(needed_of(&i, What::Voice, true, &text), ["quill-cloud-voice:ears"]);
        assert!(is_permission("quill-cloud-voice:ears"));
        assert_eq!(takes(&i, What::Voice, 3_600_000), None, "nothing is counted there");
        i.ink = Some(Ink::default());
        assert_eq!(takes(&i, What::Voice, 3_600_000), Some(204));
    }

    #[test]
    fn a_conversation_is_known_by_how_it_began() {
        let m = |r, t: &str| Message { role: r, content: t.into(), tool_calls: vec![], tool_call_id: None, images: vec![] };
        let a = [m(Role::System, "x"), m(Role::User, "hola")];
        let b = [m(Role::System, "y"), m(Role::User, "hola"), m(Role::Assistant, "qué tal"), m(Role::User, "bien")];
        assert_eq!(talk(&a), talk(&b));
        assert_ne!(talk(&a), talk(&[m(Role::User, "adiós")]));
    }

    #[test]
    fn drops_are_whole_and_never_hide_what_is_left() {
        assert_eq!((drops(0), drops(1), drops(DROP), drops(DROP + 1), drops(-5)), (0, 1, 1, 2, 0));
        let i = |month_left, bought| Ink { month: 500 * DROP, month_left, bought, ..Default::default() };
        assert!(!is_low(&i(412 * DROP, 0)) && is_low(&i(38 * DROP, 0)) && !is_low(&i(0, 1000 * DROP)));
    }
}
