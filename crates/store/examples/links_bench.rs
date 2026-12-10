//! Timings of the link index on a synthetic 200,000-block notebook.
//!
//!   ./x.ps1 run -p folio-store --release --example links_bench
//!   ... -- --pages 2000 --blocks 100 --edits 5000
//!
//! Imports a synthetic v1 vault into a temp notebook, sprinkles page links / external URLs /
//! child_page blocks over it (about 6 % of the blocks), then measures: the full build, the cost the
//! index adds to one text edit (same edits with the triggers dropped as the baseline), and the
//! queries. Works only on temp files.

use std::time::{Duration, Instant};

use anyhow::Result;
use folio_store::synth::{Rng, SynthSpec, generate_v1_vault};
use folio_store::{Store, StoreOptions, Synchronous, folio_page_uri};
use rusqlite::params;

fn stats(label: &str, v: &mut Vec<Duration>) {
    v.sort();
    let us = |d: Duration| d.as_secs_f64() * 1e6;
    println!(
        "{label:<52} min {:>9.1} µs  median {:>9.1} µs  p99 {:>9.1} µs  max {:>9.1} µs  (n={})",
        us(v[0]),
        us(v[v.len() / 2]),
        us(v[(v.len() * 99 / 100).min(v.len() - 1)]),
        us(v[v.len() - 1]),
        v.len()
    );
}

fn time<T>(label: &str, runs: usize, mut f: impl FnMut() -> T) -> T {
    let mut v = Vec::new();
    let mut last = None;
    for _ in 0..runs {
        let t0 = Instant::now();
        last = Some(f());
        v.push(t0.elapsed());
    }
    stats(label, &mut v);
    last.unwrap()
}

fn main() -> Result<()> {
    let (mut pages, mut blocks, mut edits) = (2000usize, 100usize, 5000usize);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let n = args.next().and_then(|v| v.parse().ok());
        match (a.as_str(), n) {
            ("--pages", Some(n)) => pages = n,
            ("--blocks", Some(n)) => blocks = n,
            ("--edits", Some(n)) => edits = n,
            _ => anyhow::bail!("usage: links_bench [--pages N] [--blocks N] [--edits N]"),
        }
    }
    let dir = tempfile::tempdir_in(std::env::temp_dir())?;
    let repo = dir.path().join("repo");
    generate_v1_vault(&repo, SynthSpec { pages, blocks_per_page: blocks, seed: 11, ..Default::default() })?;
    let db = dir.path().join("n.db");
    let opts = || StoreOptions { synchronous: Synchronous::Normal, ..Default::default() };
    let mut s = Store::create(&db, opts())?;
    let t0 = Instant::now();
    s.import_v1(&repo)?;
    let c = s.counts()?;
    println!("imported {} pages, {} blocks in {:.1} s", c.pages, c.blocks, t0.elapsed().as_secs_f64());

    // Sprinkle links with plain SQL (the triggers queue them; the full build indexes them).
    let tree = s.page_tree()?;
    let ids: Vec<String> = tree.iter().map(|e| e.meta.id.clone()).collect();
    let hubs: Vec<String> = ids.iter().take(20).cloned().collect();
    let mut rng = Rng(7);
    let t0 = Instant::now();
    let rows: Vec<(i64, String)> = s.run_in_tx(|tx| {
        let mut st = tx.prepare("SELECT seq, text FROM blocks WHERE kind IN ('paragraph','bullet','todo') AND seq % 17 = 3")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    })?;
    let mut with_links = 0usize;
    s.run_in_tx(|tx| {
        let mut up = tx.prepare("UPDATE blocks SET text = ?1 WHERE seq = ?2")?;
        for (seq, text) in &rows {
            let target = if rng.below(3) == 0 { &hubs[rng.below(hubs.len())] } else { &ids[rng.below(ids.len())] };
            let suffix = match rng.below(10) {
                0..=6 => format!(" [@Page]({})", folio_page_uri(target)),
                7 => format!(" see https://example.com/a/{} and [x]({})", rng.below(9999), folio_page_uri(target)),
                8 => format!(" https://example.org/{}", rng.below(9999)),
                _ => format!(" [x](folio://open/gone-{})", rng.below(50)), // broken
            };
            up.execute(params![format!("{text}{suffix}"), seq])?;
            with_links += 1;
        }
        Ok(())
    })?;
    println!("added links to {with_links} blocks in {:.1} s", t0.elapsed().as_secs_f64());

    // ---- full build, in slices as the app does it
    let t0 = Instant::now();
    let mut cur = 0;
    let mut steps = Vec::new();
    loop {
        let t = Instant::now();
        let next = s.links_build_step(cur, 20_000)?;
        steps.push(t.elapsed());
        match next {
            Some(n) => cur = n,
            None => break,
        }
    }
    let total = t0.elapsed();
    let st = s.link_index_status()?;
    println!(
        "full build: {:.0} ms in {} slices of 20000 block rows (slowest slice {:.0} ms); {} links, {} urls, dirty {}",
        total.as_secs_f64() * 1e3,
        steps.len(),
        steps.iter().max().unwrap().as_secs_f64() * 1e3,
        st.links,
        st.urls,
        st.dirty
    );
    let rep = s.rebuild_link_index(20_000)?;
    println!("rebuild (clear + build) agrees: {} links, {} urls", rep.links, rep.urls);

    // ---- per-edit overhead
    let plain: Vec<(String, String)> = s.run_in_tx(|tx| {
        let mut st = tx.prepare(
            "SELECT page_id, id FROM blocks WHERE kind = 'paragraph' AND instr(text, '://') = 0 AND seq % 7 = 1 LIMIT ?1",
        )?;
        Ok(st.query_map([edits as i64], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    let linked: Vec<(String, String, String)> = s.run_in_tx(|tx| {
        let mut st = tx.prepare(
            "SELECT b.page_id, b.id, b.text FROM blocks b JOIN links l ON l.block_seq = b.seq WHERE b.kind <> 'child_page' LIMIT ?1",
        )?;
        Ok(st.query_map([edits as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    let run_plain = |s: &mut Store| -> Vec<Duration> {
        plain
            .iter()
            .enumerate()
            .map(|(i, (p, b))| {
                let t = Instant::now();
                s.update_block_text(p, b, &format!("edited text number {i} with some words")).unwrap();
                t.elapsed()
            })
            .collect()
    };
    let run_linked = |s: &mut Store| -> Vec<Duration> {
        linked
            .iter()
            .enumerate()
            .map(|(i, (p, b, text))| {
                let t = Instant::now();
                s.update_block_text(p, b, &format!("{text} {i}")).unwrap();
                t.elapsed()
            })
            .collect()
    };
    println!("\n--- one text edit, {} blocks without links / {} blocks that hold a link (Synchronous::Normal)", plain.len(), linked.len());
    // baseline: triggers dropped, same statements
    s.run_in_tx(|tx| {
        tx.execute_batch("DROP TRIGGER links_ai; DROP TRIGGER links_au; DROP TRIGGER links_ad;")?;
        Ok(())
    })?;
    let mut base_plain = run_plain(&mut s);
    let mut base_linked = run_linked(&mut s);
    stats("baseline, no link index: edit of a block w/o link", &mut base_plain);
    stats("baseline, no link index: edit of a block with link", &mut base_linked);
    drop(s);
    let mut s = Store::open(&db, opts())?; // re-creates the triggers
    let mut with_plain = run_plain(&mut s);
    let mut with_linked = run_linked(&mut s);
    stats("with link index: edit of a block w/o link", &mut with_plain);
    stats("with link index: edit of a block with link", &mut with_linked);
    let mean = |v: &[Duration]| v.iter().map(|d| d.as_secs_f64()).sum::<f64>() / v.len() as f64 * 1e6;
    println!(
        "mean overhead: {:+.1} µs per edit without link, {:+.1} µs per edit with link",
        mean(&with_plain) - mean(&base_plain),
        mean(&with_linked) - mean(&base_linked)
    );
    // the baseline edits skipped the index: bring it back in line and check
    s.rebuild_link_index(20_000)?;

    // ---- queries
    println!("\n--- queries");
    let g = s.graph(false)?;
    let hub = g.nodes.iter().max_by_key(|n| n.in_links).unwrap().clone();
    let busy = g.nodes.iter().max_by_key(|n| n.out_links).unwrap().clone();
    println!("graph: {} nodes, {} edges; hub {} has {} in-links", g.nodes.len(), g.edges.len(), hub.id, hub.in_links);
    let bl = time("backlinks(hub)", 20, || s.backlinks(&hub.id, 500).unwrap());
    println!("    -> {} source pages, {} links", bl.len(), bl.iter().map(|g| g.links.len()).sum::<usize>());
    time("backlink_page_count(hub)", 20, || s.backlink_page_count(&hub.id).unwrap());
    let o = time("outgoing(busiest page)", 20, || s.outgoing(&busy.id).unwrap());
    println!("    -> {} links", o.len());
    time("external_urls(busiest page)", 20, || s.external_urls(&busy.id).unwrap());
    let um = time("unlinked_mentions(hub, 30)", 10, || s.unlinked_mentions(&hub.id, 30).unwrap());
    println!("    -> {} (title {:?})", um.len(), hub.title);
    let common = ids.iter().find(|i| s.page_title(i).ok().flatten().is_some_and(|t| t.chars().count() <= 4)).cloned();
    if let Some(c) = common {
        let um = time("unlinked_mentions(page with a very short title)", 10, || s.unlinked_mentions(&c, 30).unwrap());
        println!("    -> {} (title {:?})", um.len(), s.page_title(&c)?);
    }
    let br = time("broken_links(whole notebook, 500)", 10, || s.broken_links(None, 500).unwrap());
    println!("    -> {}", br.len());
    time("broken_links(one page)", 20, || s.broken_links(Some(&busy.id), 500).unwrap());
    let gr = time("graph(include orphans)", 5, || s.graph(true).unwrap());
    println!("    -> {} nodes, {} edges", gr.nodes.len(), gr.edges.len());
    let n1 = time("neighbourhood(hub, depth 1, 200)", 10, || s.neighbourhood(&hub.id, 1, 200).unwrap());
    let n2 = time("neighbourhood(hub, depth 2, 200)", 10, || s.neighbourhood(&hub.id, 2, 200).unwrap());
    println!("    -> {} / {} nodes", n1.nodes.len(), n2.nodes.len());
    let (f, w, _) = s.file_sizes();
    println!("\nfile {:.1} MB (+ wal {:.1} MB); index tables: {:?} bytes", f as f64 / 1e6, w as f64 / 1e6, s.object_bytes(&["links", "link_urls", "links_target", "link_dirty"]));
    Ok(())
}
