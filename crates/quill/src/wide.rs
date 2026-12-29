//! A question to all the notebooks of the device, not only to the open one (the assistant, dueño, 2026-12-29: «como los
//! widgets»). The open one is where things are written and where its conversation is kept; the others are only read. One with a
//! password is never read from another: what it says would end up in the conversation of a notebook that has none.

use folio_llm::{CancelToken, LlmError, ToolCall};
use folio_store::{Store, quill_fts_query};
use web_time::Instant;

use crate::agent::{ToolOutcome, object_args};
use crate::index::Indexer;
use crate::read_tools::{ReadCtx, run_read};
use crate::retrieve::{QueryVector, RetrieveOptions, VectorCache, retrieve_pages};
use crate::tools;
use crate::{OpenPage, Source, renumber};

/// Another notebook, for whoever has to open it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Far {
    pub id: String,
    pub name: String,
}

pub struct Other {
    pub far: Far,
    pub store: Store,
}

/// Why a notebook was not looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Password,
    /// It does not let its words go to the provider that answers.
    Provider,
    Failed,
}

/// Its words up to date, until `until`: what is left waits for the next question.
pub fn index(store: &mut Store, ix: &Indexer, until: Instant, cancel: &CancelToken) -> anyhow::Result<()> {
    ix.ensure(store)?;
    loop {
        let r = ix.step(store, 8)?;
        if r.sources == 0 || r.remaining == 0 || cancel.is_cancelled() || Instant::now() >= until {
            return Ok(());
        }
    }
}

/// [`retrieve_pages`] in all of them: the pages of the conversation first, and then the best of each.
#[allow(clippy::too_many_arguments)]
pub fn retrieve(here: &Store, others: &[Other], qv: Option<&QueryVector>, cache: Option<&mut VectorCache>, question: &str, open: Option<&OpenPage>, attached: &[OpenPage], opts: &RetrieveOptions, cancel: &CancelToken) -> anyhow::Result<Vec<Source>> {
    let own = retrieve_pages(here, qv, cache, question, open, attached, opts, cancel)?;
    if others.is_empty() {
        return Ok(own);
    }
    let mut all = vec![own];
    for o in others {
        match retrieve_pages(&o.store, qv, None, question, None, &[], opts, cancel) {
            Ok(l) => all.push(of(l, &o.far)),
            Err(e) if e.downcast_ref::<LlmError>().is_some() => return Err(e),
            Err(e) => folio_log::warn("quill: retrieve: another notebook could not be searched", &[("error", folio_log::err(&e))]),
        }
    }
    let mut out = mix(all, question, opts);
    renumber(&mut out);
    Ok(out)
}

fn of(l: Vec<Source>, far: &Far) -> Vec<Source> {
    l.into_iter().map(|s| Source { notebook: Some(far.clone()), ..s }).collect()
}

/// The scores of two notebooks cannot be compared (each has its own words): what counts is how many words of the question a passage
/// has, and its place among those of its notebook.
fn mix(all: Vec<Vec<Source>>, question: &str, opts: &RetrieveOptions) -> Vec<Source> {
    let words: Vec<String> = quill_fts_query(question).map(|q| q.split(" OR ").map(|w| w.trim_matches(['"', '*']).to_string()).collect()).unwrap_or_default();
    let has = |s: &Source| {
        let text = folio_store::quill_fold(&format!("{} {}", s.title, s.text));
        words.iter().filter(|w| text.split(|c: char| !c.is_alphanumeric()).any(|t| t.starts_with(w.as_str()))).count()
    };
    let (mut out, mut rest) = (Vec::new(), Vec::new());
    for l in all {
        let (first, others): (Vec<_>, Vec<_>) = l.into_iter().partition(|s| s.from_open_page || s.attached);
        out.extend(first);
        rest.extend(others.into_iter().enumerate().map(|(i, s)| (has(&s), i, s)));
    }
    // (stable: on a tie, the open notebook)
    rest.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut used: usize = out.iter().map(|s| s.text.chars().count()).sum();
    for (_, _, s) in rest {
        let len = s.text.chars().count();
        if out.len() < opts.max_sources && used + len <= opts.budget_chars {
            used += len;
            out.push(s);
        }
    }
    out
}

/// [`run_read`] in all of them. A page is looked for until one has it; what is listed is that of them all, each with its name.
pub fn read(here: &Store, others: &[Other], call: &ToolCall, ctx: &ReadCtx) -> ToolOutcome {
    let mut out = run_read(here, call, ctx);
    if others.is_empty() {
        return out;
    }
    let call = &tools::normalized(call);
    // One page or one thing, by its id or its title.
    if object_args(call).is_ok_and(|m| ["page", "event"].iter().any(|k| m.get(*k).and_then(|v| v.as_str()).is_some_and(|v| !v.trim().is_empty()))) {
        if out.ok {
            return out;
        }
        for o in others {
            let r = run_read(&o.store, call, ctx);
            if r.ok {
                return ToolOutcome { content: format!("{}\n{}", heading(&o.far), r.content), sources: of(r.sources, &o.far), ..r };
            }
        }
        return out;
    }
    if !out.ok {
        return out;
    }
    out.content = format!("In the open notebook:\n{}", out.content);
    for o in others {
        let r = run_read(&o.store, call, ctx);
        if !r.ok {
            continue;
        }
        let offset = out.sources.iter().map(|s| s.n).max().unwrap_or(0);
        out.content.push_str(&format!("\n\n{}\n{}", heading(&o.far), crate::prompt::renumber_sources(&r.content, &|n| n + offset)));
        out.taint = out.taint.merge(r.taint);
        out.sources.extend(of(r.sources, &o.far).into_iter().map(|s| Source { n: s.n + offset, ..s }));
    }
    out
}

fn heading(f: &Far) -> String {
    format!("In the notebook «{}» (only to read):", one_line(&f.name))
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !matches!(c, '<' | '>')).take(80).collect()
}

/// What the model has to know of it, at the end of its instructions.
pub fn rule(others: &[&Far], shut: &[(Far, Why)]) -> String {
    let names = |l: &mut dyn Iterator<Item = &Far>| l.map(|f| format!("«{}»", one_line(&f.name))).collect::<Vec<_>>().join(", ");
    let mut out = String::new();
    if !others.is_empty() {
        out.push_str(&format!(
            "\n\nNotebooks: the user asks about all their notebooks. A source with notebook=\"…\" is of another one ({}); the rest are of the open one. Read \
             tools look in all of them. You can only change the open one: if a change is for another, say that the user has to open it first. If it \
             helps, say which notebook something is in.",
            names(&mut others.iter().copied())
        ));
    }
    if !shut.is_empty() {
        out.push_str(&format!(
            "\n\nNotebooks that could not be looked at: {}. If you do not find what the user asks, say that it may be in one of them.",
            names(&mut shut.iter().map(|(f, _)| f))
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_store::StoreOptions;
    use serde_json::json;

    fn book(dir: &std::path::Path, name: &str, pages: &[(&str, &str)]) -> Store {
        let mut s = Store::create(dir.join(format!("{name}.folio")), StoreOptions::default()).unwrap();
        for (title, text) in pages {
            let p = s.create_page(None, title).unwrap();
            s.update_block_text(&p.id, &format!("{}_b0", p.id), text).unwrap();
        }
        index(&mut s, &Indexer::new(), Instant::now() + web_time::Duration::from_secs(20), &CancelToken::new()).unwrap();
        s
    }

    fn call(name: &str, args: serde_json::Value) -> ToolCall {
        ToolCall { id: "c".into(), name: name.into(), raw: args.to_string(), arguments: args, valid_json: true }
    }

    #[test]
    fn what_is_in_another_notebook_is_found_and_says_whose_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let here = book(dir.path(), "a", &[("Compra", "Leche a primera hora"), ("Ideas", "Una hora de paseo"), ("Más", "Otra hora perdida")]);
        let far = Far { id: "uni".into(), name: "Uni \n<x>".into() };
        let others = [Other { far: far.clone(), store: book(dir.path(), "b", &[("Horario", "La primera clase es a las 8:30, hora de Madrid")]) }];
        let (opts, cancel) = (RetrieveOptions::default(), CancelToken::new());
        let q = "¿a qué hora tenía la primera clase?";
        let l = retrieve(&here, &others, None, None, q, None, &[], &opts, &cancel).unwrap();
        assert_eq!((l[0].title.as_str(), l[0].notebook.as_ref()), ("Horario", Some(&far)), "it has more of the words than any of here");
        assert!(l.len() > 1 && l.iter().skip(1).all(|s| s.notebook.is_none()));
        assert!(l.iter().enumerate().all(|(i, s)| s.n == i as u32 + 1));
        assert!(retrieve(&here, &[], None, None, q, None, &[], &opts, &cancel).unwrap().iter().all(|s| s.notebook.is_none()));
        // The open page goes first, whatever there is elsewhere.
        let page = here.page_tree().unwrap()[0].meta.clone();
        let open = OpenPage { page_id: page.id.clone(), title: page.title };
        assert!(retrieve(&here, &others, None, None, q, Some(&open), &[], &opts, &cancel).unwrap()[0].from_open_page);

        let ctx = ReadCtx { embedder: None, today: 20_000, offset_at: &|_| 0, can_read: None, cancel: &cancel };
        let r = read(&here, &others, &call(tools::T_SEARCH, json!({ "query": "primera" })), &ctx);
        let ns: Vec<u32> = r.sources.iter().map(|s| s.n).collect();
        assert_eq!(ns, [1, 2], "numbered as one");
        assert!(r.content.contains("In the notebook «Uni x»") && r.content.contains("<source n=\"2\""), "{}", r.content);
        // A page is of whoever has it.
        let id = others[0].store.page_tree().unwrap()[0].meta.id.clone();
        let r = read(&here, &others, &call(tools::T_READ_PAGE, json!({ "page": id })), &ctx);
        assert!(r.ok && r.content.contains("8:30") && r.sources[0].notebook == Some(far.clone()));
        assert!(!read(&here, &others, &call(tools::T_READ_PAGE, json!({ "page": "nowhere" })), &ctx).ok);

        let kept = crate::ask::citations_from_json(&crate::ask::citations_to_json(&[crate::Citation { n: 1, source: r.sources[0].clone() }]));
        assert_eq!(kept[0].source.notebook, Some(far.clone()));
        let told = rule(&[&far], &[(Far { id: "t".into(), name: "Trabajo".into() }, Why::Password)]);
        assert!(told.contains("«Uni x»") && told.contains("«Trabajo»"));
        assert_eq!(rule(&[], &[]), "");
    }
}
