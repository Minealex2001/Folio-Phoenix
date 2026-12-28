//! Quill and the internet on a phone: a search engine of this computer plays the web, so nothing goes out of it.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use folio_mobile::*;

#[derive(Default)]
struct Safe(Mutex<HashMap<String, Vec<u8>>>);

impl Vault for Safe {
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
    fn settings(&self, _: Vec<folio_mobile::Setting>) {}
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

impl QuillEars for Quiet {
    fn turn(&self, _: u32, _: QuillTurn) {}
}

struct Phone {
    dir: tempfile::TempDir,
    folio: Arc<Folio>,
    nb: Arc<Notebook>,
}

fn phone() -> Phone {
    static HERE: Once = Once::new();
    HERE.call_once(|| {
        // SAFETY: every test of this file starts here, and nothing reads them before.
        unsafe {
            std::env::set_var("FOLIO_WEB_TEST_ALLOW_LOCAL", "1");
            std::env::set_var("FOLIO_QUILL_FAKE_NATIVE_SEARCH", "1");
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Safe::default()), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    Phone { dir, folio, nb }
}

impl Phone {
    fn chat(&self) -> Arc<QuillChat> {
        self.nb.clone().quill_open(None, false, Arc::new(Quiet)).unwrap()
    }

    fn model(&self, m: &str) {
        self.folio.quill_use("fake".into(), None, m.into(), None).unwrap();
    }

    /// The model calls this, then answers with what it found.
    fn searching(&self, args: &str) {
        self.model(&format!("fake-tool:web_search:{args}"));
    }
}

fn until<T>(what: &str, f: impl Fn() -> Option<T>) -> T {
    let t = Instant::now();
    loop {
        if let Some(x) = f() {
            return x;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn last(c: &QuillChat) -> QuillTurn {
    c.turns().pop().unwrap()
}

fn end(c: &QuillChat) -> QuillTurn {
    until("it answers", || (!c.answering()).then(|| last(c)))
}

/// Asked, up to its card.
fn card(c: &Arc<QuillChat>, q: &str) -> QuillCard {
    assert!(c.clone().ask(q.into(), None).unwrap());
    until("it asks", || {
        let t = last(c);
        assert!(t.card.is_some() || c.answering(), "it ended without asking: {t:?}");
        t.card
    })
}

/// Asked and answered, with no card.
fn ask(c: &Arc<QuillChat>, q: &str) -> QuillTurn {
    assert!(c.clone().ask(q.into(), None).unwrap());
    until("it answers", || {
        let t = last(c);
        assert!(t.card.is_none(), "it asked: {t:?}");
        (!c.answering()).then_some(t)
    })
}

/// A SearXNG with a library, and what it was asked for.
fn engine() -> (String, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let (at, asked) = (format!("http://{}", l.local_addr().unwrap()), Arc::new(Mutex::new(Vec::new())));
    let to = asked.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let (mut first, mut line) = (String::new(), String::new());
            r.read_line(&mut first).unwrap();
            while r.read_line(&mut line).unwrap_or(0) > 2 {
                line.clear();
            }
            let q = first.split(['?', '&', ' ']).find_map(|p| p.strip_prefix("q=")).unwrap_or_default().replace(['+'], " ").replace("%20", " ");
            to.lock().unwrap().push(q);
            let body = r#"{"results":[{"title":"Biblioteca","url":"https://biblioteca.example/horario","content":"La biblioteca cierra hoy a las 20:30"}]}"#;
            write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    (at, asked)
}

#[test]
fn the_first_time_it_asks_and_goes_on_with_the_same_question() {
    let p = phone();
    p.searching(r#"{"query":"horario biblioteca"}"#);
    let c = p.chat();
    let k = card(&c, "¿A qué hora cierra la biblioteca?");
    assert_eq!((k.web, k.can_always, k.only_no, k.needs_place), (true, false, true, false));
    assert_eq!((k.lines[0].text.as_str(), k.title.as_str()), ("horario biblioteca", "¿Busco en internet?"));
    assert!(!k.into.is_empty(), "it says who will be asked");
    assert!(!p.folio.quill_web().on);
    c.decide(k.call, QuillAnswer::Once);
    let t = end(&c);
    assert_eq!((t.steps.len(), t.steps[0].look, t.steps[0].kind.as_str()), (1, StepLook::Done, "web-search"), "{t:?}");
    // Its own search, that this provider has.
    let w = p.folio.quill_web();
    assert!(w.on && w.asked && w.engine.as_deref() == Some("provider"), "{w:?}");
    // It is kept: another chat does not ask, nor the next time the app opens.
    assert!(std::fs::read_to_string(p.dir.path().join("quill.json")).unwrap().contains("\"asked\":true"));
    ask(&p.chat(), "¿Y mañana?");
}

/// Allowed with a provider that searches by itself: the next question uses that search, and one with a model that has
/// none asks before the search goes to somebody else.
#[test]
fn after_allowing_the_next_question_can_search_too() {
    let p = phone();
    p.searching(r#"{"query":"horario biblioteca"}"#);
    let c = p.chat();
    let k = card(&c, "¿A qué hora cierra la biblioteca?");
    c.decide(k.call, QuillAnswer::Once);
    assert_eq!(end(&c).steps[0].look, StepLook::Done);
    let t = ask(&c, "¿Y mañana?");
    assert!(t.steps.iter().all(|s| s.look != StepLook::Failed) && t.left && !t.cites.is_empty(), "{t:?}");

    let n = nano(&p, "SEARCH: horario biblioteca");
    let k = card(&c, "¿Y el sábado?");
    assert!(k.into == "Búsqueda básica", "{k:?}");
    c.decide(k.call, QuillAnswer::Never);
    assert!(end(&c).steps.iter().all(|s| s.look != StepLook::Done) && !n.1.lock().unwrap().is_empty());
    assert_eq!(p.folio.quill_web().engine.as_deref(), Some("provider"));
}

#[test]
fn not_now_is_only_for_that_question() {
    let p = phone();
    p.searching(r#"{"query":"horario"}|web_search:{"query":"otra cosa"}"#);
    let c = p.chat();
    for _ in 0..2 {
        let k = card(&c, "¿A qué hora cierra?");
        c.decide(k.call, QuillAnswer::Never);
        // The second search of the same question does not ask again.
        let t = until("it answers", || {
            let t = last(&c);
            assert!(t.card.is_none());
            (!c.answering()).then_some(t)
        });
        assert!(t.steps.iter().all(|s| s.look == StepLook::Failed) && t.steps.len() == 2 && !t.left, "{t:?}");
        let w = p.folio.quill_web();
        assert!(!w.on && !w.asked, "it stays undecided, and is asked in the next one");
    }
    // Turned off in the settings, it is off: neither card nor search.
    p.folio.set_quill_web(false, None, String::new(), None).unwrap();
    let t = ask(&c, "¿Y ahora?");
    assert!(t.steps.iter().all(|s| s.look != StepLook::Done), "{t:?}");
}

#[test]
fn the_engine_and_the_city_said_on_the_card_are_the_ones_used() {
    let (at, asked) = engine();
    let p = phone();
    p.searching(r#"{"query":"horario biblioteca","needs_place":true}"#);
    let c = p.chat();
    let k = card(&c, "¿A qué hora cierra la biblioteca?");
    assert!(k.needs_place && asked.lock().unwrap().is_empty());
    p.folio.set_quill_web(true, Some("searxng".into()), at.clone(), None).unwrap();
    p.folio.set_quill_city(Some("Valencia".into()));
    c.decide(k.call, QuillAnswer::Once);
    let t = end(&c);
    assert_eq!(p.folio.quill_web().engine.as_deref(), Some("searxng"), "not written over");
    assert_eq!(*asked.lock().unwrap(), ["horario biblioteca Valencia"]);
    assert!(t.text.contains("[1]") && t.cites[0].title == "Biblioteca" && t.left, "{t:?}");
    // The same a moment later is not sent again; and with the city known nobody is asked for it.
    let t = ask(&p.chat(), "¿A qué hora cierra la biblioteca?");
    assert_eq!((asked.lock().unwrap().len(), t.steps[0].look), (1, StepLook::Done));
    // The person would rather not say it: without a place.
    p.folio.set_quill_city(Some(String::new()));
    ask(&p.chat(), "¿A qué hora cierra la biblioteca?");
    assert_eq!(asked.lock().unwrap().last().map(String::as_str), Some("horario biblioteca"));
    // Nobody has said it: the model is told to ask, and nothing goes out.
    p.folio.set_quill_city(None);
    let t = ask(&p.chat(), "¿A qué hora cierra la biblioteca?");
    assert_eq!((asked.lock().unwrap().len(), t.steps[0].look), (2, StepLook::Failed), "{t:?}");
}

/// Gemini Nano: `0`, what it says when it is asked whether to search.
struct Small(&'static str, Mutex<Vec<NanoAsk>>);

impl Nano for Small {
    fn limit(&self) -> u32 {
        4000
    }
    fn name(&self) -> String {
        "nano-v4".into()
    }
    fn ask(&self, ask: NanoAsk, ink: Arc<NanoInk>) -> NanoEnd {
        let deciding = ask.system.contains("needs an internet search");
        self.1.lock().unwrap().push(ask);
        ink.more(if deciding { self.0.into() } else { "Cierra a las 20:30 [1].".into() });
        NanoEnd::Done
    }
}

fn nano(p: &Phone, says: &'static str) -> Arc<Small> {
    let n = Arc::new(Small(says, Mutex::default()));
    p.folio.set_nano(n.clone());
    p.folio.quill_use("gemini-nano".into(), None, String::new(), None).unwrap();
    n
}

#[test]
fn gemini_nano_searches_once_and_cites() {
    let (at, asked) = engine();
    let p = phone();
    let n = nano(&p, "PLACE: horario biblioteca municipal");
    let c = p.chat();
    let k = card(&c, "¿A qué hora cierra la biblioteca?");
    assert!(k.web && k.needs_place);
    p.folio.set_quill_web(true, Some("searxng".into()), at, None).unwrap();
    p.folio.set_quill_city(Some("Valencia".into()));
    c.decide(k.call, QuillAnswer::Once);
    let t = end(&c);
    assert_eq!(*asked.lock().unwrap(), ["horario biblioteca municipal Valencia"]);
    assert_eq!((t.text.as_str(), t.cites.len(), t.cites[0].title.as_str()), ("Cierra a las 20:30 [1].", 1, "Biblioteca"), "{t:?}");
    assert!(t.left && t.steps[0].kind == "web-search" && t.steps[0].look == StepLook::Done);
    let said = n.1.lock().unwrap();
    assert_eq!(said.len(), 2);
    let all = |a: &NanoAsk| folio_quill::budget::tokens(&a.system) + a.turns.iter().map(|t| folio_quill::budget::tokens(&t.text)).sum::<usize>() + a.most as usize;
    assert!(said.iter().all(|a| all(a) <= 4000) && said[1].turns.last().unwrap().text.contains("kind=\"web\""));
}

#[test]
fn gemini_nano_does_not_search_for_nothing() {
    let (at, asked) = engine();
    let p = phone();
    let n = nano(&p, "NO");
    // What needs nothing asks for nothing.
    ask(&p.chat(), "Hola");
    assert!(!p.folio.quill_web().asked);
    p.folio.set_quill_web(true, Some("searxng".into()), at, None).unwrap();
    ask(&p.chat(), "Hola");
    assert_eq!(n.1.lock().unwrap().len(), 4);
    // Off, it is not even asked.
    p.folio.set_quill_web(false, None, String::new(), None).unwrap();
    ask(&p.chat(), "Hola");
    assert!(n.1.lock().unwrap().len() == 5 && asked.lock().unwrap().is_empty());
}

#[test]
fn gemini_nano_without_permission_answers_with_what_it_has() {
    let p = phone();
    nano(&p, "SEARCH: precio de la luz");
    let c = p.chat();
    let k = card(&c, "¿Cuánto cuesta la luz?");
    assert!(!k.needs_place);
    c.decide(k.call, QuillAnswer::Never);
    let t = end(&c);
    assert!(!t.left && t.trouble.is_none() && t.cites.is_empty() && !p.folio.quill_web().asked, "{t:?}");
}

/// What was heard after «Oye Quill» does not go to the internet by itself, not even where that is allowed.
#[test]
fn what_was_heard_asks_even_when_it_is_allowed() {
    let (at, asked) = engine();
    let p = phone();
    p.folio.set_quill_web(true, Some("searxng".into()), at, None).unwrap();
    let heard = |c: &Arc<QuillChat>, q: &str| {
        assert!(c.clone().ask_heard(q.into()).unwrap());
        until("it asks", || last(c).card)
    };
    p.searching(r#"{"query":"horario"}|web_search:{"query":"otra cosa"}"#);
    let c = p.chat();
    let k = heard(&c, "¿A qué hora cierra?");
    assert!(k.web && k.into == "SearXNG" && asked.lock().unwrap().is_empty(), "{k:?}");
    c.decide(k.call, QuillAnswer::Never);
    let t = end(&c);
    assert!(t.steps.len() == 2 && t.steps.iter().all(|s| s.look == StepLook::Failed) && !t.left, "{t:?}");
    assert!(asked.lock().unwrap().is_empty(), "nor the second time");
    // With a yes, the whole question; and what is allowed in the settings stays as it was.
    let k = heard(&c, "¿A qué hora cierra?");
    c.decide(k.call, QuillAnswer::Once);
    assert!(end(&c).steps.iter().all(|s| s.look == StepLook::Done));
    assert_eq!(*asked.lock().unwrap(), ["horario", "otra cosa"]);
    assert_eq!(p.folio.quill_web().engine.as_deref(), Some("searxng"));
    // Asked by hand, as always.
    ask(&c, "¿Y mañana?");

    // The same with Gemini Nano, that searches before answering.
    nano(&p, "SEARCH: precio de la luz");
    let c = p.chat();
    let k = heard(&c, "¿Cuánto cuesta la luz?");
    c.decide(k.call, QuillAnswer::Never);
    assert!(!end(&c).left && asked.lock().unwrap().len() == 2);
    let k = heard(&c, "¿Cuánto cuesta la luz?");
    c.decide(k.call, QuillAnswer::Once);
    assert!(end(&c).left && asked.lock().unwrap().len() == 3);
}
