//! `cargo run -p folio-icons -- <folder>`: writes Folio's icon files into <folder> (see `folio_icons::write_all`).
//! `cargo run -p folio-icons -- web <folder>`: the icons of Folio's page (tools/web/build.sh).
//! `cargo run -p folio-icons -- store <folder>`: the logos of the Microsoft Store package (tools/windows/msix.ps1).
//! `cargo run -p folio-icons --features dmg -- dmg-background <folder> [--version <text>]`: the macOS disk
//! image's background (`background.png` 660x420 and `background@2x.png` 1320x840, see `folio_icons::dmg`).

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(first) = args.next() else {
        eprintln!("usage: folio-icons <output folder> | folio-icons dmg-background <output folder> [--version <text>]");
        std::process::exit(2);
    };
    if first == "dmg-background" {
        dmg_background(args.collect());
        return;
    }
    let done = if first == "web" || first == "store" {
        let Some(out) = args.next() else {
            eprintln!("usage: folio-icons web|store <output folder>");
            std::process::exit(2);
        };
        let out = std::path::Path::new(&out);
        if first == "web" { folio_icons::write_web(out) } else { folio_icons::write_store(out) }
    } else {
        folio_icons::write_all(std::path::Path::new(&first))
    };
    if let Err(e) = done {
        eprintln!("folio-icons: {e}");
        std::process::exit(1);
    }
}

#[cfg(feature = "dmg")]
fn dmg_background(args: Vec<std::ffi::OsString>) {
    let mut out = None;
    let mut version = env!("CARGO_PKG_VERSION").to_string();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == "--version" {
            version = it.next().map(|v| v.to_string_lossy().into_owned()).unwrap_or_default();
        } else {
            out = Some(std::path::PathBuf::from(a));
        }
    }
    let Some(out) = out else {
        eprintln!("usage: folio-icons dmg-background <output folder> [--version <text>]");
        std::process::exit(2);
    };
    if let Err(e) = folio_icons::dmg::write(&out, &version) {
        eprintln!("folio-icons: {e}");
        std::process::exit(1);
    }
}

#[cfg(not(feature = "dmg"))]
fn dmg_background(_: Vec<std::ffi::OsString>) {
    eprintln!("folio-icons: built without the `dmg` feature (cargo run -p folio-icons --features dmg -- dmg-background <folder>)");
    std::process::exit(2);
}
