//! «Voces conocidas»: who, among the voices saved in a notebook, each separated speaker of a meeting is.
//!
//! Pure and synchronous: the app gives the meeting's prints ([`crate::proto::VoicePrint`], one per «Hablante N»
//! of the system track) and the notebook's saved voices; this decides, per speaker, one of three things:
//!
//! - [`Verdict::Known`]: the voice is very close to one saved voice and to no other one: its name goes on the lines;
//! - [`Verdict::Proposal`]: close, but not enough (or another saved voice is close too): «¿Marta Gil?» with Sí / No;
//! - [`Verdict::New`]: nobody saved sounds like it.
//!
//! One saved voice names at most one speaker per meeting (greedy assignment on similarity, best pair first), so two
//! speakers never get the same name. Prints made by different embedding models never compare. A print with too
//! little speech behind it is ignored (it stays «Hablante N»).
//!
//! **The thresholds were tuned on synthetic data only** (vectors with controlled noise, and the synthetic voices of
//! `examples/diarbench.rs`). Real voices, real microphones and real calls may need other values: the owner has to
//! check them with real meetings before trusting them. Nothing in the interface shows a score or a percentage.

use crate::proto::VoicePrint;

/// Least speech (ms) behind a print for it to be compared or remembered: a few words make a weak print.
pub const MIN_SPEECH_MS: i64 = 6_000;

/// Cosine similarity from which a saved voice names a speaker by itself (with [`SURE_MARGIN`]).
/// Synthetic-data value; needs checking with real voices.
pub const SURE: f32 = 0.70;

/// Cosine similarity from which a saved voice is proposed («¿Marta Gil?»). Below it, the speaker is a new voice.
/// Synthetic-data value; needs checking with real voices.
pub const MAYBE: f32 = 0.50;

/// How far the best saved voice must be above the speaker's second best for the name to go on by itself; closer
/// than this, Folio asks. Synthetic-data value.
pub const SURE_MARGIN: f32 = 0.08;

/// With «Buscar primero entre los asistentes del evento», a saved voice whose name is one of the event's
/// attendees counts this much closer. Synthetic-data value.
pub const ATTENDEE_BONUS: f32 = 0.06;

/// A voice saved in the notebook, as the matcher needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct KnownVoice {
    pub id: i64,
    pub name: String,
    pub model: String,
    /// L2-normalised.
    pub vector: Vec<f32>,
}

/// What a speaker of the meeting is.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Known { voice_id: i64, name: String },
    Proposal { voice_id: i64, name: String },
    New,
    /// Too little speech to compare (it stays «Hablante N», and is not remembered).
    TooShort,
}

/// The verdict for one speaker of the meeting (the label its lines have, «Hablante 2»).
#[derive(Clone, Debug, PartialEq)]
pub struct Assignment {
    pub speaker: String,
    pub verdict: Verdict,
}

/// How the matcher is asked.
#[derive(Clone, Debug, Default)]
pub struct Ask<'a> {
    /// The event's attendees (names as the calendar has them).
    pub attendees: &'a [String],
    /// «Buscar primero entre los asistentes del evento».
    pub attendees_first: bool,
    /// (speaker, voice id) pairs the user already turned down for this meeting («No», «No es Ana»).
    pub rejected: &'a [(String, i64)],
}

/// Dot product; prints are L2-normalised so it is their cosine similarity. 0 when the lengths differ.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.;
    }
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Scale to length 1 (a zero vector stays zero).
pub fn normalise(v: &mut [f32]) {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 1e-12 {
        for x in v.iter_mut() {
            *x /= n;
        }
    }
}

/// The running mean of two prints weighted by the speech behind each (ms), normalised again. When the lengths
/// differ (a different model), the old one is kept.
pub fn weighted_mean(old: &[f32], old_ms: i64, new: &[f32], new_ms: i64) -> Vec<f32> {
    if old.len() != new.len() || old.is_empty() {
        return if old.is_empty() { new.to_vec() } else { old.to_vec() };
    }
    let (wa, wb) = (old_ms.max(1) as f64, new_ms.max(1) as f64);
    let mut out: Vec<f32> = old.iter().zip(new).map(|(a, b)| ((*a as f64 * wa + *b as f64 * wb) / (wa + wb)) as f32).collect();
    normalise(&mut out);
    out
}

/// Lower case, no accents, single spaces: how two names are compared.
pub fn fold_name(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.trim().chars().flat_map(char::to_lowercase) {
        out.push(match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        });
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether a saved voice's name is one of the attendees: the same name, or one is the other's first words
/// («Ana» and «Ana Ruiz»). An e-mail address counts by what is before the `@`, dots as spaces.
pub fn is_attendee(name: &str, attendees: &[String]) -> bool {
    let n = fold_name(name);
    if n.is_empty() {
        return false;
    }
    attendees.iter().any(|a| {
        let a = match a.split_once('@') {
            Some((user, _)) => fold_name(&user.replace(['.', '_'], " ")),
            None => fold_name(a),
        };
        !a.is_empty() && (a == n || a.starts_with(&format!("{n} ")) || n.starts_with(&format!("{a} ")))
    })
}

/// Decide who each speaker is. Returns one assignment per print, in the order of `prints`.
pub fn recognise(prints: &[VoicePrint], known: &[KnownVoice], ask: &Ask) -> Vec<Assignment> {
    let usable = |p: &VoicePrint| p.speech_ms >= MIN_SPEECH_MS && !p.vector.is_empty();
    // every (speaker, voice) pair worth looking at, with its score (bonus included) and raw similarity
    let mut pairs: Vec<(usize, usize, f32)> = Vec::new();
    for (i, p) in prints.iter().enumerate() {
        if !usable(p) {
            continue;
        }
        for (j, v) in known.iter().enumerate() {
            if v.model != p.model || ask.rejected.iter().any(|(s, id)| *s == p.speaker && *id == v.id) {
                continue;
            }
            let mut score = cosine(&p.vector, &v.vector);
            if ask.attendees_first && is_attendee(&v.name, ask.attendees) {
                score += ATTENDEE_BONUS;
            }
            pairs.push((i, j, score));
        }
    }
    // the second best of each speaker (any voice), for the margin
    let second = |i: usize, j: usize| pairs.iter().filter(|(a, b, _)| *a == i && *b != j).map(|e| e.2).fold(f32::MIN, f32::max);
    let mut order = pairs.clone();
    order.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mut verdicts: Vec<Option<Verdict>> = vec![None; prints.len()];
    let mut taken = vec![false; known.len()];
    for (i, j, score) in order {
        if score < MAYBE {
            break;
        }
        if verdicts[i].is_some() || taken[j] {
            continue;
        }
        taken[j] = true;
        let v = &known[j];
        let sure = score >= SURE && score - second(i, j) >= SURE_MARGIN;
        verdicts[i] = Some(if sure { Verdict::Known { voice_id: v.id, name: v.name.clone() } } else { Verdict::Proposal { voice_id: v.id, name: v.name.clone() } });
    }
    prints
        .iter()
        .zip(verdicts)
        .map(|(p, v)| Assignment { speaker: p.speaker.clone(), verdict: if !usable(p) { Verdict::TooShort } else { v.unwrap_or(Verdict::New) } })
        .collect()
}

/// The voices that remain saved for the speakers: counts (known, to confirm, new) for the processing step's line.
pub fn counts(a: &[Assignment]) -> (usize, usize, usize) {
    let mut c = (0, 0, 0);
    for x in a {
        match x.verdict {
            Verdict::Known { .. } => c.0 += 1,
            Verdict::Proposal { .. } => c.1 += 1,
            Verdict::New | Verdict::TooShort => c.2 += 1,
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A deterministic unit vector for "person" `seed`, plus `noise` of another direction.
    fn voice(seed: u64, noise: f32, noise_seed: u64) -> Vec<f32> {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut y = noise_seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1;
        let mut next = |s: &mut u64| {
            *s ^= *s << 13;
            *s ^= *s >> 7;
            *s ^= *s << 17;
            (*s % 2000) as f32 / 1000. - 1.
        };
        let mut v: Vec<f32> = (0..192).map(|_| next(&mut x)).collect();
        normalise(&mut v);
        let mut n: Vec<f32> = (0..192).map(|_| next(&mut y)).collect();
        normalise(&mut n);
        let mut out: Vec<f32> = v.iter().zip(&n).map(|(a, b)| a + noise * b).collect();
        normalise(&mut out);
        out
    }

    fn print(speaker: &str, v: Vec<f32>) -> VoicePrint {
        VoicePrint { speaker: speaker.into(), model: "campp".into(), vector: v, speech_ms: 60_000, sample: Some((1_000, 6_000)) }
    }

    fn known(id: i64, name: &str, v: Vec<f32>) -> KnownVoice {
        KnownVoice { id, name: name.into(), model: "campp".into(), vector: v }
    }

    #[test]
    fn confident_proposal_and_new() {
        let saved = [known(1, "Ana Ruiz", voice(1, 0., 0)), known(2, "Marta Gil", voice(2, 0., 0))];
        // Hablante 1 is Ana (a little noise), Hablante 2 is Marta through a bad line, Hablante 3 is someone else
        let prints = [print("Hablante 1", voice(1, 0.3, 11)), print("Hablante 2", voice(2, 1.2, 12)), print("Hablante 3", voice(3, 0.2, 13))];
        let sims: Vec<f32> = vec![cosine(&prints[0].vector, &saved[0].vector), cosine(&prints[1].vector, &saved[1].vector)];
        assert!(sims[0] >= SURE, "{sims:?}");
        assert!(sims[1] >= MAYBE && sims[1] < SURE, "{sims:?}");
        let a = recognise(&prints, &saved, &Ask::default());
        assert_eq!(a[0].verdict, Verdict::Known { voice_id: 1, name: "Ana Ruiz".into() });
        assert_eq!(a[1].verdict, Verdict::Proposal { voice_id: 2, name: "Marta Gil".into() });
        assert_eq!(a[2].verdict, Verdict::New);
        assert_eq!(counts(&a), (1, 1, 1));
    }

    #[test]
    fn one_voice_names_one_speaker_only() {
        let saved = [known(1, "Ana Ruiz", voice(1, 0., 0))];
        // two speakers that both sound like Ana: the closer one gets her, the other stays a new voice
        let prints = [print("Hablante 1", voice(1, 0.4, 21)), print("Hablante 2", voice(1, 0.2, 22))];
        let a = recognise(&prints, &saved, &Ask::default());
        assert_eq!(a[1].verdict, Verdict::Known { voice_id: 1, name: "Ana Ruiz".into() });
        assert_eq!(a[0].verdict, Verdict::New);
    }

    #[test]
    fn two_close_saved_voices_ask_instead_of_naming() {
        // «Luis P.» and «Luis Prieto» are the same person saved twice: never named by itself
        let saved = [known(1, "Luis P.", voice(5, 0.15, 31)), known(2, "Luis Prieto", voice(5, 0.15, 32))];
        let prints = [print("Hablante 1", voice(5, 0.1, 33))];
        let a = recognise(&prints, &saved, &Ask::default());
        assert!(matches!(a[0].verdict, Verdict::Proposal { .. }), "{:?}", a[0].verdict);
    }

    #[test]
    fn another_model_never_compares() {
        let mut k = known(1, "Ana Ruiz", voice(1, 0., 0));
        k.model = "wespeaker-resnet34".into();
        let a = recognise(&[print("Hablante 1", voice(1, 0.1, 41))], &[k], &Ask::default());
        assert_eq!(a[0].verdict, Verdict::New);
    }

    #[test]
    fn short_speech_is_ignored() {
        let mut p = print("Hablante 1", voice(1, 0., 0));
        p.speech_ms = MIN_SPEECH_MS - 1;
        let a = recognise(&[p], &[known(1, "Ana Ruiz", voice(1, 0., 0))], &Ask::default());
        assert_eq!(a[0].verdict, Verdict::TooShort);
    }

    #[test]
    fn attendees_tip_the_balance() {
        // a voice that is only a proposal becomes a name when that person was invited
        let saved = [known(1, "Marta Gil", voice(2, 0., 0))];
        // a noise that puts the print just under SURE
        let p = (0..400)
            .map(|k| print("Hablante 1", voice(2, 0.5 + k as f32 * 0.005, 51)))
            .find(|p| {
                let s = cosine(&p.vector, &saved[0].vector);
                s < SURE && s + ATTENDEE_BONUS >= SURE
            })
            .expect("a noise just under SURE");
        let attendees = vec!["marta.gil@example.com".to_string(), "Jorge".to_string()];
        assert!(matches!(recognise(std::slice::from_ref(&p), &saved, &Ask::default())[0].verdict, Verdict::Proposal { .. }));
        let off = Ask { attendees: &attendees, attendees_first: false, rejected: &[] };
        assert!(matches!(recognise(std::slice::from_ref(&p), &saved, &off)[0].verdict, Verdict::Proposal { .. }));
        let on = Ask { attendees: &attendees, attendees_first: true, rejected: &[] };
        assert!(matches!(recognise(&[p], &saved, &on)[0].verdict, Verdict::Known { .. }));
    }

    #[test]
    fn a_turned_down_voice_is_not_offered_again() {
        let saved = [known(1, "Ana Ruiz", voice(1, 0., 0))];
        let rejected = vec![("Hablante 1".to_string(), 1)];
        let a = recognise(&[print("Hablante 1", voice(1, 0.1, 61))], &saved, &Ask { rejected: &rejected, ..Default::default() });
        assert_eq!(a[0].verdict, Verdict::New);
    }

    #[test]
    fn names_and_means() {
        assert!(is_attendee("Ana", &["Ana Ruiz".into()]));
        assert!(is_attendee("ána ruiz", &["Ana Ruiz".into()]));
        assert!(!is_attendee("Anabel", &["Ana Ruiz".into()]));
        let m = weighted_mean(&[1., 0.], 3_000, &[0., 1.], 1_000);
        assert!((m[0] * m[0] + m[1] * m[1] - 1.).abs() < 1e-5 && m[0] > m[1]);
        assert_eq!(weighted_mean(&[1., 0.], 1, &[1., 0., 0.], 1), vec![1., 0.]);
    }
}
