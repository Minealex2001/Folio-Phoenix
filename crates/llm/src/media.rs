//! Not words but voices and pictures: a recording made into text ([`hear`]) and a picture out of what is asked ([`draw`]).
//!
//! Official references read (2026-12-25):
//! - Mistral, file transcription: <https://docs.mistral.ai/studio/audio/speech-to-text/transcribe-files> and
//!   <https://docs.mistral.ai/studio/audio/speech-to-text/diarize-speakers>. `POST /v1/audio/transcriptions`, multipart;
//!   `diarize=true` needs `timestamp_granularities=segment`; `segments[]` with `start` and `end` in seconds, `text` and
//!   `speaker_id`; `usage.prompt_audio_seconds` is what is billed. `speaker_references`: up to 8 clips of 3 to 15 s, a
//!   JSON object of base64 by name, whose names come back as `speaker_id`. Labels only hold within one request.
//! - OpenAI, transcription: <https://developers.openai.com/api/docs/guides/speech-to-text>. The shape Whisper's servers
//!   speak (`response_format=verbose_json`, `segments[]`). Its own models that give times shut down on 2027-02-26, and
//!   `gpt-transcribe` gives only `text`: that is one single piece.
//! - OpenAI, pictures: <https://developers.openai.com/api/docs/guides/image-generation>. `POST /v1/images/generations`
//!   with `model`, `prompt`, `size`, `quality`, `output_format`; `data[0].b64_json`. A refusal is a 400 whose
//!   `error.code` is `moderation_blocked`.
//!
//! In a browser neither can be asked straight: these services do not let another page call them.

use std::fmt::Write as _;
use std::sync::mpsc;
use web_time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::sse::{self, POLL, Who};
use crate::types::{CancelToken, ErrorKind, LlmError, ProviderConfig, ProviderKind};

/// The most a provider may answer with: a picture in base64.
const LONGEST: u64 = 48 << 20;
/// Voices one may be told apart by.
pub const MAX_VOICES: usize = 8;

/// Something somebody said, from when to when.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spoken {
    pub start_ms: i64,
    pub end_ms: i64,
    /// Empty: it does not tell voices apart.
    pub who: String,
    pub text: String,
}

/// How somebody sounds, so that they keep their name.
#[derive(Clone)]
pub struct Voice {
    pub name: String,
    /// FLAC or WAV.
    pub audio: Vec<u8>,
}

#[derive(Clone, Default)]
pub struct HearRequest {
    /// FLAC or WAV.
    pub audio: Vec<u8>,
    /// ISO 639-1. `None`: whatever it is.
    pub language: Option<String>,
    pub voices: Vec<Voice>,
}

#[derive(Clone, Debug, Default)]
pub struct Heard {
    pub said: Vec<Spoken>,
    /// What it says it listened to, when it says so.
    pub seconds: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    #[default]
    Square,
    Wide,
    Tall,
}

impl Shape {
    fn size(self) -> &'static str {
        match self {
            Shape::Square => "1024x1024",
            Shape::Wide => "1536x1024",
            Shape::Tall => "1024x1536",
        }
    }
}

#[derive(Clone, Default)]
pub struct DrawRequest {
    pub what: String,
    pub shape: Shape,
    /// As the provider calls it. Empty: its own choice.
    pub quality: String,
}

#[derive(Clone)]
pub struct Drawn {
    pub mime: &'static str,
    pub data: Vec<u8>,
}

/// It says nothing of what is inside.
impl std::fmt::Debug for Drawn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Drawn({}, {} bytes)", self.mime, self.data.len())
    }
}

/// Who can make text out of a recording.
pub fn hears(kind: ProviderKind) -> bool {
    matches!(kind, ProviderKind::Mistral | ProviderKind::LmStudio | ProviderKind::OpenAi)
}

/// Who can draw.
pub fn draws(kind: ProviderKind) -> bool {
    matches!(kind, ProviderKind::OpenAi | ProviderKind::LmStudio)
}

/// `audio/flac` or `audio/wav`, by how it begins.
fn sound(b: &[u8]) -> (&'static str, &'static str) {
    if b.starts_with(b"fLaC") { ("audio/flac", "audio.flac") } else { ("audio/wav", "audio.wav") }
}

pub fn hear(cfg: &ProviderConfig, r: &HearRequest, stop: &CancelToken) -> Result<Heard, LlmError> {
    let (mime, name) = sound(&r.audio);
    let mut f = Form::new(&r.audio);
    f.text("model", &cfg.model);
    if let Some(l) = r.language.as_deref().filter(|l| !l.is_empty()) {
        f.text("language", l);
    }
    if cfg.kind == ProviderKind::Mistral {
        f.text("timestamp_granularities", "segment");
        f.text("diarize", "true");
        if !r.voices.is_empty() {
            let v: serde_json::Map<String, Value> = r.voices.iter().take(MAX_VOICES).map(|v| (v.name.clone(), Value::from(B64.encode(&v.audio)))).collect();
            f.text("speaker_references", &Value::Object(v).to_string());
        }
    } else {
        // `gpt-transcribe` only gives the text.
        let plain = cfg.model.contains("gpt-");
        f.text("response_format", if plain { "json" } else { "verbose_json" });
        if !plain {
            f.text("timestamp_granularities[]", "segment");
        }
    }
    f.file("file", name, mime, &r.audio);
    let (kind, body) = f.done();
    let v = post(cfg, "/audio/transcriptions", kind, body, stop)?;
    heard(&v).ok_or_else(|| who(cfg).garbled())
}

fn heard(v: &Value) -> Option<Heard> {
    let ms = |x: &Value| x.as_f64().filter(|n| n.is_finite() && *n >= 0.0).map_or(0, |n| (n * 1000.0).round() as i64);
    let seconds = v["usage"]["prompt_audio_seconds"].as_u64().or_else(|| v["duration"].as_f64().filter(|d| *d >= 0.0).map(|d| d.ceil() as u64)).and_then(|s| u32::try_from(s).ok());
    let mut said: Vec<Spoken> = v["segments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| {
            let start_ms = ms(&s["start"]);
            Spoken { start_ms, end_ms: ms(&s["end"]).max(start_ms), who: s["speaker_id"].as_str().or(s["speaker"].as_str()).unwrap_or_default().into(), text: s["text"].as_str().unwrap_or_default().trim().into() }
        })
        .filter(|s| !s.text.is_empty())
        .collect();
    if said.is_empty() {
        let text = v["text"].as_str()?.trim();
        if !text.is_empty() {
            said.push(Spoken { end_ms: i64::from(seconds.unwrap_or(0)) * 1000, text: text.into(), ..Default::default() });
        }
    }
    Some(Heard { said, seconds })
}

pub fn draw(cfg: &ProviderConfig, r: &DrawRequest, stop: &CancelToken) -> Result<Drawn, LlmError> {
    let mut b = json!({ "model": cfg.model, "prompt": r.what, "size": r.shape.size(), "n": 1 });
    if !r.quality.is_empty() {
        b["quality"] = r.quality.as_str().into();
    }
    if cfg.kind == ProviderKind::OpenAi {
        b["output_format"] = "webp".into();
    } else {
        // Servers of one's own give a link unless told.
        b["response_format"] = "b64_json".into();
    }
    let v = post(cfg, "/images/generations", "application/json".into(), b.to_string().into_bytes(), stop)?;
    let data = v["data"][0]["b64_json"].as_str().and_then(|b| B64.decode(b).ok()).ok_or_else(|| who(cfg).garbled())?;
    let mime = match &data[..] {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "image/webp",
        _ => return Err(who(cfg).garbled()),
    };
    Ok(Drawn { mime, data })
}

fn who(cfg: &ProviderConfig) -> Who {
    Who { label: cfg.kind.label(), model: cfg.model.clone(), tools: false }
}

fn post(cfg: &ProviderConfig, path: &str, kind: String, body: Vec<u8>, stop: &CancelToken) -> Result<Value, LlmError> {
    let who = who(cfg);
    let failed = |why: &str| LlmError::new(ErrorKind::Server, folio_i18n::tr!("net-llm-provider-request-failed")).with_detail(why);
    if cfg!(target_arch = "wasm32") {
        return Err(failed("not in a browser"));
    }
    if stop.is_cancelled() {
        return Err(LlmError::cancelled());
    }
    let url = format!("{}{path}", sse::base(&cfg.base_url));
    let agent = sse::agent(cfg.timeout.max(Duration::from_secs(30)), &url);
    let key = cfg.api_key.as_ref().filter(|k| !k.is_empty()).map(|k| zeroize::Zeroizing::new(format!("Bearer {}", k.as_str())));
    let (tx, rx) = mpsc::channel();
    let a = agent.clone();
    std::thread::Builder::new()
        .name("folio-llm-media".into())
        .spawn(move || {
            let ask = || {
                let mut req = a.post(&url).header("content-type", &kind).header("accept", "application/json");
                if let Some(k) = &key {
                    req = req.header("authorization", k.as_str());
                }
                let resp = req.send(&body[..]).map_err(|e| who.transport(&e))?;
                let status = resp.status().as_u16();
                if !(200..300).contains(&status) {
                    return Err(who.http_error(status, &sse::read_error_body(resp)));
                }
                let text = resp.into_body().with_config().limit(LONGEST).read_to_vec().map_err(|e| if matches!(e, ureq::Error::Timeout(_)) { who.timed_out_by(&e) } else { who.cut_by(&e) })?;
                serde_json::from_slice(&text).map_err(|e| who.garbled_by(&e))
            };
            let _ = tx.send(ask());
        })
        .map_err(|_| failed("could not create the request thread"))?;
    loop {
        if stop.is_cancelled() {
            agent.shutdown();
            return Err(LlmError::cancelled());
        }
        match rx.recv_timeout(POLL) {
            Ok(r) => return r,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(failed("the request thread ended without a result")),
        }
    }
}

/// `multipart/form-data` (RFC 7578).
struct Form {
    mark: String,
    body: Vec<u8>,
}

impl Form {
    /// The mark between its parts comes from what is inside: it cannot be there by chance.
    fn new(of: &[u8]) -> Form {
        let mut mark = String::from("folio-");
        for b in &Sha256::digest(of)[..16] {
            let _ = write!(mark, "{b:02x}");
        }
        Form { mark, body: Vec::with_capacity(of.len() + 1024) }
    }

    fn part(&mut self, head: &str, data: &[u8]) {
        self.body.extend_from_slice(format!("--{}\r\nContent-Disposition: form-data; {head}\r\n\r\n", self.mark).as_bytes());
        self.body.extend_from_slice(data);
        self.body.extend_from_slice(b"\r\n");
    }

    fn text(&mut self, name: &str, v: &str) {
        self.part(&format!("name=\"{name}\""), v.as_bytes());
    }

    fn file(&mut self, name: &str, file: &str, mime: &str, data: &[u8]) {
        self.part(&format!("name=\"{name}\"; filename=\"{file}\"\r\nContent-Type: {mime}"), data);
    }

    fn done(mut self) -> (String, Vec<u8>) {
        self.body.extend_from_slice(format!("--{}--\r\n", self.mark).as_bytes());
        (format!("multipart/form-data; boundary={}", self.mark), self.body)
    }
}

/// How long a recording is, from how it begins (FLAC, or WAV of PCM); what follows is not looked at.
pub fn length_ms(b: &[u8]) -> Option<i64> {
    let le = |at: usize| Some(u64::from(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?)));
    if b.starts_with(b"fLaC") {
        // STREAMINFO is always the first block: 20 bits of rate, 3 of channels, 5 of depth, 36 of samples.
        let i = b.get(18..26)?;
        let v = u64::from_be_bytes(i.try_into().ok()?);
        let (rate, samples) = (v >> 44, v & 0xF_FFFF_FFFF);
        return (b.get(4)? & 0x7F == 0 && rate > 0 && samples > 0).then(|| (samples * 1000 / rate) as i64);
    }
    if !b.starts_with(b"RIFF") || b.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut at, mut each) = (12, 0);
    while let (Some(id), Some(n)) = (b.get(at..at + 4), le(at + 4)) {
        match id {
            b"fmt " => each = le(at + 16)?,
            b"data" if each > 0 => return Some((n.min((b.len() - at - 8) as u64) * 1000 / each) as i64),
            _ => {}
        }
        at = at.checked_add(8)?.checked_add(usize::try_from(n + n % 2).ok()?)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};

    /// One answer, and what was asked.
    fn server(answer: &'static str, status: u16) -> (String, std::thread::JoinHandle<Vec<u8>>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", l.local_addr().unwrap());
        (url, std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let (mut got, mut b) = (Vec::new(), [0; 4096]);
            loop {
                let n = s.read(&mut b).unwrap();
                got.extend_from_slice(&b[..n]);
                let head = String::from_utf8_lossy(&got).to_lowercase();
                let Some(end) = head.find("\r\n\r\n") else { continue };
                let len: usize = head.split("content-length: ").nth(1).and_then(|l| l.split("\r\n").next()).unwrap().parse().unwrap();
                if got.len() >= end + 4 + len {
                    break;
                }
            }
            write!(s, "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len()).unwrap();
            got
        }))
    }

    fn cfg(kind: ProviderKind, url: String, model: &str) -> ProviderConfig {
        ProviderConfig { kind, base_url: url, model: model.into(), api_key: Some(zeroize::Zeroizing::new("k-1".into())), timeout: Duration::from_secs(5) }
    }

    fn wav(ms: u32) -> Vec<u8> {
        let n = 32 * ms;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + n).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        for v in [16u32, 0x0001_0001, 16_000, 32_000, 0x0010_0002] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(b"data");
        b.extend_from_slice(&n.to_le_bytes());
        b.resize(b.len() + n as usize, 0);
        b
    }

    #[test]
    fn voices_told_apart() {
        let (url, asked) = server(r#"{"text":"Hi. Yes?","segments":[{"start":0.0,"end":1.25,"text":" Hi.","speaker_id":"Ana"},{"start":1.5,"end":2,"text":"Yes?","speaker_id":"speaker_1"},{"start":2,"end":3,"text":" "}],"usage":{"prompt_audio_seconds":3}}"#, 200);
        let r = HearRequest { audio: wav(100), language: Some("es".into()), voices: vec![Voice { name: "Ana".into(), audio: b"abc".to_vec() }] };
        let h = hear(&cfg(ProviderKind::Mistral, url, "voxtral"), &r, &CancelToken::new()).unwrap();
        assert_eq!(h.seconds, Some(3));
        assert_eq!(h.said, [Spoken { start_ms: 0, end_ms: 1250, who: "Ana".into(), text: "Hi.".into() }, Spoken { start_ms: 1500, end_ms: 2000, who: "speaker_1".into(), text: "Yes?".into() }]);
        let asked = String::from_utf8_lossy(&asked.join().unwrap()).into_owned();
        for s in ["POST /v1/audio/transcriptions", "Bearer k-1", "name=\"diarize\"\r\n\r\ntrue", "{\"Ana\":\"YWJj\"}", "filename=\"audio.wav\"", "name=\"language\"\r\n\r\nes"] {
            assert!(asked.contains(s), "{s}");
        }
    }

    #[test]
    fn only_text_is_one_piece() {
        let (url, asked) = server(r#"{"text":"All of it.","duration":4.2}"#, 200);
        let h = hear(&cfg(ProviderKind::LmStudio, url, "whisper-1"), &HearRequest { audio: wav(10), ..Default::default() }, &CancelToken::new()).unwrap();
        assert_eq!(h.said, [Spoken { start_ms: 0, end_ms: 5000, who: String::new(), text: "All of it.".into() }]);
        assert!(!String::from_utf8_lossy(&asked.join().unwrap()).contains("diarize"));
    }

    #[test]
    fn a_picture_and_a_refusal() {
        let (url, asked) = server(r#"{"data":[{"b64_json":"iVBORw0KGgo="}]}"#, 200);
        let r = DrawRequest { what: "a map".into(), shape: Shape::Wide, quality: "high".into() };
        let p = draw(&cfg(ProviderKind::OpenAi, url, "gpt-image"), &r, &CancelToken::new()).unwrap();
        assert_eq!((p.mime, p.data.len()), ("image/png", 8));
        assert!(String::from_utf8_lossy(&asked.join().unwrap()).contains(r#""size":"1536x1024""#));
        let (url, asked) = server(r#"{"error":{"code":"moderation_blocked","message":"no"}}"#, 400);
        assert_eq!(draw(&cfg(ProviderKind::OpenAi, url, "gpt-image"), &r, &CancelToken::new()).unwrap_err().kind, ErrorKind::BadRequest);
        asked.join().unwrap();
        let (url, asked) = server(r#"{"data":[{"b64_json":"PGh0bWw+"}]}"#, 200);
        assert!(draw(&cfg(ProviderKind::OpenAi, url, "x"), &r, &CancelToken::new()).is_err(), "it is no picture");
        asked.join().unwrap();
    }

    #[test]
    fn lengths() {
        assert_eq!(length_ms(&wav(1234)), Some(1234));
        // One that says more than it has is as long as it is.
        assert_eq!(length_ms(&wav(1000)[..44 + 16_000]), Some(500));
        let mut f = b"fLaC\x80\0\0\x22".to_vec();
        f.extend_from_slice(&[0; 10]);
        f.extend_from_slice(&((16_000u64 << 44) | (15 << 36) | 48_000).to_be_bytes());
        assert_eq!(length_ms(&f), Some(3000));
        for bad in [&b""[..], b"fLaC", b"RIFF\0\0\0\0WAVE", b"RIFF\0\0\0\0WAVEfmt \xff\xff\xff\xff\0", b"OggS and more"] {
            assert_eq!(length_ms(bad), None);
        }
    }
}
