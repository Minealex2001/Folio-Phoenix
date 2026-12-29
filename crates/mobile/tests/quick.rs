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
    nb.data_act(page.clone(), "d".into(), DataAct::AddRow { title: "Regar".into(), prop: None, value: String::new(), view: None }).unwrap();
    let d = nb.data(page.clone(), "d".into(), None, String::new()).unwrap();
    assert_eq!((d.rows[0].title.as_str(), d.views.len()), ("Regar", 4));
    // A panel: its views have no tab, and each is read as any other.
    nb.data_act(page.clone(), "d".into(), DataAct::AddView { kind: "dashboard".into() }).unwrap();
    let d = nb.data(page.clone(), "d".into(), None, String::new()).unwrap();
    assert_eq!((d.kind.as_str(), d.views.len(), d.tiles.len(), d.narrow.len(), d.panel.clone()), ("dashboard", 5, 2, 3, None));
    let one = d.tiles[0].all[1].view.clone();
    nb.data_act(page.clone(), "d".into(), DataAct::Widen { view: one.id.clone(), wide: 6 }).unwrap();
    let o = nb.data(page.clone(), "d".into(), Some(one.id), String::new()).unwrap();
    assert_eq!((o.panel, o.wide, o.kind), (Some(d.view), 6, one.kind));

    nb.add(page.clone(), None, "equation".into(), String::new(), None, "e".into()).unwrap();
    nb.write_text(page.clone(), "e".into(), String::new(), "a^2".into()).unwrap();
    assert_eq!(row("e").text, "a^2");
}

/// All that the sheet of a task changes, and that what is written wrong changes nothing.
#[test]
fn all_a_task_has() {
    use folio_mobile::TaskAct as Do;
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    nb.catch_task("Pintar mañana".into(), "2026-12-24".into(), None).unwrap();
    let t = nb.tasks(false, "2026-12-24".into()).unwrap().remove(0);
    let look = || nb.task_more(t.page.clone(), t.block.clone()).unwrap();
    let act = |a: Do| nb.task_act(t.page.clone(), t.block.clone(), a);
    act(Do::Start { day: Some("2026-12-24".into()) }).unwrap();
    act(Do::Remind { on: true }).unwrap();
    act(Do::Repeat { rule: Some("FREQ=WEEKLY".into()) }).unwrap();
    act(Do::Estimate { text: "1h30".into() }).unwrap();
    act(Do::Spent { text: "45".into() }).unwrap();
    act(Do::Points { text: "2,5".into() }).unwrap();
    let m = look();
    assert_eq!((m.start.as_deref(), m.remind, m.rule.as_deref()), (Some("2026-12-24"), true, Some("FREQ=WEEKLY")));
    assert_eq!((m.estimate.as_str(), m.spent.as_str(), m.points.as_str()), ("1 h 30 min", "45 min", "2.5"));
    assert!(act(Do::Estimate { text: "mucho".into() }).is_err() && act(Do::Start { day: Some("ayer".into()) }).is_err());
    act(Do::Estimate { text: String::new() }).unwrap();
    assert_eq!(look().estimate, "");

    for s in ["Lijar", "Imprimar", "Pintar"] {
        act(Do::AddStep { title: s.into() }).unwrap();
    }
    let steps = || look().steps.into_iter().map(|s| s.title).collect::<Vec<_>>();
    act(Do::MoveStep { n: 2, title: "Pintar".into(), up: true }).unwrap();
    assert_eq!(steps(), ["Lijar", "Pintar", "Imprimar"]);
    act(Do::MoveStep { n: 0, title: "Lijar".into(), up: true }).unwrap();
    assert_eq!(steps(), ["Lijar", "Pintar", "Imprimar"]);
    act(Do::StepDue { n: 1, title: "Pintar".into(), day: Some("2026-12-30".into()) }).unwrap();
    act(Do::StepPriority { n: 1, title: "Pintar".into(), to: Some("highest".into()) }).unwrap();
    let s = look().steps.remove(1);
    assert_eq!((s.due.as_deref(), s.priority.as_deref()), (Some("2026-12-30"), Some("highest")));

    // As on the desktop: how the page was before it was touched, and how it is when the notebook is shut.
    assert_eq!(nb.versions(t.page.clone()).unwrap().len(), 1);
    folio.close_notebook();
    let nb = folio.open_last().unwrap().unwrap();
    assert_eq!(nb.versions(t.page.clone()).unwrap().len(), 2);
}

/// The tree: folders, order, and sections that go one by one until there are none.
#[test]
fn the_tree_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    for p in nb.tree().unwrap() {
        nb.trash_page(p.id).unwrap();
    }
    let page = |t: &str, on: Option<&String>| nb.create_page(on.cloned(), t.into()).unwrap();
    let (a, b, c) = (page("A", None), page("B", None), page("C", None));
    let look = || nb.tree().unwrap().into_iter().map(|p| format!("{}{}", "-".repeat(p.depth as usize), p.title)).collect::<Vec<_>>().join(" ");
    nb.step_page(c.clone(), true).unwrap();
    nb.step_page(a.clone(), true).unwrap();
    assert_eq!(look(), "A C B");
    nb.step_page(a.clone(), false).unwrap();
    nb.step_page(b.clone(), false).unwrap();
    assert_eq!(look(), "C A B");
    let f = nb.create_folder(None, "F".into()).unwrap();
    assert!(nb.tree().unwrap().iter().any(|p| p.id == f && p.folder));
    nb.move_page_to(a.clone(), Some(f.clone())).unwrap();
    nb.move_page_to(c.clone(), Some(f.clone())).unwrap();
    assert_eq!(look(), "B F -A -C");
    assert!(nb.move_page_to(f.clone(), Some(a.clone())).is_err());
    nb.empty_folder(f).unwrap();
    assert_eq!(look(), "B A C");
    let s = nb.create_section("S".into()).unwrap();
    nb.move_page_to(b.clone(), Some(s.clone())).unwrap();
    assert_eq!(look(), "Páginas -A -C S -B");
    let first = nb.tree().unwrap().remove(0).id;
    assert!(nb.loose_section(s.clone()).is_err());
    nb.delete_section(first, Some(s.clone())).unwrap();
    assert_eq!(look(), "S -B -A -C");
    nb.loose_section(s).unwrap();
    assert_eq!(look(), "B A C");
}

/// The properties of a page, its description and how a block is painted.
#[test]
fn a_page_has_properties() {
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Viaje".into()).unwrap();
    for kind in ["date", "status", "number", "checkbox"] {
        nb.prop_act(page.clone(), PropAct::Add { kind: kind.into() }).unwrap();
    }
    let props = || nb.page(page.clone()).unwrap().props;
    let id: Vec<String> = props().into_iter().map(|p| p.id).collect();
    let act = |a| nb.prop_act(page.clone(), a);
    act(PropAct::Day { id: id[0].clone(), day: Some("2026-12-30".into()) }).unwrap();
    let first = props()[1].options[0].clone();
    act(PropAct::Choose { id: id[1].clone(), option: first.clone() }).unwrap();
    act(PropAct::Write { id: id[2].clone(), text: "3,5".into() }).unwrap();
    assert!(act(PropAct::Write { id: id[2].clone(), text: "tres".into() }).is_err());
    let p = props();
    assert_eq!((p[0].day.as_deref(), p[1].said.as_deref(), p[2].text.as_str(), p[3].shown), (Some("2026-12-30"), Some(first.as_str()), "3,5", false));
    act(PropAct::Kind { id: id[1].clone(), kind: "multi_select".into() }).unwrap();
    act(PropAct::Choose { id: id[1].clone(), option: "Nueva".into() }).unwrap();
    assert_eq!(props()[1].chosen, [first, "Nueva".into()]);
    act(PropAct::Step { id: id[3].clone(), up: true }).unwrap();
    act(PropAct::Seen { id: id[0].clone(), seen: "hidden".into() }).unwrap();
    act(PropAct::Delete { id: id[2].clone() }).unwrap();
    assert_eq!(props().iter().map(|p| (p.id.as_str(), p.shown)).collect::<Vec<_>>(), [(id[0].as_str(), false), (id[1].as_str(), true), (id[3].as_str(), false)]);

    nb.describe(page.clone(), " A pie ".into()).unwrap();
    assert_eq!(nb.page(page.clone()).unwrap().description.as_deref(), Some("A pie"));
    nb.describe(page.clone(), "  ".into()).unwrap();
    assert_eq!(nb.page(page.clone()).unwrap().description, None);

    let b = nb.page(page.clone()).unwrap().rows[0].id.clone();
    nb.block_look(page.clone(), b.clone(), Some("error".into()), None, 1.3).unwrap();
    let r = nb.page(page.clone()).unwrap().rows.remove(0);
    assert_eq!((r.tint.as_deref(), r.ground, r.scale), (Some("error"), None, 1.3));
    nb.undo(page.clone()).unwrap();
    assert_eq!(nb.page(page.clone()).unwrap().rows[0].tint, None);
}

/// A locked page is only read, two blocks say the same, and a link from outside is only an address.
#[test]
fn locked_synced_and_linked() {
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let page = |t: &str| nb.create_page(None, t.into()).unwrap();
    let (a, b) = (page("Una"), page("Otra"));
    let id = || folio_cloud_proto::Uuid::new_v4().to_string();
    let (one, two) = (id(), id());
    nb.add(a.clone(), None, "paragraph".into(), "igual".into(), None, one.clone()).unwrap();
    nb.sync_block(a.clone(), one.clone(), b.clone(), two.clone()).unwrap();
    nb.write_text(b.clone(), two.clone(), "igual".into(), "lo mismo".into()).unwrap();
    let row = |p: &str, b: &str| nb.page(p.into()).unwrap().rows.into_iter().find(|r| r.id == b).unwrap();
    assert_eq!((row(&a, &one).text.as_str(), row(&a, &one).twins), ("lo mismo", 2));
    nb.unsync_block(b.clone(), two.clone()).unwrap();
    nb.write_text(b.clone(), two.clone(), "lo mismo".into(), "aparte".into()).unwrap();
    assert_eq!((row(&a, &one).text.as_str(), row(&b, &two).twins), ("lo mismo", 0));

    nb.lock_page(a.clone(), true).unwrap();
    let v = nb.page(a.clone()).unwrap();
    assert!(v.locked && !v.writable && v.may_lock);
    nb.lock_page(a.clone(), false).unwrap();
    assert!(nb.page(a.clone()).unwrap().writable);

    let to = |l: &str| folio_mobile::link_target(l.into());
    let l = nb.outside(a.clone(), Some(one.clone()));
    let t = to(&l).unwrap();
    assert_eq!((t.page, t.notebook, t.block), (a, Some(nb.id()), Some(one)));
    for bad in ["https://folio.com.es", "folio://delete/x", "folio://open/", "folio://open/../x", "folio://open/a b", "folio://open/a#b/c"] {
        assert!(to(bad).is_none(), "{bad}");
    }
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
    let look = || nb.kanban(page.clone(), b.clone(), today.clone(), None).unwrap();
    let act = |a: Do| nb.kanban_act(page.clone(), b.clone(), today.clone(), a, None).unwrap();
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
    // Its description, by blocks.
    let about = || nb.inside(page.clone(), t.clone()).unwrap().lists.remove(0);
    let say = |a: InnerAct| nb.inner_act(page.clone(), t.clone(), a).unwrap();
    let l = about();
    assert_eq!(l.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["Dos manos", "de blanco"]);
    say(InnerAct::Add { list: 0, after: Some(l[1].id.clone()), id: "luego".into(), kind: "paragraph".into() });
    say(InnerAct::Write { list: 0, id: "luego".into(), base: String::new(), text: "y secar".into() });
    // Plain lines are words, and its blocks are still called the same.
    let m = nb.task_more(page.clone(), t.clone()).unwrap();
    assert_eq!((m.description.as_str(), m.rich, about()[2].id.as_str(), &about()[0].id), ("Dos manos\nde blanco\ny secar", false, "luego", &l[0].id));
    say(InnerAct::Kind { list: 0, id: "luego".into(), kind: "todo".into() });
    say(InnerAct::Tick { list: 0, id: "luego".into(), on: true });
    let m = nb.task_more(page.clone(), t.clone()).unwrap();
    assert_eq!((m.description.as_str(), m.rich, about()[2].done), ("Dos manos\nde blanco\n- [x] y secar", true, true));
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
    assert_eq!(nb.ties(c).unwrap().here.len(), 1);
}

/// Columns and the button that puts what it has.
/// A table, or anything, in a column is a block of the page, that goes with its columns.
#[test]
fn any_block_goes_in_a_column() {
    use folio_mobile::InnerAct as Do;
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Obra".into()).unwrap();
    let id = || folio_cloud_proto::Uuid::new_v4().to_string();
    let (c, d, e, z) = (id(), id(), id(), id());
    nb.add(page.clone(), None, "column_list".into(), String::new(), None, c.clone()).unwrap();
    nb.add(page.clone(), Some(c.clone()), "paragraph".into(), "después".into(), None, z.clone()).unwrap();
    let rows = || nb.page(page.clone()).unwrap().rows;
    let col = |i: usize| nb.inside(page.clone(), c.clone()).unwrap().lists[i].iter().map(|r| (r.kind.clone(), r.lead.is_some())).collect::<Vec<_>>();
    for (b, kind) in [(&d, "database"), (&e, "equation")] {
        nb.add(page.clone(), Some(c.clone()), kind.into(), String::new(), None, b.clone()).unwrap();
        nb.into_column(page.clone(), c.clone(), 1, b.clone()).unwrap();
    }
    assert_eq!(col(1), [("database".to_string(), true), ("equation".into(), true)], "the empty line is not kept");
    let seen = || rows().into_iter().filter(|r| r.lead.is_none()).map(|r| r.id).collect::<Vec<_>>();
    let at = |b: &str| seen().iter().position(|x| x == b).unwrap();
    assert_eq!(at(&z), at(&c) + 1);
    // They move, are copied and go together.
    nb.shift(page.clone(), z.clone(), -1).unwrap();
    assert_eq!((at(&c), col(1).len()), (at(&z) + 1, 2));
    nb.shift(page.clone(), c.clone(), -1).unwrap();
    assert_eq!((at(&z), col(1).len()), (at(&c) + 1, 2));
    nb.shift(page.clone(), e.clone(), -1).unwrap();
    assert_eq!(col(1)[0].0, "equation");
    nb.indent(page.clone(), z.clone(), 1).unwrap();
    assert_eq!(col(1).len(), 2);
    assert_eq!(rows().iter().find(|r| r.id == z).unwrap().depth, 0, "what is after the columns does not go in them");
    nb.duplicate(page.clone(), vec![c.clone()]).unwrap();
    assert_eq!(rows().iter().filter(|r| r.kind == "database").count(), 2);
    assert_eq!(rows().iter().filter(|r| r.kind == "column_list").count(), 2);
    nb.undo(page.clone()).unwrap();
    nb.delete_block(page.clone(), d.clone()).unwrap();
    assert_eq!(col(1), [("equation".to_string(), true)]);
    nb.inner_act(page.clone(), c.clone(), Do::Widths { shares: vec![0.3, 0.7] }).unwrap();
    assert!((nb.inside(page.clone(), c.clone()).unwrap().shares[0] - 0.3).abs() < 0.001);
    let all = rows().len();
    nb.ungroup(page.clone(), c.clone()).unwrap();
    assert_eq!(rows().len(), all - 1);
    assert!(rows().iter().all(|r| r.lead.is_none() && r.depth == 0) && rows().iter().any(|r| r.kind == "equation"));
    nb.undo(page.clone()).unwrap();
    assert_eq!(col(1), [("equation".to_string(), true)]);
    nb.delete_block(page.clone(), c.clone()).unwrap();
    assert!(rows().iter().all(|r| r.kind != "equation"), "what a column has goes with it");
}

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
    assert!(look(&c).grows && look(&c).shrinks);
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

/// Webs, other pages and the way to them, inside a page.
#[test]
fn what_is_put_in_a_page() {
    use std::io::{Read, Write};
    // A web of this computer, asked for once: its page, its icon and its picture.
    let web = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", web.local_addr().unwrap());
    let said = format!("<html><head><title>Riego por goteo</title><meta property=\"og:description\" content=\"Cómo se monta\"><meta property=\"og:image\" content=\"{at}/foto.png\"></head></html>");
    std::thread::spawn(move || {
        for c in web.incoming() {
            let mut c = c.unwrap();
            let mut b = [0; 2048];
            let n = c.read(&mut b).unwrap();
            let ask = String::from_utf8_lossy(&b[..n]).to_string();
            let (kind, body): (_, &[u8]) = if ask.starts_with("GET / ") { ("text/html", said.as_bytes()) } else { ("image/png", b"\x89PNG\r\n\x1a\nuno") };
            write!(c, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            c.write_all(body).unwrap();
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Huerto".into()).unwrap();
    let rows = || nb.page(page.clone()).unwrap().rows;
    let id = || folio_cloud_proto::Uuid::new_v4().to_string();

    let card = id();
    let empty = rows()[0].id.clone();
    nb.add_web(page.clone(), Some(empty), "bookmark".into(), format!("{at}/"), card.clone()).unwrap();
    assert_eq!(rows().len(), 1, "it takes the place of the empty paragraph");
    nb.keep_web(page.clone(), card.clone()).unwrap();
    let r = rows()[0].clone();
    assert_eq!((r.label.as_str(), r.detail.as_deref(), r.way.as_deref()), ("Marcador web · Riego por goteo", Some("Cómo se monta"), Some(&*format!("{at}/"))));
    assert!(nb.picture(r.picture.unwrap()).unwrap().is_some() && r.badge.is_some());
    assert!(nb.add_web(page.clone(), None, "embed".into(), "file:///etc/passwd".into(), id()).is_err());

    // Another page, seen in this one.
    let other = nb.create_page(None, "Semillas".into()).unwrap();
    let first = nb.page(other.clone()).unwrap().rows[0].clone();
    nb.write_text(other.clone(), first.id, first.text, "Tomate y albahaca".into()).unwrap();
    let inside = id();
    nb.add_page_embed(page.clone(), Some(card), other.clone(), inside.clone()).unwrap();
    let e = nb.embedded(page.clone(), inside.clone()).unwrap().unwrap();
    assert_eq!((e.title.as_str(), e.rows[0].text.as_str(), e.rows[0].writable, e.expanded), ("Semillas", "Tomate y albahaca", false, false));
    nb.expand_embed(page.clone(), inside.clone(), true).unwrap();
    assert!(nb.embedded(page.clone(), inside.clone()).unwrap().unwrap().expanded);
    nb.trash_page(other).unwrap();
    assert!(nb.embedded(page.clone(), inside.clone()).unwrap().is_none());

    // One below, and what is drawn from the page itself.
    let child = nb.add_child(page.clone(), Some(inside), id()).unwrap();
    assert_eq!(nb.tree().unwrap().iter().find(|p| p.id == child).unwrap().parent.as_deref(), Some(&*page));
    assert_eq!(rows().last().unwrap().way.as_deref(), Some(&*format!("folio://open/{child}")));
    nb.add(page.clone(), None, "toc".into(), String::new(), None, id()).unwrap();
    nb.add(page.clone(), None, "breadcrumb".into(), String::new(), None, id()).unwrap();
    assert_eq!(rows().iter().map(|r| r.kind.as_str()).collect::<Vec<_>>(), ["bookmark", "pageEmbed", "child_page", "toc", "breadcrumb"]);
}

#[test]
fn code_pictures_and_markdown() {
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Huerto".into()).unwrap();
    let rows = || nb.page(page.clone()).unwrap().rows;
    let id = || folio_cloud_proto::Uuid::new_v4().to_string();

    // Markdown takes the place of the empty paragraph, and goes out as it came in.
    let md = "## Riego\n\n- Tomates\n    - Cada día\n- [ ] Comprar\n\n```rust\nfn agua() {}\n```\n\n| Qué | Cuándo |\n| --- | --- |\n| Agua | Lunes |";
    let last = nb.paste_markdown(page.clone(), Some(rows()[0].id.clone()), md.into()).unwrap();
    let all = rows();
    assert_eq!(all.iter().map(|r| r.kind.as_str()).collect::<Vec<_>>(), ["h2", "bullet", "bullet", "todo", "code", "table"]);
    assert_eq!((last.as_ref(), all[2].depth, all[4].language.as_deref()), (Some(&all[5].id), 1, Some("rust")));
    let out = nb.as_markdown(page.clone(), vec![]).unwrap();
    for part in ["## Riego", "- Tomates", "fn agua() {}", "| Agua | Lunes |"] {
        assert!(out.contains(part), "{part} in {out}");
    }
    assert_eq!(nb.as_markdown(page.clone(), vec![all[0].id.clone()]).unwrap(), "## Riego");

    nb.set_language(page.clone(), all[4].id.clone(), "python".into()).unwrap();
    assert_eq!(rows()[4].language.as_deref(), Some("python"));
    assert!(nb.set_language(page.clone(), all[0].id.clone(), "python".into()).is_err());

    // A table is text, and a table again.
    nb.set_kind(page.clone(), all[5].id.clone(), "paragraph".into()).unwrap();
    assert!(rows()[5].text.starts_with("| Qué"), "{}", rows()[5].text);
    nb.set_kind(page.clone(), all[5].id.clone(), "table".into()).unwrap();
    assert!(rows()[5].kind == "table" && nb.as_markdown(page.clone(), vec![all[5].id.clone()]).unwrap().contains("| Agua | Lunes |"));

    let png = b"\x89PNG\r\n\x1a\nuno".to_vec();
    let pic = id();
    nb.add_picture(page.clone(), last, png.clone(), "foto.png".into(), pic.clone()).unwrap();
    assert_eq!(rows()[6].wide, 1.);
    nb.set_picture_width(page.clone(), pic.clone(), 0.5).unwrap();
    assert_eq!(rows()[6].wide, 0.5);
    nb.set_picture_width(page.clone(), pic, 1.).unwrap();
    assert_eq!(rows()[6].wide, 1.);

    // A picture is an icon too, of the page and of a callout.
    let icon = nb.keep_icon(png).unwrap();
    assert!(nb.keep_icon(b"nada".to_vec()).is_err());
    nb.set_icon(page.clone(), Some(icon.clone())).unwrap();
    assert_eq!(nb.page(page.clone()).unwrap().icon.as_ref(), Some(&icon));
    nb.set_kind(page.clone(), all[0].id.clone(), "callout".into()).unwrap();
    nb.set_block_icon(page.clone(), all[0].id.clone(), Some("🌱".into())).unwrap();
    assert_eq!(rows()[0].icon.as_deref(), Some("🌱"));
    assert_eq!(nb.picture_icons().unwrap(), [icon]);
}

#[test]
fn backups_and_what_is_left_of_a_damaged_one() {
    use std::io::{Seek, SeekFrom, Write};
    let (dir, scratch) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let password = random();
    let nb = folio.create_locked("Diario".into(), password.clone()).unwrap().notebook;
    let id = nb.id();
    let page = nb.create_page(None, "Hoja".into()).unwrap();
    nb.set_copies(true, 60, 2);
    nb.copy_if_due();
    let plans = nb.copy_plans().unwrap();
    assert!(plans.on && plans.last_ms.is_some() && plans.error.is_none() && plans.server.is_none(), "{plans:?}");
    // Not again until there is something new, unless it is asked for; and only two are kept.
    nb.copy_if_due();
    assert_eq!(nb.copies(CopyAt::Here).unwrap().len(), 1);
    for _ in 0..2 {
        std::thread::sleep(std::time::Duration::from_millis(1100));
        nb.copy_now(CopyAt::Here, Carrying::new()).unwrap();
    }
    let all = nb.copies(CopyAt::Here).unwrap();
    assert_eq!((all.len(), all[0].notebook.as_deref()), (2, Some("Diario")));
    let look = folio.look_copy(all[0].id.clone(), Carrying::new()).unwrap();
    assert!(look.locked && look.notebook == "Diario");
    nb.delete_copy(CopyAt::Here, all[1].id.clone()).unwrap();
    assert!(nb.delete_copy(CopyAt::Here, dir.path().join("x").to_string_lossy().into()).is_err());
    let other = folio.restore_copy(all[0].id.clone(), Carrying::new()).unwrap();
    assert_ne!(other, id);
    assert!(matches!(folio.open(other.clone(), None), Err(Problem::NeedsPassword { .. })));
    assert!(folio.open(other, Some(password.clone())).unwrap().page(page.clone()).is_ok());
    drop(nb);
    folio.close_notebook();

    // A file that is not one.
    let no = scratch.path().join("no.foliobackup");
    std::fs::write(&no, b"nothing").unwrap();
    assert!(folio.look_copy(no.to_string_lossy().into(), Carrying::new()).is_err());

    // A page of the file is lost.
    let db = dir.path().join("notebooks").join(&id).join("notebook.db");
    let mut f = std::fs::OpenOptions::new().write(true).open(&db).unwrap();
    let whole = f.metadata().unwrap().len();
    f.seek(SeekFrom::Start(whole / 2 / 4096 * 4096)).unwrap();
    f.write_all(&[7u8; 4096]).unwrap();
    drop(f);
    let r = folio.open(id.clone(), Some(password.clone()));
    assert!(matches!(r, Err(Problem::Damaged { .. })) || r.is_ok(), "{:?}", r.err());
    drop(r);
    folio.close_notebook();
    assert_eq!(folio.last_copy(id.clone()).unwrap().id, all[0].id);
    assert!(folio.rescue(id.clone(), None).is_err() && folio.rescue(id.clone(), Some(random())).is_err());
    let saved = folio.rescue(id, Some(password.clone())).unwrap();
    assert!(folio.open(saved.notebook, Some(password)).is_ok());
}

#[test]
fn out_and_in_again() {
    let (dir, scratch) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Hoja".into()).unwrap();
    nb.create_page(Some(page.clone()), "Dentro".into()).unwrap();
    let out = scratch.path().join("out");
    std::fs::create_dir_all(&out).unwrap();
    for format in ["markdown", "html", "pdf", "text"] {
        let r = nb.export_pages(Some(page.clone()), true, format.into(), out.to_string_lossy().into(), None, Carrying::new()).unwrap();
        assert!(std::path::Path::new(&r.file.unwrap()).exists(), "{format}");
    }
    let md = scratch.path().join("Notas.md");
    std::fs::write(&md, "# Notas\n\n- [ ] uno\n").unwrap();
    let files = vec![md.to_string_lossy().to_string()];
    assert!(loose_pages(files.clone()));
    let r = nb.import_pages(files.clone(), None, scratch.path().to_string_lossy().into(), Carrying::new()).unwrap();
    assert!(nb.page(r.page.unwrap()).is_ok());
    let new = folio.import_notebook(files, "Otra".into(), scratch.path().to_string_lossy().into(), Carrying::new()).unwrap();
    assert!(folio.open(new.notebook, None).is_ok());
}

#[test]
fn files_in_folders() {
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Papeles".into()).unwrap();
    let put = |name: &str| {
        let f = dir.path().join(name);
        std::fs::write(&f, format!("what {name} says")).unwrap();
        f.to_str().unwrap().to_string()
    };
    nb.add_file(page.clone(), None, put("suelto.txt"), "f".into()).unwrap();
    nb.add(page.clone(), Some("f".into()), "drive".into(), String::new(), None, "d".into()).unwrap();
    let look = |at: Option<&str>, find: &str| nb.drive(page.clone(), "d".into(), at.map(Into::into), find.into()).unwrap();
    let act = |a: DriveAct| nb.drive_act(page.clone(), "d".into(), a).unwrap();
    assert_eq!(look(None, "").total, 0);

    act(DriveAct::Folder { parent: None, name: "Facturas".into() });
    let bills = look(None, "").folders[0].id.clone();
    act(DriveAct::Folder { parent: Some(bills.clone()), name: "2026".into() });
    act(DriveAct::Paint { id: bills.clone(), color: Some("#4CAF50".into()) });
    nb.drive_add(page.clone(), "d".into(), Some(bills.clone()), put("luz.pdf")).unwrap();
    let root = look(None, "");
    assert_eq!((root.folders[0].color.as_deref(), root.folders[0].files, root.folders[0].folders, root.total), (Some("#4CAF50"), 1, 1, 1));
    let inside = look(Some(&bills), "");
    let light = inside.files[0].clone();
    assert_eq!((light.name.as_str(), light.kind.as_str(), light.bytes, inside.path.len()), ("luz.pdf", "file", Some(17), 1));
    let out = dir.path().join("out");
    nb.file_out(light.hash.clone().unwrap(), out.to_str().unwrap().into()).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), b"what luz.pdf says");

    // What is found says where it is; a folder does not go inside of itself.
    assert_eq!(look(None, "LUZ").files[0].inside, "Facturas");
    assert!(nb.drive_places(page.clone(), "d".into(), bills.clone()).unwrap().is_empty());
    let year = nb.drive_places(page.clone(), "d".into(), light.id.clone()).unwrap()[1].id.clone();
    act(DriveAct::Move { id: light.id.clone(), to: Some(year.clone()) });
    act(DriveAct::Rename { id: light.id.clone(), name: "luz de enero.pdf".into() });
    assert_eq!(look(Some(&year), "").files[0].name, "luz de enero.pdf");

    // Those of the pages, once.
    let found = nb.drive_found(page.clone(), "d".into()).unwrap();
    assert_eq!(found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["suelto.txt"]);
    act(DriveAct::Bring { blocks: found, to: None });
    assert!(nb.drive_found(page.clone(), "d".into()).unwrap().is_empty());

    // A folder that goes leaves its files, and everything comes back.
    act(DriveAct::Drop { id: bills });
    let root = look(None, "");
    assert_eq!((root.folders.len(), root.files.len()), (0, 2));
    nb.undo(page.clone()).unwrap();
    assert_eq!(look(None, "").folders.len(), 1);
}

/// A PDF of one page made by hand: two lines of text, the first one highlighted, and a note.
fn sample(extra: &str) -> Vec<u8> {
    let content = "BT /F1 20 Tf 50 700 Td (Hola mundo) Tj 0 -30 Td (Segunda l\\355nea) Tj ET";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> {extra} >>"),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut at = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1).bytes());
    at.iter().for_each(|a| out.extend(format!("{a:010} 00000 n \n").bytes()));
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF", at.len() + 1).bytes());
    out
}

const MARKS: &str = "/Annots [ << /Type /Annot /Subtype /Text /Rect [300 600 320 620] /Contents (Preguntar a Eva) >> \
    << /Type /Annot /Subtype /Highlight /Rect [50 695 160 720] /QuadPoints [50 720 95 720 50 695 95 695] /C [1 0.9 0] /Contents <FEFF00A1004F006A006F0021> >> \
    << /Type /Annot /Subtype /Link /Rect [0 0 10 10] >> ]";

#[test]
fn a_pdf_is_seen_in_its_page() {
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().join("d").to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let page = nb.create_page(None, "Obra".into()).unwrap();
    let put = |name: &str, bytes: &[u8]| {
        let at = dir.path().join(name);
        std::fs::write(&at, bytes).unwrap();
        nb.add_file(page.clone(), None, at.to_str().unwrap().into(), name.into()).unwrap();
        nb.page(page.clone()).unwrap().rows.into_iter().find(|r| r.id == name).unwrap()
    };
    let r = put("plano.pdf", &sample(MARKS));
    // A PDF is a card until it is asked for; a sound plays there from the first.
    assert_eq!((r.seen, put("voz.mp3", b"x").seen, put("lista.zip", b"x").seen), (Some(false), Some(true), None));
    let seen = |id: &str| nb.page(page.clone()).unwrap().rows.into_iter().find(|r| r.id == id).unwrap().seen;
    nb.see_in_page(page.clone(), "plano.pdf".into(), true).unwrap();
    nb.see_in_page(page.clone(), "voz.mp3".into(), false).unwrap();
    assert_eq!((seen("plano.pdf"), seen("voz.mp3")), (Some(true), Some(false)));
    nb.see_in_page(page.clone(), "plano.pdf".into(), false).unwrap();
    assert_eq!(seen("plano.pdf"), Some(false));

    let d = nb.pdf(r.file.unwrap()).unwrap();
    assert_eq!(d.sizes(), [PdfSize { width: 600., height: 800. }]);
    let p = d.draw(0, 0.5).unwrap();
    assert_eq!((p.width, p.height, p.rgba.len()), (300, 400, 300 * 400 * 4));
    assert!(d.draw(4, 1.).is_none());
    assert_eq!((d.find("LINEA".into()).len(), d.find("nada".into()).len()), (1, 0));
    assert!(d.pick(0, 0., 95., 90., 128.).unwrap().text.starts_with("Hola mundo"));
    assert_eq!(d.left_on_it(), PdfMarks { marks: 1, notes: 1 });
    // Its marks, under it, and its text.
    assert_eq!(nb.bring_pdf(page.clone(), "plano.pdf".into(), d.clone(), true).unwrap(), 3);
    let rows = nb.page(page.clone()).unwrap().rows;
    let at = rows.iter().position(|r| r.id == "plano.pdf").unwrap();
    assert_eq!(rows[at + 1..at + 4].iter().map(|r| (r.kind.as_str(), r.text.as_str())).collect::<Vec<_>>(), [("quote", "Hola (pág. 1)"), ("paragraph", "¡Ojo!"), ("paragraph", "Preguntar a Eva (pág. 1)")]);
    assert_eq!(nb.bring_pdf(page.clone(), "plano.pdf".into(), d, false).unwrap(), 1);
    assert!(nb.pdf(put("roto.pdf", b"hola").file.unwrap()).is_err());
}
