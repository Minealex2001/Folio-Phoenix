//! Try a real passkey against a development server (docs/FOLIO_CLOUD_DESARROLLO.md, «Probar una passkey»):
//!
//! ```text
//! folio-cloud --dev --listen 127.0.0.1:23650 --data-dir <temporary folder>
//! cargo run -p folio-sync --example passkey -- http://127.0.0.1:23650 [--page | --check]
//! ```
//!
//! It makes an account with an invented address and password, adds a passkey, signs a second device in with
//! it and removes it from the account. Secrets go to temporary folders that are deleted at the end.
//! `--page`: the server's page in your browser instead of the system's dialog. `--check`: only say whether
//! this system has a dialog Folio can use; nothing opens.

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use folio_cloud_proto::crypto::{hex, random};
use folio_sync::account::{self, Place, SignIn};
use folio_sync::secrets::FileSecrets;
use folio_sync::{Browser, dev, passkey};

/// The terminal's window: the dialog goes on top of it.
fn window() -> isize {
    #[cfg(windows)]
    // SAFETY: no arguments; it only answers a handle.
    return unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() } as isize;
    #[cfg(not(windows))]
    0
}

fn open(url: &str) -> Result<()> {
    println!("Opening {url}");
    let (exe, args): (&str, &[&str]) = if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else if cfg!(target_os = "macos") {
        ("open", &[])
    } else {
        ("xdg-open", &[])
    };
    std::process::Command::new(exe).args(args).arg(url).spawn().context("opening the browser")?;
    Ok(())
}

fn place() -> Result<(tempfile::TempDir, Place)> {
    let d = tempfile::tempdir()?;
    let p = Place { data_dir: d.path().to_path_buf(), secrets: Arc::new(FileSecrets::in_data_dir(d.path())) };
    Ok((d, p))
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let native = passkey::native();
    println!("The system's own dialog: {}", if native.is_some() { "available" } else { "not available here; the page is used" });
    if args.iter().any(|a| a == "--check") {
        return Ok(());
    }
    let Some(base) = args.iter().find(|a| a.starts_with("http")) else { bail!("give the server's address") };
    let native = native.filter(|_| !args.iter().any(|a| a == "--page"));
    let browser = Browser { open: &open, lang: "es" };

    let email = format!("{}@example.test", hex(&random::<6>()[..]));
    let password = hex(&random::<16>()[..]);
    let (_d1, first) = place()?;
    account::request_code(base, &email).await?;
    let code = dev::last_code(base, &email).await?;
    let (a, _) = account::create_account(base, &email, &code, password.as_bytes(), false, &first, "first device").await?;

    println!("\n1. Create the passkey (Windows may ask twice: to create it and to use it).");
    let (cred, opens) = match &native {
        Some(p) => a.add_passkey(p, window(), "test").await?,
        None => a.add_passkey_in_browser(&browser, "test").await?,
    };
    println!("   Created. Opens the keys (PRF): {opens}");

    println!("\n2. Sign another device in with it.");
    let (_d2, second) = place()?;
    let r = match &native {
        Some(p) => account::sign_in_with_passkey(base, p, window(), &second, "second device").await?,
        None => account::sign_in_in_browser(base, &browser, &second, "second device").await?,
    };
    match r {
        SignIn::Open(b) if b.identity_public() == a.identity_public() => println!("   Signed in, and the account is open."),
        SignIn::Open(_) => bail!("another account opened"),
        SignIn::Locked(_) => println!("   Signed in, but the keys stay closed (no PRF): the password would be asked."),
        SignIn::Deleting(_) => bail!("the account is being deleted"),
    }
    a.remove_passkey(&cred).await?;
    println!("\nDone. The passkey is off the test account; delete it from your system's passkeys too (localhost).");
    Ok(())
}
