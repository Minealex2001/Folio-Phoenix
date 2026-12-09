//! WAV loading (any channel count / PCM or float) to mono f32.
use anyhow::Result;
use std::path::Path;

pub fn read_wav_mono(path: &Path) -> Result<(Vec<f32>, u32)> {
    let mut r = hound::WavReader::open(path)?;
    let spec = r.spec();
    let ch = spec.channels as usize;
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|s| s.map(|v| v as f32 * scale)).collect::<Result<_, _>>()?
        }
    };
    let mut mono = Vec::with_capacity(interleaved.len() / ch.max(1));
    crate::dsp::downmix_to_mono(&interleaved, ch, &mut mono);
    Ok((mono, spec.sample_rate))
}

/// Load a file as 16 kHz mono f32.
pub fn read_wav_16k(path: &Path) -> Result<Vec<f32>> {
    let (s, rate) = read_wav_mono(path)?;
    let mut out = Vec::new();
    crate::dsp::Resampler::new(rate, crate::dsp::TARGET_RATE).process(&s, &mut out);
    Ok(out)
}
