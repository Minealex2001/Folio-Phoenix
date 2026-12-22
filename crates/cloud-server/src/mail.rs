//! What the server writes to people. [`Mailer`] is the interface; [`SmtpMailer`] sends through an SMTP
//! relay (lettre 0.11, STARTTLS with rustls) and is configured with `--smtp-*` flags; [`DevMailer`]
//! (only with `--dev`) keeps the last code of each address so `GET /dev/last-code` can hand it to
//! tests and to the app's development wiring. Everything goes out through [`App::mail`], which notes how it
//! went for the admin panel. Nothing is logged about a mail but its address's hash and its kind.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use zeroize::Zeroizing;

use crate::App;

pub enum Mail {
    /// A sign-in code.
    Code { code: Zeroizing<String> },
    /// Someone asked for a code for an address that has no account and no invitation.
    NotInvited,
    Invite { server: String },
    /// For an administrator: does the mail work?
    Test,
    /// For the administrators: problems (`disk`, `backup`) that have just begun.
    Alert { problems: Vec<String>, panel: String },
}

impl Mail {
    fn kind(&self) -> &'static str {
        match self {
            Mail::Code { .. } => "code",
            Mail::NotInvited => "not_invited",
            Mail::Invite { .. } => "invite",
            Mail::Test => "test",
            Mail::Alert { .. } => "alert",
        }
    }

    /// Subject and plain text, in both languages: the server does not know the reader's.
    fn text(&self) -> (String, String) {
        match self {
            Mail::Code { code } => (
                format!("Folio: {}", **code),
                format!("Tu código de Folio: {0}\nYour Folio code: {0}\n\nCaduca en 10 minutos. / It expires in 10 minutes.\n", **code),
            ),
            Mail::NotInvited => (
                "Folio".into(),
                "Alguien ha pedido entrar en Folio Cloud con este correo. Por ahora solo se entra con invitación: pídesela a quien lleva el servidor. Si no has sido tú, no hagas nada.\n\n\
                 Someone asked to join Folio Cloud with this address. For now it is by invitation only: ask whoever runs the server. If it was not you, do nothing.\n"
                    .into(),
            ),
            Mail::Invite { server } => (
                "Te han invitado a Folio Cloud / You're invited to Folio Cloud".into(),
                format!(
                    "Ya puedes sincronizar tus libretas. En Folio, abre Ajustes › Folio Cloud y entra con este correo.\nServidor: {server}\nLa invitación caduca en 14 días.\n\n\
                     You can now sync your notebooks. In Folio, open Settings › Folio Cloud and sign in with this address.\nServer: {server}\nThe invitation expires in 14 days.\n"
                ),
            ),
            Mail::Test => ("Folio Cloud: prueba / test".into(), "El correo del servidor funciona.\nThe server's mail works.\n".into()),
            Mail::Alert { problems, panel } => {
                let line = |p: &str, es: bool| match (p, es) {
                    ("disk", true) => "El disco está casi lleno.",
                    ("disk", false) => "The disk is almost full.",
                    ("backup", true) => "La copia del servidor ha fallado o lleva días sin hacerse.",
                    ("backup", false) => "The server's backup failed, or has not run for days.",
                    (_, true) => "Hay algo que mirar.",
                    (_, false) => "Something needs a look.",
                };
                let all = |es: bool| problems.iter().map(|p| line(p, es)).collect::<Vec<_>>().join("\n");
                ("Folio Cloud: hay algo que mirar / something needs a look".into(), format!("{}\n\n{}\n\nPanel: {panel}\n", all(true), all(false)))
            }
        }
    }
}

/// Why a mail did not go out, in a few words with nothing private: an SMTP code, or what failed.
#[derive(Debug)]
pub struct MailError {
    pub detail: String,
    cause: anyhow::Error,
}

pub trait Mailer: Send + Sync {
    /// Send `mail` to `to`. Called on a blocking thread.
    fn send(&self, to: &str, mail: &Mail) -> Result<(), MailError>;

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
    fn send(&self, to: &str, mail: &Mail) -> Result<(), MailError> {
        // Tests of a server whose mail is broken.
        if to.ends_with("@mail-fails.test") {
            return Err(MailError { detail: "SMTP 535".into(), cause: anyhow::anyhow!("a test address") });
        }
        if let Mail::Code { code } = mail {
            self.codes.lock().unwrap_or_else(|e| e.into_inner()).insert(to.to_string(), code.to_string());
        }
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

    fn message(&self, to: &str, mail: &Mail) -> Result<lettre::Message> {
        let (subject, body) = mail.text();
        Ok(lettre::Message::builder()
            .from(self.from.clone())
            .to(to.parse().context("recipient address")?)
            .subject(subject)
            .header(lettre::message::header::ContentType::TEXT_PLAIN)
            .body(body)?)
    }
}

impl Mailer for SmtpMailer {
    fn send(&self, to: &str, mail: &Mail) -> Result<(), MailError> {
        use lettre::Transport as _;
        let msg = self.message(to, mail).map_err(|cause| MailError { detail: "message".into(), cause })?;
        self.transport.send(&msg).map(drop).map_err(|e| {
            let detail = match e.status() {
                Some(code) => format!("SMTP {code}"),
                None if e.is_timeout() => "timeout".into(),
                None if e.is_tls() => "TLS".into(),
                None => "connection".into(),
            };
            MailError { detail, cause: e.into() }
        })
    }
}

impl App {
    /// Send a mail and note how it went. The error is already logged.
    pub(crate) async fn mail(self: &Arc<Self>, to: &str, mail: Mail) -> Result<(), MailError> {
        let (app, to) = (self.clone(), to.to_string());
        tokio::task::spawn_blocking(move || app.mail_now(&to, &mail)).await.unwrap_or_else(|e| Err(MailError { detail: "task".into(), cause: e.into() }))
    }

    /// [`App::mail`] on this (blocking) thread.
    pub(crate) fn mail_now(&self, to: &str, mail: &Mail) -> Result<(), MailError> {
        let r = self.mailer.send(to, mail);
        let tag = crate::account::email_tag(to);
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let noted = match &r {
            Ok(()) => {
                folio_log::info("mail: sent", &[("to", folio_log::text(tag)), ("kind", mail.kind().into())]);
                db.mail_result(true)
            }
            Err(e) => {
                folio_log::error("mail: not sent", &[("to", folio_log::text(tag)), ("kind", mail.kind().into()), ("why", folio_log::text(&e.detail)), ("error", folio_log::err(&e.cause))]);
                db.mail_result(false).and_then(|()| db.add_error("mail", None, &e.detail))
            }
        };
        if let Err(e) = noted {
            folio_log::error("mail: the result could not be noted", &[("error", folio_log::err(&e))]);
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mail_builds_a_message() {
        let m = SmtpMailer::new(&SmtpConfig { host: "smtp.example.test".into(), port: 587, from: "Folio <folio@example.test>".into(), ..Default::default() }).unwrap();
        let all = [
            Mail::Code { code: Zeroizing::new("12345678".into()) },
            Mail::NotInvited,
            Mail::Invite { server: "https://api.example.test".into() },
            Mail::Test,
            Mail::Alert { problems: vec!["disk".into(), "backup".into()], panel: "http://localhost:8788".into() },
        ];
        for mail in &all {
            let (subject, body) = mail.text();
            assert!(!subject.is_empty() && body.ends_with('\n') && !body.contains("  "), "{}", mail.kind());
            m.message("someone@example.test", mail).unwrap();
        }
    }
}
