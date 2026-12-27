//! What was changed on two devices at once, for a person to settle (on the desktop, `cloud/conflicts.rs`).

use anyhow::Context as _;
use folio_interop::conflicts as cf;
use folio_store::{ConflictKind, Resolution};

use crate::Result;
use crate::notebook::{Notebook, now_ms};

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Clash {
    pub id: i64,
    pub page: String,
    pub page_title: String,
    /// None: it is of the page itself.
    pub block: Option<String>,
    pub title: String,
    pub text: String,
    /// Two values to choose from; empty: it was deleted there and changed here.
    pub choices: Vec<ClashChoice>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ClashChoice {
    pub who: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ClashAnswer {
    Keep,
    Delete,
    /// One of [`Clash::choices`], and what it said: they may have changed since.
    Take { n: u32, label: String },
}

fn read(s: &mut folio_store::Store) -> anyhow::Result<Vec<cf::Shown>> {
    let offset_ms = crate::calendar::offset_at(now_ms());
    cf::read(s, cf::Now { offset_ms, year: folio_store::queries::civil_from_days(crate::calendar::today()).0 })
}

#[uniffi::export]
impl Notebook {
    pub fn clashes(&self) -> Result<Vec<Clash>> {
        self.here(|s| {
            Ok(read(s)?
                .into_iter()
                .map(|c| Clash { id: c.id, page: c.page_id, page_title: c.page_title, block: c.block_id, title: c.title, text: c.text, choices: c.choices.into_iter().map(|c| ClashChoice { who: c.who, label: c.label }).collect() })
                .collect())
        })
    }

    pub fn settle(&self, id: i64, answer: ClashAnswer) -> Result<()> {
        self.write(|s| {
            let Some(c) = read(s)?.into_iter().find(|c| c.id == id) else { return Ok(()) };
            match answer {
                ClashAnswer::Keep => s.resolve_conflict(id, Resolution::Keep)?,
                ClashAnswer::Delete => s.resolve_conflict(id, Resolution::Delete)?,
                ClashAnswer::Take { n, label } => {
                    anyhow::ensure!(c.kind == ConflictKind::Value, "there is nothing to choose");
                    let v = c.choices.into_iter().nth(n as usize).filter(|c| c.label == label).context("the values are others now")?;
                    s.resolve_value_conflict(id, &v.value)?
                }
            };
            Ok(())
        })
    }
}
