//! «Voces conocidas» (migration `voices`, see `schema.rs` and docs/referencia/reuniones-motor.md §4).
//!
//! Two tables, inside the notebook database: an encrypted notebook keeps them encrypted, they go into its backups
//! (the backup copies the database) and never into an export (exports write pages and blocks, not these tables).
//! Nothing here crosses notebooks.
//!
//! - `voices`: the voices the user named and chose to remember. Each holds one print (the running mean of the
//!   prints it learnt from, weighted by speech and normalised again), the embedding model that made it (prints of
//!   different models never compare), how many meetings and how much speech it was heard in, and where its last
//!   sample is (meeting block, page and span: «Escuchar» plays it from that meeting's audio; no audio is kept here).
//! - `voice_meeting`: one row per separated speaker of a meeting («Hablante N» as the engine gave it), with its print
//!   and what Folio decided (known / proposed / new / named / short), the label its lines have now, the voices the
//!   user turned down for it, and what undoes the last change. A row lets a speaker be named (and remembered) later,
//!   after a restart.
//!
//! The store never logs names: ids and counts only.

use crate::roles::Action;
use anyhow::{Result, bail};
use rusqlite::{OptionalExtension, Row, params};
use serde_json::{Value, json};

use crate::store::{Store, now_ms};

/// `voice_meeting.state`: a saved voice named this speaker by itself.
pub const VOICE_KNOWN: &str = "known";
/// A saved voice is proposed («¿Marta Gil?»), waiting for Sí / No.
pub const VOICE_PROPOSED: &str = "proposed";
/// Nobody saved sounds like it (or the user said «No»).
pub const VOICE_NEW: &str = "new";
/// The user named it (and, with «Recordar», the voice learnt from it).
pub const VOICE_NAMED: &str = "named";
/// Too little speech to compare or remember.
pub const VOICE_SHORT: &str = "short";

/// A voice heard in fewer meetings than this is still «Aprendiendo».
pub const LEARNING_MEETINGS: i64 = 3;

/// A saved voice.
#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    pub id: i64,
    pub name: String,
    pub model: String,
    /// L2-normalised mean print.
    pub vector: Vec<f32>,
    /// Speech (ms) behind the mean: the weight of the old mean when a new print is added.
    pub weight_ms: i64,
    /// Prints averaged into it.
    pub prints: i64,
    /// Meetings it was heard in.
    pub meetings: i64,
    /// Speech heard in all of them (ms).
    pub speech_ms: i64,
    pub created_at: i64,
    /// Unix ms of the last meeting it was heard in.
    pub heard_at: i64,
    /// That meeting's `meeting_note` block and page, and the span of its sample (ms of that recording).
    pub last_meeting: Option<String>,
    pub last_page: Option<String>,
    pub sample: Option<(i64, i64)>,
}

impl Voice {
    /// «Aprendiendo»: heard in few meetings yet.
    pub fn learning(&self) -> bool {
        self.meetings < LEARNING_MEETINGS
    }
}

/// A separated speaker of a meeting.
#[derive(Clone, Debug, PartialEq)]
pub struct MeetingVoice {
    /// The `meeting_note` block.
    pub meeting: String,
    /// The label the engine gave («Hablante 2»); the key with `meeting`.
    pub speaker: String,
    pub page: String,
    /// The label its lines have now.
    pub label: String,
    pub model: String,
    /// Empty once the voice it belonged to was forgotten.
    pub vector: Vec<f32>,
    pub speech_ms: i64,
    pub sample: Option<(i64, i64)>,
    /// One of the `VOICE_*` states.
    pub state: String,
    /// The voice that named it, is proposed, or learnt from it.
    pub voice_id: Option<i64>,
    /// That voice's name now (joined; `None` when there is none or it was forgotten).
    pub voice_name: Option<String>,
    /// Voices the user said it is not.
    pub rejected: Vec<i64>,
    /// An undo is waiting for the last change of this row.
    pub can_undo: bool,
}

/// A speaker to record for a meeting (after recognition).
#[derive(Clone, Debug, PartialEq)]
pub struct NewMeetingVoice {
    pub speaker: String,
    pub model: String,
    pub vector: Vec<f32>,
    pub speech_ms: i64,
    pub sample: Option<(i64, i64)>,
    pub state: String,
    pub voice_id: Option<i64>,
}

/// Who a speaker is being named as.
#[derive(Clone, Debug, PartialEq)]
pub enum NameAs {
    /// «Sí» on a proposal: that saved voice (its name goes on the lines).
    Voice(i64),
    /// A name typed or picked. With `remember`, the voice of that name (same model) learns from this speaker, or a
    /// new one is made.
    Name { name: String, remember: bool },
}

/// What naming did.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    /// The label the lines must take.
    pub label: String,
    /// The voice that learnt from it (`None`: not remembered).
    pub voice_id: Option<i64>,
    pub created: bool,
}

/// What brings back forgotten or merged voices («Deshacer»).
#[derive(Clone, Debug, PartialEq)]
pub struct VoicesUndo {
    voices: Vec<Voice>,
    rows: Vec<MeetingVoice>,
}

fn to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn from_blob(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

/// Running mean weighted by speech, normalised again (the same as `folio_meeting::voices::weighted_mean`).
fn mean(old: &[f32], old_ms: i64, new: &[f32], new_ms: i64) -> Vec<f32> {
    if old.len() != new.len() || old.is_empty() {
        return if old.is_empty() { new.to_vec() } else { old.to_vec() };
    }
    let (wa, wb) = (old_ms.max(1) as f64, new_ms.max(1) as f64);
    let mut out: Vec<f32> = old.iter().zip(new).map(|(a, b)| ((*a as f64 * wa + *b as f64 * wb) / (wa + wb)) as f32).collect();
    let n = out.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 1e-12 {
        out.iter_mut().for_each(|x| *x /= n);
    }
    out
}

const VOICE_COLS: &str = "id, name, model, vec, weight_ms, prints, meetings, speech_ms, created_at, heard_at, last_meeting, last_page, sample_from, sample_to";

fn voice_row(r: &Row) -> rusqlite::Result<Voice> {
    let b: Vec<u8> = r.get(3)?;
    let (a, z): (Option<i64>, Option<i64>) = (r.get(12)?, r.get(13)?);
    Ok(Voice {
        id: r.get(0)?,
        name: r.get(1)?,
        model: r.get(2)?,
        vector: from_blob(&b),
        weight_ms: r.get(4)?,
        prints: r.get(5)?,
        meetings: r.get(6)?,
        speech_ms: r.get(7)?,
        created_at: r.get(8)?,
        heard_at: r.get(9)?,
        last_meeting: r.get(10)?,
        last_page: r.get(11)?,
        sample: a.zip(z),
    })
}

const ROW_COLS: &str = "m.meeting, m.speaker, m.page, m.label, m.model, m.vec, m.speech_ms, m.sample_from, m.sample_to, m.state, m.voice_id, v.name, m.rejected, m.undo IS NOT NULL";

fn meeting_row(r: &Row) -> rusqlite::Result<MeetingVoice> {
    let b: Vec<u8> = r.get(5)?;
    let (a, z): (Option<i64>, Option<i64>) = (r.get(7)?, r.get(8)?);
    let rejected: String = r.get(12)?;
    Ok(MeetingVoice {
        meeting: r.get(0)?,
        speaker: r.get(1)?,
        page: r.get(2)?,
        label: r.get(3)?,
        model: r.get(4)?,
        vector: from_blob(&b),
        speech_ms: r.get(6)?,
        sample: a.zip(z),
        state: r.get(9)?,
        voice_id: r.get(10)?,
        voice_name: r.get(11)?,
        rejected: serde_json::from_str(&rejected).unwrap_or_default(),
        can_undo: r.get(13)?,
    })
}

/// The part of a voice a meeting changes when it is heard there (restored when that meeting lets it go).
fn touch_json(v: &Voice) -> Value {
    json!({"meetings": v.meetings, "speech_ms": v.speech_ms, "heard_at": v.heard_at, "last_meeting": v.last_meeting, "last_page": v.last_page,
           "sample": v.sample.map(|(a, b)| vec![a, b])})
}

fn voice_json(v: &Voice) -> Value {
    json!({"id": v.id, "name": v.name, "model": v.model, "vec": v.vector, "weight_ms": v.weight_ms, "prints": v.prints, "meetings": v.meetings,
           "speech_ms": v.speech_ms, "created_at": v.created_at, "heard_at": v.heard_at, "last_meeting": v.last_meeting, "last_page": v.last_page,
           "sample": v.sample.map(|(a, b)| vec![a, b])})
}

fn voice_from_json(v: &Value) -> Option<Voice> {
    let i = |k: &str| v.get(k).and_then(Value::as_i64);
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let sample = v.get("sample").and_then(Value::as_array).and_then(|a| Some((a.first()?.as_i64()?, a.get(1)?.as_i64()?)));
    Some(Voice {
        id: i("id")?,
        name: s("name")?,
        model: s("model")?,
        vector: v.get("vec")?.as_array()?.iter().filter_map(Value::as_f64).map(|x| x as f32).collect(),
        weight_ms: i("weight_ms")?,
        prints: i("prints")?,
        meetings: i("meetings")?,
        speech_ms: i("speech_ms")?,
        created_at: i("created_at")?,
        heard_at: i("heard_at")?,
        last_meeting: s("last_meeting"),
        last_page: s("last_page"),
        sample,
    })
}

impl Store {
    /// Every saved voice: most heard first.
    pub fn voices_list(&self) -> Result<Vec<Voice>> {
        let mut st = self.conn.prepare_cached(&format!("SELECT {VOICE_COLS} FROM voices ORDER BY meetings DESC, speech_ms DESC, name COLLATE NOCASE"))?;
        Ok(st.query_map([], voice_row)?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn voices_count(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM voices", [], |r| r.get(0))?)
    }

    pub fn voice_get(&self, id: i64) -> Result<Option<Voice>> {
        Ok(self.conn.query_row(&format!("SELECT {VOICE_COLS} FROM voices WHERE id = ?1"), [id], voice_row).optional()?)
    }

    /// The voice called `name` made with `model` (names compared without case).
    fn voice_named(&self, name: &str, model: &str) -> Result<Option<Voice>> {
        Ok(self
            .conn
            .query_row(&format!("SELECT {VOICE_COLS} FROM voices WHERE name = ?1 COLLATE NOCASE AND model = ?2 ORDER BY meetings DESC LIMIT 1"), params![name.trim(), model], voice_row)
            .optional()?)
    }

    fn voice_put(&self, v: &Voice) -> Result<()> {
        self.conn.execute(
            // (`uid`: the voice on every device; one brought back by «Deshacer» is a new one)
            &format!(
                "INSERT INTO voices ({VOICE_COLS}, uid) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, lower(hex(randomblob(16))))
                 ON CONFLICT(id) DO UPDATE SET name = ?2, model = ?3, vec = ?4, weight_ms = ?5, prints = ?6, meetings = ?7, speech_ms = ?8, created_at = ?9,
                   heard_at = ?10, last_meeting = ?11, last_page = ?12, sample_from = ?13, sample_to = ?14"
            ),
            params![
                v.id,
                v.name,
                v.model,
                to_blob(&v.vector),
                v.weight_ms,
                v.prints,
                v.meetings,
                v.speech_ms,
                v.created_at,
                v.heard_at,
                v.last_meeting,
                v.last_page,
                v.sample.map(|s| s.0),
                v.sample.map(|s| s.1)
            ],
        )?;
        Ok(())
    }

    /// The speakers of a meeting, in the order they were recorded.
    pub fn voice_meeting_rows(&self, meeting: &str) -> Result<Vec<MeetingVoice>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {ROW_COLS} FROM voice_meeting m LEFT JOIN voices v ON v.id = m.voice_id WHERE m.meeting = ?1 ORDER BY m.ord"
        ))?;
        Ok(st.query_map([meeting], meeting_row)?.collect::<rusqlite::Result<_>>()?)
    }

    fn voice_meeting_row(&self, meeting: &str, speaker: &str) -> Result<Option<MeetingVoice>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {ROW_COLS} FROM voice_meeting m LEFT JOIN voices v ON v.id = m.voice_id WHERE m.meeting = ?1 AND m.speaker = ?2"),
                params![meeting, speaker],
                meeting_row,
            )
            .optional()?)
    }

    fn row_touch(&self, meeting: &str, speaker: &str) -> Result<Option<Value>> {
        let s: Option<Option<String>> = self.conn.query_row("SELECT touch FROM voice_meeting WHERE meeting = ?1 AND speaker = ?2", params![meeting, speaker], |r| r.get(0)).optional()?;
        Ok(s.flatten().and_then(|s| serde_json::from_str(&s).ok()))
    }

    /// Keep what recognition decided for a meeting (replacing an earlier processing of it). A speaker a saved voice
    /// named by itself (`known`) counts as heard in that voice (meetings, speech, last sample); its print is not
    /// averaged in until the user confirms or names it.
    pub fn voices_record_meeting(&mut self, meeting: &str, page: &str, rows: &[NewMeetingVoice]) -> Result<()> {
        self.require(Action::Edit)?;
        let now = now_ms();
        // (one savepoint: undone as a whole if anything fails)
        self.conn.execute_batch("SAVEPOINT voices_record")?;
        let r = (|| -> Result<()> {
            self.conn.execute("DELETE FROM voice_meeting WHERE meeting = ?1", [meeting])?;
            for (ord, n) in rows.iter().enumerate() {
                let mut touch = None;
                let mut label = n.speaker.clone();
                if n.state == VOICE_KNOWN
                    && let Some(id) = n.voice_id
                    && let Some(mut v) = self.voice_get(id)?
                {
                    touch = Some(touch_json(&v).to_string());
                    v.meetings += 1;
                    v.speech_ms += n.speech_ms;
                    v.heard_at = now;
                    v.last_meeting = Some(meeting.to_string());
                    v.last_page = Some(page.to_string());
                    v.sample = n.sample;
                    label = v.name.clone();
                    self.voice_put(&v)?;
                }
                self.conn.execute(
                    "INSERT INTO voice_meeting (meeting, speaker, ord, page, label, model, vec, speech_ms, sample_from, sample_to, state, voice_id, rejected, touch, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?14, ?5, ?6, ?7, ?8, ?9, ?10, ?11, '[]', ?12, ?13)",
                    params![meeting, n.speaker, ord as i64, page, n.model, to_blob(&n.vector), n.speech_ms, n.sample.map(|s| s.0), n.sample.map(|s| s.1), n.state, n.voice_id, touch, now, label],
                )?;
            }
            Ok(())
        })();
        match r {
            Ok(()) => self.conn.execute_batch("RELEASE voices_record")?,
            Err(e) => {
                self.conn.execute_batch("ROLLBACK TO voices_record; RELEASE voices_record")?;
                return Err(e);
            }
        }
        Ok(())
    }

    /// Put back what this meeting added to the voice it touched (meetings, speech, last sample), keeping its name
    /// and print. Returns the voice before.
    fn untouch(&self, row: &MeetingVoice) -> Result<Option<Voice>> {
        let (Some(id), Some(t)) = (row.voice_id, self.row_touch(&row.meeting, &row.speaker)?) else { return Ok(None) };
        let Some(mut v) = self.voice_get(id)? else { return Ok(None) };
        let before = v.clone();
        v.meetings = t.get("meetings").and_then(Value::as_i64).unwrap_or(v.meetings - 1).max(0);
        v.speech_ms = (v.speech_ms - row.speech_ms).max(0);
        if v.last_meeting.as_deref() == Some(row.meeting.as_str()) {
            v.heard_at = t.get("heard_at").and_then(Value::as_i64).unwrap_or(v.heard_at);
            v.last_meeting = t.get("last_meeting").and_then(Value::as_str).map(str::to_string);
            v.last_page = t.get("last_page").and_then(Value::as_str).map(str::to_string);
            v.sample = t.get("sample").and_then(Value::as_array).and_then(|a| Some((a.first()?.as_i64()?, a.get(1)?.as_i64()?)));
        }
        self.voice_put(&v)?;
        self.conn.execute("UPDATE voice_meeting SET touch = NULL WHERE meeting = ?1 AND speaker = ?2", params![row.meeting, row.speaker])?;
        Ok(Some(before))
    }

    /// The undo of a row's next change: the row as it is and the voices it may change.
    fn undo_json(&self, row: &MeetingVoice, voices: &[i64]) -> Result<String> {
        let mut vs = Vec::new();
        for id in voices {
            if let Some(v) = self.voice_get(*id)? {
                vs.push(voice_json(&v));
            }
        }
        let touch = self.row_touch(&row.meeting, &row.speaker)?;
        Ok(json!({"label": row.label, "state": row.state, "voice_id": row.voice_id, "rejected": row.rejected, "touch": touch, "voices": vs}).to_string())
    }

    /// Name a speaker of a meeting («Sí» on a proposal, a name picked or typed). With a voice to learn, its print is
    /// averaged in (weighted by speech) and the meeting counts as heard; a name with no saved voice makes one. The
    /// last change can be undone with [`Store::voice_meeting_undo`].
    pub fn voice_meeting_name(&mut self, meeting: &str, speaker: &str, who: &NameAs) -> Result<Named> {
        self.require(Action::Edit)?;
        let Some(row) = self.voice_meeting_row(meeting, speaker)? else { bail!("no such speaker") };
        let now = now_ms();
        self.conn.execute_batch("SAVEPOINT voices_name")?;
        let r = (|| -> Result<Named> {
            let target: Option<Voice> = match who {
                NameAs::Voice(id) => self.voice_get(*id)?,
                NameAs::Name { name, remember: true } if !row.vector.is_empty() && row.state != VOICE_SHORT => self.voice_named(name, &row.model)?,
                NameAs::Name { .. } => None,
            };
            let remember = match who {
                NameAs::Voice(_) => target.is_some() && !row.vector.is_empty(),
                NameAs::Name { remember, .. } => *remember && !row.vector.is_empty() && row.state != VOICE_SHORT,
            };
            let label = match (who, &target) {
                (NameAs::Voice(_), Some(v)) => v.name.clone(),
                (NameAs::Voice(_), None) => bail!("the voice is gone"),
                (NameAs::Name { name, .. }, _) => name.trim().to_string(),
            };
            let mut touched: Vec<i64> = row.voice_id.into_iter().collect();
            touched.extend(target.as_ref().map(|v| v.id));
            let undo = self.undo_json(&row, &touched)?;
            // the voice it was counted in before, if another one, lets this meeting go
            let same = target.as_ref().is_some_and(|t| Some(t.id) == row.voice_id);
            if !same || !remember {
                self.untouch(&row)?;
            }
            let mut voice_id = None;
            let mut created = false;
            if remember {
                let already = same && self.row_touch(meeting, speaker)?.is_some();
                let v = match target {
                    Some(mut v) => {
                        if !already {
                            self.conn.execute("UPDATE voice_meeting SET touch = ?3 WHERE meeting = ?1 AND speaker = ?2", params![meeting, speaker, touch_json(&v).to_string()])?;
                            v.meetings += 1;
                            v.speech_ms += row.speech_ms;
                        }
                        v.vector = mean(&v.vector, v.weight_ms, &row.vector, row.speech_ms);
                        v.weight_ms += row.speech_ms;
                        v.prints += 1;
                        v
                    }
                    None => {
                        created = true;
                        let id: i64 = self.conn.query_row("SELECT COALESCE(MAX(id), 0) + 1 FROM voices", [], |r| r.get(0))?;
                        self.conn.execute("UPDATE voice_meeting SET touch = ?3 WHERE meeting = ?1 AND speaker = ?2", params![meeting, speaker, json!({"meetings": 0, "created": true}).to_string()])?;
                        Voice {
                            id,
                            name: label.clone(),
                            model: row.model.clone(),
                            vector: row.vector.clone(),
                            weight_ms: row.speech_ms,
                            prints: 1,
                            meetings: 1,
                            speech_ms: row.speech_ms,
                            created_at: now,
                            heard_at: now,
                            last_meeting: None,
                            last_page: None,
                            sample: None,
                        }
                    }
                };
                let v = Voice { heard_at: now, last_meeting: Some(meeting.to_string()), last_page: Some(row.page.clone()), sample: row.sample.or(v.sample), ..v };
                self.voice_put(&v)?;
                voice_id = Some(v.id);
            }
            let undo = match (created, serde_json::from_str::<Value>(&undo)) {
                (true, Ok(Value::Object(mut o))) => {
                    o.insert("created".into(), voice_id.into());
                    Value::Object(o).to_string()
                }
                _ => undo,
            };
            self.conn.execute(
                "UPDATE voice_meeting SET label = ?3, state = ?4, voice_id = ?5, undo = ?6 WHERE meeting = ?1 AND speaker = ?2",
                params![meeting, speaker, label, VOICE_NAMED, voice_id, undo],
            )?;
            Ok(Named { label, voice_id, created })
        })();
        self.end_savepoint("voices_name", r.is_ok())?;
        r
    }

    fn end_savepoint(&self, name: &str, ok: bool) -> Result<()> {
        if ok {
            self.conn.execute_batch(&format!("RELEASE {name}"))?;
        } else {
            self.conn.execute_batch(&format!("ROLLBACK TO {name}; RELEASE {name}"))?;
        }
        Ok(())
    }

    /// «No» on a proposal, «No es Ana» on a recognised one: the voice is turned down for this speaker (never offered
    /// again for it), the meeting stops counting in it, and the speaker is a new voice again with the engine's
    /// label (returned: the lines take it). The voice's print is not touched.
    pub fn voice_meeting_reject(&mut self, meeting: &str, speaker: &str) -> Result<String> {
        self.require(Action::Edit)?;
        let Some(row) = self.voice_meeting_row(meeting, speaker)? else { bail!("no such speaker") };
        self.conn.execute_batch("SAVEPOINT voices_reject")?;
        let r = (|| -> Result<String> {
            let undo = self.undo_json(&row, &row.voice_id.into_iter().collect::<Vec<_>>())?;
            self.untouch(&row)?;
            let mut rejected = row.rejected.clone();
            if let Some(id) = row.voice_id
                && !rejected.contains(&id)
            {
                rejected.push(id);
            }
            self.conn.execute(
                "UPDATE voice_meeting SET label = speaker, state = ?3, voice_id = NULL, rejected = ?4, undo = ?5 WHERE meeting = ?1 AND speaker = ?2",
                params![meeting, speaker, VOICE_NEW, serde_json::to_string(&rejected)?, undo],
            )?;
            Ok(row.speaker.clone())
        })();
        self.end_savepoint("voices_reject", r.is_ok())?;
        r
    }

    /// Undo the last change of a speaker (naming, «Sí», «No»): the voices it changed come back as they were (one it
    /// made is removed). Returns the label the lines must take back, `None` when there was nothing to undo.
    pub fn voice_meeting_undo(&mut self, meeting: &str, speaker: &str) -> Result<Option<String>> {
        self.require(Action::Edit)?;
        let s: Option<Option<String>> = self.conn.query_row("SELECT undo FROM voice_meeting WHERE meeting = ?1 AND speaker = ?2", params![meeting, speaker], |r| r.get(0)).optional()?;
        let Some(u) = s.flatten().and_then(|s| serde_json::from_str::<Value>(&s).ok()) else { return Ok(None) };
        self.conn.execute_batch("SAVEPOINT voices_undo")?;
        let r = (|| -> Result<String> {
            if let Some(id) = u.get("created").and_then(Value::as_i64) {
                self.conn.execute("DELETE FROM voices WHERE id = ?1", [id])?;
            }
            for v in u.get("voices").and_then(Value::as_array).into_iter().flatten().filter_map(voice_from_json) {
                self.voice_put(&v)?;
            }
            let label = u.get("label").and_then(Value::as_str).unwrap_or(speaker).to_string();
            self.conn.execute(
                "UPDATE voice_meeting SET label = ?3, state = ?4, voice_id = ?5, rejected = ?6, touch = ?7, undo = NULL WHERE meeting = ?1 AND speaker = ?2",
                params![
                    meeting,
                    speaker,
                    label,
                    u.get("state").and_then(Value::as_str).unwrap_or(VOICE_NEW),
                    u.get("voice_id").and_then(Value::as_i64),
                    u.get("rejected").map(Value::to_string).unwrap_or_else(|| "[]".into()),
                    u.get("touch").filter(|t| !t.is_null()).map(Value::to_string)
                ],
            )?;
            Ok(label)
        })();
        self.end_savepoint("voices_undo", r.is_ok())?;
        r.map(Some)
    }

    /// The lines of a meeting changed label outside naming (merging two speakers, a turn moved): rows with label
    /// `old` follow.
    pub fn voice_meeting_relabel(&self, meeting: &str, old: &str, new: &str) -> Result<usize> {
        self.require(Action::Edit)?;
        Ok(self.conn.execute("UPDATE voice_meeting SET label = ?3 WHERE meeting = ?1 AND label = ?2", params![meeting, old, new])?)
    }

    /// The meeting was deleted: its speakers' prints go too (saved voices stay).
    pub fn voices_delete_meeting(&self, meeting: &str) -> Result<usize> {
        self.require(Action::Edit)?;
        Ok(self.conn.execute("DELETE FROM voice_meeting WHERE meeting = ?1", [meeting])?)
    }

    /// A meeting's audio was deleted: no saved voice plays its sample from it any more.
    pub fn voices_audio_gone(&self, meeting: &str) -> Result<usize> {
        self.require(Action::Edit)?;
        Ok(self.conn.execute("UPDATE voices SET sample_from = NULL, sample_to = NULL WHERE last_meeting = ?1", [meeting])?)
    }

    /// Rename a saved voice (Ajustes): only future meetings use the new name; past ones keep theirs.
    pub fn voices_rename(&self, id: i64, name: &str) -> Result<bool> {
        self.require(Action::Edit)?;
        let name = name.trim();
        if name.is_empty() {
            bail!("empty name");
        }
        Ok(self.conn.execute("UPDATE voices SET name = ?2 WHERE id = ?1", params![id, name])? == 1)
    }

    fn snapshot(&self, ids: &[i64]) -> Result<VoicesUndo> {
        let mut voices = Vec::new();
        let mut rows = Vec::new();
        for id in ids {
            if let Some(v) = self.voice_get(*id)? {
                voices.push(v);
            }
            let mut st = self.conn.prepare_cached(&format!("SELECT {ROW_COLS} FROM voice_meeting m LEFT JOIN voices v ON v.id = m.voice_id WHERE m.voice_id = ?1"))?;
            rows.extend(st.query_map([id], meeting_row)?.collect::<rusqlite::Result<Vec<_>>>()?);
        }
        Ok(VoicesUndo { voices, rows })
    }

    /// Merge `drop` into `keep` (the same person saved twice), which takes the name `name`: the prints are averaged
    /// by speech, the counts added, the most recent sample kept, and the meetings of `drop` point at `keep`.
    pub fn voices_merge(&mut self, keep: i64, drop: i64, name: &str) -> Result<VoicesUndo> {
        self.require(Action::Edit)?;
        if keep == drop {
            bail!("the same voice");
        }
        let undo = self.snapshot(&[keep, drop])?;
        let (Some(mut k), Some(d)) = (self.voice_get(keep)?, self.voice_get(drop)?) else { bail!("no such voice") };
        if k.model == d.model {
            k.vector = mean(&k.vector, k.weight_ms, &d.vector, d.weight_ms);
        }
        k.weight_ms += d.weight_ms;
        k.prints += d.prints;
        // a meeting both were heard in (one person split in two) counts once
        let both: i64 = self.conn.query_row(
            "SELECT COUNT(DISTINCT a.meeting) FROM voice_meeting a JOIN voice_meeting b ON a.meeting = b.meeting
             WHERE a.voice_id = ?1 AND a.touch IS NOT NULL AND b.voice_id = ?2 AND b.touch IS NOT NULL",
            params![keep, drop],
            |r| r.get(0),
        )?;
        k.meetings = (k.meetings + d.meetings - both).max(k.meetings.max(d.meetings));
        k.speech_ms += d.speech_ms;
        if d.heard_at > k.heard_at {
            k.heard_at = d.heard_at;
            k.last_meeting = d.last_meeting.clone();
            k.last_page = d.last_page.clone();
            k.sample = d.sample;
        }
        k.created_at = k.created_at.min(d.created_at);
        if !name.trim().is_empty() {
            k.name = name.trim().to_string();
        }
        self.conn.execute_batch("SAVEPOINT voices_merge")?;
        let r = (|| -> Result<()> {
            self.voice_put(&k)?;
            self.conn.execute("DELETE FROM voices WHERE id = ?1", [drop])?;
            self.conn.execute("UPDATE voice_meeting SET voice_id = ?1 WHERE voice_id = ?2", params![keep, drop])?;
            Ok(())
        })();
        self.end_savepoint("voices_merge", r.is_ok())?;
        r.map(|_| undo)
    }

    /// Forget one voice: it is deleted, and so are the prints of the meetings it learnt from or named (their lines
    /// keep the names they have). [`Store::voices_restore`] brings it all back («Deshacer»).
    pub fn voices_forget(&mut self, id: i64) -> Result<VoicesUndo> {
        self.require(Action::Edit)?;
        let undo = self.snapshot(&[id])?;
        self.conn.execute_batch("SAVEPOINT voices_forget")?;
        let r = (|| -> Result<()> {
            self.conn.execute("DELETE FROM voices WHERE id = ?1", [id])?;
            self.conn.execute("UPDATE voice_meeting SET vec = x'', voice_id = NULL, touch = NULL, undo = NULL WHERE voice_id = ?1", [id])?;
            Ok(())
        })();
        self.end_savepoint("voices_forget", r.is_ok())?;
        r.map(|_| undo)
    }

    /// «Deshacer» of a merge or a forget.
    pub fn voices_restore(&mut self, undo: &VoicesUndo) -> Result<()> {
        self.require(Action::Edit)?;
        self.conn.execute_batch("SAVEPOINT voices_restore")?;
        let r = (|| -> Result<()> {
            for v in &undo.voices {
                self.voice_put(v)?;
            }
            for m in &undo.rows {
                self.conn.execute(
                    "UPDATE voice_meeting SET vec = ?3, voice_id = ?4, state = ?5, label = ?6 WHERE meeting = ?1 AND speaker = ?2",
                    params![m.meeting, m.speaker, to_blob(&m.vector), m.voice_id, m.state, m.label],
                )?;
            }
            Ok(())
        })();
        self.end_savepoint("voices_restore", r.is_ok())?;
        r
    }

    /// «Olvidar todas»: every saved voice and every meeting speaker's print of this notebook. No undo.
    pub fn voices_forget_all(&mut self) -> Result<(usize, usize)> {
        self.require(Action::Edit)?;
        self.conn.execute_batch("SAVEPOINT voices_all")?;
        let r = (|| -> Result<(usize, usize)> {
            let v = self.conn.execute("DELETE FROM voices", [])?;
            let m = self.conn.execute("DELETE FROM voice_meeting", [])?;
            Ok((v, m))
        })();
        self.end_savepoint("voices_all", r.is_ok())?;
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StoreOptions;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::create(dir.path().join("n.folio"), StoreOptions::default()).unwrap();
        (dir, s)
    }

    fn unit(v: &[f32]) -> Vec<f32> {
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        v.iter().map(|x| x / n).collect()
    }

    fn spk(speaker: &str, v: &[f32], ms: i64, state: &str, voice: Option<i64>) -> NewMeetingVoice {
        NewMeetingVoice { speaker: speaker.into(), model: "campp".into(), vector: unit(v), speech_ms: ms, sample: Some((1_000, 6_000)), state: state.into(), voice_id: voice }
    }

    fn named(s: &mut Store, m: &str, sp: &str, name: &str) -> Named {
        s.voice_meeting_name(m, sp, &NameAs::Name { name: name.into(), remember: true }).unwrap()
    }

    #[test]
    fn naming_remembers_and_a_later_meeting_learns() {
        let (_d, mut s) = store();
        s.voices_record_meeting("m1", "p1", &[spk("Hablante 1", &[1., 0., 0.], 30_000, VOICE_NEW, None), spk("Hablante 2", &[0., 1., 0.], 2_000, VOICE_SHORT, None)]).unwrap();
        let n = named(&mut s, "m1", "Hablante 1", "Ana Ruiz");
        assert!(n.created && n.voice_id.is_some());
        // too little speech: named, not remembered
        assert_eq!(named(&mut s, "m1", "Hablante 2", "Luis").voice_id, None);
        let v = s.voices_list().unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].name.as_str(), v[0].meetings, v[0].prints, v[0].speech_ms), ("Ana Ruiz", 1, 1, 30_000));
        assert!(v[0].learning());
        assert_eq!((v[0].last_meeting.as_deref(), v[0].sample), (Some("m1"), Some((1_000, 6_000))));
        // the next meeting recognises her: heard there, print untouched until she is confirmed
        let id = v[0].id;
        s.voices_record_meeting("m2", "p2", &[spk("Hablante 1", &[0.9, 0.1, 0.], 10_000, VOICE_KNOWN, Some(id))]).unwrap();
        let v = s.voice_get(id).unwrap().unwrap();
        assert_eq!((v.meetings, v.prints, v.speech_ms, v.last_meeting.as_deref()), (2, 1, 40_000, Some("m2")));
        assert_eq!(v.vector, unit(&[1., 0., 0.]));
        // the user names it Ana again (same voice): the print is averaged, the meeting is not counted twice
        let n = named(&mut s, "m2", "Hablante 1", "ana ruiz");
        assert_eq!((n.voice_id, n.created), (Some(id), false));
        let v = s.voice_get(id).unwrap().unwrap();
        assert_eq!((v.meetings, v.prints, v.speech_ms), (2, 2, 40_000));
        assert!(v.vector[1] > 0. && v.vector[0] > v.vector[1], "weighted by speech: {:?}", v.vector);
        assert!((v.vector.iter().map(|x| x * x).sum::<f32>() - 1.).abs() < 1e-5, "normalised again");
        let rows = s.voice_meeting_rows("m2").unwrap();
        assert_eq!((rows[0].state.as_str(), rows[0].label.as_str(), rows[0].voice_name.as_deref()), (VOICE_NAMED, "ana ruiz", Some("Ana Ruiz")));
    }

    #[test]
    fn confirm_reject_and_undo() {
        let (_d, mut s) = store();
        s.voices_record_meeting("m1", "p1", &[spk("Hablante 1", &[1., 0.], 20_000, VOICE_NEW, None)]).unwrap();
        let id = named(&mut s, "m1", "Hablante 1", "Marta Gil").voice_id.unwrap();
        s.voices_record_meeting("m2", "p2", &[spk("Hablante 2", &[0.8, 0.6], 20_000, VOICE_PROPOSED, Some(id))]).unwrap();
        assert_eq!(s.voice_get(id).unwrap().unwrap().meetings, 1, "a proposal does not count until «Sí»");
        let before = s.voice_get(id).unwrap().unwrap();
        // «Sí», then «Deshacer»: exactly as before
        let n = s.voice_meeting_name("m2", "Hablante 2", &NameAs::Voice(id)).unwrap();
        assert_eq!((n.label.as_str(), n.voice_id), ("Marta Gil", Some(id)));
        assert_eq!(s.voice_get(id).unwrap().unwrap().prints, 2);
        assert_eq!(s.voice_meeting_undo("m2", "Hablante 2").unwrap().as_deref(), Some("Hablante 2"));
        assert_eq!(s.voice_get(id).unwrap().unwrap(), before);
        assert_eq!(s.voice_meeting_rows("m2").unwrap()[0].state, VOICE_PROPOSED);
        // «No»: turned down, the voice untouched
        assert_eq!(s.voice_meeting_reject("m2", "Hablante 2").unwrap(), "Hablante 2");
        let r = &s.voice_meeting_rows("m2").unwrap()[0];
        assert_eq!((r.state.as_str(), r.voice_id, r.rejected.clone()), (VOICE_NEW, None, vec![id]));
        assert_eq!(s.voice_get(id).unwrap().unwrap(), before);
        // a recognised one, then «No es Marta»: the meeting stops counting in her
        s.voices_record_meeting("m3", "p3", &[spk("Hablante 1", &[1., 0.], 9_000, VOICE_KNOWN, Some(id))]).unwrap();
        assert_eq!(s.voice_get(id).unwrap().unwrap().meetings, 2);
        s.voice_meeting_reject("m3", "Hablante 1").unwrap();
        assert_eq!(s.voice_get(id).unwrap().unwrap(), before);
        // naming a new voice and undoing removes the voice it made
        let n = named(&mut s, "m3", "Hablante 1", "Jorge");
        assert!(n.created);
        assert_eq!(s.voices_count().unwrap(), 2);
        s.voice_meeting_undo("m3", "Hablante 1").unwrap();
        assert_eq!(s.voices_count().unwrap(), 1);
    }

    #[test]
    fn rename_merge_forget_and_forget_all() {
        let (_d, mut s) = store();
        s.voices_record_meeting("m1", "p1", &[spk("Hablante 1", &[1., 0.], 30_000, VOICE_NEW, None), spk("Hablante 2", &[0.9, 0.2], 10_000, VOICE_NEW, None)]).unwrap();
        let a = named(&mut s, "m1", "Hablante 1", "Luis Prieto").voice_id.unwrap();
        let b = named(&mut s, "m1", "Hablante 2", "Luis P.").voice_id.unwrap();
        assert!(s.voices_rename(b, "Luis P").unwrap());
        assert!(s.voices_rename(b, "  ").is_err());
        let undo = s.voices_merge(a, b, "Luis Prieto").unwrap();
        let v = s.voices_list().unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].id, v[0].prints, v[0].meetings, v[0].speech_ms), (a, 2, 1, 40_000), "one meeting where both were heard counts once");
        assert!(s.voice_meeting_rows("m1").unwrap().iter().all(|r| r.voice_id == Some(a)));
        s.voices_restore(&undo).unwrap();
        assert_eq!(s.voices_count().unwrap(), 2);
        assert_eq!(s.voice_meeting_rows("m1").unwrap()[1].voice_id, Some(b));
        // forgetting removes the voice and its meetings' prints; «Deshacer» brings both back
        let undo = s.voices_forget(a).unwrap();
        assert_eq!(s.voices_count().unwrap(), 1);
        let r = &s.voice_meeting_rows("m1").unwrap()[0];
        assert!(r.vector.is_empty() && r.voice_id.is_none() && r.label == "Luis Prieto");
        s.voices_restore(&undo).unwrap();
        assert_eq!(s.voice_get(a).unwrap().unwrap().name, "Luis Prieto");
        assert!(!s.voice_meeting_rows("m1").unwrap()[0].vector.is_empty());
        assert_eq!(s.voices_forget_all().unwrap(), (2, 2));
        assert!(s.voices_list().unwrap().is_empty() && s.voice_meeting_rows("m1").unwrap().is_empty());
    }

    #[test]
    fn relabel_delete_and_audio_gone() {
        let (_d, mut s) = store();
        s.voices_record_meeting("m1", "p1", &[spk("Hablante 1", &[1., 0.], 30_000, VOICE_NEW, None)]).unwrap();
        let id = named(&mut s, "m1", "Hablante 1", "Ana").voice_id.unwrap();
        assert_eq!(s.voice_meeting_relabel("m1", "Ana", "Ana R.").unwrap(), 1);
        assert_eq!(s.voice_meeting_rows("m1").unwrap()[0].label, "Ana R.");
        assert_eq!(s.voices_audio_gone("m1").unwrap(), 1);
        assert_eq!(s.voice_get(id).unwrap().unwrap().sample, None);
        assert_eq!(s.voices_delete_meeting("m1").unwrap(), 1);
        assert_eq!(s.voices_count().unwrap(), 1, "saved voices stay");
        // recording a meeting again replaces its rows
        s.voices_record_meeting("m2", "p2", &[spk("Hablante 1", &[1., 0.], 30_000, VOICE_NEW, None)]).unwrap();
        s.voices_record_meeting("m2", "p2", &[spk("Hablante 1", &[1., 0.], 30_000, VOICE_NEW, None), spk("Hablante 2", &[0., 1.], 30_000, VOICE_NEW, None)]).unwrap();
        assert_eq!(s.voice_meeting_rows("m2").unwrap().len(), 2);
    }

    #[test]
    fn encrypted_notebook_keeps_voices_encrypted_and_backups_carry_them() {
        use std::sync::atomic::AtomicBool;
        const NAME: &str = "NombreSecretoVozKappa";
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("cifrada.folio");
        {
            let mut s = Store::create_encrypted_with(&db, StoreOptions::default(), "clave de prueba", crate::KdfParams::insecure_fast_for_tests()).unwrap();
            s.voices_record_meeting("m1", "p1", &[spk("Hablante 1", &[0.25, 0.5, 0.75], 30_000, VOICE_NEW, None)]).unwrap();
            named(&mut s, "m1", "Hablante 1", NAME);
            s.checkpoint().unwrap();
        }
        for e in std::fs::read_dir(dir.path()).unwrap() {
            let path = e.unwrap().path();
            if path.is_file() {
                let b = std::fs::read(&path).unwrap();
                assert!(!b.windows(NAME.len()).any(|w| w == NAME.as_bytes()), "plaintext in {}", path.display());
            }
        }
        // a backup of the notebook holds them (still encrypted) and restores them
        let out = dir.path().join("copias");
        std::fs::create_dir_all(&out).unwrap();
        let src = crate::backup::BackupSource { db: &db, dek: None, notebook_id: "nb", notebook_name: "Trabajo", app_version: "0" };
        let done = crate::backup::create_backup(&src, &out, 1, "v", &|_, _, _| {}, &AtomicBool::new(false)).unwrap();
        let raw = std::fs::read(&done.path).unwrap();
        assert!(!raw.windows(NAME.len()).any(|w| w == NAME.as_bytes()));
        let dest = dir.path().join("restaurada").join("nb.folio");
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        crate::backup::restore_backup(&done.path, &dest, &|_, _, _| {}, &AtomicBool::new(false)).unwrap();
        let r = Store::open_with_password(&dest, StoreOptions::default(), "clave de prueba").unwrap();
        let v = r.voices_list().unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, NAME);
        assert_eq!(v[0].vector, unit(&[0.25, 0.5, 0.75]));
        assert_eq!(r.voice_meeting_rows("m1").unwrap().len(), 1);
    }
}
