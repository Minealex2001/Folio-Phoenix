//! Root view: sidebar + page pane + status line, and all background loading.
//!
//! Everything touching the disk runs on the background executor and is
//! read-only: the app never writes to a vault.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    Context, Entity, IntoElement, Render, SharedString, Task, UniformListScrollHandle, Window,
    canvas, div, prelude::*, px,
};
use folio_core::{PageTreeEntry, Vault};

use crate::model::{DocBlock, prepare_blocks};
use crate::page::{PageEvent, PageState, PageView};
use crate::perf::Perf;
use crate::stress::stress_blocks;
use crate::theme::Theme;

pub enum Source {
    Stress(usize),
    Repo(PathBuf),
    Discover { vault_name: Option<String> },
}

pub struct Startup {
    pub source: Source,
    pub open_largest: bool,
}

pub struct SidebarRow {
    pub id: String,
    pub title: SharedString,
    pub emoji: Option<SharedString>,
    pub depth: u32,
}

pub struct FolioApp {
    pub(crate) page: Entity<PageView>,
    vault: Option<Vault>,
    pub(crate) vault_name: SharedString,
    pub(crate) rows: Vec<SidebarRow>,
    pub(crate) selected: Option<usize>,
    pub(crate) sidebar_scroll: UniformListScrollHandle,
    pub(crate) sidebar_message: Option<(SharedString, bool)>,
    perf: Rc<RefCell<Perf>>,
    open_largest: bool,
    _startup_task: Option<Task<()>>,
    load_task: Option<Task<()>>,
}

/// Run vault code, turning both errors and panics into a displayable message.
fn guarded<T>(f: impl FnOnce() -> anyhow::Result<T>) -> Result<T, String> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(format!("{e:#}")),
        Err(panic) => {
            let msg = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "unknown panic".into());
            Err(format!("internal error: {msg}"))
        }
    }
}

struct OpenedVault {
    vault: Vault,
    name: String,
    tree: Vec<PageTreeEntry>,
    elapsed: Duration,
}

fn open_vault(source: Source) -> Result<OpenedVault, String> {
    let t0 = Instant::now();
    let name_of = |v: &Vault, repo: &Path| -> String {
        v.display_name().unwrap_or_else(|| {
            repo.parent()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Vault".into())
        })
    };
    match source {
        Source::Stress(_) => Err("stress mode has no vault".into()),
        Source::Repo(repo) => guarded(|| {
            let vault = Vault::open(&repo)?;
            let tree = vault.page_tree()?;
            let name = name_of(&vault, &repo);
            Ok(OpenedVault {
                vault,
                name,
                tree,
                elapsed: t0.elapsed(),
            })
        }),
        Source::Discover { vault_name } => guarded(|| {
            let dir = folio_core::default_vaults_dir()
                .ok_or_else(|| anyhow::anyhow!("No Folio vaults directory found"))?;
            let repos = folio_core::discover_vaults(&dir);
            if repos.is_empty() {
                anyhow::bail!("No vaults found in the Folio vaults directory");
            }
            let mut best: Option<(Vault, String, Vec<PageTreeEntry>)> = None;
            for repo in repos {
                let Ok(vault) = Vault::open(&repo) else {
                    continue;
                };
                let name = name_of(&vault, &repo);
                if let Some(wanted) = &vault_name {
                    if name.eq_ignore_ascii_case(wanted) {
                        let tree = vault.page_tree()?;
                        best = Some((vault, name, tree));
                        break;
                    }
                    continue;
                }
                let Ok(tree) = vault.page_tree() else {
                    continue;
                };
                if best.as_ref().is_none_or(|(_, _, t)| tree.len() > t.len()) {
                    best = Some((vault, name, tree));
                }
            }
            let (vault, name, tree) = best.ok_or_else(|| match &vault_name {
                Some(n) => anyhow::anyhow!("No vault named \"{n}\" found"),
                None => anyhow::anyhow!("No readable vault found"),
            })?;
            Ok(OpenedVault {
                vault,
                name,
                tree,
                elapsed: t0.elapsed(),
            })
        }),
    }
}

/// Index of the page whose blocks.jsonl has the most lines (read-only scan).
fn largest_page(repo: &Path, ids: &[String]) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None;
    for (i, id) in ids.iter().enumerate() {
        let Some(prefix) = id.get(..2) else { continue };
        let path = repo.join("pages").join(prefix).join(id).join("blocks.jsonl");
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let lines = bytes.iter().filter(|&&b| b == b'\n').count();
        if best.is_none_or(|(_, n)| lines > n) {
            best = Some((i, lines));
        }
    }
    best.map(|(i, _)| i)
}

impl FolioApp {
    pub fn new(startup: Startup, perf: Rc<RefCell<Perf>>, cx: &mut Context<Self>) -> Self {
        let page = cx.new(|cx| PageView::new(perf.clone(), cx));
        // The status line shows the modified-block count.
        cx.subscribe(&page, |_, _, _: &PageEvent, cx| cx.notify())
            .detach();
        let mut this = Self {
            page,
            vault: None,
            vault_name: SharedString::default(),
            rows: Vec::new(),
            selected: None,
            sidebar_scroll: UniformListScrollHandle::new(),
            sidebar_message: None,
            perf,
            open_largest: startup.open_largest,
            _startup_task: None,
            load_task: None,
        };
        match startup.source {
            Source::Stress(n) => this.start_stress(n, cx),
            source => this.start_vault(source, cx),
        }
        this
    }

    fn start_stress(&mut self, n: usize, cx: &mut Context<Self>) {
        self.vault_name = "Stress test".into();
        self.rows = vec![SidebarRow {
            id: String::new(),
            title: format!("Synthetic page · {n} blocks").into(),
            emoji: Some("🧪".into()),
            depth: 0,
        }];
        self.selected = Some(0);
        let title: SharedString = format!("Stress test — {n} blocks").into();
        self.page.update(cx, |p, cx| {
            p.set_loading(title, Some("🧪".into()), Some("stress".into()), cx)
        });
        let page = self.page.clone();
        self.load_task = Some(cx.spawn(async move |_, cx| {
            let t0 = Instant::now();
            let blocks = cx
                .background_spawn(async move { prepare_blocks(stress_blocks(n)) })
                .await;
            let elapsed = t0.elapsed();
            page.update(cx, |p, cx| p.set_blocks(blocks, elapsed, cx));
        }));
    }

    fn start_vault(&mut self, source: Source, cx: &mut Context<Self>) {
        self.sidebar_message = Some(("Opening vault…".into(), false));
        self.page
            .update(cx, |p, cx| p.set_empty("Opening vault…", cx));
        self._startup_task = Some(cx.spawn(async move |this, cx| {
            let opened = cx.background_spawn(async move { open_vault(source) }).await;
            this.update(cx, |this, cx| this.vault_opened(opened, cx)).ok();
        }));
    }

    fn vault_opened(&mut self, opened: Result<OpenedVault, String>, cx: &mut Context<Self>) {
        match opened {
            Err(e) => {
                eprintln!("[folio] could not open vault: {e}");
                self.sidebar_message = Some((e.clone().into(), true));
                self.page.update(cx, |p, cx| p.set_error(e, cx));
            }
            Ok(v) => {
                eprintln!(
                    "[folio] vault opened: {} pages, tree loaded in {:.1} ms",
                    v.tree.len(),
                    v.elapsed.as_secs_f64() * 1000.
                );
                self.vault_name = v.name.into();
                self.rows = v
                    .tree
                    .into_iter()
                    .map(|e| SidebarRow {
                        id: e.meta.id,
                        title: if e.meta.title.trim().is_empty() {
                            "Untitled".into()
                        } else {
                            e.meta.title.into()
                        },
                        emoji: e
                            .meta
                            .emoji
                            .filter(|s| !s.trim().is_empty())
                            .map(Into::into),
                        depth: e.depth,
                    })
                    .collect();
                self.sidebar_message = if self.rows.is_empty() {
                    Some(("This vault has no pages".into(), false))
                } else {
                    None
                };
                self.vault = Some(v.vault);
                self.page
                    .update(cx, |p, cx| p.set_empty("Select a page", cx));
                if self.open_largest {
                    self.find_and_open_largest(cx);
                }
            }
        }
        cx.notify();
    }

    fn find_and_open_largest(&mut self, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let ids: Vec<String> = self.rows.iter().map(|r| r.id.clone()).collect();
        self.page
            .update(cx, |p, cx| p.set_empty("Finding the largest page…", cx));
        self._startup_task = Some(cx.spawn(async move |this, cx| {
            let t0 = Instant::now();
            let found = cx
                .background_spawn(async move { largest_page(vault.repo_dir(), &ids) })
                .await;
            eprintln!(
                "[folio] largest-page scan took {:.1} ms",
                t0.elapsed().as_secs_f64() * 1000.
            );
            this.update(cx, |this, cx| match found {
                Some(ix) => {
                    this.sidebar_scroll
                        .scroll_to_item(ix, gpui::ScrollStrategy::Center);
                    this.open_page(ix, cx);
                }
                None => this
                    .page
                    .update(cx, |p, cx| p.set_empty("No page has blocks", cx)),
            })
            .ok();
        }));
    }

    pub fn open_page(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let Some(row) = self.rows.get(ix) else {
            return;
        };
        self.selected = Some(ix);
        let id = row.id.clone();
        let (title, emoji) = (row.title.clone(), row.emoji.clone());
        let page_id = id.clone();
        self.page
            .update(cx, |p, cx| p.set_loading(title, emoji, Some(page_id), cx));
        let page = self.page.clone();
        // Replacing the task drops (cancels) any load still in flight.
        self.load_task = Some(cx.spawn(async move |_, cx| {
            let t0 = Instant::now();
            let result: Result<Vec<DocBlock>, String> = cx
                .background_spawn(async move {
                    guarded(|| vault.load_blocks(&id)).and_then(|blocks| {
                        catch_unwind(AssertUnwindSafe(|| prepare_blocks(blocks)))
                            .map_err(|_| "internal error while preparing blocks".to_string())
                    })
                })
                .await;
            let elapsed = t0.elapsed();
            page.update(cx, |p, cx| match result {
                Ok(blocks) => p.set_blocks(blocks, elapsed, cx),
                Err(e) => p.set_error(format!("Could not load this page: {e}"), cx),
            });
        }));
        cx.notify();
    }

    fn render_status(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let page = self.page.read(cx);
        let mut parts: Vec<String> = Vec::new();
        if matches!(page.state, PageState::Ready) {
            let n = page.block_count();
            let shown = page.visible_count();
            if shown == n {
                parts.push(format!("{n} blocks"));
            } else {
                parts.push(format!("{n} blocks ({shown} shown)"));
            }
            if let Some(t) = &page.timings {
                parts.push(format!("load {:.0} ms", t.load.as_secs_f64() * 1000.));
                if let Some(ff) = t.first_frame {
                    parts.push(format!("first frame {:.0} ms", ff.as_secs_f64() * 1000.));
                }
            }
        }
        if matches!(page.state, PageState::Ready) {
            let dirty = page.dirty_count();
            if dirty > 0 {
                parts.push(format!("{dirty} modified (unsaved)"));
            }
        }
        if let Some(s) = self.perf.borrow().stats().filter(|s| s.scrolling) {
            parts.push(format!(
                "{:.0} fps · frame cpu {:.1} ms avg / {:.1} max",
                s.fps, s.avg_cpu_ms, s.max_cpu_ms
            ));
        }
        div()
            .h(px(26.))
            .flex_shrink_0()
            .px(px(14.))
            .flex()
            .items_center()
            .justify_end()
            .border_t_1()
            .border_color(theme.border)
            .text_size(theme.small_size)
            .text_color(theme.text_faint)
            .child(parts.join("  ·  "))
    }
}

impl Render for FolioApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.perf.borrow_mut().begin_frame();
        let theme = cx.global::<Theme>();
        let perf = self.perf.clone();
        div()
            .size_full()
            .relative()
            .flex()
            .flex_row()
            .bg(theme.bg)
            .text_color(theme.text)
            .font_family(theme.sans.clone())
            .text_size(theme.body_size)
            .line_height(theme.body_line_height())
            .child(self.render_sidebar(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.page.clone())
                    .child(self.render_status(cx)),
            )
            // Painted last: marks the end of the frame's CPU work.
            .child(
                canvas(|_, _, _| (), move |_, _, _, _| perf.borrow_mut().end_frame())
                    .absolute()
                    .size_0(),
            )
    }
}
