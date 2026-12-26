//! Music, with the account of each person: Spotify (its Web API) and Spotify Soloist, the official player without a
//! window; the lyrics; and whatever another application plays. Blocking: callers run it on a background thread.
//! What was read of each service, with its addresses: `docs/INVESTIGACION_MUSICA.md`.
//!
//! - [`auth`]: signing in with the browser, with the person's own Spotify application.
//! - [`spotify`]: searching, the library and the player of the account, wherever it sounds.
//! - [`soloist`]: sounding on this computer.
//! - [`lyrics`]: words with their times.
//! - [`system`]: what another application plays.
//!
//! The log gets status codes, counts and durations: never a title, an artist, an address or a key. Nothing of Spotify
//! goes to Quill either: its rules forbid it.

pub mod auth;
pub mod lyrics;
pub mod soloist;
pub mod spotify;
pub mod system;

/// A picture in the sizes there are: `(width, address)`; `0` when the width is not said.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Cover(pub Vec<(u32, String)>);

impl Cover {
    /// The smallest that is at least `px` wide, or the largest there is.
    pub fn at(&self, px: u32) -> Option<&str> {
        let enough = self.0.iter().filter(|c| c.0 >= px).min_by_key(|c| c.0);
        enough.or_else(|| self.0.iter().max_by_key(|c| c.0)).map(|c| c.1.as_str())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    /// `spotify:track:…`
    pub uri: String,
    pub name: String,
    pub artist: String,
    pub album: String,
    pub cover: Cover,
    pub ms: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    #[default]
    List,
    Album,
    Artist,
    /// The songs the person likes: it has no address of its own.
    Liked,
}

/// Something with songs inside.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shelf {
    pub kind: Kind,
    pub uri: String,
    pub name: String,
    /// Whose it is: the artist of an album, the owner of a list.
    pub by: String,
    pub cover: Cover,
    pub count: Option<u32>,
    /// Of an album.
    pub year: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// How it sounds now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playing {
    pub track: Option<Track>,
    pub on: bool,
    pub at_ms: i64,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// 0–100. `None`: it cannot be changed from here.
    pub volume: Option<u8>,
    /// Where: its name.
    pub place: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// `Computer`, `Smartphone`, `Speaker`…
    pub kind: String,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The permission ended: sign in again.
    SignedOut,
    /// Not without Premium, or not on that device (403).
    NotAllowed,
    /// Nowhere to sound.
    NoDevice,
    Gone,
    /// Asked too much: again after so many seconds.
    Busy(u64),
    Refused(u16),
    Network,
    /// The answer was not what was expected.
    Odd,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn message(&self) -> String {
        use folio_i18n::tr;
        match self {
            Error::SignedOut => tr!("music-err-signed-out"),
            Error::NotAllowed => tr!("music-err-not-allowed"),
            Error::NoDevice => tr!("music-err-no-device"),
            Error::Gone => tr!("music-err-gone"),
            Error::Busy(_) => tr!("music-err-busy"),
            Error::Network => tr!("music-err-network"),
            Error::Refused(_) | Error::Odd => tr!("music-err-odd"),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::SignedOut => f.write_str("signed out"),
            Error::NotAllowed => f.write_str("HTTP 403"),
            Error::NoDevice => f.write_str("no device"),
            Error::Gone => f.write_str("HTTP 404"),
            Error::Busy(s) => write!(f, "rate limited, {s} s"),
            Error::Refused(s) => write!(f, "HTTP {s}"),
            Error::Network => f.write_str("no answer"),
            Error::Odd => f.write_str("unexpected answer"),
        }
    }
}

impl std::error::Error for Error {}

/// `spotify:track:…` or `https://open.spotify.com/…/track/…` → (`track`, its id).
pub fn spotify_ref(text: &str) -> Option<(&'static str, String)> {
    let t = text.trim();
    let mut parts: Vec<&str> = if let Some(r) = t.strip_prefix("spotify:") {
        r.split(':').collect()
    } else {
        t.strip_prefix("https://open.spotify.com/")?.split(['?', '#']).next()?.split('/').collect()
    };
    // (`/intl-es/track/…`)
    if parts.first().is_some_and(|p| p.starts_with("intl-")) {
        parts.remove(0);
    }
    let kind = ["track", "album", "playlist", "artist", "episode", "show"].into_iter().find(|k| parts.first() == Some(k))?;
    let id = parts.get(1).filter(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_alphanumeric()))?;
    Some((kind, id.to_string()))
}

/// The address of something of Spotify, for the browser and for the block of a page.
pub fn open_url(uri: &str) -> Option<String> {
    let (kind, id) = spotify_ref(uri)?;
    Some(format!("https://open.spotify.com/{kind}/{id}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_of_spotify() {
        assert_eq!(spotify_ref("spotify:track:4uLU6hMC"), Some(("track", "4uLU6hMC".into())));
        assert_eq!(spotify_ref("https://open.spotify.com/intl-es/album/1a?si=x"), Some(("album", "1a".into())));
        for bad in ["spotify:user:x", "https://open.spotify.com/", "https://evil.com/track/1", "spotify:track:../x", ""] {
            assert_eq!(spotify_ref(bad), None, "{bad}");
        }
        assert_eq!(open_url("spotify:playlist:9z").as_deref(), Some("https://open.spotify.com/playlist/9z"));
    }

    #[test]
    fn the_cover_that_is_enough() {
        let c = Cover(vec![(640, "l".into()), (300, "m".into()), (64, "s".into())]);
        assert_eq!((c.at(50), c.at(64), c.at(65), c.at(900)), (Some("s"), Some("s"), Some("m"), Some("l")));
        assert_eq!(Cover::default().at(1), None);
    }
}
