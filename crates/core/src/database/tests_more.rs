//! What came with Notion's databases: its formulas, rollups and relations between databases, dates with their time and
//! their end, people, the filters that move with the day, forms and places.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Map, Value, json};

use super::filter::{EACH, stretch};
use super::formula::{FVal, Names, evaluate, from_notion};
use super::geo::Place;
use super::value::{Ctx, When, pretty_date};
use super::*;

/// Wednesday, 15 January 2025, 10:30, an hour ahead of UTC.
const CTX: Ctx = Ctx { now_ms: 1_736_933_400_000, offset_ms: 3_600_000 };

fn row(id: &str, values: Value) -> Row {
    Row { id: id.into(), values: values.as_object().cloned().unwrap_or_default(), extra: Map::new() }
}

fn prop(id: &str, name: &str, ty: PropType) -> Property {
    Property::new(id, name, ty)
}

/// Projects, and their tasks in another database.
fn pair() -> Database {
    let mut tasks = Database::empty();
    let mut back = prop("t_p", "Proyecto", PropType::Relation);
    back.relation_target = Some("projects".into());
    back.back_relation = Some("p_t".into());
    let mut cost = prop("t_c", "Coste", PropType::Number);
    cost.unit = Some("€".into());
    let mut double = prop("t_d", "Doble", PropType::Formula);
    double.formula = Some("prop(\"Coste\") * 2".into());
    tasks.properties = vec![prop("t_n", "Nombre", PropType::Text), prop("t_h", "Hecha", PropType::Checkbox), cost, prop("t_w", "Día", PropType::Date), double, back];
    tasks.rows = vec![
        row("r_1", json!({ "t_n": "[Plano](folio://open/pag1)", "t_h": true, "t_c": 10, "t_w": "2025-01-10", "t_p": ["r_a"] })),
        row("r_2", json!({ "t_n": "Obra", "t_c": 30, "t_w": "2025-02-01/2025-02-05", "t_p": ["r_a"] })),
        row("r_3", json!({ "t_n": "Pintura", "t_h": true, "t_p": ["r_b"] })),
    ];
    let mut db = Database::empty();
    let mut rel = prop("p_t", "Tareas", PropType::Relation);
    rel.relation_target = Some("tasks".into());
    rel.back_relation = Some("t_p".into());
    db.properties = vec![prop("p_n", "Nombre", PropType::Text), rel];
    db.rows = vec![row("r_a", json!({ "p_n": "Casa", "p_t": ["r_1", "r_2", "r_gone"] })), row("r_b", json!({ "p_n": "Barco", "p_t": ["r_3"] })), row("r_c", json!({ "p_n": "Nada" }))];
    db.around = Around { tables: Arc::new(BTreeMap::from([("tasks".to_string(), Arc::new(tasks))])), own: vec!["projects".into()], me: vec!["Ana".into()], ..Default::default() };
    let mut who = prop("p_w", "Quién", PropType::Person);
    who.extra.insert(EMAILS.into(), json!({ "Ana": "ana@example.org" }));
    db.properties.push(who);
    db
}

fn fx(db: &Database, r: usize, src: &str) -> String {
    evaluate(src, db, &db.rows[r], CTX, 0).map_or_else(|e| format!("!{e}"), |v| v.text())
}

#[test]
fn a_relation_reads_the_other_database() {
    let mut db = pair();
    let rel = db.property("p_t").unwrap().clone();
    let l = db.linked(&db.rows[0], &rel);
    assert_eq!(l.iter().map(|l| l.title.as_str()).collect::<Vec<_>>(), ["Plano", "Obra"], "the one that is gone is not there");
    assert_eq!(l[0].page.as_deref(), Some("pag1"));
    assert_eq!(cell_text(&db, &db.rows[0], &rel, CTX), "Plano, Obra");
    let mut roll = |op: &str, target: &str| {
        let mut p = prop("x", "X", PropType::Rollup);
        (p.rollup_relation, p.rollup_target, p.rollup_op) = (Some("p_t".into()), Some(target.into()), Some(op.into()));
        db.properties.truncate(3);
        db.properties.push(p.clone());
        [0, 1, 2].map(|r| cell_text(&db, &db.rows[r], &p, CTX))
    };
    assert_eq!(roll("sum", "t_c"), ["40\u{a0}€", "0\u{a0}€", "0\u{a0}€"]);
    assert_eq!(roll("sum", "t_d")[0], "80");
    assert_eq!(roll("median", "t_c"), ["20\u{a0}€", "", ""]);
    assert_eq!(roll("range", "t_c")[0], "20\u{a0}€");
    assert_eq!(roll("percent_checked", "t_h"), ["50\u{a0}%", "100\u{a0}%", "0\u{a0}%"]);
    assert_eq!(roll("unchecked", "t_h"), ["1", "0", "0"]);
    assert_eq!(roll("show_original", "t_c")[0], "10\u{a0}€, 30\u{a0}€");
    assert_eq!(roll("count", "t_n"), ["2", "1", "0"]);
    assert_eq!(roll("not_empty", "t_c"), ["2", "0", "0"]);
    assert_eq!(roll("latest_date", "t_w")[0], "5 feb 2025");
    assert_eq!(roll("date_range", "t_w")[0], "10 ene – 5 feb 2025");
}

#[test]
fn formulas_walk_the_relations() {
    let db = pair();
    assert_eq!(fx(&db, 0, "prop(\"Tareas\").map(current.prop(\"Coste\")).sum()"), "40");
    assert_eq!(fx(&db, 0, "Tareas.map(current.Coste).sum()"), "40");
    assert_eq!(fx(&db, 0, "Tareas.filter(current.prop(\"Hecha\")).length() / Tareas.length()"), "0.5");
    assert_eq!(fx(&db, 0, "prop(\"Tareas\").sort(current.prop(\"Coste\")).last().prop(\"Nombre\")"), "Obra");
    // Back to the database that asks.
    assert_eq!(fx(&db, 0, "Tareas.first().prop(\"Proyecto\").first().prop(\"Nombre\")"), "Casa");
    assert_eq!(fx(&db, 0, "Tareas.every(current.Hecha)"), "false");
    assert_eq!(fx(&db, 1, "Tareas.some(current.Hecha) ? \"sí\" : \"no\""), "sí");
    assert_eq!(fx(&db, 2, "empty(prop(\"Tareas\"))"), "true");
}

#[test]
fn the_language_of_notion() {
    let db = pair();
    for (src, is) in [
        ("1 + 2 * 3", "7"),
        ("(1 + 2) * 3", "9"),
        ("2 ^ 3 ^ 2", "512"),
        ("-2 ^ 2", "-4"),
        ("7 % 3", "1"),
        ("10 - 2 - 3", "5"),
        ("\"a\" + 1 + 2", "a12"),
        ("1 < 2 and not (3 == 4)", "true"),
        ("!false && 2 >= 2", "true"),
        ("1 == 1 ? \"x\" : \"y\"", "x"),
        ("if(false, 1, if(true, 2, 3))", "2"),
        ("ifs(false, \"a\", true, \"b\", \"c\")", "b"),
        ("ifs(false, \"a\", false, \"b\", \"c\")", "c"),
        ("let(x, 2, x * x)", "4"),
        ("lets(a, 1, b, a + 1, a + b)", "3"),
        ("[1, 2, 3].map(current * 2).sum()", "12"),
        ("[3, 1, 2].sort().join(\"-\")", "1-2-3"),
        ("[1, 2, 2].unique().length()", "2"),
        ("[1, 2, 3].filter(current > 1).at(0)", "2"),
        ("[1, 2, 3].at(-1)", "3"),
        ("[5, 6].map(index)", "0, 1"),
        ("[[1, 2], [3]].flat().length()", "3"),
        ("concat([1], [2, 3])", "1, 2, 3"),
        ("[1, 2].includes(2)", "true"),
        ("max([1, 9], 4)", "9"),
        ("mean(1, 2, 6)", "3"),
        ("median(1, 2, 6, 3)", "2.5"),
        ("round(2.345, 2)", "2.35"),
        ("\"Hola\".lower().length()", "4"),
        ("\"a,b\".split(\",\").last()", "b"),
        ("substring(\"Folio\", 1, 3)", "ol"),
        ("replaceAll(\"a1b22\", \"[0-9]+\", \"#\")", "a#b#"),
        ("replaceAll(\"ab\", \"(a)\", \"$1x\")", "axb"),
        ("replaceFirst(\"aa\", \"a\", \"b\")", "ba"),
        ("test(\"abc\", \"^a\")", "true"),
        ("match(\"a1b2\", \"\\d\").length()", "2"),
        ("repeat(\"ab\", 3)", "ababab"),
        ("padStart(\"7\", 3, \"0\")", "007"),
        ("toNumber(\"1.5\") + 1", "2.5"),
        ("format(3) + \"!\"", "3!"),
        ("formatNumber(1234.5, \"eur\", 2)", "1.234,50\u{a0}€"),
        ("sqrt(9) + abs(-1) + sign(-3)", "3"),
        ("round(pi(), 2)", "3.14"),
        ("email(\"Ana\")", "ana@example.org"),
        ("id()", "a"),
        ("/* nada */ 1", "1"),
        ("1 / 0", ""),
        // Dates.
        ("today()", "15 ene 2025"),
        ("now()", "15 ene 2025, 10:30"),
        ("parseDate(\"2025-01-31\").dateAdd(1, \"months\")", "28 feb 2025"),
        ("dateSubtract(today(), 2, \"weeks\")", "1 ene 2025"),
        ("dateBetween(parseDate(\"2025-03-01\"), today(), \"days\")", "45"),
        ("dateBetween(parseDate(\"2025-03-14\"), today(), \"months\")", "1"),
        ("dateBetween(parseDate(\"2023-01-16\"), today(), \"years\")", "-1"),
        ("formatDate(today(), \"dddd, D [de] MMMM [de] YYYY\")", "miércoles, 15 de enero de 2025"),
        ("formatDate(now(), \"h:mm A\")", "10:30 AM"),
        ("formatDate(now(), \"DD/MM/YY HH:mm\")", "15/01/25 10:30"),
        ("dateRange(today(), today().dateAdd(3, \"days\"))", "15 – 18 ene 2025"),
        ("dateEnd(dateRange(today(), today().dateAdd(3, \"days\")))", "18 ene 2025"),
        ("today() > parseDate(\"2025-01-01\")", "true"),
        ("weekday(today())", "3"),
        ("week(today())", "3"),
        ("hour(now()) * 100 + minute(now())", "1030"),
        ("timestamp(now())", "1736933400000"),
        ("fromTimestamp(timestamp(now())) == now()", "true"),
        ("empty(0)", "true"),
        ("isempty(0)", "false"),
    ] {
        assert_eq!(fx(&db, 0, src), is, "{src}");
    }
    for bad in ["1 +", "(1", "\"a", "foo(1)", "prop(\"No\")", "1 2", "[1, 2", "test(\"a\", \"(\")", ")"] {
        assert!(fx(&db, 0, bad).starts_with('!'), "{bad}");
    }
}

#[test]
fn styles_and_links_are_kept() {
    let db = pair();
    let v = evaluate("style(\"a\", \"b\") + link(\"web\", \"https://example.org\")", &db, &db.rows[0], CTX, 0).unwrap();
    let s = v.spans();
    assert!(s[0].marks.bold && s[0].text == "a", "{s:?}");
    assert_eq!(s[1].link.as_deref(), Some("https://example.org"));
    let pages = evaluate("Tareas", &db, &db.rows[0], CTX, 0).unwrap().spans();
    assert_eq!(pages[0].link.as_deref(), Some("folio://open/pag1"));
    assert!(matches!(evaluate("", &db, &db.rows[0], CTX, 0), Ok(FVal::Empty)));
}

#[test]
fn a_formula_of_notion_is_said_here() {
    let names = Names { by_id: &|id| (id == "a%3Bb").then(|| "Precio (€)".to_string()), by_name: &|n| (n == "Name").then(|| "Nombre".to_string()) };
    assert_eq!(from_notion("prop(\"Name\") + day(now()) + now().date()", &names), "prop(\"Nombre\") + weekday(now()) + now().day()");
    assert_eq!(from_notion("replace(\"date(1)\", \"a\", \"b\")", &names), "replaceFirst(\"date(1)\", \"a\", \"b\")");
    assert_eq!(from_notion("{{notion:block_property:a%3Bb:x:y}} * 2", &names), "prop(\"Precio (€)\") * 2");
}

#[test]
fn renaming_reaches_every_way_of_naming() {
    assert_eq!(rename_in_formula("prop(\"Coste\") + Coste * 2 + \"Coste\"", "Coste", "Precio"), "prop(\"Precio\") + Precio * 2 + \"Coste\"");
    assert_eq!(rename_in_formula("Fecha límite > now() and Fecha", "Fecha", "Día"), "Fecha límite > now() and Día");
    assert_eq!(rename_in_formula("sum(Coste, 1)", "Coste", "Coste (€)"), "sum(prop(\"Coste (€)\"), 1)");
}

#[test]
fn dates_have_a_time_and_an_end() {
    for (s, is) in [
        ("2025-01-02", "2 ene 2025"),
        ("2025-01-02T09:30", "2 ene 2025, 09:30"),
        ("2025-01-02T00:00:00.000Z", "2 ene 2025"),
        ("2025-01-02/2025-01-05", "2 – 5 ene 2025"),
        ("2025-01-30/2025-02-02", "30 ene – 2 feb 2025"),
        ("2024-12-30/2025-01-02", "30 dic 2024 – 2 ene 2025"),
        ("2025-01-02T09:30/2025-01-02T11:00", "2 ene 2025, 09:30 – 11:00"),
        ("nada", "nada"),
    ] {
        assert_eq!(pretty_date(s), is);
    }
    let w = When::parse("2025-01-02T09:30/2025-01-03T10:00").unwrap();
    assert_eq!(w.iso(), "2025-01-02T09:30/2025-01-03T10:00");
    assert_eq!(shift_date("2025-01-31/2025-02-02", 1).as_deref(), Some("2025-02-01/2025-02-03"));
    assert_eq!(parse_human_date("December 1, 2026 → December 3, 2026").as_deref(), Some("2026-12-01/2026-12-03"));
    assert_eq!(parse_human_date("December 1, 2026 9:00 AM → 11:30 AM").as_deref(), Some("2026-12-01T09:00/2026-12-01T11:30"));
}

#[test]
fn a_bar_keeps_the_end_in_its_date() {
    let mut db = Database::empty();
    db.properties = vec![prop("n", "Nombre", PropType::Text), prop("d", "Fecha", PropType::Date)];
    db.rows = vec![row("r", json!({ "d": "2025-01-02/2025-01-05" }))];
    let v = db.add_view(ViewType::Timeline);
    let days = |db: &Database| (timeline_bars(db, db.view(&v).unwrap(), &[0], CTX)[0].start, timeline_bars(db, db.view(&v).unwrap(), &[0], CTX)[0].end);
    let (a, b) = days(&db);
    assert_eq!(b - a, 3);
    assert!(db.drag_bar(&v, "r", BarDrag::Move, 2));
    assert_eq!(db.rows[0].values["d"], "2025-01-04/2025-01-07");
    assert!(db.drag_bar(&v, "r", BarDrag::End, 1));
    assert_eq!(db.rows[0].values["d"], "2025-01-04/2025-01-08");
    assert!(db.drag_bar(&v, "r", BarDrag::End, -20));
    assert_eq!(db.rows[0].values["d"], "2025-01-04");
}

#[test]
fn both_sides_of_a_relation() {
    let before = pair();
    let mut db = before.clone();
    assert!(db.set_value("r_a", "p_t", json!(["r_1", "r_3"])));
    let e = db.echoes(&before);
    let say = |e: &Echo| (e.target.clone(), e.prop.clone(), e.row.clone(), e.other.clone(), e.on);
    assert_eq!(e.iter().map(say).collect::<Vec<_>>(), [("r_2", false), ("r_gone", false), ("r_3", true)].map(|(r, on)| ("tasks".into(), "t_p".into(), r.to_string(), "r_a".to_string(), on)));
    let mut tasks = (**db.around.tables.get("tasks").unwrap()).clone();
    for e in &e {
        tasks.link(&e.row, &e.prop, &e.other, e.on);
    }
    assert_eq!(tasks.row("r_2").unwrap().values["t_p"], json!([]));
    assert_eq!(tasks.row("r_3").unwrap().values["t_p"], json!(["r_b", "r_a"]));
    assert!(tasks.link("r_3", "t_p", "r_a", false) && !tasks.link("r_3", "t_p", "r_a", false));
    db.delete_row("r_b");
    assert!(db.echoes(&before).iter().any(|e| e.row == "r_3" && e.other == "r_b" && !e.on));
    // With itself, at once.
    let mut one = Database::empty();
    let (mut up, mut down) = (prop("up", "Parte de", PropType::Relation), prop("down", "Partes", PropType::Relation));
    (up.back_relation, down.back_relation) = (Some("down".into()), Some("up".into()));
    one.properties = vec![prop("n", "Nombre", PropType::Text), up, down];
    one.rows = vec![row("a", json!({})), row("b", json!({}))];
    one.set_value("a", "down", json!(["b"]));
    assert_eq!(one.row("b").unwrap().values["up"], json!(["a"]));
    one.set_value("b", "up", json!([]));
    assert_eq!(one.row("a").unwrap().values["down"], json!([]));
}

#[test]
fn filters_that_move() {
    let mut db = Database::empty();
    db.properties = vec![prop("n", "Nombre", PropType::Text), prop("d", "Fecha", PropType::Date), prop("w", "Quién", PropType::Person), prop("k", "Horas", PropType::Number), prop("s", "Estado", PropType::Select).with_options(&["A", "B", "C"])];
    db.rows = vec![
        row("1", json!({ "n": "**Uno**", "d": "2025-01-15T18:00", "w": ["Ana"], "k": 5, "s": "A" })),
        row("2", json!({ "n": "Dos", "d": "2025-01-13/2025-01-20", "w": ["Luis", "Ana"], "k": 8, "s": "B" })),
        row("3", json!({ "n": "Tres", "d": "2025-03-01", "w": ["Luis"], "k": 5 })),
        row("4", json!({ "n": "Cuatro" })),
    ];
    db.around.me = vec!["Ana".into()];
    let ids = |p: &str, op: FilterOp, v: Value| -> String {
        let mut view = View::new("v", "V", ViewType::Table);
        let mut g = Group::new(Logic::And);
        g.conditions.push(Condition::new(p, op, Some(v)));
        view.filter = Some(g);
        view_rows(&db, &view, CTX, "").iter().map(|i| db.rows[*i].id.clone()).collect()
    };
    assert_eq!(ids("d", FilterOp::Equals, json!("@today")), "1", "by days, whatever its time");
    assert_eq!(ids("d", FilterOp::Within, json!("thisWeek")), "12");
    assert_eq!(ids("d", FilterOp::Within, json!("thisMonth")), "12");
    assert_eq!(ids("d", FilterOp::Within, json!("nextYear")), "13");
    assert_eq!(ids("d", FilterOp::GreaterThan, json!("@tomorrow")), "3");
    assert_eq!(ids("d", FilterOp::AtMost, json!("@today")), "12");
    assert_eq!(ids("w", FilterOp::Contains, json!("@me")), "12");
    assert_eq!(ids("w", FilterOp::NotContains, json!("@me")), "34");
    assert_eq!(ids("k", FilterOp::AtLeast, json!(5)), "123");
    assert_eq!(ids("k", FilterOp::AtMost, json!(5)), "13");
    assert_eq!(ids("n", FilterOp::StartsWith, json!("u")), "1");
    assert_eq!(ids("n", FilterOp::EndsWith, json!("S")), "23");
    assert_eq!(ids("s", FilterOp::NotInList, json!(["A", "C"])), "234");
    let (a, b) = stretch("thisYear", CTX).unwrap();
    assert_eq!(b - a, 364);
}

#[test]
fn a_filter_over_what_a_rollup_shows() {
    let mut db = pair();
    let mut p = prop("x", "Hechas", PropType::Rollup);
    (p.rollup_relation, p.rollup_target, p.rollup_op) = (Some("p_t".into()), Some("t_h".into()), Some("show_original".into()));
    db.properties.push(p);
    let ids = |each: &str| -> String {
        let mut c = Condition::new("x", FilterOp::Equals, Some(json!("true")));
        c.extra.insert(EACH.into(), each.into());
        let mut v = View::new("v", "V", ViewType::Table);
        let mut g = Group::new(Logic::And);
        g.conditions.push(c);
        v.filter = Some(g);
        view_rows(&db, &v, CTX, "").iter().map(|i| db.rows[*i].id.clone()).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(ids("any"), "r_a r_b");
    assert_eq!(ids("every"), "r_b r_c");
    assert_eq!(ids("none"), "r_c");
}

#[test]
fn a_new_row_gets_what_the_filter_asks() {
    let db = {
        let mut db = pair();
        db.properties[2].id = "w".into();
        db
    };
    let mut v = View::new("v", "V", ViewType::Table);
    let mut g = Group::new(Logic::And);
    g.conditions = vec![Condition::new("p_t", FilterOp::Contains, Some(json!("r_1"))), Condition::new("w", FilterOp::Contains, Some(json!("@me"))), Condition::new("p_n", FilterOp::Contains, Some(json!("Ca")))];
    v.filter = Some(g);
    assert_eq!(db.defaults(&v), [("p_t".to_string(), json!("r_1")), ("w".to_string(), json!("Ana"))]);
    let mut db = db;
    let id = db.add_row_with(&[("p_t", json!("r_1")), ("w", json!("Ana"))]);
    assert_eq!(db.row(&id).unwrap().values["p_t"], json!(["r_1"]));
}

#[test]
fn rows_say_who_and_when() {
    let mut db = Database::empty();
    db.properties = vec![prop("n", "Nombre", PropType::Text), prop("ct", "Creada", PropType::CreatedTime), prop("et", "Editada", PropType::EditedTime), prop("cb", "Por", PropType::CreatedBy)];
    let before = db.clone();
    let id = db.add_row_with(&[("n", json!("Uno"))]);
    db.stamp(&before, CTX.now_ms, Some("Ana"));
    let text = |db: &Database, p: &str| cell_text(db, db.row(&id).unwrap(), db.property(p).unwrap(), CTX);
    assert_eq!((text(&db, "ct").as_str(), text(&db, "cb").as_str(), text(&db, "et").as_str()), ("15 ene 2025, 10:30", "Ana", "15 ene 2025, 10:30"));
    let before = db.clone();
    db.set_value(&id, "n", json!("Dos"));
    assert!(!db.set_value(&id, "ct", json!("2020-01-01")), "nobody writes it");
    db.stamp(&before, CTX.now_ms + 60_000, Some("Luis"));
    assert_eq!((text(&db, "ct").as_str(), text(&db, "et").as_str()), ("15 ene 2025, 10:30", "15 ene 2025, 10:31"));
    let mut p = prop("i", "Núm.", PropType::Id);
    p.unit = Some("T".into());
    db.properties.push(p);
    db.number_rows();
    let before = db.clone();
    db.duplicate_row(&id);
    db.stamp(&before, CTX.now_ms, None);
    assert_eq!(db.rows.iter().map(|r| cell_text(&db, r, db.property("i").unwrap(), CTX)).collect::<Vec<_>>(), ["T-1", "T-2"]);
    let again = Database::parse(&db.encode()).unwrap();
    assert_eq!(again.rows, db.rows);
}

#[test]
fn a_form_makes_rows() {
    let mut db = Database::empty();
    let v = db.add_view(ViewType::Form);
    db.add_property("Suma", PropType::Formula);
    let qs = db.questions(db.view(&v).unwrap());
    assert_eq!(qs.len(), 3, "not what writes itself");
    let fields = db.form_fields(&v).unwrap();
    fields[0].ask = "¿Cómo se llama?".into();
    fields[0].must = true;
    fields.remove(1);
    db.view_mut(&v).unwrap().form.title = "Alta".into();
    let db2 = Database::parse(&db.encode()).unwrap();
    assert_eq!(db2, db);
    let first = db.properties[0].id.clone();
    assert_eq!(db.answer(&v, &Map::new()), Err(vec![first.clone()]));
    let id = db.answer(&v, json!({ &first: "Ana" }).as_object().unwrap()).unwrap();
    assert_eq!(db.row(&id).unwrap().values[&first], "Ana");
    db.remove_property(&db.properties[2].id.clone());
    assert_eq!(db.view(&v).unwrap().form.fields.len(), 1);
}

#[test]
fn places() {
    let p = Place::new("Valencia & más", Some((39.47, -0.376)));
    assert_eq!(p.encode(), "geo:39.47,-0.376?q=Valencia%20%26%20m%C3%A1s");
    assert_eq!(Place::parse(&p.encode()), Some(p));
    assert_eq!(Place::parse("Casa").unwrap().label(), "Casa");
    assert_eq!(Place::typed("39.47, -0.37").at, Some((39.47, -0.37)));
    assert_eq!(Place::parse(""), None);
    assert_eq!(Place::typed("120, 3").at, None);
}
