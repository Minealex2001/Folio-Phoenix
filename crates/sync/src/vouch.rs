//! Certificates on Android: only its Java side knows which authorities it trusts, so the app asks it for us
//! (`crates/mobile`). Everywhere else rustls-platform-verifier does.

use std::sync::{Arc, OnceLock};

use anyhow::Result;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::verify_server_name;
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, SignatureScheme};

/// Whether the system trusts this chain (DER, the server's first) for this host.
pub type Vouch = Arc<dyn Fn(Vec<Vec<u8>>, String) -> bool + Send + Sync>;

static SYSTEM: OnceLock<Vouch> = OnceLock::new();

/// To be called before anything else here on Android. Until then no server is trusted. The first one stays.
pub fn set_system(v: Vouch) {
    let _ = SYSTEM.set(v);
}

struct System {
    vouch: Option<Vouch>,
    provider: Arc<CryptoProvider>,
}

impl std::fmt::Debug for System {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("System")
    }
}

impl ServerCertVerifier for System {
    fn verify_server_cert(&self, cert: &CertificateDer<'_>, others: &[CertificateDer<'_>], name: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        // Android answers for the chain and its dates; not for whose certificate it is.
        verify_server_name(&ParsedCertificate::try_from(cert)?, name)?;
        let chain = std::iter::once(cert).chain(others).map(|c| c.as_ref().to_vec()).collect();
        match &self.vouch {
            Some(v) if v(chain, name.to_str().into_owned()) => Ok(ServerCertVerified::assertion()),
            _ => Err(CertificateError::UnknownIssuer.into()),
        }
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

fn with(vouch: Option<Vouch>, provider: Arc<CryptoProvider>) -> Result<Arc<ClientConfig>> {
    let v = Arc::new(System { vouch, provider: provider.clone() });
    Ok(Arc::new(ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions()?.dangerous().with_custom_certificate_verifier(v).with_no_client_auth()))
}

/// TLS that trusts what Android trusts.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn tls(provider: Arc<CryptoProvider>) -> Result<Arc<ClientConfig>> {
    with(SYSTEM.get().cloned(), provider)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_the_name_and_the_system_are_asked() {
        let c = rcgen::generate_simple_self_signed(vec!["folio.example.org".to_string()]).unwrap().cert.der().clone();
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let ask = |vouch: Option<Vouch>, host: &str| {
            let v = System { vouch, provider: provider.clone() };
            v.verify_server_cert(&c, &[], &ServerName::try_from(host.to_string()).unwrap(), &[], UnixTime::now()).is_ok()
        };
        let der = c.as_ref().to_vec();
        let yes: Vouch = Arc::new(move |chain, host| chain == [der.clone()] && host == "folio.example.org");
        assert!(ask(Some(yes), "folio.example.org"));
        assert!(!ask(Some(Arc::new(|_, _| true)), "other.example.org"), "somebody else's certificate");
        assert!(!ask(Some(Arc::new(|_, _| false)), "folio.example.org"));
        assert!(!ask(None, "folio.example.org"), "nobody to ask");
    }
}
