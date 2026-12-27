//! Old Flutter notebooks («Folio anterior»), encrypted or not. The fixtures in
//! `fixtures/old_vaults` were written by the OLD APP'S OWN CODE (`tools/old-vault-fixtures`):
//! its VaultCrypto (Argon2id + AES-256-GCM), VaultPayload JSON and VaultPayloadToTree. Content
//! is invented. Password of every encrypted one: `PW`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use folio_store::oldvault::{OldFormat, OldStage, OldVault, OldVaultError, find_old_vaults, probe_old_vault, unlock_old_vault};
use folio_store::{Cancelled, KdfParams, Store, StoreOptions};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const PW: &str = "Contraseña de prueba ñandú 🦜 42";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/old_vaults")
}

fn hashes(dir: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, d: &Path, out: &mut BTreeMap<String, String>) {
        for e in fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                let h = Sha256::digest(fs::read(&p).unwrap());
                out.insert(p.strip_prefix(base).unwrap().display().to_string(), h.iter().map(|b| format!("{b:02x}")).collect());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn vault(id: &str) -> OldVault {
    find_old_vaults(&fixtures()).into_iter().find(|v| v.id == id).unwrap()
}

fn all_text(s: &Store) -> String {
    let mut out = String::new();
    for e in s.page_tree().unwrap() {
        out.push_str(&e.meta.title);
        out.push('\n');
        for b in s.load_blocks(&e.meta.id).unwrap() {
            out.push_str(&format!("[{}{}] {}\n", b.kind, b.checked.map(|c| if c { " x" } else { " _" }).unwrap_or(""), b.text));
        }
    }
    out
}

fn import(v: &OldVault, pw: Option<&str>, into: Store) -> (Store, folio_store::ImportReport) {
    let mut s = into;
    let key = pw.map(|p| unlock_old_vault(v, p).unwrap());
    let rep = s.import_old_vault(v, key.as_ref(), &mut |_, _, _| true).unwrap();
    (s, rep)
}

#[test]
fn lists_every_notebook_without_its_password() {
    let before = hashes(&fixtures());
    let vs = find_old_vaults(&fixtures());
    let got: BTreeMap<String, (String, bool, Option<u8>, OldFormat)> =
        vs.iter().map(|v| (v.id.clone(), (v.label(), v.encrypted, v.kdf, v.format))).collect();
    assert_eq!(got.len(), 6, "{got:?}");
    assert_eq!(got["v0-legacy"], ("Antigua sin versión".into(), true, Some(0), OldFormat::Monolithic));
    assert_eq!(got["v0-balanced"], ("Equilibrada".into(), true, Some(1), OldFormat::Monolithic));
    assert_eq!(got["v0-hardened"], ("Reforzada".into(), true, Some(2), OldFormat::Monolithic));
    assert_eq!(got["v1-hardened"], ("Migrada al árbol".into(), true, Some(2), OldFormat::Tree));
    assert_eq!(got["v1-balanced"], ("Migrada equilibrada".into(), true, Some(1), OldFormat::Tree));
    assert_eq!(got["v0-plain"], ("Sin cifrar antigua".into(), false, None, OldFormat::Monolithic));
    // the folio_vaults folder and a single notebook folder work too
    assert_eq!(find_old_vaults(&fixtures().join("folio_vaults")).len(), 6);
    assert_eq!(find_old_vaults(&fixtures().join("folio_vaults/v0-plain")).len(), 1);
    assert!(probe_old_vault(&fixtures()).is_err());
    assert_eq!(hashes(&fixtures()), before);
}

#[test]
fn every_profile_and_format_imports_with_the_right_password_only() {
    let before = hashes(&fixtures());
    for id in ["v0-legacy", "v0-balanced", "v0-hardened", "v1-hardened", "v1-balanced", "v0-plain"] {
        let v = vault(id);
        if v.encrypted {
            assert_eq!(unlock_old_vault(&v, "contraseña mala").err(), Some(OldVaultError::WrongPassword), "{id}");
            // no key, no import
            let d = TempDir::new().unwrap();
            let mut s = Store::create(d.path().join("x.folio"), StoreOptions::default()).unwrap();
            assert!(s.import_old_vault(&v, None, &mut |_, _, _| true).is_err());
        }
        let d = TempDir::new().unwrap();
        let s = Store::create(d.path().join("nb.folio"), StoreOptions::default()).unwrap();
        let (s, rep) = import(&v, v.encrypted.then_some(PW), s);
        assert_eq!((rep.pages, rep.pages_load_failed), (6, 0), "{id}");
        let tree = s.page_tree().unwrap();
        assert_eq!(tree.len(), 5, "{id}: the trashed page is not in the tree");
        let titles: Vec<(&str, u32)> = tree.iter().map(|e| (e.meta.title.as_str(), e.depth)).collect();
        assert_eq!(
            titles,
            [("日本語のページ", 0), ("Diario de viaje — Málaga", 0), ("Recetas", 0), ("Subpágina de recetas — ñoquis", 1), ("Página vacía", 0)],
            "{id}: order and hierarchy of the old tree"
        );
        let text = all_text(&s);
        for want in ["[paragraph] Comimos **espetos** y _boquerones_ junto al mar. Café ☕ y churros.", "[todo x] Comprar crema solar", "[todo _] Visitar la Alcazaba", "[quote] 七転び八起き", "[numbered] Añadir los ñoquis"] {
            assert!(text.contains(want), "{id}: missing {want:?} in\n{text}");
        }
        assert_eq!(tree[0].meta.emoji, None);
        assert_eq!(tree[1].meta.emoji.as_deref(), Some("🌊"));
        let nested = s.load_blocks(&tree[1].meta.id).unwrap().into_iter().find(|b| b.text == "Nivel anidado").unwrap();
        assert_eq!(nested.depth, 1);
        let with_files = id == "v0-hardened" || id == "v1-hardened";
        let att = rep.attachments.clone().unwrap_or_default();
        assert_eq!((att.files, att.missing_files), if with_files { (2, 0) } else { (0, 0) }, "{id}");
        assert_eq!(s.list_attachments().unwrap().len(), if with_files { 2 } else { 0 }, "{id}");
        if with_files {
            let png = s.list_attachments().unwrap().into_iter().find(|a| a.original_name.as_deref() == Some("foto-playa.png")).unwrap();
            assert_eq!(s.read_attachment(&png.hash).unwrap(), fs::read(v.dir.join("attachments/foto-playa.png")).unwrap());
        }
        assert!(s.check_consistency().unwrap().is_empty(), "{id}");
    }
    assert_eq!(hashes(&fixtures()), before, "the old notebooks were not modified");
}

#[test]
fn imports_into_an_encrypted_notebook() {
    let d = TempDir::new().unwrap();
    let db = d.path().join("enc.folio");
    let s = Store::create_encrypted_with(&db, StoreOptions::default(), PW, KdfParams::insecure_fast_for_tests()).unwrap();
    let (s, rep) = import(&vault("v0-hardened"), Some(PW), s);
    assert_eq!(rep.pages, 6);
    assert!(all_text(&s).contains("Gazpacho"));
    let png = s.list_attachments().unwrap().into_iter().find(|a| a.original_name.as_deref() == Some("foto-playa.png")).unwrap();
    assert!(s.read_attachment(&png.hash).unwrap().starts_with(b"\x89PNG"));
    drop(s);
    // nothing of the content is readable in the new notebook's files
    fn files(d: &Path, out: &mut Vec<PathBuf>) {
        for e in fs::read_dir(d).unwrap().flatten() {
            if e.path().is_dir() { files(&e.path(), out) } else { out.push(e.path()) }
        }
    }
    let mut all = Vec::new();
    files(d.path(), &mut all);
    for f in all {
        let b = fs::read(&f).unwrap();
        assert!(!b.windows(8).any(|w| w == b"Gazpacho"), "{} holds clear text", f.display());
        assert!(!b.windows(4).any(|w| w == b"\x89PNG"), "{} holds a clear attachment", f.display());
    }
}

/// A copy of one fixture notebook in a temp folder, for damaging it.
fn copy_of(id: &str) -> (TempDir, OldVault) {
    let t = TempDir::new().unwrap();
    let dst = t.path().join(id);
    fn cp(a: &Path, b: &Path) {
        fs::create_dir_all(b).unwrap();
        for e in fs::read_dir(a).unwrap().flatten() {
            if e.path().is_dir() { cp(&e.path(), &b.join(e.file_name())) } else { fs::copy(e.path(), b.join(e.file_name())).unwrap(); }
        }
    }
    cp(&fixtures().join("folio_vaults").join(id), &dst);
    let v = probe_old_vault(&dst).unwrap();
    (t, v)
}

#[test]
fn damaged_files_fail_cleanly() {
    let fresh = |s: &TempDir| Store::create(s.path().join("nb.folio"), StoreOptions::default()).unwrap();
    // truncated vault.bin: authenticated failure, no garbage
    let (_t, v) = copy_of("v0-balanced");
    let bin = v.dir.join("vault.bin");
    let b = fs::read(&bin).unwrap();
    fs::write(&bin, &b[..b.len() / 2]).unwrap();
    let key = unlock_old_vault(&v, PW).unwrap();
    let d = TempDir::new().unwrap();
    let mut s = fresh(&d);
    let e = s.import_old_vault(&v, Some(&key), &mut |_, _, _| true).unwrap_err();
    assert!(matches!(e.downcast_ref::<OldVaultError>(), Some(OldVaultError::Damaged(_))), "{e:#}");
    assert_eq!(s.counts().unwrap().pages, 0);
    // ... but its .bak copy is used, as the old app does
    fs::write(v.dir.join("vault.bin.bak"), &b).unwrap();
    assert_eq!(s.import_old_vault(&v, Some(&key), &mut |_, _, _| true).unwrap().pages, 6);

    // one flipped byte in vault.bin
    let (_t, v) = copy_of("v0-hardened");
    let bin = v.dir.join("vault.bin");
    let mut b = fs::read(&bin).unwrap();
    b[40] ^= 1;
    fs::write(&bin, &b).unwrap();
    let key = unlock_old_vault(&v, PW).unwrap();
    let d = TempDir::new().unwrap();
    let e = fresh(&d).import_old_vault(&v, Some(&key), &mut |_, _, _| true).unwrap_err();
    assert!(matches!(e.downcast_ref::<OldVaultError>(), Some(OldVaultError::Damaged(_))), "{e:#}");

    // vault.keys: a flipped byte cannot be told from a wrong password (AES-GCM); a cut one can
    let (_t, v) = copy_of("v0-legacy");
    let keys = v.dir.join("vault.keys");
    let mut k = fs::read(&keys).unwrap();
    k[50] ^= 1;
    fs::write(&keys, &k).unwrap();
    assert_eq!(unlock_old_vault(&v, PW).err(), Some(OldVaultError::WrongPassword));
    fs::write(&keys, &k[..40]).unwrap();
    assert!(matches!(unlock_old_vault(&v, PW), Err(OldVaultError::Damaged(_))));
    assert!(probe_old_vault(&v.dir).is_err());
}

#[test]
fn cancel_leaves_nothing() {
    for id in ["v0-hardened", "v1-hardened"] {
        let v = vault(id);
        let key = unlock_old_vault(&v, PW).unwrap();
        let d = TempDir::new().unwrap();
        let mut s = Store::create(d.path().join("nb.folio"), StoreOptions::default()).unwrap();
        let mut seen = Vec::new();
        let e = s
            .import_old_vault(&v, Some(&key), &mut |st, done, total| {
                seen.push(st);
                !(st == OldStage::Pages && total > 0 && done == total)
            })
            .unwrap_err();
        assert!(e.is::<Cancelled>(), "{id}: {e:#}");
        assert_eq!(s.counts().unwrap().pages, 0, "{id}: rolled back");
        assert!(s.list_attachments().unwrap().is_empty(), "{id}");
        assert!(seen.contains(&OldStage::Pages), "{id}: {seen:?}");
    }
}

/// The icons the old app imported live in its own folder, not in the notebook.
#[test]
fn imported_icons_come_with_the_notebook() {
    let png = b"\x89PNG\r\n\x1a\n an icon";
    for there in [true, false] {
        let home = TempDir::new().unwrap();
        let nb = home.path().join("folio_vaults/v0-plain");
        fs::create_dir_all(&nb).unwrap();
        for e in fs::read_dir(fixtures().join("folio_vaults/v0-plain")).unwrap().flatten().filter(|e| e.path().is_file()) {
            let b = fs::read(e.path()).unwrap();
            let b = match String::from_utf8(b.clone()) {
                Ok(t) => t.replace("🌊", "custom_icon:ic-1").into_bytes(),
                Err(_) => b,
            };
            fs::write(nb.join(e.file_name()), b).unwrap();
        }
        if there {
            fs::create_dir_all(home.path().join("custom_icons")).unwrap();
            fs::write(home.path().join("custom_icons/ic-1.png"), png).unwrap();
        }
        let v = probe_old_vault(&nb).unwrap();
        let d = TempDir::new().unwrap();
        let (mut s, _) = import(&v, None, Store::create(d.path().join("nb.folio"), StoreOptions::default()).unwrap());
        let icon = s.page_tree().unwrap()[1].meta.emoji.clone();
        if !there {
            assert_eq!(icon, None);
            continue;
        }
        let hash = s.list_attachments().unwrap()[0].hash.clone();
        assert_eq!(icon, Some(format!("attachments/{hash}.png")));
        assert_eq!(s.read_attachment(&hash).unwrap(), png);
        assert_eq!(s.picture_icons().unwrap(), [icon.unwrap()]);
        // nothing but the icon names it: it is kept, and other devices are sent it
        s.gc_attachments_at(i64::MAX, std::time::Duration::ZERO).unwrap();
        assert_eq!(s.sync_attachments_referenced().unwrap(), [hash.clone()]);
        assert!(s.read_attachment(&hash).is_ok());
        assert!(s.check_consistency().unwrap().is_empty());
    }
}

/// Time and memory for a large old notebook (made with `tools/old-vault-fixtures/make.ps1
/// -Large 2000`): `FOLIO_OLD_LARGE=<its folio_vaults/v0-large> cargo test --release -- --ignored`.
#[test]
#[ignore]
fn large_notebook() {
    let Some(dir) = std::env::var_os("FOLIO_OLD_LARGE") else { return };
    let v = probe_old_vault(Path::new(&dir)).unwrap();
    let t = std::time::Instant::now();
    let key = unlock_old_vault(&v, PW).unwrap();
    let kdf = t.elapsed();
    let d = TempDir::new().unwrap();
    let mut s = Store::create(d.path().join("nb.folio"), StoreOptions::default()).unwrap();
    let rep = s.import_old_vault(&v, Some(&key), &mut |_, _, _| true).unwrap();
    s.checkpoint().unwrap();
    println!("kdf {:.0} ms, import {} pages / {} blocks in {:.0} ms (total {:.0} ms)", kdf.as_secs_f64() * 1e3, rep.pages, rep.blocks, rep.elapsed.as_secs_f64() * 1e3, t.elapsed().as_secs_f64() * 1e3);
    if let Some(ms) = std::env::var_os("FOLIO_OLD_LARGE_WAIT") {
        std::thread::sleep(std::time::Duration::from_millis(ms.to_string_lossy().parse().unwrap_or(0)));
    }
}

/// macOS keeps the old app's notebook names in its defaults `.plist` (`UserDefaults.standard`), not in
/// `shared_preferences.json`: `<Library>/Preferences/<bundle id>.plist` next to
/// `<Library>/Application Support/<bundle id>`. Invented content; both plist encodings.
#[test]
fn macos_names_come_from_the_defaults_plist() {
    let id = "com.minealexgames.folio.macos";
    let list = r#"[{"id":"v0-plain","displayName":"Diario del Mac","createdAtMs":1767225600000}]"#;
    for binary in [true, false] {
        let home = TempDir::new().unwrap();
        // the sandboxed layout: ~/Library/Containers/<id>/Data/Library/…
        let lib = home.path().join("Library/Containers").join(id).join("Data/Library");
        let support = lib.join("Application Support").join(id);
        let nb = support.join("folio_vaults/v0-plain");
        fs::create_dir_all(&nb).unwrap();
        for e in fs::read_dir(fixtures().join("folio_vaults/v0-plain")).unwrap().flatten() {
            if e.path().is_file() {
                fs::copy(e.path(), nb.join(e.file_name())).unwrap();
            }
        }
        // without the plist: the neutral name
        assert_eq!(find_old_vaults(&support)[0].label(), "Libreta v0-plain");
        let mut dict = plist::Dictionary::new();
        dict.insert("flutter.folio_vault_registry_v1".into(), plist::Value::String(list.into()));
        dict.insert("flutter.otra_cosa".into(), plist::Value::Boolean(true));
        fs::create_dir_all(lib.join("Preferences")).unwrap();
        let file = lib.join("Preferences").join(format!("{id}.plist"));
        if binary {
            plist::Value::Dictionary(dict).to_file_binary(&file).unwrap();
        } else {
            plist::Value::Dictionary(dict).to_file_xml(&file).unwrap();
        }
        let before = hashes(home.path());
        let vs = find_old_vaults(&support);
        assert_eq!(vs.len(), 1);
        assert_eq!(vs[0].label(), "Diario del Mac", "binary plist: {binary}");
        assert_eq!(hashes(home.path()), before, "nothing written");
        // a damaged plist only means the neutral name
        fs::write(&file, b"bplist00 not really").unwrap();
        assert_eq!(find_old_vaults(&support)[0].label(), "Libreta v0-plain");
    }
}
