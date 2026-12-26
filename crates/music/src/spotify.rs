//! Spotify's Web API: `https://developer.spotify.com/personal/documentation/web-api`, read on 2026-12-26.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::{Cover, Device, Error, Kind, Playing, Repeat, Result, Shelf, Track};

/// The songs of a page.
pub const PAGE: usize = 50;
const MAX: u64 = 16 << 20;

/// Debug builds may point everything at a server of this machine: `FOLIO_TEST_SPOTIFY=http://127.0.0.1:<port>`.
#[cfg(debug_assertions)]
fn test() -> Option<String> {
    std::env::var("FOLIO_TEST_SPOTIFY").ok().filter(|v| v.starts_with("http://127.0.0.1:"))
}
#[cfg(not(debug_assertions))]
fn test() -> Option<String> {
    None
}

pub(crate) fn accounts() -> String {
    test().unwrap_or_else(|| "https://accounts.spotify.com".into())
}

fn agent(redirects: u32) -> ureq::Agent {
    ureq::Agent::config_builder().max_redirects(redirects).http_status_as_error(false).timeout_global(Some(Duration::from_secs(25))).user_agent("Folio").build().into()
}

/// The permission changed: this one is kept instead of the one before, which is no longer good.
type Keep = Box<dyn Fn(&str) + Send + Sync>;

pub struct Client {
    agent: ureq::Agent,
    id: String,
    refresh: Mutex<Zeroizing<String>>,
    access: Mutex<Option<(Zeroizing<String>, Instant)>>,
    keep: Keep,
    api: String,
}

/// Some songs, and where the next ones begin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Songs {
    pub tracks: Vec<Track>,
    pub next: Option<usize>,
    /// How many there are in all.
    pub total: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub tracks: Vec<Track>,
    pub artists: Vec<Shelf>,
    pub albums: Vec<Shelf>,
    pub lists: Vec<Shelf>,
}

fn form(agent: &ureq::Agent, pairs: &[(&str, &str)]) -> Result<Value> {
    let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish();
    let mut r = agent.post(format!("{}/api/token", accounts())).header("Content-Type", "application/x-www-form-urlencoded").send(body).map_err(|_| Error::Network)?;
    let status = r.status().as_u16();
    let v: Value = r.body_mut().with_config().limit(1 << 20).read_to_string().ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    if status == 200 {
        return Ok(v);
    }
    let code = v.get("error").and_then(Value::as_str).unwrap_or("");
    folio_log::warn("music: Spotify refused the permission", &[("status", status.into()), ("error", folio_log::text(code))]);
    Err(match (status, code) {
        (_, "invalid_grant") => Error::SignedOut,
        (429, _) => Error::Busy(60),
        (s, _) if s >= 500 => Error::Network,
        (s, _) => Error::Refused(s),
    })
}

/// The permission for the code the browser brought: what is kept (in the keyring) to sign in again.
pub fn exchange(client: &str, code: &str, redirect: &str, verifier: &str) -> Result<Zeroizing<String>> {
    let v = form(&agent(0), &[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", redirect), ("client_id", client), ("code_verifier", verifier)])?;
    v.get("refresh_token").and_then(Value::as_str).map(|t| Zeroizing::new(t.to_string())).ok_or(Error::Odd)
}

impl Client {
    pub fn new(client: &str, refresh: Zeroizing<String>, keep: Keep) -> Self {
        let api = test().unwrap_or_else(|| "https://api.spotify.com".into()) + "/v1";
        Self { agent: agent(0), id: client.into(), refresh: Mutex::new(refresh), access: Mutex::new(None), keep, api }
    }

    fn token(&self, again: bool) -> Result<Zeroizing<String>> {
        // One at a time: a permission that is renewed twice at once is lost.
        let mut a = self.access.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((t, until)) = a.as_ref()
            && !again
            && Instant::now() < *until
        {
            return Ok(t.clone());
        }
        let mut refresh = self.refresh.lock().unwrap_or_else(|e| e.into_inner());
        let v = form(&self.agent, &[("grant_type", "refresh_token"), ("refresh_token", &refresh), ("client_id", &self.id)])?;
        let t = Zeroizing::new(v.get("access_token").and_then(Value::as_str).ok_or(Error::Odd)?.to_string());
        if let Some(new) = v.get("refresh_token").and_then(Value::as_str).filter(|n| *n != refresh.as_str()) {
            (self.keep)(new);
            *refresh = Zeroizing::new(new.to_string());
        }
        let secs = v.get("expires_in").and_then(Value::as_u64).unwrap_or(3600).max(120) - 60;
        *a = Some((t.clone(), Instant::now() + Duration::from_secs(secs)));
        Ok(t)
    }

    fn call(&self, method: &str, path: &str, query: &[(&str, &str)], body: Option<Value>) -> Result<Value> {
        let mut again = false;
        loop {
            let token = self.token(again)?;
            match self.once(method, path, query, body.as_ref(), &token) {
                Err(Error::SignedOut) if !again => again = true,
                r => return r,
            }
        }
    }

    fn once(&self, method: &str, path: &str, query: &[(&str, &str)], body: Option<&Value>, token: &str) -> Result<Value> {
        let mut u = url::Url::parse(&format!("{}{path}", self.api)).map_err(|_| Error::Odd)?;
        if !query.is_empty() {
            u.query_pairs_mut().extend_pairs(query);
        }
        let text = body.map(Value::to_string).unwrap_or_default();
        let mut b = ureq::http::Request::builder().method(method).uri(u.as_str()).header("Authorization", format!("Bearer {token}"));
        if body.is_some() {
            b = b.header("Content-Type", "application/json");
        }
        let t0 = Instant::now();
        let sent = if method == "GET" {
            self.agent.run(b.body(ureq::SendBody::none()).map_err(|_| Error::Odd)?)
        } else {
            b = b.header("Content-Length", text.len().to_string());
            self.agent.run(b.body(ureq::SendBody::from_owned_reader(std::io::Cursor::new(text.into_bytes()))).map_err(|_| Error::Odd)?)
        };
        let mut r = sent.map_err(|_| Error::Network)?;
        let status = r.status().as_u16();
        let wait = r.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse().ok());
        let text = r.body_mut().with_config().limit(MAX).read_to_string().map_err(|_| Error::Network)?;
        let e = match status {
            // (the orders of the player answer nothing, or something that is not JSON)
            200..=299 => return Ok(serde_json::from_str(&text).unwrap_or(Value::Null)),
            401 => Error::SignedOut,
            403 => Error::NotAllowed,
            404 if path.starts_with("/me/player") => Error::NoDevice,
            404 => Error::Gone,
            429 if text.contains("QUOTA_EXCEEDED") => Error::Busy(3600),
            429 => Error::Busy(wait.unwrap_or(30)),
            500.. => Error::Network,
            s => Error::Refused(s),
        };
        // The first word of the path and no more: the rest names what is heard.
        let what = path.split('/').nth(1).unwrap_or("").to_string();
        folio_log::warn("music: Spotify refused", &[("what", folio_log::text(&what)), ("status", status.into()), ("ms", folio_log::ms(t0.elapsed()))]);
        Err(e)
    }

    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        self.call("GET", path, query, None)
    }

    /// The name of the account.
    pub fn me(&self) -> Result<String> {
        let v = self.get("/me", &[])?;
        Ok(s(&v, "display_name").or_else(|| s(&v, "id")).unwrap_or_default())
    }

    pub fn search(&self, words: &str) -> Result<Found> {
        let q: String = words.chars().take(250).collect();
        let v = self.get("/search", &[("q", &q), ("type", "track,artist,album,playlist"), ("limit", "10")])?;
        let of = |k: &str, kind| items(&v[k]).filter_map(|i| shelf(i, kind)).collect();
        Ok(Found { tracks: items(&v["tracks"]).filter_map(track).collect(), artists: of("artists", Kind::Artist), albums: of("albums", Kind::Album), lists: of("playlists", Kind::List) })
    }

    /// The person's lists, up to `max`.
    pub fn lists(&self, max: usize) -> Result<Vec<Shelf>> {
        self.pages("/me/playlists", max, |i| shelf(i, Kind::List))
    }

    pub fn albums(&self, max: usize) -> Result<Vec<Shelf>> {
        self.pages("/me/albums", max, |i| shelf(&i["album"], Kind::Album))
    }

    /// The first ones: they come by another way that has no numbers.
    pub fn artists(&self) -> Result<Vec<Shelf>> {
        let v = self.get("/me/following", &[("type", "artist"), ("limit", "50")])?;
        Ok(items(&v["artists"]).filter_map(|i| shelf(i, Kind::Artist)).collect())
    }

    fn pages(&self, path: &str, max: usize, f: impl Fn(&Value) -> Option<Shelf>) -> Result<Vec<Shelf>> {
        let (mut out, mut at) = (Vec::new(), 0);
        while at < max {
            let v = self.get(path, &[("limit", "50"), ("offset", &at.to_string())])?;
            let n = items(&v).count();
            out.extend(items(&v).filter_map(&f));
            at += n;
            if n == 0 || v["next"].is_null() {
                break;
            }
        }
        Ok(out)
    }

    /// Each song once, the latest first.
    pub fn recent(&self) -> Result<Vec<Track>> {
        let v = self.get("/me/player/recently-played", &[("limit", "50")])?;
        let mut out: Vec<Track> = Vec::new();
        for t in items(&v).filter_map(|i| track(&i["track"])) {
            if !out.iter().any(|o| o.uri == t.uri) {
                out.push(t);
            }
        }
        Ok(out)
    }

    /// How many songs the person likes.
    pub fn liked_count(&self) -> Result<u32> {
        Ok(self.get("/me/tracks", &[("limit", "1")])?["total"].as_u64().unwrap_or(0) as u32)
    }

    /// What is in a list, an album or what is liked, from `from`.
    pub fn songs(&self, of: &Shelf, from: usize) -> Result<Songs> {
        let id = crate::spotify_ref(&of.uri).map(|r| r.1).unwrap_or_default();
        let path = match of.kind {
            Kind::List => format!("/playlists/{id}/items"),
            Kind::Album => format!("/albums/{id}/tracks"),
            Kind::Liked => "/me/tracks".to_string(),
            Kind::Artist => return Ok(Songs::default()),
        };
        let v = self.get(&path, &[("limit", &PAGE.to_string()), ("offset", &from.to_string())])?;
        let n = items(&v).count();
        let tracks = items(&v)
            .filter_map(|i| match of.kind {
                Kind::List => track(i.get("item").unwrap_or(&i["track"])),
                Kind::Liked => track(&i["track"]),
                // The songs of an album do not say which.
                _ => track(i).map(|t| Track { album: of.name.clone(), cover: of.cover.clone(), ..t }),
            })
            .collect();
        Ok(Songs { tracks, next: (n > 0 && !v["next"].is_null()).then_some(from + n), total: v["total"].as_u64().map(|n| n as u32) })
    }

    pub fn albums_of(&self, artist: &str) -> Result<Vec<Shelf>> {
        let id = crate::spotify_ref(artist).ok_or(Error::Gone)?.1;
        let mut out: Vec<Shelf> = Vec::new();
        for from in ["0", "10", "20"] {
            let v = self.get(&format!("/artists/{id}/albums"), &[("include_groups", "album,single"), ("limit", "10"), ("offset", from)])?;
            out.extend(items(&v).filter_map(|i| shelf(i, Kind::Album)));
            if v["next"].is_null() {
                break;
            }
        }
        Ok(out)
    }

    /// Whether the person likes it.
    pub fn likes(&self, uri: &str) -> Result<bool> {
        Ok(self.get("/me/library/contains", &[("uris", uri)])?[0].as_bool().unwrap_or(false))
    }

    pub fn like(&self, uri: &str, on: bool) -> Result<()> {
        self.call(if on { "PUT" } else { "DELETE" }, "/me/library", &[("uris", uri)], None).map(drop)
    }

    // -- the player -------------------------------------------------------------------------------

    /// `None`: nothing sounds anywhere.
    pub fn playing(&self) -> Result<Option<Playing>> {
        let v = self.get("/me/player", &[])?;
        if v["device"].is_null() {
            return Ok(None);
        }
        let d = &v["device"];
        Ok(Some(Playing {
            track: track(&v["item"]),
            on: v["is_playing"].as_bool().unwrap_or(false),
            at_ms: v["progress_ms"].as_i64().unwrap_or(0),
            shuffle: v["shuffle_state"].as_bool().unwrap_or(false),
            repeat: match v["repeat_state"].as_str() {
                Some("context") => Repeat::All,
                Some("track") => Repeat::One,
                _ => Repeat::Off,
            },
            volume: d["volume_percent"].as_u64().filter(|_| d["supports_volume"].as_bool() != Some(false)).map(|v| v.min(100) as u8),
            place: s(d, "name").unwrap_or_default(),
        }))
    }

    pub fn devices(&self) -> Result<Vec<Device>> {
        let v = self.get("/me/player/devices", &[])?;
        let of = |d: &Value| {
            let usable = d["is_restricted"].as_bool() != Some(true);
            Some(Device { id: s(d, "id")?, name: s(d, "name")?, kind: s(d, "type").unwrap_or_default(), active: d["is_active"].as_bool().unwrap_or(false) }).filter(|_| usable)
        };
        Ok(v["devices"].as_array().into_iter().flatten().filter_map(of).collect())
    }

    pub fn queue(&self) -> Result<Vec<Track>> {
        let v = self.get("/me/player/queue", &[])?;
        Ok(v["queue"].as_array().into_iter().flatten().filter_map(track).collect())
    }

    pub fn move_to(&self, device: &str) -> Result<()> {
        self.call("PUT", "/me/player", &[], Some(json!({"device_ids": [device], "play": true}))).map(drop)
    }

    /// `of` whole, or from the song `at` in it; without `of`, only that song and the ones after in `more`.
    pub fn play(&self, of: Option<&str>, at: Option<&str>, more: &[String], device: Option<&str>) -> Result<()> {
        let body = match (of, at) {
            (Some(c), Some(t)) => json!({"context_uri": c, "offset": {"uri": t}}),
            (Some(c), None) => json!({"context_uri": c}),
            (None, Some(t)) => json!({"uris": std::iter::once(t).chain(more.iter().map(String::as_str)).take(100).collect::<Vec<_>>()}),
            (None, None) => return self.order("PUT", "play", &[]),
        };
        let q: Vec<(&str, &str)> = device.map(|d| ("device_id", d)).into_iter().collect();
        self.call("PUT", "/me/player/play", &q, Some(body)).map(drop)
    }

    fn order(&self, method: &str, what: &str, query: &[(&str, &str)]) -> Result<()> {
        self.call(method, &format!("/me/player/{what}"), query, None).map(drop)
    }

    pub fn resume(&self) -> Result<()> {
        self.order("PUT", "play", &[])
    }
    pub fn pause(&self) -> Result<()> {
        self.order("PUT", "pause", &[])
    }
    pub fn next(&self) -> Result<()> {
        self.order("POST", "next", &[])
    }
    pub fn previous(&self) -> Result<()> {
        self.order("POST", "previous", &[])
    }
    pub fn seek(&self, ms: i64) -> Result<()> {
        self.order("PUT", "seek", &[("position_ms", &ms.max(0).to_string())])
    }
    pub fn volume(&self, v: u8) -> Result<()> {
        self.order("PUT", "volume", &[("volume_percent", &v.min(100).to_string())])
    }
    pub fn shuffle(&self, on: bool) -> Result<()> {
        self.order("PUT", "shuffle", &[("state", if on { "true" } else { "false" })])
    }
    pub fn repeat(&self, r: Repeat) -> Result<()> {
        self.order("PUT", "repeat", &[("state", match r { Repeat::Off => "off", Repeat::All => "context", Repeat::One => "track" })])
    }
    pub fn add(&self, uri: &str) -> Result<()> {
        self.order("POST", "queue", &[("uri", uri)])
    }
}

/// A cover. Only from where Spotify keeps them: the address comes in what it answers.
pub fn picture(address: &str) -> Result<Vec<u8>> {
    let u = url::Url::parse(address).map_err(|_| Error::Odd)?;
    let host = u.host_str().unwrap_or("");
    let theirs = u.scheme() == "https" && [".scdn.co", ".spotifycdn.com", ".spotify.com"].iter().any(|h| host.ends_with(h));
    if !theirs && !test().is_some_and(|t| address.starts_with(&t)) {
        return Err(Error::Odd);
    }
    let mut r = agent(0).get(address).call().map_err(|_| Error::Network)?;
    match r.status().as_u16() {
        200 => r.body_mut().with_config().limit(4 << 20).read_to_vec().map_err(|_| Error::Network),
        s => Err(Error::Refused(s)),
    }
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty()).map(str::to_string)
}

fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v["items"].as_array().into_iter().flatten()
}

fn cover(v: &Value) -> Cover {
    Cover(v["images"].as_array().into_iter().flatten().filter_map(|i| Some((i["width"].as_u64().unwrap_or(0) as u32, s(i, "url")?))).collect())
}

fn names(v: &Value) -> String {
    v.as_array().into_iter().flatten().filter_map(|a| s(a, "name")).collect::<Vec<_>>().join(", ")
}

/// Songs only: an episode of a podcast has no artist and is not in any screen.
fn track(v: &Value) -> Option<Track> {
    let uri = s(v, "uri").filter(|u| u.starts_with("spotify:track:"))?;
    let a = &v["album"];
    Some(Track { uri, name: s(v, "name")?, artist: names(&v["artists"]), album: s(a, "name").unwrap_or_default(), cover: cover(a), ms: v["duration_ms"].as_i64().unwrap_or(0) })
}

fn shelf(v: &Value, kind: Kind) -> Option<Shelf> {
    Some(Shelf {
        kind,
        uri: s(v, "uri")?,
        name: s(v, "name")?,
        by: if kind == Kind::List { s(&v["owner"], "display_name").unwrap_or_default() } else { names(&v["artists"]) },
        cover: cover(v),
        count: v["items"]["total"].as_u64().or_else(|| v["tracks"]["total"].as_u64()).or_else(|| v["total_tracks"].as_u64()).map(|n| n as u32),
        year: s(v, "release_date").map(|d| d.chars().take(4).collect()).unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_spotify_answers_is_read() {
        let t = json!({"uri":"spotify:track:1","name":"N","duration_ms":61000,"artists":[{"name":"A"},{"name":"B"}],"album":{"name":"L","images":[{"url":"u","width":64,"height":64}]}});
        let x = track(&t).unwrap();
        assert_eq!((x.artist.as_str(), x.album.as_str(), x.ms, x.cover.at(64)), ("A, B", "L", 61000, Some("u")));
        assert!(track(&json!({"uri":"spotify:episode:1","name":"N"})).is_none() && track(&Value::Null).is_none());
        let l = shelf(&json!({"uri":"spotify:playlist:1","name":"P","owner":{"display_name":"O"},"images":null,"items":{"total":7}}), Kind::List).unwrap();
        assert_eq!((l.by.as_str(), l.count, l.cover.at(1)), ("O", Some(7), None));
        let a = shelf(&json!({"uri":"spotify:album:1","name":"P","artists":[{"name":"A"}],"total_tracks":3,"release_date":"2024-05-01"}), Kind::Album).unwrap();
        assert_eq!((a.by.as_str(), a.count, a.year.as_str()), ("A", Some(3), "2024"));
    }

    #[test]
    fn pictures_only_from_spotify() {
        for bad in ["http://i.scdn.co/x", "https://scdn.co.evil.com/x", "file:///etc/passwd", "https://evil.com/i.scdn.co"] {
            assert_eq!(picture(bad), Err(Error::Odd), "{bad}");
        }
    }
}
