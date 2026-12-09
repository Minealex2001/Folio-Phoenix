//! Baseline: fixed-length chunks, no overlap, no context, no VAD (what the old CLI-per-chunk app did).
use crate::engine::{Engine, Job, JobKind};

/// Returns (text, total inference ms).
pub fn transcribe_fixed(engine: &Engine, audio: &[f32], chunk_s: usize, language: Option<&str>) -> (String, f64) {
    let (tx, rx) = crossbeam_channel::unbounded();
    let mut text = String::new();
    let mut ms = 0.0;
    for (i, c) in audio.chunks(chunk_s * 16_000).enumerate() {
        engine.submit(Job {
            id: i as u64,
            kind: JobKind::Final,
            audio: c.to_vec(),
            prompt: None,
            language: language.map(|s| s.to_string()),
            no_context: true,
            single_segment: false,
            short_audio_ctx: false,
            filter_no_speech: false,
            reply: tx.clone(),
        });
        let r = rx.recv().unwrap();
        ms += r.infer_ms;
        if !r.text.is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&r.text);
        }
    }
    (text, ms)
}
