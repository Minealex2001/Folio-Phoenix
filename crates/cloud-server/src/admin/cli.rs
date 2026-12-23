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

pub fn stats(data_dir: &Path) -> Result<()> {
    let db = open(data_dir)?;
    let ((accounts, notebooks), stored) = (db.live_counts()?, db.stored()?);
    println!("accounts\t{accounts}\nnotebooks\t{notebooks}\nnotebook bytes\t{}\nattachment bytes\t{}", stored.notebooks, stored.attachments);
    Ok(())
}

/// `admin web …`: the websites people sign in to with their account (docs/FOLIO_CLOUD_WEB.md, 4).
pub fn web(data_dir: &Path, words: &[&str]) -> Result<()> {
    let db = open(data_dir)?;
    match words {
        [] => {
            for c in db.web_clients()? {
                println!("{}\t{}\t{}", c.name, c.id, c.redirects.join(" "));
            }
        }
        ["add", name, redirects @ ..] => {
            let (id, secret) = db.put_web_client(name, redirects)?;
            db.log_admin("terminal", "srv", "web_add", json!({ "name": name }))?;
            println!("FOLIO_CLIENT_ID={id}\nFOLIO_CLIENT_SECRET={secret}\n\nThe secret is not shown again.\nEl secreto no se vuelve a enseñar.");
        }
        ["remove", name] => {
            if !db.remove_web_client(name)? {
                bail!("there is no website with that name");
            }
            db.log_admin("terminal", "srv", "web_remove", json!({ "name": name }))?;
        }
        _ => bail!("unknown command (see --help)"),
    }
    Ok(())
}

/// `admin account <what> <email> [<limit>]`: for when the panel is not at hand.
pub fn account(data_dir: &Path, what: &str, email: &str, arg: Option<&str>) -> Result<()> {
    let db = open(data_dir)?;
    let email = normalize_email(email).context("that is not an address")?;
    let default = crate::Config::new(Default::default()).quota_bytes;
    let find = || -> Result<_> { db.account_rows(None, default)?.into_iter().find(|a| a.email == email).context("there is no account with that address") };
    let row = find()?;
    if row.admin && matches!(what, "suspend" | "delete") {
        bail!("an administrator's account");
    }
    let (action, mut args) = match (what, arg) {
        ("show", None) => ("", json!({})),
        ("limit", Some(l)) => {
            let bytes = if l == "default" { None } else { Some(l.parse::<u64>().ok().and_then(|mb| mb.checked_mul(1_000_000)).context("the limit is in MB, or `default`")?) };
            db.set_quota(row.id, bytes)?;
            ("limit", json!({ "bytes": bytes }))
        }
        ("suspend", None) => {
            db.set_suspended(row.id, true)?;
            ("suspend", json!({}))
        }
        ("resume", None) => {
            db.set_suspended(row.id, false)?;
            ("resume", json!({}))
        }
        ("delete", None) => {
            super::people::delete_later(&db, &row)?.context("it owns notebooks others use: they need another owner first")?;
            ("delete", json!({}))
        }
        ("keep", None) => {
            db.set_delete_after(row.id, None)?;
            ("undelete", json!({}))
        }
        _ => bail!("unknown command (see --help)"),
    };
    if !action.is_empty() {
        args["email"] = email.clone().into();
        db.log_admin("terminal", "acc", action, args)?;
    }
    let (row, (books, files)) = (find()?, db.books_of(row.id)?);
    println!("{}\nstate\t{}\nused\t{} of {} bytes\ndevices\t{}\nattachments\t{files} bytes", row.email, row.state, row.used, row.limit, row.devices);
    if let Some(at) = row.delete_at {
        println!("deleted in\t{} days", (at - crate::db::now_ms()).max(0) / super::db::DAY_MS);
    }
    for b in books {
        println!("notebook\t{} bytes{}", b["bytes"], if b["shared"] == true { "\tshared" } else { "" });
    }
    if matches!(what, "suspend" | "delete") {
        println!("\nA running server lets go of its connected devices when it is restarted.");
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
