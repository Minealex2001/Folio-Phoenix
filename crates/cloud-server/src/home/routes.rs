//! The panel's routes of a server of one's own: its wizard, coming in with a password, and its settings.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{ConnectInfo, Extension, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use folio_update::UpdateError;
use serde::Deserialize;
use serde_json::{Value, json};

use super::settings::{Settings, Way, is_domain, is_rule};
use super::{ADMIN, BAD_LOGINS, HOST, Home, KEY_TAG, SEATS, acme, hash, is_password, known_version, start, web};
use crate::App;
use crate::admin::db::AdminWho;
use crate::admin::{Admin, AdminErr, Body, Res, disk, done};
use crate::db::now_ms;
use crate::mail::{Mail, Mailer as _, SmtpMailer};

/// How long the code for a forgotten password is good, and the tries it stands.
const FORGOT: Duration = Duration::from_secs(15 * 60);
const FORGOT_TRIES: u32 = 5;
/// The key was taken out of here once.
const KEY_SAVED: &str = "home_key_saved";
const MIN_PASSWORD: usize = 10;
/// Wrong passwords before it makes one wait, and the longest wait.
const TRIES: u32 = 5;
const MAX_WAIT: Duration = Duration::from_secs(3600);
/// More addresses than this trying at once are not a family.
const MAX_TRYING: usize = 1000;

pub(super) fn home(a: &Admin) -> &Arc<Home> {
    a.app.home.as_ref().expect("the panel only lets these routes in this edition")
}

/// The names the panel may be opened by: an address, a name of the home network, or the server's own. A page in the
/// internet can make its own name lead here, never one of these.
pub(crate) fn may_open(host: &str, domain: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(v6) => return v6.split_once(']').is_some_and(|(a, _)| a.parse::<std::net::Ipv6Addr>().is_ok()),
        None => host.rsplit_once(':').map_or(host, |(h, _)| h).to_ascii_lowercase(),
    };
    let ours = !name.contains('.') || [".local", ".lan", ".internal", ".home.arpa"].iter().any(|e| name.ends_with(e));
    !name.is_empty() && (name.parse::<IpAddr>().is_ok() || ours || name == domain)
}

pub(crate) fn from_home(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(i) => i.is_loopback() || i.is_private() || i.is_link_local(),
        IpAddr::V6(i) => i.is_loopback() || i.is_unique_local() || i.is_unicast_link_local(),
    }
}

pub(super) async fn blocking<T: Send + 'static>(f: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> Result<T, AdminErr> {
    Ok(tokio::task::spawn_blocking(f).await.map_err(anyhow::Error::from)??)
}

fn file(name: &str, bytes: Vec<u8>) -> Response {
    let cd = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")).expect("a plain name");
    ([(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream")), (header::CONTENT_DISPOSITION, cd)], bytes).into_response()
}

// ------------------------------------------------------------------ coming in

#[derive(Deserialize)]
pub struct Password {
    password: String,
}

fn fit(p: &str) -> Result<(), AdminErr> {
    if p.chars().count() < MIN_PASSWORD || p.len() > 1000 { Err(AdminErr::bad("10 characters or more")) } else { Ok(()) }
}

/// Wait if this address got it wrong too many times.
fn may_try(h: &Home, key: &str) -> Result<(), AdminErr> {
    let mut m = h.tries.lock().unwrap_or_else(|e| e.into_inner());
    if m.len() > MAX_TRYING {
        m.retain(|_, (_, until)| until.elapsed() < MAX_WAIT);
    }
    match m.get(key) {
        Some((n, until)) if *n >= TRIES && *until > Instant::now() => Err(AdminErr::new(StatusCode::TOO_MANY_REQUESTS, "wait", "too many tries")),
        _ => Ok(()),
    }
}

/// Check the password, counting the wrong ones.
async fn right(a: &Arc<Admin>, peer: SocketAddr, password: String) -> Result<(), AdminErr> {
    let (h, key) = (home(a).clone(), crate::proxy::limit_key(peer.ip()));
    may_try(&h, &key)?;
    let hashed = a.app.db(|db| db.password_hash()).await?.ok_or_else(AdminErr::gone)?;
    if blocking(move || Ok(is_password(&hashed, &password))).await? {
        h.tries.lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
        return Ok(());
    }
    let n = {
        let mut m = h.tries.lock().unwrap_or_else(|e| e.into_inner());
        let t = m.entry(key).or_insert((0, Instant::now()));
        t.0 = t.0.saturating_add(1);
        t.1 = Instant::now() + Duration::from_secs(60 << t.0.saturating_sub(TRIES).min(6)).min(MAX_WAIT);
        t.0
    };
    folio_log::warn("home: wrong password", &[("in a row", i64::from(n).into())]);
    if n >= TRIES {
        a.app.db(|db| db.set_setting(BAD_LOGINS, &now_ms().to_string())).await?;
    }
    Err(AdminErr::new(StatusCode::UNAUTHORIZED, "refused", "wrong password"))
}

async fn open_session(a: &Arc<Admin>) -> Res {
    let token = a
        .app
        .db(|db| {
            db.log_admin(ADMIN, "srv", "sign_in", json!({}))?;
            db.password_session()
        })
        .await?;
    Ok(crate::admin::auth::signed_in(a, &token))
}

pub async fn password(State(a): State<Arc<Admin>>, Body(req): Body<Password>) -> Res {
    fit(&req.password)?;
    let hashed = blocking(move || hash(&req.password)).await?;
    let app = a.app.clone();
    let first = a
        .app
        .db(move |db| {
            if !db.set_password(&hashed, true)? {
                return Ok(false);
            }
            // Now that somebody is here: half of what is free, up to 500 GB.
            let mut s = db.home(&app.cfg)?;
            let free = disk::space(&app.cfg.data_dir).unwrap_or_default().free;
            let step = if free < 20_000_000_000 { 1_000_000_000 } else { 10_000_000_000 };
            s.space_max.get_or_insert((free / 2 / step * step).clamp(1_000_000_000, 500_000_000_000));
            s.per_person = s.per_person.map(|p| p.min(s.space_max.unwrap_or(p)));
            keep(&app, db, s)?;
            Ok(true)
        })
        .await?;
    if !first {
        return Err(AdminErr::conflict("there is a password already"));
    }
    folio_log::info("home: the administrator has a password", &[]);
    open_session(&a).await
}

pub async fn login(State(a): State<Arc<Admin>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, Body(req): Body<Password>) -> Res {
    right(&a, peer, req.password).await?;
    open_session(&a).await
}

pub async fn confirm(State(a): State<Arc<Admin>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, Extension(who): Extension<AdminWho>, Body(req): Body<Password>) -> Res {
    right(&a, peer, req.password).await?;
    a.app.db(move |db| db.admin_confirmed(&who.token_hash)).await?;
    Ok(done().into_response())
}

#[derive(Deserialize)]
pub struct NewPassword {
    old: String,
    password: String,
}

pub async fn change_password(State(a): State<Arc<Admin>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, Extension(who): Extension<AdminWho>, Body(req): Body<NewPassword>) -> Res {
    fit(&req.password)?;
    right(&a, peer, req.old).await?;
    let hashed = blocking(move || hash(&req.password)).await?;
    a.app
        .db(move |db| {
            db.set_password(&hashed, false)?;
            db.end_other_sessions(&who.token_hash)?;
            db.log_admin(ADMIN, "srv", "password", json!({}))
        })
        .await?;
    Ok(done().into_response())
}

/// Forgotten: a code goes to the server's log, which only its owner sees. Asked for again, it is the same one.
pub async fn forgot(State(a): State<Arc<Admin>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, Body(_): Body<Value>) -> Res {
    only_home(peer)?;
    if !a.app.db(|db| db.has_password()).await? {
        return Err(AdminErr::conflict("there is no password yet"));
    }
    let mut f = home(&a).forgot.lock().unwrap_or_else(|e| e.into_inner());
    if !f.as_ref().is_some_and(|(_, until, left)| *until > Instant::now() && *left > 0) {
        let code = crate::admin::db::new_code();
        super::say_code(&code);
        folio_log::info("home: a code for a forgotten password is in the server's output", &[]);
        *f = Some((code, Instant::now() + FORGOT, FORGOT_TRIES));
    }
    Ok(done().into_response())
}

#[derive(Deserialize)]
pub struct Forgotten {
    code: String,
    password: String,
}

pub async fn forgot_finish(State(a): State<Arc<Admin>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, Body(req): Body<Forgotten>) -> Res {
    only_home(peer)?;
    fit(&req.password)?;
    let clean = |c: &str| c.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_uppercase();
    {
        let mut f = home(&a).forgot.lock().unwrap_or_else(|e| e.into_inner());
        let Some((code, _, left)) = f.as_mut().filter(|(_, until, left)| *until > Instant::now() && *left > 0) else {
            return Err(AdminErr::new(StatusCode::GONE, "code_gone", "ask for another code"));
        };
        if !folio_cloud_proto::crypto::ct_eq(clean(code).as_bytes(), clean(&req.code).as_bytes()) {
            *left -= 1;
            return Err(AdminErr::new(StatusCode::BAD_REQUEST, "wrong_code", "wrong code"));
        }
        *f = None;
    }
    let hashed = blocking(move || hash(&req.password)).await?;
    a.app
        .db(move |db| {
            db.set_password(&hashed, false)?;
            db.end_sessions()?;
            db.log_admin(ADMIN, "srv", "password", json!({}))
        })
        .await?;
    home(&a).tries.lock().unwrap_or_else(|e| e.into_inner()).clear();
    open_session(&a).await
}

fn only_home(peer: SocketAddr) -> Result<(), AdminErr> {
    if from_home(peer.ip()) { Ok(()) } else { Err(AdminErr::new(StatusCode::FORBIDDEN, "home_only", "open it from the network the server is in")) }
}

pub async fn end_sessions(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>) -> Res {
    let n = a.app.db(move |db| db.end_other_sessions(&who.token_hash)).await?;
    Ok(Json(json!({ "closed": n })).into_response())
}

// ------------------------------------------------------------------ restoring

/// Only while nobody has made the server theirs.
async fn untouched(a: &Arc<Admin>) -> Result<(), AdminErr> {
    if a.app.db(|db| db.has_password()).await? { Err(AdminErr::conflict("this server is in use")) } else { Ok(()) }
}

pub async fn restorable(State(a): State<Arc<Admin>>) -> Res {
    untouched(&a).await?;
    let app = a.app.clone();
    let list = blocking(move || app.copies.as_ref().map(|c| c.store.list()).transpose()).await?.unwrap_or_default();
    let list: Vec<_> = list.iter().map(|c| json!({ "id": c.id, "at": c.at_ms, "bytes": c.bytes, "checked": c.checked })).collect();
    Ok(Json(json!({ "list": list })).into_response())
}

#[derive(Deserialize)]
pub struct Restore {
    id: String,
    /// The server's key file, in hexadecimal.
    #[serde(default)]
    key: String,
    /// Without its key: the passwords of the accounts are no longer good, their recovery keys are.
    #[serde(default)]
    without_key: bool,
}

pub async fn restore(State(a): State<Arc<Admin>>, Body(req): Body<Restore>) -> Res {
    untouched(&a).await?;
    let Some(dir) = a.app.cfg.backup_dir.clone() else { return Err(AdminErr::gone()) };
    let key = zeroize::Zeroizing::new(folio_cloud_proto::crypto::unhex(req.key.trim()).unwrap_or_default());
    let given = if req.key.trim().is_empty() {
        None
    } else {
        Some(crate::setup_key::SetupKey::parse(&key).map_err(|_| AdminErr::new(StatusCode::BAD_REQUEST, "wrong_key", "not a server's key"))?)
    };
    let (h, app) = (home(&a).clone(), a.app.clone());
    let _one = h.asking.lock().await;
    let mine = h.key_tag.clone();
    // What is restored waits beside the data until the server starts again.
    let said = blocking(move || {
        let to = app.cfg.data_dir.join(start::WAITING);
        let clean = || if to.exists() { std::fs::remove_dir_all(&to) } else { Ok(()) };
        clean()?;
        crate::admin::backup::restore(&dir, Some(&req.id), &to)?;
        let its = crate::db::Db::open(&to.join(start::DB_FILE))?.setting(KEY_TAG)?;
        let tag = given.as_ref().map_or(mine, super::key_tag);
        // `None`: a backup of a server that kept no mark of its key.
        if its.as_ref().is_none_or(|i| *i != tag) && !req.without_key && (its.is_some() || given.is_none()) {
            clean()?;
            return Ok(Some(if given.is_some() { "wrong_key" } else { "need_key" }));
        }
        crate::db::Db::open(&to.join(start::DB_FILE))?.end_sessions()?;
        if given.is_some() {
            super::tls::write_private(&to.join(start::KEY_FILE), &key)?;
        }
        super::tls::write_private(&to.join(start::WHOLE), b"")?;
        Ok(None)
    })
    .await?;
    if let Some(why) = said {
        return Err(AdminErr::new(StatusCode::CONFLICT, why, "the server's key of that backup is needed"));
    }
    h.restart();
    Ok(Json(json!({ "restarting": true })).into_response())
}

// ------------------------------------------------------------------ settings

/// The settings, everywhere they rule.
pub(crate) fn keep(app: &App, db: &mut crate::db::Db, s: Settings) -> anyhow::Result<()> {
    let Some(h) = &app.home else { return app.set_rules(db, s) };
    db.set_home(&s, app.cfg.folio)?;
    *h.settings.write().unwrap_or_else(|e| e.into_inner()) = s;
    Ok(())
}

/// What Folio is given to find this server. `host`: how the panel was opened.
fn address(app: &App, s: &Settings, host: &str) -> (String, String) {
    if s.way != Way::Home {
        return (s.domain.clone(), s.domain.clone());
    }
    let name = match host.strip_prefix('[').and_then(|h| h.split_once(']')) {
        Some((v6, _)) => format!("[{v6}]"),
        None => host.rsplit_once(':').map_or(host, |(h, _)| h).to_string(),
    };
    let url = format!("{name}:{}", app.cfg.listen.port());
    let print = app.home.as_ref().map_or("", |h| h.certs.fingerprint());
    (url.clone(), format!("{url}#{print}"))
}

/// The same for the mails, which nobody opened the panel for.
pub(crate) fn address_for_mail(app: &App) -> Option<String> {
    let s = app.home.as_ref()?.settings();
    let host = app.db.lock().unwrap_or_else(|e| e.into_inner()).setting(HOST).ok().flatten();
    if s.way == Way::Home && host.is_none() {
        return None;
    }
    Some(address(app, &s, &host.unwrap_or_default()).1)
}

fn host_of(headers: &HeaderMap) -> String {
    headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string()
}

fn state(app: &App, host: &str) -> anyhow::Result<Value> {
    let s = app.settings();
    let space = disk::space(&app.cfg.data_dir).unwrap_or_default();
    let last = app.copies.as_ref().map(|c| c.store.list()).transpose()?.unwrap_or_default().into_iter().next();
    let same = app.cfg.backup_dir.as_ref().is_some_and(|b| super::same_disk(&app.cfg.data_dir, b));
    let db = app.db.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = serde_json::to_value(&s)?;
    if let Some(o) = v.as_object_mut() {
        o.retain(|k, _| k != "ready" && is_rule(app, k));
        o["mail"]["has_password"] = json!(!s.mail.password.is_empty());
        o["mail"].as_object_mut().map(|m| m.remove("password"));
    }
    let known = known_version(&db)?;
    let mut all = json!({
        "settings": v,
        "disk": { "total": space.total, "free": space.free, "folio": db.all_used()? },
        "backup": { "folder": app.copies.is_some(), "same_disk": same, "last": last.as_ref().map(|b| b.at_ms), "bytes": last.map(|b| b.bytes) },
        "sessions": db.admin_sessions()?,
        "version": { "current": crate::version(), "latest": known.latest, "checked": known.checked, "state": known.state },
    });
    let Some(h) = &app.home else {
        // The mail of the options, which the panel's comes before.
        all["mail_given"] = json!(app.cfg.smtp.as_ref().map(|m| &m.host));
        return Ok(all);
    };
    // Opened from this very computer, the address the others see it at.
    let seen = db.setting(HOST)?;
    let host = if !host.starts_with("localhost") && !host.starts_with("127.") {
        if seen.as_deref() != Some(host) {
            db.set_setting(HOST, host)?;
        }
        host.to_string()
    } else {
        seen.unwrap_or_else(|| host.to_string())
    };
    let (url, connect) = address(app, &s, &host);
    for (k, v) in [
        ("address", json!({ "url": url, "connect": connect, "fingerprint": (s.way == Way::Home).then(|| h.certs.fingerprint()), "cert_until": (s.way == Way::Domain).then(|| h.certs.until(&s.domain)).flatten(), "cloudflare": h.cloudflare().seen(h.cloudflare_problem()) })),
        ("seats", json!((app.is_own() && !db.company).then_some(SEATS))),
        ("key_saved", json!(db.setting(KEY_SAVED)?.is_some())),
        ("people", json!(db.seats_taken()?)),
        ("restarting", json!(h.restarting.load(Ordering::SeqCst))),
    ] {
        all[k] = v;
    }
    Ok(all)
}

pub async fn get(State(a): State<Arc<Admin>>, headers: HeaderMap) -> Res {
    let app = a.app.clone();
    Ok(Json(blocking(move || state(&app, &host_of(&headers))).await?).into_response())
}

/// `new` over `old`, only the fields it has.
fn merge(old: &mut Value, new: Value) {
    match (old, new) {
        (Value::Object(o), Value::Object(n)) => {
            for (k, v) in n {
                match o.get_mut(&k) {
                    Some(x) => merge(x, v),
                    // Refused when it is read back: no such setting.
                    None => {
                        o.insert(k, v);
                    }
                }
            }
        }
        (o, n) => *o = n,
    }
}

pub async fn put(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, headers: HeaderMap, Body(mut change): Body<Value>) -> Res {
    if !change.is_object() || change.get("ready").is_some() {
        return Err(AdminErr::bad("not settings"));
    }
    for d in ["domain", "pages"] {
        let Some(d) = change.get_mut(d) else { continue };
        *d = json!(d.as_str().unwrap_or_default().trim().trim_end_matches('.').to_ascii_lowercase());
    }
    let app = a.app.clone();
    let fields: Vec<String> = change.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
    if !fields.iter().all(|f| is_rule(&app, f)) {
        return Err(AdminErr::bad("no such setting"));
    }
    let restart = blocking(move || {
        let made = app.copies.as_ref().map(|c| c.store.list()).transpose()?.unwrap_or_default().len();
        let mut db = app.db.lock().unwrap_or_else(|e| e.into_inner());
        let old = app.settings();
        let mut v = serde_json::to_value(&old)?;
        merge(&mut v, change);
        let new = match serde_json::from_value::<Settings>(v) {
            Ok(n) => n,
            Err(_) => return Ok(Err(AdminErr::bad("no such setting"))),
        };
        if let Some(what) = new.problem() {
            return Ok(Err(AdminErr::bad(what)));
        }
        let moved = (old.way, &old.domain) != (new.way, &new.domain);
        // A tunnel is made with its own route.
        if new.way == Way::Tunnel && moved {
            return Ok(Err(AdminErr::bad("way")));
        }
        let pages = old.pages != new.pages;
        let restart = app.home.is_some() && old.restarts(&new);
        if restart && crate::admin::health::running(&app) {
            return Ok(Err(AdminErr::conflict("a backup is being made")));
        }
        // While the wizard runs there is nothing to lose.
        let fewer = new.backup.keep < old.backup.keep && made > new.backup.keep;
        // Whoever chooses the mail of Folio's server reads the codes people sign in with.
        let mail = !app.is_own() && old.mail != new.mail;
        let gone = mail || fewer || old.deletes(&new) || (old.books && !new.books);
        if old.ready && gone && !db.take_confirmation(&who.token_hash)? {
            return Ok(Err(AdminErr::confirm()));
        }
        let n = new.backup.keep;
        db.log_admin(&who.email, "srv", "settings", json!({ "fields": fields }))?;
        keep(&app, &mut db, new)?;
        // What Folio made in Cloudflare for the last address is removed once it starts again.
        if let Some(h) = app.home.as_ref().filter(|h| moved && h.cloudflare().link.is_some()) {
            let mut k = h.cloudflare();
            k.unlink();
            h.set_cloudflare(&db, k)?;
        }
        drop(db);
        if let Some(h) = app.home.as_ref().filter(|_| pages) {
            h.pages_now.notify_one();
            h.cloudflare_now.notify_one();
        }
        if let Some(c) = app.copies.as_ref().filter(|_| fewer && !crate::admin::health::running(&app)) {
            c.store.prune(n)?;
        }
        Ok(Ok(restart))
    })
    .await??;
    if restart {
        home(&a).restart();
    }
    get(State(a), headers).await
}

pub async fn finish(State(a): State<Arc<Admin>>, headers: HeaderMap) -> Res {
    let app = a.app.clone();
    a.app
        .db(move |db| {
            let mut s = app.home.as_ref().expect("this edition").settings();
            s.ready = true;
            keep(&app, db, s)
        })
        .await?;
    get(State(a), headers).await
}

// ------------------------------------------------------------------ trying things

#[derive(Deserialize)]
pub struct Address {
    way: Way,
    #[serde(default)]
    domain: String,
}

pub async fn check_address(State(a): State<Arc<Admin>>, Body(req): Body<Address>) -> Res {
    let say = |name: Option<bool>, reach: Option<bool>, cert: Option<bool>, wait: bool| Ok(Json(json!({ "name": name, "reach": reach, "cert": cert, "wait": wait })).into_response());
    let domain = req.domain.trim().trim_end_matches('.').to_ascii_lowercase();
    if req.way == Way::Home {
        return say(None, None, None, false);
    }
    if !is_domain(&domain) {
        return say(Some(false), None, None, false);
    }
    if !crate::account::under_limit(&a.app, "home-address".into(), 30) {
        return Err(AdminErr::new(StatusCode::TOO_MANY_REQUESTS, "wait", "too many tries"));
    }
    if req.way == Way::Tunnel {
        let app = a.app.clone();
        let (up, answers) = blocking(move || Ok(super::cloudflare::check_tunnel(&app, &domain))).await??;
        // A name just made takes a while to be known everywhere: that it is not yet is not a failure.
        let there = (up && answers).then_some(true);
        return Ok(Json(json!({ "tunnel": up, "name": null, "reach": there, "cert": there, "wait": false })).into_response());
    }
    if req.way == Way::Proxy {
        let r = blocking(move || {
            use std::net::ToSocketAddrs as _;
            if (domain.as_str(), 443).to_socket_addrs().is_err() {
                return Ok((false, None));
            }
            Ok((true, Some(web::answers(&domain).unwrap_or(false))))
        })
        .await?;
        return say(Some(r.0), r.1, r.1, false);
    }
    let h = home(&a);
    let _one = h.asking.lock().await;
    if h.certs.until(&domain).is_some_and(|u| u - now_ms() > acme::RENEW_MS) {
        return say(Some(true), Some(true), Some(true), false);
    }
    // Let's Encrypt comes from outside, as everybody else will: whatever it finds is what there is.
    match acme::obtain(&h.certs, &a.app.cfg.data_dir.join("tls"), &domain, a.app.cfg.acme_directory.as_deref()).await {
        Ok(()) => say(Some(true), Some(true), Some(true), false),
        Err(acme::Fail::Name) => say(Some(false), None, None, false),
        Err(acme::Fail::Reach) => say(Some(true), Some(false), None, false),
        Err(acme::Fail::Wait) => say(None, None, Some(false), true),
        Err(acme::Fail::Other) => say(None, None, Some(false), false),
    }
}

#[derive(Deserialize)]
pub struct TryMail {
    mail: Value,
    to: String,
}

pub async fn mail_test(State(a): State<Arc<Admin>>, Body(req): Body<TryMail>) -> Res {
    if !crate::account::under_limit(&a.app, "admin-mail-test".into(), 20) {
        return Err(AdminErr::new(StatusCode::TOO_MANY_REQUESTS, "wait", "too many tests"));
    }
    let s = a.app.settings();
    let mut v = serde_json::to_value(&s.mail).map_err(anyhow::Error::from)?;
    merge(&mut v, req.mail);
    let mail: super::settings::Mail = serde_json::from_value(v).map_err(|_| AdminErr::bad("mail"))?;
    if (Settings { mail: super::settings::Mail { on: true, ..mail.clone() }, ..Default::default() }).problem().is_some() || req.to.parse::<lettre::Address>().is_err() {
        return Err(AdminErr::bad("mail"));
    }
    let r = blocking(move || {
        let (subject, body) = Mail::Test.text(crate::mail::Lang::parse(&s.lang), "");
        Ok(match SmtpMailer::new(&super::smtp(&mail)) {
            Ok(m) => m.send(&req.to, &Mail::Test, &subject, &body).map_err(|e| e.detail),
            Err(_) => Err("connection".into()),
        })
    })
    .await?;
    Ok(Json(json!({ "ok": r.is_ok(), "detail": r.err() })).into_response())
}

pub async fn version(State(a): State<Arc<Admin>>, headers: HeaderMap) -> Res {
    if !crate::account::under_limit(&a.app, "home-version".into(), 20) {
        return Err(AdminErr::new(StatusCode::TOO_MANY_REQUESTS, "wait", "too many tries"));
    }
    let app = a.app.clone();
    blocking(move || Ok(super::find_version(&app))).await?.map_err(|e| {
        folio_log::warn("home: could not look for versions", &[("error", folio_log::err(&e))]);
        let code = if matches!(e, UpdateError::Network(_) | UpdateError::Http(_)) { "offline" } else { "bad_list" };
        AdminErr::new(StatusCode::BAD_GATEWAY, code, "no list of versions")
    })?;
    get(State(a), headers).await
}

// ------------------------------------------------------------------ to take away

pub async fn key(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>) -> Res {
    let app = a.app.clone();
    let b = blocking(move || {
        // The wizard asks for it with the password just typed.
        let ready = app.settings().ready;
        let db = app.db.lock().unwrap_or_else(|e| e.into_inner());
        if ready && !db.take_confirmation(&who.token_hash)? {
            return Ok(None);
        }
        db.log_admin(&who.email, "srv", "key", json!({}))?;
        db.set_setting(KEY_SAVED, "1")?;
        let at = app.cfg.setup_key.clone().unwrap_or_else(|| app.cfg.data_dir.join(start::KEY_FILE));
        Ok(Some(std::fs::read(at)?))
    })
    .await?
    .ok_or_else(AdminErr::confirm)?;
    Ok(file("folio-server.key", b))
}

pub async fn diagnostics(State(a): State<Arc<Admin>>) -> Res {
    let app = a.app.clone();
    let text = blocking(move || {
        use std::fmt::Write as _;
        let s = app.settings();
        let space = disk::space(&app.cfg.data_dir).unwrap_or_default();
        let db = app.db.lock().unwrap_or_else(|e| e.into_inner());
        let (accounts, books) = db.live_counts()?;
        let mut t = String::new();
        writeln!(t, "folio-cloud {} ({} {})", crate::version(), std::env::consts::OS, std::env::consts::ARCH)?;
        writeln!(t, "edition {}, way {:?}, mail {}, alerts {:?}, backups {} {:?} keep {}", if app.is_own() { "own" } else { "folio" }, s.way, app.has_mail(), s.alerts.to, s.backup.on, s.backup.every, s.backup.keep)?;
        if let Some(h) = &app.home {
            let k = h.cloudflare();
            writeln!(t, "cloudflare {:?}, problem {:?}", k.link.map(|l| l.by), h.cloudflare_problem())?;
        }
        writeln!(t, "accounts {accounts}, notebooks {books}, used {}, limit {:?}, disk {} free {}", db.all_used()?, s.space_max, space.total, space.free)?;
        writeln!(t, "connected {}, mail {:?}, backup failed {:?}", app.connections(), db.mail_state()?, db.setting("backup_failed")?)?;
        for e in db.server_errors()? {
            writeln!(t, "error {} x{} last {} {}", e.kind, e.count, e.last, e.detail)?;
        }
        drop(db);
        // The log has no names, addresses or content (crates/log). Its last lines.
        let mut logs: Vec<_> = std::fs::read_dir(app.cfg.data_dir.join("logs")).into_iter().flatten().flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
        logs.sort();
        if let Some((_, p)) = logs.last() {
            let l = String::from_utf8_lossy(&std::fs::read(p)?).into_owned();
            let lines: Vec<&str> = l.lines().collect();
            writeln!(t, "\n{}", lines[lines.len().saturating_sub(500)..].join("\n"))?;
        }
        Ok(t)
    })
    .await?;
    Ok(file("folio-server.txt", text.into_bytes()))
}

pub async fn codes(State(a): State<Arc<Admin>>) -> Res {
    let h = home(&a);
    let v: Vec<_> = if h.settings().mail.on { Vec::new() } else { h.codes.waiting(a.app.cfg.code_ttl) }.into_iter().map(|(email, code, until)| json!({ "email": email, "code": code, "until": until })).collect();
    Ok(Json(json!({ "codes": v })).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_is_not_opened_by_a_name_of_the_internet() {
        for h in ["192.168.1.20:23651", "localhost:23651", "nas:23651", "nas.local", "[fd00::1]:23651", "folio.example.org:23651", "NAS.LAN:23651"] {
            assert!(may_open(h, "folio.example.org"), "{h}");
        }
        for h in ["evil.example.com:23651", "folio.example.org.evil.com", "", "[evil]:1", "192.168.1.20.evil.com:23651"] {
            assert!(!may_open(h, "folio.example.org"), "{h}");
        }
        assert!(["192.168.1.2", "10.1.1.1", "::1", "fe80::1", "::ffff:172.18.0.1"].iter().all(|i| from_home(i.parse().unwrap())));
        assert!(!["203.0.113.4", "2001:db8::1", "::ffff:8.8.8.8"].iter().any(|i| from_home(i.parse().unwrap())));
    }

    #[test]
    fn a_change_only_touches_its_fields() {
        let mut v = json!({ "a": 1, "b": { "c": 2, "d": 3 } });
        merge(&mut v, json!({ "b": { "d": null } }));
        assert_eq!(v, json!({ "a": 1, "b": { "c": 2, "d": null } }));
    }
}
