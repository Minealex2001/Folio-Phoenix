//! What a device does with the connections and the channels of a notebook, wherever it runs: the app on a computer
//! (`crates/app/src/links/`) and the phone (`crates/mobile/src/links.rs`). Each gives a [`Room`].
//!
//! Everything here waits on another machine or on the notebook: never in the thread that draws.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result as Res;
use folio_core::Block;
use folio_i18n::tr;
use folio_interop::kanban;
use folio_log as diag;
use folio_store::{Action, Store};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::notice::{Channel, Event, Task as Note, Watch};
use crate::sync::{self, Done, Pass};
use crate::{Error, Login, Service, State, http, linked, tracker};

/// Fields of `settings.notebook`: `link.<id>` and `chan.<id>`.
pub const CONN: &str = "link.";
pub const CHANNEL: &str = "chan.";

/// A board is looked at again after this.
pub const EVERY_MS: i64 = 3 * 60_000;
/// What was already told, in the notebook and only on this device.
const KV: &str = "local.links.told";
/// The comments of the last days already told.
const KV_SAID: &str = "local.links.said";
/// A task without a time is told from this hour of its day.
const MORNING: i64 = 9;
/// More than these of the same kind at once are one message.
const FEW: usize = 3;

type Write = Box<dyn FnOnce(&mut Store) -> Res<()> + Send>;

/// The open notebook.
pub trait Room: Send + Sync {
    /// A connection to read.
    fn read(&self) -> Res<Store>;
    /// Do this in the notebook, after what is already being written, and wait for it.
    fn write(&self, name: &'static str, f: Write) -> Result<(), String>;
    /// The key of a connection or a channel on this device.
    fn secret(&self, id: &str) -> Option<Zeroizing<String>>;
    fn keep_secret(&self, id: &str, secret: &str) -> Result<(), String>;
    fn device(&self) -> String;
    fn new_block_id(&self, page: &str) -> String;
}

/// What a key is filed under.
pub fn secret_key(id: &str) -> String {
    format!("connect/{id}")
}

/// Something that gives an answer, in the row of what is written.
pub fn job<T: Send + 'static>(room: &dyn Room, name: &'static str, f: impl FnOnce(&mut Store) -> Res<T> + Send + 'static) -> Result<T, Fail> {
    let out = Arc::new(Mutex::new(None));
    let into = out.clone();
    room.write(
        name,
        Box::new(move |s| {
            let r = f(s)?;
            *into.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            Ok(())
        }),
    )
    .map_err(Fail::Here)?;
    let r = out.lock().unwrap_or_else(|e| e.into_inner()).take();
    r.ok_or_else(|| Fail::Here("nothing came back".into()))
}

/// One of the person's connections.
#[derive(Clone, Debug, PartialEq)]
pub struct Conn {
    pub id: String,
    pub service: Service,
    /// Who the key says it is.
    pub name: String,
    pub base: String,
    pub user: String,
}

impl Conn {
    pub fn of(id: String, v: &Value) -> Option<Self> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Some(Self { id, service: Service::parse(&s("service"))?, name: s("name"), base: s("base"), user: s("user") })
    }

    pub fn to_json(&self) -> Value {
        json!({"service": self.service.id(), "name": self.name, "base": self.base, "user": self.user})
    }

    pub fn login(&self, secret: Zeroizing<String>) -> Login {
        Login { service: self.service, base: self.base.clone(), user: self.user.clone(), secret }
    }

    /// «GitHub · ana»
    pub fn text(&self) -> String {
        if self.name.is_empty() { self.service.name().to_string() } else { format!("{} · {}", self.service.name(), self.name) }
    }
}

/// One of the person's channels.
#[derive(Clone, Debug, PartialEq)]
pub struct Chan {
    pub id: String,
    pub channel: Channel,
    pub events: Vec<Event>,
    /// Only this page and those under it.
    pub page: Option<String>,
    /// The device that sends: two with the same notebook would say everything twice.
    pub device: String,
}

impl Chan {
    pub fn new(id: String, channel: Channel, device: String) -> Self {
        Self { id, channel, events: vec![Event::Due, Event::Done], page: None, device }
    }

    pub fn of(id: String, v: &Value) -> Option<Self> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
        Some(Self {
            id,
            channel: Channel::parse(&s("channel")?)?,
            events: v.get("events").and_then(Value::as_array).map(|a| a.iter().filter_map(|e| Event::parse(e.as_str()?)).collect()).unwrap_or_default(),
            page: s("page"),
            device: s("device").unwrap_or_default(),
        })
    }

    pub fn to_json(&self) -> Value {
        let events: Vec<&str> = self.events.iter().map(|e| e.id()).collect();
        json!({"channel": self.channel.id(), "events": events, "page": self.page, "device": self.device})
    }
}

// ------------------------------------------------------------------ connecting

/// What can be connected.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Tasks(Service),
    Notices(Channel),
}

impl Kind {
    pub fn all() -> impl Iterator<Item = Kind> {
        Service::ALL.into_iter().map(Kind::Tasks).chain(Channel::ALL.into_iter().map(Kind::Notices))
    }

    pub fn parse(id: &str) -> Option<Self> {
        Service::parse(id).map(Kind::Tasks).or_else(|| Channel::parse(id).map(Kind::Notices))
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Tasks(s) => s.name(),
            Kind::Notices(c) => c.name(),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Kind::Tasks(s) => s.id(),
            Kind::Notices(c) => c.id(),
        }
    }

    pub fn about(self) -> String {
        match self {
            Kind::Tasks(Service::Jira) => tr!("connect-card-jira"),
            Kind::Tasks(Service::GitHub) => tr!("connect-card-github"),
            Kind::Tasks(Service::GitLab) => tr!("connect-card-gitlab"),
            Kind::Tasks(Service::Trello) => tr!("connect-card-trello"),
            Kind::Tasks(Service::YouTrack) => tr!("connect-card-youtrack"),
            Kind::Notices(Channel::Teams) => tr!("connect-card-teams"),
            Kind::Notices(_) => tr!("connect-card-channel"),
        }
    }

    /// What its first field is called, if it has one: who asks.
    pub fn user_field(self) -> Option<String> {
        match self {
            Kind::Tasks(Service::Jira) => Some(tr!("connect-field-email")),
            Kind::Tasks(Service::Trello) => Some(tr!("connect-field-key")),
            _ => None,
        }
    }

    pub fn secret_field(self) -> String {
        if matches!(self, Kind::Notices(_)) { tr!("connect-field-webhook") } else { tr!("connect-field-token") }
    }

    /// The field of its address.
    pub fn base_field(self) -> Option<String> {
        match self {
            Kind::Tasks(Service::Jira) => Some(tr!("connect-field-address-of", example = "empresa.atlassian.net")),
            Kind::Tasks(Service::YouTrack) => Some(tr!("connect-field-address-of", example = "empresa.youtrack.cloud")),
            Kind::Tasks(s @ (Service::GitHub | Service::GitLab)) => s.home().map(|h| tr!("connect-field-address-own", home = h.trim_start_matches("https://"))),
            _ => None,
        }
    }

    /// It has no address of everybody.
    pub fn must_address(self) -> bool {
        matches!(self, Kind::Tasks(Service::Jira | Service::YouTrack))
    }

    /// Where its key is made. `user`: what was typed in the first field (Trello's key gives the token's page).
    pub fn key_page(self, user: &str) -> String {
        match self {
            Kind::Tasks(Service::Jira) => "https://id.atlassian.com/manage-profile/security/api-tokens".into(),
            Kind::Tasks(Service::GitHub) => "https://github.com/settings/personal-access-tokens/new".into(),
            Kind::Tasks(Service::GitLab) => "https://gitlab.com/-/user_settings/personal_access_tokens".into(),
            Kind::Tasks(Service::Trello) if user.len() >= 16 && user.chars().all(|c| c.is_ascii_alphanumeric()) => {
                format!("https://trello.com/1/authorize?expiration=never&scope=read,write&response_type=token&name=Folio&key={user}")
            }
            Kind::Tasks(Service::Trello) => "https://trello.com/apps/admin".into(),
            Kind::Tasks(Service::YouTrack) => "https://www.jetbrains.com/help/youtrack/server/manage-permanent-token.html".into(),
            Kind::Notices(Channel::Slack) => "https://docs.slack.dev/messaging/sending-messages-using-incoming-webhooks/".into(),
            Kind::Notices(Channel::Teams) => "https://learn.microsoft.com/microsoftteams/platform/webhooks-and-connectors/how-to/add-incoming-webhook".into(),
            Kind::Notices(Channel::Discord) => "https://support.discord.com/hc/articles/228383668".into(),
        }
    }
}

/// Which field is wrong.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    Base,
    User,
    Secret,
}

/// What was typed, before anything is asked: a connection without its name, or a channel's address.
#[derive(Clone, Debug)]
pub enum Typed {
    Tasks(Conn, Zeroizing<String>),
    Notices(Channel, Zeroizing<String>),
}

/// `id`: the one there is already, or a new one.
pub fn typed(kind: Kind, id: String, base: &str, user: &str, secret: &str) -> Result<Typed, (Field, String)> {
    let (base, user, secret) = (base.trim(), user.trim(), Zeroizing::new(secret.trim().to_string()));
    // (a Jira of one's own has no email: only its token)
    if secret.is_empty() {
        return Err((Field::Secret, tr!("connect-field-missing")));
    }
    if kind == Kind::Tasks(Service::Trello) && user.is_empty() {
        return Err((Field::User, tr!("connect-field-missing")));
    }
    match kind {
        Kind::Tasks(service) => {
            let base = if base.is_empty() { service.home().map(str::to_string).ok_or(Error::Address) } else { http::base(base) };
            let base = base.map_err(|e| (Field::Base, e.message()))?;
            Ok(Typed::Tasks(Conn { id, service, name: String::new(), base, user: user.into() }, secret))
        }
        Kind::Notices(channel) => {
            let a = channel.address(&secret).map_err(|e| (Field::Secret, e.message()))?;
            Ok(Typed::Notices(channel, Zeroizing::new(a)))
        }
    }
}

/// Try the key of a connection and keep it. The connection comes back with its name, to be kept.
pub fn connect(room: &dyn Room, mut conn: Conn, secret: Zeroizing<String>) -> Result<Conn, String> {
    conn.name = tracker::of(&conn.login(secret.clone())).who().map_err(|e| {
        diag::warn("links: could not connect", &[("service", diag::Value::Word(conn.service.id())), ("error", diag::err(&e))]);
        e.message()
    })?;
    room.keep_secret(&conn.id, &secret)?;
    Ok(conn)
}

/// Say hello in a channel and keep its address. `alone`: it is the only one this device tells, so what happened until
/// now is not news.
pub fn connect_channel(room: &dyn Room, chan: &Chan, address: &str, alone: bool) -> Result<(), String> {
    // The first message is the proof, and says to the channel what is going to come.
    chan.channel.send(address, &tr!("connect-say-hello"), None).map_err(|e| {
        diag::warn("links: could not connect the channel", &[("channel", diag::Value::Word(chan.channel.id())), ("error", diag::err(&e))]);
        e.message()
    })?;
    room.keep_secret(&chan.id, address)?;
    if alone {
        let _ = room.write(
            "links: told",
            Box::new(|s| {
                s.kv_delete(KV)?;
                s.kv_delete(KV_SAID)?;
                Ok(())
            }),
        );
    }
    Ok(())
}

/// Ask a service something with a connection.
pub fn ask<T>(room: &dyn Room, conn: &Conn, f: impl FnOnce(&dyn tracker::Tracker) -> crate::Result<T>) -> Result<T, String> {
    let secret = room.secret(&conn.id).ok_or_else(|| tr!("connect-no-key", name = conn.service.name()))?;
    f(&*tracker::of(&conn.login(secret))).map_err(|e| {
        diag::warn("links: question not answered", &[("service", diag::Value::Word(conn.service.id())), ("error", diag::err(&e))]);
        e.message()
    })
}

// ------------------------------------------------------------------ boards

pub enum Fail {
    /// The key is not on this device.
    NoKey,
    Service(Error),
    Here(String),
}

impl From<Error> for Fail {
    fn from(e: Error) -> Self {
        Fail::Service(e)
    }
}

/// A linked board of the notebook whose connection is one of these. The last: it has something to send.
pub struct Board {
    pub page: String,
    pub board: String,
    pub conn: Conn,
    pub waiting: bool,
}

/// `waiting`: look also at whether each one has something to send.
pub fn boards(room: &dyn Room, mine: &[Conn], waiting: bool) -> Res<Vec<Board>> {
    let s = room.read()?;
    if mine.is_empty() || !s.may(Action::Edit) {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for (page, board, text) in s.linked_boards()? {
        let Some(link) = linked::link(&text) else { continue };
        let Some(conn) = mine.iter().find(|c| c.id == link.conn).cloned() else { continue };
        let now = waiting && sync::waiting(&s.load_blocks(&page)?, &link, &kanban::parse_config(&text).columns);
        out.push(Board { page, board, conn, waiting: now });
    }
    Ok(out)
}

/// One pass over one board: read, ask, send, and write what came.
pub fn pass(room: &dyn Room, page: &str, board: &str, conn: &Conn, now: i64, stop: &AtomicBool) -> Result<Done, Fail> {
    let login = conn.login(room.secret(&conn.id).ok_or(Fail::NoKey)?);
    let tracker = tracker::of(&login);
    let p = page.to_string();
    let blocks = job(room, "links: read", move |s| s.load_blocks(&p))?;
    let done = Pass {
        blocks: &blocks,
        board,
        tracker: &*tracker,
        me: &room.device(),
        now,
        new_id: &|| room.new_block_id(page),
        stop: &|| stop.load(Ordering::Relaxed),
    }
    .run()?;
    if done.is_empty() || stop.load(Ordering::Relaxed) {
        return Ok(done);
    }
    let (p, b) = (page.to_string(), board.to_string());
    let (edits, adds, drops) = (done.edits.clone(), done.adds.clone(), done.drops.clone());
    job(room, "links: write", move |s| {
        for (id, base, text) in &edits {
            s.edit_block_text(&p, id, base, text)?;
        }
        // After the last task, or after the board.
        let now = s.load_blocks(&p)?;
        let at = now.iter().rposition(|x| x.kind == "task" && x.depth == 0).or_else(|| now.iter().position(|x| x.id == b));
        let mut prev = at.map(|i| now[i + 1..].iter().take_while(|x| x.depth > now[i].depth).last().unwrap_or(&now[i]).id.clone());
        for a in &adds {
            s.insert_block(&p, prev.as_deref(), None, a)?;
            prev = Some(a.id.clone());
        }
        for id in &drops {
            s.delete_block(&p, id)?;
        }
        Ok(())
    })?;
    Ok(done)
}

/// How a board is, for its pill.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub running: bool,
    /// When it last went well.
    pub at: Option<i64>,
    pub error: Option<String>,
    /// Not before then.
    pub next: i64,
}

impl Status {
    /// Its time has come. A busy service is left alone, whatever was changed here.
    pub fn due(&self, now: i64, waiting: bool) -> bool {
        !self.running && (now >= self.next || waiting && self.error.is_none())
    }

    /// A pass ended; what went wrong, if something did, is in `error`.
    pub fn ended(&mut self, r: &Result<Done, Fail>, service: Service, now: i64, took_ms: u64) {
        self.running = false;
        let word = ("service", diag::Value::Word(service.id()));
        let problem = match r {
            Ok(d) => {
                diag::info(
                    "links: board synced",
                    &[word.clone(), ("came", d.came.into()), ("changed", d.changed.into()), ("sent", d.sent.into()), ("clashes", d.clashes.into()), ("not_sent", d.failed.is_some().into()), ("ms", took_ms.into())],
                );
                self.at = Some(now);
                self.next = now + if d.again { 5_000 } else { EVERY_MS };
                d.failed.as_ref().map(|e| (e.message(), e.to_string()))
            }
            Err(f) => {
                let (wait, message, why) = match f {
                    Fail::NoKey => (EVERY_MS * 10, tr!("connect-no-key", name = service.name()), "no key here".to_string()),
                    Fail::Service(Error::Busy(s)) => ((*s as i64 * 1000).max(EVERY_MS), Error::Busy(*s).message(), "rate limited".into()),
                    Fail::Service(e) => (if *e == Error::Key { EVERY_MS * 10 } else { EVERY_MS }, e.message(), e.to_string()),
                    Fail::Here(e) => (EVERY_MS, tr!("connect-err-here"), e.clone()),
                };
                self.next = now + wait;
                Some((message, why))
            }
        };
        if let Some((_, why)) = &problem {
            diag::warn("links: sync problem", &[word, ("error", diag::text(why)), ("ms", took_ms.into())]);
        }
        self.error = problem.map(|p| p.0);
    }

    /// «Folio/app · hace 3 min».
    pub fn line(&self, link: &linked::Link, now: i64) -> String {
        let place = if link.place.name.is_empty() { link.service.name() } else { &link.place.name };
        match self.at {
            _ if self.error.is_some() => format!("{place} · {}", tr!("connect-pill-bad")),
            Some(at) => format!("{place} · {}", ago(now - at)),
            None => place.to_string(),
        }
    }
}

/// How a pass asked by hand went, in words.
pub fn said(d: &Done) -> String {
    tr!("connect-synced", came = d.came, changed = d.changed + d.sent)
}

fn ago(ms: i64) -> String {
    match ms.max(0) / 60_000 {
        0 => tr!("connect-ago-now"),
        m @ 1..60 => tr!("connect-ago-min", n = m),
        m => tr!("connect-ago-hours", n = m / 60),
    }
}

/// «Etiqueta «doing»» for a label, or the state's own name.
pub fn state_text(s: &State) -> String {
    if s.id.starts_with("label:") { tr!("connect-state-label", name = s.name.as_str()) } else { s.name.clone() }
}

/// What a service calls where its tasks are.
pub fn place_word(s: Service) -> String {
    match s {
        Service::GitHub => tr!("connect-panel-repo"),
        Service::Trello => tr!("connect-panel-board"),
        _ => tr!("connect-panel-project"),
    }
}

/// What the switch of pull requests says, where there are.
pub fn pulls_word(s: Service) -> Option<String> {
    match s {
        Service::GitHub => Some(tr!("connect-panel-pulls")),
        Service::GitLab => Some(tr!("connect-panel-merges")),
        _ => None,
    }
}

/// What the state of each column is, once the states of a place are known: what it had and still exists stays; for a
/// board that is linked now, the rest is the most likely.
pub fn settle_map(map: &mut Vec<(String, String)>, columns: &[kanban::Column], states: &[State], new: bool) {
    map.retain(|(_, x)| states.iter().any(|s| s.id == *x));
    if new {
        for g in linked::guess(columns, states) {
            if !map.iter().any(|(c, _)| *c == g.0) {
                map.push(g);
            }
        }
    }
}

/// The link of a board, keeping of the old one what is still of the same place.
pub fn link(conn: &Conn, place: crate::Place, map: Vec<(String, String)>, pulls: bool, create: bool, old: Option<&linked::Link>) -> linked::Link {
    let same = old.filter(|o| o.conn == conn.id && o.place.id == place.id);
    linked::Link {
        conn: conn.id.clone(),
        service: conn.service,
        // Pull requests are wanted now: those that are open already have to come too.
        since: same.filter(|o| o.pulls || !pulls).and_then(|o| o.since),
        apart: same.map(|o| o.apart.clone()).unwrap_or_default(),
        place,
        pulls,
        create,
        map,
    }
}

/// Write the link in the board, or (`None`) take it away and forget the service in every card.
pub fn write_link(s: &mut Store, page: &str, board: &str, old: Option<&linked::Link>, link: Option<linked::Link>) -> Res<()> {
    let mut blocks = s.load_blocks(page)?;
    // Another place, or none: the cards of the old one stay, as tasks of this page only.
    let gone = old.filter(|o| link.as_ref().is_none_or(|l| l.conn != o.conn || l.place.id != o.place.id));
    for (id, base, text) in gone.map(|o| sync::forget(&blocks, o)).unwrap_or_default() {
        s.edit_block_text(page, &id, &base, &text)?;
        if let Some(b) = blocks.iter_mut().find(|b| b.id == id) {
            b.text = text;
        }
    }
    let Some(b) = blocks.iter().find(|b: &&Block| b.id == board) else { anyhow::bail!("the board is gone") };
    let base = b.text.clone();
    let link = link.map(|mut l| {
        if l.create && (gone.is_some() || old.is_none_or(|o| !o.create)) {
            sync::set_apart(&mut l, &blocks);
        }
        l
    });
    if let Some(text) = linked::with_link(&base, link.as_ref()).filter(|t| *t != base) {
        s.edit_block_text(page, board, &base, &text)?;
    }
    Ok(())
}

/// Both sides of a card in conflict: what it says here and what it says there.
pub fn clash_text(card: &kanban::Card, clash: &linked::Clash, columns: &[kanban::Column]) -> (String, String) {
    let d = &card.data;
    let none = || tr!("common-none");
    let prio = |p: Option<folio_store::TaskPriority>| p.map(kanban::priority_key).and_then(|k| folio_interop::task_block::PRIORITY_CHOICES.iter().find(|(x, _)| *x == k)).map_or_else(none, |(_, l)| folio_i18n::tr_static(l).to_string());
    let mut two = Vec::new();
    if let Some(x) = &clash.title {
        two.push((d.title.clone(), x.clone()));
    }
    if let Some((_, name)) = &clash.state {
        two.push((columns.get(kanban::column_of(card, columns)).map(|c| c.label()).unwrap_or_default(), name.clone()));
    }
    if let Some(p) = clash.priority {
        two.push((prio(d.priority), prio(p)));
    }
    if let Some(x) = &clash.due {
        two.push((d.due_date().unwrap_or_else(none), x.clone().unwrap_or_else(none)));
    }
    if clash.body.is_some() {
        two.push((tr!("connect-clash-text"), tr!("connect-clash-other-text")));
    }
    let (here, there): (Vec<String>, Vec<String>) = two.into_iter().unzip();
    (here.join(" · "), there.join(" · "))
}

// ------------------------------------------------------------------ channels

/// Now, where the person is.
pub struct Now {
    pub ms: i64,
    /// `YYYY-MM-DD`.
    pub today: String,
    /// Minutes since midnight.
    pub minute: i64,
}

/// What to say of `list`, tasks of one kind.
fn lines(event: Event, list: &[(&str, &str)]) -> Vec<String> {
    let one = |title: &str, page: &str| match event {
        Event::Due => tr!("connect-say-due", title = title, page = page),
        Event::New => tr!("connect-say-new", title = title, page = page),
        _ => tr!("connect-say-done", title = title, page = page),
    };
    if list.len() <= FEW {
        return list.iter().map(|(t, p)| one(t, p)).collect();
    }
    vec![match event {
        Event::Due => tr!("connect-say-due-many", n = list.len()),
        Event::New => tr!("connect-say-new-many", n = list.len()),
        _ => tr!("connect-say-done-many", n = list.len()),
    }]
}

/// Look at the tasks and say what happened in `chans`, those of this device. Each channel that was told, and what it
/// did not take.
pub fn tell(room: &dyn Room, chans: &[Chan], now: &Now) -> Res<Vec<(String, Option<String>)>> {
    let s = room.read()?;
    let today = now.today.as_str();
    let rows = s.tasks(folio_store::TaskFilter::All, today, None)?;
    let tasks: Vec<Note> = rows
        .iter()
        .map(|t| {
            let time = t.raw.as_deref().and_then(folio_interop::task_block::parse).and_then(|d| d.due_time().map(str::to_string));
            let at = time.and_then(|x| Some(x.get(..2)?.parse::<i64>().ok()? * 60 + x.get(3..5)?.parse::<i64>().ok()?)).unwrap_or(MORNING * 60);
            let late = t.due.as_deref().and_then(|d| d.get(..10)).is_some_and(|d| d < today || d == today && now.minute >= at);
            Note { id: t.block_id.clone(), page: t.page_id.clone(), title: t.text.clone(), done: t.done, late }
        })
        .collect();
    let kept = s.kv_get(KV)?.and_then(|b| String::from_utf8(b).ok());
    let mut watch = kept.as_deref().and_then(Watch::read).unwrap_or_default();
    let before = watch.clone();
    let happened = watch.look(&tasks, kept.is_none());
    let mut out = Vec::new();
    // Kept before anything is sent: told once at most, whatever happens meanwhile.
    if kept.is_none() || watch != before {
        let text = watch.write();
        job(room, "links: told", move |s| s.kv_set(KV, text.as_bytes())).map_err(|_| anyhow::anyhow!("not kept"))?;
    }
    let comments = new_comments(room, &s, now.ms)?;
    if happened.is_empty() && comments.is_empty() {
        return Ok(out);
    }
    for c in chans {
        let under = c.page.as_deref().map(|p| s.quill_live_subtree(p)).transpose()?;
        let mut say = Vec::new();
        for e in [Event::Due, Event::New, Event::Done] {
            let list: Vec<(&str, &str)> = happened
                .iter()
                .filter(|(x, n)| *x == e && c.events.contains(x) && under.as_ref().is_none_or(|u| u.contains(&tasks[*n].page)))
                .map(|(_, n)| (tasks[*n].title.trim(), rows[*n].page_title.trim()))
                .collect();
            if !list.is_empty() {
                say.extend(lines(e, &list));
            }
        }
        if c.events.contains(&Event::Comment) {
            let mut pages: Vec<(&str, usize)> = Vec::new();
            for (_, _, title) in comments.iter().filter(|(_, p, _)| under.as_ref().is_none_or(|u| u.contains(p))) {
                match pages.iter_mut().find(|(t, _)| *t == title.trim()) {
                    Some((_, n)) => *n += 1,
                    None => pages.push((title.trim(), 1)),
                }
            }
            say.extend(pages.into_iter().map(|(page, n)| tr!("connect-say-comment", n = n, page = page)));
        }
        if !say.is_empty() {
            out.push((c.id.clone(), send(room, c, &say)));
        }
    }
    Ok(out)
}

/// What was said in the pages and not told yet. Some of it comes late, from a device that was not connected: it is known
/// by what it is, not by when it was.
fn new_comments(room: &dyn Room, s: &Store, now: i64) -> Res<Vec<(String, String, String)>> {
    const DAYS: i64 = 3 * 24 * 3_600_000;
    let recent = s.talk_comments_since(now - DAYS)?;
    let kept: Option<Vec<String>> = s.kv_get(KV_SAID)?.and_then(|b| serde_json::from_slice(&b).ok());
    let ids: Vec<String> = recent.iter().map(|r| r.0.clone()).collect();
    if kept.as_ref() != Some(&ids) {
        let text = serde_json::to_vec(&ids)?;
        job(room, "links: told", move |s| s.kv_set(KV_SAID, &text)).map_err(|_| anyhow::anyhow!("not kept"))?;
    }
    let Some(kept) = kept else { return Ok(Vec::new()) };
    Ok(recent.into_iter().filter(|r| !kept.contains(&r.0)).collect())
}

/// Send some lines; why not, when it could not.
pub fn send(room: &dyn Room, c: &Chan, say: &[String]) -> Option<String> {
    let Some(address) = room.secret(&c.id) else { return Some(tr!("connect-no-key", name = c.channel.name())) };
    let r = c.channel.send(&address, &say.join("\n"), None);
    let r = match r {
        Err(Error::Busy(s)) if s <= 30 => {
            std::thread::sleep(Duration::from_secs(s.max(1)));
            c.channel.send(&address, &say.join("\n"), None)
        }
        r => r,
    };
    diag::info("links: notice", &[("channel", diag::Value::Word(c.channel.id())), ("lines", say.len().into()), ("sent", r.is_ok().into())]);
    r.err().map(|e| {
        diag::warn("links: notice not taken", &[("channel", diag::Value::Word(c.channel.id())), ("error", diag::err(&e))]);
        e.message()
    })
}

/// «Una tarea vence».
pub fn event_text(e: Event) -> String {
    match e {
        Event::Due => tr!("connect-event-due"),
        Event::New => tr!("connect-event-new"),
        Event::Done => tr!("connect-event-done"),
        Event::Comment => tr!("connect-event-comment"),
        Event::Trouble => tr!("connect-event-trouble"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_at_once_are_one_message() {
        assert_eq!(lines(Event::New, &[("a", "p"), ("b", "p")]).len(), 2);
        assert_eq!(lines(Event::Done, &[("a", "p"); 9]).len(), 1);
    }

    #[test]
    fn a_channel_is_kept_whole() {
        let c = Chan { id: "x".into(), channel: Channel::Teams, events: vec![Event::Due, Event::Trouble], page: Some("p".into()), device: "d".into() };
        assert_eq!(Chan::of("x".into(), &c.to_json()), Some(c));
        let v = json!({"channel": "teams", "events": ["due", "other"], "page": "", "device": "d"});
        let c = Chan::of("x".into(), &v).unwrap();
        assert!(c.events == [Event::Due] && c.page.is_none());
        assert_eq!(Chan::of("x".into(), &json!({"channel": "irc"})), None);
    }

    #[test]
    fn what_is_typed_is_looked_at_before_asking() {
        let bad = |k: &str, base: &str, user: &str, secret: &str| typed(Kind::parse(k).unwrap(), "x".into(), base, user, secret).err().map(|e| e.0);
        assert_eq!(bad("github", "", "", " "), Some(Field::Secret));
        assert_eq!(bad("trello", "", "", "t"), Some(Field::User));
        assert_eq!(bad("jira", "", "", "t"), Some(Field::Base));
        assert_eq!(bad("slack", "", "", "https://example.com"), Some(Field::Secret));
        assert!(matches!(typed(Kind::Tasks(Service::GitHub), "x".into(), "", "", " t "), Ok(Typed::Tasks(c, s)) if c.base == Service::GitHub.home().unwrap() && *s == "t"));
    }

    #[test]
    fn a_busy_service_is_left_alone() {
        let mut st = Status::default();
        st.ended(&Err(Fail::Service(Error::Busy(3600))), Service::Jira, 1000, 1);
        assert!(!st.due(1000 + EVERY_MS, true) && st.due(1000 + 3_600_000, false) && st.error.is_some());
        st.ended(&Ok(Done::default()), Service::Jira, 1000, 1);
        assert!(st.due(2000, true) && !st.due(2000, false) && st.error.is_none());
    }
}
