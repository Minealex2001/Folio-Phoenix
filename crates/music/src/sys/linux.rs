//! MPRIS (`https://specifications.freedesktop.org/mpris-spec/latest/`), over the session's D-Bus.

use std::collections::HashMap;
use std::sync::Mutex;

use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use super::{Art, Order, Other};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

fn bus() -> Option<Connection> {
    static C: Mutex<Option<Connection>> = Mutex::new(None);
    let mut c = C.lock().unwrap_or_else(|e| e.into_inner());
    if c.is_none() {
        *c = Connection::session().ok();
    }
    c.clone()
}

fn props(c: &Connection, name: &str, iface: &str) -> Option<HashMap<String, OwnedValue>> {
    c.call_method(Some(name), PATH, Some("org.freedesktop.DBus.Properties"), "GetAll", &(iface,)).ok()?.body().deserialize().ok()
}

fn text(m: &HashMap<String, OwnedValue>, k: &str) -> String {
    m.get(k).and_then(|v| v.downcast_ref::<&str>().ok()).unwrap_or("").to_string()
}

fn flag(m: &HashMap<String, OwnedValue>, k: &str) -> bool {
    m.get(k).and_then(|v| v.downcast_ref::<bool>().ok()).unwrap_or(false)
}

fn number(m: &HashMap<String, OwnedValue>, k: &str) -> i64 {
    // (some players say it without a sign)
    m.get(k).and_then(|v| v.downcast_ref::<i64>().ok().or_else(|| v.downcast_ref::<u64>().ok().map(|n| n as i64))).unwrap_or(0)
}

pub fn all(_: Option<&Other>) -> Vec<Other> {
    let Some(c) = bus() else { return Vec::new() };
    let names: Vec<String> = c
        .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "ListNames", &())
        .ok()
        .and_then(|m| m.body().deserialize().ok())
        .unwrap_or_default();
    names.into_iter().filter(|n| n.starts_with(PREFIX) && !n.starts_with("org.mpris.MediaPlayer2.playerctld")).filter_map(|n| one(&c, n)).collect()
}

fn one(c: &Connection, id: String) -> Option<Other> {
    let p = props(c, &id, PLAYER)?;
    let status = text(&p, "PlaybackStatus");
    if status == "Stopped" {
        return None;
    }
    let m: HashMap<String, OwnedValue> = p.get("Metadata").and_then(|v| v.try_clone().ok()).and_then(|v| v.try_into().ok()).unwrap_or_default();
    let artists: Vec<String> = m.get("xesam:artist").and_then(|v| v.try_clone().ok()).and_then(|v| v.try_into().ok()).unwrap_or_default();
    let art = url::Url::parse(&text(&m, "mpris:artUrl")).ok().filter(|u| u.scheme() == "file").and_then(|u| u.to_file_path().ok());
    let app = props(c, &id, "org.mpris.MediaPlayer2").map(|r| text(&r, "Identity")).unwrap_or_default();
    Some(Other {
        app,
        title: text(&m, "xesam:title"),
        artist: artists.join(", "),
        on: status == "Playing",
        at_ms: number(&p, "Position") / 1000,
        ms: number(&m, "mpris:length") / 1000,
        cover: art.map_or(Art::None, Art::File),
        next: flag(&p, "CanGoNext"),
        previous: flag(&p, "CanGoPrevious"),
        seek: flag(&p, "CanSeek"),
        id,
    })
}

pub fn order(to: &Other, o: Order) -> Result<(), String> {
    let c = bus().ok_or("no session bus")?;
    let call = |m: &str| c.call_method(Some(to.id.as_str()), PATH, Some(PLAYER), m, &()).map(drop).map_err(|e| e.to_string());
    match o {
        Order::Play => call("Play"),
        Order::Pause => call("Pause"),
        Order::Next => call("Next"),
        Order::Previous => call("Previous"),
        Order::Seek(ms) => {
            let p = props(&c, &to.id, PLAYER).ok_or("gone")?;
            let m: HashMap<String, OwnedValue> = p.get("Metadata").and_then(|v| v.try_clone().ok()).and_then(|v| v.try_into().ok()).unwrap_or_default();
            // It says which song, or what was meant for one would move the next.
            let track = m.get("mpris:trackid").and_then(|v| v.try_clone().ok());
            let track = track.and_then(|v| OwnedObjectPath::try_from(v).ok()).or_else(|| OwnedObjectPath::try_from(text(&m, "mpris:trackid")).ok()).ok_or("no track")?;
            c.call_method(Some(to.id.as_str()), PATH, Some(PLAYER), "SetPosition", &(track, ms.max(0) * 1000)).map(drop).map_err(|e| e.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, Ordering};
    use zbus::zvariant::{ObjectPath, Value};

    struct Root;
    #[zbus::interface(name = "org.mpris.MediaPlayer2")]
    impl Root {
        #[zbus(property)]
        fn identity(&self) -> &str {
            "VLC"
        }
    }

    struct Player(Arc<AtomicI64>);
    #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
    impl Player {
        #[zbus(property)]
        fn playback_status(&self) -> &str {
            "Playing"
        }
        #[zbus(property)]
        fn position(&self) -> i64 {
            self.0.load(Ordering::Relaxed)
        }
        #[zbus(property)]
        fn can_go_next(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn can_seek(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn metadata(&self) -> HashMap<&str, Value<'_>> {
            HashMap::from([
                ("mpris:trackid", Value::from(ObjectPath::try_from("/a/1").unwrap())),
                ("mpris:length", 61_000_000i64.into()),
                ("mpris:artUrl", "file:///tmp/a%20b.png".into()),
                ("xesam:title", "Faro".into()),
                ("xesam:artist", vec!["Marea", "Baja"].into()),
            ])
        }
        fn next(&self) {
            self.0.store(-1000, Ordering::Relaxed);
        }
        fn set_position(&self, track: ObjectPath<'_>, at: i64) {
            assert_eq!(track.as_str(), "/a/1");
            self.0.store(at, Ordering::Relaxed);
        }
    }

    /// With a bus of its own when there is none: `dbus-run-session`, as in CI.
    #[test]
    fn another_player_is_seen_and_ordered() {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            return eprintln!("no session bus: not checked");
        }
        let at = Arc::new(AtomicI64::new(3_000_000));
        let name = format!("{PREFIX}folio_test{}", std::process::id());
        let _c = zbus::blocking::connection::Builder::session().unwrap().name(name.as_str()).unwrap().serve_at(PATH, Root).unwrap().serve_at(PATH, Player(at.clone())).unwrap().build().unwrap();
        let o = all(None).into_iter().find(|o| o.id == name).unwrap();
        assert_eq!((o.app.as_str(), o.title.as_str(), o.artist.as_str(), o.on, o.at_ms, o.ms), ("VLC", "Faro", "Marea, Baja", true, 3000, 61_000));
        assert_eq!((o.next, o.previous, o.seek, o.cover.clone()), (true, false, true, Art::File("/tmp/a b.png".into())));
        order(&o, Order::Seek(9000)).unwrap();
        assert_eq!(at.load(Ordering::Relaxed), 9_000_000);
        order(&o, Order::Next).unwrap();
        assert_eq!(at.load(Ordering::Relaxed), -1000);
    }
}
