//! Page templates (mockup `crates/ui/mockup/terminar/`): the gallery is a tab; a template is seen whole in the right
//! column before a page is made with it, and «Guardar como plantilla» uses that column too. What is kept, and how it
//! travels, is `folio_store::templates`.


use std::path::PathBuf;

use folio_i18n::tr;
use folio_store::{TemplateBody, TemplateInfo};
use folio_ui::forms::{CheckRow, Segmented};
use folio_ui::motion::{Presence, fade_in};
use folio_ui::overlays::{Dialog, DialogButton, DialogButtonKind, Menu, MenuItem, MenuSeparator, ToastTone};
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, Chip};
use folio_ui::{Tokens, tap, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Entity, FontWeight, PathPromptOptions, Render, SharedString, Subscription, Task, WeakEntity, Window, div, px};

use folio_interop::builtin::{self, CATEGORIES};

use crate::app::{Dest, FolioApp, MenuKind, OpenAfter};
use crate::field::{FieldEvent, TextField};
use crate::model::{DocBlock, prepare_blocks};
use crate::screens::MainView;

/// The file of a template, also the previous Folio's.
const EXT: &str = "folio-template";
/// Blocks of a template drawn in its preview.
const SHOWN: usize = 200;

fn category_name(id: &str) -> String {
    match id {
        "personal" => tr!("tpl-cat-personal"),
        "work" => tr!("tpl-cat-work"),
        "study" => tr!("tpl-cat-study"),
        "home" => tr!("tpl-cat-home"),
        // What somebody wrote in the previous Folio.
        c => c.to_string(),
    }
}

/// The page to make the new one under, and what it is called.
type Into = (Option<String>, String);

enum Step {
    /// Seen before it is used.
    Use { name: String, emoji: Option<String>, category: String, body: Box<TemplateBody>, docs: Vec<DocBlock>, into: Into },
    /// «Guardar como plantilla» of a page.
    Save { page: String, kids: bool, with_kids: bool },
    /// The name and category of one that is kept.
    Rename { id: String },
}

/// The right column.
#[derive(Default)]
pub(crate) struct TplUi {
    presence: Presence2,
    step: Option<Step>,
    name: Option<(Entity<TextField>, Subscription)>,
    category: usize,
    busy: bool,
    task: Option<Task<()>>,
    /// Where the next page goes: the page whose menu the gallery was opened from.
    under: Option<String>,
}

/// [`Presence`] has no default of its own.
struct Presence2(Presence);

impl Default for Presence2 {
    fn default() -> Self {
        Self(Presence::new(false))
    }
}

pub struct TemplatesPage {
    app: WeakEntity<FolioApp>,
    mine: Vec<TemplateInfo>,
    query: Entity<TextField>,
    category: Option<&'static str>,
    _sub: Subscription,
}

impl FolioApp {
    /// The gallery. `under`: the page the new ones go under.
    pub(crate) fn show_templates(&mut self, under: Option<String>, cx: &mut Context<Self>) {
        if self.db.is_none() || self.is_locked() || self.cloud_read_only(cx) {
            return;
        }
        self.tpl.under = under;
        self.show_main(MainView::Templates, cx);
    }

    /// The tab is about to be shown.
    pub(crate) fn open_templates_view(&mut self, cx: &mut Context<Self>) {
        if self.screens.templates.is_none() {
            let app = cx.weak_entity();
            self.screens.templates = Some(cx.new(|cx| {
                let query = cx.new(|cx| TextField::plain("tpl-query", &tr!("tpl-search"), cx).icon(IconName::Search).compact());
                TemplatesPage { app, mine: Vec::new(), _sub: cx.subscribe(&query, |_, _, _: &FieldEvent, cx| cx.notify()), query, category: None }
            }));
        }
        self.templates_refresh(cx);
    }

    /// Read again which there are, if the tab is open.
    pub(crate) fn templates_refresh(&mut self, cx: &mut Context<Self>) {
        let (Some(v), Some(db)) = (self.screens.templates.clone(), self.db.clone()) else { return };
        cx.spawn(async move |_, cx| {
            let found = cx.background_spawn(async move { crate::opener::open_reader(&db).and_then(|s| s.templates()) }).await;
            match found {
                Ok(mine) => v.update(cx, |v, cx| {
                    v.mine = mine;
                    cx.notify();
                }),
                Err(e) => crate::diag::warn("templates: not read", &[("error", crate::diag::err(&e))]),
            }
        })
        .detach();
    }

    pub(crate) fn close_templates_tab(&mut self, cx: &mut Context<Self>) {
        self.tpl_close(cx);
        if self.screens.templates.take().is_none() {
            return;
        }
        if self.screens.main == MainView::Templates {
            self.show_main(MainView::Page, cx);
        }
        cx.notify();
    }

    pub(crate) fn tpl_open(&self) -> bool {
        self.tpl.presence.0.is_open()
    }

    pub(crate) fn tpl_busy(&self) -> bool {
        self.tpl.busy
    }

    pub(crate) fn tpl_close(&mut self, cx: &mut Context<Self>) {
        if self.tpl.presence.0.is_open() {
            self.tpl.presence.0.set(false, tokens(cx).motion_base, cx);
            cx.notify();
        }
    }

    fn tpl_step(&mut self, step: Step, name: &str, category: &str, cx: &mut Context<Self>) {
        self.only_flow(crate::ask::Flow::Template, cx);
        self.tpl.busy = false;
        self.tpl.category = CATEGORIES.iter().position(|c| *c == category).unwrap_or(0);
        self.tpl.name = (!matches!(step, Step::Use { .. })).then(|| {
            let f = cx.new(|cx| {
                let mut f = TextField::plain("tpl-name", &tr!("tpl-name"), cx).max_chars(80);
                f.set_value(name, cx);
                f
            });
            let sub = cx.subscribe(&f, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.tpl_accept(cx),
                FieldEvent::Escape => this.tpl_close(cx),
                FieldEvent::Changed => cx.notify(),
            });
            // (ready to be typed over, once it is there)
            let field = f.clone();
            cx.defer(move |cx| {
                if let Some(main) = crate::shell::main_window(cx) {
                    main.update(cx, |_, window, cx| field.update(cx, |f, cx| f.focus(window, cx))).ok();
                }
            });
            (f, sub)
        });
        self.tpl.step = Some(step);
        self.tpl.presence.0.set(true, tokens(cx).motion_base, cx);
        cx.notify();
    }

    /// Where a page made now goes: under the page asked for, else in the section of the page that is open, else in
    /// the first one.
    fn tpl_into(&self) -> Into {
        let named = |i: usize| (Some(self.rows[i].id.clone()), self.rows[i].display_title().to_string());
        if let Some(i) = self.tpl.under.as_ref().and_then(|u| self.rows.iter().position(|r| r.id == *u)) {
            return named(i);
        }
        let open = self.current_page_id().and_then(|id| self.rows.iter().position(|r| r.id == id));
        let secs = self.section_rows();
        match secs.iter().rev().find(|s| open.is_some_and(|o| **s <= o)).or(secs.first()) {
            Some(&s) => named(s),
            None => (None, self.notebook_name.to_string()),
        }
    }

    fn tpl_preview(&mut self, name: String, emoji: Option<String>, category: String, body: TemplateBody, cx: &mut Context<Self>) {
        let docs = prepare_blocks(body.pages[0].blocks.iter().take(SHOWN).cloned().collect());
        let into = self.tpl_into();
        self.tpl_step(Step::Use { name, emoji, category, body: Box::new(body), docs, into }, "", "", cx);
    }

    fn tpl_pick(&mut self, info: TemplateInfo, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        let id = info.id.clone();
        self.tpl.task = Some(cx.spawn(async move |this, cx| {
            let body = cx.background_spawn(async move { crate::opener::open_reader(&db).and_then(|s| s.template_body(&id)) }).await;
            this.update(cx, |this, cx| match body {
                Ok(Some(b)) => this.tpl_preview(info.name, info.emoji, info.category, b, cx),
                _ => this.toast_error(tr!("tpl-err-open"), cx),
            })
            .ok();
        }));
    }

    /// «Guardar como plantilla…».
    pub(crate) fn tpl_save_page(&mut self, page: &str, cx: &mut Context<Self>) {
        if self.cloud_read_only(cx) {
            return;
        }
        let Some(ix) = self.rows.iter().position(|r| r.id == page) else { return };
        let kids = self.rows.get(ix + 1).is_some_and(|n| n.depth > self.rows[ix].depth);
        let name = self.rows[ix].title.to_string();
        self.tpl_step(Step::Save { page: page.to_string(), kids, with_kids: kids }, &name, "personal", cx);
    }

    /// The button of the column.
    fn tpl_accept(&mut self, cx: &mut Context<Self>) {
        if self.tpl.busy || self.cloud_read_only(cx) {
            return;
        }
        let Some(w) = self.writer.clone() else { return };
        let typed = self.tpl.name.as_ref().map(|(f, _)| f.read(cx).value().trim().to_string()).unwrap_or_default();
        let category = CATEGORIES[self.tpl.category].to_string();
        let rx = match &self.tpl.step {
            None => return,
            Some(Step::Use { body, into, .. }) => {
                let (body, into) = (body.clone(), into.0.clone());
                w.run_job("template: use", move |s| s.use_template(&body, into.as_deref(), None).map(Some))
            }
            _ if typed.is_empty() => {
                if let Some((f, _)) = &self.tpl.name {
                    f.update(cx, |f, cx| f.fail(cx));
                }
                return;
            }
            Some(Step::Rename { id }) => {
                let id = id.clone();
                w.run_job("template: rename", move |s| s.rename_template(&id, &typed, &category).map(|_| None))
            }
            Some(Step::Save { page, kids, with_kids }) => {
                let (page, with) = (page.clone(), *kids && *with_kids);
                w.run_job("template: keep", move |s| {
                    let mut body = s.template_from_page(&page, with)?;
                    body.pages[0].title = typed.clone();
                    let emoji = body.pages[0].emoji.clone();
                    s.put_template(None, &typed, emoji.as_deref(), &category, "", &body)?;
                    Ok(None)
                })
            }
        };
        self.tpl.busy = true;
        cx.notify();
        self.tpl.task = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(web_time::Duration::from_secs(60)) }).await;
            this.update(cx, |this, cx| {
                this.tpl.busy = false;
                let saved = matches!(this.tpl.step, Some(Step::Save { .. }));
                match r {
                    Ok(Ok(page)) => {
                        this.tpl_close(cx);
                        this.templates_refresh(cx);
                        if let Some(id) = page {
                            if let Some(Step::Use { into: (Some(p), _), .. }) = &this.tpl.step {
                                let p = p.clone();
                                this.expand_id(&p);
                            }
                            this.close_templates_tab(cx);
                            this.reload_tree(Some(OpenAfter { id, dest: Dest::NewTab, block: None, edit_title: false }), cx);
                        } else if saved && this.screens.main != MainView::Templates {
                            this.toast(tr!("tpl-kept"), ToastTone::Neutral, Some((&tr!("tpl-title"), std::rc::Rc::new(|this: &mut FolioApp, cx: &mut Context<FolioApp>| this.show_templates(None, cx)))), cx);
                        }
                    }
                    Ok(Err(e)) => this.toast_error(tr!("tpl-err", error = e), cx),
                    Err(_) => this.toast_error(tr!("tpl-err-timeout"), cx),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// The «…» of one of the person's.
    pub(crate) fn template_menu(&self, id: String, cx: &mut Context<Self>) -> Menu {
        let (r, x, d) = (id.clone(), id.clone(), id);
        Menu::new()
            .width(tokens(cx).menu_width)
            .entry(MenuItem::new(tr!("tpl-rename")).icon(IconName::Pencil).on_click(cx.listener(move |this, _, _, cx| {
                this.close_menu(cx);
                if let Some(i) = this.tpl_info(&r, cx) {
                    this.tpl_step(Step::Rename { id: i.id }, &i.name, &i.category, cx);
                }
            })))
            .entry(MenuItem::new(tr!("tpl-export")).icon(IconName::Upload).on_click(cx.listener(move |this, _, _, cx| {
                this.close_menu(cx);
                this.tpl_export(&x, cx);
            })))
            .entry(MenuSeparator)
            .entry(MenuItem::new(tr!("common-delete")).icon(IconName::Trash2).danger(true).on_click(cx.listener(move |this, _, _, cx| {
                this.close_menu(cx);
                this.tpl_delete(&d, cx);
            })))
    }

    fn tpl_info(&self, id: &str, cx: &gpui::App) -> Option<TemplateInfo> {
        self.screens.templates.as_ref()?.read(cx).mine.iter().find(|t| t.id == id).cloned()
    }

    /// At once, with «Deshacer».
    fn tpl_delete(&mut self, id: &str, cx: &mut Context<Self>) {
        let (Some(info), Some(w)) = (self.tpl_info(id, cx), self.writer.clone()) else { return };
        let gone = id.to_string();
        let rx = w.run_job("template: delete", move |s| {
            let body = s.template_body(&gone)?;
            s.delete_template(&gone)?;
            Ok(body)
        });
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(web_time::Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| {
                this.templates_refresh(cx);
                let Ok(Ok(body)) = r else { return this.toast_error(tr!("tpl-err-timeout"), cx) };
                let undo = body.map(|b| {
                    let f: crate::toasts::ToastFn = std::rc::Rc::new(move |this: &mut FolioApp, cx: &mut Context<FolioApp>| this.tpl_put(info.clone(), b.clone(), cx));
                    f
                });
                let label = tr!("common-undo");
                this.toast(tr!("tpl-deleted"), ToastTone::Neutral, undo.map(|f| (label.as_str(), f)), cx);
            })
            .ok();
        })
        .detach();
    }

    fn tpl_put(&mut self, i: TemplateInfo, body: TemplateBody, cx: &mut Context<Self>) {
        let Some(w) = self.writer.clone() else { return };
        let rx = w.run_job("template: put", move |s| s.put_template(Some(&i.id), &i.name, i.emoji.as_deref(), &i.category, &i.description, &body));
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(web_time::Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| {
                match r {
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => this.toast_error(tr!("tpl-err", error = e), cx),
                    Err(_) => this.toast_error(tr!("tpl-err-timeout"), cx),
                }
                this.templates_refresh(cx);
            })
            .ok();
        })
        .detach();
    }

    fn tpl_export(&mut self, id: &str, cx: &mut Context<Self>) {
        let (Some(info), Some(db)) = (self.tpl_info(id, cx), self.db.clone()) else { return };
        let name: String = info.name.chars().map(|c| if c.is_alphanumeric() || " -_()".contains(c) { c } else { '-' }).collect();
        let forced = std::env::var_os("FOLIO_TEST_SAVE_TEMPLATE").map(PathBuf::from).filter(|_| cfg!(debug_assertions));
        let ask = forced.is_none().then(|| crate::picker::new_path(cx, &dirs::document_dir().unwrap_or_default(), Some(&format!("{}.{EXT}", name.trim()))));
        cx.spawn(async move |this, cx| {
            let to = match (forced, ask) {
                (Some(p), _) => Some(p),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten(),
                _ => None,
            };
            let Some(to) = to else { return };
            let r = cx
                .background_spawn(async move {
                    let body = crate::opener::open_reader(&db)?.template_body(&info.id)?.ok_or_else(|| anyhow::anyhow!("unreadable template"))?;
                    anyhow::Ok(folio_store::fs::write(&to, folio_store::template_to_file(&info, &body)?)?)
                })
                .await;
            this.update(cx, |this, cx| match r {
                Ok(()) => this.toast_info(tr!("tpl-exported"), cx),
                Err(e) => this.toast_error(tr!("tpl-err", error = e.to_string()), cx),
            })
            .ok();
        })
        .detach();
    }

    /// «Importar…»: `.folio-template` files.
    fn tpl_import(&mut self, cx: &mut Context<Self>) {
        let Some(w) = self.writer.clone() else { return };
        let forced = std::env::var_os("FOLIO_TEST_PICK_TEMPLATE").map(|p| vec![PathBuf::from(p)]).filter(|_| cfg!(debug_assertions));
        let ask = forced.is_none().then(|| crate::picker::paths(cx, PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some(tr!("tpl-import").into()) }));
        cx.spawn(async move |this, cx| {
            let files = match (forced, ask) {
                (Some(v), _) => v,
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten().unwrap_or_default(),
                _ => return,
            };
            if files.is_empty() {
                return;
            }
            let rx = w.run_job("template: import", move |s| {
                let (mut n, mut bad) = (0, 0);
                for f in &files {
                    match folio_store::fs::read(f).ok().as_deref().and_then(folio_store::template_from_file) {
                        // (an id of its own: the same file twice is two)
                        Some((i, body)) => {
                            s.put_template(None, &i.name, i.emoji.as_deref(), &i.category, &i.description, &body)?;
                            n += 1;
                        }
                        None => bad += 1,
                    }
                }
                Ok((n, bad))
            });
            let r = cx.background_spawn(async move { rx.recv_timeout(web_time::Duration::from_secs(60)) }).await;
            this.update(cx, |this, cx| {
                this.templates_refresh(cx);
                match r {
                    Ok(Ok((_, bad))) if bad > 0 => this.toast_error(tr!("tpl-err-file", count = bad), cx),
                    Ok(Ok((n, _))) => this.toast_info(tr!("tpl-imported", count = n), cx),
                    Ok(Err(e)) => this.toast_error(tr!("tpl-err", error = e), cx),
                    Err(_) => this.toast_error(tr!("tpl-err-timeout"), cx),
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn tpl_overlay(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.tpl.presence.0.mounted() {
            return None;
        }
        let t = tokens(cx).clone();
        let label = |s: String| div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_secondary).child(s);
        let step = self.tpl.step.as_ref()?;
        let (mut d, ok) = match step {
            Step::Use { name, emoji, category, body, docs, into } => {
                let theme = cx.global::<crate::theme::Theme>();
                let page = &body.pages[0];
                let sheet = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(t.space_1)
                    .p(t.space_5)
                    .rounded(t.radius_lg)
                    .border_1()
                    .border_color(t.border)
                    .bg(t.bg_content)
                    .child(div().pb(t.space_2).font_family(t.title_family()).text_size(t.text_h2).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(page.title.clone()))
                    .children(docs.iter().map(|b| crate::history_view::read_only_block(b, theme, false)));
                let under = body.pages.len() - 1;
                let d = Dialog::new(folio_core::icon::named(emoji.as_deref(), name))
                .subtitle(if under > 0 { tr!("tpl-sub-pages", category = category_name(category), count = under) } else { category_name(category) })
                .child(div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("tpl-into", name = into.1.as_str())))
                .child(sheet);
                (d, tr!("tpl-use"))
            }
            step => {
                let me = cx.weak_entity();
                let names = CATEGORIES.iter().map(|c| (SharedString::from(category_name(c)), None)).collect();
                let pick = Segmented::new("tpl-category", names, self.tpl.category).on_select({
                    let me = me.clone();
                    move |i, _, cx| {
                        me.update(cx, |this, cx| {
                            this.tpl.category = i;
                            cx.notify();
                        })
                        .ok();
                    }
                });
                let group = |l: String, e: AnyElement| div().w_full().flex().flex_col().gap(t.space_2).pb(t.space_2).child(label(l)).child(e);
                let save = matches!(step, Step::Save { .. });
                let mut d = Dialog::new(if save { tr!("tpl-save-title") } else { tr!("tpl-rename-title") })
                    .children(self.tpl.name.as_ref().map(|(f, _)| group(tr!("tpl-name"), f.clone().into_any_element())))
                    .child(group(tr!("tpl-category"), pick.into_any_element()));
                if let Step::Save { kids: true, with_kids, .. } = step {
                    d = d.child(CheckRow::new("tpl-kids", *with_kids, tr!("tpl-with-kids")).on_change(move |v, _, cx| {
                        me.update(cx, |this, cx| {
                            if let Some(Step::Save { with_kids, .. }) = &mut this.tpl.step {
                                *with_kids = v;
                            }
                            cx.notify();
                        })
                        .ok();
                    }));
                }
                (d, tr!("common-save"))
            }
        };
        d = d
            .width(px(520.))
            .leaving(!self.tpl.presence.0.is_open())
            .epoch(self.tpl.presence.0.epoch())
            .action(DialogButton::new(tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.tpl_close(cx))))
            .action(DialogButton::new(ok).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.tpl_accept(cx))))
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.tpl_close(cx)));
        Some(div().absolute().top_0().left_0().size_full().child(crate::ask::aside(d, true, &t)).into_any_element())
    }
}

impl TemplatesPage {
    fn tell(&self, f: impl FnOnce(&mut FolioApp, &mut Context<FolioApp>) + 'static, cx: &mut Context<Self>) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            app.update(cx, f).ok();
        });
    }

    fn card(id: String, emoji: Option<&str>, name: String, detail: String, more: Option<AnyElement>, t: &Tokens) -> folio_ui::Tap {
        let icon = match emoji {
            Some(e) => div().text_size(t.text_h2).line_height(t.text_h2 * 1.3).child(folio_ui::Glyph::new(e.to_string()).size(t.text_h2)).into_any_element(),
            None => div().h(t.text_h2 * 1.3).flex().items_center().child(Icon::new(IconName::FileText).size(t.icon_lg).color(t.text_muted)).into_any_element(),
        };
        tap(SharedString::from(id))
            .group("tpl-card")
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(t.space_1)
            .p(t.space_4)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .hover({
                let c = t.surface_hover;
                move |s| s.bg(c)
            })
            .cursor_pointer()
            .child(div().w_full().flex().justify_between().child(icon).children(more))
            .child(div().w_full().truncate().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(name))
            .child(div().w_full().text_size(t.text_sm).text_color(t.text_muted).child(detail))
    }

    /// Rows of as many cards as fit.
    fn grid(cards: Vec<AnyElement>, columns: usize, t: &Tokens) -> gpui::Div {
        let mut out = div().w_full().flex().flex_col().gap(t.space_3);
        let mut cards = cards.into_iter().peekable();
        while cards.peek().is_some() {
            let mut row = div().w_full().flex().gap(t.space_3);
            for _ in 0..columns {
                row = row.child(cards.next().unwrap_or_else(|| div().flex_1().min_w_0().px(t.space_4).border_1().border_color(gpui::transparent_black()).into_any_element()));
            }
            out = out.child(row);
        }
        out
    }
}

impl Render for TemplatesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let phone = t.phone.is_some();
        let q = folio_core::fold(self.query.read(cx).value().trim());
        let fits = |category: &str, words: &str| self.category.is_none_or(|c| c == category) && (q.is_empty() || folio_core::fold(words).contains(&q));
        let mut mine = Vec::new();
        for i in self.mine.iter().filter(|i| fits(&i.category, &format!("{} {}", i.name, i.description))) {
            let id = i.id.clone();
            let more = IconButton::new(SharedString::from(format!("tpl-more-{id}")), IconName::Ellipsis).sm().tooltip(tr!("shell-chrome-more-options")).on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                cx.stop_propagation();
                let w = tokens(cx).menu_width;
                let at = gpui::point((ev.position().x + px(12.)).min(window.viewport_size().width) - w, ev.position().y + px(16.));
                let kind = MenuKind::Template(id.clone());
                this.tell(move |a, cx| a.open_menu(kind, at, cx), cx);
            }));
            let facts = [Some(category_name(&i.category)).filter(|c| !c.is_empty()), Some(tr!("tpl-blocks", count = i.blocks))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let info = i.clone();
            mine.push(
                Self::card(format!("tpl-{}", i.id), i.emoji.as_deref(), if i.name.is_empty() { tr!("common-untitled") } else { i.name.clone() }, facts, Some(more.into_any_element()), &t)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let info = info.clone();
                        this.tell(move |a, cx| a.tpl_pick(info, cx), cx);
                    }))
                    .into_any_element(),
            );
        }
        let ours: Vec<AnyElement> = builtin::ALL
            .iter()
            .filter(|b| fits(b.category, &format!("{} {}", b.name(), b.description())))
            .map(|b| {
                Self::card(format!("tpl-folio-{}", b.id), Some(b.emoji), b.name(), b.description(), None, &t)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let today = crate::clock::Clock::now().today();
                        let day = crate::clock::short_date(today, i64::from(folio_store::queries::civil_from_days(today).0));
                        this.tell(move |a, cx| a.tpl_preview(b.name(), Some(b.emoji.into()), b.category.into(), b.body(&day), cx), cx);
                    }))
                    .into_any_element()
            })
            .collect();
        let columns = match window.viewport_size().width - if phone { px(0.) } else { t.sidebar } {
            w if w < px(560.) => 1,
            w if w < px(900.) => 2,
            _ => 3,
        };
        let none = mine.is_empty() && ours.is_empty();
        let group = |title: String, cards: Vec<AnyElement>| {
            (!cards.is_empty()).then(|| {
                let title = div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_muted).child(title);
                div().w_full().flex().flex_col().gap(t.space_2).child(title).child(Self::grid(cards, columns, &t))
            })
        };
        let import = Button::new("tpl-import", tr!("tpl-import")).outline().icon(IconName::Download).on_click(cx.listener(|this, _, _, cx| this.tell(|a, cx| a.tpl_import(cx), cx)));
        let mut chips = div().flex().flex_wrap().items_center().gap(t.space_1_5).child(Chip::new(tr!("tpl-cat-all")).selected(self.category.is_none()).on_click("tpl-chip-all", cx.listener(|this, _, _, cx| {
            this.category = None;
            cx.notify();
        })));
        for c in CATEGORIES {
            chips = chips.child(Chip::new(category_name(c)).selected(self.category == Some(c)).on_click(SharedString::from(format!("tpl-chip-{c}")), cx.listener(move |this, _, _, cx| {
                this.category = Some(c);
                cx.notify();
            })));
        }
        // (on a phone the bar over it says it)
        let title = div().flex_1().min_w_0().when(!phone, |d| d.child(div().font_family(t.title_family()).text_size(t.text_h2 * 1.3).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(tr!("tpl-title"))));
        let bar = div().w_full().flex().flex_wrap().items_center().gap(t.space_3).child(div().w(px(270.)).max_w_full().child(self.query.clone())).child(chips);
        div().id("tpl-scroll").size_full().overflow_y_scroll().child(
            div()
                .w_full()
                .max_w(px(1080.))
                .mx_auto()
                .px(if phone { t.space_4 } else { t.space_6 })
                .py(t.space_6)
                .flex()
                .flex_col()
                .gap(t.space_5)
                .child(div().w_full().flex().items_center().child(title).child(import))
                .child(bar)
                .children(group(tr!("tpl-mine"), mine))
                .children(group(tr!("tpl-ours"), ours))
                .children(none.then(|| fade_in(div().text_color(t.text_muted).child(tr!("tpl-none")), "tpl-none", &t))),
        )
    }
}
