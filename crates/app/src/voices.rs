//! «Voces conocidas» in the app (mockup `crates/ui/mockup/reuniones/voces/`, approved 2026-12-16).
//!
//! - After a recording stops, the engine sends one voice print per «Hablante N» of the system track
//!   (`EngineEvent::Voices`). The poll loop (`meetings_glue.rs`) calls [`FolioApp::voices_recognise_live`]: on the
//!   writer, the prints are compared with the notebook's saved voices of the same model
//!   ([`folio_meeting::voices::recognise`]) and what was decided is kept per speaker (`folio_store` `voice_meeting`).
//!   The recognised names go on the lines when the result is written (`meet_finish`).
//! - The meeting page's «Voces» card and rename menu emit `MeetingEvent::Voice*`; [`FolioApp::voices_page_event`]
//!   asks the store to learn, confirm, turn down or undo, and gives the page the speakers again.
//! - Ajustes › Reuniones › «Voces conocidas» is [`crate::voices_settings`].
//!
//! Prints live inside the notebook (encrypted with it, in its backups, never in exports, never crossing notebooks).
//! The log never gets a name: counts and ids only.

use std::rc::Rc;
use web_time::Duration;

use folio_meeting::proto::VoicePrint;
use folio_meeting::voices::{Ask, Assignment, KnownVoice, Verdict, recognise};
use folio_store::{MeetingVoice, NameAs, NewMeetingVoice, Store, VOICE_KNOWN, VOICE_NEW, VOICE_PROPOSED, VOICE_SHORT};
use gpui::{AppContext as _, Context};

use crate::app::FolioApp;
use crate::meeting::Meeting;
use crate::meeting_page::MeetingEvent;

/// The texts that ask for or explain consent, in one place so the owner can review them (biometric data).
pub mod text {
    pub fn remember_card() -> &'static str { folio_i18n::tr_static!("meet-voices-remember-card") }
    pub fn remember_card_sub() -> &'static str { folio_i18n::tr_static!("meet-voices-remember-card-sub") }
    pub fn remember_pop() -> &'static str { folio_i18n::tr_static!("meet-voices-remember-pop") }
    pub fn remember_pop_sub() -> &'static str { folio_i18n::tr_static!("meet-voices-remember-pop-sub") }
    pub fn section() -> &'static str { folio_i18n::tr_static!("meet-voices-section") }
    pub fn privacy_title() -> &'static str { folio_i18n::tr_static!("meet-voices-privacy-title") }
    pub fn privacy_body() -> &'static str { folio_i18n::tr_static!("meet-voices-privacy-body") }
    pub fn privacy_biometric() -> &'static str { folio_i18n::tr_static!("meet-voices-privacy-biometric") }
    pub fn privacy_listen() -> &'static str { folio_i18n::tr_static!("meet-voices-privacy-listen") }
    pub fn processing() -> &'static str { folio_i18n::tr_static!("meet-voices-processing") }
    pub fn live() -> &'static str { folio_i18n::tr_static!("meet-voices-live") }
}

/// How long «Reconocer voces conocidas» stays on screen, done, before the meeting is shown.
pub const SHOW_OUTCOME: Duration = Duration::from_millis(1_600);

/// What the meeting page knows about its speakers' voices.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageVoices {
    /// The meeting block these rows are for.
    pub meeting: String,
    pub rows: Vec<MeetingVoice>,
    /// Voices saved in the notebook (0: «Sin nombre» rather than «Voz nueva»).
    pub saved: i64,
    pub notebook: String,
    /// The names have just been recognised: the card replays their arrival.
    pub arriving: bool,
}

/// «Ana Ruiz y Luis Prieto reconocidos · 1 por confirmar · 1 voz nueva».
pub fn outcome_line(a: &[Assignment]) -> String {
    let known: Vec<&str> = a.iter().filter_map(|x| if let Verdict::Known { name, .. } = &x.verdict { Some(name.as_str()) } else { None }).collect();
    let (_, proposed, new) = folio_meeting::voices::counts(a);
    let mut parts = Vec::new();
    if !known.is_empty() {
        let names = match known.len() {
            1 => known[0].to_string(),
            n => folio_i18n::tr!("meet-voices-names-and", rest = known[..n - 1].join(", "), last = known[n - 1]),
        };
        parts.push(if known.len() == 1 { folio_i18n::tr!("meet-voices-known-one", names = names.as_str()) } else { folio_i18n::tr!("meet-voices-known-many", names = names.as_str()) });
    }
    if proposed > 0 {
        parts.push(folio_i18n::tr!("meet-voices-to-confirm", count = proposed as i64));
    }
    if new > 0 {
        parts.push(folio_i18n::tr!("meet-voices-new", count = new as i64));
    }
    if parts.is_empty() { folio_i18n::tr!("meet-voices-none-to-compare") } else { parts.join(" · ") }
}

/// Compare a meeting's prints with the notebook's saved voices and keep the outcome per speaker. Runs on the writer.
pub fn recognise_in(store: &mut Store, meeting: &str, page: &str, prints: &[VoicePrint], attendees: &[String], attendees_first: bool) -> anyhow::Result<Vec<Assignment>> {
    let t0 = web_time::Instant::now();
    let known: Vec<KnownVoice> = store.voices_list()?.into_iter().map(|v| KnownVoice { id: v.id, name: v.name, model: v.model, vector: v.vector }).collect();
    let a = recognise(prints, &known, &Ask { attendees, attendees_first, rejected: &[] });
    let rows: Vec<NewMeetingVoice> = prints
        .iter()
        .zip(&a)
        .map(|(p, x)| {
            let (state, voice_id) = match &x.verdict {
                Verdict::Known { voice_id, .. } => (VOICE_KNOWN, Some(*voice_id)),
                Verdict::Proposal { voice_id, .. } => (VOICE_PROPOSED, Some(*voice_id)),
                Verdict::New => (VOICE_NEW, None),
                Verdict::TooShort => (VOICE_SHORT, None),
            };
            NewMeetingVoice { speaker: p.speaker.clone(), model: p.model.clone(), vector: p.vector.clone(), speech_ms: p.speech_ms, sample: p.sample, state: state.into(), voice_id }
        })
        .collect();
    store.voices_record_meeting(meeting, page, &rows)?;
    let (k, q, n) = folio_meeting::voices::counts(&a);
    crate::diag::info(
        "voices: recognised",
        &[("speakers", prints.len().into()), ("saved", known.len().into()), ("known", k.into()), ("to_confirm", q.into()), ("new", n.into()), ("attendees", attendees.len().into()), ("ms", crate::diag::since(t0))],
    );
    Ok(a)
}

/// The page's view of a meeting's voices.
pub fn load(store: &Store, meeting: &str, notebook: &str) -> anyhow::Result<PageVoices> {
    Ok(PageVoices { meeting: meeting.to_string(), rows: store.voice_meeting_rows(meeting)?, saved: store.voices_count()?, notebook: notebook.to_string(), arriving: false })
}

/// Rename the lines of every recognised speaker to its name. Returns how many speakers were renamed.
pub fn apply_known(block: &mut folio_core::Block, a: &[Assignment], names: &[(String, String)]) -> usize {
    let mut n = 0;
    for x in a {
        if let Verdict::Known { name, .. } = &x.verdict
            && let who = names.iter().find(|n| n.0 == x.speaker).map_or(&x.speaker, |n| &n.1)
            // (a name somebody wrote stays)
            && folio_meeting::proto::is_generic_speaker(who)
            && crate::meeting::rename_speaker(block, who, name)
        {
            n += 1;
        }
    }
    n
}

/// A voice change asked by the page.
enum Op {
    Named(String, NameAs),
    Reject(String),
    Relabel(String, String),
}

/// What a voice change did, for the toast and its «Deshacer».
enum Done {
    Named { speaker: String, label: String, remembered: bool, created: bool },
    Rejected { speaker: String, label: String },
    Nothing,
}

impl FolioApp {
    /// Every tick: Ajustes › Reuniones › «Voces conocidas» follows the open notebook and its lock.
    pub(crate) fn voices_settings_tick(&mut self, cx: &mut Context<Self>) {
        if cx.try_global::<crate::voices_settings::Pane>().is_none() {
            let me = cx.entity().downgrade();
            crate::voices_settings::install(cx, move |ev, app| match ev {
                crate::voices_settings::PaneEvent::Unlock => {
                    me.update(app, |this, cx| {
                        // the lock screen takes the keyboard again (as the calendar's «Desbloquear»)
                        if let Some(l) = this.sec.lock.clone() {
                            l.update(cx, |l, cx| l.refocus(cx));
                        }
                        cx.notify();
                    })
                    .ok();
                }
            });
        }
        let nb = match (&self.db, &self.writer) {
            (Some(db), Some(w)) if !self.in_memory => Some(crate::voices_settings::Nb { db: db.clone(), name: self.notebook_name.to_string(), writer: w.clone() }),
            _ => None,
        };
        let locked = self.is_locked();
        crate::voices_settings::set_context(nb, locked, cx);
    }

    /// The engine finished with prints to recognise (`VoicesStep::Pending`): recognise them on the writer, then keep
    /// the outcome on screen a moment before the result is written.
    pub(crate) fn voices_recognise_live(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.meet.live.as_mut() else { return };
        if l.voices != crate::meeting_live::VoicesStep::Pending {
            return;
        }
        l.voices = crate::meeting_live::VoicesStep::Running;
        let (meeting, page, prints) = (l.block_id.clone(), l.page_id.clone(), l.voice_prints.clone());
        let attendees_first = crate::meeting_prefs::get(cx).voices_attendees_first;
        let Some(writer) = self.writer.clone() else {
            if let Some(l) = self.meet.live.as_mut() {
                l.voices_done(Vec::new());
                l.finish_voices();
            }
            return;
        };
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(async move {
                    crate::attach::on_writer(&writer, move |s| {
                        // the event's attendees first («Buscar primero entre los asistentes del evento»)
                        let attendees = s
                            .load_blocks(&page)
                            .ok()
                            .and_then(|bs| bs.into_iter().find(|b| b.id == meeting))
                            .and_then(|b| Meeting::from_block(&b))
                            .and_then(|m| m.external)
                            .map(|e| crate::cal_meet::attendees(s, &e))
                            .unwrap_or_default();
                        recognise_in(s, &meeting, &page, &prints, &attendees, attendees_first)
                    })
                })
                .await;
            let a = match r {
                Ok(a) => a,
                Err(e) => {
                    crate::diag::warn("voices: recognition failed (speakers stay unnamed)", &[("error", crate::diag::err(&e))]);
                    Vec::new()
                }
            };
            let show = !a.is_empty();
            this.update(cx, |this, cx| {
                if let Some(l) = this.meet.live.as_mut() {
                    l.voices_done(a);
                }
                this.meet_sync_views(cx);
                crate::voices_settings::changed(cx);
            })
            .ok();
            if show {
                cx.background_executor().timer(SHOW_OUTCOME).await;
            }
            this.update(cx, |this, cx| {
                if let Some(l) = this.meet.live.as_mut() {
                    l.finish_voices();
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Give the meeting page its speakers' voices again (after a change, or when it opens).
    pub(crate) fn voices_reload_page(&mut self, arriving: bool, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        let (page_id, meeting) = {
            let p = self.meet.page.read(cx);
            (p.page_id().to_string(), p.block().map(|b| b.id.clone()).unwrap_or_default())
        };
        if meeting.is_empty() {
            return;
        }
        let notebook = self.notebook_name.to_string();
        let page = self.meet.page.clone();
        cx.spawn(async move |_, cx| {
            let m2 = meeting.clone();
            let r = cx.background_spawn(async move { crate::opener::open_reader(&db).and_then(|s| load(&s, &m2, &notebook)) }).await;
            match r {
                Ok(mut v) => {
                    v.arriving = arriving;
                    page.update(cx, |p, cx| {
                        if p.page_id() == page_id {
                            p.set_voices(v, cx);
                        }
                    });
                }
                Err(e) => crate::diag::warn("voices: could not read the meeting's speakers", &[("error", crate::diag::err(&e))]),
            }
        })
        .detach();
    }

    /// A «Voces» action of the meeting page.
    pub(crate) fn voices_page_event(&mut self, ev: &MeetingEvent, cx: &mut Context<Self>) {
        let Some(writer) = self.writer.clone() else { return };
        let meeting = match self.meet.page.read(cx).block() {
            Some(b) => b.id.clone(),
            None => return,
        };
        let page_id = self.meet.page.read(cx).page_id().to_string();
        let op = match ev {
            MeetingEvent::VoicesTurnOn => {
                crate::meeting_prefs::update(cx, |p| p.voices_recognise = true);
                self.toast_info(folio_i18n::tr!("meet-voices-turned-on"), cx);
                return;
            }
            MeetingEvent::VoiceNamed { speaker, name, remember } => Op::Named(speaker.clone(), NameAs::Name { name: name.clone(), remember: *remember }),
            MeetingEvent::VoiceConfirm { speaker, voice_id } => Op::Named(speaker.clone(), NameAs::Voice(*voice_id)),
            MeetingEvent::VoiceReject { speaker } => Op::Reject(speaker.clone()),
            MeetingEvent::VoiceRelabel { old, new } => Op::Relabel(old.clone(), new.clone()),
            _ => return,
        };
        let m2 = meeting.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(async move {
                    crate::attach::on_writer(&writer, move |s| {
                        Ok(match op {
                            Op::Named(speaker, who) => {
                                let confirm = matches!(who, NameAs::Voice(_));
                                let n = s.voice_meeting_name(&m2, &speaker, &who)?;
                                Done::Named { speaker, label: n.label, remembered: n.voice_id.is_some(), created: n.created && !confirm }
                            }
                            Op::Reject(speaker) => {
                                let label = s.voice_meeting_reject(&m2, &speaker)?;
                                Done::Rejected { speaker, label }
                            }
                            Op::Relabel(old, new) => {
                                s.voice_meeting_relabel(&m2, &old, &new)?;
                                Done::Nothing
                            }
                        })
                    })
                })
                .await;
            this.update(cx, |this, cx| {
                match r {
                    Ok(Done::Named { speaker, label, remembered, created }) => {
                        crate::diag::info("voices: speaker named", &[("remembered", remembered.into()), ("new_voice", created.into())]);
                        let msg = if remembered { folio_i18n::tr!("meet-voices-named-remembered", label = label.as_str()) } else { folio_i18n::tr!("meet-voices-named", label = label.as_str()) };
                        this.voices_undo_toast(msg, page_id.clone(), meeting.clone(), speaker, cx);
                    }
                    Ok(Done::Rejected { speaker, label }) => {
                        crate::diag::info("voices: proposal turned down", &[]);
                        this.voices_undo_toast(folio_i18n::tr!("meet-voices-rejected", label = label.as_str()), page_id.clone(), meeting.clone(), speaker, cx);
                    }
                    Ok(Done::Nothing) => {}
                    Err(e) => {
                        crate::diag::warn("voices: change failed", &[("error", crate::diag::err(&e))]);
                        this.toast_error(folio_i18n::tr!("meet-voices-save-failed"), cx);
                    }
                }
                this.voices_reload_page(false, cx);
                crate::voices_settings::changed(cx);
            })
            .ok();
        })
        .detach();
    }

    fn voices_undo_toast(&mut self, msg: String, page_id: String, meeting: String, speaker: String, cx: &mut Context<Self>) {
        let undo: crate::toasts::ToastFn = Rc::new(move |app: &mut FolioApp, cx: &mut Context<FolioApp>| app.voices_undo(page_id.clone(), meeting.clone(), speaker.clone(), cx));
        self.toast(msg, folio_ui::overlays::ToastTone::Neutral, Some((folio_i18n::tr_static!("common-undo"), undo)), cx);
    }

    /// «Deshacer» of a naming, «Sí» or «No»: the store puts the voices back and the lines take their label back.
    fn voices_undo(&mut self, page_id: String, meeting: String, speaker: String, cx: &mut Context<Self>) {
        let Some(writer) = self.writer.clone() else { return };
        let m2 = meeting.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(async move {
                    crate::attach::on_writer(&writer, move |s| {
                        let cur = s.voice_meeting_rows(&m2)?.into_iter().find(|r| r.speaker == speaker).map(|r| r.label);
                        let back = s.voice_meeting_undo(&m2, &speaker)?;
                        Ok(cur.zip(back))
                    })
                })
                .await;
            this.update(cx, |this, cx| {
                match r {
                    Ok(Some((cur, back))) => {
                        crate::diag::info("voices: change undone", &[]);
                        if this.meet.page.read(cx).page_id() == page_id && cur != back {
                            this.meet.page.update(cx, |p, cx| p.rename_lines(&cur, &back, cx));
                        }
                    }
                    Ok(None) => {}
                    Err(e) => crate::diag::warn("voices: undo failed", &[("error", crate::diag::err(&e))]),
                }
                this.voices_reload_page(false, cx);
                crate::voices_settings::changed(cx);
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(speaker: &str, v: Verdict) -> Assignment {
        Assignment { speaker: speaker.into(), verdict: v }
    }

    #[test]
    fn the_processing_line_says_who_and_how_many() {
        let x = [
            a("Hablante 1", Verdict::Known { voice_id: 1, name: "Ana Ruiz".into() }),
            a("Hablante 2", Verdict::Proposal { voice_id: 2, name: "Marta Gil".into() }),
            a("Hablante 3", Verdict::Known { voice_id: 3, name: "Luis Prieto".into() }),
            a("Hablante 4", Verdict::New),
        ];
        assert_eq!(outcome_line(&x), "Ana Ruiz y Luis Prieto reconocidos · 1 por confirmar · 1 voz nueva");
        assert_eq!(outcome_line(&x[3..]), "1 voz nueva");
        assert_eq!(outcome_line(&[]), "Ninguna voz que comparar");
    }

    #[test]
    fn recognised_names_go_on_the_lines_and_the_rest_stay() {
        let segs = vec![
            crate::meeting::Segment { start_ms: Some(0), end_ms: Some(1), speaker: "Hablante 1".into(), text: "hola".into() },
            crate::meeting::Segment { start_ms: Some(1), end_ms: Some(2), speaker: "Hablante 2".into(), text: "adiós".into() },
        ];
        let mut b = crate::meeting::new_block("b".into(), "R", None);
        crate::meeting::store_recording(&mut b, &segs, 0, 2, "");
        let x = [a("Hablante 1", Verdict::Known { voice_id: 1, name: "Ana Ruiz".into() }), a("Hablante 2", Verdict::Proposal { voice_id: 2, name: "Marta".into() })];
        let mut again = b.clone();
        assert_eq!(apply_known(&mut b, &x, &[]), 1);
        let m = Meeting::from_block(&b).unwrap();
        assert_eq!(m.speakers(), vec!["Ana Ruiz".to_string(), "Hablante 2".to_string()]);
        // Transcribed again: the first voice is «Hablante 2» in the meeting now.
        let names = [("Hablante 1".to_string(), "Hablante 2".to_string()), ("Hablante 2".to_string(), "Hablante 1".to_string())];
        assert_eq!(apply_known(&mut again, &x, &names), 1);
        let m = Meeting::from_block(&again).unwrap();
        assert_eq!(m.speakers(), vec!["Hablante 1".to_string(), "Ana Ruiz".to_string()]);
    }

    #[test]
    fn recognition_on_the_store_keeps_every_speaker() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create(dir.path().join("n.folio"), folio_store::StoreOptions::default()).unwrap();
        let p = |sp: &str, v: Vec<f32>| VoicePrint { speaker: sp.into(), model: "campp".into(), vector: v, speech_ms: 30_000, sample: Some((0, 5_000)) };
        // first meeting: nobody known; she is named and remembered
        let a1 = recognise_in(&mut s, "m1", "p1", &[p("Hablante 1", vec![1., 0.])], &[], true).unwrap();
        assert_eq!(a1[0].verdict, Verdict::New);
        s.voice_meeting_name("m1", "Hablante 1", &NameAs::Name { name: "Ana".into(), remember: true }).unwrap();
        // the next one recognises her
        let a2 = recognise_in(&mut s, "m2", "p2", &[p("Hablante 1", vec![0.99, 0.14]), p("Hablante 2", vec![0., 1.])], &[], true).unwrap();
        assert!(matches!(&a2[0].verdict, Verdict::Known { name, .. } if name == "Ana"));
        assert_eq!(a2[1].verdict, Verdict::New);
        let v = load(&s, "m2", "Trabajo").unwrap();
        assert_eq!(v.rows.len(), 2);
        assert_eq!(v.saved, 1);
        assert_eq!(v.rows[0].label, "Ana", "a recognised speaker's row has its name as label");
    }
}
