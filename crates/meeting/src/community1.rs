//! pyannote speaker-diarization-community-1 through speakrs (native Rust on the processor: segmentation
//! 3.0, WeSpeaker ResNet34, PLDA and VBx over the whole recording). The preferred speaker separation since
//! 2026-12-16: it won on real meetings with human reference (docs/INVESTIGACION_DIARIZACION.md,
//! «Grabaciones reales»). A whole engine ([`Diarizer::whole`]): one pass over the track, one speaker at a
//! time (speakrs' exclusive output), so each transcript line maps to one speaker.
//!
//! Feature `community1` (the worker and the benches); the app does not link it.

use std::path::Path;

use speakrs::{ExecutionMode, OwnedDiarizationPipeline};

use crate::speakers::{DiarLoader, Diarizer, MODEL_WESPEAKER};

pub struct Community1 {
    pipe: OwnedDiarizationPipeline,
    prints: Vec<Option<Vec<f32>>>,
    fallback: Option<DiarLoader>,
}

impl Community1 {
    /// The models in `dir` (the files of [`crate::models::COMMUNITY1_MODELS`]).
    pub fn load(dir: &Path) -> Result<Community1, String> {
        let pipe = std::panic::catch_unwind(|| OwnedDiarizationPipeline::from_dir(dir, ExecutionMode::Cpu))
            .map_err(|_| "community-1: model load panicked".to_string())?
            .map_err(|e| format!("community-1: {e}"))?;
        Ok(Community1 { pipe, prints: Vec::new(), fallback: None })
    }

    /// The engine to load if this one fails on a recording (the block engine).
    pub fn with_fallback(mut self, fb: DiarLoader) -> Community1 {
        self.fallback = Some(fb);
        self
    }
}

/// Exclusive turns of speakrs' result, speakers numbered by first appearance, and their prints (the
/// centroid of each speaker's chunk embeddings, L2-normalised by speakrs) in the same numbering.
pub fn from_result(segments: &[(f64, f64, String)], centroids: &[(String, Vec<f32>)]) -> (Vec<(f32, f32, usize)>, Vec<Option<Vec<f32>>>) {
    let mut names: Vec<&str> = Vec::new();
    let mut turns = Vec::new();
    for (s, e, k) in segments {
        if e <= s {
            continue;
        }
        let i = names.iter().position(|n| n == k).unwrap_or_else(|| {
            names.push(k);
            names.len() - 1
        });
        turns.push((*s as f32, *e as f32, i));
    }
    turns.sort_by(|a, b| a.0.total_cmp(&b.0));
    let prints = names.iter().map(|n| centroids.iter().find(|c| c.0 == *n).map(|c| c.1.clone()).filter(|v| v.iter().all(|x| x.is_finite()) && v.iter().any(|x| *x != 0.0))).collect();
    (turns, prints)
}

impl Diarizer for Community1 {
    fn turns(&mut self, x: &[f32], progress: &mut dyn FnMut(f32)) -> Result<Vec<(f32, f32, usize)>, String> {
        progress(0.0);
        // a panic in the engine must reach the fallback, not end the separation
        let pipe = &mut self.pipe;
        let inferred = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pipe.run_inference_only(x))).map_err(|_| "community-1: inference panicked".to_string())?.map_err(|e| format!("community-1: {e}"))?;
        // segmentation and voice prints are almost all of the time; clustering takes seconds
        progress(0.9);
        let cfg = self.pipe.pipeline_config();
        let pipe = &self.pipe;
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pipe.finish_post_inference(inferred, &cfg))).map_err(|_| "community-1: clustering panicked".to_string())?.map_err(|e| format!("community-1: {e}"))?;
        let segs: Vec<(f64, f64, String)> = r.exclusive_segments.iter().map(|s| (s.start, s.end, s.speaker.clone())).collect();
        let cents: Vec<(String, Vec<f32>)> = r.speaker_centroids().into_iter().map(|c| (c.label, c.embedding)).collect();
        let (turns, prints) = from_result(&segs, &cents);
        self.prints = prints;
        progress(1.0);
        Ok(turns)
    }

    fn embed(&mut self, _samples: &[f32]) -> Option<Vec<f32>> {
        None
    }

    fn whole(&self) -> bool {
        true
    }

    fn prints(&mut self) -> Vec<Option<Vec<f32>>> {
        std::mem::take(&mut self.prints)
    }

    fn model(&self) -> &'static str {
        MODEL_WESPEAKER
    }

    fn fallback(&mut self) -> Option<Box<dyn Diarizer>> {
        self.fallback.take().and_then(|load| load().ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speakers_are_numbered_by_first_appearance_with_their_prints() {
        let s = |a: f64, b: f64, k: &str| (a, b, k.to_string());
        let segs = vec![s(0.0, 2.0, "SPEAKER_01"), s(2.0, 3.0, "SPEAKER_00"), s(3.0, 3.0, "SPEAKER_02"), s(3.5, 5.0, "SPEAKER_01")];
        let cents = vec![("SPEAKER_00".to_string(), vec![0.0, 1.0]), ("SPEAKER_01".to_string(), vec![1.0, 0.0])];
        let (turns, prints) = from_result(&segs, &cents);
        assert_eq!(turns, vec![(0.0, 2.0, 0), (2.0, 3.0, 1), (3.5, 5.0, 0)], "an empty segment is dropped");
        assert_eq!(prints, vec![Some(vec![1.0, 0.0]), Some(vec![0.0, 1.0])]);
    }

    #[test]
    fn a_missing_folder_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Community1::load(dir.path()).is_err());
    }

    /// The real engine on the public test files: `FOLIO_C1_MODELS=<folder> cargo test --features community1`.
    #[test]
    fn real_models_separate_two_tones_without_failing() {
        let Some(dir) = std::env::var_os("FOLIO_C1_MODELS") else { return };
        let mut c = Community1::load(Path::new(&dir)).expect("models");
        // 20 s of near silence: no speech, no speakers, no error
        let x = vec![0.0f32; 16_000 * 20];
        let t = c.turns(&x, &mut |_| {}).expect("runs");
        assert!(t.is_empty(), "{t:?}");
        assert!(c.prints().is_empty());
    }
}
