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
