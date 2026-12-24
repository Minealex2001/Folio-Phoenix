//! A server of one's own at home has no name anybody else vouches for: its address carries the fingerprint of its
//! TLS key (`https://192.168.1.20:23650#K7QM-2XVD-9RTH-4WPA`, `folio_cloud_proto::pin`), and it is that key or
//! nothing. The certificate's name and dates say nothing here, and are not looked at.

use std::sync::{Arc, Mutex};

use anyhow::Result;
use folio_cloud_proto::pin::{fingerprint, parse_fingerprint};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned};
use ureq::unversioned::transport::{Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, Transport, TransportAdapter};

/// The address to call and the fingerprint it must have. With a `#` that is no fingerprint nothing is ever
/// accepted: `Some("")`.
pub(crate) fn split(base: &str) -> (&str, Option<String>) {
    match base.split_once('#') {
        None => (base.trim_end_matches('/'), None),
        Some((b, f)) => (b.trim_end_matches('/'), Some(parse_fingerprint(f).unwrap_or_default())),
    }
}

/// The server was there, and its certificate was not good.
pub(crate) fn unproven(e: &ureq::Error) -> bool {
    let tls = |e: &rustls::Error| matches!(e, rustls::Error::InvalidCertificate(_));
    match e {
        ureq::Error::Rustls(e) => tls(e),
        ureq::Error::Io(e) => e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()).is_some_and(tls),
        _ => false,
    }
}

/// Takes any certificate and says whose it was: only to ask a server who it is (`find.rs`), never to tell it anything.
#[derive(Debug)]
struct Anyone {
    seen: Arc<Mutex<Option<String>>>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Anyone {
    fn verify_server_cert(&self, cert: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        let key = rustls::server::ParsedCertificate::try_from(cert)?.subject_public_key_info();
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(fingerprint(key.as_ref()));
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// An agent that notes in `seen` the fingerprint of whoever answers.
pub(crate) fn agent_for_anyone(config: ureq::config::Config, provider: Arc<CryptoProvider>, seen: Arc<Mutex<Option<String>>>) -> Result<ureq::Agent> {
    let v = Arc::new(Anyone { seen, provider: provider.clone() });
    Ok(with(config, Arc::new(ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions()?.dangerous().with_custom_certificate_verifier(v).with_no_client_auth())))
}

pub(crate) fn with(config: ureq::config::Config, c: Arc<ClientConfig>) -> ureq::Agent {
    use ureq::unversioned::transport::TcpConnector;
    ureq::Agent::with_parts(config, ().chain(TcpConnector::default()).chain(Tls(c)), ureq::unversioned::resolver::DefaultResolver::default())
}

#[derive(Debug)]
struct Pinned {
    print: String,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(&self, cert: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        let key = rustls::server::ParsedCertificate::try_from(cert)?.subject_public_key_info();
        if fingerprint(key.as_ref()) == self.print { Ok(ServerCertVerified::assertion()) } else { Err(CertificateError::ApplicationVerificationFailure.into()) }
    }
    // That the server has the key, and not only its certificate.
    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// TLS that takes only the server with this fingerprint.
pub(crate) fn tls(print: &str, provider: Arc<CryptoProvider>) -> Result<Arc<ClientConfig>> {
    let v = Arc::new(Pinned { print: print.into(), provider: provider.clone() });
    Ok(Arc::new(ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions()?.dangerous().with_custom_certificate_verifier(v).with_no_client_auth()))
}

/// ureq's own TLS, with a [`ClientConfig`] of ours: it does not take a way of checking certificates.
#[derive(Debug)]
pub(crate) struct Tls(pub Arc<ClientConfig>);

pub(crate) struct Wrapped {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter>,
}

impl std::fmt::Debug for Wrapped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Wrapped")
    }
}

impl<In: Transport> Connector<In> for Tls {
    type Out = Either<In, Wrapped>;

    fn connect(&self, d: &ConnectionDetails, chained: Option<In>) -> Result<Option<Self::Out>, ureq::Error> {
        let Some(t) = chained else { return Ok(None) };
        if !d.needs_tls() {
            return Ok(Some(Either::A(t)));
        }
        let host = d.uri.host().unwrap_or_default().trim_matches(['[', ']']);
        let name = ServerName::try_from(host.to_string()).map_err(|_| ureq::Error::Tls("the server's name"))?;
        let conn = ClientConnection::new(self.0.clone(), name)?;
        let mut sock = TransportAdapter::new(t.boxed(), d.current_time.clone());
        sock.set_timeout(d.timeout);
        let mut stream = StreamOwned::new(conn, sock);
        // Before anything is sent, so that a wrong server never sees a request.
        stream.conn.complete_io(&mut stream.sock)?;
        Ok(Some(Either::B(Wrapped { buffers: LazyBuffers::new(d.config.input_buffer_size(), d.config.output_buffer_size()), stream })))
    }
}

impl Transport for Wrapped {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        use std::io::Write as _;
        self.stream.get_mut().set_timeout(timeout);
        Ok(self.stream.write_all(&self.buffers.output()[..amount])?)
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        use std::io::Read as _;
        self.stream.get_mut().set_timeout(timeout);
        let n = self.stream.read(self.buffers.input_append_buf())?;
        self.buffers.input_appended(n);
        Ok(n > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.get_mut().get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

/// An agent for `base`, whatever vouches for it.
pub(crate) fn agent(config: ureq::config::Config, print: Option<&str>, provider: Arc<CryptoProvider>) -> ureq::Agent {
    let ours = match print {
        Some(p) => Some(tls(p, provider)),
        None if cfg!(target_os = "android") => Some(crate::vouch::tls(provider)),
        None => None,
    };
    match ours {
        None => config.new_agent(),
        Some(Ok(c)) => with(config, c),
        // The provider has no version of TLS: every call says so.
        Some(Err(_)) => unreachable!("the provider this program is built with has TLS 1.2 and 1.3"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_brings_its_fingerprint() {
        assert_eq!(split("https://10.0.0.2:23650#abcd-efgh-jklm-npqr"), ("https://10.0.0.2:23650", Some("ABCD-EFGH-JKLM-NPQR".into())));
        assert_eq!(split("https://folio.example.org/"), ("https://folio.example.org", None));
        assert_eq!(split("https://10.0.0.2#x"), ("https://10.0.0.2", Some(String::new())));
    }
}
