//! A model's context window when its provider's API does not say it (owner, 2026-12-15: «no quiero nada fijo»).
//!
//! - **OpenAI**: its model objects carry no context field. Each model has an official Markdown page,
//!   `https://developers.openai.com/api/docs/models/<id>.md`, whose «Model details» list says
//!   `- Maximum input tokens: 922,000` and `- 1,050,000 context window` (read 2026-12-15). The input figure is used.
//! - **Meta** (Model API, Muse): `https://dev.meta.ai/docs/models.md` has tables with a «Context window» column,
//!   `| \`muse-spark-1.3\`, \`muse-spark-1.2\` | … | 1,048,576 tokens |` (several ids per row).
//! - **When a question does not fit**, the provider's error often says the figure: Meta documents
//!   «the model's context length is only 1048576 tokens» (https://dev.meta.ai/docs/error-handling); OpenAI-style
//!   servers say «maximum context length is N tokens». [`context_from_error`] reads it.
//!
//! These are documentation pages, not API contracts: a page that changes shape gives `None` and the caller keeps its
//! default (and the log says so). Only the model id goes out; never the key.

use std::time::Duration;

use crate::sse::{self, Who};
use crate::types::*;

const OPENAI_DOCS: &str = "https://developers.openai.com/api/docs/models";
const META_DOCS: &str = "https://dev.meta.ai/docs/models.md";

/// A number written with thousands separators («1,050,000», «1.048.576», «922 000»).
fn number(s: &str) -> Option<u32> {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse::<u64>().ok().filter(|n| *n >= 1024).map(|n| n.min(u32::MAX as u64) as u32)
}

/// The leading number of `s` (digits and separators), e.g. «922,000» of «922,000 tokens».
fn leading_number(s: &str) -> Option<u32> {
    let s = s.trim_start();
    let end = s.find(|c: char| !(c.is_ascii_digit() || matches!(c, ',' | '.' | ' ' | '\u{a0}' | '_'))).unwrap_or(s.len());
    let part = s[..end].trim_end_matches(|c: char| !c.is_ascii_digit());
    number(part)
}

/// OpenAI's model page: «Maximum input tokens: N», else «N context window».
pub fn parse_openai_page(md: &str) -> Option<u32> {
    let mut window = None;
    for line in md.lines() {
        let l = line.trim().trim_start_matches(['-', '*']).trim();
        let lower = l.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("maximum input tokens:") {
            if let Some(n) = leading_number(rest) {
                return Some(n);
            }
        }
        if let Some(i) = lower.find("context window") {
            if window.is_none() {
                window = leading_number(&l[..i]).or_else(|| leading_number(&l[i + "context window".len()..]));
            }
        }
    }
    window
}

/// Meta's models page: the «Context window» cell of the table row that names `model` (in backticks).
pub fn parse_meta_page(md: &str, model: &str) -> Option<u32> {
    let want = format!("`{}`", model.trim());
    let mut col: Option<usize> = None;
    for line in md.lines() {
        let l = line.trim();
        if !l.starts_with('|') {
            col = None;
            continue;
        }
        let cells: Vec<&str> = l.trim_matches('|').split('|').map(str::trim).collect();
        if let Some(i) = cells.iter().position(|c| c.eq_ignore_ascii_case("context window")) {
            col = Some(i);
            continue;
        }
        if let (Some(i), true) = (col, cells.first().is_some_and(|c| c.split(',').any(|id| id.trim() == want))) {
            return cells.get(i).and_then(|c| leading_number(c));
        }
    }
    None
}

/// The context a provider's «too long» error states, if it states one.
pub fn context_from_error(text: &str) -> Option<u32> {
    let lower = text.to_ascii_lowercase();
    for key in ["context length is only", "maximum context length is", "context window is", "context length of", "maximum context length of"] {
        if let Some(i) = lower.find(key) {
            if let Some(n) = leading_number(&lower[i + key.len()..]) {
                return Some(n);
            }
        }
    }
    None
}

fn official_host(base_url: &str, hosts: &[&str]) -> bool {
    let h = base_url.split("://").nth(1).unwrap_or(base_url).split(['/', ':']).next().unwrap_or("");
    hosts.iter().any(|x| h.eq_ignore_ascii_case(x))
}

/// The page for `model` on OpenAI's docs: the id, then the id without a date snapshot (`gpt-x-2026-05-18` → `gpt-x`).
pub fn openai_context(cfg: &ProviderConfig) -> Result<Option<u32>, LlmError> {
    let model = cfg.model.trim();
    if model.is_empty() || !official_host(&cfg.base_url, &["api.openai.com", "eu.api.openai.com", "us.api.openai.com"]) {
        return Ok(None);
    }
    let who = Who { label: "OpenAI", model: model.to_string(), tools: false };
    let mut ids = vec![model.to_string()];
    let parts: Vec<&str> = model.split('-').collect();
    if parts.len() > 3 && parts[parts.len() - 3..].iter().all(|p| p.chars().all(|c| c.is_ascii_digit())) {
        ids.push(parts[..parts.len() - 3].join("-"));
    }
    for id in ids {
        let url = format!("{OPENAI_DOCS}/{}.md", crate::anthropic::encode(&id));
        match sse::get_text(&who, Duration::from_secs(8), &url, &[]) {
            Ok(md) => {
                let n = parse_openai_page(&md);
                folio_log::debug("llm: model docs read", &[("provider", "openai".into()), ("found", n.is_some().into())]);
                if n.is_some() {
                    return Ok(n);
                }
            }
            Err(e) if e.kind == ErrorKind::ModelNotFound || e.detail.as_deref().is_some_and(|d| d.contains("404")) => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

/// Meta's models page.
pub fn meta_context(cfg: &ProviderConfig) -> Result<Option<u32>, LlmError> {
    let model = cfg.model.trim();
    if model.is_empty() || !official_host(&cfg.base_url, &["api.meta.ai"]) {
        return Ok(None);
    }
    let who = Who { label: "Meta", model: model.to_string(), tools: false };
    let md = sse::get_text(&who, Duration::from_secs(8), META_DOCS, &[])?;
    let n = parse_meta_page(&md, model);
    folio_log::debug("llm: model docs read", &[("provider", "meta".into()), ("found", n.is_some().into())]);
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openai_page_as_published() {
        let md = "## Model details\n\n- Input modalities: text, image, audio\n- Output modalities: text\n- 1,050,000 context window\n- Maximum input tokens: 922,000\n- 128,000 max output tokens\n- May 18, 2026 knowledge cutoff\n";
        assert_eq!(parse_openai_page(md), Some(922_000));
        assert_eq!(parse_openai_page("- 400,000 context window\n- 128,000 max output tokens"), Some(400_000));
        assert_eq!(parse_openai_page("# Nothing here"), None);
    }

    #[test]
    fn meta_table_as_published() {
        let md = "## Muse Spark\n\n| Model ID | Input | Output | Context window |\n| --- | --- | --- | --- |\n| `muse-wonder-1.0` | Text, image, video, audio, PDF | Text | 1,048,576 tokens |\n\n| Model ID | Input | Output | Context window |\n|---|---|---|---|\n| `muse-spark-1.3`, `muse-spark-1.2`, `muse-spark-1.1` | Text, image | Text | 524,288 tokens |\n\n| Model ID | Input | Output |\n|---|---|---|\n| `muse-ember-1.1`, `muse-ember-1.0` | Text | Text |\n";
        assert_eq!(parse_meta_page(md, "muse-wonder-1.0"), Some(1_048_576));
        assert_eq!(parse_meta_page(md, "muse-spark-1.2"), Some(524_288));
        assert_eq!(parse_meta_page(md, "muse-ember-1.1"), None, "no column in that table");
        assert_eq!(parse_meta_page(md, "otro"), None);
    }

    #[test]
    fn errors_that_say_the_figure() {
        let meta = "You passed 1200064 input tokens and requested 1 output tokens. However, the model's context length is only 1048576 tokens, resulting in a maximum input length of 1048575 tokens.";
        assert_eq!(context_from_error(meta), Some(1_048_576));
        assert_eq!(context_from_error("This model's maximum context length is 128000 tokens. However, your messages resulted in 130000 tokens."), Some(128_000));
        assert_eq!(context_from_error("Bad request"), None);
    }

    #[test]
    fn only_the_official_hosts() {
        assert!(official_host("https://api.openai.com/v1", &["api.openai.com"]));
        assert!(!official_host("https://proxy.empresa.com/v1", &["api.openai.com"]));
        assert!(!official_host("http://127.0.0.1:9999/v1", &["api.meta.ai"]));
    }
}
