//! A recording transcribed by somebody else (Quill Cloud), from its session folder (see [`crate::journal`]): in pieces
//! of about ten minutes cut where it is quiet, compressed ([`crate::flac`]). What comes back of each piece is written in
//! the journal, so that it goes on from there if it stops halfway, with them or in this computer.
//!
//! Whoever hears a piece knows nothing of the others: a few seconds of each person already heard go with it, so that
//! they keep their number. What the microphone's track says louder than the system's is the user's.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::dsp;
use crate::flac;
use crate::journal::{Journal, Rec, SEG_RATE, State};
use crate::proto::{Lane, Line, speaker_label};
use crate::session::read_track;

/// A piece is at most this long, and is cut within its last [`LOOK_MS`].
pub const PIECE_MS: i64 = 10 * 60_000;
const LOOK_MS: i64 = 60_000;
/// Of each person: so much, at least and at most, and of so many.
const CLIP_MS: (i64, i64) = (3_000, 15_000);
const CLIPS: usize = 8;
/// Quieter than this all along (about -60 dB), nobody speaks.
const QUIET: f32 = 0.001;

/// What is sent.
pub struct Piece {
    pub audio: Vec<u8>,
    pub ms: i64,
    /// Those heard before: a name to give back, and how they sound.
    pub voices: Vec<(String, Vec<u8>)>,
}

/// What comes back, in the time of the piece. `who`: a name of [`Piece::voices`], or any other for somebody new. Empty:
/// voices are not told apart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub start_ms: i64,
    pub end_ms: i64,
    pub who: String,
    pub text: String,
}

/// What was said, in the time of the recording. `who`: from 1; 0, not told.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bit {
    pub lane: Lane,
    pub start_ms: i64,
    pub end_ms: i64,
    pub who: usize,
    pub text: String,
}

fn per_ms(ms: i64) -> usize {
    (ms.max(0) * SEG_RATE as i64 / 1000) as usize
}

fn loud(s: &[f32]) -> f32 {
    if s.is_empty() { 0.0 } else { (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt() }
}

/// Where to cut `s`, in ms: the middle of the quietest half second near its end.
fn cut(s: &[f32]) -> i64 {
    let (step, win) = (per_ms(100), per_ms(500));
    let from = s.len().saturating_sub(per_ms(LOOK_MS));
    let at = (from..s.len().saturating_sub(win)).step_by(step).min_by(|a, b| loud(&s[*a..a + win]).total_cmp(&loud(&s[*b..b + win]))).unwrap_or(s.len());
    ((at + win / 2) * 1000 / SEG_RATE as usize) as i64
}

/// Milliseconds still to be sent.
pub fn left_ms(st: &State) -> i64 {
    (st.recorded_ms() - st.far_until).max(0)
}

/// Send what is missing of the recording in `dir`. `hear` answers for one piece; `at`: how far it is, 0..=1. The first
/// error stops it, and what was heard is kept.
pub fn hear<E: From<std::io::Error>>(dir: &Path, st: &State, mut hear: impl FnMut(Piece) -> Result<Vec<Said>, E>, mut at: impl FnMut(f32)) -> Result<Vec<Bit>, E> {
    let end = st.recorded_ms();
    let mut journal = Journal::open(dir)?;
    let (mut from, mut bits) = (st.far_until, st.far.clone());
    let track = |lane: Lane, a: i64, b: i64| if [st.mic, st.system][lane.index()] { read_track(dir, &st.segs, lane, a, b) } else { vec![0.0; per_ms(b - a)] };
    while from < end {
        at(from as f32 / end.max(1) as f32);
        let to = end.min(from + PIECE_MS);
        let (mut mic, mut sys) = (track(Lane::Mic, from, to), track(Lane::System, from, to));
        let mut mix: Vec<f32> = mic.iter().zip(&sys).map(|(a, b)| (a + b).clamp(-1.0, 1.0)).collect();
        let to = if to < end { from + cut(&mix) } else { to };
        for t in [&mut mic, &mut sys, &mut mix] {
            t.truncate(per_ms(to - from));
        }
        let mut new = vec![];
        if mix.chunks(per_ms(100)).any(|c| loud(c) > QUIET) {
            let sent = Piece { audio: pack(&mix), ms: to - from, voices: clips(&bits, |a, b| track(Lane::Mic, a, b).iter().zip(track(Lane::System, a, b)).map(|(x, y)| (x + y).clamp(-1.0, 1.0)).collect()) };
            let mut names: Vec<(String, usize)> = sent.voices.iter().map(|(n, _)| (n.clone(), n[1..].parse().unwrap_or(0))).collect();
            let mut most = bits.iter().map(|b| b.who).max().unwrap_or(0);
            for s in hear(sent)? {
                let (a, b) = (s.start_ms.clamp(0, to - from), s.end_ms.clamp(0, to - from));
                if s.text.trim().is_empty() || b <= a {
                    continue;
                }
                let who = match names.iter().find(|n| n.0 == s.who) {
                    _ if s.who.is_empty() => 0,
                    Some(n) => n.1,
                    None => {
                        most += 1;
                        names.push((s.who, most));
                        most
                    }
                };
                let mine = st.mic && (!st.system || loud(&mic[per_ms(a)..per_ms(b)]) > loud(&sys[per_ms(a)..per_ms(b)]));
                new.push(Bit { lane: if mine { Lane::Mic } else { Lane::System }, start_ms: from + a, end_ms: from + b, who, text: s.text.trim().into() });
            }
        }
        journal.add(&Rec::Far { until_ms: to, bits: new.clone() }, true)?;
        bits.extend(new);
        from = to;
    }
    at(1.0);
    Ok(bits)
}

fn pack(s: &[f32]) -> Vec<u8> {
    flac::encode(SEG_RATE, &s.iter().map(|v| dsp::to_i16(*v)).collect::<Vec<_>>())
}

/// A few seconds of each of those who spoke most: the longest they said without stopping.
fn clips(bits: &[Bit], read: impl Fn(i64, i64) -> Vec<f32>) -> Vec<(String, Vec<u8>)> {
    let mut who: Vec<(usize, i64, &Bit)> = vec![];
    for b in bits.iter().filter(|b| b.who > 0) {
        let len = b.end_ms - b.start_ms;
        match who.iter_mut().find(|w| w.0 == b.who) {
            Some(w) => {
                w.1 += len;
                if len > w.2.end_ms - w.2.start_ms {
                    w.2 = b;
                }
            }
            None => who.push((b.who, len, b)),
        }
    }
    who.sort_by_key(|w| -w.1);
    who.iter().filter(|w| w.2.end_ms - w.2.start_ms >= CLIP_MS.0).take(CLIPS).map(|(n, _, b)| (format!("p{n}"), pack(&read(b.start_ms, b.end_ms.min(b.start_ms + CLIP_MS.1))))).collect()
}

/// As the meeting keeps them. `st`: what was recorded.
pub fn lines(st: &State, bits: &[Bit]) -> Vec<Line> {
    // One microphone in a room with several people: none of them is «Tú».
    let room = st.mic && !st.system && bits.iter().any(|b| b.who > 1);
    // The numbers go by who speaks first, without those who are the user.
    let mut order: Vec<usize> = vec![];
    bits.iter()
        .map(|b| {
            let lane = if room { Lane::System } else { b.lane };
            let speaker = (lane == Lane::System && b.who > 0).then(|| {
                let n = order.iter().position(|w| *w == b.who).unwrap_or_else(|| {
                    order.push(b.who);
                    order.len() - 1
                });
                speaker_label(n + 1)
            });
            Line { lane, start_ms: b.start_ms, end_ms: b.end_ms, text: b.text.clone(), speaker }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::{self, SEG_SAMPLES};

    /// A recording where each track sounds in some of its seconds.
    fn session(dir: &Path, secs: usize, mic: fn(usize) -> bool, sys: fn(usize) -> bool) -> State {
        let mut j = Journal::open(dir).unwrap();
        j.add(&Rec::Start { v: 1, created_ms: 0, mic: true, system: true, language: None, model: String::new(), meta: Default::default() }, false).unwrap();
        let rate = SEG_RATE as usize;
        for (n, first) in (0..secs * rate).step_by(SEG_SAMPLES).enumerate() {
            let frames = SEG_SAMPLES.min(secs * rate - first);
            let tone = |on: bool, i: usize| if on { ((i as f32 * 0.1).sin() * 8000.0) as i16 } else { 0 };
            let both: Vec<i16> = (first..first + frames).flat_map(|i| [tone(mic(i / rate), i), tone(sys(i / rate), i)]).collect();
            crate::wav::write_atomic(&journal::seg_path(dir, n as u32 + 1), 2, SEG_RATE, &both).unwrap();
            j.add(&Rec::Seg { n: n as u32 + 1, t0_ms: (first / rate * 1000) as i64, frames: frames as u32 }, false).unwrap();
        }
        journal::read(dir).unwrap()
    }

    fn said(start_ms: i64, end_ms: i64, who: &str) -> Said {
        Said { start_ms, end_ms, who: who.into(), text: format!("{who}.") }
    }

    #[test]
    fn it_is_cut_in_the_quiet_and_everyone_keeps_their_number() {
        let d = tempfile::tempdir().unwrap();
        // Quiet from 570 s to 575; the user speaks in the first ten seconds.
        let st = session(d.path(), 700, |s| s < 10, |s| (10..570).contains(&s) || s >= 575);
        let mut sent = vec![];
        let r = hear(d.path(), &st, |p: Piece| {
            sent.push((p.ms, p.voices.iter().map(|v| v.0.clone()).collect::<Vec<_>>()));
            if sent.len() == 2 { Err(std::io::Error::other("cut")) } else { Ok(vec![said(0, 9_000, "speaker_1"), said(20_000, 30_000, "speaker_2"), said(40_000, 41_000, "speaker_3"), said(1, 1, "nobody")]) }
        }, |_| {});
        assert!(r.is_err());
        assert!((570_000..575_000).contains(&sent[0].0), "{}", sent[0].0);
        assert_eq!(sent[1].1, ["p2", "p1"], "the third one said too little");

        // From where it was: only the second piece, where the labels are others.
        let st = journal::read(d.path()).unwrap();
        assert_eq!((st.far.len(), left_ms(&st)), (3, 700_000 - sent[0].0));
        let bits = hear(d.path(), &st, |p: Piece| Ok::<_, std::io::Error>(vec![said(10_000, 12_000, "speaker_1"), said(13_000, p.ms + 50, "p2")]), |_| {}).unwrap();
        assert_eq!(bits.iter().map(|b| (b.lane, b.who)).collect::<Vec<_>>(), [(Lane::Mic, 1), (Lane::System, 2), (Lane::System, 3), (Lane::System, 4), (Lane::System, 2)]);
        assert_eq!(bits[4].end_ms, 700_000);
        let st = journal::read(d.path()).unwrap();
        assert_eq!((left_ms(&st), &st.far), (0, &bits));
        let l = lines(&st, &bits);
        assert_eq!(l.iter().map(|l| l.speaker.clone()).collect::<Vec<_>>(), [None, Some(speaker_label(1)), Some(speaker_label(2)), Some(speaker_label(3)), Some(speaker_label(1))]);
    }

    #[test]
    fn silence_is_not_sent_and_a_room_has_no_you() {
        let d = tempfile::tempdir().unwrap();
        let st = session(d.path(), 20, |_| false, |_| false);
        assert!(hear(d.path(), &st, |_| -> Result<_, std::io::Error> { panic!("nobody spoke") }, |_| {}).unwrap().is_empty());
        let st = State { mic: true, ..Default::default() };
        let bit = |who| Bit { lane: Lane::Mic, start_ms: 0, end_ms: 9, who, text: "x".into() };
        assert_eq!(lines(&st, &[bit(1)])[0].speaker, None);
        assert_eq!(lines(&st, &[bit(1), bit(2)])[1].speaker, Some(speaker_label(2)));
    }
}
