//! What Quill does with the computer (`docs/ASISTENTE.md`): opens programs, the volume, locking and power, files by
//! name, a voice and its three sounds. One module per system behind the same functions (`sys/`). No window and no
//! visible text: the app puts the words. **Everything here may take a while: call it from a background thread.**
//!
//! The log gets counts, durations and technical errors: never the name of a program, a file or what is said.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

// The pure parts of one system are also compiled in the tests of the others.
#[cfg(any(target_os = "linux", test))]
mod desktop;
mod files;
mod names;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod play;
mod speech;
#[cfg(any(target_os = "linux", test))]
mod ssip;
#[cfg_attr(target_os = "linux", path = "sys/linux.rs")]
#[cfg_attr(windows, path = "sys/windows.rs")]
#[cfg_attr(target_os = "macos", path = "sys/macos.rs")]
#[cfg_attr(not(any(target_os = "linux", windows, target_os = "macos")), path = "sys/none.rs")]
mod sys;
mod tones;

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

/// The same, and why, in the log.
fn told<T>(what: &'static str, r: Result<T, Failed>) -> Result<T, Failed> {
    if let Err(e) = &r {
        folio_log::warn(what, &[("reason", folio_log::err(e))]);
    }
    r
}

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
    let mut all = sys::apps();
    all.retain(|p| !p.name.trim().is_empty());
    all.sort_by_cached_key(|p| names::plain(&p.name));
    folio_log::debug("hands: programs", &[("count", all.len().into())]);
    all
}

/// The one meant by `said` («el navegador», «photoshop»). `None` when there is none, or when two fit equally. With
/// «the browser» and the like, the one the system uses.
pub fn best<'a>(all: &'a [Program], said: &str) -> Option<&'a Program> {
    names::best(all, said, &sys::chosen)
}

pub fn open(p: &Program) -> Result<(), Failed> {
    told("hands: a program was not opened", sys::open(p))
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

/// How loud, from 0 to 100, and whether it is silenced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Level {
    at: u8,
    muted: bool,
}

impl Level {
    fn after(self, to: Sound) -> Level {
        match to {
            Sound::Up => Level { at: self.at.saturating_add(10).min(100), muted: false },
            Sound::Down => Level { at: self.at.saturating_sub(10), ..self },
            Sound::Mute => Level { muted: true, ..self },
            Sound::Unmute => Level { muted: false, ..self },
            Sound::Set(n) => Level { at: n.min(100), muted: false },
        }
    }

    fn heard(self) -> u8 {
        if self.muted { 0 } else { self.at }
    }
}

/// Changes the volume of the computer and says how it was left: 0 to 100, and 0 when muted.
pub fn volume(to: Sound) -> Result<u8, Failed> {
    let change = || {
        let mixer = sys::Mixer::new()?;
        let now = mixer.level()?;
        let then = now.after(to);
        if then.at != now.at {
            mixer.set(then.at)?;
        }
        if then.muted != now.muted {
            mixer.mute(then.muted)?;
        }
        Ok(mixer.level()?.heard())
    };
    told("hands: the volume was not changed", change())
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
pub fn power(to: Power) -> Result<(), Failed> {
    folio_log::info("hands: power", &[("order", match to {
        Power::Lock => "lock".into(),
        Power::Sleep => "sleep".into(),
        Power::Restart => "restart".into(),
        Power::Off => "off".into(),
    })]);
    told("hands: the power order was not taken", sys::power(to))
}

/// Whether the session of the system is locked now. `false` when nobody says.
pub fn locked() -> bool {
    sys::locked()
}

/// Files of the person whose name fits `said` («el pdf del contrato»; with «carpeta», folders), the best first and at
/// most `most`; between equals, the newest. It ends by itself in a few seconds, or as soon as `cancel` is true.
pub fn files(said: &str, most: usize, cancel: &AtomicBool) -> Vec<PathBuf> {
    files::find(said, most, cancel)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chime {
    Listen,
    Done,
    Fail,
}

/// One of the sounds of Quill, the same as in Android. It returns at once.
pub fn chime(c: Chime) {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    let _ = std::thread::Builder::new().name("folio-chime".into()).spawn(move || told("hands: a sound was not played", play::whole(|rate| tones::samples(c, rate))));
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    let _ = tones::samples(c, 8000);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_of_the_volume() {
        let l = |at, muted| Level { at, muted };
        assert_eq!(l(95, true).after(Sound::Up), l(100, false));
        assert_eq!(l(5, false).after(Sound::Down), l(0, false));
        assert_eq!(l(40, false).after(Sound::Mute), l(40, true));
        assert_eq!(l(40, true).after(Sound::Mute).heard(), 0);
        assert_eq!(l(40, true).after(Sound::Unmute).heard(), 40);
        assert_eq!(l(40, true).after(Sound::Set(200)), l(100, false));
    }

    /// The real thing, only read: how many there are, never which.
    #[test]
    fn the_system_can_be_asked() {
        let all = apps();
        assert!(all.iter().all(|p| !p.name.is_empty() && !p.id.is_empty()));
        let _ = best(&all, "el navegador");
        assert!(!locked());
        let v = voices();
        assert!(v.iter().all(|v| !v.id.is_empty()));
        let volume = sys::Mixer::new().and_then(|m| m.level());
        eprintln!("programs: {}, voices: {}, volume: {}", all.len(), v.len(), volume.map_or_else(|e| e.to_string(), |_| "read".into()));
    }
}
