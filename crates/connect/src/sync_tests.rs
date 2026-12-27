use std::cell::RefCell;
use std::sync::Mutex;

use super::*;
use crate::{Place, Service, Step};
use folio_interop::task_block::Status;
use folio_store::TaskPriority;

/// A service that lives in memory.
#[derive(Default)]
struct Fake {
    items: Mutex<Vec<Item>>,
    clock: Mutex<i64>,
    refuse: bool,
}

impl Fake {
    fn put(&self, id: &str, title: &str, state: &str) {
        let at = self.tick();
        self.items.lock().unwrap().push(Item { id: id.into(), key: format!("#{id}"), title: title.into(), state: state.into(), done: state == "closed", has_priority: true, has_due: true, made: at, at, ..Default::default() });
    }
    fn tick(&self) -> i64 {
        let mut c = self.clock.lock().unwrap();
        *c += OVERLAP_MS * 3;
        *c
    }
    fn edit(&self, id: &str, f: impl Fn(&mut Item)) {
        let at = self.tick();
        let mut v = self.items.lock().unwrap();
        let i = v.iter_mut().find(|i| i.id == id).unwrap();
        f(i);
        i.at = at;
        i.done = i.state == "closed";
    }
    fn get(&self, id: &str) -> Item {
        self.items.lock().unwrap().iter().find(|i| i.id == id).cloned().unwrap()
    }
}

impl Tracker for Fake {
    fn who(&self) -> Result<String> {
        Ok("yo".into())
    }
    fn places(&self) -> Result<Vec<Place>> {
        Ok(vec![])
    }
    fn states(&self, _: &str) -> Result<Vec<State>> {
        Ok([("open", "Abierta", Some(Status::Todo)), ("label:doing", "doing", None), ("closed", "Cerrada", Some(Status::Done))].map(|(i, n, means)| State { id: i.into(), name: n.into(), means }).to_vec())
    }
    fn items(&self, ask: &Ask) -> Result<Vec<Item>> {
        Ok(self.items.lock().unwrap().iter().filter(|i| ask.since.map_or(!i.done, |s| i.at >= s)).cloned().collect())
    }
    fn item(&self, _: &Ask, id: &str) -> Result<Item> {
        self.items.lock().unwrap().iter().find(|i| i.id == id).cloned().ok_or(Error::Gone)
    }
    fn change(&self, _: &Ask, item: &Item, c: &Change) -> Result<Item> {
        if self.refuse {
            return Err(Error::Refused(422, "no".into()));
        }
        self.edit(&item.id, |i| {
            if let Some(t) = &c.title {
                i.title = t.clone();
            }
            // (a service writes things its own way)
            if let Some(b) = &c.body {
                i.body = format!("{b}\r\n");
            }
            if let Some((_, to)) = &c.state {
                i.state = to.clone();
            }
            if let Some(p) = c.priority {
                i.priority = p;
            }
            if let Some(d) = &c.due {
                i.due = d.clone();
            }
            for (s, d) in &c.steps {
                i.steps.iter_mut().find(|x| x.id == *s).unwrap().done = *d;
            }
        });
        Ok(self.get(&item.id))
    }
    fn create(&self, _: &Ask, want: &Item) -> Result<Item> {
        let id = format!("n{}", self.items.lock().unwrap().len());
        self.put(&id, &want.title, &want.state);
        self.edit(&id, |i| (i.priority, i.due) = (want.priority, want.due.clone()));
        Ok(self.get(&id))
    }
}

/// A page with its board, as the notebook would have it.
struct Page {
    blocks: Vec<Block>,
    n: RefCell<u32>,
    now: i64,
}

impl Page {
    fn new(create: bool) -> Self {
        let columns = kanban::parse_config("").columns;
        let f = Fake::default();
        let link = Link { conn: "c1".into(), service: Service::GitHub, place: Place { id: "folio/app".into(), name: "folio/app".into() }, pulls: false, create, map: linked::guess(&columns, &f.states("").unwrap()), since: None, apart: vec![] };
        let board = Block { id: "board".into(), kind: "kanban".into(), text: linked::with_link("", Some(&link)).unwrap(), depth: 0, checked: None, extra: Default::default() };
        Page { blocks: vec![board], n: RefCell::new(0), now: 1 }
    }
    fn pass_as(&mut self, f: &Fake, me: &str) -> Done {
        self.now += 1000;
        let new_id = || {
            *self.n.borrow_mut() += 1;
            format!("t{}", self.n.borrow())
        };
        let d = Pass { blocks: &self.blocks, board: "board", tracker: f, me, now: self.now, new_id: &new_id, stop: &|| false }.run().unwrap();
        for (id, base, text) in &d.edits {
            let b = self.blocks.iter_mut().find(|b| b.id == *id).unwrap();
            assert_eq!(b.text, *base);
            b.text = text.clone();
        }
        self.blocks.retain(|b| !d.drops.contains(&b.id));
        self.blocks.extend(d.adds.iter().cloned());
        d
    }
    fn pass(&mut self, f: &Fake) -> Done {
        self.pass_as(f, "pc")
    }
    fn task(&self, id: &str) -> task_block::TaskData {
        task_block::parse(&self.text(id)).unwrap()
    }
    fn text(&self, id: &str) -> String {
        self.blocks.iter().find(|b| linked::ext(&b.text).is_some_and(|e| e.id == id)).unwrap().text.clone()
    }
    fn edit(&mut self, id: &str, e: task_block::Edit) {
        let b = self.blocks.iter_mut().find(|b| linked::ext(&b.text).is_some_and(|e| e.id == id)).unwrap();
        b.text = task_block::apply(&b.text, &e).unwrap();
    }
    fn link(&self) -> Link {
        linked::link(&self.blocks[0].text).unwrap()
    }
    fn columns(&self) -> Vec<Column> {
        kanban::parse_config(&self.blocks[0].text).columns
    }
}

fn to(col: &str) -> task_block::Edit {
    task_block::Edit::Column { id: col.into(), status: task_block::column_status(col) }
}

#[test]
fn the_open_ones_come_and_nothing_happens_twice() {
    let (f, mut p) = (Fake::default(), Page::new(false));
    f.put("1", "Uno", "open");
    f.put("2", "Dos", "label:doing");
    f.put("3", "Vieja", "closed");
    assert_eq!(p.link().map, [("todo".to_string(), "open".to_string()), ("in_progress".into(), "label:doing".into()), ("done".into(), "closed".into())]);
    let d = p.pass(&f);
    assert_eq!((d.came, d.changed, d.sent), (2, 0, 0));
    assert_eq!(p.task("2").column.as_deref(), Some("in_progress"));
    // (the closed one says until when it has been looked)
    p.pass(&f);
    // Quiet: nothing is written again.
    let d = p.pass(&f);
    assert!(d.is_empty() && d.failed.is_none(), "{:?}", d.edits);
}

#[test]
fn each_side_changes_what_it_wants_and_only_the_same_field_clashes() {
    let (f, mut p) = (Fake::default(), Page::new(false));
    f.put("1", "Uno", "open");
    p.pass(&f);
    p.edit("1", task_block::Edit::Title("Uno bis".into()));
    p.edit("1", task_block::Edit::Priority(Some("high")));
    f.edit("1", |i| (i.state, i.due) = ("label:doing".into(), Some("2027-01-10".into())));
    let d = p.pass(&f);
    assert_eq!((d.sent, d.clashes), (1, 0));
    assert_eq!((f.get("1").title.as_str(), f.get("1").priority), ("Uno bis", Some(TaskPriority::High)));
    let t = p.task("1");
    assert_eq!((t.title.as_str(), t.column.as_deref(), t.due.as_deref()), ("Uno bis", Some("in_progress"), Some("2027-01-10")));
    assert!(p.pass(&f).is_empty());

    // Now both move it.
    p.edit("1", to("todo"));
    f.edit("1", |i| i.state = "closed".into());
    assert_eq!(p.pass(&f).clashes, 1);
    let c = linked::ext(&p.text("1")).unwrap().clash.unwrap();
    assert_eq!(c.state, Some(("closed".into(), "Cerrada".into())));
    assert_eq!(f.get("1").state, "closed", "nothing is sent until the person says");
    assert_eq!(p.pass(&f).edits.len(), 0, "and it asks once");

    let mut there = Page { blocks: p.blocks.clone(), n: RefCell::new(9), now: p.now };
    let (l, cols) = (p.link(), p.columns());
    let set = |p: &mut Page, here| {
        let b = p.blocks.iter_mut().find(|b| linked::ext(&b.text).is_some()).unwrap();
        b.text = linked::settle(&b.text, here, &l, &cols).unwrap();
    };
    set(&mut there, false);
    assert_eq!(there.task("1").status, Status::Done);
    there.pass(&f);
    assert_eq!(f.get("1").state, "closed");
    set(&mut p, true);
    assert_eq!(p.pass(&f).sent, 1);
    assert_eq!((f.get("1").state.as_str(), p.task("1").column.as_deref()), ("open", Some("todo")));
    assert!(p.pass(&f).is_empty());
}

#[test]
fn descriptions_go_and_come_without_an_endless_echo() {
    let (f, mut p) = (Fake::default(), Page::new(false));
    f.put("1", "Uno", "open");
    f.edit("1", |i| i.body = "Hola **tú**\n\n- a\n- b".into());
    p.pass(&f);
    assert!(p.task("1").description.contains("tú"));
    assert!(p.pass(&f).is_empty());
    p.edit("1", task_block::Edit::Description("Otra cosa".into()));
    assert_eq!(p.pass(&f).sent, 1);
    assert_eq!(f.get("1").body.trim(), "Otra cosa");
    assert!(p.pass(&f).is_empty());
    p.edit("1", task_block::Edit::Description("La mía".into()));
    f.edit("1", |i| i.body = "La suya".into());
    assert_eq!(p.pass(&f).clashes, 1);
}

#[test]
fn deleted_here_stays_deleted_and_deleted_there_stays_here() {
    let (f, mut p) = (Fake::default(), Page::new(true));
    f.put("1", "Uno", "open");
    f.put("2", "Dos", "open");
    p.pass(&f);
    p.blocks.retain(|b| linked::ext(&b.text).is_none_or(|e| e.id != "1"));
    f.edit("1", |i| i.title = "Uno otra vez".into());
    assert_eq!(p.pass(&f).came, 0);
    p.edit("2", task_block::Edit::Title("Dos bis".into()));
    f.items.lock().unwrap().retain(|i| i.id != "2");
    p.pass(&f);
    assert_eq!(p.blocks.len(), 2);
    assert!(p.blocks[1].text.contains("Dos bis") && linked::ext(&p.blocks[1].text).is_none());
    for _ in 0..3 {
        p.pass(&f);
    }
    assert_eq!(f.items.lock().unwrap().len(), 1, "it is not made there again");
    f.put("7", "Nueva", "open");
    assert_eq!(p.pass(&f).came, 1);
}

#[test]
fn a_new_card_is_made_there_once_whoever_looks() {
    let (f, mut p) = (Fake::default(), Page::new(true));
    f.put("1", "Uno", "open");
    p.pass(&f);
    let text = kanban::new_task_text("Mía", &[to("in_progress"), task_block::Edit::Priority(Some("low"))]).unwrap();
    p.blocks.push(Block { id: "x".into(), kind: "task".into(), text, depth: 0, checked: None, extra: Default::default() });
    assert!(p.pass(&f).again);
    assert!(!p.pass_as(&f, "portátil").again, "it is the other's");
    assert_eq!(f.items.lock().unwrap().len(), 1);
    assert_eq!(p.pass(&f).sent, 1);
    let e = linked::ext(&p.blocks.last().unwrap().text).unwrap();
    assert_eq!((f.get(&e.id).title.as_str(), f.get(&e.id).state.as_str()), ("Mía", "label:doing"));
    assert!(p.pass(&f).is_empty());
    // What was there before turning it on stays only here.
    let mut l = p.link();
    p.blocks.push(Block { id: "y".into(), kind: "task".into(), text: kanban::new_task_text("Privada", &[]).unwrap(), depth: 0, checked: None, extra: Default::default() });
    set_apart(&mut l, &p.blocks);
    p.blocks[0].text = linked::with_link(&p.blocks[0].text, Some(&l)).unwrap();
    p.pass(&f);
    p.pass(&f);
    assert_eq!(f.items.lock().unwrap().len(), 2);
}

#[test]
fn the_same_issue_brought_by_two_computers_is_one_card() {
    let (f, mut p) = (Fake::default(), Page::new(false));
    f.put("1", "Uno", "open");
    p.pass(&f);
    let twin = Block { id: "a0".into(), ..p.blocks[1].clone() };
    p.blocks.push(twin);
    p.pass(&f);
    assert_eq!(p.blocks.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["board", "a0"]);
}

#[test]
fn what_cannot_be_sent_waits_and_a_pull_request_is_only_read() {
    let mut f = Fake::default();
    let mut p = Page::new(false);
    f.put("1", "Uno", "open");
    f.put("2", "PR", "open");
    f.edit("2", |i| i.pull = true);
    p.pass(&f);
    f.refuse = true;
    p.edit("1", task_block::Edit::Title("Uno bis".into()));
    p.edit("2", to("done"));
    assert!(p.pass(&f).failed.is_some());
    assert_eq!((p.task("1").title.as_str(), p.task("2").status), ("Uno bis", Status::Done));
    f.refuse = false;
    assert!(p.pass(&f).failed.is_none());
    assert_eq!((f.get("1").title.as_str(), f.get("2").state.as_str()), ("Uno bis", "open"));
    f.edit("2", |i| i.state = "label:doing".into());
    p.pass(&f);
    assert_eq!(p.task("2").status, Status::InProgress);
}

#[test]
fn a_checklist_is_ticked_on_both_sides() {
    let (f, mut p) = (Fake::default(), Page::new(false));
    f.put("1", "Maleta", "open");
    let s = |id: &str, done| Step { id: id.into(), title: id.to_uppercase(), done };
    f.edit("1", |i| i.steps = vec![s("a", true), s("b", false)]);
    p.pass(&f);
    assert_eq!(p.task("1").subtasks.iter().map(|x| (x.title.as_str(), x.done)).collect::<Vec<_>>(), [("A", true), ("B", false)]);
    p.edit("1", task_block::Edit::Subtask(1));
    p.edit("1", task_block::Edit::SubAdd { id: "mía".into(), title: "Solo aquí".into() });
    p.pass(&f);
    assert!(f.get("1").steps[1].done);
    f.edit("1", |i| i.steps = vec![s("b", false), s("c", false)]);
    p.pass(&f);
    assert_eq!(p.task("1").subtasks.iter().map(|x| (x.id.as_str(), x.done)).collect::<Vec<_>>(), [("b", false), ("mía", false), ("c", false)]);
    assert!(p.pass(&f).is_empty());
}
