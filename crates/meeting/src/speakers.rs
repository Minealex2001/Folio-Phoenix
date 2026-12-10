//! Who spoke on the system track, worked out when the recording stops (docs/INVESTIGACION_DIARIZACION.md):
//!
//! 1. the track is diarized in blocks of [`BLOCK_MS`] so memory stays bounded in long meetings; in each
//!    block, speakers with little speech join the most similar one, and the block's speakers join the
//!    meeting's by voice similarity ([`Voices`]);
//! 2. each system line takes the speaker of its turns; a line where the speaker changes (each side with at
//!    least [`MIN_PIECE_MS`]) is cut there, cutting in the pause when there is one ([`plan_line`]); the
//!    session transcribes the pieces again;
//! 3. names are «Hablante 1..N» in order of first appearance ([`label`]).
//!
//! The models (pyannote segmentation 3.0 + CAM++ through sherpa-onnx) are the worker binary's
//! [`Diarizer`]; everything here is plain logic.

use std::collections::HashMap;

use crate::proto::Line;

pub trait Diarizer: Send {
    /// Speech turns of 16 kHz mono audio: (start s, end s, speaker within this call). `progress` 0..=1.
    fn turns(&mut self, samples: &[f32], progress: &mut dyn FnMut(f32)) -> Result<Vec<(f32, f32, usize)>, String>;
    /// Voice embedding of some speech; `None` when it is too short.
    fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>>;
}

/// Loads the models, on the session's thread, only when they are needed.
pub type DiarLoader = Box<dyn FnOnce() -> Result<Box<dyn Diarizer>, String> + Send>;

/// About 20 minutes: 1.1–2 GB were measured for 43 minutes in one go.
pub const BLOCK_MS: i64 = 20 * 60_000;
/// Speakers of two blocks are the same person when their voices are at least this similar (cosine of
/// centroids of up to a minute of speech with CAM++: one person split in two measured 0.58–0.84 on real
/// call audio; different people up to 0.37 there, but 0.46–0.63 between Windows' female TTS voices).
pub const JOIN_COS: f32 = 0.5;
/// Two big speakers of one block this alike are one person.
pub const SAME_COS: f32 = 0.7;
/// A line is cut only where both sides have this much speech.
pub const MIN_PIECE_MS: i64 = 500;
const RATE: usize = 16_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    pub start_ms: i64,
    pub end_ms: i64,
    pub spk: usize,
}

/// A stretch of a line said by one speaker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub start_ms: i64,
    pub end_ms: i64,
    pub spk: usize,
}

fn cos(a: &[f32], b: &[f32]) -> f32 {
    let (d, na, nb) = a.iter().zip(b).fold((0.0, 0.0, 0.0), |(d, na, nb), (x, y)| (d + x * y, na + x * x, nb + y * y));
    d / (na * nb).sqrt().max(1e-9)
}

/// Speakers with less than `min_ms` of speech join the most similar big one (or the biggest when their
/// voice could not be measured), and big ones at least [`SAME_COS`] alike are one person (the clustering
/// runs at a low threshold so that similar voices stay apart). The target of each speaker.
pub fn merge_small(ms: &[i64], cents: &[Option<Vec<f32>>], min_ms: i64) -> Vec<usize> {
    let big: Vec<usize> = (0..ms.len()).filter(|&k| ms[k] >= min_ms && cents[k].is_some()).collect();
    let biggest = big.iter().copied().max_by_key(|&k| ms[k]);
    let c = |k: usize| cents[k].as_ref().unwrap();
    let mut rep: Vec<usize> = (0..ms.len()).collect();
    let find = |rep: &[usize], mut k: usize| {
        while rep[k] != k {
            k = rep[k];
        }
        k
    };
    let mut pairs: Vec<(f32, usize, usize)> = big.iter().flat_map(|&a| big.iter().filter(move |&&b| b > a).map(move |&b| (a, b))).map(|(a, b)| (cos(c(a), c(b)), a, b)).filter(|p| p.0 >= SAME_COS).collect();
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, a, b) in pairs {
        let (ra, rb) = (find(&rep, a), find(&rep, b));
        if ra != rb {
            let (keep, gone) = if ms[ra] >= ms[rb] { (ra, rb) } else { (rb, ra) };
            rep[gone] = keep;
        }
    }
    (0..ms.len())
        .map(|k| {
            let t = if big.is_empty() || big.contains(&k) {
                k
            } else {
                match &cents[k] {
                    Some(v) => *big.iter().max_by(|a, b| cos(v, c(**a)).total_cmp(&cos(v, c(**b)))).unwrap(),
                    None => biggest.unwrap(),
                }
            };
            find(&rep, t)
        })
        .collect()
}

/// The meeting's voices so far: a centroid weighted by speech time for each.
#[derive(Default)]
pub struct Voices {
    v: Vec<(Vec<f32>, f32)>,
}

impl Voices {
    /// Meeting speaker ids for one block's speakers (voice, speech ms). Best matches first, at most one
    /// block speaker per meeting speaker (the block already told them apart); the rest are new voices.
    pub fn join_block(&mut self, block: &[(Option<Vec<f32>>, i64)]) -> Vec<usize> {
        let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
        for (i, (c, _)) in block.iter().enumerate() {
            if let Some(c) = c {
                for (g, (gc, _)) in self.v.iter().enumerate() {
                    let s = cos(c, gc);
                    if s >= JOIN_COS {
                        pairs.push((s, i, g));
                    }
                }
            }
        }
        pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut ids: Vec<Option<usize>> = vec![None; block.len()];
        let mut used = vec![false; self.v.len()];
        for (_, i, g) in pairs {
            if ids[i].is_none() && !used[g] {
                ids[i] = Some(g);
                used[g] = true;
                let (c, ms) = (block[i].0.as_ref().unwrap(), block[i].1 as f32 / 1000.0);
                let (gc, w) = &mut self.v[g];
                gc.iter_mut().zip(c).for_each(|(a, b)| *a += b * ms);
                *w += ms;
            }
        }
        ids.iter()
            .enumerate()
            .map(|(i, id)| {
                id.unwrap_or_else(|| {
                    let (c, ms) = (&block[i].0, block[i].1 as f32 / 1000.0);
                    self.v.push((c.as_ref().map(|c| c.iter().map(|x| x * ms).collect()).unwrap_or_default(), ms));
                    self.v.len() - 1
                })
            })
            .collect()
    }
}

/// Diarize a track of `dur_ms`, read in blocks through `read(from_ms, to_ms)`.
pub fn diarize(d: &mut dyn Diarizer, dur_ms: i64, block_ms: i64, read: &mut dyn FnMut(i64, i64) -> Vec<f32>, progress: &mut dyn FnMut(f32)) -> Result<Vec<Turn>, String> {
    let n = ((dur_ms + block_ms - 1) / block_ms).max(1);
    // equal blocks: no short last block with too little speech to tell voices apart
    let len = dur_ms / n + 1;
    let mut voices = Voices::default();
    let mut out = Vec::new();
    for b in 0..n {
        let (t0, t1) = (b * len, ((b + 1) * len).min(dur_ms));
        let x = read(t0, t1);
        let raw = d.turns(&x, &mut |f| progress((b as f32 + f) / n as f32))?;
        let k = raw.iter().map(|t| t.2 + 1).max().unwrap_or(0);
        let cut = |s: f32, e: f32| &x[((s * RATE as f32) as usize).min(x.len())..((e * RATE as f32) as usize).min(x.len())];
        let ms: Vec<i64> = (0..k).map(|s| raw.iter().filter(|t| t.2 == s).map(|t| ((t.1 - t.0) * 1000.0) as i64).sum()).collect();
        let cents: Vec<Option<Vec<f32>>> = (0..k)
            .map(|s| {
                let mut a = Vec::new();
                for t in raw.iter().filter(|t| t.2 == s) {
                    if a.len() > 60 * RATE {
                        break;
                    }
                    a.extend_from_slice(cut(t.0, t.1));
                }
                d.embed(&a)
            })
            .collect();
        // ponytail: a floor of 5 % of the block (2–20 s), tuned on one real excerpt (3.5 min) and short TTS
        // calls; make it relative to the meeting's speakers if real calls keep splitting one person in two
        let target = merge_small(&ms, &cents, ((t1 - t0) / 20).clamp(2_000, 20_000));
        let keep: Vec<usize> = (0..k).filter(|&s| target[s] == s).collect();
        let block: Vec<(Option<Vec<f32>>, i64)> = keep.iter().map(|&s| (cents[s].clone(), (0..k).filter(|&o| target[o] == s).map(|o| ms[o]).sum())).collect();
        let ids = voices.join_block(&block);
        let global: Vec<usize> = (0..k).map(|s| ids[keep.iter().position(|&o| o == target[s]).unwrap()]).collect();
        out.extend(raw.iter().map(|t| Turn { start_ms: t0 + (t.0 * 1000.0) as i64, end_ms: t0 + (t.1 * 1000.0) as i64, spk: global[t.2] }));
    }
    out.sort_by_key(|t| t.start_ms);
    Ok(out)
}

/// How a system line is labelled: one piece (its speaker), or the pieces to cut it into where the speaker
/// changes. Overlapping turns keep the speaker who already had the floor; a stretch shorter than
/// [`MIN_PIECE_MS`] goes to its longer neighbour; a cut falls in the middle of the pause before the new
/// speaker when there is one. Empty only when `turns` is.
pub fn plan_line(start_ms: i64, end_ms: i64, turns: &[Turn]) -> Vec<Piece> {
    const F: i64 = 10;
    let near: Vec<&Turn> = turns.iter().filter(|t| t.end_ms > start_ms && t.start_ms < end_ms).collect();
    let nearest = || turns.iter().min_by_key(|t| (t.start_ms - end_ms).max(start_ms - t.end_ms).max(0)).map(|t| vec![Piece { start_ms, end_ms, spk: t.spk }]).unwrap_or_default();
    if near.is_empty() {
        return nearest();
    }
    let n = ((end_ms - start_ms) / F).max(1) as usize;
    let mut lab: Vec<Option<usize>> = vec![None; n];
    for i in 0..n {
        let t = start_ms + i as i64 * F + F / 2;
        let here: Vec<usize> = near.iter().filter(|x| x.start_ms <= t && t < x.end_ms).map(|x| x.spk).collect();
        let prev = if i > 0 { lab[i - 1] } else { None };
        lab[i] = if prev.is_some_and(|p| here.contains(&p)) { prev } else { here.first().copied() };
    }
    let Some(first) = lab.iter().flatten().next().copied() else { return vec![Piece { start_ms, end_ms, spk: near[0].spk }] };
    // runs (start frame, end frame, speaker) over the labels, pauses going to the speaker before them
    let mut runs: Vec<(usize, usize, usize)> = Vec::new();
    let mut cur = first;
    for (i, l) in lab.iter().enumerate() {
        cur = l.unwrap_or(cur);
        match runs.last_mut() {
            Some(r) if r.2 == cur => r.1 = i + 1,
            _ => runs.push((i, i + 1, cur)),
        }
    }
    let min = (MIN_PIECE_MS / F) as usize;
    while runs.len() > 1 {
        let Some(i) = (0..runs.len()).filter(|&i| runs[i].1 - runs[i].0 < min).min_by_key(|&i| runs[i].1 - runs[i].0) else { break };
        let into = match (i.checked_sub(1), runs.get(i + 1)) {
            (Some(p), Some(nx)) if nx.1 - nx.0 > runs[p].1 - runs[p].0 => i + 1,
            (Some(p), _) => p,
            _ => i + 1,
        };
        let (s, e) = (runs[i].0.min(runs[into].0), runs[i].1.max(runs[into].1));
        runs[into].0 = s;
        runs[into].1 = e;
        runs.remove(i);
        // neighbours that now say the same join
        let mut j = 1;
        while j < runs.len() {
            if runs[j].2 == runs[j - 1].2 {
                runs[j - 1].1 = runs[j].1;
                runs.remove(j);
            } else {
                j += 1;
            }
        }
    }
    let at = |f: usize| start_ms + f as i64 * F;
    let mut cuts = vec![start_ms];
    for w in runs.windows(2) {
        let b = w[1].0;
        let mut g = b;
        while g > w[0].0 && lab[g - 1].is_none() {
            g -= 1;
        }
        cuts.push(at((g + b) / 2));
    }
    cuts.push(end_ms);
    runs.iter().enumerate().map(|(i, r)| Piece { start_ms: cuts[i], end_ms: cuts[i + 1], spk: r.2 }).collect()
}

/// The final lines. `plans[i]` is [`plan_line`] for a system line, empty for the microphone's. A line of
/// several pieces becomes the pieces that have text in `texts` (keyed by piece start and end; when none
/// has, the line stays whole with the speaker of its longest piece). Speakers are named «Hablante N» in
/// order of first appearance. Sorted by time.
pub fn label(lines: Vec<Line>, plans: &[Vec<Piece>], texts: &HashMap<(i64, i64), String>) -> Vec<Line> {
    let mut out: Vec<(Line, Option<usize>)> = Vec::new();
    for (l, p) in lines.into_iter().zip(plans) {
        match p.len() {
            0 => out.push((l, None)),
            1 => out.push((l, Some(p[0].spk))),
            _ => {
                let parts: Vec<(Line, Option<usize>)> = p
                    .iter()
                    .filter_map(|pc| texts.get(&(pc.start_ms, pc.end_ms)).filter(|t| !t.is_empty()).map(|t| (Line { start_ms: pc.start_ms, end_ms: pc.end_ms, text: t.clone(), ..l.clone() }, Some(pc.spk))))
                    .collect();
                if parts.is_empty() {
                    let main = p.iter().max_by_key(|pc| pc.end_ms - pc.start_ms).unwrap().spk;
                    out.push((l, Some(main)));
                } else {
                    out.extend(parts);
                }
            }
        }
    }
    out.sort_by_key(|(l, _)| (l.start_ms, l.lane.index()));
    let mut order: Vec<usize> = Vec::new();
    out.into_iter()
        .map(|(mut l, s)| {
            if let Some(s) = s {
                let i = order.iter().position(|&o| o == s).unwrap_or_else(|| {
                    order.push(s);
                    order.len() - 1
                });
                l.speaker = Some(format!("Hablante {}", i + 1));
            }
            l
        })
        .collect()
}

#[cfg(test)]
pub mod testing {
    use super::*;

    /// A diarizer for tests: the "voice" is the loudness. Each 10 ms frame louder than 0.12 RMS is speaker
    /// 0, between 0.03 and 0.12 speaker 1 (numbered by first appearance within the call); the embedding is
    /// a one-hot of the louder or quieter voice.
    pub struct Loudness;

    fn voice(x: &[f32]) -> Option<usize> {
        let r = crate::dsp::rms(x);
        if r > 0.12 {
            Some(0)
        } else if r > 0.03 {
            Some(1)
        } else {
            None
        }
    }

    impl Diarizer for Loudness {
        fn turns(&mut self, x: &[f32], progress: &mut dyn FnMut(f32)) -> Result<Vec<(f32, f32, usize)>, String> {
            let mut out: Vec<(f32, f32, usize)> = Vec::new();
            let mut order = Vec::new();
            for (i, f) in x.chunks(160).enumerate() {
                let Some(v) = voice(f) else { continue };
                let k = order.iter().position(|&o| o == v).unwrap_or_else(|| {
                    order.push(v);
                    order.len() - 1
                });
                let (s, e) = (i as f32 * 0.01, (i + 1) as f32 * 0.01);
                match out.last_mut() {
                    Some(t) if t.2 == k && (t.1 - s).abs() < 0.001 => t.1 = e,
                    _ => out.push((s, e, k)),
                }
            }
            progress(1.0);
            Ok(out)
        }
        fn embed(&mut self, x: &[f32]) -> Option<Vec<f32>> {
            let v = voice(x)?;
            Some(if v == 0 { vec![1.0, 0.0] } else { vec![0.0, 1.0] })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::Lane;

    fn t(s: i64, e: i64, spk: usize) -> Turn {
        Turn { start_ms: s, end_ms: e, spk }
    }

    #[test]
    fn small_speakers_join_the_most_similar_big_one() {
        let c = |a: f32, b: f32| Some(vec![a, b]);
        let target = merge_small(&[60_000, 50_000, 3_000, 2_000], &[c(1., 0.), c(0., 1.), c(0.1, 0.9), None], 10_000);
        assert_eq!(target, vec![0, 1, 1, 0], "the small voice like speaker 1 joins it; an unmeasured one joins the biggest");
        assert_eq!(merge_small(&[3_000, 2_000], &[c(1., 0.), c(0., 1.)], 10_000), vec![0, 1], "nothing big: nothing merges");
        // two big ones with the same voice become the bigger one, and so do the small ones that joined either
        assert_eq!(merge_small(&[20_000, 60_000, 50_000, 2_000], &[c(1., 0.1), c(1., 0.), c(0., 1.), c(1., 0.2)], 10_000), vec![1, 1, 2, 1]);
    }

    #[test]
    fn blocks_join_by_voice_one_to_one_and_new_voices_are_added() {
        let mut v = Voices::default();
        assert_eq!(v.join_block(&[(Some(vec![1., 0., 0.]), 60_000), (Some(vec![0., 1., 0.]), 30_000)]), vec![0, 1]);
        // the next block lists them in the other order, plus a third voice; two block speakers never share one
        assert_eq!(v.join_block(&[(Some(vec![0.1, 1., 0.]), 10_000), (Some(vec![1., 0.1, 0.]), 10_000), (Some(vec![0., 0., 1.]), 10_000), (Some(vec![0.9, 0.2, 0.]), 5_000)]), vec![1, 0, 2, 3]);
    }

    #[test]
    fn blocks_of_a_long_track_keep_the_same_names() {
        // 3 blocks: speaker A (loud) then B (quiet) in the first, B then A in the others
        let seg = |amp: f32, ms: usize| (0..ms * 16).map(|i| (i as f32 * 0.09).sin() * amp).collect::<Vec<f32>>();
        let mut track = Vec::new();
        for (a, b) in [(0.4, 0.1), (0.1, 0.4), (0.1, 0.4)] {
            track.extend(seg(a, 15_000));
            track.extend(seg(b, 15_000));
        }
        let dur = (track.len() / 16) as i64;
        let mut seen = Vec::new();
        let turns = diarize(&mut testing::Loudness, dur, 30_000, &mut |a, b| track[(a * 16) as usize..(b * 16) as usize].to_vec(), &mut |f| seen.push(f)).unwrap();
        let at = |ms: i64| turns.iter().find(|t| t.start_ms <= ms && ms < t.end_ms).unwrap().spk;
        assert_eq!((at(5_000), at(20_000)), (0, 1));
        assert_eq!((at(35_000), at(50_000)), (1, 0), "block 2 starts with the quiet voice: it keeps its id");
        assert_eq!((at(65_000), at(80_000)), (1, 0));
        assert!(seen.windows(2).all(|w| w[0] <= w[1]) && *seen.last().unwrap() == 1.0);
    }

    #[test]
    fn a_line_is_cut_where_the_speaker_changes_in_the_pause() {
        let turns = [t(0, 2_000, 0), t(2_400, 5_000, 1)];
        assert_eq!(plan_line(100, 4_900, &turns), vec![Piece { start_ms: 100, end_ms: 2_200, spk: 0 }, Piece { start_ms: 2_200, end_ms: 4_900, spk: 1 }]);
        // a 300 ms interjection inside someone's line does not cut it
        let turns = [t(0, 2_000, 0), t(2_000, 2_300, 1), t(2_300, 4_000, 0)];
        assert_eq!(plan_line(0, 4_000, &turns), vec![Piece { start_ms: 0, end_ms: 4_000, spk: 0 }]);
        // overlap: the one who had the floor keeps it until they stop
        let turns = [t(0, 3_000, 0), t(2_500, 5_000, 1)];
        assert_eq!(plan_line(0, 5_000, &turns).iter().map(|p| (p.start_ms, p.spk)).collect::<Vec<_>>(), vec![(0, 0), (3_000, 1)]);
        // less than 0.5 s of the second speaker at the end: one piece
        assert_eq!(plan_line(0, 2_400, &[t(0, 2_000, 0), t(2_000, 2_400, 1)]).len(), 1);
        // no turn inside the line: the nearest speaker
        assert_eq!(plan_line(10_000, 11_000, &[t(0, 2_000, 0), t(12_000, 13_000, 1)]), vec![Piece { start_ms: 10_000, end_ms: 11_000, spk: 1 }]);
        assert!(plan_line(0, 1_000, &[]).is_empty());
    }

    #[test]
    fn names_follow_first_appearance_and_mixed_lines_become_their_pieces() {
        let l = |lane, s, e, t: &str| Line { lane, start_ms: s, end_ms: e, text: t.into(), speaker: None };
        let lines = vec![l(Lane::System, 0, 3_000, "ab"), l(Lane::Mic, 3_500, 4_000, "yo"), l(Lane::System, 5_000, 6_000, "c"), l(Lane::System, 7_000, 8_000, "d")];
        let p = |s, e, spk| Piece { start_ms: s, end_ms: e, spk };
        let plans = vec![vec![p(0, 1_500, 7), p(1_500, 3_000, 3)], vec![], vec![p(5_000, 6_000, 3)], vec![p(7_000, 7_400, 3), p(7_400, 8_000, 7)]];
        let texts: HashMap<(i64, i64), String> = [((0, 1_500), "a".to_string()), ((1_500, 3_000), "b".to_string()), ((7_000, 7_400), String::new())].into();
        let out = label(lines, &plans, &texts);
        let got: Vec<(i64, &str, &str)> = out.iter().map(|l| (l.start_ms, l.who(), l.text.as_str())).collect();
        assert_eq!(got, vec![(0, "Hablante 1", "a"), (1_500, "Hablante 2", "b"), (3_500, "Tú", "yo"), (5_000, "Hablante 2", "c"), (7_000, "Hablante 1", "d")]);
    }
}
