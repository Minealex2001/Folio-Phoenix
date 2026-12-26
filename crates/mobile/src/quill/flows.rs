//! «Flujos»: requests kept to be made again (`folio_quill::flows`), with the settings of the notebook.

use folio_quill::flows::{self, FIELD, Flow};
use serde_json::Value;

use super::chat::now_ms;
use crate::more::{prefs, set_prefs};
use crate::{Notebook, Result};

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillFlow {
    /// `None`: one of those Folio proposes while there are none.
    pub id: Option<String>,
    pub name: String,
    /// The name as it is read, with «…» for what changes.
    pub title: String,
    pub prompt: String,
    /// The plan is seen first.
    pub plan: bool,
    /// What it asks each time.
    pub words: Vec<String>,
}

impl QuillFlow {
    fn of(id: Option<String>, f: Flow) -> Self {
        Self { id, title: f.title(), words: f.words(), name: f.name, prompt: f.prompt, plan: f.plan }
    }
}

#[uniffi::export]
impl Notebook {
    /// The person's, or some to start from.
    pub fn quill_flows(&self) -> Result<Vec<QuillFlow>> {
        let l = self.read(|s| Ok(flows::of(&prefs(s)?)))?;
        if l.is_empty() {
            return Ok(flows::examples().into_iter().map(|f| QuillFlow::of(None, f)).collect());
        }
        Ok(l.into_iter().map(|(id, f)| QuillFlow::of(Some(id), f)).collect())
    }

    /// `id`: the one that is changed, or a new one.
    pub fn set_quill_flow(&self, id: Option<String>, name: String, prompt: String, plan: bool) -> Result<()> {
        let prompt = prompt.trim().to_string();
        if prompt.is_empty() {
            return Ok(());
        }
        let name = match name.trim() {
            "" => prompt.lines().next().unwrap_or_default().chars().take(60).collect(),
            n => n.to_string(),
        };
        self.write(|s| {
            let mut p = prefs(s)?;
            let made = id.as_ref().and_then(|id| Flow::from_json(p.get(&format!("{FIELD}{id}"))?)).map_or_else(now_ms, |f| f.made);
            let id = id.unwrap_or_else(folio_core::canvas::new_id);
            p.insert(format!("{FIELD}{id}"), Flow { name, prompt, plan, made }.to_json());
            set_prefs(s, &p)
        })
    }

    pub fn delete_quill_flow(&self, id: String) -> Result<()> {
        self.write(|s| {
            let mut p = prefs(s)?;
            // (as the desktop does: gone in every device)
            p.insert(format!("{FIELD}{id}"), Value::Null);
            set_prefs(s, &p)
        })
    }
}

/// What a flow asks, with what was said for each of its words.
#[uniffi::export]
pub fn quill_flow_filled(prompt: String, words: Vec<String>, said: Vec<String>) -> String {
    let said: Vec<(String, String)> = words.into_iter().zip(said).collect();
    Flow { prompt, ..Default::default() }.filled(&said)
}
