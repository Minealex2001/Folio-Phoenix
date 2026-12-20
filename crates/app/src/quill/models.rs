//! The models Quill recommends for each provider with a key (owner, 2026-12-14): first the fast and cheap one, then
//! a more capable one. Checked on 2026-12-14 against each provider's own pages (names change often: check again
//! when a provider launches models):
//! - OpenAI: <https://developers.openai.com/api/docs/models> — `gpt-6-luna` («most efficient model», $0.10 / $0.50
//!   per 1M tokens), `gpt-6.1-terra` («fast and efficient», $1 / $5). No aliases documented.
//! - Anthropic: <https://platform.claude.com/docs/en/about-claude/models/overview> — `claude-haiku-5-5` (fastest,
//!   from $0.10 / $0.50), `claude-sonnet-5-5` («best combination of speed and intelligence», $2 / $10).
//! - Gemini: <https://aistudio.google.com/docs/models.md?generate-content=true> and
//!   <https://aistudio.google.com/docs/pricing.md> — `gemini-3.5-flash-lite` («fastest, most cost-effective 3.5
//!   model», $0.30 / $2.50), `gemini-4-hydrogen` (balanced Gemini 4, $1.50 / $7.50).
//! - Mistral: <https://docs.mistral.ai/models/mistral-small-4-0-26-03> (`mistral-small-latest`, $0.15 / $0.60) and
//!   <https://docs.mistral.ai/models/mistral-large-4-0> (`mistral-large-4-0`, $0.70 / $2.10). Which ones the EU
//!   endpoint serves is not documented («Regional endpoints only serve models hosted in that region»,
//!   <https://docs.mistral.ai/studio-api/regional-inference>): only listed models are offered.
//! - Meta: <https://dev.meta.ai/docs/choose-a-model> and <https://dev.meta.ai/docs/pricing-rate-limits> —
//!   `muse-ember-1.1` («efficient execution of high-volume, repeated work», $0.07 / $0.35), `muse-spark-1.3`
//!   ($1.25 / $4.25).
//! - DeepSeek: <https://api-docs.deepseek.com/quick_start/pricing> — `deepseek-flash` (DeepSeek-V4.1-Flash, $0.15 /
//!   $0.60 off-peak, cache miss), `deepseek-v4-pro` (DeepSeek-V4-Pro, $0.66 / $1.98 off-peak). The retired
//!   `deepseek-v4-flash` is still accepted and served by the Flash model.

use folio_llm::ProviderKind;

/// One recommended model: the ids it may be listed as (preferred first: a documented alias, then the pinned id)
/// and a short note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Curated {
    pub ids: &'static [&'static str],
    pub note: &'static str,
}

/// Message ids (shown through `folio_i18n::tr_static`).
const FAST: &str = "quillui-misc-fast";
const CAPABLE: &str = "quillui-misc-capable";

/// The recommended models of a provider, the fast and cheap one first.
pub fn curated(kind: ProviderKind) -> &'static [Curated] {
    match kind {
        ProviderKind::OpenAi => &[Curated { ids: &["gpt-6-luna"], note: FAST }, Curated { ids: &["gpt-6.1-terra"], note: CAPABLE }],
        ProviderKind::Anthropic => &[Curated { ids: &["claude-haiku-5-5"], note: FAST }, Curated { ids: &["claude-sonnet-5-5"], note: CAPABLE }],
        ProviderKind::Gemini => &[Curated { ids: &["gemini-3.5-flash-lite"], note: FAST }, Curated { ids: &["gemini-4-hydrogen"], note: CAPABLE }],
        ProviderKind::Mistral => &[
            Curated { ids: &["mistral-small-latest", "mistral-small-2603", "mistral-small-4-0-26-03"], note: FAST },
            Curated { ids: &["mistral-large-latest", "mistral-large-4-0"], note: CAPABLE },
        ],
        ProviderKind::Meta => &[Curated { ids: &["muse-ember-1.1"], note: FAST }, Curated { ids: &["muse-spark-1.3"], note: CAPABLE }],
        ProviderKind::DeepSeek => &[Curated { ids: &["deepseek-flash", "deepseek-v4-flash"], note: FAST }, Curated { ids: &["deepseek-v4-pro"], note: CAPABLE }],
        _ => &[],
    }
}

/// What the model picker shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picker {
    /// Recommended models (id as the account lists it, note); the first carries «Recomendado».
    pub recommended: Vec<(String, &'static str)>,
    /// «Otros modelos»: the rest of the account's chat models.
    pub others: Vec<String>,
    /// The model to select.
    pub selected: String,
}

impl Picker {
    pub fn all(&self) -> impl Iterator<Item = &String> {
        self.recommended.iter().map(|(m, _)| m).chain(self.others.iter())
    }
}

/// Builds the picker from the account's chat models (`live`, already filtered by `chat_models`; `None` when
/// listing failed) and the model chosen before (`current`, kept if it is still offered).
///
/// Preselection: the current model if offered; else the first recommended model the account lists; else, only if
/// listing failed, the first recommended anyway; else the first of the list. Never alphabetical when a recommended
/// one is there.
pub fn picker(kind: ProviderKind, live: Option<&[String]>, current: &str) -> Picker {
    let cur = curated(kind);
    let mut p = Picker::default();
    match live {
        Some(list) => {
            for c in cur {
                if let Some(id) = c.ids.iter().find(|id| list.iter().any(|m| m == *id)) {
                    p.recommended.push((id.to_string(), folio_i18n::tr_static(c.note)));
                }
            }
            p.others = list.iter().filter(|m| !p.recommended.iter().any(|(r, _)| r == *m)).cloned().collect();
        }
        None => p.recommended = cur.iter().map(|c| (c.ids[0].to_string(), folio_i18n::tr_static(c.note))).collect(),
    }
    p.selected = if !current.is_empty() && p.all().any(|m| m == current) {
        current.to_string()
    } else {
        p.recommended.first().map(|(m, _)| m.clone()).or_else(|| p.others.first().cloned()).unwrap_or_default()
    };
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn every_key_provider_recommends_a_fast_model_first() {
        for k in super::super::service::cloud_kinds() {
            let c = curated(k);
            assert!(c.len() >= 2, "{k:?}");
            assert_eq!(c[0].note, FAST);
        }
        assert!(curated(ProviderKind::Ollama).is_empty());
    }

    #[test]
    fn recommended_first_then_the_rest() {
        let live = v(&["gpt-4.1", "gpt-6-luna", "gpt-6.1-terra", "gpt-6.3-astra"]);
        let p = picker(ProviderKind::OpenAi, Some(&live), "");
        assert_eq!(p.recommended, vec![("gpt-6-luna".to_string(), folio_i18n::tr_static(FAST)), ("gpt-6.1-terra".to_string(), folio_i18n::tr_static(CAPABLE))]);
        assert_eq!(p.others, v(&["gpt-4.1", "gpt-6.3-astra"]));
        assert_eq!(p.selected, "gpt-6-luna");
        // A saved choice that is still offered stays.
        assert_eq!(picker(ProviderKind::OpenAi, Some(&live), "gpt-6.3-astra").selected, "gpt-6.3-astra");
        // A saved choice no longer offered falls back to the recommendation.
        assert_eq!(picker(ProviderKind::OpenAi, Some(&live), "gpt-3").selected, "gpt-6-luna");
    }

    #[test]
    fn the_first_recommended_the_account_lists() {
        // Only the capable one listed (e.g. an EU endpoint without the small model): it is preselected.
        let live = v(&["codestral-latest", "mistral-large-4-0"]);
        let p = picker(ProviderKind::Mistral, Some(&live), "");
        assert_eq!(p.recommended, vec![("mistral-large-4-0".to_string(), folio_i18n::tr_static(CAPABLE))]);
        assert_eq!(p.selected, "mistral-large-4-0");
        // The alias is preferred over the pinned id when both are listed.
        let live = v(&["mistral-small-2603", "mistral-small-latest"]);
        assert_eq!(picker(ProviderKind::Mistral, Some(&live), "").selected, "mistral-small-latest");
    }

    #[test]
    fn none_recommended_listed_or_listing_failed() {
        // Listed, but none recommended: the first of the list (never a model the account lacks).
        let live = v(&["zeta-model", "alpha-model"]);
        let p = picker(ProviderKind::Gemini, Some(&live), "");
        assert!(p.recommended.is_empty());
        assert_eq!(p.selected, "zeta-model");
        // Listing failed: the recommended ones anyway.
        let p = picker(ProviderKind::Gemini, None, "");
        assert_eq!(p.selected, "gemini-3.5-flash-lite");
        assert!(p.others.is_empty());
        // Nothing at all.
        assert_eq!(picker(ProviderKind::Ollama, Some(&[]), "").selected, "");
    }
}
