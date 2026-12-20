//! `folio-setup`: Folio's own installer for Windows (docs/INSTALADOR.md). One program installs, updates and
//! uninstalls, with Folio's interface and Quill, or silently for the updater; `--pack` makes the installer that is
//! published. Outside Windows it only runs against a pretend system (`FOLIO_SETUP_FAKE=<folder>`, see `sys::fake`).

// No console window behind the installer on Windows.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod cli;
mod identity;
mod install;
mod payload;
mod run;
mod sys;
mod ui;

fn main() {
    std::process::exit(run::main());
}
