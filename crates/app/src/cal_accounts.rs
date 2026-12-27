//! Calendar accounts on the computer: `folio_accounts` does the work (the phone uses the same); here are the notebook it
//! works on, through its writer, and the calendars of the system. Everything here blocks.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use web_time::Duration;

use anyhow::{Result, anyhow};
use folio_accounts as fa;
use folio_core::calendar::{Account, Credentials, ExternalItem, FetchError, FetchErrorKind, ItemData, Registry, SeriesScope, Source, Wall, WriteOp};
use folio_i18n::tr;
use folio_secrets::{Place, SecretStore};
use serde_json::json;
use zeroize::Zeroizing;

use crate::acct_secrets;
use crate::writer::WriterHandle;

pub use fa::{Chosen, Found, http, Synced, account_user, colors_for, default_source, host_of, is_oauth, provider_word, sign_in, sign_in_message, sign_in_oauth, writable};

/// An open notebook, for `folio_accounts`.
struct Open {
    db: PathBuf,
    writer: WriterHandle,
}

fn room(writer: &WriterHandle, db: &Path) -> Open {
    Open { db: db.to_path_buf(), writer: writer.clone() }
}

impl fa::Room for Open {
    fn id(&self) -> String {
        notebook_id(&self.db)
    }
    fn read(&self) -> Result<folio_store::Store> {
        crate::opener::open_reader(&self.db)
    }
    fn write(&self, f: Box<dyn FnOnce(&mut folio_store::Store) -> Result<()> + Send>) -> Result<()> {
        self.writer.run_job_now("account", f).recv_timeout(Duration::from_secs(20)).map_err(|_| anyhow!(tr!("cal-accounts-no-answer")))?.map_err(|e| anyhow!(e))
    }
    fn secrets(&self, place: Place) -> Arc<dyn SecretStore> {
        acct_secrets::store_for(place, &self.db, &self.writer)
    }
    fn best_place(&self) -> Place {
        acct_secrets::probe_keyring();
        acct_secrets::best_place(crate::keys::is_encrypted(&self.db))
    }
}

/// Every provider: subscriptions, accounts and the calendars of the system.
pub fn registry() -> Registry {
    fa::registry().with(Arc::new(crate::syscal::SystemProvider::new(crate::syscal::backend())))
}

/// The id a notebook is known by: the name of its folder (`notebooks/<id>/notebook.db`).
pub fn notebook_id(db: &Path) -> String {
    db.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "libreta".into())
}

/// Where the account's secret lives.
pub fn account_place(a: &Account) -> Place {
    fa::account_place(a)
}

/// The system calendar: check the permission (the system may show its prompt and this waits for the
/// answer) and list its calendars. Nothing is stored. Blocking.
pub fn sign_in_system(reg: &Registry) -> Result<Found, FetchError> {
    let p = reg.get(crate::syscal::PROVIDER).ok_or_else(|| FetchError::new(FetchErrorKind::Config, tr!("cal-accounts-no-account-type")))?;
    let draft = Account { id: format!("acc_{}", crate::ids::uuid_v4()), provider: crate::syscal::PROVIDER.into(), display: String::new(), config: json!({}) };
    let cred = Credentials::new("", "");
    let account = p.discover(&draft, &cred).map_err(|e| fa::log_sign_in("system", &e))?;
    let calendars = p.list_calendars(&account, &cred).map_err(|e| fa::log_sign_in("system", &e))?;
    crate::diag::info("calendar: system account checked", &[("calendars", calendars.len().into())]);
    Ok(Found { account, calendars, password: Zeroizing::new(String::new()) })
}

pub fn reauth_oauth(reg: &Registry, writer: &WriterHandle, db: &Path, account: &Account, tokens: crate::cal_oauth::Tokens) -> Result<(), FetchError> {
    fa::reauth_oauth(reg, &room(writer, db), account, tokens)
}

pub fn save_account(writer: &WriterHandle, db: &Path, place: Place, found: Found, chosen: Vec<Chosen>, default_remote: Option<String>, sort: i64) -> Result<String> {
    fa::save_account(&room(writer, db), place, found, chosen, default_remote, sort)
}

pub fn update_secret(writer: &WriterHandle, db: &Path, account: &Account, password: &str) -> Result<()> {
    fa::update_secret(&room(writer, db), account, password)
}

/// An account was deleted on another computer: its password or token goes from this one too.
pub fn forget_secret(writer: &WriterHandle, db: &Path, account: &str, place: &str) {
    fa::forget_secret(&room(writer, db), account, place)
}

/// [`forget_secret`] for a notebook that is not open.
pub fn forget_secret_closed(db: &Path, account: &str, place: &str) {
    let key = folio_secrets::account_key(&notebook_id(db), account);
    crate::cal_oauth::forget_access(account);
    if let Err(e) = acct_secrets::delete_closed(acct_secrets::place_of(place), db, &key) {
        crate::diag::warn("accounts: could not delete the saved access", &[("account", crate::diag::text(account)), ("error", crate::diag::err(&e))]);
    }
}

pub fn delete_account(writer: &WriterHandle, db: &Path, account: &Account) -> Result<()> {
    fa::delete_account(&room(writer, db), account)
}

pub fn credentials(db: &Path, writer: &WriterHandle, account: &Account) -> Result<Option<Credentials>, FetchError> {
    fa::credentials(&room(writer, db), account)
}

/// Queue a change to an event of an account's calendar. Returns the changes that undo it.
pub fn local_change(writer: &WriterHandle, source_id: &str, op: WriteOp) -> Result<Vec<WriteOp>> {
    fa::local_change(&room(writer, Path::new("")), source_id, op)
}

/// Change or take out (`None`) part of a series. Returns the changes that undo it.
pub fn change_series(writer: &WriterHandle, db: &Path, source_id: &str, id: &str, occ: Wall, to: Option<ItemData>, scope: SeriesScope) -> Result<Vec<WriteOp>> {
    fa::change_series(&room(writer, db), source_id, id, occ, to, scope, &crate::cal_data::offset_at)
}

/// Undo changes made with [`local_change`].
pub fn undo_changes(writer: &WriterHandle, source_id: &str, ops: Vec<WriteOp>) -> Result<()> {
    fa::undo_changes(&room(writer, Path::new("")), source_id, ops)
}

/// The cached copy of an event of an account's calendar, to open it in the sheet or move it.
pub fn cached_item(db: &Path, source_id: &str, id: &str) -> Result<Option<ExternalItem>> {
    fa::find_item(&crate::opener::open_reader(db)?, source_id, id)
}

pub fn sync_source(reg: &Registry, writer: &WriterHandle, db: &Path, source: &Source, now_ms: i64) -> Result<Synced, FetchError> {
    fa::sync_source(reg, &room(writer, db), source, now_ms)
}

/// Refresh one source of the calendar screen, of an account or a subscription. The answer is the name the source gave itself.
pub fn refresh(reg: &Registry, writer: &WriterHandle, db: &Path, source: &Source, now_ms: i64) -> Result<Option<String>, FetchError> {
    fa::refresh(reg, &room(writer, db), source, now_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cal_model as m;
    use folio_core::calendar::{AccountStatus, SeriesScope, SyncState};

    #[test]
    fn notebook_ids_come_from_the_folder() {
        assert_eq!(notebook_id(Path::new("/datos/notebooks/abc-123/notebook.db")), "abc-123");
    }

    fn fake_file(path: &Path, access: &str) {
        let body = format!(
            r##"{{"access":"{access}","calendars":[{{"id":"c1","name":"Trabajo","color":"#3a7bd5","account":"Exchange","events":[{{"id":"e1","title":"Inventada","date":"{}"}}]}},{{"id":"c2","name":"Casa"}}]}}"##,
            {
                let d = folio_log::now_ms().div_euclid(86_400_000) + 2;
                let (y, m, dd) = folio_core::calendar::date::civil_from_days(d);
                format!("{y:04}-{m:02}-{dd:02}")
            }
        );
        folio_store::fs::write(path, body).unwrap();
    }

    /// The system calendar as an account: no secret anywhere, five-minute syncs, a permission taken
    /// away is an error the account explains (never «Volver a iniciar sesión»), and it comes back by
    /// itself once the permission does; forgetting it removes its events.
    #[test]
    fn a_system_calendar_account_needs_no_secret_and_survives_a_revoked_permission() {
        let dir = tempfile::TempDir::new().unwrap();
        let nb = dir.path().join("notebooks").join("nb-sys");
        folio_store::fs::create_dir_all(&nb).unwrap();
        let db = nb.join("notebook.db");
        drop(folio_store::Store::create(&db, folio_store::StoreOptions::default()).unwrap());
        let writer = crate::writer::WriterHandle::spawn(&db, Default::default()).unwrap();
        let json = dir.path().join("syscal.json");
        fake_file(&json, "granted");
        let reg = Registry::new().with(Arc::new(crate::syscal::SystemProvider::new(Arc::new(crate::syscal::Fake::from_file(&json)))));

        let found = sign_in_system(&reg).expect("sign in");
        assert_eq!(found.calendars.len(), 2);
        assert!(found.calendars.iter().all(|c| !c.writable));
        let chosen: Vec<Chosen> = found.calendars.iter().map(|c| Chosen { remote: c.clone(), name: c.name.clone(), color: "info".into(), visible: true }).collect();
        // The keyring place is asked for on purpose: nothing may be written there.
        let id = save_account(&writer, &db, Place::Keyring, found, chosen, None, 0).expect("save");
        let reader = crate::opener::open_reader(&db).unwrap();
        let acct = reader.cal_account(&id).unwrap().unwrap().account;
        assert!(acct.config.get("secret").is_none(), "{}", acct.config);
        assert!(default_source(&acct).is_none());
        let sources: Vec<Source> = reader.cal_account_sources(&id).unwrap().into_iter().map(|(s, _)| s).collect();
        assert!(sources.iter().all(|s| s.interval_min == 5 && !writable(s)));
        drop(reader);
        let cred = credentials(&db, &writer, &acct).unwrap().expect("credentials without a secret");
        let _ = cred;

        let work = sources.iter().find(|s| s.name.starts_with("Trabajo")).unwrap().clone();
        sync_source(&reg, &writer, &db, &work, 1).expect("sync");
        let reader = crate::opener::open_reader(&db).unwrap();
        let items: Vec<ExternalItem> = reader.cal_source_items_between(i64::MIN / 4, i64::MAX / 4).unwrap().into_iter().filter(|(s, _)| *s == work.id).map(|(_, i)| i).collect();
        assert_eq!(items.len(), 1);
        assert!(!items[0].editable);
        drop(reader);

        // Taken away in the system's settings.
        fake_file(&json, "denied");
        let e = sync_source(&reg, &writer, &db, &work, 2).unwrap_err();
        assert_eq!(e.kind, FetchErrorKind::Auth);
        let reader = crate::opener::open_reader(&db).unwrap();
        assert_eq!(reader.cal_account(&id).unwrap().unwrap().status, AccountStatus::Ok, "never «Volver a iniciar sesión»");
        let src = reader.cal_sources().unwrap().into_iter().find(|s| s.id == work.id).unwrap();
        assert_eq!(m::unpack_error(src.last_error.as_deref().unwrap()), ("auth", crate::syscal::no_access().as_str()));
        drop(reader);

        // Given back: the next sync works and clears the error.
        fake_file(&json, "granted");
        sync_source(&reg, &writer, &db, &src, 3).expect("sync after the permission came back");
        let reader = crate::opener::open_reader(&db).unwrap();
        assert!(reader.cal_sources().unwrap().into_iter().find(|s| s.id == work.id).unwrap().last_error.is_none());
        drop(reader);

        delete_account(&writer, &db, &acct).unwrap();
        let reader = crate::opener::open_reader(&db).unwrap();
        assert!(reader.cal_accounts().unwrap().is_empty());
        assert!(reader.cal_sources().unwrap().is_empty());
        assert!(reader.cal_source_items_between(i64::MIN / 4, i64::MAX / 4).unwrap().is_empty());
    }

    /// The whole account path against a real CalDAV server with at least one calendar: sign in,
    /// store, sync, create an event here and send it, change it on the server and sync it back,
    /// forget the account. Ignored by default; the same variables as the core's server test.
    #[test]
    #[ignore = "needs a CalDAV server: FOLIO_TEST_CALDAV_URL/_USER/_PASS"]
    fn an_account_syncs_both_ways() {
        use folio_core::calendar::{ItemData, When, WriteOp};
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let (Some(url), Some(user), Some(pass)) = (env("FOLIO_TEST_CALDAV_URL"), env("FOLIO_TEST_CALDAV_USER"), env("FOLIO_TEST_CALDAV_PASS")) else {
            return;
        };
        let dir = tempfile::TempDir::new().unwrap();
        let nb = dir.path().join("notebooks").join("nb-test");
        folio_store::fs::create_dir_all(&nb).unwrap();
        let db = nb.join("notebook.db");
        drop(folio_store::Store::create(&db, folio_store::StoreOptions::default()).unwrap());
        let writer = crate::writer::WriterHandle::spawn(&db, Default::default()).unwrap();
        let reg = registry();

        let bad = sign_in(&reg, "caldav", &url, &user, Zeroizing::new("no-es-esta".into()));
        assert!(matches!(bad.as_ref().map_err(|e| e.kind), Err(FetchErrorKind::Auth | FetchErrorKind::AuthExpired)), "{:?}", bad.err());
        let found = sign_in(&reg, "caldav", &url, &user, Zeroizing::new(pass.clone())).expect("sign in");
        assert!(!found.calendars.is_empty(), "the server needs a calendar");
        let colors = colors_for(&found.calendars, &[]);
        let chosen: Vec<Chosen> = found
            .calendars
            .iter()
            .zip(colors)
            .map(|(c, k)| Chosen { remote: c.clone(), name: c.name.clone(), color: k.into(), visible: true })
            .collect();
        let first = chosen[0].remote.id.clone();
        let id = save_account(&writer, &db, Place::Session, found, chosen, Some(first.clone()), 0).expect("save");

        let reader = crate::opener::open_reader(&db).unwrap();
        let acct = reader.cal_account(&id).unwrap().unwrap().account;
        assert!(acct.config.get("secret").is_some());
        assert!(!acct.config.to_string().contains(&pass), "the password never goes in the config");
        let src_id = default_source(&acct).expect("default source");
        let src = reader.cal_sources().unwrap().into_iter().find(|s| s.id == src_id).unwrap();
        drop(reader);

        let got = refresh(&reg, &writer, &db, &src, 1).expect("first sync");
        assert_eq!(got, None);

        // An event made in Folio reaches the server.
        let ev = format!("folio-test-{}", crate::ids::uuid_v4());
        let data = ItemData {
            title: "Prueba de Folio".into(),
            notes: String::new(),
            location: String::new(),
            start: When::Instant(1_800_000_000_000),
            end: Some(When::Instant(1_800_003_600_000)),
            rrule: None,
            exdates: vec![],
            url: None,
            alarms: vec![],
            attendees: vec![],
            raw: None,
        };
        let undo_create = local_change(&writer, &src_id, WriteOp::Create { id: ev.clone(), data: data.clone() }).unwrap();
        let synced = sync_source(&reg, &writer, &db, &src, 2).expect("send");
        assert_eq!(synced.sent, 1);
        let reader = crate::opener::open_reader(&db).unwrap();
        assert!(reader.cal_outbox(None).unwrap().is_empty());
        let items = reader.cal_source_items_between(20_000, 21_500).unwrap();
        let mine: Vec<_> = items.iter().filter(|(s, i)| *s == src_id && i.data.title == "Prueba de Folio").collect();
        assert_eq!(mine.len(), 1, "the event is cached once, under the server's id");
        let link = reader.cal_source_link(&src_id).unwrap().unwrap();
        drop(reader);

        // «Deshacer» after the server renamed it still finds it, and a second undo puts it back.
        undo_changes(&writer, &src_id, undo_create).unwrap();
        assert_eq!(sync_source(&reg, &writer, &db, &src, 3).expect("undo").sent, 1);
        let reader = crate::opener::open_reader(&db).unwrap();
        assert!(!reader.cal_source_items_between(20_000, 21_500).unwrap().iter().any(|(_, i)| i.data.title == "Prueba de Folio"));
        drop(reader);
        let _ = data;
        let ev = format!("folio-test-{}", crate::ids::uuid_v4());
        let data = ItemData { title: "Prueba de Folio".into(), ..ItemData::new("x", When::Instant(1_800_000_000_000), Some(When::Instant(1_800_003_600_000))) };
        local_change(&writer, &src_id, WriteOp::Create { id: ev, data }).unwrap();
        assert_eq!(sync_source(&reg, &writer, &db, &src, 3).expect("send again").sent, 1);
        let reader = crate::opener::open_reader(&db).unwrap();
        let item = reader.cal_source_items_between(20_000, 21_500).unwrap().into_iter().find(|(_, i)| i.data.title == "Prueba de Folio").unwrap().1;
        drop(reader);
        let item = &item;

        // An edit here reaches the server; undoing it puts the old title back there.
        let mut edited = item.data.clone();
        edited.title = "Prueba editada".into();
        let undo_edit = local_change(&writer, &src_id, WriteOp::Update { id: item.external_id.clone(), etag: None, data: edited, scope: SeriesScope::All }).unwrap();
        assert_eq!(sync_source(&reg, &writer, &db, &src, 3).expect("edit").sent, 1);
        let p = reg.get("caldav").unwrap();
        let cred = Credentials::new(user.clone(), pass.clone());
        let server = p.sync(&acct, &first, &SyncState(None), &cred).unwrap();
        assert!(server.changes.iter().any(|c| matches!(c, folio_core::calendar::Change::Upsert { item, .. } if item.data.title == "Prueba editada")));
        undo_changes(&writer, &src_id, undo_edit).unwrap();
        assert_eq!(sync_source(&reg, &writer, &db, &src, 3).expect("undo edit").sent, 1);
        let server = p.sync(&acct, &first, &SyncState(None), &cred).unwrap();
        assert!(server.changes.iter().any(|c| matches!(c, folio_core::calendar::Change::Upsert { item, .. } if item.data.title == "Prueba de Folio")));

        // Deleting it here deletes it there.
        let (sid, op) = (src_id.clone(), WriteOp::Delete { id: item.external_id.clone(), etag: None, scope: folio_core::calendar::SeriesScope::All });
        fa::Room::write(&room(&writer, &db), Box::new(move |s| s.cal_local_change(&sid, op).map(|_| ()))).unwrap();
        assert_eq!(sync_source(&reg, &writer, &db, &src, 3).expect("delete").sent, 1);
        let reader = crate::opener::open_reader(&db).unwrap();
        assert!(!reader.cal_source_items_between(20_000, 21_500).unwrap().iter().any(|(_, i)| i.data.title == "Prueba de Folio"));
        assert!(reader.cal_source_link(&src_id).unwrap().unwrap().sync_state.0.is_some() || link.sync_state.0.is_none());
        drop(reader);

        // A lost secret asks for a new sign-in instead of failing over and over.
        let acct2 = acct.clone();
        let key = folio_secrets::account_key(&notebook_id(&db), &acct2.id);
        acct_secrets::store_for(Place::Session, &db, &writer).delete(&key).unwrap();
        let e = sync_source(&reg, &writer, &db, &src, 4).unwrap_err();
        assert_eq!(e.kind, FetchErrorKind::AuthExpired);
        let reader = crate::opener::open_reader(&db).unwrap();
        assert_eq!(reader.cal_account(&id).unwrap().unwrap().status, AccountStatus::Reauth);
        drop(reader);
        update_secret(&writer, &db, &acct, &pass).unwrap();
        sync_source(&reg, &writer, &db, &src, 5).expect("after signing in again");

        delete_account(&writer, &db, &acct).unwrap();
        let reader = crate::opener::open_reader(&db).unwrap();
        assert!(reader.cal_accounts().unwrap().is_empty());
        assert!(reader.cal_sources().unwrap().is_empty());
        assert!(acct_secrets::store_for(Place::Session, &db, &writer).get(&key).unwrap().is_none());
    }
}


