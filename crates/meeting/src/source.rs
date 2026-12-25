//! Where a session's audio comes from: devices ([`crate::capture::DeviceSource`]) or WAV files
//! ([`FileSource`], for tests and benchmarks). Both hand over 16 kHz mono per track, the two tracks
//! always the same length (a track that is off is silence).

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use web_time::Instant;

use crate::proto::ProblemKind;
use crate::wav;

pub const RATE: u32 = 16_000;

#[derive(Default, Debug)]
pub struct Pull {
    pub mic: Vec<f32>,
    pub system: Vec<f32>,
    pub problems: Vec<(ProblemKind, String)>,
    /// Nothing more will come (end of the files).
    pub ended: bool,
}

pub trait AudioSource: Send {
    /// Audio captured since the last call.
    fn pull(&mut self) -> Pull;
    /// The devices (or files) actually open per track.
    fn names(&self) -> (Option<String>, Option<String>);
}

/// WAV files played into a session at `speed` times real time (`0` = as fast as the session takes them).
pub struct FileSource {
    mic: Option<Vec<f32>>,
    system: Option<Vec<f32>>,
    names: (Option<String>, Option<String>),
    speed: f32,
    t0: Instant,
    emitted: usize,
    len: usize,
}

impl FileSource {
    pub fn open(mic: Option<&Path>, system: Option<&Path>, speed: f32) -> Result<Self, String> {
        let load = |p: &Path| wav::read(p).map(|w| w.mono_at(RATE)).map_err(|e| format!("{}: {e}", p.display()));
        let m = mic.map(load).transpose()?;
        let s = system.map(load).transpose()?;
        if m.is_none() && s.is_none() {
            return Err("no file to play".into());
        }
        let len = m.as_ref().map_or(0, Vec::len).max(s.as_ref().map_or(0, Vec::len));
        let name = |p: Option<&Path>| p.and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
        Ok(Self { names: (name(mic), name(system)), mic: m, system: s, speed, t0: Instant::now(), emitted: 0, len })
    }
}

impl AudioSource for FileSource {
    fn pull(&mut self) -> Pull {
        let want = if self.speed <= 0.0 {
            self.emitted + 2 * RATE as usize
        } else {
            (self.t0.elapsed().as_secs_f64() * RATE as f64 * self.speed as f64) as usize
        };
        let to = want.min(self.len);
        let n = to.saturating_sub(self.emitted);
        let take = |t: &Option<Vec<f32>>, from: usize| -> Vec<f32> {
            let mut v: Vec<f32> = t.as_ref().map(|t| t.iter().skip(from).take(n).copied().collect()).unwrap_or_default();
            v.resize(n, 0.0);
            v
        };
        let p = Pull { mic: take(&self.mic, self.emitted), system: take(&self.system, self.emitted), problems: Vec::new(), ended: to >= self.len };
        self.emitted = to;
        p
    }

    fn names(&self) -> (Option<String>, Option<String>) {
        self.names.clone()
    }
}

/// Audio somebody else captures (a phone's app) and hands over with [`Feed::push`]: the microphone's track.
pub struct FedSource {
    fed: Arc<Mutex<Vec<f32>>>,
    name: String,
}

#[derive(Clone)]
pub struct Feed(Arc<Mutex<Vec<f32>>>);

impl Feed {
    /// 16 kHz mono, 16-bit little-endian.
    pub fn push(&self, pcm: &[u8]) {
        let mut q = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        q.extend(pcm.chunks_exact(2).map(|b| crate::dsp::from_i16(i16::from_le_bytes([b[0], b[1]]))));
    }
}

pub fn fed(name: &str) -> (Feed, FedSource) {
    let fed = Arc::new(Mutex::new(Vec::new()));
    (Feed(fed.clone()), FedSource { fed, name: name.into() })
}

impl AudioSource for FedSource {
    fn pull(&mut self) -> Pull {
        let mic = std::mem::take(&mut *self.fed.lock().unwrap_or_else(PoisonError::into_inner));
        Pull { system: vec![0.0; mic.len()], mic, problems: Vec::new(), ended: false }
    }

    fn names(&self) -> (Option<String>, Option<String>) {
        (Some(self.name.clone()), None)
    }
}

/// A recording made before, read a piece at a time: the microphone's track.
pub struct StoredSource<R> {
    from: R,
    at: wav::Layout,
    left: u64,
    rate: Option<crate::dsp::Resampler>,
}

impl<R: Read + Seek> StoredSource<R> {
    pub fn open(mut from: R) -> std::io::Result<Self> {
        let at = wav::layout(&mut from)?;
        if at.tag != 1 || at.bits != 16 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "not 16-bit audio"));
        }
        from.seek(SeekFrom::Start(at.data_start))?;
        let rate = (at.rate != RATE).then(|| crate::dsp::Resampler::new(at.rate, RATE));
        Ok(Self { left: at.frames(), from, at, rate })
    }
}

impl<R: Read + Seek + Send> AudioSource for StoredSource<R> {
    fn pull(&mut self) -> Pull {
        let frames = self.left.min(2 * u64::from(self.at.rate));
        let ch = usize::from(self.at.channels);
        let mut b = vec![0u8; frames as usize * ch * 2];
        if let Err(e) = self.from.read_exact(&mut b) {
            return Pull { problems: vec![(ProblemKind::Unexpected, e.to_string())], ended: true, ..Default::default() };
        }
        self.left -= frames;
        let x: Vec<f32> = b.chunks_exact(2).map(|b| crate::dsp::from_i16(i16::from_le_bytes([b[0], b[1]]))).collect();
        let mut mono = Vec::with_capacity(frames as usize);
        crate::dsp::downmix_to_mono(&x, ch, &mut mono);
        let mic = match &mut self.rate {
            Some(r) => {
                let mut out = Vec::new();
                r.process(&mono, &mut out);
                out
            }
            None => mono,
        };
        Pull { system: vec![0.0; mic.len()], mic, problems: Vec::new(), ended: self.left == 0 }
    }

    fn names(&self) -> (Option<String>, Option<String>) {
        (Some("recording".into()), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_resampled_and_padded_to_the_longer_track() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.wav");
        let b = d.path().join("b.wav");
        wav::write_atomic(&a, 1, 48_000, &vec![1000; 48_000]).unwrap(); // 1 s at 48 kHz
        wav::write_atomic(&b, 2, 16_000, &vec![-1000; 2 * 8_000]).unwrap(); // 0.5 s stereo
        let mut s = FileSource::open(Some(&a), Some(&b), 0.0).unwrap();
        assert_eq!(s.names(), (Some("a.wav".into()), Some("b.wav".into())));
        let p = s.pull();
        assert!(p.ended);
        assert_eq!((p.mic.len(), p.system.len()), (16_000, 16_000));
        assert!(p.system[9_000] == 0.0 && p.system[100] < 0.0);
        assert!(p.mic[8_000] > 0.0);
        assert!(FileSource::open(None, None, 1.0).is_err());
    }

    #[test]
    fn a_stored_recording_and_a_fed_one_are_the_microphone() {
        let wav = wav::encode_i16(2, 32_000, &vec![2000; 2 * 32_000 * 5]); // 5 s
        let mut s = StoredSource::open(std::io::Cursor::new(wav)).unwrap();
        let mut n = 0;
        let mut pulls = 0;
        loop {
            let p = s.pull();
            assert_eq!(p.mic.len(), p.system.len());
            n += p.mic.len();
            pulls += 1;
            if p.ended {
                break;
            }
        }
        assert_eq!(pulls, 3);
        assert!((n as i64 - 80_000).abs() < 50, "{n}");
        let (feed, mut s) = fed("phone");
        feed.push(&[0, 64, 0, 192]);
        let p = s.pull();
        assert!(p.mic[0] > 0.4 && p.mic[1] < -0.4 && p.system == [0.0, 0.0] && !p.ended);
        assert!(s.pull().mic.is_empty());
    }
}
