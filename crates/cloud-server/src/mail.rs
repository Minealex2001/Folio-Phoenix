//! Sending the sign-in codes. [`Mailer`] is the interface; [`SmtpMailer`] sends through an SMTP
//! relay (lettre 0.11, STARTTLS with rustls) and is configured with `--smtp-*` flags; [`DevMailer`]
//! (only with `--dev`) keeps the last code of each address so `GET /dev/last-code` can hand it to
//! tests and to the app's development wiring. Nothing is logged about a code but its address's hash.

use std::collections::HashMap;
use std::sync::Mutex;

use anyhow::{Context, Result};

pub trait Mailer: Send + Sync {
    /// Send `code` to `email`. Called on a blocking thread.
    fn send_code(&self, email: &str, code: &str) -> Result<()>;

    /// The last code sent to `email` (development mailer only).
    fn last_code(&self, _email: &str) -> Option<String> {
        None
    }
}

#[derive(Default)]
pub struct DevMailer {
    codes: Mutex<HashMap<String, String>>,
}

impl Mailer for DevMailer {
    fn send_code(&self, email: &str, code: &str) -> Result<()> {
        self.codes.lock().unwrap_or_else(|e| e.into_inner()).insert(email.to_string(), code.to_string());
        Ok(())
    }

    fn last_code(&self, email: &str) -> Option<String> {
        self.codes.lock().unwrap_or_else(|e| e.into_inner()).get(email).cloned()
    }
}

/// SMTP settings (`--smtp-host`, `--smtp-port`, `--smtp-user`, `--smtp-password-file`, `--mail-from`).
#[derive(Clone, Debug, Default)]
pub struct SmtpConfig {
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
    /// A file holding the SMTP password (never on the command line).
    pub password_file: Option<std::path::PathBuf>,
    pub from: String,
}

pub struct SmtpMailer {
    transport: lettre::SmtpTransport,
    from: lettre::message::Mailbox,
}

impl SmtpMailer {
    pub fn new(cfg: &SmtpConfig) -> Result<SmtpMailer> {
        let mut b = lettre::SmtpTransport::starttls_relay(&cfg.host).context("SMTP relay")?.port(cfg.port);
        if let Some(user) = &cfg.user {
            let file = cfg.password_file.as_ref().context("--smtp-user needs --smtp-password-file")?;
            let pw = std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
            b = b.credentials(lettre::transport::smtp::authentication::Credentials::new(user.clone(), pw.trim_end().to_string()));
        }
        Ok(SmtpMailer { transport: b.build(), from: cfg.from.parse().context("--mail-from is not an address")? })
    }
}

impl Mailer for SmtpMailer {
    fn send_code(&self, email: &str, code: &str) -> Result<()> {
        use lettre::Transport as _;
        // Plain text, both languages: the server does not know the device's language (C3d: templates).
        let body = format!("Tu código de Folio: {code}\nYour Folio code: {code}\n\nCaduca en 10 minutos. / It expires in 10 minutes.\n");
        let msg = lettre::Message::builder()
            .from(self.from.clone())
            .to(email.parse().context("recipient address")?)
            .subject(format!("Folio: {code}"))
            .header(lettre::message::header::ContentType::TEXT_PLAIN)
            .body(body)?;
        self.transport.send(&msg).context("SMTP send")?;
        Ok(())
    }
}
