//! What a request cost with the user's own API key, from the providers' OFFICIAL public pricing pages, read at
//! runtime (owner, 2026-12-15: nothing fixed per model). No account, no key: only the model id selects a row.
//!
//! - **OpenAI**: `https://developers.openai.com/api/docs/models/<id>.md`, «## Pricing» rows `| Input | $8 | 1M tokens |`
//!   and a bullet for the long-context rates («Above 272,000 input tokens … Standard input costs $16 … output costs $60»).
//! - **Anthropic**: `https://platform.claude.com/docs/en/about-claude/pricing.md`, a table by display name
//!   («Claude Opus 5.5»); some models have one row per prompt length.
//! - **Gemini**: `https://aistudio.google.com/docs/pricing.md.txt`, one section per model with HTML tables; a cell may
//!   carry dated prices or prompt-size tiers.
//! - **Mistral**: `https://docs.mistral.ai/inference/pricing.md`, rows linked to the model slug.
//! - **DeepSeek**: `https://api-docs.deepseek.com/quick_start/pricing.md`, one column per model, peak / off-peak rows.
//! - Meta, Copilot and local providers: no price (`Ok(None)`).
//!
//! These are documentation pages, not contracts: a page that changes shape gives `Ok(None)`, never a wrong number.
//! The log says whether a price was found, never the page text.

use std::time::Duration;

use crate::sse::{self, Who};
use crate::types::*;

const OPENAI_DOCS: &str = "https://developers.openai.com/api/docs/models";
const ANTHROPIC_PRICING: &str = "https://platform.claude.com/docs/en/about-claude/pricing.md";
const GEMINI_PRICING: &str = "https://aistudio.google.com/docs/pricing.md.txt";
const MISTRAL_PRICING: &str = "https://docs.mistral.ai/inference/pricing.md";
const DEEPSEEK_PRICING: &str = "https://api-docs.deepseek.com/quick_start/pricing.md";
const ECB_DAILY: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";
const TIMEOUT: Duration = Duration::from_secs(8);

/// Prices per 1M tokens.
#[derive(Clone, Debug, PartialEq)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    pub long: Option<LongTier>,
    /// «USD».
    pub currency: String,
    /// The page the price was read from.
    pub source: &'static str,
}

/// Rates that apply to the whole request when it sends more than `above_input_tokens`.
#[derive(Clone, Debug, PartialEq)]
pub struct LongTier {
    pub above_input_tokens: u64,
    pub input: f64,
    pub output: f64,
}

impl Price {
    /// The cost of a request (in `currency`): rates are per 1M tokens; the long tier applies to the whole request
    /// when `sent` is above its threshold.
    pub fn cost(&self, sent: u64, received: u64) -> f64 {
        let (input, output) = match &self.long {
            Some(l) if sent > l.above_input_tokens => (l.input, l.output),
            _ => (self.input, self.output),
        };
        (sent as f64 * input + received as f64 * output) / 1_000_000.0
    }
}

fn usd(input: f64, output: f64, long: Option<LongTier>, source: &'static str) -> Price {
    Price { input, output, long, currency: "USD".into(), source }
}

// ---------------------------------------------------------------------------------------------------------------
// Small helpers

fn official_host(base_url: &str, hosts: &[&str]) -> bool {
    let h = base_url.split("://").nth(1).unwrap_or(base_url).split(['/', ':']).next().unwrap_or("");
    hosts.iter().any(|x| h.eq_ignore_ascii_case(x))
}

/// The number right after the first `$` of `s` («$0.15 (0.1275€) /M Tokens» → 0.15, «$1,000» → 1000).
fn dollars(s: &str) -> Option<f64> {
    let rest = &s[s.find('$')? + 1..];
    let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',')).unwrap_or(rest.len());
    let n: String = rest[..end].chars().filter(|c| *c != ',').collect();
    n.trim_end_matches('.').parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0)
}

/// The dollar amount right after `key` in `s`.
fn dollars_after(s: &str, key: &str) -> Option<f64> {
    dollars(&s[s.find(key)? + key.len()..])
}

/// The first integer written with separators in `s` («272,000 input» → 272000); a `k` suffix means thousands.
fn first_integer(s: &str) -> Option<u64> {
    let start = s.find(|c: char| c.is_ascii_digit())?;
    let rest = &s[start..];
    let end = rest.find(|c: char| !(c.is_ascii_digit() || c == ',')).unwrap_or(rest.len());
    let n: u64 = rest[..end].replace(',', "").parse().ok()?;
    let k = rest[end..].starts_with(['k', 'K']);
    Some(if k { n * 1000 } else { n })
}

fn table_cells(line: &str) -> Option<Vec<&str>> {
    let l = line.trim();
    if !l.starts_with('|') {
        return None;
    }
    Some(l.trim_matches('|').split('|').map(str::trim).collect())
}

/// Removes `<sup>…</sup>` and turns `[text](url)` into `text`.
fn clean_cell(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("<sup>") {
        out.push_str(&rest[..i]);
        match rest[i..].find("</sup>") {
            Some(j) => rest = &rest[i + j + "</sup>".len()..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    // Links.
    let mut res = String::new();
    let mut r = out.as_str();
    while let Some(i) = r.find('[') {
        let after = &r[i + 1..];
        match after.find("](") {
            Some(j) if !after[..j].contains(']') => match after[j + 2..].find(')') {
                Some(k) => {
                    res.push_str(&r[..i]);
                    res.push_str(&after[..j]);
                    r = &after[j + 2 + k + 1..];
                }
                None => break,
            },
            _ => {
                res.push_str(&r[..=i]);
                r = &r[i + 1..];
            }
        }
    }
    res.push_str(r);
    res.trim().to_string()
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// «December 31, 2026» (also «Dec 31, 2026») at the start of that day, UTC.
fn parse_date(s: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let s = s.trim_start();
    let word_end = s.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(s.len());
    let word = s[..word_end].to_ascii_lowercase();
    let month = MONTHS.iter().position(|m| word.len() >= 3 && word.starts_with(m))? as i64 + 1;
    let rest = s[word_end..].trim_start();
    let dend = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let day: i64 = rest[..dend].parse().ok()?;
    let rest = rest[dend..].trim_start_matches([',', ' ']);
    let yend = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let year: i64 = rest[..yend].parse().ok().filter(|y| (2000..2200).contains(y))?;
    if !(1..=31).contains(&day) {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400)
}

// ---------------------------------------------------------------------------------------------------------------
// OpenAI

/// OpenAI's model page: the «Pricing» table (Input / Output per 1M tokens) and the long-context bullet.
pub fn parse_openai(md: &str) -> Option<Price> {
    let mut in_pricing = false;
    let (mut input, mut output) = (None, None);
    let mut long = None;
    for line in md.lines() {
        let t = line.trim();
        if t.starts_with("## ") {
            if in_pricing {
                break;
            }
            in_pricing = t.trim_start_matches('#').trim().eq_ignore_ascii_case("pricing");
            continue;
        }
        if !in_pricing {
            continue;
        }
        if let Some(cells) = table_cells(t) {
            if cells.len() >= 3 && cells[2].to_ascii_lowercase().contains("1m tokens") {
                let v = dollars(cells[1]);
                if cells[0].eq_ignore_ascii_case("input") && input.is_none() {
                    input = v;
                } else if cells[0].eq_ignore_ascii_case("output") && output.is_none() {
                    output = v;
                }
            }
        } else if long.is_none() && t.contains("long-context") && t.to_ascii_lowercase().contains("above ") {
            let lower = t.to_ascii_lowercase();
            let above = lower.find("above ").and_then(|i| first_integer(&t[i + 6..]));
            let li = dollars_after(t, "input costs ");
            let lo = dollars_after(t, "output costs ");
            if let (Some(above), Some(li), Some(lo)) = (above, li, lo) {
                long = Some(LongTier { above_input_tokens: above, input: li, output: lo });
            }
        }
    }
    Some(usd(input?, output?, long, OPENAI_DOCS))
}

// ---------------------------------------------------------------------------------------------------------------
// Anthropic

/// «claude-opus-5-5» → «Claude Opus 5.5», «claude-haiku-4-5-20251001» → «Claude Haiku 4.5».
fn anthropic_display_name(id: &str) -> Option<String> {
    let id = id.trim().to_ascii_lowercase();
    let id = id.strip_prefix("claude-")?;
    let mut parts: Vec<&str> = id.split('-').collect();
    if parts.last().is_some_and(|p| p.len() == 8 && p.chars().all(|c| c.is_ascii_digit())) {
        parts.pop();
    }
    if parts.last() == Some(&"latest") {
        parts.pop();
    }
    let family = parts.iter().find(|p| !p.is_empty() && !p.chars().all(|c| c.is_ascii_digit()))?;
    let nums: Vec<&str> = parts.iter().filter(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())).copied().collect();
    let mut f = family.chars();
    let family = f.next()?.to_ascii_uppercase().to_string() + f.as_str();
    let mut name = format!("Claude {family}");
    if !nums.is_empty() {
        name.push(' ');
        name.push_str(&nums.join("."));
    }
    Some(name)
}

/// Anthropic's pricing page: the first table with «Base input tokens» and «Output tokens» columns.
pub fn parse_anthropic(md: &str, model_id: &str) -> Option<Price> {
    let name = anthropic_display_name(model_id)?;
    let mut cols: Option<(usize, usize)> = None;
    let mut base: Option<(f64, f64)> = None;
    let mut long: Option<LongTier> = None;
    let mut seen_table = false;
    for line in md.lines() {
        let Some(cells) = table_cells(line) else {
            if seen_table {
                break;
            }
            continue;
        };
        let Some((ci, co)) = cols else {
            let lower: Vec<String> = cells.iter().map(|c| c.to_ascii_lowercase()).collect();
            let ci = lower.iter().position(|c| c.starts_with("base input"));
            let co = lower.iter().position(|c| c.starts_with("output"));
            if let (Some(ci), Some(co)) = (ci, co) {
                cols = Some((ci, co));
                seen_table = true;
            }
            continue;
        };
        if cells.iter().all(|c| c.chars().all(|ch| matches!(ch, '-' | ':' | ' '))) {
            continue;
        }
        let first = clean_cell(cells[0]);
        let Some(rest) = first.strip_prefix(name.as_str()) else { continue };
        if !(rest.is_empty() || rest.starts_with(' ') || rest.starts_with('(')) {
            continue;
        }
        let (Some(i), Some(o)) = (cells.get(ci).and_then(|c| dollars(c)), cells.get(co).and_then(|c| dollars(c))) else { continue };
        let rest = rest.to_ascii_lowercase();
        if rest.contains("prompts over") || rest.contains("prompts above") {
            let t = rest.find("over").or_else(|| rest.find("above")).and_then(|p| first_integer(&rest[p..]));
            if long.is_none() {
                if let Some(t) = t {
                    long = Some(LongTier { above_input_tokens: t, input: i, output: o });
                }
            }
        } else if base.is_none() {
            base = Some((i, o));
        }
    }
    let (i, o) = base?;
    Some(usd(i, o, long, ANTHROPIC_PRICING))
}

// ---------------------------------------------------------------------------------------------------------------
// Gemini

/// The cells (text) of every row of the first HTML table in `html`.
fn html_rows(html: &str) -> Vec<Vec<String>> {
    let table_start = html.find("<table").unwrap_or(0);
    let table_end = html[table_start..].find("</table>").map(|i| table_start + i).unwrap_or(html.len());
    let t = &html[table_start..table_end];
    let mut rows = Vec::new();
    for row in t.split("<tr").skip(1) {
        let row = row.split("</tr>").next().unwrap_or(row);
        let mut cells = Vec::new();
        let mut rest = row;
        while let Some(i) = rest.find("<t") {
            let after = &rest[i + 2..];
            if !(after.starts_with("d>") || after.starts_with("h>") || after.starts_with("d ") || after.starts_with("h ")) {
                rest = after;
                continue;
            }
            let Some(gt) = after.find('>') else { break };
            let body = &after[gt + 1..];
            let end = body.find("</td>").into_iter().chain(body.find("</th>")).min().unwrap_or(body.len());
            cells.push(body[..end].trim().to_string());
            rest = &body[end..];
        }
        if !cells.is_empty() {
            rows.push(cells);
        }
    }
    rows
}

/// The price in a paid cell: plain `$3.00`, dated lines («$0.75 through December 31, 2026.» / «$1.50 starting January
/// 1, 2027.») picked by `now`, or prompt tiers («$2.00, prompts <= 200k tokens» / «$4.00, prompts > 200k tokens»).
/// Returns `(base, long)` with `long = (threshold, value)`.
fn gemini_cell(cell: &str, now: i64) -> Option<(f64, Option<(u64, f64)>)> {
    let mut base = None;
    let mut long = None;
    let mut dated_pick: Option<f64> = None;
    let mut first_plain = None;
    for line in cell.lines().map(str::trim).filter(|l| l.contains('$')) {
        let v = dollars(line)?;
        let lower = line.to_ascii_lowercase();
        if let Some(i) = lower.find("prompts") {
            let after = lower[i + "prompts".len()..].trim_start();
            if after.starts_with('<') {
                base.get_or_insert(v);
            } else if after.starts_with('>') {
                if let Some(t) = first_integer(after) {
                    long.get_or_insert((t, v));
                }
            }
            continue;
        }
        if let Some(i) = lower.find("through ") {
            let d = parse_date(&line[i + 8..])?;
            if now < d + 86_400 && dated_pick.is_none() {
                dated_pick = Some(v);
            }
            continue;
        }
        if let Some(i) = lower.find("starting ") {
            let d = parse_date(&line[i + 9..])?;
            // A «starting» date that has arrived wins over the earlier «through» price.
            if now >= d {
                dated_pick = Some(v);
            }
            continue;
        }
        if first_plain.is_none() && !lower.contains("storage") {
            first_plain = Some(v);
        }
    }
    let b = base.or(dated_pick).or(first_plain)?;
    Some((b, long))
}

/// Google's pricing page: the section of `model_id`, its first «Standard» table, «Input price» and «Output price».
pub fn parse_gemini(md: &str, model_id: &str, now: i64) -> Option<Price> {
    let id = model_id.trim().trim_start_matches("models/");
    if id.is_empty() {
        return None;
    }
    let marker = format!("[`{id}`](");
    let lines: Vec<&str> = md.lines().collect();
    let at = lines.iter().position(|l| l.contains(&marker))?;
    let start = (0..=at).rev().find(|&i| lines[i].starts_with("## ")).unwrap_or(at);
    let end = (at + 1..lines.len()).find(|&i| lines[i].starts_with("## ")).unwrap_or(lines.len());
    let section = &lines[start..end];
    // The first table after a «Standard» line (else the first table).
    let from = section.iter().position(|l| l.trim().eq_ignore_ascii_case("standard")).unwrap_or(0);
    let html = section[from..].join("\n");
    let rows = html_rows(&html);
    let header = rows.iter().find(|r| r.iter().any(|c| c.to_ascii_lowercase().contains("paid")));
    let paid_col = header.and_then(|h| h.iter().position(|c| c.to_ascii_lowercase().contains("paid")));
    let width = header.map(|h| h.len());
    let cell_of = |r: &Vec<String>| -> Option<String> {
        match (paid_col, width) {
            (Some(c), Some(w)) if r.len() == w => r.get(c).cloned(),
            _ => r.last().cloned(),
        }
    };
    let find = |label: &str| rows.iter().find(|r| r[0].to_ascii_lowercase().starts_with(label)).and_then(cell_of);
    let input = gemini_cell(&find("input price")?, now)?;
    let output = gemini_cell(&find("output price")?, now)?;
    let long = match (input.1, output.1) {
        (Some((t, i)), Some((_, o))) => Some(LongTier { above_input_tokens: t, input: i, output: o }),
        _ => None,
    };
    Some(usd(input.0, output.0, long, GEMINI_PRICING))
}

// ---------------------------------------------------------------------------------------------------------------
// Mistral

/// Mistral's pricing page: the row whose model link slug starts with the id (without `-latest`); first match with a
/// per-token input and output.
pub fn parse_mistral(md: &str, model_id: &str) -> Option<Price> {
    let id = model_id.trim().to_ascii_lowercase();
    let base = id.strip_suffix("-latest").unwrap_or(&id);
    if base.is_empty() {
        return None;
    }
    let per_million = |cell: &str| -> Option<f64> {
        let v = dollars(cell)?;
        let tail = cell[cell.find('$')?..].split_once('/').map(|(_, u)| u.trim().to_ascii_lowercase());
        match tail.as_deref() {
            None | Some("m tokens") => Some(v),
            _ => None,
        }
    };
    for line in md.lines() {
        let Some(cells) = table_cells(line) else { continue };
        if cells.len() < 4 {
            continue;
        }
        let Some(slug) = cells[0].split("(/llms/models/").nth(1).and_then(|r| r.split('/').next()) else { continue };
        let slug = slug.to_ascii_lowercase();
        if !(slug == base || (slug.starts_with(base) && slug[base.len()..].starts_with('-'))) {
            continue;
        }
        if let (Some(i), Some(o)) = (per_million(cells[1]), per_million(cells[3])) {
            return Some(usd(i, o, None, MISTRAL_PRICING));
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------------------------
// DeepSeek

/// Peak hours (01:00-04:00 and 06:00-10:00 UTC, Monday-Friday; holidays ignored).
fn deepseek_peak(now: i64) -> bool {
    let days = now.div_euclid(86_400);
    let weekday = (days + 3).rem_euclid(7); // 1970-01-01 was a Thursday; Monday = 0
    let hour = now.rem_euclid(86_400) / 3600;
    weekday < 5 && ((1..4).contains(&hour) || (6..10).contains(&hour))
}

/// DeepSeek's pricing page: the column named `model_id` in the «MODEL» header row, the cache-miss input and the output
/// rows, peak or off-peak by `now`.
pub fn parse_deepseek(md: &str, model_id: &str, now: i64) -> Option<Price> {
    let want = model_id.trim().to_ascii_lowercase();
    if want.is_empty() {
        return None;
    }
    let peak = deepseek_peak(now);
    let mut col = None;
    let (mut input, mut output) = (None, None);
    for line in md.lines() {
        let Some(cells) = table_cells(line) else { continue };
        if cells.len() < 4 {
            continue;
        }
        if cells[0].eq_ignore_ascii_case("model") {
            // «deepseek-flash(1)» → «deepseek-flash».
            let found = cells.iter().skip(1).position(|c| {
                let c = c.trim();
                let c = match c.rfind('(') {
                    Some(i) if c.ends_with(')') && c[i + 1..c.len() - 1].chars().all(|d| d.is_ascii_digit()) => &c[..i],
                    _ => c,
                };
                c.eq_ignore_ascii_case(&want)
            });
            if let Some(f) = found {
                col = Some(f + 1);
            }
            continue;
        }
        let Some(c) = col else { continue };
        if !cells[0].to_ascii_uppercase().starts_with("PRICING") {
            continue;
        }
        let kind = cells[1].to_ascii_uppercase();
        let when = cells[2].to_ascii_uppercase();
        let is_peak_row = when == "PEAK";
        if !(is_peak_row || when == "OFF-PEAK") || is_peak_row != peak {
            continue;
        }
        let v = cells.get(c).and_then(|x| dollars(x));
        if kind.contains("INPUT") && kind.contains("CACHE MISS") {
            input = input.or(v);
        } else if kind.contains("OUTPUT") {
            output = output.or(v);
        }
    }
    Some(usd(input?, output?, None, DEEPSEEK_PRICING))
}

// ---------------------------------------------------------------------------------------------------------------
// ECB

/// The ECB daily file: `<Cube currency='USD' rate='1.0733'/>` is USD per 1 EUR.
pub fn parse_ecb(xml: &str) -> Option<f64> {
    let i = xml.find("currency='USD'").or_else(|| xml.find("currency=\"USD\""))?;
    let tag_start = xml[..i].rfind('<')?;
    let tag_end = i + xml[i..].find('>')?;
    let tag = &xml[tag_start..tag_end];
    let r = tag.find("rate=")?;
    let rest = &tag[r + 5..];
    let q = rest.chars().next().filter(|c| *c == '\'' || *c == '"')?;
    let val = rest[1..].split(q).next()?;
    val.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0)
}

/// USD per 1 EUR, from the ECB's daily reference rates.
pub fn usd_per_eur() -> Result<Option<f64>, LlmError> {
    let who = Who { label: "ECB", model: String::new(), tools: false };
    let xml = sse::get_text(&who, TIMEOUT, ECB_DAILY, &[])?;
    let rate = parse_ecb(&xml);
    folio_log::debug("llm: price read", &[("provider", "ecb".into()), ("found", rate.is_some().into())]);
    Ok(rate)
}

// ---------------------------------------------------------------------------------------------------------------
// Fetching

fn fetch(label: &'static str, model: &str, url: &str) -> Result<Option<String>, LlmError> {
    let who = Who { label, model: model.to_string(), tools: false };
    match sse::get_text(&who, TIMEOUT, url, &[]) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind == ErrorKind::ModelNotFound || e.detail.as_deref().is_some_and(|d| d.contains("404")) => Ok(None),
        Err(e) => Err(e),
    }
}

fn found(provider: &'static str, p: Option<Price>) -> Result<Option<Price>, LlmError> {
    folio_log::debug("llm: price read", &[("provider", provider.into()), ("found", p.is_some().into())]);
    Ok(p)
}

/// The price of `model` for `kind`, read from the provider's official page. Only for the provider's official host
/// (a proxy or compatible server may charge anything).
pub fn price_for(kind: ProviderKind, model: &str, base_url: &str, now_unix_secs: i64) -> Result<Option<Price>, LlmError> {
    let model = model.trim();
    if model.is_empty() {
        return Ok(None);
    }
    let base = if base_url.trim().is_empty() { kind.default_base_url() } else { base_url };
    match kind {
        ProviderKind::OpenAi => {
            if !official_host(base, &["api.openai.com", "eu.api.openai.com", "us.api.openai.com"]) {
                return Ok(None);
            }
            let mut ids = vec![model.to_string()];
            let parts: Vec<&str> = model.split('-').collect();
            if parts.len() > 3 && parts[parts.len() - 3..].iter().all(|p| p.chars().all(|c| c.is_ascii_digit())) {
                ids.push(parts[..parts.len() - 3].join("-"));
            }
            for id in ids {
                let url = format!("{OPENAI_DOCS}/{}.md", crate::anthropic::encode(&id));
                if let Some(md) = fetch("OpenAI", model, &url)? {
                    if let Some(p) = parse_openai(&md) {
                        return found("openai", Some(p));
                    }
                }
            }
            found("openai", None)
        }
        ProviderKind::Anthropic => {
            if !official_host(base, &["api.anthropic.com"]) {
                return Ok(None);
            }
            let p = fetch("Anthropic", model, ANTHROPIC_PRICING)?.and_then(|md| parse_anthropic(&md, model));
            found("anthropic", p)
        }
        ProviderKind::Gemini => {
            if !official_host(base, &["generativelanguage.googleapis.com"]) {
                return Ok(None);
            }
            let p = fetch("Gemini", model, GEMINI_PRICING)?.and_then(|md| parse_gemini(&md, model, now_unix_secs));
            found("gemini", p)
        }
        ProviderKind::Mistral => {
            if !official_host(base, &["api.mistral.ai", "api.eu.mistral.ai"]) {
                return Ok(None);
            }
            let p = fetch("Mistral", model, MISTRAL_PRICING)?.and_then(|md| parse_mistral(&md, model));
            found("mistral", p)
        }
        ProviderKind::DeepSeek => {
            if !official_host(base, &["api.deepseek.com"]) {
                return Ok(None);
            }
            let p = fetch("DeepSeek", model, DEEPSEEK_PRICING)?.and_then(|md| parse_deepseek(&md, model, now_unix_secs));
            found("deepseek", p)
        }
        // No public per-token price: Meta's API, Copilot (licence credits), local engines, the fake provider.
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-15 12:00 UTC (a Tuesday).
    const NOW: i64 = 1_797_336_000;

    #[test]
    fn dates() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(parse_date("December 31, 2026.").unwrap(), days_from_civil(2026, 12, 31) * 86_400);
        assert_eq!(NOW, days_from_civil(2026, 12, 15) * 86_400 + 12 * 3600);
        assert_eq!(parse_date("nonsense"), None);
    }

    const OPENAI: &str = "## Pricing\n\nPrices are per 1M tokens.\n\n### Text tokens\n\n| Metric | Price | Unit |\n| --- | ---: | --- |\n| Input | $8 | 1M tokens |\n| Cached input | $0.4 | 1M tokens |\n| Cache writes | $10 | 1M tokens |\n| Output | $40 | 1M tokens |\n\n- The cache write price covers 30 minutes of retention.\n- Above 272,000 input tokens, long-context rates apply to the entire request. Standard input costs $16, cached input costs $0.80, and output costs $60 per million tokens. Cache writes cost $20.\n- Batch costs half.\n\n## Endpoints\n\n| Input | $1 | 1M tokens |\n";

    #[test]
    fn openai_as_published() {
        let p = parse_openai(OPENAI).unwrap();
        assert_eq!((p.input, p.output), (8.0, 40.0));
        assert_eq!(p.long, Some(LongTier { above_input_tokens: 272_000, input: 16.0, output: 60.0 }));
        assert_eq!(p.currency, "USD");
        let short = OPENAI.lines().filter(|l| !l.contains("long-context")).collect::<Vec<_>>().join("\n");
        assert_eq!(parse_openai(&short).unwrap().long, None);
        // A changed page: nothing, not a wrong number.
        assert_eq!(parse_openai("## Pricing\n\nContact sales."), None);
        assert_eq!(parse_openai("# Model\n\n## Details\n"), None);
    }

    #[test]
    fn cost_uses_the_long_tier_for_the_whole_request() {
        let p = parse_openai(OPENAI).unwrap();
        assert!((p.cost(100_000, 10_000) - (0.8 + 0.4)).abs() < 1e-9);
        assert!((p.cost(300_000, 10_000) - (4.8 + 0.6)).abs() < 1e-9);
        assert!((p.cost(272_000, 0) - 272_000.0 * 8.0 / 1e6).abs() < 1e-9, "the threshold itself is not above");
    }

    const ANTHROPIC: &str = "| Model | Base input tokens | 5m cache writes | 1h cache writes | Cache hits and refreshes | Output tokens |\n| :---- | :---- | :---- | :---- | :---- | :---- |\n| Claude Mythos 5.2 ([limited availability](https://support.claude.com/articles/14604842)) | $8 / MTok | $10 / MTok | $16 / MTok | $0.20 / MTok<sup>1</sup> | $40 / MTok |\n| Claude Opus 5.5 | $4 / MTok | $5 / MTok | $8 / MTok | $0.20 / MTok<sup>2</sup> | $20 / MTok |\n| Claude Opus 5 | $5 / MTok | $6.25 / MTok | $10 / MTok | $0.50 / MTok | $25 / MTok |\n| Claude Opus 4.1 ([retired, except on Bedrock](https://platform.claude.com/docs/en/about-claude/model-deprecations)) | $15 / MTok | $18.75 / MTok | $30 / MTok | $1.50 / MTok | $75 / MTok |\n| Claude Sonnet 5 | $2 / MTok<sup>3</sup> | $2.50 / MTok | $4 / MTok | $0.20 / MTok | $10 / MTok<sup>3</sup> |\n| Claude Haiku 5.5 (for prompts up to 100,000 tokens) | $0.10 / MTok | $0.125 / MTok | $0.20 / MTok | $0.01 / MTok | $0.50 / MTok |\n| Claude Haiku 5.5 (for prompts over 100,000 tokens) | $0.50 / MTok | $0.625 / MTok | $1 / MTok | $0.05 / MTok | $2.50 / MTok |\n| Claude Haiku 4.5 | $1 / MTok | $1.25 / MTok | $2 / MTok | $0.10 / MTok | $5 / MTok |\n\n*<sup>1 Cache hits</sup>*\n";

    #[test]
    fn anthropic_names() {
        assert_eq!(anthropic_display_name("claude-opus-5-5").as_deref(), Some("Claude Opus 5.5"));
        assert_eq!(anthropic_display_name("claude-haiku-4-5-20251001").as_deref(), Some("Claude Haiku 4.5"));
        assert_eq!(anthropic_display_name("claude-opus-5").as_deref(), Some("Claude Opus 5"));
        assert_eq!(anthropic_display_name("claude-3-5-sonnet-20241022").as_deref(), Some("Claude Sonnet 3.5"));
        assert_eq!(anthropic_display_name("gpt-5"), None);
    }

    #[test]
    fn anthropic_as_published() {
        let p = parse_anthropic(ANTHROPIC, "claude-opus-5-5").unwrap();
        assert_eq!((p.input, p.output, p.long), (4.0, 20.0, None));
        let p = parse_anthropic(ANTHROPIC, "claude-opus-5").unwrap();
        assert_eq!((p.input, p.output), (5.0, 25.0), "Opus 5 is not Opus 5.5");
        let p = parse_anthropic(ANTHROPIC, "claude-sonnet-5").unwrap();
        assert_eq!((p.input, p.output), (2.0, 10.0), "footnote marks ignored");
        let p = parse_anthropic(ANTHROPIC, "claude-opus-4-1-20250805").unwrap();
        assert_eq!((p.input, p.output), (15.0, 75.0), "retired suffix ignored");
        let p = parse_anthropic(ANTHROPIC, "claude-mythos-5-2").unwrap();
        assert_eq!((p.input, p.output), (8.0, 40.0));
        let p = parse_anthropic(ANTHROPIC, "claude-haiku-5-5").unwrap();
        assert_eq!((p.input, p.output), (0.10, 0.50));
        assert_eq!(p.long, Some(LongTier { above_input_tokens: 100_000, input: 0.50, output: 2.50 }));
        let p = parse_anthropic(ANTHROPIC, "claude-haiku-4-5-20251001").unwrap();
        assert_eq!((p.input, p.output, p.long), (1.0, 5.0, None));
        assert_eq!(parse_anthropic(ANTHROPIC, "claude-opus-9"), None);
        assert_eq!(parse_anthropic("# Pricing\n\nMoved.", "claude-opus-5"), None);
    }

    fn gemini_row(label: &str, tag: &str, free: &str, paid: &str) -> String {
        format!("<tr>\n<{tag}>\n\n{label}\n\n</{tag}>\n<td>\n\n{free}\n\n</td>\n<td>\n\n{paid}\n\n</td>\n</tr>\n")
    }

    fn gemini_page(id: &str, input: &str, output: &str) -> String {
        format!(
            "## Other {{#other}}\n\n*[`other`](/docs/models/other)*\n\nStandard\n\n<table><tr><th>Feature</th><th>Free Tier</th><th>Paid Tier, per 1M tokens in USD</th></tr>{}{}</table>\n\n## Model {{#{id}}}\n\n*[`{id}`](/docs/models/{id})*\n\nStandard\n\n<table>\n<thead>\n<tr>\n<th>\n\nFeature\n\n</th>\n<th>\n\nFree Tier\n\n</th>\n<th>\n\nPaid Tier, per 1M tokens in USD\n\n</th>\n</tr>\n</thead>\n<tbody>\n{}{}</tbody>\n</table>\n\nBatch\n\n<table><tr><td>Input price</td><td>x</td><td>$0.01</td></tr></table>\n",
            gemini_row("Input price", "th", "Free", "$9.99"),
            gemini_row("Output price", "td", "Free", "$9.99"),
            gemini_row("Input price", "th", "Not available", input),
            gemini_row("Output price (including thinking tokens)", "td", "Not available", output),
        )
    }

    #[test]
    fn gemini_plain() {
        let md = gemini_page("gemini-4-neon", "$3.00", "$15.00");
        let p = parse_gemini(&md, "gemini-4-neon", NOW).unwrap();
        assert_eq!((p.input, p.output, p.long), (3.0, 15.0, None));
        assert_eq!(parse_gemini(&md, "gemini-4-other", NOW), None);
        assert_eq!(parse_gemini(&md, "models/gemini-4-neon", NOW).unwrap().input, 3.0);
    }

    #[test]
    fn gemini_dated() {
        let md = gemini_page(
            "gemini-3.8-flash",
            "$0.75 through December 31, 2026.   \n$1.50 starting January 1, 2027.",
            "$3.75 through December 31, 2026.   \n$7.50 starting January 1, 2027.",
        );
        let p = parse_gemini(&md, "gemini-3.8-flash", NOW).unwrap();
        assert_eq!((p.input, p.output), (0.75, 3.75));
        let later = days_from_civil(2027, 1, 1) * 86_400 + 5;
        let p = parse_gemini(&md, "gemini-3.8-flash", later).unwrap();
        assert_eq!((p.input, p.output), (1.5, 7.5));
        let last = days_from_civil(2026, 12, 31) * 86_400 + 80_000;
        assert_eq!(parse_gemini(&md, "gemini-3.8-flash", last).unwrap().input, 0.75);
    }

    #[test]
    fn gemini_prompt_tiers() {
        let md = gemini_page(
            "gemini-3.1-pro-preview",
            "$2.00, prompts <= 200k tokens    \n$4.00, prompts > 200k tokens",
            "$12.00, prompts <= 200k tokens    \n$18.00, prompts > 200k",
        );
        let p = parse_gemini(&md, "gemini-3.1-pro-preview", NOW).unwrap();
        assert_eq!((p.input, p.output), (2.0, 12.0));
        assert_eq!(p.long, Some(LongTier { above_input_tokens: 200_000, input: 4.0, output: 18.0 }));
    }

    #[test]
    fn gemini_changed_page() {
        let md = gemini_page("gemini-4-neon", "Contact sales", "Contact sales");
        assert_eq!(parse_gemini(&md, "gemini-4-neon", NOW), None);
        assert_eq!(parse_gemini("# nothing", "gemini-4-neon", NOW), None);
    }

    const MISTRAL: &str = "| Model | Input | Cached input | Output |\n| --- | --- | --- | --- |\n| [GLM 5.3 Flash](/llms/models/zai-glm-5-3-flash/llms.txt) | $0.15 (0.1275€) /M Tokens | $0.03 (0.0255€) /M Tokens | $0.5 (0.425€) /M Tokens |\n| [Mistral Small 4](/llms/models/mistral-small-4-0-26-03/llms.txt) | $0.15 (0.1275€) /M Tokens | - | $0.6 (0.51€) /M Tokens |\n| [Mistral Large 4](/llms/models/mistral-large-4-0/llms.txt) | $0.7 (0.595€) /M Tokens | $0.07 (0.0595€) /M Tokens | $2.1 (1.785€) /M Tokens |\n| [Mistral 7B](/llms/models/mistral-7b/llms.txt) | $0.25 (0.2€) | - | $0.25 (0.2€) |\n| [OCR 4.1](/llms/models/ocr-4-1/llms.txt) | $4 (3.4€) /1000 Pages | - | - |\n| [Voxtral Small](/llms/models/voxtral-small-25-07/llms.txt) | $0.004 (0.0034€) /Min | - | $0.3 (0.34€) /M Tokens |\n";

    #[test]
    fn mistral_as_published() {
        let p = parse_mistral(MISTRAL, "mistral-small-latest").unwrap();
        assert_eq!((p.input, p.output), (0.15, 0.6));
        let p = parse_mistral(MISTRAL, "mistral-large-latest").unwrap();
        assert_eq!((p.input, p.output), (0.7, 2.1));
        assert_eq!(parse_mistral(MISTRAL, "mistral-7b").unwrap().input, 0.25);
        assert_eq!(parse_mistral(MISTRAL, "mistral-small-4-0-26-03").unwrap().output, 0.6);
        assert_eq!(parse_mistral(MISTRAL, "ocr-latest"), None, "priced per page");
        assert_eq!(parse_mistral(MISTRAL, "voxtral-small-latest"), None, "priced per minute");
        assert_eq!(parse_mistral(MISTRAL, "mistral-medium-latest"), None);
        assert_eq!(parse_mistral(MISTRAL, "mistral-sma"), None, "a prefix needs a dash after it");
    }

    const DEEPSEEK: &str = "| MODEL | MODEL | MODEL | deepseek-flash(1) | deepseek-v4-pro |\n| --- | --- | --- | --- | --- |\n| MODEL VERSION | MODEL VERSION | MODEL VERSION | DeepSeek-V4.1-Flash-1214 | DeepSeek-V4-Pro-0813 |\n| PRICING(2) | 1M INPUT TOKENS / (CACHE HIT) | OFF-PEAK | $0.003 | $0.022 |\n| PRICING(2) | 1M INPUT TOKENS / (CACHE HIT) | PEAK | $0.006 | $0.044 |\n| PRICING(2) | 1M INPUT TOKENS / (CACHE MISS) | OFF-PEAK | $0.15 | $0.66 |\n| PRICING(2) | 1M INPUT TOKENS / (CACHE MISS) | PEAK | $0.3 | $1.32 |\n| PRICING(2) | 1M OUTPUT TOKENS | OFF-PEAK | $0.6 | $1.98 |\n| PRICING(2) | 1M OUTPUT TOKENS | PEAK | $1.2 | $3.96 |\n";

    #[test]
    fn deepseek_peak_hours() {
        let day = days_from_civil(2026, 12, 15) * 86_400; // Tuesday
        assert!(deepseek_peak(day + 2 * 3600));
        assert!(deepseek_peak(day + 6 * 3600));
        assert!(!deepseek_peak(day + 4 * 3600));
        assert!(!deepseek_peak(day + 10 * 3600));
        assert!(!deepseek_peak(day + 12 * 3600));
        let saturday = days_from_civil(2026, 12, 19) * 86_400;
        assert!(!deepseek_peak(saturday + 2 * 3600));
    }

    #[test]
    fn deepseek_as_published() {
        let day = days_from_civil(2026, 12, 15) * 86_400;
        let p = parse_deepseek(DEEPSEEK, "deepseek-flash", day + 12 * 3600).unwrap();
        assert_eq!((p.input, p.output), (0.15, 0.6));
        let p = parse_deepseek(DEEPSEEK, "deepseek-flash", day + 7 * 3600).unwrap();
        assert_eq!((p.input, p.output), (0.3, 1.2));
        let p = parse_deepseek(DEEPSEEK, "deepseek-v4-pro", day + 7 * 3600).unwrap();
        assert_eq!((p.input, p.output), (1.32, 3.96));
        assert_eq!(parse_deepseek(DEEPSEEK, "deepseek-unknown", NOW), None);
        assert_eq!(parse_deepseek("# moved", "deepseek-flash", NOW), None);
    }

    #[test]
    fn ecb() {
        let xml = "<Cube><Cube time='2026-12-14'><Cube currency='USD' rate='1.0733'/><Cube currency='JPY' rate='160.1'/></Cube></Cube>";
        assert_eq!(parse_ecb(xml), Some(1.0733));
        assert_eq!(parse_ecb("<Cube currency='JPY' rate='160.1'/>"), None);
        assert_eq!(parse_ecb("<Cube currency='USD' rate='abc'/>"), None);
        assert_eq!(parse_ecb(""), None);
    }

    #[test]
    fn only_official_hosts_and_known_kinds() {
        assert_eq!(price_for(ProviderKind::OpenAi, "gpt-x", "https://proxy.empresa.com/v1", NOW), Ok(None));
        assert_eq!(price_for(ProviderKind::Meta, "muse", "https://api.meta.ai/v1", NOW), Ok(None));
        assert_eq!(price_for(ProviderKind::Ollama, "llama", "http://127.0.0.1:11434", NOW), Ok(None));
        assert_eq!(price_for(ProviderKind::Mistral, "", "https://api.mistral.ai/v1", NOW), Ok(None));
    }
}
