use folio_core::*;
use std::fs;
use std::path::Path;

fn page(repo: &Path, id: &str, meta: &str, blocks: Option<&str>) {
    let d = repo.join("pages").join(&id[..2]).join(id);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("meta.json"), meta).unwrap();
    if let Some(b) = blocks {
        fs::write(d.join("blocks.jsonl"), b).unwrap();
    }
}

fn meta(id: &str, parent: Option<&str>, trashed: bool) -> String {
    let p = parent.map(|p| format!(r#","parentId":"{p}""#)).unwrap_or_default();
    let t = if trashed { r#","trashedAt":"2024-01-01T00:00:00.000Z""# } else { "" };
    format!(r#"{{"id":"{id}","title":"T {id}"{p}{t}}}"#)
}

fn ids(v: &[PageTreeEntry]) -> Vec<(String, u32)> {
    v.iter().map(|e| (e.meta.id.clone(), e.depth)).collect()
}

fn pairs(v: &[(&str, u32)]) -> Vec<(String, u32)> {
    v.iter().map(|(a, b)| (a.to_string(), *b)).collect()
}

#[test]
fn tree_order_depth_orphans_trashed() {
    let t = tempfile::tempdir().unwrap();
    let r = t.path();
    fs::write(r.join("tree.json"), r#"{"":["p-b","p-a"],"p-b":["p-d","p-c"]}"#).unwrap();
    page(r, "p-a", &meta("p-a", None, false), None);
    page(r, "p-b", &meta("p-b", None, false), None);
    page(r, "p-c", &meta("p-c", Some("p-b"), false), None);
    page(r, "p-d", &meta("p-d", Some("p-b"), false), None);
    page(r, "p-t", &meta("p-t", None, true), None);
    page(r, "p-orphan", &meta("p-orphan", None, false), None);
    // child of a trashed page: promoted to root
    page(r, "p-x", &meta("p-x", Some("p-t"), false), None);
    let v = Vault::open(r).unwrap();
    let got = ids(&v.page_tree().unwrap());
    assert_eq!(
        got,
        pairs(&[("p-b", 0), ("p-d", 1), ("p-c", 1), ("p-a", 0), ("p-orphan", 0), ("p-x", 0)])
    );
}

#[test]
fn duplicates_many_parents_and_cycles() {
    let t = tempfile::tempdir().unwrap();
    let r = t.path();
    // every key lists every page, with duplicates
    fs::write(
        r.join("tree.json"),
        r#"{"":["p-a","p-a","p-b","p-c","p-d"],"p-a":["p-a","p-b","p-c","p-d","p-b"],"p-b":["p-a","p-b","p-c","p-d"],"p-c":["p-a","p-b","p-c","p-d"]}"#,
    )
    .unwrap();
    page(r, "p-a", &meta("p-a", None, false), None);
    page(r, "p-b", &meta("p-b", Some("p-a"), false), None);
    page(r, "p-c", &meta("p-c", Some("p-b"), false), None);
    // cycle d <-> e, and self-parent f
    page(r, "p-d", &meta("p-d", Some("p-e"), false), None);
    page(r, "p-e", &meta("p-e", Some("p-d"), false), None);
    page(r, "p-f", &meta("p-f", Some("p-f"), false), None);
    let got = ids(&Vault::open(r).unwrap().page_tree().unwrap());
    assert_eq!(got.len(), 6);
    assert_eq!(&got[..3], &pairs(&[("p-a", 0), ("p-b", 1), ("p-c", 2)])[..]);
    let mut seen: Vec<_> = got.iter().map(|g| g.0.clone()).collect();
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 6);
    assert!(got.contains(&("p-d".to_string(), 0)));
    assert!(got.contains(&("p-e".to_string(), 1)));
    assert!(got.contains(&("p-f".to_string(), 0)));
}

#[test]
fn missing_tree_json_and_display_name() {
    let t = tempfile::tempdir().unwrap();
    let r = t.path();
    page(r, "p-a", &meta("p-a", None, false), None);
    let v = Vault::open(r).unwrap();
    assert_eq!(v.page_tree().unwrap().len(), 1);
    assert_eq!(v.display_name(), None);
    fs::create_dir_all(r.join("vault")).unwrap();
    fs::write(r.join("vault/meta.json"), r#"{"displayName":"Mine"}"#).unwrap();
    assert_eq!(v.display_name().as_deref(), Some("Mine"));
    assert!(Vault::open(r.join("nope")).is_err());
}

#[test]
fn blocks_roundtrip_and_errors() {
    let t = tempfile::tempdir().unwrap();
    let r = t.path();
    let l1 = r#"{"appearance":{"a":[1,2,{"x":null}]},"depth":2,"id":"p-a_b0","text":"héllo 😀","type":"paragraph","zzz":1.5}"#;
    let l2 = r#"{"checked":true,"id":"p-a_b1","text":"","type":"todo"}"#;
    let l3 = r#"{"codeLanguage":"rust","id":"p-a_b2","text":"fn main(){}","type":"code"}"#;
    page(r, "p-a", &meta("p-a", None, false), Some(&format!("{l1}\n\n{l2}\r\n{l3}\n")));
    let v = Vault::open(r).unwrap();
    let blocks = v.load_blocks("p-a").unwrap();
    assert_eq!(blocks.len(), 3);
    assert_eq!(blocks[0].depth, 2);
    assert_eq!(blocks[1].checked, Some(true));
    assert!(blocks[0].extra.contains_key("zzz"));
    for (b, l) in blocks.iter().zip([l1, l2, l3]) {
        assert_eq!(block_to_canonical_json(b), l);
    }
    // sorted even when input is not
    let b: Block = serde_json::from_str(r#"{"type":"h1","text":"x","id":"i","b":{"z":1,"a":2}}"#).unwrap();
    assert_eq!(block_to_canonical_json(&b), r#"{"b":{"a":2,"z":1},"id":"i","text":"x","type":"h1"}"#);
    // depth 0 omitted
    let b: Block = serde_json::from_str(r#"{"id":"i","type":"h1","depth":0}"#).unwrap();
    assert_eq!(block_to_canonical_json(&b), r#"{"id":"i","text":"","type":"h1"}"#);

    // missing blocks file -> empty
    page(r, "p-b", &meta("p-b", None, false), None);
    assert!(v.load_blocks("p-b").unwrap().is_empty());
    // malformed line names file and line
    page(r, "p-c", &meta("p-c", None, false), Some(&format!("{l2}\n{{bad\n")));
    let e = format!("{:#}", v.load_blocks("p-c").unwrap_err());
    assert!(e.contains("blocks.jsonl") && e.contains("line 2"), "{e}");
    assert!(v.load_blocks("../x").is_err());
}

#[test]
fn discovery() {
    let t = tempfile::tempdir().unwrap();
    fs::create_dir_all(t.path().join("v1/repo")).unwrap();
    fs::write(t.path().join("v1/repo/tree.json"), "{}").unwrap();
    fs::create_dir_all(t.path().join("v2/repo")).unwrap();
    fs::create_dir_all(t.path().join("v3")).unwrap();
    let found = discover_vaults(t.path());
    assert_eq!(found, vec![t.path().join("v1/repo")]);
    assert!(discover_vaults(&t.path().join("missing")).is_empty());
}

fn sp(text: &str, f: impl Fn(&mut Marks)) -> Span {
    let mut m = Marks::default();
    f(&mut m);
    Span { text: text.into(), marks: m, link: None }
}
fn plain(t: &str) -> Span {
    sp(t, |_| {})
}

#[test]
fn inline_table() {
    let b = |m: &mut Marks| m.bold = true;
    let i = |m: &mut Marks| m.italic = true;
    let bi = |m: &mut Marks| {
        m.bold = true;
        m.italic = true
    };
    let cases: Vec<(&str, Vec<Span>)> = vec![
        ("", vec![]),
        ("plain", vec![plain("plain")]),
        ("**bold**", vec![sp("bold", b)]),
        ("*it* and _it2_", vec![sp("it", i), plain(" and "), sp("it2", i)]),
        ("**bold _and italic_**", vec![sp("bold ", b), sp("and italic", bi)]),
        ("***both***", vec![sp("both", bi)]),
        ("`co*de*`", vec![sp("co*de*", |m| m.code = true)]),
        ("~~gone~~", vec![sp("gone", |m| m.strike = true)]),
        ("<u>under</u>", vec![sp("under", |m| m.underline = true)]),
        ("<U>under</U>", vec![sp("under", |m| m.underline = true)]),
        ("\\*not\\*", vec![plain("*not*")]),
        ("a\\b", vec![plain("a\\b")]),
        ("**unbalanced", vec![plain("**unbalanced")]),
        ("2 * 3 * 4", vec![plain("2 * 3 * 4")]),
        ("snake_case_name", vec![plain("snake_case_name")]),
        ("`open", vec![plain("`open")]),
        ("<u>open", vec![plain("<u>open")]),
        ("[x", vec![plain("[x")]),
        ("[x] (y)", vec![plain("[x] (y)")]),
        ("日本語**太字**です", vec![plain("日本語"), sp("太字", b), plain("です")]),
        ("😀 **😀**", vec![plain("😀 "), sp("😀", b)]),
    ];
    for (input, want) in cases {
        assert_eq!(parse_inline(input), want, "input: {input:?}");
    }
}

#[test]
fn inline_links() {
    let s = parse_inline("see [**the** doc](https://e.com/a_(b)) now");
    assert_eq!(s.len(), 4);
    assert_eq!(s[1].text, "the");
    assert!(s[1].marks.bold);
    assert_eq!(s[1].link.as_deref(), Some("https://e.com/a_(b)"));
    assert_eq!(s[2].text, " doc");
    assert_eq!(s[2].link.as_deref(), Some("https://e.com/a_(b)"));
    assert!(s[3].link.is_none());
    let s = parse_inline("[a](<u r> \"t\")");
    assert_eq!(s[0].link.as_deref(), Some("u r"));
    let s = parse_inline("[`c`](x)");
    assert!(s[0].marks.code && s[0].link.is_some());
}

#[test]
fn inline_never_panics() {
    let alphabet = ['*', '_', '`', '~', '<', 'u', '>', '/', '[', ']', '(', ')', '\\', ' ', 'a', '日', '😀'];
    let mut seed = 12345u64;
    for _ in 0..5000 {
        let mut s = String::new();
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let len = (seed >> 60) as usize + 1;
        for _ in 0..len {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            s.push(alphabet[(seed >> 33) as usize % alphabet.len()]);
        }
        let spans = parse_inline(&s);
        for w in spans.windows(2) {
            assert!(!(w[0].marks == w[1].marks && w[0].link == w[1].link));
        }
    }
    parse_inline(&"*".repeat(2000));
    parse_inline(&"[".repeat(2000));
}
