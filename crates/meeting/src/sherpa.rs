//! sherpa-onnx as a [`Diarizer`] (segmentation 3.0 + CAM++, in blocks): the worker of a computer and the phone's own app.

use sherpa_onnx::{OfflineSpeakerDiarization, OfflineSpeakerDiarizationConfig, SpeakerEmbeddingExtractor, SpeakerEmbeddingExtractorConfig};

use crate::proto::SpeakerModels;
use crate::speakers::Diarizer;

/// sherpa's clustering threshold, inside each block. 0.7 (the study's pick) joined three of the four
/// Windows TTS voices into one; at 0.5 a block may split one person into several groups, which
/// `speakers::cluster` joins again across the whole meeting (docs/INVESTIGACION_DIARIZACION.md).
const THRESHOLD: f32 = 0.5;

struct Sherpa {
    sd: OfflineSpeakerDiarization,
    ex: SpeakerEmbeddingExtractor,
    note: Option<String>,
}

/// Its models, loaded. `note`: for the log ([`Diarizer::take_note`]).
pub fn load(m: &SpeakerModels, threads: i32, note: Option<String>) -> Result<Box<dyn Diarizer>, String> {
    let emb = Some(m.embedding.to_string_lossy().into_owned());
    let mut cfg = OfflineSpeakerDiarizationConfig::default();
    cfg.segmentation.pyannote.model = Some(m.segmentation.to_string_lossy().into_owned());
    cfg.segmentation.num_threads = threads;
    cfg.segmentation.provider = Some("cpu".into());
    cfg.embedding.model = emb.clone();
    cfg.embedding.num_threads = threads;
    cfg.embedding.provider = Some("cpu".into());
    // calibration knob for tests: `FOLIO_DIAR_THRESHOLD`
    cfg.clustering.threshold = std::env::var("FOLIO_DIAR_THRESHOLD").ok().and_then(|v| v.parse().ok()).unwrap_or(THRESHOLD);
    let sd = OfflineSpeakerDiarization::create(&cfg).ok_or_else(|| folio_i18n::tr!("meet-lib-worker-speaker-models"))?;
    let ex = SpeakerEmbeddingExtractor::create(&SpeakerEmbeddingExtractorConfig { model: emb, num_threads: threads, provider: Some("cpu".into()), ..Default::default() }).ok_or_else(|| folio_i18n::tr!("meet-lib-worker-voice-model"))?;
    Ok(Box::new(Sherpa { sd, ex, note }))
}

impl Diarizer for Sherpa {
    fn turns(&mut self, x: &[f32], progress: &mut dyn FnMut(f32)) -> Result<Vec<(f32, f32, usize)>, String> {
        let r = self.sd.process_with_callback(x, |a, b| progress(a as f32 / b.max(1) as f32)).ok_or_else(|| folio_i18n::tr!("meet-lib-worker-diar-failed"))?;
        Ok(r.sort_by_start_time().iter().map(|s| (s.start, s.end, s.speaker.max(0) as usize)).collect())
    }

    fn take_note(&mut self) -> Option<String> {
        self.note.take()
    }

    fn embed(&mut self, x: &[f32]) -> Option<Vec<f32>> {
        let s = self.ex.create_stream()?;
        s.accept_waveform(16_000, x);
        s.input_finished();
        if !self.ex.is_ready(&s) {
            return None;
        }
        self.ex.compute(&s)
    }
}
