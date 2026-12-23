//! Leave a Folio data folder signed in to a development server, without the app's screens
//! (docs/FOLIO_CLOUD_DESARROLLO.md):
//!
//! ```text
//! folio-cloud --dev --listen 127.0.0.1:23650 --data-dir <temporary folder>
//! cargo run -p folio-sync --example signed_in -- http://127.0.0.1:23650 <data folder> <email> <password file> [device name]
//! ```
//!
//! The password is read from the file; if there is none, one is generated and written there, so a second
//! folder signs in to the same account with the same file. Run it with `FOLIO_TEST_NO_KEYRING=1` and start
//! Folio with it too: the keys then stay in the folder and not in the system's keychain.

use std::path::Path;

use anyhow::{Context, Result, bail};
use folio_cloud_proto::crypto::{hex, random};
use folio_sync::{Place, account, dev};

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [base, data, email, file, rest @ ..] = args.as_slice() else {
        bail!("usage: signed_in <server> <data folder> <email> <password file> [device name]");
    };
    if std::env::var_os("FOLIO_TEST_NO_KEYRING").is_none() {
        bail!("set FOLIO_TEST_NO_KEYRING=1: a test account must not reach the system's keychain");
    }
    if !Path::new(file).exists() {
        std::fs::write(file, hex(&random::<12>()[..])).context("writing the password file")?;
    }
    let password = std::fs::read_to_string(file).context("reading the password file")?;
    std::fs::create_dir_all(data)?;
    // The app's own service name in a development build.
    let service = "app.folio";
    let label = rest.first().map_or("Folio", String::as_str);
    account::request_code(base, email).await?;
    let code = dev::last_code(base, email).await?;
    let place = Place::new(Path::new(data), service);
    let (a, new) = account::sign_in_or_create(base, email, &code, password.trim().as_bytes(), &place, label).await?;
    println!("signed in{}: account {}, device {}", if new { " (new account)" } else { "" }, a.account, a.device.id());
    Ok(())
}
