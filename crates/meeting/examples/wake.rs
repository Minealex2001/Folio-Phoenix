//! «Oye Quill» over WAV files, never a microphone: `wake <models folder> <low|normal|high> <list>`, one path per line. Each file
//! is a turn of its own (silence before and after); with `--on`, all of them are one long recording. Prints `path<TAB>times (s)`,
//! and at the end the time it took and the seconds of sound.
//! `wake --get <models folder>` downloads the model (as the app does).

use folio_meeting::wake::{self, Sensitivity, Wake};
use folio_meeting::{dsp, models, wav};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a[0] == "--get" {
        for m in wake::model() {
            let d = models::Download::start(a[1].as_ref(), m, models::BASE_URL);
            while matches!(d.state(), models::DlState::Running | models::DlState::Verifying) {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            println!("{}: {:?}", m.id, d.state());
        }
        return;
    }
    let s = match a[1].as_str() {
        "low" => Sensitivity::Low,
        "high" => Sensitivity::High,
        _ => Sensitivity::Normal,
    };
    let on = a.iter().any(|x| x == "--on");
    let mut w = Wake::with(a[0].as_ref(), s).unwrap();
    let (mut took, mut secs) = (std::time::Duration::ZERO, 0.0);
    // the noise of a quiet room, not digital silence
    let mut n = 1u32;
    let mut room = |len: usize| -> Vec<i16> {
        (0..len)
            .map(|_| {
                n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (n >> 28) as i16 - 8
            })
            .collect()
    };
    for p in std::fs::read_to_string(&a[2]).unwrap().lines() {
        let x: Vec<i16> = wav::read(p.as_ref()).unwrap().mono_at(16_000).iter().map(|s| dsp::to_i16(*s)).collect();
        let mut y = room(if on { 4_800 } else { 16_000 });
        y.extend(x);
        if !on {
            w.reset();
            y.extend(room(20_000));
        }
        let t0 = std::time::Instant::now();
        let said: Vec<String> = y.chunks(1_600).enumerate().filter_map(|(i, c)| w.feed(c).then(|| format!("{:.1} (from {:.1})", (i + 1) as f32 / 10.0, (i + 1) as f32 / 10.0 - w.end() as f32 / 16_000.0))).collect();
        took += t0.elapsed();
        secs += y.len() as f64 / 16_000.0;
        println!("{p}\t{}", said.join(" "));
    }
    println!("# {:.1} s of work for {secs:.1} s of sound ({:.3})", took.as_secs_f64(), took.as_secs_f64() / secs);
}
