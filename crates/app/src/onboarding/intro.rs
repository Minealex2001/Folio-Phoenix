//! Around the notebook steps: the welcome, Quill's introduction, «¿Qué quieres traer?» (also the «Importar»
//! side of «Nueva libreta») and the resume after closing mid-way.

use folio_ui::forms::Segmented;
use folio_ui::motion::{glided, slide_in, stagger};
use folio_ui::{Tokens, tap};
use gpui::{FontWeight, PathPromptOptions, relative};

use super::*;
use crate::first_run;

const STAGGER: Duration = Duration::from_millis(60);
const RISE: Duration = Duration::from_millis(400);

fn skills() -> [(Skill, IconName, &'static str, &'static str); 4] {
    [
        (Skill::Find, IconName::Search, folio_i18n::tr_static!("onb-skill-find"), folio_i18n::tr_static!("onb-skill-find-text")),
        (Skill::Remember, IconName::Brain, folio_i18n::tr_static!("onb-skill-remember"), folio_i18n::tr_static!("onb-skill-remember-text")),
        (Skill::Act, IconName::Pencil, folio_i18n::tr_static!("onb-skill-act"), folio_i18n::tr_static!("onb-skill-act-text")),
        (Skill::Listen, IconName::Mic, folio_i18n::tr_static!("onb-skill-listen"), folio_i18n::tr_static!("onb-skill-listen-text")),
    ]
}

impl Onboarding {
    // -- welcome -----------------------------------------------------------------------------------

    pub(super) fn welcome_body(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        if self.phone.is_some() {
            return self.welcome_phone(t, cx);
        }
        let feature = |icon: IconName, name: &'static str, text: &'static str| {
            parts::plate(t)
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .px(t.space_4)
                .py(t.space_3)
                .child(Icon::new(icon).size(t.icon_lg).color(t.accent_text))
                .child(div().pt(t.space_2).text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(name))
                .child(div().text_size(t.text_sm).line_height(relative(t.line_normal)).text_color(t.text_secondary).child(text))
        };
        let ep = self.entry;
        let rise = |el: gpui::Div, id: &'static str, i: usize| stagger(el.w_full(), replay_id(id, ep), t, i, STAGGER, RISE);
        let features = div()
            .flex()
            .gap(t.space_2_5)
            .child(feature(IconName::FileText, folio_i18n::tr_static!("onb-feat-notes"), folio_i18n::tr_static!("onb-feat-notes-text")))
            .child(feature(IconName::SquareCheck, folio_i18n::tr_static!("onb-feat-tasks"), folio_i18n::tr_static!("onb-feat-tasks-text")))
            .child(feature(IconName::Mic, folio_i18n::tr_static!("onb-feat-meetings"), folio_i18n::tr_static!("onb-feat-meetings-text")));
        // Who comes back with an account does not make a notebook first. On a computer it is in «Traer lo que ya tengo».
        let web = cfg!(target_arch = "wasm32");
        let cloud = self.cloud.read(cx);
        let signed = !matches!(cloud.session(), crate::cloud::Session::None);
        let email = cloud.email().filter(|_| signed);
        let account = web.then(|| {
            div()
                .rounded(t.radius_lg)
                .bg(t.surface.opacity(0.88))
                .child(Button::new("onb-w-account", if signed { folio_i18n::tr_static!("cloud-acct-see-notebooks") } else { folio_i18n::tr_static!("onb-welcome-account") }).outline().size(ControlSize::Xl).on_click(cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::CloudNotebooks))))
        });
        let foot: SharedString = match email {
            Some(e) => folio_i18n::tr!("onb-welcome-foot-in", email = e.as_str()).into(),
            None if web => folio_i18n::tr_static!("onb-welcome-foot-web").into(),
            None => folio_i18n::tr_static!("onb-welcome-foot").into(),
        };
        let buttons = div()
            .flex()
            .justify_center()
            .gap(t.space_2)
            .child(Button::new("onb-w-new", folio_i18n::tr_static!("onb-welcome-start")).primary().size(ControlSize::Xl).trailing_icon(IconName::ArrowRight).on_click(cx.listener(|this, _, _, cx| this.start(false, cx))))
            .children(account)
            .child(div().rounded(t.radius_lg).bg(t.surface.opacity(0.88)).child(Button::new("onb-w-imp", folio_i18n::tr_static!("onb-welcome-import")).outline().size(ControlSize::Xl).on_click(cx.listener(|this, _, _, cx| this.start(true, cx)))));
        let gap = if self.short { t.space_4 } else { t.space_6 };
        div()
            .w_full()
            .max_w(px(720.))
            .flex()
            .flex_col()
            .items_center()
            .child(rise(
                div()
                    .text_center()
                    .font_family(t.title_family())
                    .text_size(px(if self.short { 46. } else { 54. }))
                    .line_height(relative(1.1))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_strong)
                    .child(folio_i18n::tr_static!("onb-welcome-title")),
                "onb-w-0",
                0,
            ))
            .child(rise(
                div().pt(t.space_3).text_center().text_size(t.text_xl).line_height(relative(t.line_normal)).text_color(t.text_secondary).child(folio_i18n::tr_static!("onb-welcome-sub")),
                "onb-w-1",
                1,
            ))
            .child(rise(div().pt(gap).child(features), "onb-w-2", 2))
            .child(rise(div().pt(gap).child(buttons), "onb-w-3", 3))
            .child(rise(div().pt(t.space_3).text_center().text_size(t.text_meta).text_color(t.text_muted).child(foot), "onb-w-4", 4))
            .children(self.error_line(t))
            .into_any_element()
    }

    /// The welcome on a phone: what it is and where to go, at the thumb.
    fn welcome_phone(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let ep = self.entry;
        let rise = |el: gpui::Div, id: &'static str, i: usize| stagger(el.w_full(), replay_id(id, ep), t, i, STAGGER, RISE);
        let web = cfg!(target_arch = "wasm32");
        let cloud = self.cloud.read(cx);
        let signed = !matches!(cloud.session(), crate::cloud::Session::None);
        let foot: SharedString = match cloud.email().filter(|_| signed) {
            Some(e) => folio_i18n::tr!("onb-welcome-foot-in", email = e.as_str()).into(),
            None if web => folio_i18n::tr_static!("onb-welcome-foot-web").into(),
            None => folio_i18n::tr_static!("onb-welcome-foot").into(),
        };
        let account = if signed { folio_i18n::tr_static!("cloud-acct-see-notebooks") } else { folio_i18n::tr_static!("onb-welcome-account") };
        let buttons = div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(Button::new("onb-w-new", folio_i18n::tr_static!("onb-welcome-start")).primary().size(ControlSize::Xl).wide().trailing_icon(IconName::ArrowRight).on_click(cx.listener(|this, _, _, cx| this.start(false, cx))))
            .child(Button::new("onb-w-account", account).outline().size(ControlSize::Xl).wide().on_click(cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::CloudNotebooks))))
            .child(Button::new("onb-w-imp", folio_i18n::tr_static!("onb-welcome-import")).ghost().size(ControlSize::Xl).wide().on_click(cx.listener(|this, _, _, cx| this.start(true, cx))));
        div()
            .w_full()
            .flex()
            .flex_col()
            .text_center()
            .child(rise(parts::title(t, folio_i18n::tr_static!("onb-welcome-title")).text_size(px(34.)).line_height(relative(1.1)), "onb-w-0", 0))
            .child(rise(div().pt(t.space_2).text_size(t.text_body).line_height(relative(t.line_normal)).text_color(t.text_secondary).child(folio_i18n::tr_static!("onb-welcome-sub")), "onb-w-1", 1))
            .child(rise(div().pt(t.space_6).child(buttons), "onb-w-3", 2))
            .child(rise(div().pt(t.space_2).text_size(t.text_meta).text_color(t.text_muted).child(foot), "onb-w-4", 3))
            .children(self.error_line(t))
            .into_any_element()
    }

    // -- the language, on the first screen -----------------------------------------------------------

    /// «Sistema (…) | Español | English» in the corner of the welcome screen. Choosing one applies it at once
    /// (this screen is drawn again in it) and is kept in the settings; the first one follows the system.
    pub(super) fn language_picker(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.step != Step::Welcome || self.mode != Mode::FirstRun {
            return None;
        }
        let mut options = vec![(folio_i18n::tr!("language-system", name = folio_i18n::system_lang().native_name()).into(), Some(IconName::Languages))];
        options.extend(folio_i18n::Lang::ALL.iter().map(|l| (SharedString::from(l.native_name()), None)));
        let chosen = match self.settings.language.as_deref().and_then(folio_i18n::Lang::from_code) {
            None => 0,
            Some(l) => 1 + folio_i18n::Lang::ALL.iter().position(|x| *x == l).unwrap_or(0),
        };
        // (a phone has no room for the system's: it is the one that comes chosen)
        let all = usize::from(self.phone.is_none());
        let chosen = if all == 1 { chosen } else { folio_i18n::Lang::ALL.iter().position(|x| *x == folio_i18n::lang()).unwrap_or(0) };
        let options = options.split_off(1 - all);
        let seg = Segmented::new("onb-language", options, chosen).on_select(parts::select(cx, move |this, i: usize, cx| {
            let i = i + 1 - all;
            let code = i.checked_sub(1).and_then(|n| folio_i18n::Lang::ALL.get(n)).map(|l| l.code());
            this.choose_language(code, cx);
        }));
        Some(stagger(div().child(seg), replay_id("onb-w-lang", self.entry), t, 5, STAGGER, RISE).into_any_element())
    }

    // -- «Hola, soy Quill» -------------------------------------------------------------------------

    pub(super) fn hello_body(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let phone = self.phone.is_some();
        let told = skills().iter().find(|s| Some(s.0) == self.skill).map(|s| s.3).unwrap_or(folio_i18n::tr_static!("onb-skill-tap"));
        let cards = skills().map(|(skill, icon, name, _)| {
            let on = self.skill == Some(skill);
            let over = self.skill_over == Some(skill);
            // It rises under the pointer, and its icon grows when it is the one chosen.
            let up = glided(SharedString::from(format!("onb-skill-up-{name}")), t, if over { 2. } else { 0. }, t.motion_base, 0.2, window, cx);
            let big = glided(SharedString::from(format!("onb-skill-big-{name}")), t, if on { 4. } else { 0. }, t.motion_slow, 0.35, window, cx);
            let card = parts::control(t, SharedString::from(format!("onb-skill-{name}")))
                .relative()
                .top(px(-up))
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(t.space_1_5)
                .px(if self.phone.is_some() { t.space_1 } else { t.space_2_5 })
                .py(t.space_3)
                .rounded(t.radius_lg)
                .border_1()
                .border_color(if on { t.accent } else if over { t.text_faint } else { t.border_strong })
                .bg(if on { t.surface.blend(t.accent_soft) } else { t.surface.opacity(0.9) })
                .child(div().h(px(24.)).flex().items_center().child(Icon::new(icon).size(px(20. + big)).color(if on { t.accent_text } else { t.text_secondary })))
                .child(div().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(name))
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    if *over {
                        this.skill_over = Some(skill);
                    } else if this.skill_over == Some(skill) {
                        this.skill_over = None;
                    }
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.skill = Some(skill);
                    cx.notify();
                }));
            div().flex_1().min_w_0().child(card)
        });
        let text = div().w_full().text_size(t.text_lg).line_height(relative(t.line_normal)).text_color(t.text).child(told);
        let text = slide_in(text, SharedString::from(format!("onb-told-{:?}", self.skill)), t, Edge::Bottom, px(8.), Duration::from_millis(280));
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(parts::title(t, folio_i18n::tr_static!("onb-hello-title")).text_size(px(if phone { 30. } else if self.short { 40. } else { 48. })))
            .child(div().pt(t.space_2).max_w(px(460.)).text_size(if phone { t.text_body } else { t.text_xl }).line_height(relative(1.5)).text_color(t.text).child(folio_i18n::tr_static!("onb-hello-sub")))
            .child(div().pt(t.space_5).flex().gap(if phone { t.space_1_5 } else { t.space_2 }).children(cards))
            .child(parts::plate(t).mt(t.space_2_5).min_h(px(66.)).px(t.space_4).py(t.space_3).flex().items_center().child(text))
            .child(if phone {
                div()
                    .pt(t.space_5)
                    .flex()
                    .items_center()
                    .gap(t.space_1)
                    .child(IconButton::new("onb-h-back", IconName::ArrowLeft).size(ControlSize::Xl).tooltip(folio_i18n::tr_static!("common-back")).on_click(cx.listener(|this, _, _, cx| this.back(cx))))
                    .child(Button::new("onb-h-next", folio_i18n::tr_static!("onb-hello-next")).primary().size(ControlSize::Xl).wide().trailing_icon(IconName::ArrowRight).on_click(cx.listener(|this, _, _, cx| this.next(cx))))
            } else {

                div()
                    .pt(t.space_5)
                    .flex()
                    .items_center()
                    .gap(t.space_2_5)
                    .child(Button::new("onb-h-next", folio_i18n::tr_static!("onb-hello-next")).primary().size(ControlSize::Xl).trailing_icon(IconName::ArrowRight).on_click(cx.listener(|this, _, _, cx| this.next(cx))))
                    .child(Button::new("onb-h-back", folio_i18n::tr_static!("common-back")).ghost().size(ControlSize::Lg).icon(IconName::ArrowLeft).on_click(cx.listener(|this, _, _, cx| this.back(cx))))
            })
            .into_any_element()
    }

    // -- «¿Qué quieres traer?» ---------------------------------------------------------------------

    /// «Nueva | Importar», over the first step of «Nueva libreta».
    pub(super) fn new_or_import(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        (self.mode == Mode::NewNotebook && self.created.is_none()).then(|| {
            let seg = Segmented::new("onb-newimp", vec![(folio_i18n::tr_static!("onb-seg-new").into(), Some(IconName::Plus)), (folio_i18n::tr_static!("onb-seg-import").into(), Some(IconName::Download))], usize::from(self.import_tab)).on_select(parts::select(cx, |this, i, cx| {
                this.import_tab = i == 1;
                this.error = None;
                this.say(this.entry_line(if this.import_tab { Step::Import } else { Step::Name }), None, cx);
                cx.notify();
            }));
            div().flex().pb(t.space_4).child(seg).into_any_element()
        })
    }

    pub(super) fn import_body(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let found = match self.old_vaults.len() {
            0 => folio_i18n::tr!("onb-old-none"),
            n => folio_i18n::tr!("onb-old-found", count = n),
        };
        let mut old = div().flex().flex_col().gap(t.space_1).child(parts::option(t, "onb-old-pick", IconName::Leaf, folio_i18n::tr_static!("onb-old-title"), found, None, cx.listener(|this, _, _, cx| this.pick_old(cx))));
        for (i, v) in self.old_vaults.iter().enumerate() {
            let dir = v.dir.clone();
            old = old.child(
                tap(SharedString::from(format!("onb-old-{i}")))
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .ml(t.space_8)
                    .px(t.space_3)
                    .h(t.control_md)
                    .rounded(t.radius_md)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover))
                    .text_size(t.text_meta)
                    .child(Icon::new(if v.encrypted { IconName::Lock } else { IconName::BookOpen }).size(t.icon_sm).color(t.text_muted))
                    .child(div().flex_1().min_w_0().truncate().text_color(t.text_strong).child(v.label()))
                    .child(div().flex_none().text_color(t.accent_text).child(folio_i18n::tr_static!("onb-old-bring")))
                    .on_click(cx.listener(move |this, _, _, cx| this.import_old(None, Some(dir.clone()), cx))),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .children(self.new_or_import(t, cx))
            .child(parts::title(t, folio_i18n::tr_static!("onb-imp-title")))
            .child(div().pb(t.space_2).child(parts::sub(t, folio_i18n::tr_static!("onb-imp-sub"))))
            .child(parts::option(t, "onb-imp-cloud", IconName::CloudCheck, folio_i18n::tr_static!("onb-title-cloud"), folio_i18n::tr_static!("onb-imp-cloud-text"), None, cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::CloudNotebooks))))
            .children((!cfg!(target_arch = "wasm32")).then_some(old)) // (its notebooks are files of a computer)
            .child(parts::option(t, "onb-imp-backup", IconName::Upload, folio_i18n::tr_static!("onb-imp-backup"), folio_i18n::tr_static!("onb-imp-backup-text"), None, cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::RestoreBackup))))
            .child(parts::option(t, "onb-imp-md", IconName::FolderOpen, folio_i18n::tr_static!("onb-imp-md"), folio_i18n::tr_static!("onb-imp-md-text"), None, cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::Import))))
            .child(parts::option(t, "onb-imp-notion", IconName::FileText, folio_i18n::tr_static!("onb-imp-notion"), folio_i18n::tr_static!("onb-imp-notion-text"), None, cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::Import))))
            .children(self.error_line(t))
            .into_any_element()
    }

    /// The guided migration of the import dialog, which asks for the password of an encrypted
    /// notebook and shows the progress and the summary. `dirs`: where to look (None: this computer).
    fn import_old(&mut self, dirs: Option<Vec<PathBuf>>, select: Option<PathBuf>, cx: &mut Context<Self>) {
        self.error = None;
        let dirs = dirs.unwrap_or_else(first_run::old_app_dirs);
        cx.emit(OnboardingEvent::ImportOld { dirs, select });
        cx.notify();
    }

    fn pick_old(&mut self, cx: &mut Context<Self>) {
        let forced = first_run::test_pick("FOLIO_TEST_PICK_OLD");
        let ask = forced.is_none().then(|| crate::picker::paths(cx, PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(folio_i18n::tr_static!("onb-old-search-here").into()) }));
        self.task = Some(cx.spawn(async move |this, cx| {
            let picked = match (forced, ask) {
                (Some(p), _) => Some(p),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()),
                _ => None,
            };
            let Some(dir) = picked else { return };
            // The old app's folder, its `folio_vaults`, one notebook's folder or its `repo` folder: the
            // dialog lists what it finds there (or says it found nothing).
            let dir = if dir.file_name().is_some_and(|n| n == "repo") && folio_store::fs::is_file(&dir.join("tree.json")) { dir.parent().map(|p| p.to_path_buf()).unwrap_or(dir) } else { dir };
            this.update(cx, |this, cx| {
                let one = folio_store::oldvault::probe_old_vault(&dir).is_ok().then(|| dir.clone());
                this.import_old(Some(vec![dir]), one, cx);
            })
            .ok();
        }));
    }

    // -- resume ------------------------------------------------------------------------------------

    pub(super) fn resume_body(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let name = self.name_text(cx);
        let row = |state: u8, text: String| {
            let (icon, color) = match state {
                0 => (IconName::CircleCheck, t.accent_text),
                1 => (IconName::TriangleAlert, t.warning),
                _ => (IconName::Circle, t.text_faint),
            };
            div()
                .flex()
                .items_center()
                .gap(t.space_2_5)
                .text_size(t.text_md)
                .text_color(if state == 2 { t.text_muted } else { t.text })
                .child(Icon::new(icon).size(t.icon_sm).color(color))
                .child(div().flex_1().min_w_0().child(text))
        };
        let resume = self.resume.unwrap_or(Resume::AfterNotebook);
        let (title, sub) = match resume {
            Resume::BeforeNotebook => (folio_i18n::tr_static!("onb-resume-title"), folio_i18n::tr_static!("onb-resume-before")),
            Resume::AtKey => (folio_i18n::tr_static!("onb-resume-key-title"), folio_i18n::tr_static!("onb-resume-key")),
            Resume::AfterNotebook => (folio_i18n::tr_static!("onb-resume-title"), folio_i18n::tr_static!("onb-resume-after")),
        };
        let mut rows = div().flex().flex_col().gap(t.space_2);
        match resume {
            Resume::BeforeNotebook => {
                rows = rows.child(row(0, folio_i18n::tr!("onb-resume-name", name = name.as_str()))).child(row(0, if self.encrypted { folio_i18n::tr!("onb-resume-encrypted") } else { folio_i18n::tr!("onb-resume-plain") }));
                if self.encrypted {
                    rows = rows.child(row(2, folio_i18n::tr!("onb-resume-pw-key")));
                }
            }
            Resume::AtKey => {
                rows = rows.child(row(0, folio_i18n::tr!("onb-resume-created-encrypted", name = name.as_str()))).child(row(1, folio_i18n::tr!("onb-resume-key-unconfirmed")));
            }
            Resume::AfterNotebook => {
                rows = rows.child(row(0, folio_i18n::tr!("onb-resume-created", name = name.as_str())));
                if self.encrypted {
                    let has_key = self.created.as_ref().and_then(|i| keys::recovery_created_ms(&i.db)).is_some();
                    rows = rows.child(if has_key { row(0, folio_i18n::tr!("onb-resume-key-saved")) } else { row(1, folio_i18n::tr!("onb-resume-no-key")) });
                }
            }
        }
        rows = rows.child(row(2, steps_left(&self.settings, self.has_account)));
        let mut col = div().flex().flex_col().gap(t.space_3).child(parts::title(t, title)).child(parts::sub(t, sub)).child(rows);
        if resume == Resume::AtKey {
            col = col
                .child(div().pt(t.space_1).child(parts::field(t, folio_i18n::tr_static!("onb-resume-pw-label"), self.resume_pw.clone())))
                .child(parts::tip(t, IconName::Info, folio_i18n::tr_static!("onb-resume-pw-tip")));
        }
        col.children(self.error_line(t)).into_any_element()
    }
}

/// The settings steps from the one that was open when Folio closed.
fn steps_left(s: &Settings, account: bool) -> String {
    let from = s.first_run.as_ref().and_then(|m| Step::from_key(&m.step)).map(Step::number).unwrap_or(0);
    [(Step::Look, folio_i18n::tr_static!("onb-title-look")), (Step::Device, folio_i18n::tr_static!("onb-title-device")), (Step::Cloud, folio_i18n::tr_static!("onb-title-cloud")), (Step::Meet, folio_i18n::tr_static!("onb-title-meet")), (Step::Quill, folio_i18n::tr_static!("onb-title-quill"))].into_iter().filter(|(s, _)| s.number() >= from && !(cfg!(target_arch = "wasm32") && matches!(s, Step::Device | Step::Meet | Step::Quill)) && !(account && *s == Step::Cloud)).map(|(_, n)| n).collect::<Vec<_>>().join(", ")
}
