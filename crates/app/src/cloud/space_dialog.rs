//! «Espacio»: what takes the account's space, notebook by notebook, and how to make room.

use std::collections::BTreeMap;
use web_time::Duration;

use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::{CleanWhat, NotebookSpace, SpaceReport};
use folio_i18n::tr;
use folio_sync::CloudNotebook;
use folio_ui::forms::{SettingsGroup, SettingsRow};
use folio_ui::motion::{Presence, glided};
use folio_ui::overlays::Dialog;
use folio_ui::prelude::*;
use folio_ui::{Tokens, tap, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, EventEmitter, FocusHandle, FontWeight, Hsla, Render, SharedString, Subscription, Task, WeakEntity, Window, div, px, relative};

use super::account_dialog::parts;
use super::copies::copy_row;
use super::notebooks_dialog::{Load, tile};
use super::sync_dialog::{Ask, error_text, modal, space_label};
use super::{Cloud, CloudEvent};
use crate::app::FolioApp;
use crate::notebooks::NotebookInfo;

/// After asking the engine to say which attachments are in use, the numbers are read again.
const SETTLE: Duration = Duration::from_millis(1500);

impl FolioApp {
    /// «Espacio».
    pub(crate) fn open_cloud_space(&mut self, cx: &mut Context<Self>) {
        if self.cloud.read(cx).account().is_none() || self.cloud_ui.space.is_some() {
            return;
        }
        self.only_flow(crate::ask::Flow::Space, cx);
        self.load_cloud_copies(cx);
        let (app, cloud) = (cx.entity(), self.cloud.clone());
        let v = cx.new(|cx| SpaceDialog::new(app, cloud, cx));
        let sub = cx.subscribe(&v, |this, _, _: &SpaceEnd, cx| {
            this.cloud_ui.space = None;
            cx.notify();
        });
        self.cloud_ui.space = Some((v, sub));
        cx.notify();
    }

    pub(crate) fn cloud_space_open(&self) -> bool {
        self.cloud_ui.space.is_some()
    }

    pub(crate) fn cloud_space_close(&mut self, cx: &mut Context<Self>) {
        if let Some((v, _)) = &self.cloud_ui.space {
            v.update(cx, |v, cx| v.close(cx));
        }
    }

    pub(super) fn cloud_space_overlay(&self) -> Option<AnyElement> {
        self.cloud_ui.space.as_ref().filter(|_| !self.is_locked()).map(|(v, _)| v.clone().into_any_element())
    }

    /// «Subir el audio de las reuniones» off in a notebook that Folio can read here: what is taken off the cloud
    /// would go up again.
    fn cloud_audio_off(&mut self, db: std::path::PathBuf, cx: &mut Context<Self>) -> Task<anyhow::Result<()>> {
        if self.db.as_ref() != Some(&db) {
            return cx.background_spawn(async move { crate::notebook_prefs::set_closed(&db, folio_store::KEY_MEETING_AUDIO, false.into()) });
        }
        crate::meeting_prefs::update(cx, |p| p.upload_audio = false);
        let timer = cx.background_executor().clone();
        cx.background_spawn(async move {
            for _ in 0..200 {
                if crate::notebook_prefs::saved() {
                    return Ok(());
                }
                timer.timer(Duration::from_millis(25)).await;
            }
            anyhow::bail!("the notebook's settings were not saved in time")
        })
    }
}

pub struct SpaceEnd;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    All,
    Notebook(Uuid),
    Copies(Uuid),
}

struct Read {
    space: SpaceReport,
    /// Name, and whether it has a password of its own.
    names: BTreeMap<Uuid, (String, bool)>,
    here: BTreeMap<Uuid, NotebookInfo>,
}

pub struct SpaceDialog {
    app: WeakEntity<FolioApp>,
    cloud: Entity<Cloud>,
    step: Step,
    turn: usize,
    forward: bool,
    presence: Presence,
    focus: FocusHandle,
    before: Option<FocusHandle>,
    focus_request: bool,
    read: Load<Read>,
    freeing: bool,
    error: Option<SharedString>,
    load_task: Option<Task<()>>,
    task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<SpaceEnd> for SpaceDialog {}

/// What a notebook takes, in the order of the bar.
fn kinds(n: &NotebookSpace) -> [u64; 5] {
    [n.pages, n.files, n.audio, n.history, n.backups]
}

fn total(n: &NotebookSpace) -> u64 {
    kinds(n).iter().sum()
}

fn label(kind: usize) -> String {
    match kind {
        0 => tr!("cloud-space-pages"),
        1 => tr!("cloud-space-files"),
        2 => tr!("cloud-space-audio"),
        3 => tr!("cloud-space-history"),
        _ => tr!("cloud-space-copies"),
    }
}

/// The part of the account's space that backups never take, as far as it is still free.
pub(super) fn kept(used: u64, quota: u64) -> u64 {
    folio_cloud_proto::api::kept_for_sync(quota).min(quota.saturating_sub(used))
}

fn color(kind: usize, t: &Tokens) -> Hsla {
    [t.accent, t.info, t.warning, t.text_faint, t.violet][kind]
}

impl SpaceDialog {
    fn new(app: Entity<FolioApp>, cloud: Entity<Cloud>, cx: &mut Context<Self>) -> Self {
        let subs = vec![
            cx.subscribe(&cloud, |this: &mut Self, cloud, ev: &CloudEvent, cx| {
                if matches!(ev, CloudEvent::Account) && cloud.read(cx).account().is_none() {
                    this.close(cx);
                }
            }),
            // The backups are the app's.
            cx.observe(&app, |_, _, cx| cx.notify()),
        ];
        let mut presence = Presence::new(false);
        presence.set(true, tokens(cx).motion_base, cx);
        let mut me = Self {
            app: app.downgrade(),
            cloud,
            step: Step::All,
            turn: 0,
            forward: true,
            presence,
            focus: cx.focus_handle(),
            before: None,
            focus_request: true,
            read: Load::Waiting,
            freeing: false,
            error: None,
            load_task: None,
            task: None,
            _subs: subs,
        };
        if let Some(e) = me.cloud.read(cx).engine() {
            e.refresh();
        }
        me.load(cx);
        me.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            this.update(cx, |this, cx| this.load(cx)).ok();
        }));
        me
    }

    fn go(&mut self, step: Step, forward: bool, cx: &mut Context<Self>) {
        self.step = step;
        self.turn += 1;
        self.forward = forward;
        self.error = None;
        self.focus_request = true;
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if !self.presence.is_open() {
            return;
        }
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(SpaceEnd)).ok();
        }));
        cx.notify();
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        match self.step {
            Step::All => self.close(cx),
            Step::Notebook(_) => self.go(Step::All, false, cx),
            Step::Copies(id) => {
                self.load(cx);
                self.go(Step::Notebook(id), false, cx);
            }
        }
    }

    /// Read it all; what is on screen stays meanwhile.
    fn load(&mut self, cx: &mut Context<Self>) {
        if self.read.ready().is_none() {
            self.read = Load::Waiting;
        }
        let (read, here) = self.cloud.update(cx, |c, cx| {
            let read = |a: std::sync::Arc<folio_sync::Account>| async move {
                let (space, nbs, copies) = (a.space().await?, a.notebooks().await?, a.backups().await?.1);
                // One that is no longer there is known by its backups.
                let mut names: BTreeMap<Uuid, (String, bool)> = copies.into_iter().rev().filter_map(|b| b.about.map(|x| (b.notebook, (x.name, x.locked)))).collect();
                names.extend(nbs.iter().map(|n: &CloudNotebook| (n.id, (super::notebooks_dialog::name_of(n), n.own_password))));
                Ok((space, names))
            };
            (c.with_account(read, cx), c.local_copies(cx))
        });
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let (read, here) = (read.await, here.await);
            this.update(cx, |this, cx| {
                match read {
                    Ok((mut space, names)) => {
                        space.notebooks.sort_by_key(|n| std::cmp::Reverse(total(n)));
                        this.read = Load::Ready(Read { space, names, here: here.into_iter().collect() });
                        // The row in Ajustes says the same.
                        this.cloud.update(cx, |c, cx| c.refresh_info(cx));
                    }
                    Err(e) => {
                        crate::diag::info("cloud: could not read what takes the space", &[("error", crate::diag::err(&e))]);
                        if this.read.ready().is_none() {
                            this.read = Load::Failed(error_text(&e));
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn free(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.freeing {
            return;
        }
        self.freeing = true;
        self.error = None;
        let t = self.cloud.update(cx, |c, cx| c.with_account(move |a| async move { a.clean(id, CleanWhat::Unused).await }, cx));
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                this.freeing = false;
                match r {
                    Ok(_) => this.load(cx),
                    Err(e) => {
                        crate::diag::warn("cloud: could not make room", &[("error", crate::diag::err(&e))]);
                        this.error = Some(error_text(&e).into());
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// «Quitar de la nube…» and «Vaciar…»: they ask first. `db`: where the notebook is here.
    fn ask_clean(&mut self, id: Uuid, what: CleanWhat, db: Option<std::path::PathBuf>, cx: &mut Context<Self>) {
        let (title, sub, go) = match what {
            CleanWhat::Audio => (tr!("cloud-space-audio-title"), tr!("cloud-space-audio-sub"), tr!("common-remove")),
            _ => (tr!("cloud-space-history-title"), tr!("cloud-space-history-sub"), tr!("cloud-space-empty-go")),
        };
        let (cloud, app, me) = (self.cloud.clone(), self.app.clone(), cx.weak_entity());
        let owner = self.app.clone();
        cx.defer(move |cx| {
            let make = move |cx: &mut Context<Ask>| {
                Ask::new(IconName::Trash2, title, sub, go, cx)
                    .run(move |cx| {
                        let off = db.clone().and_then(|db| app.update(cx, |a, cx| a.cloud_audio_off(db, cx)).ok());
                        let cloud = cloud.clone();
                        cx.spawn(async move |_, cx| {
                            if let Some(off) = off {
                                off.await?;
                            }
                            cloud.update(cx, |c, cx| c.with_account(move |a| async move { a.clean(id, what).await }, cx)).await.map(|_| ())
                        })
                    })
                    .after(move |cx| {
                        me.update(cx, |this, cx| {
                            // The pages' histories here stop listing what only was there.
                            if let Some(e) = this.cloud.read(cx).engine() {
                                e.refresh();
                            }
                            this.load(cx);
                        })
                        .ok();
                    })
            };
            owner.update(cx, |a, cx| a.cloud_ask(make, cx)).ok();
        });
    }

    /// The bar, its parts sliding to what they are, and what each colour is.
    fn bar(&self, key: &'static str, parts: [u64; 5], kept: u64, whole: u64, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut bar = div().w_full().h(px(10.)).flex().gap(px(1.)).rounded(t.radius_full).bg(t.border).overflow_hidden();
        let mut leg = div().flex().flex_wrap().gap_x(t.space_4).gap_y(t.space_1);
        for (i, bytes) in parts.into_iter().enumerate() {
            let f = glided((key, i), t, (bytes as f64 / whole.max(1) as f64) as f32, t.motion_slow, 0., window, cx).clamp(0., 1.);
            if f > 0. {
                bar = bar.child(div().h_full().flex_none().w(relative(f)).bg(color(i, t)));
            }
            if bytes > 0 {
                leg = leg.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_1_5)
                        .text_size(t.text_xs)
                        .text_color(t.text_muted)
                        .child(div().size(px(8.)).flex_none().rounded(t.radius_full).bg(color(i, t)))
                        .child(format!("{} {}", label(i), space_label(bytes))),
                );
            }
        }
        if kept > 0 {
            // At the end of the bar, apart from what is used.
            bar = bar.child(div().flex_1()).child(div().h_full().flex_none().w(relative((kept as f64 / whole.max(1) as f64) as f32)).bg(t.text_faint.opacity(0.45)));
            leg = leg.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .text_size(t.text_xs)
                    .text_color(t.text_muted)
                    .child(div().size(px(8.)).flex_none().rounded(t.radius_full).bg(t.text_faint.opacity(0.45)))
                    .child(tr!("cloud-space-kept", size = space_label(kept).as_str())),
            );
        }
        div().flex().flex_col().gap(t.space_2_5).child(bar).child(leg).into_any_element()
    }

    fn name(r: &Read, id: Uuid) -> (String, bool) {
        r.names.get(&id).cloned().unwrap_or_else(|| (tr!("cloud-set-list-unnamed"), false))
    }

    fn draw(&self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> Dialog {
        let close = Button::new("space-close", tr!("common-close")).on_click(cx.listener(|this, _, _, cx| this.close(cx)));
        let back = Button::new("space-back", tr!("common-back")).on_click(cx.listener(|this, _, _, cx| this.back(cx)));
        let r = match &self.read {
            Load::Waiting => return Dialog::new(tr!("cloud-set-space")).icon(IconName::Cloud, false).child(parts::waiting(tr!("common-loading"), cx)).action(close),
            Load::Failed(e) => {
                return Dialog::new(tr!("cloud-set-space"))
                    .icon(IconName::Cloud, false)
                    .child(parts::error(e.clone().into(), cx))
                    .action(close)
                    .action(Button::new("space-retry", tr!("common-retry")).primary().on_click(cx.listener(|this, _, _, cx| this.load(cx))));
            }
            Load::Ready(r) => r,
        };
        let scrolled = |g: SettingsGroup| div().id("space-rows").flex().flex_col().max_h(px(320.)).overflow_y_scroll().child(div().flex_none().w_full().child(g));
        match self.step {
            Step::All => {
                let s = &r.space;
                let mut sum = [0; 5];
                s.notebooks.iter().for_each(|n| kinds(n).iter().enumerate().for_each(|(i, b)| sum[i] += b));
                let used = space_label(s.used_bytes);
                let sub = if s.quota_bytes > 0 { tr!("cloud-set-space-of", used = used.as_str(), total = space_label(s.quota_bytes).as_str()) } else { used };
                let mut g = SettingsGroup::new();
                for (i, n) in s.notebooks.iter().enumerate() {
                    let id = n.id;
                    let (name, locked) = Self::name(r, id);
                    g = g.row(
                        tap(("space-nb", i))
                            .flex()
                            .items_center()
                            .gap(t.space_3)
                            .px(t.space_4)
                            .py(t.space_2_5)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| this.go(Step::Notebook(id), true, cx)))
                            .child(tile(IconName::BookOpen, t))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(t.space_1_5)
                                    .child(div().min_w_0().truncate().text_size(t.text_md).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(name))
                                    .children(locked.then(|| Icon::new(IconName::Lock).size(t.icon_xs).color(t.text_faint))),
                            )
                            .child(div().flex_none().text_size(t.text_sm).text_color(t.text_muted).child(space_label(total(n))))
                            .child(Icon::new(IconName::ChevronRight).size(t.icon_sm).color(t.text_faint)),
                    );
                }
                let mut d = Dialog::new(tr!("cloud-set-space")).icon(IconName::Cloud, false).subtitle(sub);
                d = d.child(self.bar("space-bar", sum, kept(s.used_bytes, s.quota_bytes), if s.quota_bytes > 0 { s.quota_bytes.max(s.used_bytes) } else { s.used_bytes }, t, window, cx));
                if s.quota_bytes > 0 {
                    d = d.child(parts::note(tr!("cloud-space-kept-sub"), cx));
                }
                if s.published > 0 {
                    g = g.row(SettingsRow::new(tr!("cloud-space-published")).description(space_label(s.published)));
                }
                if !s.notebooks.is_empty() || s.published > 0 {
                    d = d.child(scrolled(g));
                }
                d.action(close)
            }
            Step::Notebook(id) => {
                let n = r.space.notebooks.iter().find(|n| n.id == id).cloned().unwrap_or(NotebookSpace { id, pages: 0, files: 0, unused: 0, audio: 0, history: 0, backups: 0 });
                // Where Folio can turn its audio off.
                let db = r.here.get(&id).map(|i| i.db.clone()).filter(|db| super::others::readable(db));
                let mut g = SettingsGroup::new();
                for (i, bytes) in kinds(&n).into_iter().enumerate().filter(|(_, b)| *b > 0) {
                    let mut what = space_label(bytes);
                    let control = match i {
                        1 if n.unused > 0 => {
                            let free = space_label(n.unused);
                            what = tr!("cloud-space-unused", size = what.as_str(), unused = free.as_str());
                            Some(
                                Button::new("space-free", tr!("cloud-space-free", size = free.as_str()))
                                    .busy(self.freeing)
                                    .disabled(self.freeing)
                                    .on_click(cx.listener(move |this, _, _, cx| this.free(id, cx))),
                            )
                        }
                        2 => {
                            let (off, db) = (db.is_none(), db.clone());
                            let mut b = Button::new("space-audio", tr!("cloud-space-audio-remove")).disabled(off);
                            if off {
                                what = tr!("cloud-space-audio-open-first", size = what.as_str());
                            }
                            b = b.on_click(cx.listener(move |this, _, _, cx| this.ask_clean(id, CleanWhat::Audio, db.clone(), cx)));
                            Some(b)
                        }
                        3 => Some(Button::new("space-history", tr!("cloud-space-empty")).on_click(cx.listener(move |this, _, _, cx| this.ask_clean(id, CleanWhat::History, None, cx)))),
                        4 => Some(Button::new("space-copies", tr!("cloud-space-see")).on_click(cx.listener(move |this, _, _, cx| this.go(Step::Copies(id), true, cx)))),
                        _ => None,
                    };
                    let mut row = SettingsRow::new(label(i)).description(what);
                    if let Some(c) = control {
                        row = row.control(c.sm().outline());
                    }
                    g = g.row(row);
                }
                let all = total(&n);
                Dialog::new(Self::name(r, id).0)
                    .icon(IconName::BookOpen, false)
                    .subtitle(space_label(all))
                    .child(self.bar("space-nb-bar", kinds(&n), 0, all, t, window, cx))
                    .children((all > 0).then(|| scrolled(g)))
                    .children(self.error.clone().map(|e| parts::error(e, cx)))
                    .action(back)
                    .action(close)
            }
            Step::Copies(id) => {
                let (rows, folding, deleting) = self.app.read_with(cx, |a, _| a.cloud_copies_of(id)).unwrap_or_default();
                let mut g = SettingsGroup::new();
                for b in &rows {
                    let (a1, a2, b1, b2) = (self.app.clone(), self.app.clone(), b.clone(), b.clone());
                    g = g.row(copy_row(
                        "space-copy",
                        b,
                        folding,
                        deleting,
                        t,
                        Box::new(move |_, _, cx| {
                            a1.update(cx, |a, cx| a.ask_cloud_restore(b1.clone(), cx)).ok();
                        }),
                        Box::new(move |_, _, cx| {
                            a2.update(cx, |a, cx| a.delete_cloud_copy(b2.clone(), cx)).ok();
                        }),
                    ));
                }
                let mut d = Dialog::new(tr!("cloud-space-copies-of", name = Self::name(r, id).0.as_str())).icon(IconName::Cloud, false).subtitle(tr!("cloud-set-list-title"));
                d = if rows.is_empty() { d.child(parts::note(tr!("cloud-copy-none"), cx)) } else { d.child(scrolled(g)) };
                d.action(back).action(close)
            }
        }
    }
}

impl Render for SpaceDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.presence.is_open()
            && let Some(f) = self.before.take()
        {
            window.focus(&f, cx);
        }
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        if self.focus_request && self.presence.is_open() {
            self.focus_request = false;
            if self.before.is_none() {
                self.before = window.focused(cx);
            }
            window.focus(&self.focus, cx);
        }
        let t = tokens(cx).clone();
        let d = self
            .draw(&t, window, cx)
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.close(cx)))
            .leaving(!self.presence.is_open())
            .epoch(self.presence.epoch())
            .step(self.turn, self.forward);
        let d = crate::ask::aside(d.width(px(500.)), true, &t);
        modal(d, &self.focus, cx.listener(|this, _: &(), _, cx| this.back(cx)))
    }
}
