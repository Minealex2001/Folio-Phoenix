//! What Home is made of, on any device: its parts and their order («Personalizar Inicio»), how its clock tells the time
//! and the blocks some of its parts list. Each app draws them its own way.

use folio_i18n::tr;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HomePart {
    Today,
    Next,
    Writing,
    Calendar,
    Capture,
    Favorites,
    Roots,
    Search,
    Clock,
    Notebook,
    News,
    Tip,
    Shortcuts,
    Quill,
    Music,
    Cloud,
    Repeats,
    Bookmarks,
    Databases,
    Activity,
    Links,
    Weather,
}

impl HomePart {
    pub const ALL: [Self; 22] = [
        Self::Today, Self::Next, Self::Calendar, Self::Capture, Self::Writing, Self::Favorites, Self::Roots, Self::Search, Self::Clock, Self::Notebook, Self::News, Self::Tip,
        Self::Shortcuts, Self::Quill, Self::Music, Self::Cloud, Self::Repeats, Self::Bookmarks, Self::Databases, Self::Activity, Self::Links, Self::Weather,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::Next => "next",
            Self::Writing => "writing",
            Self::Calendar => "calendar",
            Self::Capture => "capture",
            Self::Favorites => "favorites",
            Self::Roots => "roots",
            Self::Search => "search",
            Self::Clock => "clock",
            Self::Notebook => "notebook",
            Self::News => "news",
            Self::Tip => "tip",
            Self::Shortcuts => "shortcuts",
            Self::Quill => "quill",
            Self::Music => "music",
            Self::Cloud => "cloud",
            Self::Repeats => "repeats",
            Self::Bookmarks => "bookmarks",
            Self::Databases => "databases",
            Self::Activity => "activity",
            Self::Links => "links",
            Self::Weather => "weather",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Today => folio_i18n::tr_static!("common-today"),
            Self::Next => folio_i18n::tr_static!("shell-home-next-days"),
            Self::Writing => folio_i18n::tr_static!("shell-home-keep-writing"),
            Self::Calendar => folio_i18n::tr_static!("shell-home-part-calendar"),
            Self::Capture => folio_i18n::tr_static!("shell-home-quick-capture"),
            Self::Favorites => folio_i18n::tr_static!("shell-home-part-favorites"),
            Self::Roots => folio_i18n::tr_static!("shell-home-part-roots"),
            Self::Search => folio_i18n::tr_static!("shell-home-part-search"),
            Self::Clock => folio_i18n::tr_static!("shell-home-part-clock"),
            Self::Notebook => folio_i18n::tr_static!("shell-home-part-notebook"),
            Self::News => folio_i18n::tr_static!("shell-home-part-news"),
            Self::Tip => folio_i18n::tr_static!("shell-home-part-tip"),
            Self::Shortcuts => folio_i18n::tr_static!("shell-home-part-shortcuts"),
            Self::Quill => "Quill",
            Self::Music => folio_i18n::tr_static!("shell-home-part-music"),
            Self::Cloud => "Folio Cloud",
            Self::Repeats => folio_i18n::tr_static!("shell-home-part-repeats"),
            Self::Bookmarks => folio_i18n::tr_static!("shell-home-part-bookmarks"),
            Self::Databases => folio_i18n::tr_static!("shell-home-part-databases"),
            Self::Activity => folio_i18n::tr_static!("shell-home-part-activity"),
            Self::Links => folio_i18n::tr_static!("shell-home-part-links"),
            Self::Weather => folio_i18n::tr_static!("shell-home-part-weather"),
        }
    }

    /// In the narrow column, at the right, until it is moved ([`HomeParts::at_side`]).
    fn at_side(self) -> bool {
        !matches!(self, Self::Today | Self::Next | Self::Writing | Self::Roots | Self::News)
    }

    /// Last in its column, it takes the whole width under both.
    fn wide(self) -> bool {
        matches!(self, Self::Writing | Self::Roots | Self::News)
    }
}

/// The parts shown, in order, and those that are in the column that is not theirs at first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeParts(pub Vec<HomePart>, Vec<HomePart>);

/// After its key, a part moved to the other column. Apart from the key itself, so a Folio from before that reads this
/// still shows the part (it leaves out what it does not know).
const MOVED: &str = "@other";

impl Default for HomeParts {
    fn default() -> Self {
        use HomePart::*;
        Self::new(vec![Today, Next, Calendar, Capture, Writing])
    }
}

impl HomeParts {
    pub fn new(shown: Vec<HomePart>) -> Self {
        Self(shown, Vec::new())
    }

    pub fn to_json(&self) -> Value {
        let moved = self.0.iter().filter(|p| self.1.contains(p)).map(|p| format!("{}{MOVED}", p.key()));
        json!(self.0.iter().map(|p| p.key().to_string()).chain(moved).collect::<Vec<_>>())
    }

    /// Whether `p` is in the narrow column.
    pub fn at_side(&self, p: HomePart) -> bool {
        p.at_side() != self.1.contains(&p)
    }

    /// Lenient: what is not known, or twice, is left out. An empty list is a choice.
    pub fn from_json(v: &Value) -> Self {
        let Some(keys) = v.as_array() else { return Self::default() };
        let mut out: Vec<HomePart> = Vec::new();
        for p in keys.iter().filter_map(|k| HomePart::ALL.into_iter().find(|p| k.as_str() == Some(p.key()))) {
            if !out.contains(&p) {
                out.push(p);
            }
        }
        let moved = out.iter().copied().filter(|p| keys.iter().any(|k| k.as_str().and_then(|k| k.strip_suffix(MOVED)) == Some(p.key()))).collect();
        Self(out, moved)
    }

    pub fn toggle(&mut self, p: HomePart) {
        match self.0.iter().position(|x| *x == p) {
            Some(i) => {
                self.0.remove(i);
                self.1.retain(|x| *x != p);
            }
            None => self.0.push(p),
        }
    }

    /// One place up among those of its column.
    pub fn up(&mut self, p: HomePart) {
        let Some(i) = self.0.iter().position(|x| *x == p) else { return };
        if let Some(j) = self.0[..i].iter().rposition(|x| self.at_side(*x) == self.at_side(p)) {
            self.0.remove(i);
            self.0.insert(j, p);
        }
    }

    /// Dropped on `on`: it takes its place, also in the other column (after it when it comes from above in the same one).
    /// One that was not shown is, from then on.
    pub fn place(&mut self, p: HomePart, on: HomePart) {
        self.show(p);
        let at = |v: &[HomePart], x| v.iter().position(|y| *y == x);
        let (Some(i), Some(j)) = (at(&self.0, p), at(&self.0, on)) else { return };
        if p == on {
            return;
        }
        let side = self.at_side(on);
        let same = self.at_side(p) == side;
        self.set_side(p, side);
        self.0.remove(i);
        self.0.insert(if !same && i < j { j - 1 } else { j }, p);
    }

    /// To the end of a column.
    pub fn to_column(&mut self, p: HomePart, side: bool) {
        self.set_side(p, side);
        self.0.retain(|x| *x != p);
        self.0.push(p);
    }

    fn show(&mut self, p: HomePart) {
        if !self.0.contains(&p) {
            self.0.push(p);
        }
    }

    fn set_side(&mut self, p: HomePart, side: bool) {
        self.1.retain(|x| *x != p);
        if p.at_side() != side {
            self.1.push(p);
        }
    }

    /// Those of the big column, those of the narrow one, and those under both.
    pub fn columns(&self) -> (Vec<HomePart>, Vec<HomePart>, Vec<HomePart>) {
        let (side, mut main): (Vec<_>, Vec<_>) = self.0.iter().copied().partition(|p| self.at_side(*p));
        let cut = main.iter().rposition(|p| !p.wide()).map_or(0, |i| i + 1);
        // With nothing else beside the narrow column, they fill the big one.
        let under = if cut == 0 && !side.is_empty() { Vec::new() } else { main.split_off(cut) };
        (main, side, under)
    }
}

/// How Home is laid out and what its clock says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HomeLook {
    pub columns: Columns,
    pub twelve: bool,
    pub seconds: bool,
    pub zone: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Columns {
    /// As many as fit.
    #[default]
    Auto,
    One,
    Two,
}

impl HomeLook {
    pub fn to_json(self) -> Value {
        let columns = match self.columns {
            Columns::Auto => 0,
            Columns::One => 1,
            Columns::Two => 2,
        };
        json!({ "columns": columns, "twelve": self.twelve, "seconds": self.seconds, "zone": self.zone })
    }

    pub fn from_json(v: &Value) -> Self {
        let on = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
        let columns = match v.get("columns").and_then(Value::as_i64) {
            Some(1) => Columns::One,
            Some(2) => Columns::Two,
            _ => Columns::Auto,
        };
        Self { columns, twelve: on("twelve"), seconds: on("seconds"), zone: on("zone") }
    }

    /// The hour of `ms`, a local time, and which half of the day when it does not say.
    pub fn time(self, ms: i64) -> (String, &'static str) {
        let s = ms.rem_euclid(86_400_000) / 1000;
        let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
        let seconds = if self.seconds { format!(":{s:02}") } else { String::new() };
        if self.twelve {
            let half = if h < 12 { folio_i18n::tr_static!("shell-home-clock-am") } else { folio_i18n::tr_static!("shell-home-clock-pm") };
            (format!("{}:{m:02}{seconds}", (h + 11) % 12 + 1), half)
        } else {
            (format!("{h:02}:{m:02}{seconds}"), "")
        }
    }
}

/// «UTC+1», «UTC−3:30».
pub fn zone(offset_ms: i64) -> String {
    let min = offset_ms / 60_000;
    let (h, m) = (min.abs() / 60, min.abs() % 60);
    let sign = if min < 0 { '−' } else { '+' };
    match (h, m) {
        (0, 0) => "UTC".into(),
        (h, 0) => format!("UTC{sign}{h}"),
        (h, m) => format!("UTC{sign}{h}:{m:02}"),
    }
}

/// A block of a page, listed with where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub page_id: String,
    pub page_title: String,
    pub block_id: String,
    /// What it says; empty, the title of its page.
    pub title: String,
    pub sub: String,
    /// The address of a bookmark.
    pub url: Option<String>,
}

/// The lists of blocks some parts show.
#[derive(Clone, Debug, Default)]
pub struct Lists {
    pub repeats: Vec<Listed>,
    pub bookmarks: Vec<Listed>,
    pub databases: Vec<Listed>,
}

/// The most of each.
pub const MOST: usize = 8;

/// Those of `parts` that are shown.
pub fn load(s: &folio_store::Store, parts: Wanted, today: &str) -> anyhow::Result<Lists> {
    let mut out = Lists::default();
    if parts.repeats {
        let day = folio_core::calendar::date::parse_iso(today).unwrap_or(0);
        out.repeats = s
            .tasks(folio_store::TaskFilter::Open, today, None)?
            .into_iter()
            .filter_map(|t| {
                let d = crate::task_block::parse(t.raw.as_deref()?)?;
                d.repeat_rule()?;
                Some(Listed { page_id: t.page_id, page_title: t.page_title, block_id: t.block_id, title: t.text, sub: crate::cal::repeat_label(d.repeat_rule().as_deref(), d.repeat_day(day)), url: None })
            })
            .take(MOST)
            .collect();
    }
    let blocks = |kind: &str| -> anyhow::Result<Vec<(folio_store::queries::Placed, Value)>> {
        Ok(s.blocks_of_kind(kind, MOST)?.into_iter().map(|b| { let e = serde_json::from_str(&b.extra).unwrap_or(Value::Null); (b, e) }).collect())
    };
    if parts.bookmarks {
        out.bookmarks = blocks("bookmark")?
            .into_iter()
            .map(|(b, e)| {
                let url = e.get("url").and_then(Value::as_str).unwrap_or("").trim().to_string();
                let host = host(&url).trim_start_matches("www.").to_string();
                let title = if b.text.trim().is_empty() { host.clone() } else { b.text.trim().to_string() };
                Listed { page_id: b.page_id, page_title: b.page_title, block_id: b.block_id, title, sub: host, url: Some(url).filter(|u| !u.is_empty()) }
            })
            .collect();
    }
    if parts.databases {
        out.databases = blocks("database")?
            .into_iter()
            .map(|(b, _)| {
                let rows = folio_core::database::Database::parse(&b.text).map_or(0, |d| d.rows.len());
                Listed { page_id: b.page_id, page_title: b.page_title, block_id: b.block_id, title: String::new(), sub: tr!("shell-home-database-rows", count = rows as i64), url: None }
            })
            .collect();
    }
    Ok(out)
}

/// Which lists are worth reading.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pub repeats: bool,
    pub bookmarks: bool,
    pub databases: bool,
}

/// `www.example.com` of its address; empty when it is not one of the web.
fn host(url: &str) -> &str {
    let Some((_, rest)) = url.split_once("://") else { return "" };
    let rest = rest.split(['/', '?', '#']).next().unwrap_or("");
    let rest = rest.rsplit('@').next().unwrap_or("");
    rest.split(':').next().unwrap_or("")
}

/// What is left of today, for the sentence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DayCounts {
    /// Open tasks due today or overdue.
    pub tasks: usize,
    /// There may be more than `tasks`: the loader stopped at its limit.
    pub tasks_more: bool,
    /// Events of today that are not over yet.
    pub events: usize,
    pub events_more: bool,
    /// Tasks completed while Home is on screen.
    pub done: usize,
    /// Events of today already over.
    pub past: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Tasks,
    Events,
}

/// A piece of the sentence: words, or a link followed by its punctuation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(&'static str),
    Link { label: String, tail: &'static str, target: Target },
}

fn amount(n: usize, more: bool, tasks: bool) -> String {
    match (n, more) {
        // At least `n`, so «más de n-1» is always true.
        (_, true) if n > 1 => {
            let count = n - 1;
            if tasks { folio_i18n::tr!("shell-home-more-tasks", count = count) } else { folio_i18n::tr!("shell-home-more-events", count = count) }
        }
        _ => {
            if tasks { folio_i18n::tr!("shell-home-tasks", count = n) } else { folio_i18n::tr!("shell-home-events", count = n) }
        }
    }
}

/// «Hoy tienes 3 tareas y 2 eventos.» and its other forms.
pub fn sentence(c: DayCounts) -> Vec<Piece> {
    let tasks = |tail| Piece::Link { label: amount(c.tasks, c.tasks_more, true), tail, target: Target::Tasks };
    let events = |tail| Piece::Link { label: amount(c.events, c.events_more, false), tail, target: Target::Events };
    let started = c.done + c.past > 0;
    match (c.tasks, c.events) {
        (0, 0) if c.done > 0 => vec![Piece::Text(folio_i18n::tr_static!("shell-home-all-done"))],
        (0, 0) if c.past > 0 => vec![Piece::Text(folio_i18n::tr_static!("shell-home-nothing-left"))],
        (0, 0) => vec![Piece::Text(folio_i18n::tr_static!("shell-home-nothing-today"))],
        (0, e) if c.done > 0 => {
            vec![Piece::Text(if e == 1 { folio_i18n::tr_static!("shell-home-all-done-one-left") } else { folio_i18n::tr_static!("shell-home-all-done-more-left") }), events(".")]
        }
        (t, e) => {
            let lead = match (started, t + e) {
                (false, _) => folio_i18n::tr_static!("shell-home-lead-fresh"),
                (true, 1) => folio_i18n::tr_static!("shell-home-lead-one-left"),
                (true, _) => folio_i18n::tr_static!("shell-home-lead-more-left"),
            };
            match (t, e) {
                (_, 0) => vec![Piece::Text(lead), tasks(".")],
                (0, _) => vec![Piece::Text(lead), events(".")],
                _ => vec![Piece::Text(lead), tasks(""), Piece::Text(folio_i18n::tr_static!("shell-home-and")), events(".")],
            }
        }
    }
}

/// How many tips there are, one a day.
const TIPS: i64 = 12;

/// The tip of `day` (since 1970). `keys`: the shortcuts it may name, as they are now.
pub fn tip(day: i64, keys: &[(&str, String)]) -> String {
    let mut s = folio_i18n::tr(&format!("shell-home-tip-{}", day.rem_euclid(TIPS) + 1));
    for (k, v) in keys {
        s = s.replace(&format!("[{k}]"), v);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::HomePart::*;
    use super::*;

    #[test]
    fn parts_are_kept_and_strange_ones_left_out() {
        for p in [HomeParts::default(), HomeParts::new(vec![]), HomeParts::new(HomePart::ALL.to_vec())] {
            assert_eq!(HomeParts::from_json(&p.to_json()), p);
        }
        assert_eq!(HomeParts::from_json(&json!(["tip", "what", "tip", 3, "today"])).0, [Tip, Today]);
        assert_eq!(HomeParts::from_json(&Value::Null), HomeParts::default());
    }

    #[test]
    fn each_part_moves_in_its_column() {
        let mut p = HomeParts::default();
        p.up(Capture);
        assert_eq!(p.0, [Today, Next, Capture, Calendar, Writing]);
        p.up(Today);
        p.place(Today, Writing);
        assert_eq!(p.columns().0, [Next, Writing, Today]);
        p.place(Today, Next);
        assert_eq!(p.columns().0, [Today, Next]);
        p.toggle(Next);
        p.toggle(Tip);
        assert_eq!(p.columns(), (vec![Today], vec![Capture, Calendar, Tip], vec![Writing]));
    }

    #[test]
    fn a_part_goes_to_the_other_column_and_is_kept_there() {
        let mut p = HomeParts::default();
        p.place(Calendar, Today);
        assert_eq!(p.columns(), (vec![Calendar, Today, Next], vec![Capture], vec![Writing]));
        p.place(Today, Capture);
        assert_eq!(p.columns(), (vec![Calendar, Next], vec![Today, Capture], vec![Writing]));
        p.up(Capture);
        assert_eq!(p.columns().1, [Capture, Today]);
        assert_eq!(HomeParts::from_json(&p.to_json()).columns(), p.columns());
        // What a Folio from before reads of it: every part, once.
        let known: Vec<_> = p.to_json().as_array().unwrap().iter().filter(|k| HomePart::ALL.iter().any(|x| k.as_str() == Some(x.key()))).cloned().collect();
        assert_eq!(known.len(), 5);
        p.to_column(Capture, false);
        assert_eq!(p.columns(), (vec![Calendar, Next, Writing, Capture], vec![Today], vec![]));
        // Back in its own, nothing is kept of it; taken away and added again, neither.
        p.to_column(Capture, true);
        p.to_column(Today, false);
        p.toggle(Calendar);
        assert_eq!(p.1, []);
        p.toggle(Calendar);
        assert_eq!(p.columns().1, [Capture, Calendar]);
        // Straight from those that are not shown.
        p.place(Clock, Next);
        p.to_column(Tip, false);
        assert_eq!(p.columns().0, [Clock, Next, Writing, Today, Tip]);
    }

    #[test]
    fn what_is_alone_fills_the_big_column() {
        assert_eq!(HomeParts::new(vec![Writing, Clock]).columns(), (vec![Writing], vec![Clock], vec![]));
        assert_eq!(HomeParts::new(vec![Writing]).columns(), (vec![], vec![], vec![Writing]));
    }

    #[test]
    fn every_tip_is_written_and_names_its_shortcuts() {
        let keys = ["search", "quill", "zen"].map(|k| (k, "X".to_string()));
        for l in folio_i18n::Lang::ALL {
            for n in 1..=TIPS {
                let id = format!("shell-home-tip-{n}");
                assert_ne!(folio_i18n::tr_in(l, &id, None), id);
            }
        }
        for n in 1..=TIPS {
            assert!(!tip(n, &keys).contains('['));
        }
    }

    #[test]
    fn the_clock_as_asked() {
        let at = |h: i64, m: i64, s: i64| (h * 3600 + m * 60 + s) * 1000;
        let l = HomeLook::default();
        assert_eq!(l.time(at(9, 5, 7)), ("09:05".into(), ""));
        let l = HomeLook { twelve: true, seconds: true, ..l };
        assert_eq!([0, 12, 23].map(|h| l.time(at(h, 5, 7))), [("12:05:07", "a. m."), ("12:05:07", "p. m."), ("11:05:07", "p. m.")].map(|(t, h)| (t.to_string(), h)));
        assert_eq!([0, 3_600_000, -12_600_000].map(zone), ["UTC", "UTC+1", "UTC−3:30"]);
        for l in [l, HomeLook { columns: Columns::Two, zone: true, ..Default::default() }] {
            assert_eq!(HomeLook::from_json(&l.to_json()), l);
        }
        assert_eq!(HomeLook::from_json(&Value::Null), HomeLook::default());
    }

    #[test]
    fn lists_say_where_things_are() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = folio_store::Store::create(&dir.path().join("n.db"), Default::default()).unwrap();
        let p = s.create_page(None, "Casa").unwrap();
        let block = |id: &str, kind: &str, text: &str, extra: Value| folio_core::Block { id: id.into(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: extra.as_object().cloned().unwrap_or_default() };
        for b in [
            block("b", "bookmark", "", json!({ "url": "https://www.example.com/x" })),
            block("d", "database", "{}", Value::Null),
            block("t", "task", r#"{"title":"Regar","status":"todo","recurrence":"daily"}"#, Value::Null),
            block("u", "task", r#"{"title":"Suelta","status":"todo"}"#, Value::Null),
        ] {
            s.insert_block(&p.id, None, None, &b).unwrap();
        }
        let l = load(&s, Wanted { repeats: true, bookmarks: true, databases: true }, "2026-12-26").unwrap();
        assert_eq!((l.bookmarks[0].title.as_str(), l.bookmarks[0].page_title.as_str()), ("example.com", "Casa"));
        assert_eq!(l.databases.len(), 1);
        assert_eq!(l.repeats.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["Regar"]);
        assert!(load(&s, Wanted::default(), "2026-12-26").unwrap().bookmarks.is_empty());
    }

    fn said(c: DayCounts) -> String {
        sentence(c)
            .into_iter()
            .map(|p| match p {
                Piece::Text(s) => s.to_string(),
                Piece::Link { label, tail, .. } => format!("{label}{tail}"),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn day(tasks: usize, events: usize) -> DayCounts {
        DayCounts { tasks, events, ..Default::default() }
    }

    #[test]
    fn a_fresh_day() {
        assert_eq!(said(day(3, 2)), "Hoy tienes 3 tareas y 2 eventos.");
        assert_eq!(said(day(1, 1)), "Hoy tienes 1 tarea y 1 evento.");
        assert_eq!(said(day(1, 0)), "Hoy tienes 1 tarea.");
        assert_eq!(said(day(0, 1)), "Hoy tienes 1 evento.");
        assert_eq!(said(day(0, 4)), "Hoy tienes 4 eventos.");
        assert_eq!(said(day(0, 0)), "No tienes nada para hoy.");
    }

    #[test]
    fn a_day_already_under_way() {
        assert_eq!(said(DayCounts { past: 1, ..day(2, 1) }), "Hoy te quedan 2 tareas y 1 evento.");
        assert_eq!(said(DayCounts { past: 1, ..day(1, 1) }), "Hoy te quedan 1 tarea y 1 evento.");
        assert_eq!(said(DayCounts { past: 1, ..day(0, 1) }), "Hoy te queda 1 evento.");
        assert_eq!(said(DayCounts { past: 2, ..day(0, 0) }), "No te queda nada para hoy.");
        assert_eq!(said(DayCounts { done: 1, ..day(0, 0) }), "Todas las tareas de hoy, hechas.");
        assert_eq!(said(DayCounts { done: 2, ..day(0, 1) }), "Todas las tareas de hoy, hechas. Te queda 1 evento.");
        assert_eq!(said(DayCounts { done: 2, ..day(0, 2) }), "Todas las tareas de hoy, hechas. Te quedan 2 eventos.");
    }

    #[test]
    fn a_list_cut_by_the_loader_does_not_claim_an_exact_figure() {
        assert_eq!(said(DayCounts { tasks_more: true, ..day(6, 2) }), "Hoy tienes más de 5 tareas y 2 eventos.");
    }

    #[test]
    fn links_go_to_their_screen() {
        let targets: Vec<Target> = sentence(day(2, 2)).into_iter().filter_map(|p| if let Piece::Link { target, .. } = p { Some(target) } else { None }).collect();
        assert_eq!(targets, [Target::Tasks, Target::Events]);
    }
}
