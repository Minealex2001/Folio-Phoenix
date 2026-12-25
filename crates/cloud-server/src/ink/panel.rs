//! The panel's part of Quill Cloud: providers and their keys, the choices people see, and the limits. A key is only ever
//! written: what the panel gets back is its last letters.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::ink::{PICTURE, Place, VOICE};
use folio_llm::{ErrorKind, media};
use serde::Deserialize;
use serde_json::{Value, json};
use webauthn_rs::prelude::Url;
use zeroize::Zeroizing;

use super::balance::{key_id, route_id};
use super::relay::{client, status_of};
use super::{Key, Model, Provider, Route, Setup};
use crate::App;
use crate::admin::db::AdminWho;
use crate::admin::{Admin, AdminErr, Body, Res, done};
use crate::db::Db;

const MOST: usize = 20;

fn seen(app: &App, db: &Db) -> anyhow::Result<Value> {
    let s = db.ink_setup()?;
    let spent = db.ink_spent()?;
    let (l, now) = (app.ink.lock().unwrap_or_else(|e| e.into_inner()), Instant::now());
    let providers: Vec<Value> = s
        .providers
        .iter()
        .map(|p| {
            let x = spent.iter().find(|x| x.0 == p.id);
            json!({
                "id": p.id, "name": p.name, "kind": p.kind, "url": p.url, "place": p.place, "keeps_nothing": p.keeps_nothing, "cap": p.cap, "ready": p.ready(),
                "keys": p.keys.iter().map(|k| json!({ "id": k.id, "end": k.end, "rests": l.back_in(&key_id(&p.id, &k.id), now) })).collect::<Vec<_>>(),
                "spent": x.map_or(0, |x| x.1), "answers": x.map_or(0, |x| x.2),
            })
        })
        .collect();
    let model = |m: &Model| -> anyhow::Result<Value> {
        let mut v = serde_json::to_value(m)?;
        for (v, r) in v["routes"].as_array_mut().into_iter().flatten().zip(&m.routes) {
            v["rests"] = json!(l.back_in(&route_id(r), now));
        }
        Ok(v)
    };
    let models = s.models.iter().map(model).collect::<Result<Vec<_>, _>>()?;
    let (voice, picture) = (model(&s.voice)?, model(&s.picture)?);
    // What there is to choose from, and where each one is by itself.
    let kinds: Vec<Value> = ["mistral", "openai", "anthropic", "gemini", "meta", "deepseek", "ollama", "lmstudio", "compat"]
        .iter()
        .filter_map(|k| {
            let p = Provider { kind: (*k).into(), ..Default::default() };
            let kind = p.kind()?;
            let url = if *k == "compat" { "" } else { kind.default_base_url() };
            let place = if *k == "compat" || !kind.needs_key() { Place::Home } else if url.contains("//eu.") || url.contains(".eu.") { Place::Eu } else { Place::Other };
            Some(json!({ "kind": k, "name": if *k == "compat" { "" } else { kind.label() }, "url": url, "place": place, "needs_key": kind.needs_key(), "hears": media::hears(kind), "draws": media::draws(kind) }))
        })
        .collect();
    Ok(json!({ "on": s.on, "own": app.is_own(), "cap": s.cap, "day": s.day, "providers": providers, "models": models, "voice": voice, "picture": picture, "pictures_day": s.pictures_day, "kinds": kinds, "spent": spent.iter().map(|x| x.1).sum::<i64>() }))
}

pub async fn get(State(a): State<Arc<Admin>>) -> Res {
    let app = a.app.clone();
    Ok(Json(a.app.db(move |db| seen(&app, db)).await?).into_response())
}

/// Change what is set up, and say how it is now. `f` says what is wrong, or what to write in the panel's log.
async fn change(a: &Arc<Admin>, who: AdminWho, f: impl FnOnce(&App, &mut Setup) -> Result<Value, AdminErr> + Send + 'static) -> Res {
    let app = a.app.clone();
    let v = a
        .app
        .db(move |db| {
            let mut s = db.ink_setup()?;
            let note = match f(&app, &mut s) {
                Ok(n) => n,
                Err(e) => return Ok(Err(e)),
            };
            db.set_ink_setup(&s)?;
            app.ink.lock().unwrap_or_else(|e| e.into_inner()).again();
            db.log_admin(&who.email, "srv", "ink", note)?;
            Ok(Ok(seen(&app, db)?))
        })
        .await??;
    Ok(Json(v).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    on: bool,
    cap: Option<i64>,
    day: Option<u32>,
    #[serde(default)]
    pictures_day: Option<u32>,
}

pub async fn put(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Body(l): Body<Limits>) -> Res {
    if l.cap.is_some_and(|c| !money(c)) || l.day == Some(0) || l.pictures_day == Some(0) {
        return Err(AdminErr::bad("limits"));
    }
    change(&a, who, move |_, s| {
        if l.on && s.empty() {
            return Err(AdminErr::new(StatusCode::CONFLICT, "no_models", "there is nothing to offer yet"));
        }
        (s.on, s.cap, s.day, s.pictures_day) = (l.on, l.cap, l.day, l.pictures_day);
        Ok(json!({ "what": if l.on { "on" } else { "off" } }))
    })
    .await
}

fn money(cents: i64) -> bool {
    (1..=100_000_000).contains(&cents)
}

fn short(t: &str, n: usize) -> bool {
    t.chars().count() <= n && !t.chars().any(char::is_control)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Given {
    name: String,
    kind: String,
    url: String,
    place: Place,
    keeps_nothing: bool,
    cap: Option<i64>,
    /// The keys it keeps, by id.
    keep: Vec<String>,
    /// And the new ones.
    keys: Vec<String>,
}

impl Drop for Given {
    fn drop(&mut self) {
        use zeroize::Zeroize as _;
        self.keys.iter_mut().for_each(|k| k.zeroize());
    }
}

/// Where questions may go: over https, or to a machine of the house.
fn address(url: &str, place: Place, dev: bool) -> bool {
    url.len() <= 300 && Url::parse(url).is_ok_and(|u| u.host_str().is_some() && u.username().is_empty() && u.password().is_none() && u.query().is_none() && (u.scheme() == "https" || (u.scheme() == "http" && (place == Place::Home || dev))))
}

fn provider_of(app: &App, g: &Given, id: String, old: Option<&Provider>) -> Result<Provider, AdminErr> {
    let url = g.url.trim().trim_end_matches('/');
    let mut p = Provider { id, name: g.name.trim().into(), kind: g.kind.clone(), url: url.into(), place: g.place, keeps_nothing: g.keeps_nothing, cap: g.cap, keys: vec![] };
    if p.name.is_empty() || !short(&p.name, 40) {
        return Err(AdminErr::bad("name"));
    }
    if p.kind().is_none() || !address(p.url(), p.place, app.cfg.dev) {
        return Err(AdminErr::bad("address"));
    }
    if g.cap.is_some_and(|c| !money(c)) {
        return Err(AdminErr::bad("cap"));
    }
    // A key is only for where it was given: changing the address does not send it to another place.
    if let Some(o) = old.filter(|o| o.url() == p.url() && o.kind == p.kind) {
        p.keys = o.keys.iter().filter(|k| g.keep.contains(&k.id)).cloned().collect();
    }
    for k in g.keys.iter().map(|k| k.trim()).filter(|k| !k.is_empty()) {
        if k.len() > 500 || !k.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(AdminErr::bad("key"));
        }
        p.keys.push(Key::new(&app.setup, &p.id, k));
    }
    if p.keys.len() > MOST {
        return Err(AdminErr::bad("key"));
    }
    if !p.ready() {
        return Err(AdminErr::bad("no_key"));
    }
    Ok(p)
}

pub async fn new_provider(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Body(g): Body<Given>) -> Res {
    change(&a, who, move |app, s| {
        if s.providers.len() >= MOST {
            return Err(AdminErr::conflict("too many"));
        }
        let p = provider_of(app, &g, Uuid::new_v4().simple().to_string()[..8].into(), None)?;
        let name = p.name.clone();
        s.providers.push(p);
        Ok(json!({ "what": "provider", "name": name }))
    })
    .await
}

pub async fn put_provider(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<String>, Body(g): Body<Given>) -> Res {
    change(&a, who, move |app, s| {
        let Some(o) = s.providers.iter_mut().find(|p| p.id == id) else { return Err(AdminErr::gone()) };
        *o = provider_of(app, &g, id, Some(o))?;
        Ok(json!({ "what": "provider", "name": o.name }))
    })
    .await
}

pub async fn drop_provider(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<String>) -> Res {
    change(&a, who, move |_, s| {
        let Some(i) = s.providers.iter().position(|p| p.id == id) else { return Err(AdminErr::gone()) };
        let p = s.providers.remove(i);
        for m in s.models.iter_mut().chain([&mut s.voice, &mut s.picture]) {
            m.routes.retain(|r| r.provider != id);
        }
        s.models.retain(|m| !m.routes.is_empty());
        s.on &= !s.empty();
        Ok(json!({ "what": "provider_gone", "name": p.name }))
    })
    .await
}

/// The choices, all of them, in the order people see them.
pub async fn put_models(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Body(models): Body<Vec<Model>>) -> Res {
    change(&a, who, move |_, s| {
        let good = |m: &Model| {
            let named = |t: &str| !t.trim().is_empty() && short(t, 30);
            let price = |c: i64| (0..=1_000_000_000).contains(&c);
            m.id.len() <= 32
                && named(&m.name.es)
                && named(&m.name.en)
                && short(&m.about.es, 80)
                && short(&m.about.en, 80)
                && (1000..=10_000_000).contains(&m.context)
                && (1..=MOST).contains(&m.routes.len())
                && (!m.share || m.routes.iter().any(|r| r.weight > 0))
                && m.routes.iter().all(|r| s.provider(&r.provider).is_some() && !r.model.trim().is_empty() && short(&r.model, 120) && r.weight <= 1000 && price(r.price_in) && price(r.price_out) && r.price_cached.is_none_or(price))
        };
        if models.len() > MOST || !models.iter().all(good) {
            return Err(AdminErr::bad("models"));
        }
        s.models = models;
        for i in 0..s.models.len() {
            // One of its own: what each person used is noted with it.
            if s.models[i].id.is_empty() || s.models[..i].iter().any(|m| m.id == s.models[i].id) {
                s.models[i].id = Uuid::new_v4().simple().to_string()[..8].into();
            }
        }
        s.on &= !s.empty();
        Ok(json!({ "what": "models" }))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolGiven {
    share: bool,
    routes: Vec<Route>,
}

/// Who hears, or who draws: `voice` or `picture`. Nobody: it is not offered.
pub async fn put_tool(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, Path(id): Path<String>, Body(g): Body<ToolGiven>) -> Res {
    change(&a, who, move |_, s| {
        let able = match id.as_str() {
            VOICE => media::hears,
            PICTURE => media::draws,
            _ => return Err(AdminErr::gone()),
        };
        let good = |r: &Route| s.provider(&r.provider).and_then(Provider::kind).is_some_and(able) && !r.model.trim().is_empty() && short(&r.model, 120) && r.weight <= 1000 && (0..=10_000_000).contains(&r.each);
        if g.routes.len() > MOST || !g.routes.iter().all(good) || (g.share && !g.routes.is_empty() && g.routes.iter().all(|r| r.weight == 0)) {
            return Err(AdminErr::bad("models"));
        }
        let routes = g.routes.into_iter().map(|r| Route { provider: r.provider, model: r.model.trim().into(), weight: r.weight, each: r.each, ..Default::default() }).collect();
        let m = Model { id: id.clone(), share: g.share, routes, ..Default::default() };
        if id == VOICE { s.voice = m } else { s.picture = m }
        s.on &= !s.empty();
        Ok(json!({ "what": "models" }))
    })
    .await
}

/// Ask the provider what models it has: it also says whether its key is good.
pub async fn models_of(State(a): State<Arc<Admin>>, Path(id): Path<String>) -> Res {
    let s = a.app.db(|db| db.ink_setup()).await?;
    let Some(p) = s.provider(&id).cloned() else { return Err(AdminErr::gone()) };
    let app = a.app.clone();
    let r = tokio::task::spawn_blocking(move || {
        let key = p.keys.first().map(|k| k.open(&app.setup, &p.id).unwrap_or_else(|| Zeroizing::new(String::new())));
        client(&p, "", key, Duration::from_secs(15)).map(|c| c.list_models())
    })
    .await
    .map_err(anyhow::Error::from)?;
    match r {
        Some(Ok(mut m)) => {
            m.sort();
            m.truncate(500);
            Ok(Json(json!({ "models": m })).into_response())
        }
        Some(Err(e)) if e.kind == ErrorKind::Auth => Err(AdminErr::new(StatusCode::CONFLICT, "key_refused", "it does not take that key")),
        Some(Err(e)) => {
            folio_log::warn("ink: a provider did not say its models", &[("kind", folio_log::text(format!("{:?}", e.kind))), ("status", status_of(&e).into())]);
            Err(AdminErr::new(StatusCode::BAD_GATEWAY, "no_answer", "it does not answer"))
        }
        None => Ok(done().into_response()),
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use folio_llm::ProviderKind;

    #[test]
    fn addresses() {
        assert!(address(ProviderKind::Mistral.default_base_url(), Place::Eu, false));
        assert!(address("http://192.168.1.40:1234/v1", Place::Home, false));
        assert!(!address("http://api.example.com/v1", Place::Eu, false));
        for bad in ["https://me:secret@example.com", "ftp://example.com", "file:///etc/passwd", "example.com", "", "https://example.com/v1?key=1"] {
            assert!(!address(bad, Place::Home, false), "{bad}");
        }
    }
}
