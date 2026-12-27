//! Spotify on the phone, against a small one of here. A file of its own: its address goes in the environment.

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use folio_mobile::*;
use serde_json::{Value, json};

#[derive(Default)]
struct Keeps(Mutex<BTreeMap<String, Vec<u8>>>);

impl Vault for Keeps {
    fn get(&self, key: String) -> Option<Vec<u8>> {
        self.0.lock().unwrap().get(&key).cloned()
    }
    fn put(&self, key: String, value: Vec<u8>) -> bool {
        self.0.lock().unwrap().insert(key, value);
        true
    }
    fn delete(&self, key: String) {
        self.0.lock().unwrap().remove(&key);
    }
}

struct Quiet;

impl Certificates for Quiet {
    fn trusted(&self, _: Vec<Vec<u8>>, _: String) -> bool {
        false
    }
}

impl Listener for Quiet {
    fn settings(&self, _: Vec<Setting>) {}
    fn settings_state(&self) {}
    fn asking(&self) {}
    fn said(&self) {}
    fn changed(&self, _: Vec<String>, _: bool) {}
    fn files(&self) {}
    fn sync(&self, _: SyncNow) {}
    fn signed_out(&self) {}
    fn invitations(&self, _: Vec<String>) {}
    fn people(&self) {}
    fn moved(&self) {}
}

fn song(n: u32) -> Value {
    json!({"uri": format!("spotify:track:{n}"), "name": format!("Canción {n}"), "duration_ms": 180_000, "artists": [{"name": "Ana"}], "album": {"name": "Disco", "images": []}})
}

/// It gives one permission and writes down what it is told. Without `place` nothing plays anywhere.
#[derive(Default)]
struct Hub {
    asked: Mutex<Vec<String>>,
    /// The permission is no longer good.
    out: Mutex<bool>,
}

impl Hub {
    fn answer(&self, mut s: TcpStream) {
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut line = String::new();
        if r.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let mut words = line.split_whitespace();
        let (method, url) = (words.next().unwrap().to_string(), words.next().unwrap().to_string());
        let (mut len, mut key) = (0, String::new());
        loop {
            let mut h = String::new();
            r.read_line(&mut h).unwrap();
            let Some((k, v)) = h.trim().split_once(':') else { break };
            match k.to_lowercase().as_str() {
                "content-length" => len = v.trim().parse().unwrap(),
                "authorization" => key = v.trim().into(),
                _ => {}
            }
        }
        let mut body = vec![0; len];
        r.read_exact(&mut body).unwrap();
        let body = String::from_utf8(body).unwrap();
        let mut say = |code: &str, v: Value| {
            let text = v.to_string();
            let _ = write!(s, "HTTP/1.1 {code}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{text}", text.len());
        };
        let path = url.split('?').next().unwrap();
        if path == "/api/token" {
            if *self.out.lock().unwrap() {
                return say("400 Bad Request", json!({"error": "invalid_grant"}));
            }
            // Each time another one, as Spotify does.
            let n = self.asked.lock().unwrap().iter().filter(|a| *a == "token").count();
            self.asked.lock().unwrap().push("token".into());
            return say("200 OK", json!({"access_token": "a", "refresh_token": format!("r{n}"), "expires_in": 3600}));
        }
        if path == "/api/get" {
            return say("200 OK", json!({"syncedLyrics": "[00:01.00] Una\n[00:05.00] Dos", "plainLyrics": "Una\nDos"}));
        }
        if key != "Bearer a" || *self.out.lock().unwrap() {
            return say("401 Unauthorized", json!({}));
        }
        if method != "GET" {
            self.asked.lock().unwrap().push(format!("{method} {url} {body}"));
            if path == "/v1/me/player/play" && !url.contains("device_id") {
                return say("404 Not Found", json!({}));
            }
            return say("200 OK", json!({}));
        }
        let list = |v: Value| json!({"items": v, "next": null, "total": 2});
        match path {
            "/v1/me" => say("200 OK", json!({"display_name": "Ana Riego"})),
            "/v1/me/player" => say("200 OK", json!({"device": {"name": "Salón", "volume_percent": 40}, "item": song(1), "is_playing": true, "progress_ms": 4000, "repeat_state": "context", "shuffle_state": true})),
            "/v1/me/player/devices" => say("200 OK", json!({"devices": [{"id": "d1", "name": "Salón", "type": "Speaker", "is_active": false}]})),
            "/v1/me/tracks" => say("200 OK", list(json!([{"track": song(1)}, {"track": song(2)}]))),
            "/v1/playlists/9/items" => say("200 OK", list(json!([{"item": song(3)}, {"item": song(4)}]))),
            "/v1/me/playlists" => say("200 OK", list(json!([{"uri": "spotify:playlist:9", "name": "Para leer", "owner": {"display_name": "Ana"}, "items": {"total": 2}}]))),
            "/v1/me/library/contains" => say("200 OK", json!([true])),
            _ => say("404 Not Found", json!({})),
        }
    }
}

#[test]
fn spotify_is_connected_heard_and_left() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    // SAFETY: this file has one test, and nothing else runs yet.
    unsafe { std::env::set_var("FOLIO_TEST_SPOTIFY", format!("http://{}", l.local_addr().unwrap())) };
    let hub = Arc::new(Hub::default());
    let h = hub.clone();
    std::thread::spawn(move || l.incoming().flatten().for_each(|s| h.answer(s)));
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(Keeps::default());
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), vault.clone(), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let m = folio.tunes();
    assert!(!m.state().connected && m.state().lyrics && !m.state().others && m.playing().is_err());
    assert!(m.clone().sign_in("corto".into()).is_err());
    let kept = || vault.0.lock().unwrap().values().map(|v| String::from_utf8(v.clone()).unwrap()).collect::<Vec<_>>();

    // The browser says yes.
    let s = m.clone().sign_in("aB3".repeat(10) + "ff").unwrap();
    let get = |k: &str| s.address().split(['?', '&']).find_map(|p| p.strip_prefix(&format!("{k}=")).map(str::to_string)).unwrap();
    let (to, state) = (get("redirect_uri").replace("%3A", ":").replace("%2F", "/"), get("state"));
    let t = std::thread::spawn(move || {
        let mut c = TcpStream::connect(to.trim_start_matches("http://").trim_end_matches("/spotify")).unwrap();
        write!(c, "GET /spotify?code=x&state={state} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let _ = c.read_to_string(&mut String::new());
    });
    assert!(s.finish().unwrap());
    t.join().unwrap();
    assert_eq!((m.state().name.as_str(), m.state().connected, kept()), ("Ana Riego", true, vec!["r1".to_string()]));

    let n = m.playing().unwrap().unwrap();
    assert_eq!((n.track.name.as_str(), n.on, n.at_ms, n.repeat, n.shuffle, n.volume, n.place.as_str()), ("Canción 1", true, 4000, MusicRepeat::All, true, Some(40), "Salón"));
    let w = m.words(n.track.clone()).unwrap().unwrap();
    assert!(w.timed && w.lines[1] == MusicLine { ms: 5000, text: "Dos".into() });
    m.set_lyrics(false);
    assert!(m.words(n.track).unwrap().is_none());

    // With nothing sounding, in the place there is. What is liked has no address: its songs, one after another.
    let last = || hub.asked.lock().unwrap().last().unwrap().clone();
    let of = m.library(MusicWhich::Playlists, 10).unwrap().remove(0);
    let songs = m.songs(of.clone(), 0).unwrap();
    assert_eq!((of.count, songs.tracks.len(), songs.next), (Some(2), 2, None));
    m.play_from(of, songs.tracks.iter().map(|t| t.uri.clone()).collect(), 1).unwrap();
    assert!(last().starts_with("PUT /v1/me/player/play?device_id=d1 ") && last().contains("spotify:playlist:9") && last().contains("spotify:track:4"), "{}", last());
    let liked = m.liked().unwrap();
    assert_eq!((liked.kind, liked.count), (MusicKind::Liked, Some(2)));
    m.play_shelf(liked).unwrap();
    assert!(last().contains(r#""uris":["spotify:track:1","spotify:track:2"]"#), "{}", last());
    m.play_address("https://open.spotify.com/album/7?si=1".into()).unwrap();
    assert!(last().contains(r#""context_uri":"spotify:album:7""#), "{}", last());
    m.order(MusicOrder::Add { uri: "spotify:track:5".into() }).unwrap();
    assert!(last().starts_with("POST /v1/me/player/queue?uri=spotify%3Atrack%3A5"));

    // Opened again it is still there; without the permission it says so, and asks no more.
    let m = folio.tunes();
    assert!(m.state().connected && m.likes("spotify:track:1".into()).unwrap());
    *hub.out.lock().unwrap() = true;
    assert!(m.playing().is_err() && m.state().out && m.state().connected);
    m.leave();
    assert!(!m.state().connected && m.state().name.is_empty() && kept().is_empty() && !m.state().lyrics);
}
