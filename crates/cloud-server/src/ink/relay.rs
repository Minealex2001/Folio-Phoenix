//! What Folio talks to: `GET /ink` (what there is, and what is left) and `POST /ink/ask` (a question, and its answer as
//! it is written). Both ends are sealed ([`folio_cloud_proto::ink`]).
//!
//! The answer goes as `text/event-stream`, one sealed piece in each `data:`: it is what tunnels and proxies let
//! through without keeping it to themselves, and a line every now and then tells them that it is still alive.
//!
//! Another provider is tried only while nothing has been written: an answer is of one of them.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::crypto::{b64url, hex};
use folio_cloud_proto::ink::{Answer, Ask, AskCall, AskMsg, DROP, Done, InkInfo, InkModel, InkProvider, InkTool, No, PICTURE, Piece, VOICE, Who};
use folio_cloud_proto::wire;
use folio_llm::{AnthropicProvider, CancelToken, ChatDone, ChatEvent, ChatProvider, ChatRequest, ErrorKind, GeminiProvider, ImagePart, LlmError, Message, OllamaNative, OpenAiCompat, ProviderConfig, ProviderKind, Role, ToolCall, ToolSpec};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use zeroize::Zeroizing;

use super::balance::{Live, Wants, key_id, route_id};
use super::{Provider, Route, Setup, Took, pair};
use crate::App;
use crate::admin::db::DAY_MS;
use crate::db::now_ms;
use crate::http::{Res, auth, cbor, plain};

/// A question with everything it carries, pictures too.
pub(crate) const MAX_ASK: usize = 24 << 20;
/// At once, each account and all of them.
const EACH: u32 = 3;
const ALL: u32 = 100;
/// The longest an answer may take, and how long a provider may say nothing.
const WHOLE: Duration = Duration::from_secs(600);
const SILENT: Duration = Duration::from_secs(120);
const ALIVE: Duration = Duration::from_secs(15);
/// Words go together for this long: fewer pieces, and their pace tells less.
const TOGETHER: Duration = Duration::from_millis(50);
/// The longest answer, and the shortest worth beginning.
const MOST_OUT: u32 = 16_000;
const LEAST_OUT: i64 = 200;
/// What a picture may count for, in tokens.
const SEEN: u64 = 1600;

pub(super) fn live(app: &App) -> MutexGuard<'_, Live> {
    app.ink.lock().unwrap_or_else(|e| e.into_inner())
}

pub async fn info(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = auth(&app, &headers).await?.account;
    let own = app.is_own();
    let a = app.clone();
    let v = app
        .db(move |db| {
            let s = db.ink_setup()?;
            if !s.on {
                return Ok(InkInfo::default());
            }
            let by = |m: &super::Model| -> Vec<String> { m.routes.iter().filter_map(|r| s.provider(&r.provider).filter(|p| p.ready()).map(Provider::seal)).collect() };
            let models: Vec<InkModel> = s
                .models
                .iter()
                .map(|m| {
                    let mut by = by(m);
                    by.sort();
                    by.dedup();
                    InkModel { id: m.id.clone(), name_es: m.name.es.clone(), name_en: m.name.en.clone(), about_es: m.about.es.clone(), about_en: m.about.en.clone(), sees: m.sees, context: m.context, by }
                })
                .filter(|m| !m.by.is_empty())
                .collect();
            let tool = |id: &str| {
                let m = s.tool(id)?;
                let mut by = by(m);
                by.sort();
                by.dedup();
                (!by.is_empty()).then(|| InkTool { by, each: m.routes.iter().map(|r| r.each).max().unwrap_or(0) })
            };
            let (voice, picture) = (tool(VOICE), tool(PICTURE));
            let providers = s
                .providers
                .iter()
                .filter(|p| models.iter().map(|m| &m.by).chain([&voice, &picture].into_iter().flatten().map(|t| &t.by)).any(|by| by.contains(&p.seal())))
                .map(|p| InkProvider { seal: p.seal(), name: p.name.clone(), place: p.place, keeps_nothing: p.keeps_nothing })
                .collect();
            let ink = if own { None } else { Some(folio_cloud_proto::ink::Ink { page: crate::billing::page(&a, db)?, ..db.ink_of(who)? }) };
            let left_today = match s.day.filter(|_| own) {
                Some(d) => Some(d.saturating_sub(db.ink_since(who, now_ms() - DAY_MS)?.1)),
                None => None,
            };
            Ok(InkInfo { key: pair(&a.setup)?.public().to_vec(), models, providers, ink, left_today, used: db.ink_used(who)?, voice, picture })
        })
        .await?;
    Ok(cbor(wire::encode(&v)))
}

/// What an account is asking at once; it counts until it is dropped.
struct Seat {
    app: Arc<App>,
    who: Uuid,
}

impl Seat {
    fn take(app: &Arc<App>, who: Uuid) -> Option<Seat> {
        let mut l = live(app);
        if l.now.values().sum::<u32>() >= ALL || l.now.get(&who).is_some_and(|n| *n >= EACH) {
            return None;
        }
        *l.now.entry(who).or_default() += 1;
        Some(Seat { app: app.clone(), who })
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut l = live(&self.app);
        if let Some(n) = l.now.get_mut(&self.who) {
            *n -= 1;
            if *n == 0 {
                l.now.remove(&self.who);
            }
        }
    }
}

pub async fn ask(State(app): State<Arc<App>>, headers: HeaderMap, b: Bytes) -> Res {
    let who = auth(&app, &headers).await?.account;
    let ask = pair(&app.setup)?;
    // It cannot be answered: there is nothing to seal the answer to.
    let ask = Ask::open(&ask, who, &b).map_err(|_| plain(StatusCode::BAD_REQUEST, "it does not open"))?;
    // Another copy of the same question is not another question.
    let id = Sha256::digest(&b)[..16].to_vec();
    let (tx, rx) = mpsc::channel::<Vec<u8>>(64);
    let mut out = Out { answer: ask.answer(), tx: tx.clone() };
    let Some(seat) = Seat::take(&app, who) else {
        out.say(&Piece::No(No::Many)).await;
        drop((out, tx));
        return Ok(stream(rx));
    };
    let stop = CancelToken::new();
    let late = Arc::new(AtomicBool::new(false));
    // Let go of when the answer ends: until nobody holds `tx`, neither does what is being sent.
    let (writing, ended) = tokio::sync::oneshot::channel::<()>();
    {
        // Who asked left, or it is taking too long: the provider is told to stop.
        let (stop, late) = (stop.clone(), late.clone());
        tokio::spawn(async move {
            tokio::select! {
                _ = ended => return,
                _ = tx.closed() => {}
                _ = tokio::time::sleep(WHOLE) => late.store(true, Ordering::SeqCst),
            }
            stop.cancel();
        });
    }
    tokio::task::spawn_blocking(move || {
        let app = seat.app.clone();
        let went = match &ask.task {
            Some(t) => super::media::answer(&app, who, &id, &ask, t, &mut out, &stop, &late),
            None => answer(&app, who, &id, &ask, &mut out, &stop),
        };
        let last = match went {
            Ok(d) => Piece::Done(d),
            Err(e) => match e.downcast::<Say>() {
                Ok(n) => Piece::No(if n.0 == No::Cut || late.load(Ordering::SeqCst) { No::Cut } else { n.0 }),
                Err(e) => {
                    folio_log::error("ink: could not answer", &[("error", folio_log::err(&e))]);
                    Piece::No(No::Busy)
                }
            },
        };
        out.say_now(&last);
        drop((seat, writing));
    });
    Ok(stream(rx))
}

fn stream(rx: mpsc::Receiver<Vec<u8>>) -> Response {
    let s = futures_util::stream::unfold(rx, |mut rx| async move {
        let line = match tokio::time::timeout(ALIVE, rx.recv()).await {
            Err(_) => ":\n\n".to_string(),
            Ok(Some(p)) => format!("data: {}\n\n", b64url(&p)),
            Ok(None) => return None,
        };
        Some((Ok::<_, std::convert::Infallible>(Bytes::from(line)), rx))
    });
    let mut r = Body::from_stream(s).into_response();
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // nginx keeps an answer to itself until it is whole, unless told.
    h.insert("x-accel-buffering", HeaderValue::from_static("no"));
    r
}

pub(super) struct Out {
    answer: Answer,
    tx: mpsc::Sender<Vec<u8>>,
}

impl Out {
    async fn say(&mut self, p: &Piece) {
        let b = self.answer.seal(p);
        let _ = self.tx.send(b).await;
    }

    /// From a thread that may wait. `false`: nobody listens any more.
    pub(super) fn say_now(&mut self, p: &Piece) -> bool {
        let b = self.answer.seal(p);
        self.tx.blocking_send(b).is_ok()
    }
}

#[derive(Debug)]
struct Say(No);

impl std::fmt::Display for Say {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.0)
    }
}

impl std::error::Error for Say {}

pub(super) fn no<T>(n: No) -> anyhow::Result<T> {
    Err(anyhow::Error::new(Say(n)))
}

/// About how many tokens it is: rather more than less.
fn weigh(a: &Ask) -> u64 {
    let of = |m: &AskMsg| m.text.len() + m.calls.iter().map(|c| c.name.len() + c.args.len()).sum::<usize>() + 12;
    let text = a.messages.iter().map(of).sum::<usize>() + a.tools.iter().map(|t| t.name.len() + t.about.len() + t.params.len() + 12).sum::<usize>();
    (text / 3) as u64 + a.messages.iter().map(|m| m.pictures.len() as u64).sum::<u64>() * SEEN
}

fn request(a: &Ask, max: u32) -> anyhow::Result<ChatRequest> {
    let json = |s: &str| serde_json::from_str::<serde_json::Value>(s);
    let messages = a
        .messages
        .iter()
        .map(|m| Message {
            role: match m.who {
                Who::System => Role::System,
                Who::User => Role::User,
                Who::Assistant => Role::Assistant,
                Who::Tool => Role::Tool,
            },
            content: m.text.clone(),
            tool_calls: m
                .calls
                .iter()
                .map(|c| {
                    let v = json(&c.args).ok();
                    ToolCall { id: c.id.clone(), name: c.name.clone(), valid_json: v.is_some(), arguments: v.unwrap_or_default(), raw: c.args.clone() }
                })
                .collect(),
            tool_call_id: m.answers.clone(),
            images: m.pictures.iter().map(|p| ImagePart::new(p.mime.clone(), p.data.clone())).collect(),
        })
        .collect();
    let tools = a.tools.iter().map(|t| Ok(ToolSpec { name: t.name.clone(), description: t.about.clone(), parameters: json(&t.params)? })).collect::<Result<_, serde_json::Error>>();
    let Ok(tools) = tools else { return no(No::Bad) };
    let temperature = if a.temperature.is_finite() { a.temperature.clamp(0.0, 2.0) } else { 0.2 };
    Ok(ChatRequest { messages, max_tokens: max, temperature, tools, ..Default::default() })
}

/// Without the wrapper that logs: what a provider says when it refuses may repeat the question.
pub(super) fn client(p: &Provider, model: &str, key: Option<Zeroizing<String>>, timeout: Duration) -> Option<Box<dyn ChatProvider>> {
    let kind = p.kind()?;
    let cfg = ProviderConfig { kind, base_url: p.url().into(), model: model.into(), api_key: key, timeout };
    Some(match kind {
        ProviderKind::Anthropic => Box::new(AnthropicProvider::new(cfg)),
        ProviderKind::Gemini => Box::new(GeminiProvider::new(cfg)),
        ProviderKind::Ollama => Box::new(OllamaNative::new(cfg)),
        _ => Box::new(OpenAiCompat::new(cfg)),
    })
}

/// Of what a provider said, only its number.
pub(super) fn status_of(e: &LlmError) -> u64 {
    e.detail.as_deref().and_then(|d| d.strip_prefix("HTTP ")).and_then(|d| d.split(' ').next()).and_then(|n| n.parse().ok()).unwrap_or(0)
}

fn answer(app: &Arc<App>, who: Uuid, id: &[u8], a: &Ask, out: &mut Out, stop: &CancelToken) -> anyhow::Result<Done> {
    let count = !app.is_own();
    let lock = || app.db.lock().unwrap_or_else(|e| e.into_inner());
    if a.talk.len() > 100 || a.messages.is_empty() {
        return no(No::Bad);
    }
    let weight = weigh(a);
    let (max, near) = {
        let db = lock();
        let s: Setup = db.ink_setup()?;
        let Some(m) = s.model(&a.model).filter(|_| s.on).cloned() else { return no(No::Model) };
        if m.context > 0 && weight > u64::from(m.context) {
            return no(No::Long);
        }
        let spent = db.ink_spent()?;
        let (day, answers) = db.ink_since(who, now_ms() - DAY_MS)?;
        if s.day.is_some_and(|d| if count { day >= i64::from(d) * DROP } else { answers >= d }) {
            return no(No::Today);
        }
        let near: Vec<(Provider, Route)> = match live(app).order(&s, &m, &Wants { talk: &a.talk, eu: a.eu, allow: &a.allow, spent: &spent }, Instant::now()) {
            Ok(v) => v.into_iter().map(|(p, r)| (p.clone(), r.clone())).collect(),
            Err(n) => return no(n),
        };
        // The most it may cost, whoever answers.
        let most = |out: i64| near.iter().map(|(_, r)| r.cost(weight, 0, out.max(0) as u64)).max().unwrap_or(0);
        let mut max = i64::from(a.max_tokens.clamp(1, MOST_OUT));
        if count {
            let ink = db.ink_of(who)?;
            let left = ink.month_left + ink.bought;
            if most(max) > left {
                // A shorter answer, if there is ink for one.
                let price = near.iter().map(|(_, r)| r.price_out).max().unwrap_or(0).max(1);
                max = max.min((left - most(0)).max(0).saturating_mul(1_000_000) / price);
                if max < LEAST_OUT.min(i64::from(a.max_tokens)) || left <= 0 {
                    return no(No::Ink);
                }
            }
        }
        let hold = most(max);
        if s.cap.is_some_and(|c| spent.iter().map(|x| x.1).sum::<i64>() + hold > c * 10_000) {
            folio_log::warn("ink: the month's limit is reached", &[]);
            return no(No::Busy);
        }
        if !db.ink_begin(id, who, &a.model, &near[0].0.id, hold)? {
            return no(No::Bad);
        }
        (max as u32, near)
    };
    let end = |t: Option<&Took>| lock().ink_end(id, who, t, count);
    let (d, t) = match ask_each(app, a, max, weight, &near, out, stop) {
        Ok(x) => x,
        // What was written before it was stopped was paid to the provider.
        Err((n, t)) => {
            end(t.as_ref())?;
            return no(n);
        }
    };
    end(Some(&t))?;
    let mut d = d;
    if count {
        let ink = lock().ink_of(who)?;
        d.left = Some(ink.month_left + ink.bought);
    }
    folio_log::info("ink: answered", &[("model", folio_log::text(&a.model)), ("provider", folio_log::text(&t.provider)), ("tokens_in", t.tokens_in.into()), ("tokens_out", t.tokens_out.into())]);
    Ok(d)
}

type Went = Result<(Done, Took), (No, Option<Took>)>;

fn ask_each(app: &App, a: &Ask, max: u32, weight: u64, near: &[(Provider, Route)], out: &mut Out, stop: &CancelToken) -> Went {
    let mut req = request(a, max).map_err(|_| (No::Bad, None))?;
    let (mut why, begun) = (No::Busy, Instant::now());
    for (p, r) in near {
        // It must not find out that it is the same person in two places: the key is of this conversation and of it alone.
        req.cache_key = (!a.talk.is_empty()).then(|| hex(&Sha256::digest(format!("{}\0{}", a.talk, p.id).as_bytes())[..16]));
        for (kid, secret) in secrets(app, p) {
            if stop.is_cancelled() {
                return Err((No::Cut, None));
            }
            let Some(c) = client(p, &r.model, secret, SILENT) else { continue };
            let mut w = Written::new(out, stop);
            let went = c.chat(&req, stop, &mut |e| w.on(e));
            w.flush();
            let wrote = w.bytes;
            match went {
                Ok(d) => {
                    live(app).worked(&a.talk, &route_id(r), kid.as_deref(), Instant::now());
                    return Ok(whole(p, r, d, weight, wrote));
                }
                Err(e) if wrote > 0 => {
                    let left = e.kind == ErrorKind::Cancelled;
                    if !left {
                        folio_log::warn("ink: an answer was cut", &[("provider", folio_log::text(&p.id)), ("kind", folio_log::text(format!("{:?}", e.kind)))]);
                        live(app).failed(&route_id(r), Instant::now());
                    }
                    // Whoever stops it has what was written; one that breaks takes nothing.
                    return Err((No::Cut, left.then(|| took(p, r, weight, 0, wrote / 3 + 1))));
                }
                Err(e) => match refused(app, p, r, kid.as_deref(), &e, begun) {
                    Next::Key => {}
                    Next::Provider(n) => {
                        why = n.unwrap_or(why);
                        break;
                    }
                    Next::Stop => return Err((No::Cut, None)),
                },
            }
        }
    }
    Err((why, None))
}

/// A key's id, to say how it went, and the key. Neither: that provider takes none.
type Opened = (Option<String>, Option<Zeroizing<String>>);

/// The provider's keys, opened, in the order they are to be used.
pub(super) fn secrets(app: &App, p: &Provider) -> Vec<Opened> {
    if p.keys.is_empty() {
        return vec![(None, None)];
    }
    let keys: Vec<super::Key> = live(app).keys(p, Instant::now()).into_iter().cloned().collect();
    keys.into_iter()
        .filter_map(|k| {
            let id = key_id(&p.id, &k.id);
            match k.open(&app.setup, &p.id) {
                Some(s) => Some((Some(id), Some(s))),
                None => {
                    folio_log::error("ink: a key does not open with this server's secret", &[("provider", folio_log::text(&p.id))]);
                    live(app).failed(&id, Instant::now());
                    None
                }
            }
        })
        .collect()
}

/// Who is asked after one that did not answer.
pub(super) enum Next {
    /// The same one with another key.
    Key,
    /// Another one; and what to say if there is none.
    Provider(Option<No>),
    Stop,
}

pub(super) fn refused(app: &App, p: &Provider, r: &Route, kid: Option<&str>, e: &LlmError, begun: Instant) -> Next {
    if e.kind == ErrorKind::Cancelled {
        return Next::Stop;
    }
    folio_log::warn(
        "ink: a provider did not answer",
        &[("provider", folio_log::text(&p.id)), ("model", folio_log::text(&r.model)), ("kind", folio_log::text(format!("{:?}", e.kind))), ("status", status_of(e).into()), ("ms", (begun.elapsed().as_millis() as u64).into())],
    );
    Next::Provider(match (e.kind, kid) {
        // It is the key's: the next one may be good.
        (ErrorKind::Auth | ErrorKind::RateLimit, Some(k)) => {
            live(app).failed(k, Instant::now());
            return Next::Key;
        }
        (ErrorKind::ContextTooLong, _) => Some(No::Long),
        (ErrorKind::ToolsUnsupported, _) => Some(No::Tools),
        (ErrorKind::BadRequest, _) => Some(No::Refused),
        _ => {
            live(app).failed(&route_id(r), Instant::now());
            None
        }
    })
}

pub(super) fn took(p: &Provider, r: &Route, tokens_in: u64, cached: u64, out: u64) -> Took {
    let n = |v: u64| u32::try_from(v).unwrap_or(u32::MAX);
    Took { provider: p.id.clone(), tokens_in: n(tokens_in), cached: n(cached), tokens_out: n(out), cost: r.cost(tokens_in, cached, out) }
}

fn whole(p: &Provider, r: &Route, d: ChatDone, weight: u64, wrote: u64) -> (Done, Took) {
    let t = match d.usage {
        Some(u) => took(p, r, u.prompt_tokens.into(), u.cached_tokens.into(), u.completion_tokens.into()),
        None => took(p, r, weight, 0, wrote / 3 + d.tool_calls.iter().map(|c| c.raw.len() as u64 / 3 + 8).sum::<u64>()),
    };
    let calls = d.tool_calls.into_iter().map(|c| AskCall { id: c.id, name: c.name, args: if c.valid_json { c.arguments.to_string() } else { c.raw } }).collect();
    (Done { by: p.seal(), calls, truncated: d.truncated, tokens_in: t.tokens_in, tokens_out: t.tokens_out, cost: t.cost, left: None }, t)
}

/// What is being written, in handfuls.
struct Written<'a> {
    out: &'a mut Out,
    stop: &'a CancelToken,
    text: String,
    thinking: bool,
    since: Instant,
    bytes: u64,
}

impl<'a> Written<'a> {
    fn new(out: &'a mut Out, stop: &'a CancelToken) -> Written<'a> {
        Written { out, stop, text: String::new(), thinking: false, since: Instant::now(), bytes: 0 }
    }

    fn on(&mut self, e: ChatEvent) {
        let (thinking, t) = match e {
            ChatEvent::Token(t) => (false, t),
            ChatEvent::Reasoning(t) => (true, t),
        };
        if thinking != self.thinking {
            self.flush();
            self.thinking = thinking;
        }
        self.bytes += t.len() as u64;
        self.text.push_str(&t);
        if self.since.elapsed() >= TOGETHER {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if !self.text.is_empty() {
            let t = std::mem::take(&mut self.text);
            if !self.out.say_now(&if self.thinking { Piece::Think(t) } else { Piece::Text(t) }) {
                self.stop.cancel();
            }
        }
        self.since = Instant::now();
    }
}
