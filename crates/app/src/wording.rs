//! Every piece of UI text that depends on the operating system: what the tray is called («bandeja» on
//! Windows and Linux, «barra de menús» on macOS), the system's name, the file manager, and keyboard
//! shortcuts (Ctrl on Windows and Linux, ⌘ on macOS). The texts live in
//! `crates/i18n/locales/<lang>/shell-wording.ftl`, one message per system. No other file of the app (nor
//! another `.ftl`) writes «bandeja», «Windows», «Explorador» or «Ctrl» in a text: the test at the end of
//! this file fails if one does.
//!
//! Each function has a `*_for(Os)` twin so the three systems' wording is tested on any of them.

use folio_i18n::{tr, tr_static};

/// The system Folio runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Windows,
    MacOs,
    Linux,
}

/// This build's system (BSD and others read like Linux: a freedesktop session).
pub const OS: Os = if cfg!(windows) {
    Os::Windows
} else if cfg!(target_os = "macos") {
    Os::MacOs
} else {
    Os::Linux
};

/// The system whose keys are pressed: a browser on a Mac has a Mac's.
fn keys_os() -> Os {
    if crate::keys::mac() { Os::MacOs } else { OS }
}

/// «la bandeja» / «la barra de menús» (“the tray” / “the menu bar”): where Folio's icon lives, for the
/// middle of a sentence.
pub fn tray_for(os: Os) -> &'static str {
    match os {
        Os::MacOs => tr_static!("shell-wording-tray-macos"),
        Os::Windows => tr_static!("shell-wording-tray-windows"),
        Os::Linux => tr_static!("shell-wording-tray-linux"),
    }
}

fn tray_icon_for(os: Os) -> &'static str {
    match os {
        Os::MacOs => tr_static!("shell-wording-tray-icon-macos"),
        Os::Windows => tr_static!("shell-wording-tray-icon-windows"),
        Os::Linux => tr_static!("shell-wording-tray-icon-linux"),
    }
}

/// The system's name at the start of a sentence: «Windows», «macOS», «El sistema».
pub fn system_subject_for(os: Os) -> &'static str {
    match os {
        Os::Windows => tr_static!("shell-wording-subject-windows"),
        Os::MacOs => tr_static!("shell-wording-subject-macos"),
        Os::Linux => tr_static!("shell-wording-subject-linux"),
    }
}

/// «el Explorador» / «el Finder» / «el gestor de archivos».
#[allow(dead_code)]
pub fn file_manager() -> &'static str {
    file_manager_for(OS)
}

pub fn file_manager_for(os: Os) -> &'static str {
    match os {
        Os::Windows => tr_static!("shell-wording-file-manager-windows"),
        Os::MacOs => tr_static!("shell-wording-file-manager-macos"),
        Os::Linux => tr_static!("shell-wording-file-manager-linux"),
    }
}

/// The system's own name: «Windows», «macOS», «Linux».
pub fn system_name() -> &'static str {
    system_name_for(OS)
}

pub fn system_name_for(os: Os) -> &'static str {
    match os {
        Os::Windows => tr_static!("shell-wording-system-windows"),
        Os::MacOs => tr_static!("shell-wording-system-macos"),
        Os::Linux => tr_static!("shell-wording-system-linux"),
    }
}

/// Where an API key is kept (Quill, `quill/keys.rs`), for the middle of a sentence: «el Administrador
/// de credenciales de Windows» / «el Llavero de macOS» / «el llavero del sistema» (Secret Service).
pub fn key_store() -> &'static str {
    if cfg!(target_arch = "wasm32") {
        return tr_static!("shell-wording-key-store-web");
    }
    key_store_for(OS)
}

pub fn key_store_for(os: Os) -> &'static str {
    match os {
        Os::Windows => tr_static!("shell-wording-key-store-windows"),
        Os::MacOs => tr_static!("shell-wording-key-store-macos"),
        Os::Linux => tr_static!("shell-wording-key-store-linux"),
    }
}

/// The system calendar's name (`syscal.rs`): «Calendario de macOS» / «Calendario de Windows» /
/// «Calendario del sistema» (Linux: GNOME's Evolution Data Server, whatever app shows it).
pub fn system_calendar_name() -> &'static str {
    system_calendar_name_for(OS)
}

pub fn system_calendar_name_for(os: Os) -> &'static str {
    match os {
        Os::Windows => tr_static!("shell-wording-calendar-name-windows"),
        Os::MacOs => tr_static!("shell-wording-calendar-name-macos"),
        Os::Linux => tr_static!("shell-wording-calendar-name-linux"),
    }
}

/// What the system calendar's card in Ajustes › Integraciones reads.
pub fn system_calendar_desc() -> &'static str {
    system_calendar_desc_for(OS)
}

pub fn system_calendar_desc_for(os: Os) -> &'static str {
    match os {
        Os::MacOs => tr_static!("shell-wording-calendar-desc-macos"),
        Os::Windows => tr_static!("shell-wording-calendar-desc-windows"),
        Os::Linux => tr_static!("shell-wording-calendar-desc-linux"),
    }
}

/// How the system asks for the permission, for the first step of «Conectar» (empty: it does not ask).
pub fn system_calendar_prompt() -> &'static str {
    system_calendar_prompt_for(OS)
}

pub fn system_calendar_prompt_for(os: Os) -> &'static str {
    match os {
        Os::MacOs => tr_static!("shell-wording-calendar-prompt-macos"),
        Os::Windows => tr_static!("shell-wording-calendar-prompt-windows"),
        Os::Linux => "",
    }
}

/// The button that starts it: it asks for the permission where there is one.
pub fn system_calendar_go() -> &'static str {
    system_calendar_go_for(OS)
}

pub fn system_calendar_go_for(os: Os) -> &'static str {
    match os {
        Os::MacOs | Os::Windows => tr_static!("shell-wording-calendar-go-allow"),
        Os::Linux => tr_static!("shell-wording-calendar-go-search"),
    }
}

/// Where the user gives the permission back after saying no.
pub fn system_calendar_where_to_allow() -> &'static str {
    system_calendar_where_to_allow_for(OS)
}

pub fn system_calendar_where_to_allow_for(os: Os) -> &'static str {
    match os {
        Os::MacOs => tr_static!("shell-wording-calendar-allow-macos"),
        Os::Windows => tr_static!("shell-wording-calendar-allow-windows"),
        Os::Linux => tr_static!("shell-wording-calendar-allow-linux"),
    }
}

/// The button that shows a folder: «Mostrar en el Explorador» / «Mostrar en el Finder» / «Abrir la carpeta».
pub fn open_in_file_manager() -> &'static str {
    open_in_file_manager_for(OS)
}

pub fn open_in_file_manager_for(os: Os) -> &'static str {
    match os {
        Os::Windows => tr_static!("shell-wording-show-folder-windows"),
        Os::MacOs => tr_static!("shell-wording-show-folder-macos"),
        Os::Linux => tr_static!("shell-wording-show-folder-linux"),
    }
}

/// A shortcut written as `Mod+Mayús+T` (`Mod` is the platform's command key, as `keys::cmd!` binds it):
/// «Ctrl+Mayús+T» on Windows and Linux, «⌘⇧T» on macOS (Apple writes modifiers as symbols, without
/// separators: Human Interface Guidelines › Keyboards). Key names are written in Spanish at the call
/// site (`Mayús`, `Supr`, `Intro`, `clic`) and shown in the interface language («Shift», «Del»…).
pub fn shortcut(keys: &str) -> String {
    shortcut_for(keys_os(), keys)
}

pub fn shortcut_for(os: Os, keys: &str) -> String {
    let parts = key_caps_for(os, keys);
    if os == Os::MacOs { parts.concat() } else { parts.join("+") }
}

/// The same shortcut as separate key caps (for `Kbd` chips): `["Ctrl", "Mayús", "B"]` / `["⌘", "⇧", "B"]`.
pub fn key_caps(keys: &str) -> Vec<&'static str> {
    key_caps_for(keys_os(), keys)
}

pub fn key_caps_for(os: Os, keys: &str) -> Vec<&'static str> {
    let mac = os == Os::MacOs;
    keys.split('+')
        .map(|k| match k {
            "Mod" => {
                if mac {
                    "⌘"
                } else {
                    tr_static!("shell-wording-key-ctrl")
                }
            }
            "Mayús" | "Shift" => {
                if mac {
                    "⇧"
                } else {
                    tr_static!("shell-wording-key-shift")
                }
            }
            "Alt" => {
                if mac {
                    "⌥"
                } else {
                    "Alt"
                }
            }
            "Supr" | "Del" => tr_static!("shell-wording-key-delete"),
            "Intro" | "Enter" => tr_static!("shell-wording-key-enter"),
            "Space" => tr_static!("shell-wording-key-space"),
            "clic" | "click" => tr_static!("shell-wording-key-click"),
            "o arrastra" | "or drag" => tr_static!("shell-wording-key-or-drag"),
            // Leaked once per distinct key name; only a handful of literals ever reach here.
            other => intern(other),
        })
        .collect()
}

pub(crate) fn intern(s: &str) -> &'static str {
    use std::collections::HashSet;
    use std::sync::Mutex;
    static SEEN: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut g = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let set = g.get_or_insert_with(HashSet::new);
    if let Some(k) = set.get(s) {
        return k;
    }
    let k: &'static str = Box::leak(s.to_string().into_boxed_str());
    set.insert(k);
    k
}

// -- whole texts ------------------------------------------------------------------------------------

/// The notification shown the first time closing the window leaves Folio running.
pub fn tray_notice() -> (String, String) {
    tray_notice_for(OS)
}

pub fn tray_notice_for(os: Os) -> (String, String) {
    (tr!("shell-wording-tray-notice-title", tray = tray_for(os)), tr!("shell-wording-tray-notice-body"))
}

pub fn tray_close_title() -> String {
    tray_close_title_for(OS)
}

pub fn tray_close_title_for(os: Os) -> String {
    tr!("shell-wording-tray-close-title", tray = tray_for(os))
}

pub fn tray_close_detail() -> &'static str {
    tray_close_detail_for(OS)
}

pub fn tray_close_detail_for(os: Os) -> &'static str {
    match os {
        Os::MacOs => tr_static!("shell-wording-tray-close-detail-macos"),
        Os::Linux => tr_static!("shell-wording-tray-close-detail-linux"),
        Os::Windows => tr_static!("shell-wording-tray-close-detail-windows"),
    }
}

pub fn minimize_title() -> String {
    minimize_title_for(OS)
}

pub fn minimize_title_for(os: Os) -> String {
    tr!("shell-wording-minimize-title", tray = tray_for(os))
}

pub fn minimize_detail() -> String {
    minimize_detail_for(OS)
}

pub fn minimize_detail_for(os: Os) -> String {
    tr!("shell-wording-minimize-detail", tray = tray_for(os))
}

/// The paragraph above the tray settings.
pub fn tray_intro() -> String {
    tray_intro_for(OS)
}

pub fn tray_intro_for(os: Os) -> String {
    tr!("shell-wording-tray-intro", icon = tray_icon_for(os))
}

pub fn autostart_title() -> &'static str {
    autostart_title_for(OS)
}

pub fn autostart_title_for(os: Os) -> &'static str {
    match os {
        Os::Windows => tr_static!("shell-wording-autostart-title-windows"),
        Os::MacOs | Os::Linux => tr_static!("shell-wording-autostart-title-session"),
    }
}

pub fn autostart_detail() -> String {
    autostart_detail_for(OS)
}

pub fn autostart_detail_for(os: Os) -> String {
    tr!("shell-wording-autostart-detail", tray = tray_for(os))
}

/// Words the settings search matches for the General section (in the interface language).
pub fn general_search_words() -> &'static str {
    match OS {
        Os::Windows => tr_static!("shell-wording-general-words-windows"),
        Os::MacOs => tr_static!("shell-wording-general-words-macos"),
        Os::Linux => tr_static!("shell-wording-general-words-linux"),
    }
}

/// [`general_search_words`] in a given language (the settings search matches every language).
pub fn general_search_words_in(lang: folio_i18n::Lang) -> String {
    let id = match OS {
        Os::Windows => "shell-wording-general-words-windows",
        Os::MacOs => "shell-wording-general-words-macos",
        Os::Linux => "shell-wording-general-words-linux",
    };
    folio_i18n::tr_in(lang, id, None)
}

pub fn system_theme_note() -> &'static str {
    if cfg!(target_arch = "wasm32") {
        return tr_static!("shell-wording-system-theme-note-web");
    }
    system_theme_note_for(OS)
}

pub fn system_theme_note_for(os: Os) -> &'static str {
    match os {
        Os::Windows => tr_static!("shell-wording-system-theme-note-windows"),
        Os::MacOs => tr_static!("shell-wording-system-theme-note-macos"),
        Os::Linux => tr_static!("shell-wording-system-theme-note-linux"),
    }
}

/// Description of the «Tema» setting.
pub fn theme_setting_note() -> &'static str {
    theme_setting_note_for(OS)
}

pub fn theme_setting_note_for(os: Os) -> &'static str {
    match os {
        Os::Windows => tr_static!("shell-wording-theme-note-windows"),
        Os::MacOs => tr_static!("shell-wording-theme-note-macos"),
        Os::Linux => tr_static!("shell-wording-theme-note-linux"),
    }
}

/// What the system will ask the first time Folio records.
pub fn mic_permission() -> &'static str {
    mic_permission_for(OS)
}

pub fn mic_permission_for(os: Os) -> &'static str {
    match os {
        Os::Windows => tr_static!("shell-wording-mic-permission-windows"),
        Os::MacOs => tr_static!("shell-wording-mic-permission-macos"),
        Os::Linux => tr_static!("shell-wording-mic-permission-linux"),
    }
}

/// The microphone was refused (meeting problem card).
pub fn mic_refused() -> String {
    mic_refused_for(OS)
}

pub fn mic_refused_for(os: Os) -> String {
    let fix = match os {
        Os::Windows => String::new(),
        Os::MacOs => format!(" {}", tr!("shell-wording-mic-refused-fix-macos")),
        Os::Linux => format!(" {}", tr!("shell-wording-mic-refused-fix-linux")),
    };
    format!("{}{fix}", tr!("shell-wording-mic-refused", system = system_subject_for(os)))
}

/// No microphone at all (meeting problem card).
pub fn no_mic() -> String {
    no_mic_for(OS)
}

pub fn no_mic_for(os: Os) -> String {
    tr!("shell-wording-no-mic", system = system_subject_for(os))
}

/// An empty device list in the meeting settings.
pub fn no_devices() -> String {
    no_devices_for(OS)
}

pub fn no_devices_for(os: Os) -> String {
    tr!("shell-wording-no-devices", system = system_subject_for(os))
}

/// The checklist item that teaches search.
pub fn search_hint() -> &'static str {
    match keys_os() {
        Os::MacOs => tr_static!("shell-wording-search-hint-macos"),
        Os::Windows | Os::Linux => tr_static!("shell-wording-search-hint-other"),
    }
}

/// The task the first-week page seeds about search.
pub fn search_task() -> &'static str {
    match keys_os() {
        Os::MacOs => tr_static!("shell-wording-search-task-macos"),
        Os::Windows | Os::Linux => tr_static!("shell-wording-search-task-other"),
    }
}

// -- Desbloqueo rápido (quick_unlock.rs): the words depend on what protects the key, not only on the system.

use crate::quick_unlock::Method;

/// The method as a title: «Windows Hello», «Touch ID», «Contraseña del Mac», «Llavero del sistema».
pub fn quick_title(m: Method) -> &'static str {
    match m {
        Method::WindowsHello => tr_static!("shell-wording-quick-title-hello"),
        Method::TouchId => tr_static!("shell-wording-quick-title-touch-id"),
        Method::MacPassword => tr_static!("shell-wording-quick-title-mac-password"),
        Method::Keyring => tr_static!("shell-wording-quick-title-keyring"),
    }
}

/// The unlock screen's button.
pub fn quick_button(m: Method) -> &'static str {
    match m {
        Method::WindowsHello => tr_static!("shell-wording-quick-button-hello"),
        Method::TouchId => tr_static!("shell-wording-quick-button-touch-id"),
        Method::MacPassword => tr_static!("shell-wording-quick-button-mac-password"),
        Method::Keyring => tr_static!("shell-wording-quick-button-keyring"),
    }
}

/// What the row in Ajustes says when the method is available.
pub fn quick_detail(m: Method) -> &'static str {
    match m {
        Method::WindowsHello => tr_static!("shell-wording-quick-detail-hello"),
        Method::TouchId => tr_static!("shell-wording-quick-detail-touch-id"),
        Method::MacPassword => tr_static!("shell-wording-quick-detail-mac-password"),
        Method::Keyring => tr_static!("shell-wording-quick-detail-keyring"),
    }
}

/// While the system's dialog is open.
pub fn quick_waiting(m: Method) -> String {
    match m {
        Method::WindowsHello => tr!("shell-wording-quick-waiting-hello"),
        Method::TouchId | Method::MacPassword => tr!("shell-wording-quick-waiting-mac"),
        Method::Keyring => tr!("shell-wording-quick-waiting-keyring"),
    }
}

#[allow(dead_code)] // used by one system's module (quick_unlock/*.rs)
pub fn quick_no_keyring() -> &'static str {
    tr_static!("shell-wording-quick-no-keyring")
}

#[allow(dead_code)] // used by one system's module (quick_unlock/*.rs)
pub fn quick_mac_no_password() -> &'static str {
    tr_static!("shell-wording-quick-mac-no-password")
}

#[allow(dead_code)] // used by one system's module (quick_unlock/*.rs)
pub fn quick_hello_missing() -> &'static str {
    tr_static!("shell-wording-quick-hello-missing")
}

#[allow(dead_code)] // used by one system's module (quick_unlock/*.rs)
pub fn quick_hello_locked() -> &'static str {
    tr_static!("shell-wording-quick-hello-locked")
}

#[allow(dead_code)] // used by one system's module (quick_unlock/*.rs)
pub fn quick_hello_error() -> &'static str {
    tr_static!("shell-wording-quick-hello-error")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Os; 3] = [Os::Windows, Os::MacOs, Os::Linux];

    #[test]
    fn each_system_gets_its_own_words() {
        assert_eq!(tray_for(Os::MacOs), "la barra de menús");
        assert_eq!(tray_for(Os::Linux), "la bandeja");
        assert_eq!(file_manager_for(Os::MacOs), "el Finder");
        assert_eq!(open_in_file_manager_for(Os::Windows), "Mostrar en el Explorador");
        assert_eq!(open_in_file_manager_for(Os::MacOs), "Mostrar en el Finder");
        assert_eq!(open_in_file_manager_for(Os::Linux), "Abrir la carpeta");
        assert_eq!(shortcut_for(Os::Windows, "Mod+Mayús+T"), "Ctrl+Mayús+T");
        assert_eq!(shortcut_for(Os::Linux, "Mod+K"), "Ctrl+K");
        assert_eq!(shortcut_for(Os::MacOs, "Mod+Mayús+T"), "⌘⇧T");
        assert_eq!(key_caps_for(Os::MacOs, "Mod+Alt+B"), ["⌘", "⌥", "B"]);
        assert_eq!(autostart_title_for(Os::Windows), "Abrir Folio al iniciar Windows");
        assert_eq!(autostart_title_for(Os::MacOs), "Abrir Folio al iniciar sesión");
        assert_eq!(key_store_for(Os::MacOs), "el Llavero de macOS");
        assert!(key_store_for(Os::Windows).contains("Windows"));
        assert!(!key_store_for(Os::Linux).contains("Windows"));
        for os in ALL {
            let mac = os == Os::MacOs;
            for text in [tray_close_title_for(os), minimize_title_for(os), minimize_detail_for(os), tray_intro_for(os), autostart_detail_for(os), tray_notice_for(os).0, tray_close_detail_for(os).into()] {
                assert_eq!(text.contains("bandeja"), !mac, "{os:?}: {text}");
                assert_eq!(text.contains("barra de menús"), mac, "{os:?}: {text}");
            }
            for text in [system_calendar_desc_for(os), system_calendar_name_for(os)] {
                assert_eq!(text.contains("Windows"), os == Os::Windows, "{os:?}: {text}");
            }
            for text in [system_calendar_desc_for(os), system_calendar_name_for(os)] {
                assert_eq!(text.contains("Mac") || text.contains("macOS"), mac, "{os:?}: {text}");
            }
            // The macOS prompt says «acceso completo»: Folio tells the user before it shows.
            assert_eq!(system_calendar_prompt_for(os).contains("acceso completo"), mac);
            for text in [mic_refused_for(os), no_mic_for(os), no_devices_for(os), system_theme_note_for(os).into(), theme_setting_note_for(os).into(), mic_permission_for(os).into()] {
                assert_eq!(text.contains("Windows"), os == Os::Windows, "{os:?}: {text}");
            }
        }
    }

    /// Fails when a text in the app's sources names the tray, Windows, its Explorer or Ctrl directly
    /// instead of asking this module. Only string literals are read (comments and identifiers may say
    /// anything); `#[cfg(test)]` modules, diagnostics for the log (`eprintln!` and the `"area: event"` names of `folio-log`) and Windows-only system
    /// names (registry paths, window classes) are not UI text.
    #[test]
    fn no_ui_text_hard_codes_a_system() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut bad = Vec::new();
        let mut files = Vec::new();
        let mut stack = vec![dir.clone()];
        while let Some(d) = stack.pop() {
            for e in folio_store::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    files.push(p);
                }
            }
        }
        assert!(files.len() > 50, "the sources were found");
        for f in files {
            let rel = f.strip_prefix(&dir).unwrap().to_string_lossy().replace('\\', "/");
            if rel == "wording.rs" {
                continue;
            }
            let src = folio_store::fs::read_to_string(&f).unwrap();
            for (line_no, lit) in string_literals(&src) {
                let line = src.lines().nth(line_no - 1).unwrap_or("");
                if line.contains("eprintln!") || is_log_event(&lit) || ALLOWED.iter().any(|a| lit == *a) {
                    continue;
                }
                let lower = lit.to_lowercase();
                let hit = (lower.contains("bandeja") && !lit.contains("Bandeja de entrada"))
                    || lit.contains("Windows")
                    || lit.contains("Explorador")
                    || lit.contains("Ctrl");
                if hit {
                    bad.push(format!("{rel}:{line_no}: {lit:?}"));
                }
            }
        }
        assert!(bad.is_empty(), "use crate::wording for these texts:\n{}", bad.join("\n"));
    }

    /// The same rule for the translation files: only `shell-wording.ftl` may name the tray, the
    /// system, its file manager or Ctrl (in any language); everything else asks `crate::wording`.
    #[test]
    fn no_ftl_hard_codes_a_system() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../i18n/locales");
        let mut bad = Vec::new();
        let mut n = 0;
        for lang in folio_store::fs::read_dir(&root).unwrap().flatten() {
            let code = lang.file_name().to_string_lossy().to_string();
            for e in folio_store::fs::read_dir(lang.path()).unwrap().flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if !name.ends_with(".ftl") || name == "shell-wording.ftl" {
                    continue;
                }
                n += 1;
                let text = folio_store::fs::read_to_string(e.path()).unwrap();
                for (i, line) in text.lines().enumerate() {
                    if line.trim_start().starts_with('#') {
                        continue;
                    }
                    let Some((id, value)) = line.split_once(" = ") else { continue };
                    // Texts about the system itself, not about where Folio lives or which key to press.
                    const NAMES_THE_SYSTEM: [&str; 1] = ["store-update-apply-wrong-os-installer"];
                    if !id.starts_with(|c: char| c.is_ascii_lowercase()) || NAMES_THE_SYSTEM.contains(&id) {
                        continue;
                    }
                    let lower = value.to_lowercase();
                    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).collect();
                    let hit = value.contains("Windows")
                        || value.contains("Ctrl")
                        || (code == "es" && ((lower.contains("bandeja") && !value.contains("Bandeja de entrada")) || value.contains("Explorador")))
                        || (code == "ca" && lower.contains("safata") && !value.contains("Safata d'entrada"))
                        || (code == "eu" && lower.contains("erretilu"))
                        || (code == "gl" && lower.contains("bandexa"))
                        || (code == "pt" && lower.contains("bandeja"))
                        || (code == "en" && (words.contains(&"tray") || words.contains(&"finder") || value.contains("Explorer") || lower.contains("menu bar")));
                    if hit {
                        bad.push(format!("{code}/{name}:{}: {value}", i + 1));
                    }
                }
            }
        }
        assert!(n > 2, "the translation files were found");
        assert!(bad.is_empty(), "use crate::wording for these texts:\n{}", bad.join("\n"));
    }

    #[test]
    fn english_wording_has_its_own_words() {
        use folio_i18n::{tr_in, Lang};
        assert_eq!(tr_in(Lang::En, "shell-wording-tray-macos", None), "the menu bar");
        assert_eq!(tr_in(Lang::En, "shell-wording-show-folder-macos", None), "Show in Finder");
        assert_eq!(tr_in(Lang::En, "shell-wording-key-shift", None), "Shift");
    }

    /// Not UI text: names the system itself reads.
    const ALLOWED: &[&str] = &[r"Software\Microsoft\Windows\CurrentVersion\Run"];

    /// An entry of Folio's log (`"<área>: <qué pasa>"`, see `folio-log`): for whoever reads the log, not
    /// UI text.
    fn is_log_event(lit: &str) -> bool {
        lit.split_once(": ").is_some_and(|(area, _)| !area.is_empty() && area.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
    }

    /// The string literals of a Rust source (normal and raw), with the line each starts on, outside
    /// comments and outside `#[cfg(test)]` modules.
    fn string_literals(src: &str) -> Vec<(usize, String)> {
        let b = src.as_bytes();
        let (mut i, mut line, mut out) = (0, 1, Vec::new());
        let test_mod = src.find("#[cfg(test)]\nmod tests").unwrap_or(b.len());
        while i < b.len().min(test_mod) {
            let c = b[i];
            if c == b'\n' {
                line += 1;
                i += 1;
            } else if src[i..].starts_with("//") {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            } else if src[i..].starts_with("/*") {
                let end = src[i + 2..].find("*/").map(|e| i + 2 + e + 2).unwrap_or(b.len());
                line += src[i..end].matches('\n').count();
                i = end;
            } else if c == b'\'' {
                // a char literal ('"', '\'') or a lifetime: skip the char literal whole
                if let Some(len) = src[i + 1..].find('\'').filter(|&n| n <= 4 && !src[i + 1..i + 1 + n].contains(['\n', ' ', '<', '>', ','])) {
                    i += len + 2;
                } else {
                    i += 1;
                }
            } else if c == b'r' && (src[i + 1..].starts_with('"') || src[i + 1..].starts_with("#\"") || src[i + 1..].starts_with("##\"")) && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) {
                let hashes = src[i + 1..].bytes().take_while(|&h| h == b'#').count();
                let start = i + 1 + hashes + 1;
                let close = format!("\"{}", "#".repeat(hashes));
                let end = src[start..].find(&close).map(|e| start + e).unwrap_or(b.len());
                out.push((line, src[start..end].to_string()));
                line += src[start..end].matches('\n').count();
                i = end + close.len();
            } else if c == b'"' {
                let mut j = i + 1;
                while j < b.len() && b[j] != b'"' {
                    if b[j] == b'\\' {
                        j += 1;
                    }
                    j += 1;
                }
                let j = j.min(b.len());
                out.push((line, src[i + 1..j].to_string()));
                line += src[i + 1..j].matches('\n').count();
                i = j + 1;
            } else {
                i += 1;
            }
        }
        out
    }

    #[test]
    fn the_scanner_reads_literals_not_comments() {
        let src = "// \"Ctrl\" in a comment\nlet a = \"uno\"; let c = '\"'; let r = r#\"dos \"x\"\"#;\n/* \"tres\" */ let d = \"cu\\\"atro\";";
        let lits: Vec<String> = string_literals(src).into_iter().map(|l| l.1).collect();
        assert_eq!(lits, ["uno", "dos \"x\"", "cu\\\"atro"]);
    }
}
