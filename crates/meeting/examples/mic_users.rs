//! Developer tool: every 2 s prints the programs capturing from a microphone (pid, executable, name), as Folio's
//! call detection sees them. It never opens or reads audio. Stop it with Ctrl+C.

fn main() {
    loop {
        let t = std::time::Instant::now();
        match folio_meeting::calls::mic_users() {
            Ok(list) if list.is_empty() => println!("nobody is using a microphone ({} ms)", t.elapsed().as_millis()),
            Ok(list) => {
                println!("{} program(s) using a microphone ({} ms):", list.len(), t.elapsed().as_millis());
                for u in list {
                    println!("  pid {:>6}  exe {:?}  name {:?}", u.pid, u.exe, u.name);
                }
            }
            Err(e) => println!("cannot ask the system: {e}"),
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
}
