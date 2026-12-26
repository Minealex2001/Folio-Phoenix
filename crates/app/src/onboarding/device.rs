//! «En tu equipo»: copies, the lock of an encrypted notebook, and how Folio behaves in the system.

use folio_ui::Tokens;
use folio_ui::forms::Slider;
use folio_ui::motion::slide_in;
use gpui::PathPromptOptions;

use super::*;
use crate::backups::{self, MAX_KEEP};
use crate::first_run::test_pick;
use crate::quick_unlock::{self, Availability};
use crate::sec_dialogs::{DialogEvent, DialogKind};
use crate::wording;
use folio_web::engines::BrowserEngine;
use gpui::{FontWeight, ObjectFit, img, relative};

fn every_options() -> [(u32, &'static str); 3] {
    [(360, folio_i18n::tr_static!("onb-every-6h")), (1440, folio_i18n::tr_static!("onb-every-day")), (10_080, folio_i18n::tr_static!("onb-every-week"))]
}
/// The end of the lock slider: never by itself.
const NEVER: u32 = 61;

fn copies_label(n: u32) -> SharedString {
    folio_i18n::tr!("onb-copies-count", count = n).into()
}

fn minutes_label(n: u32) -> SharedString {
    match n {
        NEVER.. => folio_i18n::tr_static!("onb-lock-never").into(),
        _ => folio_i18n::tr!("onb-lock-minutes", count = n).into(),
    }
}

impl Onboarding {
    pub(super) fn device_body(&mut self, tab: usize, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        match self.device_pane(tab) {
            DevicePane::Copies => self.copies_pane(t, cx),
            DevicePane::Lock => self.lock_pane(t, cx),
            DevicePane::System => self.system_pane(t, cx),
            DevicePane::Search => self.search_pane(t, cx),
        }
    }

    fn change_copies(&mut self, f: impl FnOnce(&mut BackupPrefs), cx: &mut Context<Self>) {
        if let Some(b) = self.bk.as_mut() {
            f(b);
            self.write_backup_prefs(cx);
        }
        cx.notify();
    }

    fn copies_pane(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let Some(bk) = self.bk.clone() else { return div().into_any_element() };
        let what = if self.encrypted { folio_i18n::tr_static!("onb-bk-what-enc") } else { folio_i18n::tr_static!("onb-bk-what-plain") };
        let on = parts::switch_row(t, "onb-bk-on", folio_i18n::tr_static!("onb-bk-auto"), what, bk.enabled, parts::select(cx, |this, v, cx| {
            this.change_copies(|b| b.enabled = v, cx);
            this.say(lines::switch("copies", v), Some(if v { Gesture::Happy } else { Gesture::Oops }), cx);
        }));
        let mut col = div().flex().flex_col().gap(t.space_3).child(on);
        if !bk.enabled {
            return col.into_any_element();
        }
        let mut every: Vec<(u32, String)> = every_options().iter().map(|(m, l)| (*m, l.to_string())).collect();
        if !every.iter().any(|(m, _)| *m == bk.every_minutes) {
            // What was chosen in Ajustes.
            let l = backups::every_label(bk.every_minutes);
            let mut chars = l.chars();
            let l: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
            every.insert(0, (bk.every_minutes, l));
        }
        let every = every.into_iter().map(|(m, label)| {
            parts::Choice::new(t, label)
                .selected(m == bk.every_minutes)
                .on_click(
                    SharedString::from(format!("onb-every-{m}")),
                    cx.listener(move |this, _, _, cx| {
                        this.change_copies(|b| b.every_minutes = m, cx);
                        this.say(lines::copies_every(m), None, cx);
                    }),
                )
                .into_any_element()
        });
        let keep = Slider::new("onb-keep", 1, MAX_KEEP, bk.keep).value_label(copies_label).on_change(parts::select(cx, |this, n, cx| this.change_copies(|b| b.keep = n, cx)));
        let folder = match (&bk.folder, std::env::var_os("FOLIO_BACKUP_DIR").is_some()) {
            (None, false) => folio_i18n::tr!("onb-bk-default-folder"),
            _ => crate::backups::folder_in_use(&bk).map(|p| p.display().to_string()).unwrap_or_else(|| folio_i18n::tr!("onb-bk-no-folder")),
        };
        let rest = div()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .child(parts::field(t, folio_i18n::tr_static!("onb-bk-every"), parts::chips(t, every)))
            .child(parts::field_value(t, folio_i18n::tr_static!("onb-bk-keep"), copies_label(bk.keep), keep))
            .child(parts::path_row(t, "onb-bk-folder", IconName::FolderOpen, folder, folio_i18n::tr_static!("onb-bk-change"), cx.listener(|this, _, _, cx| this.pick_backup_folder(cx))))
            .child(parts::tip(t, IconName::Info, folio_i18n::tr_static!("onb-bk-tip")));
        col = col.child(slide_in(rest, "onb-bk-rest", t, Edge::Top, px(8.), Duration::from_millis(200)));
        col.into_any_element()
    }

    fn pick_backup_folder(&mut self, cx: &mut Context<Self>) {
        let forced = test_pick("FOLIO_TEST_PICK_FOLDER");
        let ask = forced.is_none().then(|| crate::picker::paths(cx, PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(folio_i18n::tr_static!("onb-bk-use-folder").into()) }));
        self.task = Some(cx.spawn(async move |this, cx| {
            let picked = match (forced, ask) {
                (Some(p), _) => Some(p),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()),
                _ => None,
            };
            let Some(dir) = picked else { return };
            this.update(cx, |this, cx| {
                this.change_copies(|b| b.folder = Some(dir), cx);
                this.say(folio_i18n::tr_static!("onb-bk-say-folder"), None, cx);
            })
            .ok();
        }));
    }

    // -- lock ----------------------------------------------------------------------------------------

    fn lock_pane(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.settings;
        let after = Slider::new("onb-lock", 1, NEVER, s.auto_lock_minutes.unwrap_or(NEVER))
            .value_label(minutes_label)
            .on_change(parts::select(cx, |this, n: u32, cx| this.change(|s| s.auto_lock_minutes = (n < NEVER).then_some(n), cx)));
        let mut rows = vec![
            parts::switch_row(t, "onb-lockmin", folio_i18n::tr_static!("onb-lock-min-title"), folio_i18n::tr_static!("onb-lock-min-text"), s.lock_on_minimize, parts::select(cx, |this, v, cx| {
                this.change(|s| s.lock_on_minimize = v, cx);
                this.say(lines::switch("lockmin", v), None, cx);
            }))
            .into_any_element(),
        ];
        // Only where this computer can, and with the notebook open (its key is what the system keeps wrapped).
        if let Some(q) = self.quick.clone().filter(|q| q.on || matches!(q.availability, Availability::Ready(_))) {
            let m = q.availability.method();
            rows.push(
                parts::switch_row(t, "onb-quick", wording::quick_title(m), folio_i18n::tr!("onb-lock-quick-detail", detail = wording::quick_detail(m)), q.on && !self.quick_off, parts::select(cx, |this, v, cx| this.set_quick(v, cx)))
                    .into_any_element(),
            );
        }
        div().flex().flex_col().gap(t.space_3).child(parts::field_value(t, folio_i18n::tr_static!("onb-lock-after"), minutes_label(s.auto_lock_minutes.unwrap_or(NEVER)), after)).child(parts::rows(t, rows)).into_any_element()
    }

    /// What this computer offers (asked off the UI thread). `first`: on entering the step, what «Dejar como
    /// está» goes back to.
    pub(super) fn ask_quick(&mut self, first: bool, cx: &mut Context<Self>) {
        let Some(db) = self.created.as_ref().filter(|_| self.encrypted).map(|i| i.db.clone()).filter(|db| keys::is_unlocked(db)) else { return };
        cx.spawn(async move |this, cx| {
            let st = cx.background_spawn(async move { quick_unlock::folder_id(&db).map(|id| quick_unlock::state(quick_unlock::system(), &db, &id)) }).await;
            this.update(cx, |this, cx| {
                if let (true, Some(s), Some(q)) = (first, this.snapshot.as_mut(), &st) {
                    s.quick = q.on;
                }
                this.quick = st;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// On: the dialog of Ajustes asks for the password (this flow wiped its own) and enables it. Off: when the
    /// step is left, so that changing one's mind does not ask for it again.
    fn set_quick(&mut self, on: bool, cx: &mut Context<Self>) {
        let already = self.quick.as_ref().is_some_and(|q| q.on);
        if already {
            self.quick_off = !on;
            self.say(lines::switch("quick", on), None, cx);
            cx.notify();
            return;
        }
        let (true, Some(info), Some(q)) = (on, self.created.clone(), self.quick.clone()) else { return };
        let method = q.availability.method();
        let dialog = cx.new(|cx| {
            let mut d = SecDialog::new(DialogKind::QuickUnlock, info.db, info.name, Some(info.dir), cx);
            d.set_quick_method(method);
            d
        });
        let sub = cx.subscribe(&dialog, |this, _, ev: &DialogEvent, cx| match ev {
            DialogEvent::Changed => {
                this.ask_quick(false, cx);
                this.say(lines::switch("quick", true), Some(Gesture::Happy), cx);
            }
            DialogEvent::Closed => {
                this.quick_dialog = None;
                this.focus_request = Some(9);
                cx.notify();
            }
            _ => {}
        });
        self.quick_dialog = Some((dialog, sub));
        cx.notify();
    }

    pub(super) fn turn_quick_off(&mut self, cx: &mut Context<Self>) {
        let Some(db) = self.created.as_ref().map(|i| i.db.clone()) else { return };
        cx.background_spawn(async move {
            let res = match quick_unlock::folder_id(&db) {
                Some(id) => quick_unlock::disable(quick_unlock::system(), &db, &id),
                None => Ok(()),
            };
            if let Err(e) = res {
                crate::diag::warn("unlock: could not disable quick unlock", &[("error", crate::diag::err(&e))]);
            }
        })
        .detach();
        if let Some(q) = self.quick.as_mut() {
            q.on = false;
        }
    }

    // -- system --------------------------------------------------------------------------------------

    fn system_pane(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.settings;
        let rows = [
            parts::switch_row(t, "onb-autostart", wording::autostart_title(), wording::autostart_detail(), self.autostart, parts::select(cx, |this, v, cx| {
                this.autostart = v;
                cx.emit(OnboardingEvent::Autostart(v));
                this.say(lines::switch("autostart", v), None, cx);
                cx.notify();
            }))
            .into_any_element(),
            parts::switch_row(t, "onb-tray", wording::tray_close_title(), wording::tray_close_detail(), s.close_to_tray, parts::select(cx, |this, v, cx| {
                this.change(|s| s.close_to_tray = v, cx);
                this.say(lines::switch("tray", v), None, cx);
            }))
            .into_any_element(),
            parts::switch_row(t, "onb-crash", folio_i18n::tr_static!("onb-crash-title"), folio_i18n::tr_static!("onb-crash-text"), s.crash_reports, parts::select(cx, |this, v, cx| {
                this.change(|s| s.crash_reports = v, cx);
                this.say(lines::switch("crash", v), None, cx);
            }))
            .into_any_element(),
        ];
        div().flex().flex_col().gap(t.space_3).child(parts::rows(t, rows)).child(parts::tip(t, IconName::ShieldCheck, folio_i18n::tr_static!("onb-system-tip"))).into_any_element()
    }

    // -- search engine ------------------------------------------------------------------------------

    pub(super) fn pick_engine(&mut self, b: BrowserEngine, cx: &mut Context<Self>) {
        crate::diag::info("onboarding: browser search engine chosen", &[("engine", b.id().into())]);
        self.change(|s| s.browser_search = Some(b.id().to_string()), cx);
        self.say(folio_i18n::tr_static!("onb-se-say-picked"), Some(Gesture::Happy), cx);
    }

    /// A choice screen: the main engines in a random order, nothing preselected, and «Más buscadores» for the rest.
    /// Compact tiles (logo and name); what the pointed-at (or chosen) engine is, on one line under the grid.
    fn search_pane(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let current = self.settings.browser_engine();
        let mut tiles: Vec<AnyElement> = self.engines.clone().into_iter().map(|b| self.engine_tile(b, current == Some(b), t, cx)).collect();
        // «Más buscadores»: the chosen one shows here when it is one of the rest
        let other = current.filter(|b| !self.engines.contains(b));
        let (picker, at) = (self.picker.clone(), self.more_at.clone());
        let more = parts::control(t, "onb-se-more")
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(TILE_H))
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .px(t.space_2)
            .rounded(t.radius_md)
            .border_1()
            .border_color(if other.is_some() { t.accent } else { t.border })
            .bg(if other.is_some() { t.accent_faint } else { t.bg_content })
            .hover(|s| s.border_color(if other.is_some() { t.accent } else { t.border_strong }))
            .child(crate::settings_browser_search::spot(self.more_at.clone()))
            .child(match other {
                Some(b) => img(SharedString::from(b.logo())).flex_none().size(px(LOGO)).object_fit(ObjectFit::Contain).into_any_element(),
                None => Icon::new(IconName::Ellipsis).size(t.icon_md).color(t.text_muted).into_any_element(),
            })
            .child(div().flex_1().min_w_0().truncate().text_size(t.text_meta).font_weight(FontWeight::SEMIBOLD).text_color(if other.is_some() { t.text_strong } else { t.text_secondary }).child(other.map(|b| b.name()).unwrap_or(folio_i18n::tr_static!("onb-se-more"))))
            .children(other.is_none().then(|| Icon::new(IconName::ChevronDown).size(t.icon_xs).color(t.text_faint)))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if *over && this.engine_over.is_some() {
                    this.engine_over = None;
                    cx.notify();
                }
            }))
            .on_click(move |_, w, cx| {
                let b = at.get();
                picker.update(cx, |p, cx| p.toggle(b, false, current, w, cx));
            });
        tiles.push(more.into_any_element());
        let mut grid = div().flex().flex_col().gap(t.space_1_5);
        let mut it = tiles.into_iter().peekable();
        while it.peek().is_some() {
            let mut row = div().flex().gap(t.space_1_5);
            for _ in 0..COLUMNS {
                row = row.child(it.next().unwrap_or_else(|| div().flex_1().into_any_element()));
            }
            grid = grid.child(row);
        }
        // what the engine under the pointer (or the chosen one) is: its line and its tags, never cut
        let about = self.engine_over.or(current);
        let info = div()
            .min_h(px(44.))
            .flex()
            .flex_col()
            .gap(t.space_1)
            .text_size(t.text_meta)
            .line_height(relative(t.line_normal))
            .text_color(t.text_muted)
            .child(match about {
                Some(b) => div().child(format!("{} · {}", b.name(), b.note())).into_any_element(),
                None => div().child(folio_i18n::tr_static!("onb-se-hint")).into_any_element(),
            })
            .children(about.map(|b| div().flex().flex_wrap().gap(t.space_1).children(b.tags().iter().map(|tag| crate::settings_browser_search::tag_pill(tag.label(), t)))));
        let info = match about {
            Some(b) => fade_in(info, SharedString::from(format!("onb-se-about-{}", b.id())), t).into_any_element(),
            None => info.into_any_element(),
        };
        let mut col = div()
            .flex()
            .flex_col()
            .gap(t.space_2_5)
            .child(div().flex().flex_col().gap(t.space_0_5).child(div().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr_static!("onb-se-title"))).child(parts::sub(t, folio_i18n::tr_static!("onb-se-sub"))))
            .child(grid)
            .child(info)
            .child(self.picker.clone());
        if current.is_some_and(|b| b.needs_url()) {
            col = col.child(crate::settings_browser_search::server_block("onb-searx-in", self.search_server.clone(), self.settings.browser_search_server.as_deref(), t));
        }
        col.into_any_element()
    }

    fn engine_tile(&self, b: BrowserEngine, on: bool, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        parts::control(t, SharedString::from(format!("onb-se-{}", b.id())))
            .flex_1()
            .min_w_0()
            .h(px(TILE_H))
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .px(t.space_2)
            .rounded(t.radius_md)
            .border_1()
            .border_color(if on { t.accent } else { t.border })
            .bg(if on { t.accent_faint } else { t.bg_content })
            .hover(|s| s.border_color(if on { t.accent } else { t.border_strong }))
            .child(img(SharedString::from(b.logo())).flex_none().size(px(LOGO)).object_fit(ObjectFit::Contain))
            .child(div().flex_1().min_w_0().truncate().text_size(t.text_meta).font_weight(FontWeight::SEMIBOLD).text_color(if on { t.text_strong } else { t.text_secondary }).child(b.name().trim_start_matches("Microsoft ")))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                let next = if *over { Some(b) } else if this.engine_over == Some(b) { None } else { return };
                if this.engine_over != next {
                    this.engine_over = next;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.pick_engine(b, cx)))
            .into_any_element()
    }
}

const COLUMNS: usize = 3;
const TILE_H: f32 = 40.;
const LOGO: f32 = 20.;