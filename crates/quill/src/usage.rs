//! What Quill consumes (mockup `crates/ui/mockup/quill/consumo.html`, approved by the owner on 2026-12-15).
//!
//! Folio's own count, on this computer: tokens sent and received per connection and day, and the cost when the
//! provider says it (GitHub Copilot's ACP `usage_update`, e.g. «créditos»). It is not the provider's bill: no API
//! gives the balance or the spend with a normal key. Kept in `quill-usage.json` next to `quill.json` (numbers only:
//! never a question, an answer or a model's reply). Every chat request of the app goes through [`Counting`]
//! (answers, summaries, memory, meetings), built by each app; an answer also adds its own total to
//! the turn ([`TurnTally`]), stored with the conversation, for the chat's corner.
//!
//! When a provider does not report its tokens (a local server without usage in its stream), they are estimated from
//! the characters (`crate::budget`), and the day says so. Copilot reports no tokens: only its cost, if any.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use folio_i18n::tr;
use folio_llm::{CancelToken, ChatDone, ChatEvent, ChatProvider, ChatRequest, Egress, LlmError, ProviderKind};
use serde_json::{Value, json};

const FILE: &str = "quill-usage.json";
/// Days kept (a little over a year: «este mes» and the last months).
const KEEP_DAYS: i64 = 400;

/// Tokens and cost of one request, of a turn or of a day.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    pub sent: u64,
    pub received: u64,
    /// Cost per currency as the provider said it (`"credits"`, `"USD"`…), summed.
    pub cost: BTreeMap<String, f64>,
    /// Some tokens were estimated (the provider did not say them).
    pub estimated: bool,
    /// Some requests reported nothing at all (GitHub Copilot without a `usage_update` cost).
    pub unreported: bool,
    /// The cost is Folio's estimate (tokens × the price the provider publishes, `prices`), not the provider's word.
    pub cost_estimated: bool,
    /// Some requests with a key could not be priced (the price page was not read): the cost is short of them.
    pub unpriced: bool,
}

impl Tally {
    pub fn add(&mut self, o: &Tally) {
        self.sent += o.sent;
        self.received += o.received;
        for (c, a) in &o.cost {
            *self.cost.entry(c.clone()).or_default() += a;
        }
        self.estimated |= o.estimated;
        self.unreported |= o.unreported;
        self.cost_estimated |= o.cost_estimated;
        self.unpriced |= o.unpriced;
    }

    pub fn tokens(&self) -> u64 {
        self.sent + self.received
    }

    pub fn is_empty(&self) -> bool {
        self.sent == 0 && self.received == 0 && self.cost.is_empty() && !self.unreported
    }

    pub fn to_json(&self) -> Value {
        let mut v = json!({ "in": self.sent, "out": self.received });
        if !self.cost.is_empty() {
            v["cost"] = json!(self.cost);
        }
        if self.estimated {
            v["est"] = json!(true);
        }
        if self.unreported {
            v["none"] = json!(true);
        }
        if self.cost_estimated {
            v["costEst"] = json!(true);
        }
        if self.unpriced {
            v["unpriced"] = json!(true);
        }
        v
    }

    pub fn from_json(v: &Value) -> Self {
        Tally {
            sent: v.get("in").and_then(Value::as_u64).unwrap_or(0),
            received: v.get("out").and_then(Value::as_u64).unwrap_or(0),
            cost: v.get("cost").and_then(Value::as_object).map(|m| m.iter().filter_map(|(k, a)| Some((k.clone(), a.as_f64()?))).collect()).unwrap_or_default(),
            estimated: v.get("est").and_then(Value::as_bool).unwrap_or(false),
            unreported: v.get("none").and_then(Value::as_bool).unwrap_or(false),
            cost_estimated: v.get("costEst").and_then(Value::as_bool).unwrap_or(false),
            unpriced: v.get("unpriced").and_then(Value::as_bool).unwrap_or(false),
        }
    }
}

/// A money amount the way people read it: two decimals, more when it is under a cent («0,0042»).
fn money(a: f64) -> String {
    folio_i18n::decimal(a, if a > 0. && a < 0.01 { 4 } else { 2 })
}

/// A cost said the way people read it: «3 créditos», «0,45 USD»; an estimate in dollars also in euros with the
/// day's ECB rate, «≈ 0,45 US$ · 0,42 €».
pub fn cost_text(t: &Tally) -> Option<String> {
    cost_label_with(&t.cost, t.cost_estimated, crate::prices::usd_per_eur())
}

/// [`cost_text`] in one currency, for the chat's corner: an estimate only in euros («≈ 0,42 €»), or in dollars
/// while the day's rate is not known.
pub fn cost_short(t: &Tally) -> Option<String> {
    match (t.cost_estimated, t.cost.get("USD"), crate::prices::usd_per_eur().filter(|r| *r > 0.)) {
        (true, Some(usd), Some(r)) => Some(tr!("quillset-usage-approx-eur", eur = money(usd / r))),
        _ => cost_text(t),
    }
}

fn cost_label_with(cost: &BTreeMap<String, f64>, estimated: bool, usd_per_eur: Option<f64>) -> Option<String> {
    let parts: Vec<String> = cost
        .iter()
        .map(|(c, a)| {
            let n = if (a.fract()).abs() < 1e-9 { format!("{a:.0}") } else { money(*a) };
            match c.to_ascii_lowercase().as_str() {
                "credits" | "credit" => tr!("quillset-usage-credits", count = if (*a - 1.).abs() < 1e-9 { 1 } else { 2 }, n = n.as_str()),
                "usd" if estimated => match usd_per_eur.filter(|r| *r > 0.) {
                    Some(r) => tr!("quillset-usage-approx-both", usd = money(*a), eur = money(a / r)),
                    None => tr!("quillset-usage-approx-usd", usd = money(*a)),
                },
                _ => format!("{n} {c}"),
            }
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join(" + "))
}

// ------------------------------------------------------------------ the store

#[derive(Default)]
struct Store {
    dir: Option<PathBuf>,
    /// connection id → day (days since 1970, local) → tally
    days: BTreeMap<String, BTreeMap<i64, Tally>>,
    /// connection id → the month (its first day) whose soft limit was already warned about
    warned: BTreeMap<String, i64>,
    loaded: bool,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

fn with_store<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    let mut g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Store::default))
}

static TODAY: OnceLock<fn() -> i64> = OnceLock::new();

/// The day it is where the person is (days since 1970).
fn today_here() -> i64 {
    TODAY.get().map_or_else(|| (web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) / 86_400) as i64, |f| f())
}

/// Where the counts live (the data folder, next to `quill.json`). Called once when the preferences load. `today`: the
/// day it is where the person is.
pub fn init(dir: &Path, today: fn() -> i64) {
    let _ = TODAY.set(today);
    with_store(|s| {
        s.dir = Some(dir.to_path_buf());
        (s.days, s.warned) = read(dir);
        s.loaded = true;
    });
}

type Days = BTreeMap<String, BTreeMap<i64, Tally>>;

fn read(dir: &Path) -> (Days, BTreeMap<String, i64>) {
    let Ok(bytes) = folio_store::fs::read(dir.join(FILE)) else { return Default::default() };
    let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
        folio_log::warn("quill: usage file unreadable", &[("bytes", bytes.len().into())]);
        return Default::default();
    };
    let warned = v.get("warned").and_then(Value::as_object).map(|m| m.iter().filter_map(|(k, d)| Some((k.clone(), d.as_i64()?))).collect()).unwrap_or_default();
    let mut out = BTreeMap::new();
    for (conn, days) in v.get("connections").and_then(Value::as_object).into_iter().flatten() {
        let mut m = BTreeMap::new();
        for (day, t) in days.as_object().into_iter().flatten() {
            if let Ok(d) = day.parse::<i64>() {
                m.insert(d, Tally::from_json(t));
            }
        }
        out.insert(conn.clone(), m);
    }
    (out, warned)
}

fn write(s: &Store) {
    let Some(dir) = &s.dir else { return };
    let conns: serde_json::Map<String, Value> =
        s.days.iter().map(|(c, days)| (c.clone(), Value::Object(days.iter().map(|(d, t)| (d.to_string(), t.to_json())).collect()))).collect();
    let v = json!({ "version": 1, "connections": conns, "warned": s.warned });
    let tmp = dir.join(format!("{FILE}.tmp"));
    let res = folio_store::fs::create_dir_all(dir).and_then(|_| folio_store::fs::write(&tmp, serde_json::to_vec(&v).unwrap_or_default())).and_then(|_| folio_store::fs::rename(&tmp, dir.join(FILE)));
    if let Err(e) = res {
        folio_log::warn("quill: usage file not written", &[("why", folio_log::err(&e))]);
    }
}

/// Add one request's tally to the connection's day (and write the file).
pub fn record(connection: &str, day: i64, t: &Tally) {
    if connection.is_empty() || t.is_empty() {
        return;
    }
    with_store(|s| {
        s.days.entry(connection.to_string()).or_default().entry(day).or_default().add(t);
        for days in s.days.values_mut() {
            days.retain(|d, _| *d > day - KEEP_DAYS);
        }
        write(s);
    });
}

/// A connection's tally over `[from, to]` (days, inclusive).
pub fn between(connection: &str, from: i64, to: i64) -> Tally {
    with_store(|s| {
        let mut t = Tally::default();
        if let Some(days) = s.days.get(connection) {
            for (_, d) in days.range(from..=to) {
                t.add(d);
            }
        }
        t
    })
}

/// Today's tally of a connection.
pub fn today(connection: &str) -> Tally {
    let d = today_here();
    between(connection, d, d)
}

/// This calendar month's tally of a connection (local dates).
pub fn this_month(connection: &str) -> Tally {
    let d = today_here();
    between(connection, month_start(d), d)
}

/// The first day of `day`'s month (days since 1970).
pub fn month_start(day: i64) -> i64 {
    let (_, _, d) = folio_store::queries::civil_from_days(day);
    day - (d as i64 - 1)
}

/// The connection passed its soft limit this month and it was not said yet: its month's tokens (and it is marked
/// as said, once a month).
pub fn limit_passed(connection: &str, limit: u64) -> Option<u64> {
    if limit == 0 {
        return None;
    }
    let today = today_here();
    let month = month_start(today);
    let used = between(connection, month, today).tokens();
    with_store(|s| {
        if used < limit || s.warned.get(connection) == Some(&month) {
            return None;
        }
        s.warned.insert(connection.to_string(), month);
        write(s);
        Some(used)
    })
}

// ------------------------------------------------------------------ counting

/// What one request cost, from what the provider said (or estimated).
fn tally_of(kind: ProviderKind, model: &str, req: &ChatRequest, done: &ChatDone, answer_chars: usize) -> Tally {
    if kind == ProviderKind::Copilot {
        // Copilot says no tokens; its cost, when its `usage_update` brings one
        return match folio_llm::acp::take_session_cost(model) {
            Some((amount, currency)) => Tally { cost: BTreeMap::from([(if currency.is_empty() { "credits".to_string() } else { currency }, amount)]), ..Default::default() },
            None => Tally { unreported: true, ..Default::default() },
        };
    }
    let mut t = match done.usage {
        Some(u) => Tally { sent: u.prompt_tokens as u64, received: u.completion_tokens as u64, ..Default::default() },
        None => {
            let sent_chars: usize = req.messages.iter().map(|m| m.content.chars().count()).sum();
            Tally { sent: crate::budget::tokens_chars(sent_chars) as u64, received: crate::budget::tokens_chars(answer_chars) as u64, estimated: true, ..Default::default() }
        }
    };
    if crate::prices::priced(kind) {
        match crate::prices::estimate(kind, model, t.sent, t.received) {
            Some(usd) => {
                t.cost.insert("USD".into(), usd);
                t.cost_estimated = true;
            }
            None => t.unpriced = true,
        }
    }
    t
}

/// Wraps every provider the app builds: each request's tokens go to the connection's day.
pub struct Counting {
    inner: Box<dyn ChatProvider>,
    connection: String,
    base_url: String,
    /// The turn it was built for.
    turn: Option<Arc<Mutex<Tally>>>,
}

impl Counting {
    pub fn wrap(inner: Box<dyn ChatProvider>, connection: &str, base_url: &str) -> Box<dyn ChatProvider> {
        Box::new(Counting { inner, connection: connection.to_string(), base_url: base_url.to_string(), turn: TURN.take() })
    }
}

impl ChatProvider for Counting {
    fn kind(&self) -> ProviderKind {
        self.inner.kind()
    }
    fn egress(&self) -> Egress {
        self.inner.egress()
    }
    fn model(&self) -> &str {
        self.inner.model()
    }
    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        folio_llm::now(self.list_models_later())
    }
    fn list_models_later(&self) -> folio_llm::Later<'_, Vec<String>> {
        self.inner.list_models_later()
    }
    fn model_context_max(&self) -> Result<Option<u32>, LlmError> {
        folio_llm::now(self.model_context_max_later())
    }
    fn model_context_max_later(&self) -> folio_llm::Later<'_, Option<u32>> {
        self.inner.model_context_max_later()
    }
    fn answered_by(&self) -> Option<String> {
        self.inner.answered_by()
    }
    fn chat(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        folio_llm::now(self.chat_later(req, cancel, on_event))
    }
    fn chat_later<'a>(&'a self, req: &'a ChatRequest, cancel: &'a CancelToken, on_event: &'a mut dyn FnMut(ChatEvent)) -> folio_llm::Later<'a, ChatDone> {
        Box::pin(async move {
            let mut chars = 0usize;
            // the price page is read while the answer comes
            crate::prices::warm(self.inner.kind(), self.inner.model(), &self.base_url);
            let r = self.inner.chat_later(req, cancel, &mut |ev| {
                if let ChatEvent::Token(t) = &ev {
                    chars += t.chars().count();
                }
                on_event(ev)
            }).await;
            if let Ok(done) = &r {
                let chars = chars + done.tool_calls.iter().map(|c| c.raw.chars().count()).sum::<usize>();
                let t = tally_of(self.inner.kind(), self.inner.model(), req, done, chars);
                record(&self.connection, today_here(), &t);
                if let Some(acc) = &self.turn {
                    acc.lock().unwrap_or_else(|e| e.into_inner()).add(&t);
                }
            }
            r
        })
    }
}

thread_local! {
    /// The turn that begins on this thread: the next provider built here is its (see [`TurnTally`]).
    static TURN: std::cell::RefCell<Option<Arc<Mutex<Tally>>>> = const { std::cell::RefCell::new(None) };
}

/// Every request of the provider built right after this also adds to the turn's tally (compaction, tool rounds and
/// the answer). Several turns may go on at once on a browser's only thread, each with its provider.
pub struct TurnTally {
    acc: Arc<Mutex<Tally>>,
}

impl TurnTally {
    pub fn start() -> Self {
        let acc = Arc::new(Mutex::new(Tally::default()));
        TURN.with(|t| *t.borrow_mut() = Some(acc.clone()));
        TurnTally { acc }
    }

    pub fn total(&self) -> Tally {
        self.acc.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Drop for TurnTally {
    fn drop(&mut self) {
        TURN.with(|t| *t.borrow_mut() = None);
    }
}

// ------------------------------------------------------------------ where to see the bill

/// The provider's own page with the spend or the usage (opened by «Ver gasto en …»).
pub fn console_url(kind: ProviderKind) -> Option<&'static str> {
    Some(match kind {
        ProviderKind::OpenAi => "https://platform.openai.com/usage",
        ProviderKind::Anthropic => "https://platform.claude.com/usage",
        ProviderKind::Gemini => "https://aistudio.google.com/usage",
        ProviderKind::Mistral => "https://admin.mistral.ai/organization/usage",
        ProviderKind::DeepSeek => "https://platform.deepseek.com/usage",
        ProviderKind::Copilot => "https://github.com/settings/billing",
        _ => return None,
    })
}

/// «1.200.000», as numbers are written here.
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(folio_i18n::pick('.', ','));
        }
        out.push(c);
    }
    out
}

/// The provider as the «Ver gasto en …» button says it.
pub fn provider_short(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::OpenAi => "OpenAI",
        ProviderKind::Anthropic => "Claude",
        ProviderKind::Gemini => "Gemini",
        ProviderKind::Mistral => "Mistral",
        ProviderKind::Meta => "Meta",
        ProviderKind::DeepSeek => "DeepSeek",
        ProviderKind::Copilot => "GitHub",
        k => k.label(),
    }
}

/// Whose bill Folio's count is not: «Anthropic», «Google»…
fn bill_of(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::OpenAi => "OpenAI",
        ProviderKind::Anthropic => "Anthropic",
        ProviderKind::Gemini => "Google",
        ProviderKind::Mistral => "Mistral AI",
        ProviderKind::Meta => "Meta",
        ProviderKind::DeepSeek => "DeepSeek",
        ProviderKind::Copilot => "GitHub",
        _ => "",
    }
}

/// How the estimated cost was made, or why there is none, for a connection with the user's key.
pub fn price_note(t: &Tally, kind: ProviderKind) -> Option<String> {
    let who = match kind {
        ProviderKind::Anthropic => "Anthropic",
        ProviderKind::Gemini => "Google",
        k => provider_short(k),
    };
    if t.cost_estimated {
        let eur = if crate::prices::usd_per_eur().is_some() { tr!("quillset-usageset-price-eur") } else { String::new() };
        let short = if t.unpriced { tr!("quillset-usageset-price-short") } else { String::new() };
        Some(tr!("quillset-usageset-price-note", who = who, eur = eur.as_str(), short = short.as_str()))
    } else if t.unpriced && t.tokens() > 0 {
        Some(tr!("quillset-usageset-no-estimate", who = who))
    } else {
        None
    }
}

/// «Cuenta de Folio en este equipo; no es la factura de Anthropic.»
pub fn bill_note(kind: ProviderKind) -> String {
    if !kind.is_cloud() {
        return tr!("quillset-usageset-bill-nobody");
    }
    match bill_of(kind) {
        "" => tr!("quillset-usageset-bill-provider"),
        who => tr!("quillset-usageset-bill-who", who = who),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tallies_add_and_round_trip() {
        let mut a = Tally { sent: 10, received: 5, ..Default::default() };
        a.add(&Tally { sent: 1, received: 2, cost: BTreeMap::from([("credits".into(), 1.0)]), estimated: true, ..Default::default() });
        a.add(&Tally { cost: BTreeMap::from([("credits".into(), 2.0)]), ..Default::default() });
        assert_eq!((a.sent, a.received, a.tokens()), (11, 7, 18));
        assert_eq!(a.cost["credits"], 3.0);
        assert!(a.estimated);
        assert_eq!(Tally::from_json(&a.to_json()), a);
        assert_eq!(cost_label_with(&a.cost, false, None).unwrap(), "3 créditos");
        assert_eq!(cost_label_with(&BTreeMap::from([("credits".into(), 1.0)]), false, None).unwrap(), "1 crédito");
        assert_eq!(cost_label_with(&BTreeMap::from([("USD".into(), 0.45)]), false, None).unwrap(), "0,45 USD");
        assert!(cost_label_with(&BTreeMap::new(), false, None).is_none());
    }

    #[test]
    fn days_are_kept_per_connection_and_month() {
        let dir = std::env::temp_dir().join(format!("folio-usage-{}", std::process::id()));
        let _ = folio_store::fs::remove_dir_all(&dir);
        init(&dir, || 20_437);
        let d = 20_437; // 2025-12-15
        assert_eq!(month_start(d), 20_423);
        record("a", d, &Tally { sent: 100, received: 10, ..Default::default() });
        record("a", d - 1, &Tally { sent: 1, received: 1, ..Default::default() });
        record("a", d - 20, &Tally { sent: 1000, ..Default::default() });
        record("b", d, &Tally { sent: 7, ..Default::default() });
        assert_eq!(between("a", d, d).tokens(), 110);
        assert_eq!(between("a", month_start(d), d).tokens(), 112);
        assert_eq!(between("b", d, d).sent, 7);
        // read back from the file
        init(&dir, || 20_437);
        assert_eq!(between("a", d - 30, d).tokens(), 1112);
        let today = today_here();
        record("c", today, &Tally { sent: 150, ..Default::default() });
        assert_eq!(limit_passed("c", 200), None);
        assert_eq!(limit_passed("c", 100), Some(150));
        assert_eq!(limit_passed("c", 100), None, "once a month");
        let _ = folio_store::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod cost_tests {
    use super::*;

    #[test]
    fn estimated_dollars_also_in_euros() {
        let usd = BTreeMap::from([("USD".to_string(), 0.4512)]);
        assert_eq!(cost_label_with(&usd, true, Some(1.0733)).unwrap(), "≈ 0,45 US$ · 0,42 €");
        assert_eq!(cost_label_with(&usd, true, None).unwrap(), "≈ 0,45 US$");
        assert_eq!(cost_label_with(&BTreeMap::from([("USD".to_string(), 0.0042)]), true, None).unwrap(), "≈ 0,0042 US$");
        assert_eq!(cost_label_with(&BTreeMap::from([("credits".to_string(), 3.)]), false, None).unwrap(), "3 créditos");
        let mut t = Tally { sent: 10, cost: usd, cost_estimated: true, ..Default::default() };
        assert_eq!(Tally::from_json(&t.to_json()), t);
        t.unpriced = true;
        assert_eq!(Tally::from_json(&t.to_json()), t);
    }
}
