//! Quill Cloud as a phone uses it, against the real server and somebody who hears and draws beside it: a meeting and a
//! picture, from the yes of the notebook to what stays in it.

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use folio_mobile::{Certificates, DrawLook, Folio, Listener, MeetingLook, Next, QuillDraw, QuillEars, QuillTurn, RecordLook, Setting, SyncNow, Vault};
use serde_json::{Value, json};

#[derive(Default)]
struct Phone(Mutex<HashMap<String, Vec<u8>>>);

impl Vault for Phone {
    fn get(&self, key: String) -> Option<Vec<u8>> {
        self.0.lock().unwrap().get(&key).cloned()
    }
    fn put(&self, key: String, value: Vec<u8>) -> bool {
        self.0.lock().unwrap().insert(key, value);
        true
    }
    fn delete(&self, key: String) {
        self.0.lock().unwrap().remove(&key);
    }
}
impl Certificates for Phone {
    fn trusted(&self, _: Vec<Vec<u8>>, _: String) -> bool {
        false
    }
}
impl Listener for Phone {
    fn changed(&self, _: Vec<String>, _: bool) {}
    fn files(&self) {}
    fn sync(&self, _: SyncNow) {}
    fn signed_out(&self) {}
    fn invitations(&self, _: Vec<String>) {}
    fn people(&self) {}
    fn moved(&self) {}
    fn settings(&self, _: Vec<Setting>) {}
    fn settings_state(&self) {}
    fn asking(&self) {}
    fn said(&self) {}
}

#[derive(Default)]
struct Chat(Mutex<Vec<QuillTurn>>);

impl QuillEars for Chat {
    fn turn(&self, at: u32, turn: QuillTurn) {
        let mut all = self.0.lock().unwrap();
        let at = at as usize;
        if at < all.len() { all[at] = turn } else { all.push(turn) }
    }
}
impl Chat {
    fn draws(&self) -> Vec<QuillDraw> {
        self.0.lock().unwrap().last().map(|t| t.draws.clone()).unwrap_or_default()
    }
}

struct Server(Child, String);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn server(dir: &std::path::Path) -> Server {
    let name = format!("folio-cloud{}", std::env::consts::EXE_SUFFIX);
    let me = std::env::current_exe().unwrap();
    let program = me.ancestors().map(|d| d.join(&name)).find(|p| p.is_file()).expect("build it first: cargo build -p folio-cloud");
    let mut child = Command::new(program).args(["--dev", "--listen", "127.0.0.1:0", "--data-dir"]).arg(dir).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let at = loop {
        if let Some(a) = lines.next().unwrap().unwrap().strip_prefix("listening on ") {
            break a.trim().to_string();
        }
    };
    std::thread::spawn(move || for _ in lines {});
    Server(child, format!("http://{at}"))
}

/// One dot.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/// Hears two people and draws a dot, or says that it cannot.
fn company(down: Arc<AtomicBool>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}/v1", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let down = down.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(c);
                let (mut first, mut long, mut line) = (String::new(), 0usize, String::new());
                r.read_line(&mut first).unwrap();
                while { line.clear(); r.read_line(&mut line).unwrap() > 2 } {
                    if let Some((k, v)) = line.split_once(':') && k.eq_ignore_ascii_case("content-length") {
                        long = v.trim().parse().unwrap();
                    }
                }
                r.read_exact(&mut vec![0; long]).unwrap();
                let (code, said) = if down.load(Ordering::Relaxed) {
                    ("500 No", json!({"error": {"message": "no"}}))
                } else if first.contains("images") {
                    ("200 OK", json!({"data": [{"b64_json": PNG}]}))
                } else {
                    let bit = |a: f32, who: &str, text: &str| json!({"start": a, "end": a + 1.0, "text": text, "speaker_id": who});
                    ("200 OK", json!({"text": "Vale. Sí.", "segments": [bit(0.0, "speaker_1", "Vale."), bit(2.0, "speaker_2", "Sí.")], "usage": {"prompt_audio_seconds": 12}}))
                };
                let said = said.to_string();
                write!(r.get_mut(), "HTTP/1.1 {code}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{said}", said.len()).unwrap();
            });
        }
    });
    at
}

/// As the panel would leave it.
fn set_up(dir: &std::path::Path, company: &str, n: u8) {
    let db = rusqlite::Connection::open(dir.join("folio-cloud.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let ink = json!({
        "on": true,
        "providers": [{"id": "a", "name": "Una empresa", "kind": "compat", "url": company, "place": "eu", "keeps_nothing": true}],
        "models": [{"id": "fast", "name": {"es": "Rápida", "en": "Fast"}, "context": 32000, "routes": [{"provider": "a", "model": "m", "weight": 1, "price_in": 1, "price_out": 1}]}],
        "voice": {"routes": [{"provider": "a", "model": format!("v{n}"), "weight": 1, "each": 3400}]},
        "picture": {"routes": [{"provider": "a", "model": format!("p{n}"), "weight": 1, "each": 46000}]},
    });
    let ink = ink.to_string();
    db.execute("INSERT OR REPLACE INTO settings VALUES('ink', ?1)", [ink]).unwrap();
    let plans: Vec<(String, String)> = db.prepare("SELECT id, published FROM plans WHERE published IS NOT NULL").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().flatten().collect();
    for (id, plan) in plans {
        let mut plan: Value = serde_json::from_str(&plan).unwrap();
        plan["drops"] = 500.into();
        db.execute("UPDATE plans SET published = ?1 WHERE id = ?2", [plan.to_string(), id]).unwrap();
    }
}

fn wait(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(40), "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_meeting_and_a_picture_in_quill_cloud() {
    let (data, mine) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let srv = server(data.path());
    let down = Arc::new(AtomicBool::new(false));
    let company = company(down.clone());
    set_up(data.path(), &company, 1);
    let open = |vault: Arc<Phone>| Folio::new(mine.path().display().to_string(), "es".into(), "Prueba".into(), vault, Arc::new(Phone::default()), Arc::new(Phone::default())).unwrap();
    let f = open(Arc::new(Phone::default()));
    let nb = f.create_notebook("Casa".into()).unwrap();
    assert!(f.quill_painter().is_none() && f.meet_cloud().is_none(), "with no account there is none");

    let (base, mail) = (srv.1.clone(), "ana@example.com".to_string());
    f.send_code(base.clone(), mail.clone()).unwrap();
    let code = tokio::runtime::Runtime::new().unwrap().block_on(folio_sync::dev::last_code(&base, &mail)).unwrap();
    assert_eq!(f.check_code(base, mail, code).unwrap(), Next::Create);
    let mut random = [0u8; 12];
    getrandom::fill(&mut random).unwrap();
    f.create_account(random.iter().map(|b| format!("{b:02x}")).collect(), f.new_recovery_key()).unwrap();
    wait("Quill Cloud is there", || {
        f.quill_cloud_look();
        f.meet_cloud().is_some()
    });
    let cloud = f.meet_cloud().unwrap();
    assert_eq!((cloud.on, cloud.who.len(), cloud.who[0].name.as_str()), (false, 1, "Una empresa"));

    // -- a meeting
    let tone = |ms: usize| (0..ms * 16).flat_map(|i| (((i as f32 * 0.17).sin() * 9000.0) as i16).to_le_bytes()).collect::<Vec<u8>>();
    assert!(!nb.meet_cloud_allowed().unwrap());
    nb.meet_cloud_allow().unwrap();
    assert!(nb.meet_cloud_allowed().unwrap());
    // First with nobody who answers: what was recorded is kept.
    down.store(true, Ordering::Relaxed);
    let r = nb.clone().meeting_record("Vecinos".into(), None, true).unwrap();
    r.feed(tone(12_000));
    wait("it is recorded", || r.now().elapsed_ms == 12_000);
    r.stop();
    wait("it is told", || matches!(r.now().look, RecordLook::Kept | RecordLook::Failed | RecordLook::Done));
    assert_eq!(r.now().look, RecordLook::Kept, "{:?}", r.now().trouble);
    assert!(r.now().trouble.is_some());
    f.recording_seen();
    let lost = nb.meetings_lost().unwrap();
    assert_eq!((lost.len(), lost[0].far), (1, true));
    // And once there is.
    down.store(false, Ordering::Relaxed);
    // (Who failed is left alone for a while: these are others.)
    set_up(data.path(), &company, 2);
    let r = nb.clone().meeting_recover(lost[0].id.clone(), true).unwrap();
    wait("it is heard", || matches!(r.now().look, RecordLook::Kept | RecordLook::Failed | RecordLook::Done));
    assert_eq!((r.now().look, r.now().trouble), (RecordLook::Done, None));
    f.recording_seen();
    assert!(nb.meetings_lost().unwrap().is_empty());
    let (page, block) = (r.now().page, r.now().block);
    let m = nb.meeting(page.clone(), block.clone()).unwrap();
    assert_eq!(m.look, MeetingLook::Heard);
    assert_eq!(m.turns.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["Vale.", "Sí."]);
    let who = m.turns[0].speaker.clone();
    assert!(!who.is_empty() && who != m.turns[1].speaker, "the two are told apart");
    // Again: the names given stay.
    nb.meeting_speaker(page.clone(), block.clone(), who, "Marta".into()).unwrap();
    let r = nb.clone().meeting_hear(page.clone(), block.clone(), true).unwrap();
    wait("it is heard again", || matches!(r.now().look, RecordLook::Kept | RecordLook::Failed | RecordLook::Done));
    assert_eq!(r.now().look, RecordLook::Done);
    f.recording_seen();
    assert_eq!(nb.meeting(page, block).unwrap().turns[0].speaker, "Marta");

    // -- a picture
    assert!(f.quill_painter().is_some_and(|p| p.cloud && p.who.len() == 1));
    let ears = Arc::new(Chat::default());
    let chat = nb.clone().quill_open(None, false, ears.clone()).unwrap();
    assert!(chat.ask_picture("Un huerto en un tejado".into()).unwrap());
    let d = ears.draws().remove(0);
    assert_eq!((d.look, d.what), (DrawLook::Asking, None));
    assert!(!chat.clone().draw(d.key).unwrap(), "nothing goes before a yes: that of the meetings is another");
    nb.quill_allow_draw().unwrap();
    down.store(true, Ordering::Relaxed);
    assert!(chat.clone().draw(d.key).unwrap());
    wait("it cannot", || ears.draws()[0].look == DrawLook::Failed);
    assert!(ears.draws()[0].why.is_some());
    down.store(false, Ordering::Relaxed);
    set_up(data.path(), &company, 3);
    assert!(chat.clone().draw(d.key).unwrap());
    wait("it is drawn", || ears.draws()[0].look == DrawLook::Done);
    let seen = chat.picture(d.key).unwrap();
    assert_eq!(&seen[..4], b"\x89PNG");
    assert!(chat.picture_name(d.key).ends_with(".png"));
    // «Otra» and no.
    let more = chat.draw_more(d.key).unwrap();
    assert_eq!(ears.draws().len(), 2);
    chat.draw_no(more);
    assert_eq!(ears.draws().len(), 1);
    // In a page, only when it is asked for.
    let page = nb.create_page(None, "Ideas".into()).unwrap();
    assert!(nb.page(page.clone()).unwrap().rows.iter().all(|r| r.kind != "image"));
    chat.draw_put(d.key, page.clone()).unwrap();
    assert!(nb.page(page).unwrap().rows.iter().any(|r| r.kind == "image"));
    assert_eq!(ears.draws()[0].put.as_deref(), Some("Ideas"));
    // The chat, opened again.
    let id = nb.quill_chats().unwrap().remove(0).id;
    let again = Arc::new(Chat::default());
    let chat = nb.clone().quill_open(Some(id), false, again.clone()).unwrap();
    let d = chat.turns().pop().unwrap().draws.remove(0);
    assert_eq!((d.look, d.put.as_deref()), (DrawLook::Done, Some("Ideas")));
    assert_eq!(chat.picture(d.key).unwrap(), seen);
}
