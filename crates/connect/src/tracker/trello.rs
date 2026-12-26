//! Trello (<https://developer.atlassian.com/cloud/trello/rest/>). An API key and a token of the user's own.

use folio_interop::task_block::Status;
use serde_json::{Value, json};

use super::{Ask, MOST, Tracker, list, opt, priority_of, txt, when};
use crate::http::Http;
use crate::{Change, Error, Item, Login, Place, Result, State, Step};

pub struct Trello(Http);

const CARD: [(&str, &str); 3] = [("checklists", "all"), ("members", "true"), ("fields", "name,desc,due,dueComplete,idList,labels,dateLastActivity,closed,shortUrl,idShort")];

impl Trello {
    pub fn new(l: &Login) -> Self {
        let auth = format!("OAuth oauth_consumer_key=\"{}\", oauth_token=\"{}\"", l.user.trim(), l.secret.trim());
        Self(Http::new("trello", &format!("{}/1", l.base), vec![("Authorization", zeroize::Zeroizing::new(auth))]))
    }

    /// The board's labels, as `(id, name)`.
    fn labels(&self, board: &str) -> Result<Vec<(String, String)>> {
        Ok(list(&self.0.get(&format!("/boards/{board}/labels"), &[("limit", "1000")])?).iter().map(|l| (txt(l, "/id"), txt(l, "/name"))).collect())
    }
}

/// When it was made: the first eight digits of its id are the seconds
/// (<https://support.atlassian.com/trello/docs/getting-the-time-a-card-or-board-was-created/>).
fn born(id: &str) -> i64 {
    id.get(..8).and_then(|h| i64::from_str_radix(h, 16).ok()).map_or(0, |s| s * 1000)
}

fn read(ask: &Ask, v: &Value) -> Item {
    let id = txt(v, "/id");
    let labels: Vec<String> = list(&v["labels"]).iter().map(|l| opt(l, "/name").unwrap_or_else(|| txt(l, "/color"))).filter(|l| !l.is_empty()).collect();
    let (_, priority, tags) = ask.read(&labels, false);
    let steps = list(&v["checklists"]).iter().flat_map(|c| list(&c["checkItems"])).map(|s| Step { id: txt(s, "/id"), title: txt(s, "/name"), done: s["state"] == "complete" }).collect();
    Item {
        key: format!("#{}", txt(v, "/idShort")),
        title: txt(v, "/name"),
        body: txt(v, "/desc"),
        state: txt(v, "/idList"),
        // Archived: it is no longer on the board.
        done: v["closed"] == true || v["dueComplete"] == true,
        priority,
        has_priority: !ask.priorities.is_empty(),
        due: opt(v, "/due").and_then(|d| d.get(..10).map(str::to_string)),
        has_due: true,
        assignee: opt(v, "/members/0/fullName"),
        tags,
        url: txt(v, "/shortUrl"),
        made: born(&id),
        at: when(&txt(v, "/dateLastActivity")),
        pull: false,
        steps,
        id,
    }
}

impl Tracker for Trello {
    fn who(&self) -> Result<String> {
        Ok(txt(&self.0.get("/members/me", &[("fields", "fullName")])?, "/fullName"))
    }

    fn places(&self) -> Result<Vec<Place>> {
        Ok(list(&self.0.get("/members/me/boards", &[("filter", "open"), ("fields", "name")])?).iter().map(|b| Place { id: txt(b, "/id"), name: txt(b, "/name") }).collect())
    }

    fn states(&self, place: &str) -> Result<Vec<State>> {
        let v = self.0.get(&format!("/boards/{place}/lists"), &[("filter", "open"), ("fields", "name")])?;
        let lists = list(&v);
        // Lists say nothing of what they are: the first one is usually what is to do, and the last one, what is done.
        let last = lists.len().saturating_sub(1);
        let mut out: Vec<State> = lists
            .iter()
            .enumerate()
            .map(|(n, l)| State { id: txt(l, "/id"), name: txt(l, "/name"), means: if n == 0 { Some(Status::Todo) } else if n == last { Some(Status::Done) } else { Some(Status::InProgress) } })
            .collect();
        // Those that say a priority, so that `Ask` knows them. They are no column's.
        out.extend(self.labels(place)?.into_iter().filter(|(_, n)| priority_of(n).is_some()).map(|(_, n)| State { id: format!("label:{n}"), name: n, means: None }));
        Ok(out)
    }

    fn items(&self, ask: &Ask) -> Result<Vec<Item>> {
        // There is no «changed since»: the whole board, which comes in one answer, and here what is newer.
        let mut q = CARD.to_vec();
        q.extend([("filter", if ask.since.is_some() { "all" } else { "visible" }), ("limit", "1000")]);
        let v = self.0.get(&format!("/boards/{}/cards", ask.place), &q)?;
        let mut all: Vec<Item> = list(&v).iter().map(|v| read(ask, v)).filter(|i| ask.since.is_none_or(|s| i.at >= s)).collect();
        all.truncate(MOST);
        Ok(all)
    }

    fn item(&self, ask: &Ask, id: &str) -> Result<Item> {
        Ok(read(ask, &self.0.get(&format!("/cards/{id}"), &CARD)?))
    }

    fn change(&self, ask: &Ask, item: &Item, c: &Change) -> Result<Item> {
        let path = format!("/cards/{}", item.id);
        let mut m = json!({});
        if let Some(t) = &c.title {
            m["name"] = t.as_str().into();
        }
        if let Some(b) = &c.body {
            m["desc"] = b.as_str().into();
        }
        if let Some(d) = &c.due {
            m["due"] = d.as_deref().map_or(Value::Null, Value::from);
        }
        if let Some((_, to)) = &c.state {
            m["idList"] = to.as_str().into();
        }
        if c.priority.is_some() {
            let (add, gone) = ask.relabel(&Change { priority: c.priority, ..Default::default() });
            let all = self.labels(&ask.place)?;
            let now = self.0.get(&path, &[("fields", "idLabels")])?;
            let named = |id: &str| all.iter().find(|(i, _)| i == id).map(|(_, n)| n.clone()).unwrap_or_default();
            let mut ids: Vec<String> = list(&now["idLabels"]).iter().filter_map(|l| l.as_str().map(str::to_string)).filter(|id| !gone.contains(&named(id))).collect();
            ids.extend(all.iter().filter(|(id, n)| add.contains(n) && !ids.contains(id)).map(|(id, _)| id.clone()).collect::<Vec<_>>());
            m["idLabels"] = json!(ids);
        }
        if m.as_object().is_some_and(|o| !o.is_empty()) {
            self.0.send("PUT", &path, &[], Some(&m))?;
        }
        for (step, done) in &c.steps {
            self.0.send("PUT", &format!("{path}/checkItem/{step}"), &[("state", if *done { "complete" } else { "incomplete" })], None)?;
        }
        self.item(ask, &item.id)
    }

    fn create(&self, ask: &Ask, i: &Item) -> Result<Item> {
        let to = if i.state.is_empty() {
            self.states(&ask.place)?.into_iter().find(|s| !s.id.starts_with("label:")).map(|s| s.id).ok_or(Error::Odd("no lists"))?
        } else {
            i.state.clone()
        };
        let mut m = json!({"idList": to, "name": i.title, "desc": i.body});
        if let Some(d) = &i.due {
            m["due"] = d.as_str().into();
        }
        let id = txt(&self.0.send("POST", "/cards", &[], Some(&m))?.body, "/id");
        self.item(ask, &id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_is_read_with_its_checklist() {
        let ask = Ask { place: "b".into(), pulls: false, labels: vec![], priorities: vec![], since: None };
        let v = json!({"id": "6950a1c0aaaaaaaaaaaaaaaa", "idShort": 4, "name": "Maleta", "desc": "", "idList": "l2", "due": "2027-01-10T11:00:00.000Z", "labels": [{"name": "", "color": "red"}, {"name": "viaje"}], "dateLastActivity": "2026-12-26T09:00:00.000Z",
            "checklists": [{"checkItems": [{"id": "c1", "name": "Botas", "state": "complete"}, {"id": "c2", "name": "Mapa", "state": "incomplete"}]}]});
        let i = read(&ask, &v);
        assert_eq!((i.state.as_str(), i.due.as_deref(), i.tags.len(), i.steps.len()), ("l2", Some("2027-01-10"), 2, 2));
        assert!(i.steps[0].done && !i.steps[1].done && i.made > 1_700_000_000_000);
    }
}
