//! What the app does, with the calls it makes, against a real server: two phones of one person.

use std::collections::HashMap;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use folio_mobile::{Certificates, Folio, Leaving, Listener, Next, Notebook, Problem, Setting, SyncLook, SyncNow, Vault};

#[derive(Default)]
struct Memory(Mutex<HashMap<String, Vec<u8>>>);

impl Vault for Memory {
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

struct Nobody;

impl Certificates for Nobody {
    fn trusted(&self, _: Vec<Vec<u8>>, _: String) -> bool {
        false
    }
}

#[derive(Default)]
struct Ears(Mutex<Vec<String>>, Mutex<Vec<String>>, Mutex<HashMap<String, String>>, std::sync::atomic::AtomicBool);

impl Listener for Ears {
    fn changed(&self, pages: Vec<String>, _: bool) {
        self.0.lock().unwrap().extend(pages);
    }
    fn files(&self) {}
    fn sync(&self, _: SyncNow) {}
    fn signed_out(&self) {}
    fn invitations(&self, said: Vec<String>) {
        self.1.lock().unwrap().extend(said);
    }
    fn people(&self) {}
    fn moved(&self) {}
    fn settings(&self, came: Vec<Setting>) {
        self.2.lock().unwrap().extend(came.into_iter().map(|s| (s.key, s.value)));
    }
    fn settings_state(&self) {}
    fn asking(&self) {
        self.3.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    fn said(&self) {}
}

struct Phone {
    dir: tempfile::TempDir,
    vault: Arc<Memory>,
    ears: Arc<Ears>,
    folio: Arc<Folio>,
    /// Of the account, if [`with_account`] made it.
    password: String,
}

impl Phone {
    fn new(name: &str) -> Phone {
        let (dir, vault, ears) = (tempfile::tempdir().unwrap(), Arc::new(Memory::default()), Arc::new(Ears::default()));
        let folio = Folio::new(dir.path().to_str().unwrap().into(), "es-ES".into(), name.into(), vault.clone(), Arc::new(Nobody), ears.clone()).unwrap();
        Phone { dir, vault, ears, folio, password: String::new() }
    }

    /// The app closed by the system and opened again.
    fn again(self) -> Phone {
        let Phone { dir, vault, ears, folio, .. } = self;
        folio.close_notebook();
        drop(folio);
        let folio = Folio::new(dir.path().to_str().unwrap().into(), "es-ES".into(), "x".into(), vault.clone(), Arc::new(Nobody), ears.clone()).unwrap();
        Phone { dir, vault, ears, folio, password: String::new() }
    }
}

struct Server(Child, String);

impl Server {
    /// The program of the workspace, started like a developer does (docs/FOLIO_CLOUD_DESARROLLO.md).
    fn start(dir: &std::path::Path, listen: &str) -> Server {
        use std::io::BufRead as _;
        let mut child = Command::new(program())
            .args(["--dev", "--listen", listen, "--data-dir"])
            .arg(dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let at = loop {
            if let Some(a) = lines.next().unwrap().unwrap().strip_prefix("listening on ") {
                break a.trim().to_string();
            }
        };
        std::thread::spawn(move || for _ in lines {});
        Server(child, format!("http://{at}"))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `folio-cloud`, in the folder these tests are built in. Cargo builds it with its own tests: `cargo build -p folio-cloud`.
fn program() -> std::path::PathBuf {
    let name = format!("folio-cloud{}", std::env::consts::EXE_SUFFIX);
    let me = std::env::current_exe().unwrap();
    me.ancestors().map(|d| d.join(&name)).find(|p| p.is_file()).expect("build it first: cargo build -p folio-cloud")
}

fn code(base: &str, email: &str) -> String {
    tokio::runtime::Runtime::new().unwrap().block_on(folio_sync::dev::last_code(base, email)).unwrap()
}

fn wait(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(40), "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn texts(n: &Notebook, page: &str) -> Vec<String> {
    n.page(page.into()).map(|v| v.rows.into_iter().map(|r| r.text).collect()).unwrap_or_default()
}

fn id() -> String {
    folio_cloud_proto::Uuid::new_v4().to_string()
}

#[test]
fn an_account_a_notebook_and_another_phone() {
    let data = tempfile::tempdir().unwrap();
    let srv = Server::start(data.path(), "127.0.0.1:0");
    let base = srv.1.clone();
    let mut random = [0u8; 12];
    getrandom::fill(&mut random).unwrap();
    let password: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let mail = "ana@example.com".to_string();

    // The first phone starts with no account, writes, and then makes one.
    let one = Phone::new("Uno");
    assert_eq!(one.folio.resume().unwrap(), None);
    assert!(one.folio.open_last().unwrap().is_none());
    let nb = one.folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Compra".into()).unwrap();
    let first = nb.page(page.clone()).unwrap().rows[0].id.clone();
    nb.write_text(page.clone(), first.clone(), String::new(), "leche".into()).unwrap();
    assert_eq!(one.folio.state().look, SyncLook::Local);

    let found = one.folio.find_server(base.clone()).unwrap();
    assert_eq!(found.confirm, None);
    one.folio.send_code(found.base.clone(), mail.clone()).unwrap();
    assert!(matches!(one.folio.check_code(base.clone(), mail.clone(), "000000".into()), Err(Problem::WrongSecret { .. })));
    assert_eq!(one.folio.check_code(base.clone(), mail.clone(), code(&base, &mail)).unwrap(), Next::Create);
    let key = one.folio.new_recovery_key();
    one.folio.create_account(password.clone(), key.clone()).unwrap();
    assert_eq!(one.folio.email().as_deref(), Some(mail.as_str()));
    wait("the notebook goes up", || one.folio.state().look == SyncLook::Done);

    // The second signs in, and brings it.
    let two = Phone::new("Dos");
    two.folio.send_code(base.clone(), mail.clone()).unwrap();
    assert_eq!(two.folio.check_code(base.clone(), mail.clone(), code(&base, &mail)).unwrap(), Next::Unlock);
    assert!(matches!(two.folio.unlock("not it at all".into(), false), Err(Problem::WrongSecret { .. })));
    two.folio.unlock(key, true).unwrap();
    let list = two.folio.notebooks();
    assert_eq!(list.len(), 1);
    assert!(!list[0].here && list[0].name == "Casa");
    let there = two.folio.join(list[0].id.clone(), None).unwrap();
    wait("the page comes", || texts(&there, &page) == ["leche"]);

    // Both write in the same line at the same time: neither is lost.
    two.folio.online(false);
    nb.write_text(page.clone(), first.clone(), "leche".into(), "leche entera".into()).unwrap();
    there.write_text(page.clone(), first.clone(), "leche".into(), "2 leche".into()).unwrap();
    two.folio.online(true);
    for n in [&nb, &there] {
        wait("both", || texts(n, &page) == ["2 leche entera"]);
    }
    assert!(one.ears.0.lock().unwrap().contains(&page), "the screen is told");

    // Enter, a task, and Backspace.
    let (next, task) = (id(), id());
    there.split(page.clone(), first.clone(), "2 leche entera".into(), "2 leche".into(), " entera".into(), next.clone()).unwrap();
    there.add(page.clone(), None, "task".into(), "Pan".into(), Some("2026-12-24".into()), task.clone()).unwrap();
    wait("three lines", || texts(&nb, &page) == ["2 leche", " entera", "Pan"]);
    assert_eq!(nb.tasks(false, "2026-12-24".into()).unwrap().len(), 1);
    nb.set_done(page.clone(), task.clone(), true).unwrap();
    wait("done there too", || there.tasks(true, "2026-12-24".into()).unwrap().len() == 1);
    let spot = nb.back(page.clone(), next, " entera".into()).unwrap();
    assert_eq!((spot.block, spot.cursor), (first, 7));
    wait("together again", || texts(&there, &page) == ["2 leche entera", "Pan"]);
    assert_eq!(there.search("entera".into()).unwrap()[0].page, page);

    // What the phone tells of: a task at a time, not one with only its day, nor one of yesterday.
    for (text, due) in [("Regar", "2026-12-24T18:30"), ("Barrer", "2026-12-24"), ("Tarde", "2026-12-23T10:00")] {
        nb.add(page.clone(), None, "task".into(), text.into(), Some(due.into()), id()).unwrap();
    }
    wait("the tasks come", || there.reminders("2026-12-24".into()).unwrap().len() == 1);
    let told = there.reminders("2026-12-24".into()).unwrap().remove(0);
    assert_eq!((told.text.as_str(), told.day.as_str(), told.minute), ("Regar", "2026-12-24", 18 * 60 + 30));
    assert!(there.tasks(false, "2026-12-24".into()).unwrap().iter().any(|t| t.text == "Regar" && t.minute == Some(1110)));
    for t in there.tasks(false, "2026-12-24".into()).unwrap() {
        there.delete_block(page.clone(), t.block).unwrap();
    }
    wait("and go", || nb.reminders("2026-12-24".into()).unwrap().is_empty());

    // Closed and opened with no server: everything is there, and goes up when it is back.
    let at = base.strip_prefix("http://").unwrap().to_string();
    drop(srv);
    let two = two.again();
    assert_eq!(two.folio.resume().unwrap().as_deref(), Some(mail.as_str()));
    let there = two.folio.open_last().unwrap().expect("the last one opens");
    assert_eq!(texts(&there, &page), ["2 leche entera", "Pan"]);
    let offline = there.create_page(None, "Sin conexión".into()).unwrap();
    wait("it says so", || two.folio.state().look == SyncLook::Offline);
    let _srv = Server::start(data.path(), &at);
    one.folio.online(true);
    two.folio.online(true);
    wait("what was written offline", || nb.tree().unwrap().iter().any(|p| p.id == offline && p.title == "Sin conexión"));

    // Signed out, the notebook stays.
    two.folio.sign_out().unwrap();
    assert_eq!(two.folio.email(), None);
    assert_eq!(texts(&there, &page), ["2 leche entera", "Pan"]);
    let two = two.again();
    assert_eq!(two.folio.resume().unwrap(), None);

    // The account is deleted from the phone; the notebook stays, and whoever comes back in time keeps the account.
    assert_eq!(one.folio.leaving().unwrap(), Leaving { own: 1, shared: vec![], away: vec![] });
    assert!(matches!(one.folio.delete_account("otra distinta".into()), Err(Problem::WrongSecret { .. })));
    assert!(one.folio.email().is_some());
    assert!(one.folio.delete_account(password.clone()).unwrap() > 0);
    assert_eq!(one.folio.email(), None);
    assert!(nb.tree().unwrap().iter().any(|p| p.id == page));
    one.folio.send_code(base.clone(), mail.clone()).unwrap();
    assert_eq!(one.folio.check_code(base.clone(), mail.clone(), code(&base, &mail)).unwrap(), Next::Unlock);
    assert!(matches!(one.folio.unlock(password.clone(), false), Err(Problem::Deleting { .. })));
    one.folio.keep_account().unwrap();
    one.folio.unlock(password.clone(), false).unwrap();
    assert_eq!(one.folio.email().as_deref(), Some(mail.as_str()));
}

#[test]
fn a_server_that_is_not_there() {
    let p = Phone::new("Uno");
    for a in ["", "http://127.0.0.1:1", "no es una dirección"] {
        assert!(p.folio.find_server(a.into()).is_err(), "{a}");
    }
}

#[test]
fn what_a_page_has_and_undoing() {
    let one = Phone::new("Uno");
    let nb = one.folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Viaje".into()).unwrap();
    let first = nb.page(page.clone()).unwrap().rows[0].id.clone();
    let today = || "2026-12-24".to_string();

    // Typed without stopping is one step.
    nb.write_text(page.clone(), first.clone(), String::new(), "ho".into()).unwrap();
    nb.write_text(page.clone(), first.clone(), "ho".into(), "hola".into()).unwrap();
    nb.add(page.clone(), None, "h1".into(), "Día 1".into(), None, id()).unwrap();
    let list = id();
    nb.add(page.clone(), None, "bullet".into(), "tren".into(), None, list.clone()).unwrap();
    assert_eq!(texts(&nb, &page), ["hola", "Día 1", "tren"]);
    nb.place(page.clone(), list.clone(), None, vec![]).unwrap();
    assert_eq!(texts(&nb, &page), ["tren", "hola", "Día 1"]);
    nb.duplicate(page.clone(), vec![first.clone()]).unwrap();
    nb.delete_blocks(page.clone(), vec![list.clone(), first.clone()]).unwrap();
    assert_eq!(texts(&nb, &page), ["hola", "Día 1"]);
    for want in [vec!["tren", "hola", "hola", "Día 1"], vec!["tren", "hola", "Día 1"], vec!["hola", "Día 1", "tren"], vec!["hola", "Día 1"], vec!["hola"], vec![""]] {
        assert!(nb.undo(page.clone()).unwrap());
        assert_eq!(texts(&nb, &page), want);
    }
    assert!(!nb.undo(page.clone()).unwrap());
    for _ in 0..6 {
        assert!(nb.redo(page.clone()).unwrap());
    }
    assert_eq!(texts(&nb, &page), ["hola", "Día 1"]);

    // Undone after somebody else wrote: theirs stays.
    let b = nb.page(page.clone()).unwrap().rows[0].id.clone();
    nb.write_text(page.clone(), b.clone(), "hola".into(), "hola Ana".into()).unwrap();
    nb.set_kind(page.clone(), b.clone(), "h2".into()).unwrap();
    assert!(nb.undo(page.clone()).unwrap());
    let v = nb.page(page.clone()).unwrap();
    assert_eq!((v.rows[0].kind.as_str(), v.rows[0].text.as_str()), ("paragraph", "hola Ana"));

    nb.set_cover(page.clone(), Some("aurora".into())).unwrap();
    nb.set_icon(page.clone(), Some("🧭".into())).unwrap();
    nb.prop_act(page.clone(), folio_mobile::PropAct::Add { kind: "multi_select".into() }).unwrap();
    let of = nb.page(page.clone()).unwrap().props[0].id.clone();
    nb.prop_act(page.clone(), folio_mobile::PropAct::Choose { id: of, option: "Viajes".into() }).unwrap();
    nb.set_favorite(page.clone(), true).unwrap();
    let v = nb.page(page.clone()).unwrap();
    assert_eq!((v.cover.unwrap().color.as_deref(), v.icon.as_deref(), v.props[0].said.as_deref(), v.favorite), (Some("aurora"), Some("🧭"), Some("Viajes"), true));
    assert_eq!(nb.favorites().unwrap()[0].id, page);

    // A picture, small and as it is stored.
    let png = b"\x89PNG\r\n\x1a\nno more than its start".to_vec();
    nb.add_picture(page.clone(), Some(b.clone()), png.clone(), "Foto 1.PNG".into(), id()).unwrap();
    let rows = nb.page(page.clone()).unwrap().rows;
    assert_eq!(nb.picture(rows[1].picture.clone().unwrap()).unwrap(), Some(png));

    // Other pages name it, and blocks go there.
    let other = nb.create_page(None, "Ideas".into()).unwrap();
    nb.move_blocks(page.clone(), vec![b.clone()], other.clone()).unwrap();
    assert!(texts(&nb, &other).contains(&"hola Ana".to_string()) && !texts(&nb, &page).contains(&"hola Ana".to_string()));
    nb.add(other.clone(), None, "paragraph".into(), format!("[Viaje](folio://open/{page})"), None, id()).unwrap();
    assert_eq!(nb.ties(page.clone()).unwrap().here[0].page.clone().unwrap(), other);
    assert!(nb.glance(other.clone()).unwrap().unwrap().lines.contains(&"Viaje".to_string()));

    // Caught in a line, always in the same page.
    nb.catch_task("Llamar al dentista mañana a las 10".into(), today(), None).unwrap();
    nb.keep_text(None, "Una idea".into()).unwrap();
    let inbox = nb.inbox_page().unwrap();
    assert_eq!(texts(&nb, &inbox), ["Llamar al dentista", "Una idea"]);
    let t = nb.tasks(false, today()).unwrap().remove(0);
    assert_eq!((t.due.as_deref(), t.minute, t.status.as_str(), t.real), (Some("2026-12-25"), Some(600), "todo", true));
    nb.plan_task(inbox.clone(), t.block.clone(), Some("2026-12-26".into())).unwrap();
    nb.set_priority(inbox.clone(), t.block.clone(), Some("high".into())).unwrap();
    nb.set_status(inbox.clone(), t.block.clone(), "in_progress".into()).unwrap();
    let t = nb.tasks(false, today()).unwrap().remove(0);
    assert_eq!((t.due.as_deref(), t.minute, t.priority.as_deref(), t.status.as_str()), (Some("2026-12-26"), None, Some("high"), "in_progress"));

    // Said to the assistant: it tells what came of it, to undo it.
    let t = nb.tell_task("Comprar pan hoy a las 18:00".into(), today(), Some("gone".into())).unwrap();
    assert_eq!((t.page.as_str(), t.title.as_str(), t.day.as_deref(), t.minute), (inbox.as_str(), "Comprar pan", Some("2026-12-24"), Some(1080)));
    nb.delete_block(t.page, t.id).unwrap();
    assert_eq!(nb.tasks(false, today()).unwrap().len(), 1);
    let e = nb.tell_event("cena con Ana mañana a las 23:30".into(), today(), None).unwrap();
    let seen = nb.events("2026-12-25".into(), "2026-12-26".into()).unwrap();
    assert!(seen.iter().any(|x| x.id == e.id && x.title == "cena con Ana" && x.minute == 1410 && !x.all_day));
    nb.delete_event(folio_mobile::Moment { id: e.id, calendar: String::new(), day: e.day.unwrap(), minute: 1410 }, folio_mobile::Reach::All).unwrap();
    assert!(nb.events("2026-12-25".into(), "2026-12-26".into()).unwrap().is_empty());
    assert_eq!(nb.tell_event("vacaciones mañana".into(), today(), None).unwrap().minute, None);

    // The trash.
    nb.trash_page(page.clone()).unwrap();
    assert!(nb.favorites().unwrap().is_empty() && nb.glance(page.clone()).unwrap().is_none());
    assert_eq!(nb.trash().unwrap()[0].page, page);
    nb.untrash(page.clone()).unwrap();
    assert!(nb.trash().unwrap().is_empty());
}

/// Drawn with a pen: it stays, with how hard it was pressed, and the other things of the canvas too.
#[test]
fn a_drawing() {
    let one = Phone::new("Uno");
    let nb = one.folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Dibujos".into()).unwrap();
    let c = id();
    nb.add(page.clone(), None, "canvas".into(), String::new(), None, c.clone()).unwrap();
    assert!(nb.canvas(page.clone(), c.clone()).unwrap().around.is_empty());
    let (a, b) = (id(), id());
    nb.draw(page.clone(), c.clone(), a.clone(), vec![0., 0., 10., 0., 20., 5.], vec![0.2, 0.5, 1.], "#000000".into(), 2.5, false).unwrap();
    nb.draw(page.clone(), c.clone(), b.clone(), vec![0., 30., 40., 30.], vec![], "#FFEB3B".into(), 14., true).unwrap();
    let look = nb.canvas(page.clone(), c.clone()).unwrap();
    assert_eq!(look.inks.iter().map(|i| (i.id.as_str(), i.widths.len(), i.marker)).collect::<Vec<_>>(), [(a.as_str(), 3, false), (b.as_str(), 1, true)]);
    assert!(look.inks[0].widths[0] < look.inks[0].widths[1] && look.inks[0].widths[1] < look.inks[0].widths[2]);
    nb.rub_out(page.clone(), c.clone(), vec![a.clone()]).unwrap();
    assert_eq!(nb.canvas(page.clone(), c.clone()).unwrap().inks.len(), 1);
    assert!(nb.undo(page.clone()).unwrap());
    assert_eq!(nb.canvas(page.clone(), c.clone()).unwrap().inks.len(), 2);
    assert!(nb.undo(page.clone()).unwrap());
    assert_eq!(nb.canvas(page, c).unwrap().inks.len(), 1);
}

/// Shared from another app: to the inbox, or to a page.
#[test]
fn what_is_shared() {
    let one = Phone::new("Uno");
    let nb = one.folio.create_notebook("Casa".into()).unwrap();
    let inbox = nb.keep_text(None, "Una receta\n\n[Pan](https://example.org/pan)\n".into()).unwrap();
    assert_eq!(texts(&nb, &inbox), ["Una receta", "[Pan](https://example.org/pan)"]);
    assert_eq!(nb.keep_picture(None, vec![1, 2, 3], "pan.jpg".into()).unwrap(), inbox);
    let last = nb.page(inbox).unwrap().rows.pop().unwrap();
    assert_eq!((last.kind.as_str(), nb.picture(last.picture.unwrap()).unwrap()), ("image", Some(vec![1, 2, 3])));
    let page = nb.create_page(None, "Pan".into()).unwrap();
    assert_eq!(nb.keep_text(Some(page.clone()), "Harina".into()).unwrap(), page);
    assert_eq!(texts(&nb, &page), ["Harina"]);
}

/// What is done to a canvas besides drawing.
#[test]
fn a_canvas() {
    use folio_mobile::CanvasAct as Do;
    let one = Phone::new("Uno");
    let nb = one.folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Plano".into()).unwrap();
    let c = id();
    nb.add(page.clone(), None, "canvas".into(), String::new(), None, c.clone()).unwrap();
    let act = |a: Do| nb.canvas_do(page.clone(), c.clone(), a).unwrap();
    let look = || nb.canvas(page.clone(), c.clone()).unwrap();
    let (a, b, ink) = (id(), id(), id());
    assert_eq!(act(Do::Add { id: a.clone(), kind: "text".into(), text: "**Idea**".into(), x: 0., y: 0., color: None }), [a.clone()]);
    act(Do::Add { id: b.clone(), kind: "ellipse".into(), text: String::new(), x: 400., y: 0., color: Some("#8FBF6A".into()) });
    nb.draw(page.clone(), c.clone(), ink.clone(), vec![0., 0., 5., 5.], vec![], "#000000".into(), 2.5, false).unwrap();
    act(Do::Join { from: a.clone(), to: b.clone() });
    act(Do::Move { ids: vec![b.clone(), ink.clone()], dx: 10., dy: 20. });
    act(Do::Paint { ids: vec![a.clone(), ink.clone()], color: Some("#E5735F".into()) });
    act(Do::Write { id: b.clone(), text: "Dos".into() });
    act(Do::Size { id: a.clone(), width: 300., height: 10. });
    let l = look();
    let n = |i: &str| l.nodes.iter().find(|n| n.id == i).unwrap();
    assert_eq!((n(&a).text.as_str(), n(&a).words.as_deref(), n(&a).dark.as_deref(), n(&a).width, n(&a).height), ("Idea", Some("**Idea**"), Some("#E5735F"), 300., 30.));
    assert_eq!((n(&b).look.as_str(), n(&b).text.as_str(), n(&b).x, n(&b).y), ("ellipse", "Dos", 330., -35.));
    assert_eq!((l.inks[0].points[..2].to_vec(), l.inks[0].color.as_str(), l.lines.len()), (vec![10., 20.], "#E5735F", 1));
    // The copies are chosen; without them, all as before.
    let two = act(Do::Copy { ids: vec![b.clone(), ink.clone()] });
    assert_eq!((two.len(), look().nodes.len(), look().inks.len()), (2, 3, 2));
    act(Do::Remove { ids: two });
    assert_eq!(look(), l);
    // Its arrow goes with it.
    act(Do::Remove { ids: vec![b] });
    assert_eq!((look().nodes.len(), look().lines.len()), (1, 0));

    // Turned, in a group, locked, and an arrow of another kind. Made larger, its first corner stays.
    let d = id();
    act(Do::Add { id: d.clone(), kind: "diamond".into(), text: String::new(), x: 500., y: 500., color: None });
    act(Do::Turn { ids: vec![d.clone()], by: 90. });
    let card = |i: &str| look().nodes.into_iter().find(|n| n.id == i).unwrap();
    let was = card(&d);
    act(Do::Size { id: d.clone(), width: was.width + 20., height: was.height });
    let now = card(&d);
    // At 90 degrees the first corner is above on the right: the centre goes down by half of what it grew.
    let mid = |n: &folio_mobile::BoardNode| (n.x + n.width / 2., n.y + n.height / 2.);
    assert_eq!((now.turned.round(), now.width), (90., was.width + 20.));
    assert!((mid(&now).0 - mid(&was).0).abs() < 0.1 && (mid(&now).1 - mid(&was).1 - 10.).abs() < 0.1, "{was:?} {now:?}");
    act(Do::Group { ids: vec![a.clone(), d.clone()], on: true });
    assert!(card(&a).group.is_some() && card(&a).group == card(&d).group);
    act(Do::Lock { ids: vec![d.clone()], on: true });
    act(Do::Turn { ids: vec![d.clone()], by: 45. });
    assert!(card(&d).locked && card(&d).turned.round() == 90.);
    act(Do::Lock { ids: vec![d.clone()], on: false });
    act(Do::Group { ids: vec![a.clone()], on: false });
    assert_eq!(card(&d).group, None);
    let arrow = act(Do::Join { from: a.clone(), to: d.clone() }).remove(0);
    act(Do::Line { id: arrow.clone(), style: "curve".into(), from_arrow: true, to_arrow: false });
    act(Do::Write { id: arrow.clone(), text: " va a ".into() });
    let l = look().lines.remove(0);
    assert_eq!((l.id, l.style.as_str(), l.from_arrow, l.to_arrow, l.label.as_str()), (arrow, "curve", true, false, "va a"));
    let before = look().nodes.len();
    for kind in folio_mobile::canvas_templates() {
        let new = act(Do::Template { kind: kind.clone(), x: 0., y: 900. });
        assert!(new.len() > 2, "{kind}");
        act(Do::Remove { ids: new });
    }
    assert_eq!(look().nodes.len(), before);

    nb.canvas_picture(page.clone(), c.clone(), id(), vec![1, 2, 3], "a.jpg".into(), 0., 0., 100., 50.).unwrap();
    assert!(look().nodes.iter().any(|n| n.picture.is_some()));

    assert_eq!(nb.page(page.clone()).unwrap().whole, None);
    nb.canvas_whole(page.clone(), c.clone(), true).unwrap();
    assert_eq!(nb.page(page.clone()).unwrap().whole, Some(c.clone()));
    nb.canvas_whole(page.clone(), c.clone(), false).unwrap();
    assert_eq!(nb.page(page).unwrap().whole, None);
}

/// Events are made, changed and deleted, one time of a series or all of it.
#[test]
fn a_calendar() {
    use folio_mobile::{EventDraft, Moment, Reach, repeat_choices};
    let a = Phone::new("Pixel");
    let nb = a.folio.create_notebook("Casa".into()).unwrap();
    let mine = nb.calendars().unwrap();
    assert!(mine.len() == 2 && mine.iter().all(|c| c.own && c.shown));
    let draft = |title: &str, day: &str, from: u32, to: u32| EventDraft {
        calendar: mine[0].id.clone(), title: title.into(), place: String::new(), notes: String::new(), day: day.into(), minute: from, last_day: day.into(), end_minute: to, all_day: false, rule: None, alarms: vec![],
    };
    let seen = |a: &str, b: &str| nb.events(a.into(), b.into()).unwrap().into_iter().map(|e| (e.title, e.day, e.minute)).collect::<Vec<_>>();
    let at = |title: &str, day: &str| nb.events(day.into(), "2027-03-01".into()).unwrap().into_iter().find(|e| e.title == title && e.day == day).map(|e| Moment { id: e.id, calendar: String::new(), day: e.day, minute: e.minute }).unwrap();

    // A Thursday. Once, with where to join it.
    nb.add_event(EventDraft { notes: "https://zoom.us/j/123".into(), alarms: vec![30, 10, 10], ..draft("Dentista", "2027-01-07", 600, 660) }).unwrap();
    let e = nb.events("2027-01-07".into(), "2027-01-08".into()).unwrap().remove(0);
    assert_eq!((e.join.as_deref(), e.join_url.as_deref(), e.alarms.clone(), e.repeats.clone(), e.end_minute), (Some("Zoom"), Some("https://zoom.us/j/123"), vec![10, 30], None, 660));
    // Until midnight, and whole days.
    nb.change_event(at("Dentista", "2027-01-07"), EventDraft { end_minute: 1440, ..draft("Cena", "2027-01-08", 1260, 0) }, Reach::All).unwrap();
    let e = nb.events("2027-01-01".into(), "2027-02-01".into()).unwrap().remove(0);
    assert_eq!((e.title.as_str(), e.day.as_str(), e.last_day.as_str(), e.end_minute), ("Cena", "2027-01-08", "2027-01-08", 1440));
    nb.change_event(at("Cena", "2027-01-08"), EventDraft { all_day: true, last_day: "2027-01-10".into(), ..draft("Viaje", "2027-01-08", 0, 0) }, Reach::All).unwrap();
    let e = nb.events("2027-01-10".into(), "2027-01-11".into()).unwrap().remove(0);
    assert_eq!((e.title.as_str(), e.all_day, e.day.as_str(), e.last_day.as_str()), ("Viaje", true, "2027-01-08", "2027-01-10"));
    nb.delete_event(at("Viaje", "2027-01-08"), Reach::All).unwrap();
    assert!(nb.add_event(EventDraft { last_day: "2027-01-06".into(), ..draft("Al revés", "2027-01-07", 0, 0) }).is_err());

    // Every week: one is moved, one is deleted, and from another on it is at a different time.
    let weekly = repeat_choices("2027-01-07".into(), None).into_iter().find(|c| c.rule.as_deref() == Some("FREQ=WEEKLY")).unwrap();
    assert!(weekly.name.contains("jueves"), "{}", weekly.name);
    let class = |day: &str, from: u32| EventDraft { rule: weekly.rule.clone(), ..draft("Clase", day, from, from + 60) };
    nb.add_event(class("2027-01-07", 540)).unwrap();
    nb.change_event(at("Clase", "2027-01-14"), class("2027-01-15", 600), Reach::One).unwrap();
    nb.delete_event(at("Clase", "2027-01-21"), Reach::One).unwrap();
    nb.change_event(at("Clase", "2027-02-04"), class("2027-02-04", 1020), Reach::Following).unwrap();
    let c = |d: &str, m: u32| ("Clase".to_string(), d.to_string(), m);
    assert_eq!(seen("2027-01-01", "2027-02-15"), [c("2027-01-07", 540), c("2027-01-15", 600), c("2027-01-28", 540), c("2027-02-04", 1020), c("2027-02-11", 1020)]);
    nb.delete_event(at("Clase", "2027-02-11"), Reach::Following).unwrap();
    assert_eq!(seen("2027-02-01", "2027-03-01"), [c("2027-02-04", 1020)]);

    // A rule of its own is kept, and offered as it is.
    let own = repeat_choices("2027-01-07".into(), Some("FREQ=WEEKLY;INTERVAL=2".into()));
    assert_eq!(own.last().unwrap().rule.as_deref(), Some("FREQ=WEEKLY;INTERVAL=2"));

    // What is told: from a hidden calendar, nothing.
    let soon = |nb: &Notebook| nb.reminders("2027-01-06".into()).unwrap().into_iter().filter(|r| r.page.is_empty()).map(|r| (r.text, r.day, r.minute, r.on)).collect::<Vec<_>>();
    nb.add_event(EventDraft { alarms: vec![1440, 10], ..draft("Vuelo", "2027-01-09", 420, 500) }).unwrap();
    assert_eq!(soon(&nb), [("Vuelo".to_string(), "2027-01-08".to_string(), 420, Some("2027-01-09".to_string())), ("Vuelo".into(), "2027-01-09".into(), 410, Some("2027-01-09".into()))]
        .into_iter().rev().collect::<Vec<_>>());
    nb.show_calendar(mine[0].id.clone(), false).unwrap();
    assert!(soon(&nb).is_empty() && seen("2027-01-01", "2027-03-01").is_empty());

    // Calendars.
    nb.put_calendar(None, "Colegio".into(), "violet".into()).unwrap();
    nb.delete_calendar(mine[0].id.clone()).unwrap();
    let now = nb.calendars().unwrap();
    assert_eq!(now.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Trabajo", "Colegio"]);
}

/// Whatever the phone does, it ends up saying that all of it went up.
#[test]
fn it_says_when_everything_is_up() {
    let data = tempfile::tempdir().unwrap();
    let srv = Server::start(data.path(), "127.0.0.1:0");
    let base = srv.1.clone();
    let mail = "ana@example.com".to_string();
    let one = Phone::new("Uno");
    one.folio.find_server(base.clone()).unwrap();
    one.folio.send_code(base.clone(), mail.clone()).unwrap();
    one.folio.check_code(base.clone(), mail.clone(), code(&base, &mail)).unwrap();
    let key = one.folio.new_recovery_key();
    one.folio.create_account(id(), key).unwrap();
    let nb = one.folio.create_notebook("Casa".into()).unwrap();
    // After each thing the phone does, it says so again.
    let done = |what: &str| wait(what, || one.folio.state().look == SyncLook::Done);
    let today = || "2026-12-24".to_string();
    let other = nb.create_page(None, "Otra".into()).unwrap();
    done("a page");
    let first = nb.page(other.clone()).unwrap().rows[0].id.clone();
    nb.write_text(other.clone(), first, String::new(), "manzanas".into()).unwrap();
    done("some text");
    nb.catch_task("Llamar hoy a las 23:58".into(), today(), None).unwrap();
    done("a task");
    let t = nb.tasks(false, today()).unwrap().remove(0);
    nb.set_done(t.page.clone(), t.block, true).unwrap();
    done("a task ticked");
    let calendar = nb.calendars().unwrap()[0].id.clone();
    let day = "2027-01-07".to_string();
    nb.add_event(folio_mobile::EventDraft {
        calendar, title: "Dentista".into(), place: String::new(), notes: String::new(), day: day.clone(), minute: 600, last_day: day, end_minute: 660, all_day: false, rule: None, alarms: vec![],
    }).unwrap();
    done("an event");
    nb.set_favorite(other.clone(), true).unwrap();
    done("a favourite");
    nb.ties(other.clone()).unwrap();
    std::thread::sleep(Duration::from_secs(3));
    done("the links");
    nb.trash_page(t.page).unwrap();
    nb.trash_page(other).unwrap();
    done("the trash");
}

fn with_account(base: &str, name: &str) -> Phone {
    let (mut p, mail) = (Phone::new(name), format!("{}@example.com", name.to_lowercase()));
    p.folio.find_server(base.into()).unwrap();
    p.folio.send_code(base.into(), mail.clone()).unwrap();
    p.folio.check_code(base.into(), mail.clone(), code(base, &mail)).unwrap();
    let key = p.folio.new_recovery_key();
    p.password = id();
    p.folio.create_account(p.password.clone(), key).unwrap();
    p
}

#[test]
fn sharing_a_notebook() {
    use folio_mobile::Part;
    let data = tempfile::tempdir().unwrap();
    let srv = Server::start(data.path(), "127.0.0.1:0");
    let base = srv.1.clone();
    let (ana, leo) = (with_account(&base, "Ana"), with_account(&base, "Leo"));
    let secret = id();
    let nb = ana.folio.create_locked("Casa".into(), secret).unwrap().notebook;
    let page = nb.create_page(None, "Compra".into()).unwrap();
    wait("it goes up", || ana.folio.state().look == SyncLook::Done);
    // It is still hers to write.
    std::thread::sleep(Duration::from_millis(500));
    assert!(nb.writable());
    nb.create_page(None, "Otra".into()).unwrap();

    // By mail: it is seen, and the notebook is not there until it is accepted.
    ana.folio.invite(Some("leo@example.com".into()), Part::Reader).unwrap();
    wait("the invitation comes", || leo.folio.invitations().len() == 1);
    let i = leo.folio.invitations().remove(0);
    assert_eq!((i.name.as_str(), i.who.as_str(), i.part, i.password, i.waiting), ("Casa", "Ana", Part::Reader, true, false));
    assert_eq!(Some(i.code.clone()), ana.folio.my_code());
    assert!(leo.folio.notebooks().is_empty());
    // With a password of his own.
    let his = id();
    leo.folio.accept(i.id, Some(his.clone())).unwrap();
    wait("he is let in", || leo.folio.notebooks().iter().any(|n| n.name == "Casa" && n.locked));
    wait("it is said", || leo.ears.1.lock().unwrap().iter().any(|s| s.contains("Casa")) && ana.ears.1.lock().unwrap().iter().any(|s| s.contains("Leo")));
    assert!(leo.folio.invitations().is_empty());
    let there = leo.folio.join(leo.folio.notebooks()[0].id.clone(), Some(his)).unwrap();
    assert!(there.tree().unwrap().iter().any(|p| p.id == page));
    wait("he has it all", || leo.folio.state().look == SyncLook::Done);
    assert!(!there.writable());
    assert!(there.create_page(None, "No".into()).is_err());

    // Who has it open.
    wait("both are known", || {
        leo.folio.here(true, Some(page.clone()), None, String::new(), 0);
        ana.folio.faces().iter().any(|f| f.name == "Leo" && f.page.as_ref() == Some(&page))
    });
    // And where their cursor is, in bytes of the text.
    leo.folio.here(true, Some(page.clone()), Some("b".into()), "Añade **leche**".into(), 3);
    wait("his cursor", || ana.folio.faces().iter().any(|f| f.block.as_deref() == Some("b") && f.head == 4));

    // He cannot write in it, but he can talk of it.
    there.comment(page.clone(), String::new(), "**Leche**".into(), "¿Cuánta?".into()).unwrap();
    wait("she hears it", || nb.talk(Some(page.clone())).unwrap().new_here == 1);
    let t = nb.talk(Some(page.clone())).unwrap();
    assert!(t.can && t.news.unwrap().contains("Leo"));
    assert_eq!((t.remarks[0].first.who.as_str(), t.remarks[0].quote.as_str()), ("Leo", "Leche"));
    nb.talk_seen(Some(page.clone())).unwrap();
    nb.answer_comment(t.remarks[0].first.id.clone(), "Dos".into()).unwrap();
    nb.say_in_chat("Voy a las seis".into()).unwrap();
    wait("he hears her", || there.talk(Some(page.clone())).unwrap().remarks[0].answers.len() == 1 && there.talk(None).unwrap().chat.len() == 1);
    assert!(nb.talk(Some(page.clone())).unwrap().news.is_none());

    // Now he may write.
    let s = ana.folio.sharing().unwrap();
    assert!(s.owned && s.sent.is_empty() && s.people.len() == 2 && s.people[0].me);
    let who = s.people[1].account.clone();
    ana.folio.set_part(who.clone(), Part::Editor).unwrap();
    wait("he may write", || there.writable());
    let his_page = there.create_page(None, "De Leo".into()).unwrap();
    wait("she sees it", || nb.tree().unwrap().iter().any(|p| p.id == his_page));

    // A link, taken back.
    let link = ana.folio.invite(None, Part::Editor).unwrap();
    assert!(leo.folio.invitation_of("https://example.com/i#x".into()).is_err());
    let sent = ana.folio.sharing().unwrap().sent;
    assert_eq!((sent.len(), sent[0].link.clone()), (1, Some(link.clone())));
    ana.folio.withdraw(sent[0].id.clone()).unwrap();
    let eva = with_account(&base, "Eva");
    assert!(eva.folio.invitation_of(link).is_err());
    let link = ana.folio.invite(None, Part::Editor).unwrap();
    let i = eva.folio.invitation_of(link).unwrap();
    eva.folio.decline(i.id).unwrap();
    assert!(eva.folio.invitations().is_empty());

    // He leaves: the copy stays with him, does not go up by itself, and can.
    leo.folio.leave_shared().unwrap();
    assert!(leo.folio.stays_out() && there.writable());
    there.create_page(None, "Solo mía".into()).unwrap();
    wait("he is out", || ana.folio.sharing().is_ok_and(|s| s.people.len() == 1));
    assert_eq!(leo.folio.state().look, SyncLook::Local);
    let id = leo.folio.notebooks()[0].id.clone();
    assert!(!leo.folio.notebooks()[0].synced);
    leo.folio.put_up();
    wait("it goes up as his", || leo.folio.state().look == SyncLook::Done);
    assert!(leo.folio.notebooks().iter().any(|n| n.id == id && n.synced));
    assert!(leo.folio.sharing().unwrap().owned);
    there.create_page(None, "Otra mía".into()).unwrap();
    assert!(!nb.tree().unwrap().iter().any(|p| p.title == "Solo mía"));
}

/// A team made in a phone: a notebook goes to it, and who enters is said there.
#[test]
fn a_team() {
    use folio_mobile::{CrewOwn, Duty, Enter, Problem};
    let data = tempfile::tempdir().unwrap();
    let srv = Server::start(data.path(), "127.0.0.1:0");
    let base = srv.1.clone();
    let (ana, leo) = (with_account(&base, "Ana"), with_account(&base, "Leo"));
    // Nothing of a team without a plan for it. The panel gives it.
    assert!(ana.folio.make_crew("Cometa".into(), "rocket".into()).is_err());
    let db = rusqlite::Connection::open(data.path().join("folio-cloud.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let free: String = db.query_row("SELECT published FROM plans WHERE id = 'free'", [], |r| r.get(0)).unwrap();
    let mut plan: serde_json::Value = serde_json::from_str(&free).unwrap();
    plan["team"] = true.into();
    plan["space"] = 50_000_000.into();
    db.execute("INSERT INTO plans(id, pos, published) VALUES ('team', 9, ?1)", [plan.to_string()]).unwrap();
    db.execute("INSERT INTO plan_grants(account_id, plan, until, at) SELECT id, 'team', NULL, 1 FROM accounts WHERE email = 'ana@example.com'", []).unwrap();
    drop(db);

    let crew = ana.folio.make_crew(" Cometa ".into(), "rocket".into()).unwrap();
    ana.folio.rename_crew(crew.clone(), "Cometa Dos".into(), "star".into()).unwrap();
    let one = || ana.folio.crews().unwrap().remove(0);
    let c = one();
    assert_eq!((c.name.as_str(), c.icon.as_str(), c.leads, c.gives, c.editors), ("Cometa Dos", "star", true, true, 1));
    let nb = ana.folio.create_notebook("Clientes".into()).unwrap();
    let page = nb.create_page(None, "Compra".into()).unwrap();
    wait("it goes up", || ana.folio.state().look == SyncLook::Done);
    ana.folio.invite_to_crew(crew.clone(), Some("leo@example.com".into()), Duty::Editor).unwrap();
    wait("he hears", || leo.folio.crew_invitations().len() == 1);
    leo.folio.answer_crew(leo.folio.crew_invitations()[0].id.clone(), true).unwrap();
    wait("he is in", || one().people.len() == 2);

    // To the team, with the password said a while ago or now.
    let could = ana.folio.crew_could().unwrap();
    assert_eq!(could.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["Clientes"]);
    let (book, name) = (could[0].id.clone(), could[0].name.clone());
    match ana.folio.bring_to_crew(crew.clone(), book.clone(), name.clone(), None) {
        Err(Problem::Confirm { .. }) => {
            assert!(matches!(ana.folio.bring_to_crew(crew.clone(), book.clone(), name.clone(), Some(id())), Err(Problem::WrongSecret { .. })));
            ana.folio.bring_to_crew(crew.clone(), book.clone(), name, Some(ana.password.clone())).unwrap();
        }
        r => r.unwrap(),
    }
    let b = one().books.remove(0);
    assert_eq!((b.name.as_str(), b.enter, b.own.len()), ("Clientes", Enter::Everybody, 0));
    assert!(ana.folio.crew_could().unwrap().is_empty());
    wait("he has it", || leo.folio.notebooks().iter().any(|n| n.name == "Clientes"));
    let there = leo.folio.join(leo.folio.notebooks()[0].id.clone(), None).unwrap();
    assert!(there.tree().unwrap().iter().any(|p| p.id == page));
    wait("he writes in it", || there.writable());

    // Only to read, and later only she.
    let his = one().people.iter().find(|p| !p.me).unwrap().account.clone();
    ana.folio.crew_enter(crew.clone(), book.clone(), Enter::Everybody, vec![CrewOwn { account: his.clone(), writes: false }]).unwrap();
    wait("he only reads", || !there.writable());
    ana.folio.crew_enter(crew.clone(), book.clone(), Enter::Chosen, vec![]).unwrap();
    let b = one().books.remove(0);
    assert_eq!((b.enter, b.own.len(), b.own[0].writes), (Enter::Chosen, 1, true));
    ana.folio.crew_enter(crew.clone(), book.clone(), Enter::Everybody, vec![]).unwrap();

    // It is his now, and the team, with none left, can end.
    assert!(ana.folio.dissolve_crew(crew.clone()).is_err());
    ana.folio.give_from_crew(crew.clone(), book, his, Some(ana.password.clone())).unwrap();
    wait("the team has none", || one().books.is_empty());
    let said = ana.folio.crew_events(crew.clone()).unwrap();
    assert!(said.len() >= 5 && said.iter().any(|e| e.text.contains("Clientes")), "{said:?}");
    ana.folio.dissolve_crew(crew).unwrap();
    assert!(ana.folio.crews().unwrap().is_empty());
}

#[test]
fn taking_notebooks_away() {
    let data = tempfile::tempdir().unwrap();
    let srv = Server::start(data.path(), "127.0.0.1:0");
    let ana = with_account(&srv.1, "Ana");
    let f = &ana.folio;
    let row = |name: &str| f.notebooks().into_iter().find(|n| n.name == name);

    // Only off the phone: the cloud keeps it, and the copy here is what comes back.
    let nb = f.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Compra".into()).unwrap();
    wait("it goes up", || f.state().look == SyncLook::Done);
    drop(nb);
    let id = row("Casa").unwrap().id;
    f.remove_notebook(id.clone()).unwrap();
    let r = row("Casa").unwrap();
    assert!(!r.here && r.synced && !r.guest);
    assert_eq!(f.shelved().iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Casa"]);
    let nb = f.join(r.id, None).unwrap();
    assert!(f.shelved().is_empty() && nb.id() == id && nb.tree().unwrap().iter().any(|p| p.id == page));
    wait("it syncs again", || f.state().look == SyncLook::Done);
    drop(nb);

    // Out of the cloud: the password of the account first.
    assert!(matches!(f.delete_notebook(id.clone(), "not it".into()), Err(folio_mobile::Problem::WrongSecret { .. })));
    assert!(row("Casa").unwrap().here);
    f.delete_notebook(id.clone(), ana.password.clone()).unwrap();
    assert!(row("Casa").is_none());
    // Taken out of the trash, it is of this phone alone and can be written.
    f.restore_notebook(id.clone()).unwrap();
    let r = row("Casa").unwrap();
    assert!(r.here && !r.synced);
    let nb = f.open(id.clone(), None).unwrap();
    assert!(f.stays_out() && nb.writable());
    nb.create_page(None, "Otra".into()).unwrap();
    drop(nb);

    // For good.
    f.remove_notebook(id.clone()).unwrap();
    f.purge_notebook(id).unwrap();
    assert!(f.shelved().is_empty() && f.notebooks().is_empty());
}

#[test]
fn publishing_a_page() {
    use folio_mobile::{PageWant, is_address, is_page_link, address_of};
    let data = tempfile::tempdir().unwrap();
    let srv = Server::start(data.path(), "127.0.0.1:0");
    let base = srv.1.clone();
    let (ana, leo) = (with_account(&base, "Ana"), with_account(&base, "Leo"));
    let nb = ana.folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Compra de Ana".into()).unwrap();
    nb.add(page.clone(), None, "paragraph".into(), "Pan".into(), None, id()).unwrap();
    let below = nb.create_page(Some(page.clone()), "Mercado".into()).unwrap();
    nb.add(below, None, "paragraph".into(), "Fruta".into(), None, id()).unwrap();
    wait("it goes up", || ana.folio.state().look == SyncLook::Done);
    assert_eq!(nb.subpages(page.clone()).unwrap(), 1);
    assert_eq!(address_of("Compra de Ana".into()), "compra-de-ana");
    assert!(is_address("compra-de-ana".into()) && !is_address("Compra de".into()));

    // Only with its link.
    let mut want = PageWant { open: false, slug: "compra-de-ana".into(), find: false, subpages: true, copy: true, author: None, auto: false };
    let now = ana.folio.published().unwrap();
    assert!(now.allowed && now.may && now.pages.is_empty());
    assert_eq!(ana.folio.publish_page(page.clone(), None, want.clone()).unwrap(), 0);
    let p = ana.folio.published().unwrap().pages.remove(0);
    assert_eq!((p.page.clone(), p.here, p.want.open, p.withdrawn), (Some(page.clone()), true, false, false));
    let link = p.link.clone().unwrap();
    assert!(is_page_link(link.clone()) && link.contains('#') && !is_page_link("https://example.com/i#x".into()));
    assert!(ana.folio.page_up_to_date(p.id.clone()).unwrap());

    // Somebody takes a copy of it, and what they write is theirs.
    let his = leo.folio.create_notebook("La de Leo".into()).unwrap();
    let seen = leo.folio.page_of(link.clone()).unwrap();
    assert_eq!((seen.title.as_str(), seen.pages, seen.author, seen.copy), ("Compra de Ana", 2, None, true));
    let copy = leo.folio.copy_page().unwrap();
    assert_ne!(copy, page);
    assert!(texts(&his, &copy).contains(&"Pan".to_string()));
    assert!(his.tree().unwrap().iter().any(|r| r.title == "Mercado" && r.parent.as_ref() == Some(&copy)));

    // It updates by itself, with the same link.
    nb.add(page.clone(), None, "paragraph".into(), "Leche".into(), None, id()).unwrap();
    assert!(!ana.folio.page_up_to_date(p.id.clone()).unwrap());
    assert!(!ana.folio.freshen_pages().unwrap());
    ana.folio.page_by_itself(p.id.clone(), true).unwrap();
    assert!(ana.folio.freshen_pages().unwrap() && !ana.folio.freshen_pages().unwrap());
    assert!(ana.folio.page_up_to_date(p.id.clone()).unwrap());
    leo.folio.page_of(link.clone()).unwrap();
    let copy = leo.folio.copy_page().unwrap();
    assert!(texts(&his, &copy).contains(&"Leche".to_string()));

    // For anybody, with a name and not to be copied.
    (want.open, want.copy, want.author) = (true, false, Some("Ana".into()));
    ana.folio.publish_page(page.clone(), Some(p.id.clone()), want.clone()).unwrap();
    let open = ana.folio.published().unwrap().pages.remove(0).link.unwrap();
    assert!(open.ends_with("/compra-de-ana"));
    let seen = leo.folio.page_of(open.clone()).unwrap();
    assert_eq!((seen.author.as_deref(), seen.copy), (Some("Ana"), false));
    assert!(leo.folio.copy_page().is_err());
    assert!(leo.folio.page_of(link).is_err());
    // The address is hers.
    wait("his goes up", || leo.folio.state().look == SyncLook::Done);
    let other = his.create_page(None, "Otra".into()).unwrap();
    assert!(leo.folio.publish_page(other, None, want).is_err());

    ana.folio.unpublish_page(p.id).unwrap();
    assert!(ana.folio.published().unwrap().pages.is_empty());
    assert!(leo.folio.page_of(open).is_err());
}

#[test]
fn the_same_settings_in_both() {
    use folio_mobile::{QuillMay, Whose};
    let data = tempfile::tempdir().unwrap();
    let srv = Server::start(data.path(), "127.0.0.1:0");
    let base = srv.1.clone();
    let one = |k: &str, v: &str| Setting { key: k.into(), value: v.into() };
    let ana = with_account(&base, "Ana");
    ana.folio.settings_say(vec![one("app/accent", "\"violet\""), one("app/titleFont", ""), one("phone/pull", "false")]);
    let key = id();
    ana.folio.quill_use("mistral".into(), None, "un-modelo".into(), Some(key.clone())).unwrap();
    ana.folio.set_quill_rule("edit_page".into(), QuillMay::Always).unwrap();
    let luis = folio_mobile::QuillReach { name: "Luis".into(), number: Some("+34 600 000 000".into()), via: folio_mobile::Via::WhatsApp };
    ana.folio.set_quill_reach(luis.clone()).unwrap();
    ana.folio.set_quill_web(false, None, String::new(), None).unwrap();
    let state = |p: &Phone| p.folio.settings_now().unwrap();
    let done = folio_mobile::tr("cloud-prefs-done".into());
    wait("they go up", || state(&ana).text == done);
    std::thread::sleep(Duration::from_millis(500));

    // Another phone of hers, with a colour of its own: it is asked.
    let b = Phone::new("Otro");
    b.folio.find_server(base.clone()).unwrap();
    b.folio.send_code(base.clone(), "ana@example.com".into()).unwrap();
    b.folio.check_code(base.clone(), "ana@example.com".into(), code(&base, "ana@example.com")).unwrap();
    b.folio.unlock(ana.password.clone(), false).unwrap();
    b.folio.settings_say(vec![one("app/accent", "\"blue\""), one("app/titleFont", ""), one("phone/pull", "")]);
    wait("it is asked", || state(&b).ask.as_deref() == Some("Ana"));
    assert!(b.folio.quill_now().is_none());
    b.folio.settings_first(Whose::Account);
    wait("they come", || state(&b).ask.is_none() && state(&b).text == done);
    let has = |p: &Phone, k: &str| p.ears.2.lock().unwrap().get(k).cloned();
    assert_eq!((has(&b, "app/accent").as_deref(), has(&b, "phone/pull").as_deref()), (Some("\"violet\""), Some("false")));
    // Each of these is said by itself, and may go up after the rest.
    wait("Quill's model comes", || b.folio.quill_now().is_some_and(|q| (q.provider.as_str(), q.model.as_str()) == ("mistral", "un-modelo")));
    wait("the key is in the other's vault", || b.vault.0.lock().unwrap().values().any(|v| v == key.as_bytes()));
    wait("what it may do", || b.folio.quill_rules().iter().any(|r| r.id == "edit_page" && r.may == QuillMay::Always));
    wait("how he is written to", || b.folio.quill_reach_of("luis".into()).as_ref() == Some(&luis));
    wait("a no is one in both", || b.folio.quill_web().asked && !b.folio.quill_web().on);
    // Nowhere in the server, nor in a file of either.
    for d in [data.path(), ana.dir.path(), b.dir.path()] {
        assert!(!holds(d, key.as_bytes()), "the key is in {}", d.display());
    }

    // The same one, neither knowing of the other.
    ana.folio.online(false);
    b.folio.online(false);
    std::thread::sleep(Duration::from_millis(300));
    ana.folio.settings_say(vec![one("app/accent", "\"amber\""), one("app/titleFont", ""), one("phone/pull", "false")]);
    std::thread::sleep(Duration::from_millis(300));
    b.folio.settings_say(vec![one("app/accent", ""), one("app/titleFont", "\"sans\""), one("phone/pull", "false")]);
    ana.folio.online(true);
    b.folio.online(true);
    wait("it is seen in both", || state(&ana).clashes.len() == 1 && state(&b).clashes.len() == 1);
    let c = state(&ana).clashes.remove(0);
    assert_eq!(c.key, "app/accent", "{c:?}");
    let amber = folio_mobile::tr("data-prefs-accent-amber".into());
    assert_eq!([&c.now.value, &c.other.value].iter().filter(|v| **v == &amber).count(), 1);
    wait("the font comes", || has(&ana, "app/titleFont").as_deref() == Some("\"sans\""));
    ana.folio.settings_choose(c.key, c.other.value == amber).unwrap();
    wait("it is over", || state(&ana).clashes.is_empty() && state(&b).clashes.is_empty() && has(&b, "app/accent").as_deref() == Some("\"amber\""));

    // Forgotten in one, forgotten in both.
    b.folio.forget_quill_reach("Luis".into()).unwrap();
    wait("he goes from the other", || ana.folio.quill_reach().is_empty());
    b.folio.quill_drop("mistral".into()).unwrap();
    wait("it goes from the other", || ana.folio.quill_now().is_none());
    wait("with its key", || !ana.vault.0.lock().unwrap().values().any(|v| v == key.as_bytes()));
}

fn holds(dir: &std::path::Path, what: &[u8]) -> bool {
    std::fs::read_dir(dir).unwrap().flatten().any(|e| {
        let p = e.path();
        if p.is_dir() { holds(&p, what) } else { std::fs::read(&p).is_ok_and(|b| b.windows(what.len()).any(|w| w == what)) }
    })
}

/// Its password put, changed and taken away on one phone; another opens it with the one there is.
#[test]
fn the_password_of_a_notebook_changes() {
    let at = tempfile::tempdir().unwrap();
    let server = Server::start(at.path(), "127.0.0.1:0");
    let one = with_account(&server.1, "Uno");
    let nb = one.folio.create_notebook("Casa".into()).unwrap();
    let nid = nb.id();
    let page = nb.create_page(None, "Hoja".into()).unwrap();
    wait("it is up", || one.folio.state().look == SyncLook::Done);
    let cloud = one.folio.notebooks().iter().find(|n| n.id == nid).unwrap().synced;
    assert!(cloud);

    let (first, second) = (id(), id());
    let made = one.folio.put_password(first.clone(), false).unwrap();
    assert!(made.notebook.has_password() && made.notebook.page(page.clone()).is_ok());
    // Nobody writes any more through the one there was.
    assert!(nb.page(page.clone()).is_err());
    drop(nb);
    let nb = made.notebook;
    wait("the cloud has the password", || nb.password_waits().is_none());
    wait("it is up", || one.folio.state().look == SyncLook::Done);

    let two = Phone::new("Dos");
    two.folio.send_code(server.1.clone(), one.folio.email().unwrap()).unwrap();
    two.folio.check_code(server.1.clone(), one.folio.email().unwrap(), code(&server.1, &one.folio.email().unwrap())).unwrap();
    two.folio.unlock(one.password.clone(), false).unwrap();
    let there = two.folio.notebooks().into_iter().find(|n| !n.here && n.name == "Casa").unwrap().id;
    assert!(two.folio.join(there.clone(), Some(second.clone())).is_err());

    assert!(matches!(one.folio.change_password(second.clone(), first.clone()), Err(Problem::WrongSecret { .. })));
    one.folio.change_password(first.clone(), second.clone()).unwrap();
    wait("the cloud has the other one", || nb.password_waits().is_none());
    assert!(two.folio.join(there.clone(), Some(first.clone())).is_err());
    let other = two.folio.join(there, Some(second.clone())).unwrap();
    assert!(other.page(page.clone()).is_ok() && other.has_password());

    // The recovery key of now, not the one before.
    let key = one.folio.renew_key(second.clone()).unwrap();
    drop(nb);
    one.folio.close_notebook();
    assert!(one.folio.recover(nid.clone(), made.key, first.clone()).is_err());
    let nb = one.folio.recover(nid.clone(), key, first.clone()).unwrap();
    assert!(nb.page(page.clone()).is_ok());
    wait("the cloud has the new one", || nb.password_waits().is_none());

    assert!(matches!(one.folio.drop_password(second), Err(Problem::WrongSecret { .. })));
    let plain = one.folio.drop_password(first).unwrap();
    assert!(!plain.has_password() && plain.page(page).is_ok());
    wait("the cloud has none", || plain.password_waits().is_none());
}

/// Backups in the cloud: one a day, protected, and a new notebook out of one.
#[test]
fn backups_in_the_cloud() {
    use folio_mobile::{Carrying, CopyAt};
    let at = tempfile::tempdir().unwrap();
    let server = Server::start(at.path(), "127.0.0.1:0");
    let one = with_account(&server.1, "Uno");
    let nb = one.folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Hoja".into()).unwrap();
    wait("it is up", || one.folio.state().look == SyncLook::Done);
    assert!(!nb.copy_plans().unwrap().cloud_on && nb.copies(CopyAt::Cloud).unwrap().is_empty());
    nb.set_cloud_copies(true).unwrap();
    nb.copy_if_due();
    let plans = nb.copy_plans().unwrap();
    assert!(plans.cloud_on && plans.cloud_ms.is_some(), "{plans:?}");
    nb.copy_if_due();
    let all = nb.copies(CopyAt::Cloud).unwrap();
    assert_eq!((all.len(), all[0].notebook.as_deref(), all[0].kept_until_ms.is_some()), (1, Some("Casa"), true));
    assert!(nb.delete_copy(CopyAt::Cloud, all[0].id.clone()).is_err(), "nobody deletes one of today");
    let scratch = tempfile::tempdir().unwrap();
    let file = one.folio.bring_copy(CopyAt::Cloud, all[0].id.clone(), scratch.path().to_str().unwrap().into(), Carrying::new()).unwrap();
    let new = one.folio.restore_copy(file, Carrying::new()).unwrap();
    assert!(one.folio.open(new, None).unwrap().page(page).is_ok());
}

/// Another device comes in with a code, the password and the key change, and it goes out again.
#[test]
fn looking_after_the_account() {
    use folio_mobile::{Carrying, CloudClean};
    let data = tempfile::tempdir().unwrap();
    let srv = Server::start(data.path(), "127.0.0.1:0");
    let base = srv.1.clone();
    let one = with_account(&base, "Eva");
    let nb = one.folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Compra".into()).unwrap();
    wait("it goes up", || one.folio.state().look == SyncLook::Done);
    one.folio.sync_now();

    let home = one.folio.cloud_home().unwrap();
    assert_eq!((home.email.as_str(), home.devices.len(), home.devices[0].this_one, home.devices[0].name.as_str()), ("eva@example.com", 1, true, "Eva"));
    assert!(home.key_ms.is_some());
    one.folio.set_cloud_name(" Eva R. ".into()).unwrap();
    assert_eq!(one.folio.cloud_home().unwrap().name.as_deref(), Some("Eva R."));

    // Another phone asks: it is said here, and lets itself in with the code.
    let come = |mail: &str| {
        let p = Phone::new("Otro");
        p.folio.send_code(base.clone(), mail.into()).unwrap();
        assert_eq!(p.folio.check_code(base.clone(), mail.into(), code(&base, mail)).unwrap(), Next::Unlock);
        p
    };
    let two = come("eva@example.com");
    let ask = two.folio.ask_devices().unwrap();
    wait("it is heard", || one.ears.3.load(std::sync::atomic::Ordering::Relaxed) && one.folio.cloud_asking().len() == 1);
    let g = one.folio.cloud_asking().remove(0);
    assert_eq!(g.name, "Otro");
    let help = one.folio.cloud_help(g.link).unwrap();
    assert!(help.seconds() > 60);
    ask.await_code().unwrap();
    assert!(matches!(ask.enter("no".into()), Err(Problem::Other { .. } | Problem::WrongSecret { .. })));
    let waiting = { let h = help.clone(); std::thread::spawn(move || h.await_device()) };
    ask.enter(help.code()).unwrap();
    assert!(waiting.join().unwrap().unwrap());
    assert_eq!(two.folio.email().as_deref(), Some("eva@example.com"));
    let there = two.folio.join(two.folio.notebooks()[0].id.clone(), None).unwrap();
    wait("the page comes", || there.page(page.clone()).is_ok());

    // Cancelled here, it is over there.
    let three = come("eva@example.com");
    let ask = three.folio.ask_devices().unwrap();
    let help = one.folio.cloud_help(one.folio.cloud_asking().remove(0).link).unwrap();
    let waiting = { let h = help.clone(); std::thread::spawn(move || h.await_device()) };
    help.cancel();
    assert!(!waiting.join().unwrap().unwrap());
    assert!(ask.await_code().is_err() || ask.enter(help.code()).is_err());

    // What it takes.
    let takes = one.folio.cloud_space().unwrap();
    assert_eq!((takes.len(), takes[0].name.as_str(), takes[0].open), (1, "Casa", true));
    assert!(takes[0].pages.is_some() && takes[0].audio.is_none());
    for w in [CloudClean::Unused, CloudClean::Audio, CloudClean::History] {
        one.folio.cloud_clean(takes[0].id.clone(), w).unwrap();
    }
    assert!(one.folio.cloud_clean(id(), CloudClean::Audio).is_err());

    // The data, in a ZIP.
    let out = tempfile::tempdir().unwrap();
    let taken = one.folio.cloud_take(out.path().to_string_lossy().into_owned(), Carrying::new()).unwrap();
    assert!(taken.missing.is_empty() && std::fs::metadata(&taken.file).unwrap().len() > 1000);
    assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 1);

    // Its password and its key: with those of before nobody comes in.
    let new = id();
    assert!(one.folio.cloud_change_password("not it at all".into(), new.clone()).is_err());
    one.folio.cloud_change_password(one.password.clone(), new.clone()).unwrap();
    let key = one.folio.cloud_new_key(new.clone()).unwrap();
    let three = come("eva@example.com");
    assert!(three.folio.unlock(one.password.clone(), false).is_err());
    three.folio.unlock(key, true).unwrap();

    // Another address.
    one.folio.cloud_new_email(new.clone(), "nueva@example.com".into()).unwrap();
    one.folio.cloud_new_email_code("nueva@example.com".into(), code(&base, "nueva@example.com")).unwrap();
    assert_eq!(one.folio.cloud_home().unwrap().email, "nueva@example.com");
    assert_eq!(one.folio.email().as_deref(), Some("nueva@example.com"));

    // One with a password is locked before what was written goes up: it goes all the same, and what others wrote comes.
    let secret = id();
    one.folio.set_cloud_locked_sync(true).unwrap();
    let shut = one.folio.create_locked("Diario".into(), secret.clone()).unwrap().notebook;
    let mine = shut.create_page(None, "Lunes".into()).unwrap();
    wait("it goes up", || one.folio.state().look == SyncLook::Done);
    let far = two.folio.notebooks().into_iter().find(|n| n.name == "Diario").unwrap().id;
    // The third one says when something is in the server.
    let seen = three.folio.join(far.clone(), Some(secret.clone())).unwrap();
    let far = two.folio.join(far, Some(secret.clone())).unwrap();
    wait("it comes", || far.page(mine.clone()).is_ok());
    one.folio.online(false);
    let last = shut.create_page(None, "Martes".into()).unwrap();
    let shut_id = one.folio.notebooks().into_iter().find(|n| n.name == "Diario").unwrap().id;
    one.folio.close_notebook();
    drop(shut);
    one.folio.online(true);
    let theirs = far.create_page(None, "Jueves".into()).unwrap();
    wait("theirs is up", || seen.page(theirs.clone()).is_ok());
    wait("what was left goes up", || one.folio.deliver_locked() == 0);
    wait("it is there", || far.page(last.clone()).is_ok());
    one.folio.deliver_locked();
    one.folio.online(false);
    let shut = one.folio.open(shut_id, Some(secret)).unwrap();
    assert!(shut.page(last).is_ok());
    wait("it was here already", || shut.page(theirs.clone()).is_ok());
    // The same with it open, while the app is out of sight; and back.
    one.folio.online(true);
    wait("up again", || one.folio.state().look == SyncLook::Done);
    one.folio.out_of_sight(true);
    let more = far.create_page(None, "Viernes".into()).unwrap();
    wait("up there", || seen.page(more.clone()).is_ok());
    one.folio.deliver_locked();
    assert!(shut.page(more.clone()).is_err());
    one.folio.out_of_sight(false);
    wait("it comes in", || shut.page(more.clone()).is_ok());
    one.folio.close_notebook();
    one.folio.set_cloud_locked_sync(false).unwrap();
    drop(nb);
    let casa = one.folio.notebooks().into_iter().find(|n| n.name == "Casa").unwrap().id;
    let nb = one.folio.open(casa, None).unwrap();

    // One goes out, and still has its notebook.
    let gone = one.folio.cloud_home().unwrap().devices.into_iter().find(|d| !d.this_one).unwrap();
    assert!(one.folio.cloud_remove_device(gone.id.clone(), "not it at all".into()).is_err());
    one.folio.cloud_remove_device(gone.id.clone(), new).unwrap();
    assert!(one.folio.cloud_home().unwrap().devices.iter().all(|d| d.id != gone.id));
    nb.create_page(None, "Otra".into()).unwrap();
    wait("it still goes up", || one.folio.state().look == SyncLook::Done);
}

/// A web, a file and what is taken from one canvas to another; and the canvas as a picture.
#[test]
fn a_canvas_with_cards_and_the_clipboard() {
    use folio_mobile::{CanvasAct as Do, canvas_address, canvas_taken};
    let one = Phone::new("Uno");
    let nb = one.folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Plano".into()).unwrap();
    let (a, b) = (id(), id());
    for c in [&a, &b] {
        nb.add(page.clone(), None, "canvas".into(), String::new(), None, c.clone()).unwrap();
    }
    let room = tempfile::tempdir().unwrap();
    let to = room.path().to_string_lossy().into_owned();
    assert_eq!(nb.canvas_out(page.clone(), a.clone(), true, to.clone()).unwrap(), None);

    assert_eq!(canvas_address(" ejemplo.org ".into()).as_deref(), Some("https://ejemplo.org"));
    assert_eq!(canvas_address("dos palabras".into()), None);
    assert_eq!(canvas_address("file:///etc/hosts".into()), None);

    let file = room.path().join("Informe.pdf");
    std::fs::write(&file, vec![7u8; 2048]).unwrap();
    let (web, paper) = (id(), id());
    nb.canvas_do(page.clone(), a.clone(), Do::AddLink { id: web.clone(), url: "https://ejemplo.org".into(), x: 0., y: 0. }).unwrap();
    nb.canvas_file(page.clone(), a.clone(), paper.clone(), file.to_string_lossy().into_owned(), 400., 0.).unwrap();
    let board = nb.canvas(page.clone(), a.clone()).unwrap();
    let node = |b: &folio_mobile::BoardNode| (b.kind.clone(), b.text.clone(), b.url.clone());
    assert_eq!(node(&board.nodes[0]), ("link".into(), "https://ejemplo.org".into(), Some("https://ejemplo.org".into())));
    assert_eq!(node(&board.nodes[1]), ("file".into(), "Informe.pdf\nPDF · 2 KB".into(), None));
    assert_eq!(board.nodes[1].name, "Informe.pdf");
    let kept = board.nodes[1].file.clone().unwrap();
    assert!(nb.file(kept.clone()).unwrap().unwrap().here);

    assert_eq!(nb.canvas_take(page.clone(), a.clone(), vec!["otro".into()]).unwrap(), None);
    let t = nb.canvas_take(page.clone(), a.clone(), vec![web, paper]).unwrap().unwrap();
    assert!(canvas_taken(t.clip.clone()) && !canvas_taken(t.text.clone()));
    let ids = nb.canvas_put(page.clone(), b.clone(), t.clip, 50., 60.).unwrap();
    let other = nb.canvas(page.clone(), b.clone()).unwrap();
    assert_eq!(ids.len(), 2);
    assert_eq!(other.nodes[1].file, Some(kept));
    let r = &other.around;
    assert!(((r[0] + r[2]) / 2. - 50.).abs() < 1. && ((r[1] + r[3]) / 2. - 60.).abs() < 1., "{r:?}");

    let svg = nb.canvas_out(page.clone(), b.clone(), true, to.clone()).unwrap().unwrap();
    assert!(std::fs::read_to_string(svg).unwrap().contains("Informe.pdf"));
    let png = nb.canvas_out(page, b, false, to).unwrap().unwrap();
    assert!(std::fs::read(png).unwrap().starts_with(b"\x89PNG"));
}

/// Blocks side by side, and one after another again.
#[test]
fn columns_and_back() {
    let one = Phone::new("Uno");
    let nb = one.folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Lista".into()).unwrap();
    let ids: Vec<String> = ["uno", "dos", "tres"]
        .iter()
        .map(|t| {
            let (i, last) = (id(), nb.page(page.clone()).unwrap().rows.last().map(|r| r.id.clone()));
            nb.add(page.clone(), last, "paragraph".into(), t.to_string(), None, i.clone()).unwrap();
            i
        })
        .collect();
    let two = |a: usize, b: usize| vec![ids[a].clone(), ids[b].clone()];
    assert!(!nb.can_group(page.clone(), two(0, 2), 2).unwrap(), "«dos» is between them");
    assert!(!nb.can_group(page.clone(), two(0, 1), 3).unwrap());
    assert!(nb.can_group(page.clone(), two(1, 0), 2).unwrap());
    nb.group(page.clone(), two(1, 0), 2).unwrap();
    let rows = nb.page(page.clone()).unwrap().rows;
    let k = rows.iter().position(|r| r.kind == "column_list").unwrap();
    assert_eq!(rows[k + 1].text, "tres");
    let lists = nb.inside(page.clone(), rows[k].id.clone()).unwrap().lists;
    assert_eq!(lists.iter().map(|l| l[0].text.as_str()).collect::<Vec<_>>(), ["uno", "dos"]);
    nb.ungroup(page.clone(), rows[k].id.clone()).unwrap();
    let texts: Vec<String> = nb.page(page).unwrap().rows.into_iter().map(|r| r.text).filter(|t| !t.is_empty()).collect();
    assert_eq!(texts, ["uno", "dos", "tres"]);
}
