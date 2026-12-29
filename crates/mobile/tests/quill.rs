//! Quill on a phone, with the provider of the tests: no network.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock, RwLockReadGuard};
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

#[derive(Default)]
struct Ears(Mutex<Vec<QuillTurn>>);

impl QuillEars for Ears {
    fn turn(&self, _: u32, turn: QuillTurn) {
        self.0.lock().unwrap().push(turn);
    }
}

/// What is used is counted for the whole process (a phone has one Folio): the test that looks at it goes alone.
static COUNT: RwLock<()> = RwLock::new(());

struct Phone {
    dir: tempfile::TempDir,
    safe: Arc<Safe>,
    folio: Arc<Folio>,
    nb: Arc<Notebook>,
    ears: Arc<Ears>,
    _count: Option<RwLockReadGuard<'static, ()>>,
}

fn phone() -> Phone {
    let count = COUNT.read().unwrap_or_else(|e| e.into_inner());
    Phone { _count: Some(count), ..phone_alone() }
}

/// For who holds [`COUNT`].
fn phone_alone() -> Phone {
    let (dir, safe) = (tempfile::tempdir().unwrap(), Arc::new(Safe::default()));
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), safe.clone(), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    Phone { dir, safe, folio, nb, ears: Arc::default(), _count: None }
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
fn it_asks_all_the_notebooks_when_told_to() {
    let p = phone();
    let class = p.page("Horario", "La primera clase es a las 8:30");
    let uni = p.folio.notebooks_here()[0].id.clone();
    let home = p.folio.create_notebook("Casera".into()).unwrap();
    let p = Phone { nb: home, ..p };
    p.page("Garaje", "La puerta azul");
    p.model("fake");
    let c = p.chat(None, false);
    let q = "¿A qué hora era la primera clase?";
    assert!(ask(&c, q, None).cites.iter().all(|c| c.notebook.is_none() && c.page.as_ref() != Some(&class)));
    c.wide(true);
    let t = ask(&c, q, None);
    let cite = t.cites.iter().find(|c| c.page.as_ref() == Some(&class)).expect("found in the other one");
    assert_eq!(cite.notebook, Some(QuillFar { id: uni, name: "Casa".into() }));
    assert!(t.shut.is_empty(), "{:?}", t.shut);
    // Where it was found is kept with the answer.
    assert_eq!(last(&p.chat(c.id(), false)).cites, t.cites);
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
    assert!(c.clone().ask_with("¿Qué es esto?".into(), None, Some(b"\xff\xd8\xffjpeg".to_vec()), false).unwrap());
    until("it answers", || !c.answering());
    assert_eq!((last(&c).pictures, last(&c).trouble.is_none()), (1, true));
    // It is kept with the chat, and only that question has it.
    ask(&c, "¿Y ahora?", None);
    assert_eq!(p.chat(c.id(), false).turns().iter().map(|t| t.pictures).collect::<Vec<_>>(), [1, 0]);
}

#[test]
fn a_plan_comes_first_and_then_it_is_done() {
    let p = phone();
    let garage = p.page("Garaje", "La puerta azul");
    let title = || p.nb.tree().unwrap().into_iter().any(|r| r.title == "Cochera");
    // Nothing can be changed while it thinks of it.
    p.model(&format!(r#"fake-tool:rename_page:{{"page":"{garage}","title":"Cochera"}}"#));
    let c = p.chat(None, false);
    assert!(c.clone().ask_with("Cámbiale el nombre".into(), None, None, true).unwrap());
    until("it answers", || !c.answering());
    assert!(last(&c).card.is_none() && last(&c).steps[0].look == StepLook::Failed && !title());

    p.model("fake-say:Lo haría así:\\n1. Buscar la página\\n2. Cambiarle el nombre\\n3. Avisar");
    assert!(c.clone().ask_with("Cámbiale el nombre".into(), Some(garage.clone()), None, true).unwrap());
    until("it plans", || !c.answering());
    let plan = last(&c).plan.expect("a plan");
    assert_eq!((plan.steps.len(), plan.done, plan.look), (3, 0, PlanLook::Offered));
    c.plan_drop(1, false).unwrap();
    assert_eq!(c.turns()[1].plan.as_ref().unwrap().look, PlanLook::Dropped);
    assert!(!c.clone().plan_go(1).unwrap());
    c.plan_drop(1, true).unwrap();
    c.plan_steps(1, vec!["Cambiarle el nombre".into(), " ".into(), "Avisar".into()]).unwrap();

    // Said yes to the plan, a step does not ask again. What it did not tell is not done.
    p.model(&format!(r#"fake-tool:rename_page:{{"page":"{garage}","title":"Cochera"}}|plan_step_done:{{"step":1}}"#));
    assert!(c.clone().plan_go(1).unwrap());
    until("it is done", || !c.answering());
    assert!(title() && last(&c).trouble.is_none(), "{:?}", last(&c));
    let half = c.turns()[1].plan.clone().unwrap();
    assert_eq!((half.steps.len(), half.done, half.look), (2, 1, PlanLook::Halted));
    assert_eq!(p.chat(c.id(), false).turns(), c.turns(), "kept as it is");
    p.model(r#"fake-tool:plan_step_done:{"step":1}"#);
    assert!(c.clone().plan_go(1).unwrap());
    until("it goes on", || !c.answering());
    assert_eq!(c.turns()[1].plan.as_ref().unwrap().look, PlanLook::Done);
    assert!(!c.clone().plan_go(1).unwrap());

    // Another one, with a change.
    p.model("fake-say:1. Uno\\n2. Dos");
    assert!(c.clone().ask_with("Otra cosa".into(), None, None, true).unwrap());
    until("it plans", || !c.answering());
    let at = c.turns().len() as u32 - 1;
    assert!(c.clone().plan_change(at, "Con otro orden".into()).unwrap());
    until("it plans again", || !c.answering());
    assert_eq!((c.turns()[at as usize].plan.as_ref().unwrap().look, last(&c).plan.unwrap().look), (PlanLook::Dropped, PlanLook::Offered));
}

#[test]
fn flows_are_of_the_notebook() {
    let p = phone();
    let l = p.nb.quill_flows().unwrap();
    assert!(l.len() == 3 && l.iter().all(|f| f.id.is_none()));
    let to = l.iter().find(|f| !f.words.is_empty()).unwrap();
    let said = quill_flow_filled(to.prompt.clone(), to.words.clone(), vec!["Ana".into()]);
    assert!(said.contains("Ana") && !said.contains("{{"));
    p.nb.set_quill_flow(None, "Carta a {{quién}}".into(), "Escribe a {{quién}} sobre {{qué}}".into(), true).unwrap();
    let f = p.nb.quill_flows().unwrap();
    assert_eq!((f.len(), f[0].title.as_str(), f[0].words.len()), (1, "Carta a …", 2));
    let id = f[0].id.clone().unwrap();
    p.nb.set_quill_flow(Some(id.clone()), String::new(), "Resume el día".into(), false).unwrap();
    let f = p.nb.quill_flows().unwrap();
    assert_eq!((f.len(), f[0].name.as_str(), f[0].plan), (1, "Resume el día", false));
    p.nb.delete_quill_flow(id).unwrap();
    assert!(p.nb.quill_flows().unwrap().iter().all(|f| f.id.is_none()));
}

#[test]
fn the_memory_is_seen_and_mended() {
    let p = phone();
    p.model(r#"fake-tool:save_memory:{"text":"Vive en Vigo","type":"fact","topic":"ciudad"}"#);
    let c = p.chat(None, false);
    ask(&c, "Recuerda que vivo en Vigo", None);
    p.nb.quill_memory_add("Prefiere el té".into()).unwrap();
    p.nb.quill_memory_add("  ".into()).unwrap();
    let all = p.nb.quill_memory(String::new(), None).unwrap();
    assert_eq!((all.total, all.facts.len(), all.kinds.len()), (2, 2, 2), "{all:?}");
    let vigo = all.facts.iter().find(|f| f.text.contains("Vigo")).unwrap().clone();
    assert_eq!(vigo.chat, c.id());
    let tea = all.facts.iter().find(|f| f.chat.is_none()).unwrap().id;
    p.nb.quill_memory_pin(vigo.id, true).unwrap();
    p.nb.quill_memory_edit(tea, "Prefiere el café".into()).unwrap();
    assert_eq!(p.nb.quill_memory("caf".into(), None).unwrap().facts.iter().map(|f| (f.id, f.edited)).collect::<Vec<_>>(), [(tea, true)]);
    let pinned = p.nb.quill_memory(String::new(), Some("pinned".into())).unwrap();
    assert_eq!((pinned.facts.len(), pinned.facts[0].group), (1, MemoryGroup::Pinned));
    assert_eq!(p.nb.quill_memory(String::new(), Some("manual".into())).unwrap().facts.len(), 1);
    p.nb.quill_memory_delete(vigo.id, false).unwrap();
    assert_eq!(p.nb.quill_memory(String::new(), None).unwrap().total, 1);
    p.nb.quill_memory_delete(vigo.id, true).unwrap();
    assert_eq!(p.nb.quill_memory(String::new(), None).unwrap().total, 2);
    // With nothing chosen for it here, what is seen is what the computers do.
    let l = p.nb.quill_learns().unwrap();
    assert!(l.chats && l.pages && l.meetings && l.by.is_none());
    p.nb.set_quill_learns(true, false, true).unwrap();
    assert!(!p.nb.quill_learns().unwrap().pages);
}

#[test]
fn the_web_is_off_until_it_is_chosen() {
    let p = phone();
    let w = p.folio.quill_web();
    assert!(!w.on && !w.asked && w.engine.is_none() && w.engines[0].id.is_none() && w.engines.len() > 5);
    // Off, it has nothing to look with (undecided it asks: `quill_web.rs`).
    p.folio.set_quill_web(false, None, String::new(), None).unwrap();
    p.model(r#"fake-tool:read_web:{"url":"http://127.0.0.1:9/"}"#);
    let t = ask(&p.chat(None, false), "Lee eso", None);
    assert!(t.steps.iter().all(|s| s.look != StepLook::Done) && !t.left, "{t:?}");
    let brave = w.engines.iter().find(|e| e.needs_key).unwrap();
    assert!(!brave.ready);
    p.folio.set_quill_web(true, brave.id.clone(), String::new(), None).unwrap();
    assert!(p.folio.quill_web_try().is_err(), "it has no key");
    let key = format!("{:x}", std::process::id());
    p.folio.set_quill_web(true, brave.id.clone(), String::new(), Some(key.clone())).unwrap();
    let w = p.folio.quill_web();
    assert!(w.on && w.engine == brave.id && w.engines.iter().find(|e| e.id == brave.id).unwrap().ready);
    let kept = std::fs::read_to_string(p.dir.path().join("quill.json")).unwrap();
    assert!(!kept.contains(&format!("\"{key}\"")), "the key goes only to the Keystore");
    // On, an address of the house is not read.
    let t = ask(&p.chat(None, false), "Lee eso", None);
    assert_eq!(t.steps[0].look, StepLook::Failed, "{t:?}");
}

#[test]
fn pages_go_with_a_chat() {
    let p = phone();
    let garage = p.page("Garaje", "La puerta del garaje se abre con el mando azul");
    p.model("fake");
    let c = p.chat(None, false);
    c.attach(garage.clone()).unwrap();
    c.attach(garage.clone()).unwrap();
    assert_eq!(c.pages().len(), 1);
    assert!(ask(&c, "¿Qué color?", None).trouble.is_none());
    let again = p.chat(c.id(), false);
    assert_eq!(again.pages()[0].title, "Garaje");
    again.detach(garage).unwrap();
    assert!(p.chat(c.id(), false).pages().is_empty());
}

/// Inside a page it proposes, and writes only what is accepted.
#[test]
fn it_writes_in_a_page_what_is_accepted() {
    struct Ink(Mutex<Option<WriterLook>>);
    impl WriterInk for Ink {
        fn look(&self, now: WriterLook) {
            *self.0.lock().unwrap() = Some(now);
        }
    }
    let w = phone();
    w.model("fake");
    let page = w.nb.create_page(None, "Huerto".into()).unwrap();
    let id = |n: u8| format!("00000000-0000-4000-8000-0000000000{n:02}");
    w.nb.add(page.clone(), None, "paragraph".into(), "hola  las tomateras de abril".into(), None, id(1)).unwrap();
    w.nb.add(page.clone(), Some(id(1)), "paragraph".into(), "".into(), None, id(2)).unwrap();
    let texts = || w.nb.page(page.clone()).unwrap().rows.into_iter().map(|b| b.text).filter(|t| !t.is_empty()).collect::<Vec<_>>();
    let ask = |blocks: &[u8], from, to, what| {
        let ink = Arc::new(Ink(Mutex::new(None)));
        let q = w.nb.clone().quill_write(page.clone(), blocks.iter().map(|n| id(*n)).collect(), from, to, what, ink.clone()).unwrap().expect("it is allowed");
        let wait = move || {
            for _ in 0..400 {
                if let Some(l) = ink.0.lock().unwrap().clone().filter(|l| l.state != WriterState::Working) {
                    return l;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("it never ended");
        };
        (q, wait)
    };
    // Some words of a block.
    let (q, wait) = ask(&[1], 6, 19, WriterWhat::Translate { to: "en".into() });
    let l = wait();
    assert_eq!((l.state, l.old.as_deref(), l.local), (WriterState::Done, Some("las tomateras"), true), "{l:?}");
    assert_eq!(texts(), ["hola  las tomateras de abril"], "nothing yet");
    assert!(q.accept(false).unwrap());
    assert_eq!(texts(), ["hola  [EN] las tomateras de abril"]);
    // Something new, in the empty line, and changed before it is taken.
    let (q, wait) = ask(&[2], 0, 0, WriterWhat::Write { ask: "Saca las tareas".into() });
    assert!(wait().text.starts_with("- [ ] "));
    q.clone().adjust("en inglés".into()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(wait().text.starts_with("[EN]"));
    q.clone().again().unwrap();
    wait();
    // It changed meanwhile: nothing is put.
    let (q, wait) = ask(&[1], 0, 0, WriterWhat::Improve);
    wait();
    w.nb.write_text(page.clone(), id(1), "hola  [EN] las tomateras de abril".into(), "otra cosa".into()).unwrap();
    assert!(!q.accept(false).unwrap());
    // Under it, and then the whole page, which can be undone.
    let (q, wait) = ask(&[1], 0, 0, WriterWhat::Explain);
    wait();
    assert!(q.accept(false).unwrap());
    let (q, wait) = ask(&[], 0, 0, WriterWhat::TranslatePage { to: "fr".into() });
    wait();
    assert!(q.accept(false).unwrap());
    let now = texts();
    assert_eq!((now.len(), now[1].as_str()), (3, "[FR] otra cosa"), "{now:?}");
    w.nb.undo(page.clone()).unwrap();
    assert_eq!(texts().len(), 2);
    assert!(w.nb.versions(page.clone()).unwrap().len() >= 3);
    assert!(!w.nb.writer_ideas(page).unwrap().is_empty());
}

#[test]
fn each_thing_may_have_its_model_and_what_it_uses_is_counted() {
    use folio_mobile::TaskPick;
    let _alone = COUNT.write().unwrap_or_else(|e| e.into_inner());
    let w = phone_alone();
    w.model("fake");
    let of = |id: &str| w.folio.quill_tasks().into_iter().find(|t| t.id == id).unwrap();
    assert_eq!((of("editor").pick, of("editor").now), (TaskPick::Same, of("chat").now));
    let page = w.nb.create_page(None, "Huerto".into()).unwrap();
    let ask = || w.nb.clone().quill_write(page.clone(), Vec::new(), 0, 0, WriterWhat::Write { ask: "hola".into() }, Arc::new(NoInk));
    self::ask(&w.chat(None, false), "hola", None);
    let used = w.folio.quill_usage();
    assert!(used.len() == 1 && used[0].local && used[0].today > 0 && used[0].today == used[0].month, "{used:?}");
    // Off: it says so, and the chat goes on.
    w.folio.set_quill_task("editor".into(), TaskPick::Off).unwrap();
    assert_eq!((of("editor").pick, of("editor").now), (TaskPick::Off, None));
    assert_eq!(ask().err().unwrap().to_string(), "Desactivado en Ajustes › Quill");
    assert!(w.folio.quill_now().is_some() && w.folio.quill_now_for("editor".into()).is_none());
    // Another one: this notebook has not said yes to it.
    w.folio.quill_use("mistral".into(), None, "grande".into(), Some("no-es-una-clave".into())).unwrap();
    w.folio.quill_use("fake".into(), None, "fake".into(), None).unwrap();
    let conn = w.folio.quill_conns().remove(0).id;
    assert!(w.folio.quill_options().iter().any(|o| o.provider == conn && o.model == "grande"));
    w.folio.set_quill_task("editor".into(), TaskPick::Use { provider: conn, model: "grande".into() }).unwrap();
    assert_eq!(w.folio.quill_now_for("editor".into()).unwrap().provider, "mistral");
    assert_eq!(w.folio.quill_now().unwrap().provider, "fake");
    assert!(ask().unwrap().is_none() && !w.nb.quill_allowed_for("editor".into()).unwrap());
    w.nb.quill_allow_for("editor".into()).unwrap();
    assert!(w.nb.quill_allowed_for("editor".into()).unwrap());
    // Its key is forgotten: the chat's again.
    let id = w.folio.quill_usage().into_iter().find(|u| u.name.starts_with("Mistral")).unwrap().id;
    w.folio.set_quill_limit(id, Some(2_000_000)).unwrap();
    assert_eq!(w.folio.quill_usage().into_iter().find_map(|u| u.limit), Some(2_000_000));
    w.folio.quill_drop("mistral".into()).unwrap();
    assert_eq!(of("editor").pick, TaskPick::Same);
    assert!(w.folio.quill_usage().iter().all(|u| u.limit.is_none()));
}

struct NoInk;
impl folio_mobile::WriterInk for NoInk {
    fn look(&self, _: folio_mobile::WriterLook) {}
}

struct Board(Mutex<Vec<serde_json::Value>>);

impl folio_mcp::McpHost for Board {
    fn approve_client(&self, _: &folio_mcp::ClientInfo) -> bool {
        true
    }
    fn list_tools(&self, _: &folio_mcp::ClientInfo) -> Vec<folio_mcp::ToolDescriptor> {
        ["buscar", "borrar"].map(|n| folio_mcp::ToolDescriptor { name: n.into(), title: None, description: format!("Para {n}"), input_schema: serde_json::json!({ "type": "object", "properties": { "q": { "type": "string" } } }), annotations: None }).into()
    }
    fn call_tool(&self, _: &folio_mcp::ClientInfo, name: &str, args: serde_json::Value) -> folio_mcp::ToolResult {
        self.0.lock().unwrap().push(serde_json::json!([name, args]));
        folio_mcp::ToolResult::ok("FOL-12: pintar la valla")
    }
}

/// A tool of another app, from the phone: it asks, it is used, and it is told where the words went.
#[test]
fn it_uses_the_tools_of_other_apps() {
    // The keys of the apps are of the process, as a phone has one Folio: in one of its own.
    if std::env::var_os("FOLIO_TEST_ALONE").is_none() {
        let r = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "it_uses_the_tools_of_other_apps", "--nocapture"]).env("FOLIO_TEST_ALONE", "1").status().unwrap();
        return assert!(r.success());
    }
    let p = phone();
    let board = Arc::new(Board(Mutex::default()));
    let token = folio_mcp::new_token();
    let srv = folio_mcp::McpServer::start(folio_mcp::McpConfig { port: 0, ..folio_mcp::McpConfig::new(token.clone()) }, board.clone()).unwrap();
    let app = |url: &str, value: &str| QuillAppAs { name: "Tablero".into(), url: url.into(), door: AppDoor::Header, header: "Authorization".into(), value: value.into(), client: String::new() };
    assert!(p.folio.quill_app_save(None, app("http://example.com/mcp", "")).is_err(), "only encrypted");
    let id = p.folio.quill_app_save(None, app(&srv.url(), "mal")).unwrap();
    let see = || p.nb.quill_apps().unwrap().remove(0);
    p.folio.quill_app_try(id.clone());
    assert!(see().failed && see().tools.is_empty(), "{:?}", see());
    p.folio.quill_app_save(Some(id.clone()), app(&srv.url(), &format!("Bearer {token}"))).unwrap();
    p.folio.quill_app_try(id.clone());
    let a = see();
    assert!(!a.failed && a.kept && a.tools.len() == 2 && !a.on, "{a:?}");
    let said = std::fs::read_to_string(p.dir.path().join("quill.json")).unwrap();
    assert!(!said.contains(&token), "its key is not in the settings");

    p.model(r#"fake-tool:Tablero__buscar:{"q":"valla"}"#);
    // Not used in this notebook yet.
    let c = p.chat(None, false);
    ask(&c, "¿Qué queda de la valla?", None);
    assert!(board.0.lock().unwrap().is_empty() && last(&c).card.is_none());
    p.nb.quill_app_use(id.clone(), true).unwrap();
    let asks = |c: &Arc<QuillChat>| {
        assert!(c.clone().ask("¿Qué queda de la valla?".into(), None).unwrap());
        until("it asks", || last(c).card.is_some() || !c.answering());
        last(c).card.unwrap_or_else(|| panic!("{:?}", last(c)))
    };
    let card = asks(&c);
    assert!(card.title.contains("Tablero") && card.lines[0].text.contains("valla") && board.0.lock().unwrap().is_empty(), "{card:?}");
    c.decide(card.call, QuillAnswer::Never);
    until("it ends", || !c.answering());
    assert!(board.0.lock().unwrap().is_empty() && see().tools[0].may == QuillMay::Never);
    p.folio.quill_app_tool(id.clone(), "buscar".into(), true, QuillMay::Ask).unwrap();
    let card = asks(&c);
    c.decide(card.call, QuillAnswer::Always);
    until("it ends", || !c.answering());
    assert_eq!(board.0.lock().unwrap().as_slice(), [serde_json::json!(["buscar", { "q": "valla" }])]);
    let t = last(&c);
    assert!(t.went.as_ref().is_some_and(|w| w.contains("Tablero")) && t.left && t.steps[0].verdict.is_some(), "{t:?}");
    assert_eq!(p.chat(c.id(), false).turns(), c.turns(), "and it is read back the same");
    ask(&c, "¿Y ahora?", None);
    assert_eq!(board.0.lock().unwrap().len(), 2, "always: without asking");
    p.folio.quill_app_remove(id).unwrap();
    assert!(p.nb.quill_apps().unwrap().is_empty() && !p.safe.0.lock().unwrap().values().any(|v| String::from_utf8_lossy(v).contains(&token)));
}

#[test]
fn a_provider_may_have_several_keys() {
    let p = phone();
    let key = folio_mcp::new_token;
    let (home, work) = (key(), key());
    p.folio.quill_connect("mistral".into(), "Casa".into(), None, "uno".into(), home.clone()).unwrap();
    p.folio.quill_connect("mistral".into(), "".into(), None, "dos".into(), work.clone()).unwrap();
    let see = || p.folio.quill_conns();
    let of = |name: &str| see().into_iter().find(|c| c.name == name).unwrap();
    assert_eq!((see().len(), of("Casa").model.as_str(), of("Mistral AI").model.as_str()), (2, "uno", "dos"));
    assert!(of("Mistral AI").now && !of("Casa").now && see().iter().all(|c| c.ready));
    assert_eq!(p.folio.quill_now().unwrap().model, "dos");
    // One for each thing.
    let home_id = of("Casa").id;
    assert!(p.folio.quill_options().iter().any(|o| o.provider == home_id && o.model == "uno"));
    let task = p.folio.quill_tasks()[1].id.clone();
    p.folio.set_quill_task(task.clone(), TaskPick::Use { provider: home_id.clone(), model: "uno".into() }).unwrap();
    assert!(matches!(p.folio.quill_tasks().into_iter().find(|t| t.id == task).unwrap().pick, TaskPick::Use { provider, .. } if provider == home_id));
    p.folio.quill_use(home_id.clone(), None, "tres".into(), None).unwrap();
    assert!(of("Casa").now && of("Casa").model == "tres" && of("Mistral AI").model == "dos");
    p.folio.set_quill_level(home_id.clone(), 0).unwrap();
    p.folio.quill_conn_rename(home_id.clone(), "Familia".into()).unwrap();
    // Forgetting one leaves the other, with its key.
    p.folio.quill_drop(of("Mistral AI").id).unwrap();
    assert!(of("Familia").now && of("Familia").ready && see().len() == 1);
    let kept: Vec<Vec<u8>> = p.safe.0.lock().unwrap().values().cloned().collect();
    assert!(kept.contains(&home.into_bytes()) && !kept.contains(&work.into_bytes()));
}

#[test]
fn a_person_is_asked_about_once() {
    let p = phone();
    assert!(p.folio.quill_reach().is_empty() && p.folio.quill_reach_of("Ana".into()).is_none());
    let ana = QuillReach { name: "Ana López".into(), number: Some("+34 600 000 000".into()), via: Via::WhatsApp };
    p.folio.set_quill_reach(ana.clone()).unwrap();
    assert_eq!(p.folio.quill_reach_of("ana lopez".into()), Some(ana.clone()));
    p.folio.set_quill_reach(QuillReach { via: Via::Telegram, ..ana.clone() }).unwrap();
    assert_eq!(p.folio.quill_reach().len(), 1);
    assert!(p.folio.set_quill_reach(QuillReach { name: " ".into(), ..ana.clone() }).is_err());
    // It is there the next time the app opens.
    let (safe, dir) = (p.safe.clone(), p.dir.path().to_str().unwrap().to_string());
    let Phone { dir: _kept, folio, nb, .. } = p;
    drop((folio, nb));
    let again = Folio::new(dir, "es".into(), "Pixel".into(), safe, Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    assert_eq!(again.quill_reach(), [QuillReach { via: Via::Telegram, ..ana }]);
    again.forget_quill_reach("Ana López".into()).unwrap();
    assert!(again.quill_reach_of("Ana López".into()).is_none());
}

#[test]
fn the_city_is_only_a_name_and_is_not_kept() {
    let p = phone();
    assert_eq!(p.folio.quill_city(), None);
    p.folio.set_quill_city(Some(" Valencia ".into()));
    assert_eq!(p.folio.quill_city().as_deref(), Some("Valencia"));
    p.folio.set_quill_city(Some(String::new()));
    assert_eq!(p.folio.quill_city().as_deref(), Some(""), "she would rather not say");
    let near = city_near(39.47, -0.38).unwrap();
    assert_eq!(near.name, "Valencia");
    assert!(city_near(0.0, -140.0).is_none(), "in the middle of the sea");
    assert!(!std::fs::read_to_string(p.dir.path().join("quill.json")).unwrap_or_default().contains("Valencia"));
}

#[test]
fn it_learns_only_with_what_is_chosen_for_it() {
    let p = phone();
    let now = folio_quill::learning::Timing { chat_idle_ms: 0, page_idle_ms: 0, meeting_settle_ms: 0, ..folio_quill::learning::Timing::CLOUD };
    p.page("Faro", "El proyecto Faro lo lleva Lucía desde el mes de marzo.");
    p.model("fake-say:hola");
    let known = || p.nb.quill_memory(String::new(), None).unwrap().facts;
    assert!(p.nb.quill_learns().unwrap().by.is_none(), "it does not follow the chat");
    assert_eq!((p.nb.learn_with(&now), known().len()), (0, 0));

    let says = r#"fake-say:[{"op":"add","text":"Lucía lleva el proyecto Faro.","type":"fact","topic":"faro"}]"#;
    let pick = TaskPick::Use { provider: "fake".into(), model: says.into() };
    p.folio.set_quill_task("memory".into(), pick.clone()).unwrap();
    assert_eq!(p.folio.quill_tasks().into_iter().find(|t| t.id == "memory").unwrap().pick, pick);
    assert!(p.nb.quill_learns().unwrap().by.is_some());
    p.nb.set_quill_learns(true, false, true).unwrap();
    assert_eq!(p.nb.learn_with(&now), 0, "notes are off");
    p.nb.set_quill_learns(true, true, true).unwrap();
    assert_eq!(p.nb.quill_learn(false), 0, "it was written just now");
    assert_eq!(p.nb.learn_with(&now), 1);
    assert_eq!(known()[0].text, "Lucía lleva el proyecto Faro.");
    assert_eq!(p.nb.learn_with(&now), 0, "the same is not sent twice");

    // What fails says why and waits.
    p.folio.set_quill_task("memory".into(), TaskPick::Use { provider: "fake".into(), model: "fake-error-auth".into() }).unwrap();
    p.page("Reuniones", "Lucía prefiere las reuniones por la mañana.");
    assert_eq!(p.nb.learn_with(&now), 0);
    assert!(p.nb.quill_learns().unwrap().trouble.is_some());

    p.folio.set_quill_task("memory".into(), TaskPick::Same).unwrap();
    assert!(p.nb.quill_learns().unwrap().by.is_none());
}

/// A provider of the cloud learns only in the notebooks that said yes to it.
#[test]
fn each_notebook_says_what_it_learns_from() {
    let p = phone();
    let key = uniq();
    p.folio.quill_use("mistral".into(), None, "small".into(), Some(key)).unwrap();
    p.folio.set_quill_task("memory".into(), TaskPick::Use { provider: "mistral".into(), model: "small".into() }).unwrap();
    let l = p.nb.quill_learns().unwrap();
    assert!(!l.chats && !l.pages && !l.meetings && l.by.is_some_and(|b| b.provider == "mistral"));
    p.nb.set_quill_learns(true, false, false).unwrap();
    let l = p.nb.quill_learns().unwrap();
    assert!(l.chats && !l.pages && !l.meetings);
    assert!(p.nb.quill_allowed_for("memory".into()).unwrap());
}
