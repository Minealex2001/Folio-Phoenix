//! Who is in a notebook right now, and where (C7). Sealed like everything else, sent to whoever is connected and kept
//! nowhere. It says a place, never a text.
//!
//! Someone new is answered with this device's own place, so nobody waits for the next beat; who says nothing for
//! [`GONE_AFTER`] is taken as gone.

use folio_cloud_proto::presence::Here;

use super::*;

/// Said again this often.
const BEAT: Duration = Duration::from_secs(20);
const GONE_AFTER: Duration = Duration::from_secs(50);
/// Not more often than this.
const APART: Duration = Duration::from_millis(80);

#[derive(Default)]
pub(super) struct Present {
    /// Where this device is; `None`: it does not say.
    here: Option<Here>,
    /// There is something to say.
    due: bool,
    said: Option<Instant>,
    counter: u64,
    others: HashMap<Uuid, Other>,
}

struct Other {
    account: Uuid,
    counter: u64,
    heard: Instant,
    /// `None`: it said goodbye; its counter stays.
    here: Option<Here>,
}

impl Present {
    pub fn set(&mut self, here: Option<Here>) {
        if self.here != here {
            (self.here, self.due) = (here, true);
        }
    }
}

impl Nb {
    /// Say where this device is, if it is time, and forget who went quiet.
    pub(super) async fn say_presence<T: Transport>(&mut self, ctx: &Ctx<'_, T>, tx: &mpsc::Sender<ClientMsg>) -> Result<()> {
        let id = self.id;
        for (device, o) in &mut self.present.others {
            if o.here.is_some() && o.heard.elapsed() > GONE_AFTER {
                o.here = None;
                ctx.emit(SyncEvent::Presence { notebook: id, account: o.account, device: *device, here: None });
            }
        }
        let p = &self.present;
        let beat = p.here.is_some() && p.said.is_none_or(|t| t.elapsed() >= BEAT);
        if !(p.due || beat) || !self.subscribed || ctx.server_minor < wire::MINOR_SHARE || p.said.is_some_and(|t| t.elapsed() < APART) {
            return Ok(());
        }
        let Some(keys) = self.current_keys() else { return Ok(()) };
        // The time, so that it also grows after a restart.
        let counter = (folio_log::now_ms().max(0) as u64).max(p.counter + 1);
        let sealed = ctx.seal(Kind::Presence, keys, counter, Vec::new(), wire::encode(&p.here)).await?;
        let p = &mut self.present;
        (p.due, p.said, p.counter) = (false, Some(Instant::now()), counter);
        ctx.send(tx, ClientMsg::Presence { notebook: id, sealed }).await
    }

    /// Another device said where it is. Whatever does not check is as if it had said nothing.
    pub(super) async fn hear_presence<T: Transport>(&mut self, ctx: &Ctx<'_, T>, from: Uuid, sealed: &[u8]) -> Result<()> {
        let id = self.id;
        if sealed.is_empty() {
            // The server: its connection ended.
            if let Some(o) = self.present.others.get_mut(&from).filter(|o| o.here.is_some()) {
                o.here = None;
                ctx.emit(SyncEvent::Presence { notebook: id, account: o.account, device: from, here: None });
            }
            return Ok(());
        }
        let Ok(Opened::Plain { device, counter, plain, epoch }) = self.check_and_open(ctx, sealed, Kind::Presence, None, folio_cloud_proto::presence::MAX_PLAIN).await? else { return Ok(()) };
        let Some(v) = &self.verified else { return Ok(()) };
        let Some((account, _)) = v.device(&device) else { return Ok(()) };
        if device == ctx.device.id() || epoch != v.roster.epoch() || self.present.others.get(&device).is_some_and(|o| counter <= o.counter) {
            return Ok(());
        }
        let Ok(here) = wire::decode::<Option<Here>>(&plain) else { return Ok(()) };
        let new = self.present.others.get(&device).is_none_or(|o| o.here.is_none()) && here.is_some();
        self.present.others.insert(device, Other { account, counter, heard: Instant::now(), here: here.clone() });
        if new && self.present.here.is_some() {
            self.present.due = true;
        }
        ctx.emit(SyncEvent::Presence { notebook: id, account, device, here });
        Ok(())
    }

    /// There is no connection: nobody is seen.
    pub(super) fn lose_presence<T: Transport>(&mut self, ctx: &Ctx<'_, T>) {
        (self.present.due, self.present.said) = (self.present.here.is_some(), None);
        for (device, o) in &mut self.present.others {
            if o.here.take().is_some() {
                ctx.emit(SyncEvent::Presence { notebook: self.id, account: o.account, device: *device, here: None });
            }
        }
    }
}
