//! The boards of a page, as on the desktop: the lanes, the filters and what a drop changes come from
//! `folio_interop::kanban`. The cards are the `task` blocks of the page. Also everything a task has.

use anyhow::{Context as _, Result as Res, ensure};
use folio_connect::{desk, linked};
use folio_core::Block;
use folio_core::calendar::date::{iso, parse_iso, weekday};
use folio_i18n::tr;
use folio_interop::kanban::{self as kb, Card, Config, ConfigEdit, DropPlan, Group, Lane, Place, Preset, Sort, Tint};
use folio_interop::task_block::{self as tb, Edit, TaskData};
use folio_store::Store;

use crate::Result;
use crate::notebook::Notebook;
use crate::page::plain;

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Kanban {
    pub lanes: Vec<KanbanLane>,
    /// `status`, `priority`, `assignee` or `tag`.
    pub group: String,
    /// `manual`, `due`, `priority` or `title`.
    pub sort: String,
    pub show_done: bool,
    /// Columns that are not shown.
    pub hidden: Vec<KanbanLane>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KanbanLane {
    pub key: String,
    pub name: String,
    /// `#RRGGBB`.
    pub color: Option<String>,
    pub cards: Vec<KanbanCard>,
    /// How many there are, those that are not shown too.
    pub total: u32,
    /// From here on there are too many: it is only said.
    pub limit: Option<u32>,
    /// A card can be dropped in it.
    pub takes: bool,
    /// It can be renamed, moved, painted and deleted.
    pub column: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KanbanCard {
    pub block: String,
    pub title: String,
    pub done: bool,
    /// `todo`, `in_progress` or `done`.
    pub status: String,
    pub priority: Option<String>,
    /// `YYYY-MM-DD`.
    pub due: Option<String>,
    pub minute: Option<u32>,
    pub tags: Vec<String>,
    pub assignee: Option<String>,
    pub blocked: bool,
    pub steps: u32,
    pub steps_done: u32,
    /// Its other half in Jira, GitHub…
    #[uniffi(default = None)]
    pub ext: Option<KanbanExt>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KanbanExt {
    /// «FOL-12», «#214 · pull request»
    pub key: String,
    pub url: String,
    /// «GitHub»
    pub service: String,
    /// Both sides changed the same.
    pub clash: Option<KanbanClash>,
}

/// What it says on each side.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KanbanClash {
    pub here: String,
    pub there: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum KanbanAct {
    /// `index`: among the cards of `to`, without this one.
    Drop { card: String, from: String, to: String, index: u32 },
    Add { lane: String, title: String },
    AddColumn { name: String },
    RenameColumn { id: String, name: String },
    /// `#RRGGBB`.
    PaintColumn { id: String, color: String },
    /// One place to the left or to the right.
    ShiftColumn { id: String, right: bool },
    LimitColumn { id: String, limit: Option<u32> },
    HideColumn { id: String, on: bool },
    /// Its cards go to another one.
    DropColumn { id: String },
    Group { by: String },
    Sort { by: String },
    ShowDone { on: bool },
}

/// Everything of a task.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TaskMore {
    /// As it is written, with its marks.
    pub title: String,
    pub description: String,
    /// The description has blocks a field of text would lose: `Notebook::inside`.
    pub rich: bool,
    pub tags: Vec<String>,
    pub assignee: Option<String>,
    pub blocked: bool,
    pub blocked_reason: String,
    pub steps: Vec<TaskStep>,
    /// `YYYY-MM-DD`.
    pub start: Option<String>,
    pub remind: bool,
    /// How it repeats, an RRULE, and the day it counts from.
    pub rule: Option<String>,
    pub rule_day: String,
    /// As it is read: «1 h 30 min».
    pub estimate: String,
    pub spent: String,
    pub points: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TaskStep {
    pub title: String,
    pub done: bool,
    pub priority: Option<String>,
    pub due: Option<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum TaskAct {
    Title { text: String },
    Describe { text: String },
    AddTag { tag: String },
    DropTag { tag: String },
    Assign { who: Option<String> },
    Blocked { on: bool },
    BlockedWhy { text: String },
    AddStep { title: String },
    /// `n`: which one, from 0. `title`: what it said, so that another is not taken for it.
    TickStep { n: u32, title: String },
    RenameStep { n: u32, title: String, to: String },
    DropStep { n: u32, title: String },
    MoveStep { n: u32, title: String, up: bool },
    StepPriority { n: u32, title: String, to: Option<String> },
    /// `YYYY-MM-DD`.
    StepDue { n: u32, title: String, day: Option<String> },
    Start { day: Option<String> },
    Remind { on: bool },
    Repeat { rule: Option<String> },
    /// As it is typed: «90», «1h30». Empty: none.
    Estimate { text: String },
    Spent { text: String },
    Points { text: String },
}

fn minutes(text: &str) -> Res<Option<i64>> {
    let t = text.trim();
    if t.is_empty() { Ok(None) } else { tb::parse_minutes(t).map(Some).context("not a time") }
}

fn points(text: &str) -> Res<Option<f64>> {
    let t = text.trim();
    if t.is_empty() { Ok(None) } else { t.replace(',', ".").parse::<f64>().ok().filter(|p| p.is_finite() && *p >= 0.).map(Some).context("not a number") }
}

fn day_of(d: Option<String>) -> Res<Option<String>> {
    d.map(|d| parse_iso(&d).map(iso).context("not a day")).transpose()
}

fn level(p: Option<String>) -> Option<&'static str> {
    ["highest", "high", "medium", "low", "lowest"].into_iter().find(|k| Some(*k) == p.as_deref())
}

fn cards(all: &[Block]) -> Vec<Card> {
    all.iter().filter(|b| b.kind == "task").filter_map(|b| Some(Card { key: b.id.clone(), data: tb::parse(&b.text)?, page: None })).collect()
}

fn board(s: &Store, page: &str, block: &str) -> Res<(Vec<Block>, Block)> {
    let all = s.load_blocks(page)?;
    let b = all.iter().find(|b| b.id == block).context("the board is gone")?.clone();
    ensure!(b.kind == "kanban", "not a board");
    Ok((all, b))
}

fn word(p: Preset) -> &'static str {
    match p {
        Preset::All => "all",
        Preset::Open => "open",
        Preset::Done => "done",
        Preset::DueToday => "today",
        Preset::ThisWeek => "week",
        Preset::Overdue => "overdue",
    }
}

struct Day {
    today: String,
    week_end: String,
    day: i64,
    /// Only these: «today», «overdue»…
    preset: Preset,
}

impl Day {
    fn of(today: &str, preset: Option<&str>) -> Res<Day> {
        let day = parse_iso(today).context("not a day")?;
        Ok(Day { today: iso(day), week_end: iso(day + 6 - i64::from(weekday(day))), day, preset: Preset::ALL.into_iter().find(|p| Some(word(*p)) == preset).unwrap_or(Preset::All) })
    }

    fn view<'a>(&'a self, cfg: &'a Config) -> kb::View<'a> {
        kb::View { cfg, group: cfg.group, sort: cfg.sort, preset: self.preset, show_done: cfg.show_done, today: &self.today, week_end: &self.week_end, today_day: self.day }
    }
}

fn minute(d: &TaskData) -> Option<u32> {
    let (h, m) = d.due_time()?.split_once(':')?;
    Some(h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?).filter(|m| *m < 1440)
}

fn seen(c: &Card, cfg: &Config, all: &[Block]) -> KanbanCard {
    let d = &c.data;
    KanbanCard {
        block: c.key.clone(),
        title: plain(&d.title),
        done: d.done(),
        status: d.status.stored().into(),
        priority: d.priority.map(|p| kb::priority_key(p).to_string()),
        due: d.due_date(),
        minute: minute(d),
        tags: d.tags.clone(),
        assignee: d.assignee.clone(),
        blocked: d.blocked,
        steps: d.subtasks.len() as u32,
        steps_done: d.subtasks.iter().filter(|s| s.done).count() as u32,
        ext: all.iter().find(|b| b.id == c.key).and_then(|b| linked::ext(&b.text)).map(|e| KanbanExt {
            key: if e.pull { tr!("connect-card-pull", key = e.key.as_str()) } else { e.key },
            url: e.url,
            service: e.service.name().into(),
            clash: e.clash.map(|x| desk::clash_text(c, &x, &cfg.columns)).map(|(here, there)| KanbanClash { here, there }),
        }),
    }
}

fn hex(argb: u32) -> String {
    format!("#{:06X}", argb & 0xFF_FFFF)
}

fn look(raw: &str, cards: &[Card], all: &[Block], day: &Day) -> Kanban {
    let cfg = kb::parse_config(raw);
    let lane = |l: Lane| KanbanLane {
        name: l.label,
        color: match l.tint {
            Tint::Argb(c) => Some(hex(c)),
            Tint::Warning => Some("#D9A441".into()),
            Tint::Info => Some("#6A9BD1".into()),
            Tint::Danger => Some("#E5735F".into()),
            Tint::Success => Some("#8FBF6A".into()),
            Tint::Neutral => None,
        },
        cards: l.cards.iter().map(|&i| seen(&cards[i], &cfg, all)).collect(),
        total: l.total as u32,
        limit: l.limit,
        takes: l.droppable,
        column: l.column,
        key: l.key,
    };
    Kanban {
        lanes: kb::build_lanes(cards, &day.view(&cfg)).into_iter().map(lane).collect(),
        group: cfg.group.stored().into(),
        sort: cfg.sort.stored().into(),
        show_done: cfg.show_done,
        hidden: cfg.columns.iter().filter(|c| c.hidden).map(|c| KanbanLane { key: c.id.clone(), name: c.label(), color: c.color.map(hex), cards: vec![], total: 0, limit: c.limit, takes: false, column: true }).collect(),
    }
}

/// Where what hangs from the block at `at` ends.
fn end_of(all: &[Block], at: usize) -> usize {
    all[at + 1..].iter().position(|b| b.depth <= all[at].depth).map_or(all.len(), |n| at + 1 + n)
}

fn put(s: &mut Store, page: &str, all: &[Block], plan: &DropPlan) -> Res<()> {
    let of = |k: &str| all.iter().position(|b| b.id == k && b.kind == "task");
    let from = of(&plan.key).context("the card is gone")?;
    edit(s, page, &all[from], &plan.edits)?;
    // A repeating card dropped on «done» is open again on its next date: it has no place among the done ones.
    if plan.edits.iter().try_fold(all[from].text.clone(), |t, e| tb::apply(&t, e)).is_some_and(|t| tb::rolled(&all[from].text, &t, crate::calendar::today()).is_some()) {
        return Ok(());
    }
    let Some(place) = &plan.place else { return Ok(()) };
    let (near, before) = match place {
        Place::Before(k) => (k, true),
        Place::After(k) => (k, false),
    };
    let near = of(near).context("the card beside it is gone")?;
    let end = end_of(all, from);
    let Some(to) = kb::insertion_index(from, end, near, end_of(all, near), before) else { return Ok(()) };
    // One after another, behind what is before that place.
    let mut last = to.checked_sub(1).map(|i| all[i].id.clone());
    let mut next = last.is_none().then(|| all[0].id.clone());
    for b in &all[from..end] {
        s.move_block(page, &b.id, last.as_deref(), next.as_deref())?;
        (last, next) = (Some(b.id.clone()), None);
    }
    Ok(())
}

fn edit(s: &mut Store, page: &str, b: &Block, edits: &[Edit]) -> Res<()> {
    let mut text = b.text.clone();
    for e in edits {
        text = tb::apply(&text, e).context("the task cannot be read")?;
    }
    let text = tb::or_rolled(&b.text, text, crate::calendar::today());
    if text != b.text {
        s.edit_block_text(page, &b.id, &b.text, &text)?;
    }
    Ok(())
}

fn argb(color: &str) -> Res<u32> {
    let n = color.strip_prefix('#').filter(|c| c.len() == 6).and_then(|c| u32::from_str_radix(c, 16).ok()).context("not a colour")?;
    Ok(0xFF00_0000 | n)
}

/// A new column takes the next of these.
const COLORS: [u32; 6] = [0xFF90_A4AE, 0xFF42_A5F5, 0xFF66_BB6A, 0xFFFF_A726, 0xFFAB_47BC, 0xFFEF_5350];

fn act(s: &mut Store, page: &str, block: &str, day: &Day, what: KanbanAct) -> Res<()> {
    let (all, b) = board(s, page, block)?;
    let cfg = kb::parse_config(&b.text);
    let change = match what {
        KanbanAct::Drop { card, from, to, index } => {
            let cards = cards(&all);
            let view = day.view(&cfg);
            let lanes = kb::build_lanes(&cards, &view);
            return match kb::plan_drop(&cards, &lanes, &view, &card, &from, &to, index as usize) {
                Some(p) => put(s, page, &all, &p),
                None => Ok(()),
            };
        }
        KanbanAct::Add { lane, title } => {
            ensure!(!title.trim().is_empty(), "a card with no title");
            let text = kb::new_task_text(title.trim(), &kb::edits_for_new_card(cfg.group, &lane, day.day)).context("a card that cannot be written")?;
            let at = all.iter().rposition(|b| b.kind == "task").or_else(|| all.iter().position(|b| b.id == block)).unwrap_or(0);
            return crate::page::put(s, page, Some(&all[end_of(&all, at) - 1].id), "task", &text, &folio_cloud_proto::Uuid::new_v4().to_string());
        }
        KanbanAct::AddColumn { name } => {
            ensure!(!name.trim().is_empty(), "a column with no name");
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros());
            ConfigEdit::AddColumn { id: kb::new_column_id(now), title: name.trim().into(), color: COLORS[cfg.columns.len() % COLORS.len()] }
        }
        KanbanAct::RenameColumn { id, name } => ConfigEdit::Rename(id, name),
        KanbanAct::PaintColumn { id, color } => ConfigEdit::Recolor(id, argb(&color)?),
        KanbanAct::ShiftColumn { id, right } => ConfigEdit::Shift(id, if right { 1 } else { -1 }),
        KanbanAct::LimitColumn { id, limit } => ConfigEdit::Limit(id, limit),
        KanbanAct::HideColumn { id, on } => ConfigEdit::Hide(id, on),
        KanbanAct::DropColumn { id } => ConfigEdit::RemoveColumn(id),
        KanbanAct::Group { by } => ConfigEdit::Group(Group::parse(&by)),
        KanbanAct::Sort { by } => ConfigEdit::Sort(Sort::parse(&by)),
        KanbanAct::ShowDone { on } => ConfigEdit::ShowDone(on),
    };
    // Nothing to change: the last column that is left, or the first one to the left.
    if let Some(new) = kb::edit_config(&b.text, &change) {
        s.edit_block_text(page, block, &b.text, &new)?;
    }
    Ok(())
}

/// A page with a board shows its tasks there, and not one after another too.
pub(crate) fn has_board(all: &[Block]) -> bool {
    all.iter().any(|b| b.kind == "kanban")
}

fn task(s: &Store, page: &str, block: &str) -> Res<(Block, TaskData)> {
    let b = s.load_blocks(page)?.into_iter().find(|b| b.id == block).context("the task is gone")?;
    ensure!(b.kind == "task", "not a task");
    let d = tb::parse(&b.text).context("the task cannot be read")?;
    Ok((b, d))
}

#[uniffi::export]
impl Notebook {
    /// `today`: `YYYY-MM-DD`. `only`: `open`, `done`, `today`, `week`, `overdue`, or everything.
    #[uniffi::method(default(only = None))]
    pub fn kanban(&self, page: String, block: String, today: String, only: Option<String>) -> Result<Kanban> {
        self.read(|s| {
            let (all, b) = board(s, &page, &block)?;
            Ok(look(&b.text, &cards(&all), &all, &Day::of(&today, only.as_deref())?))
        })
    }

    /// `only`: as it is being looked at, which says where a card is dropped.
    #[uniffi::method(default(only = None))]
    pub fn kanban_act(&self, page: String, block: String, today: String, what: KanbanAct, only: Option<String>) -> Result<()> {
        self.change(&page, None, |s| act(s, &page, &block, &Day::of(&today, only.as_deref())?, what))
    }

    pub fn task_more(&self, page: String, block: String) -> Result<TaskMore> {
        self.read(|s| {
            let (_, d) = task(s, &page, &block)?;
            let time = |m: Option<i64>| m.map(tb::fmt_minutes).unwrap_or_default();
            Ok(TaskMore {
                start: d.start.as_deref().and_then(|s| s.get(..10)).map(String::from),
                remind: d.reminder,
                rule: d.repeat_rule(),
                rule_day: iso(d.repeat_day(crate::calendar::today())),
                estimate: time(d.estimate),
                spent: time(d.time_spent),
                points: d.story_points.map(|p| p.to_string()).unwrap_or_default(),
                rich: d.description_doc().iter().any(|b| b.kind != "paragraph"),
                title: d.title,
                description: d.description,
                tags: d.tags,
                assignee: d.assignee,
                blocked: d.blocked,
                blocked_reason: d.blocked_reason,
                steps: d.subtasks.into_iter().map(|s| TaskStep { title: s.title, done: s.done, priority: s.priority.map(|p| kb::priority_key(p).to_string()), due: s.due.as_deref().and_then(|d| d.get(..10)).map(String::from) }).collect(),
            })
        })
    }

    pub fn task_act(&self, page: String, block: String, what: TaskAct) -> Result<()> {
        self.change(&page, None, |s| {
            let (b, d) = task(s, &page, &block)?;
            let step = |n: u32, title: &str| -> Res<usize> {
                let same = |i: &usize| d.subtasks.get(*i).is_some_and(|s| s.title == title);
                Some(n as usize).filter(same).or_else(|| (0..d.subtasks.len()).find(same)).context("the step is gone")
            };
            let e = match what {
                TaskAct::Title { text } => Edit::Title(text),
                TaskAct::Describe { text } => Edit::Description(text),
                TaskAct::AddTag { tag } => Edit::TagAdd(tag.trim().trim_start_matches('#').to_string()),
                TaskAct::DropTag { tag } => Edit::TagRemove(tag),
                TaskAct::Assign { who } => Edit::Assignee(who.map(|w| w.trim().to_string()).filter(|w| !w.is_empty())),
                TaskAct::Blocked { on } => Edit::Blocked(on),
                TaskAct::BlockedWhy { text } => Edit::BlockedReason(text),
                TaskAct::AddStep { title } => Edit::SubAdd { id: folio_cloud_proto::Uuid::new_v4().to_string(), title: title.trim().into() },
                TaskAct::TickStep { n, title } => Edit::Subtask(step(n, &title)?),
                TaskAct::RenameStep { n, title, to } => Edit::SubTitle(step(n, &title)?, to.trim().into()),
                TaskAct::DropStep { n, title } => Edit::SubDelete(step(n, &title)?),
                TaskAct::MoveStep { n, title, up } => {
                    let from = step(n, &title)?;
                    let to = if up { from.checked_sub(1) } else { Some(from + 1).filter(|t| *t < d.subtasks.len()) };
                    let Some(to) = to else { return Ok(()) };
                    Edit::SubMove { from, to }
                }
                TaskAct::StepPriority { n, title, to } => Edit::SubPriority(step(n, &title)?, level(to)),
                TaskAct::StepDue { n, title, day } => Edit::SubDue(step(n, &title)?, day_of(day)?),
                TaskAct::Start { day } => Edit::Start(day_of(day)?),
                TaskAct::Remind { on } => Edit::Reminder(on),
                TaskAct::Repeat { rule } => Edit::Repeat(rule.filter(|r| !r.trim().is_empty())),
                TaskAct::Estimate { text } => Edit::Estimate(minutes(&text)?),
                TaskAct::Spent { text } => Edit::TimeSpent(minutes(&text)?),
                TaskAct::Points { text } => Edit::StoryPoints(points(&text)?),
            };
            edit(s, &page, &b, &[e])
        })
    }
}
