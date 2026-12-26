//! The rules of the module docs, checked on every `.ftl` file and every `tr!` in the workspace.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use fluent_syntax::ast;
use fluent_syntax::parser;

use super::*;

/// (lang, stem) → id → variables used.
type Catalog = BTreeMap<String, BTreeMap<String, BTreeSet<String>>>;

fn vars_of_pattern(p: &ast::Pattern<&str>, out: &mut BTreeSet<String>) {
    for el in &p.elements {
        if let ast::PatternElement::Placeable { expression } = el {
            vars_of_expr(expression, out);
        }
    }
}

fn vars_of_expr(e: &ast::Expression<&str>, out: &mut BTreeSet<String>) {
    match e {
        ast::Expression::Select { selector, variants } => {
            vars_of_inline(selector, out);
            for v in variants {
                vars_of_pattern(&v.value, out);
            }
        }
        ast::Expression::Inline(i) => vars_of_inline(i, out),
    }
}

fn vars_of_inline(i: &ast::InlineExpression<&str>, out: &mut BTreeSet<String>) {
    match i {
        ast::InlineExpression::VariableReference { id } => {
            out.insert(id.name.to_string());
        }
        ast::InlineExpression::Placeable { expression } => vars_of_expr(expression, out),
        ast::InlineExpression::FunctionReference { arguments, .. } => {
            for a in &arguments.positional {
                vars_of_inline(a, out);
            }
            for a in &arguments.named {
                vars_of_inline(&a.value, out);
            }
        }
        _ => {}
    }
}

/// lang → id → variables; panics on parse errors, duplicates and ids outside their file's prefix.
fn catalogs() -> BTreeMap<String, BTreeMap<String, BTreeSet<String>>> {
    let mut by_lang: Catalog = BTreeMap::new();
    let mut problems = Vec::new();
    for (lang, stem, text) in files::FILES {
        let res = match parser::parse(*text) {
            Ok(r) => r,
            Err((r, errs)) => {
                for e in errs {
                    problems.push(format!("{lang}/{stem}.ftl: parse error {e:?}"));
                }
                r
            }
        };
        let map = by_lang.entry(lang.to_string()).or_default();
        let prefix = format!("{stem}-");
        for entry in &res.body {
            match entry {
                ast::Entry::Message(m) => {
                    let id = m.id.name.to_string();
                    if !id.starts_with(&prefix) {
                        problems.push(format!("{lang}/{stem}.ftl: «{id}» must start with «{prefix}»"));
                    }
                    if m.value.is_none() {
                        problems.push(format!("{lang}/{stem}.ftl: «{id}» has no value (attributes alone are not read)"));
                    }
                    let mut vars = BTreeSet::new();
                    if let Some(v) = &m.value {
                        vars_of_pattern(v, &mut vars);
                    }
                    if map.insert(id.clone(), vars).is_some() {
                        problems.push(format!("{lang}: «{id}» is defined twice"));
                    }
                }
                ast::Entry::Term(t) => {
                    let id = t.id.name.to_string();
                    if !id.starts_with(&prefix) {
                        problems.push(format!("{lang}/{stem}.ftl: term «-{id}» must start with «{prefix}»"));
                    }
                }
                ast::Entry::Junk { content } => {
                    problems.push(format!("{lang}/{stem}.ftl: unreadable text: {}", content.lines().next().unwrap_or("")));
                }
                _ => {}
            }
        }
    }
    assert!(problems.is_empty(), "{} problem(s) in the .ftl files:\n{}", problems.len(), problems.join("\n"));
    by_lang
}

#[test]
fn every_language_has_every_message_with_the_same_variables() {
    let cats = catalogs();
    for lang in Lang::ALL {
        assert!(cats.contains_key(lang.code()), "no locales/{} folder", lang.code());
    }
    let es = &cats["es"];
    let mut problems = Vec::new();
    for lang in Lang::ALL.iter().filter(|l| **l != Lang::Es) {
        let other = &cats[lang.code()];
        for (id, vars) in es {
            match other.get(id) {
                None => problems.push(format!("{}: missing «{id}»", lang.code())),
                Some(v) if v != vars => {
                    problems.push(format!("«{id}»: es uses {vars:?}, {} uses {v:?}", lang.code()))
                }
                _ => {}
            }
        }
        for id in other.keys() {
            if !es.contains_key(id) {
                problems.push(format!("es: missing «{id}» (only in {})", lang.code()));
            }
        }
    }
    // Every language has the same files (so each area's translation lives next to its Spanish).
    let stems = |l: &str| -> BTreeSet<&str> { files::FILES.iter().filter(|f| f.0 == l).map(|f| f.1).collect() };
    for lang in Lang::ALL {
        if stems(lang.code()) != stems("es") {
            problems.push(format!("{} and es have different .ftl files", lang.code()));
        }
    }
    assert!(problems.is_empty(), "{} problem(s):\n{}", problems.len(), problems.join("\n"));
}

#[test]
fn formats_with_arguments_and_plurals() {
    let args = |n: i64| {
        let mut a = FluentArgs::new();
        a.set("count", FluentValue::from(n));
        a
    };
    assert_eq!(tr_in(Lang::Es, "common-pages", Some(&args(1))), "1 página");
    assert_eq!(tr_in(Lang::Es, "common-pages", Some(&args(3))), "3 páginas");
    assert_eq!(tr_in(Lang::En, "common-pages", Some(&args(1))), "1 page");
    assert_eq!(tr_in(Lang::En, "common-pages", Some(&args(0))), "0 pages");
    assert_eq!(tr_in(Lang::En, "common-cancel", None), "Cancel");
    assert_eq!(tr_in(Lang::En, "no-such-message", None), "no-such-message");
    // No isolation marks around variables.
    assert!(!tr_in(Lang::Es, "common-pages", Some(&args(2))).contains('\u{2068}'));
    assert_eq!(decimal_in(Lang::Es, 1.5, 1), "1,5");
    assert_eq!(decimal_in(Lang::En, 1.5, 1), "1.5");
    assert_eq!(Lang::from_code("es_ES.UTF-8"), Some(Lang::Es));
    assert_eq!(Lang::from_code("en-GB"), Some(Lang::En));
    assert_eq!(Lang::from_code("fr"), None);
    assert_eq!(resolve(Some("en")), Lang::En);
    assert_eq!(["ca_ES.UTF-8", "eu", "gl-ES", "pt-BR", "ca@valencia"].map(Lang::from_code), [Some(Lang::Ca), Some(Lang::Eu), Some(Lang::Gl), Some(Lang::Pt), Some(Lang::Ca)]);
    assert_eq!(Lang::ALL.map(|l| l as usize), [0, 1, 2, 3, 4, 5]);
    assert_eq!(decimal_in(Lang::Ca, 1.5, 1), "1,5");
    assert_eq!(tr_in(Lang::Ca, "common-pages", Some(&args(1))), "1 pàgina");
    assert_eq!(tr_in(Lang::Pt, "common-pages", Some(&args(3))), "3 páginas");
}

#[test]
fn a_kept_text_is_found_again_in_another_language() {
    assert_eq!(again("Cancelar", Lang::Es, Lang::En).as_deref(), Some("Cancel"));
    assert_eq!(again("Nothing says this", Lang::Es, Lang::En), None);
}

#[test]
fn the_macro_takes_named_arguments() {
    let prev = lang();
    // Other tests in this binary only use tr_in, so switching here is safe.
    set_lang(Lang::En);
    assert_eq!(tr!("common-items", count = 2usize), "2 items");
    assert_eq!(tr!("common-date-day-month", day = 3, month = tr!("common-month-5")), "May 3");
    assert_eq!(tr_static!("common-close"), "Close");
    set_lang(Lang::Es);
    assert_eq!(tr!("common-date-day-month", day = 3, month = tr!("common-month-5")), "3 de mayo");
    assert_eq!(tr_static!("common-close"), "Cerrar");
    set_lang(prev);
}

fn workspace_sources() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut out = Vec::new();
    let mut stack = vec![root.join("crates"), root.join("tools"), root.join("android/app/src")];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if p.is_dir() {
                if name != "target" && !name.starts_with('.') && name != "vendor" {
                    stack.push(p);
                }
            } else if name.ends_with(".rs") || name.ends_with(".kt") {
                out.push(p);
            }
        }
    }
    out
}

/// Ids written as `tr!("…"`, `tr_static!("…"` or `tr("…"` (the function) in the workspace.
fn used_ids(src: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (n, line) in src.lines().enumerate() {
        for pat in ["tr!(\"", "tr_static!(\"", "tr_name!(\"", "i18n::tr(\"", "tr_static(\""] {
            let mut rest = line;
            while let Some(i) = rest.find(pat) {
                let after = &rest[i + pat.len()..];
                // `include_str!("` also ends in `tr!("`: the name has to start there.
                let starts_word = !rest[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_');
                if let Some(end) = after.find('"').filter(|_| starts_word) {
                    out.push((n + 1, after[..end].to_string()));
                }
                rest = &rest[i + pat.len()..];
            }
        }
    }
    out
}

#[test]
fn every_id_used_in_the_code_exists() {
    let cats = catalogs();
    let es = &cats["es"];
    let mut missing = Vec::new();
    let files = workspace_sources();
    assert!(files.len() > 100, "the workspace sources were found");
    for f in files {
        if f.ends_with("i18n/src/tests.rs") || f.ends_with("i18n/src/lib.rs") {
            continue;
        }
        let Ok(src) = std::fs::read_to_string(&f) else { continue };
        // In the phone's app the function is called `tr`.
        let src = if f.extension().is_some_and(|e| e == "kt") { src.replace("tr(\"", "tr!(\"").replace("trOf(\"", " tr!(\"").replace("trWith(\"", " tr!(\"") } else { src };
        for (line, id) in used_ids(&src) {
            // `"mobile-theme-$id"`: at least one has to start so.
            let there = match id.split_once('$') {
                Some((start, _)) => es.keys().any(|k| k.starts_with(start)),
                None => es.contains_key(&id),
            };
            if !there {
                missing.push(format!("{}:{line}: «{id}»", f.display()));
            }
        }
    }
    assert!(missing.is_empty(), "{} id(s) used but not in the .ftl files:\n{}", missing.len(), missing.join("\n"));
}

#[test]
fn names_follow_the_installation_not_the_interface() {
    // Default (installations from before English existed): Spanish.
    assert_eq!(crate::names_lang(), Lang::Es);
    assert_eq!(crate::tr_name!("names-backups"), "Copias de seguridad");
    assert_eq!(crate::tr_in(Lang::En, "names-backups", None), "Backups");
    let mut args = crate::__FluentArgs::new();
    args.set("version", crate::__arg("1.2.0"));
    assert_eq!(crate::tr_in(Lang::En, "names-before-update", Some(&args)), "Before updating to 1.2.0");
    assert_eq!(crate::tr_in(Lang::Es, "names-before-update", Some(&args)), "Antes de actualizar a 1.2.0");
}

#[test]
fn a_variable_named_like_a_keyword_is_filled() {
    let s = crate::tr!("cal-acct-local-only", r#where = "iCloud");
    assert!(s.contains("iCloud") && !s.contains('$'), "{s}");
}
