//! «Voces conocidas», what a computer and a phone do with them: a meeting's prints against the notebook's saved voices, and the
//! names of those it knows on the lines. The comparing itself is `folio_meeting::voices`; what is kept, `folio_store`.

use anyhow::Result;
use folio_core::Block;
use folio_core::calendar::Wall;
use folio_core::meeting::{External, rename_speaker};
use folio_meeting::proto::VoicePrint;
use folio_meeting::voices::{Ask, Assignment, KnownVoice, Verdict, recognise};
use folio_store::{NewMeetingVoice, Store, VOICE_KNOWN, VOICE_NEW, VOICE_PROPOSED, VOICE_SHORT, Voice};

/// [`External::provider`] of a calendar of the notebook's own.
pub const PROVIDER_OWN: &str = "folio";

/// How far from its old time a moved occurrence is looked for.
pub const MOVED_DAYS: i64 = 60;

/// Compare a meeting's prints with the notebook's saved voices and keep the outcome per speaker. Runs on the writer.
pub fn recognise_in(store: &mut Store, meeting: &str, page: &str, prints: &[VoicePrint], attendees: &[String], attendees_first: bool) -> Result<Vec<Assignment>> {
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
    folio_log::info(
        "voices: recognised",
        &[("speakers", prints.len().into()), ("saved", known.len().into()), ("known", k.into()), ("to_confirm", q.into()), ("new", n.into()), ("attendees", attendees.len().into()), ("ms", (t0.elapsed().as_millis() as u64).into())],
    );
    Ok(a)
}

/// Rename the lines of every recognised speaker to its name. Returns how many speakers were renamed.
pub fn apply_known(block: &mut Block, a: &[Assignment], names: &[(String, String)]) -> usize {
    let mut n = 0;
    for x in a {
        if let Verdict::Known { name, .. } = &x.verdict
            && let who = names.iter().find(|n| n.0 == x.speaker).map_or(&x.speaker, |n| &n.1)
            // (a name somebody wrote stays)
            && folio_meeting::proto::is_generic_speaker(who)
            && rename_speaker(block, who, name)
        {
            n += 1;
        }
    }
    n
}

/// The people invited to the event a meeting came from (names to offer for its speakers). Folio's own
/// events have none; an event no longer in the calendar gives none. Blocking.
pub fn attendees(store: &Store, e: &External) -> Vec<String> {
    if e.provider == PROVIDER_OWN {
        return Vec::new();
    }
    let Some(cal) = e.calendar.as_deref() else { return Vec::new() };
    let items = match e.start_ms.map(Wall::from_ms) {
        Some(w) => store.cal_source_items_between(w.day - MOVED_DAYS, w.day + MOVED_DAYS + 1),
        None => store.cal_source_items_all(),
    };
    items.ok().into_iter().flatten().find(|(sid, it)| sid == cal && it.external_id == e.id).map(|(_, it)| it.data.attendees).unwrap_or_default()
}

/// «hoy», «ayer», «hace 3 semanas»…
pub fn heard_label(heard_ms: i64, now_ms: i64) -> String {
    let days = ((now_ms - heard_ms).max(0) / 86_400_000) as i64;
    match days {
        0 => folio_i18n::tr!("meet-voices-heard-today"),
        1 => folio_i18n::tr!("meet-voices-heard-yesterday"),
        2..=13 => folio_i18n::tr!("meet-voices-heard-days", n = days),
        14..=59 => folio_i18n::tr!("meet-voices-heard-weeks", n = days / 7),
        60..=729 => folio_i18n::tr!("meet-voices-heard-months", n = days / 30),
        _ => folio_i18n::tr!("meet-voices-heard-years", n = days / 365),
    }
}

/// «9 reuniones · 14 min de voz».
pub fn stats_label(v: &Voice) -> String {
    let min = (v.speech_ms as f64 / 60_000.).round().max(if v.speech_ms > 0 { 1. } else { 0. }) as i64;
    folio_i18n::tr!("meet-voices-stats", meetings = v.meetings as i64, min = min)
}
