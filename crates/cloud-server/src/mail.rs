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

/// The language of a mail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Es => "es",
            Lang::En => "en",
        }
    }

    pub fn parse(s: &str) -> Option<Lang> {
        match s.trim().get(..2)?.to_ascii_lowercase().as_str() {
            // (who reads Folio in Catalan, Basque or Galician reads Spanish; in Portuguese, both are sent)
            "es" | "ca" | "eu" | "gl" => Some(Lang::Es),
            "en" => Some(Lang::En),
            _ => None,
        }
    }

    /// What the app says it speaks.
    pub(crate) fn of(headers: &axum::http::HeaderMap) -> Option<Lang> {
        headers.get(axum::http::header::ACCEPT_LANGUAGE)?.to_str().ok().and_then(Lang::parse)
    }
}

pub enum Mail {
    /// A sign-in code.
    Code { code: Zeroizing<String> },
    /// The code that moves an account to this address.
    ChangeCode { code: Zeroizing<String> },
    /// To the address an account no longer uses.
    AddressChanged,
    /// Someone asked for a code for an address that has no account and no invitation.
    NotInvited,
    /// `own`: a server of somebody's own, which Folio is told about; `days` it lasts.
    Invite { server: String, days: i64, own: bool },
    /// `from` invites this address to a notebook, or to a `team`.
    Share { from: String, server: String, team: bool },
    /// A device came in for the first time (its name is looked up when it is written).
    NewDevice { device: folio_cloud_proto::Uuid },
    NewPasskey { label: String },
    NewPassword,
    NewRecoveryKey,
    /// The account's owner asked for it to be deleted on that day.
    Deleting { at_ms: i64 },
    /// The administrator took a page of theirs down. `slug`: of one anybody could read.
    PageWithdrawn { slug: Option<String> },
    /// To the address a school gave a student.
    StudentCode { code: Zeroizing<String> },
    /// The administrator said whether their school is one.
    School { ok: bool },
    /// Their plan ends that day unless they show again that they study.
    StudentAgain { at_ms: i64 },
    /// For an administrator: does the mail work?
    Test,
    /// For the administrators: problems (`disk`, `backup`) that have just begun.
    Alert { problems: Vec<String>, panel: String },
}

/// A day as `2027-01-21`, the same in both languages.
fn day(ms: i64) -> String {
    let z = ms.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + i64::from(m <= 2))
}

impl Mail {
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Mail::Code { .. } => "code",
            Mail::ChangeCode { .. } => "change_code",
            Mail::AddressChanged => "address_changed",
            Mail::NotInvited => "not_invited",
            Mail::Invite { .. } => "invite",
            Mail::Share { .. } => "share",
            Mail::NewDevice { .. } => "new_device",
            Mail::NewPasskey { .. } => "new_passkey",
            Mail::NewPassword => "new_password",
            Mail::NewRecoveryKey => "new_recovery_key",
            Mail::Deleting { .. } => "deleting",
            Mail::PageWithdrawn { .. } => "page_withdrawn",
            Mail::StudentCode { .. } => "student_code",
            Mail::School { .. } => "school",
            Mail::StudentAgain { .. } => "student_again",
            Mail::Test => "test",
            Mail::Alert { .. } => "alert",
        }
    }

    /// Subject and plain text, in the reader's language, or in both if it is not known. `name`: the device's.
    pub(crate) fn text(&self, lang: Option<Lang>, name: &str) -> (String, String) {
        match lang {
            Some(l) => self.text_in(l, name),
            None => {
                let ((s1, b1), (s2, b2)) = (self.text_in(Lang::Es, name), self.text_in(Lang::En, name));
                (if s1 == s2 { s1 } else { format!("{s1} / {s2}") }, format!("{b1}\n{b2}"))
            }
        }
    }

    fn text_in(&self, lang: Lang, name: &str) -> (String, String) {
        let es = lang == Lang::Es;
        let t = |a: &str, b: &str| if es { a.to_string() } else { b.to_string() };
        // Every notice ends with what to do if it was somebody else.
        let not_you = t(
            "Si no has sido tú, abre Folio, entra en Ajustes › Folio Cloud, quita los equipos y las passkeys que no conozcas y cambia tu contraseña.",
            "If it was not you, open Folio, go to Settings › Folio Cloud, remove the devices and passkeys you do not know and change your password.",
        );
        match self {
            Mail::Code { code } => (
                format!("Folio: {}", **code),
                if es {
                    format!("Tu código de Folio: {}\n\nCaduca en 10 minutos.\n", **code)
                } else {
                    format!("Your Folio code: {}\n\nIt expires in 10 minutes.\n", **code)
                },
            ),
            Mail::ChangeCode { code } => (
                format!("Folio: {}", **code),
                if es {
                    format!("Tu código para usar este correo en Folio Cloud: {}\n\nCaduca en 10 minutos. Si no lo has pedido tú, no hagas nada.\n", **code)
                } else {
                    format!("Your code to use this address in Folio Cloud: {}\n\nIt expires in 10 minutes. If you did not ask for it, do nothing.\n", **code)
                },
            ),
            Mail::AddressChanged => (
                t("Tu cuenta de Folio usa ahora otro correo", "Your Folio account now uses another address"),
                t(
                    "Desde ahora se entra en ella con la dirección nueva. A esta ya no llegarán más avisos.\n\nSi no has sido tú, escribe a quien lleva el servidor.\n",
                    "From now on you sign in with the new one. No more notices will come to this address.\n\nIf it was not you, write to whoever runs the server.\n",
                ),
            ),
            Mail::NotInvited => (
                "Folio".into(),
                t(
                    "Alguien ha pedido entrar en Folio Cloud con este correo. Por ahora solo se entra con invitación: pídesela a quien lleva el servidor. Si no has sido tú, no hagas nada.\n",
                    "Someone asked to join Folio Cloud with this address. For now it is by invitation only: ask whoever runs the server. If it was not you, do nothing.\n",
                ),
            ),
            Mail::Invite { server, days, own } => (
                t("Te han invitado a Folio Cloud", "You're invited to Folio Cloud"),
                if es {
                    let how = if *own { "elige «Propio» en Servidor, pega la dirección y entra con este correo" } else { "entra con este correo" };
                    format!("Ya puedes sincronizar tus libretas. En Folio, abre Ajustes › Folio Cloud, {how}.\nServidor: {server}\nLa invitación caduca en {days} días.\n")
                } else {
                    let how = if *own { "choose “Your own” in Server, paste the address and sign in with this email" } else { "sign in with this email" };
                    format!("You can now sync your notebooks. In Folio, open Settings › Folio Cloud, {how}.\nServer: {server}\nThe invitation expires in {days} days.\n")
                },
            ),
            Mail::Share { from, server, team } => (
                match (es, *team) {
                    (true, false) => format!("{from} te invita a una libreta de Folio"),
                    (false, false) => format!("{from} invites you to a Folio notebook"),
                    (true, true) => format!("{from} te invita a un equipo de Folio"),
                    (false, true) => format!("{from} invites you to a Folio team"),
                },
                if es {
                    format!("Entra en Folio Cloud con este correo y la invitación te estará esperando.\nServidor: {server}\n\nCaduca en 7 días. Si no conoces a {from}, no hagas nada.\n")
                } else {
                    format!("Sign in to Folio Cloud with this address and the invitation will be waiting.\nServer: {server}\n\nIt expires in 7 days. If you do not know {from}, do nothing.\n")
                },
            ),
            Mail::NewDevice { .. } => (
                t("Un equipo nuevo ha entrado en tu cuenta de Folio", "A new device signed in to your Folio account"),
                if es { format!("Equipo: {name}\n\n{not_you}\n") } else { format!("Device: {name}\n\n{not_you}\n") },
            ),
            Mail::NewPasskey { label } => (
                t("Tu cuenta de Folio tiene una passkey nueva", "Your Folio account has a new passkey"),
                format!("Passkey: {label}\n\n{not_you}\n"),
            ),
            Mail::NewPassword => (
                t("Has cambiado la contraseña de Folio Cloud", "Your Folio Cloud password changed"),
                if es { format!("La contraseña de cifrado de tu cuenta es otra.\n\n{not_you}\n") } else { format!("The encryption password of your account is a new one.\n\n{not_you}\n") },
            ),
            Mail::NewRecoveryKey => (
                t("Tu cuenta de Folio tiene otra clave de recuperación", "Your Folio account has another recovery key"),
                if es { format!("La anterior ya no sirve.\n\n{not_you}\n") } else { format!("The earlier one no longer works.\n\n{not_you}\n") },
            ),
            Mail::Deleting { at_ms } => {
                let d = day(*at_ms);
                (
                    t("Tu cuenta de Folio se va a borrar", "Your Folio account will be deleted"),
                    if es {
                        format!("Se borrará el {d}, con todo lo que tienes en Folio Cloud. Las libretas de tus equipos se quedan.\n\nSi cambias de idea, o si no has sido tú, entra otra vez en Folio antes de ese día y consérvala.\n")
                    } else {
                        format!("It goes on {d}, with everything you have in Folio Cloud. The notebooks on your devices stay.\n\nIf you change your mind, or if it was not you, sign in to Folio again before that day and keep it.\n")
                    },
                )
            }
            Mail::PageWithdrawn { slug } => {
                let which = match slug {
                    Some(s) => t(&format!("La página publicada en /{s}"), &format!("The page published at /{s}")),
                    None => t("Una página que publicaste solo con enlace", "A page you published only with its link"),
                };
                (
                    t("Han retirado una página que publicaste", "A page you published was taken down"),
                    if es {
                        format!("{which} ya no se puede ver: la ha retirado quien lleva el servidor. En tu libreta sigue como estaba.\n\nSi crees que es un error, escríbele.\n")
                    } else {
                        format!("{which} can no longer be seen: whoever runs the server took it down. In your notebook it is as it was.\n\nIf you think it is a mistake, write to them.\n")
                    },
                )
            }
            Mail::StudentCode { code } => (
                format!("Folio: {}", **code),
                if es {
                    format!("Tu código para el plan de estudiante de Folio: {}\n\nCaduca en 10 minutos. Si no lo has pedido tú, no hagas nada.\n", **code)
                } else {
                    format!("Your code for Folio's student plan: {}\n\nIt expires in 10 minutes. If you did not ask for it, do nothing.\n", **code)
                },
            ),
            Mail::School { ok: true } => (
                t("Ya tienes el precio de estudiante en Folio", "You now have Folio's student price"),
                t("Hemos comprobado tu centro. Vale un año desde hoy.\n", "We checked your school. It lasts a year from today.\n"),
            ),
            Mail::School { ok: false } => (
                t("No hemos podido comprobar tu centro", "We could not check your school"),
                t("El correo que diste no es de un centro de estudios que podamos comprobar. Si tienes otro de tu centro, prueba con él.\n", "The address you gave is not of a school we can check. If you have another one from yours, try it.\n"),
            ),
            Mail::StudentAgain { at_ms } => {
                let d = day(*at_ms);
                (
                    t("¿Sigues estudiando? Tu plan de Folio acaba pronto", "Still studying? Your Folio plan ends soon"),
                    if es {
                        format!("Tu plan de estudiante acaba el {d} y no se te cobrará nada más. Para conservarlo, vuelve a comprobar tu correo de estudiante antes de ese día, en tu cuenta de la web de Folio.\n")
                    } else {
                        format!("Your student plan ends on {d} and you will not be charged again. To keep it, check your student address again before that day, in your account on Folio's website.\n")
                    },
                )
            }
            Mail::Test => (t("Folio Cloud: prueba", "Folio Cloud: test"), t("El correo del servidor funciona.\n", "The server's mail works.\n")),
            Mail::Alert { problems, panel } => {
                let line = |p: &String| match p.as_str() {
                    "disk" => t("El disco está casi lleno.", "The disk is almost full."),
                    "backup" => t("La copia del servidor ha fallado o lleva días sin hacerse.", "The server's backup failed, or has not run for days."),
                    "version" => t("Hay una versión nueva de Folio Cloud.", "There is a new version of Folio Cloud."),
                    "pages" => t("Hay avisos sobre una página publicada.", "There are reports about a published page."),
                    "login" => t("Alguien ha fallado varias veces la contraseña del panel.", "Someone got the panel's password wrong several times."),
                    _ => t("Hay algo que mirar.", "Something needs a look."),
                };
                let all = problems.iter().map(line).collect::<Vec<_>>().join("\n");
                (t("Folio Cloud: hay algo que mirar", "Folio Cloud: something needs a look"), if panel.is_empty() { format!("{all}\n") } else { format!("{all}\n\nPanel: {panel}\n") })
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
    /// Send `mail`, written as `subject` and `body`, to `to`. Called on a blocking thread.
    fn send(&self, to: &str, mail: &Mail, subject: &str, body: &str) -> Result<(), MailError>;

    /// What was sent to `email`, oldest first (development mailer only).
    fn sent(&self, _email: &str) -> Vec<DevMail> {
        Vec::new()
    }

    /// The last code sent to `email` (development mailer only).
    fn last_code(&self, _email: &str) -> Option<String> {
        None
    }
}

/// A mail as `GET /dev/mails` shows it.
#[derive(Clone, Debug, serde::Serialize)]
pub struct DevMail {
    pub kind: &'static str,
    pub subject: String,
    pub body: String,
}

#[derive(Default)]
pub struct DevMailer {
    codes: Mutex<HashMap<String, String>>,
    sent: Mutex<HashMap<String, Vec<DevMail>>>,
}

impl Mailer for DevMailer {
    fn send(&self, to: &str, mail: &Mail, subject: &str, body: &str) -> Result<(), MailError> {
        // Tests of a server whose mail is broken.
        if to.ends_with("@mail-fails.test") {
            return Err(MailError { detail: "SMTP 535".into(), cause: anyhow::anyhow!("a test address") });
        }
        if let Mail::Code { code } | Mail::ChangeCode { code } | Mail::StudentCode { code } = mail {
            self.codes.lock().unwrap_or_else(|e| e.into_inner()).insert(to.to_string(), code.to_string());
        }
        let mut sent = self.sent.lock().unwrap_or_else(|e| e.into_inner());
        let v = sent.entry(to.to_string()).or_default();
        v.push(DevMail { kind: mail.kind(), subject: subject.into(), body: body.into() });
        if v.len() > 50 {
            v.remove(0);
        }
        Ok(())
    }

    fn sent(&self, email: &str) -> Vec<DevMail> {
        self.sent.lock().unwrap_or_else(|e| e.into_inner()).get(email).cloned().unwrap_or_default()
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
    /// The password itself, from the settings of a server of one's own. It comes before the file.
    pub password: Option<String>,
    pub from: String,
}

/// In a container the file is of whoever made it on the machine, and the server is somebody else: say what to do.
fn read_password(file: &std::path::Path) -> Result<String> {
    std::fs::read_to_string(file).map_err(|e| {
        let what = anyhow::anyhow!("reading {}: {e}", file.display());
        if e.kind() != std::io::ErrorKind::PermissionDenied {
            return what;
        }
        what.context(
            "the server may not read the file with the mail password. With Docker, in the folder of compose.yml: sudo chmod 644 smtp-password.txt && sudo chmod 700 . \
             / El servidor no puede leer el fichero de la contraseña del correo. Con Docker, en la carpeta de compose.yml, esa misma orden",
        )
    })
}

/// A server whose mail nobody has set up yet.
pub struct NoMailer;

impl Mailer for NoMailer {
    fn send(&self, _: &str, _: &Mail, _: &str, _: &str) -> Result<(), MailError> {
        Err(MailError { detail: "no mail set up".into(), cause: anyhow::anyhow!("the panel's settings and the options have no mail") })
    }
}

pub struct SmtpMailer {
    transport: lettre::SmtpTransport,
    from: lettre::message::Mailbox,
}

impl SmtpMailer {
    pub fn new(cfg: &SmtpConfig) -> Result<SmtpMailer> {
        let mut b = lettre::SmtpTransport::starttls_relay(&cfg.host).context("SMTP relay")?.port(cfg.port);
        if let Some(user) = &cfg.user {
            let pw = match &cfg.password {
                Some(p) => p.clone(),
                None => {
                    let file = cfg.password_file.as_ref().context("--smtp-user needs --smtp-password-file")?;
                    read_password(file)?
                }
            };
            b = b.credentials(lettre::transport::smtp::authentication::Credentials::new(user.clone(), pw.trim_end().to_string()));
        }
        Ok(SmtpMailer { transport: b.build(), from: cfg.from.parse().context("--mail-from is not an address")? })
    }

    fn message(&self, to: &str, subject: &str, body: &str) -> Result<lettre::Message> {
        Ok(lettre::Message::builder()
            .from(self.from.clone())
            .to(to.parse().context("recipient address")?)
            .subject(subject)
            .header(lettre::message::header::ContentType::TEXT_PLAIN)
            .body(body.to_string())?)
    }
}

impl Mailer for SmtpMailer {
    fn send(&self, to: &str, _mail: &Mail, subject: &str, body: &str) -> Result<(), MailError> {
        use lettre::Transport as _;
        let msg = self.message(to, subject, body).map_err(|cause| MailError { detail: "message".into(), cause })?;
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
    /// Send a mail and note how it went. The error is already logged. `lang`: what the reader speaks, if this
    /// request says it; otherwise what the account last said, or both languages.
    pub(crate) async fn mail(self: &Arc<Self>, to: &str, mail: Mail, lang: Option<Lang>) -> Result<(), MailError> {
        let (app, to) = (self.clone(), to.to_string());
        tokio::task::spawn_blocking(move || app.mail_in(&to, &mail, lang)).await.unwrap_or_else(|e| Err(MailError { detail: "task".into(), cause: e.into() }))
    }

    /// [`App::mail`] on this (blocking) thread.
    pub(crate) fn mail_now(&self, to: &str, mail: &Mail) -> Result<(), MailError> {
        self.mail_in(to, mail, None)
    }

    fn mail_in(&self, to: &str, mail: &Mail, lang: Option<Lang>) -> Result<(), MailError> {
        let (lang, name) = {
            let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
            let name = match mail {
                Mail::NewDevice { device } => db.device_label(*device).unwrap_or_default(),
                _ => String::new(),
            };
            (lang.or_else(|| db.lang_of(to).ok().flatten()), name)
        };
        // A device names itself: nothing in it may look like another line of the mail.
        let (subject, body) = mail.text(lang, &crate::passkey::label(&name));
        let r = self.mailer().send(to, mail, &subject, &body);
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
        let code = || Zeroizing::new("12345678".to_string());
        let all = [
            Mail::Code { code: code() },
            Mail::ChangeCode { code: code() },
            Mail::AddressChanged,
            Mail::NotInvited,
            Mail::Invite { server: "https://api.example.test".into(), days: 14, own: false },
            Mail::Invite { server: "192.168.1.20:23650".into(), days: 7, own: true },
            Mail::NewDevice { device: folio_cloud_proto::Uuid::nil() },
            Mail::NewPasskey { label: "Portátil".into() },
            Mail::NewPassword,
            Mail::NewRecoveryKey,
            Mail::Deleting { at_ms: 1_800_489_600_000 },
            Mail::Test,
            Mail::Alert { problems: vec!["disk".into(), "backup".into()], panel: "http://localhost:23651".into() },
        ];
        for mail in &all {
            let [es, en, both] = [Some(Lang::Es), Some(Lang::En), None].map(|l| mail.text(l, "PC"));
            assert_ne!(es.1, en.1, "{}", mail.kind());
            assert!(both.1.contains(&es.1) && both.1.contains(&en.1), "{}", mail.kind());
            for (subject, body) in [&es, &en, &both] {
                assert!(!subject.is_empty() && body.ends_with('\n') && !body.contains("  "), "{}", mail.kind());
                m.message("someone@example.test", subject, body).unwrap();
            }
        }
    }

    #[test]
    fn days_are_written_the_same_way_everywhere() {
        assert_eq!([0, 951_782_400_000, 1_800_489_600_000, 1_798_761_599_999].map(day), ["1970-01-01", "2000-02-29", "2027-01-21", "2026-12-31"]);
    }

    #[test]
    fn a_language_is_read_from_the_header() {
        assert_eq!(["es", "es-ES,es;q=0.9", "EN-us", "fr", "", "e"].map(Lang::parse), [Some(Lang::Es), Some(Lang::Es), Some(Lang::En), None, None, None]);
    }
}
