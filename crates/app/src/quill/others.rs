//! The other notebooks of this computer, for a question of the assistant to all of them (`folio_quill::wide`): only those without a
//! password that let their words go to the provider that answers.

use std::path::Path;

use folio_llm::{CancelToken, ProviderKind};
use folio_quill::wide::{Far, Other, Why, index};
use folio_store::notebooks;
use web_time::{Duration, Instant};

use super::prefs::QuillPrefs;
use super::service::needs_consent;

/// What reading them for the first time may add to a question; the next one goes on from there.
const PATIENCE: Duration = Duration::from_secs(12);

#[derive(Default)]
pub struct Others {
    pub open: Vec<Other>,
    pub shut: Vec<(Far, Why)>,
}

/// Those that are not the one of `db`. Off the window's thread.
pub fn others(db: &Path) -> Vec<notebooks::NotebookInfo> {
    // <data>/notebooks/<id>/notebook.db
    db.ancestors().nth(3).map(notebooks::list).unwrap_or_default().into_iter().filter(|n| n.db != db).collect()
}

pub fn open(db: &Path, prefs: &QuillPrefs, kind: ProviderKind, cancel: &CancelToken) -> Others {
    // (debug: the one it plays)
    let kind = if kind == ProviderKind::Fake { super::backend::fake_as().unwrap_or(kind) } else { kind };
    let t0 = Instant::now();
    let ix = folio_quill::index::Indexer::with_offset(crate::cal_data::offset_at);
    let mut out = Others::default();
    for n in others(db) {
        if cancel.is_cancelled() {
            break;
        }
        let far = Far { id: n.id.clone(), name: n.name.clone() };
        if crate::keys::is_encrypted(&n.db) {
            out.shut.push((far, Why::Password));
            continue;
        }
        let read = || -> anyhow::Result<Option<folio_store::Store>> {
            let mut s = crate::opener::open_reader(&n.db)?;
            let mut p = prefs.clone();
            p.consent = crate::notebook_prefs::consent_of(&s)?;
            if needs_consent(kind) && !p.has_consent(kind) {
                return Ok(None);
            }
            index(&mut s, &ix, t0 + PATIENCE, cancel)?;
            Ok(Some(s))
        };
        match read() {
            Ok(Some(store)) => out.open.push(Other { far, store }),
            Ok(None) => out.shut.push((far, Why::Provider)),
            Err(e) => {
                crate::diag::warn("quill: another notebook could not be read", &[("error", crate::diag::err(&e))]);
                out.shut.push((far, Why::Failed));
            }
        }
    }
    crate::diag::info("quill: the other notebooks", &[("read", out.open.len().into()), ("not_read", out.shut.len().into()), ("ms", crate::diag::since(t0))]);
    out
}

/// They let their words go to `kind`, as if it had been asked in them.
pub fn allow(db: &Path, ids: &[String], prefs: &QuillPrefs, kind: ProviderKind) {
    for n in others(db).into_iter().filter(|n| ids.contains(&n.id) && !crate::keys::is_encrypted(&n.db)) {
        let r = crate::notebook_prefs::consent_closed(&n.db, |c| match kind {
            ProviderKind::Cloud => folio_quill::cloud::agree_to(folio_quill::cloud::What::Text, prefs.cloud_eu, c),
            _ if c.iter().any(|x| x == kind.id()) => {}
            _ => c.push(kind.id().into()),
        });
        if let Err(e) = r {
            crate::diag::warn("quill: could not keep a notebook's consent", &[("error", crate::diag::err(&e))]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_those_that_may_be_read() {
        let d = tempfile::TempDir::new().unwrap();
        let make = |name: &str, pw: Option<&str>| {
            crate::opener::create_notebook_with(d.path(), name, "leaf", pw.map(|p| (p, folio_store::KdfParams { m_kib: 64, t: 1, p: 1 })), false).unwrap().info
        };
        let (here, uni) = (make("Casa", None), make("Uni", None));
        let pw: String = std::iter::repeat_with(|| 'k').take(9).collect();
        let safe = make("Caja", Some(&pw));
        let prefs = QuillPrefs::default();
        let stop = CancelToken::new();
        let names = |o: &Others| o.open.iter().map(|x| x.far.id.clone()).collect::<Vec<_>>();
        let o = open(&here.db, &prefs, ProviderKind::Ollama, &stop);
        assert_eq!(names(&o), [uni.id.clone()]);
        assert_eq!(o.shut, [(Far { id: safe.id.clone(), name: "Caja".into() }, Why::Password)], "even with its key in memory");
        let o = open(&here.db, &prefs, ProviderKind::OpenAi, &stop);
        assert!(o.open.is_empty() && o.shut.iter().any(|(f, w)| f.id == uni.id && *w == Why::Provider));
        allow(&here.db, &[uni.id.clone(), safe.id.clone()], &prefs, ProviderKind::OpenAi);
        assert_eq!(names(&open(&here.db, &prefs, ProviderKind::OpenAi, &stop)), [uni.id.clone()]);
        assert!(names(&open(&here.db, &prefs, ProviderKind::Gemini, &stop)).is_empty(), "only that one");
        crate::keys::forget(&safe.db);
    }
}
