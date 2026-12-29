use serde_json::{Value, json};

use super::formula::{self, FVal};
use super::value::{self, DateTime, compare, days_from_civil, parse_date, sanitize};
use super::*;

fn ctx() -> Ctx {
    // 2026-12-13 10:30 local, UTC+1.
    let day = days_from_civil(2026, 12, 13);
    Ctx { now_ms: day * value::DAY_MS + (9 * 60 + 30) * 60_000, offset_ms: 3_600_000 }
}

fn sample() -> Database {
    let mut db = Database::empty();
    let num = db.add_property("Precio", PropType::Number);
    let done = db.add_property("Hecho", PropType::Checkbox);
    let tags = db.add_property("Etiquetas", PropType::MultiSelect);
    for (name, status, date, price, d, t) in [
        ("Papel", "Pendiente", "2026-12-01", json!(12), true, json!(["a", "b"])),
        ("Tinta", "Hecho", "2026-11-20", json!(3.5), false, json!(["b"])),
        ("Grapas", "", "", Value::Null, false, json!([])),
    ] {
        let id = db.add_row(None);
        db.set_value(&id, "p_title", json!(name));
        db.set_value(&id, "p_status", json!(status));
        db.set_value(&id, "p_date", json!(date));
        db.set_value(&id, &num, price);
        db.set_value(&id, &done, json!(d));
        db.set_value(&id, &tags, t);
    }
    db
}

fn eval<'a>(db: &'a Database, row: usize, src: &str) -> Result<FVal<'a>, String> {
    formula::evaluate(src, db, &db.rows[row], ctx(), 0)
}

// ------------------------------------------------------------------------------- the format

#[test]
fn empty_is_the_old_default() {
    let db = Database::empty();
    let names: Vec<&str> = db.properties.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Nombre", "Estado", "Fecha"]);
    assert_eq!(db.properties[1].options, ["Pendiente", "En curso", "Hecho"]);
    let views: Vec<&str> = db.views.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(views, ["Tabla", "Lista", "Tablero", "Calendario"]);
    assert_eq!(db.views[2].group_by.as_deref(), Some("p_status"));
    assert_eq!(db.views[3].calendar_date.as_deref(), Some("p_date"));
    assert_eq!(db.active_view().id, "v_table");
}

#[test]
fn encodes_like_the_old_app() {
    let db = Database::empty();
    let v: Value = serde_json::from_str(&db.encode()).unwrap();
    assert_eq!(v["v"], 6);
    assert_eq!(v["schemaVersion"], 6);
    assert_eq!(v["activeViewId"], "v_table");
    assert_eq!(v["properties"][1], json!({"id": "p_status", "name": "Estado", "type": "select", "options": ["Pendiente", "En curso", "Hecho"]}));
    assert_eq!(v["views"][0], json!({"id": "v_table", "name": "Tabla", "type": "table"}));
    assert_eq!(v["views"][2], json!({"id": "v_board", "name": "Tablero", "type": "board", "groupByPropertyId": "p_status"}));
    assert_eq!(v["rows"], json!([]));
    // Key order as Dart writes it.
    let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["v", "schemaVersion", "properties", "rows", "views", "activeViewId"]);
}

#[test]
fn round_trip_keeps_everything_including_unknown_keys() {
    let text = r#"{"v":6,"schemaVersion":6,"properties":[{"id":"p_title","name":"Nombre","type":"text","futuro":1},{"id":"p_x","name":"Estado nuevo","type":"status","options":["a",2]},{"id":"p_f","name":"F","type":"formula","formulaExpression":"upper(Nombre)"},{"id":"p_r","name":"R","type":"rollup","rollupRelationPropertyId":"p_rel","rollupTargetPropertyId":"p_title","rollupOperation":"count"},{"id":"p_rel","name":"Rel","type":"relation","relationTargetDatabaseId":"local-db","backRelationPropertyId":"x"},{"id":"p_ai","name":"IA","type":"aiGenerated","aiPrompt":"Resume {Nombre}","aiInputPropertyIds":["p_title"]}],"rows":[{"id":"r1","values":{"p_title":"Hola","p_rel":["r2"]},"color":"red"},{"id":"r2","values":{"p_title":"Adiós"}}],"views":[{"id":"v1","name":"T","type":"table","galleryColumns":4,"timelineZoom":"month","filter":{"kind":"group","logical":"or","conditions":[{"kind":"condition","propertyId":"p_title","op":"contains","value":"h"}],"groups":[{"kind":"group","logical":"and","conditions":[{"kind":"condition","propertyId":"p_title","op":"isEmpty"}]}]},"visiblePropertyIds":["p_title"],"sorts":[{"propertyId":"p_title","desc":true}],"density":"compact"},{"id":"v2","name":"Mapa","type":"map"}],"activeViewId":"v1","owner":"x"}"#;
    let db = Database::parse(text).unwrap();
    assert_eq!(db.properties[1].ty, PropType::Text);
    assert_eq!(db.properties[1].raw_type.as_deref(), Some("status"));
    assert_eq!(db.properties[1].options, ["a", "2"]);
    let out: Value = serde_json::from_str(&db.encode()).unwrap();
    let inp: Value = serde_json::from_str(text).unwrap();
    // Everything comes back, except the option written as a number (the old app makes it text).
    let mut expect = inp.clone();
    expect["properties"][1]["options"] = json!(["a", "2"]);
    assert_eq!(out, expect);
    // And it is stable.
    assert_eq!(Database::parse(&db.encode()).unwrap(), db);
}

#[test]
fn unreadable_text_is_not_a_database() {
    assert!(Database::parse("").is_none());
    assert!(Database::parse("   ").is_none());
    assert!(Database::parse("hola").is_none());
    assert!(Database::parse("[1,2]").is_none());
    assert!(Database::parse(r#"{"properties":[],"views":[{"id":"v","type":"table"}]}"#).is_none());
    assert!(Database::parse(r#"{"properties":[{"id":"p","type":"text"}],"views":[]}"#).is_none());
}

#[test]
fn migrates_old_versions_step_by_step() {
    // v1: no list view, no visible list, values not sanitised, a timeline without dates.
    let text = r#"{"v":1,"properties":[{"id":"p_title","name":"Nombre","type":"text"},{"id":"n","name":"N","type":"number"},{"id":"c","name":"C","type":"checkbox"},{"id":"d1","name":"Inicio","type":"date"},{"id":"d2","name":"Fin","type":"date"}],"rows":[{"id":"r","values":{"n":"12","c":"yes","p_title":5}}],"views":[{"id":"v_table","name":"Tabla","type":"table"},{"id":"v_t","name":"T","type":"timeline","visiblePropertyIds":["gone"]}]}"#;
    let db = Database::parse(text).unwrap();
    assert_eq!(db.schema_version, 6);
    assert_eq!(db.rows[0].values["n"], json!(12));
    assert_eq!(db.rows[0].values["c"], json!(true));
    assert_eq!(db.rows[0].values["p_title"], json!("5"));
    assert_eq!(db.views[1].ty, ViewType::List);
    assert_eq!(db.views[1].id, "v_list");
    assert_eq!(db.views[0].visible.len(), 5);
    assert_eq!(db.views[2].visible.len(), 5, "an unknown visible id falls back to all");
    assert_eq!(db.views[2].timeline_start.as_deref(), Some("d1"));
    assert_eq!(db.views[2].timeline_end.as_deref(), Some("d2"));
}

#[test]
fn legacy_flat_filters_become_a_group() {
    let text = r#"{"v":6,"schemaVersion":6,"properties":[{"id":"p","name":"N","type":"text"}],"rows":[],"views":[{"id":"v","name":"T","type":"table","filters":[{"propertyId":"p","contains":"x"}]}]}"#;
    let db = Database::parse(text).unwrap();
    let f = db.views[0].filter.as_ref().unwrap();
    assert_eq!(f.logical, Logic::And);
    assert_eq!(f.conditions[0], Condition::new("p", FilterOp::Contains, Some(json!("x"))));
    assert!(!db.encode().contains("\"filters\""));
}

#[test]
fn from_table_like_the_old_conversion() {
    let cells = vec![vec!["a".to_string(), " b ".to_string()], vec!["".into(), " ".into()], vec!["c".into()]];
    let db = Database::from_table(&cells, "pg_r");
    assert_eq!(db.properties.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Columna 1", "Columna 2"]);
    assert_eq!(db.properties[1].id, "p_c1");
    assert_eq!(db.rows.len(), 2, "the empty row is dropped");
    assert_eq!(db.rows[0].id, "pg_r_0");
    assert_eq!(db.rows[0].values["p_c1"], json!("b"));
    assert_eq!(db.rows[1].id, "pg_r_2");
    assert_eq!(db.rows[1].values["p_c1"], json!(""));
    assert_eq!(db.views.len(), 4);
}

#[test]
fn plain_text_lists_every_cell() {
    let db = sample();
    let t = db.plain_text();
    assert!(t.contains("Papel") && t.contains("Tinta") && t.contains("Grapas") && t.contains("2026-12-01") && t.contains("3.5"));
}

// ---------------------------------------------------------------------------------- values

#[test]
fn sanitize_per_type() {
    let p = |t| Property::new("x", "x", t);
    assert_eq!(sanitize(&p(PropType::Number), Some(&json!(" 12 "))), json!(12));
    assert_eq!(sanitize(&p(PropType::Number), Some(&json!("1.5"))), json!(1.5));
    assert_eq!(sanitize(&p(PropType::Number), Some(&json!("abc"))), Value::Null);
    assert_eq!(sanitize(&p(PropType::Number), None), Value::Null);
    assert_eq!(sanitize(&p(PropType::Checkbox), Some(&json!("1"))), json!(true));
    assert_eq!(sanitize(&p(PropType::Checkbox), Some(&json!("No"))), json!(false));
    assert_eq!(sanitize(&p(PropType::Checkbox), None), json!(false));
    assert_eq!(sanitize(&p(PropType::MultiSelect), Some(&json!("a"))), json!(["a"]));
    assert_eq!(sanitize(&p(PropType::MultiSelect), Some(&json!([1, "b"]))), json!(["1", "b"]));
    assert_eq!(sanitize(&p(PropType::Files), None), json!([]));
    assert_eq!(sanitize(&p(PropType::Text), Some(&json!(3))), json!("3"));
    assert_eq!(sanitize(&p(PropType::Text), Some(&json!(true))), json!("true"));
    assert_eq!(sanitize(&p(PropType::Date), None), json!(""));
    assert_eq!(sanitize(&p(PropType::AiGenerated), Some(&json!("hola"))), json!("hola"));
}

#[test]
fn dart_strings_and_display() {
    assert_eq!(value::dart_string(&json!(5.0)), "5.0");
    assert_eq!(value::dart_string(&json!(5)), "5");
    assert_eq!(value::dart_string(&json!(["a", 1])), "[a, 1]");
    assert_eq!(value::display(&json!(5.0)), "5");
    assert_eq!(value::display(&json!(0.1 + 0.2)), "0.3");
    assert_eq!(value::display(&json!(["a", "b"])), "a, b");
    assert_eq!(value::display(&Value::Null), "");
    assert_eq!(value::fmt_num(-2.5), "-2.5");
    assert_eq!(value::fmt_num(1e20), "100000000000000000000");
}

#[test]
fn dates_parse_like_dart() {
    let d = parse_date("2026-12-13").unwrap();
    assert_eq!(d.ymd(), (2026, 12, 13));
    assert_eq!(d.weekday(), 7, "13 Dec 2026 is a Sunday");
    assert_eq!(parse_date("2026-12-13T08:05:09.5").unwrap().iso(), "2026-12-13T08:05:09.500");
    assert_eq!(parse_date("2026-12-13 08:05").unwrap().iso(), "2026-12-13T08:05:00.000");
    assert_eq!(parse_date("2026-12-13T08:05:00Z").unwrap().iso(), "2026-12-13T08:05:00.000");
    assert_eq!(parse_date("2026-12-13T08:05:00+02:00").unwrap().iso(), "2026-12-13T06:05:00.000");
    for bad in ["", "2026", "2026-13-01", "13/12/2026", "2026-12-13X", "2026-1-3"] {
        assert!(parse_date(bad).is_none(), "{bad}");
    }
    assert_eq!(DateTime(days_from_civil(1969, 12, 31) * value::DAY_MS).iso_date(), "1969-12-31");
    assert_eq!(days_from_civil(2026, 13, 1), days_from_civil(2027, 1, 1));
    assert_eq!(value::iso_week(days_from_civil(2026, 12, 13)), 50);
    assert_eq!(value::iso_week(days_from_civil(2027, 1, 1)), 53);
    assert_eq!(value::pretty_date("2026-12-13"), "13 dic 2026");
}

#[test]
fn comparison_order() {
    use std::cmp::Ordering::*;
    assert_eq!(compare(&Value::Null, &json!("a")), Less);
    assert_eq!(compare(&json!(2), &json!(10)), Less);
    assert_eq!(compare(&json!("2"), &json!("10")), Greater, "text compares as text");
    assert_eq!(compare(&json!(true), &json!(false)), Greater);
    assert_eq!(compare(&json!("2026-02-01"), &json!("2026-10-01")), Less);
    assert_eq!(compare(&json!("abc"), &json!("ABD")), Less);
}

// -------------------------------------------------------------------------------- formulas

#[test]
fn formula_literals_and_properties() {
    let db = sample();
    assert_eq!(eval(&db, 0, "\"hola\""), Ok(FVal::Text("hola".into())));
    assert_eq!(eval(&db, 0, "42"), Ok(FVal::Num(42.)));
    assert_eq!(eval(&db, 0, "true"), Ok(FVal::Bool(true)));
    assert_eq!(eval(&db, 0, "Nombre"), Ok(FVal::Text("Papel".into())));
    assert_eq!(eval(&db, 0, "p_title"), Ok(FVal::Text("Papel".into())), "by id too");
    assert_eq!(eval(&db, 0, "Precio"), Ok(FVal::Num(12.)));
    assert_eq!(eval(&db, 0, ""), Ok(FVal::Empty));
}

#[test]
fn formula_text_functions() {
    let db = sample();
    let t = |s: &str| eval(&db, 0, s).map(|v| v.text());
    assert_eq!(t("concat(Nombre, \" - \", Estado)"), Ok("Papel - Pendiente".into()));
    assert_eq!(t("upper(Nombre)"), Ok("PAPEL".into()));
    assert_eq!(t("LOWER(\"ABC\")"), Ok("abc".into()), "names ignore case");
    assert_eq!(t("contains(Nombre, \"PAP\")"), Ok("true".into()));
    assert_eq!(t("length(\"añoñ\")"), Ok("4".into()));
    assert_eq!(t("trim(\"  x \")"), Ok("x".into()));
    assert_eq!(t("replace(\"a-b-c\", \"-\", \"+\")"), Ok("a+b+c".into()));
    assert_eq!(t("slice(\"abcdef\", 1, 3)"), Ok("bc".into()));
    assert_eq!(t("slice(\"abcdef\", 4)"), Ok("ef".into()));
    assert_eq!(t("slice(\"abc\", 5, 1)"), Ok("".into()));
    assert_eq!(t("concat()"), Ok("".into()));
    assert_eq!(t("concat(\"a,b\", \"(c)\")"), Ok("a,b(c)".into()), "commas and parentheses inside quotes");
    assert_eq!(t("concat(Etiquetas)"), Ok("a, b".into()));
}

#[test]
fn formula_math() {
    let db = sample();
    let n = |s: &str| eval(&db, 0, s).map(|v| v.text());
    assert_eq!(n("add(Precio, 3)"), Ok("15".into()));
    assert_eq!(n("sub(1, 3)"), Ok("-2".into()));
    assert_eq!(n("mul(\"2\", 4)"), Ok("8".into()), "text that is a number counts");
    assert_eq!(n("div(10, 4)"), Ok("2.5".into()));
    assert_eq!(n("div(1, 0)"), Err("División por cero".into()));
    assert_eq!(n("floor(2.7)"), Ok("2".into()));
    assert_eq!(n("ceil(2.1)"), Ok("3".into()));
    assert_eq!(n("round(2.456, 2)"), Ok("2.46".into()));
    assert_eq!(n("round(2.5)"), Ok("3".into()));
    assert_eq!(n("abs(-3)"), Ok("3".into()));
    assert_eq!(n("mod(-7, 3)"), Ok("2".into()), "Dart's % is never negative for a positive divisor");
    assert_eq!(n("power(2, 10)"), Ok("1024".into()));
    assert_eq!(n("add(mul(2, 3), div(9, 3))"), Ok("9".into()));
    assert_eq!(n("add(\"x\", 1)"), Ok("1".into()), "text that is not a number counts as 0");
}

#[test]
fn formula_logic() {
    let db = sample();
    let t = |row, s: &str| eval(&db, row, s).map(|v| v.text());
    assert_eq!(t(0, "if(Hecho, \"sí\", \"no\")"), Ok("sí".into()));
    assert_eq!(t(1, "if(Hecho, \"sí\", \"no\")"), Ok("no".into()));
    assert_eq!(t(0, "not(Hecho)"), Ok("false".into()));
    assert_eq!(t(0, "and(Hecho, true, 1)"), Ok("true".into()));
    assert_eq!(t(0, "or(false, 0, \"\")"), Ok("false".into()));
    assert_eq!(t(0, "or(false, \"false\", \"x\")"), Ok("true".into()));
    assert_eq!(t(2, "isEmpty(Precio)"), Ok("true".into()));
    assert_eq!(t(2, "isEmpty(Etiquetas)"), Ok("true".into()));
    assert_eq!(t(0, "isNotEmpty(Etiquetas)"), Ok("true".into()));
    assert_eq!(t(0, "if(contains(Estado, \"pend\"), add(Precio, 1), 0)"), Ok("13".into()));
}

#[test]
fn formula_dates() {
    let db = sample();
    let t = |row, s: &str| eval(&db, row, s).map(|v| v.text());
    assert_eq!(t(0, "now()"), Ok("13 dic 2026, 10:30".into()));
    assert_eq!(t(0, "date(Fecha)"), Ok("1 dic 2026".into()));
    assert_eq!(t(0, "daysBetween(Fecha, \"2026-12-13\")"), Ok("12".into()));
    assert_eq!(t(0, "daysBetween(\"2026-12-13\", Fecha)"), Ok("-12".into()));
    assert_eq!(t(0, "dateAdd(Fecha, 1, \"month\")"), Ok("1 ene 2027".into()));
    assert_eq!(t(0, "dateAdd(\"2026-01-31\", 1, \"month\")"), Ok("28 feb 2026".into()), "the last day of the month");
    assert_eq!(t(0, "dateAdd(Fecha, 2, \"week\")"), Ok("15 dic 2026".into()));
    assert_eq!(t(0, "dateAdd(Fecha, 1, \"year\")"), Ok("1 dic 2027".into()));
    assert_eq!(t(0, "dateSubtract(Fecha, 1, \"day\")"), Ok("30 nov 2026".into()));
    assert_eq!(t(0, "dateFormat(Fecha, \"DD/MM/YYYY\")"), Ok("01/12/2026".into()));
    assert_eq!(t(0, "dateFormat(Fecha)"), Ok("2026-12-01".into()));
    assert_eq!(t(0, "year(Fecha)"), Ok("2026".into()));
    assert_eq!(t(0, "month(Fecha)"), Ok("12".into()));
    assert_eq!(t(0, "day(Fecha)"), Ok("1".into()));
    assert_eq!(t(0, "weekday(Fecha)"), Ok("2".into()), "1 Dec 2026 is a Tuesday");
    // An empty date is an empty result, not a misleading 0.
    assert_eq!(t(2, "daysBetween(Fecha, now())"), Ok("".into()));
    assert_eq!(t(2, "year(Fecha)"), Ok("".into()));
    assert_eq!(t(0, "year(\"mañana\")"), Err("Fecha no válida: «mañana»".into()));
}

#[test]
fn formula_errors_are_explained() {
    let db = sample();
    let e = |s: &str| eval(&db, 0, s).unwrap_err();
    assert_eq!(e("foo(1)"), "No existe la función «foo»");
    assert_eq!(e("Precio total"), "No existe la propiedad «Precio total»");
    assert_eq!(e("upper(Nombre"), "Falta un «)» en upper(…)");
    assert_eq!(e("concat(\"a)"), "Faltan las comillas de cierre");
    assert_eq!(e("if(true, 1)"), "Uso: if(condición, sí, no)");
    assert_eq!(e("upper()"), "Uso: upper(texto)");
    assert_eq!(e("concat(a))"), "Sobra un «)»");
    assert_eq!(e("\"abc"), "Faltan las comillas de cierre");
}

#[test]
fn formulas_read_formulas_and_stop_at_cycles() {
    let mut db = sample();
    let a = db.add_property("A", PropType::Formula);
    db.property_mut(&a).unwrap().formula = Some("mul(Precio, 2)".into());
    let b = db.add_property("B", PropType::Formula);
    db.property_mut(&b).unwrap().formula = Some("add(A, 1)".into());
    let pb = db.property(&b).unwrap().clone();
    assert_eq!(resolve(&db, &db.rows[0], &pb, ctx()), Ok(json!(25)));
    db.property_mut(&a).unwrap().formula = Some("B".into());
    assert_eq!(resolve(&db, &db.rows[0], &pb, ctx()), Err("Referencia circular".into()));
    // A property whose name has parentheses.
    let c = db.add_property("Coste (EUR)", PropType::Number);
    let r0 = db.rows[0].id.clone();
    db.set_value(&r0, &c, json!(7));
    assert_eq!(eval(&db, 0, "Coste (EUR)"), Ok(FVal::Num(7.)));
    assert_eq!(eval(&db, 0, "add(Coste (EUR), 1)"), Ok(FVal::Num(8.)));
}

#[test]
fn every_function_has_usage_and_works() {
    let db = sample();
    assert!(formula::FUNCTIONS.len() >= 34);
    for (name, min, _, _) in formula::FUNCTIONS {
        let args = vec!["\"2026-12-01\""; *min].join(", ");
        let r = eval(&db, 0, &format!("{name}({args})"));
        // Those that divide by nothing, look for a property or give a name to something.
        assert!(r.is_ok() || matches!(*name, "div" | "mod" | "prop" | "let" | "lets" | "ln" | "log10" | "log2"), "{name}: {r:?}");
    }
}

#[test]
fn renaming_a_property_renames_it_in_formulas() {
    assert_eq!(rename_in_formula("concat(Nombre, \" Nombre \", Nombre)", "Nombre", "Título"), "concat(Título, \" Nombre \", Título)");
    assert_eq!(rename_in_formula("Nombre", "Nombre", "X"), "X");
    assert_eq!(rename_in_formula("upper(NombreLargo)", "Nombre", "X"), "upper(NombreLargo)");
    let mut db = sample();
    let f = db.add_property("F", PropType::Formula);
    db.property_mut(&f).unwrap().formula = Some("upper(Nombre)".into());
    assert!(db.rename_property("p_title", "Título"));
    assert_eq!(db.property(&f).unwrap().formula.as_deref(), Some("upper(Título)"));
    assert_eq!(eval(&db, 0, "upper(Título)"), Ok(FVal::Text("PAPEL".into())));
}

// --------------------------------------------------------------------------------- rollups

#[test]
fn rollups_over_relations() {
    let mut db = sample();
    let rel = db.add_property("Relacionadas", PropType::Relation);
    let roll = db.add_property("Total", PropType::Rollup);
    let price = db.properties.iter().find(|p| p.name == "Precio").unwrap().id.clone();
    let done = db.properties.iter().find(|p| p.name == "Hecho").unwrap().id.clone();
    let ids: Vec<String> = db.rows.iter().map(|r| r.id.clone()).collect();
    db.set_value(&ids[2], &rel, json!([ids[0], ids[1]]));
    let set = |db: &mut Database, op: &str, target: &str| {
        let p = db.property_mut(&roll).unwrap();
        p.rollup_relation = Some(rel.clone());
        p.rollup_target = Some(target.to_string());
        p.rollup_op = Some(op.into());
    };
    let get = |db: &Database| resolve(db, &db.rows[2], db.property(&roll).unwrap(), ctx());
    set(&mut db, "count", &price);
    assert_eq!(get(&db), Ok(json!(2)));
    set(&mut db, "sum", &price);
    assert_eq!(get(&db), Ok(json!(15.5)));
    set(&mut db, "avg", &price);
    assert_eq!(get(&db), Ok(json!(7.75)));
    set(&mut db, "min", &price);
    assert_eq!(get(&db), Ok(json!(3.5)));
    set(&mut db, "max", &price);
    assert_eq!(get(&db), Ok(json!(12)));
    set(&mut db, "percent_checked", &done);
    assert_eq!(get(&db), Ok(json!(50)));
    // A row without links.
    assert_eq!(resolve(&db, &db.rows[0], db.property(&roll).unwrap(), ctx()), Ok(json!(0)));
    set(&mut db, "max", &price);
    assert_eq!(resolve(&db, &db.rows[0], db.property(&roll).unwrap(), ctx()), Ok(Value::Null));
    // The relation shows titles.
    assert_eq!(cell_text(&db, &db.rows[2], db.property(&rel).unwrap(), ctx()), "Papel, Tinta");
    // Deleting a linked row unlinks it.
    db.delete_row(&ids[0]);
    assert_eq!(db.rows[1].values[&rel], json!([ids[1]]));
}

// -------------------------------------------------------------------------- filters, sorts

fn titles(db: &Database, rows: &[usize]) -> Vec<String> {
    rows.iter().map(|&i| db.row_title(&db.rows[i])).collect()
}

#[test]
fn filters_with_every_operator() {
    let mut db = sample();
    let price = db.properties.iter().find(|p| p.name == "Precio").unwrap().id.clone();
    let tags = db.properties.iter().find(|p| p.name == "Etiquetas").unwrap().id.clone();
    let mut check = |c: Condition, want: &[&str]| {
        let v = db.view_mut("v_table").unwrap();
        let mut g = Group::new(Logic::And);
        g.conditions.push(c.clone());
        v.filter = Some(g);
        let rows = view_rows(&db, db.view("v_table").unwrap(), ctx(), "");
        assert_eq!(titles(&db, &rows), want, "{c:?}");
    };
    check(Condition::new("p_status", FilterOp::Equals, Some(json!("Hecho"))), &["Tinta"]);
    check(Condition::new("p_status", FilterOp::NotEquals, Some(json!("Hecho"))), &["Papel", "Grapas"]);
    check(Condition::new("p_title", FilterOp::Contains, Some(json!("PA"))), &["Papel", "Grapas"]);
    check(Condition::new("p_title", FilterOp::NotContains, Some(json!("pa"))), &["Tinta"]);
    check(Condition::new(&price, FilterOp::GreaterThan, Some(json!("4"))), &["Papel"]);
    check(Condition::new(&price, FilterOp::LessThan, Some(json!(4))), &["Tinta"]);
    check(Condition::new("p_date", FilterOp::LessThan, Some(json!("2026-11-30"))), &["Tinta"]);
    check(Condition::new("p_date", FilterOp::IsEmpty, None), &["Grapas"]);
    check(Condition::new(&price, FilterOp::IsNotEmpty, None), &["Papel", "Tinta"]);
    check(Condition::new("p_status", FilterOp::InList, Some(json!(["Hecho", "Pendiente"]))), &["Papel", "Tinta"]);
    check(Condition::new(&tags, FilterOp::Contains, Some(json!("a"))), &["Papel"]);
    check(Condition::new(&tags, FilterOp::InList, Some(json!(["b"]))), &["Papel", "Tinta"]);
    check(Condition::new("gone", FilterOp::IsEmpty, None), &[]);
}

#[test]
fn nested_and_or_groups() {
    let mut db = sample();
    let price = db.properties.iter().find(|p| p.name == "Precio").unwrap().id.clone();
    // Estado = Hecho OR (Precio > 10 AND Nombre contiene "pap")
    let mut inner = Group::new(Logic::And);
    inner.conditions.push(Condition::new(&price, FilterOp::GreaterThan, Some(json!(10))));
    inner.conditions.push(Condition::new("p_title", FilterOp::Contains, Some(json!("pap"))));
    let mut root = Group::new(Logic::Or);
    root.conditions.push(Condition::new("p_status", FilterOp::Equals, Some(json!("Hecho"))));
    root.groups.push(inner);
    db.view_mut("v_table").unwrap().filter = Some(root.clone());
    assert_eq!(titles(&db, &view_rows(&db, db.view("v_table").unwrap(), ctx(), "")), ["Papel", "Tinta"]);
    root.logical = Logic::And;
    db.view_mut("v_table").unwrap().filter = Some(root);
    assert!(view_rows(&db, db.view("v_table").unwrap(), ctx(), "").is_empty());
    // An empty group lets everything through.
    db.view_mut("v_table").unwrap().filter = Some(Group::new(Logic::Or));
    assert_eq!(view_rows(&db, db.view("v_table").unwrap(), ctx(), "").len(), 3);
}

#[test]
fn several_sorts_first_one_wins() {
    let mut db = sample();
    let id = db.add_row(None);
    db.set_value(&id, "p_title", json!("Archivador"));
    db.set_value(&id, "p_status", json!("Hecho"));
    let v = db.view_mut("v_table").unwrap();
    v.sorts = vec![SortSpec::new("p_status", true), SortSpec::new("p_title", false)];
    let rows = view_rows(&db, db.view("v_table").unwrap(), ctx(), "");
    assert_eq!(titles(&db, &rows), ["Archivador", "Tinta", "Papel", "Grapas"], "by the place of the option");
    let price = db.properties.iter().find(|p| p.name == "Precio").unwrap().id.clone();
    db.view_mut("v_table").unwrap().sorts = vec![SortSpec::new(&price, true)];
    let rows = view_rows(&db, db.view("v_table").unwrap(), ctx(), "");
    assert_eq!(titles(&db, &rows)[..2], ["Papel".to_string(), "Tinta".to_string()]);
}

#[test]
fn search_box_looks_at_visible_cells() {
    let db = sample();
    let v = db.view("v_table").unwrap();
    assert_eq!(titles(&db, &view_rows(&db, v, ctx(), "tin")), ["Tinta"]);
    assert_eq!(titles(&db, &view_rows(&db, v, ctx(), "dic")), ["Papel"], "dates are searched as shown");
    assert_eq!(view_rows(&db, v, ctx(), "  ").len(), 3);
}

// ------------------------------------------------------------------------------ the views

#[test]
fn board_columns_follow_options() {
    let mut db = sample();
    let id = db.add_row(None);
    db.set_value(&id, "p_status", json!("Raro"));
    let rows: Vec<usize> = (0..db.rows.len()).collect();
    let cols = board_columns(&db, db.property("p_status").unwrap(), &rows);
    let names: Vec<(&str, usize)> = cols.iter().map(|c| (c.label.as_str(), c.rows.len())).collect();
    assert_eq!(names, [("Pendiente", 1), ("En curso", 0), ("Hecho", 1), (no_value().as_str(), 1), ("Raro", 1)]);
    assert_eq!(cols[3].key, "");
}

#[test]
fn timeline_bars_and_calendar_days() {
    let mut db = sample();
    let end = db.add_property("Fin", PropType::Date);
    let r0 = db.rows[0].id.clone();
    db.set_value(&r0, &end, json!("2026-12-05"));
    let tl = db.add_view(ViewType::Timeline);
    let v = db.view(&tl).unwrap().clone();
    assert_eq!(v.timeline_start.as_deref(), Some("p_date"));
    assert_eq!(v.timeline_end.as_deref(), Some(end.as_str()));
    let bars = timeline_bars(&db, &v, &[0, 1, 2], ctx());
    assert_eq!(bars.len(), 2);
    assert_eq!(bars[0].end - bars[0].start, 4);
    assert_eq!(bars[1].start, bars[1].end, "no end: one day");
    assert_eq!(query::row_day(&db, &db.rows[0], "p_date", ctx()), Some(days_from_civil(2026, 12, 1)));
}

#[test]
fn export_table_reads_as_text() {
    let db = sample();
    let (head, rows) = export_table(&db, ctx());
    assert_eq!(head, ["Nombre", "Estado", "Fecha", "Precio", "Hecho", "Etiquetas"]);
    assert_eq!(rows[0], ["Papel", "Pendiente", "2026-12-01", "12", "Sí", "a, b"]);
    assert_eq!(rows[2], ["Grapas", "", "", "", "No", ""]);
}

// -------------------------------------------------------------------------------- editing

#[test]
fn rows_add_duplicate_move_delete() {
    let mut db = sample();
    let ids: Vec<String> = db.rows.iter().map(|r| r.id.clone()).collect();
    let d = db.duplicate_row(&ids[0]).unwrap();
    assert_eq!(db.rows[1].id, d);
    assert_eq!(db.rows[1].values, db.rows[0].values);
    assert!(db.move_row(&ids[2], &ids[0], true));
    assert_eq!(db.rows[0].id, ids[2]);
    assert!(db.delete_row(&d));
    assert_eq!(db.rows.len(), 3);
    let after = db.add_row(Some(&ids[2]));
    assert_eq!(db.rows[1].id, after);
    assert!(db.rows[1].id.starts_with("r_"));
    // Setting a formula does nothing; setting the same value reports no change.
    assert!(!db.set_value(&ids[0], "p_title", json!("Papel")));
    assert!(db.set_value(&ids[0], "p_title", json!("Papel A4")));
}

#[test]
fn properties_add_rename_type_move_remove() {
    let mut db = sample();
    // A view that lists its properties gets the new one.
    db.view_mut("v_list").unwrap().visible = vec!["p_title".into()];
    let id = db.add_property("Precio", PropType::Number);
    assert_eq!(db.property(&id).unwrap().name, "Precio 2", "names stay unique");
    assert!(db.view("v_list").unwrap().visible.contains(&id));
    assert!(db.view("v_table").unwrap().visible.is_empty(), "\"all\" stays all");
    // Text → selection collects the values as options.
    assert!(db.set_type("p_title", PropType::Select));
    assert_eq!(db.property("p_title").unwrap().options, ["Papel", "Tinta", "Grapas"]);
    assert!(db.move_property(&id, -1));
    assert_eq!(db.properties[db.properties.len() - 2].id, id);
    assert!(!db.move_property("p_title", -1));
    // Removing forgets it everywhere.
    db.view_mut("v_board").unwrap().sorts.push(SortSpec::new("p_status", false));
    db.filter_mut("v_board").unwrap().conditions.push(Condition::new("p_status", FilterOp::IsEmpty, None));
    db.view_mut("v_board").unwrap().set_width("p_status", 300.);
    assert!(db.remove_property("p_status"));
    let b = db.view("v_board").unwrap();
    assert!(b.group_by.is_none() && b.sorts.is_empty() && b.filter.is_none() && b.column_widths.is_empty());
    assert!(db.rows.iter().all(|r| !r.values.contains_key("p_status")));
    // Never the last property.
    let mut one = Database::empty();
    one.remove_property("p_status");
    one.remove_property("p_date");
    assert!(!one.remove_property("p_title"));
}

#[test]
fn options_rename_and_remove_in_rows() {
    let mut db = sample();
    assert!(db.rename_option("p_status", "Hecho", "Terminado"));
    assert_eq!(db.rows[1].values["p_status"], json!("Terminado"));
    assert!(!db.rename_option("p_status", "Terminado", "Pendiente"), "no duplicates");
    assert!(db.remove_option("p_status", "Terminado"));
    assert_eq!(db.rows[1].values["p_status"], json!(""));
    assert!(db.add_option("p_status", "Bloqueado"));
    assert!(!db.add_option("p_status", "Bloqueado"));
    assert!(db.move_option("p_status", "Bloqueado", -1));
    assert_eq!(db.property("p_status").unwrap().options, ["Pendiente", "Bloqueado", "En curso"]);
    let tags = db.properties.iter().find(|p| p.name == "Etiquetas").unwrap().id.clone();
    db.property_mut(&tags).unwrap().options = vec!["a".into(), "b".into()];
    assert!(db.remove_option(&tags, "b"));
    assert_eq!(db.rows[0].values[&tags], json!(["a"]));
}

#[test]
fn views_add_rename_duplicate_delete_retype() {
    let mut db = sample();
    let g = db.add_view(ViewType::Gallery);
    assert_eq!(db.active_view().id, g);
    assert_eq!(db.view(&g).unwrap().name, "Galería");
    let b = db.add_view(ViewType::Board);
    assert_eq!(db.view(&b).unwrap().name, "Tablero 2");
    assert_eq!(db.view(&b).unwrap().group_by.as_deref(), Some("p_status"));
    assert!(db.rename_view(&b, "Tabla"));
    assert_eq!(db.view(&b).unwrap().name, "Tabla 2");
    let d = db.duplicate_view(&b).unwrap();
    assert_eq!(db.view(&d).unwrap().name, "Tabla 2 (copia)");
    assert!(db.set_view_type("v_table", ViewType::Calendar));
    assert_eq!(db.view("v_table").unwrap().calendar_date.as_deref(), Some("p_date"));
    assert!(db.delete_view(&d));
    assert_eq!(db.active_view().id, b);
    while db.views.len() > 1 {
        let id = db.views[0].id.clone();
        assert!(db.delete_view(&id));
    }
    assert!(!db.delete_view(&db.views[0].id.clone()));
    assert!(db.move_view(&db.views[0].id.clone(), 1) == false);
}

#[test]
fn visibility_widths_lock_and_sorts() {
    let mut db = sample();
    assert!(db.set_visible("v_table", "p_date", false));
    assert!(!db.visible_properties(db.view("v_table").unwrap()).iter().any(|p| p.id == "p_date"));
    assert!(db.set_visible("v_table", "p_date", true));
    assert!(db.view("v_table").unwrap().visible.is_empty(), "everything listed is \"all\" again");
    let v = db.view_mut("v_table").unwrap();
    v.set_width("p_title", 20.);
    assert_eq!(v.width_of("p_title"), Some(MIN_COL_W));
    v.locked = true;
    assert!(db.add_sort("v_table"));
    assert!(db.add_sort("v_table"));
    assert_eq!(db.view("v_table").unwrap().sorts[1].property_id, "p_status");
    let back = Database::parse(&db.encode()).unwrap();
    assert!(back.view("v_table").unwrap().locked);
    assert_eq!(back.view("v_table").unwrap().width_of("p_title"), Some(MIN_COL_W));
    assert_eq!(back, db);
}

#[test]
fn dart_written_data_reads() {
    // What the old app writes after a few edits (number as 12, double as 3.5, checkbox true).
    let text = r#"{"v":6,"schemaVersion":6,"properties":[{"id":"p_title","name":"Nombre","type":"text"},{"id":"p_status","name":"Estado","type":"select","options":["Pendiente","En curso","Hecho"]},{"id":"p_date","name":"Fecha","type":"date"},{"id":"p_1","name":"Coste","type":"number"},{"id":"p_2","name":"Total","type":"formula","formulaExpression":"mul(Coste, 2)"}],"rows":[{"id":"r_1","values":{"p_title":"Uno","p_status":"Hecho","p_date":"2026-01-05","p_1":12}},{"id":"r_2","values":{"p_1":3.5}}],"views":[{"id":"v_table","name":"Tabla","type":"table"},{"id":"v_list","name":"Lista","type":"list"},{"id":"v_board","name":"Tablero","type":"board","groupByPropertyId":"p_status"},{"id":"v_calendar","name":"Calendario","type":"calendar","calendarDatePropertyId":"p_date"}],"activeViewId":"v_board"}"#;
    let db = Database::parse(text).unwrap();
    assert_eq!(db.active_view().ty, ViewType::Board);
    let total = db.property("p_2").unwrap();
    assert_eq!(cell_text(&db, &db.rows[0], total, ctx()), "24");
    assert_eq!(cell_text(&db, &db.rows[1], total, ctx()), "7");
    assert_eq!(cell_text(&db, &db.rows[0], db.property("p_date").unwrap(), ctx()), "5 ene 2026");
    assert_eq!(db.encode(), serde_json::to_string(&serde_json::from_str::<Value>(text).unwrap()).unwrap());
}

#[test]
fn shifting_dates_keeps_the_time() {
    assert_eq!(shift_date("2026-12-30", 3).as_deref(), Some("2027-01-02"));
    assert_eq!(shift_date("2026-03-01T09:30:00.000", -1).as_deref(), Some("2026-02-28T09:30:00.000"));
    assert_eq!(shift_date("mañana", 1), None);
}

fn timeline_db() -> (Database, String) {
    let mut db = Database::empty();
    let end = db.add_property("Fin", PropType::Date);
    let mut v = View::new("v_tl", "Plan", ViewType::Timeline);
    v.timeline_start = Some("p_date".into());
    v.timeline_end = Some(end.clone());
    db.views.push(v);
    let r = db.add_row(None);
    db.set_value(&r, "p_date", Value::String("2026-12-10".into()));
    db.set_value(&r, &end, Value::String("2026-12-12".into()));
    (db, r)
}

#[test]
fn dragging_a_bar_moves_and_resizes_it() {
    let (mut db, r) = timeline_db();
    let end = db.view("v_tl").unwrap().timeline_end.clone().unwrap();
    let get = |db: &Database, p: &str| db.row(&r).unwrap().values.get(p).and_then(Value::as_str).unwrap_or("").to_string();
    assert!(db.drag_bar("v_tl", &r, BarDrag::Move, 5));
    assert_eq!((get(&db, "p_date"), get(&db, &end)), ("2026-12-15".into(), "2026-12-17".into()));
    // The start never passes the end, nor the end the start.
    assert!(db.drag_bar("v_tl", &r, BarDrag::Start, 10));
    assert_eq!(get(&db, "p_date"), "2026-12-17");
    assert!(db.drag_bar("v_tl", &r, BarDrag::End, 4));
    assert!(!db.drag_bar("v_tl", &r, BarDrag::End, 0));
    assert_eq!(get(&db, &end), "2026-12-21");
    assert!(db.drag_bar("v_tl", &r, BarDrag::End, -30));
    assert_eq!(get(&db, &end), "2026-12-17");
    // A row without an end grows one from its start.
    db.set_value(&r, &end, Value::String(String::new()));
    assert!(db.drag_bar("v_tl", &r, BarDrag::End, 2));
    assert_eq!(get(&db, &end), "2026-12-19");
    // Formulas are not dragged.
    db.set_type(&end, PropType::Formula);
    assert_eq!(db.timeline_draggable(db.view("v_tl").unwrap()), (true, false));
    assert!(!db.drag_bar("v_tl", &r, BarDrag::End, 2));
}

#[test]
fn a_title_that_links_to_its_page_reads_as_text() {
    let mut db = Database::empty();
    let r = db.add_row(None);
    db.set_value(&r, "p_title", Value::String("[Plan \\[v2\\]](folio://open/abc%2D1)".into()));
    let row = db.row(&r).unwrap();
    assert_eq!(db.row_title(row), "Plan [v2]");
    assert_eq!(db.row_page(row).as_deref(), Some("abc-1"));
    assert_eq!(page_of_uri("https://x"), None);
}

#[test]
fn a_new_row_gets_the_link_its_view_asks_for() {
    let mut db = Database::empty();
    db.properties = vec![Property::new("p_project", "Proyecto", PropType::Text), Property::new("p_name", "Nombre", PropType::Text)];
    let mut v = View::new("v", "Tareas", ViewType::Table);
    let mut g = Group::new(Logic::And);
    let link = json!("[Obra](folio://open/p1)");
    g.conditions.push(Condition::new("p_project", FilterOp::Contains, Some(link.clone())));
    g.conditions.push(Condition::new("p_name", FilterOp::Contains, Some(json!("algo"))));
    v.filter = Some(g);
    assert_eq!(db.defaults(&v), [("p_project".to_string(), link)]);
}
