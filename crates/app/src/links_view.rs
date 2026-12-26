//! The "Enlaces" tab of the right panel: who links to this page, where it links to, pages that
//! mention its title without linking, and broken links.
//!
//! Reads go through short-lived read connections on the background executor (the link index lives
//! in the notebook, see `folio_store::links`); the only write is the folio_i18n::tr_static!("views-links-link") action, which goes
//! through the writer thread. The index of a notebook that has none is built in slices on the
//! writer thread right after the notebook opens, so opening is never blocked.

use folio_i18n::tr;
use std::collections::HashSet;
use std::path::PathBuf;
use web_time::{Duration, Instant};

use folio_store::{BacklinkGroup, LinkIndexStatus, LinkKind, OutgoingLink, TargetState, UnlinkedMention};
use folio_ui::motion::{Edge, fade_in, replay_id, slide_in};
use folio_ui::prelude::*;
use folio_ui::surfaces::EmptyState;
use folio_ui::tokens;
use gpui::{
    AnyElement, ClickEvent, Context, EventEmitter, FontWeight, IntoElement, ParentElement, Render, SharedString, Styled, Task,
    Window, div, prelude::*, px,
};

use crate::app::{Dest, FolioApp};
use crate::opener::open_reader;
use crate::writer::WriterHandle;

/// The list refreshes this long after the last save (typing in a link block should not reload it per key).
const REFRESH_DEBOUNCE: Duration = Duration::from_millis(700);
/// Rows shown per section before "Mostrar más".
const SECTION_CAP: usize = 25;
const BACKLINK_LIMIT: usize = 500;
const UNLINKED_LIMIT: usize = 40;
/// Block rows indexed per writer job while building a missing index.
const BUILD_CHUNK: i64 = 20_000;

pub enum LinksEvent {
    /// Open a page (optionally at a block), in a new tab when asked.
    Open { page_id: String, block: Option<String>, new_tab: bool },
    /// Scroll the shown page to one of its own blocks.
    ScrollTo(String),
    Notice(String),
    Failed(String),
}

/// Everything the tab shows for one page.
#[derive(Default, Clone)]
pub struct LinksData {
    pub backlinks: Vec<BacklinkGroup>,
    pub outgoing: Vec<OutgoingLink>,
    pub broken: Vec<OutgoingLink>,
    pub unlinked: Vec<UnlinkedMention>,
    pub unlinked_loaded: bool,
    pub status: LinkIndexStatus,
}

impl LinksData {
    /// Live pages that link here (the badge).
    pub fn backlink_pages(&self) -> usize {
        self.backlinks.iter().filter(|g| !g.trashed).count()
    }
    fn is_empty(&self) -> bool {
        self.backlinks.is_empty() && self.outgoing.is_empty() && self.broken.is_empty() && self.unlinked.is_empty()
    }
}

/// Read everything for `page` (background thread).
pub fn load_links(db: &PathBuf, page: &str, with_unlinked: bool) -> Result<LinksData, String> {
    let work = || -> anyhow::Result<LinksData> {
        let s = open_reader(db)?;
        let backlinks = s.backlinks(page, BACKLINK_LIMIT)?;
        let (outgoing, broken): (Vec<_>, Vec<_>) = s.outgoing(page)?.into_iter().partition(|l| l.state == TargetState::Live);
        let unlinked = if with_unlinked { s.unlinked_mentions(page, UNLINKED_LIMIT)? } else { Vec::new() };
        Ok(LinksData { backlinks, outgoing, broken, unlinked, unlinked_loaded: with_unlinked, status: s.link_index_status()? })
    };
    work().map_err(|e| format!("{e:#}"))
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Section {
    Backlinks,
    Outgoing,
    Unlinked,
    Broken,
}

pub struct LinksPanel {
    page_id: Option<String>,
    db: Option<PathBuf>,
    writer: Option<WriterHandle>,
    data: Option<LinksData>,
    error: Option<String>,
    /// The side panel is open (the badge is kept fresh).
    open: bool,
    /// The Enlaces tab is showing (unlinked mentions are only searched then).
    visible: bool,
    generation: u64,
    epoch: usize,
    /// Sections that show all their rows.
    expanded: HashSet<&'static str>,
    /// A save happened at this time; refresh once things are quiet.
    dirty_at: Option<Instant>,
    /// Block ids being linked right now.
    linking: HashSet<String>,
    building: bool,
    task: Option<Task<()>>,
    job_task: Option<Task<()>>,
    build_task: Option<Task<()>>,
}

impl EventEmitter<LinksEvent> for LinksPanel {}

impl LinksPanel {
    pub fn new() -> Self {
        Self {
            page_id: None,
            db: None,
            writer: None,
            data: None,
            error: None,
            open: false,
            visible: false,
            generation: 0,
            epoch: 0,
            expanded: HashSet::new(),
            dirty_at: None,
            linking: HashSet::new(),
            building: false,
            task: None,
            job_task: None,
            build_task: None,
        }
    }

    /// Count for the tab badge: live pages that link to the shown page.
    pub fn badge(&self) -> usize {
        self.data.as_ref().map_or(0, |d| d.backlink_pages())
    }

    /// A notebook was opened (or closed: `None`). Builds the index in the background if it has none.
    pub fn set_context(&mut self, db: Option<PathBuf>, writer: Option<WriterHandle>, cx: &mut Context<Self>) {
        self.db = db;
        self.writer = writer;
        self.data = None;
        self.build_task = None;
        self.building = false;
        self.generation += 1;
        if self.db.is_some() {
            self.ensure_index(cx);
        }
    }

    /// Open (any tab) / closed side panel, and whether its rows show.
    pub fn set_state(&mut self, open: bool, visible: bool, cx: &mut Context<Self>) {
        let visible = visible && open;
        let was_visible = self.visible;
        if self.open == open && self.visible == visible {
            return;
        }
        self.open = open;
        self.visible = visible;
        if self.visible && !was_visible {
            self.epoch += 1;
        }
        // Becoming visible needs the unlinked mentions too.
        let need = open && (self.data.is_none() || (self.visible && self.data.as_ref().is_some_and(|d| !d.unlinked_loaded)));
        if need {
            self.refresh(cx);
        }
        cx.notify();
    }

    /// Show the links of `page` (None: no page).
    pub fn show_page(&mut self, page: Option<String>, cx: &mut Context<Self>) {
        if self.page_id == page {
            return;
        }
        self.page_id = page;
        self.data = None;
        self.error = None;
        self.expanded.clear();
        self.dirty_at = None;
        self.epoch += 1;
        self.generation += 1;
        self.refresh(cx);
        cx.notify();
    }

    /// Something was saved: refresh after the debounce.
    pub fn mark_dirty(&mut self) {
        if self.open && self.page_id.is_some() {
            self.dirty_at = Some(Instant::now());
        }
    }

    /// Runs every 120 ms from the app tick.
    pub fn tick(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = self.dirty_at
            && t.elapsed() >= REFRESH_DEBOUNCE
        {
            self.dirty_at = None;
            self.refresh(cx);
        }
    }

    /// Re-read the links of the current page (the old list stays up until the new one arrives).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.dirty_at = None;
        if !self.open {
            return;
        }
        let (Some(db), Some(page)) = (self.db.clone(), self.page_id.clone()) else { return };
        self.generation += 1;
        let generation = self.generation;
        let with_unlinked = self.visible;
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { load_links(&db, &page, with_unlinked) }).await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                match r {
                    Ok(mut d) => {
                        // Keep the unlinked mentions we already have when this read skipped them.
                        if !d.unlinked_loaded && let Some(old) = &this.data {
                            d.unlinked = old.unlinked.clone();
                            d.unlinked_loaded = old.unlinked_loaded;
                        }
                        this.error = None;
                        this.data = Some(d);
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Build the link index if the notebook has none: one short writer job per slice, so edits
    /// are never kept waiting behind it.
    fn ensure_index(&mut self, cx: &mut Context<Self>) {
        let (Some(db), Some(writer)) = (self.db.clone(), self.writer.clone()) else { return };
        self.building = true;
        self.build_task = Some(cx.spawn(async move |this, cx| {
            let w = writer.clone();
            let built = cx
                .background_spawn(async move { open_reader(&db).and_then(|s| s.link_index_status()).map(|s| s.built && s.dirty == 0) })
                .await;
            if matches!(built, Ok(true)) {
                this.update(cx, |this, cx| {
                    this.building = false;
                    cx.notify();
                })
                .ok();
                return;
            }
            let mut after = 0i64;
            loop {
                let rx = w.run_job("links-build", move |s| s.links_build_step(after, BUILD_CHUNK));
                let step = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(120)) }).await;
                match step {
                    Ok(Ok(Some(next))) => after = next,
                    _ => break,
                }
            }
            this.update(cx, |this, cx| {
                this.building = false;
                this.refresh(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// folio_i18n::tr_static!("views-links-link"): turn the first free mention of this page's title in `block` into a link.
    fn link_mention(&mut self, block_id: String, source_title: String, cx: &mut Context<Self>) {
        let (Some(w), Some(target)) = (self.writer.clone(), self.page_id.clone()) else { return };
        if !self.linking.insert(block_id.clone()) {
            return;
        }
        let (b, t) = (block_id.clone(), target.clone());
        let rx = w.run_job("link-mention", move |s| s.link_unlinked_mention(&b, &t));
        self.job_task = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(30)) }).await;
            this.update(cx, |this, cx| {
                this.linking.remove(&block_id);
                match r {
                    Ok(Ok(true)) => cx.emit(LinksEvent::Notice(tr!("views-links-created", title = source_title.as_str()))),
                    Ok(Ok(false)) => cx.emit(LinksEvent::Notice(folio_i18n::tr!("views-links-nothing").into())),
                    Ok(Err(e)) => cx.emit(LinksEvent::Failed(tr!("views-links-err-create", error = e.to_string()))),
                    Err(_) => cx.emit(LinksEvent::Failed(folio_i18n::tr!("views-links-err-create-timeout").into())),
                }
                this.refresh(cx);
            })
            .ok();
        }));
        cx.notify();
    }

    fn open_page(&mut self, page_id: &str, block: Option<String>, ev: &ClickEvent, cx: &mut Context<Self>) {
        let new_tab = ev.modifiers().control || ev.modifiers().platform || ev.is_middle_click();
        cx.emit(LinksEvent::Open { page_id: page_id.to_string(), block, new_tab });
    }

    // ---------------------------------------------------------------- rendering

    fn header(&self, id: &'static str, label: &str, count: impl ToString, t: &folio_ui::Tokens) -> AnyElement {
        div()
            .id(id)
            .w_full()
            .flex()
            .items_center()
            .gap(t.space_2)
            .pb(t.space_1)
            .child(
                div()
                    .text_size(t.text_caption)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_muted)
                    .child(SharedString::from(label.to_uppercase())),
            )
            .child(Counter::new(count).animated("links-count"))
            .into_any_element()
    }

    fn title_line(&self, emoji: &Option<String>, title: &str, muted: bool, t: &folio_ui::Tokens) -> AnyElement {
        let color = if muted { t.text_faint } else { t.text_strong };
        let lead: AnyElement = match emoji.as_deref().filter(|e| !e.trim().is_empty()) {
            Some(e) => div().flex_none().text_size(t.text_sm).child(folio_ui::Glyph::new(e.to_string()).size(t.icon_sm)).into_any_element(),
            None => Icon::new(IconName::FileText).size(t.icon_sm).color(t.text_faint).into_any_element(),
        };
        let shown = if title.trim().is_empty() { folio_i18n::tr_static!("common-untitled") } else { title.trim() };
        div()
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .min_w_0()
            .child(lead)
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(t.text_sm)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color)
                    .child(SharedString::from(shown.to_string())),
            )
            .into_any_element()
    }

    fn snippet_line(&self, text: &str, muted: bool, t: &folio_ui::Tokens) -> Option<AnyElement> {
        if text.is_empty() {
            return None;
        }
        Some(
            div()
                .pl(t.space_4 + t.space_0_5)
                .text_size(t.text_xs)
                .line_height(gpui::relative(t.line_normal))
                .text_color(if muted { t.text_faint } else { t.text_muted })
                .line_clamp(2)
                .child(SharedString::from(text.to_string()))
                .into_any_element(),
        )
    }

    /// A clickable block of rows: hover fill, a trailing arrow that appears on hover, ctrl / middle click.
    fn row(
        &self,
        id: SharedString,
        t: &folio_ui::Tokens,
        body: Vec<AnyElement>,
        on_click: impl Fn(&mut Self, &ClickEvent, &mut Context<Self>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hv = t.surface_hover;
        let group: SharedString = format!("{id}-g").into();
        let aux = on_click.clone();
        div()
            .id(id)
            .group(group.clone())
            .w_full()
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .px(t.space_2)
            .py(t.space_1_5)
            .rounded(t.radius_sm)
            .cursor_pointer()
            .hover(move |s| s.bg(hv))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| on_click(this, ev, cx)))
            .on_aux_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.is_middle_click() {
                    aux(this, ev, cx);
                }
            }))
            .child(div().min_w_0().flex_1().flex().flex_col().gap(t.space_0_5).children(body))
            .child(
                div()
                    .flex_none()
                    .opacity(folio_ui::touch::faint())
                    .group_hover(group, |s| s.opacity(1.))
                    .child(Icon::new(IconName::ArrowUpRight).size(t.icon_sm).color(t.text_faint)),
            )
            .into_any_element()
    }

    fn more_button(&self, section: &'static str, hidden: usize, cx: &mut Context<Self>) -> AnyElement {
        Button::new(SharedString::from(format!("links-more-{section}")), tr!("views-links-more", count = hidden))
            .ghost()
            .sm()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.expanded.insert(section);
                cx.notify();
            }))
            .into_any_element()
    }

    fn section(&self, id: &'static str, header: AnyElement, rows: Vec<AnyElement>, hidden: usize, idx: usize, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().w_full().flex().flex_col().gap(t.space_0_5).child(header).children(rows);
        if hidden > 0 {
            col = col.child(div().pt(t.space_1).child(self.more_button(id, hidden, cx)));
        }
        slide_in(col, replay_id(format!("links-sec-{id}"), self.epoch * 8 + idx), t, Edge::Top, px(6.), t.motion_base).into_any_element()
    }

    fn backlinks_section(&self, d: &LinksData, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if d.backlinks.is_empty() {
            return None;
        }
        let all = self.expanded.contains("backlinks");
        let shown = if all { d.backlinks.len() } else { SECTION_CAP.min(d.backlinks.len()) };
        let mut rows = Vec::new();
        for (gi, g) in d.backlinks.iter().take(shown).enumerate() {
            let pid = g.page_id.clone();
            // One row per link: the first carries the page title, the rest only their snippet.
            for (li, l) in g.links.iter().enumerate() {
                let mut body: Vec<AnyElement> = Vec::new();
                if li == 0 {
                    body.push(title_row_data(g, t, self));
                } else {
                    body.push(div().h(t.space_0_5).into_any_element());
                }
                let snippet = if l.snippet.is_empty() { child_label(l.kind).to_string() } else { l.snippet.clone() };
                body.extend(self.snippet_line(&snippet, g.trashed, t));
                let (p, b) = (pid.clone(), Some(l.block_id.clone()));
                rows.push(self.row(
                    SharedString::from(format!("links-bl-{gi}-{li}")),
                    t,
                    body,
                    move |this, ev, cx| this.open_page(&p, b.clone(), ev, cx),
                    cx,
                ));
            }
        }
        let hidden = d.backlinks.len() - shown;
        let header = self.header("links-h-backlinks", folio_i18n::tr_static!("views-links-h-backlinks"), d.backlinks.len(), t);
        Some(self.section("backlinks", header, rows, hidden, 0, t, cx))
    }

    fn outgoing_section(&self, d: &LinksData, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if d.outgoing.is_empty() {
            return None;
        }
        let all = self.expanded.contains("outgoing");
        let shown = if all { d.outgoing.len() } else { SECTION_CAP.min(d.outgoing.len()) };
        let mut rows = Vec::new();
        for (i, l) in d.outgoing.iter().take(shown).enumerate() {
            let mut body = vec![self.title_line(&l.emoji, l.title.as_deref().unwrap_or(""), false, t)];
            let snippet = if l.snippet.is_empty() { child_label(l.kind).to_string() } else { l.snippet.clone() };
            body.extend(self.snippet_line(&snippet, false, t));
            let target = l.target.clone();
            rows.push(self.row(SharedString::from(format!("links-out-{i}")), t, body, move |this, ev, cx| this.open_page(&target, None, ev, cx), cx));
        }
        let header = self.header("links-h-outgoing", folio_i18n::tr_static!("views-links-h-outgoing"), d.outgoing.len(), t);
        Some(self.section("outgoing", header, rows, d.outgoing.len() - shown, 1, t, cx))
    }

    fn unlinked_section(&self, d: &LinksData, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if d.unlinked.is_empty() {
            return None;
        }
        let all = self.expanded.contains("unlinked");
        let shown = if all { d.unlinked.len() } else { SECTION_CAP.min(d.unlinked.len()) };
        let mut rows = Vec::new();
        for (i, m) in d.unlinked.iter().take(shown).enumerate() {
            let mut body = vec![self.title_line(&m.emoji, &m.title, false, t)];
            body.extend(self.snippet_line(&m.snippet, false, t));
            let (p, b) = (m.page_id.clone(), Some(m.block_id.clone()));
            let click = self.row(SharedString::from(format!("links-un-{i}")), t, body, move |this, ev, cx| this.open_page(&p, b.clone(), ev, cx), cx);
            let busy = self.linking.contains(&m.block_id);
            let (bid, btitle) = (m.block_id.clone(), m.title.clone());
            let action = Button::new(SharedString::from(format!("links-link-{i}")), if busy { folio_i18n::tr_static!("views-links-linking") } else { folio_i18n::tr_static!("views-links-link") })
                .ghost()
                .sm()
                .icon(IconName::Link)
                .disabled(busy)
                .on_click(cx.listener(move |this, _, _, cx| this.link_mention(bid.clone(), btitle.clone(), cx)));
            // (a canvas or a table: its text is JSON, a link cannot be written into it here)
            let action = m.linkable.then(|| div().flex_none().child(action));
            rows.push(div().w_full().flex().items_center().gap(t.space_1).child(div().min_w_0().flex_1().child(click)).children(action).into_any_element());
        }
        let count = if d.unlinked.len() >= UNLINKED_LIMIT { format!("{}+", d.unlinked.len()) } else { d.unlinked.len().to_string() };
        let header = self.header("links-h-unlinked", folio_i18n::tr_static!("views-links-h-unlinked"), count, t);
        Some(self.section("unlinked", header, rows, d.unlinked.len() - shown, 2, t, cx))
    }

    fn broken_section(&self, d: &LinksData, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if d.broken.is_empty() {
            return None;
        }
        let all = self.expanded.contains("broken");
        let shown = if all { d.broken.len() } else { SECTION_CAP.min(d.broken.len()) };
        let mut rows = Vec::new();
        for (i, l) in d.broken.iter().take(shown).enumerate() {
            let what = match l.state {
                TargetState::Trashed => tr!("views-links-trashed", title = l.title.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(folio_i18n::tr_static!("common-untitled"))),
                _ => folio_i18n::tr!("views-links-gone").to_string(),
            };
            let head = div()
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .child(Icon::new(IconName::TriangleAlert).size(t.icon_sm).color(t.warning))
                .child(div().min_w_0().flex_1().text_size(t.text_sm).text_color(t.text_strong).child(SharedString::from(what)))
                .into_any_element();
            let mut body = vec![head];
            body.extend(self.snippet_line(&l.snippet, false, t));
            let block = l.block_id.clone();
            rows.push(self.row(
                SharedString::from(format!("links-br-{i}")),
                t,
                body,
                move |_, _, cx| cx.emit(LinksEvent::ScrollTo(block.clone())),
                cx,
            ));
        }
        let header = self.header("links-h-broken", folio_i18n::tr_static!("views-links-h-broken"), d.broken.len(), t);
        Some(self.section("broken", header, rows, d.broken.len() - shown, 3, t, cx))
    }
}

fn child_label(k: LinkKind) -> &'static str {
    match k {
        LinkKind::Child => folio_i18n::tr_static!("views-links-subpage-block"),
        _ => "",
    }
}

fn title_row_data(g: &BacklinkGroup, t: &folio_ui::Tokens, p: &LinksPanel) -> AnyElement {
    let mut line = div()
        .flex()
        .items_center()
        .gap(t.space_1_5)
        .child(div().min_w_0().flex_1().child(p.title_line(&g.emoji, &g.title, g.trashed, t)));
    if g.trashed {
        line = line.child(div().flex_none().text_size(t.text_caption).text_color(t.text_faint).child(folio_i18n::tr_static!("views-links-in-trash")));
    } else if g.links.len() > 1 {
        line = line.child(div().flex_none().text_size(t.text_caption).text_color(t.text_faint).child(tr!("views-links-n-links", count = g.links.len())));
    }
    line.into_any_element()
}

impl Render for LinksPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let mut col = div().w_full().flex().flex_col().gap(t.space_4);
        if self.page_id.is_none() {
            return col
                .child(div().text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("views-links-open-hint")))
                .into_any_element();
        }
        if let Some(e) = &self.error {
            return col
                .child(div().text_size(t.text_sm).text_color(t.danger_text).child(tr!("views-links-err-read", error = e.to_string())))
                .into_any_element();
        }
        let Some(d) = self.data.clone() else {
            return col
                .child(div().text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("views-links-loading")))
                .into_any_element();
        };
        if self.building || !d.status.built {
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.text_faint).spin(true))
                    .child(folio_i18n::tr_static!("views-links-indexing")),
            );
        }
        if d.is_empty() {
            let empty = div().text_size(t.text_sm).line_height(gpui::relative(t.line_relaxed)).text_color(t.text_faint).child(folio_i18n::tr_static!("views-links-empty-desc"));
            return col.child(fade_in(empty, replay_id("links-empty", self.epoch), &t)).into_any_element();
        }
        for s in [
            self.backlinks_section(&d, &t, cx),
            self.outgoing_section(&d, &t, cx),
            self.unlinked_section(&d, &t, cx),
            self.broken_section(&d, &t, cx),
        ]
        .into_iter()
        .flatten()
        {
            col = col.child(s);
        }
        col.into_any_element()
    }
}

// ------------------------------------------------------------------------- app glue

impl FolioApp {
    /// «Enlaces», folded at the foot of «Esquema»: its name and how many pages link here, and under it the lists.
    pub(crate) fn render_links_foot(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let open = self.settings.links_open;
        let count = self.links.read(cx).badge();
        let chevron = folio_ui::motion::tween_bool(Icon::new(IconName::ChevronRight).size(t.icon_sm).color(t.text_faint), "links-foot-chevron", t, open, t.motion_base, 0., |i, v| i.rotate(0.25 * v));
        let head = folio_ui::tap("links-foot")
            .w_full()
            .flex()
            .items_center()
            .gap(t.space_2)
            .h(t.control_lg)
            .px(t.space_2)
            .rounded(t.radius_md)
            .text_color(t.text_secondary)
            .child(Icon::new(IconName::Link).size(t.icon_md).color(t.text_muted))
            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(folio_i18n::tr_static!("shell-chrome-links")))
            .children((count > 0).then(|| Counter::new(count).animated("links-foot-count")))
            .child(chevron)
            .on_click(cx.listener(|this, _, _, cx| this.links_fold(!this.settings.links_open, cx)));
        // Its own scroll, so that a page with many does not push the outline out.
        let body = open.then(|| {
            let list = div().id("links-foot-list").w_full().max_h(px(340.)).overflow_y_scroll().flex().flex_col().px(t.space_2).pt(t.space_2).child(div().flex_none().w_full().child(self.links.clone()));
            folio_ui::motion::slide_in(list, "links-foot-in", t, folio_ui::motion::Edge::Bottom, t.space_2, t.motion_base)
        });
        div().w_full().flex().flex_col().border_t_1().border_color(t.border_subtle).pt(t.space_2).child(head).children(body).into_any_element()
    }

    fn links_fold(&mut self, open: bool, cx: &mut Context<Self>) {
        self.settings.links_open = open;
        cx.set_global(crate::prefs::PrefsGlobal(self.settings.clone()));
        if let Some(dir) = &self.settings_dir
            && let Err(e) = self.settings.save(dir)
        {
            crate::diag::error("settings: could not save the settings", &[("error", crate::diag::err(&e))]);
        }
        self.links_tick(cx);
        cx.notify();
    }

    /// Runs from the 120 ms tick: tells the panel whether it is open / showing, and refreshes it after saves.
    pub(crate) fn links_tick(&mut self, cx: &mut Context<Self>) {
        let open = self.panel.is_open();
        let visible = self.panel_tab == 0 && self.page_chrome() && self.settings.links_open;
        self.links.update(cx, |l, cx| {
            l.set_state(open, visible, cx);
            l.tick(cx);
        });
    }

    pub(crate) fn on_links_event(&mut self, ev: &LinksEvent, cx: &mut Context<Self>) {
        match ev {
            LinksEvent::Open { page_id, block, new_tab } => {
                let dest = if *new_tab { Dest::NewTab } else { Dest::Current };
                self.go_to(page_id, dest, block.clone(), false, cx);
            }
            LinksEvent::ScrollTo(id) => {
                let id = id.clone();
                self.page.update(cx, |p, cx| {
                    p.scroll_to_block_id(&id);
                    cx.notify();
                });
            }
            LinksEvent::Notice(m) => self.toast_info(m.clone(), cx),
            LinksEvent::Failed(m) => self.toast_error(m.clone(), cx),
        }
    }
}
