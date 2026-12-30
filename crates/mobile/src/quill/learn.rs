//! The phone learns too (owner, 2026-12-29), with a model in the cloud chosen for Memory: Quill Cloud or the person's
//! key. The phone's own model only answers, and never learns. What is ready, how much a day and what is said to the model
//! is the desktop's (`folio_quill::{learning, memory}`); who calls [`Notebook::quill_learn`] every so often is the app,
//! and `Meanwhile.kt` when it is closed.

use std::time::Instant;

use folio_llm::{CancelToken, ErrorKind, LlmError};
use folio_quill::learning::{CLOUD_HOLD, MAX_PER_LOOK, MemoryPrefs, SOURCES, Sched, Timing, left_today, scan, source_for, stops_all};
use folio_quill::memory::{self, StoreAccess};
use folio_store::Store;

use super::memory::FIELD;
use super::*;
use crate::notebook::now_ms;

/// What one notebook remembers of its looks while it is open.
#[derive(Default)]
pub(crate) struct Learning {
    sched: Sched,
    /// Its model failed: nothing is asked of it until then.
    hold: Option<Instant>,
    trouble: Option<String>,
    cancel: Option<CancelToken>,
    /// The notebook closed.
    over: bool,
}

/// What it learns from in this notebook, on every device, and with what on this phone.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillLearns {
    pub chats: bool,
    pub pages: bool,
    pub meetings: bool,
    /// What learns on this phone. `None`: nothing was chosen for it.
    pub by: Option<QuillNow>,
    /// Why it could not the last time.
    pub trouble: Option<String>,
    /// How many notes, chats and meetings it learns at most in a day. 0: no limit.
    pub per_day: u32,
}

impl StoreAccess for Notebook {
    fn with_store<T: Send + 'static>(&self, f: Box<dyn FnOnce(&mut Store) -> Res<T> + Send + 'static>) -> Res<T> {
        self.write(f).map_err(|e| anyhow::anyhow!("{e:?}"))
    }
}

impl Notebook {
    /// It closes: what is being asked is not waited for.
    pub(crate) fn learn_over(&self) {
        let mut l = lock(&self.learning);
        l.over = true;
        if let Some(c) = l.cancel.take() {
            c.cancel();
        }
    }

    /// Another device changed these: it learns them first, and what it learnt comes too.
    pub(crate) fn learn_elsewhere(&self, ids: impl IntoIterator<Item = String>) {
        lock(&self.learning).sched.changed_elsewhere(ids, now_ms(), &Timing::CLOUD);
    }

    fn learn_failed(&self, e: &LlmError) {
        let mut l = lock(&self.learning);
        l.hold = Some(Instant::now() + CLOUD_HOLD);
        l.trouble = Some(e.message.clone());
    }
}

fn mem(s: &Store) -> Res<MemoryPrefs> {
    Ok(MemoryPrefs::from_json(crate::more::prefs(s)?.get(FIELD)))
}

#[uniffi::export]
impl Notebook {
    pub fn quill_learns(&self) -> Result<QuillLearns> {
        let Some(me) = self.folio() else { return Err(Problem::again()) };
        let by = now_of(&Prefs::read(&me).of(Task::Memory));
        let (m, may) = self.read(|s| {
            let may = by.as_ref().and_then(|b| ProviderKind::from_id(&b.provider)).map(|k| allowed(&me, s, k)).transpose()?;
            Ok((mem(s)?, may))
        })?;
        let kind = by.as_ref().and_then(|b| ProviderKind::from_id(&b.provider));
        // (with nothing chosen here it is what the computers do)
        let on = |k| if kind.is_none() { m.wanted(k) } else { may == Some(true) && m.source_on(k, kind) };
        let [chats, pages, meetings] = SOURCES.map(on);
        Ok(QuillLearns { chats, pages, meetings, by, trouble: lock(&self.learning).trouble.clone(), per_day: m.cloud_per_day })
    }

    /// Chats, notes and meetings as the person left them, whatever learns.
    pub fn quill_learn_wants(&self) -> Result<Vec<bool>> {
        self.read(|s| {
            let m = mem(s)?;
            Ok(SOURCES.iter().map(|k| m.wanted(*k)).collect())
        })
    }

    /// Whether `provider` was already said yes to here for all that is on.
    pub fn quill_learns_with(&self, provider: String) -> Result<bool> {
        let Some(me) = self.folio() else { return Ok(false) };
        let Some(kind) = Prefs::read(&me).pick(&provider) else { return Ok(false) };
        self.read(|s| {
            let m = mem(s)?;
            Ok(allowed(&me, s, kind)? && SOURCES.into_iter().filter(|k| m.wanted(*k)).all(|k| !m.needs_warning(k, Some(kind))))
        })
    }

    /// Who switches one on has been told where it goes, when [`QuillLearns::by`] is somebody.
    pub fn set_quill_learns(&self, chats: bool, pages: bool, meetings: bool) -> Result<()> {
        let was = self.quill_learns()?;
        let kind = was.by.as_ref().and_then(|b| ProviderKind::from_id(&b.provider));
        if kind.is_some() && (chats || pages || meetings) {
            self.quill_allow_for(Task::Memory.id().into())?;
        }
        self.write(|s| {
            let mut p = crate::more::prefs(s)?;
            let mut m = MemoryPrefs::from_json(p.get(FIELD));
            for ((k, on), was) in SOURCES.into_iter().zip([chats, pages, meetings]).zip([was.chats, was.pages, was.meetings]) {
                if on != was {
                    m.set(k, on, kind);
                }
            }
            let to = p.entry(FIELD).or_insert_with(|| json!({}));
            if let (Some(to), Value::Object(new)) = (to.as_object_mut(), m.to_json()) {
                to.extend(new);
            }
            crate::more::set_prefs(s, &p)
        })?;
        // What was being read may be of one just switched off.
        let mut l = lock(&self.learning);
        (l.hold, l.trouble) = (None, None);
        if let Some(c) = l.cancel.take() {
            c.cancel();
        }
        Ok(())
    }

    /// How much it learns in a day (0: no limit), on every device.
    pub fn set_quill_learn_limit(&self, per_day: u32) -> Result<()> {
        self.write(|s| {
            let mut p = crate::more::prefs(s)?;
            let to = p.entry(FIELD).or_insert_with(|| json!({}));
            if let Some(to) = to.as_object_mut() {
                to.insert("cloudPerDay".into(), per_day.into());
            }
            crate::more::set_prefs(s, &p)
        })
    }

    /// One look: what is ready is learnt, and how many things were. It takes as long as the model. `alone`: the app was
    /// closed, and which of what changed came from another device is not known.
    pub fn quill_learn(&self, alone: bool) -> u32 {
        let mut t = Timing::CLOUD;
        if alone {
            t.chat_idle_ms += t.elsewhere_ms;
            t.page_idle_ms += t.elsewhere_ms;
            t.meeting_settle_ms += t.elsewhere_ms;
        }
        self.learn_with(&t)
    }
}

impl Notebook {
    /// [`Notebook::quill_learn`] with other waits (the tests do not wait).
    #[doc(hidden)]
    pub fn learn_with(&self, t: &Timing) -> u32 {
        let Some(me) = self.folio() else { return 0 };
        let cancel = CancelToken::new();
        {
            let mut l = lock(&self.learning);
            // (one at a time)
            if l.over || l.cancel.is_some() || l.hold.is_some_and(|t| Instant::now() < t) {
                return 0;
            }
            l.cancel = Some(cancel.clone());
        }
        let n = look(self, &me, t, &cancel).unwrap_or_else(|e| {
            folio_log::warn("phone: quill: memory: could not look", &[("error", folio_log::err(&e))]);
            0
        });
        lock(&self.learning).cancel = None;
        n
    }
}

/// The daily limits to choose from (0: none).
#[uniffi::export]
pub fn quill_learn_limits() -> Vec<u32> {
    folio_quill::learning::DAILY_LIMITS.to_vec()
}

/// «Tus chats y notas», to say what would be sent.
#[uniffi::export]
pub fn quill_learnt_from(chats: bool, pages: bool, meetings: bool) -> String {
    let on: Vec<_> = SOURCES.into_iter().zip([chats, pages, meetings]).filter(|(_, on)| *on).map(|(k, _)| k).collect();
    folio_quill::learning::learnt_from(&on)
}

fn look(nb: &Notebook, me: &Inner, t: &Timing, cancel: &CancelToken) -> Res<u32> {
    let Some(kind) = Prefs::read(me).of(Task::Memory).provider else { return Ok(0) };
    let read = |f: &dyn Fn(&Store) -> Res<bool>| nb.read(f).map_err(|e| anyhow::anyhow!("{e:?}"));
    // (asked again before each one: they may be switched off meanwhile)
    let on = |k| read(&|s| Ok(allowed(me, s, kind)? && mem(s)?.source_on(k, Some(kind))));
    let mut from = Vec::new();
    for k in SOURCES {
        if on(k)? {
            from.push(k);
        }
    }
    if from.is_empty() {
        return Ok(0);
    }
    let now = now_ms();
    let (cands, mut left, loose, given) = nb.here(|s| Ok((scan(s)?, left_today(s, now, mem(s)?.cloud_per_day), !memory::unclassified(s)?.is_empty(), given(s)?))).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let due = lock(&nb.learning).sched.pick(cands, now, t, |k| from.contains(&k));
    if (due.is_empty() && !loose) || left == 0 {
        return Ok(0);
    }
    let set = match setup(me, Task::Memory, &given) {
        Ok(s) => s,
        Err(e) => {
            nb.learn_failed(&e);
            return Ok(0);
        }
    };
    let failed = |e: &LlmError, what: &'static str| {
        folio_log::warn(
            "phone: quill: memory failed",
            &[("source", what.into()), ("kind", folio_quill::providers::error_word(e.kind).into()), ("provider", kind.id().into()), ("detail", e.detail.as_deref().map(folio_log::text).into())],
        );
    };
    // Those added by hand have no class yet.
    if loose && let Err(e) = memory::classify_pending(nb, set.provider.as_ref(), cancel) {
        if e.kind == ErrorKind::Cancelled {
            return Ok(0);
        }
        failed(&e, "classes");
        if stops_all(&e) {
            nb.learn_failed(&e);
            return Ok(0);
        }
    }
    let mut n = 0;
    let mut asked = 0;
    for c in due {
        if asked == MAX_PER_LOOK || left == 0 || cancel.is_cancelled() || !on(c.kind)? {
            break;
        }
        lock(&nb.learning).sched.tried(&c);
        let src = nb.here(|s| Ok(source_for(s, &c)?.filter(|x| !memory::already_learnt(s, x).unwrap_or(false)))).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        let Some(src) = src else { continue };
        asked += 1;
        match memory::learn(nb, set.provider.as_ref(), None, &src, cancel) {
            Ok(r) => {
                left -= 1;
                n += r.learnt() as u32;
                lock(&nb.learning).trouble = None;
            }
            Err(e) if e.kind == ErrorKind::Cancelled => {
                lock(&nb.learning).sched.untry(&c);
                break;
            }
            Err(e) => {
                failed(&e, c.kind.id());
                if stops_all(&e) {
                    lock(&nb.learning).sched.untry(&c);
                    nb.learn_failed(&e);
                    break;
                }
            }
        }
    }
    Ok(n)
}
