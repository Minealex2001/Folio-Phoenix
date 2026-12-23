//! The browser's place for secrets ([`folio_store::web::secret`]), called as the keychain of a computer.

use zeroize::Zeroizing;

use crate::{Place, SecretError, SecretStore};

pub struct SystemKeyring {
    service: String,
}

impl SystemKeyring {
    pub fn new(service: &str) -> Self {
        Self { service: service.into() }
    }

    /// It is always there.
    pub fn probe(&self) -> Result<(), SecretError> {
        Ok(())
    }

    fn name(&self, key: &str) -> String {
        format!("{}/{key}", self.service)
    }
}

impl SecretStore for SystemKeyring {
    fn place(&self) -> Place {
        Place::Keyring
    }

    fn get(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Ok(folio_store::web::secret(&self.name(key)).map(Zeroizing::new))
    }

    fn put(&self, key: &str, value: &[u8]) -> Result<(), SecretError> {
        folio_store::web::set_secret(&self.name(key), Some(value));
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        folio_store::web::set_secret(&self.name(key), None);
        Ok(())
    }
}
