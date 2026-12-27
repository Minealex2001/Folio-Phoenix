//! Spotify Soloist (`https://developer.spotify.com/personal/documentation/soloist`): the official player without a
//! window, started and stopped by Folio and spoken to over a socket of this machine. It cannot be given with Folio: the
//! person downloads it from Spotify and chooses it here.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};
use tungstenite::{Message, WebSocket};

use crate::{Cover, Playing, Repeat, Track};

/// Where it is downloaded, for the browser.
pub const DOWNLOAD: &str = "https://developer.spotify.com/personal/documentation/soloist/reference/downloads-and-updates";
/// Where its key is made.
pub const KEYS: &str = "https://developer.spotify.com/dashboard/soloist";
const EXE: &str = if cfg!(windows) { "soloist.exe" } else { "soloist" };

/// What it says of itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Here {
    /// Somebody chose it in the Spotify application.
    pub paired: bool,
    /// The account sounds here and not in another place.
    pub active: bool,
    pub playing: Playing,
    pub next: Vec<Track>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Something changed.
    Now(Here),
    /// It ended by itself.
    Ended(End),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// 90 days after it was made: another has to be downloaded.
    Expired,
    Failed,
}

/// It is being stopped when this is dropped.
pub struct Soloist {
    child: Arc<Mutex<Child>>,
    orders: Sender<Value>,
    stop: Arc<AtomicBool>,
}

fn quiet(exe: &Path) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

/// The program in what the person chose: itself, or what Spotify gives it in, which is opened in `dir`.
pub fn install(chosen: &Path, dir: &Path) -> std::io::Result<PathBuf> {
    let name = chosen.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    let zip = name.ends_with(".zip");
    if !zip && !name.ends_with(".tar.gz") && !name.ends_with(".tgz") {
        return Ok(chosen.to_path_buf());
    }
    let fresh = dir.with_extension("new");
    let _ = std::fs::remove_dir_all(&fresh);
    std::fs::create_dir_all(&fresh)?;
    let f = std::fs::File::open(chosen)?;
    // (both leave out whatever would be written outside the folder)
    if zip {
        zip::ZipArchive::new(f).and_then(|mut z| z.extract(&fresh)).map_err(std::io::Error::other)?;
    } else {
        tar::Archive::new(flate2::read::GzDecoder::new(f)).unpack(&fresh)?;
    }
    let inside = find(&fresh, 3).ok_or(std::io::ErrorKind::NotFound)?;
    let inside = inside.strip_prefix(&fresh).map_err(std::io::Error::other)?.to_path_buf();
    let _ = std::fs::remove_dir_all(dir);
    std::fs::rename(&fresh, dir)?;
    Ok(dir.join(inside))
}

fn find(dir: &Path, deep: usize) -> Option<PathBuf> {
    let all: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).collect();
    let it = all.iter().find(|p| p.is_file() && p.file_name().is_some_and(|n| n == EXE)).cloned();
    it.or_else(|| all.iter().filter(|p| deep > 0 && p.is_dir() && !p.is_symlink()).find_map(|p| find(p, deep - 1)))
}

/// Its version, which also tells that it is really it. `None`: it is another thing, or it does not start here.
pub fn version(exe: &Path) -> Option<String> {
    let mut c = quiet(exe).arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let until = Instant::now() + Duration::from_secs(10);
    while c.try_wait().ok()?.is_none() {
        if Instant::now() > until {
            let _ = c.kill();
            let _ = c.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let mut out = String::new();
    c.stdout.take()?.take(4096).read_to_string(&mut out).ok()?;
    let v = out.split_whitespace().map(|w| w.trim_start_matches('v')).find(|w| w.contains('.') && w.starts_with(|c: char| c.is_ascii_digit()))?;
    out.to_ascii_lowercase().contains("soloist").then(|| v.chars().take(24).collect())
}

/// Soloist keeps its key itself, in `data`: it is told by its input, never in the command, which other programs can see.
pub fn set_key(exe: &Path, data: &Path, key: &str) -> std::io::Result<bool> {
    std::fs::create_dir_all(data)?;
    let mut c = quiet(exe).arg("setup-api-key").arg("-D").arg(data).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    if let Some(mut i) = c.stdin.take() {
        let _ = writeln!(i, "{}", key.trim());
    }
    let ok = c.wait()?.success();
    folio_log::info("music: Soloist key set", &[("ok", ok.into())]);
    Ok(ok)
}

impl Soloist {
    /// Blocking while it opens (a few seconds at most). `said` is called from another thread.
    pub fn start(exe: &Path, name: &str, data: &Path, cache: &Path, said: impl Fn(Event) + Send + 'static) -> std::io::Result<Self> {
        std::fs::create_dir_all(data)?;
        std::fs::create_dir_all(cache)?;
        // One that was left by a sudden end would be taken for the new one.
        let port = data.join("ws.port");
        let _ = std::fs::remove_file(&port);
        let child = quiet(exe)
            .args(["-n", name, "-z", "500", "--integrator-name", "Folio", "--ws", "127.0.0.1:0", "-D"])
            .arg(data)
            .arg("-C")
            .arg(cache)
            .stdin(Stdio::null())
            // What it writes may name songs: it does not go to the log.
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        folio_log::info("music: Soloist started", &[("pid", child.id().into())]);
        let (orders, rx) = channel();
        let me = Self { child: Arc::new(Mutex::new(child)), orders, stop: Arc::default() };
        let (child, stop) = (me.child.clone(), me.stop.clone());
        std::thread::Builder::new().name("folio-soloist".into()).spawn(move || run(&port, &child, &stop, &rx, &said))?;
        Ok(me)
    }

    fn order(&self, name: &str, with: Value) {
        let mut v = json!({"type": "command", "command": name});
        if let (Some(o), Value::Object(w)) = (v.as_object_mut(), with) {
            o.extend(w);
        }
        let _ = self.orders.send(v);
    }

    pub fn play(&self, uri: Option<&str>) {
        self.order("play", uri.map_or(Value::Null, |u| json!({"uri": u})));
    }
    pub fn pause(&self) {
        self.order("pause", Value::Null);
    }
    pub fn next(&self) {
        self.order("skip_next", Value::Null);
    }
    pub fn previous(&self) {
        self.order("skip_prev", Value::Null);
    }
    pub fn seek(&self, ms: i64) {
        self.order("seek", json!({"position_ms": ms.max(0)}));
    }
    pub fn volume(&self, v: u8) {
        self.order("set_volume", json!({"volume": v.min(100)}));
    }
    pub fn shuffle(&self, on: bool) {
        self.order("set_shuffle", json!({"enabled": on}));
    }
    pub fn repeat(&self, r: Repeat) {
        // (the other one has to be off before)
        if r != Repeat::One {
            self.order("set_repeat_track", json!({"enabled": false}));
        }
        self.order("set_repeat_context", json!({"enabled": r == Repeat::All}));
        if r == Repeat::One {
            self.order("set_repeat_track", json!({"enabled": true}));
        }
    }
    pub fn add(&self, uri: &str) {
        self.order("add_to_queue", json!({"uri": uri}));
    }
    /// Sound here what the account plays in another place.
    pub fn activate(&self) {
        self.order("activate", Value::Null);
    }
}

impl Drop for Soloist {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let mut c = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = c.kill();
        let _ = c.wait();
    }
}

fn ended(child: &Mutex<Child>) -> Option<End> {
    let s = child.lock().unwrap_or_else(|e| e.into_inner()).try_wait().ok()??;
    folio_log::warn("music: Soloist ended", &[("code", s.code().unwrap_or(-1).into())]);
    Some(if s.code() == Some(10) { End::Expired } else { End::Failed })
}

fn run(port: &Path, child: &Mutex<Child>, stop: &AtomicBool, orders: &Receiver<Value>, said: &impl Fn(Event)) {
    let mut here = Here::default();
    let mut tries = 0;
    while !stop.load(Ordering::Relaxed) {
        if let Some(e) = ended(child) {
            return said(Event::Ended(e));
        }
        if let Some(mut ws) = open(port) {
            tries = 0;
            talk(&mut ws, stop, orders, &mut here, said);
        }
        // It opens its socket when it is ready; without it nothing can be told to it.
        tries += 1;
        if tries > 150 {
            folio_log::warn("music: Soloist opened no socket", &[]);
            let _ = child.lock().unwrap_or_else(|e| e.into_inner()).kill();
            return said(Event::Ended(End::Failed));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn open(port: &Path) -> Option<WebSocket<TcpStream>> {
    let p: u16 = std::fs::read_to_string(port).ok()?.trim().parse().ok()?;
    let s = TcpStream::connect_timeout(&([127, 0, 0, 1], p).into(), Duration::from_secs(2)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let ws = tungstenite::client(format!("ws://127.0.0.1:{p}/"), s).ok()?.0;
    // How long an order may wait for its turn.
    ws.get_ref().set_read_timeout(Some(Duration::from_millis(60))).ok()?;
    Some(ws)
}

fn talk(ws: &mut WebSocket<TcpStream>, stop: &AtomicBool, orders: &Receiver<Value>, here: &mut Here, said: &impl Fn(Event)) {
    let _ = ws.send(Message::text(json!({"type": "command", "command": "get_queue", "limit": 20}).to_string()));
    while !stop.load(Ordering::Relaxed) {
        while let Ok(o) = orders.try_recv() {
            if ws.send(Message::text(o.to_string())).is_err() {
                return;
            }
        }
        match ws.read() {
            Ok(Message::Text(t)) => {
                let before = here.clone();
                if let Ok(v) = serde_json::from_str::<Value>(&t) {
                    apply(here, &v, now_ms());
                }
                if *here != before {
                    said(Event::Now(here.clone()));
                }
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn apply(h: &mut Here, v: &Value, now: i64) {
    let p = &mut h.playing;
    let has = |k: &str| v.get(k).is_some_and(|x| !x.is_null());
    match v["type"].as_str() {
        Some("auth_state" | "device_changed" | "playback_state" | "track_changed" | "playback_changed" | "volume_changed" | "options_changed" | "position_sync") => {}
        Some("queue_changed") => {
            h.next = v["upcoming"].as_array().into_iter().flatten().filter_map(|q| track(&q["item"])).collect();
            return;
        }
        Some("error") => return folio_log::warn("music: Soloist refused an order", &[("reason", folio_log::text(v["message"].as_str().unwrap_or("")))]),
        _ => return,
    }
    if let Some(b) = v["logged_in"].as_bool() {
        h.paired = b;
    }
    if let Some(b) = v["is_active"].as_bool() {
        h.active = b;
    }
    if let Some(n) = v["device_name"].as_str() {
        p.place = n.to_string();
    }
    if has("item") {
        let t = track(&v["item"]);
        if v["type"] == "track_changed" && t != p.track {
            p.at_ms = 0;
        }
        p.track = t;
    }
    if let Some(s) = v["status"].as_str() {
        p.on = matches!(s, "playing" | "buffering");
    }
    if let Some(n) = v["volume"].as_u64() {
        p.volume = Some(n.min(100) as u8);
    }
    if has("options") {
        p.shuffle = v["options"]["shuffle"].as_bool().unwrap_or(false);
        p.repeat = match v["options"]["repeat"].as_str() {
            Some("context") => Repeat::All,
            Some("track") => Repeat::One,
            _ => Repeat::Off,
        };
    }
    if has("position") {
        let q = &v["position"];
        let since = (now - q["timestamp_ms"].as_i64().unwrap_or(now)).clamp(0, 60_000);
        p.at_ms = q["position_ms"].as_i64().unwrap_or(0) + (since as f64 * q["speed"].as_f64().unwrap_or(0.)) as i64;
    }
}

fn track(e: &Value) -> Option<Track> {
    let uri = e["uri"].as_str().filter(|u| u.starts_with("spotify:track:"))?.to_string();
    let d = &e["decorations"];
    let name = |v: &Value| v["decorations"]["identity"]["name"].as_str().unwrap_or("").to_string();
    // It says its sizes with words.
    let width = |s: &str| match s {
        "small" => 64,
        "large" => 640,
        "xlarge" => 1000,
        _ => 300,
    };
    Some(Track {
        uri,
        name: name(e),
        artist: d["creators"].as_array().into_iter().flatten().map(|c| name(&c["entity"])).filter(|n| !n.is_empty()).collect::<Vec<_>>().join(", "),
        album: name(&d["parent"]["entity"]),
        cover: Cover(d["visual_identity"]["cover"].as_array().into_iter().flatten().filter_map(|c| Some((width(c["size"].as_str().unwrap_or("")), c["url"].as_str()?.to_string()))).collect()),
        ms: d["playback"]["duration_ms"].as_i64().unwrap_or(0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str) -> Value {
        json!({"uri": format!("spotify:track:{id}"), "entity_type": "track", "decorations": {"identity": {"name": "N"}, "visual_identity": {"cover": [{"url": "u", "size": "large"}]},
            "parent": {"entity": {"decorations": {"identity": {"name": "L"}}}}, "creators": [{"entity": {"decorations": {"identity": {"name": "A"}}}}], "playback": {"duration_ms": 1000}}})
    }

    #[test]
    fn what_soloist_says_is_followed() {
        let mut h = Here::default();
        apply(&mut h, &json!({"type":"auth_state","logged_in":true,"is_active":false,"device_name":"Folio"}), 0);
        assert!(h.paired && !h.active);
        apply(&mut h, &json!({"type":"playback_state","status":"playing","item":song("a"),"position":{"position_ms":4000,"timestamp_ms":1000,"speed":1.0},"volume":65,"is_active":true,"options":{"shuffle":true,"repeat":"track"}}), 3000);
        let p = &h.playing;
        assert_eq!((p.on, p.at_ms, p.volume, p.shuffle, p.repeat, h.active), (true, 6000, Some(65), true, Repeat::One, true));
        let t = p.track.clone().unwrap();
        assert_eq!((t.name.as_str(), t.artist.as_str(), t.album.as_str(), t.ms, t.cover.at(300)), ("N", "A", "L", 1000, Some("u")));
        apply(&mut h, &json!({"type":"playback_changed","status":"paused"}), 0);
        apply(&mut h, &json!({"type":"track_changed","item":song("b")}), 0);
        apply(&mut h, &json!({"type":"queue_changed","previous":[],"upcoming":[{"item":song("c")},{"item":{"uri":""}}]}), 0);
        assert_eq!((h.playing.on, h.playing.at_ms, h.next.len()), (false, 0, 1));
        let was = h.clone();
        apply(&mut h, &json!({"type":"command_result","command":"pause","status":"playing"}), 0);
        assert_eq!(h, was);
    }

    #[test]
    fn it_comes_out_of_what_spotify_gives() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("soloist_release_x86_64.tar.gz");
        let mut b = tar::Builder::new(flate2::write::GzEncoder::new(std::fs::File::create(&file).unwrap(), flate2::Compression::fast()));
        let mut h = tar::Header::new_gnu();
        h.set_size(2);
        h.set_mode(0o755);
        h.set_cksum();
        b.append_data(&mut h, format!("soloist-2.1/{EXE}"), &b"hi"[..]).unwrap();
        b.into_inner().unwrap().finish().unwrap();
        let to = d.path().join("soloist");
        for _ in 0..2 {
            let exe = install(&file, &to).unwrap();
            assert_eq!((exe.starts_with(&to), std::fs::read(&exe).unwrap().as_slice()), (true, &b"hi"[..]));
        }
        assert_eq!(install(&d.path().join(EXE), &to).unwrap(), d.path().join(EXE));
    }

    /// A little program instead of Soloist: that Folio finds its socket, gives orders and hears what it says.
    #[cfg(unix)]
    #[test]
    fn it_is_spoken_to_and_it_ends() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        let exe = d.path().join("soloist");
        std::fs::write(&exe, "#!/bin/sh\n[ \"$1\" = --version ] && { echo 'Spotify Soloist v2.1.0'; exit 0; }\nexec sleep 60\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(version(&exe).as_deref(), Some("2.1.0"));
        assert_eq!(version(Path::new("/bin/echo")), None);
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (tx, rx) = channel();
        let s = Soloist::start(&exe, "Folio", &data, &d.path().join("cache"), move |e| drop(tx.send(e))).unwrap();
        std::fs::write(data.join("ws.port"), format!("{port}\n")).unwrap();
        let mut ws = tungstenite::accept(l.accept().unwrap().0).unwrap();
        assert!(ws.read().unwrap().to_text().unwrap().contains("get_queue"));
        ws.send(Message::text(json!({"type":"auth_state","logged_in":true}).to_string())).unwrap();
        assert!(matches!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Event::Now(h) if h.paired));
        s.play(Some("spotify:album:1"));
        let v: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(v, json!({"type":"command","command":"play","uri":"spotify:album:1"}));
        // Past its 90 days.
        std::fs::write(&exe, "#!/bin/sh\nexit 10\n").unwrap();
        drop(s);
        let (tx, rx) = channel();
        let _s = Soloist::start(&exe, "Folio", &data, &d.path().join("cache"), move |e| drop(tx.send(e))).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Event::Ended(End::Expired));
    }
}
