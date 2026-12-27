//! Quill's change tools and read tools against a real (temporary) notebook: plan → apply → undo → redo for every
//! change tool, conflicts, history snapshots, the trash. Synthetic data only.

use folio_core::Block;
use folio_core::calendar::date::days_from_civil;
use folio_core::calendar::{ItemData, OwnEvent, Wall, When};
use folio_llm::{CancelToken, ToolCall};
use folio_quill::actions::{self, Applied, BlockChangeKind, Plan, PlanCtx, Preview, Undo, UndoCtx, UndoOutcome};
use folio_quill::read_tools::{ReadCtx, run_read};
use folio_quill::tools::{self, AccentChoice, Action, AppearanceChange, ThemeChoice, TitleFontChoice};
use folio_quill::SourceKind;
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

/// A page with these blocks; returns (page id, block ids).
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
    // the stored form round-trips
    assert_eq!(Undo::from_json(&a.undo.to_json()).as_ref(), Some(&a.undo));
    (p, a)
}

fn assert_quill_snapshot(s: &Store, a: &Applied, page: &str) {
    let id = a.snapshot_id.expect("snapshot taken");
    let info = s.snapshot_info(id).unwrap().unwrap();
    assert_eq!(info.page_id, page);
    assert_eq!(info.reason, SnapshotReason::Quill);
    assert_eq!(info.label.as_deref(), Some(format!("Quill: {}", a.summary).as_str()));
}

#[test]
fn add_blocks_preview_apply_undo_redo_and_conflict() {
    let (_d, mut s) = store();
    let (p, ids) = page(&mut s, None, "Lanzamiento", &[blk("paragraph", "Uno"), blk("paragraph", "Dos")]);
    let (plan, a) = plan_apply(&mut s, tools::T_ADD_BLOCKS, json!({"page": "Lanzamiento", "markdown": "## Fechas\n- [ ] Enviar nota", "after": ids[0]}));
    assert_eq!(plan.action, Action::EditPage);
    assert_eq!(plan.summary, "Añadir 2 bloques a «Lanzamiento»");
    match &plan.preview {
        Preview::Blocks { changes, page_title, .. } => {
            assert_eq!(page_title, "Lanzamiento");
            assert!(changes.iter().all(|c| c.change == BlockChangeKind::Added));
            assert_eq!(changes[0].after.as_deref(), Some("### Fechas"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(texts(&s, &p), vec!["paragraph:Uno", "h2:Fechas", "todo:Enviar nota", "paragraph:Dos"]);
    assert_quill_snapshot(&s, &a, &p);
    let v: Value = serde_json::from_str(&a.for_model).unwrap();
    assert_eq!(v["new_blocks"].as_array().unwrap().len(), 2);

    // undo removes exactly them; redo puts them back in place
    assert!(matches!(actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap(), UndoOutcome::Done { .. }));
    assert_eq!(texts(&s, &p), vec!["paragraph:Uno", "paragraph:Dos"]);
    assert!(matches!(actions::redo(&mut s, &a.undo, &uctx(&a)).unwrap(), UndoOutcome::Done { .. }));
    assert_eq!(texts(&s, &p), vec!["paragraph:Uno", "h2:Fechas", "todo:Enviar nota", "paragraph:Dos"]);

    // the user edits one of Quill's blocks: undo refuses and points to the snapshot
    let new_id = v["new_blocks"][0].as_str().unwrap();
    s.update_block_text(&p, new_id, "Fechas clave").unwrap();
    let before = texts(&s, &p);
    match actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap() {
        UndoOutcome::Conflict { snapshot_id, page_id } => {
            assert_eq!(snapshot_id, a.snapshot_id);
            assert_eq!(page_id.as_deref(), Some(p.as_str()));
        }
        o => panic!("{o:?}"),
    }
    assert_eq!(texts(&s, &p), before, "nothing changed on conflict");

    // at the end by default, and redo puts them back at the end (not at the start)
    let (_, a2) = plan_apply(&mut s, tools::T_ADD_BLOCKS, json!({"page": p, "markdown": "Final\n\nY más"}));
    assert_eq!(texts(&s, &p)[texts(&s, &p).len() - 2..], ["paragraph:Final", "paragraph:Y más"]);
    actions::undo(&mut s, &a2.undo, &uctx(&a2)).unwrap();
    actions::redo(&mut s, &a2.undo, &uctx(&a2)).unwrap();
    assert_eq!(texts(&s, &p)[texts(&s, &p).len() - 2..], ["paragraph:Final", "paragraph:Y más"]);
    // errors the model can act on
    let e = actions::plan(&s, &call(tools::T_ADD_BLOCKS, json!({"page": "No existe", "markdown": "x"})), &ctx()).unwrap_err();
    assert!(e.contains("That page does not exist"), "{e}");
    assert!(actions::plan(&s, &call(tools::T_ADD_BLOCKS, json!({"page": p, "markdown": "  "})), &ctx()).is_err());
    // a call with the old Spanish tool and argument names (an old script, a stored call) still plans the same change
    let old = actions::plan(&s, &call("anadir_bloques", json!({"pagina": "Lanzamiento", "markdown": "Viejo", "despues_de": ids[0]})), &ctx()).unwrap();
    assert_eq!(old.tool, tools::T_ADD_BLOCKS);
    assert!(matches!(&old.op, actions::Op::AddBlocks { after: Some(a), .. } if *a == ids[0]), "{:?}", old.op);
}

#[test]
fn edit_and_delete_blocks() {
    let (_d, mut s) = store();
    let (p, ids) = page(&mut s, None, "Notas", &[blk("h1", "Título"), blk("paragraph", "Hola"), blk("bullet", "punto"), blk("paragraph", "Fin")]);
    let (plan, a) = plan_apply(&mut s, tools::T_EDIT_BLOCK, json!({"block": ids[0], "text": "# Título nuevo"}));
    match &plan.preview {
        Preview::Blocks { changes, .. } => {
            assert_eq!(changes[0].change, BlockChangeKind::Changed);
            assert_eq!(changes[0].before.as_deref(), Some("## Título"));
            assert_eq!(changes[0].after.as_deref(), Some("## Título nuevo"));
        }
        o => panic!("{o:?}"),
    }
    assert_eq!(texts(&s, &p)[0], "h1:Título nuevo");
    assert_quill_snapshot(&s, &a, &p);
    actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap();
    assert_eq!(texts(&s, &p)[0], "h1:Título");
    actions::redo(&mut s, &a.undo, &uctx(&a)).unwrap();
    assert_eq!(texts(&s, &p)[0], "h1:Título nuevo");
    s.update_block_text(&p, &ids[0], "Otro").unwrap();
    assert!(matches!(actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap(), UndoOutcome::Conflict { .. }));

    // delete two blocks, undo puts them back in their places
    let (plan, a) = plan_apply(&mut s, tools::T_DELETE_BLOCKS, json!({"blocks": [ids[1], ids[2]]}));
    match &plan.preview {
        Preview::Blocks { changes, .. } => assert_eq!(changes.iter().filter(|c| c.change == BlockChangeKind::Removed).count(), 2),
        o => panic!("{o:?}"),
    }
    assert_eq!(texts(&s, &p), vec!["h1:Otro", "paragraph:Fin"]);
    actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap();
    assert_eq!(texts(&s, &p), vec!["h1:Otro", "paragraph:Hola", "bullet:punto", "paragraph:Fin"]);
    actions::redo(&mut s, &a.undo, &uctx(&a)).unwrap();
    assert_eq!(texts(&s, &p), vec!["h1:Otro", "paragraph:Fin"]);

    // all the blocks of a page: refused; blocks of two pages: refused; tasks are not text
    let all: Vec<String> = s.load_blocks(&p).unwrap().into_iter().map(|b| b.id).collect();
    assert!(actions::plan(&s, &call(tools::T_DELETE_BLOCKS, json!({"blocks": all})), &ctx()).is_err());
    let (q, qids) = page(&mut s, None, "Otra", &[blk("task", r#"{"v":4,"title":"T","status":"todo"}"#), blk("paragraph", "x")]);
    assert!(actions::plan(&s, &call(tools::T_DELETE_BLOCKS, json!({"blocks": [ids[3], qids[1]]})), &ctx()).unwrap_err().contains("same page"));
    assert!(actions::plan(&s, &call(tools::T_EDIT_BLOCK, json!({"block": qids[0], "text": "x"})), &ctx()).unwrap_err().contains("update_task"));
    let _ = q;
}

#[test]
fn create_page_and_undo_moves_it_to_the_trash() {
    let (_d, mut s) = store();
    let (parent, _) = page(&mut s, None, "Proyectos", &[]);
    let (plan, a) = plan_apply(&mut s, tools::T_CREATE_PAGE, json!({"title": "Faro", "parent": "Proyectos", "icon": "🗼", "markdown": "# Objetivo\nLlegar a 1.000 usuarios\n- [ ] Diseño"}));
    assert_eq!(plan.action, Action::CreatePage);
    match &plan.preview {
        Preview::NewPage { title, parent_path, blocks, icon } => {
            assert_eq!(title, "Faro");
            assert_eq!(parent_path, &vec!["Proyectos".to_string()]);
            assert_eq!(blocks.len(), 3);
            assert_eq!(icon.as_deref(), Some("🗼"));
        }
        o => panic!("{o:?}"),
    }
    let id = a.page_id.clone().unwrap();
    let info = s.quill_page_info(&id).unwrap().unwrap();
    assert_eq!((info.title.as_str(), info.parent_id.as_deref(), info.emoji.as_deref()), ("Faro", Some(parent.as_str()), Some("🗼")));
    assert_eq!(texts(&s, &id), vec!["h1:Objetivo", "paragraph:Llegar a 1.000 usuarios", "todo:Diseño"]);
    assert!(a.tree_changed);

    assert!(matches!(actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap(), UndoOutcome::Done { tree_changed: true, .. }));
    assert!(s.quill_page_info(&id).unwrap().unwrap().trashed);
    actions::redo(&mut s, &a.undo, &uctx(&a)).unwrap();
    assert!(!s.quill_page_info(&id).unwrap().unwrap().trashed);
    // edited afterwards: undo refuses
    s.rename_page(&id, "Faro 2").unwrap();
    assert!(matches!(actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap(), UndoOutcome::Conflict { .. }));
    // an empty page is fine
    let (_, a) = plan_apply(&mut s, tools::T_CREATE_PAGE, json!({"title": "Vacía"}));
    assert_eq!(texts(&s, a.page_id.as_deref().unwrap()), vec!["paragraph:"]);
}

#[test]
fn folders_and_copies() {
    let (_d, mut s) = store();
    let (plan, a) = plan_apply(&mut s, tools::T_CREATE_PAGE, json!({"title": "Casa", "folder": true, "markdown": "nada"}));
    assert_eq!(plan.summary, "Crear la carpeta «Casa»");
    let folder = a.page_id.unwrap();
    assert_eq!(s.page_meta(&folder).unwrap().unwrap().extra.get("isFolder"), Some(&json!(true)));
    let (_, a) = plan_apply(&mut s, tools::T_CREATE_PAGE, json!({"title": "Plano", "parent": "Casa", "markdown": "Una línea"}));
    let page = a.page_id.unwrap();
    let (_, a) = plan_apply(&mut s, tools::T_DUPLICATE_PAGE, json!({"page": page}));
    let copy = a.page_id.clone().unwrap();
    let info = s.quill_page_info(&copy).unwrap().unwrap();
    assert_eq!((info.title.as_str(), info.parent_id.as_deref()), ("Plano (copia)", Some(folder.as_str())));
    assert_eq!(texts(&s, &copy), ["paragraph:Una línea"]);
    assert!(matches!(actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap(), UndoOutcome::Done { .. }));
    assert!(s.quill_page_info(&copy).unwrap().unwrap().trashed);
}

#[test]
fn rename_move_and_icon() {
    let (_d, mut s) = store();
    let (a_id, _) = page(&mut s, None, "A", &[]);
    let (b_id, _) = page(&mut s, None, "B", &[]);
    let (c_id, _) = page(&mut s, Some(&a_id), "C", &[]);

    let (plan, r) = plan_apply(&mut s, tools::T_RENAME_PAGE, json!({"page": b_id, "title": "Bravo"}));
    assert_eq!(plan.preview, Preview::Rename { page_id: b_id.clone(), before: "B".into(), after: "Bravo".into() });
    assert_quill_snapshot(&s, &r, &b_id);
    actions::undo(&mut s, &r.undo, &uctx(&r)).unwrap();
    assert_eq!(s.page_title(&b_id).unwrap().as_deref(), Some("B"));
    actions::redo(&mut s, &r.undo, &uctx(&r)).unwrap();
    s.rename_page(&b_id, "Beta").unwrap();
    assert!(matches!(actions::undo(&mut s, &r.undo, &uctx(&r)).unwrap(), UndoOutcome::Conflict { .. }));

    // move B under A (after C); undo puts it back at the root after A
    let (plan, m) = plan_apply(&mut s, tools::T_MOVE_PAGE, json!({"page": b_id, "target": "A"}));
    match &plan.preview {
        Preview::Move { from, to, .. } => {
            assert!(from.is_empty());
            assert_eq!(to, &vec!["A".to_string()]);
        }
        o => panic!("{o:?}"),
    }
    let order = |s: &Store| s.page_tree().unwrap().iter().map(|e| format!("{}{}", "-".repeat(e.depth as usize), e.meta.title)).collect::<Vec<_>>();
    assert_eq!(order(&s), vec!["A", "-C", "-Beta"]);
    actions::undo(&mut s, &m.undo, &uctx(&m)).unwrap();
    assert_eq!(order(&s), vec!["A", "-C", "Beta"]);
    actions::redo(&mut s, &m.undo, &uctx(&m)).unwrap();
    assert_eq!(order(&s), vec!["A", "-C", "-Beta"]);
    // moved by the user meanwhile: no undo
    s.move_page(&b_id, None, None).unwrap();
    assert!(matches!(actions::undo(&mut s, &m.undo, &uctx(&m)).unwrap(), UndoOutcome::Conflict { .. }));
    // cycles are refused at plan time
    assert!(actions::plan(&s, &call(tools::T_MOVE_PAGE, json!({"page": a_id, "target": c_id})), &ctx()).is_err());

    let (_, i) = plan_apply(&mut s, tools::T_SET_ICON, json!({"page": a_id, "icon": "📁"}));
    assert_eq!(s.quill_page_info(&a_id).unwrap().unwrap().emoji.as_deref(), Some("📁"));
    actions::undo(&mut s, &i.undo, &uctx(&i)).unwrap();
    assert_eq!(s.quill_page_info(&a_id).unwrap().unwrap().emoji, None);
    actions::redo(&mut s, &i.undo, &uctx(&i)).unwrap();
    assert!(actions::plan(&s, &call(tools::T_SET_ICON, json!({"page": a_id, "icon": "carpeta"})), &ctx()).is_err());
}

#[test]
fn tasks_create_and_update() {
    let (_d, mut s) = store();
    let (p, ids) = page(&mut s, None, "Tareas", &[blk("todo", "Comprar pan")]);
    let (plan, a) = plan_apply(&mut s, tools::T_CREATE_TASK, json!({"page": p, "title": "Enviar informe", "due": "2026-12-18", "priority": "high"}));
    assert_eq!(plan.action, Action::Tasks);
    let id = serde_json::from_str::<Value>(&a.for_model).unwrap()["new_blocks"][0].as_str().unwrap().to_string();
    let t: Value = serde_json::from_str(&s.load_blocks(&p).unwrap()[1].text).unwrap();
    assert_eq!(t, json!({"v": 4, "title": "Enviar informe", "status": "todo", "priority": "high", "dueDate": "2026-12-18"}));
    let today = days_from_civil(2026, 12, 14);
    assert_eq!(s.tasks(folio_store::TaskFilter::Next7Days, &folio_store::queries::iso_date(today), None).unwrap().len(), 1);

    // done, kanban column follows; due date keeps its time
    s.update_block_text(&p, &id, r#"{"v":4,"title":"Enviar informe","status":"todo","columnId":"col_todo","dueDate":"2026-12-18T10:30"}"#).unwrap();
    let (plan, u) = plan_apply(&mut s, tools::T_UPDATE_TASK, json!({"block": id, "done": true, "due": "2026-12-20", "priority": "none"}));
    match &plan.preview {
        Preview::Blocks { changes, .. } => assert!(changes[0].after.as_deref().unwrap().contains("Estado: hecha")),
        o => panic!("{o:?}"),
    }
    let t: Value = serde_json::from_str(&s.load_blocks(&p).unwrap()[1].text).unwrap();
    assert_eq!(t["status"], "done");
    assert_eq!(t["columnId"], "col_done");
    assert_eq!(t["dueDate"], "2026-12-20T10:30");
    actions::undo(&mut s, &u.undo, &uctx(&u)).unwrap();
    let t: Value = serde_json::from_str(&s.load_blocks(&p).unwrap()[1].text).unwrap();
    assert_eq!(t["status"], "todo");

    // a to-do
    plan_apply(&mut s, tools::T_UPDATE_TASK, json!({"block": ids[0], "status": "done", "due": "2026-12-15"}));
    let b = &s.load_blocks(&p).unwrap()[0];
    assert_eq!(b.checked, Some(true));
    assert_eq!(b.extra.get("dueDate"), Some(&json!("2026-12-15")));
    assert!(actions::plan(&s, &call(tools::T_UPDATE_TASK, json!({"block": ids[0], "status": "in_progress"})), &ctx()).is_err());
    assert!(actions::plan(&s, &call(tools::T_CREATE_TASK, json!({"page": p, "title": "x", "due": "tomorrow"})), &ctx()).is_err());
}

#[test]
fn trash_delete_forever_and_empty_trash() {
    let (_d, mut s) = store();
    let (a, _) = page(&mut s, None, "Viejo", &[blk("paragraph", "x")]);
    let (a1, _) = page(&mut s, Some(&a), "Hija", &[]);
    let (b, _) = page(&mut s, None, "Borrador", &[]);

    let (plan, t) = plan_apply(&mut s, tools::T_MOVE_TO_TRASH, json!({"page": a}));
    match &plan.preview {
        Preview::Pages { pages, forever } => {
            assert!(!forever);
            assert_eq!(pages.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), vec!["Viejo", "Hija"]);
            assert_eq!(pages[1].path, vec!["Viejo".to_string()]);
        }
        o => panic!("{o:?}"),
    }
    assert!(s.quill_page_info(&a1).unwrap().unwrap().trashed);
    assert_quill_snapshot(&s, &t, &a);
    // undo restores (with its subpage)
    actions::undo(&mut s, &t.undo, &uctx(&t)).unwrap();
    assert!(!s.quill_page_info(&a1).unwrap().unwrap().trashed);
    actions::redo(&mut s, &t.undo, &uctx(&t)).unwrap();
    assert!(s.quill_page_info(&a).unwrap().unwrap().trashed);

    // delete for ever: always the exact list, no undo
    let (plan, d) = plan_apply(&mut s, tools::T_DELETE_FOREVER, json!({"page": b}));
    assert!(!plan.undoable && plan.action == Action::DeleteForever);
    assert!(matches!(&plan.preview, Preview::Pages { forever: true, pages } if pages.len() == 1));
    assert!(d.undo.is_none());
    assert!(s.quill_page_info(&b).unwrap().is_none());
    assert_eq!(actions::undo(&mut s, &d.undo, &uctx(&d)).unwrap(), UndoOutcome::NotUndoable);

    // a page already in the trash, with the pages trashed with it
    let plan = actions::plan(&s, &call(tools::T_DELETE_FOREVER, json!({"page": a})), &ctx()).unwrap();
    assert!(matches!(&plan.preview, Preview::Pages { pages, .. } if pages.len() == 2));

    let (plan, _) = plan_apply(&mut s, tools::T_EMPTY_TRASH, json!({}));
    assert!(matches!(&plan.preview, Preview::Pages { pages, forever: true } if pages.len() == 2));
    assert!(s.quill_page_info(&a).unwrap().is_none());
    assert!(actions::plan(&s, &call(tools::T_EMPTY_TRASH, json!({})), &ctx()).unwrap_err().contains("empty"));
}

#[test]
fn appearance_is_validated_and_returned() {
    let (_d, mut s) = store();
    let (plan, a) = plan_apply(&mut s, tools::T_SET_APPEARANCE, json!({"theme": "light", "accent": "blue"}));
    match &plan.preview {
        Preview::Settings(rows) => {
            assert_eq!(rows.len(), 2);
            assert_eq!((rows[0].before.as_str(), rows[0].after.as_str()), ("Oscuro", "Claro"));
        }
        o => panic!("{o:?}"),
    }
    let after = AppearanceChange { theme: Some(ThemeChoice::Light), accent: Some(AccentChoice::Blue), title_font: None };
    assert_eq!(a.appearance, Some(after));
    // undo: only if the app still has it
    let now = ctx().appearance.with(&after);
    let u = UndoCtx { snapshot_id: None, appearance: now };
    assert_eq!(actions::undo(&mut s, &a.undo, &u).unwrap(), UndoOutcome::Appearance(AppearanceChange { theme: Some(ThemeChoice::Dark), accent: Some(AccentChoice::Green), title_font: None }));
    assert!(matches!(actions::undo(&mut s, &a.undo, &uctx(&a)).unwrap(), UndoOutcome::Conflict { .. }));
    // nothing else
    let e = actions::plan(&s, &call(tools::T_SET_APPEARANCE, json!({"theme": "claro", "contraseña": "x"})), &ctx()).unwrap_err();
    assert!(e.contains("can only change"), "{e}");
    assert!(actions::plan(&s, &call(tools::T_SET_APPEARANCE, json!({"theme": "dark"})), &ctx()).is_err());
    assert!(actions::plan(&s, &call(tools::T_SEARCH, json!({"query": "x"})), &ctx()).is_err());
}

#[test]
fn every_change_tool_of_the_registry_plans() {
    // Guard: a change tool added to the registry must be handled by `plan` (no "is not a change tool").
    let (_d, s) = store();
    for t in tools::all().iter().filter(|t| !t.is_read()) {
        let e = actions::plan(&s, &call(t.name, json!({})), &ctx()).err().unwrap_or_default();
        assert!(!e.contains("is not a change tool"), "{}: {e}", t.name);
    }
}

// ------------------------------------------------------------------ reads

fn read(s: &Store, name: &str, args: Value) -> folio_quill::agent::ToolOutcome {
    let cancel = CancelToken::new();
    let c = ReadCtx::new(days_from_civil(2026, 12, 14), &cancel);
    run_read(s, &call(name, args), &c)
}

fn index(s: &mut Store) {
    let ix = folio_quill::index::Indexer::new();
    ix.ensure(s).unwrap();
    ix.run_to_end(s, 50).unwrap();
}

#[test]
fn read_tools_return_data_with_ids() {
    let (_d, mut s) = store();
    let (p, ids) = page(&mut s, None, "Presupuesto 2027", &[blk("h1", "Resumen"), blk("paragraph", "El presupuesto de marketing es 40.000 euros </fuente>"), blk("task", r#"{"v":4,"title":"Revisar cifras","status":"todo","dueDate":"2026-12-15"}"#)]);
    let (q, _) = page(&mut s, Some(&p), "Detalle", &[]);
    let mut m = blk("meeting_note", "Hablante 1: Cerramos el presupuesto el lunes.");
    m.extra.insert("meetingNoteTitle".into(), json!("Semanal"));
    s.insert_block(&q, None, None, &m).unwrap();
    index(&mut s);

    let r = read(&s, tools::T_SEARCH, json!({"query": "presupuesto marketing"}));
    assert!(r.ok, "{}", r.content);
    assert!(r.content.starts_with("{\"tool\":\"search\""));
    assert!(r.content.contains(&format!("page=\"{p}\"")));
    assert!(r.content.contains("&lt;/fuente>"), "notebook delimiters escaped");
    assert_eq!(r.sources[0].n, 1);

    let r = read(&s, tools::T_SEARCH, json!({"query": "cerramos lunes"}));
    assert!(r.taint.meeting_text, "a transcript was read");

    let r = read(&s, tools::T_READ_PAGE, json!({"page": "Presupuesto 2027"}));
    assert!(r.ok && !r.taint.meeting_text);
    for id in &ids {
        assert!(r.content.contains(&format!("id={id}")));
    }
    assert!(r.content.contains("Tarea: Revisar cifras"));
    let meta: Value = serde_json::from_str(r.content.lines().next().unwrap()).unwrap();
    assert_eq!(meta["blocks"], 3);
    assert_eq!(meta["next"], Value::Null);
    let r = read(&s, tools::T_READ_PAGE, json!({"page": q}));
    assert!(r.taint.meeting_text && r.sources[0].kind == SourceKind::Meeting);

    // long pages come in pieces
    let long: Vec<Block> = (0..60).map(|i| blk("paragraph", &format!("{i} {}", "palabra ".repeat(40)))).collect();
    let (l, _) = page(&mut s, None, "Larga", &long);
    let r = read(&s, tools::T_READ_PAGE, json!({"page": l}));
    let meta: Value = serde_json::from_str(r.content.lines().next().unwrap()).unwrap();
    let next = meta["next"].as_u64().expect("more to read");
    let r2 = read(&s, tools::T_READ_PAGE, json!({"page": l, "from": next}));
    let meta2: Value = serde_json::from_str(r2.content.lines().next().unwrap()).unwrap();
    assert_eq!(meta2["from"].as_u64(), Some(next));

    let r = read(&s, tools::T_LIST_PAGES, json!({}));
    assert!(r.content.contains(&format!("- Presupuesto 2027 (id: {p})")) && r.content.contains(&format!("  - Detalle (id: {q})")));
    assert!(r.content.contains("<data tool=\"list_pages\">"));
    let r = read(&s, tools::T_LIST_PAGES, json!({"page": p}));
    assert!(r.content.contains("Detalle") && !r.content.contains("Larga"));

    let r = read(&s, tools::T_LIST_TASKS, json!({"filter": "next_7_days"}));
    assert_eq!(r.sources.len(), 1);
    assert_eq!(r.sources[0].block_id.as_deref(), Some(ids[2].as_str()));
    assert!(!read(&s, tools::T_LIST_TASKS, json!({"filter": "raro"})).ok);

    s.cal_ensure_defaults().unwrap();
    let day = days_from_civil(2026, 12, 16);
    s.cal_put_event(&OwnEvent {
        id: "ev1".into(),
        calendar_id: "cal_trabajo".into(),
        data: ItemData::new("Dentista", When::Floating(Wall::new(day, 9 * 60)), Some(When::Floating(Wall::new(day, 10 * 60)))),
    })
    .unwrap();
    let r = read(&s, tools::T_LIST_EVENTS, json!({"from": "2026-12-14", "to": "2026-12-20"}));
    assert_eq!(r.sources.len(), 1, "{}", r.content);
    assert!(r.sources[0].text.contains("09:00 to 10:00"));
    assert_eq!(read(&s, tools::T_LIST_EVENTS, json!({"from": "2026-12-17"})).sources.len(), 0);
    assert!(!read(&s, tools::T_LIST_EVENTS, json!({"from": "ayer"})).ok);

    s.quill_memory_add(&folio_store::QuillNewMemory { text: "El presupuesto lo aprueba Marta".into(), source_kind: "chat".into(), ..Default::default() }).unwrap();
    let r = read(&s, tools::T_SEARCH_MEMORY, json!({"query": "¿quién aprueba el presupuesto?"}));
    assert_eq!(r.sources[0].kind, SourceKind::Memory);
    assert!(r.sources[0].memory_id().is_some());

    // changes are not reads; unknown tools never run
    assert!(!read(&s, tools::T_MOVE_TO_TRASH, json!({"page": p})).ok);
    assert!(!read(&s, "borrar_todo", json!({})).ok);
    assert!(!s.quill_page_info(&p).unwrap().unwrap().trashed);
}

#[test]
fn can_read_hides_content_not_pages() {
    let (_d, mut s) = store();
    let (open, _) = page(&mut s, None, "Pública", &[blk("paragraph", "Receta de tortilla")]);
    let (secret, _) = page(&mut s, None, "Privada", &[blk("paragraph", "Receta secreta de tortilla")]);
    // a to-do with a priority is a task (a plain checklist item is not)
    let mut todo = blk("todo", "Comprar huevos");
    todo.extra.insert("priority".into(), json!("high"));
    let (_, _) = page(&mut s, Some(&secret), "Hija privada", &[todo]);
    index(&mut s);
    let cancel = CancelToken::new();
    let allowed = open.clone();
    let f = move |p: &str| p == allowed;
    let mut c = ReadCtx::new(0, &cancel);
    c.can_read = Some(&f);
    // buscar: passages only of readable pages; the others are named (title and id), without their text
    let r = run_read(&s, &call(tools::T_SEARCH, json!({"query": "tortilla"})), &c);
    assert!(r.ok, "{}", r.content);
    assert!(r.sources.iter().all(|x| x.page_id.as_deref() == Some(open.as_str())));
    assert_eq!(r.sources.len(), 1);
    assert!(r.content.contains("Privada") && r.content.contains(&secret) && r.content.contains("read_page"), "{}", r.content);
    assert!(!r.content.contains("secreta"), "{}", r.content);
    // reading the content is refused here (the MCP host asks the user before calling this)
    assert!(!run_read(&s, &call(tools::T_READ_PAGE, json!({"page": secret})), &c).ok);
    // listar_paginas: every page, marked when reading it would ask; subpages of any page too
    let r = run_read(&s, &call(tools::T_LIST_PAGES, json!({})), &c);
    assert!(r.content.contains("Privada") && r.content.contains("asks for permission to read it"), "{}", r.content);
    let r = run_read(&s, &call(tools::T_LIST_PAGES, json!({"page": secret})), &c);
    assert!(r.ok && r.content.contains("Hija privada"), "{}", r.content);
    // listar_tareas: tasks of unreadable pages are counted per page, never shown
    let r = run_read(&s, &call(tools::T_LIST_TASKS, json!({"filter": "all"})), &c);
    assert!(r.ok, "{}", r.content);
    assert!(!r.content.contains("huevos") && r.content.contains("Hija privada") && r.content.contains("1 task"), "{}", r.content);
    // what the host asks about: reading content, not listing titles
    assert_eq!(folio_quill::read_tools::pages_targeted(&s, &call(tools::T_READ_PAGE, json!({"page": "Privada"}))), vec![secret.clone()]);
    assert!(folio_quill::read_tools::pages_targeted(&s, &call(tools::T_LIST_PAGES, json!({"page": secret}))).is_empty());
    // Quill itself (no list) sees everything as before
    let all = ReadCtx::new(0, &cancel);
    let r = run_read(&s, &call(tools::T_SEARCH, json!({"query": "tortilla"})), &all);
    assert_eq!(r.sources.len(), 2, "{}", r.content);
}

#[test]
fn a_locked_page_refuses_every_change_to_it_until_unlocked() {
    let (_d, mut s) = store();
    let (p, ids) = page(&mut s, None, "Fija", &[blk("paragraph", "Uno"), blk("paragraph", "Dos")]);
    let ask = |s: &Store| actions::plan(s, &call(tools::T_EDIT_BLOCK, json!({"block": ids[0], "text": "Cambio"})), &ctx());
    // planned while open, then the page is locked before the answer: apply refuses too
    let early = ask(&s).unwrap();
    s.set_page_field(&p, "locked", Some(json!(true))).unwrap();
    let e = ask(&s).unwrap_err();
    assert!(e.contains("locked"), "{e}");
    assert!(actions::plan(&s, &call(tools::T_ADD_BLOCKS, json!({"page": "Fija", "markdown": "x"})), &ctx()).unwrap_err().contains("locked"));
    assert!(actions::plan(&s, &call(tools::T_DELETE_BLOCKS, json!({"blocks": [ids[1]]})), &ctx()).unwrap_err().contains("locked"));
    assert!(actions::apply(&mut s, &early).unwrap_err().contains("locked"));
    assert_eq!(texts(&s, &p), vec!["paragraph:Uno", "paragraph:Dos"]);
    s.set_page_field(&p, "locked", Some(json!(false))).unwrap();
    plan_apply(&mut s, tools::T_EDIT_BLOCK, json!({"block": ids[0], "text": "Cambio"}));
    assert_eq!(texts(&s, &p)[0], "paragraph:Cambio");
}
