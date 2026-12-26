//! GitLab, its own or anybody's (<https://docs.gitlab.com/api/issues/>). A personal token with the `api` scope.

use serde_json::{Value, json};

use super::github::pages;
use super::{Ask, MOST, Tracker, iso, label_states, list, opt, txt, when};
use crate::http::Http;
use crate::{Change, Error, Item, Login, Place, Result, State};

pub struct GitLab(Http);

impl GitLab {
    pub fn new(l: &Login) -> Self {
        let base = l.base.trim_end_matches("/api/v4");
        Self(Http::new("gitlab", &format!("{base}/api/v4"), vec![("PRIVATE-TOKEN", zeroize::Zeroizing::new(l.secret.trim().to_string()))]))
    }
}

/// A merge request has its own numbers: `!12`, next to the issue `12`.
fn path(place: &str, id: &str) -> String {
    match id.strip_prefix('!') {
        Some(n) => format!("/projects/{place}/merge_requests/{n}"),
        None => format!("/projects/{place}/issues/{id}"),
    }
}

fn read(ask: &Ask, v: &Value, pull: bool) -> Item {
    let labels: Vec<String> = list(&v["labels"]).iter().filter_map(|l| l.as_str().map(str::to_string)).collect();
    let done = v["state"] != "opened";
    let (state, priority, tags) = ask.read(&labels, done);
    let n = txt(v, "/iid");
    Item {
        key: if pull { format!("!{n}") } else { format!("#{n}") },
        id: if pull { format!("!{n}") } else { n },
        title: txt(v, "/title"),
        body: txt(v, "/description"),
        state,
        done,
        priority,
        has_priority: !ask.priorities.is_empty(),
        due: opt(v, "/due_date"),
        has_due: !pull,
        assignee: opt(v, "/assignee/username").or_else(|| opt(v, "/assignees/0/username")),
        tags,
        url: txt(v, "/web_url"),
        made: when(&txt(v, "/created_at")),
        at: when(&txt(v, "/updated_at")),
        pull,
        steps: Vec::new(),
    }
}

impl Tracker for GitLab {
    fn who(&self) -> Result<String> {
        Ok(txt(&self.0.get("/user", &[])?, "/username"))
    }

    fn places(&self) -> Result<Vec<Place>> {
        let v = pages(&self.0, "/projects", &[("membership", "true"), ("archived", "false"), ("simple", "true"), ("order_by", "last_activity_at")], 1000)?;
        Ok(v.iter().map(|p| Place { id: txt(p, "/id"), name: txt(p, "/path_with_namespace") }).filter(|p| !p.id.is_empty()).collect())
    }

    fn states(&self, place: &str) -> Result<Vec<State>> {
        Ok(label_states(pages(&self.0, &format!("/projects/{place}/labels"), &[], 300)?.iter().map(|l| txt(l, "/name")).collect()))
    }

    fn items(&self, ask: &Ask) -> Result<Vec<Item>> {
        let since = ask.since.map(iso);
        let mut q = vec![("state", if since.is_some() { "all" } else { "opened" }), ("scope", "all"), ("order_by", "updated_at")];
        if let Some(s) = &since {
            q.push(("updated_after", s));
        }
        let mut v: Vec<Item> = pages(&self.0, &format!("/projects/{}/issues", ask.place), &q, MOST)?.iter().map(|v| read(ask, v, false)).collect();
        if ask.pulls {
            v.extend(pages(&self.0, &format!("/projects/{}/merge_requests", ask.place), &q, MOST)?.iter().map(|v| read(ask, v, true)));
        }
        Ok(v)
    }

    fn item(&self, ask: &Ask, id: &str) -> Result<Item> {
        Ok(read(ask, &self.0.get(&path(&ask.place, id), &[])?, id.starts_with('!')))
    }

    fn change(&self, ask: &Ask, item: &Item, c: &Change) -> Result<Item> {
        if item.pull {
            return Err(Error::Odd("a merge request is only read"));
        }
        let mut m = json!({});
        if let Some(t) = &c.title {
            m["title"] = t.as_str().into();
        }
        if let Some(b) = &c.body {
            m["description"] = b.as_str().into();
        }
        if let Some(d) = &c.due {
            m["due_date"] = d.as_deref().unwrap_or("").into();
        }
        if let Some((from, to)) = &c.state {
            match (from == "closed", to == "closed") {
                (false, true) => m["state_event"] = "close".into(),
                (true, false) => m["state_event"] = "reopen".into(),
                _ => {}
            }
        }
        let (add, gone) = ask.relabel(c);
        if !add.is_empty() {
            m["add_labels"] = add.join(",").into();
        }
        if !gone.is_empty() {
            m["remove_labels"] = gone.join(",").into();
        }
        Ok(read(ask, &self.0.send("PUT", &path(&ask.place, &item.id), &[], Some(&m))?.body, false))
    }

    fn create(&self, ask: &Ask, i: &Item) -> Result<Item> {
        let (add, _) = ask.relabel(&Change { state: Some((String::new(), i.state.clone())), priority: Some(i.priority), ..Default::default() });
        let mut m = json!({"title": i.title, "description": i.body, "labels": add.join(",")});
        if let Some(d) = &i.due {
            m["due_date"] = d.as_str().into();
        }
        Ok(read(ask, &self.0.send("POST", &format!("/projects/{}/issues", ask.place), &[], Some(&m))?.body, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_issue_and_a_merge_request_with_the_same_number_are_two() {
        let ask = Ask { place: "7".into(), pulls: true, labels: vec![], priorities: vec![], since: None };
        let v = json!({"iid": 12, "title": "x", "state": "merged", "labels": ["bug"], "due_date": null, "updated_at": "2026-12-26T09:00:00.000Z"});
        let (a, b) = (read(&ask, &v, false), read(&ask, &v, true));
        assert_eq!((a.id.as_str(), b.id.as_str(), b.key.as_str(), b.done), ("12", "!12", "!12", true));
        assert_eq!((path("7", "12"), path("7", "!12")), ("/projects/7/issues/12".into(), "/projects/7/merge_requests/12".into()));
    }
}
