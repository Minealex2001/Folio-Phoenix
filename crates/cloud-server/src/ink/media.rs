//! What is not a question ([`Task`]): a recording made into text, and a picture. They go in and out by the same door
//! (`POST /ink/ask`), are asked of whoever may do them as `balance.rs` says, and cost by the minute or by the picture:
//! what it takes is known before it is asked.
//!
//! As with the questions, **nothing of what is heard, said or drawn is kept or logged**.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use folio_cloud_proto::Uuid;
use folio_cloud_proto::ink::{Ask, AskPicture, DROP, Done, DrawShape, HEAR_MOST_MS, HeardBit, No, PICTURE, Piece, Task, VOICE};
use folio_llm::media::{self, DrawRequest, HearRequest, Shape, Voice};
use folio_llm::{CancelToken, LlmError, ProviderConfig};

use super::balance::{Wants, route_id};
use super::relay::{Next, Out, live, no, refused, secrets, took};
use super::{Provider, Route, Took};
use crate::App;
use crate::admin::db::DAY_MS;
use crate::db::now_ms;

/// The longest a provider may be silent: it says nothing until it has finished.
const SILENT: Duration = Duration::from_secs(300);
/// Longest description of a picture, in bytes.
const MOST_WHAT: usize = 32_000;

/// What a minute or a picture of `r` costs, for `ms` of sound (a picture has none).
fn cost(r: &Route, ms: Option<i64>) -> i64 {
    ms.map_or(r.each, |ms| i64::try_from((i128::from(r.each) * i128::from(ms.max(0)) + 59_999) / 60_000).unwrap_or(i64::MAX))
}

pub(super) fn answer(app: &Arc<App>, who: Uuid, id: &[u8], a: &Ask, task: &Task, out: &mut Out, stop: &CancelToken, late: &AtomicBool) -> anyhow::Result<Done> {
    let count = !app.is_own();
    let lock = || app.db.lock().unwrap_or_else(|e| e.into_inner());
    let (name, ms) = match task {
        Task::Hear(h) => {
            let good = |l: &String| (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase());
            let named = |n: &str| !n.is_empty() && n.len() <= 100 && !n.chars().any(char::is_control);
            let Some(ms) = media::length_ms(&h.audio).filter(|ms| *ms > 0) else { return no(No::Bad) };
            if ms > HEAR_MOST_MS {
                return no(No::Long);
            }
            if h.voices.len() > media::MAX_VOICES || !h.voices.iter().all(|v| named(&v.name)) || !h.language.as_ref().is_none_or(good) {
                return no(No::Bad);
            }
            (VOICE, Some(ms))
        }
        Task::Draw(d) => {
            if d.what.trim().is_empty() {
                return no(No::Bad);
            }
            if d.what.len() > MOST_WHAT {
                return no(No::Long);
            }
            (PICTURE, None)
        }
    };
    let near: Vec<(Provider, Route)> = {
        let db = lock();
        let s = db.ink_setup()?;
        let Some(m) = s.tool(name).filter(|m| s.on && !m.routes.is_empty()) else { return no(No::Model) };
        let spent = db.ink_spent()?;
        let day = now_ms() - DAY_MS;
        let (drops, answers) = db.ink_since(who, day)?;
        if s.day.is_some_and(|d| if count { drops >= i64::from(d) * DROP } else { answers >= d }) || (ms.is_none() && s.pictures_day.is_some_and(|d| db.ink_asked(who, PICTURE, day).unwrap_or(d) >= d)) {
            return no(No::Today);
        }
        let near: Vec<(Provider, Route)> = match live(app).order(&s, m, &Wants { talk: &a.talk, eu: a.eu, allow: &a.allow, spent: &spent }, Instant::now()) {
            Ok(v) => v.into_iter().map(|(p, r)| (p.clone(), r.clone())).collect(),
            Err(n) => return no(n),
        };
        let hold = near.iter().map(|(_, r)| cost(r, ms)).max().unwrap_or(0);
        if count {
            let ink = db.ink_of(who)?;
            if hold > ink.month_left + ink.bought {
                return no(No::Ink);
            }
        }
        if s.cap.is_some_and(|c| spent.iter().map(|x| x.1).sum::<i64>() + hold > c * 10_000) {
            folio_log::warn("ink: the month's limit is reached", &[]);
            return no(No::Busy);
        }
        if !db.ink_begin(id, who, name, &near[0].0.id, hold)? {
            return no(No::Bad);
        }
        near
    };
    let went = each(app, &a.talk, &near, stop, |cfg| one(cfg, task, stop));
    let (p, t, piece) = match went {
        Ok((p, r, (piece, seconds))) => {
            // What the provider says it heard, if it was more: a recording may be longer than it says.
            let ms = ms.map(|ms| ms.max(seconds.map_or(0, |s| i64::from(s) * 1000 - 999)));
            (p, Took { cost: cost(r, ms), ..took(p, r, 0, 0, 0) }, piece)
        }
        Err((n, asked)) => {
            // Who stops a picture pays for it: whoever was drawing it charges for it all the same. Not if it was
            // the server that got tired of waiting.
            let t = asked.filter(|_| ms.is_none() && !late.load(Ordering::SeqCst)).map(|(p, r)| Took { cost: cost(r, ms), ..took(p, r, 0, 0, 0) });
            if t.is_some() {
                folio_log::info("ink: a picture was stopped, and paid", &[]);
            }
            lock().ink_end(id, who, t.as_ref(), count)?;
            return no(n);
        }
    };
    let left = {
        let mut db = lock();
        db.ink_end(id, who, Some(&t), count)?;
        if count { Some(db.ink_of(who)?).map(|i| i.month_left + i.bought) } else { None }
    };
    folio_log::info("ink: done", &[("what", folio_log::text(name)), ("provider", folio_log::text(&t.provider)), ("seconds", (ms.unwrap_or(0) / 1000).into())]);
    out.say_now(&piece);
    Ok(Done { by: p.seal(), cost: t.cost, left, ..Default::default() })
}

fn one(cfg: &ProviderConfig, task: &Task, stop: &CancelToken) -> Result<(Piece, Option<u32>), LlmError> {
    match task {
        Task::Hear(h) => {
            let r = HearRequest { audio: h.audio.clone(), language: h.language.clone(), voices: h.voices.iter().map(|v| Voice { name: v.name.clone(), audio: v.audio.clone() }).collect() };
            let h = media::hear(cfg, &r, stop)?;
            Ok((Piece::Heard(h.said.into_iter().map(|s| HeardBit { start_ms: s.start_ms, end_ms: s.end_ms, who: s.who, text: s.text }).collect()), h.seconds))
        }
        Task::Draw(d) => {
            let shape = match d.shape {
                DrawShape::Square => Shape::Square,
                DrawShape::Wide => Shape::Wide,
                DrawShape::Tall => Shape::Tall,
            };
            // Its quality goes in the name of the model: `gpt-image-2.6-flare@medium`.
            let (model, quality) = cfg.model.split_once('@').unwrap_or((&cfg.model, ""));
            let p = media::draw(&ProviderConfig { model: model.into(), ..cfg.clone() }, &DrawRequest { what: d.what.clone(), shape, quality: quality.into() }, stop)?;
            Ok((Piece::Picture(AskPicture { mime: p.mime.into(), data: p.data }), None))
        }
    }
}

/// Ask one after another until one does it. With the error, whom it was stopped while asking.
fn each<'a, T>(app: &App, talk: &str, near: &'a [(Provider, Route)], stop: &CancelToken, f: impl Fn(&ProviderConfig) -> Result<T, LlmError>) -> Result<(&'a Provider, &'a Route, T), (No, Option<(&'a Provider, &'a Route)>)> {
    let (mut why, begun) = (No::Busy, Instant::now());
    for (p, r) in near {
        let Some(kind) = p.kind() else { continue };
        for (kid, secret) in secrets(app, p) {
            if stop.is_cancelled() {
                return Err((No::Cut, None));
            }
            let cfg = ProviderConfig { kind, base_url: p.url().into(), model: r.model.clone(), api_key: secret, timeout: SILENT };
            match f(&cfg) {
                Ok(v) => {
                    live(app).worked(talk, &route_id(r), kid.as_deref(), Instant::now());
                    return Ok((p, r, v));
                }
                Err(e) => match refused(app, p, r, kid.as_deref(), &e, begun) {
                    Next::Key => {}
                    Next::Provider(n) => {
                        why = n.unwrap_or(why);
                        break;
                    }
                    Next::Stop => return Err((No::Cut, Some((p, r)))),
                },
            }
        }
    }
    Err((why, None))
}
