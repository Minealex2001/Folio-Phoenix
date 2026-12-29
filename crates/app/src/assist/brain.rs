//! What the assistant understands and what it does next, with no window, no notebook and no system: it says what has to
//! be done ([`Do`]) and is told what came of it. The rules live here: who is written to and by what is asked once,
//! nothing is sent, switched off or written down without a yes, and what needs the notebook waits for it.
//!
//! The same behaviour as the phone's (`android/…/Assistant.kt`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use folio_hands::Program;
use folio_i18n::tr;
use folio_quill::orders::{Order, PowerAct, Reply, orders, reply};
use folio_quill::reach::{self, Reach, Via};
use folio_quill::tools::Rule;
use folio_store::dateparse::fold;
use folio_ui::IconName;
use folio_ui::mascot::rig::Prop;

/// By what a message goes from a computer. There is no SMS here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    WhatsApp,
    Telegram,
    Mail,
    Copy,
}

impl By {
    pub const ALL: [By; 4] = [By::WhatsApp, By::Telegram, By::Mail, By::Copy];

    pub fn id(self) -> &'static str {
        match self {
            By::WhatsApp => "whatsapp",
            By::Telegram => "telegram",
            By::Mail => "mail",
            By::Copy => "copy",
        }
    }

    pub fn from_id(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.id() == s)
    }

    pub fn name(self) -> String {
        match self {
            By::WhatsApp => tr!("assist-via-whatsapp"),
            By::Telegram => tr!("assist-via-telegram"),
            By::Mail => tr!("assist-pc-mail"),
            By::Copy => tr!("assist-pc-copy"),
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            By::WhatsApp => IconName::MessageSquare,
            By::Telegram => IconName::Send,
            By::Mail => IconName::Mail,
            By::Copy => IconName::Copy,
        }
    }

    /// Whether it asks for a number.
    fn numbered(self) -> bool {
        matches!(self, By::WhatsApp | By::Telegram)
    }

    fn of(v: Via) -> Option<Self> {
        match v {
            Via::WhatsApp => Some(By::WhatsApp),
            Via::Telegram => Some(By::Telegram),
            Via::Sms | Via::Share => None,
        }
    }

    fn via(self) -> Via {
        match self {
            By::WhatsApp => Via::WhatsApp,
            By::Telegram => Via::Telegram,
            By::Mail | By::Copy => Via::Share,
        }
    }
}

/// Something that leaves this window.
#[derive(Clone, Debug, PartialEq)]
pub enum Hand {
    Program(Program),
    /// An address: a web, or what another application opens (`tg:`, `mailto:`…).
    Url(String),
    /// Looked for in the browser, with the person's own search engine.
    Web(String),
    File(PathBuf),
    /// The folder of a file.
    Folder(PathBuf),
    /// `notebook`: when it is not the open one.
    Page { id: String, notebook: Option<String> },
    Folio,
    /// Who answers is chosen in Folio.
    Choose,
    Permissions,
    /// This answer, in the big window.
    Talk,
    Copy(String),
    Power(PowerAct),
}

/// What a button or a row does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Rest,
    /// The same as saying yes, or no.
    Yes,
    By(By),
    /// Yes, and it is not asked again.
    Always,
    Never,
    NoNumber,
    /// That is not the number.
    Number,
    Out(Hand),
    /// To Quill's memory of what was done: the change, undone.
    Undo(i64),
    StopTimer(u64),
    Unmute,
    /// The transcription model, brought here.
    Download,
    /// Send the message that is seen.
    Send,
    Change,
    /// The answer that is seen, made a page or a task.
    Keep { task: bool },
    /// The notebooks that did not let their words go to who answers do now, and it is asked again.
    AllowFar,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub icon: IconName,
    pub title: String,
    pub sub: Option<String>,
    pub prop: Option<Prop>,
    /// The button beside it.
    pub undo: Option<(String, Act)>,
    /// It goes down to this moment (Unix ms): a timer.
    pub until: Option<i64>,
}

impl Done {
    pub fn new(icon: IconName, title: impl Into<String>, prop: impl Into<Option<Prop>>) -> Self {
        Self { icon, title: title.into(), sub: None, prop: prop.into(), undo: None, until: None }
    }

    pub fn sub(mut self, s: impl Into<String>) -> Self {
        self.sub = Some(s.into()).filter(|s| !s.is_empty());
        self
    }

    pub fn undo(mut self, name: String, act: Act) -> Self {
        self.undo = Some((name, act));
        self
    }

    fn say(&self) -> String {
        [Some(self.title.as_str()), self.sub.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(". ")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub icon: IconName,
    pub title: String,
    pub sub: Option<String>,
    pub act: Act,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Deed {
    pub name: String,
    pub act: Act,
    pub main: bool,
}

fn deed(name: String, act: Act, main: bool) -> Deed {
    Deed { name, act, main }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asks {
    pub says: Option<String>,
    pub item: Option<Done>,
    pub ways: Vec<Way>,
    pub deeds: Vec<Deed>,
    pub hint: Option<String>,
    pub prop: Option<Prop>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Letter {
    pub who: String,
    pub number: Option<String>,
    pub by: By,
    pub text: String,
    /// It has just been chosen by what: it says that it will be remembered.
    pub fresh: bool,
}

/// What is on screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Seen {
    #[default]
    Idle,
    Listening,
    Typing,
    Thinking,
    /// Quill's, in the hub.
    Answer,
    Done(Done),
    Several(Vec<Done>),
    Asks(Asks),
    Draft { it: Letter, again: bool },
    /// What was found: pages and files.
    Found(Vec<Way>),
    Failed { why: String, ways: Vec<Way>, deed: Option<Deed> },
}

impl Seen {
    /// Whether it grows over the bar.
    pub fn tall(&self) -> bool {
        match self {
            Seen::Several(_) | Seen::Asks(_) | Seen::Draft { .. } | Seen::Found(_) | Seen::Answer => true,
            Seen::Failed { ways, deed, .. } => !ways.is_empty() || deed.is_some(),
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    Task,
    Event,
}

/// What has to be done outside. What takes its time tells the brain when it is over.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// Aloud, if it is to be; `listens`: then it waits for an answer, if this is spoken.
    Say { text: Option<String>, listens: bool },
    Chime(folio_hands::Chime),
    /// [`Brain::next`], after this long.
    Next(u64),
    /// All of them at once, answered with [`Brain::quick`].
    Quick(Vec<Order>),
    /// Answered with [`Brain::opened`].
    Open(String),
    Listen(String),
    /// What would be written, answered with [`Brain::note`]; written with [`Do::Write`].
    Look(Note, String),
    Write,
    Rule(Note, Rule),
    /// Pages and files, answered with [`Brain::found`].
    Find { what: String, said: String },
    Copied(String),
    Ask(String),
    Reach(Reach),
    /// Of this computer only: mail or the clipboard, for somebody whose way says nothing here.
    Here(String, By),
    /// Leave: once it has been seen what goes, or now.
    Part(Hand),
    Out(Hand),
    /// Anything a button does and is not of the brain.
    Act(Act),
    /// Begin to listen, or to write with this in the bar.
    Hear,
    Type(String),
    /// Close the answer's card: yes, or only this no.
    Card(bool),
    /// It was said to him: nothing more is asked before a question goes.
    Sure,
    /// It was not: he goes, and what was heard with him.
    Close,
}

/// What it has to know before it is told something.
#[derive(Clone, Debug, Default)]
pub struct Known {
    pub reach: Vec<Reach>,
    /// By [`reach::key`].
    pub here: BTreeMap<String, By>,
    /// «Sí» sends; if not, only the button does.
    pub by_saying: bool,
    /// The notebook is open.
    pub notebook: bool,
    /// The prefix of the country, to write a number whole.
    pub prefix: Option<&'static str>,
    /// «Oye Quill» opened it and nobody has said yet that it was meant: who would get what was heard. Nothing goes before a yes.
    pub confirm: Option<String>,
    /// The same, for what would be looked for in the browser: its search engine.
    pub engine: Option<String>,
}

/// What takes the next words before they are a new order.
#[derive(Clone, Debug, Default, PartialEq)]
enum Waits {
    #[default]
    No,
    By { who: String, number: Option<String>, text: String },
    Number { who: String, by: By, text: String },
    Text { who: String, number: Option<String>, by: By, fresh: bool },
    Draft { it: Letter, changing: bool },
    Power(PowerAct),
    Note(Note),
    HowLong,
    Rows,
    /// A card of Quill: `yes`, whether a word is enough.
    Card { yes: bool, no: bool },
    /// Whether what was heard goes to somebody else's computer.
    Go(Box<Do>),
}

#[derive(Debug, Default)]
pub struct Brain {
    pub seen: Seen,
    /// What stays over the bar while the next thing is said or written.
    pub kept: Option<Seen>,
    /// What was asked.
    pub words: String,
    /// It was asked aloud: it is answered aloud.
    pub spoke: bool,
    pub known: Known,
    waits: Waits,
    /// What is left of an order of several.
    rest: Vec<Order>,
    /// What has to be done now, in this order: whoever calls takes it.
    pub out: Vec<Do>,
}

/// What is only of a phone, said so.
fn not_here() -> Seen {
    fail(tr!("assist-pc-not-here"))
}

fn fail(why: String) -> Seen {
    Seen::Failed { why, ways: Vec::new(), deed: None }
}

fn capital(s: &str) -> String {
    let s = s.trim();
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// The number as the whole world writes it, without its `+`. `None`: it cannot be known.
pub fn whole(said: &str, prefix: Option<&str>) -> Option<String> {
    let d: String = said.chars().filter(char::is_ascii_digit).collect();
    let t = said.trim();
    let n = if t.starts_with('+') {
        d
    } else if let Some(rest) = d.strip_prefix("00") {
        rest.to_string()
    } else {
        format!("{}{}", prefix?, d.strip_prefix('0').filter(|_| prefix != Some("39")).unwrap_or(&d))
    };
    (8..=15).contains(&n.len()).then_some(n)
}

pub(super) fn enc(s: &str) -> String {
    s.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { out.push(b as char) } else { out.push_str(&format!("%{b:02X}")) }
        out
    })
}

/// The message written in the other application: the person sends it there.
/// https://faq.whatsapp.com/5913398998672934 and https://core.telegram.org/api/links
pub fn link(l: &Letter) -> Hand {
    let (n, t) = (l.number.as_deref().map(|n| n.trim_start_matches('+')), enc(&l.text));
    match (l.by, n) {
        (By::WhatsApp, n) => Hand::Url(format!("https://wa.me/{}?text={t}", n.unwrap_or(""))),
        (By::Telegram, Some(n)) => Hand::Url(format!("tg://resolve?phone={n}&text={t}")),
        (By::Telegram, None) => Hand::Url(format!("tg://msg?text={t}")),
        (By::Mail, _) => Hand::Url(format!("mailto:?body={t}")),
        (By::Copy, _) => Hand::Copy(l.text.clone()),
    }
}

/// «Busca el presupuesto de la cocina»: what is looked for in the notebook and among the files. Only of what `orders`
/// did not know, and only a proposal: if nothing has that name it is a question.
pub fn looked_for(said: &str) -> Option<String> {
    const VERBS: &[&str] = &[
        "busca", "buscame", "encuentra", "encuentrame", "donde esta", "donde estan", "donde tengo", "find", "find me", "look for", "where is", "where are", "cerca", "cerca'm", "troba", "on es", "bilatu", "non dago", "procura", "atopa",
        "onde esta", "cade", "encontre", "ache",
    ];
    const SKIP: &[&str] = &["el", "la", "los", "las", "un", "una", "mi", "mis", "the", "my", "a", "o", "os", "as", "els", "les", "meu", "minha", "nire"];
    const KINDS: &[&str] = &["archivo", "fichero", "documento", "pagina", "nota", "file", "document", "page", "note", "fitxer", "arquivo", "fitxategia", "orria"];
    let s = said.trim().trim_matches(['?', '¿', '.', '!', '¡']).trim();
    let words: Vec<&str> = s.split_whitespace().collect();
    let plain: Vec<String> = words.iter().map(|w| fold(w)).collect();
    let verb = VERBS.iter().map(|v| v.split(' ').collect::<Vec<_>>()).filter(|v| plain.len() > v.len() && plain.iter().zip(v).all(|(a, b)| a == b)).map(|v| v.len()).max()?;
    let mut i = verb;
    while i + 1 < words.len() && SKIP.contains(&plain[i].as_str()) {
        i += 1;
    }
    if i + 1 < words.len() && KINDS.contains(&plain[i].as_str()) {
        i += 1;
        while i + 1 < words.len() && (SKIP.contains(&plain[i].as_str()) || matches!(plain[i].as_str(), "de" | "del" | "of" | "do" | "da")) {
            i += 1;
        }
    }
    (words.len() - i <= 8).then(|| words[i..].join(" "))
}

impl Brain {
    fn show(&mut self, s: Seen, say: Option<String>, listens: bool, waits: Waits) {
        let over = match s {
            _ if self.rest.is_empty() => None,
            Seen::Done(_) => Some(1500),
            Seen::Failed { .. } => Some(1800),
            _ => None,
        };
        match s {
            Seen::Done(_) | Seen::Several(_) => self.out.push(Do::Chime(folio_hands::Chime::Done)),
            Seen::Failed { .. } => self.out.push(Do::Chime(folio_hands::Chime::Fail)),
            _ => {}
        }
        self.seen = s;
        self.kept = None;
        self.waits = waits;
        self.out.push(Do::Say { text: say, listens });
        if let Some(ms) = over {
            self.out.push(Do::Next(ms));
        }
    }

    fn shown(&mut self, s: Seen) {
        self.show(s, None, false, Waits::No);
    }

    /// Something was asked, or answered.
    pub fn hear(&mut self, text: &str, spoken: bool) {
        let t = text.trim();
        if t.is_empty() {
            return;
        }
        self.spoke = spoken;
        let before = std::mem::replace(&mut self.words, t.to_string());
        let card = matches!(self.waits, Waits::Card { .. } | Waits::Go(_));
        if self.answered(t) {
            if card {
                if self.kept == Some(Seen::Answer) {
                    self.quiet();
                }
                // (the question that is being answered stays over its answer)
                self.words = before;
            }
            return;
        }
        self.waits = Waits::No;
        self.kept = None;
        self.rest.clear();
        self.seen = Seen::Thinking;
        self.go(orders(t));
    }

    fn go(&mut self, all: Vec<Order>) {
        let quick = |o: &Order| matches!(o, Order::Silent { .. } | Order::Volume { .. } | Order::Media { .. } | Order::Alarm { .. }) || matches!(o, Order::Timer { seconds } if *seconds > 0);
        let (now, mut slow): (Vec<_>, Vec<_>) = all.into_iter().partition(quick);
        // What leaves the window goes last: it is the end of it.
        slow.sort_by_key(|o| matches!(o, Order::Open { .. } | Order::Go { .. } | Order::Listen { .. } | Order::Web { .. } | Order::Write { .. } | Order::Power { .. }));
        self.rest = slow;
        if now.is_empty() { self.next() } else { self.out.push(Do::Quick(now)) }
    }

    /// What was done at once.
    pub fn quick(&mut self, all: Vec<Result<Done, String>>) {
        let done: Vec<Done> = all.iter().filter_map(|r| r.clone().ok()).collect();
        match (done.len(), all.into_iter().find_map(Result::err)) {
            (0, why) => {
                self.shown(fail(why.unwrap_or_else(|| tr!("assist-pc-failed"))));
            }
            (1, _) => {
                let say = done[0].say();
                self.show(Seen::Done(done[0].clone()), Some(say), false, Waits::No);
            }
            _ => {
                let say = done.iter().map(Done::say).collect::<Vec<_>>().join(". ");
                self.show(Seen::Several(done), Some(say), false, Waits::No);
                if !self.rest.is_empty() {
                    self.out.push(Do::Next(1800));
                }
            }
        }
    }

    pub fn next(&mut self) {
        if self.rest.is_empty() {
            return;
        }
        let o = self.rest.remove(0);
        self.slow(o);
    }

    fn slow(&mut self, o: Order) {
        let needs = matches!(o, Order::Task { .. } | Order::Event { .. } | Order::Copied { .. });
        if needs && !self.known.notebook {
            return self.shut();
        }
        match o {
            Order::Torch { .. } | Order::Vibrate | Order::Call { .. } => self.shown(not_here()),
            Order::Wifi | Order::Bluetooth => match radio(o == Order::Wifi) {
                Some(u) => self.out.push(Do::Out(Hand::Url(u.into()))),
                None => self.shown(not_here()),
            },
            Order::Timer { .. } => self.show(Seen::Asks(Asks { says: Some(tr!("assist-pc-how-long")), prop: Some(Prop::Timer), hint: Some(tr!("assist-dictate")), ..Default::default() }), Some(tr!("assist-pc-how-long")), true, Waits::HowLong),
            Order::Listen { what } => {
                self.show(Seen::Done(Done::new(IconName::Music, what.clone(), Prop::Music)), None, false, Waits::No);
                self.out.push(Do::Listen(what));
            }
            Order::Go { place } => self.part(Done::new(IconName::MapPin, place.clone(), Prop::Pin), Hand::Url(format!("https://www.google.com/maps/search/?api=1&query={}", enc(&place)))),
            Order::Web { text } => match self.known.engine.clone() {
                Some(e) => self.wants_a_yes(e, Do::Part(Hand::Web(text))),
                None => self.browse(text),
            },
            Order::Open { name } => self.out.push(Do::Open(name)),
            Order::Write { who, text, via } => self.write(who, text, via),
            Order::Task { line } => self.out.push(Do::Look(Note::Task, line)),
            Order::Event { line } => self.out.push(Do::Look(Note::Event, line)),
            Order::Power { what } => self.power(what),
            Order::Copied { ask } => self.go_out(Do::Copied(ask)),
            // What was not understood of the sentence is asked on its own, after what was done.
            Order::Rest { text } => {
                self.words = text.clone();
                self.ask(text);
            }
            _ => {
                let said = self.words.clone();
                match looked_for(&said) {
                    Some(what) => self.out.push(Do::Find { what, said }),
                    None => self.ask(said),
                }
            }
        }
    }

    fn ask(&mut self, said: String) {
        if !self.known.notebook {
            return self.shut();
        }
        self.go_out(Do::Ask(said));
    }

    /// A question. If it could have been heard by mistake, it is seen first, and by whom it would be answered.
    fn go_out(&mut self, d: Do) {
        match self.known.confirm.clone() {
            Some(who) => self.wants_a_yes(who, d),
            None => self.out.push(d),
        }
    }

    fn browse(&mut self, text: String) {
        self.part(Done::new(IconName::Search, text.clone(), Prop::Window), Hand::Web(text));
    }

    fn wants_a_yes(&mut self, who: String, d: Do) {
        self.rest.clear();
        let says = tr!("assist-oye-send", who = who.as_str());
        let deeds = vec![deed(tr!("assist-not-now"), Act::Rest, false), deed(tr!("assist-oye-send-yes"), Act::Yes, true)];
        self.show(Seen::Asks(Asks { says: Some(says.clone()), deeds, hint: Some(tr!("assist-say-or-tap")), ..Default::default() }), Some(says), true, Waits::Go(Box::new(d)));
    }

    fn goes(&mut self, d: Do) {
        self.waits = Waits::No;
        (self.known.confirm, self.known.engine) = (None, None);
        self.out.push(Do::Sure);
        match d {
            Do::Part(Hand::Web(text)) => self.browse(text),
            d => self.out.push(d),
        }
    }

    /// It waits to know whether what was heard was said to him.
    pub fn unsure(&self) -> bool {
        matches!(self.waits, Waits::Go(_))
    }

    /// The question went: what is seen is Quill's answer.
    pub fn asking(&mut self) {
        self.seen = Seen::Answer;
        self.kept = None;
        self.waits = Waits::No;
    }

    /// A card of the answer waits (`None`: no longer).
    pub fn card(&mut self, c: Option<(bool, bool)>) {
        if self.seen == Seen::Answer || self.kept == Some(Seen::Answer) {
            self.waits = c.map_or(Waits::No, |(yes, no)| Waits::Card { yes, no });
        }
    }

    /// The card that waits is not answered with a «sí»: only its button does it.
    pub fn by_button(&self) -> bool {
        matches!(self.waits, Waits::Card { yes: false, .. })
    }

    pub fn shut(&mut self) {
        self.rest.clear();
        self.shown(Seen::Failed { why: tr!("assist-pc-shut"), ways: Vec::new(), deed: Some(deed(tr!("assist-pc-folio"), Act::Out(Hand::Folio), true)) });
    }

    pub fn nobody(&mut self) {
        self.rest.clear();
        self.shown(Seen::Failed { why: tr!("assist-pc-nobody"), ways: Vec::new(), deed: Some(deed(tr!("assist-pc-choose"), Act::Out(Hand::Choose), true)) });
    }

    pub fn failed(&mut self, why: String) {
        self.shown(fail(why));
    }

    /// Nothing more is wanted of this.
    pub fn rest(&mut self) {
        self.rest.clear();
        self.shown(Seen::Idle);
    }

    fn part(&mut self, d: Done, h: Hand) {
        self.rest.clear();
        self.show(Seen::Done(d), None, false, Waits::No);
        self.out.push(Do::Part(h));
    }

    // -- programs, pages and files

    pub fn opened(&mut self, name: &str, program: Option<Program>, page: Option<super::work::Paged>) {
        match (program, page) {
            (Some(p), _) => self.part(Done::new(IconName::ExternalLink, p.name.clone(), Prop::Window), Hand::Program(p)),
            (_, Some(p)) => {
                let done = Done::new(IconName::FileText, p.title, Prop::Book);
                self.part(if p.far.is_some() { done.sub(p.book) } else { done }, Hand::Page { id: p.id, notebook: p.far })
            }
            _ => {
                let ways = vec![Way { icon: IconName::Globe, title: tr!("assist-pc-search-web"), sub: None, act: Act::Out(Hand::Web(name.to_string())) }];
                self.shown(Seen::Failed { why: tr!("assist-pc-not-found", name = name), ways, deed: None });
            }
        }
    }

    pub fn found(&mut self, rows: Vec<Way>, said: String) {
        if rows.is_empty() { self.ask(said) } else { self.show(Seen::Found(rows), None, false, Waits::Rows) }
    }

    // -- the computer

    fn power(&mut self, what: PowerAct) {
        let (says, does) = match what {
            PowerAct::Lock => return self.part(Done::new(IconName::Lock, tr!("assist-pc-locking"), Prop::Lock), Hand::Power(what)),
            PowerAct::Sleep => return self.part(Done::new(IconName::Moon, tr!("assist-pc-sleeping"), None), Hand::Power(what)),
            PowerAct::Restart => (tr!("assist-pc-restart-ask"), tr!("assist-pc-restart")),
            PowerAct::Off => (tr!("assist-pc-off-ask"), tr!("assist-pc-off")),
        };
        let deeds = vec![deed(tr!("assist-pc-no"), Act::Rest, false), deed(does, Act::Yes, true)];
        self.show(Seen::Asks(Asks { says: Some(says.clone()), deeds, hint: Some(tr!("assist-say-or-tap")), ..Default::default() }), Some(says), true, Waits::Power(what));
    }

    // -- tasks and events

    /// What it would be, and what the person said of these. `None`: it cannot be written.
    pub fn note(&mut self, what: Note, rule: Rule, item: Option<Done>) {
        let Some(item) = item else { return self.failed(tr!("assist-pc-failed")) };
        match rule {
            Rule::Always => self.out.push(Do::Write),
            Rule::Never => self.shown(Seen::Failed { why: tr!("assist-pc-never"), ways: Vec::new(), deed: Some(deed(tr!("assist-pc-settings"), Act::Out(Hand::Permissions), true)) }),
            Rule::Ask => {
                let says = if what == Note::Task { tr!("assist-pc-task-ask") } else { tr!("assist-pc-event-ask") };
                let deeds = vec![deed(tr!("assist-pc-may-never"), Act::Never, false), deed(tr!("assist-pc-may-always"), Act::Always, false), deed(tr!("assist-pc-may-once"), Act::Yes, true)];
                let prop = item.prop;
                self.show(Seen::Asks(Asks { says: Some(says.clone()), item: Some(item), deeds, hint: Some(tr!("assist-say-or-tap")), prop, ..Default::default() }), Some(says), true, Waits::Note(what));
            }
        }
    }

    /// It was written.
    pub fn wrote(&mut self, d: Done) {
        self.show(Seen::Done(d), Some(tr!("assist-pc-done")), false, Waits::No);
    }

    /// Something small, that says itself.
    pub fn short(&mut self, d: Done) {
        self.shown(Seen::Done(d));
    }

    // -- messages

    fn write(&mut self, who: String, text: String, via: Option<Via>) {
        let r = reach::find(&self.known.reach, &who).cloned();
        let name = r.as_ref().map_or_else(|| who.clone(), |r| r.name.clone());
        let mut number = r.as_ref().and_then(|r| r.number.clone());
        // Said as a number: that is the number.
        if number.is_none() && who.chars().filter(char::is_ascii_digit).count() >= 6 && !who.chars().any(char::is_alphabetic) {
            number = whole(&who, self.known.prefix);
        }
        // By what is said now, if it is said: that does not change what is remembered.
        let by = via.and_then(By::of).or_else(|| {
            let r = r.as_ref()?;
            By::of(r.via).or_else(|| self.known.here.get(&reach::key(&r.name)).copied())
        });
        match by {
            Some(b) if b.numbered() && number.is_none() && r.is_none() => self.number(name, b, text, false),
            Some(b) => self.text(name, number, b, text, false),
            None => self.by(name, number, text),
        }
    }

    /// By what: it is asked once, and kept by the name that was said.
    fn by(&mut self, who: String, number: Option<String>, text: String) {
        let says = tr!("assist-by-what", name = who.as_str());
        let ways = By::ALL.into_iter().map(|b| Way { icon: b.icon(), title: b.name(), sub: Some(if b == By::Copy { tr!("assist-pc-copy-sub") } else { tr!("assist-via-left") }), act: Act::By(b) }).collect();
        self.show(Seen::Asks(Asks { says: Some(says.clone()), ways, hint: Some(tr!("assist-say-or-tap")), prop: Some(Prop::Plane), ..Default::default() }), Some(says), true, Waits::By { who, number, text });
    }

    fn by_this(&mut self, who: String, number: Option<String>, b: By, text: String) {
        if b.numbered() && number.is_none() && !self.is_kept(&who) {
            return self.number(who, b, text, false);
        }
        self.keep(&who, number.clone(), b);
        self.text(who, number, b, text, true);
    }

    fn is_kept(&self, who: &str) -> bool {
        reach::find(&self.known.reach, who).is_some_and(|r| By::of(r.via).is_some())
    }

    /// What the phone knows of somebody (an SMS, its «Compartir») is not touched: here it is kept apart.
    fn keep(&mut self, who: &str, number: Option<String>, b: By) {
        let was = reach::find(&self.known.reach, who).cloned();
        if was.is_none()
            && let Some(r) = Reach::new(who, number.as_deref(), b.via())
        {
            reach::put(&mut self.known.reach, r.clone());
            self.out.push(Do::Reach(r));
        }
        // What was kept without a number and now has one, or had a wrong one.
        if let Some(r) = was.as_ref().filter(|r| number.is_some() && r.number != number) {
            let r = Reach { number: number.clone(), ..r.clone() };
            reach::put(&mut self.known.reach, r.clone());
            self.out.push(Do::Reach(r));
        }
        if was.as_ref().map_or(!b.numbered(), |r| By::of(r.via) != Some(b)) {
            let k = reach::key(was.as_ref().map_or(who, |r| r.name.as_str()));
            self.known.here.insert(k.clone(), b);
            self.out.push(Do::Here(k, b));
        }
    }

    /// A computer has no contacts: the number is asked once.
    fn number(&mut self, who: String, by: By, text: String, whole: bool) {
        let says = tr!("assist-pc-number", name = who.as_str());
        let ways = vec![Way { icon: by.icon(), title: tr!("assist-pc-no-number", via = by.name()), sub: None, act: Act::NoNumber }];
        self.show(Seen::Asks(Asks { says: Some(says.clone()), ways, hint: Some(if whole { tr!("assist-pc-number-prefix") } else { tr!("assist-pc-number-hint") }), prop: Some(Prop::Plane), ..Default::default() }), Some(says), true, Waits::Number { who, by, text });
    }

    fn text(&mut self, who: String, number: Option<String>, by: By, text: String, fresh: bool) {
        if !text.trim().is_empty() {
            return self.draft(Letter { who, number, by, text, fresh }, false, false);
        }
        let says = tr!("assist-what-say", name = who.as_str());
        self.show(Seen::Asks(Asks { says: Some(says.clone()), hint: Some(tr!("assist-dictate")), prop: Some(Prop::Plane), ..Default::default() }), Some(says), true, Waits::Text { who, number, by, fresh });
    }

    /// Before it goes: it is seen, changed by saying so, and sent with a yes or by its button, as the person chose.
    fn draft(&mut self, mut l: Letter, again: bool, changing: bool) {
        l.text = capital(&l.text);
        let by_saying = self.known.by_saying;
        let say = by_saying.then(|| if again { tr!("assist-yes-or-no") } else { format!("{}. {}", l.text.trim_end_matches('.'), tr!("assist-open-ask")) });
        self.show(Seen::Draft { it: l.clone(), again }, say, by_saying && !again, Waits::Draft { it: l, changing });
    }

    fn changed(&mut self, l: Letter, t: &str, changing: bool) -> bool {
        let same = Letter { fresh: false, ..l.clone() };
        match reply(t) {
            Reply::Yes if self.known.by_saying => self.send(l),
            Reply::Yes => self.draft(l, false, false),
            Reply::No => self.rest(),
            Reply::Text { text } => self.draft(Letter { text, ..same }, false, false),
            Reply::By { via } => match By::of(via) {
                Some(by) => self.draft(Letter { by, ..same }, false, false),
                None => self.draft(l, false, false),
            },
            Reply::Other if changing => self.draft(Letter { text: t.to_string(), ..same }, false, false),
            // Never sent for a doubt.
            Reply::Other if orders(t) != [Order::Ask] => return false,
            Reply::Other => self.draft(l, true, false),
        }
        true
    }

    fn send(&mut self, l: Letter) {
        let d = Done::new(l.by.icon(), if l.by == By::Copy { tr!("assist-pc-copied") } else { l.by.name() }, Prop::Plane).sub(l.who.clone());
        self.part(d, link(&l));
    }

    // -- answers

    /// Whether the words were for what waited.
    fn answered(&mut self, t: &str) -> bool {
        let r = reply(t);
        match self.waits.clone() {
            Waits::No => false,
            Waits::Power(what) => match r {
                Reply::Yes => {
                    self.yes_power(what);
                    true
                }
                Reply::No => self.no(),
                _ => false,
            },
            Waits::Note(_) => match r {
                Reply::Yes => {
                    self.waits = Waits::No;
                    self.out.push(Do::Write);
                    true
                }
                Reply::No => self.no(),
                _ => false,
            },
            Waits::Card { yes, no } => match r {
                Reply::Yes if yes => {
                    self.out.push(Do::Card(true));
                    true
                }
                // Only its button: it goes on waiting, and the bar says so.
                Reply::Yes => true,
                Reply::No if no => {
                    self.out.push(Do::Card(false));
                    true
                }
                _ => false,
            },
            Waits::Go(d) => match r {
                Reply::Yes => {
                    self.goes(*d);
                    true
                }
                Reply::No => {
                    self.out.push(Do::Close);
                    true
                }
                _ => false,
            },
            Waits::HowLong => {
                if r == Reply::No {
                    return self.no();
                }
                match orders(t).first() {
                    Some(Order::Timer { seconds }) if *seconds > 0 => false,
                    Some(Order::Ask) => match orders(&format!("temporizador de {t}")).first().cloned() {
                        Some(o @ Order::Timer { seconds }) if seconds > 0 => {
                            self.waits = Waits::No;
                            self.seen = Seen::Thinking;
                            self.out.push(Do::Quick(vec![o]));
                            true
                        }
                        _ => false,
                    },
                    _ => false,
                }
            }
            Waits::Text { who, number, by, fresh } => {
                if r == Reply::No {
                    return self.no();
                }
                self.draft(Letter { who, number, by, text: t.to_string(), fresh }, false, false);
                true
            }
            Waits::Draft { it, changing } => self.changed(it, t, changing),
            Waits::Number { who, by, text } => {
                if r == Reply::No {
                    return self.no();
                }
                let digits = t.chars().filter(char::is_ascii_digit).count();
                if digits < 3 {
                    return false;
                }
                match whole(t, self.known.prefix) {
                    Some(n) => {
                        let n = format!("+{n}");
                        self.keep(&who, Some(n.clone()), by);
                        self.text(who, Some(n), by, text, true);
                    }
                    // (Folio does not know in which country: it is asked for with its prefix)
                    None => self.number(who, by, text, true),
                }
                true
            }
            Waits::By { who, number, text } => {
                if let Reply::By { via } = r
                    && let Some(b) = By::of(via)
                {
                    self.by_this(who, number, b, text);
                    return true;
                }
                self.among(t)
            }
            Waits::Rows => self.among(t),
        }
    }

    fn no(&mut self) -> bool {
        self.rest();
        true
    }

    /// One of the rows, by what it says.
    fn among(&mut self, t: &str) -> bool {
        if reply(t) == Reply::No {
            return self.no();
        }
        let said = fold(t.trim_matches(['.', ' ']));
        let ways = match &self.seen {
            Seen::Asks(a) => a.ways.clone(),
            Seen::Found(w) => w.clone(),
            _ => match &self.kept {
                Some(Seen::Asks(a)) => a.ways.clone(),
                Some(Seen::Found(w)) => w.clone(),
                _ => return false,
            },
        };
        let mut hits = ways.into_iter().filter(|w| {
            let n = fold(&w.title);
            n == said || said.contains(&n) || (said.chars().count() > 2 && n.contains(&said))
        });
        let (Some(one), None) = (hits.next(), hits.next()) else { return false };
        self.act(one.act);
        true
    }

    fn yes_power(&mut self, what: PowerAct) {
        let title = if what == PowerAct::Off { tr!("assist-pc-off-now") } else { tr!("assist-pc-restarting") };
        self.part(Done::new(IconName::Power, title, None), Hand::Power(what));
    }

    /// A button or a row was pressed.
    pub fn act(&mut self, a: Act) {
        let waits = self.waits.clone();
        match (a, waits) {
            (Act::Rest, Waits::Go(_)) => self.out.push(Do::Close),
            (Act::Yes, Waits::Go(d)) => self.goes(*d),
            (Act::Rest, _) => self.rest(),
            (Act::Yes, Waits::Power(what)) => self.yes_power(what),
            (Act::Yes, Waits::Note(_)) => {
                self.waits = Waits::No;
                self.out.push(Do::Write);
            }
            (Act::Always, Waits::Note(n)) => {
                self.waits = Waits::No;
                self.out.extend([Do::Rule(n, Rule::Always), Do::Write]);
            }
            (Act::Never, Waits::Note(n)) => {
                self.out.push(Do::Rule(n, Rule::Never));
                self.rest();
            }
            (Act::By(b), Waits::By { who, number, text }) => self.by_this(who, number, b, text),
            (Act::NoNumber, Waits::Number { who, by, text }) => {
                self.keep(&who, None, by);
                self.text(who, None, by, text, true);
            }
            (Act::Send, Waits::Draft { it, .. }) => self.send(it),
            (Act::Number, Waits::Draft { it, .. }) => self.number(it.who, it.by, it.text, false),
            // What is said or written next is the message.
            (Act::Change, Waits::Draft { it, .. }) => {
                let text = it.text.clone();
                self.waits = Waits::Draft { it, changing: true };
                self.out.push(if self.spoke { Do::Hear } else { Do::Type(text) });
            }
            // (what waited is over: the button is of something that is no longer there)
            (Act::Yes | Act::Always | Act::Never | Act::By(_) | Act::NoNumber | Act::Number | Act::Send | Act::Change, _) => {}
            (Act::Out(h), _) => self.out.push(Do::Out(h)),
            (a, _) => self.out.push(Do::Act(a)),
        }
    }

    /// It begins to listen: what waits for words stays over the bar.
    pub fn listening(&mut self) {
        self.stay();
        self.seen = Seen::Listening;
    }

    /// Something is being written in the bar.
    pub fn typing(&mut self) {
        if !matches!(self.seen, Seen::Typing) {
            self.stay();
            self.seen = Seen::Typing;
        }
    }

    fn stay(&mut self) {
        let waits = self.waits != Waits::No || self.seen == Seen::Answer;
        self.kept = if waits { self.kept.take().or_else(|| Some(self.seen.clone()).filter(Seen::tall)) } else { None };
    }

    /// Nobody spoke, or what was written was rubbed out: what there was goes on being there.
    pub fn quiet(&mut self) {
        self.seen = self.kept.take().unwrap_or_default();
    }

    /// What is over the bar.
    pub fn body(&self) -> Option<&Seen> {
        if self.seen.tall() {
            return Some(&self.seen);
        }
        matches!(self.seen, Seen::Listening | Seen::Typing | Seen::Idle).then_some(self.kept.as_ref()).flatten()
    }
}

/// Where the computer keeps its wireless things. Linux has no address for it that every desktop knows.
fn radio(wifi: bool) -> Option<&'static str> {
    if cfg!(windows) {
        Some(if wifi { "ms-settings:network-wifi" } else { "ms-settings:bluetooth" })
    } else if cfg!(target_os = "macos") {
        Some(if wifi { "x-apple.systempreferences:com.apple.wifi-settings-settings-extension" } else { "x-apple.systempreferences:com.apple.BluetoothSettings" })
    } else {
        None
    }
}

/// The telephone prefix of the country of the computer.
pub fn prefix_of(locale: &str) -> Option<&'static str> {
    let country = locale.split(['.', '@']).next()?.split(['-', '_']).skip(1).find(|p| p.len() == 2)?.to_uppercase();
    PREFIXES.iter().find(|(c, _)| *c == country).map(|(_, p)| *p)
}

/// A number as people read it: «+34 612 345 678».
pub fn grouped(number: &str) -> String {
    let Some(all) = number.strip_prefix('+').filter(|n| n.bytes().all(|b| b.is_ascii_digit())) else { return number.to_string() };
    let prefix = PREFIXES.iter().map(|(_, p)| *p).filter(|p| all.starts_with(p)).max_by_key(|p| p.len()).unwrap_or("");
    let mut rest = &all[prefix.len()..];
    let mut out = format!("+{prefix}");
    let sizes: &[usize] = match rest.len() {
        8 => &[4, 4],
        10 => &[3, 3, 4],
        11 => &[2, 5, 4],
        _ => &[],
    };
    let mut sizes = sizes.iter();
    while !rest.is_empty() {
        let n = sizes.next().copied().unwrap_or(if rest.len() == 4 { 4 } else { 3 }).min(rest.len());
        if out.len() > 1 {
            out.push(' ');
        }
        out.push_str(&rest[..n]);
        rest = &rest[n..];
    }
    out
}

/// The countries whose prefix is known without asking.
#[rustfmt::skip]
const PREFIXES: &[(&str, &str)] = &[
    ("ES", "34"),
    ("BR", "55"),
    ("PT", "351"),
    ("US", "1"),
    ("CA", "1"),
    ("MX", "52"),
    ("AR", "54"),
    ("CO", "57"),
    ("CL", "56"),
    ("PE", "51"),
    ("VE", "58"),
    ("EC", "593"),
    ("UY", "598"),
    ("PY", "595"),
    ("BO", "591"),
    ("CR", "506"),
    ("GT", "502"),
    ("HN", "504"),
    ("NI", "505"),
    ("PA", "507"),
    ("SV", "503"),
    ("CU", "53"),
    ("GB", "44"),
    ("IE", "353"),
    ("FR", "33"),
    ("AD", "376"),
    ("DE", "49"),
    ("AT", "43"),
    ("CH", "41"),
    ("BE", "32"),
    ("NL", "31"),
    ("IT", "39"),
    ("PL", "48"),
    ("SE", "46"),
    ("NO", "47"),
    ("DK", "45"),
    ("FI", "358"),
    ("AU", "61"),
    ("NZ", "64"),
    ("IN", "91"),
    ("MA", "212"),
];

#[cfg(test)]
#[path = "brain_tests.rs"]
mod tests;
