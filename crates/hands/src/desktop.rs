//! `.desktop` files, as in the Desktop Entry Specification 1.5
//! (`https://specifications.freedesktop.org/desktop-entry-spec/latest/`).

use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Entry {
    /// In the language of the system.
    pub name: String,
    pub exec: String,
    pub try_exec: String,
    pub icon: String,
    /// The folder it starts in.
    pub path: String,
    pub terminal: bool,
    pub dbus: bool,
    /// Not in the menu: `NoDisplay`, `Hidden`, another desktop's, or not a program.
    pub hidden: bool,
}

/// `lang`: `es_ES.UTF-8`; `desktops`: `XDG_CURRENT_DESKTOP`, already split.
pub(crate) fn parse(text: &str, lang: &str, desktops: &[&str]) -> Option<Entry> {
    let mut keys: HashMap<&str, &str> = HashMap::new();
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            if inside {
                break;
            }
            inside = line == "[Desktop Entry]";
        } else if inside && !line.starts_with('#') && let Some((k, v)) = line.split_once('=') {
            keys.entry(k.trim_end()).or_insert(v.trim_start());
        }
    }
    let get = |k: &str| keys.get(k).map(|v| unescape(v)).unwrap_or_default();
    let yes = |k: &str| keys.get(k).is_some_and(|v| *v == "true" || *v == "1");
    let any = |k: &str| keys.get(k).map(|v| v.split(';').any(|d| desktops.iter().any(|x| x.eq_ignore_ascii_case(d))));
    let name = tags(lang).into_iter().map(|t| get(&format!("Name[{t}]"))).find(|n| !n.is_empty()).unwrap_or_else(|| get("Name"));
    if name.is_empty() {
        return None;
    }
    Some(Entry {
        name,
        exec: get("Exec"),
        try_exec: get("TryExec"),
        icon: get("Icon"),
        path: get("Path"),
        terminal: yes("Terminal"),
        dbus: yes("DBusActivatable"),
        hidden: get("Type") != "Application" || yes("NoDisplay") || yes("Hidden") || any("OnlyShowIn") == Some(false) || any("NotShowIn") == Some(true),
    })
}

/// `es_ES.UTF-8@euro` → `es_ES@euro`, `es_ES`, `es@euro`, `es`.
fn tags(lang: &str) -> Vec<String> {
    let (rest, modifier) = lang.split_once('@').unwrap_or((lang, ""));
    let rest = rest.split('.').next().unwrap_or("");
    let main = rest.split('_').next().unwrap_or("");
    let mut out = Vec::new();
    for l in [rest, main] {
        if !modifier.is_empty() {
            out.push(format!("{l}@{modifier}"));
        }
        out.push(l.to_string());
    }
    out
}

fn unescape(v: &str) -> String {
    let mut out = String::new();
    let mut it = v.chars();
    while let Some(c) = it.next() {
        match (c, c == '\\') {
            (_, true) => match it.next() {
                Some('s') => out.push(' '),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                // Exec has escapes of its own (`\"`): they are read later.
                Some(o) => out.extend(['\\', o]),
                None => out.push('\\'),
            },
            _ => out.push(c),
        }
    }
    out
}

impl Entry {
    /// The program and its arguments, without files to open; `file`: where the entry is. `None`: it is not well written.
    pub fn command(&self, file: &str) -> Option<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        for (word, quoted) in split(&self.exec)? {
            match word.as_str() {
                "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" if !quoted => {}
                "%i" if !quoted => {
                    if !self.icon.is_empty() {
                        out.extend(["--icon".into(), self.icon.clone()]);
                    }
                }
                w => {
                    let mut s = String::new();
                    let mut it = w.chars();
                    while let Some(c) = it.next() {
                        if c != '%' {
                            s.push(c);
                            continue;
                        }
                        match it.next() {
                            Some('%') => s.push('%'),
                            Some('c') => s.push_str(&self.name),
                            Some('k') => s.push_str(file),
                            _ => {}
                        }
                    }
                    out.push(s);
                }
            }
        }
        (!out.is_empty()).then_some(out)
    }
}

/// The words of `Exec`, and whether they were between quotes.
fn split(exec: &str) -> Option<Vec<(String, bool)>> {
    let mut out = Vec::new();
    let mut it = exec.chars().peekable();
    while let Some(&c) = it.peek() {
        if c.is_ascii_whitespace() {
            it.next();
            continue;
        }
        let (mut word, mut quoted, mut open) = (String::new(), false, false);
        while let Some(&c) = it.peek() {
            if !open && c.is_ascii_whitespace() {
                break;
            }
            it.next();
            match c {
                '"' => (open, quoted) = (!open, true),
                '\\' => word.push(it.next()?),
                c => word.push(c),
            }
        }
        if open {
            return None;
        }
        out.push((word, quoted));
    }
    Some(out)
}

/// The program chosen for a kind of file in a `mimeapps.list`
/// (`https://specifications.freedesktop.org/mime-apps-spec/latest/`).
pub(crate) fn default_for(list: &str, mime: &str) -> Vec<String> {
    let mut inside = false;
    for line in list.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Default Applications]";
        } else if inside && let Some((k, v)) = line.split_once('=') && k.trim() == mime {
            return v.split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CALC: &str = "# a comment\n[Desktop Entry]\nType=Application\nName=Calculator\nName[es]=Calculadora\nName[pt_BR]=Calculadora do Brasil\nExec=gnome-calculator %U\nIcon=calc\nNoDisplay=false\nOnlyShowIn=GNOME;Unity;\nDBusActivatable=true\n\n[Desktop Action new]\nName=New\nExec=other\n";

    #[test]
    fn an_entry() {
        let e = parse(CALC, "es_ES.UTF-8", &["ubuntu", "GNOME"]).unwrap();
        assert_eq!((e.name.as_str(), e.exec.as_str(), e.hidden, e.dbus, e.terminal), ("Calculadora", "gnome-calculator %U", false, true, false));
        assert_eq!(e.command("/x").unwrap(), ["gnome-calculator"]);
        assert_eq!(parse(CALC, "pt_BR", &[]).unwrap().name, "Calculadora do Brasil");
        assert_eq!(parse(CALC, "C", &[]).unwrap().name, "Calculator");
        assert!(parse(CALC, "es", &["KDE"]).unwrap().hidden);
        assert!(parse("[Desktop Entry]\nType=Link\nName=A\nURL=x", "", &[]).unwrap().hidden);
        assert!(parse("[Desktop Entry]\nType=Application\nName=A\nExec=a\nNotShowIn=KDE", "", &["KDE"]).unwrap().hidden);
        assert!(parse("[Other]\nName=A", "", &[]).is_none());
    }

    #[test]
    fn what_it_runs() {
        let run = |exec: &str| Entry { name: "Un nombre".into(), icon: "ic".into(), exec: unescape(exec), ..Entry::default() }.command("/a/b.desktop");
        assert_eq!(run(r#""/opt/a b/run" --x="1 2" %f "%c" %i 100%%"#).unwrap(), ["/opt/a b/run", "--x=1 2", "Un nombre", "--icon", "ic", "100%"]);
        assert_eq!(run(r#"sh -c "echo \\$HOME \\"x\\"" %k"#).unwrap(), ["sh", "-c", r#"echo $HOME "x""#, "/a/b.desktop"]);
        assert_eq!(run("flatpak run --file-forwarding org.x @@u %U @@").unwrap(), ["flatpak", "run", "--file-forwarding", "org.x", "@@u", "@@"]);
        assert_eq!(run("a \"b"), None);
        assert_eq!(run(""), None);
    }

    #[test]
    fn chosen_programs() {
        let l = "[Added Associations]\ntext/plain=no.desktop\n[Default Applications]\nx-scheme-handler/https=firefox.desktop;other.desktop;\n";
        assert_eq!(default_for(l, "x-scheme-handler/https"), ["firefox.desktop", "other.desktop"]);
        assert!(default_for(l, "text/plain").is_empty());
    }
}
