//! When a notebook does not open, or its file turns out to be damaged: what happened and the ways out (its
//! latest backup, or what can still be read, always as a new notebook). The file of the open notebook is looked
//! over once a week in the background, so damage is known while there are good backups, not months later.
//! The reading itself is `folio_store::rescue`; the dialogs, the ones of restoring (`backup_ui.rs`).

use std::path::PathBuf;
use std::sync::Arc;

use folio_ui::motion::{fade_in, replay_id};
use folio_ui::prelude::*;
use folio_ui::{Icon, IconName, tokens};
use gpui::{AnyElement, Context, FontWeight, IntoElement, div, prelude::*, px};
use web_time::Duration;

use crate::app::FolioApp;
use crate::backups::{self, RestoreFlow, RestoreStep};
use crate::notebooks::{self, NotebookInfo};
use crate::opener::{Source, Startup, open_reader};

/// When the file was last found sound (Unix ms).
const KV_SOUND: &str = "local.sound_at";
const EVERY_MS: i64 = 7 * 86_400_000;
const FIRST_LOOK: Duration = Duration::from_secs(45);

/// The rescue of `from` into a new notebook of `data`; on failure nothing is left behind.
fn rescue_into_new(data: &std::path::Path, from: &NotebookInfo) -> anyhow::Result<(NotebookInfo, folio_store::rescue::Rescued)> {
    crate::paths::guard_not_old_app_data(data).map_err(|e| anyhow::anyhow!(e))?;
    let info = notebooks::create(data, &folio_i18n::tr!("data-rescue-name", name = from.name.as_str()))?;
    let key = crate::keys::key_of(&from.db);
    match folio_store::rescue::rescue(&from.db, key.as_ref(), &info.db, &folio_i18n::tr!("data-rescue-lost-page")) {
        Ok(out) => {
            notebooks::mark_unopened(&info)?;
            Ok((info, out))
        }
        Err(e) => {
            // Only ever the folder this call just created inside our own data dir.
            if let Err(r) = folio_store::fs::remove_dir_all(&info.dir) {
                crate::diag::warn("rescue: could not clean up the folder of a failed rescue", &[("dir", info.dir.as_path().into()), ("error", crate::diag::err(&r))]);
            }
            Err(e)
        }
    }
}

impl FolioApp {
    /// A notebook is about to be opened: keep which one, for the screen that says it could not be.
    pub(crate) fn rescue_opening(&mut self, source: &Source) {
        self.bk.health = None;
        let all = self.data_dir_for_menu().map(|d| notebooks::list(&d)).unwrap_or_default();
        let info = match source {
            Source::MostRecent => all.first().cloned(),
            Source::Notebook(key) => notebooks::find(&all, key).cloned(),
            _ => None,
        };
        self.bk.opening = info.map(|i| (i, None));
    }

    /// It could not be opened: look for its latest backup.
    fn find_latest_backup(&mut self, cx: &mut Context<Self>) {
        let Some((info, _)) = self.bk.opening.clone() else { return };
        cx.spawn(async move |this, cx| {
            let id = info.id.clone();
            let latest = cx
                .background_spawn(async move {
                    let folder = backups::folder_in_use(&backups::BackupPrefs::load(&info.dir))?;
                    folio_store::backup::list_backups(&folder, Some(&info.id)).into_iter().max_by_key(|b| b.manifest.created_ms)
                })
                .await;
            this.update(cx, |this, cx| {
                if let Some((i, slot)) = &mut this.bk.opening
                    && i.id == id
                {
                    *slot = latest;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The error screen is going to show.
    pub(crate) fn rescue_open_failed(&mut self, damaged: bool, cx: &mut Context<Self>) {
        self.bk.open_damaged = damaged;
        self.find_latest_backup(cx);
    }

    /// The notebook could not be opened: why, and what can be done.
    pub(crate) fn render_open_error(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let err = self.bk.open_error.clone().filter(|_| self.notebook_id.is_none() && !self.is_locked())?;
        let t = tokens(cx).clone();
        let (info, latest) = match self.bk.opening.clone() {
            Some((i, l)) => (Some(i), l),
            None => (None, None),
        };
        let damaged = self.bk.open_damaged && info.is_some();
        let title = info.as_ref().map_or_else(|| folio_i18n::tr!("data-backup-open-error"), |i| folio_i18n::tr!("data-rescue-title", name = i.name.as_str()));
        let mut ways = div().flex().flex_col().w_full().gap(t.space_2).pt(t.space_2);
        // The best way out is the primary one: the latest backup, else what can be read.
        let has_copy = latest.is_some();
        if let Some(b) = latest {
            let when = backups::date_time_label(b.manifest.created_ms, crate::clock::Clock::now().offset_ms);
            let path = b.path.clone();
            ways = ways.child(way(&t, folio_i18n::tr!("data-rescue-latest"), when, Button::new("err-latest", folio_i18n::tr!("data-backup-restore-short")).primary().on_click(cx.listener(move |this, _, _, cx| this.start_restore(path.clone(), cx)))));
        }
        if damaged {
            let go = Button::new("err-rescue", folio_i18n::tr!("data-rescue-found-go")).icon(IconName::ShieldCheck);
            let go = if has_copy { go } else { go.primary() };
            ways = ways.child(way(&t, folio_i18n::tr!("data-rescue-go"), folio_i18n::tr!("data-rescue-go-detail"), go.on_click(cx.listener(|this, _, _, cx| {
                if let Some((info, _)) = this.bk.opening.clone() {
                    this.start_rescue(info, cx);
                }
            }))));
        }
        let retry = info.clone();
        let folder = info.as_ref().map(|i| i.dir.clone());
        let more = div()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap(t.space_1)
            .children(retry.map(|i| {
                Button::new("err-retry", folio_i18n::tr!("data-rescue-retry")).ghost().sm().icon(IconName::RefreshCw).on_click(cx.listener(move |this, _, _, cx| {
                    let startup = Startup { source: Source::Notebook(i.id.clone()), open_largest: false, data_dir: this.data_dir.clone() };
                    this.bk.open_error = None;
                    this.start_notebook(startup, cx);
                }))
            }))
            .child(Button::new("err-restore", folio_i18n::tr!("data-rescue-other-copy")).ghost().sm().icon(IconName::Upload).on_click(cx.listener(|this, _, _, cx| this.pick_backup_file(cx))))
            .children(folder.filter(|_| !cfg!(target_arch = "wasm32")).map(|d| Button::new("err-folder", folio_i18n::tr!("data-rescue-folder")).ghost().sm().icon(IconName::FolderOpen).on_click(cx.listener(move |_, _, _, cx| crate::kinds::open_path(cx, &d)))))
            .child(Button::new("err-trash", folio_i18n::tr!("data-backup-trash")).ghost().sm().icon(IconName::Trash2).on_click(cx.listener(|this, _, _, cx| this.open_notebook_trash(cx))))
            .child(Button::new("err-new", folio_i18n::tr!("data-backup-err-new")).ghost().sm().icon(IconName::Plus).on_click(cx.listener(|this, _, _, cx| this.show_onboarding(false, cx))));
        let body = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(t.space_3)
            .w_full()
            .max_w(px(520.))
            .child(Icon::new(IconName::TriangleAlert).size(t.icon_xl).color(t.danger))
            .child(div().font_family(t.title_family()).text_size(t.text_xl).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).text_center().child(title))
            .child(div().text_size(t.text_sm).text_color(t.text_muted).text_center().child(if damaged { format!("{err} {}", folio_i18n::tr!("data-rescue-hint")) } else { err }))
            .child(ways)
            .child(more);
        Some(fade_in(div().flex_1().min_h_0().flex().items_center().justify_center().p(t.space_6).child(body), replay_id("open-error", 0), &t).into_any_element())
    }

    /// Rescue a notebook that is not open.
    pub(crate) fn start_rescue(&mut self, info: NotebookInfo, cx: &mut Context<Self>) {
        let Some(data) = self.data_dir_for_menu() else { return };
        self.run_rescue(info.clone(), move || rescue_into_new(&data, &info), cx);
    }

    /// Rescue the open notebook: in its writer's thread, so nothing changes while it is read.
    fn rescue_open_one(&mut self, cx: &mut Context<Self>) {
        let (Some(data), Some((info, _)), Some(writer)) = (self.data_dir_for_menu(), self.bk.opening.clone(), self.writer.clone()) else { return };
        let from = info.clone();
        self.run_rescue(
            info,
            move || {
                let rx = writer.run_job("rescue", move |s| {
                    // What is still in the log goes to the file if it can; the copy takes both anyway.
                    let _ = s.checkpoint();
                    rescue_into_new(&data, &from)
                });
                rx.recv()?.map_err(|e| anyhow::anyhow!(e))
            },
            cx,
        );
    }

    fn run_rescue(&mut self, info: NotebookInfo, work: impl FnOnce() -> anyhow::Result<(NotebookInfo, folio_store::rescue::Rescued)> + Send + 'static, cx: &mut Context<Self>) {
        if self.restore_running() {
            self.toast_info(folio_i18n::tr!("data-backup-already-restoring"), cx);
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { work() }).await;
            this.update(cx, |this, cx| {
                let Some(flow) = this.bk.restore.as_mut() else { return };
                flow.task = None;
                flow.step = match res {
                    Ok((info, out)) => RestoreStep::Rescued { info, out },
                    Err(e) => RestoreStep::Failed(folio_i18n::tr!("data-rescue-failed", error = format!("{e:#}").as_str())),
                };
                cx.notify();
            })
            .ok();
        });
        self.bk.restore = Some(RestoreFlow { path: PathBuf::new(), step: RestoreStep::Rescuing { name: info.name }, prog: Arc::default(), cancel: Arc::default(), task: Some(task), brought: None });
        let hold = tokens(cx).motion_base;
        self.bk.restore_presence.set(true, hold, cx);
        cx.notify();
    }

    /// The open notebook's file is read from end to end now and then (a week after it was last found sound), and
    /// its search index is built again if it does not match the notebook.
    pub(crate) fn watch_health(&mut self, cx: &mut Context<Self>) {
        // (In the browser there is one thread, and the browser looks after the file.)
        let (Some(db), Some(writer)) = (self.db.clone().filter(|_| !self.in_memory && !cfg!(target_arch = "wasm32")), self.writer.clone()) else { return };
        let first = if cfg!(debug_assertions) && std::env::var_os("FOLIO_TEST_HEALTH").is_some() { Duration::from_secs(1) } else { FIRST_LOOK };
        self.bk.health = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(first).await;
            let sound = cx
                .background_spawn(async move {
                    let now = crate::keys::now_ms();
                    let t0 = web_time::Instant::now();
                    let look = || -> anyhow::Result<Option<bool>> {
                        let s = open_reader(&db)?;
                        let last = s.kv_get(KV_SOUND)?.and_then(|b| String::from_utf8(b).ok()).and_then(|t| t.parse::<i64>().ok()).unwrap_or(0);
                        if (0..EVERY_MS).contains(&(now - last)) {
                            return Ok(None);
                        }
                        Ok(Some(s.is_sound()?))
                    };
                    let sound = match look() {
                        Ok(Some(s)) => s,
                        Ok(None) => return true,
                        Err(e) if folio_store::rescue::is_damage(&e) => false,
                        Err(e) => {
                            crate::diag::warn("notebook: could not check the file", &[("error", crate::diag::err(&e))]);
                            return true;
                        }
                    };
                    crate::diag::info("notebook: file checked", &[("sound", sound.into()), ("ms", crate::diag::since(t0))]);
                    if sound {
                        let _ = writer.run_job("health", move |s| {
                            s.mend_search()?;
                            s.kv_set(KV_SOUND, now.to_string().as_bytes())
                        });
                    }
                    sound
                })
                .await;
            if !sound {
                this.update(cx, |this, cx| {
                    let go: crate::toasts::ToastFn = std::rc::Rc::new(|this: &mut FolioApp, cx: &mut Context<FolioApp>| this.rescue_open_one(cx));
                    this.toast_until_pressed(folio_i18n::tr!("data-rescue-found"), IconName::TriangleAlert, folio_i18n::tr!("data-rescue-found-go"), go, Duration::from_secs(3600), cx);
                })
                .ok();
            }
        }));
    }
}

/// One way out: what it does, a line under it, and its button.
fn way(t: &folio_ui::Tokens, title: String, detail: String, button: Button) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(t.space_3)
        .p(t.space_3)
        .rounded(t.radius_lg)
        .border_1()
        .border_color(t.border)
        .bg(t.surface_raised)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().text_color(t.text_strong).child(title))
                .child(div().text_size(t.text_xs).text_color(t.text_muted).child(detail)),
        )
        .child(button)
}
