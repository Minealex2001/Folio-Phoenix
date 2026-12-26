//! Plays a two-second video (a moving pattern and a tone) with the system's own player. Of one piece and without the
//! test harness: on a Mac the player lives in the main thread.

use std::time::{Duration, Instant};

use folio_media::{Movie, Problem, Source, State};

fn until(what: &str, movie: &mut Movie, mut done: impl FnMut(&mut Movie) -> bool) {
    let start = Instant::now();
    while !done(movie) {
        assert!(start.elapsed() < Duration::from_secs(20), "waiting for: {what}; {:?}, {} ms; {}", movie.state(), movie.position_ms(), movie.detail());
        breathe();
    }
}

/// A Mac's player needs the main thread's turns.
fn breathe() {
    #[cfg(target_os = "macos")]
    {
        use objc2_core_foundation::{CFRunLoop, kCFRunLoopDefaultMode};
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, 0.01, false);
    }
    #[cfg(not(target_os = "macos"))]
    std::thread::sleep(Duration::from_millis(10));
}

fn main() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut m = match Movie::open(Source::File(folder.join("sample.mp4"))) {
        Ok(m) => m,
        // Said and not hidden: a machine without a player proves nothing.
        Err(Problem::NoPlayer) if std::env::var_os("FOLIO_MEDIA_REQUIRED").is_none() => return println!("NOT TESTED: this system has no player"),
        Err(e) => panic!("{e:?}"),
    };
    m.set_volume(0.);
    until("ready", &mut m, |m| {
        let s = m.state();
        assert!(!matches!(s, State::Failed(_)), "{s:?}");
        s == State::Ready
    });
    assert!((1900..2200).contains(&m.duration_ms()), "{}", m.duration_ms());

    // The first picture, still.
    let mut first = None;
    until("a picture", &mut m, |m| {
        first = m.frame();
        first.is_some()
    });
    let f = first.unwrap();
    assert_eq!((f.width, f.height, f.bgra.len()), (160, 120, 160 * 120 * 4));
    // The left third is red, green the middle and blue the right one.
    let at = |x: usize| &f.bgra[(60 * 160 + x) * 4..][..3];
    assert!(at(20)[2] > 180 && at(20)[0] < 90, "red: {:?}", at(20));
    assert!(at(80)[1] > 180 && at(80)[2] < 90, "green: {:?}", at(80));
    assert!(at(140)[0] > 180 && at(140)[2] < 90, "blue: {:?}", at(140));

    m.play();
    let mut seen = 0;
    until("it moves on", &mut m, |m| {
        seen += u32::from(m.frame().is_some());
        m.position_ms() > 700
    });
    assert!(seen >= 5, "{seen} pictures");
    m.pause();
    assert!(!m.is_playing());
    m.seek_ms(1500);
    until("it is where it was sent", &mut m, |m| m.state() == State::Ready && (1400..1700).contains(&m.position_ms()));
    until("the picture of there", &mut m, |m| m.frame().is_some());
    m.set_speed(2.);
    m.play();
    until("the end", &mut m, |m| {
        m.state();
        !m.is_playing()
    });
    println!("at the end: {}", m.detail());
    m.play();
    println!("sent back: {}", m.detail());
    until("again", &mut m, |m| {
        m.state();
        (1..1500).contains(&m.position_ms())
    });

    // Something that is no video says so.
    if let Ok(mut bad) = Movie::open(Source::File(folder.join("play.rs"))) {
        until("a refusal", &mut bad, |m| matches!(m.state(), State::Failed(_)));
    }
    println!("played: {seen} pictures");
}
