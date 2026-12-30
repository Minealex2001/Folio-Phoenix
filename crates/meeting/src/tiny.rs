//! TinyASR (Telegram, Apache-2.0; `vendor/tinyasr`): speech to text on the processor alone, for Spanish, English, Italian and
//! Portuguese ([`crate::models::TINY_LANGS`]). It writes the text while somebody is still talking, and everything where there is no
//! graphics card. Numbers against Whisper: `crates/meeting/eval/2026-12-30/tinyasr.md`.
//!
//! It is given one utterance at a time, never a whole meeting: its own live session keeps every second it hears and can lose the
//! first words, and [`crate::vad`] cuts the speech anyway.

use std::io::Read;
use std::path::PathBuf;

use web_time::Instant;

use crate::models::{TINY_LANGS, is_tiny};
use crate::transcribe::{Abort, Loader, Ready, Transcriber};

/// Where there is voice (Silero VAD) and in what language: small, and always the same, so they go in the program.
const VAD: &[u8] = include_bytes!("../../../vendor/tinyasr/models/silero_vad.onnx.gz");
const LID: &[u8] = include_bytes!("../../../vendor/tinyasr/models/tinylid.bin.gz");

/// Silence before and after the utterance: without it the first word can be lost (dkaraush/tinyasr#107).
const REST: usize = 16_000;
/// Now and then it stops writing before the end, depending only on where the audio begins: a final text is written twice, with
/// silence around and without, and one with this many words fewer than the other was cut short.
const CUT: usize = 3;
/// Less than this says little about the language: the one heard before goes on.
const SHORT: usize = 32_000;
/// How sure it has to be that the language is one that it cannot write.
const SURE: f32 = 0.8;

struct Tiny {
    models: tinyasr::Models,
    lid: tinyasr::lid::Model,
    /// The language heard last, when nobody said which it is.
    lang: Option<String>,
    /// Another model writes the final text: what this one cannot write is said (an error), not written as if it were one of its own.
    live: bool,
}

fn unzip(gz: &[u8]) -> Result<Vec<u8>, String> {
    let mut v = Vec::new();
    flate2::read::GzDecoder::new(gz).read_to_end(&mut v).map_err(|e| e.to_string())?;
    Ok(v)
}

impl Tiny {
    fn open(file: &std::path::Path, threads: usize, live: bool) -> Result<Self, String> {
        let asr = unzip(&std::fs::read(file).map_err(|e| e.to_string())?)?;
        let vad = unzip(VAD)?;
        let mut models = tinyasr::Models::load(tinyasr::Files { asr: &asr, vad: &vad }).map_err(|e| e.to_string())?;
        models.set_threads(threads);
        let mut lid = tinyasr::lid::Model::from_bytes(&unzip(LID)?)?;
        lid.set_vad(&vad)?;
        lid.set_threads(threads);
        Ok(Self { models, lid, lang: None, live })
    }

    /// The language to write in, or an error if it is none of its own ([`Self::live`]).
    fn language(&mut self, audio: &[f32], told: Option<&str>) -> Result<String, String> {
        if let Some(l) = told {
            if let Some(l) = TINY_LANGS.iter().find(|t| **t == l) {
                return Ok(l.to_string());
            }
            if self.live {
                return Err(format!("language {l}"));
            }
        }
        if audio.len() < SHORT
            && let Some(l) = &self.lang
        {
            return Ok(l.clone());
        }
        if self.live && audio.len() >= SHORT {
            let heard = self.lid.speech(audio);
            let probs = self.lid.predict_parallel(heard.as_deref().unwrap_or(audio), tinyasr::lid::Mode::Fast);
            if let Some((l, p)) = self.lid.top(&probs, 1).first()
                && *p >= SURE
                && !TINY_LANGS.contains(l)
            {
                return Err(format!("language {l}"));
            }
        }
        if let Some((l, _)) = self.lid.detect(audio, &TINY_LANGS) {
            self.lang = Some(l);
        }
        Ok(self.lang.clone().unwrap_or_else(|| TINY_LANGS[0].to_string()))
    }

    fn write(&self, audio: &[f32], lang: &str, beam: usize, rest: usize) -> Result<String, String> {
        let mut t = tinyasr::Transcription::new(&self.models, lang, beam)?;
        t.push(&vec![0.0; rest]);
        t.push(audio);
        t.push(&vec![0.0; rest]);
        t.finish();
        let mut text = String::new();
        for w in t.flatten() {
            if !text.is_empty() && !w.join {
                text.push(' ');
            }
            text.push_str(&w.text);
        }
        Ok(text)
    }
}

/// `a`, unless it was cut short.
fn whole(a: String, b: String) -> String {
    let n = |t: &str| t.split_whitespace().count();
    if n(&b) >= n(&a) + CUT { b } else { a }
}

impl Transcriber for Tiny {
    fn run(&mut self, audio: &[f32], partial: bool, language: Option<&str>, _prompt: Option<&str>, _abort: Abort) -> Result<String, String> {
        // (what goes wrong in here ends with this utterance, not with the recording)
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let lang = self.language(audio, language)?;
            if partial {
                return self.write(audio, &lang, 1, REST);
            }
            let text = whole(self.write(audio, &lang, 4, REST)?, self.write(audio, &lang, 4, 0)?);
            // looking further ahead sometimes finds nothing where there is something (dkaraush/tinyasr#91)
            if text.is_empty() { self.write(audio, &lang, 1, REST) } else { Ok(text) }
        }))
        .unwrap_or_else(|_| Err("tinyasr panicked".into()))
    }
}

/// `model` is the file as it was downloaded ([`is_tiny`]). `live`: only for the text while somebody talks, with another model for the
/// final one.
pub fn loader(model: PathBuf, threads: usize, live: bool) -> Loader {
    Box::new(move || {
        let t0 = Instant::now();
        debug_assert!(is_tiny(&model));
        let name = model.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let t = std::panic::catch_unwind(|| Tiny::open(&model, threads, live)).unwrap_or_else(|_| Err("tinyasr panicked".into()));
        let t = t.map_err(|e| folio_i18n::tr!("meet-lib-worker-model-load", name = name.clone(), error = e))?;
        Ok((Box::new(t) as Box<dyn Transcriber>, Ready { backend: "cpu".into(), device: None, model: name, load_ms: t0.elapsed().as_millis() as u64, gpu_fallback: None }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_cut_short_gives_way_to_the_whole_one() {
        let t = |a: &str, b: &str| whole(a.into(), b.into());
        assert_eq!(t("tenga en cuenta", "tenga en cuenta que puede afectar"), "tenga en cuenta que puede afectar");
        assert_eq!(t("que damos", "que damos. damos."), "que damos");
        assert_eq!(t("uno dos tres cuatro", "uno"), "uno dos tres cuatro");
        assert_eq!(t("", "una dos tres"), "una dos tres");
    }

    /// With `FOLIO_TEST_TINYASR` (the model) and `FOLIO_TEST_AUDIO` (a WAV at 16 kHz in Spanish) it is really tried.
    #[test]
    fn it_writes_what_is_said_and_says_what_it_cannot_write() {
        let missing = loader("no-such.tzf.gz".into(), 1, false)();
        assert!(missing.err().unwrap().contains("no-such.tzf.gz"));
        let (Ok(model), Ok(audio)) = (std::env::var("FOLIO_TEST_TINYASR"), std::env::var("FOLIO_TEST_AUDIO")) else { return };
        let x: Vec<f32> = std::fs::read(audio).unwrap()[44..].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32_768.0).take(16_000 * 15).collect();
        let no: Abort = std::sync::Arc::new(|| false);
        let (mut t, _) = loader(model.into(), 4, true)().unwrap();
        let told = t.run(&x, false, Some("es"), None, no.clone()).unwrap();
        let found = t.run(&x, false, None, None, no.clone()).unwrap();
        assert!(told.split_whitespace().count() > 5, "{} words", told.split_whitespace().count());
        assert_eq!(told, found, "it finds out the language by itself");
        assert_eq!(t.run(&x, true, Some("eu"), None, no.clone()), Err("language eu".into()));
        assert_eq!(t.run(&[0.0; 16_000], false, Some("es"), None, no).unwrap(), "");
    }
}
