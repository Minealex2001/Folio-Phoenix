//! System calendar backend: not written yet for this system (see `syscal.rs`).

use super::{Access, Backend, SysCalendar, SysError, SysEvent};

pub struct Sys;

impl Sys {
    pub fn new() -> Self {
        Sys
    }
}

impl Backend for Sys {
    fn access(&self) -> Access {
        Access::Unavailable("Este sistema no tiene un calendario que Folio sepa leer".into())
    }
    fn request(&self) -> Access {
        self.access()
    }
    fn calendars(&self) -> Result<Vec<SysCalendar>, SysError> {
        Err(SysError::NoAccess)
    }
    fn events(&self, _calendar_id: &str, _from_ms: i64, _to_ms: i64) -> Result<Vec<SysEvent>, SysError> {
        Err(SysError::NoAccess)
    }
    fn open_settings(&self) -> bool {
        false
    }
}
