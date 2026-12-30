//! Folio's meeting engine, everything but Whisper itself (that lives in the `folio-meeting-worker`
//! binary, which wraps [`worker::serve`] around whisper.cpp):
//!
//! - [`proto`]: the NDJSON protocol between Folio and the worker;
//! - [`capture`] and [`source`]: devices (microphone, loopback of the system output) or WAV files;
//! - [`vad`], [`transcribe`], [`session`]: cutting speech, the transcription queue, the recording;
//! - [`speakers`]: who spoke on the system track, worked out when the recording stops;
//! - [`journal`] and [`wav`]: the session folder that survives a crash;
//! - [`models`]: the Whisper models, their download and the choice for this computer;
//! - [`player`]: playback for the meeting page; [`sys`]: disk space, privacy switch, Job Object;
//! - [`whisper`]: whisper.cpp itself (feature `whisper`), for the worker and for the phone;
//! - [`tiny`]: TinyASR (feature `tinyasr`), for the worker: the text while somebody talks, and all of it without a graphics card;
//! - [`wake`]: «Oye Quill», heard on the device (feature `sherpa`);
//! - [`calls`]: which programs capture from a microphone now (to notice a call starting).

pub mod voices;

/// Re-exported so the worker (its own workspace) can use the messages without depending on it.
pub use folio_i18n;

/// The worker is a separate process: the app tells it the interface language through `FOLIO_UI_LANG`
/// (not part of the protocol) so the texts it sends are in that language. Call it once at start-up.
pub fn set_lang_from_env() {
    if let Ok(c) = std::env::var("FOLIO_UI_LANG")
        && let Some(l) = folio_i18n::Lang::from_code(&c)
    {
        folio_i18n::set_lang(l);
    }
}

pub mod calls;
#[cfg(not(target_os = "android"))]
pub mod capture;
#[cfg(feature = "community1")]
pub mod community1;
pub mod dsp;
pub mod far;
pub mod flac;
pub mod journal;
pub mod models;
#[cfg(not(target_os = "android"))]
pub mod player;
pub mod proto;
pub mod session;
#[cfg(feature = "sherpa")]
pub mod sherpa;
#[cfg(feature = "tinyasr")]
pub mod tiny;
pub mod source;
pub mod speakers;
pub mod sys;
pub mod transcribe;
pub mod vad;
pub mod wake;
pub mod wav;
#[cfg(feature = "whisper")]
pub mod whisper;
#[cfg(not(target_os = "android"))]
pub mod worker;

#[cfg(test)]
mod tests_session;
