//! Meetings on a phone: what the microphone gives goes into the notebook, with its words, its moments and its audio.
//! What transcribes is a stand-in (`ears.txt`); Whisper itself is tried with `--features whisper` and a model.

use std::sync::Arc;
use std::time::{Duration, Instant};

use folio_mobile::*;

struct Nobody;
impl Vault for Nobody {
    fn get(&self, _: String) -> Option<Vec<u8>> {
        None
    }
    fn put(&self, _: String, _: Vec<u8>) -> bool {
        true
    }
    fn delete(&self, _: String) {}
}
impl Certificates for Nobody {
    fn trusted(&self, _: Vec<Vec<u8>>, _: String) -> bool {
        false
    }
}
impl Listener for Nobody {
    fn settings(&self, _: Vec<folio_mobile::Setting>) {}
    fn settings_state(&self) {}
    fn asking(&self) {}
    fn said(&self) {}
    fn changed(&self, _: Vec<String>, _: bool) {}
    fn files(&self) {}
    fn sync(&self, _: SyncNow) {}
    fn signed_out(&self) {}
    fn invitations(&self, _: Vec<String>) {}
    fn people(&self) {}
    fn moved(&self) {}
}

fn folio(at: &std::path::Path) -> Arc<Folio> {
    Folio::new(at.display().to_string(), "es".into(), "Prueba".into(), Arc::new(Nobody), Arc::new(Nobody), Arc::new(Nobody)).unwrap()
}

/// So long of a tone (somebody speaks) or of silence, as the microphone gives it.
fn sound(ms: usize, loud: bool) -> Vec<u8> {
    (0..ms * 16).flat_map(|i| (if loud { ((i as f32 * 0.17).sin() * 9000.0) as i16 } else { 0 }).to_le_bytes()).collect()
}

fn wait(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_meeting_is_recorded_heard_and_kept() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("ears.txt"), "Buenos días a todos.\nEl informe, para el viernes.\n").unwrap();
    let f = folio(d.path());
    assert!(f.ears().able && f.ears().models.len() == 3 && f.ears().models.iter().all(|m| !m.ready));
    assert_eq!(f.ears().language.as_deref(), Some("es"));
    f.ear_language(None);
    assert_eq!(f.ears().language, None);
    let nb = f.create_notebook("Casa".into()).unwrap();

    let r = nb.clone().meeting_record("Vecinos".into(), None, false).unwrap();
    assert!(nb.clone().meeting_record("Otra".into(), None, false).is_err(), "one at a time");
    r.feed(sound(1500, true));
    r.feed(sound(1500, false));
    wait("the first line", || r.now().heard == 1);
    r.mark("decision".into(), "Se pinta".into());
    // What is said while it waits is not recorded.
    r.pause(true);
    std::thread::sleep(Duration::from_millis(120));
    r.feed(sound(3000, true));
    std::thread::sleep(Duration::from_millis(120));
    r.pause(false);
    std::thread::sleep(Duration::from_millis(120));
    r.feed(sound(9000, true));
    wait("a piece is on the disk", || r.now().elapsed_ms == 12_000);
    // The same folder, as it would be left if the phone was turned off now.
    let all = d.path().join("meetings");
    let dir = std::fs::read_dir(&all).unwrap().next().unwrap().unwrap().path();
    std::fs::create_dir(all.join("cut")).unwrap();
    for e in std::fs::read_dir(&dir).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), all.join("cut").join(e.file_name())).unwrap();
    }
    r.stop();
    wait("it ends", || matches!(r.now().look, RecordLook::Done | RecordLook::Failed));
    let now = r.now();
    assert_eq!((now.look, now.trouble), (RecordLook::Done, None));
    assert!(f.recording().is_some());
    f.recording_seen();
    assert!(f.recording().is_none());
    assert!(!dir.exists());

    let list = nb.meetings().unwrap();
    assert_eq!(list.len(), 1);
    let (page, block) = (list[0].page.clone(), list[0].block.clone());
    assert_eq!((list[0].title.as_str(), list[0].look, list[0].duration_ms), ("Vecinos", MeetingLook::Heard, 12_000));
    let m = nb.meeting(page.clone(), block.clone()).unwrap();
    assert_eq!(m.turns.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["Buenos días a todos.", "El informe, para el viernes."]);
    assert!(m.turns.iter().all(|t| t.speaker.is_empty()));
    assert_eq!((m.marks[0].kind.as_str(), m.marks[0].label.as_str(), m.audio), ("decision", "Se pinta", AudioLook::Here));
    let a = nb.meeting_audio(page.clone(), block.clone()).unwrap();
    assert_eq!((a.rate(), a.channels(), a.length_ms()), (16_000, 1, 12_000));
    assert_eq!(a.read(16_000 * 12 - 10, 100).unwrap().len(), 20);
    // Its page is among the meetings, with room for notes.
    let folder = nb.tree().unwrap().into_iter().find(|p| p.title == "Reuniones").unwrap();
    assert!(nb.tree().unwrap().iter().any(|p| p.id == page && p.parent.as_deref() == Some(&folder.id)));
    assert_eq!(nb.page(page.clone()).unwrap().rows.len(), 2);

    // Changed afterwards.
    nb.meeting_rename(page.clone(), block.clone(), "Junta".into()).unwrap();
    nb.meeting_correct(page.clone(), block.clone(), 1, "El informe, para el jueves.".into()).unwrap();
    nb.meeting_unmark(page.clone(), block.clone(), m.marks[0].id.clone()).unwrap();
    let m = nb.meeting(page.clone(), block.clone()).unwrap();
    assert_eq!((m.title.as_str(), m.turns[1].text.as_str(), m.marks.len()), ("Junta", "El informe, para el jueves.", 0));
    assert_eq!(nb.page(page.clone()).unwrap().title, "Junta");

    // Marks, who said it, what comes out of it, and only a part of it.
    let at = || (page.clone(), block.clone());
    nb.meeting_mark(at().0, at().1, 2_000, "question".into(), " ¿Y el jardín? ".into()).unwrap();
    let k = nb.meeting(at().0, at().1).unwrap().marks[0].clone();
    assert_eq!((k.at_ms, k.kind.as_str(), k.label.as_str()), (2_000, "question", "¿Y el jardín?"));
    nb.meeting_remark(at().0, at().1, k.id, "decision".into(), "Jardín".into()).unwrap();
    assert!(nb.meeting_talk(at().0, at().1).unwrap().is_empty(), "nobody was told apart");
    nb.meeting_said_by(at().0, at().1, 0, "Marta".into()).unwrap();
    nb.meeting_said_by(at().0, at().1, 1, "Luis".into()).unwrap();
    let talk = nb.meeting_talk(at().0, at().1).unwrap();
    assert_eq!(talk.len(), 2);
    assert!((talk.iter().map(|t| t.share).sum::<f32>() - 1.).abs() < 0.01 && !talk[0].facts.is_empty());
    let find = |a: MeetingAsk| nb.meetings_find(a).unwrap().len();
    let ask = |text: &str| MeetingAsk { text: text.into(), open_actions: false, marks: false, person: None, tag: None };
    assert_eq!((find(ask("INFORME")), find(ask("tejado"))), (1, 0));
    assert_eq!((find(MeetingAsk { person: Some("Luis".into()), marks: true, ..ask("") }), find(MeetingAsk { open_actions: true, ..ask("") })), (1, 0));
    assert_eq!(nb.meetings_keys().unwrap().people, ["Luis", "Marta"]);
    let md = nb.meeting_markdown(at().0, at().1, Some("hoy".into())).unwrap();
    assert!(md.starts_with("## Junta\n\nhoy") && md.contains("**Marta:** Buenos días a todos.") && md.contains("Jardín"), "{md}");
    let wav = d.path().join("fuera.wav");
    nb.meeting_sound(at().0, at().1, wav.to_string_lossy().into_owned()).unwrap();
    assert!(std::fs::read(&wav).unwrap().starts_with(b"RIFF"));

    // Heard again from what is kept, and then without its audio.
    let r = nb.clone().meeting_hear(page.clone(), block.clone(), false).unwrap();
    wait("heard again", || r.now().look == RecordLook::Done);
    let m = nb.meeting(page.clone(), block.clone()).unwrap();
    assert_eq!((m.turns[1].text.as_str(), m.audio), ("El informe, para el viernes.", AudioLook::Here));
    nb.meeting_silence(page.clone(), block.clone()).unwrap();
    assert_eq!(nb.meeting(page.clone(), block.clone()).unwrap().audio, AudioLook::None);

    // The one that was cut short: its first ten seconds were on the disk.
    let lost = nb.meetings_lost().unwrap();
    assert_eq!(lost.len(), 1);
    assert_eq!((lost[0].title.as_str(), lost[0].recorded_ms), ("Vecinos", 10_000));
    nb.trash_page(page).unwrap();
    let other = nb.clone().meeting_recover(lost[0].id.clone(), false).unwrap();
    wait("recovered", || other.now().look == RecordLook::Done);
    assert_eq!(nb.meetings().unwrap().iter().map(|m| (m.duration_ms, m.look)).filter(|m| *m == (10_000, MeetingLook::Heard)).count(), 1);
    assert_eq!(nb.meeting(other.now().page, other.now().block).unwrap().marks.len(), 1);
    f.recording_seen();
    let (p2, b2) = (other.now().page, other.now().block);
    nb.meeting_cut(p2.clone(), b2.clone(), 1_000, 6_000).unwrap();
    let cut = nb.meeting(p2.clone(), b2.clone()).unwrap();
    assert_eq!((cut.duration_ms, nb.meeting_audio(p2.clone(), b2.clone()).unwrap().length_ms()), (5_000, 5_000));
    assert_eq!(nb.meetings_tidy("days30".into()).unwrap(), 0, "it is of today");
    assert_eq!(nb.meetings_tidy("always".into()).unwrap(), 0);
    nb.meeting_delete(p2, b2).unwrap();
    assert!(nb.meetings().unwrap().is_empty());
    assert!(nb.meetings_lost().unwrap().is_empty());
}

#[test]
fn with_no_model_the_audio_is_kept_and_heard_later() {
    let d = tempfile::tempdir().unwrap();
    let f = folio(d.path());
    let nb = f.create_notebook("Casa".into()).unwrap();
    let home = nb.create_page(None, "Obra".into()).unwrap();
    let r = nb.clone().meeting_record("Visita".into(), Some(home.clone()), false).unwrap();
    assert!(!r.now().hears);
    r.feed(sound(1500, true));
    r.feed(sound(1000, false));
    wait("it is recorded", || r.now().elapsed_ms == 2500);
    r.stop();
    wait("it ends", || matches!(r.now().look, RecordLook::Done | RecordLook::Failed));
    assert_eq!((r.now().look, r.now().trouble), (RecordLook::Done, None));
    let one = &nb.meetings().unwrap()[0];
    assert_eq!((one.page.as_str(), one.look), (home.as_str(), MeetingLook::Audio));
    std::fs::write(d.path().join("ears.txt"), "Aquí va la ventana.").unwrap();
    let r = nb.clone().meeting_hear(one.page.clone(), one.block.clone(), false).unwrap();
    wait("it is heard", || r.now().look == RecordLook::Done);
    let m = nb.meeting(one.page.clone(), one.block.clone()).unwrap();
    assert_eq!((m.look, m.turns[0].text.as_str()), (MeetingLook::Heard, "Aquí va la ventana."));
}

/// The real thing: `FOLIO_EAR_SAMPLE=<16 kHz mono wav>` with `--features whisper`. It downloads the smallest model.
#[test]
fn whisper_hears_a_sample() {
    let Ok(sample) = std::env::var("FOLIO_EAR_SAMPLE") else { return };
    let d = tempfile::tempdir().unwrap();
    let f = folio(d.path());
    f.ear_language(None);
    f.ear_get("tiny".into());
    let t = Instant::now();
    while !f.ears().models.iter().any(|m| m.ready) {
        let m = f.ears().models.into_iter().find(|m| m.id == "tiny").unwrap();
        assert!(m.trouble.is_none() && t.elapsed() < Duration::from_secs(120), "{m:?}");
        std::thread::sleep(Duration::from_millis(200));
    }
    let nb = f.create_notebook("Casa".into()).unwrap();
    let r = nb.clone().meeting_record("Muestra".into(), None, false).unwrap();
    assert!(r.now().hears);
    let all = std::fs::read(sample).unwrap();
    for c in all[44..].chunks(3200) {
        r.feed(c.to_vec());
    }
    let whole = (all.len() - 44) as i64 / 32;
    let t = Instant::now();
    while r.now().elapsed_ms < whole - 200 {
        assert!(t.elapsed() < Duration::from_secs(60), "{:?}", r.now());
        std::thread::sleep(Duration::from_millis(50));
    }
    r.stop();
    while !matches!(r.now().look, RecordLook::Done | RecordLook::Failed) {
        assert!(t.elapsed() < Duration::from_secs(300), "{:?}", r.now());
        std::thread::sleep(Duration::from_millis(100));
    }
    let one = &nb.meetings().unwrap()[0];
    let m = nb.meeting(one.page.clone(), one.block.clone()).unwrap();
    println!("{:?} {:?} {:?}", t.elapsed(), r.now(), m.turns);
    assert_eq!(m.look, MeetingLook::Heard);
}

/// Two people, a loud one and one who is not: each has their name when it ends, and is known the next time.
#[test]
fn who_speaks_is_told_by_the_voice() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("voices.txt"), "").unwrap();
    std::fs::write(d.path().join("ears.txt"), "Buenos días.\nHola a todos.\n").unwrap();
    let f = folio(d.path());
    assert!(!f.ear_voices().ready && f.ear_voices().bytes > 30_000_000);
    let nb = f.create_notebook("Casa".into()).unwrap();
    let say = |ms: usize, by: f32| -> Vec<u8> { (0..ms * 16).flat_map(|i| (((i as f32 * 0.17).sin() * by) as i16).to_le_bytes()).collect() };
    let hold = |title: &str| {
        let r = nb.clone().meeting_record(title.into(), None, false).unwrap();
        for (ms, by) in [(7_000, 9_000.0), (1_500, 0.0), (7_000, 2_500.0), (1_500, 0.0)] {
            r.feed(say(ms, by));
        }
        wait("it is on the disk", || r.now().elapsed_ms == 17_000 && r.now().heard == 2);
        r.stop();
        wait("it ends", || matches!(r.now().look, RecordLook::Done | RecordLook::Failed));
        f.recording_seen();
        let (page, block) = (r.now().page, r.now().block);
        (page.clone(), block.clone(), nb.meeting(page, block).unwrap())
    };
    let who = |m: &MeetingSeen| m.turns.iter().map(|t| t.speaker.clone()).collect::<Vec<_>>();
    let (page, block, m) = hold("Vecinos");
    assert_eq!(who(&m), ["Hablante 1", "Hablante 2"]);
    assert_eq!(m.voices.iter().map(|v| (v.label.as_str(), v.look)).collect::<Vec<_>>(), [("Hablante 1", VoiceLook::New), ("Hablante 2", VoiceLook::New)]);
    nb.voice_name(page.clone(), block.clone(), "Hablante 1".into(), "Ana".into(), true).unwrap();
    nb.voice_name(page.clone(), block.clone(), "Hablante 2".into(), "Luis".into(), false).unwrap();
    let m = nb.meeting(page.clone(), block.clone()).unwrap();
    assert_eq!(who(&m), ["Ana", "Luis"]);
    let saved = nb.voices().unwrap();
    assert_eq!(saved.iter().map(|v| (v.name.as_str(), v.learning)).collect::<Vec<_>>(), [("Ana", true)]);
    assert!(saved[0].page.as_deref() == Some(page.as_str()) && saved[0].to_ms > saved[0].from_ms);
    nb.voice_back(page.clone(), block.clone(), "Hablante 2".into()).unwrap();
    assert_eq!(who(&nb.meeting(page.clone(), block.clone()).unwrap()), ["Ana", "Hablante 2"]);

    // The next one knows Ana, and takes no for an answer.
    let (p2, b2, m) = hold("Vecinos otra vez");
    assert_eq!(who(&m), ["Ana", "Hablante 2"]);
    assert_eq!((m.voices[0].look, m.voices[0].name.as_deref()), (VoiceLook::Known, Some("Ana")));
    nb.voice_no(p2.clone(), b2.clone(), "Hablante 1".into()).unwrap();
    assert_eq!(who(&nb.meeting(p2, b2).unwrap()), ["Hablante 1", "Hablante 2"]);
    // Transcribed again, the names somebody put stay.
    let r = nb.clone().meeting_hear(page.clone(), block.clone(), false).unwrap();
    wait("it is heard again", || matches!(r.now().look, RecordLook::Done | RecordLook::Failed));
    f.recording_seen();
    let m = nb.meeting(page.clone(), block.clone()).unwrap();
    assert_eq!(who(&m), ["Ana", "Hablante 2"]);
    assert_eq!(m.voices[0].label, "Ana");

    // One that is not wanted any more, brought back, and all of them.
    let id = nb.voices().unwrap()[0].id;
    nb.voice_rename(id, "Ana Ruiz".into()).unwrap();
    let back = nb.voice_forget(id).unwrap();
    assert!(nb.voices().unwrap().is_empty());
    nb.voices_restore(back).unwrap();
    assert_eq!(nb.voices().unwrap()[0].name, "Ana Ruiz");
    nb.voices_forget_all().unwrap();
    assert!(nb.voices().unwrap().is_empty());

    // Turned off, everybody is nobody.
    f.settings_say(vec![Setting { key: "meet/speakers".into(), value: "false".into() }]);
    let (_, _, m) = hold("Sin separar");
    assert!(who(&m).iter().all(|w| w.is_empty()) && m.voices.is_empty());
}
