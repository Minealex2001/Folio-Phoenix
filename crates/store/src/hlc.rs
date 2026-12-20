//! Hybrid logical clock (HLC) for the operation log (docs/PLAN_FOLIO_CLOUD.md, 4.3).
//!
//! An [`Hlc`] is (wall-clock milliseconds, counter). It never goes backwards on one device, even if the
//! system clock does, and after [`Clock::observe`] it is ahead of every remote stamp seen. Across devices
//! two equal clocks are ordered by the device id ([`HlcStamp`]).
//!
//! Text encoding (`hlc` column of `ops`, kv `local.hlc`): fixed-width lowercase hex,
//! `<wall_ms: 12 digits><counter: 8 digits>` for an [`Hlc`] and `<hlc>-<device>` for an [`HlcStamp`].
//! Comparing two encodings as strings gives the same order as comparing the clocks (12 hex digits hold
//! milliseconds until the year 10889).

use std::cmp::Ordering;
use std::fmt;

use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, params};

/// kv key of the last clock value issued in this notebook file (device-local, never synced).
pub(crate) const KV_HLC: &str = "local.hlc";

const WALL_DIGITS: usize = 12;
const COUNTER_DIGITS: usize = 8;
const MAX_WALL: u64 = (1 << 48) - 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hlc {
    pub wall_ms: u64,
    pub counter: u32,
}

impl Hlc {
    pub const ZERO: Hlc = Hlc { wall_ms: 0, counter: 0 };

    pub fn new(wall_ms: u64, counter: u32) -> Self {
        Self { wall_ms: wall_ms.min(MAX_WALL), counter }
    }

    /// The next value after `self` on the same wall time (rolls into the next millisecond on overflow).
    fn bump(self) -> Hlc {
        match self.counter.checked_add(1) {
            Some(c) => Hlc { wall_ms: self.wall_ms, counter: c },
            None => Hlc { wall_ms: (self.wall_ms + 1).min(MAX_WALL), counter: 0 },
        }
    }

    pub fn encode(&self) -> String {
        format!("{:0w$x}{:0c$x}", self.wall_ms.min(MAX_WALL), self.counter, w = WALL_DIGITS, c = COUNTER_DIGITS)
    }

    pub fn decode(s: &str) -> Result<Hlc> {
        if s.len() != WALL_DIGITS + COUNTER_DIGITS || !s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            bail!("malformed HLC");
        }
        let wall_ms = u64::from_str_radix(&s[..WALL_DIGITS], 16)?;
        let counter = u32::from_str_radix(&s[WALL_DIGITS..], 16)?;
        Ok(Hlc { wall_ms, counter })
    }
}

impl fmt::Display for Hlc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.encode())
    }
}

/// A clock value with the device that issued it: the total order across devices.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HlcStamp {
    pub hlc: Hlc,
    pub device: String,
}

impl Ord for HlcStamp {
    fn cmp(&self, o: &Self) -> Ordering {
        self.hlc.cmp(&o.hlc).then_with(|| self.device.cmp(&o.device))
    }
}

impl PartialOrd for HlcStamp {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl HlcStamp {
    pub fn encode(&self) -> String {
        format!("{}-{}", self.hlc.encode(), self.device)
    }

    pub fn decode(s: &str) -> Result<HlcStamp> {
        let Some((h, d)) = s.split_once('-') else { bail!("malformed HLC stamp") };
        Ok(HlcStamp { hlc: Hlc::decode(h)?, device: d.to_string() })
    }
}

/// The clock of one device: the last value it issued.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    pub last: Hlc,
}

impl Clock {
    pub fn new(last: Hlc) -> Self {
        Self { last }
    }

    /// A new local value for wall time `wall_ms`: greater than every value issued or observed before.
    pub fn now_at(&mut self, wall_ms: u64) -> Hlc {
        let wall = wall_ms.min(MAX_WALL);
        self.last = if wall > self.last.wall_ms { Hlc { wall_ms: wall, counter: 0 } } else { self.last.bump() };
        self.last
    }

    /// [`Clock::now_at`] with the system clock.
    pub fn now(&mut self) -> Hlc {
        self.now_at(wall_now())
    }

    /// Merge a remote value (receive event): the result is greater than both the local last value and
    /// `remote`, and is the new last value.
    pub fn observe_at(&mut self, remote: Hlc, wall_ms: u64) -> Hlc {
        let wall = wall_ms.min(MAX_WALL);
        let top = self.last.wall_ms.max(remote.wall_ms).max(wall);
        let l = self.last;
        self.last = if top == l.wall_ms && top == remote.wall_ms {
            Hlc { wall_ms: top, counter: l.counter.max(remote.counter) }.bump()
        } else if top == l.wall_ms {
            l.bump()
        } else if top == remote.wall_ms {
            remote.bump()
        } else {
            Hlc { wall_ms: top, counter: 0 }
        };
        self.last
    }

    pub fn observe(&mut self, remote: Hlc) -> Hlc {
        self.observe_at(remote, wall_now())
    }
}

/// The system clock in ms since the epoch (0 before 1970).
pub fn wall_now() -> u64 {
    crate::store::now_ms().max(0) as u64
}

/// The last value stored in the notebook (`ZERO` if none or unreadable).
pub(crate) fn load(conn: &Connection) -> Result<Hlc> {
    let v: Option<Vec<u8>> =
        conn.query_row("SELECT value FROM kv WHERE key = ?1", [KV_HLC], |r| r.get(0)).optional()?;
    Ok(v.and_then(|b| String::from_utf8(b).ok()).and_then(|s| Hlc::decode(&s).ok()).unwrap_or(Hlc::ZERO))
}

pub(crate) fn store(conn: &Connection, h: Hlc) -> Result<()> {
    conn.prepare_cached("INSERT OR REPLACE INTO kv(key, value) VALUES (?1, ?2)")?
        .execute(params![KV_HLC, h.encode().into_bytes()])?;
    Ok(())
}

/// Issue the next value and persist it, inside the caller's transaction (so it rolls back with it).
pub(crate) fn tick(conn: &Connection) -> Result<Hlc> {
    let mut c = Clock::new(load(conn)?);
    let h = c.now();
    store(conn, h)?;
    Ok(h)
}

/// Merge a remote value into the stored clock and persist it.
pub(crate) fn observe(conn: &Connection, remote: Hlc) -> Result<Hlc> {
    let mut c = Clock::new(load(conn)?);
    let h = c.observe(remote);
    store(conn, h)?;
    Ok(h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monotonic_when_the_wall_clock_goes_backwards() {
        let mut c = Clock::default();
        let a = c.now_at(10_000);
        let b = c.now_at(9_000); // clock went back
        let d = c.now_at(9_000);
        let e = c.now_at(10_000);
        let f = c.now_at(10_001);
        assert!(a < b && b < d && d < e && e < f);
        assert_eq!(b, Hlc::new(10_000, 1));
        assert_eq!(e, Hlc::new(10_000, 3));
        assert_eq!(f, Hlc::new(10_001, 0));
    }

    #[test]
    fn counter_overflow_rolls_into_the_next_millisecond() {
        let mut c = Clock::new(Hlc::new(5, u32::MAX));
        let n = c.now_at(1);
        assert_eq!(n, Hlc::new(6, 0));
        assert!(n > Hlc::new(5, u32::MAX));
    }

    #[test]
    fn observe_a_remote_from_the_future() {
        let mut c = Clock::default();
        c.now_at(1_000);
        let remote = Hlc::new(50_000, 7);
        let m = c.observe_at(remote, 1_001);
        assert!(m > remote);
        assert_eq!(m, Hlc::new(50_000, 8));
        // Later local values stay ahead of the remote even with the wall clock behind it.
        let n = c.now_at(1_002);
        assert!(n > m);
        assert_eq!(n, Hlc::new(50_000, 9));
    }

    #[test]
    fn observe_cases() {
        // Same wall on both sides: max counter + 1.
        let mut c = Clock::new(Hlc::new(100, 3));
        assert_eq!(c.observe_at(Hlc::new(100, 9), 50), Hlc::new(100, 10));
        // Local ahead: local + 1.
        let mut c = Clock::new(Hlc::new(200, 3));
        assert_eq!(c.observe_at(Hlc::new(100, 9), 50), Hlc::new(200, 4));
        // Wall clock ahead of both: counter 0.
        let mut c = Clock::new(Hlc::new(200, 3));
        assert_eq!(c.observe_at(Hlc::new(100, 9), 300), Hlc::new(300, 0));
    }

    #[test]
    fn encodings_sort_like_the_clock() {
        let mut v = vec![
            Hlc::new(0, 0),
            Hlc::new(0, 1),
            Hlc::new(0, 0xffff_ffff),
            Hlc::new(1, 0),
            Hlc::new(15, 2),
            Hlc::new(16, 0),
            Hlc::new(1_766_000_000_000, 5),
            Hlc::new(1_766_000_000_001, 0),
            Hlc::new(MAX_WALL, u32::MAX),
        ];
        let enc: Vec<String> = v.iter().map(Hlc::encode).collect();
        let mut sorted = enc.clone();
        sorted.sort();
        assert_eq!(enc, sorted, "already in clock order");
        for (h, e) in v.iter().zip(&enc) {
            assert_eq!(e.len(), 20);
            assert_eq!(Hlc::decode(e).unwrap(), *h);
        }
        v.reverse();
        let mut stamps: Vec<HlcStamp> = v.iter().flat_map(|h| ["b", "a"].map(|d| HlcStamp { hlc: *h, device: d.into() })).collect();
        let mut by_text = stamps.clone();
        stamps.sort();
        by_text.sort_by_key(HlcStamp::encode);
        assert_eq!(stamps, by_text);
        assert_eq!(HlcStamp::decode(&stamps[1].encode()).unwrap(), stamps[1]);
        assert!(Hlc::decode("zz").is_err());
        assert!(Hlc::decode("0000000000000000000G").is_err());
    }

    #[test]
    fn persisted_clock_survives_reopen() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE kv (key TEXT PRIMARY KEY, value) WITHOUT ROWID;").unwrap();
        // A value from the future (e.g. observed from another device) stays the floor.
        store(&conn, Hlc::new(u64::MAX >> 20, 4)).unwrap();
        let a = tick(&conn).unwrap();
        let b = tick(&conn).unwrap();
        assert_eq!(a, Hlc::new(u64::MAX >> 20, 5));
        assert!(b > a);
        assert_eq!(load(&conn).unwrap(), b);
    }
}
