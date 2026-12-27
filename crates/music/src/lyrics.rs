//! The words of a song, from LRCLIB (`https://lrclib.net/docs`): with the times when somebody wrote them. Whether they
//! may be asked for at all is the caller's business.

use std::time::Duration;

use crate::{Error, Result, Track};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lyrics {
    pub lines: Vec<Line>,
    /// The times are true. Otherwise they are all 0.
    pub timed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub ms: i64,
    pub text: String,
}

impl Lyrics {
    /// The line that is sung at `ms`; none before the first.
    pub fn line_at(&self, ms: i64) -> Option<usize> {
        if self.timed { self.lines.partition_point(|l| l.ms <= ms).checked_sub(1) } else { None }
    }
}

fn host() -> String {
    #[cfg(debug_assertions)]
    if let Ok(a) = std::env::var("FOLIO_TEST_SPOTIFY") {
        return a;
    }
    "https://lrclib.net".into()
}

/// `None`: nobody wrote them.
pub fn get(t: &Track) -> Result<Option<Lyrics>> {
    let mut u = url::Url::parse(&format!("{}/api/get", host())).map_err(|_| Error::Odd)?;
    let secs = ((t.ms + 500) / 1000).to_string();
    u.query_pairs_mut().extend_pairs([("track_name", t.name.as_str()), ("artist_name", &t.artist), ("album_name", &t.album), ("duration", &secs)]);
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(15))).user_agent("Folio").build().into();
    let mut r = agent.get(u.as_str()).call().map_err(|_| Error::Network)?;
    match r.status().as_u16() {
        200 => {}
        404 => return Ok(None),
        429 => return Err(Error::Busy(60)),
        s => return Err(Error::Refused(s)),
    }
    let text = r.body_mut().with_config().limit(1 << 20).read_to_string().map_err(|_| Error::Network)?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|_| Error::Odd)?;
    let of = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("");
    let l = read(of("syncedLyrics"), of("plainLyrics"));
    Ok(Some(l).filter(|l| !l.lines.is_empty()))
}

fn read(synced: &str, plain: &str) -> Lyrics {
    let mut lines: Vec<Line> = synced.lines().flat_map(timed_line).collect();
    if !lines.is_empty() {
        lines.sort_by_key(|l| l.ms);
        return Lyrics { lines, timed: true };
    }
    let lines = plain.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| Line { ms: 0, text: l.into() }).collect();
    Lyrics { lines, timed: false }
}

/// `[01:02.50][02:10.00] words`: once for each time. Without words, a pause.
fn timed_line(l: &str) -> Vec<Line> {
    let (mut rest, mut at) = (l.trim(), Vec::new());
    while let Some((stamp, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
        let Some(ms) = stamp.split_once(':').and_then(|(m, s)| Some(m.parse::<i64>().ok()? * 60_000 + (s.parse::<f64>().ok()? * 1000.).round() as i64)) else { break };
        at.push(ms);
        rest = after.trim_start();
    }
    let text = if rest.is_empty() { "♪" } else { rest };
    at.into_iter().map(|ms| Line { ms, text: text.into() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_with_their_times() {
        let l = read("[ar: x]\n[00:05.50] Two\n[00:01.00][00:09.00] One\n[00:12.1]\n", "ignored");
        assert!(l.timed);
        assert_eq!(l.lines.iter().map(|l| (l.ms, l.text.as_str())).collect::<Vec<_>>(), [(1000, "One"), (5500, "Two"), (9000, "One"), (12100, "♪")]);
        assert_eq!((l.line_at(0), l.line_at(5500), l.line_at(99_999)), (None, Some(1), Some(3)));
        let p = read("", "a\n\n b ");
        assert_eq!((p.timed, p.lines.len(), p.line_at(5)), (false, 2, None));
    }
}
