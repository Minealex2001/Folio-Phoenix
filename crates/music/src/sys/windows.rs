//! The media controls of Windows (`GlobalSystemMediaTransportControlsSessionManager`), as the old app's
//! `system_media_plugin.cpp`.

use std::sync::Arc;

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;
use windows::core::Result;

use super::{Art, Order, Other};

/// 100 ns, as Windows counts.
const TICKS: i64 = 10_000;

fn sessions() -> Result<Vec<Session>> {
    let l = Manager::RequestAsync()?.join()?.GetSessions()?;
    (0..l.Size()?).map(|i| l.GetAt(i)).collect()
}

pub fn all(last: Option<&Other>) -> Vec<Other> {
    sessions().unwrap_or_default().iter().filter_map(|s| one(s, last).ok()).collect()
}

fn one(s: &Session, last: Option<&Other>) -> Result<Other> {
    let id = s.SourceAppUserModelId()?.to_string();
    let m = s.TryGetMediaPropertiesAsync()?.join()?;
    let (title, artist) = (m.Title()?.to_string(), m.Artist()?.to_string());
    let (info, line) = (s.GetPlaybackInfo()?, s.GetTimelineProperties()?);
    let (on, can) = (info.PlaybackStatus()? == Status::Playing, info.Controls()?);
    // The cover comes a little after the title: until there is one, it is asked for again.
    let cover = match last.filter(|l| l.id == id && l.title == title && l.artist == artist && l.cover != Art::None) {
        Some(l) => l.cover.clone(),
        None => picture(&m).map_or(Art::None, |b| Art::Bytes(Arc::new(b))),
    };
    // Where it was when it was last said, and since then.
    let mut at = line.Position()?.Duration;
    if on {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64) * TICKS + 116_444_736_000_000_000;
        at += (now - line.LastUpdatedTime()?.UniversalTime).clamp(0, 3600 * 1000 * TICKS);
    }
    let ms = line.EndTime()?.Duration / TICKS;
    Ok(Other {
        app: name(&id),
        title,
        artist,
        on,
        at_ms: if ms > 0 { (at / TICKS).min(ms) } else { at / TICKS },
        ms,
        cover,
        next: can.IsNextEnabled()?,
        previous: can.IsPreviousEnabled()?,
        seek: can.IsPlaybackPositionEnabled()?,
        id,
    })
}

/// `Spotify.exe` → `Spotify`; `Microsoft.ZuneMusic_8wekyb…!App` says nothing to anybody.
fn name(id: &str) -> String {
    id.strip_suffix(".exe").filter(|n| !n.contains(['\\', '!'])).unwrap_or("").to_string()
}

fn picture(m: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties) -> Option<Vec<u8>> {
    let s = m.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let n = s.Size().ok().filter(|n| (1..4 << 20).contains(n))? as u32;
    let r = DataReader::CreateDataReader(&s).ok()?;
    let n = r.LoadAsync(n).ok()?.join().ok()?;
    let mut b = vec![0; n as usize];
    r.ReadBytes(&mut b).ok()?;
    Some(b)
}

pub fn order(to: &Other, o: Order) -> std::result::Result<(), String> {
    let run = || -> Result<bool> {
        for s in sessions()? {
            if s.SourceAppUserModelId()? == to.id.as_str() {
                return match o {
                    Order::Play => s.TryPlayAsync()?,
                    Order::Pause => s.TryPauseAsync()?,
                    Order::Next => s.TrySkipNextAsync()?,
                    Order::Previous => s.TrySkipPreviousAsync()?,
                    Order::Seek(ms) => s.TryChangePlaybackPositionAsync(ms.max(0) * TICKS)?,
                }
                .join();
            }
        }
        Ok(false)
    };
    match run() {
        Ok(true) => Ok(()),
        Ok(false) => Err("refused".into()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_can_be_asked() {
        let _ = super::all(None);
        assert_eq!((super::name("Spotify.exe").as_str(), super::name("X_8wek!App").as_str()), ("Spotify", ""));
    }
}
