//! Pictures Quill draws (docs/QUILL_CLOUD.md, mockup `crates/ui/mockup/quill-voz/`): who draws them, the tool a model asks
//! for one with, and how one is kept in its chat. Nothing is drawn, nor sent, until the person says so.

use folio_cloud_proto::ink::{Draw, DrawShape};
use folio_i18n::{decimal, tr};
use folio_llm::{CancelToken, ErrorKind, LlmError, ToolCall, ToolSpec};
use serde_json::{Map, Value, json};

use crate::cloud::{self, What};

pub const T_CREATE_IMAGE: &str = "create_image";
/// What is sent, at most, with the text of the page.
pub const MOST: usize = 8_000;
/// Of the page.
const MOST_PAGE: usize = 4_000;

/// Who draws.
#[derive(Clone)]
pub enum By {
    Cloud { eu: bool, given: Vec<String> },
    /// The user's own key.
    #[cfg(not(target_arch = "wasm32"))]
    Own(folio_llm::ProviderConfig),
}

/// A picture, just drawn.
pub struct Made {
    pub mime: String,
    pub data: Vec<u8>,
    /// The company.
    pub by: String,
    /// Drops it took. `None`: nothing is counted.
    pub drops: Option<i64>,
}

pub fn shape_word(s: DrawShape) -> &'static str {
    match s {
        DrawShape::Square => "square",
        DrawShape::Wide => "wide",
        DrawShape::Tall => "tall",
    }
}

pub fn shape_of(w: &str) -> DrawShape {
    match w {
        "square" => DrawShape::Square,
        "tall" => DrawShape::Tall,
        _ => DrawShape::Wide,
    }
}

fn cut(s: &str, most: usize) -> &str {
    &s[..s.floor_char_boundary(most)]
}

/// What is asked, with the page it is for.
pub fn with_page(what: &str, page: &str) -> String {
    let page = cut(page.trim(), MOST_PAGE);
    if page.is_empty() { what.trim().into() } else { format!("{}\n\nIt goes in this page. Use it only as context, and do not write it in the picture:\n{page}", what.trim()) }
}

pub async fn draw(by: &By, what: &str, shape: DrawShape, stop: &CancelToken) -> Result<Made, LlmError> {
    let what = cut(what.trim(), MOST).to_string();
    match by {
        By::Cloud { eu, given } => {
            let drops = cloud::now().and_then(|i| cloud::takes(&i, What::Picture, 0));
            let (p, by) = cloud::draw(Draw { what, shape }, *eu, given, stop).await?;
            Ok(Made { mime: p.mime, data: p.data, by, drops })
        }
        #[cfg(not(target_arch = "wasm32"))]
        By::Own(cfg) => {
            use folio_llm::media::{self, DrawRequest, Shape};
            let models = folio_llm::provider_for(cfg.clone()).list_models_later().await?;
            let model = drawer(&models).ok_or_else(|| LlmError::new(ErrorKind::ModelNotFound, tr!("quillcore-pictures-no-model")))?;
            let shape = match shape {
                DrawShape::Square => Shape::Square,
                DrawShape::Wide => Shape::Wide,
                DrawShape::Tall => Shape::Tall,
            };
            // A picture takes far longer than the first word of an answer.
            let cfg = folio_llm::ProviderConfig { model, timeout: std::time::Duration::from_secs(300), ..cfg.clone() };
            let d = media::draw(&cfg, &DrawRequest { what, shape, quality: "medium".into() }, stop)?;
            Ok(Made { mime: d.mime.into(), data: d.data, by: cfg.kind.label().into(), drops: None })
        }
    }
}

/// The newest that draws among the models of an account; of two, the one for everyday pictures
/// (<https://developers.openai.com/api/docs/guides/image-generation>, read 2026-12-25).
pub fn drawer(models: &[String]) -> Option<String> {
    let rank = |m: &String| {
        let rest = m.strip_prefix("gpt-image-")?;
        let (version, name) = rest.split_once('-').unwrap_or((rest, ""));
        let version: Vec<u32> = version.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
        // (one of a given day is the same as the one without it)
        Some((version, name == "flare", name.is_empty(), std::cmp::Reverse(name.len())))
    };
    models.iter().filter_map(|m| Some((rank(m)?, m))).max_by(|a, b| a.0.cmp(&b.0)).map(|(_, m)| m.clone())
}

/// «46 gotas · quedan 1.412», of Quill Cloud.
pub fn cost() -> String {
    let i = cloud::now().unwrap_or_default();
    match (cloud::takes(&i, What::Picture, 0), &i.ink) {
        (Some(n), Some(ink)) => tr!("quillcore-pictures-cost", n = n, shown = number(n).as_str(), left = number(cloud::drops(cloud::left(ink))).as_str()),
        _ => tr!("quillcore-pictures-no-limit"),
    }
}

/// «Si la paras, gasta igual sus 46 gotas.» `None`: what is asked of Quill Cloud is not counted.
pub fn stopping() -> Option<String> {
    let i = cloud::now()?;
    i.ink.as_ref()?;
    cloud::takes(&i, What::Picture, 0).map(|n| tr!("quillcore-pictures-stopping", n = n, shown = number(n).as_str()))
}

/// «OpenAI · 46 gotas»
pub fn made_by(by: &str, drops: Option<i64>) -> String {
    match drops {
        Some(n) => format!("{by} · {}", tr!("quillcore-pictures-drops", n = n, shown = number(n).as_str())),
        None => by.into(),
    }
}

/// «1.412»
pub fn number(n: i64) -> String {
    let s = n.max(0).to_string();
    let sep = if decimal(0.5, 1).contains(',') { '.' } else { ',' };
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(sep);
        }
        out.push(c);
    }
    out
}

// -- asked for with words ------------------------------------------------------------------------

pub fn is_picture(tool: &str) -> bool {
    tool == T_CREATE_IMAGE
}

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: T_CREATE_IMAGE.into(),
        description: "Proposes a picture (an illustration, a cover, a drawing) to the user. Use it only when the user asks for a picture. \
The user sees your description and decides whether it is drawn; it appears in this conversation, not in a page. Not for diagrams or charts: write those as Mermaid."
            .into(),
        parameters: json!({"type": "object", "properties": {
            "description": {"type": "string", "description": "What the picture shows, in one to three sentences, in the user's language."},
            "shape": {"type": "string", "enum": ["wide", "square", "tall"], "description": "Default: wide."}
        }, "required": ["description"]}),
    }
}

/// What a call asks for.
pub fn asked(call: &ToolCall) -> Result<(String, DrawShape), String> {
    let what = call.arguments["description"].as_str().unwrap_or_default().trim();
    if what.is_empty() {
        return Err("\"description\" is missing: say what the picture shows.".into());
    }
    Ok((cut(what, MOST).into(), shape_of(call.arguments["shape"].as_str().unwrap_or_default())))
}

/// What the model is told once the user has it before them.
pub const PROPOSED: &str = "The user now sees your description with a button to draw it, under your answer. It is not drawn yet, and you will not see it. \
Say so in one short sentence, without repeating the description.";

/// What stands for a picture in the conversation the model reads.
pub fn for_model(whats: &[&str]) -> String {
    match whats {
        [] => "(The user asked for a picture and it was not drawn.)".into(),
        w => format!("(Pictures drawn for the user here: {})", w.iter().map(|w| cut(w, 300)).collect::<Vec<_>>().join(" | ")),
    }
}

// -- kept in the chat ----------------------------------------------------------------------------

/// One of a chat, as its answer's message says it: in `images`, like the ones sent with a question, so that they travel to the
/// person's other devices alike.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub hash: String,
    pub mime: String,
    pub what: String,
    pub shape: DrawShape,
    pub by: String,
    pub drops: Option<i64>,
    /// The title of the page it was put in.
    pub put: Option<String>,
}

pub fn kept(extra: &Map<String, Value>) -> Vec<Kept> {
    let s = |i: &Value, k: &str| i[k].as_str().unwrap_or_default().to_string();
    extra
        .get("images")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|i| i["hash"].is_string())
        .map(|i| Kept { hash: s(i, "hash"), mime: s(i, "mime"), what: s(i, "what"), shape: shape_of(&s(i, "shape")), by: s(i, "by"), drops: i["drops"].as_i64(), put: i["put"].as_str().map(str::to_string) })
        .collect()
}

/// With this one, or as it is now.
pub fn keep(extra: &mut Map<String, Value>, k: &Kept) {
    let mut all = kept(extra);
    match all.iter_mut().find(|o| o.hash == k.hash) {
        Some(o) => *o = k.clone(),
        None => all.push(k.clone()),
    }
    let all = all.iter().map(|k| json!({"hash": k.hash, "mime": k.mime, "what": k.what, "shape": shape_word(k.shape), "by": k.by, "drops": k.drops, "put": k.put}));
    extra.insert("images".into(), Value::Array(all.collect()));
}

/// The block of a picture in a page, marked as Quill's.
pub fn block(path: &str, by: &str, now_ms: i64) -> folio_core::Block {
    let mut b = folio_core::Block { id: String::new(), kind: "image".into(), text: path.into(), depth: 0, checked: None, extra: Map::new() };
    b.extra.insert("aiGenerated".into(), true.into());
    b.extra.insert("aiModel".into(), by.into());
    b.extra.insert("aiGeneratedAt".into(), now_ms.into());
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_for_everyday_draws() {
        let of = |l: &[&str]| drawer(&l.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(of(&["gpt-image-2", "gpt-image-2.6-sunburst", "gpt-image-2.6-flare", "gpt-image-2.5-flare", "gpt-5.5"]).as_deref(), Some("gpt-image-2.6-flare"));
        assert_eq!(of(&["gpt-image-2.6-flare-2026-11-02", "gpt-image-2.6-flare"]).as_deref(), Some("gpt-image-2.6-flare"));
        assert_eq!(of(&["gpt-image-10", "gpt-image-9.5-flare"]).as_deref(), Some("gpt-image-10"));
        assert_eq!(of(&["gpt-5.5", "gpt-image-next"]), None);
    }

    #[test]
    fn a_picture_stays_with_its_answer() {
        let mut x = Map::new();
        x.insert("region".into(), "eu".into());
        let mut k = Kept { hash: "a".into(), mime: "image/webp".into(), what: "Un mapa".into(), shape: DrawShape::Tall, by: "OpenAI".into(), drops: Some(46), put: None };
        keep(&mut x, &k);
        keep(&mut x, &Kept { hash: "b".into(), ..k.clone() });
        k.put = Some("Viaje".into());
        keep(&mut x, &k);
        assert_eq!(kept(&x), vec![k.clone(), Kept { hash: "b".into(), put: None, ..k }]);
        assert!(x.contains_key("region"));
    }

    #[test]
    fn a_call_says_what_and_how() {
        let call = |a: Value| ToolCall { id: "1".into(), name: T_CREATE_IMAGE.into(), raw: a.to_string(), arguments: a, valid_json: true };
        assert_eq!(asked(&call(json!({"description": " Un mapa "}))).unwrap(), ("Un mapa".into(), DrawShape::Wide));
        assert!(asked(&call(json!({}))).is_err());
        assert!(with_page("Un mapa", &"ñ".repeat(9000)).len() < MOST);
        assert_eq!(number(1412), "1.412");
    }
}
