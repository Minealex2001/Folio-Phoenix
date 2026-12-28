//! Which program is meant by what was said.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::Program;

/// Lower case, without accents, and only words: `Cámara (beta)` → `camara beta`.
pub(crate) fn plain(s: &str) -> String {
    let flat: String = s.nfkd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    flat.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Articles and politeness of the six languages: nothing is called so on its own.
#[rustfmt::skip]
const FILLER: &[&str] = &[
    "el", "la", "los", "las", "un", "una", "lo", "l", "els", "les", "en", "o", "os", "as", "um", "uma", "unha", "the", "a", "an", "my", "mi", "meu", "minha",
    "app", "apps", "aplicacion", "aplicacio", "aplicativo", "aplicativu", "aplikazioa", "application", "program", "programa", "de", "del", "do", "da",
    "por", "favor", "please", "si", "us", "plau", "mesedez",
];

/// Who made it or what it is: it does not make a name fit worse («chrome», «Google Chrome»).
#[rustfmt::skip]
const MAKER: &[&str] = &[
    "microsoft", "google", "gnome", "kde", "xfce", "mate", "mozilla", "apple", "adobe", "libreoffice", "web", "browser", "navegador", "app", "desktop", "for", "windows", "mac", "linux",
    "de", "del", "la", "el", "the",
];

/// What the system has a program of its own for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Browser,
    Calculator,
    Editor,
    Files,
    Mail,
    Terminal,
    Settings,
    Camera,
    Photos,
    Store,
}

/// The role, how people call it, and the names such programs have.
#[rustfmt::skip]
const ROLES: &[(Role, &[&str], &[&str])] = &[
    (Role::Browser, &["navegador", "navegador web", "navegador internet", "navegador d internet", "internet", "browser", "web browser", "internet browser", "nabigatzailea", "web nabigatzailea"],
        &["firefox", "chrome", "chromium", "edge", "safari", "brave", "opera", "vivaldi", "librewolf", "zen browser", "epiphany", "gnome web", "falkon", "arc", "duckduckgo", "waterfox", "tor browser"]),
    (Role::Calculator, &["calculadora", "calculator", "calc", "kalkulagailua"], &["calculadora", "calculator", "kalkulagailua", "kcalc", "galculator", "qalculate", "speedcrunch"]),
    (Role::Editor, &["editor", "editor texto", "editor textos", "editor text", "text editor", "bloc notas", "bloc notes", "bloco notas", "notepad", "testu editorea", "testu editore"],
        &["notepad", "bloc de notas", "bloc de notes", "bloco de notas", "textedit", "editor de textos", "editor de texto", "editor de text", "text editor", "testu editorea", "gedit", "kate", "kwrite", "mousepad", "xed", "pluma", "featherpad"]),
    (Role::Files, &["explorador", "explorador archivos", "archivos", "ficheros", "gestor archivos", "administrador archivos", "file explorer", "explorer", "file manager", "files", "finder", "explorador fitxers", "fitxers", "explorador arquivos", "xestor ficheiros", "ficheiros", "arquivos", "gerenciador arquivos", "fitxategiak", "fitxategi arakatzailea"],
        &["explorador de archivos", "file explorer", "finder", "archivos", "files", "fitxers", "ficheiros", "arquivos", "fitxategiak", "dolphin", "thunar", "nemo", "caja", "pcmanfm", "nautilus"]),
    (Role::Mail, &["correo", "correo electronico", "mail", "email", "e mail", "correu", "correu electronic", "correio", "correio eletronico", "posta", "posta elektronikoa"],
        &["outlook", "thunderbird", "mail", "correo", "correu", "correio", "posta", "evolution", "geary", "kmail"]),
    (Role::Terminal, &["terminal", "consola", "console", "simbolo sistema", "linea comandos", "linia ordres", "command prompt", "command line", "terminala"],
        &["terminal", "windows terminal", "konsole", "gnome terminal", "xfce terminal", "powershell", "windows powershell", "command prompt", "simbolo del sistema", "ptyxis", "kitty", "alacritty", "foot", "iterm"]),
    (Role::Settings, &["ajustes", "ajustes sistema", "configuracion", "configuracion sistema", "preferencias", "preferencias sistema", "settings", "system settings", "configuracio", "configuracoes", "configuracoes sistema", "axustes", "ezarpenak", "panel control", "control panel"],
        &["configuracion", "settings", "ajustes", "ajustes del sistema", "system settings", "preferencias del sistema", "system preferences", "configuracio", "configuracoes", "ezarpenak", "axustes", "gestor de configuracion"]),
    (Role::Camera, &["camara", "camera", "kamera"], &["camara", "camera", "kamera", "photo booth", "snapshot", "cheese", "kamoso"]),
    (Role::Photos, &["fotos", "photos", "galeria", "gallery", "imagenes", "argazkiak"], &["fotos", "photos", "argazkiak", "gwenview", "shotwell", "loupe", "visor de imagenes", "image viewer"]),
    (Role::Store, &["tienda", "tienda aplicaciones", "app store", "store", "botiga", "tenda", "loja", "denda", "software"], &["microsoft store", "app store", "software", "gnome software", "ubuntu software", "app center", "discover"]),
];

/// Short names that are not in the long one.
const SHORT: &[(&str, &str)] = &[("vs code", "visual studio code"), ("vscode", "visual studio code"), ("gimp", "gnu image manipulation program"), ("whats", "whatsapp"), ("insta", "instagram"), ("tele", "telegram")];

/// `system`: the program the system has chosen for a role, by `id` or by name, the surest first.
pub(crate) fn best<'a>(all: &'a [Program], said: &str, system: &dyn Fn(Role) -> Vec<String>) -> Option<&'a Program> {
    let said = plain(said);
    let kept: Vec<&str> = said.split(' ').filter(|w| !FILLER.contains(w)).collect();
    let short = kept.join(" ");
    let names: Vec<String> = all.iter().map(|p| plain(&p.name)).collect();
    // What it is called, whole.
    let whole = |said: &str| {
        if said.is_empty() {
            return None;
        }
        let tight = said.replace(' ', "");
        names.iter().position(|n| n == said).or_else(|| names.iter().position(|n| n.replace(' ', "") == tight))
    };
    if let Some(i) = whole(&said).or_else(|| whole(&short)) {
        return Some(&all[i]);
    }
    if short.is_empty() {
        return None;
    }
    if let Some((role, _, known)) = ROLES.iter().find(|r| r.1.contains(&short.as_str())) {
        for d in system(*role) {
            let n = plain(&d);
            if let Some(i) = all.iter().position(|p| p.id == d).or_else(|| names.iter().position(|x| *x == n)) {
                return Some(&all[i]);
            }
        }
        let fits = |n: &str| known.iter().any(|k| n == *k || words(n).filter(|w| !MAKER.contains(w)).eq(words(k)));
        return only(all, &names, names.iter().enumerate().filter(|(_, n)| fits(n)).map(|(i, _)| i));
    }
    let short = SHORT.iter().find(|s| s.0 == short).map_or(short, |s| s.1.to_string());
    let mut top = 0;
    let mut at: Vec<usize> = Vec::new();
    for (i, n) in names.iter().enumerate() {
        let s = score(n, &short);
        if s > top {
            (top, at) = (s, vec![i]);
        } else if s == top && s > 0 {
            at.push(i);
        }
    }
    only(all, &names, at.into_iter())
}

fn words(s: &str) -> impl Iterator<Item = &str> {
    s.split(' ').filter(|w| !w.is_empty())
}

/// The only one there is. The same name twice (a Snap and the one of the system) is the same for who asks.
fn only<'a>(all: &'a [Program], names: &[String], mut at: impl Iterator<Item = usize>) -> Option<&'a Program> {
    let first = at.next()?;
    at.all(|i| names[i] == names[first]).then(|| &all[first])
}

/// How well a name fits; 0: it does not. Both already [`plain`].
fn score(name: &str, said: &str) -> u32 {
    let (n, s): (Vec<&str>, Vec<&str>) = (words(name).collect(), words(said).collect());
    if n.is_empty() || s.is_empty() {
        return 0;
    }
    // What the name has of more: the less, the better. What says who made it hardly counts.
    let extra = |used: &dyn Fn(&str) -> bool| n.iter().filter(|w| !used(w)).map(|w| if MAKER.contains(w) { 1 } else { 10 }).sum::<u32>().min(90);
    if s.iter().all(|w| n.contains(w)) {
        return 400 - extra(&|w| s.contains(&w));
    }
    // «photoshop 2024», when it is called only «Photoshop».
    if n.iter().all(|w| s.contains(w)) && s.len() <= n.len() + 1 && name.len() >= 4 {
        return 300;
    }
    if s.iter().all(|w| w.len() >= 3 && n.iter().any(|x| x.starts_with(w))) {
        return 200 - extra(&|x| s.iter().any(|w| x.starts_with(w)));
    }
    // What the ear wrote: «fotoshop», «spotifi».
    let (a, b) = (name.replace(' ', ""), said.replace(' ', ""));
    let off = [distance(&a, &b)].into_iter().chain(n.iter().map(|w| distance(w, &b))).min().unwrap_or(9);
    let most = match b.chars().count() {
        0..=4 => 0,
        5..=7 => 1,
        _ => 2,
    };
    if off <= most { 100 - 10 * off as u32 } else { 0 }
}

/// Levenshtein.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut before = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let here = (before + usize::from(x != *y)).min(row[j] + 1).min(row[j + 1] + 1);
            before = std::mem::replace(&mut row[j + 1], here);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(names: &[&str]) -> Vec<Program> {
        names.iter().enumerate().map(|(i, n)| Program { name: n.to_string(), id: i.to_string() }).collect()
    }
    fn pick(names: &[&str], said: &str) -> Option<String> {
        best(&all(names), said, &|_| Vec::new()).map(|p| p.name.clone())
    }

    #[test]
    fn what_is_said_and_what_it_is_called() {
        let pc = ["Google Chrome", "Chrome Remote Desktop", "Microsoft Word", "WordPad", "Visual Studio Code", "Visual Studio 2022", "Adobe Photoshop 2024", "Cámara", "WhatsApp", "Spotify", "Calculadora", "Paint", "Paint 3D"];
        for (said, is) in [
            ("chrome", "Google Chrome"),
            ("el Word", "Microsoft Word"),
            ("la cámara", "Cámara"),
            ("camara", "Cámara"),
            ("whats app", "WhatsApp"),
            ("vs code", "Visual Studio Code"),
            ("VSCode", "Visual Studio Code"),
            ("photoshop", "Adobe Photoshop 2024"),
            ("fotoshop", "Adobe Photoshop 2024"),
            ("la calculadora, por favor", "Calculadora"),
            ("calculator", "Calculadora"),
            ("espotify", "Spotify"),
            ("paint", "Paint"),
            ("la aplicación de Spotify", "Spotify"),
        ] {
            assert_eq!(pick(&pc, said).as_deref(), Some(is), "{said}");
        }
        for said in ["visual studio", "", "el", "netflix", "la"] {
            assert_eq!(pick(&pc, said), None, "{said}");
        }
    }

    #[test]
    fn two_that_fit_equally_are_not_guessed() {
        assert_eq!(pick(&["Notas rojas", "Notas verdes"], "notas"), None);
        assert_eq!(pick(&["Firefox", "Firefox"], "firefox").as_deref(), Some("Firefox"));
    }

    #[test]
    fn roles() {
        let two = ["Firefox", "Google Chrome", "Konsole"];
        assert_eq!(pick(&two, "el navegador"), None);
        assert_eq!(best(&all(&two), "el navegador", &|r| if r == Role::Browser { vec!["9".into(), "1".into()] } else { Vec::new() }).unwrap().name, "Google Chrome");
        assert_eq!(best(&all(&two), "browser", &|_| vec!["firefox".into()]).unwrap().name, "Firefox");
        assert_eq!(pick(&["Mozilla Firefox", "Calculadora"], "el navegador de internet").as_deref(), Some("Mozilla Firefox"));
        assert_eq!(pick(&two, "la terminal").as_deref(), Some("Konsole"));
        assert_eq!(pick(&["Bloc de notas", "Notas"], "el editor de texto").as_deref(), Some("Bloc de notas"));
        assert_eq!(pick(&["Archivos", "Ajustes"], "configuración").as_deref(), Some("Ajustes"));
    }
}
