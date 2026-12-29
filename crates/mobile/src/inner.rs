//! The blocks that hold blocks: columns, the template button and the description of a task.

use anyhow::{Context as _, Result as Res, bail, ensure};
use folio_core::Block;
use folio_interop::task_block::{self as tb, Edit};
use folio_interop::composite::{self, COLUMNS, Column, Columns, TEMPLATE, Template, inner_block, new_inner_id};
use folio_store::merge::merge_block_text;

use crate::Result;
use crate::notebook::Notebook;
use crate::page::{self, BlockRow};
use crate::rich::block_of;

/// What is inside: one list for each column, or the one that a button puts.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Within {
    /// What a button says; `None`: they are columns, or a description.
    pub label: Option<String>,
    pub lists: Vec<Vec<BlockRow>>,
    /// There may be one more column, or one less.
    pub grows: bool,
    pub shrinks: bool,
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum InnerAct {
    /// The words of a block that said `base`.
    Write { list: u32, id: String, base: String, text: String },
    Kind { list: u32, id: String, kind: String },
    Tick { list: u32, id: String, on: bool },
    /// After `after`, or at the end.
    Add { list: u32, after: Option<String>, id: String, kind: String },
    Drop { list: u32, id: String },
    Label { text: String },
    AddColumn,
    DropColumn { list: u32 },
}

enum Held {
    Columns(Columns),
    Template(Template),
    /// The description of a task.
    Task(Vec<Block>),
}

/// The last description written, `(its task, its blocks)`. One of plain lines is kept as words, and its blocks would have
/// another name at every read.
pub(crate) type Said = std::sync::Mutex<Option<(String, Vec<Block>)>>;

/// That of a task, its blocks called as the last time.
fn about(said: &Said, b: &Block) -> Res<Vec<Block>> {
    let now = tb::parse(&b.text).context("a task that cannot be read")?.description_doc();
    let mut said = said.lock().unwrap_or_else(|e| e.into_inner());
    match &*said {
        Some((id, was)) if *id == b.id && tb::same_blocks(was, &now) => Ok(was.clone()),
        _ => {
            *said = Some((b.id.clone(), now.clone()));
            Ok(now)
        }
    }
}

fn fresh() -> String {
    new_inner_id("m")
}

fn held(said: &Said, b: &Block) -> Res<Held> {
    Ok(match b.kind.as_str() {
        COLUMNS => Held::Columns(Columns::load(&b.text, &mut fresh)),
        TEMPLATE => Held::Template(Template::load(&b.text)),
        "task" => Held::Task(about(said, b)?),
        k => bail!("a block that holds none: {k}"),
    })
}

fn act(h: &mut Held, what: InnerAct) -> Res<()> {
    fn list(h: &mut Held, i: u32) -> Res<&mut Vec<Block>> {
        Ok(match h {
            Held::Columns(c) => &mut c.columns.get_mut(i as usize).context("the column is gone")?.blocks,
            Held::Template(t) => &mut t.blocks,
            Held::Task(l) => l,
        })
    }
    let at = |l: &[Block], id: &str| l.iter().position(|b| b.id == id).context("the block is gone");
    match what {
        InnerAct::Write { list: i, id, base, text } => {
            let l = list(h, i)?;
            let k = at(l, &id)?;
            l[k].text = merge_block_text(&l[k].kind, &base, &l[k].text, &text);
        }
        InnerAct::Kind { list: i, id, kind } => {
            ensure!(composite::column_kind_written(&kind), "not a kind that goes inside");
            let l = list(h, i)?;
            let k = at(l, &id)?;
            l[k].checked = (kind == "todo").then_some(false);
            l[k].kind = kind;
        }
        InnerAct::Tick { list: i, id, on } => {
            let l = list(h, i)?;
            let k = at(l, &id)?;
            l[k].checked = Some(on);
        }
        InnerAct::Add { list: i, after, id, kind } => {
            ensure!(composite::column_kind_written(&kind), "not a kind that goes inside");
            let l = list(h, i)?;
            let k = after.and_then(|a| at(l, &a).ok()).map_or(l.len(), |k| k + 1);
            let mut b = inner_block(id, &kind, "");
            b.depth = k.checked_sub(1).map_or(0, |k| l[k].depth);
            l.insert(k, b);
        }
        InnerAct::Drop { list: i, id } => {
            let l = list(h, i)?;
            let k = at(l, &id)?;
            l.remove(k);
            // There is always somewhere to write.
            if l.is_empty() {
                l.push(inner_block(fresh(), "paragraph", ""));
            }
        }
        InnerAct::Label { text } => match h {
            Held::Template(t) => t.label = text.trim().into(),
            _ => bail!("it has no name"),
        },
        InnerAct::AddColumn => match h {
            Held::Columns(c) => ensure!(c.add_column(&mut fresh), "no more columns"),
            _ => bail!("it has no columns"),
        },
        InnerAct::DropColumn { list } => match h {
            Held::Columns(c) => ensure!(c.remove_column(list as usize), "the last columns"),
            _ => bail!("it has no columns"),
        },
    }
    Ok(())
}

/// Copies of `blocks` with ids of their own, as deep as the button is.
fn copies(blocks: &[Block], depth: u32) -> Vec<Block> {
    let base = blocks.first().map_or(0, |b| b.depth);
    blocks
        .iter()
        .map(|b| {
            let mut b = b.clone();
            b.id = folio_cloud_proto::Uuid::new_v4().to_string();
            b.kind = composite::canonical(&b.kind).into();
            b.depth = b.depth.saturating_sub(base) + depth;
            b.extra.remove("syncGroupId");
            b
        })
        .collect()
}

/// Those of `all` called so, if nothing is between them.
fn together<'a>(all: &'a [Block], ids: &[String]) -> Option<&'a [Block]> {
    let a = all.iter().position(|b| ids.contains(&b.id))?;
    let l = all.get(a..a + ids.len())?;
    l.iter().all(|b| ids.contains(&b.id)).then_some(l)
}

/// `new` in the place of `old`, with ids of their own.
fn swap(s: &mut folio_store::Store, page: &str, old: &[Block], new: Vec<Block>) -> Res<()> {
    let mut last = old.last().context("nothing")?.id.clone();
    for mut b in new {
        b.id = folio_cloud_proto::Uuid::new_v4().to_string();
        s.insert_block_between(page, Some(&last), None, &b)?;
        page::refer(s, page, &b)?;
        last = b.id;
    }
    for b in old {
        s.delete_block(page, &b.id)?;
    }
    Ok(())
}

#[uniffi::export]
impl Notebook {
    pub fn inside(&self, page: String, block: String) -> Result<Within> {
        self.read(|s| {
            Ok(match held(&self.said, &block_of(s, &page, &block)?)? {
                Held::Columns(c) => Within {
                    label: None,
                    lists: c.columns.iter().map(|c: &Column| page::rows(&c.blocks, false)).collect(),
                    grows: c.columns.len() < composite::MAX_COLUMNS,
                    shrinks: c.columns.len() > composite::MIN_COLUMNS,
                },
                Held::Template(t) => Within { label: Some(t.shown_label().into()), lists: vec![page::rows(&t.blocks, false)], grows: false, shrinks: false },
                Held::Task(l) => Within { label: None, lists: vec![page::rows(&l, false)], grows: false, shrinks: false },
            })
        })
    }

    /// Whether `blocks` can go side by side in `n` columns: they are together, and are of what a column holds.
    pub fn can_group(&self, page: String, blocks: Vec<String>, n: u32) -> Result<bool> {
        self.read(|s| Ok(together(&s.load_blocks(&page)?, &blocks).is_some_and(|l| composite::group_plan(l, n as usize, &mut fresh).is_some())))
    }

    /// `blocks` in `n` columns, where they were.
    pub fn group(&self, page: String, blocks: Vec<String>, n: u32) -> Result<()> {
        self.change(&page, None, |s| {
            let all = s.load_blocks(&page)?;
            let l = together(&all, &blocks).context("they are not together")?;
            let c = composite::group_plan(l, n as usize, &mut fresh).context("they do not go in columns")?;
            swap(s, &page, l, vec![Block { id: String::new(), kind: COLUMNS.into(), text: c.encode(), depth: l[0].depth, checked: None, extra: Default::default() }])
        })
    }

    /// What the columns had, one after another, where they were.
    pub fn ungroup(&self, page: String, block: String) -> Result<()> {
        self.change(&page, None, |s| {
            let b = block_of(s, &page, &block)?;
            ensure!(b.kind == COLUMNS, "not columns");
            let l = composite::ungroup_blocks(&b.text).context("columns that cannot be read")?;
            swap(s, &page, std::slice::from_ref(&b), l.into_iter().map(|mut x| {
                x.depth += b.depth;
                x
            }).collect())
        })
    }

    pub fn inner_act(&self, page: String, block: String, what: InnerAct) -> Result<()> {
        let key = match &what {
            InnerAct::Write { id, .. } => Some(format!("{block}/{id}")),
            InnerAct::Label { .. } => Some(format!("{block}/label")),
            _ => None,
        };
        self.change(&page, key.as_deref(), |s| {
            let b = block_of(s, &page, &block)?;
            let mut h = held(&self.said, &b)?;
            act(&mut h, what)?;
            let text = match h {
                Held::Columns(c) => c.encode(),
                Held::Template(t) => t.encode(),
                Held::Task(l) => {
                    let text = tb::apply(&b.text, &Edit::DescriptionDoc(l.clone())).context("a task that cannot be read")?;
                    *self.said.lock().unwrap_or_else(|e| e.into_inner()) = Some((block.clone(), l));
                    text
                }
            };
            s.edit_block_text(&page, &block, &b.text, &text)?;
            Ok(())
        })
    }

    /// Puts what the button has, below it.
    pub fn press_template(&self, page: String, block: String) -> Result<()> {
        self.change(&page, None, |s| {
            let all = s.load_blocks(&page)?;
            let i = all.iter().position(|b| b.id == block).context("the button is gone")?;
            let Held::Template(t) = held(&self.said, &all[i])? else { bail!("not a button") };
            // Below what is inside it, too.
            let end = (i + 1..all.len()).find(|&k| all[k].depth <= all[i].depth).unwrap_or(all.len());
            let mut after = all[end - 1].id.clone();
            for b in copies(&t.blocks, all[i].depth) {
                s.insert_block_between(&page, Some(&after), None, &b)?;
                after = b.id;
            }
            Ok(())
        })
    }
}
