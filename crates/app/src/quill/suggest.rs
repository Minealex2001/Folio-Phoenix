//! Live suggestions for Quill's empty chat (mockup `mascota.html`, frame 2 and the small chat of frame 3).
//!
//! [`gather`] builds them from the real data of the open notebook (read only, no model): the open page, the next
//! event, overdue tasks and tasks due tomorrow, the last recorded meeting, pages edited this week, the memory and
//! the time of day. Only what has data behind it is offered, most relevant first; a notebook with almost nothing
//! in it gets a few generic ones. [`SuggestionList`] shows `rows` of them and, one row at a time, swaps a row for
//! the next suggestion of the set (the old one rises and fades, the new one comes in from below).
//!
//! Using the list (the empty chat does; the corner chat uses it with three rows):
//! ```ignore
//! let list = cx.new(|cx| SuggestionList::new(3, cx).compact(true));
//! cx.subscribe(&list, |this, _, ev: &SuggestionEvent, cx| match ev {
//!     SuggestionEvent::Picked(prompt) => this.ask(prompt.clone(), surface, cx),
//! });
//! // whenever the notebook or the page changes (it is cheap and does nothing when nothing changed):
//! list.update(cx, |l, cx| l.set_context(Some(SuggestContext { db, page }), cx));
//! // locked notebook: `set_context(None, cx)` shows only generic suggestions that reveal nothing
//! ```
//! The data is read on the background executor when the context changes and again every few minutes.

use folio_i18n::tr;
use std::path::PathBuf;
use web_time::{Duration, Instant};

use folio_core::calendar::expand::expand;
use folio_quill::OpenPage;
use folio_store::{QuillMemoryFilter, Store, TaskFilter};
use folio_ui::motion::{anim, replay_id};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnimationExt, Context, EventEmitter, Task, Window, div, px};
use serde_json::Value;

use crate::clock::Clock;

const DAY_MS: i64 = 86_400_000;
const ROTATE_EVERY: Duration = Duration::from_millis(2600);
const TRANSITION: Duration = Duration::from_millis(420);
const REFRESH_EVERY: Duration = Duration::from_secs(180);
/// How far ahead an event counts as «next».
const EVENT_WINDOW_MIN: i64 = 8 * 60;

/// One suggestion: what the row shows and what is asked when it is chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub icon: IconName,
    /// One line, as short as it can be.
    pub text: String,
    /// Small and muted, at the right of the row («dentro de 40 min», «3 tareas vencidas»).
    pub why: String,
    /// The question sent to Quill.
    pub prompt: String,
}

fn sg(icon: IconName, text: impl Into<String>, why: impl Into<String>, prompt: impl Into<String>) -> Suggestion {
    Suggestion { icon, text: text.into(), why: why.into(), prompt: prompt.into() }
}

// ---------------------------------------------------------------------------------------------------
// gathering


fn hhmm(min: u32) -> String {
    format!("{:02}:{:02}", min / 60, min % 60)
}

fn ago(today: i64, day: i64) -> String {
    match today - day {
        d if d <= 0 => tr!("quillui-sug-ago-today"),
        1 => tr!("quillui-sug-ago-yesterday"),
        d => tr!("quillui-sug-ago-days", n = d),
    }
}

/// The next timed event from now on: `(minutes from now, title, start day, start minute)`.
fn next_event(store: &Store, now: Clock, offset_at: &dyn Fn(i64) -> i64) -> Option<(i64, String, i64, u32)> {
    let today = now.today();
    let now_min = ((now.now_ms + now.offset_ms).rem_euclid(DAY_MS) / 60_000) as i64;
    let mut best: Option<(i64, String, i64, u32)> = None;
    let mut consider = |d: &folio_core::calendar::ItemData| {
        for o in expand(d, today, today + 2, offset_at) {
            if o.all_day {
                continue;
            }
            let from_now = (o.start.day - today) * 1440 + i64::from(o.start.min) - now_min;
            if !(0..=EVENT_WINDOW_MIN).contains(&from_now) {
                continue;
            }
            if best.as_ref().is_none_or(|b| from_now < b.0) {
                let title = d.title.trim();
                let untitled = tr!("quillui-sug-untitled-event");
                let title = if title.is_empty() { untitled.as_str() } else { title };
                best = Some((from_now, title.to_string(), o.start.day, o.start.min));
            }
        }
    };
    if let Ok(v) = store.cal_events_between(today, today + 2) {
        v.iter().for_each(|e| consider(&e.data));
    }
    if let Ok(v) = store.cal_source_items_between(today, today + 2) {
        v.iter().for_each(|(_, i)| consider(&i.data));
    }
    best
}

/// The suggestions for the open notebook, most relevant first. `page` is the page given as context.
/// Reads only. With nothing to base them on, generic ones.
pub fn gather(store: &Store, now: Clock, page: Option<&OpenPage>, offset_at: &dyn Fn(i64) -> i64) -> Vec<Suggestion> {
    let today = now.today();
    let today_iso = now.today_iso();
    let tomorrow_iso = folio_store::queries::iso_date(today + 1);
    let hour = now.hour();
    let mut out: Vec<(u32, Suggestion)> = Vec::new();

    // the page in front of the user
    if let Some(p) = page {
        let title = p.title.trim();
        let named = if p.title.trim().is_empty() { tr!("quillui-sug-this-page") } else { tr!("quillui-sug-named", title = title) };
        let why = tr!("quillui-sug-why-open-page");
        out.push((75, sg(IconName::FileText, tr!("quillui-sug-sum-text", named = named.as_str()), why.clone(), tr!("quillui-sug-sum-prompt", named = named.as_str()))));
        out.push((45, sg(IconName::ListChecks, tr!("quillui-sug-tasks-text", named = named.as_str()), why.clone(), tr!("quillui-sug-tasks-prompt", named = named.as_str()))));
        out.push((35, sg(IconName::Type, tr!("quillui-sug-tr-text", named = named.as_str()), why, tr!("quillui-sug-tr-prompt", named = named.as_str()))));
    }

    // the next event
    if let Some((mins, title, day, min)) = next_event(store, now, offset_at) {
        let why = if mins < 60 {
            tr!("quillui-sug-why-in-min", n = mins.max(1))
        } else if day == today && mins < 180 {
            tr!("quillui-sug-why-in-hour", n = (mins + 30) / 60)
        } else if day == today {
            tr!("quillui-sug-why-at", time = hhmm(min).as_str())
        } else {
            tr!("quillui-sug-why-tomorrow", time = hhmm(min).as_str())
        };
        let when = if day == today { tr!("quillui-sug-when-today", time = hhmm(min).as_str()) } else { tr!("quillui-sug-when-tomorrow", time = hhmm(min).as_str()) };
        let score = if mins <= 60 { 100 } else { 80 };
        out.push((
            score,
            sg(
                IconName::Calendar,
                tr!("quillui-sug-prep-text", title = title.as_str(), when = when.as_str()),
                why,
                tr!("quillui-sug-prep-prompt", title = title.as_str(), when = when.as_str()),
            ),
        ));
    }

    // tasks
    let overdue = store.count_tasks(TaskFilter::Overdue, &today_iso).unwrap_or(0);
    if overdue > 0 {
        out.push((90, sg(IconName::CircleAlert, tr!("quillui-sug-overdue-text"), tr!("quillui-sug-overdue-why", count = overdue), tr!("quillui-sug-overdue-prompt"))));
    }
    let due_today = store.count_tasks(TaskFilter::DueToday, &today_iso).unwrap_or(0);
    if due_today > 0 {
        out.push((70, sg(IconName::SquareCheck, tr!("quillui-sug-today-text"), tr!("quillui-sug-tasks-why", count = due_today), tr!("quillui-sug-today-prompt"))));
    }
    let tomorrow = store.tasks(TaskFilter::Next7Days, &today_iso, None).map(|v| v.iter().filter(|t| t.due.as_deref() == Some(tomorrow_iso.as_str())).count() as i64).unwrap_or(0);
    if tomorrow > 0 {
        out.push((55, sg(IconName::Check, tr!("quillui-sug-tomorrow-text"), tr!("quillui-sug-tasks-why", count = tomorrow), tr!("quillui-sug-tomorrow-prompt"))));
    }

    // the last recorded meeting
    let last = store.meeting_blocks().ok().and_then(|rows| {
        rows.into_iter()
            .filter(|m| super::learn::meeting_finished(&m.block))
            .filter_map(|m| {
                let at = crate::meeting::Meeting::from_block(&m.block).and_then(|x| x.started_at_ms).or(m.page_edited_ms)?;
                let title = m.block.extra.get("meetingNoteTitle").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or(m.page_title);
                Some((at, title))
            })
            .max_by_key(|x| x.0)
    });
    if let Some((at, title)) = last {
        let day = (at + now.offset_ms).div_euclid(DAY_MS);
        let age = today - day;
        if (0..=30).contains(&age) {
            let title = if title.trim().is_empty() { tr!("quillui-sug-the-meeting") } else { tr!("quillui-sug-named", title = title.trim()) };
            let score = if age <= 3 { 65 } else { 30 };
            out.push((score, sg(IconName::Video, tr!("quillui-sug-decided-text", title = title.as_str()), ago(today, day), tr!("quillui-sug-decided-prompt", title = title.as_str()))));
        }
    }

    // activity
    let week = store.count_pages_edited_between(now.now_ms - 7 * DAY_MS, now.now_ms + 1).unwrap_or(0);
    if week >= 3 {
        out.push((30, sg(IconName::History, tr!("quillui-sug-week-text"), tr!("quillui-sug-pages-edited", count = week), tr!("quillui-sug-week-prompt"))));
    }
    let (day_start, day_end) = now.day_bounds(today);
    let edited_today = store.count_pages_edited_between(day_start, day_end).unwrap_or(0);

    // memory
    let memories = store.quill_memory_list(&QuillMemoryFilter { limit: 1, ..Default::default() }).map(|v| v.len()).unwrap_or(0);
    if memories > 0 {
        out.push((25, sg(IconName::Brain, tr!("quillui-sug-know-text"), tr!("quillui-sug-know-why"), tr!("quillui-sug-know-prompt"))));
    }

    // time of day (only with something to plan or sum up)
    let open_tasks = store.count_tasks(TaskFilter::Open, &today_iso).unwrap_or(0);
    let has_event_today = next_event(store, now, offset_at).is_some_and(|e| e.2 == today);
    if hour < 12 && (open_tasks > 0 || has_event_today || overdue > 0) {
        out.push((60, sg(IconName::Sun, tr!("quillui-sug-plan-text"), tr!("quillui-sug-plan-why"), tr!("quillui-sug-plan-prompt"))));
    } else if hour >= 17 && edited_today > 0 {
        out.push((50, sg(IconName::Moon, tr!("quillui-sug-day-text"), tr!("quillui-sug-pages-edited", count = edited_today), tr!("quillui-sug-day-prompt"))));
    }

    out.sort_by(|a, b| b.0.cmp(&a.0));
    let mut v: Vec<Suggestion> = out.into_iter().map(|x| x.1).collect();
    // an empty or almost empty notebook: a few generic ones after whatever there is
    if v.len() < 4 {
        for g in generic() {
            if v.len() >= 4 {
                break;
            }
            v.push(g);
        }
    }
    v
}

/// What to offer when there is nothing to base a suggestion on (or the notebook is locked): none of it reveals content.
pub fn generic() -> Vec<Suggestion> {
    vec![
        sg(IconName::Sparkles, tr!("quillui-sug-g-can-text"), tr!("quillui-sug-g-can-why"), tr!("quillui-sug-g-can-prompt")),
        sg(IconName::Search, tr!("quillui-sug-g-search-text"), tr!("quillui-sug-g-search-why"), tr!("quillui-sug-g-search-prompt")),
        sg(IconName::ListChecks, tr!("quillui-sug-g-pending-text"), tr!("quillui-sug-g-pending-why"), tr!("quillui-sug-g-pending-prompt")),
        sg(IconName::Calendar, tr!("quillui-sug-g-week-text"), tr!("quillui-sug-g-week-why"), tr!("quillui-sug-g-week-prompt")),
    ]
}

/// [`gather`] on a notebook file; blocking, for the background executor. Failure: the generic ones.
pub fn gather_from_db(db: &std::path::Path, page: Option<&OpenPage>) -> Vec<Suggestion> {
    match crate::opener::open_reader(db) {
        Ok(store) => gather(&store, Clock::now(), page, &crate::cal_data::offset_at),
        Err(_) => generic(),
    }
}

// ---------------------------------------------------------------------------------------------------
// the list

/// What the suggestions are read from: the open notebook and the page given as context.
#[derive(Clone, Debug, PartialEq)]
pub struct SuggestContext {
    pub db: PathBuf,
    pub page: Option<OpenPage>,
}

/// The list's only event.
#[derive(Clone, Debug)]
pub enum SuggestionEvent {
    /// The user chose a suggestion: ask Quill this.
    Picked(String),
}

#[derive(Clone, Default)]
struct Slot {
    cur: Option<Suggestion>,
    /// What was here before the last swap, still on its way out.
    prev: Option<Suggestion>,
    /// Counts the swaps of this row (0: none yet, no entrance animation).
    epoch: usize,
}

/// `rows` suggestion rows. See the module docs.
pub struct SuggestionList {
    rows: usize,
    compact: bool,
    ctx: Option<SuggestContext>,
    pool: Vec<Suggestion>,
    slots: Vec<Slot>,
    /// Where in the pool the next incoming suggestion is looked for.
    next: usize,
    /// The row that changes next.
    cursor: usize,
    hover: Option<usize>,
    hover_left: Instant,
    loaded_at: Option<Instant>,
    last_render: Instant,
    generation: u64,
    _load: Option<Task<()>>,
    _ticker: Task<()>,
}

impl EventEmitter<SuggestionEvent> for SuggestionList {}

impl SuggestionList {
    /// `rows` rows (at least one). Starts with the generic suggestions until a context arrives.
    pub fn new(rows: usize, cx: &mut Context<Self>) -> Self {
        let rows = rows.max(1);
        let ticker = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(ROTATE_EVERY).await;
                if this.update(cx, |s, cx| s.tick(cx)).is_err() {
                    break;
                }
            }
        });
        let mut me = Self {
            rows,
            compact: false,
            ctx: None,
            pool: Vec::new(),
            slots: vec![Slot::default(); rows],
            next: 0,
            cursor: 0,
            hover: None,
            hover_left: crate::clock::ago(Duration::from_secs(10)),
            loaded_at: None,
            last_render: crate::clock::ago(Duration::from_secs(10)),
            generation: 0,
            _load: None,
            _ticker: ticker,
        };
        me.set_pool(generic(), false);
        me
    }

    /// The smaller rows of the corner chat (34 px, 13 px text).
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// The notebook and page the suggestions come from; `None`: locked or no notebook (generic ones only).
    /// Does nothing when it is the same as before; otherwise reads the data off the UI thread.
    pub fn set_context(&mut self, ctx: Option<SuggestContext>, cx: &mut Context<Self>) {
        if self.ctx == ctx && self.loaded_at.is_some() {
            return;
        }
        self.ctx = ctx;
        self.reload(cx);
    }

    /// Read the data again now.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let token = self.generation;
        self.loaded_at = Some(Instant::now());
        let Some(ctx) = self.ctx.clone() else {
            self._load = None;
            self.set_pool(generic(), true);
            cx.notify();
            return;
        };
        let task = cx.background_spawn(async move { gather_from_db(&ctx.db, ctx.page.as_ref()) });
        self._load = Some(cx.spawn(async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.generation == token {
                    s.set_pool(found, true);
                    cx.notify();
                }
            });
        }));
    }

    /// The suggestions now offered (the full set, not only the visible rows).
    #[allow(dead_code)]
    pub fn suggestions(&self) -> &[Suggestion] {
        &self.pool
    }

    fn set_pool(&mut self, pool: Vec<Suggestion>, animate: bool) {
        self.pool = pool;
        for i in 0..self.rows {
            let new = self.pool.get(i).cloned();
            let slot = &mut self.slots[i];
            if slot.cur != new {
                slot.prev = if animate { slot.cur.take() } else { None };
                slot.cur = new;
                slot.epoch += usize::from(animate);
            }
        }
        self.next = self.rows;
        self.cursor = 0;
    }

    /// One step of the clock: swap one row, or refresh the data.
    fn tick(&mut self, cx: &mut Context<Self>) {
        // not on screen: nothing to animate
        if self.last_render.elapsed() > Duration::from_secs(3) {
            return;
        }
        if self.loaded_at.is_none_or(|t| t.elapsed() > REFRESH_EVERY) && self.ctx.is_some() {
            self.reload(cx);
        }
        let reduce = tokens(cx).reduce_motion;
        if reduce || self.hover.is_some() || self.hover_left.elapsed() < Duration::from_millis(900) || self.pool.len() <= self.rows {
            return;
        }
        // the next suggestion that is not already showing
        let shown: Vec<&Suggestion> = self.slots.iter().filter_map(|s| s.cur.as_ref()).collect();
        let n = self.pool.len();
        let Some(pick) = (0..n).map(|k| (self.next + k) % n).find(|i| !shown.contains(&&self.pool[*i])) else { return };
        let incoming = self.pool[pick].clone();
        self.next = pick + 1;
        let i = self.cursor % self.rows;
        self.cursor += 1;
        let slot = &mut self.slots[i];
        slot.prev = slot.cur.take();
        slot.cur = Some(incoming);
        slot.epoch += 1;
        let epoch = slot.epoch;
        cx.notify();
        // the old text is gone once its exit is over
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TRANSITION + Duration::from_millis(40)).await;
            let _ = this.update(cx, |s, cx| {
                if let Some(slot) = s.slots.get_mut(i) {
                    if slot.epoch == epoch && slot.prev.take().is_some() {
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for SuggestionList {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.last_render = Instant::now();
        let t = tokens(cx).clone();
        let h = px(if self.compact { 34. } else { 38. });
        let text_size = if self.compact { t.text_sm } else { t.text_md };
        let mut list = div().flex().flex_col().gap(px(2.)).w_full();
        for (i, slot) in self.slots.iter().enumerate() {
            let Some(cur) = slot.cur.clone() else { continue };
            let hovered = self.hover == Some(i);
            let still = t.reduce_motion;
            let ease = t.ease_out;
            let item = |s: &Suggestion, hovered: bool| {
                div()
                    .absolute()
                    .left_0()
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(11.))
                    .px(px(10.))
                    .text_size(text_size)
                    .text_color(t.text)
                    .child(Icon::new(s.icon).size(t.icon_sm).color(if hovered { t.accent_text } else { t.text_faint }))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(s.text.clone()))
                    .child(div().flex_none().pl(px(8.)).text_size(t.text_xs).text_color(t.text_faint).whitespace_nowrap().child(s.why.clone()))
            };
            let incoming = item(&cur, hovered).top(px(0.));
            let incoming = if slot.epoch == 0 {
                incoming.into_any_element()
            } else {
                incoming
                    .with_animation(replay_id(format!("sugg-in-{i}"), slot.epoch), anim(&t, TRANSITION, ease), move |e, v| {
                        let dy = if still { px(0.) } else { px(16.) * (1. - v) };
                        e.top(dy).opacity(v)
                    })
                    .into_any_element()
            };
            let outgoing = slot.prev.as_ref().map(|p| {
                item(p, false).top(px(0.)).with_animation(replay_id(format!("sugg-out-{i}"), slot.epoch), anim(&t, TRANSITION, ease), move |e, v| {
                    let dy = if still { px(0.) } else { px(-16.) * v };
                    e.top(dy).opacity(1. - v)
                })
            });
            let prompt = cur.prompt.clone();
            list = list.child(
                div()
                    .id(("quill-sugg", i))
                    .relative()
                    .h(h)
                    .w_full()
                    .rounded(t.radius_md)
                    .overflow_hidden()
                    .cursor_pointer()
                    .when(hovered, |d| d.bg(t.surface_hover))
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        if *over {
                            this.hover = Some(i);
                        } else if this.hover == Some(i) {
                            this.hover = None;
                            this.hover_left = Instant::now();
                        }
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(SuggestionEvent::Picked(prompt.clone()))))
                    .children(outgoing)
                    .child(incoming),
            );
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::Block;
    use folio_core::calendar::{ItemData, When};
    use folio_core::calendar::{OwnEvent, Wall};
    use folio_store::StoreOptions;

    fn store() -> (tempfile::TempDir, Store, String) {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create(dir.path().join("n.folio"), StoreOptions::default()).unwrap();
        let page = s.create_page(None, "Proyectos").unwrap().id;
        (dir, s, page)
    }

    fn task(title: &str, due: &str) -> Block {
        let text = serde_json::json!({"title": title, "status": "todo", "dueDate": due}).to_string();
        Block { id: String::new(), kind: "task".into(), text, depth: 0, checked: None, extra: Default::default() }
    }

    /// 2026-12-14 (Monday) 09:00 UTC, no zone offset.
    fn clock(hour: i64) -> Clock {
        let day = folio_core::calendar::date::days_from_civil(2026, 12, 14);
        Clock { now_ms: day * DAY_MS + hour * 3_600_000, offset_ms: 0 }
    }

    fn texts(v: &[Suggestion]) -> Vec<String> {
        v.iter().map(|s| s.text.clone()).collect()
    }

    #[test]
    fn empty_notebook_gets_only_generic_suggestions() {
        let (_d, mut s, _p) = store();
        let _ = &mut s;
        let v = gather(&s, clock(10), None, &|_| 0);
        assert_eq!(v.len(), 4);
        assert_eq!(v, generic());
        // nothing in them names the notebook's content
        assert!(v.iter().all(|x| !x.prompt.contains('«')));
    }

    #[test]
    fn overdue_tasks_and_a_page_lead_the_list() {
        let (_d, mut s, page) = store();
        s.insert_block(&page, None, None, &task("Entregar informe", "2026-12-10")).unwrap();
        s.insert_block(&page, None, None, &task("Llamar a Marta", "2026-12-01")).unwrap();
        s.insert_block(&page, None, None, &task("Mañana", "2026-12-15")).unwrap();
        let open = OpenPage { page_id: page.clone(), title: "Proyectos".into() };
        let v = gather(&s, clock(10), Some(&open), &|_| 0);
        let t = texts(&v);
        assert!(t.iter().any(|x| x == "¿Qué tengo atrasado?"), "{t:?}");
        let overdue = v.iter().find(|x| x.text == "¿Qué tengo atrasado?").unwrap();
        assert_eq!(overdue.why, "2 tareas vencidas");
        assert!(v.iter().any(|x| x.text == "¿Qué vence mañana?" && x.why == "1 tarea"));
        assert!(t.contains(&"Resume «Proyectos»".to_string()));
        // overdue (90) before the page (75); the morning plan comes because there are open tasks
        assert_eq!(t[0], "¿Qué tengo atrasado?");
        assert!(t.contains(&"Plan para hoy".to_string()));
        // done tasks never count
        assert_eq!(v.iter().filter(|x| x.text == "¿Qué vence hoy?").count(), 0);
    }

    #[test]
    fn next_event_in_the_coming_hours_is_offered_with_its_time() {
        let (_d, mut s, _p) = store();
        let day = folio_core::calendar::date::days_from_civil(2026, 12, 14);
        let cal = s.cal_calendars().unwrap();
        let cal_id = if cal.is_empty() {
            s.cal_ensure_defaults().unwrap();
            s.cal_calendars().unwrap()[0].id.clone()
        } else {
            cal[0].id.clone()
        };
        let mk = |id: &str, title: &str, min: u32| OwnEvent {
            id: id.into(),
            calendar_id: cal_id.clone(),
            data: ItemData::new(title, When::Floating(Wall { day, min }), Some(When::Floating(Wall { day, min: min + 60 }))),
        };
        s.cal_put_event(&mk("e1", "Reunión con Marketing", 11 * 60)).unwrap();
        s.cal_put_event(&mk("e2", "Pasado", 8 * 60)).unwrap();
        s.cal_put_event(&mk("e3", "Muy tarde", 22 * 60)).unwrap();
        let v = gather(&s, clock(10) , None, &|_| 0);
        let e = v.iter().find(|x| x.icon == IconName::Calendar && x.text.starts_with("Prepara")).expect("event suggestion");
        assert_eq!(e.text, "Prepara «Reunión con Marketing» de las 11:00");
        assert_eq!(e.why, "dentro de 1 h");
        assert!(!v.iter().any(|x| x.text.contains("Pasado") || x.text.contains("Muy tarde")));
        // the soonest one wins and 40 minutes out reads as such
        let v = gather(&s, Clock { now_ms: clock(10).now_ms + 20 * 60_000, offset_ms: 0 }, None, &|_| 0);
        assert_eq!(v.iter().find(|x| x.text.starts_with("Prepara")).unwrap().why, "dentro de 40 min");
        assert_eq!(v[0].icon, IconName::Calendar, "an event within the hour comes first");
    }

    #[test]
    fn memory_and_evening_summary_need_data() {
        let (_d, mut s, _p) = store();
        let v = gather(&s, clock(18), None, &|_| 0);
        assert!(!texts(&v).contains(&"¿Qué sabes de mí?".to_string()));
        s.quill_memory_add(&folio_store::QuillNewMemory { text: "Prefiere reuniones por la mañana".into(), source_kind: "chat".into(), ..Default::default() }).unwrap();
        let v = gather(&s, clock(10), None, &|_| 0);
        assert!(texts(&v).contains(&"¿Qué sabes de mí?".to_string()));
    }

    #[test]
    fn locked_or_unreadable_notebook_shows_nothing_of_it() {
        // a notebook that cannot be opened (locked) falls back to the generic ones
        let v = gather_from_db(std::path::Path::new("no-such-notebook.folio"), Some(&OpenPage { page_id: "x".into(), title: "Secreto".into() }));
        assert_eq!(v, generic());
    }

    /// Test hook (does nothing unless `FOLIO_SEED_DIR` is set): a notebook «Libreta de prueba» in that folder with
    /// what the suggestions read, relative to today: three overdue tasks, one due tomorrow, an event in 40 minutes,
    /// a finished meeting from yesterday, a memory and a few pages. For trying the empty chat in the app.
    #[test]
    fn seed_suggestions_data_dir() {
        let Ok(dir) = std::env::var("FOLIO_SEED_DIR") else { return };
        let info = crate::opener::create_notebook(std::path::Path::new(&dir), "Libreta de prueba", "leaf", None, false).unwrap().info;
        let mut s = Store::open(&info.db, StoreOptions::default()).unwrap();
        let now = Clock::now();
        let today = now.today();
        let iso = folio_store::queries::iso_date;
        let first = s.page_tree().unwrap()[0].meta.id.clone();
        s.rename_page(&first, "Plan de lanzamiento").unwrap();
        for (n, t) in [(5, "Enviar la propuesta"), (3, "Revisar el presupuesto"), (1, "Llamar a Marta")] {
            s.insert_block(&first, None, None, &task(t, &iso(today - n))).unwrap();
        }
        s.insert_block(&first, None, None, &task("Preparar la demo", &iso(today + 1))).unwrap();
        for title in ["Ideas de marketing", "Notas de ventas", "Lista de la compra"] {
            s.create_page(None, title).unwrap();
        }
        let meet = s.create_page(None, "Reunión con ventas").unwrap().id;
        let started = now.now_ms - DAY_MS;
        let mut extra = serde_json::Map::new();
        extra.insert("meetingNoteDurationMs".into(), serde_json::json!(1_800_000));
        extra.insert("meetingNoteStartedAtMs".into(), serde_json::json!(started));
        s.insert_block(&meet, None, None, &Block { id: String::new(), kind: "meeting_note".into(), text: "[00:00] Hablante 1: Cerramos el trimestre.".into(), depth: 0, checked: None, extra }).unwrap();
        s.cal_ensure_defaults().unwrap();
        let cal = s.cal_calendars().unwrap()[0].id.clone();
        let local_min = ((now.now_ms + now.offset_ms).rem_euclid(DAY_MS) / 60_000) as u32;
        let start = (local_min + 40).min(1380);
        s.cal_put_event(&OwnEvent {
            id: "seed-evt".into(),
            calendar_id: cal,
            data: ItemData::new("Reunión con Marketing", When::Floating(Wall { day: today, min: start }), Some(When::Floating(Wall { day: today, min: start + 60 }))),
        })
        .unwrap();
        s.quill_memory_add(&folio_store::QuillNewMemory { text: "Prefiere reuniones por la mañana".into(), source_kind: "chat".into(), ..Default::default() }).unwrap();
        s.checkpoint().unwrap();
    }
}
