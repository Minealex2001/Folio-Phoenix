//! Quill Cloud (docs/QUILL_CLOUD.md): what Folio asks and what the server answers, sealed between the two. It is the
//! only thing of a notebook the server can read, so it goes sealed over TLS too: whoever carries it in between (a
//! tunnel that opens TLS) sees neither the question nor the answer.
//!
//! - **Question:** HPKE to the server's key ([`InkInfo::key`]), bound to the account: `length (u32 BE) || CBOR of [`Ask`] ||
//!   zeros`, so its size only says which multiple of [`ASK_STEP`] it has.
//! - **Answer:** pieces ([`Piece`]), each one [`crypto::wrap`]ped with a key out of [`Ask::reply`] and bound to its place, so
//!   none can be dropped, repeated or moved without being noticed. The last one is always [`Piece::Done`] or [`Piece::No`].
//!   Padded to [`PIECE_STEP`]: the length of each word is not told either.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::crypto::{self, KeyError, WRAP_OVERHEAD, X25519Pair};

const ASK: &[u8] = b"folio-cloud/ink/ask/v1";
const ANSWER: &[u8] = b"folio-cloud/ink/answer/v1";
const ASK_STEP: usize = 1024;
const PIECE_STEP: usize = 256;
/// A drop, in the units everything is counted in: millionths of a euro of what the provider charges.
pub const DROP: i64 = 1000;

/// `GET /ink`: what there is for this account.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InkInfo {
    /// The server's key, for [`seal_ask`]. Empty: there is no Quill Cloud here.
    #[serde(with = "serde_bytes")]
    pub key: Vec<u8>,
    pub models: Vec<InkModel>,
    /// Who may answer: one is asked for permission for each.
    pub providers: Vec<InkProvider>,
    /// `None`: a server of one's own, which counts no ink.
    pub ink: Option<Ink>,
    /// Answers left today, where whoever runs the server set a limit.
    pub left_today: Option<u32>,
    /// What was used this month, by model.
    pub used: Vec<InkUsed>,
    /// To make text out of a recording, and to draw. `None`: not here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<InkTool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<InkTool>,
}

/// What [`InkUsed::model`] says of a [`Task`].
pub const VOICE: &str = "voice";
pub const PICTURE: &str = "picture";
/// The longest recording asked for at once: a longer one goes in pieces.
pub const HEAR_MOST_MS: i64 = 15 * 60 * 1000;

/// One that takes a [`Task`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InkTool {
    /// Which of [`InkInfo::providers`] may do it, by `seal`.
    pub by: Vec<String>,
    /// The most it takes: each minute, or each picture. In millionths of a euro.
    pub each: i64,
}

/// One of the choices. Which model of which provider is behind it is only known to who runs the server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InkModel {
    pub id: String,
    pub name_es: String,
    pub name_en: String,
    pub about_es: String,
    pub about_en: String,
    /// It takes pictures.
    pub sees: bool,
    /// Tokens it can be asked with.
    pub context: u32,
    /// Which of [`InkInfo::providers`] may answer, by `seal`.
    pub by: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InkProvider {
    /// It changes when anything a person says yes to does: who it is, where, and what it keeps.
    pub seal: String,
    pub name: String,
    pub place: Place,
    /// It has said that it keeps nothing.
    pub keeps_nothing: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    /// The server's own house: nothing leaves it.
    Home,
    Eu,
    #[default]
    Other,
}

/// In millionths of a euro ([`DROP`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ink {
    /// What the plan gives each month, and what is left of it.
    pub month: i64,
    pub month_left: i64,
    /// Bought: it does not run out by itself.
    pub bought: i64,
    pub renews_ms: i64,
    /// Where ink is sold. Not to be shown in a phone.
    pub page: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InkUsed {
    pub model: String,
    pub answers: u32,
    pub cost: i64,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    /// A fresh one each time ([`Ask::new`]).
    #[serde(with = "serde_bytes")]
    pub reply: Vec<u8>,
    /// Random, one per conversation: it goes on with the same provider, which already read the rest.
    pub talk: String,
    pub model: String,
    /// Only providers of the European Union (or the server's own).
    pub eu: bool,
    /// The providers this person said yes to, by [`InkProvider::seal`].
    pub allow: Vec<String>,
    pub messages: Vec<AskMsg>,
    pub tools: Vec<AskTool>,
    pub max_tokens: u32,
    pub temperature: f32,
    /// Not a question but this: `model`, `messages` and what follows them are not looked at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<Task>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Task {
    Hear(Hear),
    Draw(Draw),
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Hear {
    /// FLAC or WAV, [`HEAR_MOST_MS`] at most.
    #[serde(with = "serde_bytes")]
    pub audio: Vec<u8>,
    /// ISO 639-1. `None`: whatever it is.
    pub language: Option<String>,
    /// How those who spoke before sound: whoever is heard again keeps the name given here.
    pub voices: Vec<HearVoice>,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HearVoice {
    pub name: String,
    #[serde(with = "serde_bytes")]
    pub audio: Vec<u8>,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Draw {
    pub what: String,
    pub shape: DrawShape,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DrawShape {
    #[default]
    Square,
    Wide,
    Tall,
}

// A question is never in a log.
impl std::fmt::Debug for Ask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Ask({}, {} messages)", self.model, self.messages.len())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    System,
    #[default]
    User,
    Assistant,
    Tool,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AskMsg {
    pub who: Who,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<AskCall>,
    /// The call this answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<AskPicture>,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AskPicture {
    pub mime: String,
    #[serde(with = "serde_bytes")]
    pub data: Vec<u8>,
}

/// JSON inside, as the model wrote it.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AskCall {
    pub id: String,
    pub name: String,
    pub args: String,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AskTool {
    pub name: String,
    pub about: String,
    /// JSON Schema.
    pub params: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Piece {
    Text(String),
    /// Hidden reasoning.
    Think(String),
    Heard(Vec<HeardBit>),
    Picture(AskPicture),
    Done(Done),
    No(No),
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HeardBit {
    pub start_ms: i64,
    pub end_ms: i64,
    /// Of [`Hear::voices`], or a label that only holds within this answer. Empty: voices are not told apart.
    pub who: String,
    pub text: String,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Done {
    /// Who answered ([`InkProvider::seal`]).
    pub by: String,
    pub calls: Vec<AskCall>,
    pub truncated: bool,
    pub tokens_in: u32,
    pub tokens_out: u32,
    /// What it took, and what is left (nothing on a server that counts no ink).
    pub cost: i64,
    pub left: Option<i64>,
}

impl std::fmt::Debug for Done {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Done(by {}, {} calls, {} + {} tokens, {})", self.by, self.calls.len(), self.tokens_in, self.tokens_out, self.cost)
    }
}

/// Why there is no answer. Nothing is charged, but for what was already written when the person stopped it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum No {
    /// Out of ink.
    Ink,
    /// Its answers of today are used up.
    Today,
    /// Nobody can answer now: they fail, are full, or reached what whoever runs the server lets them spend.
    Busy,
    /// Nobody of the European Union can.
    Eu,
    /// The person has not said yes to anybody who can.
    Allow,
    /// It does not fit.
    Long,
    /// That model cannot use tools.
    Tools,
    /// That choice is not there any more.
    Model,
    /// The provider refused the question itself.
    Refused,
    /// It was cut halfway.
    Cut,
    /// Too many at the same time.
    Many,
    /// An unreadable question.
    Bad,
}

fn padded<T: Serialize>(v: &T, step: usize) -> Zeroizing<Vec<u8>> {
    let mut b = Zeroizing::new(vec![0; 4]);
    ciborium::into_writer(v, &mut *b).expect("CBOR into a Vec cannot fail");
    let n = (b.len() - 4) as u32;
    b[..4].copy_from_slice(&n.to_be_bytes());
    let to = b.len().next_multiple_of(step);
    b.resize(to, 0);
    b
}

fn unpadded<T: DeserializeOwned>(b: &[u8]) -> Result<T, KeyError> {
    let n = u32::from_be_bytes(b.get(..4).ok_or(KeyError::Malformed)?.try_into().expect("four bytes")) as usize;
    ciborium::from_reader(b.get(4..4usize.saturating_add(n)).ok_or(KeyError::Malformed)?).map_err(|_| KeyError::Malformed)
}

impl Ask {
    /// An empty one with a key of its own for the answer.
    pub fn new() -> Ask {
        Ask { reply: crypto::random::<32>().to_vec(), ..Default::default() }
    }

    pub fn seal(&self, server: &[u8], account: Uuid) -> Result<Vec<u8>, KeyError> {
        let server: &[u8; 32] = server.try_into().map_err(|_| KeyError::Malformed)?;
        crypto::hpke_seal(server, ASK, account.as_bytes(), &padded(self, ASK_STEP))
    }

    pub fn open(server: &X25519Pair, account: Uuid, sealed: &[u8]) -> Result<Ask, KeyError> {
        let a: Ask = unpadded(&crypto::hpke_open(server, ASK, account.as_bytes(), sealed)?)?;
        if a.reply.len() == 32 { Ok(a) } else { Err(KeyError::Malformed) }
    }

    pub fn answer(&self) -> Answer {
        Answer { key: crypto::hkdf32(&self.reply, ANSWER, &[]), n: 0 }
    }
}

/// One end of an answer: the server seals its pieces in order, and Folio opens them in the same one.
pub struct Answer {
    key: Zeroizing<[u8; 32]>,
    n: u64,
}

impl Answer {
    fn ad(&mut self) -> Vec<u8> {
        self.n += 1;
        [ANSWER, &self.n.to_be_bytes()].concat()
    }

    pub fn seal(&mut self, p: &Piece) -> Vec<u8> {
        let ad = self.ad();
        crypto::wrap(&self.key, &ad, &padded(p, PIECE_STEP))
    }

    pub fn open(&mut self, sealed: &[u8]) -> Result<Piece, KeyError> {
        let ad = self.ad();
        let n = sealed.len().checked_sub(WRAP_OVERHEAD).ok_or(KeyError::Malformed)?;
        unpadded(&crypto::unwrap(&self.key, &ad, sealed, n)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_ends_read_it_and_nothing_can_be_dropped() {
        let (server, me) = (X25519Pair::generate(), Uuid::new_v4());
        let a = Ask { model: "fast".into(), messages: vec![AskMsg { text: "what is a folio?".into(), ..Default::default() }], ..Ask::new() };
        let s = a.seal(&server.public(), me).unwrap();
        assert!(Ask::open(&server, me, &s).unwrap() == a);
        assert!(Ask::open(&server, Uuid::new_v4(), &s).is_err(), "it is of its account");
        assert!(Ask::open(&X25519Pair::generate(), me, &s).is_err());
        assert!(!format!("{a:?}").contains("folio?"));
        // Its size does not tell the question's.
        let longer = Ask { messages: vec![AskMsg { text: "what is a folio, in some more words?".into(), ..Default::default() }], ..a.clone() };
        assert_eq!(longer.seal(&server.public(), me).unwrap().len(), s.len());

        let (mut out, mut back) = (a.answer(), a.answer());
        let p: Vec<Vec<u8>> = ["A", "sheet"].iter().map(|t| out.seal(&Piece::Text(t.to_string()))).collect();
        let end = out.seal(&Piece::Done(Done::default()));
        assert_eq!(p[0].len(), p[1].len());
        assert!(back.open(&p[0]).unwrap() == Piece::Text("A".into()));
        assert!(back.open(&end).is_err(), "one is missing");
        assert!(a.answer().open(&p[1]).is_err());
        assert!(Ask::new().answer().open(&p[0]).is_err());
    }
}
