//! What Quill does with the computer (`docs/ASISTENTE.md`): opens programs, the volume, locking and power, files by
//! name, a voice and its three sounds. One module per system behind the same functions (`sys/`). No window and no
//! visible text: the app puts the words. **Everything here may take a while: call it from a background thread.**
//!
//! The log gets counts, durations and technical errors: never the name of a program, a file or what is said.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

mod speech;

pub use speech::{How, Said, Speaker, Speed, Voice, voices};

/// Why something was not done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    /// This computer has nothing to do it with (no sound card, no speech service, a screen without volume…).
    NotHere,
    /// The system or a program said no: a permission, unsaved work, a policy.
    Refused,
    /// Technical, for the log: never a name.
    Other(String),
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failed::NotHere => f.write_str("not on this computer"),
            Failed::Refused => f.write_str("refused"),
            Failed::Other(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for Failed {}

/// A program that can be opened.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Program {
    /// As the system shows it, in its language.
    pub name: String,
    /// How the system finds it again.
    pub id: String,
}

/// What can be opened, by name. It takes from tens to hundreds of milliseconds: keep it for a while.
pub fn apps() -> Vec<Program> {
    Vec::new()
}

/// The one meant by `said` («el navegador», «photoshop»). `None` when there is none, or when two fit equally.
pub fn best<'a>(_all: &'a [Program], _said: &str) -> Option<&'a Program> {
    None
}

pub fn open(_p: &Program) -> Result<(), Failed> {
    Err(Failed::NotHere)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// A step of ten; it also takes the silence away.
    Up,
    Down,
    Mute,
    Unmute,
    /// 0 to 100.
    Set(u8),
}

/// Changes the volume of the computer and says how it was left: 0 to 100, and 0 when muted.
pub fn volume(_to: Sound) -> Result<u8, Failed> {
    Err(Failed::NotHere)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Lock,
    Sleep,
    Restart,
    Off,
}

/// Never forced: a program with something unsaved can still object. **Restarting and turning off, only after a «yes»**,
/// which whoever calls asks for. `Ok`: the system took the order, not that it has finished.
pub fn power(_to: Power) -> Result<(), Failed> {
    Err(Failed::NotHere)
}

/// Files of the person whose name fits `said` («el pdf del contrato»; with «carpeta», folders), the best first and at
/// most `most`. It ends by itself in a few seconds, or as soon as `cancel` is true.
pub fn files(_said: &str, _most: usize, _cancel: &AtomicBool) -> Vec<PathBuf> {
    Vec::new()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chime {
    Listen,
    Done,
    Fail,
}

/// One of the sounds of Quill, the same as in Android. It returns at once.
pub fn chime(_c: Chime) {}
