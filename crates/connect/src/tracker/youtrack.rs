//! YouTrack, in the cloud or on the company's server
//! (<https://www.jetbrains.com/help/youtrack/devportal/resource-api-issues.html>). A permanent token.

use folio_interop::task_block::Status;
use folio_store::TaskPriority;
use serde_json::{Value, json};

use super::{Ask, MOST, Tracker, iso, list, opt, piece, txt};
use crate::http::Http;
use crate::{Change, Error, Item, Login, Place, Result, State};

const FIELDS: &str = "id,idReadable,summary,description,created,updated,resolved,tags(name),customFields(name,$type,value(name,login,fullName,isResolved),possibleEvents(id,presentation))";

pub struct YouTrack {
    http: Http,
    base: String,
}

impl YouTrack {
    pub fn new(l: &Login) -> Self {
        // (the cloud's address, `…/youtrack`, is part of the base)
        let base = l.base.trim_end_matches("/api").to_string();
        Self { http: Http::new("youtrack", &format!("{base}/api"), vec![("Authorization", zeroize::Zeroizing::new(format!("Bearer {}", l.secret.trim())))]), base }
    }

    fn read(&self, v: &Value) -> Item {
        let field = |n: &str| list(&v["customFields"]).iter().find(|f| txt(f, "/name").eq_ignore_ascii_case(n));
        let key = txt(v, "/idReadable");
        let name = field("Priority").and_then(|f| opt(f, "/value/name"));
        let priority = name.as_deref().and_then(level);
        Item {
            id: txt(v, "/id"),
            title: txt(v, "/summary"),
            body: txt(v, "/description"),
            // There is no other name for a state than its own.
            state: field("State").or_else(|| field("Stage")).map(|f| txt(f, "/value/name")).unwrap_or_default(),
            done: v["resolved"].as_i64().is_some(),
            has_priority: priority.is_some(),
            priority,
            assignee: field("Assignee").and_then(|f| opt(f, "/value/fullName").or_else(|| opt(f, "/value/name"))),
            tags: list(&v["tags"]).iter().map(|t| txt(t, "/name")).collect(),
            url: format!("{}/issue/{key}", self.base),
            made: v["created"].as_i64().unwrap_or(0),
            at: v["updated"].as_i64().unwrap_or(0),
            key,
            ..Default::default()
        }
    }

    fn all(&self, path: &str, query: &[(&str, &str)], most: usize, go_on: impl Fn(&Value) -> bool) -> Result<Vec<Value>> {
        let mut out: Vec<Value> = Vec::new();
        loop {
            let skip = out.len().to_string();
            let mut q = query.to_vec();
            q.extend([("$top", "100"), ("$skip", skip.as_str())]);
            let v = self.http.get(path, &q)?;
            let page = list(&v);
            out.extend(page.iter().cloned());
            if page.len() < 100 || out.len() >= most || !page.last().is_some_and(&go_on) {
                break;
            }
        }
        out.truncate(most);
        Ok(out)
    }
}

/// YouTrack's own five, in their order.
fn level(name: &str) -> Option<TaskPriority> {
    match name.trim().to_lowercase().as_str() {
        "show-stopper" => Some(TaskPriority::Highest),
        "critical" => Some(TaskPriority::High),
        "major" => Some(TaskPriority::Medium),
        "normal" => Some(TaskPriority::Low),
        "minor" => Some(TaskPriority::Lowest),
        _ => None,
    }
}

fn word(p: TaskPriority) -> &'static str {
    match p {
        TaskPriority::Highest => "Show-stopper",
        TaskPriority::High => "Critical",
        TaskPriority::Medium => "Major",
        TaskPriority::Low => "Normal",
        TaskPriority::Lowest => "Minor",
    }
}

impl Tracker for YouTrack {
    fn who(&self) -> Result<String> {
        let v = self.http.get("/users/me", &[("fields", "login,fullName,name")])?;
        Ok(opt(&v, "/fullName").or_else(|| opt(&v, "/name")).unwrap_or_else(|| txt(&v, "/login")))
    }

    fn places(&self) -> Result<Vec<Place>> {
        let v = self.all("/admin/projects", &[("fields", "id,name,shortName,archived")], 1000, |_| true)?;
        Ok(v.iter().filter(|p| p["archived"] != true).map(|p| Place { id: txt(p, "/shortName"), name: txt(p, "/name") }).collect())
    }

    fn states(&self, place: &str) -> Result<Vec<State>> {
        let v = self.http.get(&format!("/admin/projects/{}/customFields", piece(place)), &[("fields", "field(name),bundle(values(name,isResolved,archived))"), ("$top", "100")])?;
        let named = |n: &str| list(&v).iter().find(|f| txt(f, "/field/name").eq_ignore_ascii_case(n));
        let values = named("State").or_else(|| named("Stage")).map(|f| list(&f["bundle"]["values"]).to_vec()).unwrap_or_default();
        let mut first = true;
        Ok(values
            .iter()
            .filter(|s| s["archived"] != true)
            .map(|s| {
                let name = txt(s, "/name");
                let means = if s["isResolved"] == true {
                    Some(Status::Done)
                } else if std::mem::take(&mut first) {
                    Some(Status::Todo)
                } else {
                    name.eq_ignore_ascii_case("in progress").then_some(Status::InProgress)
                };
                State { id: name.clone(), name, means }
            })
            .collect())
    }

    fn items(&self, ask: &Ask) -> Result<Vec<Item>> {
        // Dates go by whole days: the rest is taken out here.
        let q = match ask.since {
            // (from the day before, for whoever lives on the other side of midnight)
            Some(s) => format!("project: {{{}}} updated: {} .. {} sort by: updated desc", ask.place, &iso(s - 86_400_000)[..10], &iso((folio_store::notebooks::now_ms() as i64) + 86_400_000)[..10]),
            None => format!("project: {{{}}} #Unresolved sort by: updated desc", ask.place),
        };
        let since = ask.since.unwrap_or(0);
        let v = self.all("/issues", &[("query", &q), ("fields", FIELDS)], MOST, |v| v["updated"].as_i64().unwrap_or(0) >= since)?;
        Ok(v.iter().map(|v| self.read(v)).filter(|i| i.at >= since).collect())
    }

    fn item(&self, _: &Ask, id: &str) -> Result<Item> {
        Ok(self.read(&self.http.get(&format!("/issues/{id}"), &[("fields", FIELDS)])?))
    }

    fn change(&self, _: &Ask, item: &Item, c: &Change) -> Result<Item> {
        let path = format!("/issues/{}", item.id);
        let mut m = json!({});
        if let Some(t) = &c.title {
            m["summary"] = t.as_str().into();
        }
        if let Some(b) = &c.body {
            m["description"] = b.as_str().into();
        }
        let mut f = Vec::new();
        if let Some(p) = c.priority {
            f.push(json!({"name": "Priority", "$type": "SingleEnumIssueCustomField", "value": p.map(|p| json!({"name": word(p)}))}));
        }
        if let Some((_, to)) = &c.state {
            // Its field may be called one thing or the other, and go by a machine of steps instead of by values.
            let now = self.http.get(&path, &[("fields", FIELDS)])?;
            let field = list(&now["customFields"]).iter().find(|f| matches!(txt(f, "/name").to_lowercase().as_str(), "state" | "stage")).cloned().ok_or(Error::NoWay(to.clone()))?;
            let mut one = json!({"name": field["name"], "$type": field["$type"]});
            if txt(&field, "/$type") == "StateMachineIssueCustomField" {
                let step = list(&field["possibleEvents"]).iter().find(|e| txt(e, "/presentation").eq_ignore_ascii_case(to)).ok_or(Error::NoWay(to.clone()))?;
                one["event"] = json!({"id": step["id"], "$type": "Event"});
            } else {
                one["value"] = json!({"name": to});
            }
            f.push(one);
        }
        if !f.is_empty() {
            m["customFields"] = json!(f);
        }
        Ok(self.read(&self.http.send("POST", &path, &[("fields", FIELDS)], Some(&m))?.body))
    }

    fn create(&self, ask: &Ask, i: &Item) -> Result<Item> {
        let project = txt(&self.http.get(&format!("/admin/projects/{}", piece(&ask.place)), &[("fields", "id")])?, "/id");
        let v = self.http.send("POST", "/issues", &[("fields", FIELDS)], Some(&json!({"summary": i.title, "description": i.body, "project": {"id": project}})))?;
        let made = self.read(&v.body);
        // One field that is not as expected must not leave the issue made and Folio not knowing.
        let c = Change { state: (!i.state.is_empty() && made.state != i.state).then(|| (made.state.clone(), i.state.clone())), priority: i.priority.filter(|_| made.has_priority).map(Some), ..Default::default() };
        if c.is_empty() { Ok(made) } else { Ok(self.change(ask, &made, &c).unwrap_or(made)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Service;

    #[test]
    fn an_issue_is_read() {
        let y = YouTrack::new(&Login { service: Service::YouTrack, base: "https://acme.youtrack.cloud".into(), user: String::new(), secret: zeroize::Zeroizing::new(String::new()) });
        let v = json!({"id": "2-17", "idReadable": "APP-3", "summary": "Informe", "created": 1000, "updated": 2000, "resolved": null, "tags": [{"name": "web"}],
            "customFields": [{"name": "Priority", "value": {"name": "Critical"}}, {"name": "State", "value": {"name": "In Progress"}}, {"name": "Assignee", "value": null}]});
        let i = y.read(&v);
        assert_eq!((i.key.as_str(), i.state.as_str(), i.priority, i.done, i.assignee), ("APP-3", "In Progress", Some(TaskPriority::High), false, None));
        assert_eq!(i.url, "https://acme.youtrack.cloud/issue/APP-3");
        assert_eq!(level(word(TaskPriority::Low)), Some(TaskPriority::Low));
    }
}
