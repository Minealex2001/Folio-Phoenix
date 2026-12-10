//! Small DSP helpers: streaming resampler, down-mixing, mixing, levels, and a lock-free SPSC ring.

use std::f64::consts::PI;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

pub const TARGET_RATE: u32 = 16_000;

/// Streaming windowed-sinc resampler (mono, f32). Works for any ratio; band-limits when down-sampling.
pub struct Resampler {
    step: f64,       // input samples advanced per output sample (in_rate / out_rate)
    cutoff: f64,     // normalised cutoff relative to input Nyquist (<= 1)
    half: usize,     // half kernel width in input samples
    buf: Vec<f32>,   // history + pending input
    pos: f64,        // fractional read position inside `buf`
    passthrough: bool,
}

impl Resampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        let step = in_rate as f64 / out_rate as f64;
        let cutoff = (1.0 / step).min(1.0) * 0.97;
        let zero_crossings = 16.0;
        let half = (zero_crossings / cutoff).ceil() as usize;
        Self {
            step,
            cutoff,
            half,
            buf: vec![0.0; half + 1],
            pos: (half + 1) as f64,
            passthrough: in_rate == out_rate,
        }
    }

    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.passthrough {
            out.extend_from_slice(input);
            return;
        }
        self.buf.extend_from_slice(input);
        let half = self.half as isize;
        loop {
            let i0 = self.pos.floor() as isize;
            if (i0 + half + 1) as usize >= self.buf.len() {
                break;
            }
            let frac = self.pos - i0 as f64;
            let mut acc = 0.0f64;
            let mut norm = 0.0f64;
            for k in (-half + 1)..=half {
                let x = k as f64 - frac; // distance from output instant, in input samples
                let t = x * self.cutoff;
                let sinc = if t.abs() < 1e-9 { 1.0 } else { (PI * t).sin() / (PI * t) };
                let w = 0.5 * (1.0 + (PI * x / self.half as f64).cos()); // Hann
                let c = sinc * w * self.cutoff;
                acc += c * self.buf[(i0 + k) as usize] as f64;
                norm += c;
            }
            out.push((acc / norm) as f32);
            self.pos += self.step;
        }
        // drop consumed history
        let keep_from = (self.pos.floor() as usize).saturating_sub(self.half + 1);
        if keep_from > 4096 {
            self.buf.drain(..keep_from);
            self.pos -= keep_from as f64;
        }
    }
}

/// Convert interleaved multi-channel frames to mono by averaging.
pub fn downmix_to_mono(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    if channels <= 1 {
        out.extend_from_slice(interleaved);
        return;
    }
    let inv = 1.0 / channels as f32;
    for frame in interleaved.chunks_exact(channels) {
        out.push(frame.iter().sum::<f32>() * inv);
    }
}

/// Mix two equal-length-or-shorter mono signals into `out` (length = max of both), hard-limited to [-1, 1].
pub fn mix(a: &[f32], b: &[f32]) -> Vec<f32> {
    let n = a.len().max(b.len());
    (0..n)
        .map(|i| (a.get(i).copied().unwrap_or(0.0) + b.get(i).copied().unwrap_or(0.0)).clamp(-1.0, 1.0))
        .collect()
}

pub fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

/// An RMS level on the meter's scale: -60 dBFS..0 dBFS mapped to 0..=1.
pub fn meter(rms: f32) -> f32 {
    if rms <= 1e-6 {
        return 0.0;
    }
    ((20.0 * rms.log10() + 60.0) / 60.0).clamp(0.0, 1.0)
}

pub fn to_i16(x: f32) -> i16 {
    (x.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

pub fn from_i16(x: i16) -> f32 {
    x as f32 / 32768.0
}

/// Lock-free single-producer / single-consumer ring of f32 samples (for use from an audio callback).
pub struct Ring {
    data: Vec<AtomicU32>,
    mask: usize,
    head: AtomicUsize, // total written
    tail: AtomicUsize, // total read
    pub overruns: AtomicUsize,
}

impl Ring {
    pub fn new(min_capacity: usize) -> Arc<Self> {
        let cap = min_capacity.next_power_of_two();
        Arc::new(Self {
            data: (0..cap).map(|_| AtomicU32::new(0)).collect(),
            mask: cap - 1,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            overruns: AtomicUsize::new(0),
        })
    }

    /// Producer side. Samples that do not fit are dropped (and counted).
    pub fn push(&self, samples: &[f32]) {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        let free = self.data.len() - (head - tail);
        let n = samples.len().min(free);
        if n < samples.len() {
            self.overruns.fetch_add(samples.len() - n, Ordering::Relaxed);
        }
        for (i, s) in samples[..n].iter().enumerate() {
            self.data[(head + i) & self.mask].store(s.to_bits(), Ordering::Relaxed);
        }
        self.head.store(head + n, Ordering::Release);
    }

    /// Consumer side. Appends everything available to `out`; returns the count.
    pub fn drain_into(&self, out: &mut Vec<f32>) -> usize {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        let n = head - tail;
        out.reserve(n);
        for i in 0..n {
            out.push(f32::from_bits(self.data[(tail + i) & self.mask].load(Ordering::Relaxed)));
        }
        self.tail.store(head, Ordering::Release);
        n
    }

    pub fn len(&self) -> usize {
        self.head.load(Ordering::Acquire) - self.tail.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f64, rate: u32, secs: f64) -> Vec<f32> {
        (0..(rate as f64 * secs) as usize)
            .map(|i| (2.0 * PI * freq * i as f64 / rate as f64).sin() as f32 * 0.5)
            .collect()
    }

    #[test]
    fn resample_48k_to_16k_keeps_tone_and_length() {
        let x = sine(440.0, 48_000, 1.0);
        let mut r = Resampler::new(48_000, 16_000);
        let mut y = Vec::new();
        // feed in odd-sized chunks to exercise streaming state
        for c in x.chunks(441) {
            r.process(c, &mut y);
        }
        assert!((y.len() as i64 - 16_000).abs() < 40, "len {}", y.len());
        // compare against ideal 16k sine, ignoring edges (output is delayed by 0 in this design)
        let mut err = 0.0f32;
        let mut n = 0;
        for i in 400..(y.len() - 400) {
            let ideal = (2.0 * PI * 440.0 * i as f64 / 16_000.0).sin() as f32 * 0.5;
            err += (y[i] - ideal).powi(2);
            n += 1;
        }
        assert!((err / n as f32).sqrt() < 0.01, "rms err {}", (err / n as f32).sqrt());
    }

    #[test]
    fn resample_44100_ratio_and_antialias() {
        // 10 kHz tone is above 8 kHz Nyquist of the target: must be strongly attenuated.
        let x = sine(10_000.0, 44_100, 0.5);
        let mut r = Resampler::new(44_100, 16_000);
        let mut y = Vec::new();
        r.process(&x, &mut y);
        assert!((y.len() as i64 - 8000).abs() < 40);
        assert!(rms(&y[200..]) < 0.02, "aliased energy {}", rms(&y[200..]));
    }

    #[test]
    fn resample_same_rate_is_identity() {
        let x = sine(300.0, 16_000, 0.1);
        let mut r = Resampler::new(16_000, 16_000);
        let mut y = Vec::new();
        r.process(&x, &mut y);
        assert_eq!(x, y);
    }

    #[test]
    fn downmix_averages_channels() {
        let mut out = Vec::new();
        downmix_to_mono(&[1.0, 0.0, 0.5, 0.5, -1.0, 1.0], 2, &mut out);
        assert_eq!(out, vec![0.5, 0.5, 0.0]);
    }

    #[test]
    fn mix_sums_pads_and_clips() {
        let m = mix(&[0.25, 0.5, 0.9], &[0.25, 0.5]);
        assert_eq!(m, vec![0.5, 1.0, 0.9]);
        assert_eq!(mix(&[0.9], &[0.9]), vec![1.0]);
        assert_eq!(mix(&[], &[]), Vec::<f32>::new());
    }

    #[test]
    fn rms_of_sine() {
        let x = sine(1000.0, 16_000, 1.0);
        assert!((rms(&x) - 0.5 / 2f32.sqrt()).abs() < 0.005);
    }

    #[test]
    fn meter_scale_and_sample_conversion() {
        assert_eq!(meter(0.0), 0.0);
        assert!((meter(1.0) - 1.0).abs() < 1e-6);
        assert!((meter(0.001) - 0.0).abs() < 1e-6, "-60 dBFS is the bottom");
        assert!((meter(0.0316) - 0.5).abs() < 0.01, "-30 dBFS is half way");
        assert_eq!(to_i16(2.0), 32767);
        assert_eq!(to_i16(-1.0), -32767);
        assert!((from_i16(to_i16(0.25)) - 0.25).abs() < 1e-3);
    }

    #[test]
    fn ring_roundtrip_and_overrun() {
        let r = Ring::new(8);
        r.push(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        let mut o = Vec::new();
        assert_eq!(r.drain_into(&mut o), 6);
        r.push(&[7.0; 10]); // only 8 fit
        assert_eq!(r.overruns.load(Ordering::Relaxed), 2);
        r.drain_into(&mut o);
        assert_eq!(o.len(), 14);
    }
}
