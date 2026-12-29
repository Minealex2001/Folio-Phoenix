//! What a database shows of others: it is read apart, by the notebook's writer, each time something is saved. And the
//! row a page is of, in its header: the same cells as in the table (`folio_store::related`).

use folio_core::database::{Around, Database};
use folio_store::related::{DatabaseRef, RowOf};
use folio_ui::{Icon, IconName, Tokens};
use gpui::{AnyElement, App, AppContext, Context, Global, MouseButton, SharedString, Window, div, prelude::*, px};
use web_time::Duration;

use super::DbHost;
use super::view::{DatabaseView, DbEvent};
use crate::page::PageView;

/// Something was written in the notebook, and what its owner is called.
#[derive(Default)]
pub struct Saved {
    who: Option<String>,
}

impl Global for Saved {}

/// The databases look again at those around them.
pub fn saved(who: Option<String>, cx: &mut App) {
    cx.set_global(Saved { who });
}

/// The row the page is of, as its header shows it.
pub(crate) struct RowHead {
    pub page: String,
    pub block: String,
    pub name: String,
    /// Its cells, one line each.
    pub lines: usize,
    pub view: gpui::Entity<DatabaseView>,
    _sub: gpui::Subscription,
}

impl DatabaseView {
    /// Who writes in it, for the columns that say so.
    pub(super) fn who(&self, cx: &App) -> Option<String> {
        self.around.me.first().cloned().or_else(|| cx.try_global::<Saved>().and_then(|s| s.who.clone()))
    }

    /// Read again what is around it.
    pub(super) fn look_around(&mut self, cx: &mut Context<Self>) {
        let (Some(w), Some(db)) = (self.host.writer.clone(), &self.db) else { return };
        if self.within.is_some() || self.host.block_id.is_empty() {
            return;
        }
        // (its columns say what it points at)
        let mut bare = Database::empty();
        bare.properties = db.properties.clone();
        let (block, group, before) = (self.host.block_id.clone(), self.host.group.clone(), self.around.clone());
        let rx = w.run_job_now("database: around", move |s| s.around(&block, group.as_deref(), &bare, &before));
        self.around_task = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(30)) }).await;
            this.update(cx, |v, cx| {
                if let Ok(Ok(a)) = r {
                    v.set_around(a, cx);
                }
            })
            .ok();
        }));
    }

    /// It looks around again when something is saved. One that is only a row reads its table too.
    pub(super) fn follow_store(&mut self, cx: &mut Context<Self>) {
        self.saved_sub = Some(cx.observe_global::<Saved>(|v, cx| {
            let Some(row) = v.only.clone() else {
                v.look_around(cx);
                return;
            };
            let key = v.host.group.clone().unwrap_or_else(|| v.host.block_id.clone());
            let of = serde_json::Map::from_iter([(folio_store::related::ROW_OF.to_string(), folio_store::related::row_of(&key, &row))]);
            v.in_store("database: row again", cx, move |s| s.row_of(&of), |v, of, cx| {
                // (one that is being written in stays as it is)
                let Some(of) = of.filter(|_| v.edit.is_none()) else { return };
                v.set_around(of.db.around, cx);
                v.set_source(&of.block.text, None, cx);
            });
        }));
    }

    pub(super) fn set_around(&mut self, a: Around, cx: &mut Context<Self>) {
        let same = a.marks == self.around.marks && a.own == self.around.own && a.me == self.around.me;
        self.around = a.clone();
        if let Some(db) = self.db.as_mut() {
            db.around = a;
        }
        if !same {
            cx.notify();
        }
    }

    /// The page of a row, made if it has none.
    pub(super) fn open_page(&mut self, row: &str, cx: &mut Context<Self>) {
        self.close_pop(cx);
        self.commit_edit(cx);
        let go = |v: &mut Self, page: String, cx: &mut Context<Self>| v.open_address(&format!("folio://open/{page}"), false, cx);
        if let Some(p) = self.db.as_ref().and_then(|d| d.row_page(d.row(row)?)) {
            return go(self, p, cx);
        }
        if self.locked() {
            return;
        }
        let Some(page) = self.host.page_id.clone() else { return };
        let (block, row, now) = (self.host.block_id.clone(), row.to_string(), self.ctx.now_ms);
        self.in_store("database: page of a row", cx, move |s| s.open_row(&page, &block, &row, now), go);
    }

    /// The databases of the notebook, for a relation to choose one.
    pub(super) fn list_databases(&mut self, cx: &mut Context<Self>) {
        let Some(w) = self.host.writer.clone() else { return };
        let rx = w.run_job("database: all", |s| s.databases());
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(30)) }).await;
            this.update(cx, |v, cx| {
                if let Ok(Ok(all)) = r {
                    v.others = all;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Whether a database of the notebook is this one, here or in another place.
    pub(super) fn is_this(&self, d: &DatabaseRef) -> bool {
        d.block == self.host.block_id || d.key.is_some() && d.key == self.host.group
    }

    /// Do something in the store and then `done` here, with what it gave.
    pub(super) fn in_store<T: Send + 'static>(&self, name: &'static str, cx: &mut Context<Self>, f: impl FnOnce(&mut folio_store::Store) -> anyhow::Result<T> + Send + 'static, done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static) {
        let Some(w) = self.host.writer.clone() else { return };
        let rx = w.run_job(name, f);
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(30)) }).await;
            this.update(cx, |v, cx| match r {
                Ok(Ok(got)) => done(v, got, cx),
                Ok(Err(e)) => {
                    crate::trace!("{name}: {e}");
                    v.failed = Some(e);
                    cx.notify();
                }
                Err(_) => {}
            })
            .ok();
        })
        .detach();
    }

    /// Point a relation at another database, that gets something to be called by if it had nothing.
    pub(super) fn relate(&mut self, prop: &str, to: &DatabaseRef, cx: &mut Context<Self>) {
        let prop = prop.to_string();
        if self.is_this(to) {
            self.change(cx, |db| db.set_target(&prop, folio_core::database::LOCAL));
            return;
        }
        let (page, block, key) = (to.page.clone(), to.block.clone(), to.key.clone());
        let after = move |v: &mut Self, key: String, cx: &mut Context<Self>| {
            v.change(cx, |db| db.set_target(&prop, &key));
            v.look_around(cx);
        };
        match key {
            Some(k) => after(self, k, cx),
            None => self.in_store("database: name", cx, move |s| s.name_database(&page, &block), after),
        }
    }

    /// Show a relation in the other database too, or stop doing it (the column that is there stays, on its own).
    pub(super) fn relate_both(&mut self, prop: &str, on: bool, cx: &mut Context<Self>) {
        let Some(p) = self.prop(prop) else { return };
        let prop = p.id.clone();
        let name = Some(self.title.clone()).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| folio_i18n::tr!("editor-db-ui-related-rows"));
        let target = p.relation_target.clone().unwrap_or_default();
        if !on {
            self.change(cx, |db| db.property_mut(&prop).map(|p| p.back_relation = None).is_some());
            return;
        }
        if folio_store::related::is_itself(&target) {
            self.change(cx, |db| db.reflect_here(&prop, &name));
            return;
        }
        // (the page writes what its block is called)
        let own = match self.host.group.clone() {
            Some(g) => g,
            None => {
                let g = folio_store::new_sync_group();
                self.host.group = Some(g.clone());
                cx.emit(DbEvent::Name(g.clone()));
                g
            }
        };
        let (from, who, now) = (self.db().clone(), self.who(cx), self.ctx.now_ms);
        let id = prop.clone();
        self.in_store(
            "database: other side",
            cx,
            move |s| s.reflect(&target, &own, &from, &id, &name, now, who.as_deref()),
            move |v, back, cx| {
                v.change(cx, |db| db.property_mut(&prop).map(|p| p.back_relation = Some(back)).is_some());
                v.look_around(cx);
            },
        );
    }

    /// The columns of one row, one under the other: in the header of its page.
    pub(super) fn render_row(&self, t: &Tokens, row: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let _ = window;
        if let Some(asks) = self.render_questions(t, row, cx) {
            return asks;
        }
        let title = self.db().title_property().id.clone();
        div().w_full().flex().flex_col().children(self.row_lines(t, row, Some(&title), cx)).into_any_element()
    }
}

impl PageView {
    /// The row the page is of came: its cells go in the header.
    pub(crate) fn set_row_head(&mut self, row: Option<RowOf>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(of) = row else {
            if self.hdr.row.take().is_some() {
                self.header_changed(cx);
            }
            return;
        };
        let text = of.block.text.clone();
        let host = DbHost {
            writer: self.writer.clone(),
            // (the files put in its cells are of the database)
            page_id: Some(of.page.clone()),
            block_id: of.block.id.clone(),
            group: of.block.extra.get(folio_store::SYNC_GROUP).and_then(|g| g.as_str()).map(str::to_string),
            cache_dir: self.ext.cache_dir.clone(),
            remote_auto: self.ext.remote_auto,
        };
        if let Some(h) = self.hdr.row.as_mut().filter(|h| h.block == of.block.id && h.view.read(cx).only() == Some(of.row.as_str())) {
            (h.name, h.lines) = (of.name, of.db.properties.len().saturating_sub(1));
            h.view.update(cx, |v, cx| {
                v.set_host(host, cx);
                v.set_around(of.db.around, cx);
                v.set_source(&text, None, cx);
            });
            self.header_changed(cx);
            return;
        }
        let row = of.row.clone();
        let view = cx.new(|cx| {
            let mut v = DatabaseView::new(&text, None, window, cx);
            v.show_only(&row);
            v.set_around(of.db.around, cx);
            v.set_host(host, cx);
            v.follow_store(cx);
            v
        });
        let (block, id) = (of.block.clone(), of.row.clone());
        let _sub = cx.subscribe_in(&view, window, move |this, view, ev: &DbEvent, _, cx| match ev {
            DbEvent::Write(text) => {
                if this.hdr.locked {
                    this.locked_notice(cx);
                    view.update(cx, |v, cx| v.restore(&block.text, cx));
                    return;
                }
                let (Some(w), Some(now)) = (this.writer.clone(), Database::parse(text)) else { return };
                let who = view.read(cx).who(cx);
                let key = block.extra.get(folio_store::SYNC_GROUP).and_then(|g| g.as_str()).unwrap_or(&block.id).to_string();
                let (id, at) = (id.clone(), crate::clock::Clock::now().now_ms);
                let _ = w.run_job("database: row", move |s| s.change_database(&key, at, who.as_deref(), |db| db.adopt_row(&now, &id)));
                // (one more line in a cell, or one less)
                this.header_changed(cx);
            }
            DbEvent::OpenPage { page_id, block, new_tab } => this.open_link_target(page_id.clone(), block.clone(), *new_tab, cx),
            _ => {}
        });
        self.hdr.row = Some(RowHead { page: of.page, block: of.block.id, name: of.name, lines: of.db.properties.len().saturating_sub(1), view, _sub });
        self.header_changed(cx);
    }

    /// The cells of the row, under what else the header says, with the way to its table.
    pub(crate) fn render_row_head(&self, weak: &gpui::WeakEntity<Self>, t: &Tokens) -> Option<AnyElement> {
        let h = self.hdr.row.as_ref()?;
        let (w, page, block) = (weak.clone(), h.page.clone(), h.block.clone());
        let to = folio_ui::tap("row-of")
            .h(px(26.))
            .px(t.space_1_5)
            .mx(-t.space_1_5)
            .max_w_full()
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .rounded(t.radius_sm)
            .text_color(t.text_faint)
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_hover).text_color(t.text_secondary))
            .child(Icon::new(IconName::Table).size(t.icon_sm).color(t.text_faint))
            .child(div().min_w_0().truncate().child(SharedString::from(folio_core::parse_inline(&h.name).into_iter().map(|s| s.text).collect::<String>())))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, _, cx| {
                w.update(cx, |p, cx| p.open_link_target(page.clone(), Some(block.clone()), false, cx)).ok();
            });
        Some(
            div()
                .id("page-row")
                .flex()
                .flex_col()
                .pb(t.space_2)
                .border_b_1()
                .border_color(t.border_subtle)
                .text_size(t.text_sm)
                .child(div().flex().child(to))
                .child(h.view.clone())
                .into_any_element(),
        )
    }
}
