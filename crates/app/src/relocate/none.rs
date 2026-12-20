//! Windows and other systems: nothing to move. Windows has its own installer (`crates/setup`), which puts Folio
//! in its place; there is no «out of place» to offer. That is the design, not a missing feature.
#![allow(dead_code)]

use super::{Candidate, Existing, Relaunch, Result};

pub fn detect() -> Option<Candidate> {
    None
}

pub fn existing() -> Option<Existing> {
    None
}

pub fn relocate(_: &Candidate, _: &(dyn Fn(f32) + Sync)) -> Result<Relaunch> {
    Err("there is nothing to move on this system".into())
}

pub fn open_existing(_: &Candidate) -> Result<Relaunch> {
    Err("there is nothing to open on this system".into())
}

pub fn after_arrival(_: &super::Arrival) {}
