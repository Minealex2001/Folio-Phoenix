//! Jira, in the cloud (email and API token) or on the company's server (a personal access token, no email).
//! The API's version 2 in both: its descriptions are plain text, the third's a tree of its own
//! (<https://developer.atlassian.com/cloud/jira/platform/rest/v2/>).

use base64::Engine as _;
use folio_interop::task_block::Status;
use folio_store::TaskPriority;
use serde_json::{Value, json};

use super::{Ask, MOST, Tracker, list, opt, piece, txt, when};
use crate::http::Http;
use crate::{Change, Error, Item, Login, Place, Result, State};

const FIELDS: &str = "summary,description,status,priority,assignee,labels,duedate,created,updated";

pub struct Jira {
    http: Http,
    base: String,
    cloud: bool,
}

impl Jira {
    pub fn new(l: &Login) -> Self {
        let cloud = !l.user.trim().is_empty();
        let auth = if cloud {
            format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", l.user.trim(), l.secret.trim())))
        } else {
            format!("Bearer {}", l.secret.trim())
        };
        Self { http: Http::new("jira", &format!("{}/rest/api/2", l.base), vec![("Authorization", zeroize::Zeroizing::new(auth))]), base: l.base.clone(), cloud }
    }

    fn read(&self, v: &Value) -> Item {
        let key = txt(v, "/key");
        let name = opt(v, "/fields/priority/name");
        let priority = name.as_deref().and_then(level);
        Item {
            id: txt(v, "/id"),
            title: txt(v, "/fields/summary"),
            body: txt(v, "/fields/description"),
            state: txt(v, "/fields/status/id"),
            done: txt(v, "/fields/status/statusCategory/key") == "done",
            // A priority of the company's own invention is not touched.
            has_priority: name.is_none() || priority.is_some(),
            priority,
            due: opt(v, "/fields/duedate"),
            has_due: true,
            assignee: opt(v, "/fields/assignee/displayName"),
            tags: list(&v["fields"]["labels"]).iter().filter_map(|l| l.as_str().map(str::to_string)).collect(),
            url: format!("{}/browse/{key}", self.base),
            made: when(&txt(v, "/fields/created")),
            at: when(&txt(v, "/fields/updated")),
            pull: false,
            steps: Vec::new(),
            key,
        }
    }

    fn search(&self, jql: &str) -> Result<Vec<Item>> {
        let mut all: Vec<Item> = Vec::new();
        let mut next = String::new();
        loop {
            let at = all.len().to_string();
            let mut q = vec![("jql", jql), ("fields", FIELDS), ("maxResults", "100")];
            if !self.cloud {
                q.push(("startAt", &at));
            } else if !next.is_empty() {
                q.push(("nextPageToken", &next));
            }
            let v = self.http.get(if self.cloud { "/search/jql" } else { "/search" }, &q)?;
            let page = list(&v["issues"]);
            all.extend(page.iter().map(|v| self.read(v)));
            next = txt(&v, "/nextPageToken");
            let more = if self.cloud { !next.is_empty() } else { v["total"].as_u64().is_some_and(|t| (all.len() as u64) < t) };
            if page.is_empty() || !more || all.len() >= MOST {
                break;
            }
        }
        all.truncate(MOST);
        Ok(all)
    }

    /// Its workflow says from where to where: the state is not a field.
    fn go(&self, id: &str, to: &str) -> Result<()> {
        let v = self.http.get(&format!("/issue/{id}/transitions"), &[])?;
        let Some(t) = list(&v["transitions"]).iter().find(|t| txt(t, "/to/id") == to) else {
            return Err(Error::NoWay(String::new()));
        };
        self.http.send("POST", &format!("/issue/{id}/transitions"), &[], Some(&json!({"transition": {"id": txt(t, "/id")}})))?;
        Ok(())
    }
}

/// Jira's names for them, and the other language's when the site is in Spanish.
fn level(name: &str) -> Option<TaskPriority> {
    match name.trim().to_lowercase().as_str() {
        "highest" | "blocker" | "muy alta" => Some(TaskPriority::Highest),
        "high" | "critical" | "alta" => Some(TaskPriority::High),
        "medium" | "major" | "media" => Some(TaskPriority::Medium),
        "low" | "minor" | "baja" => Some(TaskPriority::Low),
        "lowest" | "trivial" | "muy baja" => Some(TaskPriority::Lowest),
        _ => None,
    }
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

impl Tracker for Jira {
    fn who(&self) -> Result<String> {
        Ok(txt(&self.http.get("/myself", &[])?, "/displayName"))
    }

    fn places(&self) -> Result<Vec<Place>> {
        let read = |v: &Value| Place { id: txt(v, "/key"), name: txt(v, "/name") };
        if !self.cloud {
            return Ok(list(&self.http.get("/project", &[])?).iter().map(read).collect());
        }
        let mut all = Vec::new();
        loop {
            let at = all.len().to_string();
            let v = self.http.get("/project/search", &[("startAt", &at), ("maxResults", "100"), ("orderBy", "name")])?;
            let page = list(&v["values"]);
            all.extend(page.iter().map(read));
            if page.is_empty() || v["isLast"] != false || all.len() >= 1000 {
                return Ok(all);
            }
        }
    }

    fn states(&self, place: &str) -> Result<Vec<State>> {
        // The project's say which ones there are; the general list, what each one means.
        let mine = self.http.get(&format!("/project/{}/statuses", piece(place)), &[])?;
        let all = self.http.get("/status", &[]).unwrap_or(Value::Null);
        let mut out: Vec<State> = Vec::new();
        for s in list(&mine).iter().flat_map(|k| list(&k["statuses"])) {
            let id = txt(s, "/id");
            if id.is_empty() || out.iter().any(|x| x.id == id) {
                continue;
            }
            let kind = opt(s, "/statusCategory/key").or_else(|| list(&all).iter().find(|a| txt(a, "/id") == id).and_then(|a| opt(a, "/statusCategory/key")));
            let means = match kind.as_deref() {
                Some("new") => Some(Status::Todo),
                Some("indeterminate") => Some(Status::InProgress),
                Some("done") => Some(Status::Done),
                _ => None,
            };
            out.push(State { id, name: txt(s, "/name"), means });
        }
        Ok(out)
    }

    fn items(&self, ask: &Ask) -> Result<Vec<Item>> {
        let p = quoted(&ask.place);
        // By age, not by date: JQL's dates are in the time zone of whoever asks.
        self.search(&match ask.since {
            Some(s) => format!("project = {p} AND updated >= -{}m ORDER BY updated DESC", (((folio_store::notebooks::now_ms() as i64) - s).max(0) / 60_000 + 2)),
            None => format!("project = {p} AND statusCategory != Done ORDER BY updated DESC"),
        })
    }

    fn item(&self, _: &Ask, id: &str) -> Result<Item> {
        Ok(self.read(&self.http.get(&format!("/issue/{id}"), &[("fields", FIELDS)])?))
    }

    fn change(&self, ask: &Ask, item: &Item, c: &Change) -> Result<Item> {
        let mut f = json!({});
        if let Some(t) = &c.title {
            f["summary"] = t.as_str().into();
        }
        if let Some(b) = &c.body {
            f["description"] = b.as_str().into();
        }
        if let Some(d) = &c.due {
            f["duedate"] = d.as_deref().map_or(Value::Null, Value::from);
        }
        if let Some(p) = c.priority {
            f["priority"] = p.map_or(Value::Null, |p| json!({"name": self.word(p)}));
        }
        if f.as_object().is_some_and(|o| !o.is_empty()) {
            self.http.send("PUT", &format!("/issue/{}", item.id), &[], Some(&json!({"fields": f})))?;
        }
        if let Some((_, to)) = &c.state {
            self.go(&item.id, to)?;
        }
        self.item(ask, &item.id)
    }

    fn create(&self, ask: &Ask, i: &Item) -> Result<Item> {
        // The first plain kind of issue the project has (a subtask needs a parent).
        let kinds = self.http.get(&format!("/issue/createmeta/{}/issuetypes", piece(&ask.place)), &[])?;
        let kinds = [list(&kinds["issueTypes"]), list(&kinds["values"])].concat();
        let plain: Vec<&Value> = kinds.iter().filter(|k| k["subtask"] != true).collect();
        let kind = plain.iter().find(|k| matches!(txt(k, "/name").to_lowercase().as_str(), "task" | "tarea")).or(plain.first()).ok_or(Error::Odd("no issue types"))?;
        let mut f = json!({"project": {"key": ask.place}, "issuetype": {"id": txt(kind, "/id")}, "summary": i.title});
        if !i.body.is_empty() {
            f["description"] = i.body.as_str().into();
        }
        if let Some(d) = &i.due {
            f["duedate"] = d.as_str().into();
        }
        let id = txt(&self.http.send("POST", "/issue", &[], Some(&json!({"fields": f})))?.body, "/id");
        let made = self.item(ask, &id)?;
        // Born in the first state of its workflow: if it cannot go from there, there it stays.
        if !i.state.is_empty() && made.state != i.state && self.go(&id, &i.state).is_ok() {
            return self.item(ask, &id);
        }
        Ok(made)
    }
}

impl Jira {
    /// What this site calls that priority.
    fn word(&self, p: TaskPriority) -> String {
        let all = self.http.get("/priority", &[]).unwrap_or(Value::Null);
        list(&all).iter().map(|x| txt(x, "/name")).find(|n| level(n) == Some(p)).unwrap_or_else(|| format!("{p:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Service;

    #[test]
    fn an_issue_is_read_and_a_strange_priority_left_alone() {
        let j = Jira::new(&Login { service: Service::Jira, base: "https://acme.atlassian.net".into(), user: "a@b.c".into(), secret: zeroize::Zeroizing::new(String::new()) });
        let v = json!({"id": "10012", "key": "APP-12", "fields": {"summary": "Informe", "description": null, "status": {"id": "3", "statusCategory": {"key": "indeterminate"}}, "priority": {"name": "High"}, "assignee": {"displayName": "Ana"}, "labels": ["web"], "duedate": "2027-01-10", "created": "2026-12-01T10:00:00.000+0100", "updated": "2026-12-26T09:00:00.000+0100"}});
        let i = j.read(&v);
        assert_eq!((i.key.as_str(), i.url.as_str(), i.state.as_str(), i.due.as_deref()), ("APP-12", "https://acme.atlassian.net/browse/APP-12", "3", Some("2027-01-10")));
        assert_eq!((i.priority, i.has_priority, i.done), (Some(TaskPriority::High), true, false));
        assert!(!j.read(&json!({"fields": {"priority": {"name": "Nuclear"}}})).has_priority);
        assert_eq!(quoted("A\"B"), "\"A\\\"B\"");
    }
}
