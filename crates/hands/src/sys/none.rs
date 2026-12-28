//! A system Folio's assistant does not know: it says so.

use std::path::{Path, PathBuf};

use crate::files::Wanted;
use crate::names::Role;
use crate::speech::On;
use crate::{Failed, How, Level, Power, Program, Voice};

pub fn apps() -> Vec<Program> {
    Vec::new()
}
pub fn chosen(_: Role) -> Vec<String> {
    Vec::new()
}
pub fn open(_: &Program) -> Result<(), Failed> {
    Err(Failed::NotHere)
}

pub struct Mixer;
impl Mixer {
    pub fn new() -> Result<Self, Failed> {
        Err(Failed::NotHere)
    }
    pub fn level(&self) -> Result<Level, Failed> {
        Err(Failed::NotHere)
    }
    pub fn set(&self, _: u8) -> Result<(), Failed> {
        Err(Failed::NotHere)
    }
    pub fn mute(&self, _: bool) -> Result<(), Failed> {
        Err(Failed::NotHere)
    }
}

pub fn power(_: Power) -> Result<(), Failed> {
    Err(Failed::NotHere)
}
pub fn locked() -> bool {
    false
}
pub fn index(_: &Wanted, _: Option<&Path>, _: &dyn Fn() -> bool) -> Option<Vec<PathBuf>> {
    Some(Vec::new())
}
pub fn hidden(_: &std::fs::DirEntry) -> bool {
    false
}
pub fn voices() -> Vec<Voice> {
    Vec::new()
}

#[derive(Default)]
pub struct Mouth;
impl Mouth {
    pub fn say(&self, _: &str, _: &How, _: On) -> Result<(), Failed> {
        Err(Failed::NotHere)
    }
    pub fn stop(&self) {}
}
