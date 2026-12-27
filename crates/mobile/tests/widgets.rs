//! What the widgets read and tick, in notebooks that are not the open one.

use std::sync::Arc;

use folio_mobile::*;

struct Quiet;

impl Vault for Quiet {
    fn get(&self, _: String) -> Option<Vec<u8>> {
        None
    }
    fn put(&self, _: String, _: Vec<u8>) -> bool {
        true
    }
    fn delete(&self, _: String) {}
}

impl Certificates for Quiet {
    fn trusted(&self, _: Vec<Vec<u8>>, _: String) -> bool {
        false
    }
}

impl Listener for Quiet {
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

#[test]
fn another_notebook_is_read_and_ticked_without_opening_it() {
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let day = "2026-12-25".to_string();
    let work = folio.create_notebook("Trabajo".into()).unwrap();
    work.catch_task("Enviar el informe hoy".into(), day.clone(), None).unwrap();
    let page = work.create_page(None, "Proyecto".into()).unwrap();
    work.add(page.clone(), None, "kanban".into(), String::new(), None, "board".into()).unwrap();
    let id = work.id();
    drop(work);
    let mut b = [0u8; 12];
    getrandom::fill(&mut b).unwrap();
    let password: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let diary = folio.create_locked("Diario".into(), password).unwrap().notebook.id();
    let home = folio.create_notebook("Casa".into()).unwrap();

    let names = || folio.notebooks_here().into_iter().map(|n| (n.name, n.locked)).collect::<Vec<_>>();
    let was = names();
    assert_eq!(was[0], ("Casa".into(), false));
    assert!(was.contains(&("Diario".into(), true)));
    assert!(folio.aside(diary.clone()).unwrap().is_none() && folio.visit(diary).unwrap().is_none());
    assert!(folio.aside("otra".into()).unwrap().is_none());

    let aside = folio.aside(id.clone()).unwrap().unwrap();
    let t = aside.tasks(false, day.clone()).unwrap().remove(0);
    assert_eq!(aside.boards().unwrap(), [BoardAt { page, block: "board".into(), title: "Proyecto".into() }]);
    aside.set_status(t.page, t.block, "done".into()).unwrap();
    drop(aside);
    // The one of the screens is still the last one, and its own.
    assert_eq!(names(), was);
    assert!(home.tasks(false, day.clone()).unwrap().is_empty());
    assert_eq!(folio.aside(home.id()).unwrap().unwrap().id(), home.id());

    let v = folio.visit(id.clone()).unwrap().unwrap();
    assert!(v.tasks(false, day.clone()).unwrap().is_empty() && v.tasks(true, day).unwrap().len() == 1);
    folio.close_notebook();
    assert_eq!(names(), was);
    assert_eq!(folio.open_last().unwrap().unwrap().name(), "Casa");
}

#[test]
fn pages_from_a_template_and_copies() {
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let ours = nb.templates().unwrap();
    assert!(ours.len() >= 8 && ours.iter().all(|t| !t.mine && !t.name.is_empty()));
    let title = |id: &str| nb.page(id.to_string()).unwrap().title;
    let made = nb.use_template("journal".into(), false, None, "26 dic".into()).unwrap();
    assert_eq!(title(&made), "Diario · 26 dic");
    assert!(nb.use_template("ninguna".into(), true, None, "26 dic".into()).is_err());

    nb.save_template(made.clone(), "Mi diario".into()).unwrap();
    let mine = nb.templates().unwrap().remove(0);
    assert_eq!((mine.name.as_str(), mine.mine), ("Mi diario", true));
    let again = nb.use_template(mine.id.clone(), true, None, "26 dic".into()).unwrap();
    assert_eq!(title(&again), "Mi diario");
    let copy = nb.duplicate_page(again).unwrap();
    assert_eq!(title(&copy), folio_i18n::tr!("common-copy-of", name = "Mi diario"));
    nb.delete_template(mine.id).unwrap();
    assert!(nb.templates().unwrap().iter().all(|t| !t.mine));
}

#[test]
fn the_calendar_of_the_phone_and_looking_for_events() {
    let dir = tempfile::tempdir().unwrap();
    let folio = Folio::new(dir.path().to_str().unwrap().into(), "es".into(), "Pixel".into(), Arc::new(Quiet), Arc::new(Quiet), Arc::new(Quiet)).unwrap();
    let nb = folio.create_notebook("Casa".into()).unwrap();
    let mine = nb.calendars().unwrap()[0].id.clone();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    const DAY: i64 = 86_400_000;
    let midnight = (now.div_euclid(DAY) + 3) * DAY;

    // Nothing of the phone is read until the person says which.
    assert_eq!(nb.device_shown().unwrap(), DeviceShown { calendars: vec![], far: false });
    let party = DeviceEvent { id: format!("7@{midnight}"), title: "Verbena".into(), notes: String::new(), place: "Plaza".into(), start: midnight, end: midnight + DAY, all_day: true, people: vec!["Ada".into()] };
    assert!(!nb.device_events("1".into(), vec![party.clone()]).unwrap());
    let one = |id: &str, name: &str| DeviceCalendar { id: id.into(), name: name.into(), account: "Personal".into(), color: "#FF2968".into() };
    nb.show_device("Calendario de Android".into(), vec![one("1", "Pueblo"), one("2", "Personal")]).unwrap();
    assert_eq!(nb.device_shown().unwrap().calendars, ["1", "2"]);
    let far: Vec<_> = nb.calendars().unwrap().into_iter().filter(|c| !c.own).map(|c| (c.name, c.color)).collect();
    assert_eq!(far, [("Pueblo · Personal".to_string(), "danger".to_string()), ("Personal".into(), "danger".into())]);

    // It is written once: the same again changes nothing.
    assert!(nb.device_events("1".into(), vec![party.clone()]).unwrap());
    assert!(!nb.device_events("1".into(), vec![party.clone()]).unwrap());
    let found = nb.find_events("verbena plaza".into()).unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].all_day && !found[0].own && found[0].day == found[0].last_day && found[0].calendar_name == "Pueblo · Personal");
    // With an hour, and one that comes again: the next one.
    let at = now + 3_600_000;
    let dinner = |n: i64| DeviceEvent { id: format!("9@{}", at + n * 7 * DAY), title: "Cena de la peña".into(), start: at + n * 7 * DAY, end: at + n * 7 * DAY + 5_400_000, all_day: false, ..party.clone() };
    nb.device_events("2".into(), vec![dinner(0), dinner(1)]).unwrap();
    let found = nb.find_events("peña".into()).unwrap();
    assert!(found.len() == 1 && found[0].minute == nb.events(found[0].day.clone(), "2100-01-01".into()).unwrap()[0].minute, "{found:?}");
    // Gone from the phone, gone from here; and with its calendar.
    assert!(nb.device_events("1".into(), vec![]).unwrap());
    assert!(nb.find_events("verbena".into()).unwrap().is_empty());
    nb.device_events("1".into(), vec![party]).unwrap();
    nb.show_device("Calendario de Android".into(), vec![one("2", "Personal")]).unwrap();
    assert!(nb.find_events("verbena".into()).unwrap().is_empty());
    nb.show_device(String::new(), vec![]).unwrap();
    assert!(nb.calendars().unwrap().iter().all(|c| c.own));

    // One of the notebook, with a repetition made to measure.
    let r = repeat_pieces("2026-12-10".into(), None);
    assert_eq!((r.every, r.interval, r.weekdays.clone(), r.nth), (Every::Week, 1, vec![3], false));
    let w = repeat_words("2026-12-10".into(), Repeating { every: Every::Month, nth: true, times: Some(4), ..r.clone() });
    assert_eq!((w.rule.as_str(), w.nth_day.as_str()), ("FREQ=MONTHLY;BYDAY=2TH;COUNT=4", "el segundo jueves"));
    assert_eq!(repeat_words("2026-12-10".into(), Repeating { weekdays: vec![0], ..r }).first.as_deref(), Some("La primera vez será el lun 14 dic."));
    let back = repeat_pieces("2026-12-10".into(), Some(w.rule.clone()));
    assert!(back.nth && back.times == Some(4) && back.every == Every::Month);

    let room = dir.path().to_str().unwrap().to_string();
    assert!(nb.calendar_file(false, room.clone()).unwrap().is_none());
    let draft = EventDraft { calendar: mine, title: "Revisión".into(), place: String::new(), notes: String::new(), day: "2026-12-10".into(), minute: 600, last_day: "2026-12-10".into(), end_minute: 660, all_day: false, rule: Some(w.rule), alarms: vec![] };
    nb.add_event(draft).unwrap();
    let file = std::fs::read_to_string(nb.calendar_file(false, room).unwrap().unwrap()).unwrap();
    assert!(file.contains("SUMMARY:Revisión") && file.contains("RRULE:FREQ=MONTHLY;BYDAY=2TH;COUNT=4"));
}
