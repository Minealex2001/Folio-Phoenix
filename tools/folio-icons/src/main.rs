//! `cargo run -p folio-icons -- <folder>`: writes Folio's icon files into <folder> (see `folio_icons::write_all`).

fn main() {
    let Some(out) = std::env::args_os().nth(1) else {
        eprintln!("usage: folio-icons <output folder>");
        std::process::exit(2);
    };
    if let Err(e) = folio_icons::write_all(std::path::Path::new(&out)) {
        eprintln!("folio-icons: {e}");
        std::process::exit(1);
    }
}
