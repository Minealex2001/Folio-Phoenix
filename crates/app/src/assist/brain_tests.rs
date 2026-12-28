use super::*;

fn brain(known: Known) -> Brain {
    Brain { known, ..Default::default() }
}

fn open() -> Known {
    Known { by_saying: true, notebook: true, prefix: Some("34"), ..Default::default() }
}

/// What is asked, and what it does of it (without what it says or plays).
fn hear(b: &mut Brain, said: &str) -> Vec<Do> {
    b.hear(said, true);
    done(b)
}

fn done(b: &mut Brain) -> Vec<Do> {
    std::mem::take(&mut b.out).into_iter().filter(|d| !matches!(d, Do::Say { .. } | Do::Chime(_))).collect()
}

fn sends(all: &[Do]) -> bool {
    all.iter().any(|d| matches!(d, Do::Part(Hand::Url(_) | Hand::Copy(_)) | Do::Out(_)))
}

#[test]
fn whom_is_asked_once_by_what_and_the_number_once() {
    let mut b = brain(open());
    assert!(hear(&mut b, "Escribe a Ana que llego tarde").is_empty());
    let Seen::Asks(a) = &b.seen else { panic!("{:?}", b.seen) };
    // No SMS: a computer has none.
    assert_eq!(a.ways.iter().map(|w| w.act.clone()).collect::<Vec<_>>(), By::ALL.map(Act::By));
    assert!(hear(&mut b, "por WhatsApp").is_empty());
    assert!(matches!(&b.seen, Seen::Asks(a) if a.ways.len() == 1), "the number");
    let kept = hear(&mut b, "612 345 678");
    assert_eq!(kept, [Do::Reach(Reach::new("Ana", Some("+34612345678"), Via::WhatsApp).unwrap())]);
    let Seen::Draft { it, .. } = &b.seen else { panic!("{:?}", b.seen) };
    assert!(it.fresh && it.text == "Llego tarde");
    assert_eq!(hear(&mut b, "sí"), [Do::Part(Hand::Url("https://wa.me/34612345678?text=Llego%20tarde".into()))]);
    // And never again.
    assert!(hear(&mut b, "Dile a Ana que ya he llegado").is_empty());
    assert!(matches!(&b.seen, Seen::Draft { it, .. } if it.by == By::WhatsApp && !it.fresh));
    // A wrong number is seen, and put right by pressing it; the message stays.
    b.act(Act::Number);
    assert_eq!(hear(&mut b, "+34 600 000 001"), [Do::Reach(Reach::new("Ana", Some("+34600000001"), Via::WhatsApp).unwrap())]);
    assert!(matches!(&b.seen, Seen::Draft { it, .. } if it.number.as_deref() == Some("+34600000001") && it.text == "Ya he llegado"));
}

#[test]
fn what_the_phone_remembers_of_somebody_is_not_changed_here() {
    let sms = Reach::new("Luis", Some("+34600111222"), Via::Sms).unwrap();
    let mut b = brain(Known { reach: vec![sms.clone()], ..open() });
    hear(&mut b, "Escribe a Luis que voy");
    b.act(Act::By(By::Telegram));
    assert_eq!(done(&mut b), [Do::Here("luis".into(), By::Telegram)]);
    assert_eq!(b.known.reach, [sms]);
    assert_eq!(hear(&mut b, "vale"), [Do::Part(Hand::Url("tg://resolve?phone=34600111222&text=Voy".into()))]);
    hear(&mut b, "Escribe a Luis que no voy");
    assert!(matches!(&b.seen, Seen::Draft { it, .. } if it.by == By::Telegram));
}

#[test]
fn without_a_number_it_is_chosen_there_and_not_asked_again() {
    let mut b = brain(open());
    hear(&mut b, "Escribe a Ana por WhatsApp que ya voy");
    assert!(matches!(&b.seen, Seen::Asks(a) if a.ways[0].act == Act::NoNumber));
    b.act(Act::NoNumber);
    assert!(matches!(&done(&mut b)[..], [Do::Reach(r)] if r.number.is_none()));
    assert!(matches!(&b.seen, Seen::Draft { .. }));
    hear(&mut b, "Escribe a Ana que ya he ido");
    assert!(matches!(&b.seen, Seen::Draft { .. }), "{:?}", b.seen);
}

#[test]
fn nothing_is_sent_without_a_yes() {
    let ana = Reach::new("Ana", Some("+34612345678"), Via::WhatsApp).unwrap();
    let mut b = brain(Known { reach: vec![ana], ..open() });
    assert!(!sends(&hear(&mut b, "Escribe a Ana que llego tarde")));
    // A doubt: it says so and goes on waiting.
    assert!(!sends(&hear(&mut b, "mmm quizá")));
    assert!(matches!(b.seen, Seen::Draft { again: true, .. }));
    // Its text and by what change.
    assert!(!sends(&hear(&mut b, "dile que llego a las nueve")));
    assert!(matches!(&b.seen, Seen::Draft { it, .. } if it.text == "Llego a las nueve"));
    assert!(!sends(&hear(&mut b, "mejor por Telegram")));
    assert!(matches!(&b.seen, Seen::Draft { it, .. } if it.by == By::Telegram && it.text == "Llego a las nueve"));
    assert!(!sends(&hear(&mut b, "no")));
    assert_eq!(b.seen, Seen::Idle);
    // The yes that comes late is for nothing.
    let late = hear(&mut b, "sí");
    assert!(!sends(&late), "{late:?}");
    b.act(Act::Send);
    assert!(done(&mut b).is_empty());
}

#[test]
fn only_its_button_sends_when_it_was_chosen_so() {
    let ana = Reach::new("Ana", None, Via::WhatsApp).unwrap();
    let mut b = brain(Known { reach: vec![ana], by_saying: false, ..open() });
    hear(&mut b, "Escribe a Ana que llego tarde");
    assert!(!sends(&hear(&mut b, "sí")));
    assert!(matches!(b.seen, Seen::Draft { .. }));
    b.act(Act::Send);
    assert!(sends(&done(&mut b)));
}

#[test]
fn it_is_never_switched_off_without_a_yes() {
    for (said, what) in [("Apaga el equipo", PowerAct::Off), ("Reinicia el ordenador", PowerAct::Restart)] {
        let mut b = brain(open());
        for no in ["no", "¿qué?", "apaga el equipo otra vez", "baja el volumen"] {
            assert!(!hear(&mut b, said).iter().any(|d| matches!(d, Do::Part(_) | Do::Out(_))), "{said}");
            assert!(!hear(&mut b, no).iter().any(|d| matches!(d, Do::Part(Hand::Power(_)) | Do::Out(_))), "{no}");
        }
        // A yes on its own, or after something else was asked.
        b.rest();
        done(&mut b);
        assert!(!hear(&mut b, "sí").contains(&Do::Part(Hand::Power(what))));
        // Every time.
        for _ in 0..2 {
            hear(&mut b, said);
            assert_eq!(hear(&mut b, "sí"), [Do::Part(Hand::Power(what))]);
        }
        hear(&mut b, said);
        b.act(Act::Yes);
        assert_eq!(done(&mut b), [Do::Part(Hand::Power(what))]);
        b.act(Act::Yes);
        assert!(done(&mut b).is_empty());
    }
}

#[test]
fn a_closed_notebook_stops_only_what_needs_it() {
    let mut b = brain(Known { notebook: false, ..open() });
    for said in ["Recuérdame llamar al taller mañana", "¿Qué tengo hoy?", "Resume lo que he copiado"] {
        assert!(hear(&mut b, said).is_empty(), "{said}");
        assert!(matches!(&b.seen, Seen::Failed { deed: Some(d), .. } if d.act == Act::Out(Hand::Folio)), "{said}");
    }
    assert_eq!(hear(&mut b, "Baja el volumen").len(), 1);
    assert!(matches!(&hear(&mut b, "Abre la calculadora")[..], [Do::Open(_)]));
    assert!(matches!(&hear(&mut b, "Temporizador de diez minutos")[..], [Do::Quick(o)] if o[..] == [Order::Timer { seconds: 600 }]));
}

#[test]
fn a_task_asks_what_the_person_said_of_tasks() {
    let item = || Some(Done::new(IconName::CircleCheck, "Llamar al taller", Prop::Check));
    let mut b = brain(open());
    assert!(matches!(&hear(&mut b, "Recuérdame llamar al taller mañana a las diez")[..], [Do::Look(Note::Task, _)]));
    b.note(Note::Task, Rule::Ask, item());
    assert!(done(&mut b).is_empty());
    assert_eq!(hear(&mut b, "sí"), [Do::Write]);
    b.note(Note::Task, Rule::Ask, item());
    done(&mut b);
    b.act(Act::Always);
    assert_eq!(done(&mut b), [Do::Rule(Note::Task, Rule::Always), Do::Write]);
    b.note(Note::Task, Rule::Always, item());
    assert_eq!(done(&mut b), [Do::Write]);
    b.note(Note::Task, Rule::Never, item());
    assert!(done(&mut b).is_empty() && matches!(b.seen, Seen::Failed { .. }));
}

#[test]
fn several_in_a_sentence_and_what_leaves_goes_last() {
    let mut b = brain(open());
    let first = hear(&mut b, "Baja el volumen y abre la calculadora");
    assert!(matches!(&first[..], [Do::Quick(o)] if o.len() == 1), "{first:?}");
    b.quick(vec![Ok(Done::new(IconName::Volume2, "Volumen al 30 %", Prop::Speaker))]);
    assert_eq!(done(&mut b), [Do::Next(1500)]);
    b.next();
    assert!(matches!(&done(&mut b)[..], [Do::Open(_)]));
}

#[test]
fn what_is_looked_for() {
    let f = |s| looked_for(s);
    assert_eq!(f("Busca el presupuesto de la cocina").as_deref(), Some("presupuesto de la cocina"));
    assert_eq!(f("¿Dónde está el archivo de la factura?").as_deref(), Some("factura"));
    assert_eq!(f("Find my kitchen budget").as_deref(), Some("kitchen budget"));
    assert_eq!(f("¿Qué tengo hoy?"), None);
    assert_eq!(f("busca"), None);
    // Nothing of that name: it is a question.
    let mut b = brain(open());
    assert!(matches!(&hear(&mut b, "Busca el presupuesto de la cocina")[..], [Do::Find { .. }]));
    b.found(Vec::new(), "Busca el presupuesto de la cocina".into());
    assert_eq!(done(&mut b), [Do::Ask("Busca el presupuesto de la cocina".into())]);
}

#[test]
fn how_long() {
    let mut b = brain(open());
    hear(&mut b, "Pon un temporizador");
    assert!(matches!(b.seen, Seen::Asks(_)), "{:?}", b.seen);
    assert!(matches!(&hear(&mut b, "cinco minutos")[..], [Do::Quick(o)] if o[..] == [Order::Timer { seconds: 300 }]));
}

#[test]
fn numbers() {
    assert_eq!(whole("612 34 56 78", Some("34")).as_deref(), Some("34612345678"));
    assert_eq!(whole("+351 912 345 678", Some("34")).as_deref(), Some("351912345678"));
    assert_eq!(whole("0034612345678", None).as_deref(), Some("34612345678"));
    assert_eq!(whole("07700 900123", Some("44")).as_deref(), Some("447700900123"));
    assert_eq!(whole("612345678", None), None);
    assert_eq!(whole("12", Some("34")), None);
    assert_eq!((prefix_of("es-ES"), prefix_of("pt_BR.UTF-8"), prefix_of("ca"), prefix_of("zh-Hans-CN")), (Some("34"), Some("55"), None, None));
}

#[test]
fn a_number_is_read_in_groups() {
    for (n, g) in [("+34612345678", "+34 612 345 678"), ("+351912345678", "+351 912 345 678"), ("+5511987654321", "+55 11 98765 4321"), ("+12025550123", "+1 202 555 0123"), ("+9991234", "+999 1234"), ("ana@x.es", "ana@x.es")] {
        assert_eq!(grouped(n), g);
    }
}

#[test]
fn a_yes_to_a_card_leaves_the_question_where_it_is() {
    let mut b = brain(open());
    hear(&mut b, "¿Qué cambió ayer en el proyecto?");
    b.asking();
    b.card(Some((true, true)));
    assert_eq!(hear(&mut b, "vale"), [Do::Card(true)]);
    assert_eq!(b.words, "¿Qué cambió ayer en el proyecto?");
}

#[test]
fn what_is_not_understood_of_a_sentence_is_asked_after_what_was_done() {
    let mut b = brain(open());
    assert_eq!(hear(&mut b, "Baja el volumen y dime qué tengo mañana"), [Do::Quick(vec![Order::Volume { steps: -3 }])]);
    b.quick(vec![Ok(Done::new(IconName::Volume2, "Volumen", Prop::Speaker))]);
    assert_eq!(done(&mut b), [Do::Next(1500)]);
    b.next();
    assert_eq!(done(&mut b), [Do::Ask("Dime qué tengo mañana".into())]);
    assert_eq!(b.words, "Dime qué tengo mañana");
    // Nor is it lost when the first part could not be done, here or at all.
    assert_eq!(hear(&mut b, "Enciende la linterna y pon m"), [Do::Next(1800)]);
    b.next();
    assert_eq!(done(&mut b), [Do::Ask("Pon m".into())]);
    hear(&mut b, "Baja el volumen y pon m");
    b.quick(vec![Err("No".into())]);
    assert_eq!(done(&mut b), [Do::Next(1800)]);
}

#[test]
fn a_card_that_only_its_button_answers_says_so() {
    let mut b = brain(open());
    hear(&mut b, "Borra para siempre la papelera");
    b.asking();
    b.card(Some((true, true)));
    assert!(!b.by_button());
    b.card(Some((false, true)));
    assert!(b.by_button());
    assert!(hear(&mut b, "sí").is_empty() && b.by_button(), "it goes on waiting");
}

/// Opened by «Oye Quill», with an answer that comes from somebody else's computer.
#[test]
fn what_was_heard_by_mistake_goes_nowhere_without_a_yes() {
    let doubt = || brain(Known { confirm: Some("OpenAI".into()), ..open() });
    let heard = "¿Qué tengo que hacer mañana?";
    let mut b = doubt();
    assert!(hear(&mut b, heard).is_empty());
    let Seen::Asks(a) = &b.seen else { panic!("{:?}", b.seen) };
    assert_eq!(a.says, Some(tr!("assist-oye-send", who = "OpenAI")));
    assert_eq!(a.deeds.iter().map(|d| d.act.clone()).collect::<Vec<_>>(), [Act::Rest, Act::Yes]);
    assert!(b.unsure() && b.words == heard);
    // It goes on being seen while it listens, and a «sí» is not the question.
    b.listening();
    assert!(b.unsure() && matches!(b.body(), Some(Seen::Asks(_))));
    assert_eq!(hear(&mut b, "sí"), [Do::Sure, Do::Ask(heard.into())]);
    assert!(b.words == heard && !b.unsure());
    // From then on, as always.
    assert_eq!(hear(&mut b, "¿Y pasado mañana?"), [Do::Ask("¿Y pasado mañana?".into())]);

    let mut b = doubt();
    hear(&mut b, heard);
    b.act(Act::Yes);
    assert_eq!(done(&mut b), [Do::Sure, Do::Ask(heard.into())]);
    for no in ["no", "ahora no"] {
        let mut b = doubt();
        hear(&mut b, heard);
        assert_eq!(hear(&mut b, no), [Do::Close]);
    }
    let mut b = doubt();
    hear(&mut b, heard);
    b.act(Act::Rest);
    assert_eq!(done(&mut b), [Do::Close]);
    // Something else said meanwhile takes its place, and is asked about too; an order is done.
    let mut b = doubt();
    hear(&mut b, heard);
    assert!(hear(&mut b, "¿Quién ganó ayer?").is_empty() && b.unsure());
    assert_eq!(hear(&mut b, "baja el volumen"), [Do::Quick(vec![Order::Volume { steps: -3 }])]);
    assert!(!b.unsure());
}

#[test]
fn with_a_doubt_the_orders_are_done_and_only_the_rest_asks() {
    let doubt = || brain(Known { confirm: Some("OpenAI".into()), ..open() });
    let mut b = doubt();
    assert_eq!(hear(&mut b, "pon un temporizador de diez minutos"), [Do::Quick(vec![Order::Timer { seconds: 600 }])]);
    assert!(!b.unsure());
    // What was not understood of the sentence.
    b.rest = vec![Order::Rest { text: "cuéntame algo".into() }];
    b.next();
    assert!(done(&mut b).is_empty() && b.unsure() && b.words == "cuéntame algo");
    // What is not found in the computer would be asked.
    let mut b = doubt();
    assert!(matches!(&hear(&mut b, "busca el presupuesto de la cocina")[..], [Do::Find { .. }]));
    b.found(Vec::new(), "busca el presupuesto de la cocina".into());
    assert!(done(&mut b).is_empty() && b.unsure());
    // The clipboard is not even read before the yes.
    b.slow(Order::Copied { ask: "Resúmelo".into() });
    assert!(done(&mut b).is_empty() && b.unsure());
    b.act(Act::Yes);
    assert_eq!(done(&mut b), [Do::Sure, Do::Copied("Resúmelo".into())]);
}

/// «Busca … en internet»: the words leave the computer too, whoever answers the questions.
#[test]
fn what_would_be_looked_for_in_the_browser_asks_too() {
    let said = "busca en internet hoteles en Roma";
    let goes = [Do::Part(Hand::Web("hoteles en Roma".into()))];
    assert_eq!(hear(&mut brain(open()), said), goes);
    let mut b = brain(Known { engine: Some("Qwant".into()), ..open() });
    assert!(hear(&mut b, said).is_empty() && b.unsure());
    assert!(matches!(&b.seen, Seen::Asks(a) if a.says == Some(tr!("assist-oye-send", who = "Qwant"))));
    assert_eq!(hear(&mut b, "vale"), [vec![Do::Sure], goes.to_vec()].concat());
}
