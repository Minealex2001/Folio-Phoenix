//! Systems without a module of their own: quick unlock is not offered, and says why.

use super::{Availability, Method, QuickError, SecureStore, WrapKey};

pub struct Nothing;

static STORE: Nothing = Nothing;

pub fn store() -> &'static dyn SecureStore {
    &STORE
}

const WHY: &str = "Este sistema no tiene un almacén seguro que Folio sepa usar.";

impl SecureStore for Nothing {
    fn availability(&self) -> Availability {
        Availability::Unavailable(Method::Keyring, WHY.into())
    }
    fn create(&self, _: &str, _: &str) -> Result<WrapKey, QuickError> {
        Err(QuickError::Unavailable(WHY.into()))
    }
    fn release(&self, _: &str, _: &str) -> Result<WrapKey, QuickError> {
        Err(QuickError::Unavailable(WHY.into()))
    }
    fn delete(&self, _: &str) -> Result<(), QuickError> {
        Ok(())
    }
    fn exists(&self, _: &str) -> bool {
        false
    }
}
