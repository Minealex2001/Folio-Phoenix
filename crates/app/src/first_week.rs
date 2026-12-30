//! «Empieza aquí» (the starter page of the first notebook) and «Primera semana», the small checklist
//! in the corner that ticks itself as the person uses Folio, for seven days or until dismissed.
//!
//! State lives in the notebook (`ui.first_week` in its key-value table, encrypted with it), so it
//! only exists for the notebook made in the first use. It is checked every two seconds on the
//! background executor; nothing here reads text beyond comparing it with what was seeded.

use std::path::{Path, PathBuf};
use web_time::{Duration, Instant};

use anyhow::Result;
use folio_core::Block;
use folio_ui::motion::{Edge, pop_in, replay_id, slide_in};
use folio_ui::prelude::*;
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Task, div, px};
use serde_json::{Value, json};

use crate::app::FolioApp;

const KEY: &str = "ui.first_week";
const DAYS: i64 = 7;

fn blk(kind: &str, text: &str) -> Block {
    Block { id: String::new(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: Default::default() }
}

/// The starter texts (also how «Escribir la primera nota» knows new text from seeded text).
fn starter(encrypted: bool) -> Vec<Block> {
    starter_in(folio_i18n::lang(), encrypted)
}

fn starter_in(lang: folio_i18n::Lang, encrypted: bool) -> Vec<Block> {
    let t = |id: &str| folio_i18n::tr_in(lang, id, None);
    let mut v = vec![blk("paragraph", &t("onb-start-intro"))];
    let mut done = blk("todo", &t("onb-start-todo-create"));
    done.checked = Some(true);
    v.push(done);
    for text in [t("onb-start-todo-write"), crate::wording::search_task().to_string()] {
        let mut b = blk("todo", &text);
        b.checked = Some(false);
        v.push(b);
    }
    let mut c = blk("callout", &t(if encrypted { "onb-start-callout-encrypted" } else { "onb-start-callout-plain" }));
    c.extra.insert("icon".into(), "🌿".into());
    v.push(c);
    v.push(blk("h2", &t("onb-start-next")));
    v.push(blk("bullet", &t("onb-start-bullet-pages")));
    v.push(blk("bullet", &t("onb-start-bullet-tasks")));
    if cfg!(not(target_arch = "wasm32")) {
        v.push(blk("bullet", &t("onb-start-bullet-meetings")));
    }
    v
}

/// Turn the first page of a new notebook into «Empieza aquí» and start «Primera semana».
pub fn seed(db: &Path, encrypted: bool) -> Result<()> {
    let mut st = crate::opener::open_reader(db)?;
    let Some(page) = st.page_tree()?.into_iter().next().map(|e| e.meta.id) else { return Ok(()) };
    st.rename_page(&page, &folio_i18n::tr!("onb-start-title"))?;
    // The empty first block stays last: that is where the first note goes.
    let first = format!("{page}_b0");
    let mut last: Option<String> = None;
    let blocks = starter(encrypted);
    for b in &blocks {
        let (prev, next) = match &last {
            Some(l) => (Some(l.as_str()), Some(first.as_str())),
            None => (None, Some(first.as_str())),
        };
        last = Some(st.insert_block(&page, prev, next, b)?.id);
    }
    let state = json!({"v": 1, "started": crate::keys::now_ms(), "page": page, "done": [], "hidden": false});
    st.kv_set(KEY, state.to_string().as_bytes())?;
    Ok(())
}

/// One line of the checklist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub key: &'static str,
    pub label: &'static str,
    pub done: bool,
}

fn search_label() -> &'static str {
    crate::wording::search_hint()
}

/// What the notebook says (read on the background executor).
#[derive(Clone, Debug, Default)]
struct Snapshot {
    started: i64,
    hidden: bool,
    done: Vec<String>,
    needs_key: bool,
    page: String,
}

/// Which items are done now, from the notebook (`searched`, `meetings`: known by the app).
fn evaluate(db: &Path, searched: bool, meetings: bool) -> Result<Option<(Snapshot, Vec<Item>)>> {
    let mut st = crate::opener::open_reader(db)?;
    let Some(raw) = st.kv_get(KEY)? else { return Ok(None) };
    let v: Value = serde_json::from_slice(&raw).unwrap_or(Value::Null);
    let mut snap = Snapshot {
        started: v["started"].as_i64().unwrap_or(0),
        hidden: v["hidden"].as_bool().unwrap_or(false),
        done: v["done"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
        page: v["page"].as_str().unwrap_or_default().to_string(),
        needs_key: false,
    };
    if snap.hidden || crate::keys::now_ms() - snap.started > DAYS * 86_400_000 {
        return Ok(Some((snap, Vec::new())));
    }
    let encrypted = crate::keys::is_encrypted(db);
    let has_key = crate::keys::recovery_created_ms(db).is_some();
    snap.needs_key = encrypted && (!has_key || snap.done.iter().any(|d| d == "key"));
    let seeded: Vec<String> = folio_i18n::Lang::ALL.into_iter().flat_map(|l| starter_in(l, encrypted)).map(|b| b.text).collect();
    let wrote = st.counts()?.pages > 1 || st.load_blocks(&snap.page)?.iter().any(|b| !b.text.trim().is_empty() && !seeded.contains(&b.text));
    let today = crate::clock::Clock::now().today_iso();
    let task = st.tasks(folio_store::TaskFilter::All, &today, None)?.iter().any(|t| t.due.is_some());
    let link = !st.graph(false)?.edges.is_empty();
    let mut items = Vec::new();
    let mut push = |key: &'static str, label: &'static str, now: bool| {
        items.push(Item { key, label, done: now || snap.done.iter().any(|d| d == key) });
    };
    if snap.needs_key {
        push("key", folio_i18n::tr_static!("onb-week-key"), has_key);
    }
    push("write", folio_i18n::tr_static!("onb-week-write"), wrote);
    push("task", folio_i18n::tr_static!("onb-week-task"), task);
    push("search", search_label(), searched);
    push("link", folio_i18n::tr_static!("onb-week-link"), link);
    if cfg!(not(target_arch = "wasm32")) {
        push("meetings", folio_i18n::tr_static!("onb-week-meetings"), meetings);
    }
    let done: Vec<&str> = items.iter().filter(|i| i.done).map(|i| i.key).collect();
    if done.len() != snap.done.len() {
        let mut v = v.clone();
        v["done"] = json!(done);
        st.kv_set(KEY, v.to_string().as_bytes())?;
        snap.done = done.into_iter().map(str::to_string).collect();
    }
    Ok(Some((snap, items)))
}

fn hide(db: &Path) -> Result<()> {
    let mut st = crate::opener::open_reader(db)?;
    let Some(raw) = st.kv_get(KEY)? else { return Ok(()) };
    let mut v: Value = serde_json::from_slice(&raw)?;
    v["hidden"] = json!(true);
    st.kv_set(KEY, v.to_string().as_bytes())
}

/// The checklist's state in the window.
#[derive(Default)]
pub struct FirstWeek {
    db: Option<PathBuf>,
    items: Vec<Item>,
    /// When the card may appear (after the hand-off has settled).
    show_at: Option<Instant>,
    /// Everything done: «Ya tienes lo básico» until then, then gone.
    finished_until: Option<Instant>,
    gone: bool,
    searched: bool,
    next_check: Option<Instant>,
    job: Option<Task<()>>,
    epoch: usize,
    /// On a phone it is one line that opens when it is touched.
    open: bool,
}

impl FolioApp {
    /// Every tick: notice a search, and re-check the notebook every two seconds.
    pub(crate) fn first_week_tick(&mut self, cx: &mut Context<Self>) {
        let db = self.db.clone().filter(|_| !self.in_memory && !self.is_locked());
        let fw = &mut self.sec.first_week;
        if fw.db != db {
            *fw = FirstWeek { db: db.clone(), ..Default::default() };
            cx.notify();
        }
        let Some(db) = db else { return };
        if fw.gone {
            return;
        }
        if self.search.is_some() {
            fw.searched = true;
        }
        let now = Instant::now();
        if let Some(until) = fw.finished_until
            && now >= until
        {
            fw.gone = true;
            fw.finished_until = None;
            let d = db.clone();
            cx.background_spawn(async move {
                if let Err(e) = hide(&d) {
                    crate::diag::warn("notebook: could not hide “First week”", &[("error", crate::diag::err(&e))]);
                }
            })
            .detach();
            cx.notify();
            return;
        }
        if fw.job.is_some() || fw.next_check.is_some_and(|t| now < t) {
            if fw.show_at.is_some_and(|t| now >= t && now < t + Duration::from_millis(200)) {
                cx.notify();
            }
            return;
        }
        fw.next_check = Some(now + Duration::from_secs(2));
        let searched = fw.searched;
        let meetings = {
            let p = crate::meeting_prefs::get(cx);
            let gpus = crate::engine_worker::info().status.map(|s| s.gpus).unwrap_or_default();
            crate::meeting_models::state(crate::meeting_models::chosen(p.auto_model, &p.model, &gpus, Some(p.language.as_str()).filter(|l| *l != "auto"))) == crate::meeting_models::ModelState::Ready
        };
        fw.job = Some(cx.spawn(async move |this, cx| {
            let d = db.clone();
            let res = cx.background_spawn(async move { evaluate(&d, searched, meetings) }).await;
            this.update(cx, |this, cx| {
                let fw = &mut this.sec.first_week;
                fw.job = None;
                if fw.db.as_ref() != Some(&db) {
                    return;
                }
                match res {
                    Ok(Some((_, items))) if !items.is_empty() => {
                        if fw.show_at.is_none() {
                            fw.show_at = Some(Instant::now() + Duration::from_millis(700));
                        }
                        let all = items.iter().all(|i| i.done);
                        if items != fw.items {
                            fw.epoch += 1;
                            fw.items = items;
                            cx.notify();
                        }
                        if all && fw.finished_until.is_none() {
                            fw.finished_until = Some(Instant::now() + Duration::from_millis(1600));
                        }
                    }
                    Ok(_) => fw.gone = true,
                    Err(e) => {
                        crate::diag::warn("notebook: error reading “First week”", &[("error", crate::diag::err(&e))]);
                        fw.gone = true;
                    }
                }
            })
            .ok();
        }));
    }

    fn first_week_dismiss(&mut self, cx: &mut Context<Self>) {
        let fw = &mut self.sec.first_week;
        fw.gone = true;
        if let Some(db) = fw.db.clone() {
            cx.background_spawn(async move {
                if let Err(e) = hide(&db) {
                    crate::diag::warn("notebook: could not hide “First week”", &[("error", crate::diag::err(&e))]);
                }
            })
            .detach();
        }
        cx.notify();
    }

    /// The card of the bottom-right stack, over Quill's button (`chrome.rs` places it; None when there is nothing to show).
    pub(crate) fn first_week_card(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let fw = &self.sec.first_week;
        if fw.gone || fw.items.is_empty() || fw.show_at.is_none_or(|t| Instant::now() < t) || self.sec.onboarding.is_some() {
            return None;
        }
        let t = tokens(cx).clone();
        let phone = t.phone.is_some();
        if phone && !self.phone_at_home() {
            return None;
        }
        let shut = phone && !fw.open;
        let done = fw.items.iter().filter(|i| i.done).count();
        let total = fw.items.len();
        let finished = fw.finished_until.is_some();
        let mut list = div().flex().flex_col().gap(t.space_1_5);
        for (i, it) in fw.items.iter().enumerate() {
            let check = div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.))
                .rounded(t.radius_full)
                .border_1()
                .border_color(if it.done { t.accent } else { t.border_strong })
                .bg(if it.done { t.accent } else { gpui::transparent_black() })
                .children(it.done.then(|| Icon::new(IconName::Check).size(px(10.)).color(t.on_accent)));
            let check: AnyElement = if it.done { pop_in(check, replay_id(gpui::SharedString::from(format!("fw-c-{i}")), fw.epoch), &t).into_any_element() } else { check.into_any_element() };
            let mut label = div().text_size(t.text_sm).text_color(if it.done { t.text_faint } else { t.text });
            if it.done {
                label = label.line_through();
            }
            list = list.child(div().flex().items_center().gap(t.space_2).child(check).child(label.child(if phone && it.label == search_label() { folio_i18n::tr_static!("onb-week-search-phone") } else { it.label })));
        }
        let head = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .child(Icon::new(IconName::Leaf).size(t.icon_sm).color(t.accent_text))
            .child(div().flex_1().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(if finished { folio_i18n::tr!("onb-week-finished") } else { folio_i18n::tr!("onb-week-title") }))
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr!("onb-week-progress", done = done, total = total)))
            .child(
                folio_ui::tap("fw-close")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(22.))
                    .rounded(t.radius_sm)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover))
                    .child(Icon::new(IconName::X).size(t.icon_xs).color(t.text_muted))
                    .on_click(cx.listener(|this, _, _, cx| this.first_week_dismiss(cx))),
            );
        let bar = div()
            .h(px(3.))
            .w_full()
            .rounded(t.radius_full)
            .bg(t.chip)
            .child(div().h_full().rounded(t.radius_full).bg(t.accent).w(gpui::relative(done as f32 / total.max(1) as f32)));
        let toggle = cx.listener(|this, _, _, cx| {
            this.sec.first_week.open = !this.sec.first_week.open;
            cx.notify();
        });
        let card = div()
            .id("first-week")
            .flex()
            .flex_col()
            .gap(t.space_3)
            .w(t.phone.map_or(px(280.), |w| w - t.space_4 * 2.))
            .px(t.space_4)
            .py(if shut { t.space_2_5 } else { t.space_4 })
            .when(phone, |d| d.on_click(toggle))
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_raised)
            .shadow_lg()
            .occlude()
            .child(head)
            .children((!shut).then_some(bar))
            .children((!shut).then_some(list));
        Some(slide_in(card, "fw-in", &t, Edge::Bottom, px(16.), t.motion_slower).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_starter_page_ticks_creating_the_notebook_only() {
        let b = starter(true);
        let todos: Vec<_> = b.iter().filter(|b| b.kind == "todo").collect();
        assert_eq!(todos.len(), 3);
        assert_eq!(todos[0].checked, Some(true));
        assert!(todos[1..].iter().all(|t| t.checked == Some(false)));
        assert!(starter(false).iter().any(|b| b.text.contains("no está cifrada")));
    }
}
