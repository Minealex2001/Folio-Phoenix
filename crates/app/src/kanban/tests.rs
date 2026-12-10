use super::*;

const TODAY: &str = "2026-12-10"; // a Thursday
const WEEK_END: &str = "2026-12-13";

fn today_day() -> i64 {
    crate::clock::parse_iso(TODAY).unwrap()
}

fn card(key: &str, json: &str) -> Card {
    Card { key: key.into(), data: task_block::parse(json).unwrap(), page: None }
}

fn view<'a>(cfg: &'a Config, group: Group, sort: Sort) -> View<'a> {
    View { cfg, group, sort, preset: Preset::All, show_done: true, today: TODAY, week_end: WEEK_END, today_day: today_day() }
}

fn sample() -> Vec<Card> {
    vec![
        card("a", r#"{"title":"A","status":"todo","priority":"high","tags":["x","y"],"dueDate":"2026-12-09"}"#),
        card("b", r#"{"title":"B","status":"in_progress","columnId":"in_progress","assignee":"ana","dueDate":"2026-12-10"}"#),
        card("c", r#"{"title":"C","status":"todo","columnId":"todo","priority":"low"}"#),
        card("d", r#"{"title":"D","status":"done","columnId":"done","tags":["x"],"dueDate":"2026-12-20"}"#),
        card("e", r#"{"title":"E","status":"todo","columnId":"gone"}"#),
    ]
}

fn keys(cards: &[Card], l: &Lane) -> Vec<String> {
    l.cards.iter().map(|&i| cards[i].key.clone()).collect()
}

fn lane<'a>(lanes: &'a [Lane], key: &str) -> &'a Lane {
    lanes.iter().find(|l| l.key == key).unwrap()
}

// ------------------------------------------------------------------ configuration

const OLD_BOARD: &str = r#"{"v":2,"includeSimpleTodos":true,"viewMode":"kanban","jiraSourceId":"j1","columns":[{"id":"todo","title":"","colorArgb":4287669422},{"id":"in_progress","title":"Doing","colorArgb":4282557941},{"id":"done","title":"","colorArgb":4284790262}],"futureKey":{"a":[1,2]}}"#;

#[test]
fn reads_the_old_shape_and_defaults() {
    let c = parse_config(OLD_BOARD);
    assert_eq!(c.columns.len(), 3);
    assert_eq!(c.columns[0].label(), "Por hacer");
    assert_eq!(c.columns[1].label(), "Doing");
    assert_eq!(c.columns[2].label(), "Hecho");
    assert_eq!(c.columns[0].color, Some(0xFF90A4AE));
    assert_eq!((c.group, c.sort, c.show_done), (Group::Status, Sort::Manual, true));
    // empty, garbage, no columns, repeated ids: the three default columns
    for raw in ["", "nope", "[1]", r#"{"columns":[]}"#, r#"{"columns":[{"id":"a"},{"id":"a"}]}"#, r#"{"columns":[{"title":"no id"}]}"#] {
        let c = parse_config(raw);
        assert_eq!(c.columns.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["todo", "in_progress", "done"], "{raw}");
    }
}

#[test]
fn an_untouched_board_is_never_rewritten() {
    // Reading does not change the text; only an edit does, and it keeps unknown keys and order.
    let _ = parse_config(OLD_BOARD);
    let out = edit_config(OLD_BOARD, &ConfigEdit::Rename("todo".into(), "Pendiente".into())).unwrap();
    let (a, b): (Value, Value) = (serde_json::from_str(OLD_BOARD).unwrap(), serde_json::from_str(&out).unwrap());
    assert_eq!(b["futureKey"], a["futureKey"]);
    assert_eq!(b["jiraSourceId"], "j1");
    let top = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(top(&a), top(&b));
    assert_eq!(b["columns"][0]["title"], "Pendiente");
    assert_eq!(b["columns"][0]["colorArgb"], a["columns"][0]["colorArgb"]);
    assert_eq!(b["columns"][1], a["columns"][1]);
}

#[test]
fn the_first_edit_of_a_new_board_writes_the_old_default_shape() {
    let out = edit_config("", &ConfigEdit::Group(Group::Tag)).unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!((v["v"].as_i64(), v["includeSimpleTodos"].as_bool(), v["viewMode"].as_str()), (Some(2), Some(true), Some("kanban")));
    assert_eq!(v["columns"].as_array().unwrap().len(), 3);
    assert_eq!(v["columns"][1]["id"], "in_progress");
    assert_eq!(v["columns"][1]["colorArgb"], 0xFF42A5F5_i64);
    assert_eq!(parse_config(&out).group, Group::Tag);
}

#[test]
fn columns_can_be_added_removed_renamed_recoloured_limited_collapsed_hidden_and_moved() {
    let mut t = OLD_BOARD.to_string();
    fn apply(t: &mut String, e: ConfigEdit) -> Config {
        *t = edit_config(t, &e).unwrap();
        parse_config(t)
    }
    let c = apply(&mut t, ConfigEdit::AddColumn { id: "col_9".into(), title: "Revisión".into(), color: 0xFFAB47BC });
    assert_eq!(c.columns.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["todo", "in_progress", "done", "col_9"]);
    let c = apply(&mut t, ConfigEdit::Limit("in_progress".into(), Some(3)));
    assert_eq!(c.columns[1].limit, Some(3));
    let c = apply(&mut t, ConfigEdit::Collapse("done".into(), true));
    assert!(c.columns[2].collapsed);
    let c = apply(&mut t, ConfigEdit::Hide("col_9".into(), true));
    assert!(c.columns[3].hidden);
    let c = apply(&mut t, ConfigEdit::Recolor("todo".into(), 0xFF112233));
    assert_eq!(c.columns[0].color, Some(0xFF112233));
    let c = apply(&mut t, ConfigEdit::Shift("col_9".into(), -1));
    assert_eq!(c.columns.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["todo", "in_progress", "col_9", "done"]);
    let c = apply(&mut t, ConfigEdit::Limit("in_progress".into(), None));
    assert_eq!(c.columns[1].limit, None);
    assert!(!t.contains("\"limit\""));
    let c = apply(&mut t, ConfigEdit::RemoveColumn("in_progress".into()));
    assert_eq!(c.columns.len(), 3);
    // moving past an end, a repeated id and an unknown column change nothing
    assert!(edit_config(&t, &ConfigEdit::Shift("todo".into(), -1)).is_none());
    assert!(edit_config(&t, &ConfigEdit::AddColumn { id: "todo".into(), title: String::new(), color: 0 }).is_none());
    assert!(edit_config(&t, &ConfigEdit::Rename("nope".into(), "x".into())).is_none());
    // the last column cannot be removed
    let one = r#"{"columns":[{"id":"only","title":""}]}"#;
    assert!(edit_config(one, &ConfigEdit::RemoveColumn("only".into())).is_none());
}

#[test]
fn view_choices_are_stored_and_defaults_are_not() {
    let t = edit_config(OLD_BOARD, &ConfigEdit::Sort(Sort::Due)).unwrap();
    let t = edit_config(&t, &ConfigEdit::ShowDone(false)).unwrap();
    let c = parse_config(&t);
    assert_eq!((c.sort, c.show_done), (Sort::Due, false));
    let t = edit_config(&t, &ConfigEdit::ShowDone(true)).unwrap();
    assert!(!t.contains("showDone"));
}

#[test]
fn v1_export_and_import_keep_an_untouched_board_byte_identical() {
    use folio_core::{Block, PageMeta, blocks_to_jsonl, page_meta_to_canonical_json};
    use folio_store::{Store, StoreOptions};
    let dir = tempfile::TempDir::new().unwrap();
    let repo = dir.path().join("repo");
    let blocks: Vec<Block> = [
        serde_json::json!({"id":"k1","type":"kanban","text":OLD_BOARD}),
        serde_json::json!({"id":"t1","type":"task","text":r#"{"v":4,"title":"Uno","status":"todo","columnId":"todo","tags":["a"]}"#}),
        serde_json::json!({"id":"t2","type":"task","text":r#"{"v":4,"title":"Dos","status":"done","columnId":"col_custom","unknown":{"x":1}}"#}),
    ]
    .into_iter()
    .map(|v| serde_json::from_value(v).unwrap())
    .collect();
    let meta = PageMeta { id: "pkan".into(), title: "Tablero".into(), emoji: None, parent_id: None, trashed_at: None, extra: Default::default() };
    let page = repo.join("pages").join("pk").join("pkan");
    std::fs::create_dir_all(&page).unwrap();
    std::fs::write(page.join("meta.json"), page_meta_to_canonical_json(&meta)).unwrap();
    std::fs::write(page.join("blocks.jsonl"), blocks_to_jsonl(&blocks)).unwrap();

    let mut s = Store::create(dir.path().join("nb.folio"), StoreOptions::default()).unwrap();
    s.import_v1(&repo).unwrap();
    let out = dir.path().join("out").join("repo");
    s.export_v1(&out).unwrap();
    let rel = std::path::Path::new("pages").join("pk").join("pkan").join("blocks.jsonl");
    assert_eq!(std::fs::read(repo.join(&rel)).unwrap(), std::fs::read(out.join(&rel)).unwrap());
    // the board text itself survives as the same string
    let back = s.load_blocks("pkan").unwrap();
    assert_eq!(back[0].text, OLD_BOARD);
}

// ------------------------------------------------------------------ cards and lanes

#[test]
fn cards_go_to_their_column_by_id_alias_status_or_the_first_column() {
    let cfg = Config::default();
    let v = view(&cfg, Group::Status, Sort::Manual);
    let cards = sample();
    let lanes = build_lanes(&cards, &v);
    assert_eq!(keys(&cards, lane(&lanes, "todo")), ["a", "c", "e"]); // `e`: unknown column, status todo
    assert_eq!(keys(&cards, lane(&lanes, "in_progress")), ["b"]);
    assert_eq!(keys(&cards, lane(&lanes, "done")), ["d"]);
    // the other spelling of the default ids lands in the same columns
    let alias = card("z", r#"{"title":"Z","status":"in_progress","columnId":"col_doing"}"#);
    assert_eq!(column_of(&alias, &cfg.columns), 1);
    // a custom column is used when it exists
    let mut cfg2 = Config::default();
    cfg2.columns.push(Column { id: "rev".into(), title: "Revisión".into(), color: None, limit: None, collapsed: false, hidden: false });
    assert_eq!(column_of(&card("r", r#"{"title":"R","status":"todo","columnId":"rev"}"#), &cfg2.columns), 3);
}

#[test]
fn hidden_columns_are_not_lanes_and_done_tasks_can_be_hidden() {
    let mut cfg = Config::default();
    cfg.columns[1].hidden = true;
    let cards = sample();
    let lanes = build_lanes(&cards, &view(&cfg, Group::Status, Sort::Manual));
    assert_eq!(lanes.iter().map(|l| l.key.as_str()).collect::<Vec<_>>(), ["todo", "done"]);
    let mut v = view(&cfg, Group::Status, Sort::Manual);
    v.show_done = false;
    let lanes = build_lanes(&cards, &v);
    assert!(lane(&lanes, "done").cards.is_empty());
    assert_eq!(lane(&lanes, "done").total, 1); // the limit still counts it
}

#[test]
fn a_card_with_several_tags_is_under_each_of_them() {
    let cfg = Config::default();
    let cards = sample();
    let lanes = build_lanes(&cards, &view(&cfg, Group::Tag, Sort::Manual));
    assert_eq!(lanes.iter().map(|l| l.key.as_str()).collect::<Vec<_>>(), ["x", "y", ""]);
    assert_eq!(keys(&cards, lane(&lanes, "x")), ["a", "d"]);
    assert_eq!(keys(&cards, lane(&lanes, "y")), ["a"]);
    assert_eq!(keys(&cards, lane(&lanes, "")), ["b", "c", "e"]);
    assert_eq!(lane(&lanes, "x").label, "#x");
}

#[test]
fn priority_and_assignee_lanes() {
    let cfg = Config::default();
    let cards = sample();
    let lanes = build_lanes(&cards, &view(&cfg, Group::Priority, Sort::Manual));
    assert_eq!(lanes.iter().map(|l| l.key.as_str()).collect::<Vec<_>>(), ["high", "medium", "low", "none"]);
    assert_eq!(keys(&cards, lane(&lanes, "none")), ["b", "d", "e"]);
    let lanes = build_lanes(&cards, &view(&cfg, Group::Assignee, Sort::Manual));
    assert_eq!(keys(&cards, lane(&lanes, "ana")), ["b"]);
    assert_eq!(lane(&lanes, "").label, "Sin asignar");
}

#[test]
fn sorting_and_filters() {
    let cfg = Config::default();
    let cards = sample();
    let lanes = build_lanes(&cards, &view(&cfg, Group::Status, Sort::Due));
    assert_eq!(keys(&cards, lane(&lanes, "todo")), ["a", "c", "e"]); // dated first, then incoming order
    let lanes = build_lanes(&cards, &view(&cfg, Group::Status, Sort::Priority));
    assert_eq!(keys(&cards, lane(&lanes, "todo")), ["a", "c", "e"]);
    let lanes = build_lanes(&cards, &view(&cfg, Group::Status, Sort::Title));
    assert_eq!(keys(&cards, lane(&lanes, "todo")), ["a", "c", "e"]);
    for (p, want) in [
        (Preset::Open, vec!["a", "b", "c", "e"]),
        (Preset::Done, vec!["d"]),
        (Preset::DueToday, vec!["b"]),
        (Preset::Overdue, vec!["a"]),
        (Preset::ThisWeek, vec!["b"]),
    ] {
        let mut v = view(&cfg, Group::Status, Sort::Manual);
        v.preset = p;
        let lanes = build_lanes(&cards, &v);
        let mut got: Vec<String> = lanes.iter().flat_map(|l| keys(&cards, l)).collect();
        got.sort();
        assert_eq!(got, want, "{p:?}");
    }
}

#[test]
fn due_lanes_and_page_lanes() {
    let cfg = Config::default();
    let mut cards = sample();
    cards[2].page = Some(("p1".into(), "Plan".into()));
    cards[3].page = Some(("p2".into(), "".into()));
    let lanes = build_lanes(&cards, &view(&cfg, Group::Due, Sort::Manual));
    assert_eq!(keys(&cards, lane(&lanes, "overdue")), ["a"]);
    assert_eq!(keys(&cards, lane(&lanes, "today")), ["b"]);
    assert_eq!(keys(&cards, lane(&lanes, "done")), ["d"]);
    assert_eq!(keys(&cards, lane(&lanes, "none")), ["c", "e"]);
    assert!(!lane(&lanes, "overdue").droppable && lane(&lanes, "today").droppable);
    let lanes = build_lanes(&cards, &view(&cfg, Group::Page, Sort::Manual));
    assert_eq!(lanes.iter().map(|l| l.label.as_str()).collect::<Vec<_>>(), ["Plan", "Sin título"]);
    assert!(lanes.iter().all(|l| !l.droppable));
}

#[test]
fn wip_only_warns() {
    assert_eq!(wip(3, None), Wip::None);
    assert_eq!(wip(1, Some(2)), Wip::Under { count: 1, limit: 2 });
    assert_eq!(wip(2, Some(2)), Wip::Reached { limit: 2 });
    assert_eq!(wip(5, Some(3)), Wip::Over { by: 2 });
    // a drop into a full column is planned like any other
    let mut cfg = Config::default();
    cfg.columns[1].limit = Some(1);
    let cards = sample();
    let v = view(&cfg, Group::Status, Sort::Manual);
    let lanes = build_lanes(&cards, &v);
    assert_eq!(lane(&lanes, "in_progress").wip(), Wip::Reached { limit: 1 });
    assert!(plan_drop(&cards, &lanes, &v, "a", "todo", "in_progress", 1).is_some());
}

// ------------------------------------------------------------------ drops

#[test]
fn dropping_between_columns_writes_the_status_and_the_place() {
    let cfg = Config::default();
    let cards = sample();
    let v = view(&cfg, Group::Status, Sort::Manual);
    let lanes = build_lanes(&cards, &v);
    let p = plan_drop(&cards, &lanes, &v, "a", "todo", "in_progress", 0).unwrap();
    assert_eq!(p.edits, [Edit::Column { id: "in_progress".into(), status: Some(Status::InProgress) }]);
    assert_eq!(p.place, Some(Place::Before("b".into())));
    let p = plan_drop(&cards, &lanes, &v, "a", "todo", "done", 5).unwrap();
    assert_eq!(p.place, Some(Place::After("d".into())));
    // into an empty lane: no place, just the edit
    let mut cfg2 = Config::default();
    cfg2.columns.push(Column { id: "rev".into(), title: "Rev".into(), color: None, limit: None, collapsed: false, hidden: false });
    let v2 = view(&cfg2, Group::Status, Sort::Manual);
    let lanes2 = build_lanes(&cards, &v2);
    let p = plan_drop(&cards, &lanes2, &v2, "a", "todo", "rev", 0).unwrap();
    assert_eq!(p.edits, [Edit::Column { id: "rev".into(), status: None }]);
    assert_eq!(p.place, None);
}

#[test]
fn reordering_inside_a_column_only_places() {
    let cfg = Config::default();
    let cards = sample();
    let v = view(&cfg, Group::Status, Sort::Manual);
    let lanes = build_lanes(&cards, &v);
    // a, c, e -> drop `a` at index 1 (without itself: c, e) = before e
    let p = plan_drop(&cards, &lanes, &v, "a", "todo", "todo", 1).unwrap();
    assert!(p.edits.is_empty());
    assert_eq!(p.place, Some(Place::Before("e".into())));
    // other sort orders do not reorder
    let v = view(&cfg, Group::Status, Sort::Title);
    let lanes = build_lanes(&cards, &v);
    assert_eq!(plan_drop(&cards, &lanes, &v, "a", "todo", "todo", 1), None);
}

#[test]
fn dropping_changes_the_grouped_field() {
    let cfg = Config::default();
    let cards = sample();
    let v = view(&cfg, Group::Priority, Sort::Manual);
    let lanes = build_lanes(&cards, &v);
    let p = plan_drop(&cards, &lanes, &v, "a", "high", "low", 0).unwrap();
    assert_eq!(p.edits, [Edit::Priority(Some("low"))]);
    let p = plan_drop(&cards, &lanes, &v, "a", "high", "none", 0).unwrap();
    assert_eq!(p.edits, [Edit::Priority(None)]);

    let v = view(&cfg, Group::Assignee, Sort::Manual);
    let lanes = build_lanes(&cards, &v);
    let p = plan_drop(&cards, &lanes, &v, "c", "", "ana", 0).unwrap();
    assert_eq!(p.edits, [Edit::Assignee(Some("ana".into()))]);
    let p = plan_drop(&cards, &lanes, &v, "b", "ana", "", 0).unwrap();
    assert_eq!(p.edits, [Edit::Assignee(None)]);

    // tags: leaving one for another swaps them; to "no tag" only removes; from it only adds
    let v = view(&cfg, Group::Tag, Sort::Manual);
    let lanes = build_lanes(&cards, &v);
    let p = plan_drop(&cards, &lanes, &v, "a", "y", "x", 0).unwrap();
    assert_eq!(p.edits, [Edit::TagRemove("y".into())]); // already has x: nothing to add
    let p = plan_drop(&cards, &lanes, &v, "d", "x", "y", 0).unwrap();
    assert_eq!(p.edits, [Edit::TagRemove("x".into()), Edit::TagAdd("y".into())]);
    let p = plan_drop(&cards, &lanes, &v, "d", "x", "", 0).unwrap();
    assert_eq!(p.edits, [Edit::TagRemove("x".into())]);
    let p = plan_drop(&cards, &lanes, &v, "c", "", "y", 0).unwrap();
    assert_eq!(p.edits, [Edit::TagAdd("y".into())]);

    // due lanes write dates; overdue and done refuse drops; pages are read-only
    let v = view(&cfg, Group::Due, Sort::Manual);
    let lanes = build_lanes(&cards, &v);
    let p = plan_drop(&cards, &lanes, &v, "c", "none", "today", 0).unwrap();
    assert_eq!(p.edits, [Edit::Due(Some("2026-12-10".into()))]);
    let p = plan_drop(&cards, &lanes, &v, "b", "today", "none", 0).unwrap();
    assert_eq!(p.edits, [Edit::Due(None)]);
    assert_eq!(plan_drop(&cards, &lanes, &v, "c", "none", "overdue", 0), None);
}

#[test]
fn keyboard_moves() {
    let cfg = Config::default();
    let cards = sample();
    let v = view(&cfg, Group::Status, Sort::Manual);
    let lanes = build_lanes(&cards, &v);
    // Alt+Right on `c` (second of todo) goes to in_progress at the end
    let p = key_move(&cards, &lanes, &v, "c", "todo", Dir::Right).unwrap();
    assert_eq!(p.edits, [Edit::Column { id: "in_progress".into(), status: Some(Status::InProgress) }]);
    assert_eq!(p.place, Some(Place::After("b".into())));
    // Alt+Left from the first lane and Alt+Right from the last do nothing
    assert_eq!(key_move(&cards, &lanes, &v, "a", "todo", Dir::Left), None);
    assert_eq!(key_move(&cards, &lanes, &v, "d", "done", Dir::Right), None);
    // Alt+Down reorders inside the column; at the end nothing
    let p = key_move(&cards, &lanes, &v, "a", "todo", Dir::Down).unwrap();
    assert!(p.edits.is_empty());
    assert_eq!(p.place, Some(Place::Before("e".into()))); // index 1 of [c, e]
    assert_eq!(key_move(&cards, &lanes, &v, "e", "todo", Dir::Down), None);
    assert_eq!(key_move(&cards, &lanes, &v, "a", "todo", Dir::Up), None);
    let p = key_move(&cards, &lanes, &v, "c", "todo", Dir::Up).unwrap();
    assert_eq!(p.place, Some(Place::Before("a".into())));
    // other sort orders: up and down do nothing, left and right still move
    let vt = view(&cfg, Group::Status, Sort::Title);
    let lt = build_lanes(&cards, &vt);
    assert_eq!(key_move(&cards, &lt, &vt, "a", "todo", Dir::Down), None);
    assert!(key_move(&cards, &lt, &vt, "a", "todo", Dir::Right).is_some());
    // lanes that refuse drops are skipped over
    let vd = view(&cfg, Group::Due, Sort::Manual);
    let ld = build_lanes(&cards, &vd);
    let p = key_move(&cards, &ld, &vd, "a", "overdue", Dir::Right).unwrap();
    assert_eq!(p.edits, [Edit::Due(Some("2026-12-10".into()))]);
}

#[test]
fn quick_complete_follows_the_done_column() {
    let cfg = Config::default();
    let cards = sample();
    assert_eq!(toggle_done_edits(&cfg, &cards[0]), [Edit::Column { id: "done".into(), status: Some(Status::Done) }]);
    assert_eq!(toggle_done_edits(&cfg, &cards[3]), [Edit::Column { id: "todo".into(), status: Some(Status::Todo) }]);
    // a card in a custom column keeps its column
    let mut cfg2 = Config::default();
    cfg2.columns.push(Column { id: "rev".into(), title: "Rev".into(), color: None, limit: None, collapsed: false, hidden: false });
    let c = card("r", r#"{"title":"R","status":"todo","columnId":"rev"}"#);
    assert_eq!(toggle_done_edits(&cfg2, &c), [Edit::Status(Status::Done)]);
    // a board without a done column just flips the status
    let mut cfg3 = Config::default();
    cfg3.columns.pop();
    assert_eq!(toggle_done_edits(&cfg3, &cards[0]), [Edit::Status(Status::Done)]);
}

#[test]
fn a_card_created_in_a_lane_starts_with_its_value() {
    let t = new_task_text("Nueva", &edits_for_new_card(Group::Status, "in_progress", 0)).unwrap();
    let d = task_block::parse(&t).unwrap();
    assert_eq!((d.title.as_str(), d.status, d.column.as_deref()), ("Nueva", Status::InProgress, Some("in_progress")));
    let t = new_task_text("X", &edits_for_new_card(Group::Tag, "x", 0)).unwrap();
    assert_eq!(task_block::parse(&t).unwrap().tags, ["x"]);
    let t = new_task_text("Y", &edits_for_new_card(Group::Priority, "high", 0)).unwrap();
    assert!(task_block::parse(&t).unwrap().priority.is_some());
    assert_eq!(new_task_text("Z", &[]).unwrap(), r#"{"v":4,"title":"Z","status":"todo"}"#);
}

// ------------------------------------------------------------------ moving blocks

#[test]
fn block_moves_make_one_run() {
    let v: Vec<u32> = (0..8).collect();
    // move block 2 before 5: 0 1 3 4 2 5 6 7
    assert_eq!(moved_run(&v, 2, 3, 5), Some((2, 5, vec![3, 4, 2])));
    // move block 5 before 1: 0 5 1 2 3 4 6 7
    assert_eq!(moved_run(&v, 5, 6, 1), Some((1, 6, vec![5, 1, 2, 3, 4])));
    // a run of two (a block with a child) to the end
    assert_eq!(moved_run(&v, 1, 3, 8), Some((1, 8, vec![3, 4, 5, 6, 7, 1, 2])));
    // staying put
    assert_eq!(moved_run(&v, 2, 3, 2), None);
    assert_eq!(moved_run(&v, 2, 3, 3), None);
    assert_eq!(insertion_index(2, 3, 3, 4, true), None); // right before the next block: same place
    assert_eq!(insertion_index(2, 3, 2, 3, false), None);
    assert_eq!(insertion_index(2, 3, 6, 7, true), Some(6));
    assert_eq!(insertion_index(2, 3, 6, 8, false), Some(8));
    assert_eq!(insertion_index(6, 7, 2, 3, false), Some(3));
}

#[test]
fn pointer_geometry() {
    let spans = [(0., 200.), (212., 412.), (424., 624.)];
    assert_eq!(lane_at(&spans, 100.), Some(0));
    assert_eq!(lane_at(&spans, 206.), Some(0)); // in the gap: the nearer lane
    assert_eq!(lane_at(&spans, 208.), Some(1));
    assert_eq!(lane_at(&spans, -50.), Some(0));
    assert_eq!(lane_at(&spans, 900.), Some(2));
    assert_eq!(lane_at(&[], 5.), None);
    let mids = [30., 90., 150.];
    assert_eq!(target_index(&mids, 10.), 0);
    assert_eq!(target_index(&mids, 100.), 2);
    assert_eq!(target_index(&mids, 400.), 3);
    assert_eq!(target_index(&[], 40.), 0);
    assert_eq!(edge_scroll(300., 0., 600., 40., 20.), 0.);
    assert!(edge_scroll(5., 0., 600., 40., 20.) < 0.);
    assert!(edge_scroll(598., 0., 600., 40., 20.) > 18.);
    assert!(edge_scroll(-30., 0., 600., 40., 20.) >= -20.);
}

#[test]
fn alt_arrows_are_the_keyboard_alternative() {
    assert_eq!(dir_for_key("left", true, false, false), Some(Dir::Left));
    assert_eq!(dir_for_key("down", true, false, false), Some(Dir::Down));
    assert_eq!(dir_for_key("left", false, false, false), None);
    assert_eq!(dir_for_key("left", true, true, false), None);
    assert_eq!(dir_for_key("a", true, false, false), None);
}

#[test]
fn a_drop_on_the_page_is_one_undo_step() {
    use crate::doc::Doc;
    use crate::kanban_view::drop_on_doc;
    use crate::model::prepare_blocks;
    use folio_core::Block;
    let task = |i: usize, col: &str, depth: u32| Block {
        id: format!("p_{i}"),
        kind: "task".into(),
        text: format!(r#"{{"columnId":"{col}","status":"{col}","title":"t{i}","v":4}}"#),
        depth,
        checked: None,
        extra: serde_json::Map::new(),
    };
    let blocks = vec![
        Block { id: "p_h".into(), kind: "kanban".into(), text: String::new(), depth: 0, checked: None, extra: serde_json::Map::new() },
        task(1, "todo", 0),
        task(2, "todo", 0),
        task(3, "in_progress", 0),
        task(4, "done", 0),
    ];
    let mut doc = Doc::new(prepare_blocks(blocks), None);
    let order = |d: &Doc| d.blocks.iter().map(|b| b.id.clone()).collect::<Vec<_>>();
    let texts = |d: &Doc| d.blocks.iter().map(|b| b.source.clone()).collect::<Vec<_>>();
    let (ids0, texts0) = (order(&doc), texts(&doc));
    // Task 1 goes to "En progreso", before task 3: status, column and place in one step.
    let plan = DropPlan {
        key: "p_1".into(),
        edits: vec![Edit::Column { id: "in_progress".into(), status: Some(Status::InProgress) }],
        place: Some(Place::Before("p_3".into())),
    };
    assert!(drop_on_doc(&mut doc, &plan, 10));
    assert_eq!(order(&doc), ["p_h", "p_2", "p_1", "p_3", "p_4"]);
    assert!(doc.blocks[2].source.contains(r#""status":"in_progress""#));
    assert!(doc.undo().is_some());
    assert_eq!((order(&doc), texts(&doc)), (ids0.clone(), texts0.clone()), "one undo restores order and text");
    // A drop without a place only rewrites the text (also one step).
    let plan = DropPlan { key: "p_4".into(), edits: vec![Edit::Column { id: "todo".into(), status: Some(Status::Todo) }], place: None };
    assert!(drop_on_doc(&mut doc, &plan, 20));
    assert!(doc.blocks[4].source.contains(r#""status":"todo""#));
    assert_eq!(order(&doc), ids0);
    assert!(doc.undo().is_some());
    assert_eq!(texts(&doc), texts0);
}
