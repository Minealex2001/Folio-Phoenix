//! What the widgets read and tick, in notebooks that are not the open one.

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

#[test]
fn another_notebook_is_read_and_ticked_without_opening_it() {
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let day = "2026-12-25".to_string();
    let work = folio.create_notebook("Trabajo".into()).unwrap();
    work.catch_task("Enviar el informe hoy".into(), day.clone(), None).unwrap();
    let page = work.create_page(None, "Proyecto".into()).unwrap();
    work.add(page.clone(), None, "kanban".into(), String::new(), None, "board".into()).unwrap();
    let id = work.id();
    drop(work);
    let mut b = [0u8; 12];
    getrandom::fill(&mut b).unwrap();
    let password: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let diary = folio.create_locked("Diario".into(), password).unwrap().notebook.id();
    let home = folio.create_notebook("Casa".into()).unwrap();

    let names = || folio.notebooks_here().into_iter().map(|n| (n.name, n.locked)).collect::<Vec<_>>();
    let was = names();
    assert_eq!(was[0], ("Casa".into(), false));
    assert!(was.contains(&("Diario".into(), true)));
    assert!(folio.aside(diary.clone()).unwrap().is_none() && folio.visit(diary).unwrap().is_none());
    assert!(folio.aside("otra".into()).unwrap().is_none());

    let aside = folio.aside(id.clone()).unwrap().unwrap();
    let t = aside.tasks(false, day.clone()).unwrap().remove(0);
    assert_eq!(aside.boards().unwrap(), [BoardAt { page, block: "board".into(), title: "Proyecto".into() }]);
    aside.set_status(t.page, t.block, "done".into()).unwrap();
    drop(aside);
    // The one of the screens is still the last one, and its own.
    assert_eq!(names(), was);
    assert!(home.tasks(false, day.clone()).unwrap().is_empty());
    assert_eq!(folio.aside(home.id()).unwrap().unwrap().id(), home.id());

    let v = folio.visit(id.clone()).unwrap().unwrap();
    assert!(v.tasks(false, day.clone()).unwrap().is_empty() && v.tasks(true, day).unwrap().len() == 1);
    folio.close_notebook();
    assert_eq!(names(), was);
    assert_eq!(folio.open_last().unwrap().unwrap().name(), "Casa");
}
