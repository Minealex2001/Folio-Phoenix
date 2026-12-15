//! The screens of the first use that are not the notebook steps: welcome, «¿Qué quieres traer?»
//! (also the «Importar» side of «Nueva libreta»), resume after closing mid-way, «Hazlo tuyo», «En tu
//! equipo» and «Extras». Every control changes the real setting at once (see `onboarding.rs` for the
//! flow and the events the app answers).

use std::sync::atomic::Ordering;
use std::time::Duration;

use folio_meeting::models::{ModelSpec, SPEAKER_MODELS};
use folio_ui::TitleFont;
use folio_ui::forms::{Segmented, SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{replay_id, stagger};
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, Chip, ProgressBar, Switch, Tone};
use folio_ui::surfaces::CalloutTone;
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, PathPromptOptions, SharedString, div, px};

use crate::first_run::{self, Resume};
use crate::meeting_models::{self as mm, ModelState};
use crate::onboarding::{Onboarding, OnboardingEvent, Step};
use crate::prefs::{Accent, AppearancePref};

const STAGGER: Duration = Duration::from_millis(40);

impl Onboarding {
    // -- welcome -------------------------------------------------------------------------------

    pub(crate) fn welcome_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let rise = Duration::from_millis(400);
        let ep = self.epoch;
        let card = |id: &'static str, icon: IconName, main: bool, title: &'static str, detail: &'static str, cta: &'static str| {
            div()
                .id(id)
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(240.))
                .gap(t.space_2)
                .p(t.space_5)
                .rounded(t.radius_lg)
                .border_1()
                .border_color(if main { t.accent } else { t.border })
                .bg(if main { t.accent_soft } else { t.surface })
                .cursor_pointer()
                .hover(|s| s.border_color(t.accent))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(32.))
                        .rounded(t.radius_md)
                        .bg(if main { t.accent } else { t.chip })
                        .child(Icon::new(icon).size(t.icon_md).color(if main { t.on_accent } else { t.text_muted })),
                )
                .child(div().pt(t.space_2).text_size(t.text_lg).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title))
                .child(div().text_size(t.text_sm).line_height(gpui::relative(t.line_relaxed)).text_color(t.text_muted).child(detail))
                .child(div().flex_1())
                .child(div().flex().items_center().gap(t.space_1).pt(t.space_3).text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.accent_text).child(cta).child(Icon::new(IconName::ArrowRight).size(t.icon_sm).color(t.accent_text)))
        };
        let start = card("onb-w-new", IconName::Plus, true, "Empezar una libreta", "Unos dos minutos: nombre, protección y cómo quieres que se vea.", "Empezar")
            .on_click(cx.listener(|this, _, _, cx| {
                this.imported = false;
                this.go(Step::Name, cx)
            }));
        let n_old = self.old_vaults.len();
        let mut bring = card(
            "onb-w-imp",
            IconName::Upload,
            false,
            "Traer lo que ya tengo",
            "Del Folio anterior, una copia de seguridad, una carpeta de Markdown u Obsidian, o Notion.",
            "Elegir qué traer",
        )
        .on_click(cx.listener(|this, _, _, cx| {
            // The stepper shows the import path from here on.
            this.imported = true;
            this.go(Step::Import, cx)
        }));
        if n_old > 0 {
            bring = bring.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .text_size(t.text_xs)
                    .text_color(t.text_muted)
                    .child(div().size(px(6.)).rounded(t.radius_full).bg(t.accent))
                    .child(format!("Folio anterior en este equipo · {n_old} libreta{}", if n_old == 1 { "" } else { "s" })),
            );
        }
        let cards = div().flex().flex_wrap().gap(t.space_4).child(start).child(bring);
        let leaf = div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(56.))
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.accent_soft)
            .child(Icon::new(IconName::Leaf).size(px(28.)).color(t.accent_text));
        let restore = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space_2)
            .text_size(t.text_sm)
            .text_color(t.text_muted)
            .child("¿Vienes de otro equipo con Folio?")
            .child(
                div()
                    .id("onb-w-restore")
                    .text_color(t.accent_text)
                    .underline()
                    .cursor_pointer()
                    .child("Restaurar una copia (.foliobackup)")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::RestoreBackup))),
            );
        div()
            .flex()
            .flex_col()
            .gap(t.space_5)
            .w_full()
            .max_w(px(620.))
            .pt(if self.narrow { t.space_2 } else { px(48.) })
            .child(stagger(leaf, replay_id("onb-w-0", ep), t, 0, STAGGER, rise))
            .child(stagger(
                div()
                    .font_family(t.title_family())
                    .text_size(px(if self.narrow { 34. } else { 42. }))
                    .line_height(gpui::relative(1.1))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_strong)
                    .child(div().child("Un sitio tranquilo"))
                    .child(div().child("para lo que piensas.")),
                replay_id("onb-w-1", ep),
                t,
                1,
                STAGGER,
                rise,
            ))
            .child(stagger(
                div().max_w(px(440.)).text_size(t.text_lg).line_height(gpui::relative(t.line_relaxed)).text_color(t.text_muted).child("Folio guarda tus notas en este equipo. Sin cuenta y sin nube, salvo que algún día tú lo quieras."),
                replay_id("onb-w-2", ep),
                t,
                2,
                STAGGER,
                rise,
            ))
            .child(stagger(div().pt(t.space_2).child(cards), replay_id("onb-w-3", ep), t, 3, STAGGER, rise))
            .child(stagger(restore, replay_id("onb-w-4", ep), t, 4, STAGGER, rise))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .pt(t.space_6)
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .child(Icon::new(IconName::Info).size(t.icon_xs).color(t.text_faint))
                    .child("Todo lo que elijas se puede cambiar luego en Ajustes."),
            )
            .children(self.error.clone().map(|e| div().text_size(t.text_sm).text_color(t.danger_text).child(e)))
            .into_any_element()
    }

    // -- «¿Qué quieres traer?» ---------------------------------------------------------------------

    pub(crate) fn import_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let source = |icon: IconName, title: &'static str, detail: SharedString| {
            div()
                .flex()
                .flex_col()
                .gap(t.space_2)
                .p(t.space_4)
                .rounded(t.radius_lg)
                .border_1()
                .border_color(t.border)
                .bg(t.surface)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2_5)
                        .child(Icon::new(icon).size(t.icon_md).color(t.accent_text))
                        .child(div().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title)),
                )
                .child(div().text_size(t.text_sm).line_height(gpui::relative(t.line_relaxed)).text_color(t.text_muted).child(detail))
        };
        let busy = self.busy;
        // The old Folio: the notebooks found on this computer, or a folder picked by hand.
        let mut old = source(
            IconName::Folder,
            "Folio anterior",
            if self.old_vaults.is_empty() {
                "No se ha encontrado el Folio anterior en este equipo. Si tienes su carpeta, elígela: el original no se toca.".into()
            } else {
                format!("Encontrado en este equipo: {} libreta{}. El original no se toca.", self.old_vaults.len(), if self.old_vaults.len() == 1 { "" } else { "s" }).into()
            },
        );
        for (i, v) in self.old_vaults.iter().enumerate() {
            let dir = v.dir.clone();
            old = old.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .px(t.space_3)
                    .py(t.space_2)
                    .rounded(t.radius_md)
                    .bg(t.bg_content)
                    .child(Icon::new(if v.encrypted { IconName::Lock } else { IconName::BookOpen }).size(t.icon_sm).color(t.text_muted))
                    .child(div().flex_1().min_w_0().truncate().text_color(t.text_strong).child(v.label()))
                    .children(v.encrypted.then(|| div().text_size(t.text_xs).text_color(t.text_faint).child("Cifrada")))
                    .child(Button::new(SharedString::from(format!("onb-old-{i}")), "Traer").outline().sm().disabled(busy).on_click(cx.listener(move |this, _, _, cx| this.import_old(None, Some(dir.clone()), cx)))),
            );
        }
        old = old
            .child(div().flex().child(Button::new("onb-old-pick", "Elegir carpeta…").ghost().sm().icon(IconName::FolderOpen).disabled(busy).on_click(cx.listener(|this, _, _, cx| this.pick_old(cx)))))
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child("Cada libreta antigua se trae a una libreta nueva. Para traer otra, vuelve aquí después."));
        let backup = source(IconName::Upload, "Copia de seguridad de Folio", "Un archivo .foliobackup de este u otro equipo. Se restaura tal cual, con su cifrado.".into()).child(
            div().flex().child(Button::new("onb-imp-backup", "Elegir archivo…").outline().sm().disabled(busy).on_click(cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::RestoreBackup)))),
        );
        let files = source(
            IconName::FileText,
            "Markdown, Obsidian o Notion",
            "Una carpeta de archivos .md con sus subcarpetas, enlaces [[ ]] e imágenes, o el ZIP de «Exportar» de Notion en formato Markdown y CSV.".into(),
        )
        .child(div().flex().child(Button::new("onb-imp-files", "Elegir…").outline().sm().disabled(busy).on_click(cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::Import)))));
        let col = div()
            .flex()
            .flex_col()
            .gap(t.space_4)
            .w_full()
            .child(self.heading(t, "¿Qué quieres traer?", "Se crea una libreta nueva con ello, junto a las que ya tengas. El original no se toca."))
            .child(old)
            .child(backup)
            .child(files);
        col.into_any_element()
    }

    /// The guided migration of the import dialog, which asks for the password of an encrypted
    /// notebook and shows the progress and the summary. `dirs`: where to look (None: this computer).
    fn import_old(&mut self, dirs: Option<Vec<std::path::PathBuf>>, select: Option<std::path::PathBuf>, cx: &mut Context<Self>) {
        self.error = None;
        let dirs = dirs.unwrap_or_else(first_run::old_app_dirs);
        cx.emit(OnboardingEvent::ImportOld { dirs, select });
        cx.notify();
    }

    fn pick_old(&mut self, cx: &mut Context<Self>) {
        let forced = first_run::test_pick("FOLIO_TEST_PICK_OLD");
        let ask = forced.is_none().then(|| cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Buscar aquí".into()) }));
        self.task = Some(cx.spawn(async move |this, cx| {
            let picked = match (forced, ask) {
                (Some(p), _) => Some(p),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()),
                _ => None,
            };
            let Some(dir) = picked else { return };
            // The old app's folder, its `folio_vaults`, one notebook's folder or its `repo` folder: the
            // dialog lists what it finds there (or says it found nothing).
            let dir = if dir.file_name().is_some_and(|n| n == "repo") && dir.join("tree.json").is_file() { dir.parent().map(|p| p.to_path_buf()).unwrap_or(dir) } else { dir };
            this.update(cx, |this, cx| {
                let one = folio_store::oldvault::probe_old_vault(&dir).is_ok().then(|| dir.clone());
                this.import_old(Some(vec![dir]), one, cx);
            })
            .ok();
        }));
    }

    // -- resume --------------------------------------------------------------------------------

    pub(crate) fn resume_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let name = self.name_text(cx);
        let row = |state: u8, text: String| {
            let (icon, color) = match state {
                0 => (IconName::CircleCheck, t.accent_text),
                1 => (IconName::TriangleAlert, t.warning),
                _ => (IconName::Circle, t.text_faint),
            };
            div().flex().items_center().gap(t.space_2_5).text_size(t.text_sm).text_color(if state == 2 { t.text_muted } else { t.text }).child(Icon::new(icon).size(t.icon_sm).color(color)).child(text)
        };
        let resume = self.resume.unwrap_or(Resume::AfterNotebook);
        let (title, sub) = match resume {
            Resume::BeforeNotebook => ("Seguimos donde lo dejaste", "Todavía no se había creado nada. Guardamos el nombre y la protección que elegiste; la contraseña no, nunca se guarda."),
            Resume::AtKey => ("Faltaba guardar la clave", "Cerraste Folio en el paso de la clave de recuperación. Esa clave ya no se puede volver a enseñar: Folio no guarda copia legible."),
            Resume::AfterNotebook => ("Seguimos donde lo dejaste", "Tu libreta ya existe. Quedan tres pantallas cortas; también puedes entrar ya y decidirlas en Ajustes."),
        };
        let mut rows = div().flex().flex_col().gap(t.space_2).p(t.space_4).rounded(t.radius_md).bg(t.bg_content).border_1().border_color(t.border_subtle);
        let rest = "Hazlo tuyo, En tu equipo, Extras".to_string();
        match resume {
            Resume::BeforeNotebook => {
                rows = rows.child(row(0, format!("Nombre: «{name}»"))).child(row(0, if self.encrypted { "Cifrada con contraseña".into() } else { "Sin cifrar".into() }));
                if self.encrypted {
                    rows = rows.child(row(2, "Contraseña y clave de recuperación".into()));
                }
                rows = rows.child(row(2, rest));
            }
            Resume::AtKey => {
                rows = rows.child(row(0, format!("«{name}» está creada y cifrada"))).child(row(1, "Clave de recuperación sin confirmar".into())).child(row(2, rest));
            }
            Resume::AfterNotebook => {
                rows = rows.child(row(0, format!("«{name}» creada")));
                if self.encrypted {
                    let has_key = self.created.as_ref().and_then(|i| crate::keys::recovery_created_ms(&i.db)).is_some();
                    rows = rows.child(if has_key { row(0, "Clave de recuperación guardada".into()) } else { row(1, "Sin clave de recuperación".into()) });
                }
                rows = rows.child(row(2, rest));
            }
        }
        let busy = self.busy;
        let mut card = div()
            .flex()
            .flex_col()
            .gap(t.space_4)
            .w_full()
            .max_w(px(520.))
            .p(t.space_6)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .child(div().font_family(t.title_family()).text_size(px(24.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title))
            .child(div().text_size(t.text_md).line_height(gpui::relative(t.line_relaxed)).text_color(t.text_muted).child(sub))
            .child(rows);
        let actions = div().flex().items_center().justify_end().gap(t.space_2).pt(t.space_2);
        let actions = match resume {
            Resume::BeforeNotebook => actions
                .child(Button::new("onb-r-over", "Empezar de cero").ghost().on_click(cx.listener(|this, _, _, cx| this.start_over(cx))))
                .child(Button::new("onb-r-go", "Continuar").primary().on_click(cx.listener(|this, _, _, cx| this.continue_resume(cx)))),
            Resume::AtKey => {
                let typed = !self.resume_pw.read(cx).value().is_empty();
                card = card
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.space_2)
                            .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_secondary).child("Tu contraseña, para crear una clave nueva"))
                            .child(self.resume_pw.clone())
                            .child(div().text_size(t.text_xs).text_color(t.text_faint).child("La clave anterior deja de valer en cuanto se cree la nueva. Para seguir sin clave también hace falta la contraseña.")),
                    )
                    .children(self.error.clone().map(|e| div().text_size(t.text_sm).text_color(t.danger_text).child(e)));
                actions
                    .child(Button::new("onb-r-nokey", "Seguir sin clave").ghost().disabled(!typed || busy).on_click(cx.listener(|this, _, _, cx| this.open_skip_warning(cx))))
                    .child(Button::new("onb-r-key", if busy { "Comprobando…" } else { "Crear una clave nueva" }).primary().disabled(!typed || busy).on_click(cx.listener(|this, _, _, cx| this.new_key(cx))))
            }
            Resume::AfterNotebook => actions
                .child(Button::new("onb-r-enter", "Entrar ya").ghost().on_click(cx.listener(|this, _, _, cx| this.finish(cx))))
                .child(Button::new("onb-r-go", "Continuar").primary().on_click(cx.listener(|this, _, _, cx| this.continue_resume(cx)))),
        };
        div()
            .w_full()
            .flex()
            .justify_center()
            .pt(if self.narrow { t.space_2 } else { px(64.) })
            .child(folio_ui::motion::pop_in(card.child(actions), replay_id("onb-r", self.epoch), t))
            .into_any_element()
    }

    // -- «Hazlo tuyo» ------------------------------------------------------------------------------

    pub(crate) fn look_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let s = self.settings.clone();
        let label = |x: &'static str| div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_secondary).child(x);
        let me = cx.entity();
        let theme = Segmented::new(
            "onb-theme",
            vec![("Sistema".into(), Some(IconName::Monitor)), ("Oscuro".into(), Some(IconName::Moon)), ("Claro".into(), Some(IconName::Sun))],
            match s.appearance {
                AppearancePref::System => 0,
                AppearancePref::Dark => 1,
                AppearancePref::Light => 2,
            },
        )
        .on_select(move |i, _, app| {
            me.update(app, |this, cx| {
                this.settings.appearance = [AppearancePref::System, AppearancePref::Dark, AppearancePref::Light][i];
                this.push_settings(cx);
            })
        });
        let mut accents = div().flex().flex_wrap().gap(t.space_2);
        for a in Accent::ALL {
            let on = s.accent == a;
            accents = accents.child(
                div()
                    .id(SharedString::from(format!("onb-accent-{}", a.label())))
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .h(t.control_md)
                    .px(t.space_3)
                    .rounded(t.radius_full)
                    .border_1()
                    .border_color(if on { t.accent } else { t.border })
                    .bg(if on { t.accent_soft } else { t.surface })
                    .cursor_pointer()
                    .hover(|st| st.bg(t.surface_hover))
                    .child(div().size(px(12.)).rounded(t.radius_full).bg(a.color(t)))
                    .child(div().text_size(t.text_sm).text_color(if on { t.text_strong } else { t.text }).child(a.label()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings.accent = a;
                        this.push_settings(cx);
                    })),
            );
        }
        let font_card = |id: &'static str, font: TitleFont, title: &'static str, detail: &'static str| {
            let on = s.title_font == font;
            let family = if font == TitleFont::Serif { t.serif.clone() } else { t.sans.clone() };
            div()
                .id(id)
                .flex()
                .flex_1()
                .items_center()
                .gap(t.space_3)
                .p(t.space_3)
                .rounded(t.radius_md)
                .border_1()
                .border_color(if on { t.accent } else { t.border })
                .bg(if on { t.accent_soft } else { t.surface })
                .cursor_pointer()
                .hover(|st| st.bg(t.surface_hover))
                .child(div().font_family(family).text_size(px(22.)).text_color(t.text_strong).child("Aa"))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().text_size(t.text_sm).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title))
                        .child(div().text_size(t.text_xs).text_color(t.text_muted).child(detail)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.settings.title_font = font;
                    this.push_settings(cx);
                }))
        };
        let me = cx.entity();
        let motion = div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .p(t.space_3)
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(t.text_sm).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child("Reducir movimiento"))
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child("Quita deslizamientos y animaciones; los cambios son inmediatos.")),
            )
            .child(Switch::new("onb-motion", s.reduce_motion).on_change(move |v, _, app| {
                me.update(app, |this, cx| {
                    this.settings.reduce_motion = v;
                    this.push_settings(cx);
                })
            }));
        let controls = div()
            .flex()
            .flex_col()
            .gap(t.space_4)
            .flex_1()
            .min_w(px(320.))
            .child(div().flex().flex_col().gap(t.space_2).child(label("Tema")).child(div().flex().child(theme)).child(div().text_size(t.text_xs).text_color(t.text_faint).child(first_run::system_theme_note())))
            .child(div().flex().flex_col().gap(t.space_2).child(label("Color de acento")).child(accents))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_2)
                    .child(label("Títulos"))
                    .child(div().flex().gap(t.space_2).child(font_card("onb-serif", TitleFont::Serif, "Con serifa", "Como un libro")).child(font_card("onb-sans", TitleFont::Sans, "Sin serifa", "Como una app"))),
            )
            .child(motion);
        let preview = self.look_preview(t, cx);
        let pair = if self.narrow { div().flex().flex_col().gap(t.space_5) } else { div().flex().items_start().gap(t.space_6) };
        div()
            .flex()
            .flex_col()
            .gap(t.space_5)
            .w_full()
            .child(self.heading(t, "Hazlo tuyo", "Así se verá Folio. Lo ves cambiar mientras eliges, y todo se puede cambiar luego en Ajustes › Apariencia."))
            .child(pair.child(controls).child(preview))
            .into_any_element()
    }

    /// A small window of Folio drawn with the tokens in force (it changes with every choice).
    fn look_preview(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let nb = self.created.as_ref().map(|i| i.name.clone()).unwrap_or_else(|| self.name_text(cx));
        let item = |icon: IconName, text: &'static str, on: bool| {
            div()
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .px(t.space_2)
                .h(px(24.))
                .rounded(t.radius_sm)
                .bg(if on { t.surface_hover } else { gpui::transparent_black() })
                .text_size(t.text_xs)
                .text_color(if on { t.text_strong } else { t.text_muted })
                .child(Icon::new(icon).size(t.icon_xs).color(if on { t.accent_text } else { t.text_faint }))
                .child(text)
        };
        let todo = |done: bool, text: &'static str| {
            let mut txt = div().text_size(t.text_sm).text_color(if done { t.text_faint } else { t.text });
            if done {
                txt = txt.line_through();
            }
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(14.))
                        .rounded(t.radius_xs)
                        .border_1()
                        .border_color(if done { t.accent } else { t.border_strong })
                        .bg(if done { t.accent } else { gpui::transparent_black() })
                        .children(done.then(|| Icon::new(IconName::Check).size(px(10.)).color(t.on_accent))),
                )
                .child(txt.child(text))
        };
        div()
            .flex()
            .flex_none()
            .w(px(if self.narrow { 460. } else { 380. }))
            .h(px(300.))
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .bg(t.bg_content)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(120.))
                    .h_full()
                    .p(t.space_2)
                    .gap(px(2.))
                    .bg(t.bg_chrome)
                    .border_r_1()
                    .border_color(t.border_subtle)
                    .child(div().flex().items_center().gap(t.space_1_5).pb(t.space_2).text_size(t.text_xs).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(Icon::new(crate::onboarding::icon_for(self.icon)).size(t.icon_xs).color(t.accent_text)).child(div().truncate().child(nb)))
                    .child(item(IconName::House, "Inicio", false))
                    .child(item(IconName::FileText, "Empieza aquí", true))
                    .child(item(IconName::FileText, "Ideas", false)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(t.space_2)
                    .p(t.space_4)
                    .child(div().font_family(t.title_family()).text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child("Empieza aquí"))
                    .child(div().flex().items_center().gap(t.space_2).child(Chip::new("Nueva").solid(true)).child(div().text_size(t.text_xs).text_color(t.text_faint).child("Editada hace un momento")))
                    .child(div().text_size(t.text_sm).text_color(t.text).child("Escribe / para añadir tareas, tablas o imágenes."))
                    .child(div().px(t.space_3).py(t.space_2).rounded(t.radius_md).bg(t.accent_soft).text_size(t.text_sm).text_color(t.text_strong).child("Tus notas se quedan en este equipo."))
                    .child(todo(true, "Elegir cómo se ve"))
                    .child(todo(false, "Escribir la primera nota")),
            )
            .into_any_element()
    }

    // -- «En tu equipo» ----------------------------------------------------------------------------

    pub(crate) fn device_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div()
            .flex()
            .flex_col()
            .gap(t.space_6)
            .w_full()
            .max_w(px(640.))
            .child(self.heading(t, "En tu equipo", "Tres cosas que conviene dejar decididas desde el principio. Todas tienen su sitio en Ajustes."));
        if let Some(bk) = self.bk.clone() {
            let me = cx.entity();
            let enabled = Switch::new("onb-bk-on", bk.enabled).on_change(move |v, _, app| {
                me.update(app, |this, cx| {
                    if let Some(b) = this.bk.as_mut() {
                        b.enabled = v;
                    }
                    this.write_backup_prefs(cx);
                })
            });
            let folder = match (&bk.folder, std::env::var_os("FOLIO_BACKUP_DIR").is_some()) {
                (None, false) => "Documentos › Folio › Copias de seguridad".to_string(),
                _ => bk.folder_in_use().map(|p| p.display().to_string()).unwrap_or_else(|| "Sin carpeta Documentos: elige una".into()),
            };
            let every = crate::backups::every_label(bk.every_minutes);
            col = col.child(
                SettingsSection::new("Copias de seguridad")
                    .child(
                        SettingsGroup::new()
                            .row(
                                SettingsRow::new("Copias automáticas")
                                    .description(SharedString::from(format!("Una copia de la libreta {every}; se guardan las {} últimas. Si está cifrada, la copia también.", bk.keep)))
                                    .control(enabled),
                            )
                            .row(
                                SettingsRow::new("Se guardan en")
                                    .description(SharedString::from(folder))
                                    .control(Button::new("onb-bk-folder", "Cambiar…").outline().sm().icon(IconName::FolderOpen).on_click(cx.listener(|this, _, _, cx| this.pick_backup_folder(cx)))),
                            ),
                    )
                    .child(Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(
                        "Una copia en el mismo disco que Folio no te protege si ese disco se estropea o se pierde el equipo. Mejor otro disco o una carpeta sincronizada (OneDrive, Dropbox, iCloud…).",
                    )),
            );
        }
        let me = cx.entity();
        let close = Switch::new("onb-tray", self.settings.close_to_tray).on_change(move |v, _, app| {
            me.update(app, |this, cx| {
                this.settings.close_to_tray = v;
                this.push_settings(cx);
            })
        });
        let me = cx.entity();
        let auto = Switch::new("onb-autostart", self.autostart).on_change(move |v, _, app| {
            me.update(app, |this, cx| {
                this.autostart = v;
                cx.emit(OnboardingEvent::Autostart(v));
                cx.notify();
            })
        });
        let me = cx.entity();
        let crash = Switch::new("onb-crash", self.settings.crash_reports).on_change(move |v, _, app| {
            me.update(app, |this, cx| {
                this.settings.crash_reports = v;
                this.push_settings(cx);
            })
        });
        col = col
            .child(
                SettingsSection::new("Folio en segundo plano").child(
                    SettingsGroup::new()
                        .row(SettingsRow::new(first_run::tray_close_title()).description(first_run::tray_close_detail()).control(close))
                        .row(SettingsRow::new(first_run::autostart_title()).description(first_run::autostart_detail()).control(auto)),
                ),
            )
            .child(
                SettingsSection::new("Privacidad").child(
                    SettingsGroup::new().row(
                        SettingsRow::new("Nada sale de este equipo")
                            .description("Ni tus notas, ni sus títulos, ni tus contraseñas, ni el audio de las reuniones. Folio no tiene cuenta ni estadísticas de uso.")
                            .control(Icon::new(IconName::ShieldCheck).size(t.icon_lg).color(t.accent_text)),
                    ).row(
                        SettingsRow::new("Informes de fallo")
                            .description("Si Folio tiene un error te enseña el informe, al momento o al volver a abrirlo, y decides si lo compartes. Apagado, se guarda solo en tu equipo.")
                            .control(crash),
                    ),
                ),
            )
            .children(self.error.clone().map(|e| div().text_size(t.text_sm).text_color(t.danger_text).child(e)));
        col.into_any_element()
    }

    fn pick_backup_folder(&mut self, cx: &mut Context<Self>) {
        let forced = first_run::test_pick("FOLIO_TEST_PICK_FOLDER");
        let ask = forced.is_none().then(|| cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Usar esta carpeta".into()) }));
        self.task = Some(cx.spawn(async move |this, cx| {
            let picked = match (forced, ask) {
                (Some(p), _) => Some(p),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()),
                _ => None,
            };
            let Some(dir) = picked else { return };
            this.update(cx, |this, cx| {
                if let Some(b) = this.bk.as_mut() {
                    b.folder = Some(dir);
                }
                this.write_backup_prefs(cx);
            })
            .ok();
        }));
    }

    // -- «Extras» ------------------------------------------------------------------------------------

    fn meeting_model(&self, cx: &gpui::App) -> &'static ModelSpec {
        let p = crate::meeting_prefs::get(cx);
        let gpus = crate::engine_worker::info().status.map(|s| s.gpus).unwrap_or_default();
        mm::chosen(p.auto_model, &p.model, &gpus)
    }

    /// The models «Descargar ahora» fetches: the chosen Whisper and, if speakers are separated, theirs.
    fn wanted(&self, cx: &gpui::App) -> (&'static ModelSpec, Vec<&'static ModelSpec>) {
        let speakers = crate::meeting_prefs::get(cx).speakers;
        let extra = SPEAKER_MODELS.iter().filter(|m| speakers && mm::state(m) != ModelState::Ready).collect();
        (self.meeting_model(cx), extra)
    }

    fn start_download(&mut self, cx: &mut Context<Self>) {
        let (model, extra) = self.wanted(cx);
        self.meetings_later = false;
        self.dl_cancel.store(false, Ordering::SeqCst);
        if mm::state(model) != ModelState::Ready {
            mm::download(model);
        }
        // The speaker models follow the transcription model; this keeps going after entering Folio.
        if !extra.is_empty() {
            let cancel = self.dl_cancel.clone();
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_millis(500));
                    if cancel.load(Ordering::SeqCst) {
                        return;
                    }
                    if !mm::downloading() {
                        if mm::state(model) == ModelState::Ready {
                            mm::download_all(&SPEAKER_MODELS);
                        }
                        return;
                    }
                }
            });
        }
        self.keep_repainting(cx);
    }

    fn cancel_download(&mut self, cx: &mut Context<Self>) {
        self.dl_cancel.store(true, Ordering::SeqCst);
        let model = self.meeting_model(cx);
        // Pausing joins the download thread: not on the UI thread. What was fetched is removed.
        std::thread::spawn(move || {
            mm::pause();
            for m in std::iter::once(model).chain(SPEAKER_MODELS.iter()) {
                if mm::state(m) != ModelState::Ready
                    && let Err(e) = mm::delete(m)
                {
                    crate::diag::warn("models: could not delete the half-downloaded model", &[("error", crate::diag::err(&e))]);
                }
            }
        });
        self.keep_repainting(cx);
    }

    /// Repaint while a download runs (progress), and once more after it ends.
    fn keep_repainting(&mut self, cx: &mut Context<Self>) {
        self.repaint = Some(cx.spawn(async move |this, cx| {
            let mut quiet = 0;
            loop {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                if mm::downloading() {
                    quiet = 0;
                } else {
                    quiet += 1;
                }
                if this.update(cx, |_, cx| cx.notify()).is_err() || quiet > 4 {
                    break;
                }
            }
        }));
        cx.notify();
    }

    pub(crate) fn extras_body(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let card = |icon: IconName, title: &'static str| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(280.))
                .gap(t.space_3)
                .p(t.space_5)
                .rounded(t.radius_lg)
                .border_1()
                .border_color(t.border)
                .bg(t.surface)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_3)
                        .child(div().flex().items_center().justify_center().size(px(32.)).rounded(t.radius_md).bg(t.accent_soft).child(Icon::new(icon).size(t.icon_md).color(t.accent_text)))
                        .child(div().text_size(t.text_lg).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title)),
                )
        };
        let line = |icon: IconName, text: &'static str| {
            div()
                .flex()
                .items_start()
                .gap(t.space_2)
                .text_size(t.text_sm)
                .line_height(gpui::relative(t.line_relaxed))
                .text_color(t.text_muted)
                .child(div().pt(px(3.)).child(Icon::new(icon).size(t.icon_sm).color(t.text_faint)))
                .child(div().flex_1().min_w_0().child(text))
        };
        let mut meet = card(IconName::Video, "Reuniones")
            .child(div().text_size(t.text_sm).line_height(gpui::relative(t.line_relaxed)).text_color(t.text).child("Graba una llamada o una conversación y Folio la escribe, separando quién habla."))
            .child(line(IconName::Lock, "Todo se queda en este equipo: el audio y el texto no salen de aquí."))
            .child(line(IconName::Mic, first_run::mic_permission()))
            .child(line(IconName::Volume2, first_run::system_audio_note()));
        let installed = crate::engine_worker::worker_exe().is_some();
        let model = self.meeting_model(cx);
        let (_, extra) = self.wanted(cx);
        let extra_bytes: u64 = extra.iter().map(|m| m.bytes).sum();
        let state = mm::state(model);
        let downloading_any = mm::downloading();
        let rowkv = |k: String, v: String| {
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(t.space_3)
                .text_size(t.text_sm)
                .child(div().flex_none().text_color(t.text_muted).child(k))
                .child(div().min_w_0().text_right().font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(v))
        };
        meet = meet.child(div().h_px().bg(t.border_subtle));
        if !installed {
            meet = meet.child(div().text_size(t.text_sm).text_color(t.warning).child("El motor de grabación no está junto a esta copia de Folio, así que las reuniones no se pueden preparar aquí."));
        } else if state == ModelState::Ready && !downloading_any {
            meet = meet.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .text_size(t.text_sm)
                    .text_color(t.text)
                    .child(Icon::new(IconName::CircleCheck).size(t.icon_sm).color(t.accent_text))
                    .child(format!("{} descargado: Reuniones está lista.", model.name)),
            );
        } else if downloading_any || matches!(state, ModelState::Downloading(..) | ModelState::Verifying) {
            let (label, frac, detail) = match state {
                ModelState::Downloading(a, b) => (format!("Descargando {}…", model.name), a as f32 / b.max(1) as f32, format!("{} de {}", mm::size_label(a), mm::size_label(b))),
                ModelState::Verifying => (format!("Comprobando {}…", model.name), 1., String::new()),
                _ => ("Descargando los modelos para distinguir voces…".to_string(), 1., String::new()),
            };
            meet = meet
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_3)
                        .text_size(t.text_sm)
                        .child(div().flex_1().min_w_0().truncate().text_color(t.text_strong).child(label))
                        .child(div().flex_none().text_color(t.text_muted).child(detail)),
                )
                .child(ProgressBar::new(frac).tone(Tone::Accent))
                .child(div().text_size(t.text_xs).text_color(t.text_faint).child("Sigue en segundo plano aunque entres en Folio."))
                .child(div().flex().child(Button::new("onb-dl-cancel", "Cancelar").ghost().sm().icon(IconName::X).on_click(cx.listener(|this, _, _, cx| this.cancel_download(cx)))));
        } else if self.meetings_later {
            meet = meet.child(div().text_size(t.text_sm).text_color(t.text_muted).child("Lo puedes descargar cuando quieras en Ajustes › Reuniones.")).child(
                div().flex().child(Button::new("onb-dl-now2", "Descargar ahora").ghost().sm().icon(IconName::Download).on_click(cx.listener(|this, _, _, cx| this.start_download(cx)))),
            );
        } else {
            let gpu = crate::engine_worker::info().status.map(|s| !s.gpus.is_empty());
            let note = match gpu {
                Some(true) => "Con tu tarjeta gráfica: el más preciso que va bien aquí.",
                Some(false) => "Sin tarjeta gráfica dedicada: el más preciso que va bien aquí.",
                None => "El que mejor va en este equipo.",
            };
            let failed = match &state {
                ModelState::Failed(e) => Some(format!("La descarga anterior falló: {e}.")),
                ModelState::DiskLow(need, free) => Some(format!("No hay espacio: hacen falta {need} MB y quedan {free} MB.")),
                _ => None,
            };
            let total = model.bytes + extra_bytes;
            meet = meet
                .child(rowkv("Modelo para este equipo".into(), format!("{} · {}", model.name, mm::size_label(model.bytes))))
                .children((extra_bytes > 0).then(|| rowkv("Distinguir quién habla".into(), mm::size_label(extra_bytes))))
                .child(div().text_size(t.text_xs).text_color(t.text_faint).child(note))
                .children(failed.map(|f| div().text_size(t.text_xs).text_color(t.danger_text).child(f)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .child(Button::new("onb-dl-now", SharedString::from(format!("Descargar ahora ({})", mm::size_label(total)))).primary().sm().icon(IconName::Download).on_click(cx.listener(|this, _, _, cx| this.start_download(cx))))
                        .child(Button::new("onb-dl-later", "Más tarde").ghost().sm().on_click(cx.listener(|this, _, _, cx| {
                            this.meetings_later = true;
                            cx.notify();
                        }))),
                );
        }
        let quill = card(IconName::Sparkles, "Quill")
            .child(div().text_size(t.text_sm).line_height(gpui::relative(t.line_relaxed)).text_color(t.text).child("Un asistente que conoce tu libreta y responde citando tus páginas. Solo lee: no cambia nada."))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(t.space_2)
                    .p(t.space_3)
                    .rounded(t.radius_md)
                    .bg(t.bg_content)
                    .text_size(t.text_sm)
                    .line_height(gpui::relative(t.line_relaxed))
                    .text_color(t.text_muted)
                    .child(div().pt(px(3.)).child(Icon::new(IconName::Sparkles).size(t.icon_sm).color(t.text_faint)))
                    .child(div().flex_1().min_w_0().child("Está apagado hasta que lo abras en el menú «Quill». Entonces eliges cómo funciona: con el motor de Folio en este equipo, con Ollama o LM Studio, o con tu clave de un proveedor.")),
            );
        let pair = if self.narrow { div().flex().flex_col().gap(t.space_4) } else { div().flex().items_start().gap(t.space_4) };
        if downloading_any && self.repaint.is_none() {
            self.keep_repainting(cx);
        }
        div()
            .flex()
            .flex_col()
            .gap(t.space_5)
            .w_full()
            .child(self.heading(t, "Extras", "Dos cosas que no hacen falta para escribir. Puedes dejarlas para otro día."))
            .child(pair.child(meet).child(quill))
            .into_any_element()
    }
}
