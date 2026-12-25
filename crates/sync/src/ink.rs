//! Quill Cloud (docs/QUILL_CLOUD.md): what there is for this account, and a question with its answer as it is written. What
//! is said goes sealed for the server ([`folio_cloud_proto::ink`]), inside of TLS too.

use anyhow::{Context as _, Result, bail};
use folio_cloud_proto::crypto::b64url_decode;
use folio_cloud_proto::ink::{Answer, Ask, InkInfo, Piece};

use crate::account::Account;
use crate::http_status;
use crate::transport::Flowing;

impl Account {
    /// `None`: this server has no Quill Cloud (an older one, or whoever runs it did not turn it on).
    pub async fn ink(&self) -> Result<Option<InkInfo>> {
        match self.t.cbor::<(), InkInfo>("GET", "/ink", None, true).await {
            Ok(i) => Ok(Some(i).filter(|i| !i.key.is_empty() && (!i.models.is_empty() || i.voice.is_some() || i.picture.is_some()))),
            Err(e) if http_status(&e) == Some(404) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// `key`: [`InkInfo::key`].
    pub fn ink_ask(&self, key: &[u8], ask: &Ask) -> Result<InkAnswer> {
        let sealed = ask.seal(key, self.account).context("the server's key")?;
        Ok(InkAnswer { answer: ask.answer(), flow: self.t.flow("/ink/ask", sealed), held: Vec::new(), over: false })
    }
}

/// Dropped, whoever answers stops.
pub struct InkAnswer {
    answer: Answer,
    flow: Flowing,
    held: Vec<u8>,
    over: bool,
}

/// The longest a line may be: a piece is far less.
const LINE: usize = 32 << 20;

impl InkAnswer {
    /// What comes next, until the last one ([`Piece::Done`] or [`Piece::No`]). `None`: `stop` said so, or it had ended. An
    /// answer cut before its last piece is an error. On a computer it stops the thread it runs on.
    pub async fn next(&mut self, stop: &dyn Fn() -> bool) -> Result<Option<Piece>> {
        if self.over {
            return Ok(None);
        }
        loop {
            while let Some(n) = self.held.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.held.drain(..=n).collect();
                // Anything else only says that it is still there.
                let Some(data) = std::str::from_utf8(&line).ok().and_then(|l| l.strip_prefix("data:")) else { continue };
                let sealed = b64url_decode(data.trim()).context("a piece of the answer")?;
                let p = self.answer.open(&sealed).context("a piece of the answer does not open")?;
                self.over = matches!(p, Piece::Done(_) | Piece::No(_));
                return Ok(Some(p));
            }
            if self.held.len() > LINE {
                bail!("a piece of the answer is too long");
            }
            match self.flow.next(stop).await? {
                Some(b) => self.held.extend_from_slice(&b),
                None if stop() => return Ok(None),
                None => return Err(crate::Unreachable("the answer was cut".into()).into()),
            }
        }
    }
}
