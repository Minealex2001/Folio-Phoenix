//! The dialog of «Descargar mis datos»: which notebooks, where, how it goes and how it ended.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use web_time::Duration;

use folio_cloud_proto::Uuid;
use folio_i18n::tr;
use folio_ui::forms::CheckRow;
use folio_ui::motion::Presence;
use folio_ui::overlays::Dialog;
use folio_ui::prelude::*;
use folio_ui::primitives::ProgressBar;
use folio_ui::surfaces::CalloutTone;
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, EventEmitter, FocusHandle, Render, SharedString, Subscription, Task, Window, div, px};

use super::account_dialog::parts;
use super::account_dialog::yours::{name_of, scrolled};
use super::export::{self, Done, Pick};
use super::sync_dialog::{error_text, modal, space_label};
use super::{Cloud, CloudEvent};
use crate::app::FolioApp;

impl FolioApp {
    /// «Descargar mis datos».
    pub(crate) fn open_cloud_export(&mut self, cx: &mut Context<Self>) {
        if self.cloud.read(cx).account().is_none() || self.cloud_ui.export.is_some() {
            return;
        }
        let cloud = self.cloud.clone();
        let v = cx.new(|cx| ExportDialog::new(cloud, cx));
        let sub = cx.subscribe(&v, |this, _, _: &ExportEnd, cx| {
            this.cloud_ui.export = None;
            cx.notify();
        });
        self.cloud_ui.export = Some((v, sub));
        cx.notify();
    }

    /// Hidden while Folio is locked; what is going goes on.
    pub(super) fn cloud_export_overlay(&self) -> Option<AnyElement> {
        self.cloud_ui.export.as_ref().filter(|_| !self.is_locked()).map(|(v, _)| v.clone().into_any_element())
    }
}

pub struct ExportEnd;

enum Step {
    Looking,
    Pick,
    Working,
    Done(Done),
}

pub struct ExportDialog {
    cloud: Entity<Cloud>,
    step: Step,
    turn: usize,
    presence: Presence,
    focus: FocusHandle,
    before: Option<FocusHandle>,
    focus_request: bool,
    all: Vec<Pick>,
    off: BTreeSet<Uuid>,
    /// Which one is being copied, and how far of everything.
    at: Arc<Mutex<(Option<String>, f32)>>,
    error: Option<SharedString>,
    task: Option<Task<()>>,
    tick: Option<Task<()>>,
    _sub: Subscription,
}

impl EventEmitter<ExportEnd> for ExportDialog {}

impl ExportDialog {
    fn new(cloud: Entity<Cloud>, cx: &mut Context<Self>) -> Self {
        let sub = cx.subscribe(&cloud, |this: &mut Self, cloud, ev: &CloudEvent, cx| {
            // Signed out: there is nothing more to take.
            if matches!(ev, CloudEvent::Account) && cloud.read(cx).account().is_none() && !matches!(this.step, Step::Done(_)) {
                this.close(cx);
            }
        });
        let mut presence = Presence::new(false);
        presence.set(true, tokens(cx).motion_base, cx);
        let mut me = Self {
            cloud,
            step: Step::Looking,
            turn: 0,
            presence,
            focus: cx.focus_handle(),
            before: None,
            focus_request: true,
            all: Vec::new(),
            off: BTreeSet::new(),
            at: Default::default(),
            error: None,
            task: None,
            tick: None,
            _sub: sub,
        };
        me.look(cx);
        me
    }

    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        self.step = step;
        self.turn += 1;
        self.error = None;
        self.focus_request = true;
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if !self.presence.is_open() {
            return;
        }
        self.tick = None;
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        // Replacing the task stops what it was doing.
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(ExportEnd)).ok();
        }));
        cx.notify();
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        let (list, here) = self.cloud.update(cx, |c, cx| (c.with_account(|a| async move { a.notebooks().await }, cx), c.local_copies(cx)));
        self.task = Some(cx.spawn(async move |this, cx| {
            let (list, here) = (list.await, here.await);
            this.update(cx, |this, cx| match list {
                Ok(l) => {
                    let mut here: BTreeMap<_, _> = here.into_iter().collect();
                    this.all = l.into_iter().filter(|n| n.owned).map(|nb| Pick { name: name_of(&nb), here: here.remove(&nb.id), nb }).collect();
                    this.go(Step::Pick, cx);
                }
                Err(e) => this.fail(&e, cx),
            })
            .ok();
        }));
        cx.notify();
    }

    fn fail(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        crate::diag::warn("cloud: could not download the account's data", &[("error", crate::diag::err(e))]);
        self.error = Some(error_text(e).into());
        self.focus_request = true;
        cx.notify();
    }

    /// Opening it needs its password, and it is not here.
    fn out_of_reach(p: &Pick) -> bool {
        p.here.is_none() && p.nb.own_password
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        let forced = crate::first_run::test_pick("FOLIO_TEST_PICK_FOLDER");
        let ask = forced.is_none().then(|| crate::picker::paths(cx, gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(tr!("cloud-yours-export-here").into()) }));
        self.task = Some(cx.spawn(async move |this, cx| {
            let into = match (forced, ask) {
                (Some(p), _) => Some(p),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()),
                _ => None,
            };
            if let Some(into) = into {
                this.update(cx, |this, cx| this.start(into, cx)).ok();
            }
        }));
    }

    fn start(&mut self, into: PathBuf, cx: &mut Context<Self>) {
        let picks: Vec<Pick> = self.all.iter().filter(|p| !Self::out_of_reach(p) && !self.off.contains(&p.nb.id)).cloned().collect();
        let c = self.cloud.read(cx);
        let (Some(account), Some(engine)) = (c.account(), c.engine()) else { return };
        let data = c.data_dir().to_path_buf();
        *self.at.lock().unwrap() = (None, 0.);
        let at = self.at.clone();
        let tell: export::Tell = Arc::new(move |name, f| {
            let mut a = at.lock().unwrap_or_else(|e| e.into_inner());
            // It never goes back.
            *a = (name.map(Into::into), f.max(a.1));
        });
        let offset = crate::clock::Clock::now().offset_ms;
        self.go(Step::Working, cx);
        let t = self.cloud.update(cx, |c, cx| c.run(export::run(account, engine, data, into, picks, offset, tell), cx));
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                this.tick = None;
                match r {
                    Ok(d) => {
                        if d.failed.is_empty() {
                            this.cloud.update(cx, |c, cx| c.exported_now(cx));
                        }
                        this.go(Step::Done(d), cx);
                    }
                    Err(e) => {
                        this.go(Step::Pick, cx);
                        this.fail(&e, cx);
                        // A folder that cannot be written is not the server's fault.
                        if e.chain().any(|c| c.is::<std::io::Error>()) && !super::sync_dialog::is_offline(&e) {
                            this.error = Some(tr!("cloud-yours-export-no-folder").into());
                        }
                    }
                }
            })
            .ok();
        }));
        self.tick = Some(cx.spawn(async move |this, cx| {
            while this.update(cx, |_, cx| cx.notify()).is_ok() {
                cx.background_executor().timer(Duration::from_millis(120)).await;
            }
        }));
    }

    fn draw(&self, t: &Tokens, cx: &mut Context<Self>) -> Dialog {
        let error = self.error.clone().map(|e| parts::error(e, cx));
        let cancel = Button::new("exp-cancel", tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.close(cx)));
        let title = || Dialog::new(tr!("cloud-yours-export-title")).icon(IconName::Download, false).width(px(520.));
        match &self.step {
            Step::Looking => match error {
                Some(e) => title().child(e).action(cancel).action(Button::new("exp-retry", tr!("common-retry")).primary().on_click(cx.listener(|this, _, _, cx| this.look(cx)))),
                None => title().child(parts::waiting(tr!("cloud-yours-looking"), cx)).action(cancel),
            },
            Step::Pick => {
                let me = cx.entity();
                let mut rows = div().flex().flex_col().gap(t.space_3);
                for (i, p) in self.all.iter().enumerate() {
                    let (id, off) = (p.nb.id, Self::out_of_reach(p));
                    let mut what = vec![space_label(p.nb.bytes)];
                    if off {
                        what = vec![tr!("cloud-yours-export-locked")];
                    } else if p.nb.own_password {
                        what.push(tr!("cloud-yours-export-encrypted"));
                    }
                    let me = me.clone();
                    let mut row = CheckRow::new(("exp-nb", i), !off && !self.off.contains(&id), p.name.clone()).detail(what.join(" · "));
                    if !off {
                        row = row.on_change(move |on, _, cx| {
                            me.update(cx, |this, cx| {
                                if on { this.off.remove(&id) } else { this.off.insert(id) };
                                this.focus_request = true;
                                cx.notify();
                            })
                        });
                    }
                    rows = rows.child(div().flex_none().when(off, |d| d.opacity(0.6)).child(row));
                }
                let mut d = title().subtitle(tr!("cloud-yours-export-sub"));
                if !self.all.is_empty() {
                    d = d.child(scrolled(rows, "exp-rows"));
                }
                d.child(parts::note(tr!("cloud-yours-export-note"), cx))
                    .children(error)
                    .action(cancel)
                    .action(Button::new("exp-go", tr!("cloud-yours-export-choose")).primary().icon(IconName::FolderOpen).on_click(cx.listener(|this, _, _, cx| this.choose(cx))))
            }
            Step::Working => {
                let (name, f) = self.at.lock().unwrap_or_else(|e| e.into_inner()).clone();
                title()
                    .child(ProgressBar::new(f).animated("exp-bar"))
                    .child(parts::note(name.unwrap_or_else(|| tr!("cloud-yours-export-account")), cx).truncate())
                    .action(cancel)
            }
            Step::Done(done) => {
                let all = done.failed.is_empty();
                let folder = done.folder.clone();
                let place = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let mut d = Dialog::new("").width(px(520.)).child(parts::done(
                    if all { tr!("cloud-yours-export-done") } else { tr!("cloud-yours-export-some") },
                    Some(place.into()),
                    self.turn,
                    cx,
                ));
                if !all {
                    d = d.child(Callout::new().tone(CalloutTone::Danger).icon(IconName::CircleAlert).text(tr!("cloud-yours-export-failed", names = done.failed.join(", ").as_str())));
                }
                if !done.behind.is_empty() {
                    d = d.child(Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(tr!("cloud-yours-export-behind", names = done.behind.join(", ").as_str())));
                }
                d.action(Button::new("exp-open", tr!("cloud-yours-export-open-folder")).outline().icon(IconName::FolderOpen).on_click(move |_, _, cx| crate::kinds::open_path(cx, &folder)))
                    .action(Button::new("exp-done", tr!("common-done")).primary().on_click(cx.listener(|this, _, _, cx| this.close(cx))))
            }
        }
    }
}

impl Render for ExportDialog {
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
        let d = self.draw(&t, cx).layer(true).leaving(!self.presence.is_open()).epoch(self.presence.epoch()).step(self.turn, true);
        let d = crate::ask::aside(d, true, &t);
        let me = cx.weak_entity();
        modal(d, &self.focus, move |_, _, cx| {
            me.update(cx, |this, cx| {
                // Halfway only its button stops it.
                if !matches!(this.step, Step::Working) {
                    this.close(cx);
                }
            })
            .ok();
        })
    }
}
