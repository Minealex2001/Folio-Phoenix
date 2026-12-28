//! Each thing by hand, for real: `cargo run -p folio-hands --example hands -- say es "Hola, ¿qué tal?"`. Not the power.

use folio_hands::*;

fn main() {
    #[cfg(target_os = "macos")]
    {
        // The voice of macOS calls back in the main thread.
        std::thread::spawn(|| {
            order();
            std::process::exit(0);
        });
        dispatch2::dispatch_main();
    }
    #[cfg(not(target_os = "macos"))]
    order();
}

fn order() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let start = std::time::Instant::now();
    match a.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["apps"] => apps().iter().for_each(|p| println!("{} — {}", p.name, p.id)),
        ["best", said] => println!("{:?}", best(&apps(), said)),
        ["open", said] => println!("{:?}", best(&apps(), said).map(open)),
        ["volume", "up"] => println!("{:?}", volume(Sound::Up)),
        ["volume", "down"] => println!("{:?}", volume(Sound::Down)),
        ["volume", "mute"] => println!("{:?}", volume(Sound::Mute)),
        ["volume", "unmute"] => println!("{:?}", volume(Sound::Unmute)),
        ["volume", n] => println!("{:?}", volume(Sound::Set(n.parse().expect("0 to 100")))),
        ["files", said] => files(said, 10, &Default::default()).iter().for_each(|p| println!("{}", p.display())),
        ["voices"] => voices().iter().for_each(|v| println!("{} {} — {}", v.lang, v.name, v.id)),
        ["say", lang, text] => {
            let (tx, rx) = std::sync::mpsc::channel();
            let s = Speaker::new();
            let how = How { lang: lang.to_string(), ..Default::default() };
            println!("{:?}", s.say(text, &how, move |x| drop(tx.send(x))));
            for x in rx {
                match x {
                    Said::Word(r) => println!("{:>6} ms  {}", start.elapsed().as_millis(), &text[r]),
                    Said::End => println!("{:>6} ms  .", start.elapsed().as_millis()),
                }
            }
        }
        ["chime"] => {
            for c in [Chime::Listen, Chime::Done, Chime::Fail] {
                chime(c);
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        }
        _ => println!("apps | best X | open X | volume up|down|mute|unmute|N | files X | voices | say LANG TEXT | chime"),
    }
    println!("{} ms", start.elapsed().as_millis());
}
