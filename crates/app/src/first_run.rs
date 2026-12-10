//! The first use of this installation (moment A of `crates/ui/mockup/onboarding/NOTAS.md`): which
//! moment to show, where to resume, the wording that changes with the operating system, and the
//! old Folio's notebooks found on this computer. The screens themselves live in `onboarding.rs`
//! (the notebook steps, shared with «Nueva libreta») and `first_run_ui.rs` (welcome, import,
//! resume, «Hazlo tuyo», «En tu equipo», «Extras»).
//!
//! The decision is made by a mark per installation in `settings.json` (`prefs::FirstRunMark`),
//! never by whether notebooks exist.

use std::path::PathBuf;

use crate::prefs::FirstRunMark;

/// Where a first use that was interrupted picks up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resume {
    /// Nothing was created: name and protection are kept (never the password).
    BeforeNotebook,
    /// Closed on the recovery key: it cannot be shown again, a new one is made.
    AtKey,
    /// The notebook exists: the three settings screens are left.
    AfterNotebook,
}

/// What the app shows when it starts (or when opening a notebook gave this outcome).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// Open notebooks as always.
    Normal,
    /// An installation from before the mark (it has notebooks): write the mark as done, then Normal.
    Legacy,
    /// The first use, from the start or resumed.
    FirstRun(Option<Resume>),
    /// The short «Nueva libreta» screen (the mark is done and no notebook is left).
    NewNotebook,
}

/// `has_notebooks`: opening found one (opened or locked). `mark_notebook_exists`: the notebook the
/// mark names is still in the data folder.
pub fn decide(mark: Option<&FirstRunMark>, has_notebooks: bool, mark_notebook_exists: bool) -> Start {
    match mark {
        None if has_notebooks => Start::Legacy,
        None => Start::FirstRun(None),
        Some(m) if m.done => {
            if has_notebooks {
                Start::Normal
            } else {
                Start::NewNotebook
            }
        }
        Some(m) => Start::FirstRun(resume_of(m, mark_notebook_exists)),
    }
}

/// Where an unfinished mark resumes (None: from the welcome screen).
pub fn resume_of(m: &FirstRunMark, notebook_exists: bool) -> Option<Resume> {
    match (&m.notebook, notebook_exists) {
        (Some(_), true) if m.step == "key" && m.encrypted => Some(Resume::AtKey),
        (Some(_), true) => Some(Resume::AfterNotebook),
        // The notebook went away (deleted by hand): start again.
        (Some(_), false) => None,
        (None, _) if matches!(m.step.as_str(), "name" | "protection" | "password") => Some(Resume::BeforeNotebook),
        (None, _) => None,
    }
}

// -- wording that depends on the operating system -------------------------------------------------

pub fn tray_close_title() -> &'static str {
    if cfg!(target_os = "macos") { "Seguir en la barra de menús al cerrar la ventana" } else { "Seguir en la bandeja al cerrar la ventana" }
}

pub fn tray_close_detail() -> &'static str {
    if cfg!(target_os = "macos") {
        "Cerrar la ventana no cierra Folio. Para salir del todo, usa el menú de su icono en la barra de menús."
    } else if cfg!(target_os = "linux") {
        "Cerrar la ventana no cierra Folio. Para salir del todo, usa el menú del icono de la bandeja. En GNOME, el icono solo se ve con la extensión AppIndicator."
    } else {
        "Cerrar la ventana no cierra Folio. Para salir del todo, usa el menú del icono de la bandeja."
    }
}

pub fn autostart_title() -> &'static str {
    if cfg!(windows) { "Abrir Folio al iniciar Windows" } else { "Abrir Folio al iniciar sesión" }
}

pub fn autostart_detail() -> &'static str {
    if cfg!(target_os = "macos") { "Arranca en la barra de menús, sin ventana." } else { "Arranca en la bandeja, sin ventana." }
}

pub fn system_theme_note() -> &'static str {
    if cfg!(windows) {
        "«Sistema» sigue el modo claro u oscuro de Windows."
    } else if cfg!(target_os = "macos") {
        "«Sistema» sigue el modo claro u oscuro de macOS."
    } else {
        "«Sistema» sigue el modo claro u oscuro del escritorio."
    }
}

/// What the system will ask the first time Folio records.
pub fn mic_permission() -> &'static str {
    if cfg!(windows) {
        "La primera vez que grabes, Windows puede pedirte permiso para el micrófono. Si «Privacidad › Micrófono» lo tiene apagado para las aplicaciones de escritorio, Folio te lleva a ese ajuste."
    } else if cfg!(target_os = "macos") {
        "La primera vez que grabes, macOS te pedirá permiso para usar el micrófono. Se cambia en Ajustes del Sistema › Privacidad y seguridad › Micrófono."
    } else {
        "En Linux no hace falta dar permiso: Folio usa el micrófono a través del servidor de sonido (PipeWire o PulseAudio)."
    }
}

/// What recording the computer's own audio needs.
pub fn system_audio_note() -> &'static str {
    if cfg!(windows) {
        "El audio del equipo se graba sin permisos extra."
    } else if cfg!(target_os = "macos") {
        "Para grabar el audio del equipo, macOS (14.6 o posterior) también pide permiso la primera vez."
    } else {
        "El audio del equipo se graba a través de PipeWire."
    }
}

// -- the old Folio --------------------------------------------------------------------------------

/// A notebook of the old (Flutter) Folio found on this computer. Only read, never written.
#[derive(Clone, Debug)]
pub struct OldVault {
    pub repo: PathBuf,
    pub name: String,
}

/// The old Folio's notebooks on this computer. Debug builds read `FOLIO_OLD_VAULTS_DIR` instead (tests
/// never look at the real ones).
pub fn old_vaults() -> Vec<OldVault> {
    let forced = if cfg!(debug_assertions) { std::env::var_os("FOLIO_OLD_VAULTS_DIR").filter(|v| !v.is_empty()).map(PathBuf::from) } else { None };
    let Some(dir) = forced.or_else(folio_core::default_vaults_dir) else { return Vec::new() };
    folio_core::discover_vaults(&dir)
        .into_iter()
        .map(|repo| {
            let name = folio_core::Vault::open(&repo)
                .ok()
                .and_then(|v| v.display_name())
                .or_else(|| repo.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_else(|| "Libreta".into());
            OldVault { repo, name }
        })
        .collect()
}

/// Debug builds: a path given by the environment instead of the native picker (automated runs).
pub fn test_pick(var: &str) -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(done: bool, step: &str, notebook: Option<&str>, encrypted: bool) -> FirstRunMark {
        FirstRunMark { done, step: step.into(), notebook: notebook.map(str::to_string), name: "Diario".into(), icon: "leaf".into(), encrypted, at_ms: 1 }
    }

    #[test]
    fn no_mark_is_the_first_use_and_an_old_installation_is_left_alone() {
        assert_eq!(decide(None, false, false), Start::FirstRun(None));
        assert_eq!(decide(None, true, false), Start::Legacy);
    }

    #[test]
    fn a_done_mark_never_shows_the_first_use_again() {
        let m = mark(true, "extras", Some("nb"), true);
        assert_eq!(decide(Some(&m), true, true), Start::Normal);
        // every notebook deleted: the short screen, not the first use
        assert_eq!(decide(Some(&m), false, false), Start::NewNotebook);
    }

    #[test]
    fn an_unfinished_mark_resumes_where_it_was() {
        assert_eq!(decide(Some(&mark(false, "welcome", None, true)), false, false), Start::FirstRun(None));
        assert_eq!(decide(Some(&mark(false, "import", None, true)), false, false), Start::FirstRun(None));
        for s in ["name", "protection", "password"] {
            assert_eq!(decide(Some(&mark(false, s, None, true)), false, false), Start::FirstRun(Some(Resume::BeforeNotebook)), "{s}");
        }
        assert_eq!(decide(Some(&mark(false, "key", Some("nb"), true)), true, true), Start::FirstRun(Some(Resume::AtKey)));
        for s in ["look", "device", "extras"] {
            assert_eq!(decide(Some(&mark(false, s, Some("nb"), true)), true, true), Start::FirstRun(Some(Resume::AfterNotebook)), "{s}");
        }
        // a plain notebook has no key step
        assert_eq!(decide(Some(&mark(false, "key", Some("nb"), false)), true, true), Start::FirstRun(Some(Resume::AfterNotebook)));
        // the notebook of the mark was deleted: from the start
        assert_eq!(decide(Some(&mark(false, "look", Some("nb"), true)), true, false), Start::FirstRun(None));
        // an unfinished mark wins over existing notebooks (e.g. one restored from a backup)
        assert_eq!(decide(Some(&mark(false, "device", Some("nb"), true)), true, true), Start::FirstRun(Some(Resume::AfterNotebook)));
    }

    #[test]
    fn wording_names_the_right_system() {
        if cfg!(windows) {
            assert!(autostart_title().ends_with("Windows"));
            assert!(tray_close_title().contains("bandeja"));
        }
        if cfg!(target_os = "macos") {
            assert!(tray_close_title().contains("barra de menús"));
            assert!(autostart_title().ends_with("sesión"));
        }
        assert!(!mic_permission().is_empty() && !system_audio_note().is_empty());
    }
}
