//! Where a session's audio comes from: devices ([`crate::capture::DeviceSource`]) or WAV files
//! ([`FileSource`], for tests and benchmarks). Both hand over 16 kHz mono per track, the two tracks
//! always the same length (a track that is off is silence).

use std::path::Path;
use std::time::Instant;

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
}
