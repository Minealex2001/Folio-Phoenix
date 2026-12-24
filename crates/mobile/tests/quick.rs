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
    fn changed(&self, _: Vec<String>, _: bool) {}
    fn files(&self) {}
    fn sync(&self, _: SyncNow) {}
    fn signed_out(&self) {}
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
