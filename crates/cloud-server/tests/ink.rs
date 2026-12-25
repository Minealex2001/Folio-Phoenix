//! Quill Cloud against the real server, with providers that fail in every way they can: who answers, what it takes from
//! the ink, and that nothing of what is asked stays anywhere.

mod common;

use std::io::{BufRead as _, BufReader};

use common::model::Model;
use common::*;
use folio_cloud::ink::{Provider, Route, Setup};
use folio_cloud::plans::Text;
use folio_cloud_proto::crypto::unb64url;
use folio_cloud_proto::ink::{Ask, AskMsg, AskPicture, AskTool, DROP, Done, Draw, DrawShape, Hear, HearVoice, HeardBit, InkInfo, No, Piece, Place, Task, Who};
use folio_cloud_proto::wire;

/// What nobody should ever find in the server.
const SECRET: &str = "my grandmother's recipe for quince";

fn provider(id: &str, m: &Model, place: Place) -> Provider {
    Provider { id: id.into(), name: format!("Provider {id}"), kind: "compat".into(), url: m.url.clone(), place, ..Default::default() }
}

/// 1 € per million that goes in, 0,10 € if it was read already and 10 € what comes out: the answers of [`Model`] take
/// 0,6 + 0,04 + 1 thousandths, 1640 millionths.
fn route(provider: &str, model: &str) -> Route {
    Route { provider: provider.into(), model: model.into(), weight: 1, price_in: 1_000_000, price_cached: Some(100_000), price_out: 10_000_000, ..Default::default() }
}
const TAKES: i64 = 1640;

fn setup(srv: &Server, providers: Vec<Provider>, models: &[(&str, Vec<Route>)]) {
    let models = models.iter().map(|(id, r)| folio_cloud::ink::Model { id: (*id).into(), name: Text { es: "Rápida".into(), en: "Fast".into() }, context: 32_000, routes: r.clone(), ..Default::default() }).collect();
    srv.db().set_ink_setup(&Setup { on: true, providers, models, ..Default::default() }).unwrap();
}

fn drops(srv: &Server, n: u32) {
    let db = srv.db();
    let mut p = db.plan("free").unwrap().unwrap();
    p.drops = n;
    db.set_draft("free", Some(&p)).unwrap();
    db.publish_plans().unwrap();
}

fn info(srv: &Server, c: &Client) -> InkInfo {
    let r = ureq::get(&format!("{}/ink", srv.base)).header("Authorization", &format!("Bearer {}", c.session)).call().unwrap();
    wire::decode(&r.into_body().read_to_vec().unwrap()).unwrap()
}

fn left(srv: &Server, c: &Client) -> (i64, i64) {
    let i = info(srv, c).ink.unwrap();
    (i.month_left, i.bought)
}

fn question(i: &InkInfo, model: &str) -> Ask {
    Ask {
        talk: "talk".into(),
        model: model.into(),
        allow: i.providers.iter().map(|p| p.seal.clone()).collect(),
        messages: vec![AskMsg { who: Who::System, text: "You are Quill.".into(), ..Default::default() }, AskMsg { text: SECRET.into(), ..Default::default() }],
        max_tokens: 500,
        temperature: 0.2,
        ..Ask::new()
    }
}

fn send(srv: &Server, c: &Client, sealed: &[u8]) -> ureq::http::Response<ureq::Body> {
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    agent.post(&format!("{}/ink/ask", srv.base)).header("Authorization", &format!("Bearer {}", c.session)).send(sealed).unwrap()
}

fn ask(srv: &Server, c: &Client, a: &Ask) -> (String, Result<Done, No>) {
    let (text, _, end) = ask_all(srv, c, a);
    (text, end)
}

/// Ask, and read until the end: what was said, what else came, and how it ended.
fn ask_all(srv: &Server, c: &Client, a: &Ask) -> (String, Vec<Piece>, Result<Done, No>) {
    let mut more = vec![];
    let r = send(srv, c, &a.seal(&info(srv, c).key, c.account).unwrap());
    assert_eq!((r.status().as_u16(), r.headers()["content-type"].to_str().unwrap()), (200, "text/event-stream"));
    let (mut open, mut text) = (a.answer(), String::new());
    for l in BufReader::new(r.into_body().into_reader()).lines() {
        let l = l.unwrap();
        assert!(!l.contains(SECRET) && !l.contains("I am"));
        let Some(p) = l.strip_prefix("data: ") else { continue };
        match open.open(&unb64url(p).unwrap()).unwrap() {
            Piece::Text(t) => text.push_str(&t),
            Piece::Think(_) => {}
            Piece::Done(d) => return (text, more, Ok(d)),
            Piece::No(n) => return (text, more, Err(n)),
            p => more.push(p),
        }
    }
    panic!("it ended without saying so, after {text:?}");
}

fn nothing_stays(srv: &Server) {
    fn look(d: &std::path::Path, n: &mut usize) {
        for f in std::fs::read_dir(d).unwrap().flatten() {
            if f.file_type().unwrap().is_dir() {
                look(&f.path(), n);
            } else {
                let b = std::fs::read(f.path()).unwrap();
                for s in [SECRET, "You are Quill", "I am ", "and on "] {
                    assert!(!b.windows(s.len()).any(|w| w == s.as_bytes()), "{s:?} is in {}", f.path().display());
                }
                *n += 1;
            }
        }
    }
    // Its log is written every now and then.
    std::thread::sleep(std::time::Duration::from_millis(2500));
    let mut n = 0;
    look(srv.dir.path(), &mut n);
    assert!(n >= 3);
    let log: String = std::fs::read_dir(srv.dir.path().join("logs")).unwrap().flatten().map(|f| std::fs::read_to_string(f.path()).unwrap_or_default()).collect();
    assert!(log.contains("ink: "), "it does say what happened");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn who_fails_is_skipped_and_nothing_stays() {
    let srv = Server::start(&[]);
    let m = Model::start().await;
    let c = Client::signup(&srv, "a@example.test", "a").await;
    tokio::task::spawn_blocking(move || {
        assert_eq!(info(&srv, &c), InkInfo::default(), "there is no Quill Cloud until it is set up");
        drops(&srv, 100);
        let ps = vec![provider("a", &m, Place::Eu), provider("b", &m, Place::Eu), provider("far", &m, Place::Other)];
        setup(&srv, ps, &[
            ("fast", vec![route("a", "down"), route("b", "full"), route("far", "good")]),
            ("cut", vec![route("a", "cut"), route("b", "good")]),
            ("tool", vec![route("a", "tool")]),
        ]);
        let i = info(&srv, &c);
        assert_eq!((i.models.len(), i.providers.len(), i.models[0].by.len()), (3, 3, 3));
        // Neither the names of the models nor where they are.
        assert!(!format!("{i:?}").contains("down") && !format!("{i:?}").contains("127.0.0.1"));

        // Two fail, and the third answers.
        let q = question(&i, "fast");
        let (t, d) = ask(&srv, &c, &q);
        let d = d.unwrap();
        let far = i.providers.iter().find(|p| p.name.ends_with("far")).unwrap();
        assert_eq!((t.as_str(), d.cost, d.left, &d.by), ("I am good", TAKES, Some(100 * DROP - TAKES), &far.seal));
        let h = m.heard();
        assert_eq!(h.iter().map(|h| h.body["model"].as_str().unwrap()).collect::<Vec<_>>(), ["down", "full", "good"]);
        assert_eq!(h[2].body["messages"][1]["content"], SECRET);
        // Nobody is told who asks.
        assert!(h.iter().all(|h| !h.body.to_string().contains("example.test") && !h.body.to_string().contains(&c.account.to_string())));
        // They rest now: only who can is asked.
        ask(&srv, &c, &Ask { talk: "another".into(), ..question(&i, "fast") }).1.unwrap();
        assert_eq!(m.heard().len(), 1);

        // Without the far one there is nobody, and nobody else is asked.
        assert_eq!(ask(&srv, &c, &Ask { eu: true, ..question(&i, "fast") }).1.unwrap_err(), No::Busy);
        let of_eu = i.providers.iter().filter(|p| p.place == Place::Eu).map(|p| p.seal.clone()).collect();
        assert_eq!(ask(&srv, &c, &Ask { allow: of_eu, ..question(&i, "fast") }).1.unwrap_err(), No::Busy);
        assert_eq!(ask(&srv, &c, &Ask { allow: vec![], ..question(&i, "fast") }).1.unwrap_err(), No::Allow);
        assert_eq!(ask(&srv, &c, &question(&i, "none")).1.unwrap_err(), No::Model);
        assert_eq!(ask(&srv, &c, &Ask { messages: vec![AskMsg { text: "x".repeat(200_000), ..Default::default() }], ..question(&i, "fast") }).1.unwrap_err(), No::Long);
        assert!(m.heard().is_empty());

        // One that breaks halfway is not mixed with another, and takes nothing.
        let before = left(&srv, &c);
        let (t, d) = ask(&srv, &c, &question(&i, "cut"));
        assert_eq!((t.as_str(), d.unwrap_err(), left(&srv, &c)), ("half a", No::Cut, before));
        assert_eq!(m.heard().len(), 1);

        let tool = AskTool { name: "search".into(), about: "Finds".into(), params: r#"{"type":"object"}"#.into() };
        let d = ask(&srv, &c, &Ask { tools: vec![tool], ..question(&i, "tool") }).1.unwrap();
        assert_eq!((d.calls[0].name.as_str(), d.calls[0].args.as_str()), ("search", r#"{"q":"folio"}"#));
        assert_eq!(info(&srv, &c).used.iter().map(|u| (u.model.as_str(), u.answers, u.cost)).collect::<Vec<_>>(), [("fast", 2, 2 * TAKES), ("tool", 1, TAKES)]);
        nothing_stays(&srv);
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ink_runs_out_and_is_only_taken_once() {
    let srv = Server::start(&[]);
    let m = Model::start().await;
    let (c, other) = (Client::signup(&srv, "a@example.test", "a").await, Client::signup(&srv, "b@example.test", "b").await);
    tokio::task::spawn_blocking(move || {
        setup(&srv, vec![provider("a", &m, Place::Eu)], &[("fast", vec![route("a", "good")]), ("endless", vec![route("a", "endless")])]);
        let i = info(&srv, &c);
        assert_eq!(ask(&srv, &c, &question(&i, "fast")).1.unwrap_err(), No::Ink, "the plan gives none");
        drops(&srv, 4);

        // The same question again, as whoever is in between could send it, is not another one.
        let q = question(&i, "fast");
        let sealed = q.seal(&i.key, c.account).unwrap();
        assert_eq!(send(&srv, &other, &sealed).status().as_u16(), 400, "it is of its account");
        send(&srv, &c, &sealed).into_body().read_to_string().unwrap();
        assert_eq!(left(&srv, &c), (4 * DROP - TAKES, 0));
        send(&srv, &c, &sealed).into_body().read_to_string().unwrap();
        assert_eq!((left(&srv, &c), m.heard().len()), ((4 * DROP - TAKES, 0), 1));

        // With little left, a shorter answer is asked for.
        ask(&srv, &c, &question(&i, "fast")).1.unwrap();
        let max = m.heard()[0].body["max_tokens"].as_i64().unwrap();
        assert!((200..500).contains(&max), "{max}");
        assert_eq!(ask(&srv, &c, &question(&i, "fast")).1.unwrap_err(), No::Ink);
        assert_eq!(left(&srv, &other), (4 * DROP, 0));

        // Who stops an answer pays for what was written; and its ink is not held for ever.
        drops(&srv, 100);
        let was = left(&srv, &c).0;
        let q = question(&i, "endless");
        let r = send(&srv, &c, &q.seal(&i.key, c.account).unwrap());
        let mut lines = BufReader::new(r.into_body().into_reader()).lines();
        for _ in 0..6 {
            lines.next().unwrap().unwrap();
        }
        assert!(left(&srv, &c).0 < was - 4000, "held while it is written");
        drop(lines);
        let end = std::time::Instant::now();
        while srv.db().conn().query_row("SELECT COUNT(*) FROM ink_use WHERE hold > 0", [], |r| r.get::<_, i64>(0)).unwrap() > 0 {
            assert!(end.elapsed().as_secs() < 10, "it goes on by itself");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let took = was - left(&srv, &c).0;
        assert!((1..4000).contains(&took), "{took}");
        nothing_stays(&srv);
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn limits_and_the_door() {
    let srv = Server::start(&[]);
    let m = Model::start().await;
    let c = Client::signup(&srv, "a@example.test", "a").await;
    let device = folio_sync::Device::load_or_create(Box::new(folio_sync::FileKeyStore::in_data_dir(&srv.dir.path().join("bare")))).unwrap();
    let bare = bare_session(&srv, "a@example.test", &device).await;
    tokio::task::spawn_blocking(move || {
        drops(&srv, 100);
        setup(&srv, vec![provider("a", &m, Place::Eu)], &[("fast", vec![route("a", "good")])]);
        let i = info(&srv, &c);
        // Only with a code from the mail behind it, a session asks nothing.
        for (method, path) in [("GET", "/ink"), ("POST", "/ink/ask")] {
            let r = ureq::http::Request::builder().method(method).uri(format!("{}{path}", srv.base)).header("Authorization", format!("Bearer {bare}"));
            let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
            let s = if method == "GET" { agent.run(r.body(()).unwrap()) } else { agent.run(r.body(vec![0u8; 100]).unwrap()) };
            assert_eq!(s.unwrap().status().as_u16(), 403, "{path}");
        }

        let set = |f: &dyn Fn(&mut Setup)| {
            let mut s = srv.db().ink_setup().unwrap();
            f(&mut s);
            srv.db().set_ink_setup(&s).unwrap();
        };
        ask(&srv, &c, &question(&i, "fast")).1.unwrap();
        set(&|s| s.day = Some(1));
        assert_eq!(ask(&srv, &c, &question(&i, "fast")).1.unwrap_err(), No::Today);
        set(&|s| (s.day, s.cap) = (None, Some(1)));
        // What it may cost counts before it does: it never goes over.
        let n = (0..10).take_while(|_| ask(&srv, &c, &question(&i, "fast")).1.is_ok()).count();
        assert!((1..6).contains(&n), "a cent for the whole month: {n}");
        assert_eq!(ask(&srv, &c, &question(&i, "fast")).1.unwrap_err(), No::Busy);
        let spent: i64 = srv.db().conn().query_row("SELECT SUM(cost) FROM ink_use", [], |r| r.get(0)).unwrap();
        assert!(spent <= 10_000);
        m.heard();
        set(&|s| (s.cap, s.on) = (None, false));
        assert_eq!(info(&srv, &c), InkInfo::default());
        let r = send(&srv, &c, &question(&i, "fast").seal(&i.key, c.account).unwrap()).into_body().read_to_string().unwrap();
        assert!(r.starts_with("data: ") && m.heard().is_empty(), "it is off");
    })
    .await
    .unwrap();
}

/// `ms` of silence, as WAV.
fn wav(ms: u32) -> Vec<u8> {
    let n = 32 * ms;
    let mut b = b"RIFF".to_vec();
    b.extend_from_slice(&(36 + n).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 0x0001_0001, 16_000, 32_000, 0x0010_0002] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(b"data");
    b.extend_from_slice(&n.to_le_bytes());
    b.resize(b.len() + n as usize, 0);
    b
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recordings_and_pictures() {
    let srv = Server::start(&[]);
    let m = Model::start().await;
    let c = Client::signup(&srv, "a@example.test", "a").await;
    tokio::task::spawn_blocking(move || {
        setup(&srv, vec![Provider { kind: "mistral".into(), keys: vec![], ..provider("a", &m, Place::Eu) }, provider("b", &m, Place::Other)], &[("fast", vec![route("b", "good")])]);
        assert!(info(&srv, &c).voice.is_none() && info(&srv, &c).picture.is_none());
        let each = |provider: &str, model: &str, each: i64| Route { provider: provider.into(), model: model.into(), weight: 1, each, ..Default::default() };
        let set = |f: &dyn Fn(&mut Setup)| {
            let mut s = srv.db().ink_setup().unwrap();
            f(&mut s);
            srv.db().set_ink_setup(&s).unwrap();
        };
        set(&|s| {
            s.voice.routes = vec![each("b", "down", 9000), each("b", "good", 3400)];
            s.picture.routes = vec![each("b", "picture@high", 46_000)];
        });
        drops(&srv, 100);
        let i = info(&srv, &c);
        assert_eq!((i.voice.as_ref().unwrap().each, i.picture.as_ref().unwrap().each), (9000, 46_000));
        assert_eq!(i.providers.len(), 1);
        let task = |t: Task| Ask { talk: "t".into(), allow: i.providers.iter().map(|p| p.seal.clone()).collect(), task: Some(t), ..Ask::new() };
        let hear = |ms: u32| Task::Hear(Hear { audio: wav(ms), language: Some("es".into()), voices: vec![HearVoice { name: "Ana".into(), audio: wav(100) }] });

        // A minute and a half: the first one fails, and the second one charges its own.
        let (_, got, end) = ask_all(&srv, &c, &task(hear(90_000)));
        assert!(got == [Piece::Heard(vec![HeardBit { start_ms: 500, end_ms: 2000, who: "speaker_1".into(), text: SECRET.into() }])]);
        let end = end.unwrap();
        assert_eq!((end.cost, end.left), (5100, Some(94_900)));
        assert_eq!(m.heard().len(), 2);
        // One that is longer than it says costs what it is.
        set(&|s| s.voice.routes = vec![each("b", "longer", 3000)]);
        assert_eq!(ask(&srv, &c, &task(hear(1000))).1.unwrap().cost, 5951);

        let draw = |shape| task(Task::Draw(Draw { what: SECRET.into(), shape }));
        let (_, got, end) = ask_all(&srv, &c, &draw(DrawShape::Wide));
        assert!(got == [Piece::Picture(AskPicture { mime: "image/png".into(), data: vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10] })]);
        assert_eq!(end.unwrap().cost, 46_000);
        let asked = m.heard().pop().unwrap().body;
        assert_eq!((asked["model"].as_str(), asked["quality"].as_str(), asked["size"].as_str()), (Some("picture"), Some("high"), Some("1536x1024")));
        assert_eq!(ask(&srv, &c, &draw(DrawShape::Square)).1.unwrap_err(), No::Ink, "42,9 drops are not enough");
        assert_eq!(info(&srv, &c).used.iter().map(|u| (u.model.as_str(), u.answers)).collect::<Vec<_>>(), [("picture", 1), ("voice", 2)]);

        // Refused, it takes nothing.
        drops(&srv, 1000);
        set(&|s| s.picture.routes[0].model = "prude".into());
        let was = left(&srv, &c);
        assert_eq!(ask(&srv, &c, &draw(DrawShape::Tall)).1.unwrap_err(), No::Refused);
        assert_eq!(left(&srv, &c), was);

        // Stopped while it was being drawn, it is paid whole; a recording is not.
        for (slow, t, takes) in [("picture", draw(DrawShape::Tall), 46_000), ("voice", task(hear(1000)), 0)] {
            set(&|s| if slow == "picture" { s.picture.routes[0].model = "slow".into() } else { s.voice.routes[0].model = "slow".into() });
            let was = left(&srv, &c).0;
            m.heard();
            let r = send(&srv, &c, &t.seal(&info(&srv, &c).key, c.account).unwrap());
            let begun = std::time::Instant::now();
            while m.heard().is_empty() {
                assert!(begun.elapsed().as_secs() < 10, "it was never asked");
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            drop(r);
            while srv.db().conn().query_row("SELECT COUNT(*) FROM ink_use WHERE hold > 0", [], |r| r.get::<_, i64>(0)).unwrap() > 0 {
                assert!(begun.elapsed().as_secs() < 20, "it goes on by itself");
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            assert_eq!(was - left(&srv, &c).0, takes, "{slow}");
        }
        set(&|s| (s.voice.routes[0].model, s.picture.routes[0].model, s.pictures_day) = ("longer".into(), "good".into(), Some(1)));
        assert_eq!(ask(&srv, &c, &draw(DrawShape::Tall)).1.unwrap_err(), No::Today);
        ask(&srv, &c, &task(hear(1000))).1.unwrap();

        m.heard();
        for (t, why) in [
            (Task::Hear(Hear { audio: b"not a recording".to_vec(), ..Default::default() }), No::Bad),
            (Task::Hear(Hear { audio: wav(1000), language: Some("../x".into()), ..Default::default() }), No::Bad),
            (Task::Hear(Hear { audio: wav(1000), voices: vec![HearVoice { name: "a\nb".into(), audio: vec![] }], ..Default::default() }), No::Bad),
            (Task::Draw(Draw::default()), No::Bad),
            (Task::Draw(Draw { what: "x".repeat(40_000), ..Default::default() }), No::Long),
        ] {
            assert_eq!(ask(&srv, &c, &task(t)).1.unwrap_err(), why);
        }
        assert_eq!(ask(&srv, &c, &Ask { eu: true, ..task(hear(1000)) }).1.unwrap_err(), No::Eu);
        assert_eq!(ask(&srv, &c, &Ask { allow: vec![], ..task(hear(1000)) }).1.unwrap_err(), No::Allow);
        set(&|s| s.voice.routes.clear());
        assert_eq!(ask(&srv, &c, &task(hear(1000))).1.unwrap_err(), No::Model);
        assert!(m.heard().is_empty());
        nothing_stays(&srv);
    })
    .await
    .unwrap();
}

/// As Quill asks it, from the choices to the ink that is left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn as_folio_asks_it() {
    use folio_llm::{CancelToken, ChatEvent, ChatProvider as _, ChatRequest, ErrorKind, Message, ProviderKind};
    use folio_quill::cloud;

    let srv = Server::start(&[]);
    let (m, far) = (Model::start().await, Model::start().await);
    let c = Client::signup(&srv, "a@example.test", "a").await;
    let account = std::sync::Arc::new(folio_sync::Account::resume(&c.place(), &srv.base).await.unwrap().unwrap());
    let ask = |model: &str, eu: bool, given: &[String], cancel: &CancelToken| {
        let (p, mut text, mut answer) = (cloud::Cloud::new(model, eu, given), String::new(), None);
        let req = ChatRequest { messages: vec![Message::user(SECRET)], max_tokens: 500, ..Default::default() };
        let r = p.chat(&req, cancel, &mut |e| {
            if let ChatEvent::Token(t) = e {
                text.push_str(&t);
                if text.len() > 40 && model == "endless" {
                    cancel.cancel();
                }
            }
        });
        if r.is_ok() {
            answer = p.answered_by();
        }
        (r.map(|_| text), answer)
    };
    let go = CancelToken::new();

    assert_eq!(ask("fast", true, &[], &go).0.unwrap_err().kind, ErrorKind::Auth, "nobody is in");
    cloud::set_account(Some(account.clone()));
    assert!(!cloud::refresh().await.unwrap() && cloud::now().is_none(), "this server has none");
    assert_eq!(ask("fast", true, &[], &go).0.unwrap_err().kind, ErrorKind::Network);

    let near = provider("a", &m, Place::Eu);
    setup(&srv, vec![near.clone()], &[("fast", vec![route("a", "good")]), ("endless", vec![route("a", "endless")])]);
    drops(&srv, 40);
    assert!(cloud::refresh().await.unwrap());
    let i = cloud::now().unwrap();
    assert_eq!((cloud::name_of("fast").as_str(), cloud::name_of("gone")), ("Rápida", ProviderKind::Cloud.label().to_string()));
    assert_eq!(cloud::left_line(&i).unwrap(), "Quedan 40 gotas de tinta");

    // Nothing is sent before saying yes to who may answer.
    let mut given = vec!["mistral".to_string()];
    assert!(!cloud::agreed(true, &given));
    assert!(ask("fast", true, &given, &go).0.is_err() && m.heard().is_empty());
    cloud::agree(true, &mut given);
    assert!(cloud::agreed(true, &given) && given[0] == "mistral");
    let (text, by) = ask("fast", true, &given, &go);
    assert_eq!((text.unwrap().is_empty(), by.as_deref()), (false, Some("Provider a (UE)")));
    assert_eq!(cloud::left(cloud::now().unwrap().ink.as_ref().unwrap()), 40 * DROP - TAKES, "it is counted here");
    cloud::refresh().await.unwrap();
    assert_eq!(cloud::left(cloud::now().unwrap().ink.as_ref().unwrap()), 40 * DROP - TAKES, "as it is there");
    assert_eq!(cloud::now().unwrap().used.iter().map(|u| (u.model.as_str(), u.answers)).collect::<Vec<_>>(), [("fast", 1)]);

    // Stopped at once, though it would never end.
    let stop = CancelToken::new();
    assert_eq!(ask("endless", true, &given, &stop).0.unwrap_err().kind, ErrorKind::Cancelled);

    // One more, of outside: it is of no concern to whom only takes those of the Union, and the others are asked.
    setup(&srv, vec![near, provider("b", &far, Place::Other)], &[("fast", vec![route("a", "good")]), ("far", vec![route("b", "good")])]);
    cloud::refresh().await.unwrap();
    assert!(cloud::agreed(true, &given) && !cloud::agreed(false, &given));
    assert_eq!(cloud::choices(&cloud::now().unwrap(), true).len(), 1);
    assert!(ask("far", true, &given, &go).0.is_err() && far.heard().is_empty());
    cloud::agree(false, &mut given);
    assert_eq!(ask("far", false, &given, &go).1.as_deref(), Some("Provider b"));

    // It runs out: the question is said not to have gone, and until it is asked again there is none.
    drops(&srv, 1);
    let e = loop {
        if let (Err(e), _) = ask("fast", true, &given, &go) {
            break e;
        }
    };
    assert_eq!((e.kind, e.message.as_str()), (ErrorKind::Ink, "No queda tinta"));
    assert!(cloud::is_low(cloud::now().unwrap().ink.as_ref().unwrap()));
    cloud::set_account(None);
    assert!(cloud::now().is_none());
    nothing_stays(&srv);
}
