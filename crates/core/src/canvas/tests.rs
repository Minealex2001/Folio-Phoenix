use super::*;

/// What the old app writes (`FolioCanvasData.encode`), plus keys it does not know.
const OLD: &str = r##"{"nodes":[{"id":"a","type":"text","x":10.0,"y":20.0,"width":200.0,"height":120.0,"text":"Hola","shapeType":"rectangle","color":"#FFF9C4","futureKey":{"k":1}},{"id":"b","type":"shape","x":300.0,"y":20.0,"width":160.0,"height":100.0,"shapeType":"diamond","locked":true,"rotation":0.5,"groupId":"g"},{"id":"c","type":"folioBlock","x":0.0,"y":300.0,"width":260.0,"height":140.0,"shapeType":"rectangle","folioBlockType":"todo","folioBlockText":"Comprar","folioBlockChecked":true,"groupId":"g"},{"id":"f","type":"frame","x":-50.0,"y":-50.0,"width":420.0,"height":300.0,"text":"Marco","shapeType":"rectangle","color":"#00000000","frameChildIds":["a"]},{"id":"z","type":"hologram","x":0.0,"y":0.0,"width":10.0,"height":10.0,"shapeType":"star"}],"edges":[{"id":"e1","fromNodeId":"a","toNodeId":"b","label":"sí","style":"bezier","cp1x":1.0,"cp1y":2.0,"cp2x":3.0,"cp2y":4.0},{"id":"e2","fromNodeId":"b","toNodeId":"c","style":"straight","color":"#FF0000","weight":3}],"strokes":[{"id":"s1","points":[{"x":0.0,"y":0.0},{"x":10.0,"y":10.0}],"color":"#000000","strokeWidth":2.5,"kind":"highlighter","pressures":[0.5,0.7]}],"groups":[{"id":"g","name":"Par","childNodeIds":["b","c"]}],"viewportX":-12.5,"viewportY":7.0,"viewportScale":1.5,"collabContentVersion":3,"theme":"dark"}"##;

#[test]
fn reads_and_writes_the_old_json_exactly() {
    let d = CanvasData::parse(OLD).unwrap();
    assert_eq!(d.nodes.len(), 5);
    assert_eq!(d.nodes[1].shape, ShapeType::Diamond);
    assert!(d.nodes[1].locked);
    assert_eq!(d.nodes[2].folio_block_checked, Some(true));
    assert_eq!(d.nodes[4].ty, NodeType::Other("hologram".into()));
    assert_eq!(d.edges[0].style, EdgeStyle::Bezier);
    assert_eq!(d.strokes[0].kind, StrokeKind::Highlighter);
    assert_eq!(d.viewport_scale, 1.5);
    // Same JSON back, key for key (unknown keys included).
    let a: serde_json::Value = serde_json::from_str(OLD).unwrap();
    let b: serde_json::Value = serde_json::from_str(&d.encode()).unwrap();
    assert_eq!(a, b);
    assert_eq!(d.encode(), OLD, "same order and number format as the old app");
}

#[test]
fn defaults_are_left_out_like_the_old_app() {
    let mut d = CanvasData::default();
    d.nodes.push(Node::new("n", NodeType::Text));
    let j = d.encode();
    assert_eq!(j, r#"{"nodes":[{"id":"n","type":"text","x":0.0,"y":0.0,"width":200.0,"height":120.0,"shapeType":"rectangle"}],"edges":[],"strokes":[],"viewportX":0.0,"viewportY":0.0,"viewportScale":1.0}"#);
    assert_eq!(CanvasData::parse("").unwrap(), CanvasData::default());
    assert_eq!(CanvasData::parse("  ").unwrap(), CanvasData::default());
    assert!(CanvasData::parse("hola").is_err());
    assert!(CanvasData::parse(r#"{"nodes":3}"#).is_err());
    assert!(CanvasData::parse(r#"{"edges":[{"id":"x"}]}"#).is_err());
}

#[test]
fn undo_and_redo_steps() {
    let mut doc = CanvasDoc::new(CanvasData::default());
    let a = doc.add_node(Node::new("a", NodeType::Text));
    let mut b = Node::new("b", NodeType::Shape);
    b.x = 400.;
    doc.add_node(b);
    assert!(doc.add_edge("a", "b", EdgeStyle::Arrow).is_some());
    assert!(doc.add_edge("a", "b", EdgeStyle::Arrow).is_none(), "no duplicates");
    assert!(doc.add_edge("a", "a", EdgeStyle::Arrow).is_none(), "no loops");
    // A drag is one step.
    doc.checkpoint();
    doc.move_by(std::slice::from_ref(&a), 5., 5.);
    doc.move_by(std::slice::from_ref(&a), 5., 5.);
    assert!(doc.commit());
    assert_eq!(doc.data.node("a").unwrap().x, 10.);
    assert!(doc.undo());
    assert_eq!(doc.data.node("a").unwrap().x, 0.);
    assert!(doc.redo());
    assert_eq!(doc.data.node("a").unwrap().x, 10.);
    // A gesture that changes nothing leaves no step; a cancelled one goes back.
    doc.checkpoint();
    assert!(!doc.commit());
    doc.checkpoint();
    doc.move_by(std::slice::from_ref(&a), 100., 0.);
    doc.cancel();
    assert_eq!(doc.data.node("a").unwrap().x, 10.);
    // Deleting a node takes its connectors.
    assert!(doc.delete(std::slice::from_ref(&a), &[]));
    assert!(doc.data.edges.is_empty());
    assert!(doc.undo());
    assert_eq!(doc.data.edges.len(), 1);
}

#[test]
fn groups_frames_and_locks() {
    let mut doc = CanvasDoc::new(CanvasData::parse(OLD).unwrap());
    // "b" is locked: a move of the group carries only "c".
    assert_eq!(doc.move_set(&["c".into()]), vec!["c".to_string()]);
    assert_eq!(doc.select_set("c"), vec!["b".to_string(), "c".to_string()]);
    // The frame carries its children and whatever lies wholly inside it ("z", not in its list).
    assert_eq!(doc.move_set(&["f".into()]), vec!["a".to_string(), "f".to_string(), "z".to_string()]);
    // Locked nodes are not deleted; deleting "c" dissolves the two-node group.
    doc.delete(&["b".into(), "c".into()], &[]);
    assert!(doc.data.node("b").is_some());
    assert!(doc.data.node("b").unwrap().group_id.is_none());
    assert!(doc.data.groups.is_empty());
    // Group and ungroup.
    doc.set_locked(&["b".into()], false);
    let g = doc.group(&["a".into(), "b".into()]).unwrap();
    assert_eq!(doc.data.groups.last().unwrap().id, g);
    assert!(doc.ungroup(&["a".into()]));
    assert!(doc.data.groups.is_empty());
    // Moving "a" out of the frame takes it out of the frame's list.
    doc.checkpoint();
    doc.move_by(&["a".into()], 2000., 0.);
    doc.refit_frames(&["a".into()]);
    doc.commit();
    assert!(doc.data.node("f").unwrap().frame_child_ids.is_empty());
}

#[test]
fn duplicate_and_order() {
    let mut doc = CanvasDoc::new(CanvasData::parse(OLD).unwrap());
    doc.set_locked(&["b".into()], false);
    let copies = doc.duplicate(&["a".into(), "b".into()], 24.);
    assert_eq!(copies.len(), 2);
    let n = doc.data.node(&copies[0]).unwrap();
    assert_eq!((n.x, n.y, n.text.as_str()), (34., 44., "Hola"));
    // The connector between the two came along, with its handles moved.
    let e = doc.data.edges.iter().find(|e| e.from_node_id == copies[0]).unwrap();
    assert_eq!(e.to_node_id, copies[1]);
    assert_eq!(e.cp1x, Some(25.));
    doc.reorder(&["a".into()], false);
    assert_eq!(doc.data.nodes[0].id, "a");
    doc.reorder(&["a".into()], true);
    assert_eq!(doc.data.nodes.last().unwrap().id, "a");
}

#[test]
fn resize_keeps_the_opposite_corner_even_rotated() {
    let mut n = Node::new("n", NodeType::Shape);
    n.x = 100.;
    n.y = 100.;
    n.width = 100.;
    n.height = 50.;
    let r = edit::resized(&n, Handle::SE, (20., 10.), false);
    assert_eq!((r.x, r.y, r.width, r.height), (100., 100., 120., 60.));
    let r = edit::resized(&n, Handle::NW, (500., 500.), false);
    assert_eq!((r.width, r.height), (edit::MIN_SIDE, edit::MIN_SIDE));
    n.rotation = 0.7;
    let before = geom::node_corners(&n)[0];
    let r = edit::resized(&n, Handle::SE, (30., -12.), false);
    let after = geom::node_corners(&r)[0];
    assert!((before.0 - after.0).abs() < 1e-6 && (before.1 - after.1).abs() < 1e-6);
}

#[test]
fn hits_and_camera() {
    let d = CanvasData::parse(OLD).unwrap();
    let doc = CanvasDoc::new(d);
    assert_eq!(doc.node_at((50., 50.), 0.).as_deref(), Some("a"));
    // Inside the frame but on nothing: the frame is not picked; on its edge it is.
    assert_eq!(doc.node_at((300., 200.), 0.), None);
    assert_eq!(doc.node_at((-50., 100.), 2.).as_deref(), Some("f"));
    // ... but its empty background picks it through `frame_at` (and nothing outside it does).
    assert_eq!(doc.frame_at((300., 200.)).as_deref(), Some("f"));
    assert_eq!(doc.frame_at((5000., 5000.)), None);
    // The diamond's corner is outside the diamond.
    let mut flat = doc.data.node("b").unwrap().clone();
    flat.rotation = 0.;
    assert!(!geom::hit_node(&flat, (302., 22.), 0.));
    assert!(geom::hit_node(&flat, (380., 70.), 0.));
    assert!(doc.edge_at((0., 0.), 3.).is_none());

    let mut cam = Camera { x: 0., y: 0., scale: 1. };
    let p = cam.to_canvas((200., 100.));
    cam.zoom_at(2., (200., 100.));
    let q = cam.to_canvas((200., 100.));
    assert!((p.0 - q.0).abs() < 1e-9 && (p.1 - q.1).abs() < 1e-9);
    cam.zoom_at(1000., (0., 0.));
    assert_eq!(cam.scale, MAX_SCALE);
    let fit = Camera::fit(&Rect::new(0., 0., 1000., 500.), 500., 500., 0., 4.);
    assert_eq!(fit.scale, 0.5);
    assert_eq!(fit.to_screen((500., 250.)), (250., 250.));
}

#[test]
fn eraser_takes_strokes_it_touches() {
    let mut doc = CanvasDoc::new(CanvasData::default());
    doc.add_stroke(vec![Pt { x: 0., y: 0. }, Pt { x: 100., y: 0. }], "#000000", 2., StrokeKind::Ink);
    doc.add_stroke(vec![Pt { x: 0., y: 500. }, Pt { x: 100., y: 500. }], "#000000", 2., StrokeKind::Ink);
    assert_eq!(doc.erase_along(&[(50., 10.)], 14.), 1);
    assert_eq!(doc.data.strokes.len(), 1);
    assert_eq!(doc.erase_along(&[(50., 300.)], 14.), 0);
    doc.undo();
    assert_eq!(doc.data.strokes.len(), 2);
}

#[test]
fn templates_search_and_svg() {
    for t in Template::ALL {
        let d = template(t);
        assert!(!d.nodes.is_empty(), "{}", t.label());
        for e in &d.edges {
            assert!(d.node(&e.from_node_id).is_some() && d.node(&e.to_node_id).is_some());
        }
    }
    let mut doc = CanvasDoc::new(CanvasData::default());
    let ids = doc.insert(template(Template::Flowchart), (0., 0.));
    assert_eq!(ids.len(), 5);
    let c = doc.data.content_bounds().unwrap().center();
    assert!(c.0.abs() < 1. && c.1.abs() < 1., "centred on the point asked for");
    assert_eq!(doc.data.search("decision").len(), 1, "accents do not matter");
    assert_eq!(doc.data.search("sí").len(), 2, "a label finds both ends");
    let svg = to_svg(&doc.data, &SvgStyle::default(), 24., &|_| None);
    assert!(svg.starts_with("<?xml") && svg.contains("¿Decisión?") && svg.contains("<polygon"));
    assert!(doc.data.plain_text().contains("Inicio\nProceso"));
    assert_eq!(svg::wrap("uno dos tres", 14. * 0.55 * 7., 14.), vec!["uno dos", "tres"]);
}

#[test]
fn colours() {
    assert_eq!(parse_hex("#FF0000"), Some((1., 0., 0., 1.)));
    assert_eq!(parse_hex("#00000000").map(|c| c.3), Some(0.));
    assert_eq!(parse_hex("nope"), None);
    assert_eq!(to_hex(1., 0.5, 0.), "#FF8000");
    assert!(dark_text_on(1., 0.98, 0.77, 1.));
    assert!(!dark_text_on(0.1, 0.1, 0.1, 1.));
}

#[test]
fn connectors_touch_the_shape() {
    let mut n = Node::new(String::from("d"), NodeType::Shape);
    n.shape = ShapeType::Diamond;
    (n.x, n.y, n.width, n.height) = (0., 0., 100., 100.);
    // Towards the bottom-right corner of the box: the diamond's side, not the box corner.
    let p = geom::edge_anchor(&n, (200., 200.));
    assert!((p.0 - 75.).abs() < 1e-6 && (p.1 - 75.).abs() < 1e-6, "{p:?}");
    // A plain box is unchanged (the old app's anchor).
    n.shape = ShapeType::Rectangle;
    let p = geom::edge_anchor(&n, (50., 300.));
    assert!((p.0 - 50.).abs() < 1e-6 && (p.1 - 100.).abs() < 1e-6, "{p:?}");
}

#[test]
fn copy_and_paste_keep_connectors_groups_frames_and_strokes() {
    let mut doc = CanvasDoc::new(CanvasData::parse(OLD).unwrap());
    // b and c are a group joined by e2; f is a frame holding a.
    let clip = doc.copy(&["b".into(), "c".into(), "f".into()], &["s1".into()]).unwrap();
    let ids: Vec<&str> = clip.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, ["a", "b", "c", "f"], "the frame brings what it holds");
    assert_eq!(clip.edges.len(), 2, "a→b and b→c are both inside the clip");
    assert_eq!(clip.groups.len(), 1);
    assert_eq!(clip.strokes.len(), 1);
    // Through the clipboard text and back.
    let text = clip::encode(&clip);
    assert!(text.contains(clip::MARK));
    let back = clip::decode(&text).unwrap();
    assert_eq!(back, clip);
    assert!(clip::decode("hola").is_none());
    assert!(clip::decode(r#"{"nodes":[]}"#).is_none());
    // Pasting: fresh ids, moved, one undo step, everything remapped.
    let before = doc.data.clone();
    let (nodes, strokes) = doc.paste(&back, (100., 50.));
    assert_eq!(nodes.len(), 4);
    assert_eq!(strokes.len(), 1);
    assert_eq!(doc.data.nodes.len(), before.nodes.len() + 4);
    for id in &nodes {
        assert!(before.node(id).is_none(), "new ids");
        assert!(!doc.data.node(id).unwrap().locked, "pasted nodes are unlocked");
    }
    let new_edges: Vec<&Edge> = doc.data.edges.iter().filter(|e| nodes.contains(&e.from_node_id)).collect();
    assert_eq!(new_edges.len(), 2);
    assert!(new_edges.iter().all(|e| nodes.contains(&e.to_node_id)));
    let bez = new_edges.iter().find(|e| e.style == EdgeStyle::Bezier).unwrap();
    assert_eq!((bez.cp1x, bez.cp1y), (Some(101.), Some(52.)));
    let pasted_b = doc.data.nodes.iter().find(|n| nodes.contains(&n.id) && n.shape == ShapeType::Diamond).unwrap();
    assert_eq!((pasted_b.x, pasted_b.y), (400., 70.));
    let g = pasted_b.group_id.clone().unwrap();
    assert_ne!(g, "g");
    assert_eq!(doc.data.groups.iter().find(|x| x.id == g).unwrap().child_node_ids.len(), 2);
    let frame = doc.data.nodes.iter().find(|n| nodes.contains(&n.id) && n.ty == NodeType::Frame).unwrap();
    assert_eq!(frame.frame_child_ids.len(), 1);
    assert!(nodes.contains(&frame.frame_child_ids[0]));
    let s = doc.data.strokes.iter().find(|s| s.id == strokes[0]).unwrap();
    assert_eq!((s.points[1].x, s.points[1].y), (110., 60.));
    // A second paste gives another copy; undo takes one paste away.
    doc.paste(&back, (124., 74.));
    assert_eq!(doc.data.nodes.len(), before.nodes.len() + 8);
    assert!(doc.undo());
    assert!(doc.undo());
    assert_eq!(doc.data, before);
}

#[test]
fn clip_plain_text_reads_well() {
    let doc = CanvasDoc::new(CanvasData::parse(OLD).unwrap());
    let clip = doc.copy(&["a".into(), "c".into()], &[]).unwrap();
    assert_eq!(clip::plain_text(&clip), "Hola\n[x] Comprar");
    let strokes = doc.copy(&[], &["s1".into()]).unwrap();
    assert_eq!(clip::plain_text(&strokes), "[Lienzo: 1 trazo]");
    assert!(doc.copy(&[], &[]).is_none());
}

#[test]
fn cut_takes_strokes_and_nodes_in_one_step() {
    let mut doc = CanvasDoc::new(CanvasData::parse(OLD).unwrap());
    let before = doc.data.clone();
    assert!(doc.delete_all(&["a".into()], &[], &["s1".into()]));
    assert!(doc.data.strokes.is_empty());
    assert!(doc.data.node("a").is_none());
    assert!(doc.undo());
    assert_eq!(doc.data, before);
}

#[test]
fn strokes_are_picked_and_moved() {
    let mut doc = CanvasDoc::new(CanvasData::parse(OLD).unwrap());
    assert_eq!(doc.stroke_at((5., 5.), 1.).as_deref(), Some("s1"));
    assert_eq!(doc.stroke_at((50., 5.), 1.), None);
    assert_eq!(doc.strokes_in(&Rect::new(-1., -1., 3., 3.)), vec!["s1".to_string()]);
    assert!(doc.strokes_in(&Rect::new(100., 100., 3., 3.)).is_empty());
    doc.checkpoint();
    doc.move_strokes(&["s1".into()], 5., 5.);
    assert!(doc.commit());
    assert_eq!(doc.data.strokes[0].points[0].x, 5.);
}

#[test]
fn todo_box_hit_follows_rotation() {
    let d = CanvasData::parse(OLD).unwrap();
    let mut c = d.node("c").unwrap().clone();
    assert!(geom::is_todo(&c));
    // Box at (10, 310)..(26, 326).
    assert!(geom::hit_todo_box(&c, (18., 318.), 0.));
    assert!(!geom::hit_todo_box(&c, (60., 318.), 0.));
    c.rotation = std::f64::consts::PI;
    // Turned half way, the box is at the opposite corner.
    assert!(!geom::hit_todo_box(&c, (18., 318.), 0.));
    assert!(geom::hit_todo_box(&c, (260. - 18., 300. + 140. - 18.), 0.));
    assert!(!geom::is_todo(d.node("a").unwrap()));
}

#[test]
fn new_cards_sides_ends_and_presets_round_trip() {
    let src = r##"{"nodes":[{"id":"p","type":"page","x":0.0,"y":0.0,"width":230.0,"height":240.0,"text":"Diseño","shapeType":"rectangle","color":"#8FBF6A","pageId":"abc","colorPreset":"4"},{"id":"l","type":"link","x":400.0,"y":0.0,"width":260.0,"height":210.0,"shapeType":"rectangle","url":"https://jsoncanvas.org","linkTitle":"JSON Canvas"},{"id":"f","type":"file","x":0.0,"y":400.0,"width":220.0,"height":120.0,"shapeType":"rectangle","file":"attachments/x.pdf","fileName":"Guía.pdf","fileSize":1234}],"edges":[{"id":"e","fromNodeId":"p","toNodeId":"l","style":"arrow","color":"#5FB8C2","fromSide":"right","toSide":"left","fromEnd":"arrow","toEnd":"none","colorPreset":"5"},{"id":"e2","fromNodeId":"p","toNodeId":"f","style":"arrow","fromSide":"diagonal"}],"strokes":[],"viewportX":0.0,"viewportY":0.0,"viewportScale":1.0}"##;
    let d = CanvasData::parse(src).unwrap();
    assert_eq!(d.encode(), src, "new keys are written back where they were");
    assert_eq!(d.nodes[0].ty, NodeType::Page);
    assert_eq!(d.nodes[0].page_id(), Some("abc"));
    assert_eq!(d.nodes[0].preset().map(|p| p.name), Some("Verde"));
    assert_eq!(d.nodes[1].ty, NodeType::Link);
    assert_eq!(d.nodes[2].ty, NodeType::File);
    let e = &d.edges[0];
    assert_eq!((e.from_side(), e.to_side()), (Some(Side::Right), Some(Side::Left)));
    assert_eq!(e.arrows(), (true, false));
    assert_eq!(d.edges[1].from_side(), None, "an unknown side is kept but not used");
    // Old edges keep the old arrow rule.
    let old = CanvasData::parse(OLD).unwrap();
    assert_eq!(old.edges[0].arrows(), (false, true));
    assert_eq!(old.edges[1].arrows(), (false, false));
    // Search reaches the new cards' text.
    assert_eq!(d.search("json canvas"), ["l"]);
    assert_eq!(d.search("guía"), ["f"]);
}

#[test]
fn colour_choices_keep_a_hex_for_the_old_app() {
    let mut n = Node::new("n", NodeType::Text);
    n.set_color_choice(&ColorChoice::Preset("1"));
    assert_eq!(n.color.as_deref(), Some("#E5735F"));
    assert_eq!(n.ex(PRESET_KEY), Some("1"));
    n.set_color_choice(&ColorChoice::Custom("#123456".into()));
    assert_eq!((n.color.as_deref(), n.preset()), (Some("#123456"), None));
    n.set_color_choice(&ColorChoice::None);
    assert_eq!((n.color.clone(), n.extra.is_empty()), (None, true));
}

#[test]
fn side_anchors_and_nearest_sides() {
    let mut a = Node::new("a", NodeType::Text);
    a.width = 200.;
    a.height = 100.;
    assert_eq!(geom::side_point(&a, Side::Top), (100., 0.));
    assert_eq!(geom::side_point(&a, Side::Right), (200., 50.));
    assert_eq!(geom::side_point(&a, Side::Bottom), (100., 100.));
    assert_eq!(geom::side_point(&a, Side::Left), (0., 50.));
    assert_eq!(geom::nearest_side(&a, (190., 40.)), Side::Right);
    assert_eq!(geom::nearest_side(&a, (90., 95.)), Side::Bottom);
    assert_eq!(geom::facing_side(&a, (100., -500.)), Side::Top);
    // Turned a quarter: its right side faces down.
    a.rotation = std::f64::consts::FRAC_PI_2;
    let p = geom::side_point(&a, Side::Right);
    assert!((p.0 - 100.).abs() < 1e-9 && (p.1 - 150.).abs() < 1e-9, "{p:?}");
    a.rotation = 0.;
    // A side connector leaves square to its side and ends at the other card's side.
    let mut b = Node::new("b", NodeType::Text);
    b.x = 400.;
    let mut doc = CanvasDoc::new(CanvasData { nodes: vec![a, b], ..Default::default() });
    let e = doc.add_edge_sides("a", Side::Right, "b", Side::Left, EdgeStyle::Arrow).unwrap();
    assert!(doc.add_edge_sides("a", Side::Right, "b", Side::Left, EdgeStyle::Arrow).is_none());
    let (_, path) = geom::edge_paths(&doc.data).into_iter().next().unwrap();
    assert_eq!(path.start(), (200., 50.));
    assert_eq!(path.end(), (400., 60.));
    let EdgePath::Cubic { c1, c2, .. } = path else { panic!() };
    assert!(c1.0 > 200. && c1.1 == 50. && c2.0 < 400. && c2.1 == 60.);
    // Ends: one undo step.
    assert!(doc.edit_edges(std::slice::from_ref(&e), |x| x.set_arrows(true, true)));
    assert_eq!(doc.data.edges[0].arrows(), (true, true));
    assert!(doc.undo());
    assert_eq!(doc.data.edges[0].arrows(), (false, true));
}

#[test]
fn a_frame_carries_what_lies_inside_it_and_takes_it_in() {
    let src = r#"{"nodes":[{"id":"f","type":"frame","x":0,"y":0,"width":400,"height":300,"text":"G"},{"id":"in","type":"text","x":20,"y":20,"width":100,"height":80,"text":"a"},{"id":"half","type":"text","x":350,"y":20,"width":100,"height":80,"text":"b"},{"id":"out","type":"text","x":600,"y":20,"width":100,"height":80,"text":"c"}],"edges":[]}"#;
    let mut doc = CanvasDoc::new(CanvasData::parse(src).unwrap());
    let ids = doc.move_set(&["f".into()]);
    assert_eq!(ids, vec!["f".to_string(), "in".to_string()]);
    doc.checkpoint();
    doc.move_by(&ids, 50., 10.);
    doc.refit_frames(&ids);
    assert!(doc.commit());
    let n = doc.data.node("in").unwrap();
    assert_eq!((n.x, n.y), (70., 30.));
    assert_eq!(doc.data.node("half").unwrap().x, 350.);
    assert_eq!(doc.data.node("f").unwrap().frame_child_ids, vec!["in".to_string()]);
    // One undo step puts everything back.
    assert!(doc.undo());
    assert_eq!(doc.data.node("in").unwrap().x, 20.);
    assert_eq!(doc.data.node("f").unwrap().x, 0.);
}

#[test]
fn a_pen_pressed_harder_is_wider() {
    let pts = |n: usize| (0..n).map(|i| Pt { x: i as f64, y: 0. }).collect::<Vec<_>>();
    let mut s = Stroke { id: "a".into(), points: pts(5), color: "#000000".into(), stroke_width: 2., kind: StrokeKind::Ink, pressures: Some(vec![0.5, 0.5, 0.5, 1., 1.]), extra: Default::default() };
    let r = s.runs();
    assert_eq!(r.iter().map(|(w, p)| (*w, p.len())).collect::<Vec<_>>(), [(2., 3), (3.2, 3)]);
    assert_eq!(r[0].1.last(), r[1].1.first(), "one goes on from the other");
    // Not one for each point (another app's), or a highlighter: as before.
    s.pressures = Some(vec![1.]);
    assert_eq!(s.runs(), [(2., &s.points[..])]);
    s.pressures = Some(vec![1.; 5]);
    s.kind = StrokeKind::Highlighter;
    assert_eq!(s.runs().len(), 1);
}
