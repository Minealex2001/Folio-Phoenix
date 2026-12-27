//! Who spoke on the system track, worked out when the recording stops (docs/INVESTIGACION_DIARIZACION.md):
//!
//! 1. the track is segmented in blocks of [`BLOCK_MS`] so memory stays bounded in long meetings, each
//!    block's voice groups get a voice print, and all the prints of the meeting are grouped together
//!    ([`cluster`]: average linkage, then the small-speaker rule, with an optional expected count);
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
    /// `true` for an engine that separates a whole recording by itself (its own clustering over all of
    /// it, one speaker at a time, as pyannote community-1): [`separate`] hands it the track in passes of
    /// up to [`WHOLE_MS`] and keeps its turns as they are. `false`: the block flow ([`groups`] + [`cluster`]).
    fn whole(&self) -> bool {
        false
    }
    /// After [`Diarizer::turns`] on a whole engine: each speaker's voice print, by speaker id (to join
    /// passes and for «Voces conocidas»).
    fn prints(&mut self) -> Vec<Option<Vec<f32>>> {
        Vec::new()
    }
    /// Stable id of the model that makes this engine's prints (`VoicePrint::model`): prints of different
    /// models never compare. Never a path.
    fn model(&self) -> &'static str {
        MODEL_CAMPP
    }
    /// The engine to use instead when this one fails (the block-based one), at most once.
    fn fallback(&mut self) -> Option<Box<dyn Diarizer>> {
        None
    }
    /// Something the log should know about how the engine was loaded (e.g. why the preferred one was
    /// not), taken once. Numbers and error texts only, never audio or names.
    fn take_note(&mut self) -> Option<String> {
        None
    }
}

/// [`Diarizer::model`] of the block engine (sherpa-onnx CAM++ VoxCeleb, 192 values).
pub const MODEL_CAMPP: &str = "campp";
/// [`Diarizer::model`] of pyannote community-1 (WeSpeaker ResNet34, 256 values).
pub const MODEL_WESPEAKER: &str = "wespeaker-resnet34";

/// A whole engine gets the track in passes of at most this long (about 2 h): its clustering compares
/// every voice slice with every other, so memory grows with the square of the length. Passes are joined
/// by their speakers' prints ([`STITCH`]).
pub const WHOLE_MS: i64 = 120 * 60_000;
/// Two speakers of different passes of a whole engine are one person at this cosine of their prints.
pub const STITCH: f32 = 0.6;

/// Loads the models, on the session's thread, only when they are needed.
pub type DiarLoader = Box<dyn FnOnce() -> Result<Box<dyn Diarizer>, String> + Send>;

/// About 20 minutes: 1.1–2 GB were measured for 43 minutes in one go.
pub const BLOCK_MS: i64 = 20 * 60_000;
/// A line is cut only where both sides have this much speech.
pub const MIN_PIECE_MS: i64 = 500;
const RATE: usize = 16_000;
/// Speech used for one voice print (CAM++ is stable well before this).
const PRINT_MS: i64 = 60_000;

/// How the meeting's voices are grouped. `Default` is what Folio uses, tuned with
/// `examples/diarbench.rs` on synthetic calls (docs/INVESTIGACION_DIARIZACION.md, «Banco de pruebas»).
/// Similarities are cosines of CAM++ voice prints; on real call audio one person measured 0.58–0.84
/// against themselves and different people up to 0.37 (0.46–0.63 between Windows' female TTS voices,
/// up to 0.76 between voices of one multi-speaker Piper model). The thresholds sit low for real calls;
/// the block margin keeps very alike voices apart where the segmentation already separated them.
#[derive(Clone, Debug, PartialEq)]
pub struct Tuning {
    /// Two groups of speech are one person when their voices are at least this alike (average over
    /// their pieces, weighted by speech).
    pub join: f32,
    /// With an expected number of speakers: while there are more speakers than that, groups this alike
    /// still join...
    pub join_over: f32,
    /// ...and once there are that many or fewer, groups this alike. The same as `join` by default: a
    /// stricter bar measured worse (the pieces it leaves apart fall to the small-speaker rule).
    pub join_under: f32,
    /// A speaker with less speech than this is "small": it joins the most similar bigger one if they
    /// are at least [`Tuning::small_join`] alike...
    pub small_ms: i64,
    pub small_join: f32,
    /// ...otherwise it stays a speaker of its own if it has this much speech; less, and it joins the
    /// most similar one anyway (a stray voice print of a few seconds is not a person). In short
    /// recordings both floors shrink: `small_ms` to a tenth of the speech, `keep_ms` to a twentieth
    /// (at least 2 s).
    pub keep_ms: i64,
    /// Added to the threshold when the two have speech in the same block: the segmentation, which
    /// compares many short windows, already told them apart there.
    pub block_margin: f32,
    /// The same for a small speaker joining a bigger one.
    pub small_block_margin: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Tuning { join: 0.55, join_over: 0.42, join_under: 0.55, small_ms: 60_000, small_join: 0.45, keep_ms: 15_000, block_margin: 0.15, small_block_margin: 0.1 }
    }
}

impl Tuning {
    /// `name=value,...` over the defaults (the bench's `DIAR_TUNE`; unknown names are an error).
    pub fn parse(spec: &str) -> Result<Tuning, String> {
        let mut t = Tuning::default();
        for kv in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let (k, v) = kv.split_once('=').ok_or(format!("missing '=': {kv}"))?;
            let f: f64 = v.trim().parse().map_err(|_| format!("not a number: {kv}"))?;
            match k.trim() {
                "join" => t.join = f as f32,
                "join_over" => t.join_over = f as f32,
                "join_under" => t.join_under = f as f32,
                "small_ms" => t.small_ms = f as i64,
                "small_join" => t.small_join = f as f32,
                "keep_ms" => t.keep_ms = f as i64,
                "block_margin" => t.block_margin = f as f32,
                "small_block_margin" => t.small_block_margin = f as f32,
                _ => return Err(format!("ajuste desconocido: {k}")),
            }
        }
        Ok(t)
    }
}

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

/// What the grouping did, for the worker's log: numbers only (never audio, text or names), so that
/// real calls can be judged later without hearing them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// The engine's [`Diarizer::model`] (which engine ran: the fallback shows here).
    pub engine: &'static str,
    pub blocks: usize,
    /// The voice groups the blocks found (before grouping them across the meeting).
    pub groups: usize,
    pub speakers: usize,
    pub expected: Option<usize>,
    /// Small speakers that joined a similar one, kept their own name, or were stray prints.
    pub small_joined: usize,
    pub small_kept: usize,
    pub stray: usize,
    /// The most alike two final speakers are (high: maybe one person split), and the least alike
    /// groups that were joined (low: maybe two people merged).
    pub closest_apart: Option<f32>,
    pub loosest_join: Option<f32>,
}

impl std::fmt::Display for Stats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let c = |v: Option<f32>| v.map_or("-".to_string(), |v| format!("{v:.2}"));
        write!(
            f,
            "engine {} · blocks {} · groups {} → speakers {} (expected {}) · small: {} joined, {} kept, {} stray · max similarity between speakers {} · loosest join {}",
            if self.engine.is_empty() { "-" } else { self.engine },
            self.blocks,
            self.groups,
            self.speakers,
            self.expected.map_or("-".to_string(), |k| k.to_string()),
            self.small_joined,
            self.small_kept,
            self.stray,
            c(self.closest_apart),
            c(self.loosest_join)
        )
    }
}

fn cos(a: &[f32], b: &[f32]) -> f32 {
    let (d, na, nb) = a.iter().zip(b).fold((0.0, 0.0, 0.0), |(d, na, nb), (x, y)| (d + x * y, na + x * x, nb + y * y));
    d / (na * nb).sqrt().max(1e-9)
}

/// Groups voice groups (speech ms, voice print) into the meeting's speakers: average-linkage
/// clustering over all of them at once (so one person cut in two by a block, or across blocks, joins
/// again), then the small-speaker rule. `expected` is a soft prior (see [`Tuning`]): it moves the
/// threshold, it never forces a count. Groups without a print get `None` (the caller places them).
/// Speaker ids are 0..n in no particular order.
pub fn cluster(items: &[(usize, i64, Option<Vec<f32>>)], expected: Option<usize>, t: &Tuning, stats: &mut Stats) -> Vec<Option<usize>> {
    let ids: Vec<usize> = (0..items.len()).filter(|&i| items[i].2.is_some()).collect();
    let n = ids.len();
    let v = |i: usize| items[ids[i]].2.as_deref().unwrap();
    // a print of more speech counts more, up to what a print holds
    let w: Vec<f64> = ids.iter().map(|&i| items[i].1.clamp(1, PRINT_MS) as f64).collect();
    let sim: Vec<Vec<f64>> = (0..n).map(|a| (0..n).map(|b| cos(v(a), v(b)) as f64).collect()).collect();
    let mut groups: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
    let ms = |g: &[usize]| g.iter().map(|&i| items[ids[i]].1).sum::<i64>();
    // the segmentation already told apart the voices of one block: joining across it needs more
    let shared = |a: &[usize], b: &[usize]| a.iter().any(|&x| b.iter().any(|&y| items[ids[x]].0 == items[ids[y]].0));
    let extra = |a: &[usize], b: &[usize]| if shared(a, b) { t.block_margin } else { 0.0 };
    let link = |a: &[usize], b: &[usize]| {
        let (mut s, mut ws) = (0.0, 0.0);
        for &x in a {
            for &y in b {
                s += w[x] * w[y] * sim[x][y];
                ws += w[x] * w[y];
            }
        }
        (s / ws.max(1e-9)) as f32
    };
    // in a short recording "small" and "enough to keep" shrink with it (a few seconds can be a person)
    let total: i64 = items.iter().map(|i| i.1).sum();
    let small_ms = t.small_ms.min(total / 10);
    let keep_ms = t.keep_ms.min((total / 20).max(2_000));
    let mut loosest: Option<f32> = None;
    // 1. average linkage over every group (the pieces of a quiet person can gather into a speaker)
    loop {
        let big: Vec<usize> = (0..groups.len()).filter(|&g| ms(&groups[g]) >= small_ms).collect();
        let limit = match expected {
            Some(k) if big.len() > k => t.join_over,
            Some(_) => t.join_under,
            None => t.join,
        };
        // the pair most over its threshold
        let mut best: Option<(f32, f32, usize, usize)> = None;
        for (x, a) in groups.iter().enumerate() {
            for (y, b) in groups.iter().enumerate().skip(x + 1) {
                let s = link(a, b);
                let over = s - limit - extra(a, b);
                if best.is_none_or(|bb| over > bb.0) {
                    best = Some((over, s, x, y));
                }
            }
        }
        let Some((over, s, x, y)) = best else { break };
        if over < 0.0 {
            break;
        }
        loosest = Some(loosest.map_or(s, |l: f32| l.min(s)));
        let b = groups.remove(y);
        groups[x].extend(b);
    }
    // 2. small speakers: join a similar bigger one; keep their name with enough speech; else stray
    let mut order: Vec<usize> = (0..groups.len()).collect();
    order.sort_by_key(|&g| std::cmp::Reverse(ms(&groups[g])));
    let mut target: Vec<usize> = (0..groups.len()).collect();
    let mut kept: Vec<usize> = Vec::new();
    for &g in &order {
        let m = ms(&groups[g]);
        if m >= small_ms || kept.is_empty() {
            kept.push(g);
            continue;
        }
        let near = kept.iter().map(|&k| (link(&groups[g], &groups[k]), k)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        let margin = if shared(&groups[g], &groups[near.1]) { t.small_block_margin } else { 0.0 };
        if near.0 >= t.small_join + margin {
            target[g] = near.1;
            stats.small_joined += 1;
            loosest = Some(loosest.map_or(near.0, |l: f32| l.min(near.0)));
        } else if m >= keep_ms {
            kept.push(g);
            stats.small_kept += 1;
        } else {
            target[g] = near.1;
            stats.stray += 1;
        }
    }
    let mut closest: Option<f32> = None;
    for (i, &a) in kept.iter().enumerate() {
        for &b in &kept[i + 1..] {
            let s = link(&groups[a], &groups[b]);
            closest = Some(closest.map_or(s, |c: f32| c.max(s)));
        }
    }
    stats.speakers = kept.len();
    stats.expected = expected;
    stats.closest_apart = closest;
    stats.loosest_join = loosest;
    let mut out = vec![None; items.len()];
    for (g, members) in groups.iter().enumerate() {
        let id = kept.iter().position(|&k| k == target[g]).unwrap();
        for &i in members {
            out[ids[i]] = Some(id);
        }
    }
    out
}

/// One voice group of one block, as the segmentation found it.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub block: usize,
    /// Its turns, in meeting time (ms).
    pub turns: Vec<(i64, i64)>,
    pub ms: i64,
    /// Voice print of up to a minute of its speech; `None` when too short to measure.
    pub print: Option<Vec<f32>>,
}

/// The voice groups of a track of `dur_ms`, read in blocks through `read(from_ms, to_ms)`: each block
/// is segmented on its own (memory stays bounded in long meetings) and each of its groups printed.
/// Also the number of blocks.
pub fn groups(d: &mut dyn Diarizer, dur_ms: i64, block_ms: i64, read: &mut dyn FnMut(i64, i64) -> Vec<f32>, progress: &mut dyn FnMut(f32)) -> Result<(Vec<Group>, usize), String> {
    let n = ((dur_ms + block_ms - 1) / block_ms).max(1);
    // equal blocks: no short last block with too little speech to tell voices apart
    let len = dur_ms / n + 1;
    let mut out = Vec::new();
    for b in 0..n {
        let (t0, t1) = (b * len, ((b + 1) * len).min(dur_ms));
        let x = read(t0, t1);
        let raw = d.turns(&x, &mut |f| progress((b as f32 + f) / n as f32))?;
        let k = raw.iter().map(|t| t.2 + 1).max().unwrap_or(0);
        let cut = |s: f32, e: f32| &x[((s * RATE as f32) as usize).min(x.len())..((e * RATE as f32) as usize).min(x.len())];
        for s in 0..k {
            let mine: Vec<&(f32, f32, usize)> = raw.iter().filter(|t| t.2 == s).collect();
            let mut a = Vec::new();
            for t in &mine {
                if a.len() as i64 > PRINT_MS * RATE as i64 / 1000 {
                    break;
                }
                a.extend_from_slice(cut(t.0, t.1));
            }
            out.push(Group {
                block: b as usize,
                turns: mine.iter().map(|t| (t0 + (t.0 * 1000.0) as i64, t0 + (t.1 * 1000.0) as i64)).collect(),
                ms: mine.iter().map(|t| ((t.1 - t.0) * 1000.0) as i64).sum(),
                print: d.embed(&a),
            });
        }
    }
    Ok((out, n as usize))
}

/// The result of [`separate`]: turns (speaker ids 0..n) and each speaker's voice print, by id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Separated {
    pub turns: Vec<Turn>,
    pub stats: Stats,
    /// L2-normalised; `None` for a speaker too short to measure.
    pub prints: Vec<Option<Vec<f32>>>,
    /// [`Diarizer::model`] of the engine that made them.
    pub model: &'static str,
}

/// [`separate`] without the prints (the benches).
pub fn diarize(d: &mut dyn Diarizer, dur_ms: i64, block_ms: i64, expected: Option<usize>, t: &Tuning, read: &mut dyn FnMut(i64, i64) -> Vec<f32>, progress: &mut dyn FnMut(f32)) -> Result<(Vec<Turn>, Stats), String> {
    separate(d, dur_ms, block_ms, expected, t, read, progress).map(|s| (s.turns, s.stats))
}

/// Diarize a track of `dur_ms`. A whole engine ([`Diarizer::whole`]) gets it in passes of up to
/// [`WHOLE_MS`] ([`separate_whole`]); otherwise [`groups`] in blocks of `block_ms`, then all the prints of
/// the meeting grouped together ([`cluster`]). `expected`: how many people should be speaking on this
/// track (the event's attendees minus the owner, who is on the microphone), a hint, not a rule (the
/// whole engine has no such knob: it only goes to the log).
pub fn separate(d: &mut dyn Diarizer, dur_ms: i64, block_ms: i64, expected: Option<usize>, t: &Tuning, read: &mut dyn FnMut(i64, i64) -> Vec<f32>, progress: &mut dyn FnMut(f32)) -> Result<Separated, String> {
    if d.whole() {
        let mut s = separate_whole(d, dur_ms, WHOLE_MS, read, progress)?;
        s.stats.expected = expected;
        return Ok(s);
    }
    let (gs, blocks) = groups(d, dur_ms, block_ms, read, progress)?;
    let items: Vec<(usize, i64, Option<Vec<f32>>)> = gs.iter().map(|g| (g.block, g.ms, g.print.clone())).collect();
    let mut stats = Stats { engine: d.model(), blocks, groups: gs.len(), ..Default::default() };
    let ids = cluster(&items, expected, t, &mut stats);
    // a group without a voice print (too little speech) goes to its block's main speaker
    let main_of = |b: usize| {
        let mut per: HashMap<usize, i64> = HashMap::new();
        for (g, id) in gs.iter().zip(&ids) {
            if let (Some(id), true) = (id, g.block == b) {
                *per.entry(*id).or_default() += g.ms;
            }
        }
        per.into_iter().max_by_key(|p| (p.1, std::cmp::Reverse(p.0))).map(|p| p.0)
    };
    let any = ids.iter().flatten().next().copied().unwrap_or(0);
    let mut out: Vec<Turn> = gs.iter().zip(&ids).flat_map(|(g, id)| {
        let spk = id.or_else(|| main_of(g.block)).unwrap_or(any);
        g.turns.iter().map(move |&(s, e)| Turn { start_ms: s, end_ms: e, spk })
    }).collect();
    out.sort_by_key(|t| t.start_ms);
    // each speaker's print: the groups' prints averaged by speech (CAM++ prints are compared by cosine)
    let n = out.iter().map(|t| t.spk + 1).max().unwrap_or(0);
    let mut sums: Vec<Option<(Vec<f32>, f32)>> = vec![None; n];
    for (g, id) in gs.iter().zip(&ids) {
        if let (Some(id), Some(p)) = (id, &g.print) {
            let w = g.ms.clamp(1, PRINT_MS) as f32;
            let p = normalized(p);
            match &mut sums[*id] {
                Some((v, ws)) => {
                    v.iter_mut().zip(&p).for_each(|(a, b)| *a += b * w);
                    *ws += w;
                }
                slot => *slot = Some((p.iter().map(|x| x * w).collect(), w)),
            }
        }
    }
    let prints = sums.into_iter().map(|s| s.map(|(v, _)| normalized(&v))).collect();
    Ok(Separated { turns: out, stats, prints, model: d.model() })
}

fn normalized(v: &[f32]) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    v.iter().map(|x| x / n).collect()
}

/// A whole engine over a track of `dur_ms`, in equal passes of at most `pass_ms` (one, for meetings up to
/// two hours). Each pass's speakers join the meeting's speaker with the most alike print (cosine ≥
/// [`STITCH`], each meeting speaker at most once per pass: the engine already told a pass's voices
/// apart); the rest are new speakers. Turns as the engine gave them (one speaker at a time).
pub fn separate_whole(d: &mut dyn Diarizer, dur_ms: i64, pass_ms: i64, read: &mut dyn FnMut(i64, i64) -> Vec<f32>, progress: &mut dyn FnMut(f32)) -> Result<Separated, String> {
    let n = ((dur_ms + pass_ms - 1) / pass_ms).max(1);
    let len = dur_ms / n + 1;
    // meeting speakers: print sum (weighted by speech) and speech
    let mut voices: Vec<(Option<Vec<f32>>, i64)> = Vec::new();
    let mut out: Vec<Turn> = Vec::new();
    let mut groups = 0;
    let mut loosest: Option<f32> = None;
    for b in 0..n {
        let (t0, t1) = (b * len, ((b + 1) * len).min(dur_ms));
        let x = read(t0, t1);
        let raw = d.turns(&x, &mut |f| progress((b as f32 + f) / n as f32))?;
        drop(x);
        let prints = d.prints();
        let k = raw.iter().map(|t| t.2 + 1).max().unwrap_or(0);
        groups += k;
        let ms: Vec<i64> = (0..k).map(|s| raw.iter().filter(|t| t.2 == s).map(|t| ((t.1 - t.0) * 1000.0) as i64).sum()).collect();
        let print = |s: usize| prints.get(s).cloned().flatten().map(|p| normalized(&p));
        // best pairs first, one to one
        let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
        for s in 0..k {
            if let Some(p) = print(s) {
                for (g, (v, _)) in voices.iter().enumerate() {
                    if let Some(v) = v {
                        let c = cos(&p, v);
                        if c >= STITCH {
                            pairs.push((c, s, g));
                        }
                    }
                }
            }
        }
        pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut to: Vec<Option<usize>> = vec![None; k];
        let mut used = vec![false; voices.len()];
        for (c, s, g) in pairs {
            if to[s].is_none() && !used[g] {
                to[s] = Some(g);
                used[g] = true;
                loosest = Some(loosest.map_or(c, |l: f32| l.min(c)));
            }
        }
        for s in 0..k {
            let w = ms[s].max(1) as f32;
            let g = match to[s] {
                Some(g) => g,
                None => {
                    voices.push((None, 0));
                    voices.len() - 1
                }
            };
            if let Some(p) = print(s) {
                let v = voices[g].0.get_or_insert_with(|| vec![0.0; p.len()]);
                v.iter_mut().zip(&p).for_each(|(a, b)| *a += b * w);
            }
            voices[g].1 += ms[s];
            to[s] = Some(g);
        }
        out.extend(raw.iter().map(|t| Turn { start_ms: t0 + (t.0 * 1000.0) as i64, end_ms: t0 + (t.1 * 1000.0) as i64, spk: to[t.2].unwrap() }));
    }
    out.sort_by_key(|t| t.start_ms);
    let mut closest: Option<f32> = None;
    for (i, a) in voices.iter().enumerate() {
        for b in &voices[i + 1..] {
            if let (Some(a), Some(b)) = (&a.0, &b.0) {
                let c = cos(a, b);
                closest = Some(closest.map_or(c, |x: f32| x.max(c)));
            }
        }
    }
    let stats = Stats { engine: d.model(), blocks: n as usize, groups, speakers: voices.len(), closest_apart: closest, loosest_join: loosest, ..Default::default() };
    let prints = voices.into_iter().map(|(v, _)| v.map(|v| normalized(&v))).collect();
    Ok(Separated { turns: out, stats, prints, model: d.model() })
}

/// About 5 s where only `spk` talks, for «Escuchar»: the middle of its longest stretch with nobody else
/// (at least 2 s). `None` when it never talks alone that long.
pub fn clean_sample(turns: &[Turn], spk: usize) -> Option<(i64, i64)> {
    const WANT: i64 = 5_000;
    const MIN: i64 = 2_000;
    let mut best: Option<(i64, i64)> = None;
    for t in turns.iter().filter(|t| t.spk == spk) {
        // this turn minus every other speaker's turns
        let mut free = vec![(t.start_ms, t.end_ms)];
        for o in turns.iter().filter(|o| o.spk != spk && o.end_ms > t.start_ms && o.start_ms < t.end_ms) {
            free = free.into_iter().flat_map(|(a, b)| [(a, b.min(o.start_ms)), (a.max(o.end_ms), b)]).filter(|(a, b)| b > a).collect();
        }
        for (a, b) in free {
            if b - a >= MIN && best.is_none_or(|(x, y)| b - a > y - x) {
                best = Some((a, b));
            }
        }
    }
    best.map(|(a, b)| {
        let mid = (a + b) / 2;
        let half = WANT.min(b - a) / 2;
        (mid - half, mid + half)
    })
}

/// «Voces conocidas»: one print per «Hablante N» that made it onto the lines (`names`: speaker id → its
/// label, from [`label_named`]), with how much it spoke and a clean sample.
pub fn voices(sep: &Separated, names: &[(usize, String)]) -> Vec<crate::proto::VoicePrint> {
    names
        .iter()
        .filter_map(|(id, name)| {
            let vector = sep.prints.get(*id)?.clone()?;
            Some(crate::proto::VoicePrint {
                speaker: name.clone(),
                model: sep.model.to_string(),
                vector,
                speech_ms: sep.turns.iter().filter(|t| t.spk == *id).map(|t| t.end_ms - t.start_ms).sum(),
                sample: clean_sample(&sep.turns, *id),
            })
        })
        .collect()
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
    label_named(lines, plans, texts).0
}

/// [`label`], and which speaker id got which name (in order of first appearance).
pub fn label_named(lines: Vec<Line>, plans: &[Vec<Piece>], texts: &HashMap<(i64, i64), String>) -> (Vec<Line>, Vec<(usize, String)>) {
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
    let lines = out
        .into_iter()
        .map(|(mut l, s)| {
            if let Some(s) = s {
                let i = order.iter().position(|&o| o == s).unwrap_or_else(|| {
                    order.push(s);
                    order.len() - 1
                });
                l.speaker = Some(crate::proto::speaker_label(i + 1));
            }
            l
        })
        .collect();
    let names = order.iter().enumerate().map(|(i, &s)| (s, crate::proto::speaker_label(i + 1))).collect();
    (lines, names)
}

#[cfg(any(test, feature = "fake-voices"))]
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

    /// [`Loudness`] as a whole engine (as community-1): the same turns, and as prints a one-hot of the
    /// loud or quiet voice, scaled (a whole engine's prints need not be normalised).
    pub struct LoudnessWhole {
        prints: Vec<Option<Vec<f32>>>,
        pub fail: bool,
    }

    impl LoudnessWhole {
        pub fn new(fail: bool) -> Self {
            LoudnessWhole { prints: Vec::new(), fail }
        }
    }

    pub const MODEL_TEST: &str = "test-whole";

    impl Diarizer for LoudnessWhole {
        fn turns(&mut self, x: &[f32], progress: &mut dyn FnMut(f32)) -> Result<Vec<(f32, f32, usize)>, String> {
            if self.fail {
                return Err("broken on purpose".into());
            }
            let t = Loudness.turns(x, progress)?;
            let k = t.iter().map(|t| t.2 + 1).max().unwrap_or(0);
            self.prints = (0..k)
                .map(|s| {
                    let (a, b) = t.iter().find(|t| t.2 == s).map(|t| (t.0, t.1)).unwrap();
                    let v = voice(&x[((a * 16_000.0) as usize).min(x.len())..((b * 16_000.0) as usize).min(x.len())]).unwrap();
                    Some(if v == 0 { vec![3.0, 0.0] } else { vec![0.0, 2.0] })
                })
                .collect();
            Ok(t)
        }
        fn embed(&mut self, _: &[f32]) -> Option<Vec<f32>> {
            None
        }
        fn whole(&self) -> bool {
            true
        }
        fn prints(&mut self) -> Vec<Option<Vec<f32>>> {
            std::mem::take(&mut self.prints)
        }
        fn model(&self) -> &'static str {
            MODEL_TEST
        }
        fn fallback(&mut self) -> Option<Box<dyn Diarizer>> {
            Some(Box::new(Loudness))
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

    /// A unit print at `deg` degrees: cos between two prints is cos of the angle between them.
    fn at(deg: f32) -> Option<Vec<f32>> {
        let r = deg.to_radians();
        Some(vec![r.cos(), r.sin()])
    }

    fn run(items: &[(i64, Option<Vec<f32>>)], expected: Option<usize>, t: &Tuning) -> (Vec<Option<usize>>, Stats) {
        let mut st = Stats::default();
        // each group in a block of its own (no block margin)
        let items: Vec<(usize, i64, Option<Vec<f32>>)> = items.iter().enumerate().map(|(b, (ms, p))| (b, *ms, p.clone())).collect();
        let ids = cluster(&items, expected, t, &mut st);
        (ids, st)
    }

    #[test]
    fn one_person_cut_in_pieces_joins_again_across_blocks() {
        // block 1: A and B; block 2 over-segments A into two groups (cos 0.94 / 0.91 to A) plus B
        let items = vec![(300_000, at(0.)), (300_000, at(90.)), (120_000, at(20.)), (100_000, at(-25.)), (200_000, at(88.))];
        let (ids, st) = run(&items, None, &Tuning::default());
        assert_eq!(ids[0], ids[2]);
        assert_eq!(ids[0], ids[3], "two groups of one block can be the same person (the old one-to-one matching split them)");
        assert_eq!(ids[1], ids[4]);
        assert_ne!(ids[0], ids[1]);
        assert_eq!(st.speakers, 2);
        assert!(st.closest_apart.unwrap() < 0.3 && st.loosest_join.unwrap() > 0.75, "{st:?}");
    }

    #[test]
    fn small_speakers_join_only_who_they_resemble() {
        let t = Tuning::default();
        let e = |w: [f32; 5]| Some(w.to_vec());
        // A, B big; q1 40 s unlike anyone: a quiet person, kept; q2 5 s unlike anyone (0.2 with A): a stray
        // print, to the most similar; q3 30 s, 0.5 with B (>= small_join, < join): joins B
        let items = vec![(600_000, e([1., 0., 0., 0., 0.])), (500_000, e([0., 1., 0., 0., 0.])), (40_000, e([0., 0., 1., 0., 0.])), (5_000, e([0.2, 0., 0., 0.98, 0.])), (30_000, e([0., 0.5, 0., 0., 0.866])), (2_000, None)];
        let (ids, st) = run(&items, None, &t);
        let all: std::collections::BTreeSet<usize> = ids.iter().flatten().copied().collect();
        assert_eq!(all.len(), 3, "{ids:?}");
        assert!(ids[2] != ids[0] && ids[2] != ids[1], "the quiet person keeps a name of their own");
        assert_eq!(ids[3], ids[0], "a stray 5 s print goes to the most similar speaker");
        assert_eq!(ids[4], ids[1]);
        assert_eq!(ids[5], None, "no print: the caller places it");
        assert_eq!((st.small_joined, st.small_kept, st.stray, st.speakers), (1, 1, 1, 3));
    }

    #[test]
    fn the_expected_count_is_a_hint_not_a_rule() {
        let t = Tuning::default();
        // three big groups: A, A' (cos 0.5 with A: between join_over and join), B far from both
        let items = vec![(300_000, at(0.)), (300_000, at(60.)), (300_000, at(150.))];
        let count = |k| run(&items, k, &t).1.speakers;
        assert_eq!(count(None), 3, "0.5 is below `join`: apart without a hint");
        assert_eq!(count(Some(2)), 2, "two expected: the doubtful pair joins");
        assert_eq!(count(Some(4)), 3, "more expected than voices: nothing is invented");
        assert_eq!(count(Some(1)), 2, "one expected: B is clearly someone else and stays apart");
        // with as many speakers as expected, only groups alike enough without a hint still join
        let items = vec![(300_000, at(0.)), (300_000, at(62.)), (300_000, at(150.))];
        assert_eq!(run(&items, Some(3), &t).1.speakers, 3, "cos 0.47 is under `join_under`");
        let items = vec![(300_000, at(0.)), (300_000, at(50.)), (300_000, at(150.))];
        assert_eq!(run(&items, Some(3), &t).1.speakers, 2, "cos 0.64: one person, whatever the calendar says");
    }

    #[test]
    fn tuning_reads_the_bench_knobs() {
        let t = Tuning::parse("join=0.6, keep_ms=20000").unwrap();
        assert_eq!((t.join, t.keep_ms, t.small_join), (0.6, 20_000, Tuning::default().small_join));
        assert!(Tuning::parse("nope=1").is_err());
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
        let (turns, _) = diarize(&mut testing::Loudness, dur, 30_000, None, &Tuning::default(), &mut |a, b| track[(a * 16) as usize..(b * 16) as usize].to_vec(), &mut |f| seen.push(f)).unwrap();
        let at = |ms: i64| turns.iter().find(|t| t.start_ms <= ms && ms < t.end_ms).unwrap().spk;
        let (a, b) = (at(5_000), at(20_000));
        assert_ne!(a, b);
        assert_eq!((at(35_000), at(50_000)), (b, a), "block 2 starts with the quiet voice: it keeps its id");
        assert_eq!((at(65_000), at(80_000)), (b, a));
        assert!(seen.windows(2).all(|w| w[0] <= w[1]) && *seen.last().unwrap() == 1.0);
    }

    #[test]
    fn a_whole_engine_keeps_its_turns_and_joins_passes_by_print() {
        // A loud, B quiet, A loud, B quiet... 4 × 15 s; passes of 30 s: each pass numbers its voices anew
        let seg = |amp: f32, ms: usize| (0..ms * 16).map(|i| (i as f32 * 0.09).sin() * amp).collect::<Vec<f32>>();
        let mut track = Vec::new();
        for (a, b) in [(0.4, 0.1), (0.1, 0.4)] {
            track.extend(seg(a, 15_000));
            track.extend(seg(b, 15_000));
        }
        let dur = (track.len() / 16) as i64;
        let mut d = testing::LoudnessWhole::new(false);
        let sep = separate_whole(&mut d, dur, 30_000, &mut |a, b| track[(a * 16) as usize..((b * 16) as usize).min(track.len())].to_vec(), &mut |_| {}).unwrap();
        let at = |ms: i64| sep.turns.iter().find(|t| t.start_ms <= ms && ms < t.end_ms).unwrap().spk;
        assert_ne!(at(5_000), at(20_000));
        assert_eq!((at(35_000), at(50_000)), (at(20_000), at(5_000)), "the second pass starts with the quiet voice: it keeps its id");
        assert_eq!((sep.stats.blocks, sep.stats.groups, sep.stats.speakers, sep.model), (2, 4, 2, testing::MODEL_TEST));
        assert_eq!(sep.prints[at(5_000)], Some(vec![1.0, 0.0]), "normalised");
        // through `separate`: the whole engine skips blocks and grouping, the hint only goes to the log
        let sep2 = separate(&mut testing::LoudnessWhole::new(false), dur, BLOCK_MS, Some(5), &Tuning::default(), &mut |a, b| track[(a * 16) as usize..((b * 16) as usize).min(track.len())].to_vec(), &mut |_| {}).unwrap();
        assert_eq!((sep2.stats.blocks, sep2.stats.speakers, sep2.stats.expected), (1, 2, Some(5)));
    }

    #[test]
    fn voices_carry_name_model_print_speech_and_a_clean_sample() {
        let turns = vec![t(0, 8_000, 0), t(7_000, 9_000, 1), t(9_000, 10_000, 1), t(20_000, 21_000, 2)];
        // 0: alone from 0 to 7 s → a 5 s sample in the middle; 1: alone only in two 1 s stretches; 2: 1 s
        assert_eq!(clean_sample(&turns, 0), Some((1_000, 6_000)));
        assert_eq!(clean_sample(&turns, 1), None);
        assert_eq!(clean_sample(&turns, 2), None);
        assert_eq!(clean_sample(&[t(0, 3_000, 4)], 4), Some((0, 3_000)), "shorter than 5 s: all of it");
        let sep = Separated { turns, stats: Stats::default(), prints: vec![Some(vec![1.0, 0.0]), None, Some(vec![0.0, 1.0])], model: MODEL_WESPEAKER };
        let v = voices(&sep, &[(2, "Hablante 1".into()), (0, "Hablante 2".into()), (1, "Hablante 3".into())]);
        assert_eq!(v.len(), 2, "no print, no voice");
        assert_eq!((v[0].speaker.as_str(), v[0].model.as_str(), v[0].speech_ms, v[0].sample), ("Hablante 1", MODEL_WESPEAKER, 1_000, None));
        assert_eq!((v[1].speaker.as_str(), v[1].vector.clone(), v[1].speech_ms, v[1].sample), ("Hablante 2", vec![1.0, 0.0], 8_000, Some((1_000, 6_000))));
    }

    #[test]
    fn block_engine_prints_are_the_speakers_mean_print() {
        let seg = |amp: f32, ms: usize| (0..ms * 16).map(|i| (i as f32 * 0.09).sin() * amp).collect::<Vec<f32>>();
        let mut track = seg(0.4, 15_000);
        track.extend(seg(0.1, 15_000));
        let dur = (track.len() / 16) as i64;
        let sep = separate(&mut testing::Loudness, dur, BLOCK_MS, None, &Tuning::default(), &mut |a, b| track[(a * 16) as usize..((b * 16) as usize).min(track.len())].to_vec(), &mut |_| {}).unwrap();
        assert_eq!(sep.model, MODEL_CAMPP);
        let loud = sep.turns.iter().find(|t| t.start_ms < 1_000).unwrap().spk;
        assert_eq!(sep.prints[loud], Some(vec![1.0, 0.0]));
        assert_eq!(sep.prints[1 - loud], Some(vec![0.0, 1.0]));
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
