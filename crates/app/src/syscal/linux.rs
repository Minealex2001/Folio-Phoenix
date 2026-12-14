//! System calendar backend for Linux: Evolution Data Server (EDS), the store behind GNOME Calendar and
//! Evolution, which also holds the accounts added in GNOME Online Accounts (Google, Microsoft 365,
//! Nextcloud...). Read only. See `syscal.rs` for the interface.
//!
//! EDS is reached over the D-Bus session bus (zbus, blocking API), the same API its own client library
//! (`libecal`) speaks. Sources, from the official interface descriptions in
//! <https://gitlab.gnome.org/GNOME/evolution-data-server> (`src/private/org.gnome.evolution.dataserver.*.xml`):
//!
//! * `Sources<N>`: `/org/gnome/evolution/dataserver/SourceManager` is a `org.freedesktop.DBus.ObjectManager`.
//!   Every child has `org.gnome.evolution.dataserver.Source` with the properties `UID` and `Data`, the
//!   source's GKeyFile text (the same file the `.source` files in `~/.config/evolution/sources` hold):
//!   a `[Data Source]` group (`DisplayName`, `Enabled`, `Parent`) and one group saying what it is
//!   (`[Calendar]`, `[Task List]`, `[Memo List]`, `[Address Book]`, `[Collection]` for an account...).
//! * `Calendar<N>`: `CalendarFactory.OpenCalendar(uid)` returns `(object path, bus name)` of a calendar
//!   object that lives as long as our connection (or until `Close`). On it, `org.gnome.evolution.dataserver.Calendar`:
//!   `Open()`, then `GetObjectList(sexp)` (iCalendar components matching an EDS query: here
//!   `occur-in-time-range?`, <https://gitlab.gnome.org/GNOME/evolution-data-server/-/blob/master/docs/reference/evolution-data-server/e-cal-backend-sexp.txt>
//!   semantics, repeating events match when any occurrence is in range) and `GetTimezone(tzid)`
//!   (the `VTIMEZONE`). The components are parsed with Folio's own iCalendar reader, so a series arrives
//!   once with its `rrule`/`exdates` and its changed occurrences as `<uid>#<suffix>`.
//!
//! The bus names carry a version (`Sources5`, `Calendar8` in 3.52) that changes between EDS releases, so
//! they are discovered at run time from the bus's activatable and running names, taking the highest.
//!
//! EDS has no permission prompt (there is no sandbox on Linux): «granted» means the services are there.
//! Every D-Bus call has a timeout, so Folio never hangs on a stuck EDS. Nothing read is logged; errors
//! carry only the D-Bus error name.
//!
//! Pending, not designed: KDE (Akonadi / KOrganizer) calendars. Without Evolution Data Server there is no
//! calendar to read, and the user is told so.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use folio_core::calendar::ItemKind;
use folio_core::calendar::date::civil_from_days;
use folio_core::calendar::ics;
use zbus::blocking::{Connection, Proxy, connection::Builder as ConnBuilder, fdo::DBusProxy, proxy::Builder as ProxyBuilder};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use super::{Access, Backend, SysCalendar, SysError, SysEvent};

const SOURCES_PREFIX: &str = "org.gnome.evolution.dataserver.Sources";
const CALENDAR_PREFIX: &str = "org.gnome.evolution.dataserver.Calendar";
const SOURCE_MANAGER: &str = "/org/gnome/evolution/dataserver/SourceManager";
const SOURCE_IFACE: &str = "org.gnome.evolution.dataserver.Source";
const FACTORY_PATH: &str = "/org/gnome/evolution/dataserver/CalendarFactory";
const FACTORY_IFACE: &str = "org.gnome.evolution.dataserver.CalendarFactory";
const CALENDAR_IFACE: &str = "org.gnome.evolution.dataserver.Calendar";

/// Longest wait for any one D-Bus call. The first call may start the source registry or the calendar
/// factory (activation), and a remote calendar (CalDAV) may need the network to open.
const TIMEOUT: Duration = Duration::from_secs(30);
/// For the permission check, which must not hold the settings screen.
const QUICK_TIMEOUT: Duration = Duration::from_secs(5);

const UNAVAILABLE: &str = "No se encuentra el servicio de calendario del escritorio (Evolution Data Server). Instala GNOME Calendar o Evolution para usarlo.";
const NO_BUS: &str = "No hay un bus de sesión de escritorio (D-Bus) al que conectarse, y sin él Folio no puede leer el calendario del sistema.";

pub struct Sys;

impl Sys {
    pub fn new() -> Self {
        Sys
    }
}

impl Backend for Sys {
    fn access(&self) -> Access {
        let conn = match connect(QUICK_TIMEOUT) {
            Ok(c) => c,
            Err(_) => return Access::Unavailable(NO_BUS.into()),
        };
        match service_names(&conn) {
            Ok(names) if pick_service(&names, SOURCES_PREFIX).is_some() && pick_service(&names, CALENDAR_PREFIX).is_some() => Access::Granted,
            Ok(_) => Access::Unavailable(UNAVAILABLE.into()),
            Err(_) => Access::Unavailable(NO_BUS.into()),
        }
    }

    /// EDS never asks the user for anything.
    fn request(&self) -> Access {
        self.access()
    }

    fn calendars(&self) -> Result<Vec<SysCalendar>, SysError> {
        let conn = connect(TIMEOUT).map_err(|_| SysError::Failed(NO_BUS.into()))?;
        read_calendars(&conn)
    }

    fn events(&self, calendar_id: &str, from_ms: i64, to_ms: i64) -> Result<Vec<SysEvent>, SysError> {
        let conn = connect(TIMEOUT).map_err(|_| SysError::Failed(NO_BUS.into()))?;
        read_events(&conn, calendar_id, from_ms, to_ms)
    }

    /// There is no privacy page for calendars on Linux.
    fn open_settings(&self) -> bool {
        false
    }
}

// ------------------------------------------------------------------ D-Bus

fn connect(timeout: Duration) -> zbus::Result<Connection> {
    ConnBuilder::session()?.method_timeout(timeout).build()
}

/// What went wrong, as text without data: only D-Bus' own error name.
fn failed(e: &zbus::Error) -> SysError {
    let code = match e {
        zbus::Error::MethodError(name, _, _) => name.to_string(),
        zbus::Error::InputOutput(_) => "sin conexión con el bus".to_string(),
        _ => "error de comunicación".to_string(),
    };
    SysError::Failed(format!("El servicio de calendario del escritorio no respondió bien ({code})"))
}

fn proxy<'a>(conn: &Connection, dest: &'a str, path: &'a str, iface: &'a str) -> Result<Proxy<'a>, SysError> {
    // No property cache: nothing here reads properties of the calendar objects, and the cache would
    // subscribe to their signals.
    ProxyBuilder::new(conn)
        .destination(dest)
        .and_then(|b| b.path(path))
        .and_then(|b| b.interface(iface))
        .and_then(|b| b.cache_properties(CacheProperties::No).build())
        .map_err(|e| failed(&e))
}

/// Every name on the session bus that is running or can be started.
fn service_names(conn: &Connection) -> zbus::Result<Vec<String>> {
    let bus = DBusProxy::new(conn)?;
    let mut names: Vec<String> = bus.list_activatable_names()?.iter().map(|n| n.to_string()).collect();
    names.extend(bus.list_names()?.iter().map(|n| n.to_string()));
    Ok(names)
}

/// The versioned bus name (`<prefix><N>`) with the highest `N`.
fn pick_service(names: &[String], prefix: &str) -> Option<String> {
    names
        .iter()
        .filter_map(|n| {
            let v = n.strip_prefix(prefix)?;
            if v.bytes().all(|b| b.is_ascii_digit()) { v.parse::<u32>().ok().map(|k| (k, n.clone())) } else { None }
        })
        .max_by_key(|(v, _)| *v)
        .map(|(_, n)| n)
}

fn service(conn: &Connection, prefix: &str) -> Result<String, SysError> {
    let names = service_names(conn).map_err(|e| failed(&e))?;
    pick_service(&names, prefix).ok_or_else(|| SysError::Failed(UNAVAILABLE.into()))
}

/// `(uid, Data)` of every source.
fn all_sources(conn: &Connection) -> Result<Vec<(String, String)>, SysError> {
    let dest = service(conn, SOURCES_PREFIX)?;
    let p = proxy(conn, &dest, SOURCE_MANAGER, "org.freedesktop.DBus.ObjectManager")?;
    type Managed = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;
    let objects: Managed = p.call("GetManagedObjects", &()).map_err(|e| failed(&e))?;
    let mut out = Vec::new();
    for (_, mut ifaces) in objects {
        let Some(mut props) = ifaces.remove(SOURCE_IFACE) else { continue };
        let uid = props.remove("UID").and_then(|v| String::try_from(v).ok());
        let data = props.remove("Data").and_then(|v| String::try_from(v).ok());
        if let (Some(uid), Some(data)) = (uid, data) {
            out.push((uid, data));
        }
    }
    Ok(out)
}

fn read_calendars(conn: &Connection) -> Result<Vec<SysCalendar>, SysError> {
    let sources: Vec<(String, KeyFile)> = all_sources(conn)?.into_iter().map(|(uid, data)| (uid, KeyFile::parse(&data))).collect();
    let locales = locales();
    let mut out: Vec<SysCalendar> = sources.iter().filter_map(|(uid, kf)| calendar_of(uid, kf, &sources, &locales)).collect();
    out.sort_by(|a, b| (a.account.as_deref().unwrap_or(""), a.name.to_lowercase()).cmp(&(b.account.as_deref().unwrap_or(""), b.name.to_lowercase())));
    Ok(out)
}

/// Closes the calendar object on the factory's side when dropped.
struct OpenCal<'a>(Proxy<'a>);

impl Drop for OpenCal<'_> {
    fn drop(&mut self) {
        let _: Result<(), _> = self.0.call("Close", &());
    }
}

fn read_events(conn: &Connection, calendar_id: &str, from_ms: i64, to_ms: i64) -> Result<Vec<SysEvent>, SysError> {
    let dest = service(conn, CALENDAR_PREFIX)?;
    let factory = proxy(conn, &dest, FACTORY_PATH, FACTORY_IFACE)?;
    let opened: Result<(String, String), zbus::Error> = factory.call("OpenCalendar", &(calendar_id,));
    let (path, bus_name) = match opened {
        Ok(v) => v,
        Err(e) => {
            // «No such source» comes back as a generic error: tell a calendar that is gone from one that
            // failed by looking at the list.
            let still_there = read_calendars(conn).map(|l| l.iter().any(|c| c.id == calendar_id)).unwrap_or(true);
            return Err(if still_there { failed(&e) } else { SysError::CalendarGone });
        }
    };
    let cal = OpenCal(proxy(conn, &bus_name, &path, CALENDAR_IFACE)?);
    let _: Vec<String> = cal.0.call("Open", &()).map_err(|e| failed(&e))?;
    let objects: Vec<String> = cal.0.call("GetObjectList", &(time_range_sexp(from_ms, to_ms),)).map_err(|e| failed(&e))?;
    let mut zones = Vec::new();
    for tzid in missing_tzids(&objects) {
        // A zone EDS does not know is left to Folio's own table.
        if let Ok(z) = cal.0.call::<_, _, String>("GetTimezone", &(tzid.as_str(),)) {
            zones.push(z);
        }
    }
    Ok(sys_events(&objects, &zones))
}

// ------------------------------------------------------------------ pure helpers

/// Parse the iCalendar components EDS returned (plus the zones' `VTIMEZONE`s) with Folio's reader.
fn sys_events(objects: &[String], zones: &[String]) -> Vec<SysEvent> {
    let Ok(doc) = ics::parse(&wrap_vcalendar(objects, zones)) else { return Vec::new() };
    doc.items.into_iter().filter(|i| i.kind == ItemKind::Event).map(|i| SysEvent { id: i.external_id, data: i.data }).collect()
}

/// `YYYYMMDDTHHMMSSZ` of a Unix instant in ms.
fn utc_stamp(ms: i64) -> String {
    let (y, m, d) = civil_from_days(ms.div_euclid(86_400_000));
    let s = ms.rem_euclid(86_400_000) / 1000;
    format!("{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

/// The EDS query for the events that have an occurrence in `[from_ms, to_ms)`.
fn time_range_sexp(from_ms: i64, to_ms: i64) -> String {
    format!("(occur-in-time-range? (make-time \"{}\") (make-time \"{}\"))", utc_stamp(from_ms), utc_stamp(to_ms))
}

/// One iCalendar document out of EDS' bare components (and any full `VCALENDAR` it may send, whose
/// wrapper is removed) and the zone definitions.
fn wrap_vcalendar(objects: &[String], zones: &[String]) -> String {
    fn inner(s: &str) -> &str {
        let t = s.trim();
        let Some(rest) = t.strip_prefix("BEGIN:VCALENDAR") else { return t };
        let rest = rest.trim_end().strip_suffix("END:VCALENDAR").unwrap_or(rest);
        rest.trim()
    }
    let mut out = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Folio//Sistema//ES\r\n");
    for part in zones.iter().chain(objects.iter()) {
        let p = inner(part);
        if !p.is_empty() {
            out.push_str(p);
            out.push_str("\r\n");
        }
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

/// Split at `sep`, not inside double quotes (iCalendar parameter values may be quoted).
fn split_unquoted(s: &str, sep: char) -> Vec<&str> {
    let (mut out, mut quoted, mut start) = (Vec::new(), false, 0);
    for (i, c) in s.char_indices() {
        if c == '"' {
            quoted = !quoted;
        } else if c == sep && !quoted {
            out.push(&s[start..i]);
            start = i + c.len_utf8();
        }
    }
    out.push(&s[start..]);
    out
}

/// The `TZID`s the components use that no `VTIMEZONE` inside them defines.
fn missing_tzids(objects: &[String]) -> Vec<String> {
    let (mut used, mut defined) = (BTreeSet::new(), BTreeSet::new());
    for obj in objects {
        for line in ics::unfold(obj) {
            let Some(colon) = split_unquoted(&line, ':').first().map(|h| h.len()) else { continue };
            let (head, value) = (&line[..colon], line.get(colon + 1..).unwrap_or(""));
            let mut parts = split_unquoted(head, ';').into_iter();
            let name = parts.next().unwrap_or("");
            if name.eq_ignore_ascii_case("TZID") {
                defined.insert(value.trim().to_string());
            }
            for param in parts {
                if let Some((k, v)) = param.split_once('=')
                    && k.eq_ignore_ascii_case("TZID")
                {
                    used.insert(v.trim_matches('"').to_string());
                }
            }
        }
    }
    used.difference(&defined).filter(|t| !t.is_empty()).cloned().collect()
}

/// A GKeyFile, the format of a source's `Data`: `[Group]` headers, `Key=Value` lines, `#` comments.
/// Values stay raw (escaped); [`KeyFile::get`] unescapes.
#[derive(Debug, Default)]
struct KeyFile {
    groups: Vec<(String, Vec<(String, String)>)>,
}

impl KeyFile {
    fn parse(text: &str) -> Self {
        let mut kf = KeyFile::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(g) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                kf.groups.push((g.to_string(), Vec::new()));
            } else if let Some((k, v)) = line.split_once('=')
                && let Some((_, entries)) = kf.groups.last_mut()
            {
                entries.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
        kf
    }

    fn has_group(&self, group: &str) -> bool {
        self.groups.iter().any(|(g, _)| g == group)
    }

    fn get(&self, group: &str, key: &str) -> Option<String> {
        let (_, entries) = self.groups.iter().find(|(g, _)| g == group)?;
        entries.iter().find(|(k, _)| k == key).map(|(_, v)| unescape(v))
    }

    fn get_bool(&self, group: &str, key: &str) -> Option<bool> {
        match self.get(group, key)?.as_str() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        }
    }

    /// `Key[locale]` as GKeyFile's `g_key_file_get_locale_string` picks it, falling back to `Key`.
    fn get_localized(&self, group: &str, key: &str, locales: &[String]) -> Option<String> {
        locales.iter().find_map(|l| self.get(group, &format!("{key}[{l}]"))).or_else(|| self.get(group, key))
    }
}

/// GKeyFile's string escapes.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(o) => {
                out.push('\\');
                out.push(o);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// The locale names to try for a localized key, best first: for `es_ES.UTF-8@euro`: `es_ES@euro`,
/// `es_ES`, `es@euro`, `es` (the order of `g_get_locale_variants`).
fn locale_variants(locale: &str) -> Vec<String> {
    let (rest, modifier) = match locale.split_once('@') {
        Some((r, m)) => (r, Some(m)),
        None => (locale, None),
    };
    let rest = rest.split('.').next().unwrap_or("");
    let (lang, country) = match rest.split_once('_') {
        Some((l, c)) => (l, Some(c)),
        None => (rest, None),
    };
    if lang.is_empty() || lang == "C" || lang == "POSIX" {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Some(c) = country {
        if let Some(m) = modifier {
            out.push(format!("{lang}_{c}@{m}"));
        }
        out.push(format!("{lang}_{c}"));
    }
    if let Some(m) = modifier {
        out.push(format!("{lang}@{m}"));
    }
    out.push(lang.to_string());
    out
}

/// The user's message locales (`LANGUAGE`, then `LC_ALL`, `LC_MESSAGES`, `LANG`), as the variants to look for.
fn locales() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let language = std::env::var("LANGUAGE").unwrap_or_default();
    let single = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|k| std::env::var(k).ok()).find(|v| !v.is_empty()).unwrap_or_default();
    for l in language.split(':').chain(std::iter::once(single.as_str())) {
        for v in locale_variants(l) {
            if !out.contains(&v) {
                out.push(v);
            }
        }
    }
    out
}

/// `#RRGGBB` when `c` is that; EDS stores what the user's color picker gave.
fn color_of(c: &str) -> Option<String> {
    let h = c.trim().strip_prefix('#')?;
    (h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| format!("#{}", h.to_ascii_lowercase()))
}

/// The calendar a source describes, when it is an enabled one (`[Calendar]`, not a task or memo list).
fn calendar_of(uid: &str, kf: &KeyFile, all: &[(String, KeyFile)], locales: &[String]) -> Option<SysCalendar> {
    if !kf.has_group("Calendar") || kf.get_bool("Data Source", "Enabled") == Some(false) || kf.get_bool("Calendar", "Enabled") == Some(false) {
        return None;
    }
    let parent = kf.get("Data Source", "Parent").filter(|p| !p.is_empty()).and_then(|p| all.iter().find(|(u, _)| *u == p));
    // A disabled account hides its calendars too.
    if parent.is_some_and(|(_, p)| p.get_bool("Data Source", "Enabled") == Some(false)) {
        return None;
    }
    // Only a real account (a `[Collection]`: GNOME Online Accounts, a CalDAV server found by autoconfig)
    // names the calendar's account; the built-in «En este equipo» parent does not.
    let account = parent.filter(|(_, p)| p.has_group("Collection")).and_then(|(_, p)| p.get_localized("Data Source", "DisplayName", locales)).filter(|a| !a.is_empty());
    Some(SysCalendar {
        id: uid.to_string(),
        name: kf.get_localized("Data Source", "DisplayName", locales).filter(|n| !n.is_empty()).unwrap_or_else(|| "Calendario".to_string()),
        color: kf.get("Calendar", "Color").and_then(|c| color_of(&c)),
        account,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::calendar::When;

    const LOCAL: &str = "[Data Source]\nDisplayName=Personal\nDisplayName[es]=Personal (es)\nDisplayName[es_ES]=Personal (es_ES)\nEnabled=true\nParent=local-stub\n\n[Calendar]\nBackendName=local\nColor=#62A0EA\n";

    fn sources() -> Vec<(String, KeyFile)> {
        let g = "[Data Source]\nDisplayName=ana@example.org\nEnabled=true\nParent=\n\n[Collection]\nBackendName=google\n\n[Goa]\nAccountId=1\n";
        let work = "[Data Source]\nDisplayName=Trabajo\\sy\\sfamilia\nEnabled=true\nParent=goa1\n\n[Calendar]\nBackendName=caldav\nColor=#33d17a\n";
        let off = "[Data Source]\nDisplayName=Apagado\nEnabled=false\nParent=goa1\n\n[Calendar]\nBackendName=caldav\n";
        let tasks = "[Data Source]\nDisplayName=Tareas\nEnabled=true\nParent=goa1\n\n[Task List]\nBackendName=caldav\n";
        let stub = "[Data Source]\nDisplayName=On This Computer\nEnabled=true\nParent=\n";
        [("goa1", g), ("work", work), ("off", off), ("tasks", tasks), ("local-stub", stub), ("local", LOCAL)].iter().map(|(u, d)| (u.to_string(), KeyFile::parse(d))).collect()
    }

    fn cals(locales: &[&str]) -> Vec<SysCalendar> {
        let l: Vec<String> = locales.iter().map(|s| s.to_string()).collect();
        let all = sources();
        all.iter().filter_map(|(u, k)| calendar_of(u, k, &all, &l)).collect()
    }

    #[test]
    fn key_file_parsing_keeps_calendars_only() {
        let c = cals(&[]);
        assert_eq!(c.len(), 2, "task lists, disabled sources and accounts are not calendars: {c:?}");
        let work = c.iter().find(|c| c.id == "work").unwrap();
        assert_eq!(work.name, "Trabajo y familia");
        assert_eq!(work.account.as_deref(), Some("ana@example.org"));
        assert_eq!(work.color.as_deref(), Some("#33d17a"));
        let local = c.iter().find(|c| c.id == "local").unwrap();
        assert_eq!(local.account, None, "the built-in parent is not an account");
        assert_eq!(local.color.as_deref(), Some("#62a0ea"));
    }

    #[test]
    fn a_disabled_account_hides_its_calendars() {
        let mut all = sources();
        all[0].1 = KeyFile::parse("[Data Source]\nDisplayName=x\nEnabled=false\n\n[Collection]\n");
        assert!(all.iter().filter_map(|(u, k)| calendar_of(u, k, &all, &[])).all(|c| c.id == "local"));
    }

    #[test]
    fn names_follow_the_locale_like_gkeyfile() {
        assert_eq!(cals(&["es_ES", "es"]).iter().find(|c| c.id == "local").unwrap().name, "Personal (es_ES)");
        assert_eq!(cals(&["es"]).iter().find(|c| c.id == "local").unwrap().name, "Personal (es)");
        assert_eq!(cals(&["fr"]).iter().find(|c| c.id == "local").unwrap().name, "Personal");
        assert_eq!(locale_variants("es_ES.UTF-8@euro"), ["es_ES@euro", "es_ES", "es@euro", "es"]);
        assert_eq!(locale_variants("C"), Vec::<String>::new());
        assert_eq!(locale_variants("en_US.UTF-8"), ["en_US", "en"]);
    }

    #[test]
    fn colors_and_escapes() {
        assert_eq!(color_of("#AABBCC").as_deref(), Some("#aabbcc"));
        assert_eq!(color_of("red"), None);
        assert_eq!(color_of("#abc"), None);
        assert_eq!(unescape(r"a\sb\\c\nd\;"), "a b\\c\nd\\;");
    }

    #[test]
    fn the_newest_service_version_wins() {
        let names: Vec<String> = ["org.gnome.evolution.dataserver.Calendar8", "org.gnome.evolution.dataserver.Calendar10", "org.gnome.evolution.dataserver.Calendar", "org.gnome.evolution.dataserver.CalendarX", "org.gnome.evolution.dataserver.AddressBook10", "org.gnome.evolution.dataserver.Sources5"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(pick_service(&names, CALENDAR_PREFIX).as_deref(), Some("org.gnome.evolution.dataserver.Calendar10"));
        assert_eq!(pick_service(&names, SOURCES_PREFIX).as_deref(), Some("org.gnome.evolution.dataserver.Sources5"));
        assert_eq!(pick_service(&names[4..5], CALENDAR_PREFIX), None);
    }

    #[test]
    fn time_range_query_uses_utc_stamps() {
        assert_eq!(utc_stamp(0), "19700101T000000Z");
        assert_eq!(utc_stamp(1_797_239_096_000), "20261214T090456Z");
        assert_eq!(time_range_sexp(0, 86_400_000), "(occur-in-time-range? (make-time \"19700101T000000Z\") (make-time \"19700102T000000Z\"))");
    }

    const ZONED: &str = "BEGIN:VEVENT\r\nUID:w1\r\nSUMMARY:Semanal\r\nDTSTART;TZID=Europe/Madrid:20261214T100000\r\nDTEND;TZID=Europe/Madrid:20261214T110000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO\r\nEND:VEVENT";

    #[test]
    fn wrapping_adds_zones_and_unwraps_full_calendars() {
        let vtz = "BEGIN:VTIMEZONE\r\nTZID:Europe/Madrid\r\nEND:VTIMEZONE".to_string();
        let full = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART:20261214T100000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n".to_string();
        let w = wrap_vcalendar(&[ZONED.to_string(), full], &[vtz]);
        assert_eq!(w.matches("BEGIN:VCALENDAR").count(), 1);
        assert_eq!(w.matches("END:VCALENDAR").count(), 1);
        assert!(w.starts_with("BEGIN:VCALENDAR") && w.trim_end().ends_with("END:VCALENDAR"));
        assert!(w.find("BEGIN:VTIMEZONE").unwrap() < w.find("BEGIN:VEVENT").unwrap());
        assert_eq!(wrap_vcalendar(&[], &[]).matches("VEVENT").count(), 0);
    }

    #[test]
    fn zones_to_fetch_are_the_used_and_undefined_ones() {
        let defined = "BEGIN:VCALENDAR\r\nBEGIN:VTIMEZONE\r\nTZID:Asia/Tokyo\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nDTSTART;TZID=Asia/Tokyo:20261214T100000\r\nEND:VEVENT\r\nEND:VCALENDAR".to_string();
        let quoted = "BEGIN:VEVENT\r\nDTSTART;VALUE=DATE-TIME;TZID=\"/example.org/America/Bogota\":20261214T100000\r\nEXDATE;TZID=Europe/Madrid:20261221T100000\r\nEND:VEVENT".to_string();
        assert_eq!(missing_tzids(&[ZONED.to_string(), defined, quoted]), ["/example.org/America/Bogota", "Europe/Madrid"]);
        assert!(missing_tzids(&["BEGIN:VEVENT\r\nDTSTART:20261214T100000Z\r\nEND:VEVENT".to_string()]).is_empty());
    }

    #[test]
    fn components_become_events_with_their_series_data() {
        let moved = "BEGIN:VEVENT\r\nUID:w1\r\nRECURRENCE-ID;TZID=Europe/Madrid:20261221T100000\r\nSUMMARY:Semanal movida\r\nDTSTART;TZID=Europe/Madrid:20261221T120000\r\nDTEND;TZID=Europe/Madrid:20261221T130000\r\nEND:VEVENT".to_string();
        let ev = sys_events(&[ZONED.to_string(), moved], &[]);
        assert_eq!(ev.len(), 2);
        let series = ev.iter().find(|e| e.id == "w1").unwrap();
        assert_eq!(series.data.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=MO"));
        assert_eq!(series.data.exdates.len(), 1, "the changed occurrence is removed from the series");
        // 10:00 in Madrid in December is 09:00 UTC.
        assert_eq!(series.data.start, When::Instant(1_797_238_800_000));
        assert!(ev.iter().any(|e| e.id.starts_with("w1#")));
    }

    // ---------------------------------------------------------------- end to end, with a real EDS

    /// A local calendar with invented events, written where EDS' `local` backend keeps it.
    const FIXTURE: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Folio//prueba//ES\r\n\
BEGIN:VTIMEZONE\r\nTZID:Europe/Madrid\r\nBEGIN:STANDARD\r\nDTSTART:19701025T030000\r\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nTZNAME:CET\r\nEND:STANDARD\r\n\
BEGIN:DAYLIGHT\r\nDTSTART:19700329T020000\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nTZNAME:CEST\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\n\
BEGIN:VEVENT\r\nUID:prueba-timed\r\nDTSTAMP:20261201T000000Z\r\nSUMMARY:Revision de prueba\r\nLOCATION:Sala inventada\r\nDTSTART:20261216T150000Z\r\nDTEND:20261216T160000Z\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:prueba-allday\r\nDTSTAMP:20261201T000000Z\r\nSUMMARY:Dia de prueba\r\nDTSTART;VALUE=DATE:20261218\r\nDTEND;VALUE=DATE:20261219\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:prueba-weekly\r\nDTSTAMP:20261201T000000Z\r\nSUMMARY:Semanal de prueba\r\nDTSTART;TZID=Europe/Madrid:20261207T100000\r\nDTEND;TZID=Europe/Madrid:20261207T110000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO\r\nEXDATE;TZID=Europe/Madrid:20261228T100000\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:prueba-weekly\r\nDTSTAMP:20261201T000000Z\r\nRECURRENCE-ID;TZID=Europe/Madrid:20261221T100000\r\nSUMMARY:Semanal de prueba (movida)\r\nDTSTART;TZID=Europe/Madrid:20261221T120000\r\nDTEND;TZID=Europe/Madrid:20261221T130000\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:prueba-old\r\nDTSTAMP:20251201T000000Z\r\nSUMMARY:Fuera de la ventana\r\nDTSTART:20250101T100000Z\r\nDTEND:20250101T110000Z\r\nEND:VEVENT\r\n\
END:VCALENDAR\r\n";

    const SOURCE: &str = "[Data Source]\nDisplayName=Calendario de prueba\nEnabled=true\nParent=local-stub\n\n[Calendar]\nBackendName=local\nColor=#ff8800\n";

    /// Against a real Evolution Data Server on a private session bus, with a throwaway HOME. Run by
    /// `tools/ci/eds_round_trip.sh` (CI, `linux:` job): `dbus-run-session -- tools/ci/eds_round_trip.sh`.
    #[test]
    #[ignore = "needs Evolution Data Server and a private session bus: tools/ci/eds_round_trip.sh"]
    fn real_eds_round_trip() {
        use std::path::PathBuf;
        // Never touch the real profile: only with the script's directories.
        let dir = |k: &str| PathBuf::from(std::env::var_os(k).unwrap_or_else(|| panic!("{k} not set: run tools/ci/eds_round_trip.sh")));
        let (config, data, scratch) = (dir("XDG_CONFIG_HOME"), dir("XDG_DATA_HOME"), dir("FOLIO_EDS_TEST_DIR"));
        assert!(config.starts_with(&scratch) && data.starts_with(&scratch), "XDG dirs outside the throwaway dir");
        let sources = config.join("evolution/sources");
        let cal_dir = data.join("evolution/calendar/folio-prueba");
        std::fs::create_dir_all(&sources).unwrap();
        std::fs::create_dir_all(&cal_dir).unwrap();
        std::fs::write(sources.join("folio-prueba.source"), SOURCE).unwrap();
        std::fs::write(cal_dir.join("calendar.ics"), FIXTURE).unwrap();

        let sys = Sys::new();
        assert_eq!(sys.access(), Access::Granted);
        assert_eq!(sys.request(), Access::Granted);
        assert!(!sys.open_settings());

        let cals = sys.calendars().expect("calendars");
        let mine = cals.iter().find(|c| c.id == "folio-prueba").unwrap_or_else(|| panic!("calendar not listed: {} calendars", cals.len()));
        assert_eq!(mine.name, "Calendario de prueba");
        assert_eq!(mine.color.as_deref(), Some("#ff8800"));
        assert_eq!(mine.account, None);
        // The built-in task and memo lists are not calendars.
        assert!(cals.iter().all(|c| c.id != "system-task-list" && c.id != "system-memo-list"));

        use folio_core::calendar::date::days_from_civil;
        let at = |y, m, d, h| (days_from_civil(y, m, d) * 24 + h) * 3_600_000;
        let (from, to) = (at(2026, 12, 1, 0), at(2027, 1, 15, 0));
        let ev = sys.events("folio-prueba", from, to).expect("events");
        let get = |id: &str| ev.iter().find(|e| e.id == id).unwrap_or_else(|| panic!("event {id} missing; ids: {:?}", ev.iter().map(|e| e.id.as_str()).collect::<Vec<_>>()));
        assert!(ev.iter().all(|e| e.id != "prueba-old"), "an event outside the window came back");

        let timed = get("prueba-timed");
        assert_eq!(timed.data.title, "Revision de prueba");
        assert_eq!(timed.data.location, "Sala inventada");
        assert_eq!(timed.data.start, When::Instant(at(2026, 12, 16, 15)));
        assert_eq!(timed.data.end, Some(When::Instant(at(2026, 12, 16, 16))));
        assert_eq!(timed.data.rrule, None);

        let allday = get("prueba-allday");
        assert_eq!(allday.data.start, When::Date(days_from_civil(2026, 12, 18)));
        assert_eq!(allday.data.end, Some(When::Date(days_from_civil(2026, 12, 19))));

        // The series once, with its rule; 10:00 Madrid in winter is 09:00 UTC.
        let weekly = get("prueba-weekly");
        assert_eq!(weekly.data.start, When::Instant(at(2026, 12, 7, 9)));
        assert_eq!(weekly.data.end, Some(When::Instant(at(2026, 12, 7, 10))));
        assert!(weekly.data.rrule.as_deref().is_some_and(|r| r.contains("FREQ=WEEKLY") && r.contains("BYDAY=MO")), "{:?}", weekly.data.rrule);
        assert!(weekly.data.exdates.contains(&When::Instant(at(2026, 12, 28, 9))), "the removed Monday");
        assert!(weekly.data.exdates.contains(&When::Instant(at(2026, 12, 21, 9))), "the moved Monday");
        // Its changed occurrence as `<uid>#<suffix>`.
        let moved = ev.iter().find(|e| e.id.starts_with("prueba-weekly#")).expect("the moved occurrence");
        assert_eq!(moved.data.start, When::Instant(at(2026, 12, 21, 11)));
        assert_eq!(moved.data.rrule, None);

        // A window with nothing in it, and a calendar that does not exist.
        assert!(sys.events("folio-prueba", at(2026, 3, 1, 0), at(2026, 3, 2, 0)).unwrap().is_empty());
        assert_eq!(sys.events("no-existe", from, to).unwrap_err(), SysError::CalendarGone);
    }
}
