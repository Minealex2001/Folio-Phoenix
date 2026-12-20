//! Playback of a meeting's audio (a 16-bit PCM WAV) on the default output device, streamed from a
//! seekable source: only a window of a few seconds around the playing position is in memory, however
//! long the recording is.
//!
//! A reader thread keeps that window filled (and refills it from the new position after a seek); the
//! audio callback never waits for I/O: when the window does not have what it needs it plays silence and
//! does not advance. The output device is opened on the first `play` and kept until the player is
//! dropped. Speed changes the playback rate (the pitch goes up with it).

use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// Frames (source samples) fetched per read.
const CHUNK: u64 = 16_000;
/// The reader keeps at least this many frames ready ahead of the position (about 10 s of audio).
const AHEAD: u64 = 160_000;
/// Frames kept behind the position (small backward seeks and the interpolation).
const BEHIND: u64 = 16_000;

/// Time the gain takes to travel the whole 0..1 range (about 5 ms: no click, no audible lag).
const GAIN_RAMP_S: f32 = 0.005;

/// What the player reads from: a file, a decrypted temporary file, a `Cursor` in tests.
pub trait Source: Read + Seek + Send {}
impl<T: Read + Seek + Send> Source for T {}

/// The decoded frames `[start, start + data.len())`.
struct Window {
    start: u64,
    data: Vec<i16>,
}

struct Shared {
    /// Total frames and source rate.
    frames: u64,
    rate: u32,
    /// Position in source frames × 1000 (sub-sample precision for the rate conversion).
    pos_milli: AtomicU64,
    playing: AtomicBool,
    speed_bits: AtomicU32,
    /// Output gain wanted (0..=1, f32 bits) and the gain the callback has reached; the callback ramps
    /// from one to the other in a few ms so a change never clicks.
    gain_target: AtomicU32,
    gain_now: AtomicU32,
    quit: AtomicBool,
    error: Mutex<Option<String>>,
    win: Mutex<Window>,
}

pub struct Player {
    sh: Arc<Shared>,
    reader: Option<std::thread::JoinHandle<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// A temporary file (decrypted audio) removed when the player goes away.
    cleanup: Option<PathBuf>,
}

impl Player {
    /// Play the WAV in `src` (16-bit PCM; several channels are averaged). Reads only the header here, so it
    /// is quick; call it off the UI thread anyway when `src` is slow. `cleanup`: a file to delete on drop.
    pub fn open(mut src: impl Source + 'static, cleanup: Option<PathBuf>) -> io::Result<Self> {
        let l = match crate::wav::layout(&mut src) {
            Ok(l) if l.tag == 1 && l.bits == 16 => l,
            Ok(l) => {
                remove(&cleanup);
                return Err(io::Error::new(io::ErrorKind::InvalidData, folio_i18n::tr!("meet-lib-audio-format", tag = l.tag, bits = l.bits)));
            }
            Err(e) => {
                remove(&cleanup);
                return Err(e);
            }
        };
        let sh = Arc::new(Shared {
            frames: l.frames(),
            rate: l.rate.max(1),
            pos_milli: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            speed_bits: AtomicU32::new(1f32.to_bits()),
            gain_target: AtomicU32::new(1f32.to_bits()),
            gain_now: AtomicU32::new(1f32.to_bits()),
            quit: AtomicBool::new(false),
            error: Mutex::new(None),
            win: Mutex::new(Window { start: 0, data: Vec::new() }),
        });
        let s2 = sh.clone();
        let reader = std::thread::Builder::new().name("folio-playback-io".into()).spawn(move || read_loop(s2, Box::new(src), l)).ok();
        Ok(Self { sh, reader, thread: None, cleanup })
    }

    /// A short clip already in memory (tools and tests; the app streams with [`Player::open`]).
    pub fn new(pcm: Vec<i16>, rate: u32) -> Self {
        Self::open(io::Cursor::new(crate::wav::encode_i16(1, rate.max(1), &pcm)), None).expect("a WAV we just encoded")
    }

    pub fn duration_ms(&self) -> i64 {
        (self.sh.frames * 1000 / self.sh.rate as u64) as i64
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
        let s = (ms.max(0) as u64 * self.sh.rate as u64 / 1000).min(self.sh.frames);
        self.sh.pos_milli.store(s * 1000, Ordering::Relaxed);
    }

    pub fn set_speed(&self, s: f32) {
        self.sh.speed_bits.store(s.clamp(0.5, 3.0).to_bits(), Ordering::Relaxed);
    }

    pub fn speed(&self) -> f32 {
        f32::from_bits(self.sh.speed_bits.load(Ordering::Relaxed))
    }

    /// Output volume, 0.0 (silent) to 1.0. Takes effect at once, ramped over a few ms.
    pub fn set_volume(&self, v: f32) {
        self.sh.gain_target.store(v.clamp(0., 1.).to_bits(), Ordering::Relaxed);
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.sh.gain_target.load(Ordering::Relaxed))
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

fn remove(p: &Option<PathBuf>) {
    if let Some(p) = p {
        let _ = std::fs::remove_file(p);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.sh.quit.store(true, Ordering::Relaxed);
        self.sh.playing.store(false, Ordering::Relaxed);
        for t in [self.thread.take(), self.reader.take()].into_iter().flatten() {
            let _ = t.join();
        }
        // The reader (which owned the file) is gone: the file can be deleted now.
        remove(&self.cleanup);
    }
}

/// Keep the window around the position filled. Runs until the player is dropped.
fn read_loop(sh: Arc<Shared>, mut src: Box<dyn Source>, l: crate::wav::Layout) {
    let fb = l.frame_bytes();
    let ch = l.channels.max(1) as usize;
    let mut raw: Vec<u8> = Vec::new();
    while !sh.quit.load(Ordering::Relaxed) {
        let pos = sh.pos_milli.load(Ordering::Relaxed) / 1000;
        // What to read next (if anything): from where the window ends, or from the position after a jump.
        let (from, fresh) = {
            let Ok(w) = sh.win.lock() else { return };
            let end = w.start + w.data.len() as u64;
            if pos < w.start || pos > end {
                (pos, true)
            } else if end < sh.frames && end - pos < AHEAD {
                (end, false)
            } else {
                (u64::MAX, false)
            }
        };
        if from >= sh.frames {
            std::thread::sleep(Duration::from_millis(15));
            continue;
        }
        let n = CHUNK.min(sh.frames - from);
        raw.resize((n * fb) as usize, 0);
        let r = src.seek(SeekFrom::Start(l.data_start + from * fb)).and_then(|_| src.read_exact(&mut raw));
        if let Err(e) = r {
            if let Ok(mut er) = sh.error.lock() {
                *er = Some(folio_i18n::tr!("meet-lib-audio-read", error = e.to_string()));
            }
            sh.playing.store(false, Ordering::Relaxed);
            return;
        }
        let Ok(mut w) = sh.win.lock() else { return };
        if fresh {
            w.start = from;
            w.data.clear();
        }
        w.data.extend(raw.chunks_exact(2 * ch).map(|f| {
            let sum: i32 = f.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as i32).sum();
            (sum / ch as i32) as i16
        }));
        // Forget what is far behind the position.
        let pos = sh.pos_milli.load(Ordering::Relaxed) / 1000;
        if pos > w.start + BEHIND {
            let drop_n = (pos - BEHIND - w.start) as usize;
            let n = drop_n.min(w.data.len());
            w.data.drain(..n);
            w.start += n as u64;
        }
    }
}

/// Fill `out` (interleaved, `ch` channels at `dev_rate`) from the shared position. Never blocks: when
/// the window lock is busy or the samples are not loaded yet it plays silence and holds the position.
fn fill(sh: &Shared, out: &mut [f32], ch: usize, dev_rate: u32) {
    let playing = sh.playing.load(Ordering::Relaxed);
    let guard = if playing { sh.win.try_lock().ok() } else { None };
    let Some(w) = guard else {
        out.fill(0.0);
        return;
    };
    let speed = f32::from_bits(sh.speed_bits.load(Ordering::Relaxed)) as f64;
    let step = sh.rate as f64 / dev_rate as f64 * speed;
    let start_milli = sh.pos_milli.load(Ordering::Relaxed);
    let mut pos = start_milli as f64 / 1000.0;
    let n = sh.frames;
    let target = f32::from_bits(sh.gain_target.load(Ordering::Relaxed));
    let mut gain = f32::from_bits(sh.gain_now.load(Ordering::Relaxed));
    let ramp = 1.0 / (GAIN_RAMP_S * dev_rate as f32);
    let at = |i: u64| i.checked_sub(w.start).and_then(|k| w.data.get(k as usize)).map(|&v| v as f32 / 32768.0);
    for frame in out.chunks_mut(ch.max(1)) {
        let i = pos as u64;
        let v = if i < n {
            match at(i) {
                Some(a) => {
                    let b = at(i + 1).unwrap_or(a);
                    let f = (pos - i as f64) as f32;
                    pos += step;
                    a + (b - a) * f
                }
                None => 0.0, // not loaded yet: wait here
            }
        } else {
            0.0
        };
        gain += (target - gain).clamp(-ramp, ramp);
        frame.fill(v * gain);
    }
    sh.gain_now.store(gain.to_bits(), Ordering::Relaxed);
    let ended = pos as u64 >= n;
    if ended {
        pos = n as f64;
    }
    // A seek during this callback wins over our advance.
    if sh.pos_milli.compare_exchange(start_milli, (pos * 1000.0) as u64, Ordering::Relaxed, Ordering::Relaxed).is_ok() && ended {
        sh.playing.store(false, Ordering::Relaxed);
    }
}

fn run(sh: Arc<Shared>) {
    let fail = |m: String| {
        folio_log::warn("meetings: could not play the audio", &[("error", folio_log::text(&m))]);
        if let Ok(mut e) = sh.error.lock() {
            *e = Some(m);
        }
        sh.playing.store(false, Ordering::Relaxed);
    };
    let host = cpal::default_host();
    let Some(dev) = host.default_output_device() else { return fail(folio_i18n::tr!("meet-lib-no-audio-output")) };
    let cfg = match dev.default_output_config() {
        Ok(c) => c,
        Err(e) => return fail(e.to_string()),
    };
    let (ch, rate, fmt) = (cfg.channels() as usize, cfg.sample_rate(), cfg.sample_format());
    folio_log::info("meetings: playing audio", &[("device", dev.description().ok().map(|x| folio_log::text(x.name().to_string())).into()), ("channels", ch.into()), ("rate_hz", rate.into()), ("format", folio_log::text(format!("{fmt:?}")))]);
    let sc: cpal::StreamConfig = cfg.into();
    let s2 = sh.clone();
    let err = |e: cpal::Error| folio_log::warn("meetings: playback stream error", &[("error", folio_log::err(&e))]);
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
        other => return fail(folio_i18n::tr!("meet-lib-output-format", format = format!("{other:?}"))),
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

/// Open a file as a player source (a plain attachment, or decrypted audio in a temporary file).
pub fn open_file(path: &std::path::Path, delete_on_drop: bool) -> io::Result<Player> {
    let cleanup = delete_on_drop.then(|| path.to_path_buf());
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    if delete_on_drop {
        use std::os::windows::fs::OpenOptionsExt;
        // GENERIC_READ | DELETE, share all, DELETE_ON_CLOSE: Windows removes the file when the last
        // handle closes, even if Folio is killed (decrypted audio never outlives the process).
        o.access_mode(0x8001_0000).share_mode(7).custom_flags(0x0400_0000);
    }
    match o.open(path) {
        Ok(f) => Player::open(io::BufReader::with_capacity(64 * 1024, f), cleanup),
        Err(e) => {
            remove(&cleanup);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn wav(n: usize) -> Vec<u8> {
        crate::wav::encode_i16(1, 16_000, &(0..n).map(|i| (i % 30_000) as i16).collect::<Vec<_>>())
    }

    /// Wait until the window covers the position (the reader thread is asynchronous).
    /// `fill` never blocks: when the reader holds the window lock it plays silence and holds the
    /// position. Tests want the samples, so retry until the position moves.
    fn fill_now(p: &Player, out: &mut [f32]) {
        for _ in 0..1000 {
            let before = p.sh.pos_milli.load(Ordering::Relaxed);
            fill(&p.sh, out, 1, 16_000);
            if p.sh.pos_milli.load(Ordering::Relaxed) != before {
                return;
            }
            std::thread::yield_now();
        }
        panic!("fill never got the window");
    }

    fn wait_loaded(p: &Player, frame: u64) {
        for _ in 0..400 {
            {
                let w = p.sh.win.lock().unwrap();
                if frame >= w.start && frame + 1 < w.start + w.data.len() as u64 {
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the reader never loaded frame {frame}");
    }

    #[test]
    fn fill_follows_the_position_converts_the_rate_and_stops_at_the_end() {
        let samples: Vec<i16> = (0..1600).map(|i| (i * 10) as i16).collect();
        let p = Player::open(Cursor::new(crate::wav::encode_i16(1, 16_000, &samples)), None).unwrap();
        assert_eq!(p.duration_ms(), 100);
        wait_loaded(&p, 0);
        p.sh.playing.store(true, Ordering::Relaxed);
        let mut out = vec![0.0f32; 2 * 4800]; // 100 ms of stereo at 48 kHz
        fill(&p.sh, &mut out[..2 * 2400], 2, 48_000);
        assert_eq!(p.position_ms(), 50);
        assert_eq!(out[0], out[1], "the same sample on every channel");
        assert!(out[2 * 2399] > out[2 * 10]);
        p.seek_ms(90);
        wait_loaded(&p, 1440);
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

    #[test]
    fn volume_scales_the_output_and_changes_without_a_jump() {
        let p = Player::open(Cursor::new(crate::wav::encode_i16(1, 16_000, &vec![16_384i16; 16_000])), None).unwrap();
        wait_loaded(&p, 0);
        p.sh.playing.store(true, Ordering::Relaxed);
        let mut out = vec![0.0f32; 160];
        fill(&p.sh, &mut out, 1, 16_000);
        assert!((out[100] - 0.5).abs() < 1e-3, "full volume passes the sample through");
        p.set_volume(0.0);
        let mut out = vec![0.0f32; 160]; // 10 ms at 16 kHz: longer than the ramp
        fill(&p.sh, &mut out, 1, 16_000);
        let step = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(step < 0.1, "ramped down, no jump (largest step {step})");
        assert!(out[0] > out[79] && out[159] == 0.0, "reaches silence");
        p.set_volume(0.5);
        fill(&p.sh, &mut out, 1, 16_000);
        assert!((out[159] - 0.25).abs() < 1e-3, "half volume");
        assert_eq!(p.volume(), 0.5);
    }

    #[test]
    fn streams_a_source_much_longer_than_the_window_with_bounded_memory() {
        let n = 3_000_000usize; // 187 s, about 6 MB of samples
        let p = Player::open(Cursor::new(wav(n)), None).unwrap();
        assert_eq!(p.duration_ms(), 187_500);
        p.sh.playing.store(true, Ordering::Relaxed);
        let mut out = vec![0.0f32; 1600]; // 100 ms mono at 16 kHz
        let mut heard = Vec::new();
        for _ in 0..600 {
            // 60 s
            let pos = p.sh.pos_milli.load(Ordering::Relaxed) / 1000;
            wait_loaded(&p, pos + 1600);
            fill_now(&p, &mut out);
            heard.extend(out.iter().map(|v| (v * 32768.0).round() as i32));
            let w = p.sh.win.lock().unwrap();
            assert!(w.data.len() as u64 <= AHEAD + BEHIND + 2 * CHUNK, "window of {} frames", w.data.len());
        }
        assert_eq!(heard.len(), 960_000);
        assert!(heard.iter().enumerate().all(|(i, &v)| v == (i % 30_000) as i32), "every sample, in order");
        assert_eq!(p.position_ms(), 60_000);
    }

    #[test]
    fn seeks_anywhere_forwards_and_back_and_plays_from_there() {
        let n = 2_000_000usize;
        let p = Player::open(Cursor::new(wav(n)), None).unwrap();
        p.sh.playing.store(true, Ordering::Relaxed);
        let mut out = vec![0.0f32; 160];
        for ms in [100_000i64, 3_000, 0, 124_000] {
            p.seek_ms(ms);
            let f = ms as u64 * 16;
            wait_loaded(&p, f + 160);
            fill_now(&p, &mut out);
            for (k, v) in out.iter().enumerate() {
                assert_eq!((v * 32768.0).round() as i32, ((f as usize + k) % 30_000) as i32, "at {ms} ms + {k}");
            }
        }
        // past the end clamps
        p.seek_ms(10_000_000);
        assert_eq!(p.position_ms(), 125_000);
    }

    #[test]
    fn end_of_stream_stops_and_play_restarts_from_the_beginning() {
        let p = Player::open(Cursor::new(wav(3200)), None).unwrap(); // 200 ms
        p.seek_ms(150);
        wait_loaded(&p, 2400);
        p.sh.playing.store(true, Ordering::Relaxed);
        let mut out = vec![0.0f32; 1600];
        fill(&p.sh, &mut out, 1, 16_000);
        assert!(!p.is_playing());
        assert_eq!(p.position_ms(), 200);
        assert!(out[1000..].iter().all(|v| *v == 0.0), "silence after the end");
        // an underrun (the window is busy or does not hold the position) is silence and does not move
        p.sh.playing.store(true, Ordering::Relaxed);
        p.seek_ms(100);
        wait_loaded(&p, 1700);
        let before = p.sh.pos_milli.load(Ordering::Relaxed);
        {
            let _busy = p.sh.win.lock().unwrap();
            out.fill(1.0);
            fill(&p.sh, &mut out, 1, 16_000);
        }
        assert!(out.iter().all(|v| *v == 0.0));
        assert_eq!(p.sh.pos_milli.load(Ordering::Relaxed), before);
        {
            let mut w = p.sh.win.lock().unwrap();
            w.start = 3000; // not the position's samples
            w.data.truncate(10);
            out.fill(1.0);
            fill(&p.sh, &mut out, 1, 16_000);
        }
        assert!(out.iter().all(|v| *v == 0.0));
        assert_eq!(p.sh.pos_milli.load(Ordering::Relaxed), before);
        // (`play` at the end restarts from 0; not called here because it would open the real output device)
    }

    #[test]
    fn a_recovered_file_with_a_zero_data_size_and_a_bad_source_report_properly() {
        let mut b = wav(16_000);
        b[40..44].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(Player::open(Cursor::new(b), None).unwrap().duration_ms(), 1000);
        assert!(Player::open(Cursor::new(b"not a wav".to_vec()), None).is_err());
        let mut f32w = wav(10);
        f32w[20] = 3; // float tag
        f32w[34] = 32;
        assert!(Player::open(Cursor::new(f32w), None).is_err());
    }

    #[test]
    fn a_temporary_file_is_deleted_when_the_player_goes_away() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t.wav");
        std::fs::write(&p, wav(16_000)).unwrap();
        let pl = open_file(&p, true).unwrap();
        assert_eq!(pl.duration_ms(), 1000);
        drop(pl);
        assert!(!p.exists());
        std::fs::write(&p, b"junk").unwrap();
        assert!(open_file(&p, true).is_err());
        assert!(!p.exists(), "also when it cannot be opened");
        std::fs::write(&p, wav(10)).unwrap();
        drop(open_file(&p, false).unwrap());
        assert!(p.exists());
    }
}
