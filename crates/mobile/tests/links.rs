//! A board in step with GitHub, and notices to a channel, on the phone: against a small server of here.

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use folio_mobile::*;
use serde_json::{Value, json};

#[derive(Default)]
struct Keeps(Mutex<BTreeMap<String, Vec<u8>>>);

impl Vault for Keeps {
    fn get(&self, key: String) -> Option<Vec<u8>> {
        self.0.lock().unwrap().get(&key).cloned()
    }
    fn put(&self, key: String, value: Vec<u8>) -> bool {
        self.0.lock().unwrap().insert(key, value);
        true
    }
    fn delete(&self, key: String) {
        self.0.lock().unwrap().remove(&key);
    }
}

struct Quiet;

impl Certificates for Quiet {
    fn trusted(&self, _: Vec<Vec<u8>>, _: String) -> bool {
        false
    }
}

impl Listener for Quiet {
    fn settings(&self, _: Vec<Setting>) {}
    fn settings_state(&self) {}
    fn asking(&self) {}
    fn said(&self) {}
    fn changed(&self, _: Vec<String>, _: bool) {}
    fn files(&self) {}
    fn sync(&self, _: SyncNow) {}
    fn signed_out(&self) {}
    fn invitations(&self, _: Vec<String>) {}
    fn people(&self) {}
    fn moved(&self) {}
}

fn password() -> String {
    let mut b = [0u8; 12];
    getrandom::fill(&mut b).unwrap();
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A GitHub with one repository, and a channel at `/canal`.
struct Hub {
    token: String,
    issues: Mutex<Vec<Value>>,
    said: Mutex<Vec<String>>,
    clock: Mutex<u32>,
}

impl Hub {
    fn start() -> (Arc<Self>, String) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        let me = Arc::new(Self { token: password(), issues: Mutex::default(), said: Mutex::default(), clock: Mutex::default() });
        let hub = me.clone();
        std::thread::spawn(move || l.incoming().flatten().for_each(|s| hub.answer(s)));
        (me, at)
    }

    fn tick(&self) -> String {
        let mut n = self.clock.lock().unwrap();
        *n += 1;
        format!("2026-12-26T10:{:02}:{:02}Z", *n / 60, *n % 60)
    }

    fn write(&self, n: u64, what: Value) -> Value {
        let at = self.tick();
        let mut all = self.issues.lock().unwrap();
        let i = match all.iter().position(|i| i["number"] == n) {
            Some(i) => i,
            None => {
                all.push(json!({"number": n, "title": "", "body": null, "state": "open", "labels": [], "html_url": format!("https://github.com/folio/app/issues/{n}"), "created_at": at}));
                all.len() - 1
            }
        };
        for (k, v) in what.as_object().unwrap() {
            all[i][k] = if k == "labels" { v.as_array().unwrap().iter().map(|l| json!({"name": l})).collect() } else { v.clone() };
        }
        all[i]["updated_at"] = at.into();
        all[i].clone()
    }

    fn answer(&self, mut s: TcpStream) {
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut line = String::new();
        if r.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let mut words = line.split_whitespace();
        let (method, url) = (words.next().unwrap().to_string(), words.next().unwrap().to_string());
        let mut heads = BTreeMap::new();
        loop {
            let mut h = String::new();
            r.read_line(&mut h).unwrap();
            let Some((k, v)) = h.trim().split_once(':') else { break };
            heads.insert(k.to_lowercase(), v.trim().to_string());
        }
        let mut body = vec![0; heads.get("content-length").and_then(|n| n.parse().ok()).unwrap_or(0)];
        r.read_exact(&mut body).unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
        let mut say = |code: &str, v: Value| {
            let text = v.to_string();
            let _ = write!(s, "HTTP/1.1 {code}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{text}", text.len());
        };
        let path = url.split('?').next().unwrap();
        if path.starts_with("/canal") {
            self.said.lock().unwrap().push(body["text"].as_str().unwrap().into());
            return say("200 OK", json!({}));
        }
        if heads.get("authorization") != Some(&format!("Bearer {}", self.token)) {
            return say("401 Unauthorized", json!({}));
        }
        let one = path.strip_prefix("/repos/folio/app/issues/").and_then(|n| n.parse::<u64>().ok());
        match (method.as_str(), path, one) {
            (_, "/user", _) => say("200 OK", json!({"login": "ana"})),
            (_, "/user/repos", _) => say("200 OK", json!([{"full_name": "folio/app"}, {"full_name": "folio/web"}])),
            (_, "/repos/folio/app/labels", _) => say("200 OK", json!([{"name": "doing"}, {"name": "bug"}])),
            ("GET", "/repos/folio/app/issues", _) => {
                let since = url.split(['?', '&']).find_map(|q| q.strip_prefix("since=")).map(|s| s.replace("%3A", ":"));
                let all: Vec<Value> = self.issues.lock().unwrap().iter().filter(|i| since.as_ref().map_or(i["state"] == "open", |s| i["updated_at"].as_str().unwrap() >= s.as_str())).cloned().collect();
                say("200 OK", all.into())
            }
            ("POST", "/repos/folio/app/issues", _) => {
                let n = self.issues.lock().unwrap().len() as u64 + 1;
                say("201 Created", self.write(n, body))
            }
            ("PATCH", _, Some(n)) => say("200 OK", self.write(n, body)),
            ("GET", _, Some(n)) => {
                let i = self.issues.lock().unwrap().iter().find(|i| i["number"] == n).cloned();
                i.map_or_else(|| (), |i| say("200 OK", i))
            }
            _ => say("404 Not Found", json!({})),
        }
    }
}

fn phone(dir: &std::path::Path) -> (Arc<Folio>, Arc<Keeps>) {
    let vault = Arc::new(Keeps::default());
    (Folio::new(dir.to_str().unwrap().into(), "es".into(), "Pixel".into(), vault.clone(), Arc::new(Quiet), Arc::new(Quiet)).unwrap(), vault)
}

const TODAY: &str = "2026-12-26";

#[test]
fn a_board_goes_with_github() {
    let dir = tempfile::tempdir().unwrap();
    let (folio, vault) = phone(dir.path());
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Folio".into()).unwrap();
    nb.add(page.clone(), None, "kanban".into(), String::new(), None, "b".into()).unwrap();
    let (hub, at) = Hub::start();
    hub.write(1, json!({"title": "La búsqueda no encuentra acentos", "labels": ["bug"]}));
    hub.write(2, json!({"title": "Cambiar el icono", "labels": ["doing"]}));
    let desk = nb.clone().link_desk().unwrap();

    let bad = |r: Result<String, Problem>| match r.unwrap_err() {
        Problem::Other { text } => text,
        p => panic!("{p:?}"),
    };
    assert_eq!(bad(desk.connect("github".into(), None, at.clone(), String::new(), " ".into())), folio_i18n::tr("connect-field-missing"));
    assert_eq!(bad(desk.connect("github".into(), None, at.clone(), String::new(), password())), folio_i18n::tr("connect-err-key"));
    assert!(desk.home().unwrap().conns.is_empty() && vault.0.lock().unwrap().is_empty());
    let id = desk.connect("github".into(), None, at.clone(), String::new(), hub.token.clone()).unwrap();
    let c = desk.home().unwrap().conns.remove(0);
    assert_eq!((c.name.as_str(), c.service.as_str(), c.base.as_str(), c.missing), ("ana", "GitHub", at.as_str(), false));
    assert!(vault.0.lock().unwrap().values().any(|v| v == hub.token.as_bytes()));

    // «Traer tareas de…»
    let b = desk.board(page.clone(), "b".into()).unwrap();
    assert!(b.now.is_none() && !b.not_yours && b.conns[0].name == "GitHub · ana" && b.conns[0].pulls_word.is_some());
    assert_eq!(desk.places(id.clone()).unwrap().len(), 2);
    let st = desk.states(page.clone(), "b".into(), id.clone(), "folio/app".into(), vec![]).unwrap();
    assert!(st.map.iter().any(|p| p.column == "in_progress" && p.state == "label:doing"), "{st:?}");
    let to = LinkSetup { conn: id.clone(), place: LinkSpot { id: "folio/app".into(), name: "folio/app".into() }, map: st.map, pulls: false, create: true };
    assert_eq!(desk.count(to.clone()).unwrap(), 2);
    desk.link(page.clone(), "b".into(), Some(to.clone())).unwrap();
    assert_eq!(desk.look(false).unwrap(), [page.clone()]);
    let cards = || nb.kanban(page.clone(), "b".into(), TODAY.into(), None).unwrap().lanes.into_iter().flat_map(|l| l.cards.into_iter().map(move |c| (l.key.clone(), c))).collect::<Vec<_>>();
    let of = |t: &str| cards().into_iter().find(|(_, c)| c.title.contains(t)).unwrap();
    assert_eq!(cards().len(), 2);
    let (lane, icon) = of("icono");
    assert_eq!((lane.as_str(), icon.ext.as_ref().unwrap().key.as_str(), icon.ext.as_ref().unwrap().service.as_str()), ("in_progress", "#2", "GitHub"));
    let pill = desk.pill(page.clone(), "b".into()).unwrap().unwrap();
    assert!(pill.mine && !pill.bad && pill.text.starts_with("folio/app · "), "{pill:?}");

    // A new one here goes there; one moved here changes there, without waiting for its time.
    nb.kanban_act(page.clone(), "b".into(), TODAY.into(), KanbanAct::Add { lane: "todo".into(), title: "Revisar los textos".into() }, None).unwrap();
    nb.kanban_act(page.clone(), "b".into(), TODAY.into(), KanbanAct::Drop { card: icon.block.clone(), from: "in_progress".into(), to: "done".into(), index: 0 }, None).unwrap();
    desk.look(true).unwrap();
    let r = desk.sync(page.clone(), "b".into()).unwrap();
    assert!(r.ok, "{r:?}");
    let there = |n: usize| hub.issues.lock().unwrap()[n - 1].clone();
    assert_eq!(there(2)["state"], "closed");
    assert_eq!(there(3)["title"], "Revisar los textos");
    assert_eq!(of("textos").1.ext.unwrap().key, "#3");

    // Both sides at once: it is asked.
    hub.write(1, json!({"title": "Buscar con acentos"}));
    nb.task_act(page.clone(), of("acentos").1.block, TaskAct::Title { text: "Acentos en la búsqueda".into() }).unwrap();
    desk.sync(page.clone(), "b".into()).unwrap();
    let card = of("Acentos").1;
    let clash = card.ext.as_ref().unwrap().clash.clone().unwrap();
    assert_eq!((clash.here.as_str(), clash.there.as_str()), ("Acentos en la búsqueda", "Buscar con acentos"));
    desk.settle(page.clone(), "b".into(), card.block, true).unwrap();
    desk.sync(page.clone(), "b".into()).unwrap();
    assert_eq!(there(1)["title"], "Acentos en la búsqueda");
    assert!(of("Acentos").1.ext.unwrap().clash.is_none());

    // The connection goes: the board says so, and the tasks stay.
    desk.remove(id).unwrap();
    assert!(vault.0.lock().unwrap().is_empty() && !desk.pill(page.clone(), "b".into()).unwrap().unwrap().mine);
    assert!(desk.board(page.clone(), "b".into()).unwrap().not_yours && desk.look(true).unwrap().is_empty());
    desk.link(page.clone(), "b".into(), None).unwrap();
    assert!(cards().len() == 3 && cards().iter().all(|(_, c)| c.ext.is_none()) && desk.pill(page, "b".into()).unwrap().is_none());
}

#[test]
fn a_channel_is_told() {
    let dir = tempfile::tempdir().unwrap();
    let (folio, _) = phone(dir.path());
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Compra".into()).unwrap();
    let other = nb.create_page(None, "Otra".into()).unwrap();
    let task = |page: &str, title: &str| {
        let id = format!("t{title}");
        nb.add(page.into(), None, "task".into(), title.into(), None, id.clone()).unwrap();
        id
    };
    task(&page, "Vieja");
    let (hub, at) = Hub::start();
    let desk = nb.clone().link_desk().unwrap();
    assert!(desk.connect("slack".into(), None, String::new(), String::new(), "https://example.com/x".into()).is_err());
    let id = desk.connect("slack".into(), None, String::new(), String::new(), format!("{at}/canal")).unwrap();
    let said = || std::mem::take(&mut *hub.said.lock().unwrap());
    assert_eq!(said().len(), 1);
    desk.look(false).unwrap();
    assert!(said().is_empty(), "what was there is not news");
    desk.chan_event(id.clone(), "new".into(), true).unwrap();
    desk.chan_page(id.clone(), Some(page.clone())).unwrap();
    let c = desk.home().unwrap().chans.remove(0);
    assert!(c.here && !c.missing && c.scope.contains("Compra") && c.events.iter().filter(|e| e.on).count() == 3, "{c:?}");
    let milk = task(&page, "Leche");
    task(&other, "Secreta");
    desk.look(false).unwrap();
    let s = said();
    assert!(s.len() == 1 && s[0].contains("Leche") && !s[0].contains("Secreta"), "{s:?}");
    nb.set_done(page.clone(), milk, true).unwrap();
    desk.look(false).unwrap();
    assert!(said()[0].contains("Leche"));
    desk.look(false).unwrap();
    assert!(said().is_empty());
    assert_eq!(desk.chan_try(id.clone()).unwrap(), None);
    assert_eq!(said().len(), 1);
    // Failures, only if asked for, and once a day.
    desk.trouble(true).unwrap();
    assert!(said().is_empty());
    desk.chan_event(id.clone(), "trouble".into(), true).unwrap();
    desk.trouble(true).unwrap();
    desk.trouble(true).unwrap();
    assert_eq!(said().len(), 1);
    desk.remove(id).unwrap();
    assert!(desk.home().unwrap().chans.is_empty());
}
