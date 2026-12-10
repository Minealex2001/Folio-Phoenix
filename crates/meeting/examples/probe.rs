//! Developer tool: lists the audio devices and opens the default microphone and the default output's
//! loopback for 2 s each, printing only levels and counts (the audio is dropped as it arrives).
//! With `tone`, plays a quiet 2 s tone through the meeting player while measuring the loopback (proves
//! playback and loopback capture together; loopback gives no buffers while the output is silent).

use folio_meeting::capture::{list_devices, probe};

fn main() {
    let (mics, outs) = list_devices();
    println!("microphones: {}", mics.len());
    for d in &mics {
        println!("  {}{}", d.name, if d.default { " (default)" } else { "" });
    }
    println!("outputs: {}", outs.len());
    for d in &outs {
        println!("  {}{}", d.name, if d.default { " (default)" } else { "" });
    }
    println!("mic consent (registry): {:?}", folio_meeting::sys::mic_consent());
    if std::env::args().any(|a| a == "tone") {
        let amp: f32 = std::env::var("PROBE_AMP").ok().and_then(|v| v.parse().ok()).unwrap_or(1500.0);
        let pcm: Vec<i16> = (0..48_000).map(|i| ((i as f32 * 440.0 * std::f32::consts::TAU / 16_000.0).sin() * amp) as i16).collect();
        let mut pl = folio_meeting::player::Player::new(pcm, 16_000);
        pl.play();
        std::thread::sleep(std::time::Duration::from_millis(300));
        match probe("", true, 2_000) {
            Ok(p) => println!("loopback during tone: {} callbacks, rms {:.4}", p.callbacks, p.rms),
            Err((k, m)) => println!("loopback during tone: {k:?} {m}"),
        }
        println!("player position {} ms of {}, error {:?}", pl.position_ms(), pl.duration_ms(), pl.error());
        return;
    }
    for (label, loopback) in [("microphone", false), ("system loopback", true)] {
        match probe("", loopback, 2_000) {
            Ok(p) => println!("{label}: {} · {} callbacks, {} frames, rms {:.4}, all zero {}", p.name, p.callbacks, p.frames, p.rms, p.all_zero),
            Err((k, m)) => println!("{label}: {k:?} {m}"),
        }
    }
}
