//! What every service answers to. One file each; the rest of Folio only sees this.

mod github;
mod gitlab;
mod jira;
mod trello;
mod youtrack;

use folio_interop::task_block::Status;
use folio_store::TaskPriority;
use serde_json::Value;

use crate::linked::Link;
use crate::{Change, Item, Login, Place, Result, Service, State};

/// Issues brought at once, at most.
pub const MOST: usize = 500;

/// What is asked for.
pub struct Ask {
    pub place: String,
    pub pulls: bool,
    /// The labels that are a column of the board (`label:<name>`).
    pub labels: Vec<String>,
    /// The labels that say a priority, when the place has at least two (GitHub, GitLab, Trello).
    pub priorities: Vec<(String, TaskPriority)>,
    /// Changed since then. `None`: those that are open.
    pub since: Option<i64>,
}

impl Ask {
    pub fn new(link: &Link, states: &[State], since: Option<i64>) -> Self {
        let mut priorities: Vec<(String, TaskPriority)> = states.iter().filter_map(|s| s.id.strip_prefix("label:")).filter_map(|l| Some((l.to_string(), priority_of(l)?))).collect();
        if priorities.len() < 2 {
            priorities.clear();
        }
        Self {
            place: link.place.id.clone(),
            pulls: link.pulls,
            labels: link.map.iter().filter_map(|(_, s)| s.strip_prefix("label:").map(str::to_string)).collect(),
            priorities,
            since,
        }
    }

    /// The labels of an issue as Folio sees them: its state, its priority, and the rest as tags.
    fn read(&self, labels: &[String], closed: bool) -> (String, Option<TaskPriority>, Vec<String>) {
        let state = if closed { "closed".to_string() } else { labels.iter().find(|l| self.labels.contains(l)).map_or_else(|| "open".to_string(), |l| format!("label:{l}")) };
        let priority = labels.iter().find_map(|l| self.priorities.iter().find(|(x, _)| x == l).map(|(_, p)| *p));
        let tags = labels.iter().filter(|l| !self.labels.contains(l) && !self.priorities.iter().any(|(x, _)| x == *l)).cloned().collect();
        (state, priority, tags)
    }

    /// `(add, take away)` for a change of state or priority.
    fn relabel(&self, c: &Change) -> (Vec<String>, Vec<String>) {
        let (mut add, mut gone) = (Vec::new(), Vec::new());
        if let Some((_, to)) = &c.state {
            let to = to.strip_prefix("label:");
            gone.extend(self.labels.iter().filter(|l| Some(l.as_str()) != to).cloned());
            add.extend(to.map(str::to_string));
        }
        if let Some(p) = c.priority {
            let to = p.and_then(|p| self.nearest(p));
            gone.extend(self.priorities.iter().map(|(l, _)| l.clone()).filter(|l| Some(l) != to.as_ref()));
            add.extend(to);
        }
        gone.sort();
        gone.dedup();
        (add, gone)
    }

    fn nearest(&self, p: TaskPriority) -> Option<String> {
        let rank = |p: TaskPriority| p as i32;
        self.priorities.iter().min_by_key(|(_, x)| (rank(*x) - rank(p)).abs()).map(|(l, _)| l.clone())
    }
}

/// The priority a label says: `priority: high`, `P1`, `prioridad/alta`.
fn priority_of(label: &str) -> Option<TaskPriority> {
    let l = label.trim().to_lowercase();
    let last = l.rsplit([':', '/', '-', ' ']).find(|s| !s.is_empty())?;
    let named = l.contains("prio") || last == l;
    match last {
        "p0" => Some(TaskPriority::Highest),
        "p1" => Some(TaskPriority::High),
        "p2" => Some(TaskPriority::Medium),
        "p3" => Some(TaskPriority::Low),
        "p4" => Some(TaskPriority::Lowest),
        "highest" | "urgent" | "critical" | "urgente" | "crítica" if named => Some(TaskPriority::Highest),
        "high" | "alta" if named => Some(TaskPriority::High),
        "medium" | "media" if named => Some(TaskPriority::Medium),
        "low" | "baja" if named => Some(TaskPriority::Low),
        "lowest" if named => Some(TaskPriority::Lowest),
        _ => None,
    }
}

pub trait Tracker: Send + Sync {
    /// Whose key it is: it proves that it works.
    fn who(&self) -> Result<String>;
    fn places(&self) -> Result<Vec<Place>>;
    fn states(&self, place: &str) -> Result<Vec<State>>;
    fn items(&self, ask: &Ask) -> Result<Vec<Item>>;
    fn item(&self, ask: &Ask, id: &str) -> Result<Item>;
    /// Change it and say how it is now.
    fn change(&self, ask: &Ask, item: &Item, c: &Change) -> Result<Item>;
    fn create(&self, ask: &Ask, item: &Item) -> Result<Item>;
}

pub fn of(login: &Login) -> Box<dyn Tracker> {
    match login.service {
        Service::Jira => Box::new(jira::Jira::new(login)),
        Service::GitHub => Box::new(github::GitHub::new(login)),
        Service::GitLab => Box::new(gitlab::GitLab::new(login)),
        Service::Trello => Box::new(trello::Trello::new(login)),
        Service::YouTrack => Box::new(youtrack::YouTrack::new(login)),
    }
}

// ------------------------------------------------------------------ reading JSON

fn txt(v: &Value, path: &str) -> String {
    v.pointer(path).map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| if x.is_number() { x.to_string() } else { String::new() })).unwrap_or_default()
}

fn opt(v: &Value, path: &str) -> Option<String> {
    Some(txt(v, path)).filter(|s| !s.is_empty())
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// `2026-12-26T09:26:52Z`, with milliseconds and any offset, as milliseconds since 1970.
fn when(s: &str) -> i64 {
    let n = |a: usize, b: usize| s.get(a..b).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(d), Some(h), Some(mi), Some(se)) = (n(0, 4), n(5, 7), n(8, 10), n(11, 13), n(14, 16), n(17, 19)) else { return 0 };
    let rest = &s[19..];
    let digits: String = rest.strip_prefix('.').map(|r| r.chars().take_while(char::is_ascii_digit).collect()).unwrap_or_default();
    let ms = format!("{digits:0<3}").get(..3).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    let zone = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let off = match zone.as_bytes().first() {
        Some(sign @ (b'+' | b'-')) => {
            let z: String = zone[1..].chars().filter(char::is_ascii_digit).collect();
            let m = z.get(..2).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0) * 60 + z.get(2..4).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
            if *sign == b'-' { -m } else { m }
        }
        _ => 0,
    };
    let days = folio_store::queries::days_from_civil(y, mo, d);
    ((days * 86_400 + h * 3600 + mi * 60 + se) - off * 60) * 1000 + ms
}

fn iso(ms: i64) -> String {
    let (day, s) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000) / 1000);
    format!("{}T{:02}:{:02}:{:02}Z", folio_store::queries::iso_date(day), s / 3600, s / 60 % 60, s % 60)
}

/// `owner/repo` as one piece of a path.
fn piece(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>().replace('+', "%20")
}

/// Open, closed and one per label: the states of the services whose issues have no others.
fn label_states(labels: Vec<String>) -> Vec<State> {
    let mut v = vec![
        State { id: "open".into(), name: folio_i18n::tr!("connect-state-open"), means: Some(Status::Todo) },
        State { id: "closed".into(), name: folio_i18n::tr!("connect-state-closed"), means: Some(Status::Done) },
    ];
    v.extend(labels.into_iter().map(|l| State { id: format!("label:{l}"), name: l, means: None }));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_go_and_come_back() {
        assert_eq!(iso(when("2026-12-26T09:26:52Z")), "2026-12-26T09:26:52Z");
        assert_eq!(when("2026-12-26T10:26:52.123+0100"), when("2026-12-26T09:26:52Z") + 123);
        assert_eq!(when("2026-12-26T04:26:52.5-05:00"), when("2026-12-26T09:26:52Z") + 500);
        assert_eq!(when("nope"), 0);
    }

    #[test]
    fn labels_say_the_state_and_the_priority() {
        assert_eq!(priority_of("priority: high"), Some(TaskPriority::High));
        assert_eq!(priority_of("P0"), Some(TaskPriority::Highest));
        assert_eq!(priority_of("prioridad/baja"), Some(TaskPriority::Low));
        assert_eq!(priority_of("bug"), None);
        assert_eq!(priority_of("high contrast"), None);
        assert_eq!(priority_of("memory low"), None, "it speaks of something else");
        let ask = Ask { place: "a/b".into(), pulls: false, labels: vec!["doing".into(), "review".into()], priorities: vec![("P1".into(), TaskPriority::High), ("P3".into(), TaskPriority::Low)], since: None };
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(ask.read(&l(&["bug", "doing", "P1"]), false), ("label:doing".into(), Some(TaskPriority::High), l(&["bug"])));
        assert_eq!(ask.read(&l(&["doing"]), true).0, "closed");
        let c = Change { state: Some(("label:doing".into(), "label:review".into())), priority: Some(Some(TaskPriority::Highest)), ..Default::default() };
        assert_eq!(ask.relabel(&c), (l(&["review", "P1"]), l(&["P3", "doing"])));
        let c = Change { state: Some(("label:doing".into(), "closed".into())), priority: Some(None), ..Default::default() };
        assert_eq!(ask.relabel(&c), (vec![], l(&["P1", "P3", "doing", "review"])));
    }
}
