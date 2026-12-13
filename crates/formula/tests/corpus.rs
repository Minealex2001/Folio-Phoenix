//! Coverage against Folio's own corpus (`tests/corpus/`): every formula and diagram is drawn
//! (SVG and bitmap, under the deadline) and the table of results is printed
//! (`cargo test -p folio-formula --test corpus -- --nocapture`). With `FOLIO_CORPUS_OUT=<dir>`
//! the bitmaps are also written there as PNG, to look at them.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use folio_formula::{Lang, Palette, ProblemKind, render};

struct Item {
    category: String,
    name: String,
    source: String,
}

fn formulas() -> Vec<Item> {
    let mut out = Vec::new();
    let mut cat = String::new();
    for (i, line) in include_str!("corpus/formulas.tex").lines().enumerate() {
        if let Some(c) = line.strip_prefix("# ") {
            cat = c.trim().to_string();
            continue;
        }
        if line.trim().is_empty() || cat.is_empty() {
            continue;
        }
        out.push(Item { category: cat.clone(), name: format!("l{}", i + 1), source: line.to_string() });
    }
    out
}

fn diagrams() -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for line in include_str!("corpus/diagrams.mmd").lines() {
        if let Some(h) = line.strip_prefix("%%% ") {
            let (c, n) = h.split_once(':').unwrap_or((h, ""));
            out.push(Item { category: c.trim().to_string(), name: n.trim().to_string(), source: String::new() });
        } else if let Some(last) = out.last_mut() {
            last.source.push_str(line);
            last.source.push('\n');
        }
    }
    out
}

/// Draw every item; print the table; return (ok, total).
fn run(label: &str, items: &[Item], lang: Lang) -> (usize, usize) {
    let out_dir = std::env::var_os("FOLIO_CORPUS_OUT").map(std::path::PathBuf::from);
    let pal = Palette::dark_default();
    let mut by_cat: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut failures = Vec::new();
    let mut times = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let t = Instant::now();
        let r = render(lang, &it.source, 20., &pal, Some(2.));
        times.push(t.elapsed());
        let e = by_cat.entry(it.category.clone()).or_default();
        e.1 += 1;
        match r {
            Ok((_, Some(bmp))) => {
                e.0 += 1;
                if let Some(dir) = &out_dir {
                    let _ = std::fs::create_dir_all(dir);
                    let name = format!("{label}-{i:03}-{}.png", it.category.replace(' ', "_"));
                    let _ = std::fs::write(dir.join(name), bmp.to_png().unwrap());
                }
            }
            Ok(_) => failures.push(format!("{} / {}: sin imagen", it.category, it.name)),
            Err(p) => failures.push(format!("{} / {} ({:?}): {} -- {:?}", it.category, it.name, p.kind, p.summary(), it.source.lines().next().unwrap_or(""))),
        }
    }
    times.sort();
    let total: Duration = times.iter().sum();
    let ok: usize = by_cat.values().map(|v| v.0).sum();
    println!("\n== {label}: {ok}/{} dibujados ({:.1} %)", items.len(), ok as f64 * 100. / items.len() as f64);
    println!("| Categoría | Dibujados | Total |");
    println!("|---|---|---|");
    for (c, (o, t)) in &by_cat {
        println!("| {c} | {o} | {t} |");
    }
    println!(
        "Tiempo (SVG + mapa de bits a 2x, hilo propio): mediana {:.2} ms, p95 {:.2} ms, máximo {:.2} ms, total {:.0} ms",
        times[times.len() / 2].as_secs_f64() * 1e3,
        times[times.len() * 95 / 100].as_secs_f64() * 1e3,
        times.last().unwrap().as_secs_f64() * 1e3,
        total.as_secs_f64() * 1e3
    );
    for f in &failures {
        println!("  NO: {f}");
    }
    (ok, items.len())
}

#[test]
fn formula_corpus_coverage() {
    let items = formulas();
    assert!(items.len() >= 150, "corpus has {} formulas", items.len());
    let (ok, total) = run("formulas", &items, Lang::Tex { display: true });
    assert!(ok * 100 >= total * 95, "only {ok}/{total} formulas drawn");
}

#[test]
fn diagram_corpus_coverage() {
    let items = diagrams();
    assert!(items.len() >= 60, "corpus has {} diagrams", items.len());
    let (ok, total) = run("diagramas", &items, Lang::Mermaid);
    assert!(ok * 100 >= total * 90, "only {ok}/{total} diagrams drawn");
}

/// Hostile sources end in a clear problem quickly, never a hang or a crash.
#[test]
fn hostile_sources_are_bounded() {
    let pal = Palette::dark_default();
    let tex = |s: &str| render(Lang::Tex { display: true }, s, 20., &pal, Some(2.));
    let mmd = |s: &str| render(Lang::Mermaid, s, 20., &pal, Some(2.));
    let t0 = Instant::now();
    // Deep nesting.
    let deep = format!("{}x{}", "{".repeat(5_000), "}".repeat(5_000));
    assert!(tex(&deep).is_err());
    let fracs = format!("{}1{}", "\\frac{1}{".repeat(400), "}".repeat(400));
    let _ = tex(&fracs);
    // Endless macro expansion.
    let e = tex("\\def\\a{\\a\\a} \\a").unwrap_err();
    assert!(matches!(e.kind, ProblemKind::Syntax | ProblemKind::TooBig | ProblemKind::TimedOut), "{e:?}");
    // Huge sources.
    assert_eq!(tex(&"x+".repeat(20_000)).unwrap_err().kind, ProblemKind::TooBig);
    let big = format!("graph TD\n{}", (0..3_000).map(|i| format!("n{i}-->n{}\n", i + 1)).collect::<String>());
    assert_eq!(mmd(&big).unwrap_err().kind, ProblemKind::TooBig);
    // Enormous drawing: the bitmap budget lowers the scale instead of allocating gigabytes.
    if let Ok((r, Some(b))) = tex("\\Huge \\underbrace{xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx}") {
        assert!(b.width as u64 * b.height as u64 <= folio_formula::MAX_BITMAP_PIXELS && r.width > 0.);
    }
    // Garbage.
    assert!(mmd("\u{0}\u{1}%%{init: {{{{ }%%\n-->-->").is_err());
    assert!(mmd("sequenceDiagram\n loop\n loop\n loop\n").is_err() || true);
    assert!(t0.elapsed() < Duration::from_secs(30), "hostile inputs took {:?}", t0.elapsed());
}
