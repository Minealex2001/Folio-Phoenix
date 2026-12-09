//! Voice-activity driven segmentation state machine.
//!
//! Pure logic: it consumes one speech probability per fixed-size frame and emits decisions.
//! It owns no audio; the caller keeps the sample buffer and cuts it using the frame indices.

pub const FRAME_SAMPLES: usize = 512; // Silero VAD frame at 16 kHz = 32 ms
pub const FRAME_MS: u32 = 32;

#[derive(Debug, Clone)]
pub struct SegmenterConfig {
    /// Probability above which a frame counts as speech when idle.
    pub on_threshold: f32,
    /// Probability below which a frame counts as silence while inside speech (hysteresis).
    pub off_threshold: f32,
    /// Consecutive speech frames required to open a segment.
    pub min_speech_ms: u32,
    /// Trailing silence that closes a segment.
    pub min_silence_ms: u32,
    /// Hard cap on one segment; reaching it forces a cut and a continuation segment.
    pub max_segment_ms: u32,
    /// Audio re-included at the start of the continuation segment after a forced cut.
    pub overlap_ms: u32,
    /// Interval between live (partial) hypothesis requests while a segment is open.
    pub partial_interval_ms: u32,
}

impl Default for SegmenterConfig {
    fn default() -> Self {
        Self {
            on_threshold: 0.5,
            off_threshold: 0.35,
            min_speech_ms: 128,
            min_silence_ms: 480,
            max_segment_ms: 20_000,
            overlap_ms: 600,
            partial_interval_ms: 1_200,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    Silence,
    MaxLength,
    Flush,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegEvent {
    /// A segment opened; `first_frame` is the first voiced frame (back-dated over the confirmation run).
    Start { first_frame: u64 },
    /// Time to compute a live hypothesis for the open segment.
    PartialDue { start_frame: u64, end_frame: u64 },
    /// Segment closed. Frames are half-open `[start_frame, end_frame)`; `end_frame` is just after the last voiced frame
    /// (or the cut point for MaxLength). `speech_end_frame` is the last voiced frame + 1 regardless of reason.
    End { start_frame: u64, end_frame: u64, speech_end_frame: u64, reason: EndReason },
}

#[derive(Debug, Clone, Copy)]
enum State {
    Idle { voiced_run: u32 },
    Speech { start: u64, last_voiced: u64, silence_run: u32, since_partial: u32 },
}

pub struct Segmenter {
    cfg: SegmenterConfig,
    state: State,
    next_frame: u64,
}

fn ms_to_frames(ms: u32) -> u32 {
    (ms + FRAME_MS - 1) / FRAME_MS
}

impl Segmenter {
    pub fn new(cfg: SegmenterConfig) -> Self {
        Self { cfg, state: State::Idle { voiced_run: 0 }, next_frame: 0 }
    }

    pub fn in_speech(&self) -> bool {
        matches!(self.state, State::Speech { .. })
    }

    /// Start frame of the currently open segment, if any.
    pub fn open_start(&self) -> Option<u64> {
        match self.state {
            State::Speech { start, .. } => Some(start),
            _ => None,
        }
    }

    pub fn frames_seen(&self) -> u64 {
        self.next_frame
    }

    /// Feed the speech probability of the next frame. Returns at most a couple of events.
    pub fn push(&mut self, prob: f32) -> Vec<SegEvent> {
        let idx = self.next_frame;
        self.next_frame += 1;
        let mut ev = Vec::new();
        let min_speech = ms_to_frames(self.cfg.min_speech_ms).max(1);
        let min_silence = ms_to_frames(self.cfg.min_silence_ms).max(1);
        let max_frames = ms_to_frames(self.cfg.max_segment_ms) as u64;
        let overlap = ms_to_frames(self.cfg.overlap_ms) as u64;
        let partial_every = ms_to_frames(self.cfg.partial_interval_ms).max(1);

        match self.state {
            State::Idle { voiced_run } => {
                if prob >= self.cfg.on_threshold {
                    let run = voiced_run + 1;
                    if run >= min_speech {
                        let first = idx + 1 - run as u64;
                        ev.push(SegEvent::Start { first_frame: first });
                        self.state = State::Speech { start: first, last_voiced: idx, silence_run: 0, since_partial: run };
                    } else {
                        self.state = State::Idle { voiced_run: run };
                    }
                } else {
                    self.state = State::Idle { voiced_run: 0 };
                }
            }
            State::Speech { start, mut last_voiced, mut silence_run, mut since_partial } => {
                if prob >= self.cfg.off_threshold {
                    last_voiced = idx;
                    silence_run = 0;
                } else {
                    silence_run += 1;
                }
                since_partial += 1;
                if silence_run >= min_silence {
                    ev.push(SegEvent::End {
                        start_frame: start,
                        end_frame: last_voiced + 1,
                        speech_end_frame: last_voiced + 1,
                        reason: EndReason::Silence,
                    });
                    self.state = State::Idle { voiced_run: 0 };
                } else if idx + 1 - start >= max_frames {
                    ev.push(SegEvent::End {
                        start_frame: start,
                        end_frame: idx + 1,
                        speech_end_frame: last_voiced + 1,
                        reason: EndReason::MaxLength,
                    });
                    // continuation segment re-includes a little of the previous audio
                    let new_start = (idx + 1).saturating_sub(overlap).max(start);
                    self.state = State::Speech { start: new_start, last_voiced, silence_run, since_partial: 0 };
                } else {
                    if since_partial >= partial_every {
                        ev.push(SegEvent::PartialDue { start_frame: start, end_frame: idx + 1 });
                        since_partial = 0;
                    }
                    self.state = State::Speech { start, last_voiced, silence_run, since_partial };
                }
            }
        }
        ev
    }

    /// End of stream: close any open segment.
    pub fn flush(&mut self) -> Option<SegEvent> {
        if let State::Speech { start, last_voiced, .. } = self.state {
            self.state = State::Idle { voiced_run: 0 };
            Some(SegEvent::End {
                start_frame: start,
                end_frame: (last_voiced + 1).max(start + 1),
                speech_end_frame: last_voiced + 1,
                reason: EndReason::Flush,
            })
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(seg: &mut Segmenter, probs: &[f32]) -> Vec<SegEvent> {
        probs.iter().flat_map(|p| seg.push(*p)).collect()
    }

    fn rep(p: f32, n: usize) -> Vec<f32> {
        vec![p; n]
    }

    #[test]
    fn silence_only_emits_nothing() {
        let mut s = Segmenter::new(SegmenterConfig::default());
        assert!(run(&mut s, &rep(0.01, 500)).is_empty());
        assert!(s.flush().is_none());
    }

    #[test]
    fn speech_then_silence_yields_one_segment_with_backdated_start() {
        let mut s = Segmenter::new(SegmenterConfig { partial_interval_ms: 100_000, ..Default::default() });
        let mut p = rep(0.0, 10);
        p.extend(rep(0.9, 50)); // frames 10..60
        p.extend(rep(0.0, 30)); // > 480 ms silence (15 frames)
        let ev = run(&mut s, &p);
        assert_eq!(ev[0], SegEvent::Start { first_frame: 10 });
        match ev[1] {
            SegEvent::End { start_frame, end_frame, speech_end_frame, reason } => {
                assert_eq!((start_frame, end_frame, speech_end_frame), (10, 60, 60));
                assert_eq!(reason, EndReason::Silence);
            }
            e => panic!("unexpected {e:?}"),
        }
        assert_eq!(ev.len(), 2);
        assert!(!s.in_speech());
    }

    #[test]
    fn short_blip_below_min_speech_is_ignored() {
        let mut s = Segmenter::new(SegmenterConfig::default()); // min_speech 128ms = 4 frames
        let mut p = rep(0.9, 3);
        p.extend(rep(0.0, 20));
        p.extend(rep(0.9, 3));
        p.extend(rep(0.0, 20));
        assert!(run(&mut s, &p).is_empty());
    }

    #[test]
    fn short_pause_inside_speech_does_not_split() {
        let mut s = Segmenter::new(SegmenterConfig { partial_interval_ms: 100_000, ..Default::default() });
        let mut p = rep(0.9, 20);
        p.extend(rep(0.0, 10)); // 320 ms < 480 ms
        p.extend(rep(0.9, 20));
        p.extend(rep(0.0, 20));
        let ev = run(&mut s, &p);
        let ends: Vec<_> = ev.iter().filter(|e| matches!(e, SegEvent::End { .. })).collect();
        assert_eq!(ends.len(), 1);
    }

    #[test]
    fn hysteresis_keeps_segment_open_on_mid_probability() {
        let mut s = Segmenter::new(SegmenterConfig { partial_interval_ms: 100_000, ..Default::default() });
        let mut p = rep(0.9, 10);
        p.extend(rep(0.4, 40)); // between off(0.35) and on(0.5): counts as voiced inside speech
        p.extend(rep(0.0, 20));
        let ev = run(&mut s, &p);
        match ev.last().unwrap() {
            SegEvent::End { end_frame, .. } => assert_eq!(*end_frame, 50),
            e => panic!("{e:?}"),
        }
        // but 0.4 alone must not open a segment
        let mut s2 = Segmenter::new(SegmenterConfig::default());
        assert!(run(&mut s2, &rep(0.4, 100)).is_empty());
    }

    #[test]
    fn partials_fire_periodically() {
        let mut s = Segmenter::new(SegmenterConfig { partial_interval_ms: 320, ..Default::default() }); // 10 frames
        let ev = run(&mut s, &rep(0.9, 45));
        let partials = ev.iter().filter(|e| matches!(e, SegEvent::PartialDue { .. })).count();
        assert!((3..=4).contains(&partials), "{partials}");
    }

    #[test]
    fn max_length_forces_cut_with_overlap_continuation() {
        let cfg = SegmenterConfig { max_segment_ms: 3200, overlap_ms: 320, partial_interval_ms: 100_000, ..Default::default() }; // 100 frames, 10 overlap
        let mut s = Segmenter::new(cfg);
        let ev = run(&mut s, &rep(0.9, 150));
        let first_end = ev.iter().find(|e| matches!(e, SegEvent::End { .. })).unwrap();
        match first_end {
            SegEvent::End { start_frame, end_frame, reason, .. } => {
                assert_eq!(*start_frame, 0);
                assert_eq!(*end_frame, 100);
                assert_eq!(*reason, EndReason::MaxLength);
            }
            _ => unreachable!(),
        }
        // continuation starts 10 frames before the cut; flush closes it
        match s.flush().unwrap() {
            SegEvent::End { start_frame, end_frame, reason, .. } => {
                assert_eq!(start_frame, 90);
                assert_eq!(end_frame, 150);
                assert_eq!(reason, EndReason::Flush);
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn flush_closes_open_segment_only() {
        let mut s = Segmenter::new(SegmenterConfig::default());
        run(&mut s, &rep(0.9, 12));
        assert!(s.in_speech());
        assert!(s.flush().is_some());
        assert!(s.flush().is_none());
    }
}
