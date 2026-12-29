//! «Solo mi voz» over WAV files, never a microphone: does the phrase alone tell whose voice it is?
//! `voice <models folder> <folder> [condition]`, with `<folder>/<condition>/<voice>/<clip>.wav` as `wake_voices.py` makes them. What is
//! heard is what the app would hear: each phrase [`Wake`] finds goes to `<folder>/<condition>.prints`, one line each: voice, clip, how
//! far above the noise it was, and its print.

use std::io::Write;
use std::path::{Path, PathBuf};

use folio_meeting::wake::{Ear, Sensitivity, Wake};
use folio_meeting::{dsp, wav};

fn sorted(p: &Path) -> Vec<PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect();
    v.sort();
    v
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (mut w, ear) = (Wake::with(a[0].as_ref(), Sensitivity::Normal).unwrap(), Ear::new(a[0].as_ref()).unwrap());
    let (mut took, mut prints) = (std::time::Duration::ZERO, 0);
    let name = |p: &Path| p.file_stem().unwrap().to_string_lossy().into_owned();
    for cond in sorted(a[1].as_ref()).into_iter().filter(|p| p.is_dir() && a.get(2).is_none_or(|c| p.ends_with(c))) {
        let mut out = std::fs::File::create(cond.with_extension("prints")).unwrap();
        for voice in sorted(&cond) {
            for clip in sorted(&voice) {
                // a quiet room before and after
                let mut x = vec![0i16; 16_000];
                x.extend(wav::read(&clip).unwrap().mono_at(16_000).iter().map(|s| dsp::to_i16(*s)));
                x.extend([0; 24_000]);
                x.iter_mut().enumerate().for_each(|(i, s)| *s = s.saturating_add((i * 7 % 5) as i16 - 2));
                w.reset();
                if x.chunks(1_600).any(|c| w.feed(c)) {
                    let t0 = std::time::Instant::now();
                    let Some((p, above)) = w.sounded(&ear) else { continue };
                    (took, prints) = (took + t0.elapsed(), prints + 1);
                    writeln!(out, "{} {} {above:.1} {}", name(&voice), name(&clip), p.iter().map(|x| format!("{x:.4}")).collect::<Vec<_>>().join(" ")).unwrap();
                }
            }
        }
    }
    println!("{prints} prints, {:.0} ms each", took.as_secs_f64() * 1000.0 / prints.max(1) as f64);
}
