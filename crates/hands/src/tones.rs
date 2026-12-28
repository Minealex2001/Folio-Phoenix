//! The three sounds of Quill: two notes of wood each, made here (the ones of the mock-up and of Android's `Sounds.kt`).

use crate::Chime;

/// Hertz, when it begins, how long it lasts and how loud: the last three in seconds and of 1.
type Note = (f32, f32, f32, f32);

fn notes(c: Chime) -> [Note; 2] {
    match c {
        Chime::Listen => [(523.25, 0., 0.2, 0.16), (783.99, 0.075, 0.34, 0.15)],
        Chime::Done => [(783.99, 0., 0.16, 0.12), (1046.5, 0.07, 0.4, 0.15)],
        Chime::Fail => [(392., 0., 0.2, 0.15), (311.13, 0.11, 0.36, 0.14)],
    }
}

/// Mono, from -1 to 1. Each note: a sine with a bit of a triangle an octave above, 8 ms of attack, an exponential
/// fall and a low-pass at 2400 Hz.
pub(crate) fn samples(c: Chime, rate: u32) -> Vec<f32> {
    let r = rate as f32;
    let two = notes(c);
    let len = two.iter().map(|n| n.1 + n.2).fold(0., f32::max);
    let mut out = vec![0.; (len * r).ceil() as usize];
    for (hz, at, long, loud) in two {
        // Web Audio's low-pass, with its Q of 1 dB (`https://webaudio.github.io/web-audio-api/#filters-characteristics`).
        let w = std::f32::consts::TAU * 2400. / r;
        let alpha = w.sin() / (2. * 10f32.powf(1. / 20.));
        let (a0, b1) = (1. + alpha, (1. - w.cos()) / (1. + alpha));
        let (a1, a2) = (-2. * w.cos() / a0, (1. - alpha) / a0);
        let (mut x1, mut x2, mut y1, mut y2) = (0., 0., 0., 0.);
        let first = (at * r) as usize;
        for i in 0..(long * r) as usize {
            let t = i as f32 / r;
            let env = if t < 0.008 { loud * t / 0.008 } else { loud * (0.0001 / loud).powf((t - 0.008) / (long - 0.008)) };
            let x = env * ((std::f32::consts::TAU * hz * t).sin() + 0.18 * triangle(hz * 2.01 * t));
            let y = b1 / 2. * (x + 2. * x1 + x2) - a1 * y1 - a2 * y2;
            (x2, x1, y2, y1) = (x1, x, y1, y);
            if let Some(o) = out.get_mut(first + i) {
                *o += y;
            }
        }
    }
    out
}

fn triangle(turns: f32) -> f32 {
    let t = (turns + 0.25).fract();
    1. - 4. * (t - 0.5).abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_quiet_and_without_clicks() {
        for c in [Chime::Listen, Chime::Done, Chime::Fail] {
            for rate in [16_000, 44_100, 48_000] {
                let s = samples(c, rate);
                assert!(s.len() < rate as usize / 2, "{c:?} is long");
                let top = s.iter().fold(0f32, |m, x| m.max(x.abs()));
                assert!((0.1..0.4).contains(&top), "{c:?} {top}");
                assert!(s[0].abs() < 0.001 && s.last().unwrap().abs() < 0.001);
            }
        }
        assert!(triangle(0.).abs() < 1e-6 && (triangle(0.25) - 1.).abs() < 1e-6 && (triangle(0.75) + 1.).abs() < 1e-6);
    }

    /// The first note, alone, is the one of the table: counted by its crossings.
    #[test]
    fn the_notes() {
        for (c, hz) in [(Chime::Listen, 523.25), (Chime::Done, 783.99), (Chime::Fail, 392.)] {
            let s = &samples(c, 48_000)[..48 * 70];
            let ups = s.windows(2).filter(|w| w[0] <= 0. && w[1] > 0.).count() as f32;
            assert!((ups / 0.07 - hz).abs() < 25., "{c:?}: {}", ups / 0.07);
        }
    }
}
