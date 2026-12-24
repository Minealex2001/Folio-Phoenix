//! Passkeys with the phone's own dialog (Credential Manager; https://developer.android.com/identity/passkeys). Android
//! lets the app use those of a server only when that server says it is Folio (`crates/cloud-server/src/android.rs`):
//! where it does not, they are not offered.

use folio_cloud_proto::account::CredId;
use folio_cloud_proto::crypto::unb64url;
use folio_cloud_proto::prf::PrfOutput;
use folio_sync::account::{self as sync, SignIn};
use folio_sync::{PasskeyAnswer, PasskeyError, PasskeyProvider, PasskeyRequest};
use serde_json::{Value, json};

use super::*;

#[derive(uniffi::Enum)]
pub enum PasskeySaid {
    /// WebAuthn's JSON.
    Answer { json: String },
    Cancelled,
    /// This phone has one of the account.
    Already,
    Failed { why: String },
}

/// The system's dialog. It waits for the person. `options`: WebAuthn's JSON.
#[uniffi::export(with_foreign)]
pub trait PasskeyDialog: Send + Sync {
    fn create(&self, options: String) -> PasskeySaid;
    fn get(&self, options: String) -> PasskeySaid;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PasskeyIn {
    Open,
    /// It signed in, and the keys want the password: [`Folio::unlock`].
    Locked,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PasskeyRow {
    pub id: String,
    pub label: String,
    pub created_ms: i64,
    pub used_ms: Option<i64>,
}

struct Dialog(Arc<dyn PasskeyDialog>);

impl Dialog {
    fn run(&self, req: &PasskeyRequest, create: bool) -> std::result::Result<PasskeyAnswer, PasskeyError> {
        let bad = |why: &str| PasskeyError::Failed(why.into());
        let options: Value = serde_json::from_str(&req.options).map_err(|e| PasskeyError::Failed(e.to_string()))?;
        let options = options.get("publicKey").ok_or_else(|| bad("options without publicKey"))?.to_string();
        let said = if create { self.0.create(options) } else { self.0.get(options) };
        match said {
            PasskeySaid::Answer { json } => read(Zeroizing::new(json)).ok_or_else(|| bad("an answer that is not a credential")),
            PasskeySaid::Cancelled => Err(PasskeyError::Cancelled),
            PasskeySaid::Already => Err(PasskeyError::AlreadyThere),
            PasskeySaid::Failed { why } => Err(PasskeyError::Failed(why)),
        }
    }
}

/// What the PRF gave opens the account's keys: it is taken out before the rest goes to the server.
fn read(json: Zeroizing<String>) -> Option<PasskeyAnswer> {
    let mut v: Value = serde_json::from_str(&json).ok()?;
    let id = CredId::parse(v.get("id")?.as_str()?)?;
    let ext = v.as_object_mut()?.insert("clientExtensionResults".into(), json!({}));
    let at = |p: &str| ext.as_ref().and_then(|e| e.pointer(p));
    let prf = at("/prf/results/first").and_then(Value::as_str).and_then(unb64url).map(Zeroizing::new).and_then(|b| PrfOutput::from_slice(&b).ok());
    Some(PasskeyAnswer { id, credential: v.to_string(), prf_enabled: at("/prf/enabled") == Some(&Value::Bool(true)), prf })
}

impl PasskeyProvider for Dialog {
    fn create(&self, req: &PasskeyRequest) -> std::result::Result<PasskeyAnswer, PasskeyError> {
        self.run(req, true)
    }

    fn get(&self, req: &PasskeyRequest) -> std::result::Result<PasskeyAnswer, PasskeyError> {
        self.run(req, false)
    }
}

fn provider(d: Arc<dyn PasskeyDialog>) -> Arc<dyn PasskeyProvider> {
    Arc::new(Dialog(d))
}

impl Inner {
    fn passkey_in(self: &Arc<Self>, r: SignIn) -> Result<PasskeyIn> {
        match r {
            SignIn::Open(a) => {
                self.start(a);
                Ok(PasskeyIn::Open)
            }
            SignIn::Locked(s) => {
                *lock(&self.going) = Going::Ready(s);
                Ok(PasskeyIn::Locked)
            }
            SignIn::Deleting(l) => {
                *lock(&self.going) = Going::Leaving(l);
                Err(Problem::Deleting { text: folio_i18n::tr!("mobile-err-deleting") })
            }
        }
    }
}

#[uniffi::export]
impl Folio {
    /// Whether this app, `package`, signed with the certificate `cert` (its SHA-256), can use passkeys of `server`, or of the account's.
    pub fn passkeys_work(&self, server: Option<String>, package: String, cert: Vec<u8>) -> bool {
        let me = &self.0;
        let Some(base) = server.or_else(|| me.account().map(|a| a.base.clone())) else { return false };
        me.rt.block_on(folio_sync::passkey::for_android(&base, &package, &cert))
    }

    pub fn passkey_sign_in(&self, server: String, dialog: Arc<dyn PasskeyDialog>) -> Result<PasskeyIn> {
        let me = &self.0;
        let r = me.rt.block_on(sync::sign_in_with_passkey(&server, &provider(dialog), 0, &me.place, &me.device))?;
        me.passkey_in(r)
    }

    /// Keep the account the passkey is of, which was being deleted, and go on.
    pub fn passkey_keep(&self) -> Result<PasskeyIn> {
        let me = &self.0;
        let l = match std::mem::replace(&mut *lock(&me.going), Going::None) {
            Going::Leaving(l) => l,
            other => {
                *lock(&me.going) = other;
                return Err(Problem::again());
            }
        };
        let r = me.rt.block_on(l.keep())?;
        me.passkey_in(r)
    }

    pub fn passkeys(&self) -> Result<Vec<PasskeyRow>> {
        let me = &self.0;
        let a = me.account().ok_or_else(Problem::again)?;
        let all = me.rt.block_on(a.passkeys())?;
        Ok(all.into_iter().map(|p| PasskeyRow { id: p.credential.to_string(), label: p.label, created_ms: p.created_ms, used_ms: p.last_used_ms }).collect())
    }

    /// Whether it opens the keys too: if not, another phone will ask for the password after it.
    pub fn passkey_add(&self, password: String, dialog: Arc<dyn PasskeyDialog>) -> Result<bool> {
        let me = &self.0;
        let a = me.account().ok_or_else(Problem::again)?;
        let password = Zeroizing::new(password);
        Ok(me.rt.block_on(async {
            a.confirm_password(password.as_bytes()).await?;
            a.add_passkey(&provider(dialog), 0, &me.device).await.map(|(_, opens)| opens)
        })?)
    }

    pub fn passkey_remove(&self, id: String, password: String) -> Result<()> {
        let me = &self.0;
        let a = me.account().ok_or_else(Problem::again)?;
        let password = Zeroizing::new(password);
        let id = CredId::parse(&id).context("not a passkey")?;
        Ok(me.rt.block_on(async {
            a.confirm_password(password.as_bytes()).await?;
            a.remove_passkey(&id).await
        })?)
    }
}

#[cfg(test)]
mod tests {
    use folio_cloud_proto::crypto::b64url;

    use super::*;

    #[test]
    fn what_opens_the_keys_does_not_go_to_the_server() {
        let (id, out) = (b64url(&[7; 16]), b64url(&[9; 32]));
        let a = read(Zeroizing::new(format!(r#"{{"id":"{id}","rawId":"{id}","type":"public-key","response":{{}},"clientExtensionResults":{{"prf":{{"enabled":true,"results":{{"first":"{out}"}}}}}}}}"#))).unwrap();
        assert!(a.prf.is_some() && a.prf_enabled && !a.credential.contains(&out) && a.credential.contains(&id));
        let a = read(Zeroizing::new(format!(r#"{{"id":"{id}"}}"#))).unwrap();
        assert!(a.prf.is_none() && !a.prf_enabled);
        assert!(read(Zeroizing::new("{}".into())).is_none());
    }
}
