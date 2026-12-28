//! Music (mockup `crates/ui/mockup/musica/`): Spotify with the person's own application, Spotify Soloist to sound on
//! this computer, and what another application plays. The tab is [`page`], the player at the foot of the sidebar
//! [`bar`] and its part of Ajustes › Integraciones [`cards`]; what talks to each one is `folio_music`.
//!
//! All of it is of this device: the connection is, and what depends on it goes with it. Nothing of it reaches Quill:
//! Spotify's rules forbid it.

mod bar;
mod cards;
mod covers;
mod page;

pub use bar::{connected, home_card, watch};

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use folio_i18n::tr;
use folio_music::soloist::{End, Event, Here, Soloist};
use folio_music::spotify::Client;
use folio_music::system::{self, Art, Order, Other};
use folio_music::{Cover, Device, Error, Kind, Playing, Repeat, Shelf, Track, auth, lyrics};
use gpui::prelude::*;
use gpui::{App, Context, Entity, EventEmitter, Global, SharedString, Task};
use serde_json::{Value, json};
use web_time::{Duration, Instant};
use zeroize::Zeroizing;

use crate::app::FolioApp;
use crate::screens::MainView;

pub use cards::MusicCard;
pub use page::MusicPage;

const REFRESH: &str = "music/spotify";
/// How it is called among the places of the account.
const NAME: &str = "Folio";
const TICK: Duration = Duration::from_secs(1);
/// After an order, what Spotify says is still of before for a moment.
const SETTLE: Duration = Duration::from_millis(900);
/// How long a player that is being opened may take before the song is given up.
const OPENING: Duration = Duration::from_secs(20);

static CONNECTED: AtomicBool = AtomicBool::new(false);

/// What a menu of the music shows.
#[derive(Clone, Debug, PartialEq)]
pub enum MusicMenu {
    Song(Box<Track>),
    /// «Dónde suena».
    Places,
    /// The lists, for «Al entrar en modo zen».
    Zen,
}

#[derive(Clone, Debug, PartialEq)]
struct Prefs {
    /// The person's application in Spotify.
    client: Option<String>,
    name: String,
    lyrics: bool,
    zen: Option<Shelf>,
    zen_stop: bool,
    others: bool,
    soloist: Option<PathBuf>,
    version: String,
    /// Its key was given.
    keyed: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        // (a Mac asks for permission for each application, so there it has to be wanted)
        Self { client: None, name: String::new(), lyrics: true, zen: None, zen_stop: true, others: !cfg!(target_os = "macos"), soloist: None, version: String::new(), keyed: false }
    }
}

impl Prefs {
    fn path(dir: &Path) -> PathBuf {
        dir.join("music.json")
    }

    fn load(dir: &Path) -> Self {
        let read = folio_store::fs::read(Self::path(dir)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        read.map(|v| Self::from_json(&v)).unwrap_or_default()
    }

    fn from_json(v: &Value) -> Self {
        let d = Self::default();
        let text = |k: &str| v[k].as_str().filter(|s| !s.is_empty()).map(str::to_string);
        let zen = text("zen").and_then(|uri| {
            let liked = uri == "liked";
            (liked || folio_music::spotify_ref(&uri).is_some()).then(|| Shelf { kind: if liked { Kind::Liked } else { Kind::List }, uri: if liked { String::new() } else { uri }, name: text("zenName").unwrap_or_default(), ..Default::default() })
        });
        Self {
            client: text("client").and_then(|c| auth::client_id(&c)),
            name: text("name").unwrap_or_default(),
            lyrics: v["lyrics"].as_bool().unwrap_or(d.lyrics),
            zen,
            zen_stop: v["zenStop"].as_bool().unwrap_or(d.zen_stop),
            others: v["others"].as_bool().unwrap_or(d.others),
            soloist: text("soloist").map(PathBuf::from),
            version: text("soloistVersion").unwrap_or_default(),
            keyed: v["soloistKey"].as_bool().unwrap_or(false),
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "client": self.client,
            "name": self.name,
            "lyrics": self.lyrics,
            "zen": self.zen.as_ref().map(|z| if z.kind == Kind::Liked { "liked" } else { z.uri.as_str() }),
            "zenName": self.zen.as_ref().map(|z| z.name.as_str()),
            "zenStop": self.zen_stop,
            "others": self.others,
            "soloist": self.soloist.as_ref().and_then(|p| p.to_str()),
            "soloistVersion": self.version,
            "soloistKey": self.keyed,
        })
    }
}

/// What came of asking.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Load<T> {
    Waiting,
    Ready(T),
    Failed(Error),
}

impl<T> Load<T> {
    fn of(r: Result<T, Error>) -> Self {
        match r {
            Ok(v) => Load::Ready(v),
            Err(e) => Load::Failed(e),
        }
    }

    fn ready(&self) -> Option<&T> {
        match self {
            Load::Ready(v) => Some(v),
            _ => None,
        }
    }
}

/// The account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Account {
    Off,
    /// Its key is being read.
    Reading,
    In,
    /// It has to sign in again.
    Out,
}

/// The cover, wherever it comes from.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Pic {
    #[default]
    None,
    Web(Cover),
    Here(Art),
}

/// What sounds, whoever plays it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Now {
    /// Another application's, or the account's.
    pub other: bool,
    pub title: SharedString,
    /// The artist, or the application when there is none.
    pub by: SharedString,
    pub pic: Pic,
    /// Of Spotify.
    pub track: Option<Track>,
    pub on: bool,
    pub at_ms: i64,
    /// 0: not known.
    pub ms: i64,
    pub next: bool,
    pub previous: bool,
    pub seek: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub volume: Option<u8>,
    pub place: SharedString,
}

/// Something to be played.
#[derive(Clone, Debug)]
struct Wish {
    of: Option<String>,
    at: Option<String>,
    more: Vec<String>,
}

struct Seen<T> {
    what: T,
    when: Instant,
}

impl<T> Seen<T> {
    fn new(what: T) -> Self {
        Self { what, when: Instant::now() }
    }

    /// Where a song that was at `at` is now.
    fn at(&self, at: i64, on: bool, ms: i64) -> i64 {
        let at = if on { at + self.when.elapsed().as_millis() as i64 } else { at };
        if ms > 0 { at.clamp(0, ms) } else { at.max(0) }
    }
}

pub(super) enum MusicEvent {
    Said(String),
}

pub struct Music {
    app: gpui::WeakEntity<FolioApp>,
    dir: PathBuf,
    prefs: Prefs,
    pub(super) account: Account,
    client: Option<Arc<Client>>,
    /// Grows with each account: what was asked for another is not looked at.
    epoch: usize,
    soloist: Option<Arc<Soloist>>,
    here: Option<Seen<Here>>,
    /// It ended by itself: why.
    ended: Option<End>,
    opening: bool,
    waiting: Option<(Wish, Instant)>,
    /// What the account plays, by its Web API.
    far: Option<Seen<Playing>>,
    other: Option<Seen<Other>>,
    asked_far: Instant,
    asked_other: Instant,
    asking_far: bool,
    asking_other: bool,
    /// Until when Spotify's refusal says to wait.
    calm: Option<Instant>,
    pub(super) covers: covers::Covers,
    liked: Option<(String, bool)>,
    pub(super) places: Load<Vec<Device>>,
    pub(super) queue: Load<Vec<Track>>,
    queue_of: String,
    pub(super) words: Option<(String, Load<Option<lyrics::Lyrics>>)>,
    pub(super) zen_lists: Load<Vec<Shelf>>,
    /// The zen mode put it.
    zen_on: bool,
    /// The player at the foot of the sidebar, open.
    pub(super) unfolded: bool,
    /// The tab is seen, or its big player.
    pub(super) seen: bool,
    signing: Option<Arc<AtomicBool>>,
    /// A slider being moved: the song's (or the volume's), and where it is.
    sliding: Option<(bool, u32, Task<()>)>,
    _loop: Task<()>,
}

impl EventEmitter<MusicEvent> for Music {}

struct Held(Entity<Music>);
impl Global for Held {}

pub fn music(cx: &App) -> Option<Entity<Music>> {
    cx.try_global::<Held>().map(|h| h.0.clone())
}

/// Whether Folio can play what is at this address.
pub fn playable(url: &str) -> bool {
    CONNECTED.load(Ordering::Relaxed) && folio_music::spotify_ref(url).is_some_and(|(k, _)| k != "episode" && k != "show")
}

/// The button of a block of a page.
pub fn play_url(url: &str, cx: &mut App) {
    let (Some((kind, id)), Some(m)) = (folio_music::spotify_ref(url), music(cx)) else { return };
    let uri = format!("spotify:{kind}:{id}");
    m.update(cx, |m, cx| {
        let wish = if kind == "track" { Wish { of: None, at: Some(uri), more: Vec::new() } } else { Wish { of: Some(uri), at: None, more: Vec::new() } };
        m.play(wish, cx);
    });
}

/// The zen mode begins or ends.
pub fn zen(on: bool, cx: &mut App) {
    if let Some(m) = music(cx) {
        m.update(cx, |m, cx| m.zen(on, cx));
    }
}

/// With Folio: once, for the whole installation.
pub fn start(dir: PathBuf, app: gpui::WeakEntity<FolioApp>, cx: &mut App) {
    let m = cx.new(|cx| Music::new(dir, app.clone(), cx));
    cx.subscribe(&m, move |_, ev: &MusicEvent, cx| {
        let MusicEvent::Said(text) = ev;
        app.update(cx, |a, cx| a.toast_error(text.clone(), cx)).ok();
    })
    .detach();
    // Its player ends with it: it is another process.
    cx.on_app_quit({
        let m = m.clone();
        move |cx| {
            m.update(cx, |m, _| m.soloist = None);
            async {}
        }
    })
    .detach();
    cx.set_global(Held(m));
}

impl Music {
    fn new(dir: PathBuf, app: gpui::WeakEntity<FolioApp>, cx: &mut Context<Self>) -> Self {
        let prefs = Prefs::load(&dir);
        let long_ago = Instant::now();
        let _loop = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        });
        let mut me = Self {
            app,
            dir,
            prefs,
            account: Account::Off,
            client: None,
            epoch: 0,
            soloist: None,
            here: None,
            ended: None,
            opening: false,
            waiting: None,
            far: None,
            other: None,
            asked_far: long_ago,
            asked_other: long_ago,
            asking_far: false,
            asking_other: false,
            calm: None,
            covers: Default::default(),
            liked: None,
            places: Load::Waiting,
            queue: Load::Waiting,
            queue_of: String::new(),
            words: None,
            zen_lists: Load::Waiting,
            zen_on: false,
            unfolded: false,
            seen: false,
            signing: None,
            sliding: None,
            _loop,
        };
        if me.prefs.client.is_some() {
            me.account = Account::Reading;
            cx.spawn(async move |this, cx| {
                let key = cx.background_spawn(async { crate::quill::keys::read_named(REFRESH).map(|k| k.0) }).await;
                this.update(cx, |this, cx| match key {
                    Some(k) => this.enter(k, cx),
                    None => this.set_account(Account::Out, cx),
                })
                .ok();
            })
            .detach();
        }
        me
    }

    fn change(&mut self, f: impl FnOnce(&mut Prefs), cx: &mut Context<Self>) {
        f(&mut self.prefs);
        let _ = folio_store::fs::create_dir_all(&self.dir);
        if let Err(e) = folio_store::fs::write(Prefs::path(&self.dir), self.prefs.to_json().to_string()) {
            crate::diag::warn("music: settings not saved", &[("error", crate::diag::err(&e))]);
        }
        cx.notify();
    }

    fn set_account(&mut self, a: Account, cx: &mut Context<Self>) {
        self.account = a;
        CONNECTED.store(a == Account::In, Ordering::Relaxed);
        cx.notify();
    }

    pub(super) fn connected(&self) -> bool {
        self.account == Account::In
    }

    // -- the account ------------------------------------------------------------------------------

    fn enter(&mut self, refresh: Zeroizing<String>, cx: &mut Context<Self>) {
        let Some(id) = self.prefs.client.clone() else { return };
        let keep = Box::new(|k: &str| {
            if let Err(e) = crate::quill::keys::put_named(REFRESH, k) {
                crate::diag::warn("music: the new permission was not kept", &[("error", crate::diag::text(&e))]);
            }
        });
        self.epoch += 1;
        self.client = Some(Arc::new(Client::new(&id, refresh, keep)));
        self.set_account(Account::In, cx);
        self.look_far(cx);
    }

    /// Open the browser and wait for the answer. `done`: it is connected, or why not (`None`: the person left it).
    pub(super) fn sign_in(&mut self, client: &str, done: impl FnOnce(&mut App, Result<(), Option<String>>) + 'static, cx: &mut Context<Self>) {
        self.stop_signing();
        let client = client.to_string();
        let sign = match auth::SignIn::new(&client) {
            Ok(s) => s,
            Err(e) => {
                crate::diag::warn("music: could not wait for the browser", &[("error", crate::diag::err(&e))]);
                return cx.defer(move |cx| done(cx, Err(Some(tr!("music-sign-failed")))));
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        self.signing = Some(stop.clone());
        crate::kinds::open_url(cx, &sign.url);
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(async move {
                    let code = sign.wait(&stop).map_err(|s| match s {
                        auth::Stopped::Cancelled => None,
                        auth::Stopped::Late => Some(tr!("music-sign-late")),
                        auth::Stopped::Failed => Some(tr!("music-sign-failed")),
                    })?;
                    let key = folio_music::spotify::exchange(&client, &code, &sign.redirect, &sign.verifier).map_err(|e| Some(e.message()))?;
                    crate::quill::keys::put_named(REFRESH, &key).map_err(Some)?;
                    // What it gives here is already the new permission, if there is one: read again below.
                    let who = Client::new(&client, key, Box::new(|k| drop(crate::quill::keys::put_named(REFRESH, k)))).me().unwrap_or_default();
                    let key = crate::quill::keys::read_named(REFRESH).map(|k| k.0).ok_or_else(|| Some(tr!("music-sign-failed")))?;
                    Ok::<_, Option<String>>((client, key, who))
                })
                .await;
            let out = this.update(cx, |this, cx| {
                this.signing = None;
                r.map(|(client, key, who)| {
                    this.change(
                        |p| {
                            p.client = Some(client);
                            p.name = who;
                        },
                        cx,
                    );
                    this.enter(key, cx);
                })
            });
            if let Ok(out) = out {
                cx.update(|cx| done(cx, out));
            }
        })
        .detach();
    }

    pub(super) fn stop_signing(&mut self) {
        if let Some(s) = self.signing.take() {
            s.store(true, Ordering::Relaxed);
        }
    }

    /// Everything of Spotify goes, as its rules ask.
    pub(super) fn leave(&mut self, cx: &mut Context<Self>) {
        self.epoch += 1;
        (self.client, self.far, self.here, self.soloist, self.waiting) = (None, None, None, None, None);
        (self.liked, self.words, self.zen_on) = (None, None, false);
        (self.places, self.queue, self.zen_lists) = (Load::Waiting, Load::Waiting, Load::Waiting);
        self.covers.clear(cx);
        self.change(
            |p| {
                (p.client, p.zen, p.name) = (None, None, String::new());
            },
            cx,
        );
        self.set_account(Account::Off, cx);
        cx.background_spawn(async { crate::quill::keys::erase_named(REFRESH) }).detach();
        crate::diag::info("music: Spotify disconnected", &[]);
    }

    /// Ask something to Spotify, away from the interface.
    pub(super) fn ask<T: Send + 'static>(&mut self, f: impl FnOnce(&Client) -> Result<T, Error> + Send + 'static, then: impl FnOnce(&mut Self, Result<T, Error>, &mut Context<Self>) + 'static, cx: &mut Context<Self>) {
        let Some(c) = self.client.clone() else { return };
        let epoch = self.epoch;
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { f(&c) }).await;
            this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                match &r {
                    Err(Error::SignedOut) => this.set_account(Account::Out, cx),
                    Err(Error::Busy(s)) => this.calm = Some(Instant::now() + Duration::from_secs((*s).clamp(1, 3600))),
                    _ => {}
                }
                then(this, r, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // -- Soloist ----------------------------------------------------------------------------------

    fn soloist_dirs(&self) -> (PathBuf, PathBuf) {
        let d = self.dir.join("soloist");
        (d.join("data"), d.join("cache"))
    }

    pub(super) fn has_soloist(&self) -> bool {
        self.prefs.soloist.is_some() && self.prefs.keyed
    }

    /// Open it if it is there and closed.
    pub(super) fn open_soloist(&mut self, cx: &mut Context<Self>) {
        if self.soloist.is_some() || self.opening || self.ended == Some(End::Expired) || !self.has_soloist() || !self.connected() {
            return;
        }
        let Some(exe) = self.prefs.soloist.clone() else { return };
        self.opening = true;
        let (data, cache) = self.soloist_dirs();
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        cx.spawn(async move |this, cx| {
            use futures::StreamExt;
            let made = cx
                .background_spawn(async move {
                    Soloist::start(&exe, NAME, &data, &cache, move |e| {
                        let _ = tx.unbounded_send(e);
                    })
                })
                .await;
            let ok = made.is_ok();
            let up = this.update(cx, |this, cx| {
                this.opening = false;
                match made {
                    Ok(s) => this.soloist = Some(Arc::new(s)),
                    Err(e) => {
                        crate::diag::warn("music: Soloist did not start", &[("error", crate::diag::err(&e))]);
                        this.ended = Some(End::Failed);
                    }
                }
                cx.notify();
            });
            if up.is_err() || !ok {
                return;
            }
            while let Some(e) = rx.next().await {
                if this.update(cx, |this, cx| this.heard(e, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn heard(&mut self, e: Event, cx: &mut Context<Self>) {
        match e {
            Event::Now(h) => {
                if h.active {
                    self.ended = None;
                    if !h.next.is_empty() {
                        self.queue = Load::Ready(h.next.clone());
                    }
                }
                let song = h.playing.track.as_ref().map(|t| t.uri.clone());
                self.here = Some(Seen::new(h));
                self.new_song(song, cx);
            }
            Event::Ended(why) => {
                self.ended = Some(why);
                (self.soloist, self.here) = (None, None);
                if self.waiting.take().is_some() {
                    self.say(match why {
                        End::Expired => tr!("music-solo-expired"),
                        End::Failed => tr!("music-solo-failed"),
                    }, cx);
                }
            }
        }
        self.try_wish(cx);
        cx.notify();
    }

    fn sounding_here(&self) -> Option<&Seen<Here>> {
        self.here.as_ref().filter(|h| h.what.active && self.soloist.is_some())
    }

    // -- what sounds ------------------------------------------------------------------------------

    fn spotify_now(&self) -> Option<Now> {
        let (p, at) = match self.sounding_here() {
            Some(h) => (&h.what.playing, h.at(h.what.playing.at_ms, h.what.playing.on, h.what.playing.track.as_ref().map_or(0, |t| t.ms))),
            None => {
                let f = self.far.as_ref()?;
                (&f.what, f.at(f.what.at_ms, f.what.on, f.what.track.as_ref().map_or(0, |t| t.ms)))
            }
        };
        let t = p.track.clone()?;
        Some(Now {
            other: false,
            title: t.name.clone().into(),
            by: t.artist.clone().into(),
            pic: Pic::Web(t.cover.clone()),
            on: p.on,
            at_ms: at,
            ms: t.ms,
            next: true,
            previous: true,
            seek: t.ms > 0,
            shuffle: p.shuffle,
            repeat: p.repeat,
            volume: p.volume,
            place: p.place.clone().into(),
            track: Some(t),
        })
    }

    fn other_now(&self) -> Option<Now> {
        let s = self.other.as_ref()?;
        let o = &s.what;
        let by = match (o.artist.is_empty(), o.app.is_empty()) {
            (false, false) => format!("{} · {}", o.artist, o.app),
            (false, true) => o.artist.clone(),
            _ => o.app.clone(),
        };
        Some(Now {
            other: true,
            title: o.title.clone().into(),
            by: by.into(),
            pic: Pic::Here(o.cover.clone()),
            track: None,
            on: o.on,
            at_ms: s.at(o.at_ms, o.on, o.ms),
            ms: o.ms,
            next: o.next,
            previous: o.previous,
            seek: o.seek && o.ms > 0,
            shuffle: false,
            repeat: Repeat::Off,
            volume: None,
            place: o.app.clone().into(),
        })
    }

    /// What sounds; if nothing does, what is paused. The account goes first.
    pub(super) fn now(&self) -> Option<Now> {
        let (a, b) = (self.spotify_now(), self.other_now());
        match (a, b) {
            (Some(a), Some(b)) => Some(if b.on && !a.on { b } else { a }),
            (a, b) => a.or(b),
        }
    }

    /// Of the account: the big player shows no other.
    pub(super) fn song_now(&self) -> Option<Now> {
        self.spotify_now()
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.waiting.as_ref().is_some_and(|(_, t)| now > *t) {
            self.waiting = None;
            self.say(if self.here.as_ref().is_some_and(|h| h.what.paired) { Error::NoDevice.message() } else { tr!("music-solo-pair", name = NAME) }, cx);
        }
        let sounds = self.now();
        if self.connected() && self.calm.is_none_or(|c| now > c) && self.sounding_here().is_none() {
            // Often while it sounds; little when there is nothing, and at once when the song is over.
            let f = self.spotify_now();
            let every = match &f {
                Some(n) if n.on && n.ms > 0 && n.at_ms >= n.ms => 1,
                Some(n) if n.on => 5,
                _ if self.seen => 6,
                Some(_) => 15,
                None => 30,
            };
            if now.duration_since(self.asked_far) >= Duration::from_secs(every) {
                self.look_far(cx);
            }
        }
        let every = if cfg!(target_os = "macos") { 5 } else { 2 };
        if self.prefs.others && !self.asking_other && now.duration_since(self.asked_other) >= Duration::from_secs(every) {
            self.look_other(cx);
        }
        // The time goes on.
        if sounds.is_some_and(|n| n.on) {
            cx.notify();
        }
    }

    fn look_far(&mut self, cx: &mut Context<Self>) {
        if self.asking_far {
            return;
        }
        self.asking_far = true;
        self.asked_far = Instant::now();
        let asked = self.asked_far;
        self.ask(
            |c| c.playing(),
            move |this, r, cx| {
                this.asking_far = false;
                // An order was given meanwhile: this is of before.
                if this.asked_far > asked {
                    return this.look_far(cx);
                }
                if let Ok(p) = r {
                    let song = p.as_ref().and_then(|p| p.track.as_ref()).map(|t| t.uri.clone());
                    this.far = p.map(Seen::new);
                    if this.sounding_here().is_none() {
                        this.new_song(song, cx);
                    }
                }
            },
            cx,
        );
    }

    fn look_other(&mut self, cx: &mut Context<Self>) {
        self.asked_other = Instant::now();
        self.asking_other = true;
        let last = self.other.as_ref().map(|o| o.what.clone());
        let without = self.connected();
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { system::look(last.as_ref(), without) }).await;
            this.update(cx, |this, cx| {
                this.asking_other = false;
                let new = r.filter(|_| this.prefs.others);
                let same = match (&this.other, &new) {
                    (None, None) => true,
                    (Some(a), Some(b)) => a.what == *b && !b.on,
                    _ => false,
                };
                if !same {
                    this.other = new.map(Seen::new);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Whether the person likes it, and its words, when it is another one.
    fn new_song(&mut self, uri: Option<String>, cx: &mut Context<Self>) {
        let Some(uri) = uri else { return };
        if self.liked.as_ref().is_none_or(|l| l.0 != uri) {
            self.liked = Some((uri.clone(), false));
            let u = uri.clone();
            self.ask(
                move |c| c.likes(&u),
                move |this, r, _| {
                    if let (Ok(v), Some(l)) = (r, &mut this.liked)
                        && l.0 == uri
                    {
                        l.1 = v;
                    }
                },
                cx,
            );
        }
        if self.seen {
            self.want_queue(cx);
            self.want_words(cx);
        }
    }

    pub(super) fn likes(&self, uri: &str) -> bool {
        self.liked.as_ref().is_some_and(|l| l.0 == uri && l.1)
    }

    /// What comes after, if it is not the one there is.
    pub(super) fn want_queue(&mut self, cx: &mut Context<Self>) {
        let Some(uri) = self.spotify_now().and_then(|n| n.track).map(|t| t.uri) else { return };
        if self.queue_of == uri || self.sounding_here().is_some_and(|h| !h.what.next.is_empty()) {
            return;
        }
        self.queue_of = uri;
        self.ask(|c| c.queue(), |this, r, _| this.queue = Load::of(r), cx);
    }

    pub(super) fn want_words(&mut self, cx: &mut Context<Self>) {
        if !self.prefs.lyrics {
            return;
        }
        let Some(t) = self.spotify_now().and_then(|n| n.track) else { return };
        if self.words.as_ref().is_some_and(|w| w.0 == t.uri) {
            return;
        }
        let uri = t.uri.clone();
        self.words = Some((uri.clone(), Load::Waiting));
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { lyrics::get(&t) }).await;
            this.update(cx, |this, cx| {
                if let Some(w) = this.words.as_mut().filter(|w| w.0 == uri) {
                    w.1 = Load::of(r);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    // -- orders -----------------------------------------------------------------------------------

    fn say(&mut self, text: String, cx: &mut Context<Self>) {
        cx.emit(MusicEvent::Said(text));
    }

    /// Tell the account's player, wherever it is.
    fn tell(&mut self, f: impl FnOnce(&Client) -> Result<(), Error> + Send + 'static, cx: &mut Context<Self>) {
        self.asked_far = Instant::now();
        self.ask(
            f,
            |this, r, cx| {
                if let Err(e) = r {
                    this.say(e.message(), cx);
                }
                this.soon(cx);
            },
            cx,
        );
    }

    /// Look again once Spotify knows of it.
    fn soon(&mut self, cx: &mut Context<Self>) {
        self.asked_far = Instant::now();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            this.update(cx, |this, cx| this.look_far(cx)).ok();
        })
        .detach();
    }

    fn tell_other(&mut self, o: Order, cx: &mut Context<Self>) {
        let Some(s) = self.other.as_mut() else { return };
        // Shown at once.
        let at = s.at(s.what.at_ms, s.what.on, s.what.ms);
        s.what.at_ms = if let Order::Seek(ms) = o { ms } else { at };
        s.when = Instant::now();
        match o {
            Order::Play => s.what.on = true,
            Order::Pause => s.what.on = false,
            _ => {}
        }
        let to = s.what.clone();
        self.asked_other = Instant::now();
        cx.background_spawn(async move { system::order(&to, o) }).detach();
        cx.notify();
    }

    /// The account's player as it will be, until it says so.
    fn guess(&mut self, f: impl FnOnce(&mut Playing)) {
        let here = self.sounding_here().is_some();
        let when = Instant::now();
        let now = self.spotify_now().map(|n| n.at_ms);
        let p = if here { self.here.as_mut().map(|h| (&mut h.what.playing, &mut h.when)) } else { self.far.as_mut().map(|f| (&mut f.what, &mut f.when)) };
        if let Some((p, w)) = p {
            p.at_ms = now.unwrap_or(p.at_ms);
            *w = when;
            f(p);
        }
    }

    /// The one that is told: this computer's player when it is the one that sounds.
    fn local(&self) -> Option<Arc<Soloist>> {
        self.sounding_here().and(self.soloist.clone())
    }

    /// For the assistant: `play`, how it has to be (none: the other way round); `skip`, forward or back. `false`: Folio sees nothing playing.
    pub(crate) fn press(&mut self, play: Option<bool>, skip: Option<bool>, cx: &mut Context<Self>) -> bool {
        let Some(n) = self.now() else { return false };
        if let Some(forward) = skip {
            self.skip(forward, cx);
        } else if play != Some(n.on) {
            self.toggle(cx);
        }
        true
    }

    pub(super) fn toggle(&mut self, cx: &mut Context<Self>) {
        let Some(n) = self.now() else { return };
        if n.other {
            return self.tell_other(if n.on { Order::Pause } else { Order::Play }, cx);
        }
        self.guess(|p| p.on = !p.on);
        match (self.local(), n.on) {
            (Some(s), true) => s.pause(),
            (Some(s), false) => s.play(None),
            (None, true) => self.tell(|c| c.pause(), cx),
            (None, false) => self.tell(|c| c.resume(), cx),
        }
        cx.notify();
    }

    pub(super) fn skip(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(n) = self.now() else { return };
        if n.other {
            return self.tell_other(if forward { Order::Next } else { Order::Previous }, cx);
        }
        match (self.local(), forward) {
            (Some(s), true) => s.next(),
            (Some(s), false) => s.previous(),
            (None, true) => self.tell(|c| c.next(), cx),
            (None, false) => self.tell(|c| c.previous(), cx),
        }
        cx.notify();
    }

    pub(super) fn seek(&mut self, ms: i64, cx: &mut Context<Self>) {
        let Some(n) = self.now() else { return };
        if n.other {
            return self.tell_other(Order::Seek(ms), cx);
        }
        self.guess(|p| p.at_ms = ms);
        match self.local() {
            Some(s) => s.seek(ms),
            None => self.tell(move |c| c.seek(ms), cx),
        }
        cx.notify();
    }

    /// A slider moves: told once it is still. `song`: of the song, in seconds; else the volume.
    pub(super) fn slide(&mut self, song: bool, v: u32, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(220)).await;
            this.update(cx, |this, cx| {
                let was = this.sliding.take();
                match was {
                    Some((true, v, _)) => this.seek(i64::from(v) * 1000, cx),
                    Some((false, v, _)) => this.set_volume(v.min(100) as u8, cx),
                    None => {}
                }
            })
            .ok();
        });
        self.sliding = Some((song, v, task));
        cx.notify();
    }

    pub(super) fn slid(&self, song: bool) -> Option<u32> {
        self.sliding.as_ref().filter(|s| s.0 == song).map(|s| s.1)
    }

    pub(super) fn set_volume(&mut self, v: u8, cx: &mut Context<Self>) {
        self.guess(|p| p.volume = Some(v));
        match self.local() {
            Some(s) => s.volume(v),
            None => self.tell(move |c| c.volume(v), cx),
        }
        cx.notify();
    }

    pub(super) fn set_shuffle(&mut self, on: bool, cx: &mut Context<Self>) {
        self.guess(|p| p.shuffle = on);
        match self.local() {
            Some(s) => s.shuffle(on),
            None => self.tell(move |c| c.shuffle(on), cx),
        }
        self.queue_of.clear();
        cx.notify();
    }

    pub(super) fn set_repeat(&mut self, r: Repeat, cx: &mut Context<Self>) {
        self.guess(|p| p.repeat = r);
        match self.local() {
            Some(s) => s.repeat(r),
            None => self.tell(move |c| c.repeat(r), cx),
        }
        cx.notify();
    }

    pub(super) fn like(&mut self, uri: &str, on: bool, cx: &mut Context<Self>) {
        self.liked = Some((uri.to_string(), on));
        let u = uri.to_string();
        self.ask(
            {
                let u = u.clone();
                move |c| c.like(&u, on)
            },
            move |this, r, cx| {
                if let Err(e) = r {
                    this.liked = Some((u, !on));
                    this.say(e.message(), cx);
                }
            },
            cx,
        );
        cx.notify();
    }

    pub(super) fn add(&mut self, uri: &str, cx: &mut Context<Self>) {
        let u = uri.to_string();
        self.queue_of.clear();
        match self.local() {
            Some(s) => s.add(&u),
            None => self.tell(move |c| c.add(&u), cx),
        }
    }

    /// All of `s`.
    pub(super) fn play_shelf(&mut self, s: &Shelf, cx: &mut Context<Self>) {
        if s.kind != Kind::Liked {
            return self.play(Wish { of: Some(s.uri.clone()), at: None, more: Vec::new() }, cx);
        }
        // It has no address of its own: its songs, one after another.
        let s = s.clone();
        self.ask(
            move |c| c.songs(&s, 0),
            |this, r, cx| match r {
                Ok(l) => this.play_songs(&l.tracks, 0, cx),
                Err(e) => this.say(e.message(), cx),
            },
            cx,
        );
    }

    /// From the song `ix` of `s`, on. `songs`: those that are known.
    pub(super) fn play_from(&mut self, s: &Shelf, songs: &[Track], ix: usize, cx: &mut Context<Self>) {
        let Some(t) = songs.get(ix) else { return };
        if s.kind == Kind::Liked {
            return self.play_songs(songs, ix, cx);
        }
        self.play(Wish { of: Some(s.uri.clone()), at: Some(t.uri.clone()), more: Vec::new() }, cx);
    }

    pub(super) fn play_songs(&mut self, songs: &[Track], ix: usize, cx: &mut Context<Self>) {
        let mut rest = songs.iter().skip(ix).map(|t| t.uri.clone());
        if let Some(first) = rest.next() {
            self.play(Wish { of: None, at: Some(first), more: rest.collect() }, cx);
        }
    }

    fn play(&mut self, w: Wish, cx: &mut Context<Self>) {
        match self.account {
            Account::In => {}
            Account::Reading => return,
            _ => return self.say(Error::SignedOut.message(), cx),
        }
        self.queue_of.clear();
        let again = w.clone();
        self.asked_far = Instant::now();
        self.ask(
            move |c| {
                let r = c.play(w.of.as_deref(), w.at.as_deref(), &w.more, None);
                if r != Err(Error::NoDevice) {
                    return r;
                }
                Err(Error::NoDevice)
            },
            move |this, r, cx| match r {
                Ok(()) => this.soon(cx),
                Err(Error::NoDevice) => this.play_nowhere(again, cx),
                Err(e) => this.say(e.message(), cx),
            },
            cx,
        );
    }

    /// Nothing is active: this computer, if it can; else the first place there is.
    fn play_nowhere(&mut self, w: Wish, cx: &mut Context<Self>) {
        if self.has_soloist() && self.ended != Some(End::Expired) {
            self.waiting = Some((w, Instant::now() + OPENING));
            self.open_soloist(cx);
            return self.try_wish(cx);
        }
        let expired = self.ended == Some(End::Expired);
        self.ask(
            move |c| {
                let d = c.devices()?.into_iter().next().ok_or(Error::NoDevice)?;
                c.play(w.of.as_deref(), w.at.as_deref(), &w.more, Some(&d.id))
            },
            move |this, r, cx| match r {
                Ok(()) => this.soon(cx),
                Err(Error::NoDevice) if expired => this.say(tr!("music-solo-expired"), cx),
                Err(Error::NoDevice) => this.say(tr!("music-nowhere"), cx),
                Err(e) => this.say(e.message(), cx),
            },
            cx,
        );
    }

    /// What was waiting for this computer's player to be ready.
    fn try_wish(&mut self, cx: &mut Context<Self>) {
        let (Some(s), true) = (self.soloist.clone(), self.here.as_ref().is_some_and(|h| h.what.paired)) else { return };
        let Some((w, _)) = self.waiting.take() else { return };
        s.activate();
        self.ask(
            move |c| {
                std::thread::sleep(Duration::from_millis(1200));
                match c.play(w.of.as_deref(), w.at.as_deref(), &w.more, None) {
                    // It is not yet among the places of the account: told by its own door.
                    Err(Error::NoDevice) => {
                        s.play(w.at.as_deref().or(w.of.as_deref()));
                        w.more.iter().take(20).for_each(|u| s.add(u));
                        Ok(())
                    }
                    r => r,
                }
            },
            |this, r, cx| match r {
                Ok(()) => this.soon(cx),
                Err(e) => this.say(e.message(), cx),
            },
            cx,
        );
    }

    /// Read again the places of the account.
    pub(super) fn want_places(&mut self, cx: &mut Context<Self>) {
        self.ask(|c| c.devices(), |this, r, _| this.places = Load::of(r), cx);
    }

    /// `None`: this computer.
    pub(super) fn sound_at(&mut self, d: Option<Device>, cx: &mut Context<Self>) {
        match d {
            None => match &self.soloist {
                Some(s) if self.here.as_ref().is_some_and(|h| h.what.paired) => {
                    s.activate();
                    self.soon(cx);
                }
                _ => {
                    self.open_soloist(cx);
                    self.say(tr!("music-solo-pair", name = NAME), cx);
                }
            },
            Some(d) => self.tell(move |c| c.move_to(&d.id), cx),
        }
    }

    pub(super) fn is_here(&self) -> bool {
        self.sounding_here().is_some()
    }

    // -- zen --------------------------------------------------------------------------------------

    pub(super) fn want_zen_lists(&mut self, cx: &mut Context<Self>) {
        self.ask(|c| c.lists(100), |this, r, _| this.zen_lists = Load::of(r), cx);
    }

    fn zen(&mut self, on: bool, cx: &mut Context<Self>) {
        if on {
            if self.connected()
                && let Some(s) = self.prefs.zen.clone()
            {
                self.zen_on = true;
                self.play_shelf(&s, cx);
            }
        } else if std::mem::take(&mut self.zen_on) && self.prefs.zen_stop && self.spotify_now().is_some_and(|n| n.on) {
            match self.local() {
                Some(s) => s.pause(),
                None => self.tell(|c| c.pause(), cx),
            }
            self.guess(|p| p.on = false);
            cx.notify();
        }
    }
}

// -- in the window ---------------------------------------------------------------------------------

impl FolioApp {
    pub(crate) fn show_music(&mut self, cx: &mut Context<Self>) {
        self.show_main(MainView::Music, cx);
    }

    /// The tab is about to be shown.
    pub(crate) fn open_music_view(&mut self, cx: &mut Context<Self>) {
        let Some(m) = music(cx) else { return };
        if self.screens.music.is_none() {
            let app = cx.weak_entity();
            self.screens.music = Some(cx.new(|cx| MusicPage::new(app, m, cx)));
        }
        if let Some(v) = self.screens.music.clone() {
            v.update(cx, |v, cx| v.shown(cx));
        }
    }

    /// Whether its tab is what is seen: it looks more often then.
    pub(crate) fn music_seen(&self, seen: bool, cx: &mut Context<Self>) {
        if let Some(m) = music(cx) {
            m.update(cx, |m, _| m.seen = seen);
        }
    }

    pub(crate) fn close_music_tab(&mut self, cx: &mut Context<Self>) {
        if self.screens.music.take().is_none() {
            return;
        }
        if self.screens.main == MainView::Music {
            self.show_main(MainView::Page, cx);
        }
        cx.notify();
    }

    /// The big player, from the one of the sidebar.
    pub(crate) fn show_player(&mut self, cx: &mut Context<Self>) {
        self.show_music(cx);
        // (the one of the sidebar would be the same again)
        if let Some(m) = music(cx) {
            m.update(cx, |m, _| m.unfolded = false);
        }
        if let Some(v) = self.screens.music.clone() {
            v.update(cx, |v, cx| v.show_player(cx));
        }
    }

    /// Ajustes › Integraciones, with the page of the music open.
    pub(crate) fn show_music_settings(&mut self, cx: &mut Context<Self>) {
        cards::open_next(cx);
        self.open_integrations(cx);
    }

    /// The song in the page that is open.
    pub(crate) fn music_into_page(&mut self, t: &Track, cx: &mut Context<Self>) {
        if let Some(url) = folio_music::open_url(&t.uri) {
            self.heard_into_page("spotify", format!("{} · {}", t.name, t.artist), Some(url), cx);
        }
    }

    /// What plays in another application, in the page that is open.
    pub(crate) fn other_into_page(&mut self, cx: &mut Context<Self>) {
        let Some(o) = music(cx).and_then(|m| m.read(cx).other.as_ref().map(|s| s.what.clone())) else { return };
        let text = folio_core::heard::text(&o.title, &o.artist, &o.app, &o.id, crate::clock::Clock::now().now_ms);
        self.heard_into_page("systemMedia", text, None, cx);
    }

    fn heard_into_page(&mut self, kind: &'static str, text: String, url: Option<String>, cx: &mut Context<Self>) {
        if self.current_page_id().is_none() || self.cloud_read_only(cx) {
            return self.toast_info(tr!("music-no-page"), cx);
        }
        let page = self.page.clone();
        let back = self.screens.main != MainView::Page;
        if back {
            self.show_main(MainView::Page, cx);
        }
        cx.defer(move |cx| {
            if let Some(w) = crate::shell::main_window(cx) {
                w.update(cx, |_, window, cx| page.update(cx, |p, cx| p.add_music(kind, text, url, window, cx))).ok();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_comes_back() {
        let p = Prefs {
            client: Some("0123456789abcdef0123456789abcdef".into()),
            name: "Marta".into(),
            lyrics: true,
            zen: Some(Shelf { kind: Kind::List, uri: "spotify:playlist:9z".into(), name: "Escribir".into(), ..Default::default() }),
            zen_stop: false,
            others: false,
            soloist: Some("/x/soloist".into()),
            version: "1.2.3".into(),
            keyed: true,
        };
        assert_eq!(Prefs::from_json(&p.to_json()), p);
        let liked = Prefs { zen: Some(Shelf { kind: Kind::Liked, name: "Me gusta".into(), ..Default::default() }), ..Default::default() };
        assert_eq!(Prefs::from_json(&liked.to_json()), liked);
        assert_eq!(Prefs::from_json(&json!({"client": "x", "zen": "https://evil.com"})), Prefs::default());
        assert!(Prefs::default().lyrics);
    }

    #[test]
    fn the_time_goes_on_only_while_it_sounds() {
        let s = Seen { what: (), when: Instant::now() - Duration::from_secs(3) };
        assert_eq!(s.at(1000, false, 10_000), 1000);
        assert!((4000..4500).contains(&s.at(1000, true, 10_000)));
        assert_eq!(s.at(9000, true, 10_000), 10_000);
    }
}
