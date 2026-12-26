//! A notebook with a password, opened with what the phone keeps behind the finger.

use std::sync::Arc;

use folio_mobile::*;

struct Quiet;

impl Vault for Quiet {
    fn get(&self, _: String) -> Option<Vec<u8>> {
        None
    }
    fn put(&self, _: String, _: Vec<u8>) -> bool {
        true
    }
    fn delete(&self, _: String) {}
}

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

fn random() -> String {
    let mut b = [0u8; 12];
    getrandom::fill(&mut b).unwrap();
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn the_finger_opens_it_and_only_while_it_is_on() {
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let plain = folio.create_notebook("Casa".into()).unwrap();
    assert_eq!((plain.has_password(), plain.shuts_after(), plain.quick()), (false, None, None));
    folio.close_notebook();
    drop(plain);
    let password = random();
    let made = folio.create_locked("Diario".into(), password.clone()).unwrap();
    let (id, recovery) = (made.notebook.id(), made.key.clone());
    assert!(made.notebook.has_password());
    drop(made);
    folio.close_notebook();
    assert!(matches!(folio.open_by_key(id.clone(), password.clone()), Err(Problem::WrongSecret { .. })));
    assert!(folio.open_by_key(id.clone(), recovery.to_lowercase()).is_ok());

    assert!(matches!(folio.open(id.clone(), None), Err(Problem::NeedsPassword { .. })));
    let nb = folio.open(id.clone(), Some(password.clone())).unwrap();
    assert_eq!(nb.shuts_after(), Some(15));
    // Only who knows the password puts a finger.
    assert!(matches!(nb.quick_make(random()), Err(Problem::WrongSecret { .. })));
    let key = nb.quick_make(password.clone()).unwrap();
    let (name, secret) = (key.reference.clone(), key.secret.clone());
    assert_eq!(nb.quick(), None);
    nb.quick_keep(key).unwrap();
    assert_eq!(nb.quick().as_deref(), Some(name.as_str()));
    let page = nb.create_page(None, "Diario".into()).unwrap();
    drop(nb);
    folio.close_notebook();

    assert_eq!(folio.notebooks().iter().find(|n| n.id == id).unwrap().quick.as_deref(), Some(name.as_str()));
    assert!(folio.open_quick(id.clone(), vec![7; 32]).is_err() && folio.open_quick(id.clone(), vec![7; 3]).is_err());
    let nb = folio.open_quick(id.clone(), secret.clone()).unwrap();
    assert!(nb.tree().unwrap().iter().any(|p| p.id == page));

    // Another key takes the place of the first.
    let other = nb.quick_make(password.clone()).unwrap();
    let new = other.secret.clone();
    nb.quick_keep(other).unwrap();
    assert!(folio.open_quick(id.clone(), secret).is_err());
    let nb2 = folio.open_quick(id.clone(), new.clone()).unwrap();
    nb2.quick_drop().unwrap();
    assert!(folio.open_quick(id.clone(), new).is_err());
    assert!(nb2.has_password() && folio.open(id, Some(password)).is_ok());
}

#[test]
fn files_tables_and_databases_are_written() {
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_locked("Casa".into(), random()).unwrap().notebook;
    let page = nb.create_page(None, "Huerto".into()).unwrap();
    let row = |id: &str| nb.page(page.clone()).unwrap().rows.into_iter().find(|r| r.id == id).unwrap();

    let from = dir.path().join("Plano final.pdf");
    std::fs::write(&from, b"%PDF-1.7 abc").unwrap();
    nb.add_file(page.clone(), None, from.display().to_string(), "f".into()).unwrap();
    let r = row("f");
    assert_eq!((r.kind.as_str(), r.label.contains("Plano final.pdf")), ("file", true));
    let hash = r.file.unwrap();
    assert_eq!(nb.file(hash.clone()).unwrap(), Some(FileLook { bytes: 12, here: true }));
    let to = dir.path().join("fuera.pdf");
    nb.file_out(hash.clone(), to.display().to_string()).unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), b"%PDF-1.7 abc");
    assert_eq!(nb.file("0".repeat(64)).unwrap(), None);

    nb.add(page.clone(), None, "table".into(), String::new(), None, "t".into()).unwrap();
    nb.grid_write(page.clone(), "t".into(), 0, 1, String::new(), "Litros".into()).unwrap();
    nb.grid_act(page.clone(), "t".into(), GridAct::AddRow { at: 1 }).unwrap();
    nb.grid_act(page.clone(), "t".into(), GridAct::DropCol { at: 0 }).unwrap();
    let g = nb.grid(page.clone(), "t".into()).unwrap();
    assert_eq!((g.cols, g.rows.len(), g.rows[0][0].as_str()), (2, 3, "Litros"));
    nb.undo(page.clone()).unwrap();
    assert_eq!(nb.grid(page.clone(), "t".into()).unwrap().cols, 3);

    nb.add(page.clone(), None, "database".into(), String::new(), None, "d".into()).unwrap();
    nb.data_act(page.clone(), "d".into(), DataAct::AddRow { title: "Regar".into(), prop: None, value: String::new() }).unwrap();
    let d = nb.data(page.clone(), "d".into(), None, String::new()).unwrap();
    assert_eq!((d.rows[0].title.as_str(), d.views.len()), ("Regar", 4));

    nb.add(page.clone(), None, "equation".into(), String::new(), None, "e".into()).unwrap();
    nb.write_text(page.clone(), "e".into(), String::new(), "a^2".into()).unwrap();
    assert_eq!(row("e").text, "a^2");
}

/// A board of a page: its cards are the tasks, which are not seen one after another too.
#[test]
fn a_board_and_all_a_task_has() {
    use folio_mobile::{KanbanAct as Do, TaskAct};
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Obra".into()).unwrap();
    let id = || folio_cloud_proto::Uuid::new_v4().to_string();
    let b = id();
    nb.add(page.clone(), None, "kanban".into(), String::new(), None, b.clone()).unwrap();
    let today = "2026-12-24".to_string();
    let look = || nb.kanban(page.clone(), b.clone(), today.clone()).unwrap();
    let act = |a: Do| nb.kanban_act(page.clone(), b.clone(), today.clone(), a).unwrap();
    let titles = |lane: &str| look().lanes.into_iter().find(|l| l.key == lane).unwrap().cards.into_iter().map(|c| c.title).collect::<Vec<_>>();
    assert_eq!(look().lanes.iter().map(|l| l.key.as_str()).collect::<Vec<_>>(), ["todo", "in_progress", "done"]);
    for t in ["Pintar", "**Medir**", "Lijar"] {
        act(Do::Add { lane: "todo".into(), title: t.into() });
    }
    act(Do::Add { lane: "done".into(), title: "Comprar".into() });
    assert_eq!((titles("todo"), titles("done")), (vec!["Pintar".into(), "Medir".into(), "Lijar".into()], vec!["Comprar".to_string()]));
    assert!(nb.page(page.clone()).unwrap().rows.iter().all(|r| r.kind != "task"));

    // Above, below, and to another lane; one step to undo.
    let card = |t: &str| look().lanes.into_iter().flat_map(|l| l.cards).find(|c| c.title == t).unwrap();
    let mv = |t: &str, from: &str, to: &str, index: u32| act(Do::Drop { card: card(t).block, from: from.into(), to: to.into(), index });
    mv("Lijar", "todo", "todo", 0);
    assert_eq!(titles("todo"), ["Lijar", "Pintar", "Medir"]);
    mv("Lijar", "todo", "todo", 2);
    assert_eq!(titles("todo"), ["Pintar", "Medir", "Lijar"]);
    mv("Pintar", "todo", "done", 1);
    assert_eq!((titles("done"), card("Pintar").done), (vec!["Comprar".to_string(), "Pintar".into()], true));
    assert!(nb.undo(page.clone()).unwrap());
    assert_eq!((titles("todo"), card("Pintar").done), (vec!["Pintar".to_string(), "Medir".into(), "Lijar".into()], false));

    // Columns.
    act(Do::AddColumn { name: "Espera".into() });
    let new = look().lanes.pop().unwrap();
    assert_eq!((new.name.as_str(), new.column, new.takes), ("Espera", true, true));
    mv("Medir", "todo", &new.key, 0);
    act(Do::ShiftColumn { id: new.key.clone(), right: false });
    act(Do::LimitColumn { id: new.key.clone(), limit: Some(1) });
    act(Do::PaintColumn { id: new.key.clone(), color: "#8fbf6a".into() });
    act(Do::RenameColumn { id: new.key.clone(), name: "Parado".into() });
    let l = look().lanes.remove(2);
    assert_eq!((l.name.as_str(), l.limit, l.color.as_deref(), l.cards.len()), ("Parado", Some(1), Some("#8FBF6A"), 1));
    act(Do::HideColumn { id: new.key.clone(), on: true });
    assert_eq!((look().lanes.len(), look().hidden.len()), (3, 1));
    act(Do::HideColumn { id: new.key.clone(), on: false });
    act(Do::DropColumn { id: new.key });
    assert_eq!(look().lanes.iter().map(|l| l.cards.len()).sum::<usize>(), 4);
    act(Do::ShowDone { on: false });
    assert_eq!((titles("done").len(), look().show_done), (0, false));

    // What a task has.
    let t = card("Pintar").block;
    let set = |a: TaskAct| nb.task_act(page.clone(), t.clone(), a).unwrap();
    set(TaskAct::Describe { text: "Dos manos\nde blanco".into() });
    set(TaskAct::AddTag { tag: "#casa".into() });
    set(TaskAct::Assign { who: Some(" Ana ".into()) });
    set(TaskAct::AddStep { title: "Tapar".into() });
    set(TaskAct::AddStep { title: "Primera".into() });
    // Counted wrong, it is found by what it says.
    set(TaskAct::TickStep { n: 0, title: "Primera".into() });
    set(TaskAct::RenameStep { n: 0, title: "Tapar".into(), to: "Tapar todo".into() });
    let m = nb.task_more(page.clone(), t.clone()).unwrap();
    assert_eq!((m.description.as_str(), m.rich, m.tags.clone(), m.assignee.as_deref()), ("Dos manos\nde blanco", false, vec!["casa".to_string()], Some("Ana")));
    assert_eq!(m.steps.iter().map(|s| (s.title.as_str(), s.done)).collect::<Vec<_>>(), [("Tapar todo", false), ("Primera", true)]);
    let c = card("Pintar");
    assert_eq!((c.steps, c.steps_done, c.tags.len()), (2, 1, 1));
    act(Do::Group { by: "tag".into() });
    assert!(look().lanes.iter().any(|l| l.name == "#casa" && l.cards.len() == 1));
    set(TaskAct::DropStep { n: 1, title: "Primera".into() });
    assert!(nb.task_act(page.clone(), t.clone(), TaskAct::TickStep { n: 1, title: "Primera".into() }).is_err());
}

/// What joins the pages: around one of them, and all of them.
#[test]
fn the_graph() {
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let [a, b, c, alone] = ["Riego", "Goteros", "Bomba", "Suelta"].map(|t| nb.create_page(None, t.into()).unwrap());
    let link = |from: &str, to: &str| nb.add(from.into(), None, "paragraph".into(), format!("ver [@x](folio://open/{to})"), None, folio_cloud_proto::Uuid::new_v4().to_string()).unwrap();
    link(&a, &b);
    link(&b, &c);
    let near = |depth| nb.graph(Some(a.clone()), depth, false, false, 0.8).unwrap();
    let one = near(1);
    assert_eq!(one.spots.iter().map(|s| (s.title.as_str(), s.hop)).collect::<Vec<_>>(), [("Riego", 0), ("Goteros", 1)]);
    assert!((one.spots[0].x, one.spots[0].y) == (0., 0.) && one.spots[0].main);
    let two = near(2);
    assert_eq!((two.spots.len(), two.ties.len()), (3, 2));
    assert_eq!(nb.graph(Some(alone.clone()), 2, false, false, 1.).unwrap().spots.len(), 1);
    let all = |alone| nb.graph(None, 0, true, alone, 1.).unwrap();
    assert!(all(false).spots.iter().all(|s| s.page != alone && s.x.is_finite()));
    assert!(all(true).spots.iter().any(|s| s.page == alone));
    // The same places each time.
    assert_eq!(all(true), all(true));
    assert_eq!(nb.links(c).unwrap().len(), 1);
}

/// Columns and the button that puts what it has.
#[test]
fn blocks_that_hold_blocks() {
    use folio_mobile::InnerAct as Do;
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Obra".into()).unwrap();
    let id = || folio_cloud_proto::Uuid::new_v4().to_string();
    let (c, t) = (id(), id());
    nb.add(page.clone(), None, "column_list".into(), String::new(), None, c.clone()).unwrap();
    nb.add(page.clone(), None, "template_button".into(), String::new(), None, t.clone()).unwrap();
    let look = |b: &str| nb.inside(page.clone(), b.into()).unwrap();
    let act = |b: &str, a: Do| nb.inner_act(page.clone(), b.into(), a);

    let l = look(&c);
    assert_eq!((l.label, l.lists.len(), l.grows, l.shrinks), (None, 2, true, false));
    let first = l.lists[0][0].id.clone();
    act(&c, Do::Write { list: 0, id: first.clone(), base: String::new(), text: "Pros".into() }).unwrap();
    act(&c, Do::Kind { list: 0, id: first.clone(), kind: "h2".into() }).unwrap();
    act(&c, Do::Add { list: 0, after: Some(first.clone()), id: "n1".into(), kind: "todo".into() }).unwrap();
    act(&c, Do::Tick { list: 0, id: "n1".into(), on: true }).unwrap();
    let l = look(&c).lists;
    assert_eq!(l[0].iter().map(|b| (b.kind.as_str(), b.text.as_str(), b.done)).collect::<Vec<_>>(), [("h2", "Pros", false), ("todo", "", true)]);
    assert!(act(&c, Do::Kind { list: 0, id: first.clone(), kind: "canvas".into() }).is_err());
    act(&c, Do::AddColumn).unwrap();
    assert!(!look(&c).grows && look(&c).shrinks);
    act(&c, Do::DropColumn { list: 2 }).unwrap();
    assert!(act(&c, Do::DropColumn { list: 0 }).is_err());
    act(&c, Do::Drop { list: 0, id: first }).unwrap();
    act(&c, Do::Drop { list: 0, id: "n1".into() }).unwrap();
    assert_eq!(look(&c).lists[0].len(), 1, "there is always somewhere to write");

    let l = look(&t);
    act(&t, Do::Write { list: 0, id: l.lists[0][0].id.clone(), base: l.lists[0][0].text.clone(), text: "Hoy".into() }).unwrap();
    act(&t, Do::Add { list: 0, after: None, id: "n2".into(), kind: "todo".into() }).unwrap();
    act(&t, Do::Label { text: "Diario".into() }).unwrap();
    assert_eq!(look(&t).label.as_deref(), Some("Diario"));
    for _ in 0..2 {
        nb.press_template(page.clone(), t.clone()).unwrap();
    }
    let rows = nb.page(page.clone()).unwrap().rows;
    let kinds: Vec<_> = rows.iter().map(|r| r.kind.as_str()).collect();
    let i = kinds.iter().position(|k| *k == "template_button").unwrap();
    assert_eq!(kinds[i + 1..], ["paragraph", "todo", "paragraph", "todo"]);
    assert_eq!(rows.iter().map(|r| &r.id).collect::<std::collections::HashSet<_>>().len(), rows.len());
    assert!(nb.undo(page.clone()).unwrap());
    assert_eq!(nb.page(page).unwrap().rows.len(), rows.len() - 2, "all of it is one step");
}
