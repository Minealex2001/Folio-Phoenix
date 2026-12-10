//! Playback of a meeting's audio (16 kHz mono in memory) on the default output device.
//!
//! The device is opened on the first `play` and kept until the player is dropped. Speed changes the
//! playback rate (the pitch goes up with it).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

struct Shared {
    pcm: Vec<i16>,
    rate: u32,
    /// Position in source samples × 1000 (sub-sample precision for the rate conversion).
    pos_milli: AtomicU64,
    playing: AtomicBool,
    speed_bits: AtomicU32,
    quit: AtomicBool,
    error: Mutex<Option<String>>,
}

pub struct Player {
    sh: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Player {
    /// `pcm`: mono samples at `rate` Hz.
    pub fn new(pcm: Vec<i16>, rate: u32) -> Self {
        Self {
            sh: Arc::new(Shared { pcm, rate: rate.max(1), pos_milli: AtomicU64::new(0), playing: AtomicBool::new(false), speed_bits: AtomicU32::new(1f32.to_bits()), quit: AtomicBool::new(false), error: Mutex::new(None) }),
            thread: None,
        }
    }

    pub fn duration_ms(&self) -> i64 {
        self.sh.pcm.len() as i64 * 1000 / self.sh.rate as i64
    }

    pub fn position_ms(&self) -> i64 {
        (self.sh.pos_milli.load(Ordering::Relaxed) / 1000) as i64 * 1000 / self.sh.rate as i64
    }

    pub fn is_playing(&self) -> bool {
        self.sh.playing.load(Ordering::Relaxed)
    }

    pub fn error(&self) -> Option<String> {
        self.sh.error.lock().ok().and_then(|e| e.clone())
    }

    pub fn seek_ms(&self, ms: i64) {
        let s = (ms.clamp(0, self.duration_ms()) as u64 * self.sh.rate as u64 / 1000).min(self.sh.pcm.len() as u64);
        self.sh.pos_milli.store(s * 1000, Ordering::Relaxed);
    }

    pub fn set_speed(&self, s: f32) {
        self.sh.speed_bits.store(s.clamp(0.5, 3.0).to_bits(), Ordering::Relaxed);
    }

    pub fn speed(&self) -> f32 {
        f32::from_bits(self.sh.speed_bits.load(Ordering::Relaxed))
    }

    pub fn pause(&self) {
        self.sh.playing.store(false, Ordering::Relaxed);
    }

    /// Start (from the beginning when at the end). Opens the device the first time.
    pub fn play(&mut self) {
        if self.position_ms() >= self.duration_ms() {
            self.seek_ms(0);
        }
        self.sh.playing.store(true, Ordering::Relaxed);
        if self.thread.is_none() {
            let sh = self.sh.clone();
            self.thread = std::thread::Builder::new().name("folio-playback".into()).spawn(move || run(sh)).ok();
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.sh.quit.store(true, Ordering::Relaxed);
        self.sh.playing.store(false, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Fill `out` (interleaved, `ch` channels at `dev_rate`) from the shared position.
fn fill(sh: &Shared, out: &mut [f32], ch: usize, dev_rate: u32) {
    let playing = sh.playing.load(Ordering::Relaxed);
    let speed = f32::from_bits(sh.speed_bits.load(Ordering::Relaxed)) as f64;
    let step = sh.rate as f64 / dev_rate as f64 * speed;
    let mut pos = sh.pos_milli.load(Ordering::Relaxed) as f64 / 1000.0;
    let n = sh.pcm.len();
    for frame in out.chunks_mut(ch.max(1)) {
        let v = if playing && (pos as usize) < n {
            let i = pos as usize;
            let a = sh.pcm[i] as f32 / 32768.0;
            let b = *sh.pcm.get(i + 1).unwrap_or(&sh.pcm[i]) as f32 / 32768.0;
            let f = (pos - i as f64) as f32;
            pos += step;
            a + (b - a) * f
        } else {
            0.0
        };
        frame.fill(v);
    }
    if playing {
        if pos as usize >= n {
            pos = n as f64;
            sh.playing.store(false, Ordering::Relaxed);
        }
        sh.pos_milli.store((pos * 1000.0) as u64, Ordering::Relaxed);
    }
}

fn run(sh: Arc<Shared>) {
    let fail = |m: String| {
        if let Ok(mut e) = sh.error.lock() {
            *e = Some(m);
        }
        sh.playing.store(false, Ordering::Relaxed);
    };
    let host = cpal::default_host();
    let Some(dev) = host.default_output_device() else { return fail("No hay ninguna salida de audio".into()) };
    let cfg = match dev.default_output_config() {
        Ok(c) => c,
        Err(e) => return fail(e.to_string()),
    };
    let (ch, rate, fmt) = (cfg.channels() as usize, cfg.sample_rate(), cfg.sample_format());
    let sc: cpal::StreamConfig = cfg.into();
    let s2 = sh.clone();
    let err = |e: cpal::Error| eprintln!("[folio] playback: {e}");
    let stream = match fmt {
        cpal::SampleFormat::F32 => dev.build_output_stream::<f32, _, _>(sc, move |d, _| fill(&s2, d, ch, rate), err, None),
        cpal::SampleFormat::I16 => {
            let mut tmp = Vec::new();
            dev.build_output_stream::<i16, _, _>(
                sc,
                move |d: &mut [i16], _| {
                    tmp.resize(d.len(), 0.0);
                    fill(&s2, &mut tmp, ch, rate);
                    for (o, v) in d.iter_mut().zip(&tmp) {
                        *o = crate::dsp::to_i16(*v);
                    }
                },
                err,
                None,
            )
        }
        other => return fail(format!("Formato de salida {other:?} no compatible")),
    };
    let stream = match stream {
        Ok(s) => s,
        Err(e) => return fail(e.to_string()),
    };
    if let Err(e) = stream.play() {
        return fail(e.to_string());
    }
    while !sh.quit.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_follows_the_position_converts_the_rate_and_stops_at_the_end() {
        let p = Player::new((0..1600).map(|i| (i * 10) as i16).collect(), 16_000);
        assert_eq!(p.duration_ms(), 100);
        p.sh.playing.store(true, Ordering::Relaxed);
        let mut out = vec![0.0f32; 2 * 4800]; // 100 ms of stereo at 48 kHz
        fill(&p.sh, &mut out[..2 * 2400], 2, 48_000);
        assert_eq!(p.position_ms(), 50);
        assert_eq!(out[0], out[1], "the same sample on every channel");
        assert!(out[2 * 2399] > out[2 * 10]);
        p.seek_ms(90);
        p.set_speed(2.0);
        fill(&p.sh, &mut out, 2, 48_000);
        assert!(!p.is_playing(), "stops at the end");
        assert_eq!(p.position_ms(), 100);
        // paused: silence and no movement
        p.seek_ms(10);
        fill(&p.sh, &mut out, 2, 48_000);
        assert!(out.iter().all(|v| *v == 0.0));
        assert_eq!(p.position_ms(), 10);
    }
}
