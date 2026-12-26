//! What another application plays, and its controls: MPRIS in Linux, the media controls of Windows, and Music and
//! Spotify in macOS, which lets no other application be seen. Blocking.

#[cfg_attr(target_os = "linux", path = "sys/linux.rs")]
#[cfg_attr(windows, path = "sys/windows.rs")]
#[cfg_attr(target_os = "macos", path = "sys/macos.rs")]
#[cfg_attr(not(any(target_os = "linux", windows, target_os = "macos")), path = "sys/none.rs")]
mod sys;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Other {
    /// How it is found again, to give it an order.
    pub id: String,
    /// The name of the application, when it is known.
    pub app: String,
    pub title: String,
    pub artist: String,
    pub on: bool,
    pub at_ms: i64,
    /// 0: it does not say (a live stream).
    pub ms: i64,
    pub cover: Art,
    pub next: bool,
    pub previous: bool,
    pub seek: bool,
}

impl Other {
    pub fn is_spotify(&self) -> bool {
        self.id.to_ascii_lowercase().contains("spotify") || self.app.to_ascii_lowercase().contains("spotify")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Art {
    #[default]
    None,
    File(std::path::PathBuf),
    Bytes(std::sync::Arc<Vec<u8>>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Play,
    Pause,
    Next,
    Previous,
    Seek(i64),
}

/// What sounds; if nothing does, what is paused. `last`: what was there the last time, whose cover is not read again.
/// `without_spotify`: Folio already shows it by another way.
pub fn look(last: Option<&Other>, without_spotify: bool) -> Option<Other> {
    let mut all: Vec<Other> = sys::all(last).into_iter().filter(|o| !o.title.is_empty() && !(without_spotify && o.is_spotify())).collect();
    // The same one while it is as good as the others.
    all.sort_by_key(|o| (!o.on, last.is_none_or(|l| l.id != o.id)));
    all.into_iter().next()
}

pub fn order(to: &Other, o: Order) {
    if let Err(e) = sys::order(to, o) {
        folio_log::warn("music: another application did not take the order", &[("reason", folio_log::text(&e))]);
    }
}
