//! «Libretas», a tab like a page's: the notebooks of this computer and of the account, to open, bring, export or
//! delete them. Deleting goes to the trash at once and can be undone; what cannot is asked in its own row.
//! What talks to the account (the list, the downloads, the passwords) is in `notebooks_dialog.rs`.

use std::rc::Rc;
use web_time::Duration;

use folio_cloud_proto::Uuid;
use folio_i18n::tr;
use folio_sync::CloudNotebook;
use folio_ui::forms::SettingsGroup;
use folio_ui::motion::fade_in;
use folio_ui::overlays::{Menu, MenuItem, MenuSeparator};
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, Chip};
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Entity, FontWeight, Render, SharedString, Subscription, Task, WeakEntity, Window, div, px};

use super::notebooks_dialog::{CloudNotebooks, Load, fold_away, name_of, tile};
use super::sync_dialog::space_label;
use crate::app::{FolioApp, MenuKind};
use crate::notebooks::{self, NotebookInfo};
use crate::screens::MainView;

/// How long «Deshacer» is offered.
const UNDO: Duration = Duration::from_secs(8);

struct Local {
    info: NotebookInfo,
    encrypted: bool,
    /// None until it has been measured.
    bytes: Option<u64>,
}

pub struct NotebooksPage {
    app: WeakEntity<FolioApp>,
    list: Entity<CloudNotebooks>,
    local: Vec<Local>,
    /// The trash is shown in place of the list.
    in_trash: bool,
    /// The one in the trash being asked about, in its row.
    asking: Option<String>,
    /// A row folding away.
    folding: Option<String>,
    epoch: usize,
    sizes: Option<Task<()>>,
    fold: Option<Task<()>>,
    _sub: Subscription,
}

impl FolioApp {
    /// «Administrar libretas…».
    pub(crate) fn show_notebooks(&mut self, cx: &mut Context<Self>) {
        if self.db.is_none() || self.is_locked() {
            return;
        }
        self.show_main(MainView::Notebooks, cx);
    }

    /// Bring `nb` to this computer, seen in the tab.
    pub(crate) fn add_cloud_notebook(&mut self, nb: CloudNotebook, cx: &mut Context<Self>) {
        self.show_main(MainView::Notebooks, cx);
        if let Some(v) = self.screens.notebooks.clone() {
            v.update(cx, |v, cx| v.list.update(cx, |l, cx| l.add(nb, cx)));
        }
    }

    /// The tab is about to be shown: made the first time, read again after that.
    pub(crate) fn open_notebooks_view(&mut self, cx: &mut Context<Self>) {
        self.bk.trash = self.data_dir_for_menu().map(|d| notebooks::list_trash(&d)).unwrap_or_default();
        let list = self.cloud_list_for_tab(cx);
        if self.screens.notebooks.is_none() {
            let app = cx.weak_entity();
            self.screens.notebooks = Some(cx.new(|cx| NotebooksPage {
                app,
                _sub: cx.observe(&list, |_, _, cx| cx.notify()),
                list,
                local: Vec::new(),
                in_trash: false,
                asking: None,
                folding: None,
                epoch: 0,
                sizes: None,
                fold: None,
            }));
        }
        self.notebooks_refresh(cx);
    }

    /// Read again which notebooks there are, if their tab is open.
    pub(crate) fn notebooks_refresh(&mut self, cx: &mut Context<Self>) {
        let (Some(v), Some(data)) = (self.screens.notebooks.clone(), self.data_dir_for_menu()) else { return };
        let now = notebooks::list(&data);
        v.update(cx, |v, cx| v.set_local(now, cx));
    }

    /// The × of the tab, or its notebook closed.
    pub(crate) fn close_notebooks_tab(&mut self, cx: &mut Context<Self>) {
        if self.screens.notebooks.take().is_none() {
            return;
        }
        self.cloud_list_leave_tab(cx);
        if self.screens.main == MainView::Notebooks {
            self.show_main(MainView::Page, cx);
        }
        cx.notify();
    }

    /// To the trash, at once, with «Deshacer».
    pub(crate) fn trash_notebook(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(data) = self.data_dir_for_menu() else { return };
        let Some(nb) = notebooks::list(&data).into_iter().find(|n| n.id == id) else { return };
        let open = self.notebook_id.as_deref() == Some(id);
        if self.in_memory || self.sec.busy {
            return;
        }
        if open {
            if self.meet.busy() {
                self.toast_info(tr!("data-backup-meeting-running"), cx);
                return;
            }
            self.bk.stop_job();
            self.close_settings_tab(cx);
            self.close_notebook(cx);
        }
        // The sync of the notebooks that are not open holds their file.
        self.cloud.update(cx, |c, _| c.reserve(&nb.db));
        crate::keys::forget(&nb.db);
        // Desbloqueo rápido is revoked: the system's entries go now; the header's slots are useless without
        // them and are tidied away if the notebook comes back from the trash and is unlocked.
        let quick = crate::quick_unlock::entries_of(&nb.db);
        if !quick.is_empty() {
            cx.background_spawn(async move { crate::quick_unlock::delete_entries(quick) }).detach();
        }
        match notebooks::move_to_trash(&data, id, notebooks::now_ms()) {
            Ok(()) => {
                self.bk.trash = notebooks::list_trash(&data);
                if let Some(v) = &self.screens.notebooks {
                    v.update(cx, |v, cx| v.fold(id, cx));
                }
                let back = id.to_string();
                let undo: crate::toasts::ToastFn = Rc::new(move |this, cx| this.untrash_notebook(&back, open, cx));
                self.toast_until_pressed(tr!("shell-notebooks-trashed", name = nb.name.as_str()), IconName::Trash2, tr!("common-undo"), undo, UNDO, cx);
            }
            Err(e) => {
                self.cloud.update(cx, |c, _| c.unreserve(&nb.db));
                crate::diag::warn("notebooks: could not move one to the trash", &[("error", crate::diag::err(&e))]);
                self.toast_error(tr!("data-backup-nb-trash-failed", name = nb.name.as_str(), error = e.to_string().as_str()), cx);
            }
        }
        if open {
            self.notebook_name = "".into();
            let startup = crate::opener::Startup { source: crate::opener::Source::MostRecent, open_largest: false, data_dir: self.data_dir.clone() };
            self.start_notebook(startup, cx);
        }
        cx.notify();
    }

    fn untrash_notebook(&mut self, id: &str, open: bool, cx: &mut Context<Self>) {
        let Some(data) = self.data_dir_for_menu() else { return };
        if let Err(e) = notebooks::restore_from_trash(&data, id) {
            crate::diag::warn("notebooks: could not undo", &[("error", crate::diag::err(&e))]);
            self.toast_error(e.to_string(), cx);
            return;
        }
        self.bk.trash = notebooks::list_trash(&data);
        if let Some(nb) = notebooks::list(&data).into_iter().find(|n| n.id == id) {
            self.cloud.update(cx, |c, _| c.unreserve(&nb.db));
        }
        if open {
            // (with it as the only one, the screen that makes a notebook is up)
            self.leave_create_flow(cx);
            self.switch_notebook(id, cx);
        }
        self.notebooks_refresh(cx);
        cx.notify();
    }

    /// The «…» of a row: `local` is its id on this computer, `cloud` the one it has in the account.
    pub(crate) fn notebook_row_menu(&self, local: Option<String>, cloud: Option<Uuid>, cx: &mut Context<Self>) -> Menu {
        let mut menu = Menu::new().width(tokens(cx).menu_width);
        let open = local.is_some() && self.notebook_id == local;
        if open {
            if self.cloud.read(cx).account().is_some() {
                menu = menu.entry(MenuItem::new(folio_i18n::tr_static!("cloud-share-menu")).icon(IconName::Users).on_click(cx.listener(|this, _, _, cx| {
                    this.close_menu(cx);
                    this.cloud_share_open(cx);
                })));
            }
            menu = menu
                .entry(MenuItem::new(folio_i18n::tr_static!("shell-notebooks-export")).icon(IconName::Upload).on_click(cx.listener(|this, _, _, cx| {
                    this.close_menu(cx);
                    this.open_export(None, cx);
                })))
                .entry(MenuSeparator);
        }
        if let Some(id) = local {
            menu = menu.entry(MenuItem::new(folio_i18n::tr_static!("common-delete")).icon(IconName::Trash2).danger(true).on_click(cx.listener(move |this, _, _, cx| {
                this.close_menu(cx);
                this.trash_notebook(&id, cx);
            })));
        }
        let mine = cloud.and_then(|id| self.cloud_listed(id, cx)).filter(|n| n.owned);
        if let Some(nb) = mine {
            menu = menu.entry(MenuItem::new(folio_i18n::tr_static!("cloud-set-list-delete")).icon(IconName::CloudOff).danger(true).on_click(cx.listener(move |this, _, _, cx| {
                this.close_menu(cx);
                this.cloud_list_delete(nb.clone(), cx);
            })));
        }
        menu
    }

    /// «Importar».
    pub(crate) fn notebook_import_menu(&self, cx: &mut Context<Self>) -> Menu {
        let mut menu = Menu::new()
            .width(tokens(cx).menu_width)
            .entry(MenuItem::new(folio_i18n::tr_static!("shell-notebooks-import-notebook")).icon(IconName::BookOpen).on_click(cx.listener(|this, _, _, cx| {
                this.close_menu(cx);
                this.open_import_new(cx);
            })))
            .entry(MenuItem::new(folio_i18n::tr_static!("shell-notebooks-import-backup")).icon(IconName::History).on_click(cx.listener(|this, _, _, cx| {
                this.close_menu(cx);
                this.pick_backup_file(cx);
            })));
        if !self.in_memory {
            menu = menu.entry(MenuItem::new(folio_i18n::tr_static!("shell-notebooks-import-pages")).icon(IconName::FileText).on_click(cx.listener(|this, _, _, cx| {
                this.close_menu(cx);
                this.open_import(cx);
            })));
        }
        if self.cloud.read(cx).account().is_some() || !self.in_memory {
            menu = menu.entry(MenuItem::new(folio_i18n::tr_static!("cloud-share-paste")).icon(IconName::Link).on_click(cx.listener(|this, _, _, cx| {
                this.close_menu(cx);
                this.cloud_invitation_open(None, cx);
            })));
        }
        if self.impex_summary_available(cx) {
            menu = menu.entry(MenuSeparator).entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-view-the-last-summary")).icon(IconName::ListChecks).on_click(cx.listener(|this, _, _, cx| {
                this.close_menu(cx);
                this.reopen_impex(cx);
            })));
        }
        menu
    }
}

impl NotebooksPage {
    fn set_local(&mut self, now: Vec<NotebookInfo>, cx: &mut Context<Self>) {
        let before = std::mem::take(&mut self.local);
        self.local = now
            .into_iter()
            .map(|info| Local { encrypted: crate::keys::is_encrypted(&info.db), bytes: before.iter().find(|b| b.info.id == info.id).and_then(|b| b.bytes), info })
            .collect();
        let dirs: Vec<_> = self.local.iter().map(|l| (l.info.id.clone(), l.info.dir.clone())).collect();
        let sizes = cx.background_spawn(async move { dirs.into_iter().map(|(id, d)| (id, notebooks::size(&d))).collect::<Vec<_>>() });
        self.sizes = Some(cx.spawn(async move |this, cx| {
            let sizes = sizes.await;
            this.update(cx, |this, cx| {
                for (id, n) in sizes {
                    if let Some(l) = this.local.iter_mut().find(|l| l.info.id == id) {
                        l.bytes = Some(n);
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// The row of a deleted notebook leaves.
    fn fold(&mut self, id: &str, cx: &mut Context<Self>) {
        self.folding = Some(id.to_string());
        let hold = tokens(cx).motion_slow;
        self.fold = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold).await;
            let app = this.update(cx, |this, _| {
                this.folding = None;
                this.app.clone()
            });
            if let Ok(app) = app {
                app.update(cx, |a, cx| a.notebooks_refresh(cx)).ok();
            }
        }));
        cx.notify();
    }

    /// Something for the app to do. It may come back to this page (`notebooks_refresh`) or drop it, so never
    /// while the page is being updated.
    fn tell(&self, f: impl FnOnce(&mut FolioApp, &mut Context<FolioApp>) + 'static, cx: &mut Context<Self>) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            app.update(cx, f).ok();
        });
    }

    fn turn(&mut self, in_trash: bool, cx: &mut Context<Self>) {
        self.in_trash = in_trash;
        self.asking = None;
        self.epoch += 1;
        cx.notify();
    }

    /// One row: icon, name, a line of facts, and what can be done.
    fn row(icon: IconName, name: SharedString, lock: bool, facts: String, controls: AnyElement, t: &Tokens) -> gpui::Div {
        let phone = t.phone.is_some();
        div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .when(phone, |d| d.flex_wrap().gap_y(t.space_2))
            .px(t.space_4)
            .py(t.space_3)
            .child(tile(icon, t))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_1_5)
                            .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(name))
                            .when(lock, |d| d.child(Icon::new(IconName::Lock).size(t.icon_xs).color(t.text_faint))),
                    )
                    .child(div().text_size(t.text_sm).text_color(t.text_muted).child(facts)),
            )
            .child(controls)
    }

    fn more(&self, key: &str, local: Option<String>, cloud: Option<Uuid>, cx: &mut Context<Self>) -> AnyElement {
        IconButton::new(SharedString::from(format!("nbs-more-{key}")), IconName::Ellipsis)
            .sm()
            .tooltip(tr!("shell-chrome-more-options"))
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                let w = tokens(cx).menu_width;
                let at = gpui::point((ev.position().x + px(12.)).min(window.viewport_size().width) - w, ev.position().y + px(16.));
                let kind = MenuKind::NotebookRow { local: local.clone(), cloud };
                this.tell(move |a, cx| a.open_menu(kind, at, cx), cx);
            }))
            .into_any_element()
    }

    fn local_row(&self, l: &Local, cloud: Option<&CloudNotebook>, open: Option<&str>, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let id = l.info.id.clone();
        let mut facts = vec![match cloud {
            Some(_) => tr!("shell-notebooks-synced"),
            None => tr!("shell-notebooks-local"),
        }];
        facts.extend(l.bytes.map(space_label));
        let state = if open == Some(id.as_str()) {
            Chip::new(tr!("shell-notebooks-open")).icon(IconName::Check).into_any_element()
        } else {
            let id = id.clone();
            Button::new(SharedString::from(format!("nbs-open-{id}")), tr!("common-open"))
                .sm()
                .on_click(cx.listener(move |this, _, _, cx| {
                    let id = id.clone();
                    this.tell(move |a, cx| a.switch_notebook(&id, cx), cx);
                }))
                .into_any_element()
        };
        let controls = div().flex().flex_none().items_center().gap(t.space_1).child(state).child(self.more(&id, Some(id.clone()), cloud.map(|c| c.id), cx)).into_any_element();
        let icon = if cloud.is_some_and(|c| !c.owned) { IconName::Users } else { IconName::BookOpen };
        let row = Self::row(icon, l.info.name.clone().into(), l.encrypted, facts.join(" · "), controls, t);
        fold_away(row, self.folding.as_deref() == Some(id.as_str()), SharedString::from(format!("nbs-fold-{id}")), t)
    }

    fn cloud_row(&self, nb: &CloudNotebook, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let bring = self.list.update(cx, |l, cx| l.bring(nb, tr!("shell-notebooks-bring"), t, cx));
        let mut controls = div().flex().flex_none().items_center().gap(t.space_1).child(bring);
        if nb.owned {
            controls = controls.child(self.more(&nb.id.to_string(), None, Some(nb.id), cx));
        }
        let facts = [tr!("shell-notebooks-cloud"), space_label(nb.bytes)].join(" · ");
        let gone = self.list.read(cx).folding == Some(nb.id);
        let row = Self::row(if nb.owned { IconName::Cloud } else { IconName::Users }, name_of(nb).into(), nb.own_password, facts, controls.into_any_element(), t);
        fold_away(row, gone, SharedString::from(format!("nbs-cfold-{}", nb.id)), t)
    }

    fn group(title: String, rows: Vec<AnyElement>, t: &Tokens) -> Option<AnyElement> {
        if rows.is_empty() {
            return None;
        }
        let mut g = SettingsGroup::new();
        for r in rows {
            g = g.row(r);
        }
        let title = div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_muted).child(title);
        Some(div().w_full().flex().flex_col().gap(t.space_2).child(title).child(g).into_any_element())
    }

    fn all(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (open, signed) = self.app.read_with(cx, |a, cx| (a.notebook_id.clone(), a.cloud.read(cx).account().is_some())).unwrap_or_default();
        // The account's, and which of them is each one here.
        let (clouds, here, teams, problem, waiting) = {
            let l = self.list.read(cx);
            let clouds = l.list.ready().cloned().unwrap_or_default();
            let here: Vec<(Uuid, String)> = l.here.iter().map(|(id, i)| (*id, i.id.clone())).collect();
            let problem = if let Load::Failed(e) = &l.list { Some(e.clone()) } else { None };
            (clouds, here, l.teams.clone(), problem.filter(|_| signed), signed && matches!(l.list, Load::Waiting))
        };
        // Mine, those of each team, and those somebody shares.
        let mut groups: Vec<Vec<AnyElement>> = (0..teams.len() + 2).map(|_| Vec::new()).collect();
        let last = teams.len() + 1;
        let place = |c: Option<&CloudNotebook>| match c {
            Some(c) if !c.owned => c.team.and_then(|of| teams.iter().position(|(id, _)| *id == of)).map_or(last, |i| i + 1),
            _ => 0,
        };
        for l in &self.local {
            let c = here.iter().find(|(_, id)| *id == l.info.id).and_then(|(id, _)| clouds.iter().find(|c| c.id == *id));
            let row = self.local_row(l, c, open.as_deref(), t, cx);
            groups[place(c)].push(row);
        }
        // Those of the account that are not here, and can come without being asked for anything.
        let away: Vec<CloudNotebook> = clouds.iter().filter(|c| !c.own_password && !here.iter().any(|(id, local)| *id == c.id && self.local.iter().any(|l| l.info.id == *local))).cloned().collect();
        for c in clouds.iter().filter(|c| !here.iter().any(|(id, local)| *id == c.id && self.local.iter().any(|l| l.info.id == *local))) {
            let row = self.cloud_row(c, t, cx);
            groups[place(Some(c))].push(row);
        }
        let bin = self.app.read_with(cx, |a, _| a.bk.trash.len()).unwrap_or(0);
        let bar = div()
            .flex()
            .flex_wrap()
            .gap(t.space_2)
            .child(Button::new("nbs-new", tr!("shell-notebooks-new")).primary().icon(IconName::Plus).on_click(cx.listener(|this, _, _, cx| {
                this.tell(|a, cx| a.show_onboarding(false, cx), cx);
            })))
            .child(Button::new("nbs-import", tr!("shell-notebooks-import")).outline().icon(IconName::Download).on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                let at = gpui::point(ev.position().x - px(24.), ev.position().y + px(18.));
                this.tell(move |a, cx| a.open_menu(MenuKind::NotebookImport, at, cx), cx);
            })))
            .when(away.len() > 1, |d| {
                d.child(Button::new("nbs-every", tr!("shell-notebooks-add-all", count = away.len() as i64)).outline().icon(IconName::Cloud).on_click(cx.listener(move |this, _, _, cx| {
                    let away = away.clone();
                    this.list.update(cx, |l, cx| {
                        for nb in away {
                            l.add(nb, cx);
                        }
                    });
                })))
            })
            .when(bin > 0, |d| {
                d.child(Button::new("nbs-bin", tr!("shell-notebooks-trash", count = bin)).ghost().icon(IconName::Trash2).on_click(cx.listener(|this, _, _, cx| this.turn(true, cx))))
            });
        let note = if let Some(e) = problem {
            Some(
                fade_in(
                    div().flex().items_center().gap(t.space_2).text_size(t.text_sm).text_color(t.text_muted).child(Icon::new(IconName::CloudOff).size(t.icon_sm).color(t.text_muted)).child(div().flex_1().min_w_0().child(e)).child(
                        Button::new("nbs-retry", tr!("common-retry")).sm().ghost().on_click(cx.listener(|this, _, _, cx| this.list.update(cx, |l, cx| l.load(cx)))),
                    ),
                    "nbs-failed",
                    t,
                )
                .into_any_element(),
            )
        } else if waiting {
            Some(
                fade_in(div().flex().items_center().gap(t.space_2).text_size(t.text_sm).text_color(t.text_muted).child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.text_muted).spin(true)).child(tr!("common-loading")), "nbs-wait", t)
                    .into_any_element(),
            )
        } else {
            None
        };
        let titles = std::iter::once(tr!("shell-notebooks-mine")).chain(teams.iter().map(|(_, name)| name.clone())).chain(std::iter::once(tr!("shell-notebooks-shared")));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space_6)
            .child(bar)
            .children(titles.zip(groups).filter_map(|(title, rows)| Self::group(title, rows, t)))
            .children(note)
            .into_any_element()
    }

    fn trash(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let offset = crate::clock::Clock::now().offset_ms;
        let day = |ms: u64| crate::backups::date_time_label(ms as i64, offset);
        let bin = self.app.read_with(cx, |a, _| a.bk.trash.clone()).unwrap_or_default();
        let mut g = SettingsGroup::new();
        for n in &bin {
            let key = |k: &str| SharedString::from(format!("nbs-{k}-{}", n.id));
            let id = n.id.clone();
            if self.asking.as_ref() == Some(&n.id) {
                let gone = n.clone();
                let buttons = div()
                    .flex()
                    .flex_none()
                    .gap(t.space_2)
                    .child(Button::new(key("no"), tr!("common-cancel")).sm().on_click(cx.listener(|this, _, _, cx| {
                        this.asking = None;
                        cx.notify();
                    })))
                    .child(Button::new(key("yes"), tr!("common-delete")).sm().danger().on_click(cx.listener(move |this, _, _, cx| {
                        this.asking = None;
                        let gone = gone.clone();
                        this.tell(
                            |a, cx| {
                                a.bk.purge_target = Some(gone);
                                a.do_purge(cx);
                            },
                            cx,
                        );
                        cx.notify();
                    })))
                    .into_any_element();
                let row = Self::row(IconName::Trash2, tr!("shell-notebooks-purge", name = n.name.as_str()).into(), false, tr!("shell-notebooks-purge-sub"), buttons, t).bg(t.danger_soft).rounded(t.radius_lg);
                g = g.row(fade_in(row, key("ask"), t));
                continue;
            }
            let ask = id.clone();
            let buttons = div()
                .flex()
                .flex_none()
                .gap(t.space_1)
                .child(Button::new(key("back"), tr!("data-backup-restore-short")).sm().on_click(cx.listener(move |this, _, _, cx| {
                    let id = id.clone();
                    this.tell(
                        move |a, cx| {
                            a.restore_trashed(&id, cx);
                            a.notebooks_refresh(cx);
                        },
                        cx,
                    );
                    cx.notify();
                })))
                .child(IconButton::new(key("purge"), IconName::Trash2).sm().tooltip(tr!("data-backup-purge-confirm")).on_click(cx.listener(move |this, _, _, cx| {
                    this.asking = Some(ask.clone());
                    cx.notify();
                })))
                .into_any_element();
            let facts = tr!("data-backup-trash-row", deleted = day(n.trashed_ms).as_str(), purge = day(n.purge_at_ms()).as_str());
            g = g.row(fade_in(Self::row(IconName::BookOpen, n.name.clone().into(), n.encrypted, facts, buttons, t), key("row"), t));
        }
        let back = Button::new("nbs-back", tr!("shell-notebooks-title")).ghost().icon(IconName::ArrowLeft).on_click(cx.listener(|this, _, _, cx| this.turn(false, cx)));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space_4)
            .child(div().flex().child(back))
            .child(if bin.is_empty() { div().text_color(t.text_muted).child(tr!("data-backup-trash-empty")).into_any_element() } else { g.into_any_element() })
            .into_any_element()
    }
}

impl Render for NotebooksPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let title = if self.in_trash { tr!("data-backup-trash") } else { tr!("shell-notebooks-title") };
        let body = if self.in_trash { self.trash(&t, cx) } else { self.all(&t, cx) };
        let phone = t.phone.is_some();
        div().id("nbs-scroll").size_full().overflow_y_scroll().child(
            div()
                .w_full()
                .max_w(t.content_max_width)
                .mx_auto()
                .px(if phone { t.space_4 } else { t.space_6 })
                .py(t.space_6)
                .flex()
                .flex_col()
                .gap(t.space_4)
                // (on a phone the bar over it says it)
                .when(!phone || self.in_trash, |d| {
                    d.child(div().font_family(t.title_family()).text_size(t.text_h2 * 1.3).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title))
                })
                .child(fade_in(div().w_full().child(body), SharedString::from(format!("nbs-{}", self.epoch)), &t)),
        )
    }
}
