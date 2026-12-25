//! A recording of this computer (or phone) heard by Quill Cloud, on a thread of its own: `folio_meeting::far` cuts it and
//! keeps what comes back, `cloud::hear` asks. Not in a browser, which records nothing.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use web_time::{Duration, Instant};

use folio_cloud_proto::ink::{Hear, HearVoice, HeardBit};
use folio_llm::{CancelToken, ErrorKind, LlmError};
use folio_meeting::far::{self, Piece, Said};
use folio_meeting::journal::{self, State};
use folio_meeting::proto::Line;
use sha2::{Digest, Sha256};

use crate::cloud;

/// How it goes.
#[derive(Clone, Debug, Default)]
pub struct Now {
    /// Pieces heard, of how many.
    pub done: usize,
    pub of: usize,
    /// What was said up to there.
    pub lines: Vec<Line>,
    /// It is over: all of it, or why not. What was heard is kept in its folder either way.
    pub end: Option<Result<(), (ErrorKind, String)>>,
}

struct Inner {
    cancel: CancelToken,
    now: Mutex<Now>,
}

#[derive(Clone)]
pub struct Hearing(Arc<Inner>);

/// `far::hear` also fails with the disk.
struct Why(LlmError);

impl From<std::io::Error> for Why {
    fn from(e: std::io::Error) -> Self {
        Why(LlmError::new(ErrorKind::Server, e.to_string()))
    }
}

/// Pieces that come to `ms`.
fn pieces(ms: i64) -> usize {
    (ms.max(0) as usize).div_ceil(far::PIECE_MS as usize)
}

impl Hearing {
    /// Go on with what is missing of the recording in `dir`. `given`: the permissions there are.
    pub fn start(dir: PathBuf, eu: bool, given: Vec<String>) -> Self {
        Self::with(dir, move |h, talk, cancel| folio_llm::now(cloud::hear(h, talk, eu, &given, cancel)).map(|r| r.0))
    }

    fn with(dir: PathBuf, ask: impl Fn(Hear, &str, &CancelToken) -> Result<Vec<HeardBit>, LlmError> + Send + 'static) -> Self {
        let me = Self(Arc::new(Inner { cancel: CancelToken::new(), now: Mutex::default() }));
        let on = me.clone();
        let run = move || {
            let end = on.run(&dir, ask).map_err(|Why(e)| {
                folio_log::info("quill: cloud: recording not heard to its end", &[("kind", folio_log::text(format!("{:?}", e.kind)))]);
                (e.kind, e.message)
            });
            on.lock().end = Some(end);
        };
        if std::thread::Builder::new().name("folio-hearing".into()).spawn(run).is_err() {
            me.lock().end = Some(Err((ErrorKind::Server, String::new())));
        }
        me
    }

    fn lock(&self) -> MutexGuard<'_, Now> {
        self.0.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn now(&self) -> Now {
        self.lock().clone()
    }

    pub fn stop(&self) {
        self.0.cancel.cancel();
    }

    fn told(&self, st: &State) {
        let done = pieces(st.far_until);
        let mut n = self.lock();
        n.lines = far::lines(st, &st.far);
        n.of = done + pieces(far::left_ms(st));
        n.done = done.min(n.of);
    }

    fn run(&self, dir: &Path, ask: impl Fn(Hear, &str, &CancelToken) -> Result<Vec<HeardBit>, LlmError>) -> Result<(), Why> {
        let st = journal::read(dir)?;
        // (not the name of the folder, which has the date)
        let talk: String = Sha256::digest(dir.file_name().unwrap_or_default().as_encoded_bytes())[..16].iter().map(|b| format!("{b:02x}")).collect();
        let cancel = &self.0.cancel;
        let hear = |p: Piece| {
            let h = Hear { audio: p.audio, language: st.language.clone(), voices: p.voices.into_iter().map(|(name, audio)| HearVoice { name, audio }).collect() };
            let mut tries = 0;
            loop {
                if cancel.is_cancelled() {
                    return Err(Why(LlmError::cancelled()));
                }
                match ask(h.clone(), &talk, cancel) {
                    Ok(v) => return Ok(v.into_iter().map(|b| Said { start_ms: b.start_ms, end_ms: b.end_ms, who: b.who, text: b.text }).collect()),
                    // A moment without connection does not stop an hour of recording.
                    Err(e) if tries < 2 && matches!(e.kind, ErrorKind::Network | ErrorKind::Server | ErrorKind::RateLimit) => {
                        tries += 1;
                        let end = Instant::now() + Duration::from_secs(4 * tries);
                        while Instant::now() < end && !cancel.is_cancelled() {
                            std::thread::sleep(Duration::from_millis(100));
                        }
                    }
                    Err(e) => return Err(Why(e)),
                }
            }
        };
        far::hear(dir, &st, hear, |_| {
            if let Ok(st) = journal::read(dir) {
                self.told(&st);
            }
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_meeting::journal::{Journal, Rec, SEG_RATE};

    fn recorded(dir: &Path) {
        let mut j = Journal::open(dir).unwrap();
        j.add(&Rec::Start { v: 1, created_ms: 0, mic: true, system: false, language: Some("es".into()), model: String::new(), meta: Default::default() }, false).unwrap();
        let tone: Vec<i16> = (0..160_000).flat_map(|i| [((i as f32 * 0.1).sin() * 8000.0) as i16, 0]).collect();
        folio_meeting::wav::write_atomic(&journal::seg_path(dir, 1), 2, SEG_RATE, &tone).unwrap();
        j.add(&Rec::Seg { n: 1, t0_ms: 0, frames: 160_000 }, false).unwrap();
    }

    fn over(h: &Hearing) -> Now {
        loop {
            let n = h.now();
            if n.end.is_some() {
                return n;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn it_goes_on_where_it_stopped() {
        let d = tempfile::tempdir().unwrap();
        recorded(d.path());
        let n = over(&Hearing::with(d.path().into(), |_, _, _| Err(LlmError::new(ErrorKind::Ink, "none"))));
        assert_eq!((n.done, n.of, n.lines.len()), (0, 1, 0));
        assert_eq!(n.end, Some(Err((ErrorKind::Ink, "none".into()))));

        let n = over(&Hearing::with(d.path().into(), |h, talk, _| {
            assert_eq!((h.language.as_deref(), talk.len()), (Some("es"), 32));
            Ok(vec![HeardBit { start_ms: 0, end_ms: 900, who: "a".into(), text: "hola".into() }])
        }));
        assert_eq!((n.done, n.of, n.lines[0].text.as_str(), n.end), (1, 1, "hola", Some(Ok(()))));

        // All of it: nothing more is asked.
        assert_eq!(over(&Hearing::with(d.path().into(), |_, _, _| panic!("it was heard"))).end, Some(Ok(())));
    }

    #[test]
    fn stopping_it_is_not_a_failure_that_is_tried_again() {
        let d = tempfile::tempdir().unwrap();
        recorded(d.path());
        let h = Hearing::with(d.path().into(), |_, _, c| {
            while !c.is_cancelled() {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(LlmError::cancelled())
        });
        h.stop();
        assert!(matches!(over(&h).end, Some(Err((ErrorKind::Cancelled, _)))));
    }
}
