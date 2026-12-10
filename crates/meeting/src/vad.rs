//! Voice activity and utterance cutting, per track, on 16 kHz mono.
//!
//! An energy detector with an adaptive noise floor (pure Rust: the prototype's Silero model needed
//! ONNX Runtime and DirectML). Frames of 30 ms; an utterance opens after 150 ms of voice (with 300 ms
//! of audio before it), closes after 600 ms of silence, and is cut at 20 s so a long turn still gets
//! transcribed while it goes on.

use std::collections::VecDeque;

pub const RATE: usize = 16_000;
pub const FRAME: usize = 480;
const FRAME_MS: i64 = 30;
const OPEN_FRAMES: u32 = 5;
const CLOSE_FRAMES: u32 = 20;
const PREROLL_FRAMES: usize = 10;
const TAIL_FRAMES: u32 = 8;
const MAX_FRAMES: usize = 20_000 / FRAME_MS as usize;
/// Below this an utterance is noise (a cough, a click).
const MIN_VOICED_FRAMES: u32 = 8;
/// Absolute floor of the voice threshold (about -44 dBFS).
const MIN_THRESHOLD: f32 = 0.006;

/// Energy voice detector with a noise floor that falls fast and rises slowly.
#[derive(Clone, Debug)]
pub struct Vad {
    floor: f32,
}

impl Default for Vad {
    fn default() -> Self {
        Self { floor: 0.002 }
    }
}

impl Vad {
    pub fn threshold(&self) -> f32 {
        (self.floor * 3.0).max(MIN_THRESHOLD)
    }

    /// Is this frame voice? Updates the floor.
    pub fn frame(&mut self, rms: f32) -> bool {
        let voiced = rms > self.threshold();
        if rms < self.floor {
            self.floor = 0.9 * self.floor + 0.1 * rms;
        } else if !voiced {
            self.floor = 0.995 * self.floor + 0.005 * rms;
        } else {
            // very slowly: a steady new noise is learnt in minutes, a long turn is not mistaken for noise
            self.floor = 0.99997 * self.floor + 0.00003 * rms;
        }
        self.floor = self.floor.max(1e-5);
        voiced
    }
}

/// A piece of one track to transcribe.
#[derive(Clone, Debug, PartialEq)]
pub struct Utterance {
    pub start_ms: i64,
    pub end_ms: i64,
    pub audio: Vec<f32>,
}

/// Cuts a track into utterances. Feed it whole frames with their voice decision.
#[derive(Debug)]
pub struct Segmenter {
    /// Time of the first sample this segmenter saw, ms.
    origin_ms: i64,
    frames_seen: u64,
    preroll: VecDeque<Vec<f32>>,
    voiced_run: u32,
    cur: Option<Open>,
}

#[derive(Debug)]
struct Open {
    start_frame: u64,
    frames: Vec<Vec<f32>>,
    voiced: u32,
    silence: u32,
}

impl Segmenter {
    pub fn new(origin_ms: i64) -> Self {
        Self { origin_ms, frames_seen: 0, preroll: VecDeque::new(), voiced_run: 0, cur: None }
    }

    fn ms(&self, frame: u64) -> i64 {
        self.origin_ms + frame as i64 * FRAME_MS
    }

    /// Time at the end of what was fed, ms.
    pub fn now_ms(&self) -> i64 {
        self.ms(self.frames_seen)
    }

    /// Feed one frame; returns an utterance when one closes.
    pub fn push(&mut self, frame: &[f32], voiced: bool) -> Option<Utterance> {
        let idx = self.frames_seen;
        self.frames_seen += 1;
        if self.cur.is_none() {
            self.preroll.push_back(frame.to_vec());
            // consecutive voiced frames at the end of the pre-roll
            self.voiced_run = if voiced { self.voiced_run + 1 } else { 0 };
            let run = self.voiced_run;
            if run >= OPEN_FRAMES {
                let take = (run as usize + PREROLL_FRAMES).min(self.preroll.len());
                let skip = self.preroll.len() - take;
                let frames: Vec<Vec<f32>> = self.preroll.drain(..).skip(skip).collect();
                self.cur = Some(Open { start_frame: idx + 1 - take as u64, frames, voiced: run, silence: 0 });
                self.voiced_run = 0;
            } else if self.preroll.len() > PREROLL_FRAMES + OPEN_FRAMES as usize {
                self.preroll.pop_front();
            }
            return None;
        }
        let (close, cut) = {
            let o = self.cur.as_mut().expect("open");
            o.frames.push(frame.to_vec());
            if voiced {
                o.voiced += 1;
                o.silence = 0;
            } else {
                o.silence += 1;
            }
            if o.silence >= CLOSE_FRAMES {
                let keep = o.frames.len() - (o.silence - TAIL_FRAMES) as usize;
                o.frames.truncate(keep);
                (true, false)
            } else {
                (o.frames.len() >= MAX_FRAMES, o.frames.len() >= MAX_FRAMES)
            }
        };
        if !close {
            return None;
        }
        let out = self.close();
        if cut && voiced {
            // the turn goes on: the next piece starts right here
            self.cur = Some(Open { start_frame: idx + 1, frames: Vec::new(), voiced: 0, silence: 0 });
        }
        out
    }

    fn close(&mut self) -> Option<Utterance> {
        let o = self.cur.take()?;
        if o.voiced < MIN_VOICED_FRAMES {
            return None;
        }
        let start_ms = self.ms(o.start_frame);
        let end_ms = start_ms + o.frames.len() as i64 * FRAME_MS;
        Some(Utterance { start_ms, end_ms, audio: o.frames.concat() })
    }

    /// The utterance being spoken now (for partial lines): start and audio so far.
    pub fn current(&self) -> Option<(i64, Vec<f32>)> {
        let o = self.cur.as_ref()?;
        (o.voiced >= OPEN_FRAMES).then(|| (self.ms(o.start_frame), o.frames.concat()))
    }

    pub fn is_open(&self) -> bool {
        self.cur.is_some()
    }

    /// End of the track: close what is open.
    pub fn flush(&mut self) -> Option<Utterance> {
        self.preroll.clear();
        self.voiced_run = 0;
        self.close()
    }
}

/// Frames a stream of samples and runs the detector: one per track.
#[derive(Debug)]
pub struct Track {
    pub vad: Vad,
    pub seg: Segmenter,
    pending: Vec<f32>,
}

impl Track {
    pub fn new(origin_ms: i64) -> Self {
        Self { vad: Vad::default(), seg: Segmenter::new(origin_ms), pending: Vec::new() }
    }

    /// Feed samples; `gate(frame_index, rms)` may veto a voiced frame (echo of the other track).
    pub fn feed(&mut self, samples: &[f32], mut gate: impl FnMut(f32) -> bool) -> Vec<Utterance> {
        self.pending.extend_from_slice(samples);
        let mut out = Vec::new();
        let mut at = 0;
        while self.pending.len() - at >= FRAME {
            let f = &self.pending[at..at + FRAME];
            let r = crate::dsp::rms(f);
            let voiced = self.vad.frame(r) && gate(r);
            if let Some(u) = self.seg.push(f, voiced) {
                out.push(u);
            }
            at += FRAME;
        }
        self.pending.drain(..at);
        out
    }

    pub fn flush(&mut self) -> Option<Utterance> {
        let rest = std::mem::take(&mut self.pending);
        if !rest.is_empty() {
            let mut f = rest;
            f.resize(FRAME, 0.0);
            let r = crate::dsp::rms(&f);
            let v = self.vad.frame(r);
            if let Some(u) = self.seg.push(&f, v) {
                return Some(u);
            }
        }
        self.seg.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(ms: usize, amp: f32) -> Vec<f32> {
        (0..ms * 16).map(|i| (i as f32 * 0.07).sin() * amp).collect()
    }

    fn silence(ms: usize) -> Vec<f32> {
        vec![0.0; ms * 16]
    }

    #[test]
    fn a_spoken_turn_between_silences_is_one_utterance_with_its_times() {
        let mut t = Track::new(0);
        let mut audio = silence(1_000);
        audio.extend(tone(2_000, 0.2));
        audio.extend(silence(1_500));
        let us = t.feed(&audio, |_| true);
        assert_eq!(us.len(), 1, "{us:?}");
        let u = &us[0];
        assert!((650..=1_000).contains(&u.start_ms), "starts with its pre-roll: {}", u.start_ms);
        assert!((3_000..=3_300).contains(&u.end_ms), "ends with a short tail: {}", u.end_ms);
        assert_eq!(u.audio.len() as i64, (u.end_ms - u.start_ms) * 16);
        assert!(t.flush().is_none());
    }

    #[test]
    fn long_turns_are_cut_and_short_noises_dropped_and_flush_closes() {
        let mut t = Track::new(5_000);
        let us = t.feed(&tone(45_000, 0.2), |_| true);
        assert_eq!(us.len(), 2);
        assert_eq!(us[0].start_ms, 5_000);
        assert_eq!(us[0].end_ms - us[0].start_ms, 19_980);
        assert_eq!(us[1].start_ms, us[0].end_ms, "the next piece follows without a gap");
        let last = t.flush().unwrap();
        assert_eq!(last.end_ms, 50_000);
        // a click
        let mut t = Track::new(0);
        let mut a = silence(500);
        a.extend(tone(120, 0.5));
        a.extend(silence(1_000));
        assert!(t.feed(&a, |_| true).is_empty());
        assert!(t.flush().is_none());
    }

    #[test]
    fn the_gate_vetoes_echo_and_quiet_noise_is_not_voice() {
        let mut t = Track::new(0);
        let mut a = tone(2_000, 0.2);
        a.extend(silence(1_000));
        assert!(t.feed(&a, |_| false).is_empty());
        let mut t = Track::new(0);
        assert!(t.feed(&tone(3_000, 0.003), |_| true).is_empty(), "-50 dBFS hum is not voice");
        // the floor adapts to steady noise: voice over it is still found
        let mut t = Track::new(0);
        let mut a = tone(3_000, 0.004);
        let v: Vec<f32> = tone(2_000, 0.004).iter().zip(tone(2_000, 0.15)).map(|(a, b)| a + b).collect();
        a.extend(v);
        a.extend(tone(1_500, 0.004));
        let us = t.feed(&a, |_| true);
        assert_eq!(us.len(), 1);
        assert!(us[0].start_ms >= 2_600);
    }

    #[test]
    fn current_shows_the_open_utterance() {
        let mut t = Track::new(0);
        t.feed(&tone(1_000, 0.2), |_| true);
        let (s, a) = t.seg.current().unwrap();
        assert_eq!(s, 0);
        assert!(a.len() >= 15_000);
    }
}
