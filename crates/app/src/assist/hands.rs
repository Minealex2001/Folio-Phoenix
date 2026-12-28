//! What the assistant does to the computer, behind an interface so that a test does nothing: with
//! `FOLIO_ASSIST_FAKE=<file>` (debug builds) every thing it would open, send, move or say is a line of that file, and the
//! files it finds are those beside it.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use folio_hands::{Chime, Failed, Power, Program, Sound};
use folio_music::system::{self, Order as Tune};
use folio_quill::orders::PowerAct;
use gpui::{App, ClipboardItem};

use super::brain::Hand;

/// Everything here may take its time, except [`Hands::chime`].
pub trait Hands: Send + Sync {
    fn apps(&self) -> Vec<Program>;
    fn open(&self, p: &Program) -> Result<(), Failed>;
    fn volume(&self, s: Sound) -> Result<u8, Failed>;
    fn power(&self, p: Power) -> Result<(), Failed>;
    fn files(&self, said: &str, stop: &AtomicBool) -> Vec<PathBuf>;
    /// Of whatever sounds in this computer. `false`: nothing does.
    fn tune(&self, t: Tune) -> bool;
    /// Something that the system opens: an address, a file.
    fn link(&self, url: &str, cx: &mut App);
    fn show(&self, p: PathBuf, folder: bool, cx: &mut App);
    fn copy(&self, text: String, cx: &mut App);
    fn chime(&self, c: Chime);
    /// What it says aloud, in a fake one: nothing sounds.
    fn mute(&self, _text: &str) -> bool {
        false
    }
}

pub fn hands() -> Arc<dyn Hands> {
    match crate::quill::service::debug_env("FOLIO_ASSIST_FAKE") {
        Some(f) => Arc::new(Fake(PathBuf::from(f))),
        None => Arc::new(Real),
    }
}

struct Real;

impl Hands for Real {
    fn apps(&self) -> Vec<Program> {
        folio_hands::apps()
    }
    fn open(&self, p: &Program) -> Result<(), Failed> {
        folio_hands::open(p)
    }
    fn volume(&self, s: Sound) -> Result<u8, Failed> {
        folio_hands::volume(s)
    }
    fn power(&self, p: Power) -> Result<(), Failed> {
        folio_hands::power(p)
    }
    fn files(&self, said: &str, stop: &AtomicBool) -> Vec<PathBuf> {
        folio_hands::files(said, 6, stop)
    }
    fn tune(&self, t: Tune) -> bool {
        let Some(o) = system::look(None, false) else { return false };
        system::order(&o, t);
        true
    }
    fn link(&self, url: &str, cx: &mut App) {
        cx.open_url(url);
    }
    fn show(&self, p: PathBuf, folder: bool, cx: &mut App) {
        if folder { cx.reveal_path(&p) } else { cx.open_with_system(&p) }
    }
    fn copy(&self, text: String, cx: &mut App) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
    fn chime(&self, c: Chime) {
        folio_hands::chime(c);
    }
}

struct Fake(PathBuf);

impl Fake {
    fn note(&self, line: String) {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.0) {
            let _ = writeln!(f, "{line}");
        }
    }
}

impl Hands for Fake {
    fn apps(&self) -> Vec<Program> {
        ["Calculadora", "LibreOffice Calc", "Firefox"].map(|n| Program { name: n.into(), id: n.to_lowercase() }).into()
    }
    fn open(&self, p: &Program) -> Result<(), Failed> {
        self.note(format!("open {}", p.name));
        Ok(())
    }
    fn volume(&self, s: Sound) -> Result<u8, Failed> {
        self.note(format!("volume {s:?}"));
        Ok(match s {
            Sound::Set(n) => n,
            Sound::Mute => 0,
            Sound::Up => 50,
            _ => 30,
        })
    }
    fn power(&self, p: Power) -> Result<(), Failed> {
        self.note(format!("power {p:?}"));
        Ok(())
    }
    fn files(&self, said: &str, _: &AtomicBool) -> Vec<PathBuf> {
        let words: Vec<String> = folio_store::dateparse::fold(said).split_whitespace().filter(|w| w.len() > 2).map(str::to_string).collect();
        let all = self.0.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path());
        all.filter(|p| p.file_name().is_some_and(|n| words.iter().all(|w| folio_store::dateparse::fold(&n.to_string_lossy()).contains(w)))).collect()
    }
    fn tune(&self, t: Tune) -> bool {
        self.note(format!("music {}", match t { Tune::Play => "play", Tune::Pause => "pause", Tune::Next => "next", _ => "previous" }));
        true
    }
    fn link(&self, url: &str, _: &mut App) {
        self.note(format!("link {url}"));
    }
    fn show(&self, p: PathBuf, folder: bool, _: &mut App) {
        self.note(format!("{} {}", if folder { "folder" } else { "file" }, p.file_name().unwrap_or_default().to_string_lossy()));
    }
    fn copy(&self, text: String, _: &mut App) {
        self.note(format!("copy {} letters", text.chars().count()));
    }
    fn chime(&self, c: Chime) {
        self.note(format!("chime {c:?}"));
    }
    fn mute(&self, text: &str) -> bool {
        self.note(format!("say {text}"));
        true
    }
}

pub fn power_of(p: PowerAct) -> Power {
    match p {
        PowerAct::Off => Power::Off,
        PowerAct::Restart => Power::Restart,
        PowerAct::Sleep => Power::Sleep,
        PowerAct::Lock => Power::Lock,
    }
}

/// What a failure is, in words.
pub fn why(f: &Failed) -> String {
    match f {
        Failed::NotHere => folio_i18n::tr!("assist-pc-not-here"),
        Failed::Refused => folio_i18n::tr!("assist-pc-refused"),
        Failed::Other(_) => folio_i18n::tr!("assist-pc-failed"),
    }
}

