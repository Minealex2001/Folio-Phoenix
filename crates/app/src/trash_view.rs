//! The "Papelera" screen: trashed pages with when they were trashed and how long they have
//! left, search, restore, delete for good, empty the trash.
//!
//! The list is read on the background executor; every change goes through the writer thread.

use std::path::PathBuf;
use web_time::Duration;

use folio_store::{TrashRestore, TrashedPage};
use folio_ui::motion::{Edge, Presence, fade_in, leave, replay_id};
use folio_ui::prelude::*;
use folio_ui::tokens;
use gpui::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, FontWeight, IntoElement, KeyDownEvent, ParentElement, Render,
    SharedString, Styled, Subscription, Task, Window, div, prelude::*, px,
};

use crate::editor::{EditorEvent, TextEditor};
use crate::history_model::{local_offset_ms, moment_label};
use crate::opener::open_reader;
use crate::writer::WriterHandle;

/// Pages stay in the trash this many days.
pub const RETENTION_DAYS: i64 = 30;
const DAY_MS: i64 = 86_400_000;

/// Whole days left before the automatic purge (rounded up; 0 = today). `None`: never purged.
pub fn days_left(trashed_at_ms: Option<i64>, now_ms: i64, retention_days: i64) -> Option<i64> {
    let t = trashed_at_ms?;
    let remaining = t + retention_days * DAY_MS - now_ms;
    Some(if remaining <= 0 { 0 } else { (remaining + DAY_MS - 1) / DAY_MS })
}

/// "se borra hoy", "se borra mañana", "se borra en 12 días", "no caduca".
pub fn days_left_label(days: Option<i64>) -> String {
    match days {
        None => folio_i18n::tr!("data-notebooks-trash-never"),
        Some(0) => folio_i18n::tr!("data-notebooks-trash-today"),
        Some(1) => folio_i18n::tr!("data-notebooks-trash-tomorrow"),
        Some(n) => folio_i18n::tr!("data-notebooks-trash-in-days", count = n),
    }
}

/// "2 subpáginas", "1 subpágina", "" for none.
pub fn children_label(n: usize) -> String {
    match n {
        0 => String::new(),
        n => folio_i18n::tr!("data-notebooks-trash-subpages", count = n as i64),
    }
}

/// Case-insensitive title filter (an empty title counts as "Sin título").
pub fn matches_query(title: &str, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    if title.trim().is_empty() {
        // An untitled page is found by the word in either language.
        let (cur, en) = (folio_i18n::tr!("common-untitled").to_lowercase(), folio_i18n::tr_in(folio_i18n::Lang::En, "common-untitled", None).to_lowercase());
        return "sin título".contains(&q) || cur.contains(&q) || en.contains(&q);
    }
    title.to_lowercase().contains(&q)
}

/// Where a restored page went, for the toast.
pub fn restore_message(title: &str, r: &TrashRestore) -> String {
    let untitled = folio_i18n::tr!("common-untitled");
    let title = if title.trim().is_empty() { untitled.as_str() } else { title };
    match (&r.parent_title, r.to_root) {
        (Some(p), _) => folio_i18n::tr!("data-notebooks-trash-restored-in", title = title, parent = if p.trim().is_empty() { untitled.as_str() } else { p.as_str() }),
        (None, true) => folio_i18n::tr!("data-notebooks-trash-restored-root-gone", title = title),
        (None, false) => folio_i18n::tr!("data-notebooks-trash-restored-root", title = title),
    }
}

pub enum TrashEvent {
    /// A page came back (the app reloads the tree and shows where it went).
    Restored { title: String, restore: TrashRestore },
    /// The trash content changed (count for the sidebar).
    Count(usize),
    Notice(String),
    Failed(String),
}

enum Confirm {
    One(String, String),
    Empty(usize),
}

struct Item {
    page: TrashedPage,
    presence: Presence,
}

pub struct TrashView {
    db: PathBuf,
    writer: WriterHandle,
    items: Vec<Item>,
    loaded: bool,
    error: Option<String>,
    search: Entity<TextEditor>,
    confirm: Option<Confirm>,
    confirm_presence: Presence,
    focus: FocusHandle,
    busy: bool,
    epoch: usize,
    task: Option<Task<()>>,
    job: Option<Task<()>>,
    _sub: Subscription,
}

impl EventEmitter<TrashEvent> for TrashView {}

fn off(t: i64) -> i64 {
    local_offset_ms(t)
}

fn now_ms() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl TrashView {
    pub fn new(db: PathBuf, writer: WriterHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            let mut e = TextEditor::new(window, cx);
            e.set_placeholder(&folio_i18n::tr!("data-notebooks-trash-search"));
            e
        });
        search.update(cx, |e, cx| e.load(String::new(), 0..0, window, cx));
        let sub = cx.subscribe_in(&search, window, |_, _, ev: &EditorEvent, _, cx| {
            if matches!(ev, EditorEvent::Edited { .. }) {
                cx.notify();
            }
        });
        let mut this = Self {
            db,
            writer,
            items: Vec::new(),
            loaded: false,
            error: None,
            search,
            confirm: None,
            confirm_presence: Presence::new(false),
            focus: cx.focus_handle(),
            busy: false,
            epoch: 0,
            task: None,
            job: None,
            _sub: sub,
        };
        this.reload(cx);
        this
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let db = self.db.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(async move { open_reader(&db).and_then(|s| s.list_trashed_pages()).map_err(|e| format!("{e:#}")) })
                .await;
            this.update(cx, |this, cx| {
                this.loaded = true;
                match r {
                    Ok(list) => {
                        this.error = None;
                        let n = list.len();
                        this.items = list.into_iter().map(|page| Item { page, presence: Presence::new(true) }).collect();
                        this.epoch += 1;
                        cx.emit(TrashEvent::Count(n));
                    }
                    Err(e) => {
                        crate::diag::error("trash: could not read the page trash", &[("error", crate::diag::text(&e))]);
                        this.error = Some(e)
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn open_count(&self) -> usize {
        self.items.iter().filter(|i| i.presence.is_open()).count()
    }

    fn visible(&self, cx: &gpui::App) -> Vec<usize> {
        let q = self.search.read(cx).text().to_string();
        (0..self.items.len()).filter(|&i| matches_query(&self.items[i].page.title, &q)).collect()
    }

    fn ask(&mut self, c: Confirm, window: &mut Window, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.confirm = Some(c);
        self.confirm_presence.set(true, hold, cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.confirm_presence.set(false, hold, cx);
        cx.notify();
    }

    fn remove_row(&mut self, id: &str, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        if let Some(i) = self.items.iter_mut().find(|i| i.page.id == id) {
            i.presence.set(false, hold, cx);
        }
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(60)).await;
            this.update(cx, |this, cx| {
                this.items.retain(|i| !(i.page.id == id && !i.presence.is_open()));
                let n = this.open_count();
                cx.emit(TrashEvent::Count(n));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn restore(&mut self, id: String, cx: &mut Context<Self>) {
        let title = self.items.iter().find(|i| i.page.id == id).map(|i| i.page.title.clone()).unwrap_or_default();
        self.busy = true;
        let pid = id.clone();
        let rx = self.writer.run_job("restore-page", move |s| s.restore_trashed_page(&pid));
        self.job = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(30)) }).await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match r {
                    Ok(Ok(restore)) => {
                        this.remove_row(&id, cx);
                        cx.emit(TrashEvent::Restored { title, restore });
                    }
                    Ok(Err(e)) => {
                        crate::diag::warn("trash: could not restore the page", &[("page", crate::diag::text(&id)), ("error", crate::diag::text(&e))]);
                        cx.emit(TrashEvent::Failed(folio_i18n::tr!("data-notebooks-trash-restore-failed", error = e.to_string().as_str())))
                    }
                    Err(_) => {
                        crate::diag::error("trash: the writer did not respond while restoring (30 s)", &[("page", crate::diag::text(&id))]);
                        cx.emit(TrashEvent::Failed(folio_i18n::tr!("data-notebooks-trash-restore-timeout")))
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn confirmed(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.confirm.take() else { return };
        let hold = tokens(cx).motion_base;
        self.confirm_presence.set(false, hold, cx);
        self.busy = true;
        match c {
            Confirm::One(id, title) => {
                let pid = id.clone();
                let rx = self.writer.run_job("purge-page", move |s| s.purge_trashed_page(&pid));
                self.job = Some(cx.spawn(async move |this, cx| {
                    let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(60)) }).await;
                    this.update(cx, |this, cx| {
                        this.busy = false;
                        match r {
                            Ok(Ok(_)) => {
                                this.remove_row(&id, cx);
                                let t = if title.trim().is_empty() { folio_i18n::tr!("common-untitled") } else { title };
                                cx.emit(TrashEvent::Notice(folio_i18n::tr!("data-notebooks-trash-deleted", title = t.as_str())));
                            }
                            Ok(Err(e)) => {
                                crate::diag::warn("trash: could not delete the page", &[("page", crate::diag::text(&id)), ("error", crate::diag::text(&e))]);
                                cx.emit(TrashEvent::Failed(folio_i18n::tr!("data-notebooks-trash-delete-failed", error = e.to_string().as_str())))
                            }
                            Err(_) => {
                                crate::diag::error("trash: the writer did not respond while deleting", &[("page", crate::diag::text(&id))]);
                                cx.emit(TrashEvent::Failed(folio_i18n::tr!("data-notebooks-trash-delete-timeout")))
                            }
                        }
                        cx.notify();
                    })
                    .ok();
                }));
            }
            Confirm::Empty(n) => {
                let rx = self.writer.run_job("empty-trash", |s| s.empty_trash());
                self.job = Some(cx.spawn(async move |this, cx| {
                    let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(120)) }).await;
                    this.update(cx, |this, cx| {
                        this.busy = false;
                        match r {
                            Ok(Ok(_)) => {
                                let ids: Vec<String> = this.items.iter().map(|i| i.page.id.clone()).collect();
                                for id in ids {
                                    this.remove_row(&id, cx);
                                }
                                cx.emit(TrashEvent::Notice(folio_i18n::tr!("data-notebooks-trash-emptied", count = n as i64)));
                            }
                            Ok(Err(e)) => {
                                crate::diag::warn("trash: could not empty the trash", &[("error", crate::diag::text(&e))]);
                                cx.emit(TrashEvent::Failed(folio_i18n::tr!("data-notebooks-trash-empty-failed", error = e.to_string().as_str())))
                            }
                            Err(_) => {
                                crate::diag::error("trash: the writer did not respond while emptying", &[]);
                                cx.emit(TrashEvent::Failed(folio_i18n::tr!("data-notebooks-trash-empty-timeout")))
                            }
                        }
                        cx.notify();
                    })
                    .ok();
                }));
            }
        }
        cx.notify();
    }

    fn render_item(&self, it: &Item, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let p = &it.page;
        let id = p.id.clone();
        let title = if p.title.trim().is_empty() { folio_i18n::tr!("common-untitled") } else { p.title.clone() };
        let mut meta: Vec<String> = Vec::new();
        if let Some(ms) = p.trashed_at_ms {
            meta.push(folio_i18n::tr!("data-notebooks-trash-moved", when = moment_label(ms, now_ms(), &off).as_str()));
        }
        meta.push(days_left_label(days_left(p.trashed_at_ms, now_ms(), RETENTION_DAYS)));
        let c = children_label(p.child_count);
        if !c.is_empty() {
            meta.push(c);
        }
        meta.push(match &p.parent_title {
            Some(pt) => folio_i18n::tr!("data-notebooks-trash-returns-to", parent = if pt.trim().is_empty() { folio_i18n::tr!("common-untitled") } else { pt.clone() }.as_str()),
            None if p.parent_id.is_some() => folio_i18n::tr!("data-notebooks-trash-returns-root"),
            None => folio_i18n::tr!("data-notebooks-trash-root"),
        });
        let (rid, did, dtitle) = (id.clone(), id.clone(), title.clone());
        let eid = SharedString::from(format!("trash-{id}"));
        let row = div()
            .id(eid.clone())
            .w_full()
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_3)
            .py(t.space_2_5)
            .rounded(t.radius_md)
            .hover(|s| s.bg(t.surface_hover))
            .child(match p.emoji.clone() {
                Some(e) => div().w(t.icon_lg).flex_none().child(SharedString::from(e)).into_any_element(),
                None => Icon::new(IconName::FileText).size(t.icon_lg).color(t.text_secondary).into_any_element(),
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .child(div().truncate().text_size(t.text_md).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(title))
                    .child(div().truncate().text_size(t.text_xs).text_color(t.text_faint).child(meta.join(" · "))),
            )
            .child(
                Button::new(SharedString::from(format!("trash-restore-{id}")), folio_i18n::tr!("data-notebooks-trash-restore"))
                    .outline()
                    .sm()
                    .icon(IconName::Undo2)
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.restore(rid.clone(), cx))),
            )
            .child(
                IconButton::new(SharedString::from(format!("trash-del-{id}")), IconName::Trash2)
                    .tooltip(folio_i18n::tr!("data-notebooks-trash-delete-forever"))
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.ask(Confirm::One(did.clone(), dtitle.clone()), window, cx)
                    })),
            );
        if it.presence.is_open() {
            row.into_any_element()
        } else {
            leave(row, replay_id(eid, it.presence.epoch()), t, Edge::Right, px(24.)).into_any_element()
        }
    }
}

impl Render for TrashView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let visible = self.visible(cx);
        let total = self.open_count();
        let query_empty = self.search.read(cx).text().trim().is_empty();
        let phone = t.phone.is_some();
        let header = div()
            .flex()
            .map(|d| if phone { d.flex_col().items_start() } else { d.items_center() })
            .gap(t.space_3)
            .child(
                div().when(!phone, |d| d.flex_1()).min_w_0().flex().flex_col().gap(t.space_1)
                    .child(
                        div()
                            .font_family(t.title_family())
                            .text_size(t.text_h2 * 1.3)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_strong)
                            .child(folio_i18n::tr!("data-notebooks-trash-title")),
                    )
                    .child(
                        div()
                            .text_size(t.text_sm)
                            .text_color(t.text_faint)
                            .child(folio_i18n::tr!("data-notebooks-trash-detail", days = RETENTION_DAYS as i64)),
                    ),
            )
            .child(
                Button::new("trash-empty", folio_i18n::tr!("data-notebooks-trash-empty"))
                    .danger()
                    .sm()
                    .icon(IconName::Trash2)
                    .disabled(total == 0 || self.busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let n = this.open_count();
                        this.ask(Confirm::Empty(n), window, cx)
                    })),
            );
        let search = InputShell::new("trash-search")
            .icon(IconName::Search)
            .placeholder(folio_i18n::tr!("data-notebooks-trash-search"))
            .focused(false)
            .content(self.search.clone());
        let mut list_el = div().w_full().flex().flex_col().gap(t.space_0_5);
        if let Some(e) = &self.error {
            list_el = list_el.child(div().text_size(t.text_md).text_color(t.danger_text).child(folio_i18n::tr!("data-notebooks-trash-read-failed", error = e.to_string().as_str())));
        } else if !self.loaded {
            list_el = list_el.child(div().text_size(t.text_md).text_color(t.text_faint).child(folio_i18n::tr!("common-loading")));
        } else if total == 0 {
            list_el = list_el.child(
                div().py(t.space_8).flex().flex_col().items_center().gap(t.space_2)
                    .child(Icon::new(IconName::Trash2).size(t.icon_xl).color(t.text_faint))
                    .child(div().text_size(t.text_md).text_color(t.text_faint).child(folio_i18n::tr!("data-notebooks-trash-is-empty"))),
            );
        } else if visible.is_empty() && !query_empty {
            list_el = list_el.child(div().py(t.space_6).text_size(t.text_md).text_color(t.text_faint).child(folio_i18n::tr!("data-notebooks-trash-no-match")));
        } else {
            for i in visible {
                list_el = list_el.child(self.render_item(&self.items[i], &t, cx));
            }
        }
        let content = div()
            .id("trash-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
                    .max_w(t.content_max_width)
                    .mx_auto()
                    .px(t.space_6)
                    .py(t.space_6)
                    .flex()
                    .flex_col()
                    .gap(t.space_4)
                    .child(header)
                    .child(search)
                    .child(fade_in(list_el, replay_id("trash-list", self.epoch), &t)),
            );
        let mut root = div()
            .key_context("FolioTrash")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if this.confirm_presence.is_open() {
                    match ev.keystroke.key.as_str() {
                        "escape" => this.cancel(cx),
                        "enter" => this.confirmed(cx),
                        _ => {}
                    }
                }
            }))
            .relative()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(t.bg_content)
            .child(content);
        if self.confirm_presence.mounted() {
            let (title, msg, label) = match &self.confirm {
                Some(Confirm::One(_, name)) => (
                    folio_i18n::tr!("data-notebooks-trash-confirm-title"),
                    folio_i18n::tr!("data-notebooks-trash-confirm-one", title = if name.trim().is_empty() { folio_i18n::tr!("common-untitled") } else { name.clone() }.as_str()),
                    folio_i18n::tr!("data-notebooks-trash-delete-forever"),
                ),
                Some(Confirm::Empty(n)) => (
                    folio_i18n::tr!("data-notebooks-trash-confirm-empty-title"),
                    folio_i18n::tr!("data-notebooks-trash-confirm-empty", count = *n as i64),
                    folio_i18n::tr!("data-notebooks-trash-empty"),
                ),
                None => (String::new(), String::new(), String::new()),
            };
            root = root.child(
                ConfirmDialog::new(title, msg)
                    .confirm_label(label)
                    .cancel_label(folio_i18n::tr!("common-cancel"))
                    .danger(true)
                    .layer(true)
                    .leaving(!self.confirm_presence.is_open())
                    .epoch(self.confirm_presence.epoch())
                    .on_confirm(cx.listener(|this, _, _, cx| this.confirmed(cx)))
                    .on_cancel(cx.listener(|this, _, _, cx| this.cancel(cx))),
            );
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_left_rounds_up_and_floors_at_zero() {
        let now = 100 * DAY_MS;
        assert_eq!(days_left(Some(now), now, 30), Some(30));
        assert_eq!(days_left(Some(now - DAY_MS), now, 30), Some(29));
        assert_eq!(days_left(Some(now - 29 * DAY_MS - DAY_MS / 2), now, 30), Some(1));
        assert_eq!(days_left(Some(now - 30 * DAY_MS), now, 30), Some(0));
        assert_eq!(days_left(Some(now - 45 * DAY_MS), now, 30), Some(0));
        assert_eq!(days_left(Some(now + DAY_MS), now, 30), Some(31)); // clock skew: never negative
        assert_eq!(days_left(None, now, 30), None);
    }

    #[test]
    fn labels() {
        assert_eq!(days_left_label(None), "no caduca");
        assert_eq!(days_left_label(Some(0)), "se borra hoy");
        assert_eq!(days_left_label(Some(1)), "se borra mañana");
        assert_eq!(days_left_label(Some(12)), "se borra en 12 días");
        assert_eq!(children_label(0), "");
        assert_eq!(children_label(1), "1 subpágina");
        assert_eq!(children_label(4), "4 subpáginas");
    }

    #[test]
    fn search_filter() {
        assert!(matches_query("Plan de viaje", ""));
        assert!(matches_query("Plan de viaje", "  VIAJE "));
        assert!(!matches_query("Plan de viaje", "casa"));
        assert!(matches_query("", "sin tít"));
    }

    #[test]
    fn restore_messages_say_where_the_page_went() {
        let r = |parent: Option<&str>, to_root| TrashRestore {
            ids: vec![],
            to_root,
            parent_id: parent.map(|_| "p".into()),
            parent_title: parent.map(String::from),
        };
        assert_eq!(restore_message("A", &r(Some("Madre"), false)), "«A» restaurada en «Madre»");
        assert!(restore_message("A", &r(None, true)).contains("ya no existe"));
        assert_eq!(restore_message("", &r(None, false)), "«Sin título» restaurada en el nivel raíz");
    }
}
