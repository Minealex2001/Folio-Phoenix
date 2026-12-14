//! The session folder and its journal: the truth about a recording, written as it happens so that a
//! crash (of the worker or of Folio) loses at most the last unsaved segment.
//!
//! Folder `<sessions>/<id>/`:
//! - `seg-000001.wav` ... : 10 s each, 16 kHz, 16-bit, stereo (left = microphone, right = system output),
//!   each written whole and renamed into place, so a segment is either complete or absent;
//! - `journal.ndjson`: one JSON object per line, appended (see [`Rec`]);
//! - `audio.wav`: written at the end, the whole meeting mixed to mono (what the notebook keeps).
//!
//! These files are NOT encrypted: they live in the app's local data folder, outside any notebook, only
//! while the meeting records and until Folio has stored the audio in the notebook (encrypted when the
//! notebook is). Then the folder is deleted.

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::proto::{Lane, Line, Mark};

pub const JOURNAL: &str = "journal.ndjson";
pub const FINAL_AUDIO: &str = "audio.wav";
pub const SEG_RATE: u32 = 16_000;
pub const SEG_CHANNELS: u16 = 2;
/// Samples per track in a full segment (10 s).
pub const SEG_SAMPLES: usize = 160_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Rec {
    Start { v: u32, created_ms: i64, mic: bool, system: bool, language: Option<String>, model: String, #[serde(default)] meta: Value },
    Meta { meta: Value },
    /// Segment `n` (from 1) is on disk: `t0_ms` is its start in recording time, `frames` its length.
    Seg { n: u32, t0_ms: i64, frames: u32 },
    /// A transcribed utterance (also when the text came out empty, so recovery knows it was done).
    Text { lane: Lane, start_ms: i64, end_ms: i64, text: String },
    Bookmark { at_ms: i64, kind: String },
    /// The app's bookmarks: replace every earlier `bookmark` / `marks`.
    Marks { marks: Vec<Mark> },
    Resumed { at_ms: i64 },
    Stopped { duration_ms: i64 },
    Finished { duration_ms: i64, audio: Option<String>, model: String },
    /// Speaker separation began. Read back, it means a crash during it: recovery skips it so that a
    /// recording is never blocked by it.
    Speakers,
}

pub struct Journal {
    f: File,
}

impl Journal {
    pub fn open(dir: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let f = OpenOptions::new().create(true).append(true).open(dir.join(JOURNAL))?;
        Ok(Self { f })
    }

    /// Append one record. `sync`: wait until it is on disk (segments, stop, finish).
    pub fn add(&mut self, r: &Rec, sync: bool) -> io::Result<()> {
        let mut line = serde_json::to_string(r).map_err(io::Error::other)?;
        line.push('\n');
        self.f.write_all(line.as_bytes())?;
        if sync { self.f.sync_data() } else { Ok(()) }
    }
}

pub fn seg_path(dir: &Path, n: u32) -> PathBuf {
    dir.join(format!("seg-{n:06}.wav"))
}

/// Everything a journal says, read back (a torn last line is ignored).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub created_ms: i64,
    pub mic: bool,
    pub system: bool,
    pub language: Option<String>,
    pub model: String,
    /// Start meta merged with every later `meta` record.
    pub meta: Value,
    pub segs: Vec<(u32, i64, u32)>,
    pub texts: Vec<Line>,
    pub bookmarks: Vec<Mark>,
    pub stopped: Option<i64>,
    pub finished: Option<(i64, Option<String>)>,
    pub started: bool,
    pub speakers_tried: bool,
}

impl State {
    /// Recording time covered by the segments on disk.
    pub fn recorded_ms(&self) -> i64 {
        self.segs.iter().map(|(_, t0, f)| t0 + *f as i64 * 1000 / SEG_RATE as i64).max().unwrap_or(0)
    }

    /// End of the last transcribed utterance of a track.
    pub fn transcribed_until(&self, lane: Lane) -> i64 {
        self.texts.iter().filter(|l| l.lane == lane).map(|l| l.end_ms).max().unwrap_or(0)
    }

    pub fn title(&self) -> String {
        self.meta.get("title").and_then(Value::as_str).unwrap_or("").to_string()
    }
}

fn merge(into: &mut Value, from: &Value) {
    match (into, from) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in b {
                a.insert(k.clone(), v.clone());
            }
        }
        (a, b) => *a = b.clone(),
    }
}

pub fn read(dir: &Path) -> io::Result<State> {
    let f = File::open(dir.join(JOURNAL))?;
    let mut s = State { meta: Value::Object(Default::default()), ..Default::default() };
    for line in BufReader::new(f).lines() {
        let Ok(line) = line else { break };
        let Ok(r) = serde_json::from_str::<Rec>(&line) else { continue };
        match r {
            Rec::Start { created_ms, mic, system, language, model, meta, .. } => {
                s.started = true;
                s.created_ms = created_ms;
                s.mic = mic;
                s.system = system;
                s.language = language;
                s.model = model;
                merge(&mut s.meta, &meta);
            }
            Rec::Meta { meta } => merge(&mut s.meta, &meta),
            Rec::Seg { n, t0_ms, frames } => {
                // a segment whose file is gone is not counted
                if seg_path(dir, n).is_file() {
                    s.segs.push((n, t0_ms, frames));
                }
            }
            Rec::Text { lane, start_ms, end_ms, text } => s.texts.push(Line { lane, start_ms, end_ms, text, speaker: None }),
            Rec::Bookmark { at_ms, kind } => s.bookmarks.push(Mark { at_ms, kind, label: String::new() }),
            Rec::Marks { marks } => s.bookmarks = marks,
            Rec::Resumed { .. } => {}
            Rec::Stopped { duration_ms } => s.stopped = Some(duration_ms),
            Rec::Finished { duration_ms, audio, .. } => s.finished = Some((duration_ms, audio)),
            Rec::Speakers => s.speakers_tried = true,
        }
    }
    s.segs.sort_by_key(|x| x.0);
    s.segs.dedup_by_key(|x| x.0);
    Ok(s)
}

/// Session folders under `root` that have a journal, newest first.
pub fn list(root: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(root) else { return Vec::new() };
    let mut v: Vec<(String, PathBuf, std::time::SystemTime)> = rd
        .flatten()
        .filter(|e| e.path().join(JOURNAL).is_file())
        .map(|e| {
            let t = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            (e.file_name().to_string_lossy().into_owned(), e.path(), t)
        })
        .collect();
    v.sort_by(|a, b| b.2.cmp(&a.2));
    v.into_iter().map(|(a, b, _)| (a, b)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_read_back_and_a_torn_line_is_ignored() {
        let root = tempfile::tempdir().unwrap();
        let d = root.path().join("s1");
        let d = &d;
        let mut j = Journal::open(d).unwrap();
        j.add(&Rec::Start { v: 1, created_ms: 5, mic: true, system: false, language: None, model: "base".into(), meta: serde_json::json!({"title": "T", "page": "p"}) }, true).unwrap();
        crate::wav::write_atomic(&seg_path(d, 1), 2, 16_000, &[0; 320_000]).unwrap();
        j.add(&Rec::Seg { n: 1, t0_ms: 0, frames: 160_000 }, true).unwrap();
        j.add(&Rec::Seg { n: 2, t0_ms: 10_000, frames: 160_000 }, true).unwrap(); // file missing
        j.add(&Rec::Text { lane: Lane::Mic, start_ms: 100, end_ms: 2_000, text: "hola".into() }, false).unwrap();
        j.add(&Rec::Meta { meta: serde_json::json!({"page": "p2", "block": "b"}) }, false).unwrap();
        j.add(&Rec::Bookmark { at_ms: 900, kind: "decision".into() }, false).unwrap();
        drop(j);
        let mut j2 = Journal::open(d).unwrap();
        j2.add(&Rec::Marks { marks: vec![Mark { at_ms: 500, kind: "important".into(), label: String::new() }] }, false).unwrap();
        j2.add(&Rec::Bookmark { at_ms: 1_200, kind: "note".into() }, false).unwrap();
        j2.add(&Rec::Marks { marks: vec![Mark { at_ms: 900, kind: "decision".into(), label: String::new() }] }, false).unwrap();
        drop(j2);
        let mut f = OpenOptions::new().append(true).open(d.join(JOURNAL)).unwrap();
        f.write_all(br#"{"t":"stopped","durat"#).unwrap();
        let s = read(d).unwrap();
        assert!(s.started && s.mic && !s.system);
        assert_eq!(s.segs, vec![(1, 0, 160_000)]);
        assert_eq!(s.recorded_ms(), 10_000);
        assert_eq!(s.transcribed_until(Lane::Mic), 2_000);
        assert_eq!(s.transcribed_until(Lane::System), 0);
        assert_eq!(s.meta["page"], "p2");
        assert_eq!(s.meta["block"], "b");
        assert_eq!(s.title(), "T");
        assert_eq!(s.bookmarks, vec![Mark { at_ms: 900, kind: "decision".into(), label: String::new() }]);
        assert!(s.stopped.is_none() && s.finished.is_none());
        assert_eq!(list(root.path()), vec![("s1".to_string(), d.clone())]);
    }
}
