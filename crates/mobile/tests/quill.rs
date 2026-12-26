//! Quill on a phone, with the provider of the tests: no network.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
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
    fn said(&self) {}
    fn changed(&self, _: Vec<String>, _: bool) {}
    fn files(&self) {}
    fn sync(&self, _: SyncNow) {}
    fn signed_out(&self) {}
    fn invitations(&self, _: Vec<String>) {}
    fn people(&self) {}
}

#[derive(Default)]
struct Ears(Mutex<Vec<QuillTurn>>);

impl QuillEars for Ears {
    fn turn(&self, _: u32, turn: QuillTurn) {
        self.0.lock().unwrap().push(turn);
    }
}

struct Phone {
    dir: tempfile::TempDir,
    safe: Arc<Safe>,
    folio: Arc<Folio>,
    nb: Arc<Notebook>,
    ears: Arc<Ears>,
}

fn phone() -> Phone {
    let (dir, safe) = (tempfile::tempdir().unwrap(), Arc::new(Safe::default()));
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), safe.clone(), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    Phone { dir, safe, folio, nb, ears: Arc::default() }
}

impl Phone {
    fn page(&self, title: &str, text: &str) -> String {
        let p = self.nb.create_page(None, title.into()).unwrap();
        self.nb.add(p.clone(), None, "paragraph".into(), text.into(), None, "11111111-1111-4111-8111-111111111111".replace('1', &(title.len() % 10).to_string())).unwrap();
        p
    }

    fn model(&self, m: &str) {
        self.folio.quill_use("fake".into(), None, m.into(), None).unwrap();
    }

    fn chat(&self, id: Option<String>, temporary: bool) -> Arc<QuillChat> {
        self.nb.clone().quill_open(id, temporary, self.ears.clone()).unwrap()
    }
}

fn until(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn last(c: &QuillChat) -> QuillTurn {
    c.turns().pop().unwrap()
}

/// Asked and answered.
fn ask(c: &Arc<QuillChat>, q: &str, page: Option<String>) -> QuillTurn {
    assert!(c.clone().ask(q.into(), page).unwrap());
    until("it answers", || !c.answering());
    last(c)
}

#[test]
fn it_answers_with_what_the_notebook_says() {
    let p = phone();
    assert_eq!(p.folio.quill_now(), None);
    let garage = p.page("Garaje", "La puerta del garaje se abre con el mando azul");
    p.model("fake");
    let c = p.chat(None, false);
    let t = ask(&c, "¿Cómo se abre el garaje?", None);
    assert!(t.text.contains("[1]") && t.working.is_none() && t.trouble.is_none(), "{t:?}");
    assert_eq!((t.cites[0].page.as_deref(), t.cites[0].title.as_str()), (Some(garage.as_str()), "Garaje"));
    assert!(!t.left && t.went.is_some());
    // The letters came as they were written, and the end last.
    let heard = p.ears.0.lock().unwrap().clone();
    assert!(heard.iter().any(|h| h.working.is_some() && !h.text.is_empty() && h.text.len() < t.text.len()));
    assert_eq!(heard.last(), Some(&t));

    // Kept as a computer keeps it, and the same when it is opened again.
    let chats = p.nb.quill_chats().unwrap();
    assert_eq!((chats.len(), chats[0].title.as_str(), Some(&chats[0].id)), (1, "¿Cómo se abre el garaje?", c.id().as_ref()));
    let again = p.chat(c.id(), false);
    assert_eq!(again.turns(), c.turns());
    ask(&again, "¿Y el mando azul?", Some(garage));
    assert_eq!(p.nb.quill_chats().unwrap().len(), 1);
    assert_eq!(p.chat(c.id(), false).turns().len(), 2);

    p.nb.quill_rename_chat(chats[0].id.clone(), "Garaje".into()).unwrap();
    assert_eq!(p.nb.quill_chats().unwrap()[0].title, "Garaje");
    p.nb.quill_delete_chat(chats[0].id.clone()).unwrap();
    assert!(p.nb.quill_chats().unwrap().is_empty());

    // Nothing of a temporary one is kept.
    let c = p.chat(None, true);
    assert!(ask(&c, "¿Cómo se abre el garaje?", None).text.contains("[1]"));
    assert!(c.id().is_none() && p.nb.quill_chats().unwrap().is_empty());
}

#[test]
fn it_asks_before_it_changes_anything() {
    let p = phone();
    let garage = p.page("Garaje", "La puerta azul");
    let titles = || p.nb.tree().unwrap().into_iter().map(|r| r.title).collect::<Vec<_>>();
    let rule = || p.folio.quill_rules().into_iter().find(|r| r.id == "organize_pages").unwrap().may;
    p.model(&format!(r#"fake-tool:rename_page:{{"page":"{garage}","title":"Cochera"}}"#));
    let c = p.chat(None, false);

    let asked = |c: &Arc<QuillChat>| {
        assert!(c.clone().ask("Cámbiale el nombre".into(), None).unwrap());
        // One at a time.
        assert!(!c.clone().ask("Otra cosa".into(), None).unwrap());
        until("it asks", || last(c).card.is_some() || !c.answering());
        assert!(last(c).card.is_some(), "{:?}", last(c));
        last(c).card.unwrap()
    };
    let card = asked(&c);
    assert!(titles().contains(&"Garaje".to_string()), "nothing before the answer");
    assert!(card.can_always && !card.only_no && !card.forever);
    assert_eq!(card.lines.iter().map(|l| (l.mark, l.text.as_str())).collect::<Vec<_>>(), [(QuillMark::Removed, "Garaje"), (QuillMark::Added, "Cochera")]);
    c.decide(card.call, QuillAnswer::Once);
    until("it ends", || !c.answering());
    assert!(titles().contains(&"Cochera".to_string()));
    let t = last(&c);
    assert!(t.card.is_none() && t.steps[0].verdict.is_some() && t.changes.len() == 1 && t.changes[0].undoable, "{t:?}");
    assert_eq!(rule(), QuillMay::Ask);

    // Back and again, also once it is opened from what was kept.
    let same = p.chat(c.id(), false);
    assert_eq!(same.turns(), c.turns());
    same.undo(t.changes[0].id, false).unwrap();
    assert!(titles().contains(&"Garaje".to_string()) && last(&same).changes[0].undone);
    assert!(last(&p.chat(c.id(), false)).changes[0].undone);
    same.undo(t.changes[0].id, true).unwrap();
    assert!(titles().contains(&"Cochera".to_string()) && !last(&same).changes[0].undone);
    same.undo(t.changes[0].id, false).unwrap();

    // Never: not now, and not asked again.
    let card = asked(&c);
    c.decide(card.call, QuillAnswer::Never);
    until("it ends", || !c.answering());
    assert_eq!(rule(), QuillMay::Never);
    let t = ask(&c, "Cámbiale el nombre", None);
    assert!(t.card.is_none() && t.changes.is_empty() && t.steps[0].look == StepLook::Failed);
    assert!(titles().contains(&"Garaje".to_string()));

    // Stopping while it waits is not a yes.
    p.folio.set_quill_rule("organize_pages".into(), QuillMay::Ask).unwrap();
    asked(&c);
    c.stop();
    until("it stops", || !c.answering());
    assert!(last(&c).stopped && last(&c).card.is_none() && titles().contains(&"Garaje".to_string()));

    // Always.
    let card = asked(&c);
    c.decide(card.call, QuillAnswer::Always);
    until("it ends", || !c.answering());
    assert_eq!(rule(), QuillMay::Always);
    assert!(titles().contains(&"Cochera".to_string()));
    // What is deleted for ever asks every time, whatever is said.
    p.folio.set_quill_rule("delete_forever".into(), QuillMay::Always).unwrap();
    assert!(p.folio.quill_rules().iter().any(|r| r.id == "delete_forever" && r.may == QuillMay::Ask && !r.can_always));
    // How the phone looks is not Quill's.
    assert!(p.folio.quill_rules().iter().all(|r| r.id != "appearance"));
}

#[test]
fn it_remembers_what_it_is_told() {
    let p = phone();
    p.model(r#"fake-tool:save_memory:{"text":"Vive en Vigo","type":"fact","topic":"ciudad"}"#);
    let c = p.chat(None, false);
    let t = ask(&c, "Recuerda que vivo en Vigo", None);
    assert_eq!(t.steps[0].look, StepLook::Done, "{t:?}");
    // Not in a temporary one.
    let t = ask(&p.chat(None, true), "Recuerda que vivo en Vigo", None);
    assert_eq!(t.steps[0].look, StepLook::Failed);
}

#[test]
fn what_fails_says_it_and_can_be_asked_again() {
    let p = phone();
    p.model("fake-error-network");
    let c = p.chat(None, false);
    let t = ask(&c, "¿Qué tal?", None);
    let e = t.trouble.unwrap();
    assert!(!e.title.is_empty() && !e.settings);
    assert_eq!(p.chat(c.id(), false).turns()[0].trouble, last(&c).trouble);
    p.model("fake");
    assert!(c.clone().again().unwrap());
    until("it answers", || !c.answering());
    assert!(last(&c).trouble.is_none());
    // In the place of the one that failed.
    assert_eq!((c.turns().len(), p.chat(c.id(), false).turns()), (1, c.turns()));
    assert!(!c.clone().again().unwrap());
}

#[test]
fn a_key_stays_in_the_safe_and_each_notebook_says_yes() {
    let p = phone();
    let key = uniq();
    p.folio.quill_use("mistral".into(), Some("eu".into()), "mistral-small-latest".into(), Some(format!(" {key} "))).unwrap();
    assert!(p.safe.0.lock().unwrap().iter().any(|(k, v)| k.starts_with("quill/connection/") && *v == key.as_bytes()));
    let written = std::fs::read_to_string(p.dir.path().join("quill.json")).unwrap();
    assert!(written.contains("mistral-small-latest") && !written.contains(&key));
    let now = p.folio.quill_now().unwrap();
    assert!(!now.local && now.place.contains("UE"));
    assert!(p.folio.quill_providers().iter().any(|q| q.id == "mistral" && q.ready && q.regions[0].id == "eu"));

    // Nothing goes anywhere before the notebook says so.
    assert!(!p.nb.quill_allowed().unwrap());
    let c = p.chat(None, false);
    let t = ask(&c, "¿Qué tal?", None);
    assert!(t.trouble.is_some() && t.went.is_none());
    p.nb.quill_allow().unwrap();
    assert!(p.nb.quill_allowed().unwrap());

    p.folio.quill_drop("mistral".into()).unwrap();
    assert!(p.safe.0.lock().unwrap().is_empty() && p.folio.quill_now().is_none());
}

fn uniq() -> String {
    let mut b = [0u8; 12];
    getrandom::fill(&mut b).unwrap();
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// What the app does with Gemini Nano, without one.
struct Small(Mutex<Vec<NanoAsk>>, Mutex<NanoEnd>);

impl Nano for Small {
    fn limit(&self) -> u32 {
        4000
    }
    fn name(&self) -> String {
        "nano-v4".into()
    }
    fn ask(&self, ask: NanoAsk, ink: Arc<NanoInk>) -> NanoEnd {
        self.0.lock().unwrap().push(ask);
        let end = self.1.lock().unwrap().clone();
        if end == NanoEnd::Done {
            for w in ["Con el ", "mando ", "azul [1]."] {
                if !ink.more(w.into()) {
                    break;
                }
            }
        }
        end
    }
}

#[test]
fn gemini_nano_answers_in_the_phone() {
    let p = phone();
    p.page("Garaje", "La puerta del garaje se abre con el mando azul");
    p.page("Larga", &"palabras y más palabras del garaje. ".repeat(900));
    let nano = Arc::new(Small(Mutex::default(), Mutex::new(NanoEnd::Done)));
    p.folio.set_nano(nano.clone());
    p.folio.quill_use("gemini-nano".into(), None, String::new(), None).unwrap();
    assert!(p.folio.quill_now().unwrap().local && p.nb.quill_allowed().unwrap());
    let c = p.chat(None, false);
    let t = ask(&c, "¿Cómo se abre la puerta del garaje?", None);
    assert_eq!((t.text.as_str(), t.left, t.cites.len()), ("Con el mando azul [1].", false, 1), "{t:?}");
    for i in 0..6 {
        ask(&c, &format!("¿Y la puerta {i}?"), None);
    }
    {
        // All of it, with the answer, in what it takes.
        let asked = nano.0.lock().unwrap();
        for a in asked.iter() {
            let words: usize = folio_quill::budget::tokens(&a.system) + a.turns.iter().map(|t| folio_quill::budget::tokens(&t.text)).sum::<usize>();
            assert!(words + a.most as usize <= 4000, "{words} + {}", a.most);
            assert!(a.turns.last().unwrap().mine);
        }
    }
    *nano.1.lock().unwrap() = NanoEnd::Wait { why: "BUSY".into() };
    assert!(ask(&c, "¿Y ahora?", None).trouble.is_some());
}

#[test]
fn a_photograph_goes_with_its_question() {
    let p = phone();
    p.model("fake");
    assert!(p.folio.quill_now().unwrap().sees);
    let c = p.chat(None, false);
    assert!(c.clone().ask_with("¿Qué es esto?".into(), None, Some(b"\xff\xd8\xffjpeg".to_vec())).unwrap());
    until("it answers", || !c.answering());
    assert_eq!((last(&c).pictures, last(&c).trouble.is_none()), (1, true));
    // It is kept with the chat, and only that question has it.
    ask(&c, "¿Y ahora?", None);
    assert_eq!(p.chat(c.id(), false).turns().iter().map(|t| t.pictures).collect::<Vec<_>>(), [1, 0]);
}
