//! GitHub (<https://docs.github.com/en/rest/issues/issues>). A fine-grained token with Issues (read and write).

use serde_json::{Value, json};

use super::{Ask, MOST, Tracker, iso, label_states, list, opt, txt, when};
use crate::http::Http;
use crate::{Change, Item, Login, Place, Result, State};

pub struct GitHub(Http);

impl GitHub {
    pub fn new(l: &Login) -> Self {
        let h = |s: &str| zeroize::Zeroizing::new(s.to_string());
        Self(Http::new(
            "github",
            &l.base,
            vec![
                ("Authorization", zeroize::Zeroizing::new(format!("Bearer {}", l.secret.trim()))),
                ("Accept", h("application/vnd.github+json")),
                ("X-GitHub-Api-Version", h("2026-03-10")),
            ],
        ))
    }

    fn pages(&self, path: &str, query: &[(&str, &str)], most: usize) -> Result<Vec<Value>> {
        pages(&self.0, path, query, most)
    }
}

/// Follow the pages (GitHub and GitLab number them the same way).
pub(super) fn pages(http: &Http, path: &str, query: &[(&str, &str)], most: usize) -> Result<Vec<Value>> {
    let mut all = Vec::new();
    let mut page = "1".to_string();
    loop {
        let mut q = query.to_vec();
        q.extend([("per_page", "100"), ("page", page.as_str())]);
        let a = http.send("GET", path, &q, None)?;
        all.extend(list(&a.body).iter().cloned());
        match a.next {
            Some(n) if all.len() < most && n != page => page = n,
            _ => break,
        }
    }
    all.truncate(most);
    Ok(all)
}

fn read(ask: &Ask, v: &Value) -> Item {
    let labels: Vec<String> = list(&v["labels"]).iter().map(|l| l.as_str().map_or_else(|| txt(l, "/name"), str::to_string)).filter(|l| !l.is_empty()).collect();
    let done = v["state"] == "closed";
    let (state, priority, tags) = ask.read(&labels, done);
    let n = txt(v, "/number");
    Item {
        key: format!("#{n}"),
        id: n,
        title: txt(v, "/title"),
        body: txt(v, "/body"),
        state,
        done,
        priority,
        has_priority: !ask.priorities.is_empty(),
        assignee: opt(v, "/assignee/login"),
        tags,
        url: txt(v, "/html_url"),
        made: when(&txt(v, "/created_at")),
        at: when(&txt(v, "/updated_at")),
        pull: v.get("pull_request").is_some_and(|p| !p.is_null()),
        ..Default::default()
    }
}

impl Tracker for GitHub {
    fn who(&self) -> Result<String> {
        Ok(txt(&self.0.get("/user", &[])?, "/login"))
    }

    fn places(&self) -> Result<Vec<Place>> {
        let v = self.pages("/user/repos", &[("sort", "pushed")], 1000)?;
        Ok(v.iter().filter(|r| r["archived"] != true && r["has_issues"] != false).map(|r| txt(r, "/full_name")).filter(|n| !n.is_empty()).map(|n| Place { id: n.clone(), name: n }).collect())
    }

    fn states(&self, place: &str) -> Result<Vec<State>> {
        Ok(label_states(self.pages(&format!("/repos/{place}/labels"), &[], 300)?.iter().map(|l| txt(l, "/name")).collect()))
    }

    fn items(&self, ask: &Ask) -> Result<Vec<Item>> {
        let since = ask.since.map(iso);
        let mut q = vec![("state", if since.is_some() { "all" } else { "open" }), ("sort", "updated"), ("direction", "desc")];
        if let Some(s) = &since {
            q.push(("since", s));
        }
        let v = self.pages(&format!("/repos/{}/issues", ask.place), &q, MOST)?;
        Ok(v.iter().map(|v| read(ask, v)).filter(|i| ask.pulls || !i.pull).collect())
    }

    fn item(&self, ask: &Ask, id: &str) -> Result<Item> {
        Ok(read(ask, &self.0.get(&format!("/repos/{}/issues/{id}", ask.place), &[])?))
    }

    fn change(&self, ask: &Ask, item: &Item, c: &Change) -> Result<Item> {
        let path = format!("/repos/{}/issues/{}", ask.place, item.id);
        let mut m = json!({});
        if let Some(t) = &c.title {
            m["title"] = t.as_str().into();
        }
        if let Some(b) = &c.body {
            m["body"] = b.as_str().into();
        }
        if let Some((_, to)) = &c.state {
            m["state"] = if to == "closed" { "closed" } else { "open" }.into();
        }
        let (add, gone) = ask.relabel(c);
        if !add.is_empty() || !gone.is_empty() {
            // Its labels are sent whole: those it has this very moment.
            let now = self.0.get(&path, &[])?;
            let mut l: Vec<String> = list(&now["labels"]).iter().map(|l| txt(l, "/name")).filter(|l| !gone.contains(l) && !add.contains(l)).collect();
            l.extend(add);
            m["labels"] = json!(l);
        }
        Ok(read(ask, &self.0.send("PATCH", &path, &[], Some(&m))?.body))
    }

    fn create(&self, ask: &Ask, i: &Item) -> Result<Item> {
        let (add, _) = ask.relabel(&Change { state: Some((String::new(), i.state.clone())), priority: Some(i.priority), ..Default::default() });
        let v = self.0.send("POST", &format!("/repos/{}/issues", ask.place), &[], Some(&json!({"title": i.title, "body": i.body, "labels": add})))?;
        Ok(read(ask, &v.body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_issue_is_read() {
        let ask = Ask { place: "folio/app".into(), pulls: true, labels: vec!["doing".into()], priorities: vec![], since: None };
        let v = json!({"number": 214, "title": "La búsqueda", "body": null, "state": "open", "labels": [{"name": "bug"}, {"name": "doing"}], "assignee": {"login": "ana"}, "html_url": "https://github.com/folio/app/issues/214", "created_at": "2026-12-01T10:00:00Z", "updated_at": "2026-12-26T09:00:00Z"});
        let i = read(&ask, &v);
        assert_eq!((i.key.as_str(), i.state.as_str(), i.body.as_str(), i.done, i.pull), ("#214", "label:doing", "", false, false));
        assert_eq!((i.tags, i.assignee.as_deref()), (vec!["bug".to_string()], Some("ana")));
        assert!(i.at > i.made && i.made > 0);
        assert!(read(&ask, &json!({"number": 1, "state": "closed", "pull_request": {"url": "x"}})).pull);
    }
}
