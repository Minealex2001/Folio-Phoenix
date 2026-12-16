//! The second set of Quill's tools against a real (temporary) notebook: moving blocks, block kinds, the page
//! header, restoring from the trash and from the history, the calendar, and the reads that go with them.
//! Synthetic data only.

use folio_core::Block;
use folio_core::calendar::date::days_from_civil;
use folio_core::calendar::{ItemData, OwnEvent, Source, Wall, When};
use folio_llm::{CancelToken, ToolCall};
use folio_quill::actions::{self, Applied, BlockChangeKind, Plan, PlanCtx, Preview, Undo, UndoCtx, UndoOutcome};
use folio_quill::read_tools::{ReadCtx, run_read};
use folio_quill::tools::{self, AccentChoice, Action, AppearanceChange, ThemeChoice, TitleFontChoice};
use folio_store::{SnapshotReason, Store, StoreOptions};
use serde_json::{Map, Value, json};

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::create(dir.path().join("n.folio"), StoreOptions::default()).unwrap();
    (dir, s)
}

fn blk(kind: &str, text: &str) -> Block {
    Block { id: String::new(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: Map::new() }
}

fn page(s: &mut Store, parent: Option<&str>, title: &str, blocks: &[Block]) -> (String, Vec<String>) {
    let p = s.create_page(parent, title).unwrap();
    let first = format!("{}_b0", p.id);
    let mut ids = vec![first.clone()];
    if let Some(b0) = blocks.first() {
        s.update_block_fields(
            &p.id,
            &first,
            &folio_store::BlockPatch { text: Some(b0.text.clone()), kind: Some(b0.kind.clone()), depth: None, checked: Some(b0.checked), extra: Some(b0.extra.clone()) },
        )
        .unwrap();
    }
    let mut prev = first;
    for b in blocks.iter().skip(1) {
        let r = s.insert_block(&p.id, Some(&prev), None, b).unwrap();
        prev = r.id.clone();
        ids.push(r.id);
    }
    (p.id, ids)
}

fn call(name: &str, args: Value) -> ToolCall {
    ToolCall { id: "c1".into(), name: name.into(), raw: args.to_string(), arguments: args, valid_json: true }
}

fn ctx() -> PlanCtx {
    PlanCtx { appearance: AppearanceChange { theme: Some(ThemeChoice::Dark), accent: Some(AccentChoice::Green), title_font: Some(TitleFontChoice::Serif) } }
}

fn uctx(a: &Applied) -> UndoCtx {
    UndoCtx { snapshot_id: a.snapshot_id, appearance: ctx().appearance }
}

fn texts(s: &Store, page: &str) -> Vec<String> {
    s.load_blocks(page).unwrap().iter().map(|b| format!("{}:{}", b.kind, b.text)).collect()
}

fn plan_apply(s: &mut Store, name: &str, args: Value) -> (Plan, Applied) {
    let p = actions::plan(s, &call(name, args), &ctx()).unwrap_or_else(|e| panic!("{name}: {e}"));
    let a = actions::apply(s, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(Undo::from_json(&a.undo.to_json()).as_ref(), Some(&a.undo));
    (p, a)
}

fn plan_err(s: &Store, name: &str, args: Value) -> String {
    actions::plan(s, &call(name, args), &ctx()).err().unwrap_or_else(|| panic!("{name} should refuse"))
}

fn done(o: UndoOutcome) {
    assert!(matches!(o, UndoOutcome::Done { .. }), "{o:?}");
}

fn conflict(o: UndoOutcome) {
    assert!(matches!(o, UndoOutcome::Conflict { .. }), "{o:?}");
}

fn read(s: &Store, name: &str, args: Value) -> folio_quill::agent::ToolOutcome {
    let cancel = CancelToken::new();
    let c = ReadCtx::new(days_from_civil(2026, 12, 14), &cancel);
    run_read(s, &call(name, args), &c)
}

// ------------------------------------------------------------------ blocks

#[test]
fn move_blocks_apply_undo_redo_and_conflict() {
    let (_d, mut s) = store();
    let (p, ids) = page(&mut s, None, "Orden", &[blk("paragraph", "A"), blk("paragraph", "B"), blk("paragraph", "C"), blk("paragraph", "D")]);
    let (plan, a) = plan_apply(&mut s, tools::T_MOVER_BLOQUES, json!({"bloques": [ids[2]], "despues_de": "principio"}));
    assert_eq!(plan.action, Action::EditPage);
    assert_eq!(plan.summary, "Mover 1 bloque al principio de «Orden»");
    match &plan.preview {
        Preview::Blocks { changes, .. } => {
            assert_eq!(changes.len(), 1);
            assert_eq!(changes[0].change, BlockChangeKind::Changed);
            assert_eq!(changes[0].after.as_deref(), Some("Al principio: C"));
        }
        o => panic!("{o:?}"),
    }
    assert_eq!(texts(&s, &p), ["paragraph:C", "paragraph:A", "paragraph:B", "paragraph:D"]);
    assert_eq!(s.snapshot_info(a.snapshot_id.unwrap()).unwrap().unwrap().reason, SnapshotReason::Quill);
    done(actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap());
    assert_eq!(texts(&s, &p), ["paragraph:A", "paragraph:B", "paragraph:C", "paragraph:D"]);
    done(actions::redo(&mut s, &a.undo, &uctx(&a)).unwrap());
    assert_eq!(texts(&s, &p), ["paragraph:C", "paragraph:A", "paragraph:B", "paragraph:D"]);

    // several blocks after another one, in the order given
    let (_, b) = plan_apply(&mut s, tools::T_MOVER_BLOQUES, json!({"bloques": [ids[0], ids[1]], "despues_de": ids[3]}));
    assert_eq!(texts(&s, &p), ["paragraph:C", "paragraph:D", "paragraph:A", "paragraph:B"]);
    done(actions::undo(&mut s, &b.undo, &uctx(&b)).unwrap());
    assert_eq!(texts(&s, &p), ["paragraph:C", "paragraph:A", "paragraph:B", "paragraph:D"]);
    done(actions::redo(&mut s, &b.undo, &uctx(&b)).unwrap());

    // the user moves one of them afterwards: undo refuses and changes nothing
    s.move_block(&p, &ids[0], None, Some(&ids[2])).unwrap();
    let before = texts(&s, &p);
    conflict(actions::undo(&mut s, &b.undo, &uctx(&b)).unwrap());
    assert_eq!(texts(&s, &p), before);

    assert!(plan_err(&s, tools::T_MOVER_BLOQUES, json!({"bloques": [ids[0]], "despues_de": ids[0]})).contains("no puede ser uno de los bloques"));
    assert!(plan_err(&s, tools::T_MOVER_BLOQUES, json!({"bloques": [], "despues_de": "final"})).contains("bloques"));
    assert!(plan_err(&s, tools::T_MOVER_BLOQUES, json!({"bloques": [ids[0]], "despues_de": "arriba"})).contains("despues_de"));
}

#[test]
fn block_kind_changes_and_undoes() {
    let (_d, mut s) = store();
    let (p, ids) = page(&mut s, None, "Tipos", &[blk("paragraph", "Objetivos"), blk("paragraph", "Llamar")]);
    let (plan, a) = plan_apply(&mut s, tools::T_CAMBIAR_TIPO_BLOQUE, json!({"bloque": ids[0], "tipo": "titulo1"}));
    assert_eq!(plan.action, Action::EditPage);
    match &plan.preview {
        Preview::Blocks { changes, .. } => assert!(changes[0].after.as_deref().is_some_and(|a| a.ends_with("· Objetivos") && a != changes[0].before.as_deref().unwrap_or("")), "{changes:?}"),
        o => panic!("{o:?}"),
    }
    assert_eq!(texts(&s, &p)[0], "h1:Objetivos");
    done(actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap());
    assert_eq!(texts(&s, &p)[0], "paragraph:Objetivos");
    done(actions::redo(&mut s, &a.undo, &uctx(&a)).unwrap());
    assert_eq!(texts(&s, &p)[0], "h1:Objetivos");

    // a checkbox starts unchecked
    plan_apply(&mut s, tools::T_CAMBIAR_TIPO_BLOQUE, json!({"bloque": ids[1], "tipo": "casilla"}));
    let b = s.load_blocks(&p).unwrap().into_iter().nth(1).unwrap();
    assert_eq!((b.kind.as_str(), b.checked), ("todo", Some(false)));

    assert!(plan_err(&s, tools::T_CAMBIAR_TIPO_BLOQUE, json!({"bloque": ids[0], "tipo": "titulo1"})).contains("ya es"));
    assert!(plan_err(&s, tools::T_CAMBIAR_TIPO_BLOQUE, json!({"bloque": ids[0], "tipo": "tabla"})).contains("Tipo desconocido"));
}

// ------------------------------------------------------------------ pages

#[test]
fn restore_page_from_the_trash() {
    let (_d, mut s) = store();
    let (parent, _) = page(&mut s, None, "Proyecto", &[]);
    let (child, _) = page(&mut s, Some(&parent), "Tareas del proyecto", &[]);
    s.trash_page(&parent).unwrap();

    let r = read(&s, tools::T_LISTAR_PAPELERA, json!({}));
    assert!(r.ok && r.content.contains(&format!("Proyecto (id: {parent})")) && r.content.contains("con 1 subpágina"), "{}", r.content);
    assert!(!r.content.contains("Tareas del proyecto (id:"), "only what was trashed by itself");

    // a page that went with its parent: restore the parent
    assert!(plan_err(&s, tools::T_RESTAURAR_PAGINA, json!({"pagina": child})).contains("Proyecto"));

    let (plan, a) = plan_apply(&mut s, tools::T_RESTAURAR_PAGINA, json!({"pagina": parent}));
    assert_eq!(plan.action, Action::Trash);
    assert!(matches!(&plan.preview, Preview::Move { from, .. } if from == &vec!["Papelera".to_string()]));
    assert!(a.tree_changed);
    assert!(!s.quill_page_info(&child).unwrap().unwrap().trashed);
    done(actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap());
    assert!(s.quill_page_info(&parent).unwrap().unwrap().trashed);
    done(actions::redo(&mut s, &a.undo, &uctx(&a)).unwrap());
    assert!(!s.quill_page_info(&parent).unwrap().unwrap().trashed);
    assert!(plan_err(&s, tools::T_RESTAURAR_PAGINA, json!({"pagina": parent})).contains("no está en la papelera"));
    assert!(read(&s, tools::T_LISTAR_PAPELERA, json!({})).content.contains("vacía"));
}

#[test]
fn page_header_fields() {
    let (_d, mut s) = store();
    let (p, _) = page(&mut s, None, "Viaje", &[]);
    let (plan, a) = plan_apply(&mut s, tools::T_CAMBIAR_PROPIEDADES, json!({"pagina": "Viaje", "descripcion": "Lisboa en marzo", "anadir_etiquetas": ["viajes", "2027"], "ancho_completo": true}));
    assert_eq!(plan.action, Action::OrganizePages);
    match &plan.preview {
        Preview::Icon { after: Some(after), .. } => assert!(after.contains("Descripción: Lisboa en marzo") && after.contains("Etiquetas: viajes, 2027"), "{after}"),
        o => panic!("{o:?}"),
    }
    let extra = s.page_meta(&p).unwrap().unwrap().extra;
    assert_eq!(extra.get("description"), Some(&json!("Lisboa en marzo")));
    assert_eq!(extra.get("tags"), Some(&json!(["viajes", "2027"])));
    assert_eq!(extra.get("fullWidth"), Some(&json!(true)));

    done(actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap());
    let extra = s.page_meta(&p).unwrap().unwrap().extra;
    assert!(extra.get("description").is_none() && extra.get("tags").is_none() && extra.get("fullWidth").is_none(), "{extra:?}");
    done(actions::redo(&mut s, &a.undo, &uctx(&a)).unwrap());

    // removing a tag (any case) and nothing to do
    plan_apply(&mut s, tools::T_CAMBIAR_PROPIEDADES, json!({"pagina": p, "quitar_etiquetas": ["VIAJES"]}));
    assert_eq!(s.page_meta(&p).unwrap().unwrap().extra.get("tags"), Some(&json!(["2027"])));
    assert!(plan_err(&s, tools::T_CAMBIAR_PROPIEDADES, json!({"pagina": p, "descripcion": "Lisboa en marzo"})).contains("ya está así"));
    assert!(plan_err(&s, tools::T_CAMBIAR_PROPIEDADES, json!({"pagina": p})).contains("No has dicho"));
    assert!(plan_err(&s, tools::T_CAMBIAR_PROPIEDADES, json!({"pagina": p, "propiedades": [{"nombre": "Estado", "valor": "Hecho"}]})).contains("no tiene"));

    // the user edits the description afterwards: undo refuses
    s.set_page_field(&p, "description", Some(json!("Oporto"))).unwrap();
    conflict(actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap());
    assert_eq!(s.page_meta(&p).unwrap().unwrap().extra.get("description"), Some(&json!("Oporto")));
}

#[test]
fn restore_a_version_and_read_the_history() {
    let (_d, mut s) = store();
    let (p, ids) = page(&mut s, None, "Acta", &[blk("paragraph", "Versión uno")]);
    let v = s.create_snapshot(&p, SnapshotReason::Manual, Some("Antes de revisar")).unwrap();
    s.update_block_text(&p, &ids[0], "Versión dos").unwrap();

    let r = read(&s, tools::T_HISTORIAL_PAGINA, json!({"pagina": "Acta"}));
    assert!(r.ok && r.content.contains(&format!("versión {}", v.id)) && r.content.contains("guardada a mano") && r.content.contains("«Antes de revisar»"), "{}", r.content);

    let (plan, a) = plan_apply(&mut s, tools::T_RESTAURAR_VERSION, json!({"version": v.id}));
    assert_eq!(plan.action, Action::EditPage);
    match &plan.preview {
        Preview::Blocks { changes, .. } => {
            assert!(changes.iter().any(|c| c.before.as_deref() == Some("Versión dos") && c.after.as_deref() == Some("Versión uno")), "{changes:?}");
        }
        o => panic!("{o:?}"),
    }
    assert_eq!(texts(&s, &p), ["paragraph:Versión uno"]);
    done(actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap());
    assert_eq!(texts(&s, &p), ["paragraph:Versión dos"]);
    done(actions::redo(&mut s, &a.undo, &uctx(&a)).unwrap());
    assert_eq!(texts(&s, &p), ["paragraph:Versión uno"]);

    // edited since: undo refuses
    let id = s.load_blocks(&p).unwrap()[0].id.clone();
    s.update_block_text(&p, &id, "Versión tres").unwrap();
    conflict(actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap());
    assert_eq!(texts(&s, &p), ["paragraph:Versión tres"]);
    assert!(plan_err(&s, tools::T_RESTAURAR_VERSION, json!({"version": 99999})).len() > 3);
}

#[test]
fn links_and_calendars_reads_and_hidden_pages() {
    let (_d, mut s) = store();
    let (a, _) = page(&mut s, None, "Índice", &[]);
    let (b, _) = page(&mut s, None, "Ideas", &[]);
    let a_link = format!("Mira [@Ideas](folio://open/{b})");
    let first = s.load_blocks(&a).unwrap()[0].id.clone();
    s.update_block_text(&a, &first, &a_link).unwrap();

    let r = read(&s, tools::T_ENLACES_PAGINA, json!({"pagina": b}));
    assert!(r.ok && r.content.contains(&format!("Índice (id: {a})")), "{}", r.content);
    let r = read(&s, tools::T_ENLACES_PAGINA, json!({"pagina": a}));
    assert!(r.content.contains(&format!("Ideas (id: {b})")), "{}", r.content);
    assert!(!r.content.contains("Mira"), "no block text");

    s.cal_ensure_defaults().unwrap();
    s.cal_put_source(&Source {
        id: "src1".into(),
        provider: "caldav".into(),
        name: "Equipo".into(),
        config: json!({}),
        color: "info".into(),
        visible: true,
        interval_min: 0,
        last_attempt_ms: None,
        last_ok_ms: None,
        last_error: None,
        sort: 0,
    })
    .unwrap();
    let r = read(&s, tools::T_LISTAR_CALENDARIOS, json!({}));
    assert!(r.content.contains("Trabajo (id: cal_trabajo)") && r.content.contains("Equipo (id: src1) · cuenta CalDAV"), "{}", r.content);

    // an MCP client limited to some pages reads neither the links nor the history of others
    let cancel = CancelToken::new();
    let allowed = a.clone();
    let f = move |p: &str| p == allowed;
    let mut c = ReadCtx::new(0, &cancel);
    c.can_read = Some(&f);
    assert!(!run_read(&s, &call(tools::T_ENLACES_PAGINA, json!({"pagina": b})), &c).ok);
    assert!(!run_read(&s, &call(tools::T_HISTORIAL_PAGINA, json!({"pagina": b})), &c).ok);
    assert!(run_read(&s, &call(tools::T_HISTORIAL_PAGINA, json!({"pagina": a})), &c).ok);
    assert_eq!(folio_quill::read_tools::pages_targeted(&s, &call(tools::T_HISTORIAL_PAGINA, json!({"pagina": "Ideas"}))), vec![b]);
}

// ------------------------------------------------------------------ calendar

#[test]
fn events_create_edit_delete_with_undo() {
    let (_d, mut s) = store();
    s.cal_ensure_defaults().unwrap();
    let (plan, a) = plan_apply(&mut s, tools::T_CREAR_EVENTO, json!({"titulo": "Dentista", "fecha": "2026-12-16", "hora_inicio": "09:00", "hora_fin": "10:30", "calendario": "trabajo", "lugar": "Centro"}));
    assert_eq!(plan.action, Action::Calendar);
    assert_eq!(plan.summary, "Crear el evento «Dentista» en «Trabajo»");
    assert!(a.page_id.is_none() && !a.tree_changed);
    let v: Value = serde_json::from_str(&a.for_model).unwrap();
    let id = v["eventos"][0].as_str().unwrap().to_string();
    let ev = s.cal_get_event(&id).unwrap().unwrap();
    let day = days_from_civil(2026, 12, 16);
    assert_eq!(ev.calendar_id, "cal_trabajo");
    assert_eq!(ev.data.start, When::Floating(Wall::new(day, 9 * 60)));
    assert_eq!(ev.data.end, Some(When::Floating(Wall::new(day, 10 * 60 + 30))));
    assert_eq!(ev.data.location.trim(), "Centro");
    done(actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap());
    assert!(s.cal_get_event(&id).unwrap().is_none());
    done(actions::redo(&mut s, &a.undo, &uctx(&a)).unwrap());
    assert!(s.cal_get_event(&id).unwrap().is_some());

    // edit: the title and the hour (the length stays)
    let (_, e) = plan_apply(&mut s, tools::T_EDITAR_EVENTO, json!({"evento": id, "titulo": "Dentista (revisión)", "hora_inicio": "11:00"}));
    let ev = s.cal_get_event(&id).unwrap().unwrap();
    assert_eq!(ev.data.title, "Dentista (revisión)");
    assert_eq!(ev.data.start, When::Floating(Wall::new(day, 11 * 60)));
    done(actions::undo(&mut s, &e.undo, &uctx(&e)).unwrap());
    assert_eq!(s.cal_get_event(&id).unwrap().unwrap().data.title, "Dentista");
    done(actions::redo(&mut s, &e.undo, &uctx(&e)).unwrap());

    // the user changes it afterwards: undo refuses
    let mut mine = s.cal_get_event(&id).unwrap().unwrap();
    mine.data.title = "Otra cosa".into();
    s.cal_put_event(&mine).unwrap();
    conflict(actions::undo(&mut s, &e.undo, &uctx(&e)).unwrap());
    assert_eq!(s.cal_get_event(&id).unwrap().unwrap().data.title, "Otra cosa");

    // delete, and undo brings it back as it was
    let (plan, d) = plan_apply(&mut s, tools::T_BORRAR_EVENTO, json!({"evento": id}));
    assert!(matches!(&plan.preview, Preview::Icon { after: Some(x), .. } if x == "Borrado"));
    assert!(s.cal_get_event(&id).unwrap().is_none());
    done(actions::undo(&mut s, &d.undo, &uctx(&d)).unwrap());
    assert_eq!(s.cal_get_event(&id).unwrap(), Some(mine));

    // all-day event over several days
    let (_, a2) = plan_apply(&mut s, tools::T_CREAR_EVENTO, json!({"titulo": "Congreso", "fecha": "2026-12-20", "fecha_fin": "2026-12-22"}));
    let v: Value = serde_json::from_str(&a2.for_model).unwrap();
    let ev = s.cal_get_event(v["eventos"][0].as_str().unwrap()).unwrap().unwrap();
    assert_eq!(ev.data.start, When::Date(days_from_civil(2026, 12, 20)));
    assert_eq!(ev.calendar_id, "cal_personal", "the first visible calendar by default");

    assert!(plan_err(&s, tools::T_CREAR_EVENTO, json!({"fecha": "2026-12-16"})).contains("titulo"));
    assert!(plan_err(&s, tools::T_CREAR_EVENTO, json!({"titulo": "x", "fecha": "2026-12-16", "hora_inicio": "10:00", "hora_fin": "09:00"})).contains("después"));
    assert!(plan_err(&s, tools::T_CREAR_EVENTO, json!({"titulo": "x", "fecha": "mañana"})).contains("AAAA-MM-DD"));
    assert!(plan_err(&s, tools::T_EDITAR_EVENTO, json!({"evento": "no-existe", "titulo": "x"})).contains("No existe"));
}

#[test]
fn recurring_events_need_a_scope() {
    let (_d, mut s) = store();
    s.cal_ensure_defaults().unwrap();
    let day = days_from_civil(2026, 12, 16);
    let mut data = ItemData::new("Reunión semanal", When::Floating(Wall::new(day, 9 * 60)), Some(When::Floating(Wall::new(day, 10 * 60))));
    data.rrule = Some("FREQ=WEEKLY".into());
    let ev = OwnEvent { id: "ev_semana".into(), calendar_id: "cal_trabajo".into(), data };
    s.cal_put_event(&ev).unwrap();

    assert!(plan_err(&s, tools::T_EDITAR_EVENTO, json!({"evento": ev.id, "titulo": "x"})).contains("alcance"));
    assert!(plan_err(&s, tools::T_BORRAR_EVENTO, json!({"evento": ev.id, "alcance": "solo_esta"})).contains("repeticion"));
    assert!(plan_err(&s, tools::T_BORRAR_EVENTO, json!({"evento": ev.id, "alcance": "solo_esta", "repeticion": "2026-12-24"})).contains("no se repite"));

    // only one occurrence: the series stays, without that day
    let (plan, d) = plan_apply(&mut s, tools::T_BORRAR_EVENTO, json!({"evento": ev.id, "alcance": "solo_esta", "repeticion": "2026-12-23"}));
    assert!(plan.summary.ends_with("(solo esa vez)"), "{}", plan.summary);
    let now = s.cal_get_event(&ev.id).unwrap().expect("the series is still there");
    assert_ne!(now, ev);
    done(actions::undo(&mut s, &d.undo, &uctx(&d)).unwrap());
    assert_eq!(s.cal_get_event(&ev.id).unwrap(), Some(ev.clone()));

    // the whole series
    let (_, e) = plan_apply(&mut s, tools::T_EDITAR_EVENTO, json!({"evento": ev.id, "alcance": "serie", "titulo": "Reunión del equipo"}));
    assert_eq!(s.cal_get_event(&ev.id).unwrap().unwrap().data.title, "Reunión del equipo");
    done(actions::undo(&mut s, &e.undo, &uctx(&e)).unwrap());
    assert_eq!(s.cal_get_event(&ev.id).unwrap(), Some(ev));

    // created repeating
    let (_, c) = plan_apply(&mut s, tools::T_CREAR_EVENTO, json!({"titulo": "Gimnasio", "fecha": "2026-12-14", "hora_inicio": "19:00", "repetir": "laborables"}));
    let v: Value = serde_json::from_str(&c.for_model).unwrap();
    assert!(s.cal_get_event(v["eventos"][0].as_str().unwrap()).unwrap().unwrap().data.rrule.is_some());
}

#[test]
fn account_calendars_are_refused() {
    let (_d, mut s) = store();
    s.cal_ensure_defaults().unwrap();
    s.cal_put_source(&Source {
        id: "src1".into(),
        provider: "caldav".into(),
        name: "Equipo".into(),
        config: json!({}),
        color: "info".into(),
        visible: true,
        interval_min: 0,
        last_attempt_ms: None,
        last_ok_ms: None,
        last_error: None,
        sort: 0,
    })
    .unwrap();
    let e = plan_err(&s, tools::T_CREAR_EVENTO, json!({"titulo": "x", "fecha": "2026-12-16", "calendario": "Equipo"}));
    assert!(e.contains("cuenta"), "{e}");
    let e = plan_err(&s, tools::T_CREAR_EVENTO, json!({"titulo": "x", "fecha": "2026-12-16", "calendario": "No existe"}));
    assert!(e.contains("listar_calendarios"), "{e}");
}
