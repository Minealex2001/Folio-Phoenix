//! Every piece of UI text that depends on the operating system: what the tray is called («bandeja» on
//! Windows and Linux, «barra de menús» on macOS), the system's name, the file manager, and keyboard
//! shortcuts (Ctrl on Windows and Linux, ⌘ on macOS). No other file of the app writes «bandeja»,
//! «Windows», «Explorador» or «Ctrl» in a text: the test at the end of this file fails if one does.
//!
//! Each function has a `*_for(Os)` twin so the three systems' wording is tested on any of them.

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

/// «la bandeja» / «la barra de menús»: where Folio's icon lives, for the middle of a sentence.
pub fn tray_for(os: Os) -> &'static str {
    match os {
        Os::MacOs => "la barra de menús",
        Os::Windows | Os::Linux => "la bandeja",
    }
}

/// The system's name at the start of a sentence: «Windows», «macOS», «El sistema».
pub fn system_subject_for(os: Os) -> &'static str {
    match os {
        Os::Windows => "Windows",
        Os::MacOs => "macOS",
        Os::Linux => "El sistema",
    }
}

/// «el Explorador» / «el Finder» / «el gestor de archivos».
#[allow(dead_code)]
pub fn file_manager() -> &'static str {
    file_manager_for(OS)
}

pub fn file_manager_for(os: Os) -> &'static str {
    match os {
        Os::Windows => "el Explorador",
        Os::MacOs => "el Finder",
        Os::Linux => "el gestor de archivos",
    }
}

/// The system's own name: «Windows», «macOS», «Linux».
pub fn system_name() -> &'static str {
    system_name_for(OS)
}

pub fn system_name_for(os: Os) -> &'static str {
    match os {
        Os::Windows => "Windows",
        Os::MacOs => "macOS",
        Os::Linux => "Linux",
    }
}

/// Where an API key is kept (Quill, `quill/keys.rs`), for the middle of a sentence: «el Administrador
/// de credenciales de Windows» / «el Llavero de macOS» / «el llavero del sistema» (Secret Service).
pub fn key_store() -> &'static str {
    key_store_for(OS)
}

pub fn key_store_for(os: Os) -> &'static str {
    match os {
        Os::Windows => "el Administrador de credenciales de Windows",
        Os::MacOs => "el Llavero de macOS",
        Os::Linux => "el llavero del sistema",
    }
}

/// The system calendar's name (`syscal.rs`): «Calendario de macOS» / «Calendario de Windows» /
/// «Calendario del sistema» (Linux: GNOME's Evolution Data Server, whatever app shows it).
pub fn system_calendar_name() -> &'static str {
    system_calendar_name_for(OS)
}

pub fn system_calendar_name_for(os: Os) -> &'static str {
    match os {
        Os::Windows => "Calendario de Windows",
        Os::MacOs => "Calendario de macOS",
        Os::Linux => "Calendario del sistema",
    }
}

/// What the system calendar's card in Ajustes › Integraciones reads.
pub fn system_calendar_desc() -> &'static str {
    system_calendar_desc_for(OS)
}

pub fn system_calendar_desc_for(os: Os) -> &'static str {
    match os {
        Os::MacOs => "Las cuentas que ya tienes en Calendario del Mac, también Exchange u Outlook del trabajo.",
        Os::Windows => "Los calendarios de las cuentas que tienes añadidas en Windows.",
        Os::Linux => "Los calendarios de GNOME Calendar y Evolution, con sus cuentas.",
    }
}

/// How the system asks for the permission, for the first step of «Conectar» (empty: it does not ask).
pub fn system_calendar_prompt() -> &'static str {
    system_calendar_prompt_for(OS)
}

pub fn system_calendar_prompt_for(os: Os) -> &'static str {
    match os {
        Os::MacOs => {
            "macOS te preguntará si Folio puede acceder a tus calendarios. La ventana habla de «acceso completo» porque macOS no tiene un permiso solo de lectura, pero Folio solo lee."
        }
        Os::Windows => "Windows puede preguntarte si Folio puede acceder a tu calendario.",
        Os::Linux => "",
    }
}

/// The button that starts it: it asks for the permission where there is one.
pub fn system_calendar_go() -> &'static str {
    system_calendar_go_for(OS)
}

pub fn system_calendar_go_for(os: Os) -> &'static str {
    match os {
        Os::MacOs | Os::Windows => "Dar acceso",
        Os::Linux => "Buscar calendarios",
    }
}

/// Where the user gives the permission back after saying no.
pub fn system_calendar_where_to_allow() -> &'static str {
    system_calendar_where_to_allow_for(OS)
}

pub fn system_calendar_where_to_allow_for(os: Os) -> &'static str {
    match os {
        Os::MacOs => "Dale permiso en Ajustes del Sistema › Privacidad y seguridad › Calendarios y vuelve a comprobarlo.",
        Os::Windows => "Dale permiso en Configuración › Privacidad y seguridad › Calendario y vuelve a comprobarlo.",
        Os::Linux => "Comprueba que el calendario del sistema está en marcha y vuelve a comprobarlo.",
    }
}

/// The button that shows a folder: «Mostrar en el Explorador» / «Mostrar en el Finder» / «Abrir la carpeta».
pub fn open_in_file_manager() -> &'static str {
    open_in_file_manager_for(OS)
}

pub fn open_in_file_manager_for(os: Os) -> &'static str {
    match os {
        Os::Windows => "Mostrar en el Explorador",
        Os::MacOs => "Mostrar en el Finder",
        Os::Linux => "Abrir la carpeta",
    }
}

/// A shortcut written as `Mod+Mayús+T` (`Mod` is the platform's command key, as `keys::cmd!` binds it):
/// «Ctrl+Mayús+T» on Windows and Linux, «⌘⇧T» on macOS (Apple writes modifiers as symbols, without
/// separators: Human Interface Guidelines › Keyboards).
pub fn shortcut(keys: &str) -> String {
    shortcut_for(OS, keys)
}

pub fn shortcut_for(os: Os, keys: &str) -> String {
    let parts = key_caps_for(os, keys);
    if os == Os::MacOs { parts.concat() } else { parts.join("+") }
}

/// The same shortcut as separate key caps (for `Kbd` chips): `["Ctrl", "Mayús", "B"]` / `["⌘", "⇧", "B"]`.
pub fn key_caps(keys: &str) -> Vec<&'static str> {
    key_caps_for(OS, keys)
}

pub fn key_caps_for(os: Os, keys: &str) -> Vec<&'static str> {
    let mac = os == Os::MacOs;
    keys.split('+')
        .map(|k| match k {
            "Mod" => {
                if mac {
                    "⌘"
                } else {
                    "Ctrl"
                }
            }
            "Mayús" => {
                if mac {
                    "⇧"
                } else {
                    "Mayús"
                }
            }
            "Alt" => {
                if mac {
                    "⌥"
                } else {
                    "Alt"
                }
            }
            // Leaked once per distinct key name; only a handful of literals ever reach here.
            other => intern(other),
        })
        .collect()
}

fn intern(s: &str) -> &'static str {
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
    (format!("Folio sigue en {}", tray_for(os)), "Cerrar la ventana no cierra Folio. Para salir del todo, usa «Salir de Folio» en el menú de este icono.".into())
}

pub fn tray_close_title() -> String {
    tray_close_title_for(OS)
}

pub fn tray_close_title_for(os: Os) -> String {
    format!("Seguir en {} al cerrar la ventana", tray_for(os))
}

pub fn tray_close_detail() -> &'static str {
    tray_close_detail_for(OS)
}

pub fn tray_close_detail_for(os: Os) -> &'static str {
    match os {
        Os::MacOs => "Cerrar la ventana no cierra Folio. Para salir del todo, usa el menú de su icono en la barra de menús.",
        Os::Linux => {
            "Cerrar la ventana no cierra Folio. Para salir del todo, usa el menú del icono de la bandeja. En GNOME, el icono solo se ve con la extensión AppIndicator."
        }
        Os::Windows => "Cerrar la ventana no cierra Folio. Para salir del todo, usa el menú del icono de la bandeja.",
    }
}

pub fn minimize_title() -> String {
    minimize_title_for(OS)
}

pub fn minimize_title_for(os: Os) -> String {
    format!("Minimizar a {}", tray_for(os))
}

pub fn minimize_detail() -> String {
    minimize_detail_for(OS)
}

pub fn minimize_detail_for(os: Os) -> String {
    format!("Al minimizar, la ventana se oculta y Folio queda en {}.", tray_for(os))
}

/// The paragraph above the tray settings.
pub fn tray_intro() -> String {
    tray_intro_for(OS)
}

pub fn tray_intro_for(os: Os) -> String {
    let icon = match os {
        Os::MacOs => "el icono de la barra de menús",
        Os::Windows | Os::Linux => "el icono de la bandeja",
    };
    format!("Folio puede seguir disponible con la ventana cerrada: {icon} abre la búsqueda, empieza una reunión o la detiene.")
}

pub fn autostart_title() -> &'static str {
    autostart_title_for(OS)
}

pub fn autostart_title_for(os: Os) -> &'static str {
    match os {
        Os::Windows => "Abrir Folio al iniciar Windows",
        Os::MacOs | Os::Linux => "Abrir Folio al iniciar sesión",
    }
}

pub fn autostart_detail() -> String {
    autostart_detail_for(OS)
}

pub fn autostart_detail_for(os: Os) -> String {
    format!("Arranca en {}, sin ventana.", tray_for(os))
}

/// Words the settings search matches for the General section.
pub const fn general_search_words() -> &'static str {
    match OS {
        Os::Windows => "bandeja segundo plano cerrar minimizar iniciar windows arranque registro log informes fallo error privacidad",
        Os::MacOs => "barra de menús bandeja segundo plano cerrar minimizar iniciar sesión arranque macos registro log informes fallo error privacidad",
        Os::Linux => "bandeja segundo plano cerrar minimizar iniciar sesión arranque linux registro log informes fallo error privacidad",
    }
}

pub fn system_theme_note() -> &'static str {
    system_theme_note_for(OS)
}

pub fn system_theme_note_for(os: Os) -> &'static str {
    match os {
        Os::Windows => "«Sistema» sigue el modo claro u oscuro de Windows.",
        Os::MacOs => "«Sistema» sigue el modo claro u oscuro de macOS.",
        Os::Linux => "«Sistema» sigue el modo claro u oscuro del escritorio.",
    }
}

/// Description of the «Tema» setting.
pub fn theme_setting_note() -> &'static str {
    theme_setting_note_for(OS)
}

pub fn theme_setting_note_for(os: Os) -> &'static str {
    match os {
        Os::Windows => "Sistema sigue el modo claro u oscuro de Windows.",
        Os::MacOs => "Sistema sigue el modo claro u oscuro de macOS.",
        Os::Linux => "Sistema sigue el modo claro u oscuro del escritorio.",
    }
}

/// What the system will ask the first time Folio records.
pub fn mic_permission() -> &'static str {
    mic_permission_for(OS)
}

pub fn mic_permission_for(os: Os) -> &'static str {
    match os {
        Os::Windows => {
            "La primera vez que grabes, Windows puede pedirte permiso para el micrófono. Si «Privacidad › Micrófono» lo tiene apagado para las aplicaciones de escritorio, Folio te lleva a ese ajuste."
        }
        Os::MacOs => "La primera vez que grabes, macOS te pedirá permiso para usar el micrófono. Se cambia en Ajustes del Sistema › Privacidad y seguridad › Micrófono.",
        Os::Linux => "En Linux no hace falta dar permiso: Folio usa el micrófono a través del servidor de sonido (PipeWire o PulseAudio).",
    }
}

/// The microphone was refused (meeting problem card).
pub fn mic_refused() -> String {
    mic_refused_for(OS)
}

pub fn mic_refused_for(os: Os) -> String {
    let fix = match os {
        Os::Windows => "",
        Os::MacOs => " Se permite en Ajustes del Sistema › Privacidad y seguridad › Micrófono.",
        Os::Linux => " Comprueba los permisos del servidor de sonido (PipeWire o PulseAudio).",
    };
    format!("{} no deja que Folio use el micrófono. Nada se ha grabado.{fix}", system_subject_for(os))
}

/// No microphone at all (meeting problem card).
pub fn no_mic() -> String {
    no_mic_for(OS)
}

pub fn no_mic_for(os: Os) -> String {
    format!("{} no encuentra ningún micrófono. Conecta uno, o graba solo el audio del sistema.", system_subject_for(os))
}

/// An empty device list in the meeting settings.
pub fn no_devices() -> String {
    no_devices_for(OS)
}

pub fn no_devices_for(os: Os) -> String {
    format!("{} no encuentra ninguno", system_subject_for(os))
}

/// The checklist item that teaches search.
pub fn search_hint() -> &'static str {
    match OS {
        Os::MacOs => "Buscar con ⌘K",
        Os::Windows | Os::Linux => "Buscar con Ctrl+K",
    }
}

/// The task the first-week page seeds about search.
pub fn search_task() -> &'static str {
    match OS {
        Os::MacOs => "Probar ⌘K para buscar",
        Os::Windows | Os::Linux => "Probar Ctrl+K para buscar",
    }
}

// -- Desbloqueo rápido (quick_unlock.rs): the words depend on what protects the key, not only on the system.

use crate::quick_unlock::Method;

/// The method as a title: «Windows Hello», «Touch ID», «Contraseña del Mac», «Llavero del sistema».
pub fn quick_title(m: Method) -> &'static str {
    match m {
        Method::WindowsHello => "Windows Hello",
        Method::TouchId => "Touch ID",
        Method::MacPassword => "Contraseña del Mac",
        Method::Keyring => "Llavero del sistema",
    }
}

/// The unlock screen's button.
pub fn quick_button(m: Method) -> &'static str {
    match m {
        Method::WindowsHello => "Usar Windows Hello",
        Method::TouchId => "Usar Touch ID",
        Method::MacPassword => "Usar la contraseña del Mac",
        Method::Keyring => "Abrir con el llavero",
    }
}

/// What the row in Ajustes says when the method is available.
pub fn quick_detail(m: Method) -> &'static str {
    match m {
        Method::WindowsHello => "Abre esta libreta con tu huella, tu rostro o tu PIN de Windows. La contraseña sigue funcionando.",
        Method::TouchId => "Abre esta libreta con Touch ID o con la contraseña de tu Mac. La contraseña de la libreta sigue funcionando.",
        Method::MacPassword => "Abre esta libreta con la contraseña de tu Mac (este Mac no tiene Touch ID). La contraseña de la libreta sigue funcionando.",
        Method::Keyring => "Linux no ofrece huella: la libreta se abre con el llavero de tu sesión, sin preguntarte mientras la sesión esté abierta. Un programa que se ejecute con tu usuario podría leer esa llave. La contraseña sigue funcionando.",
    }
}

/// While the system's dialog is open.
pub fn quick_waiting(m: Method) -> String {
    match m {
        Method::WindowsHello => "Esperando a Windows Hello…".into(),
        Method::TouchId | Method::MacPassword => "Esperando a que macOS compruebe que eres tú…".into(),
        Method::Keyring => "Pidiendo la llave al llavero del sistema…".into(),
    }
}

#[allow(dead_code)] // used by one system's module (quick_unlock/*.rs)
pub fn quick_no_keyring() -> &'static str {
    "No hay ningún llavero en marcha (Secret Service: GNOME Keyring, KWallet o KeePassXC). Instala o abre uno para usarlo."
}

#[allow(dead_code)] // used by one system's module (quick_unlock/*.rs)
pub fn quick_mac_no_password() -> &'static str {
    "Este Mac no tiene contraseña de inicio de sesión ni Touch ID, así que macOS no puede comprobar que eres tú."
}

#[allow(dead_code)] // used by one system's module (quick_unlock/*.rs)
pub fn quick_hello_missing() -> &'static str {
    "Windows Hello no está configurado en este equipo. Configúralo en Configuración › Cuentas › Opciones de inicio de sesión."
}

#[allow(dead_code)] // used by one system's module (quick_unlock/*.rs)
pub fn quick_hello_locked() -> &'static str {
    "Windows Hello está bloqueado por demasiados intentos. Desbloquéalo con tu PIN y vuelve a probar."
}

#[allow(dead_code)] // used by one system's module (quick_unlock/*.rs)
pub fn quick_hello_error() -> &'static str {
    "Windows Hello no pudo completar la operación"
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
            for e in std::fs::read_dir(&d).unwrap().flatten() {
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
            let src = std::fs::read_to_string(&f).unwrap();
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

    /// Not UI text: names the system itself reads, and the name of the system's calendar store, a fixed
    /// word for the log.
    const ALLOWED: &[&str] = &[r"Software\Microsoft\Windows\CurrentVersion\Run", "almacén de citas de Windows"];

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
