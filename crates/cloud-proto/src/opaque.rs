//! OPAQUE (RFC 9807) with `opaque-ke` 4.0.1: the encryption password of the account and the
//! password of each notebook that has its own. The server keeps a registration record that does not
//! let it test passwords offline (it would also need its OPRF seed, kept outside the database), and
//! every guess needs a round trip to it, which it limits. The client gets an `export_key` that only
//! the right password gives; it wraps the account key or a member key (`account.rs`, `roster.rs`).
//!
//! Cipher suite (fixed; changing it is a new suite id and a new registration):
//! - OPRF: ristretto255-SHA512 (RFC 9497), key exchange 3DH over ristretto255 with SHA-512;
//! - KSF (the stretching RFC 9807 §4.3.1 allows on the client): **Argon2id, m = 64 MiB, t = 3, p = 1**,
//!   salt `"folio-cloud/opaque-ksf/v1"` (the OPRF output is already unique per password and
//!   account). About 0.2–0.4 s on a desktop and around a second on a mid-range phone; single lane, so
//!   a future wasm build gives the same result.
//! - identities: client = the record's owner (`acct:<account>` or `nb:<notebook>:<account>`),
//!   server = `folio-cloud`; context `folio-cloud/opaque/v1`. Both sides must agree or the login
//!   fails, so a record cannot be replayed for another owner.

use generic_array::{ArrayLength, GenericArray};
use opaque_ke::errors::InternalError;
use opaque_ke::ksf::Ksf;
use opaque_ke::{
    ClientLogin, ClientLoginFinishParameters, ClientRegistration, ClientRegistrationFinishParameters, CredentialFinalization, CredentialRequest, CredentialResponse,
    Identifiers, RegistrationRequest, RegistrationResponse, RegistrationUpload, ServerLogin, ServerLoginParameters, ServerRegistration, ServerSetup,
};
use rand_core_opaque::OsRng;
use zeroize::Zeroizing;

/// Suite id stored next to each record (only 1 exists).
pub const SUITE: u32 = 1;
const SERVER_ID: &[u8] = b"folio-cloud";
const CONTEXT: &[u8] = b"folio-cloud/opaque/v1";
const KSF_SALT: &[u8] = b"folio-cloud/opaque-ksf/v1";
/// Argon2id parameters of the KSF (memory in KiB, passes, lanes).
pub const KSF_M_KIB: u32 = 64 * 1024;
pub const KSF_T: u32 = 3;
pub const KSF_P: u32 = 1;
/// Largest OPAQUE message accepted anywhere (the biggest, a registration upload, is under 200 B).
pub const MAX_MESSAGE: usize = 1024;

/// Argon2id with Folio's parameters.
#[derive(Default)]
pub struct FolioKsf;

impl Ksf for FolioKsf {
    fn hash<L: ArrayLength<u8>>(&self, input: GenericArray<u8, L>) -> Result<GenericArray<u8, L>, InternalError> {
        let params = argon2_ksf::Params::new(KSF_M_KIB, KSF_T, KSF_P, Some(L::USIZE)).map_err(|_| InternalError::KsfError)?;
        let a = argon2_ksf::Argon2::new(argon2_ksf::Algorithm::Argon2id, argon2_ksf::Version::V0x13, params);
        let mut out = GenericArray::default();
        a.hash_password_into(&input, KSF_SALT, &mut out).map_err(|_| InternalError::KsfError)?;
        Ok(out)
    }
}

pub struct Suite;

impl opaque_ke::CipherSuite for Suite {
    type OprfCs = opaque_ke::Ristretto255;
    type KeyExchange = opaque_ke::TripleDh<opaque_ke::Ristretto255, sha2_opaque::Sha512>;
    type Ksf = FolioKsf;
}

/// Why an OPAQUE step failed. A wrong password is [`OpaqueError::Failed`] and nothing more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpaqueError {
    Malformed,
    /// Wrong password (client), or the client could not prove it (server).
    Failed,
}

impl std::fmt::Display for OpaqueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            OpaqueError::Malformed => "malformed OPAQUE message",
            OpaqueError::Failed => "wrong password",
        })
    }
}

impl std::error::Error for OpaqueError {}

/// The 64-byte export key of a registration or login.
pub type ExportKey = Zeroizing<[u8; 64]>;

/// Who a record belongs to: `acct:<account>` or `nb:<notebook>:<account>`.
pub fn owner_account(account: uuid::Uuid) -> String {
    format!("acct:{account}")
}

pub fn owner_notebook(notebook: uuid::Uuid, account: uuid::Uuid) -> String {
    format!("nb:{notebook}:{account}")
}

fn ids(owner: &str) -> Identifiers<'_> {
    Identifiers { client: Some(owner.as_bytes()), server: Some(SERVER_ID) }
}

fn export(e: &[u8]) -> ExportKey {
    let mut k = Zeroizing::new([0u8; 64]);
    k.copy_from_slice(e);
    k
}

fn small(b: &[u8]) -> Result<&[u8], OpaqueError> {
    if b.len() > MAX_MESSAGE { Err(OpaqueError::Malformed) } else { Ok(b) }
}

// ------------------------------------------------------------------ client

/// A registration in progress on the client.
pub struct ClientRegistering(ClientRegistration<Suite>);

/// Start registering `password`: the request for the server, and the state to finish with.
pub fn client_register_start(password: &[u8]) -> Result<(Vec<u8>, ClientRegistering), OpaqueError> {
    let r = ClientRegistration::<Suite>::start(&mut OsRng, password).map_err(|_| OpaqueError::Malformed)?;
    Ok((r.message.serialize().to_vec(), ClientRegistering(r.state)))
}

impl ClientRegistering {
    /// The upload for the server (its record) and the export key.
    pub fn finish(self, password: &[u8], owner: &str, response: &[u8]) -> Result<(Vec<u8>, ExportKey), OpaqueError> {
        let resp = RegistrationResponse::<Suite>::deserialize(small(response)?).map_err(|_| OpaqueError::Malformed)?;
        let r = self.0.finish(&mut OsRng, password, resp, ClientRegistrationFinishParameters::new(ids(owner), None)).map_err(|_| OpaqueError::Failed)?;
        Ok((r.message.serialize().to_vec(), export(&r.export_key)))
    }
}

/// A login in progress on the client.
pub struct ClientLoggingIn(ClientLogin<Suite>);

pub fn client_login_start(password: &[u8]) -> Result<(Vec<u8>, ClientLoggingIn), OpaqueError> {
    let r = ClientLogin::<Suite>::start(&mut OsRng, password).map_err(|_| OpaqueError::Malformed)?;
    Ok((r.message.serialize().to_vec(), ClientLoggingIn(r.state)))
}

impl ClientLoggingIn {
    /// The finalization for the server and the export key; [`OpaqueError::Failed`] for a wrong
    /// password (the envelope does not open, or the server is not the one of the registration).
    pub fn finish(self, password: &[u8], owner: &str, response: &[u8]) -> Result<(Vec<u8>, ExportKey), OpaqueError> {
        let resp = CredentialResponse::<Suite>::deserialize(small(response)?).map_err(|_| OpaqueError::Malformed)?;
        let r = self.0.finish(&mut OsRng, password, resp, ClientLoginFinishParameters::new(Some(CONTEXT), ids(owner), None)).map_err(|_| OpaqueError::Failed)?;
        Ok((r.message.serialize().to_vec(), export(&r.export_key)))
    }
}

// ------------------------------------------------------------------ server

/// The server's OPAQUE secrets (OPRF seed and key-exchange key pair). Kept outside the database.
pub struct ServerKeys(ServerSetup<Suite>);

impl ServerKeys {
    pub fn generate() -> ServerKeys {
        ServerKeys(ServerSetup::<Suite>::new(&mut OsRng))
    }

    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(self.0.serialize().to_vec())
    }

    pub fn from_bytes(b: &[u8]) -> Result<ServerKeys, OpaqueError> {
        Ok(ServerKeys(ServerSetup::<Suite>::deserialize(b).map_err(|_| OpaqueError::Malformed)?))
    }

    /// Answer a registration request for `owner`.
    pub fn register_start(&self, owner: &str, request: &[u8]) -> Result<Vec<u8>, OpaqueError> {
        let req = RegistrationRequest::<Suite>::deserialize(small(request)?).map_err(|_| OpaqueError::Malformed)?;
        let r = ServerRegistration::<Suite>::start(&self.0, req, owner.as_bytes()).map_err(|_| OpaqueError::Malformed)?;
        Ok(r.message.serialize().to_vec())
    }

    /// Answer a login request for `owner`, with its record (`None`: no record; a fake answer that
    /// looks the same, RFC 9807 §10.9). Returns the answer and the state to finish with.
    pub fn login_start(&self, owner: &str, record: Option<&[u8]>, request: &[u8]) -> Result<(Vec<u8>, Zeroizing<Vec<u8>>), OpaqueError> {
        let req = CredentialRequest::<Suite>::deserialize(small(request)?).map_err(|_| OpaqueError::Malformed)?;
        let file = match record {
            Some(r) => Some(ServerRegistration::<Suite>::deserialize(small(r)?).map_err(|_| OpaqueError::Malformed)?),
            None => None,
        };
        let params = ServerLoginParameters { context: Some(CONTEXT), identifiers: ids(owner) };
        let r = ServerLogin::<Suite>::start(&mut OsRng, &self.0, file, req, owner.as_bytes(), params).map_err(|_| OpaqueError::Malformed)?;
        Ok((r.message.serialize().to_vec(), Zeroizing::new(r.state.serialize().to_vec())))
    }
}

/// The record to store from a registration upload (checked to parse).
pub fn server_register_finish(upload: &[u8]) -> Result<Vec<u8>, OpaqueError> {
    let up = RegistrationUpload::<Suite>::deserialize(small(upload)?).map_err(|_| OpaqueError::Malformed)?;
    Ok(ServerRegistration::<Suite>::finish(up).serialize().to_vec())
}

/// Check the client's finalization: `Ok` only if it knew the password.
pub fn server_login_finish(owner: &str, state: &[u8], finalization: &[u8]) -> Result<(), OpaqueError> {
    let st = ServerLogin::<Suite>::deserialize(small(state)?).map_err(|_| OpaqueError::Malformed)?;
    let fin = CredentialFinalization::<Suite>::deserialize(small(finalization)?).map_err(|_| OpaqueError::Malformed)?;
    st.finish(fin, ServerLoginParameters { context: Some(CONTEXT), identifiers: ids(owner) }).map_err(|_| OpaqueError::Failed)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn register(server: &ServerKeys, owner: &str, pw: &[u8]) -> (Vec<u8>, ExportKey) {
        let (req, st) = client_register_start(pw).unwrap();
        let resp = server.register_start(owner, &req).unwrap();
        let (upload, ek) = st.finish(pw, owner, &resp).unwrap();
        (server_register_finish(&upload).unwrap(), ek)
    }

    fn login(server: &ServerKeys, owner: &str, client_owner: &str, record: Option<&[u8]>, pw: &[u8]) -> Result<ExportKey, OpaqueError> {
        let (req, st) = client_login_start(pw).unwrap();
        let (resp, sstate) = server.login_start(owner, record, &req).unwrap();
        let (fin, ek) = st.finish(pw, client_owner, &resp)?;
        server_login_finish(owner, &sstate, &fin)?;
        Ok(ek)
    }

    /// The whole protocol through opaque-ke's API, with Folio's suite and KSF: the right password
    /// gives the registration's export key; a wrong one, another owner or no record fail; the server
    /// keys survive a round trip through bytes.
    /// A throwaway phrase made at run time (no credential-looking literals in the repository).
    fn phrase(tag: &str) -> Vec<u8> {
        format!("{tag}-{}", crate::crypto::hex(&crate::crypto::random::<8>()[..])).into_bytes()
    }

    #[test]
    fn register_and_login() {
        let (good, bad) = (phrase("good"), phrase("bad"));
        let server = ServerKeys::from_bytes(&ServerKeys::generate().to_bytes()).unwrap();
        let owner = owner_account(uuid::Uuid::from_bytes([1; 16]));
        let (record, ek) = register(&server, &owner, &good);
        assert_eq!(*login(&server, &owner, &owner, Some(&record), &good).unwrap(), *ek);
        assert_eq!(login(&server, &owner, &owner, Some(&record), &bad).unwrap_err(), OpaqueError::Failed);
        // The record of another owner (moved by a server) does not log in.
        let other = owner_account(uuid::Uuid::from_bytes([2; 16]));
        assert_eq!(login(&server, &other, &other, Some(&record), &good).unwrap_err(), OpaqueError::Failed);
        assert_eq!(login(&server, &owner, &other, Some(&record), &good).unwrap_err(), OpaqueError::Failed);
        // No record: a fake answer the client cannot finish.
        assert_eq!(login(&server, &owner, &owner, None, &good).unwrap_err(), OpaqueError::Failed);
        // Another server's keys: the login fails.
        let server2 = ServerKeys::generate();
        assert_eq!(login(&server2, &owner, &owner, Some(&record), &good).unwrap_err(), OpaqueError::Failed);
        // Registering again (a new password) gives another export key.
        let (_, ek2) = register(&server, &owner, &good);
        assert_ne!(*ek2, *ek, "fresh envelope nonce");
        assert_eq!(client_login_start(b"x").unwrap().1.finish(b"x", &owner, &[0u8; 2000]).unwrap_err(), OpaqueError::Malformed);
    }
}
