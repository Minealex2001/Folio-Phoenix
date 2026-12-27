//! macOS tells nobody what sounds; the applications that let themselves be ordered are asked one by one (Apple
//! Events, through the `osascript` of the system). Music and Spotify do; the browsers do not. macOS asks the person
//! for permission the first time.

use std::process::{Command, Stdio};

use super::{Art, Order, Other};

/// The name, the identifier, and how many of its units a second has in the length of a song.
const APPS: [(&str, &str, f64); 2] = [("Music", "com.apple.Music", 1.), ("Spotify", "com.spotify.client", 1000.)];
/// Between the things that are said.
const SEP: &str = "\u{1f}";

fn osascript(script: &str) -> Result<String, String> {
    let o = Command::new("/usr/bin/osascript").arg("-e").arg(script).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).trim_end_matches('\n').to_string()) } else { Err(format!("osascript {}", o.status.code().unwrap_or(-1))) }
}

pub fn all(_: Option<&Other>) -> Vec<Other> {
    APPS.iter().filter_map(|a| one(a.0, a.1, a.2)).collect()
}

fn one(app: &str, id: &str, unit: f64) -> Option<Other> {
    // Asking whether it is open does not open it, and asks for no permission.
    let script = format!(
        "if application id \"{id}\" is not running then return \"\"\n\
         tell application id \"{id}\"\n\
         if player state is stopped then return \"\"\n\
         set d to character id 31\n\
         set t to current track\n\
         return (name of t) & d & (artist of t) & d & (player state as string) & d & (player position as string) & d & (duration of t as string)\n\
         end tell"
    );
    let out = osascript(&script).ok()?;
    let p: Vec<&str> = out.split(SEP).collect();
    let [title, artist, state, at, ms] = p.as_slice() else { return None };
    // (the decimals as the system writes them)
    let n = |s: &str| s.replace(',', ".").parse::<f64>().unwrap_or(0.);
    Some(Other {
        id: id.into(),
        app: app.into(),
        title: title.to_string(),
        artist: artist.to_string(),
        on: *state == "playing",
        at_ms: (n(at) * 1000.) as i64,
        ms: (n(ms) * 1000. / unit) as i64,
        cover: Art::None,
        next: true,
        previous: true,
        seek: true,
    })
}

pub fn order(to: &Other, o: Order) -> Result<(), String> {
    let app = APPS.iter().find(|a| a.1 == to.id).ok_or("unknown")?.1;
    let what = match o {
        Order::Play => "play".to_string(),
        Order::Pause => "pause".into(),
        Order::Next => "next track".into(),
        Order::Previous => "previous track".into(),
        Order::Seek(ms) => format!("set player position to {}", ms.max(0) / 1000),
    };
    osascript(&format!("if application id \"{app}\" is running then tell application id \"{app}\" to {what}")).map(drop)
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_can_be_asked() {
        // Neither is open in the machines of CI: that the program is understood is what is checked.
        assert_eq!(super::osascript("if application id \"com.apple.Music\" is not running then return \"\""), Ok(String::new()));
        let _ = super::all(None);
    }
}
