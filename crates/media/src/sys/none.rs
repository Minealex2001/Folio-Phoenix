//! No player here.

use crate::{Frame, Problem, Source, State};

pub enum Player {}

impl Player {
    pub fn open(_: Source) -> Result<Self, Problem> {
        Err(Problem::NoPlayer)
    }
    pub fn state(&mut self) -> State {
        match *self {}
    }
    pub fn play(&mut self) {}
    pub fn pause(&mut self) {}
    pub fn ended(&self) -> bool {
        true
    }
    pub fn duration_ms(&self) -> i64 {
        0
    }
    pub fn position_ms(&self) -> i64 {
        0
    }
    pub fn seek_ms(&mut self, _: i64) {}
    pub fn set_speed(&mut self, _: f32) {}
    pub fn set_volume(&mut self, _: f32) {}
    pub fn frame(&mut self) -> Option<Frame> {
        None
    }
}
