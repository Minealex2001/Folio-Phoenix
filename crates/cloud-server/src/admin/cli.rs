//! What the administrator does in the server's terminal. They open the database next to the running server.

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::json;

use super::backup::{self, Backups};
use crate::account::normalize_email;
use crate::db::Db;

fn open(data_dir: &Path) -> Result<Db> {
    let file = data_dir.join("folio-cloud.db");
    if !file.is_file() {
        bail!("there is no server in {} (start it once first)", data_dir.display());
    }
    Db::open(&file)
}

pub fn create(data_dir: &Path, email: &str) -> Result<()> {
    let email = normalize_email(email).filter(|e| e.parse::<lettre::Address>().is_ok()).context("that is not an address")?;
    let mut db = open(data_dir)?;
    let (code, new) = db.new_admin_code(&email)?;
    if new {
        db.log_admin("terminal", "srv", "admin_new", json!({ "email": email }))?;
    }
    println!("{code}\n\nWrite it in the administration panel within 15 minutes.\nEscríbelo en el panel de administración antes de 15 minutos.");
    Ok(())
}

pub fn accounts(data_dir: &Path) -> Result<()> {
    let db = open(data_dir)?;
    // The limit of the server's options is not known here: only the panel's.
    let mb = |b: u64| format!("{} MB", b.div_ceil(1_000_000));
    for a in db.account_rows(None, crate::Config::new(Default::default()).quota_bytes)? {
        println!("{}\t{}\t{} of {}\t{} notebooks\t{} devices", a.email, a.state, mb(a.used), mb(a.limit), a.books, a.devices);
    }
    Ok(())
}

pub fn check(backup_dir: &Path, id: Option<&str>) -> Result<()> {
    let b = Backups::new(backup_dir.to_path_buf())?;
    let id = match id {
        Some(id) => id.to_string(),
        None => b.list()?.first().context("there are no backups")?.id.clone(),
    };
    if !b.check(&id)? {
        bail!("{id}: damaged");
    }
    println!("{id}: good");
    Ok(())
}

pub fn restore(backup_dir: &Path, id: Option<&str>, data_dir: &Path) -> Result<()> {
    let b = backup::restore(backup_dir, id, data_dir)?;
    println!("{} restored in {}\n\nCopy server-setup.key there before starting the server: without it nobody can use their password.", b.id, data_dir.display());
    Ok(())
}
