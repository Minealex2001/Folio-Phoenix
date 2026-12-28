//! «Oye Quill» on the phone: its model, an ear that is given the sound as it comes, and what was said without the phrase.
//! The microphone is Kotlin's (`Oye.kt`). The sound goes nowhere: what is given to [`WakeEar::feed`] is dropped once it is heard.

use folio_meeting::{models, wake};
use std::sync::Mutex;

use crate::{Folio, Result, lock};

/// What it takes to hear the phrase.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct WakeModel {
    /// This phone can.
    pub able: bool,
    pub bytes: u64,
    /// Of them, already here.
    pub done: u64,
    pub ready: bool,
    pub going: bool,
    pub trouble: Option<String>,
}

/// An ear for the phrase: PCM of 16 bits, 16 kHz, mono.
#[derive(uniffi::Object)]
pub struct WakeEar(Mutex<Ear>);

#[cfg(any(target_os = "android", feature = "sherpa"))]
type Ear = wake::Wake;

/// Tests: the phrase is whatever is loud (`<data>/wake.txt` has to exist).
#[cfg(not(any(target_os = "android", feature = "sherpa")))]
struct Ear;

#[cfg(not(any(target_os = "android", feature = "sherpa")))]
impl Ear {
    fn feed(&mut self, x: &[i16]) -> bool {
        x.iter().any(|s| s.unsigned_abs() > 10_000)
    }
    fn end(&self) -> usize {
        8_000
    }
    fn reset(&mut self) {}
}

#[uniffi::export]
impl WakeEar {
    /// `None`: not said. Otherwise, how many samples ago it was ending: from there on is what is asked.
    pub fn feed(&self, pcm: Vec<u8>) -> Option<u32> {
        let x: Vec<i16> = pcm.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let mut e = lock(&self.0);
        e.feed(&x).then(|| e.end() as u32)
    }

    /// The microphone was somebody else's for a while.
    pub fn reset(&self) {
        lock(&self.0).reset();
    }
}

#[uniffi::export]
impl Folio {
    pub fn wake_model(&self) -> WakeModel {
        let me = &self.0;
        let dir = me.models();
        let gets = lock(&me.hearing.gets);
        let mut w = WakeModel { able: self.wake_able(), bytes: 0, done: 0, ready: true, going: false, trouble: None };
        for m in wake::model() {
            let get = gets.iter().find(|d| d.model.id == m.id);
            let state = get.map(|d| d.state());
            let going = matches!(state, Some(models::DlState::Running | models::DlState::Verifying));
            w.bytes += m.bytes;
            w.going |= going;
            w.done += match (models::on_disk(&dir, m), get) {
                (models::OnDisk::Ready, _) => m.bytes,
                (_, Some(d)) if going => d.progress().0,
                (models::OnDisk::Partial(n), _) => n,
                _ => 0,
            };
            w.ready &= models::on_disk(&dir, m) == models::OnDisk::Ready;
            if let Some(models::DlState::Failed(why)) = state {
                w.trouble = Some(why);
            }
        }
        #[cfg(not(any(target_os = "android", feature = "sherpa")))]
        if w.able {
            w = WakeModel { done: w.bytes, ready: true, ..w };
        }
        w
    }

    pub fn wake_get(&self) {
        let me = &self.0;
        let dir = me.models();
        let mut gets = lock(&me.hearing.gets);
        for m in wake::model().iter().filter(|m| models::on_disk(&dir, m) != models::OnDisk::Ready) {
            gets.retain(|d| d.model.id != m.id);
            gets.push(models::Download::start(&dir, m, models::BASE_URL));
        }
    }

    pub fn wake_stop(&self) {
        lock(&self.0.hearing.gets).retain(|d| wake::model().iter().all(|m| m.id != d.model.id));
    }

    /// Its model goes from the phone.
    pub fn wake_drop(&self) -> Result<()> {
        self.wake_stop();
        for m in wake::model() {
            models::delete(&self.0.models(), m).map_err(anyhow::Error::from)?;
        }
        Ok(())
    }

    /// Loads the model: away from the interface's thread. `None`: it is not here, or it cannot be read.
    pub fn wake_open(&self) -> Option<std::sync::Arc<WakeEar>> {
        if !self.wake_able() {
            return None;
        }
        #[cfg(any(target_os = "android", feature = "sherpa"))]
        let ear = match wake::Wake::new(&self.0.models()) {
            Ok(w) => w,
            Err(e) => {
                folio_log::warn("quill: the wake phrase cannot be heard", &[("error", folio_log::text(&e))]);
                return None;
            }
        };
        #[cfg(not(any(target_os = "android", feature = "sherpa")))]
        let ear = Ear;
        Some(std::sync::Arc::new(WakeEar(Mutex::new(ear))))
    }
}

impl Folio {
    fn wake_able(&self) -> bool {
        #[cfg(any(target_os = "android", feature = "sherpa"))]
        return true;
        #[cfg(not(any(target_os = "android", feature = "sherpa")))]
        self.0.data.join("wake.txt").exists()
    }
}

/// What was said once the phrase is taken off, as the voice service may have written it: «Oye kill, pon…», «hoy aquí el pon…». Only
/// for what is known to begin with it. Empty: nothing else was said.
#[uniffi::export]
pub fn after_phrase(said: String) -> String {
    let words: Vec<(usize, &str)> = said.split_whitespace().map(|w| (w.as_ptr() as usize - said.as_ptr() as usize + w.len(), w)).collect();
    // As it sounds: no accents, k for c and qu, one l.
    let sound = |w: &str| {
        let s: String = w.to_lowercase().chars().filter(|c| c.is_alphabetic()).map(|c| match c { 'á' => 'a', 'é' => 'e', 'í' => 'i', 'ó' => 'o', 'ú' | 'ü' => 'u', c => c }).collect();
        s.replace("qu", "k").replace('c', "k").replace('q', "k").replace("ll", "l").replace('y', "i").replace('h', "")
    };
    let call = |s: &str| matches!(s, "oie" | "oi" | "oia" | "ola" | "ei" | "eie" | "ok" | "okei" | "kai" | "oie." | "o" | "oe" | "ollie" | "io" | "aie");
    let name = |s: &str| matches!(s, "kil" | "kuil" | "kel" | "kiel" | "kin" | "kien" | "kir" | "kit" | "kik" | "kid" | "ki" | "kin'" | "skil" | "kwil" | "kuin" | "kile" | "kiles" | "kiu" | "akil" | "aki" | "kris" | "kim" | "kier" | "gil" | "guil" | "wil" | "ekil" | "kilo");
    let at = |i: usize| words.get(i).map(|w| sound(w.1)).unwrap_or_default();
    // In one word: «oyequil».
    let joined = |s: &str| ["oiekil", "oiki", "oikil", "oiakil", "eikil", "oiekuil"].contains(&s);
    let taken = if joined(&at(0)) {
        1
    } else if call(&at(0)) {
        if name(&at(1)) {
            2
        } else if matches!(at(1).as_str(), "ke" | "k") && matches!(at(2).as_str(), "il" | "el" | "l" | "i") {
            3
        } else if words.len() == 1 {
            1
        } else {
            0
        }
    } else if matches!(at(0).as_str(), "kil" | "kuil" | "kiel" | "il" | "l") {
        1
    } else {
        0
    };
    let from = if taken == 0 { 0 } else { words[taken - 1].0 };
    said[from..].trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ',' | '.' | ':' | ';' | '!' | '?' | '…' | '-')).trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phrase_goes_however_it_was_written() {
        for (a, b) in [
            ("Oye Quill, pon un temporizador de diez minutos", "pon un temporizador de diez minutos"),
            ("oye kill pon un temporizador", "pon un temporizador"),
            ("Oye, Quil. ¿Qué tengo mañana?", "¿Qué tengo mañana?"),
            ("oye quién enciende la linterna", "enciende la linterna"),
            ("Oye que el pon música", "pon música"),
            ("Hoy aquí enciende la linterna", "enciende la linterna"),
            ("Oyequil llama a Ana", "llama a Ana"),
            ("Hey Quill turn on the torch", "turn on the torch"),
            ("Oye Quill", ""),
            ("oye", ""),
            ("¡Oye, Quill!", ""),
            ("Kil abre la cámara", "abre la cámara"),
            ("Ill, abre la cámara", "abre la cámara"),
            // Not heard as the phrase: nothing is taken off.
            ("Pon un temporizador", "Pon un temporizador"),
            ("Oye pon un temporizador", "Oye pon un temporizador"),
            ("Quiero un café", "Quiero un café"),
            ("", ""),
        ] {
            assert_eq!(after_phrase(a.into()), b, "{a}");
        }
    }

    #[test]
    fn an_ear_hears_only_what_is_loud_enough() {
        let e = WakeEar(Mutex::new(Ear));
        assert_eq!(e.feed(vec![0; 3200]), None);
        assert_eq!(e.feed([0x00, 0x60].repeat(1600)), Some(8_000));
    }
}
