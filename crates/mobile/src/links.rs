//! Tasks of Jira, GitHub, GitLab, Trello and YouTrack in a board, and notices to a channel, on the phone.
//! `folio_connect::desk` does the work, as on a computer; the keys are in the phone's Keystore and nowhere else.
//! What talks to another machine takes a while: never in the row where the rest of the phone waits.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result as Res};
use folio_connect::desk::{self, CHANNEL, CONN, Chan, Conn, Kind, Now, Status, Typed};
use folio_connect::notice::Event;
use folio_connect::{Place as Spot, linked, sync};
use folio_core::calendar::date::iso;
use folio_i18n::tr;
use folio_interop::kanban;
use folio_secrets::SecretStore;
use folio_store::roles::Action;
use folio_store::Store;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::more::{prefs, set_prefs};
use crate::notebook::{Notebook, now_ms};
use crate::{Problem, Result, lock};

/// The day «no va» was last told in the channels, only on this phone.
const TROUBLE: &str = "local.links.trouble";

struct Here {
    of: Arc<Notebook>,
    secrets: Arc<dyn SecretStore>,
}

impl desk::Room for Here {
    fn read(&self) -> Res<Store> {
        self.of.open_store("folio-phone")
    }
    fn write(&self, _: &'static str, f: Box<dyn FnOnce(&mut Store) -> Res<()> + Send>) -> std::result::Result<(), String> {
        self.of.write(f).map_err(|e| e.to_string())
    }
    fn secret(&self, id: &str) -> Option<Zeroizing<String>> {
        let b = self.secrets.get(&desk::secret_key(id)).ok().flatten()?;
        String::from_utf8(b.to_vec()).ok().map(Zeroizing::new)
    }
    fn keep_secret(&self, id: &str, secret: &str) -> std::result::Result<(), String> {
        self.secrets.put(&desk::secret_key(id), secret.as_bytes()).map_err(|e| e.message)
    }
    fn device(&self) -> String {
        self.of.read(|s| Ok(s.actor().device.clone())).unwrap_or_default()
    }
    fn new_block_id(&self, _: &str) -> String {
        folio_cloud_proto::Uuid::new_v4().to_string()
    }
}

fn said(text: String) -> Problem {
    Problem::Other { text }
}

/// Those of one kind that this person has in the notebook.
fn own<T>(s: &Store, field: &str, of: impl Fn(String, &Value) -> Option<T>) -> Res<Vec<T>> {
    Ok(prefs(s)?.iter().filter(|(_, v)| !v.is_null()).filter_map(|(k, v)| of(k.strip_prefix(field)?.to_string(), v)).collect())
}

pub(crate) fn conns(s: &Store) -> Res<Vec<Conn>> {
    own(s, CONN, Conn::of)
}

fn chans(s: &Store) -> Res<Vec<Chan>> {
    own(s, CHANNEL, Chan::of)
}

fn set_own(s: &mut Store, field: &str, id: &str, v: Option<Value>) -> Res<()> {
    let mut p = prefs(s)?;
    p.insert(format!("{field}{id}"), v.unwrap_or(Value::Null));
    set_prefs(s, &p)
}

fn now() -> Now {
    let ms = now_ms();
    let here = ms + crate::calendar::offset_at(ms);
    Now { ms, today: iso(crate::calendar::today()), minute: here.rem_euclid(86_400_000) / 60_000 }
}

/// Something that can be connected.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LinkKind {
    /// `github`, `slack`…
    pub id: String,
    pub name: String,
    pub about: String,
    /// Tasks; otherwise, notices to a channel.
    pub tasks: bool,
    /// What its fields are called; `None`: it does not have it.
    pub user_field: Option<String>,
    pub secret_field: String,
    pub base_field: Option<String>,
    /// The address has to be filled in.
    pub must_address: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LinkConn {
    pub id: String,
    /// `github`…
    pub kind: String,
    /// «GitHub»
    pub service: String,
    /// Who the key says it is.
    pub name: String,
    /// What was typed, to put the key again. `base`: only an address of one's own.
    pub user: String,
    pub base: String,
    /// The key is not on this phone.
    pub missing: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LinkEvent {
    pub id: String,
    pub name: String,
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LinkChan {
    pub id: String,
    pub kind: String,
    pub name: String,
    /// It is this phone that tells it.
    pub here: bool,
    pub missing: bool,
    /// What it did not take the last time.
    pub error: Option<String>,
    pub events: Vec<LinkEvent>,
    /// Only this page and those under it.
    pub page: Option<String>,
    /// «Toda la libreta», «Casa y sus subpáginas».
    pub scope: String,
}

/// What there is and what can be connected.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Links {
    pub kinds: Vec<LinkKind>,
    pub conns: Vec<LinkConn>,
    pub chans: Vec<LinkChan>,
}

/// How something asked by hand went.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LinkSaid {
    pub ok: bool,
    pub text: String,
}

/// How a linked board is.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LinkPill {
    /// «Folio/app · hace 3 min»
    pub text: String,
    pub bad: bool,
    pub running: bool,
    /// It is this person who syncs it.
    pub mine: bool,
    /// Why it is bad, or whose it is.
    pub note: Option<String>,
}

/// A project, a state or a column.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LinkSpot {
    pub id: String,
    pub name: String,
}

/// A column of the board and the state it is there.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LinkPair {
    pub column: String,
    pub state: String,
}

/// Where the tasks of a board come from.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LinkSetup {
    pub conn: String,
    pub place: LinkSpot,
    pub map: Vec<LinkPair>,
    /// Pull requests too.
    pub pulls: bool,
    /// Make there the cards that are new here.
    pub create: bool,
}

/// The board, to link it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LinkBoard {
    pub columns: Vec<LinkSpot>,
    /// What it has now.
    pub now: Option<LinkSetup>,
    /// It is another person who syncs it.
    pub not_yours: bool,
    pub conns: Vec<LinkPick>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LinkPick {
    pub id: String,
    /// «GitHub · ana»
    pub name: String,
    pub service: String,
    /// «Repositorio», «Tablero», «Proyecto»
    pub place_word: String,
    /// «Traer también pull requests»; `None`: it has none.
    pub pulls_word: Option<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LinkStates {
    pub states: Vec<LinkSpot>,
    pub map: Vec<LinkPair>,
}

fn pairs(map: &[(String, String)]) -> Vec<LinkPair> {
    map.iter().map(|(c, s)| LinkPair { column: c.clone(), state: s.clone() }).collect()
}

fn unpairs(map: Vec<LinkPair>) -> Vec<(String, String)> {
    map.into_iter().map(|p| (p.column, p.state)).collect()
}

fn spot(s: LinkSpot) -> Spot {
    Spot { id: s.id, name: s.name }
}

fn kind_of(id: &str) -> Result<Kind> {
    Kind::parse(id).ok_or_else(Problem::again)
}

/// What keeps the boards of an open notebook in step. One for as long as it is open.
#[derive(uniffi::Object)]
pub struct LinkDesk {
    here: Here,
    /// The notebook closed.
    stop: AtomicBool,
    boards: Mutex<HashMap<(String, String), Status>>,
    errors: Mutex<HashMap<String, String>>,
    /// One look at the channels at a time.
    telling: Mutex<()>,
}

#[uniffi::export]
impl Notebook {
    pub fn link_desk(self: Arc<Self>) -> Result<Arc<LinkDesk>> {
        let secrets = self.folio().ok_or_else(Problem::again)?.place.secrets.clone();
        Ok(Arc::new(LinkDesk { here: Here { of: self, secrets }, stop: AtomicBool::new(false), boards: Mutex::default(), errors: Mutex::default(), telling: Mutex::new(()) }))
    }
}

impl LinkDesk {
    fn room(&self) -> &dyn desk::Room {
        &self.here
    }

    fn conn(&self, id: &str) -> Result<Conn> {
        self.here.of.read(conns)?.into_iter().find(|c| c.id == id).ok_or_else(Problem::again)
    }

    fn chan(&self, id: &str) -> Result<Chan> {
        self.here.of.read(chans)?.into_iter().find(|c| c.id == id).ok_or_else(Problem::again)
    }

    fn board_of(&self, page: &str, board: &str) -> Result<(String, Option<linked::Link>)> {
        self.here.of.read(|s| {
            let b = s.load_blocks(page)?.into_iter().find(|b| b.id == board && b.kind == "kanban").context("the board is gone")?;
            let l = linked::link(&b.text);
            Ok((b.text, l))
        })
    }

    /// One pass. `None`: it is already being done.
    fn run(&self, page: &str, board: &str, conn: &Conn) -> Option<std::result::Result<sync::Done, desk::Fail>> {
        let key = (page.to_string(), board.to_string());
        if std::mem::replace(&mut lock(&self.boards).entry(key.clone()).or_default().running, true) {
            return None;
        }
        let started = std::time::Instant::now();
        let r = desk::pass(self.room(), page, board, conn, now_ms(), &self.stop);
        lock(&self.boards).entry(key).or_default().ended(&r, conn.service, now_ms(), started.elapsed().as_millis() as u64);
        Some(r)
    }

    fn sent(&self, list: Vec<(String, Option<String>)>) {
        let mut all = lock(&self.errors);
        for (id, e) in list {
            match e {
                Some(e) => drop(all.insert(id, e)),
                None => drop(all.remove(&id)),
            }
        }
    }
}

#[uniffi::export]
impl LinkDesk {
    /// The notebook closed: what is being asked stops where it can.
    pub fn leave(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn home(&self) -> Result<Links> {
        let me = desk::Room::device(&self.here);
        let missing = |id: &str| self.room().secret(id).is_none();
        let errors = lock(&self.errors).clone();
        self.here.of.read(|s| {
            let name = |id: &str| s.page_meta(id).ok().flatten().filter(|p| p.trashed_at.is_none());
            Ok(Links {
                kinds: Kind::all()
                    .map(|k| LinkKind {
                        id: k.id().into(),
                        name: k.name().into(),
                        about: k.about(),
                        tasks: matches!(k, Kind::Tasks(_)),
                        user_field: k.user_field(),
                        secret_field: k.secret_field(),
                        base_field: k.base_field(),
                        must_address: k.must_address(),
                    })
                    .collect(),
                conns: conns(s)?
                    .into_iter()
                    .map(|c| LinkConn {
                        missing: missing(&c.id),
                        kind: c.service.id().into(),
                        service: c.service.name().into(),
                        base: if Some(c.base.as_str()) == c.service.home() { String::new() } else { c.base },
                        id: c.id,
                        name: c.name,
                        user: c.user,
                    })
                    .collect(),
                chans: chans(s)?
                    .into_iter()
                    .map(|c| LinkChan {
                        here: c.device == me,
                        missing: c.device == me && missing(&c.id),
                        error: errors.get(&c.id).cloned(),
                        events: Event::ALL.into_iter().map(|e| LinkEvent { id: e.id().into(), name: desk::event_text(e), on: c.events.contains(&e) }).collect(),
                        scope: match &c.page {
                            None => tr!("connect-scope-all"),
                            Some(p) => name(p).map_or_else(
                                || tr!("connect-scope-gone"),
                                |p| tr!("connect-scope-page", name = if p.title.trim().is_empty() { tr!("common-untitled") } else { p.title.trim().to_string() }),
                            ),
                        },
                        page: c.page,
                        kind: c.channel.id().into(),
                        name: c.channel.name().into(),
                        id: c.id,
                    })
                    .collect(),
            })
        })
    }

    /// Where the key of one is made. `user`: what is typed in its first field.
    pub fn key_page(&self, kind: String, user: String) -> Result<String> {
        Ok(kind_of(&kind)?.key_page(user.trim()))
    }

    /// Try a key and keep it. `again`: that of a connection or a channel there is already. Its id.
    pub fn connect(&self, kind: String, again: Option<String>, base: String, user: String, secret: String) -> Result<String> {
        let kind = kind_of(&kind)?;
        let id = again.clone().unwrap_or_else(|| folio_cloud_proto::Uuid::new_v4().to_string());
        match desk::typed(kind, id.clone(), &base, &user, &secret).map_err(|(_, e)| said(e))? {
            Typed::Tasks(conn, secret) => {
                let conn = desk::connect(self.room(), conn, secret).map_err(said)?;
                self.here.of.write(|s| set_own(s, CONN, &conn.id, Some(conn.to_json())))?;
                // The boards that waited for it.
                lock(&self.boards).clear();
            }
            Typed::Notices(channel, address) => {
                let me = desk::Room::device(&self.here);
                let all = self.here.of.read(chans)?;
                let alone = !all.iter().any(|c| c.device == me && c.id != id);
                let mut chan = all.into_iter().find(|c| c.id == id).unwrap_or_else(|| Chan::new(id.clone(), channel, me.clone()));
                chan.device = me;
                desk::connect_channel(self.room(), &chan, &address, alone).map_err(said)?;
                self.here.of.write(|s| set_own(s, CHANNEL, &chan.id, Some(chan.to_json())))?;
                lock(&self.errors).remove(&id);
            }
        }
        Ok(id)
    }

    /// Forget a connection or a channel. Its tasks stay.
    pub fn remove(&self, id: String) -> Result<()> {
        self.here.of.write(|s| {
            let field = if conns(s)?.iter().any(|c| c.id == id) { CONN } else { CHANNEL };
            set_own(s, field, &id, None)
        })?;
        let _ = self.here.secrets.delete(&desk::secret_key(&id));
        Ok(())
    }

    // -- channels

    pub fn chan_event(&self, id: String, event: String, on: bool) -> Result<()> {
        let e = Event::parse(&event).ok_or_else(Problem::again)?;
        let mut c = self.chan(&id)?;
        c.events.retain(|x| *x != e);
        if on {
            c.events.push(e);
        }
        self.here.of.write(|s| set_own(s, CHANNEL, &id, Some(c.to_json())))
    }

    /// `None`: all the notebook.
    pub fn chan_page(&self, id: String, page: Option<String>) -> Result<()> {
        let mut c = self.chan(&id)?;
        c.page = page;
        self.here.of.write(|s| set_own(s, CHANNEL, &id, Some(c.to_json())))
    }

    /// Say something in it. What it did not take, or nothing.
    pub fn chan_try(&self, id: String) -> Result<Option<String>> {
        let c = self.chan(&id)?;
        let r = desk::send(self.room(), &c, &[tr!("connect-say-test")]);
        self.sent(vec![(id, r.clone())]);
        Ok(r)
    }

    /// A copy (or the sync) failed: once a day.
    pub fn trouble(&self, copy: bool) -> Result<()> {
        let me = desk::Room::device(&self.here);
        let mine: Vec<Chan> = self.here.of.read(chans)?.into_iter().filter(|c| c.device == me && c.events.contains(&Event::Trouble)).collect();
        let key = format!("{TROUBLE}.{}", if copy { "copy" } else { "sync" });
        let today = iso(crate::calendar::today());
        if mine.is_empty() || self.here.of.read(|s| Ok(s.kv_get(&key)?.is_some_and(|b| b == today.as_bytes())))? {
            return Ok(());
        }
        self.here.of.here(|s| s.kv_set(&key, today.as_bytes()))?;
        let text = [if copy { tr!("connect-say-copy-failed") } else { tr!("connect-say-sync-failed") }];
        self.sent(mine.iter().map(|c| (c.id.clone(), desk::send(self.room(), c, &text))).collect());
        Ok(())
    }

    // -- in step

    /// The boards whose time has come (`waiting`: also those with something to send), and the channels. The pages that
    /// were written.
    pub fn look(&self, waiting: bool) -> Result<Vec<String>> {
        let me = desk::Room::device(&self.here);
        let (mine, told) = self.here.of.read(|s| Ok((conns(s)?, chans(s)?)))?;
        let told: Vec<Chan> = told.into_iter().filter(|c| c.device == me).collect();
        if !told.is_empty()
            && let Ok(_one) = self.telling.try_lock()
        {
            match desk::tell(self.room(), &told, &now()) {
                Ok(list) => self.sent(list),
                Err(e) => folio_log::warn("links: could not look at the tasks", &[("error", folio_log::err(&e))]),
            }
        }
        let found = desk::boards(self.room(), &mine, waiting)?;
        lock(&self.boards).retain(|k, st| st.running || found.iter().any(|b| (&b.page, &b.board) == (&k.0, &k.1)));
        let mut wrote = Vec::new();
        for b in found {
            let st = lock(&self.boards).get(&(b.page.clone(), b.board.clone())).cloned().unwrap_or_default();
            if self.stop.load(Ordering::Relaxed) || !st.due(now_ms(), b.waiting) {
                continue;
            }
            if let Some(Ok(d)) = self.run(&b.page, &b.board, &b.conn)
                && !d.is_empty()
            {
                wrote.push(b.page);
            }
        }
        Ok(wrote)
    }

    /// Now, asked by hand.
    pub fn sync(&self, page: String, board: String) -> Result<LinkSaid> {
        let link = self.board_of(&page, &board)?.1.ok_or_else(Problem::again)?;
        let conn = self.conn(&link.conn)?;
        let Some(r) = self.run(&page, &board, &conn) else { return Ok(LinkSaid { ok: true, text: String::new() }) };
        let bad = lock(&self.boards).get(&(page, board)).and_then(|s| s.error.clone());
        Ok(match (bad, r) {
            (Some(text), _) => LinkSaid { ok: false, text },
            (None, Ok(d)) => LinkSaid { ok: true, text: desk::said(&d) },
            (None, Err(_)) => LinkSaid { ok: false, text: tr!("connect-err-here") },
        })
    }

    /// `None`: the board is of this notebook only.
    pub fn pill(&self, page: String, board: String) -> Result<Option<LinkPill>> {
        let Some(link) = self.board_of(&page, &board)?.1 else { return Ok(None) };
        let mine = self.here.of.read(conns)?.iter().any(|c| c.id == link.conn);
        let st = lock(&self.boards).get(&(page, board)).cloned().filter(|_| mine).unwrap_or_default();
        Ok(Some(LinkPill {
            text: st.line(&link, now_ms()),
            bad: st.error.is_some(),
            running: st.running,
            mine,
            note: st.error.or_else(|| (!mine).then(|| tr!("connect-panel-not-yours"))),
        }))
    }

    // -- «Traer tareas de…»

    pub fn board(&self, page: String, board: String) -> Result<LinkBoard> {
        let (text, link) = self.board_of(&page, &board)?;
        let all = self.here.of.read(conns)?;
        Ok(LinkBoard {
            columns: kanban::parse_config(&text).columns.iter().filter(|c| !c.hidden).map(|c| LinkSpot { id: c.id.clone(), name: c.label() }).collect(),
            not_yours: link.as_ref().is_some_and(|l| !all.iter().any(|c| c.id == l.conn)),
            now: link.map(|l| LinkSetup { conn: l.conn, place: LinkSpot { id: l.place.id, name: l.place.name }, map: pairs(&l.map), pulls: l.pulls, create: l.create }),
            conns: all
                .iter()
                .map(|c| LinkPick { id: c.id.clone(), name: c.text(), service: c.service.name().into(), place_word: desk::place_word(c.service), pulls_word: desk::pulls_word(c.service) })
                .collect(),
        })
    }

    /// The projects a connection sees.
    pub fn places(&self, conn: String) -> Result<Vec<LinkSpot>> {
        let all = desk::ask(self.room(), &self.conn(&conn)?, |t| t.places()).map_err(said)?;
        Ok(all.into_iter().map(|p| LinkSpot { id: p.id, name: p.name }).collect())
    }

    /// The states of one, and the most likely for each column of the board.
    pub fn states(&self, page: String, board: String, conn: String, place: String, map: Vec<LinkPair>) -> Result<LinkStates> {
        let states = desk::ask(self.room(), &self.conn(&conn)?, |t| t.states(&place)).map_err(said)?;
        let (text, link) = self.board_of(&page, &board)?;
        let mut map = unpairs(map);
        desk::settle_map(&mut map, &kanban::parse_config(&text).columns, &states, link.is_none());
        Ok(LinkStates { states: states.iter().map(|s| LinkSpot { id: s.id.clone(), name: desk::state_text(s) }).collect(), map: pairs(&map) })
    }

    /// How many tasks linking it would bring.
    pub fn count(&self, of: LinkSetup) -> Result<u32> {
        let conn = self.conn(&of.conn)?;
        let link = desk::link(&conn, spot(of.place), unpairs(of.map), of.pulls, of.create, None);
        let place = link.place.id.clone();
        desk::ask(self.room(), &conn, |t| sync::count(t, &link, &t.states(&place)?)).map(|n| n as u32).map_err(said)
    }

    /// Link the board, or (`None`) leave its tasks here as they are.
    pub fn link(&self, page: String, board: String, to: Option<LinkSetup>) -> Result<()> {
        let old = self.board_of(&page, &board)?.1;
        let new = match to {
            Some(t) => Some(desk::link(&self.conn(&t.conn)?, spot(t.place), unpairs(t.map), t.pulls, t.create, old.as_ref())),
            None => None,
        };
        lock(&self.boards).remove(&(page.clone(), board.clone()));
        self.here.of.change(&page, None, |s| {
            anyhow::ensure!(s.may(Action::Edit), "it is only to be read");
            desk::write_link(s, &page, &board, old.as_ref(), new)
        })
    }

    /// A card changed on both sides: what it says here stays, or what it says there.
    pub fn settle(&self, page: String, board: String, card: String, here: bool) -> Result<()> {
        self.here.of.change(&page, None, |s| {
            let all = s.load_blocks(&page)?;
            let text = |id: &str| all.iter().find(|b| b.id == id).map(|b| b.text.clone()).context("it is gone");
            let (b, c) = (text(&board)?, text(&card)?);
            if let Some(new) = linked::link(&b).and_then(|l| linked::settle(&c, here, &l, &kanban::parse_config(&b).columns)) {
                s.edit_block_text(&page, &card, &c, &new)?;
            }
            Ok(())
        })
    }
}
