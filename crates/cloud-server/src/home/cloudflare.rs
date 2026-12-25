//! The address of the server when its name is on Cloudflare (docs/FOLIO_CLOUD_PROPIO.md, «Con Cloudflare»): with a
//! token of its owner, Folio makes the record of the name and, for whoever cannot open ports, the tunnel, and keeps
//! both as they should be. It only ever changes or removes what it made itself, which it knows by [`mark`].
//!
//! The API: <https://developers.cloudflare.com/api/>. Its token is kept as the mail's password is and never goes back
//! to the page or to the log.

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::Result;
use axum::Json;
use axum::extract::{Extension, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::routes::{blocking, get, home, keep};
use super::settings::{Settings, Way, is_domain};
use super::tunnel;
use super::{Home, web};
use crate::App;
use crate::admin::db::AdminWho;
use crate::admin::{Admin, AdminErr, Body, Res};
use crate::db::Db;

const KEY: &str = "home_cloudflare";
/// Cloudflare's name servers: a name whose zone has them is there.
const SERVERS: &str = ".ns.cloudflare.com";
/// Cloudflare's page to make a token that changes the names of a domain (its documentation, «API token template
/// links»). What a tunnel needs has no key there: the panel says which one to add.
const TOKEN_PAGE: &str = "https://dash.cloudflare.com/profile/api-tokens?permissionGroupKeys=%5B%7B%22key%22%3A%22dns%22%2C%22type%22%3A%22edit%22%7D%2C%7B%22key%22%3A%22zone%22%2C%22type%22%3A%22read%22%7D%5D&accountId=*&zoneId=all&name=Folio";
/// How long a check waits for a tunnel that has just been made.
const TUNNEL_UP: Duration = Duration::from_secs(40);
/// Between tries of what could not be done yet.
const AGAIN: Duration = Duration::from_secs(60);

/// Where to ask. Others only in the tests.
#[derive(Clone, Debug)]
pub struct At {
    pub api: String,
    /// DNS over HTTPS, in JSON.
    pub dns: String,
    /// It says the address it is asked from.
    pub ip: String,
    /// How often the address of home is looked at.
    pub every: Duration,
}

impl Default for At {
    fn default() -> At {
        At {
            api: "https://api.cloudflare.com/client/v4".into(),
            dns: "https://cloudflare-dns.com/dns-query".into(),
            // By its number, so that it answers with the IPv4 address.
            ip: "https://1.1.1.1/cdn-cgi/trace".into(),
            every: Duration::from_secs(300),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum By {
    /// `cloudflared` brings what comes: no port to open.
    Tunnel,
    /// The name leads to the address of home, wherever it goes.
    Direct,
}

/// What Folio made in Cloudflare and with what.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Link {
    pub(crate) by: By,
    pub(crate) domain: String,
    zone: String,
    account: String,
    token: String,
    #[serde(default)]
    tunnel: String,
    #[serde(default)]
    tunnel_token: String,
    /// Where the name leads now.
    #[serde(default)]
    ip: String,
}

/// Something of Folio's that is no longer wanted there.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Gone {
    zone: String,
    account: String,
    token: String,
    #[serde(default)]
    domain: String,
    #[serde(default)]
    tunnel: String,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Kept {
    pub(crate) link: Option<Link>,
    /// The pages' name led with it, and its zone (empty: somebody else leads it).
    pages: Option<(String, String)>,
    gone: Vec<Gone>,
    /// Names whose things could not be removed, and will not be: the owner is told.
    left: Vec<String>,
}

impl Kept {
    pub(crate) fn read(db: &Db) -> Result<Kept> {
        Ok(db.setting(KEY)?.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or_default())
    }

    /// The link is no longer used: what it made is to be removed.
    pub(crate) fn unlink(&mut self) {
        if let Some(l) = self.link.take() {
            self.no_pages(&l);
            self.gone.push(Gone { zone: l.zone, account: l.account, token: l.token, domain: l.domain, tunnel: l.tunnel });
        }
    }

    /// The name the pages had is to be removed.
    fn no_pages(&mut self, l: &Link) {
        if let Some((domain, zone)) = self.pages.take().filter(|p| !p.1.is_empty()) {
            self.gone.push(Gone { zone, account: l.account.clone(), token: l.token.clone(), domain, tunnel: String::new() });
        }
    }

    /// From now on, `l`: what it uses of the last one stays.
    fn relink(&mut self, l: Link) {
        self.unlink();
        for g in &mut self.gone {
            if g.domain == l.domain {
                g.domain.clear();
            }
            if g.tunnel == l.tunnel {
                g.tunnel.clear();
            }
            // The last token may be the reason for the new one.
            if g.account == l.account {
                g.token.clone_from(&l.token);
            }
        }
        self.gone.retain(|g| !g.domain.is_empty() || !g.tunnel.is_empty());
        self.left.retain(|d| *d != l.domain);
        self.link = Some(l);
    }

    /// What the page sees.
    pub(crate) fn seen(&self, problem: Option<&str>) -> Value {
        json!({ "by": self.link.as_ref().map(|l| l.by), "has_token": self.link.is_some(), "ip": self.link.as_ref().map(|l| &l.ip).filter(|i| !i.is_empty()), "problem": problem, "left": self.left })
    }
}

impl Home {
    pub(crate) fn cloudflare(&self) -> Kept {
        self.cloudflare.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Kept in the database first.
    pub(crate) fn set_cloudflare(&self, db: &Db, k: Kept) -> Result<()> {
        db.set_setting(KEY, &serde_json::to_string(&k)?)?;
        *self.cloudflare.write().unwrap_or_else(|e| e.into_inner()) = k;
        Ok(())
    }

    /// What is wrong with it now, as the page names it.
    pub(crate) fn cloudflare_problem(&self) -> Option<&'static str> {
        let l = self.cloudflare().link?;
        self.cloudflare_wrong.lock().unwrap_or_else(|e| e.into_inner()).or_else(|| (l.by == By::Tunnel && self.tunnel_down.load(Ordering::SeqCst)).then_some("cf_down"))
    }

    fn wrong(&self, why: Option<&'static str>) {
        *self.cloudflare_wrong.lock().unwrap_or_else(|e| e.into_inner()) = why;
    }

    /// How Folio signs what it makes: with it, only this server changes it. It says nothing of the server's key.
    fn mark(&self) -> String {
        format!("Folio {}", &self.key_tag[..12])
    }
}

/// Is the name itself, or one level below its domain? Cloudflare's own certificate reaches no further (its
/// documentation, «Universal SSL: limitations»).
fn shallow(domain: &str, zone: &str) -> bool {
    domain == zone || domain.strip_suffix(zone).and_then(|d| d.strip_suffix('.')).is_some_and(|d| !d.contains('.'))
}

/// `a.b.example.org`: it and what is above it, down to two words.
fn zones(domain: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(domain), |d| d.split_once('.').map(|(_, up)| up)).filter(|d| d.contains('.'))
}

// ------------------------------------------------------------------ asking

/// Why it could not be, in the words the page has for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fail {
    code: &'static str,
    /// What Cloudflare says, when there are no better words.
    said: String,
}

impl Fail {
    fn is(code: &'static str) -> Fail {
        Fail { code, said: String::new() }
    }
}

impl From<Fail> for AdminErr {
    fn from(f: Fail) -> AdminErr {
        let status = if f.code == "cf_offline" { StatusCode::BAD_GATEWAY } else { StatusCode::CONFLICT };
        AdminErr::new(status, f.code, &f.said)
    }
}

/// Which permission a request needs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum For {
    Zone,
    Dns,
    Tunnel,
}

struct Api<'a> {
    at: &'a str,
    token: &'a str,
}

fn is_token(t: &str) -> bool {
    (20..=300).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

impl Api<'_> {
    /// (status, the whole answer). `Err`: nobody answered.
    fn raw(&self, method: &str, path: &str, body: Option<Value>) -> Result<(u16, Value), Fail> {
        let off = |why: folio_log::Value| {
            folio_log::warn("home: no answer from Cloudflare", &[("error", why)]);
            Fail::is("cf_offline")
        };
        let r = axum::http::Request::builder().method(method).uri(format!("{}{path}", self.at)).header("authorization", format!("Bearer {}", self.token)).header("content-type", "application/json");
        let r = match body {
            Some(b) => web::agent().run(r.body(b.to_string()).map_err(|_| Fail::is("cf_token"))?),
            None => web::agent().run(r.body(()).map_err(|_| Fail::is("cf_token"))?),
        };
        let mut r = r.map_err(|e| off(folio_log::text(e.to_string())))?;
        let status = r.status().as_u16();
        let v = r.body_mut().read_to_string().ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
        if status >= 500 || status == 429 {
            return Err(off(i64::from(status).into()));
        }
        Ok((status, v))
    }

    /// The `result` of the answer, or what is missing for it.
    fn ask(&self, need: For, method: &str, path: &str, body: Option<Value>) -> Result<Value, Fail> {
        let (status, mut v) = self.raw(method, path, body)?;
        if (200..300).contains(&status) && v["success"].as_bool() != Some(false) {
            return Ok(v["result"].take());
        }
        let e = &v["errors"][0];
        folio_log::warn("home: Cloudflare says no", &[("status", i64::from(status).into()), ("code", e["code"].as_i64().unwrap_or(0).into())]);
        Err(match (status, need) {
            // The first thing asked with a token: is it the token, or what it may do?
            (400 | 401 | 403, For::Zone) => Fail::is(if self.good() { "cf_need_zone" } else { "cf_token" }),
            (401, _) => Fail::is("cf_token"),
            (403, For::Dns) => Fail::is("cf_need_dns"),
            (403, For::Tunnel) => Fail::is("cf_need_tunnel"),
            (404, _) => Fail::is("cf_gone"),
            _ => Fail { code: "cf_said", said: e["message"].as_str().unwrap_or_default().chars().filter(|c| !c.is_control()).take(200).collect() },
        })
    }

    fn good(&self) -> bool {
        self.raw("GET", "/user/tokens/verify", None).is_ok_and(|(s, v)| s == 200 && v["result"]["status"] == "active")
    }

    /// (the zone's name, its id, its account's) of the domain `name` belongs to.
    fn zone(&self, name: &str) -> Result<(String, String, String), Fail> {
        for z in zones(name) {
            let v = self.ask(For::Zone, "GET", &format!("/zones?name={z}"), None)?;
            let found = v.as_array().into_iter().flatten().find(|r| r["name"] == z && r["status"] == "active");
            if let Some((id, account)) = found.and_then(|r| Some((id(&r["id"])?, id(&r["account"]["id"])?))) {
                return Ok((z.into(), id, account));
            }
        }
        Err(Fail::is("cf_zone"))
    }

    /// The records that say where a name leads.
    fn records(&self, zone: &str, name: &str) -> Result<Vec<Value>, Fail> {
        let v = self.ask(For::Dns, "GET", &format!("/zones/{zone}/dns_records?name={name}"), None)?;
        Ok(v.as_array().into_iter().flatten().filter(|r| matches!(r["type"].as_str(), Some("A" | "AAAA" | "CNAME")) && id(&r["id"]).is_some()).cloned().collect())
    }

    /// Lead `want.name` where it says. With somebody else's record there and without `replace`, that one, as it was.
    fn lead(&self, zone: &str, mark: &str, want: &Value, replace: bool) -> Result<Option<Value>, Fail> {
        let there = self.records(zone, want["name"].as_str().unwrap_or_default())?;
        if let Some(r) = there.iter().find(|r| r["comment"] != mark).filter(|_| !replace) {
            return Ok(Some(r.clone()));
        }
        let at = |r: &Value| format!("/zones/{zone}/dns_records/{}", id(&r["id"]).unwrap_or_default());
        let same = there.iter().position(|r| r["type"] == want["type"]);
        let mut gone = Vec::new();
        let put_back = |gone: &[Value]| {
            for r in gone {
                let was = json!({ "type": r["type"], "name": r["name"], "content": r["content"], "proxied": r["proxied"], "ttl": r["ttl"], "comment": r["comment"] });
                let _ = self.ask(For::Dns, "POST", &format!("/zones/{zone}/dns_records"), Some(was));
            }
        };
        // Two kinds of record cannot be there at once: the others go first, and come back if the new one is refused.
        for r in there.iter().enumerate().filter(|(i, _)| Some(*i) != same).map(|(_, r)| r) {
            if let Err(e) = self.ask(For::Dns, "DELETE", &at(r), None) {
                put_back(&gone);
                return Err(e);
            }
            gone.push(r.clone());
        }
        let fits = |r: &Value| ["content", "proxied", "comment"].iter().all(|k| r[k] == want[k]);
        let r = match same.map(|i| &there[i]) {
            Some(r) if fits(r) => return Ok(None),
            Some(r) => self.ask(For::Dns, "PATCH", &at(r), Some(want.clone())),
            None => self.ask(For::Dns, "POST", &format!("/zones/{zone}/dns_records"), Some(want.clone())),
        };
        if let Err(e) = r {
            put_back(&gone);
            return Err(e);
        }
        Ok(None)
    }

    /// The tunnel called `name`, made if there is none: (its id, its token, it is new).
    fn tunnel(&self, account: &str, name: &str) -> Result<(String, String, bool), Fail> {
        let at = format!("/accounts/{account}/cfd_tunnel");
        let strange = || Fail { code: "cf_said", said: String::new() };
        let v = self.ask(For::Tunnel, "GET", &format!("{at}?name={name}&is_deleted=false"), None)?;
        if let Some(i) = v.as_array().into_iter().flatten().find(|t| t["name"] == name).and_then(|t| id(&t["id"])) {
            let t = self.ask(For::Tunnel, "GET", &format!("{at}/{i}/token"), None)?;
            return Ok((i, t.as_str().filter(|t| !t.is_empty()).ok_or_else(strange)?.into(), false));
        }
        let v = self.ask(For::Tunnel, "POST", &at, Some(json!({ "name": name, "config_src": "cloudflare" })))?;
        let i = id(&v["id"]).ok_or_else(strange)?;
        match v["token"].as_str().filter(|t| !t.is_empty()) {
            Some(t) => Ok((i, t.into(), true)),
            None => self.ask(For::Tunnel, "GET", &format!("{at}/{i}/token"), None)?.as_str().map(|t| (i, t.into(), true)).ok_or_else(strange),
        }
    }

    /// Everything that comes for the server's name goes to Folio's port, and nothing else goes anywhere: never to the
    /// panel's.
    fn ways_in(&self, account: &str, tunnel: &str, names: &[&str], to: &str) -> Result<(), Fail> {
        let mut ways: Vec<Value> = names.iter().filter(|n| !n.is_empty()).map(|n| json!({ "hostname": n, "service": to, "originRequest": {} })).collect();
        ways.push(json!({ "service": "http_status:404" }));
        let all = json!({ "config": { "ingress": ways } });
        self.ask(For::Tunnel, "PUT", &format!("/accounts/{account}/cfd_tunnel/{tunnel}/configurations"), Some(all)).map(drop)
    }

    fn end_tunnel(&self, account: &str, tunnel: &str) -> Result<(), Fail> {
        let at = format!("/accounts/{account}/cfd_tunnel/{tunnel}");
        // One with connections is not deleted, and the last ones take a while to be forgotten.
        self.ask(For::Tunnel, "DELETE", &format!("{at}/connections"), None).or_else(not_there)?;
        self.ask(For::Tunnel, "DELETE", &at, None).or_else(not_there).map(drop)
    }

    /// Remove what Folio made, and only that.
    fn remove(&self, g: &Gone, mark: &str) -> Result<(), Fail> {
        if !g.domain.is_empty() {
            for r in self.records(&g.zone, &g.domain).or_else(|e| if e.code == "cf_gone" { Ok(Vec::new()) } else { Err(e) })?.iter().filter(|r| r["comment"] == mark) {
                self.ask(For::Dns, "DELETE", &format!("/zones/{}/dns_records/{}", g.zone, id(&r["id"]).unwrap_or_default()), None).or_else(not_there)?;
            }
        }
        if g.tunnel.is_empty() { Ok(()) } else { self.end_tunnel(&g.account, &g.tunnel) }
    }
}

fn not_there(e: Fail) -> Result<Value, Fail> {
    if e.code == "cf_gone" { Ok(Value::Null) } else { Err(e) }
}

/// An id of theirs, fit to go in an address.
fn id(v: &Value) -> Option<String> {
    v.as_str().filter(|s| (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')).map(str::to_string)
}

/// The zone of `name`, if its name servers are Cloudflare's. Only the name is told to whoever answers.
fn on_cloudflare(at: &At, name: &str) -> Result<Option<String>> {
    for z in zones(name) {
        let mut r = web::agent().get(format!("{}?name={z}&type=NS", at.dns)).header("accept", "application/dns-json").call()?;
        anyhow::ensure!(r.status().is_success(), "status {}", r.status());
        let v: Value = serde_json::from_str(&r.body_mut().read_to_string()?)?;
        let all: Vec<String> = v["Answer"]
            .as_array()
            .into_iter()
            .flatten()
            // 2: NS. Of this very name, and not of another it leads to.
            .filter(|a| a["type"] == 2 && a["name"].as_str().is_some_and(|n| n.trim_end_matches('.').eq_ignore_ascii_case(z)))
            .filter_map(|a| Some(a["data"].as_str()?.trim_end_matches('.').to_ascii_lowercase()))
            .collect();
        if !all.is_empty() {
            return Ok(all.iter().all(|s| s.ends_with(SERVERS)).then(|| z.to_string()));
        }
    }
    Ok(None)
}

/// The address the internet sees home at.
fn public_ip(at: &At) -> Result<Ipv4Addr> {
    let mut r = web::agent().get(&at.ip).call()?;
    anyhow::ensure!(r.status().is_success(), "status {}", r.status());
    let t = r.body_mut().read_to_string()?;
    let ip = t.lines().find_map(|l| l.strip_prefix("ip=")).ok_or_else(|| anyhow::anyhow!("no address in the answer"))?;
    Ok(ip.trim().parse()?)
}

/// Not one of a network inside, nor of an operator that shares one among many (RFC 6598).
fn is_ones_own(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    !(ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_multicast() || ip.is_broadcast() || a == 0 || (a == 100 && (64..128).contains(&b)))
}

/// Folio's port as the tunnel's program, in this same computer, finds it.
fn folios_port(app: &App) -> String {
    let at = app.cfg.listen;
    let ip = if at.ip().is_unspecified() { std::net::IpAddr::V4(Ipv4Addr::LOCALHOST) } else { at.ip() };
    format!("http://{}", std::net::SocketAddr::new(ip, at.port()))
}

fn record(l: &Link, mark: &str) -> Value {
    match l.by {
        By::Tunnel => json!({ "type": "CNAME", "name": l.domain, "content": format!("{}.cfargotunnel.com", l.tunnel), "ttl": 1, "proxied": true, "comment": mark }),
        By::Direct => json!({ "type": "A", "name": l.domain, "content": l.ip, "ttl": 1, "proxied": false, "comment": mark }),
    }
}

// ------------------------------------------------------------------ keeping it

/// The tunnel's program, if that is how people come.
pub(crate) fn tunnel(app: &App) -> Option<tunnel::Tunnel> {
    let h = app.home.as_ref()?;
    let l = h.cloudflare().link.filter(|l| l.by == By::Tunnel && h.settings().way == Way::Tunnel)?;
    let Some(p) = tunnel::program(app.cfg.cloudflared.as_deref()) else {
        folio_log::error("home: there is no cloudflared here: the tunnel does not start", &[]);
        h.tunnel_down.store(true, Ordering::SeqCst);
        return None;
    };
    Some(tunnel::Tunnel::start(p, l.tunnel_token, l.domain, h.tunnel_down.clone()))
}

/// Once at the start, everything as it should be; later, only the address of home if it is another.
fn look_after(app: &App, first: bool) -> Result<(), Fail> {
    let (Some(h), at) = (&app.home, &app.cfg.cloudflare) else { return Ok(()) };
    let kept = h.cloudflare();
    let Some(mut l) = kept.link else { return Ok(()) };
    let pages = h.settings().pages;
    let moved = kept.pages.as_ref().map_or("", |p| p.0.as_str()) != pages;
    let first = first || moved;
    let api = Api { at: &at.api, token: &l.token };
    if l.by == By::Tunnel {
        if !first {
            return Ok(());
        }
        api.ways_in(&l.account, &l.tunnel, &[&l.domain, &pages], &folios_port(app))?;
    } else {
        let ip = public_ip(at).map_err(|e| {
            folio_log::info("home: the address of home is not known now", &[("error", folio_log::err(&e))]);
            Fail::is("cf_offline")
        })?;
        if !is_ones_own(ip) {
            return Err(Fail::is("cf_shared"));
        }
        if !first && l.ip == ip.to_string() {
            return Ok(());
        }
        l.ip = ip.to_string();
    }
    if api.lead(&l.zone, &h.mark(), &record(&l, &h.mark()), false)?.is_some() {
        return Err(Fail::is("cf_other"));
    }
    // The pages' name leads where the server's does.
    let mut led = None;
    if !pages.is_empty() {
        let zone = match api.zone(&pages) {
            Ok((_, zone, _)) => zone,
            // It is somewhere else, and whoever has it leads it here.
            Err(e) if e.code == "cf_zone" => String::new(),
            Err(e) => return Err(e),
        };
        if !zone.is_empty() && api.lead(&zone, &h.mark(), &record(&Link { domain: pages.clone(), ..l.clone() }, &h.mark()), false)?.is_some() {
            return Err(Fail::is("cf_other"));
        }
        led = Some((pages, zone));
    }
    if moved {
        let db = app.db.lock().unwrap_or_else(|e| e.into_inner());
        let mut k = h.cloudflare();
        if k.link.as_ref().is_some_and(|x| x.token == l.token) {
            k.no_pages(&l);
            k.pages = led;
            if let Err(e) = h.set_cloudflare(&db, k) {
                folio_log::error("home: the name of the pages could not be kept", &[("error", folio_log::err(&e))]);
            }
        }
    }
    if l.by == By::Direct {
        folio_log::info("home: the name leads to the address of home", &[]);
        let db = app.db.lock().unwrap_or_else(|e| e.into_inner());
        let mut k = h.cloudflare();
        if k.link.as_ref().is_some_and(|x| x.ip != l.ip) {
            k.link = Some(l);
            if let Err(e) = h.set_cloudflare(&db, k) {
                folio_log::error("home: the address of home could not be kept", &[("error", folio_log::err(&e))]);
            }
        }
    }
    Ok(())
}

/// Remove what is no longer used. True: nothing is left to do.
fn tidy(app: &App) -> bool {
    let Some(h) = &app.home else { return true };
    let mut done = Vec::new();
    for g in h.cloudflare().gone {
        match (Api { at: &app.cfg.cloudflare.api, token: &g.token }).remove(&g, &h.mark()) {
            Ok(()) => {
                folio_log::info("home: what Folio made in Cloudflare was removed", &[]);
                done.push((g, false));
            }
            // Trying again with the same token would be the same.
            Err(e) if ["cf_token", "cf_need_dns", "cf_need_tunnel"].contains(&e.code) => done.push((g, true)),
            Err(_) => {}
        }
    }
    let db = app.db.lock().unwrap_or_else(|e| e.into_inner());
    let mut k = h.cloudflare();
    if !done.is_empty() {
        k.gone.retain(|g| !done.iter().any(|(d, _)| d == g));
        for (g, _) in done.into_iter().filter(|d| d.1) {
            let name = if g.domain.is_empty() { format!("{}…", &g.tunnel[..g.tunnel.len().min(8)]) } else { g.domain };
            if !k.left.contains(&name) {
                k.left.push(name);
            }
        }
        if let Err(e) = h.set_cloudflare(&db, k.clone()) {
            folio_log::error("home: what was removed could not be kept", &[("error", folio_log::err(&e))]);
        }
    }
    k.gone.is_empty()
}

/// While the server runs.
pub(crate) async fn watch(app: Arc<App>) {
    let Some(h) = app.home.clone() else { return };
    let mut first = true;
    loop {
        let a = app.clone();
        let one = h.asking.lock().await;
        let r = tokio::task::spawn_blocking(move || (tidy(&a), look_after(&a, first))).await;
        drop(one);
        let Ok((tidied, r)) = r else { return };
        first = first && r.is_err();
        // Without internet there is nothing to change; the tunnel's program tries again by itself.
        h.wrong(r.as_ref().err().map(|e| e.code).filter(|c| *c != "cf_offline"));
        let wait = if tidied && r.is_ok() { app.cfg.cloudflare.every } else { AGAIN.min(app.cfg.cloudflare.every) };
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = h.cloudflare_now.notified() => {}
        }
    }
}

// ------------------------------------------------------------------ the panel's part

#[derive(Deserialize)]
pub struct Look {
    domain: String,
}

fn clean(domain: &str) -> String {
    domain.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// Is that name on Cloudflare? `null`: it is not known (no internet, or it cannot be asked).
pub async fn look(State(a): State<Arc<Admin>>, Body(req): Body<Look>) -> Res {
    let domain = clean(&req.domain);
    if !is_domain(&domain) {
        return Ok(Json(json!({ "cloudflare": false })).into_response());
    }
    if !crate::account::under_limit(&a.app, "home-cloudflare-look".into(), 240) {
        return Err(AdminErr::new(StatusCode::TOO_MANY_REQUESTS, "wait", "too many tries"));
    }
    let app = a.app.clone();
    let v = blocking(move || {
        Ok(match on_cloudflare(&app.cfg.cloudflare, &domain) {
            Ok(None) => json!({ "cloudflare": false }),
            Ok(Some(z)) => json!({ "cloudflare": true, "zone": z, "shallow": shallow(&domain, &z), "program": tunnel::program(app.cfg.cloudflared.as_deref()).is_some(), "token_page": TOKEN_PAGE }),
            Err(e) => {
                folio_log::info("home: the name servers could not be asked for", &[("error", folio_log::err(&e))]);
                json!({ "cloudflare": null })
            }
        })
    })
    .await?;
    Ok(Json(v).into_response())
}

#[derive(Deserialize)]
pub struct Setup {
    by: By,
    domain: String,
    /// Empty: the one there is.
    #[serde(default)]
    token: String,
    /// What the name has now may be changed.
    #[serde(default)]
    replace: bool,
}

enum Made {
    Restarting,
    Same,
    /// The name leads somewhere else, and nobody said to change it.
    There(Value),
}

pub async fn setup(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, headers: HeaderMap, Body(req): Body<Setup>) -> Res {
    if !crate::account::under_limit(&a.app, "home-cloudflare".into(), 60) {
        return Err(AdminErr::new(StatusCode::TOO_MANY_REQUESTS, "wait", "too many tries"));
    }
    let h = home(&a).clone();
    let _one = h.asking.lock().await;
    let (app, h2) = (a.app.clone(), h.clone());
    let made = blocking(move || Ok(make(&app, &h2, &who, req))).await??;
    match made {
        Made::There(r) => return Ok(Json(json!({ "there": { "type": r["type"], "content": r["content"] } })).into_response()),
        Made::Restarting => h.restart(),
        Made::Same => h.cloudflare_now.notify_one(),
    }
    h.wrong(None);
    get(State(a), headers).await
}

fn make(app: &App, h: &Arc<Home>, who: &AdminWho, req: Setup) -> Result<Made, AdminErr> {
    let db = || app.db.lock().unwrap_or_else(|e| e.into_inner());
    let (domain, at) = (clean(&req.domain), &app.cfg.cloudflare);
    if !is_domain(&domain) {
        return Err(AdminErr::bad("domain"));
    }
    let before = h.cloudflare();
    let token = match (req.token.trim(), &before.link) {
        ("", Some(l)) => l.token.clone(),
        (t, _) if is_token(t) => t.to_string(),
        _ => return Err(Fail::is("cf_token").into()),
    };
    if req.by == By::Tunnel && tunnel::program(app.cfg.cloudflared.as_deref()).is_none() {
        return Err(Fail::is("cf_no_program").into());
    }
    let busy = || AdminErr::conflict("a backup is being made");
    if crate::admin::health::running(app) {
        return Err(busy());
    }
    // Something of somebody else's goes away: as with what deletes, the password again once the wizard is over.
    if req.replace && h.settings().ready && !db().take_confirmation(&who.token_hash)? {
        return Err(AdminErr::confirm());
    }
    let (api, mark) = (Api { at: &at.api, token: &token }, h.mark());
    let (name, zone, account) = api.zone(&domain)?;
    let mut l = Link { by: req.by, domain: domain.clone(), zone, account, token: token.clone(), tunnel: String::new(), tunnel_token: String::new(), ip: String::new() };
    if l.by == By::Tunnel && !shallow(&domain, &name) {
        return Err(Fail::is("cf_deep").into());
    }
    // Nothing is made until it is known that it can be.
    if let Some(r) = api.records(&l.zone, &domain)?.into_iter().find(|r| r["comment"] != mark).filter(|_| !req.replace) {
        return Ok(Made::There(r));
    }
    let mut new = false;
    if l.by == By::Tunnel {
        (l.tunnel, l.tunnel_token, new) = api.tunnel(&l.account, &format!("folio-{}", &h.key_tag[..12]))?;
    } else {
        let ip = public_ip(at).map_err(|_| Fail::is("cf_offline"))?;
        if !is_ones_own(ip) {
            return Err(Fail::is("cf_shared").into());
        }
        l.ip = ip.to_string();
    }
    let undo = |e: Fail| {
        if new {
            let _ = api.end_tunnel(&l.account, &l.tunnel);
        }
        AdminErr::from(e)
    };
    if l.by == By::Tunnel {
        api.ways_in(&l.account, &l.tunnel, &[&domain, &h.settings().pages], &folios_port(app)).map_err(undo)?;
    }
    if let Some(r) = api.lead(&l.zone, &mark, &record(&l, &mark), req.replace).map_err(undo)? {
        return Ok(Made::There(r));
    }

    let mut db = db();
    let old = h.settings();
    let s = Settings { way: if l.by == By::Tunnel { Way::Tunnel } else { Way::Domain }, domain, ..old.clone() };
    // The tunnel's program reads its token when it starts.
    let mut k = h.cloudflare();
    let again = old.restarts(&s) || k.link.as_ref().is_some_and(|b| b.tunnel_token != l.tunnel_token);
    k.relink(l);
    h.set_cloudflare(&db, k)?;
    keep(app, &mut db, s)?;
    db.log_admin(&who.email, "srv", "settings", json!({ "fields": ["way", "domain"] }))?;
    folio_log::info("home: the address was set up in Cloudflare", &[("tunnel", (req.by == By::Tunnel).into())]);
    Ok(if again { Made::Restarting } else { Made::Same })
}

/// From now on its owner does it by hand: what Folio made goes away.
pub async fn stop(State(a): State<Arc<Admin>>, Extension(who): Extension<AdminWho>, headers: HeaderMap) -> Res {
    let h = home(&a).clone();
    let _one = h.asking.lock().await;
    let app = a.app.clone();
    let again = a
        .app
        .db(move |db| {
            let h = app.home.as_ref().expect("this edition");
            let (mut k, old) = (h.cloudflare(), h.settings());
            k.unlink();
            h.set_cloudflare(db, k)?;
            db.log_admin(&who.email, "srv", "settings", json!({ "fields": ["way"] }))?;
            if old.way == Way::Tunnel {
                keep(&app, db, Settings { way: Way::Home, ..old })?;
                return Ok(true);
            }
            Ok(false)
        })
        .await?;
    h.wrong(None);
    if again { h.restart() } else { h.cloudflare_now.notify_one() }
    get(State(a), headers).await
}

/// The owner knows what is left there.
pub async fn seen(State(a): State<Arc<Admin>>, headers: HeaderMap) -> Res {
    let app = a.app.clone();
    a.app
        .db(move |db| {
            let h = app.home.as_ref().expect("this edition");
            let mut k = h.cloudflare();
            k.left.clear();
            h.set_cloudflare(db, k)
        })
        .await?;
    get(State(a), headers).await
}

/// Is the tunnel up, and does the server answer through it? It waits a while for one just made.
pub(crate) fn check_tunnel(app: &App, domain: &str) -> Result<(bool, bool), Fail> {
    let Some(l) = app.home.as_ref().and_then(|h| h.cloudflare().link).filter(|l| l.by == By::Tunnel && l.domain == domain) else { return Err(Fail::is("cf_gone")) };
    let (api, from) = (Api { at: &app.cfg.cloudflare.api, token: &l.token }, Instant::now());
    loop {
        let v = api.ask(For::Tunnel, "GET", &format!("/accounts/{}/cfd_tunnel/{}", l.account, l.tunnel), None)?;
        // `degraded`: some of its connections, and people come in all the same.
        if matches!(v["status"].as_str(), Some("healthy" | "degraded")) {
            break;
        }
        if from.elapsed() > TUNNEL_UP {
            return Ok((false, false));
        }
        std::thread::sleep(Duration::from_millis(1500));
    }
    for n in 0..4 {
        if n > 0 {
            std::thread::sleep(Duration::from_secs(2));
        }
        if web::answers(domain).unwrap_or(false) {
            return Ok((true, true));
        }
    }
    Ok((true, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_domain_is_looked_for_from_the_name_up() {
        assert_eq!(zones("a.b.example.org").collect::<Vec<_>>(), ["a.b.example.org", "b.example.org", "example.org"]);
        assert_eq!(zones("example.org").collect::<Vec<_>>(), ["example.org"]);
        assert!(shallow("example.org", "example.org") && shallow("folio.example.org", "example.org"));
        assert!(!shallow("a.folio.example.org", "example.org") && !shallow("folioexample.org", "example.org"));
    }

    #[test]
    fn an_address_shared_among_many_is_not_ones_own() {
        for ip in ["203.0.113.4", "100.63.0.1", "100.128.0.1", "8.8.8.8"] {
            assert!(is_ones_own(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["100.64.0.1", "100.127.255.255", "10.0.0.1", "192.168.1.2", "172.16.0.1", "127.0.0.1", "0.1.2.3", "169.254.1.1"] {
            assert!(!is_ones_own(ip.parse().unwrap()), "{ip}");
        }
    }

    fn link(by: By, domain: &str, tunnel: &str) -> Link {
        Link { by, domain: domain.into(), zone: "z".into(), account: "a".into(), token: "old".into(), tunnel: tunnel.into(), tunnel_token: String::new(), ip: String::new() }
    }

    #[test]
    fn what_the_new_way_uses_is_not_removed() {
        let left = |k: &Kept| k.gone.iter().map(|g| (g.domain.clone(), g.tunnel.clone(), g.token.clone())).collect::<Vec<_>>();
        let of = |d: &str, t: &str, k: &str| (d.to_string(), t.to_string(), k.to_string());
        let mut k = Kept::default();
        k.relink(link(By::Tunnel, "a.example.org", "t1"));
        k.relink(link(By::Tunnel, "a.example.org", "t1"));
        assert_eq!(left(&k), []);
        // Another name, the same tunnel; then the same name without it.
        k.relink(link(By::Tunnel, "b.example.org", "t1"));
        assert_eq!(left(&k), [of("a.example.org", "", "old")]);
        k.relink(Link { token: "new".into(), ..link(By::Direct, "b.example.org", "") });
        assert_eq!(left(&k), [of("a.example.org", "", "new"), of("", "t1", "new")]);
        k.relink(link(By::Direct, "a.example.org", ""));
        assert_eq!(left(&k), [of("", "t1", "old"), of("b.example.org", "", "old")]);
        k.unlink();
        assert!(k.link.is_none() && k.gone.len() == 3);
        assert!(!k.seen(None).to_string().contains("old"));
    }

    #[test]
    fn a_token_is_one_word() {
        assert!(is_token(&"aB3-_".repeat(8)));
        for bad in ["", "short", "with a space in the middle of it", "with\r\nheader: x and more of it", "ñandúñandúñandúñandú"] {
            assert!(!is_token(bad), "{bad}");
        }
    }
}
