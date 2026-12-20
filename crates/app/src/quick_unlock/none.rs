//! Systems without a module of their own: quick unlock is not offered, and says why.

use super::{Availability, Method, QuickError, SecureStore, WrapKey};

pub struct Nothing;

static STORE: Nothing = Nothing;

pub fn store() -> &'static dyn SecureStore {
    &STORE
}

fn why() -> String {
    folio_i18n::tr!("data-security-quick-none-why")
}

impl SecureStore for Nothing {
    fn availability(&self) -> Availability {
        Availability::Unavailable(Method::Keyring, why())
    }
    fn create(&self, _: &str, _: &str) -> Result<WrapKey, QuickError> {
        Err(QuickError::Unavailable(why()))
    }
    fn release(&self, _: &str, _: &str) -> Result<WrapKey, QuickError> {
        Err(QuickError::Unavailable(why()))
    }
    fn delete(&self, _: &str) -> Result<(), QuickError> {
        Ok(())
    }
    fn exists(&self, _: &str) -> bool {
        false
    }
}
