//! The `systemMedia` block: something that was playing in another application. Its text is the JSON of the old app
//! (`title`, `artist`, `appName`, `appId`, `capturedAt`); its address, if it had one, is in `url`.

use serde_json::{Value, json};

/// The text of a block for what plays now.
pub fn text(title: &str, artist: &str, app: &str, app_id: &str, now_ms: i64) -> String {
    json!({ "title": title, "artist": artist, "appName": app, "appId": app_id, "capturedAt": now_ms }).to_string()
}

/// The title, and who and where («Artist · App»).
pub fn read(text: &str) -> (String, String) {
    let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let by: Vec<String> = [s("artist"), s("appName")].into_iter().filter(|x| !x.is_empty()).collect();
    (s("title"), by.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_the_old_app_wrote_it() {
        assert_eq!(read(&text("Una", "Alguien", "VLC", "vlc", 5)), ("Una".into(), "Alguien · VLC".into()));
        assert_eq!(read(r#"{"title":"Sola","artist":"","appName":"VLC"}"#), ("Sola".into(), "VLC".into()));
        assert_eq!(read("no es JSON"), (String::new(), String::new()));
    }
}
