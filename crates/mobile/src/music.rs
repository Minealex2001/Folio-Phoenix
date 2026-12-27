//! Music on the phone (`folio_music`): the account of Spotify and its player, wherever it sounds, and the lyrics. What
//! other applications play, Android says it to Kotlin (`Music.kt`).
//!
//! All of it is of this phone: the connection is, and what depends on it goes with it. Nothing of it reaches Quill nor the
//! assistant: Spotify's rules forbid it. Every method waits for another machine, but [`Tunes::state`].

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use folio_i18n::tr;
use folio_music::spotify::{self, Client};
use folio_music::{Cover, Error, Kind, Repeat, Shelf, Track, auth, lyrics};
use folio_secrets::SecretStore;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::{Folio, Problem, Result};

const REFRESH: &str = "music/spotify";

/// `None`: Spotify is not connected.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MusicState {
    pub connected: bool,
    /// It has to sign in again.
    pub out: bool,
    /// Of the account.
    pub name: String,
    /// The person's application in Spotify, to sign in again.
    pub client: Option<String>,
    pub lyrics: bool,
    /// What other applications play is seen here.
    pub others: bool,
    /// What the person's application has to be given.
    pub redirect: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MusicTrack {
    pub uri: String,
    pub name: String,
    pub artist: String,
    pub album: String,
    pub ms: i64,
    /// Its cover for a row, and for a whole screen.
    pub small: Option<String>,
    pub large: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MusicKind {
    Songs,
    Album,
    Artist,
    Liked,
}

/// Something with songs inside.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MusicShelf {
    pub kind: MusicKind,
    pub uri: String,
    pub name: String,
    /// Whose it is.
    pub by: String,
    pub small: Option<String>,
    pub large: Option<String>,
    pub count: Option<u32>,
    pub year: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MusicRepeat {
    Off,
    All,
    One,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MusicNow {
    pub track: MusicTrack,
    pub on: bool,
    pub at_ms: i64,
    pub shuffle: bool,
    pub repeat: MusicRepeat,
    pub volume: Option<u8>,
    pub place: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MusicPlace {
    pub id: String,
    pub name: String,
    /// `Computer`, `Smartphone`, `Speaker`…
    pub kind: String,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MusicFound {
    pub tracks: Vec<MusicTrack>,
    pub artists: Vec<MusicShelf>,
    pub albums: Vec<MusicShelf>,
    pub lists: Vec<MusicShelf>,
}

/// Some songs, and where the next ones begin.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MusicSongs {
    pub tracks: Vec<MusicTrack>,
    pub next: Option<u32>,
    pub total: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MusicLine {
    pub ms: i64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MusicWords {
    pub lines: Vec<MusicLine>,
    /// The times are true.
    pub timed: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum MusicOrder {
    Play,
    Pause,
    Next,
    Previous,
    Seek { ms: i64 },
    Volume { v: u8 },
    Shuffle { on: bool },
    Repeat { how: MusicRepeat },
    /// After the one that sounds.
    Add { uri: String },
    Like { uri: String, on: bool },
    /// Sound in another place.
    Move { place: String },
}

/// The shelves of the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MusicWhich {
    Playlists,
    Albums,
    Artists,
}

fn sizes(c: &Cover) -> (Option<String>, Option<String>) {
    (c.at(160).map(Into::into), c.at(640).map(Into::into))
}

fn track(t: Track) -> MusicTrack {
    let (small, large) = sizes(&t.cover);
    MusicTrack { uri: t.uri, name: t.name, artist: t.artist, album: t.album, ms: t.ms, small, large }
}

fn shelf(s: Shelf) -> MusicShelf {
    let (small, large) = sizes(&s.cover);
    let kind = match s.kind {
        Kind::List => MusicKind::Songs,
        Kind::Album => MusicKind::Album,
        Kind::Artist => MusicKind::Artist,
        Kind::Liked => MusicKind::Liked,
    };
    MusicShelf { kind, uri: s.uri, name: s.name, by: s.by, small, large, count: s.count, year: s.year }
}

fn back(s: &MusicShelf) -> Shelf {
    let kind = match s.kind {
        MusicKind::Songs => Kind::List,
        MusicKind::Album => Kind::Album,
        MusicKind::Artist => Kind::Artist,
        MusicKind::Liked => Kind::Liked,
    };
    Shelf { kind, uri: s.uri.clone(), name: s.name.clone(), by: s.by.clone(), ..Default::default() }
}

fn repeat(r: Repeat) -> MusicRepeat {
    match r {
        Repeat::Off => MusicRepeat::Off,
        Repeat::All => MusicRepeat::All,
        Repeat::One => MusicRepeat::One,
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn said(text: String) -> Problem {
    Problem::Other { text }
}

#[derive(Default)]
struct Now {
    client: Option<Arc<Client>>,
    out: bool,
    /// Until when Spotify's refusal says to wait.
    calm: Option<Instant>,
}

#[derive(uniffi::Object)]
pub struct Tunes {
    path: PathBuf,
    secrets: Arc<dyn SecretStore>,
    now: Mutex<Now>,
    signing: Mutex<Option<Arc<AtomicBool>>>,
}

/// One sign-in in the browser.
#[derive(uniffi::Object)]
pub struct MusicSign {
    of: Arc<Tunes>,
    client: String,
    sign: auth::SignIn,
    stop: Arc<AtomicBool>,
}

#[uniffi::export]
impl MusicSign {
    pub fn address(&self) -> String {
        self.sign.url.clone()
    }

    /// Until it is done in the browser. `false`: the person left it.
    pub fn finish(&self) -> Result<bool> {
        let code = match self.sign.wait(&self.stop) {
            Ok(c) => c,
            Err(auth::Stopped::Cancelled) => return Ok(false),
            Err(auth::Stopped::Late) => return Err(said(tr!("music-sign-late"))),
            Err(auth::Stopped::Failed) => return Err(said(tr!("music-sign-failed"))),
        };
        let key = spotify::exchange(&self.client, &code, &self.sign.redirect, &self.sign.verifier).map_err(|e| said(e.message()))?;
        self.of.secrets.put(REFRESH, key.as_bytes()).map_err(|_| said(tr!("music-sign-failed")))?;
        let c = self.of.client(&self.client, key);
        let name = c.me().unwrap_or_default();
        self.of.change(|m| {
            m.insert("client".into(), self.client.clone().into());
            m.insert("name".into(), name.into());
        });
        *lock(&self.of.now) = Now { client: Some(c), out: false, calm: None };
        Ok(true)
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Tunes {
    fn read(&self) -> serde_json::Map<String, Value> {
        std::fs::read(&self.path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v.as_object().cloned()).unwrap_or_default()
    }

    fn change(&self, f: impl FnOnce(&mut serde_json::Map<String, Value>)) {
        let mut m = self.read();
        f(&mut m);
        if let Err(e) = std::fs::write(&self.path, Value::Object(m).to_string()) {
            folio_log::warn("music: its settings were not kept", &[("error", folio_log::err(&e))]);
        }
    }

    fn client(&self, id: &str, key: Zeroizing<String>) -> Arc<Client> {
        let secrets = self.secrets.clone();
        Arc::new(Client::new(
            id,
            key,
            Box::new(move |k| {
                if secrets.put(REFRESH, k.as_bytes()).is_err() {
                    folio_log::warn("music: the new permission was not kept", &[]);
                }
            }),
        ))
    }

    /// Ask Spotify. Told to wait, it is not asked again before.
    fn ask<T>(&self, f: impl FnOnce(&Client) -> folio_music::Result<T>) -> folio_music::Result<T> {
        let c = {
            let mut n = lock(&self.now);
            if let Some(t) = n.calm {
                let left = t.saturating_duration_since(Instant::now());
                if !left.is_zero() {
                    return Err(Error::Busy(left.as_secs() + 1));
                }
                n.calm = None;
            }
            if n.out {
                return Err(Error::SignedOut);
            }
            if n.client.is_none() {
                let id = self.read().get("client").and_then(Value::as_str).and_then(auth::client_id).ok_or(Error::SignedOut)?;
                match self.secrets.get(REFRESH).ok().flatten().and_then(|b| String::from_utf8(b.to_vec()).ok()) {
                    Some(k) => n.client = Some(self.client(&id, Zeroizing::new(k))),
                    None => {
                        n.out = true;
                        return Err(Error::SignedOut);
                    }
                }
            }
            n.client.clone().ok_or(Error::SignedOut)?
        };
        let r = f(&c);
        let mut n = lock(&self.now);
        // (it may be another account by now)
        if n.client.as_ref().is_some_and(|x| Arc::ptr_eq(x, &c)) {
            match &r {
                Err(Error::SignedOut) => n.out = true,
                Err(Error::Busy(s)) => n.calm = Some(Instant::now() + Duration::from_secs((*s).clamp(1, 3600))),
                _ => {}
            }
        }
        r
    }

    fn get<T>(&self, f: impl FnOnce(&Client) -> folio_music::Result<T>) -> Result<T> {
        self.ask(f).map_err(|e| said(e.message()))
    }

    /// `of`: a list, from its song `at`; else `at` alone and then `more`. With nothing sounding, in the first place there is.
    fn put(&self, of: Option<&str>, at: Option<&str>, more: &[String]) -> Result<()> {
        let r = self.ask(|c| match c.play(of, at, more, None) {
            Err(Error::NoDevice) => {
                let d = c.devices()?.into_iter().next().ok_or(Error::NoDevice)?;
                c.play(of, at, more, Some(&d.id))
            }
            r => r,
        });
        r.map_err(|e| said(if e == Error::NoDevice { tr!("mobile-music-nowhere") } else { e.message() }))
    }
}

#[uniffi::export]
impl Folio {
    /// The music of this phone. One is kept while the app lives.
    pub fn tunes(&self) -> Arc<Tunes> {
        Arc::new(Tunes { path: self.0.data.join("music.json"), secrets: self.0.place.secrets.clone(), now: Mutex::default(), signing: Mutex::default() })
    }
}

#[uniffi::export]
impl Tunes {
    pub fn state(&self) -> MusicState {
        let m = self.read();
        let client = m.get("client").and_then(Value::as_str).and_then(auth::client_id);
        let on = |k: &str, d: bool| m.get(k).and_then(Value::as_bool).unwrap_or(d);
        MusicState {
            connected: client.is_some(),
            out: client.is_some() && lock(&self.now).out,
            name: m.get("name").and_then(Value::as_str).unwrap_or_default().into(),
            client,
            lyrics: on("lyrics", true),
            // (Android asks for a permission of its own, so it has to be wanted)
            others: on("others", false),
            redirect: auth::REDIRECT.into(),
        }
    }

    pub fn set_lyrics(&self, on: bool) {
        self.change(|m| drop(m.insert("lyrics".into(), json!(on))));
    }

    pub fn set_others(&self, on: bool) {
        self.change(|m| drop(m.insert("others".into(), json!(on))));
    }

    /// `client`: the Client ID of the person's application in Spotify.
    pub fn sign_in(self: Arc<Self>, client: String) -> Result<Arc<MusicSign>> {
        let client = auth::client_id(&client).ok_or_else(|| said(tr!("music-client-bad")))?;
        let sign = auth::SignIn::new(&client).map_err(|e| {
            folio_log::warn("music: could not wait for the browser", &[("error", folio_log::err(&e))]);
            said(tr!("music-sign-failed"))
        })?;
        let stop = Arc::new(AtomicBool::new(false));
        if let Some(old) = lock(&self.signing).replace(stop.clone()) {
            old.store(true, Ordering::Relaxed);
        }
        Ok(Arc::new(MusicSign { of: self, client, sign, stop }))
    }

    /// Everything of Spotify goes, as its rules ask.
    pub fn leave(&self) {
        *lock(&self.now) = Now::default();
        self.change(|m| {
            m.remove("client");
            m.remove("name");
        });
        let _ = self.secrets.delete(REFRESH);
        folio_log::info("music: Spotify disconnected", &[]);
    }

    /// `None`: nothing sounds, nor is paused.
    pub fn playing(&self) -> Result<Option<MusicNow>> {
        let p = self.get(|c| c.playing())?;
        Ok(p.and_then(|p| Some(MusicNow { track: track(p.track?), on: p.on, at_ms: p.at_ms, shuffle: p.shuffle, repeat: repeat(p.repeat), volume: p.volume, place: p.place })))
    }

    pub fn order(&self, what: MusicOrder) -> Result<()> {
        self.get(|c| match what {
            MusicOrder::Play => c.resume(),
            MusicOrder::Pause => c.pause(),
            MusicOrder::Next => c.next(),
            MusicOrder::Previous => c.previous(),
            MusicOrder::Seek { ms } => c.seek(ms),
            MusicOrder::Volume { v } => c.volume(v),
            MusicOrder::Shuffle { on } => c.shuffle(on),
            MusicOrder::Repeat { how } => c.repeat(match how {
                MusicRepeat::Off => Repeat::Off,
                MusicRepeat::All => Repeat::All,
                MusicRepeat::One => Repeat::One,
            }),
            MusicOrder::Add { uri } => c.add(&uri),
            MusicOrder::Like { uri, on } => c.like(&uri, on),
            MusicOrder::Move { place } => c.move_to(&place),
        })
    }

    /// All of it.
    pub fn play_shelf(&self, of: MusicShelf) -> Result<()> {
        if of.kind != MusicKind::Liked {
            return self.put(Some(&of.uri), None, &[]);
        }
        // It has no address of its own: its songs, one after another.
        let l = self.get(|c| c.songs(&back(&of), 0))?;
        self.play_songs(l.tracks.into_iter().map(|t| t.uri).collect(), 0)
    }

    /// From the song `at` of `of`, on. `songs`: those that are known.
    pub fn play_from(&self, of: MusicShelf, songs: Vec<String>, at: u32) -> Result<()> {
        if of.kind == MusicKind::Liked {
            return self.play_songs(songs, at);
        }
        self.put(Some(&of.uri), songs.get(at as usize).map(String::as_str), &[])
    }

    pub fn play_songs(&self, songs: Vec<String>, at: u32) -> Result<()> {
        let mut rest = songs.into_iter().skip(at as usize);
        match rest.next() {
            Some(first) => self.put(None, Some(&first), &rest.collect::<Vec<_>>()),
            None => Ok(()),
        }
    }

    /// What a block of a page has.
    pub fn play_address(&self, address: String) -> Result<()> {
        let Some((kind, id)) = folio_music::spotify_ref(&address) else { return Err(said(Error::Gone.message())) };
        let uri = format!("spotify:{kind}:{id}");
        if kind == "track" { self.put(None, Some(&uri), &[]) } else { self.put(Some(&uri), None, &[]) }
    }

    pub fn search(&self, words: String) -> Result<MusicFound> {
        let f = self.get(|c| c.search(&words))?;
        let all = |l: Vec<Shelf>| l.into_iter().map(shelf).collect();
        Ok(MusicFound { tracks: f.tracks.into_iter().map(track).collect(), artists: all(f.artists), albums: all(f.albums), lists: all(f.lists) })
    }

    pub fn library(&self, which: MusicWhich, most: u32) -> Result<Vec<MusicShelf>> {
        let l = self.get(|c| match which {
            MusicWhich::Playlists => c.lists(most as usize),
            MusicWhich::Albums => c.albums(most as usize),
            MusicWhich::Artists => c.artists(),
        })?;
        Ok(l.into_iter().map(shelf).collect())
    }

    /// The songs the person likes.
    pub fn liked(&self) -> Result<MusicShelf> {
        let n = self.get(|c| c.liked_count())?;
        Ok(MusicShelf { count: Some(n), ..shelf(Shelf { kind: Kind::Liked, name: tr!("music-liked-songs"), ..Default::default() }) })
    }

    pub fn recent(&self) -> Result<Vec<MusicTrack>> {
        Ok(self.get(|c| c.recent())?.into_iter().map(track).collect())
    }

    pub fn songs(&self, of: MusicShelf, from: u32) -> Result<MusicSongs> {
        let s = self.get(|c| c.songs(&back(&of), from as usize))?;
        Ok(MusicSongs { tracks: s.tracks.into_iter().map(track).collect(), next: s.next.map(|n| n as u32), total: s.total })
    }

    pub fn albums_of(&self, artist: String) -> Result<Vec<MusicShelf>> {
        Ok(self.get(|c| c.albums_of(&artist))?.into_iter().map(shelf).collect())
    }

    pub fn places(&self) -> Result<Vec<MusicPlace>> {
        Ok(self.get(|c| c.devices())?.into_iter().map(|d| MusicPlace { id: d.id, name: d.name, kind: d.kind, active: d.active }).collect())
    }

    pub fn queue(&self) -> Result<Vec<MusicTrack>> {
        Ok(self.get(|c| c.queue())?.into_iter().map(track).collect())
    }

    pub fn likes(&self, uri: String) -> Result<bool> {
        self.get(|c| c.likes(&uri))
    }

    /// `None`: nobody wrote them, or they are off.
    pub fn words(&self, of: MusicTrack) -> Result<Option<MusicWords>> {
        if !self.state().lyrics {
            return Ok(None);
        }
        let t = Track { uri: of.uri, name: of.name, artist: of.artist, album: of.album, ms: of.ms, cover: Cover::default() };
        let w = lyrics::get(&t).map_err(|e| said(e.message()))?;
        Ok(w.map(|w| MusicWords { lines: w.lines.into_iter().map(|l| MusicLine { ms: l.ms, text: l.text }).collect(), timed: w.timed }))
    }

    /// A cover.
    pub fn picture(&self, address: String) -> Result<Vec<u8>> {
        spotify::picture(&address).map_err(|e| said(e.message()))
    }
}

/// Whether it is a song, an album, a list or an artist of Spotify.
#[uniffi::export]
pub fn music_address(address: String) -> bool {
    folio_music::spotify_ref(&address).is_some_and(|(k, _)| k != "episode" && k != "show")
}

/// The address of something of Spotify, for the browser and for a page.
#[uniffi::export]
pub fn music_open(uri: String) -> Option<String> {
    folio_music::open_url(&uri)
}
