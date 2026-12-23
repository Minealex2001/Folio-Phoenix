//! «Usar un equipo con sesión»: getting the account key from a device that has it, for a person who cannot
//! give the password or the recovery key (messages in `folio_cloud_proto::link`, docs/FOLIO_CLOUD_CRIPTO.md).
//!
//! The new device ([`SignedIn::start_link`] → [`LinkGuest`]) has already signed in by email or passkey. The
//! others hear about it ([`crate::SyncEvent::LinkRequested`], or [`Account::pending_links`]); one of them
//! shows a code ([`Account::show_link_code`] → [`LinkHost`]) and the person types it on the new one.
//! The server only carries messages; the key goes wrapped for a device that proved it has the code.

use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::account::AccountKey;
use folio_cloud_proto::api::{LinkAnswer, LinkClaim, LinkClaimed, LinkEnd, LinkGrant, LinkList, LinkOffer, LinkPhase, LinkRequest, LinkStarted, LinkView};
use folio_cloud_proto::link::{GuestRun, HostRun, LinkCode, LinkContext, MAX_TRIES, Party};
use zeroize::Zeroizing;
use web_time::Instant;

use crate::account::{Account, AccountError, SignedIn};
use crate::transport::{WsTransport, http_status, rejected_locked};

fn link_error(e: anyhow::Error) -> anyhow::Error {
    let e = crate::account::deleting(e);
    if e.is::<AccountError>() {
        return e;
    }
    if let Some(ms) = rejected_locked(&e) {
        return AccountError::Locked { retry_after_ms: ms }.into();
    }
    match http_status(&e) {
        Some(410) => AccountError::LinkExpired.into(),
        // Another device is showing its code, or this one may not help.
        Some(403) => AccountError::LinkTaken.into(),
        _ => e,
    }
}

fn ended(how: LinkEnd) -> anyhow::Error {
    match how {
        LinkEnd::Exhausted => AccountError::LinkExhausted.into(),
        LinkEnd::Cancelled | LinkEnd::Done => AccountError::LinkCancelled.into(),
    }
}

/// One link on the server, as either device follows it.
struct Follow {
    t: WsTransport,
    link: Uuid,
    seen: u64,
    until: Instant,
}

impl Follow {
    fn new(t: WsTransport, link: Uuid, expires_in_ms: u64) -> Follow {
        Follow { t, link, seen: 0, until: Instant::now() + Duration::from_millis(expires_in_ms) }
    }

    /// The next phase after the last one seen.
    async fn next(&mut self) -> Result<LinkPhase> {
        loop {
            let v: LinkView = self.t.cbor::<(), _>("GET", &format!("/link/{}?seen={}", self.link, self.seen), None, true).await.map_err(link_error)?;
            if v.seen > self.seen {
                self.seen = v.seen;
                return Ok(v.phase);
            }
            if Instant::now() >= self.until {
                bail!(AccountError::LinkExpired);
            }
        }
    }

    async fn post<B: serde::Serialize, R: serde::de::DeserializeOwned>(&self, what: &str, body: Option<&B>) -> Result<R> {
        self.t.cbor("POST", &format!("/link/{}/{what}", self.link), body, true).await
    }

    async fn cancel(&self) -> Result<()> {
        self.post::<(), ()>("cancel", None).await.map_err(link_error)
    }
}

/// The new device's side.
pub struct LinkGuest {
    s: SignedIn,
    f: Follow,
    /// The run whose code is being shown (0: none yet).
    run: u32,
}

impl SignedIn {
    /// Ask the account's other devices for help. It lasts five minutes.
    pub async fn start_link(&self) -> Result<LinkGuest> {
        let r: LinkStarted = self.t.cbor::<(), _>("POST", "/link", None, true).await.map_err(link_error)?;
        Ok(LinkGuest { s: self.clone(), f: Follow::new(self.t.clone(), r.link, r.expires_in_ms), run: 0 })
    }
}

impl LinkGuest {
    pub fn link(&self) -> Uuid {
        self.f.link
    }

    pub fn expires_in(&self) -> Duration {
        self.f.until.saturating_duration_since(Instant::now())
    }

    /// Wait until another device shows a code. It can be dropped and called again.
    pub async fn wait_code(&mut self) -> Result<()> {
        while self.run == 0 {
            match self.f.next().await? {
                LinkPhase::Offered { run } => self.run = run,
                LinkPhase::Ended(how) => return Err(ended(how)),
                _ => {}
            }
        }
        Ok(())
    }

    /// The code the person typed. On [`AccountError::BadLinkCode`] (it cannot be one) and
    /// [`AccountError::WrongLinkCode`] the same code is still on the other screen: ask again.
    pub async fn enter(&mut self, code: &str) -> Result<Account> {
        let code = LinkCode::parse(code).map_err(|_| AccountError::BadLinkCode)?;
        self.wait_code().await?;
        let c: LinkClaimed = match self.f.post("claim", Some(&LinkClaim { locator: code.locator().to_string() })).await {
            Ok(c) => c,
            Err(e) if http_status(&e) == Some(401) => {
                // The server counts these; the last one ends it.
                let v: LinkView = self.f.t.cbor::<(), _>("GET", &format!("/link/{}?seen=0", self.f.link), None, true).await.map_err(link_error)?;
                if let LinkPhase::Ended(how) = v.phase {
                    return Err(ended(how));
                }
                bail!(AccountError::WrongLinkCode);
            }
            Err(e) if http_status(&e) == Some(409) => bail!(AccountError::LinkCancelled),
            Err(e) => return Err(link_error(e)),
        };
        let me = Party { device: self.s.device.id(), key: self.s.device.public_key() };
        let ctx = LinkContext { account: self.s.info.account, link: self.f.link, run: c.run, locator: code.locator().to_string(), host: Party { device: c.host, key: c.host_key }, guest: me };
        let Ok((run, message, confirm)) = GuestRun::answer(&code, ctx, &c.message) else { return Err(self.tampered().await) };
        self.f.post::<_, ()>("answer", Some(&LinkAnswer { run: c.run, message, confirm })).await.map_err(link_error)?;
        loop {
            match self.f.next().await? {
                LinkPhase::Granted { run: r, confirm, wrapped } if r == c.run => {
                    let Ok(ak) = run.finish(&confirm, &wrapped) else { return Err(self.tampered().await) };
                    let a = self.s.open(ak).await?;
                    // Only tells the other device that it worked.
                    let _ = self.f.post::<(), ()>("done", None).await;
                    folio_log::info("sync: account opened with another device's help", &[("link", folio_log::text(self.f.link.to_string()))]);
                    return Ok(a);
                }
                LinkPhase::Offered { run } if run > c.run => {
                    self.run = run;
                    bail!(AccountError::WrongLinkCode);
                }
                LinkPhase::Ended(how) => return Err(ended(how)),
                _ => {}
            }
        }
    }

    /// The other side did not have the code: someone between the two changed the messages.
    async fn tampered(&self) -> anyhow::Error {
        folio_log::error("sync: a device link's messages were altered on the way; stopped", &[("link", folio_log::text(self.f.link.to_string()))]);
        let _ = self.f.cancel().await;
        AccountError::LinkTampered.into()
    }

    pub async fn cancel(self) -> Result<()> {
        self.f.cancel().await
    }
}

/// The side that has the keys and shows the code.
pub struct LinkHost {
    f: Follow,
    code: LinkCode,
    ctx: LinkContext,
    run: Option<HostRun>,
    ak: AccountKey,
}

impl std::fmt::Debug for LinkHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkHost").field("link", &self.f.link).finish_non_exhaustive()
    }
}

impl Account {
    /// Devices of this account waiting for help now.
    pub async fn pending_links(&self) -> Result<Vec<LinkRequest>> {
        Ok(self.t.cbor::<(), LinkList>("GET", "/link", None, true).await?.requests)
    }

    /// Help the device of `req`: make a code to show. The caller shows [`LinkHost::code`] and runs
    /// [`LinkHost::wait`].
    pub async fn show_link_code(&self, req: &LinkRequest) -> Result<LinkHost> {
        let code = LinkCode::generate();
        let ctx = LinkContext {
            account: self.account,
            link: req.link,
            run: 0,
            locator: code.locator().to_string(),
            host: Party { device: self.device.id(), key: self.device.public_key() },
            guest: Party { device: req.device, key: req.device_key },
        };
        let mut h = LinkHost { f: Follow::new(self.t.clone(), req.link, req.expires_in_ms), code, ctx, run: None, ak: AccountKey::from_bytes(self.ak.bytes()) };
        h.offer().await?;
        Ok(h)
    }

    /// Turn a request down without showing a code.
    pub async fn refuse_link(&self, link: Uuid) -> Result<()> {
        Follow::new(self.t.clone(), link, 0).cancel().await
    }
}

impl LinkHost {
    /// `LLLL-SSSS-SSSS`.
    pub fn code(&self) -> Zeroizing<String> {
        self.code.to_text()
    }

    pub fn link(&self) -> Uuid {
        self.f.link
    }

    pub fn expires_in(&self) -> Duration {
        self.f.until.saturating_duration_since(Instant::now())
    }

    /// A fresh SPAKE2 run for the same code: each lets the other side try once.
    async fn offer(&mut self) -> Result<()> {
        self.ctx.run += 1;
        let run = HostRun::start(&self.code, self.ctx.clone());
        let o = LinkOffer { run: self.ctx.run, locator: self.code.locator().to_string(), message: run.message().to_vec() };
        self.f.post::<_, ()>("offer", Some(&o)).await.map_err(|e| if http_status(&e) == Some(409) { AccountError::LinkCancelled.into() } else { link_error(e) })?;
        self.run = Some(run);
        Ok(())
    }

    /// Wait for the new device to type the code and give it the account key. Ends when that device has
    /// opened the account, or with why not.
    pub async fn wait(&mut self) -> Result<()> {
        loop {
            match self.f.next().await? {
                LinkPhase::Answered { run, message, confirm } if run == self.ctx.run => {
                    let r = self.run.take().ok_or_else(|| anyhow!("answered twice"))?;
                    match r.finish(&message, &confirm, &self.ak) {
                        Ok((confirm, wrapped)) => self.f.post::<_, ()>("grant", Some(&LinkGrant { run, confirm, wrapped })).await.map_err(link_error)?,
                        Err(_) => {
                            folio_log::info("sync: a device link was answered with a wrong code", &[("link", folio_log::text(self.f.link.to_string())), ("try", run.into())]);
                            if run >= MAX_TRIES {
                                let _ = self.f.cancel().await;
                                bail!(AccountError::LinkExhausted);
                            }
                            self.offer().await?;
                        }
                    }
                }
                LinkPhase::Ended(LinkEnd::Done) => return Ok(()),
                LinkPhase::Ended(how) => return Err(ended(how)),
                _ => {}
            }
        }
    }

    pub async fn cancel(self) -> Result<()> {
        self.f.cancel().await
    }
}
