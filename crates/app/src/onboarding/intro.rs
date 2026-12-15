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

const SKILLS: [(Skill, IconName, &str, &str); 4] = [
    (Skill::Find, IconName::Search, "Encuentro", "«¿Cuándo era lo del dentista?» Busco en tus notas, te contesto y te enseño de dónde lo saco."),
    (Skill::Remember, IconName::Brain, "Recuerdo", "Me quedo con lo importante de un día para otro. Puedes ver y corregir todo lo que sé."),
    (Skill::Act, IconName::Pencil, "Hago", "«Pásame esto a tareas.» Lo hago si me das permiso, y siempre se puede deshacer."),
    (Skill::Listen, IconName::Mic, "Escucho", "En las reuniones tomo nota de quién dijo qué y te dejo un resumen."),
];

impl Onboarding {
    // -- welcome -----------------------------------------------------------------------------------

    pub(super) fn welcome_body(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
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
            .child(feature(IconName::FileText, "Notas", "Páginas, tablas, tableros y todo lo que quieras enlazar."))
            .child(feature(IconName::SquareCheck, "Tareas y calendario", "Lo de hoy a la vista, junto a tus notas."))
            .child(feature(IconName::Mic, "Reuniones", "Se graban y se escriben solas, en tu equipo."));
        let buttons = div()
            .flex()
            .justify_center()
            .gap(t.space_2)
            .child(Button::new("onb-w-new", "Empezar").primary().size(ControlSize::Xl).trailing_icon(IconName::ArrowRight).on_click(cx.listener(|this, _, _, cx| this.start(false, cx))))
            .child(div().rounded(t.radius_lg).bg(t.surface.opacity(0.88)).child(Button::new("onb-w-imp", "Traer lo que ya tengo").outline().size(ControlSize::Xl).on_click(cx.listener(|this, _, _, cx| this.start(true, cx)))));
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
                    .child("Bienvenido a Folio"),
                "onb-w-0",
                0,
            ))
            .child(rise(
                div().pt(t.space_3).text_center().text_size(t.text_xl).line_height(relative(t.line_normal)).text_color(t.text_secondary).child("Un sitio tranquilo para lo que piensas, lo que tienes que hacer y lo que se habla."),
                "onb-w-1",
                1,
            ))
            .child(rise(div().pt(gap).child(features), "onb-w-2", 2))
            .child(rise(div().pt(gap).child(buttons), "onb-w-3", 3))
            .child(rise(div().pt(t.space_3).text_center().text_size(t.text_meta).text_color(t.text_muted).child("Sin cuenta. Tus cosas se quedan en este equipo."), "onb-w-4", 4))
            .children(self.error_line(t))
            .into_any_element()
    }

    // -- «Hola, soy Quill» -------------------------------------------------------------------------

    pub(super) fn hello_body(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let told = SKILLS.iter().find(|s| Some(s.0) == self.skill).map(|s| s.3).unwrap_or("Toca una y te cuento.");
        let cards = SKILLS.map(|(skill, icon, name, _)| {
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
                .px(t.space_2_5)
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
            .child(parts::title(t, "Hola, soy Quill").text_size(px(if self.short { 40. } else { 48. })))
            .child(div().pt(t.space_2).max_w(px(460.)).text_size(t.text_xl).line_height(relative(1.5)).text_color(t.text).child("Vivo en tu libreta y te echo una mano con ella. Antes, te ayudo a montarla: son unos tres minutos."))
            .child(div().pt(t.space_5).flex().gap(t.space_2).children(cards))
            .child(parts::plate(t).mt(t.space_2_5).min_h(px(66.)).px(t.space_4).py(t.space_3).flex().items_center().child(text))
            .child(
                div()
                    .pt(t.space_5)
                    .flex()
                    .items_center()
                    .gap(t.space_2_5)
                    .child(Button::new("onb-h-next", "Encantado, Quill").primary().size(ControlSize::Xl).trailing_icon(IconName::ArrowRight).on_click(cx.listener(|this, _, _, cx| this.next(cx))))
                    .child(Button::new("onb-h-back", "Atrás").ghost().size(ControlSize::Lg).icon(IconName::ArrowLeft).on_click(cx.listener(|this, _, _, cx| this.back(cx)))),
            )
            .into_any_element()
    }

    // -- «¿Qué quieres traer?» ---------------------------------------------------------------------

    /// «Nueva | Importar», over the first step of «Nueva libreta».
    pub(super) fn new_or_import(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        (self.mode == Mode::NewNotebook && self.created.is_none()).then(|| {
            let seg = Segmented::new("onb-newimp", vec![("Nueva".into(), Some(IconName::Plus)), ("Importar".into(), Some(IconName::Download))], usize::from(self.import_tab)).on_select(parts::select(cx, |this, i, cx| {
                this.import_tab = i == 1;
                this.error = None;
                this.say(lines::step(if this.import_tab { Step::Import } else { Step::Name }), None, cx);
                cx.notify();
            }));
            div().flex().pb(t.space_4).child(seg).into_any_element()
        })
    }

    pub(super) fn import_body(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let found = match self.old_vaults.len() {
            0 => "No lo encuentro en este equipo. Si tienes su carpeta, elígela.".to_string(),
            1 => "Hay una libreta en este equipo. O elige una carpeta.".to_string(),
            n => format!("Hay {n} libretas en este equipo; se traen de una en una. O elige una carpeta."),
        };
        let mut old = div().flex().flex_col().gap(t.space_1).child(parts::option(t, "onb-old-pick", IconName::Leaf, "Folio anterior", found, None, cx.listener(|this, _, _, cx| this.pick_old(cx))));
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
                    .child(div().flex_none().text_color(t.accent_text).child("Traer"))
                    .on_click(cx.listener(move |this, _, _, cx| this.import_old(None, Some(dir.clone()), cx))),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .children(self.new_or_import(t, cx))
            .child(parts::title(t, "¿Qué quieres traer?"))
            .child(div().pb(t.space_2).child(parts::sub(t, "Se crea una libreta nueva con ello. El original no se toca.")))
            .child(old)
            .child(parts::option(t, "onb-imp-backup", IconName::Upload, "Copia de seguridad", "Un archivo .foliobackup, con su cifrado.", None, cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::RestoreBackup))))
            .child(parts::option(t, "onb-imp-md", IconName::FolderOpen, "Markdown u Obsidian", "Una carpeta con sus subcarpetas e imágenes.", None, cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::Import))))
            .child(parts::option(t, "onb-imp-notion", IconName::FileText, "Notion", "El ZIP de «Exportar», en Markdown y CSV.", None, cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::Import))))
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
            Resume::BeforeNotebook => ("Seguimos donde lo dejaste", "Todavía no se había creado nada. Guardamos el nombre y la protección que elegiste; la contraseña no, nunca se guarda."),
            Resume::AtKey => ("Faltaba guardar la clave", "Cerraste Folio en el paso de la clave de recuperación. Esa clave ya no se puede volver a enseñar: Folio no guarda copia legible."),
            Resume::AfterNotebook => ("Seguimos donde lo dejaste", "Tu libreta ya existe. Quedan unas pantallas cortas; también puedes entrar ya y decidirlas en Ajustes."),
        };
        let mut rows = div().flex().flex_col().gap(t.space_2);
        match resume {
            Resume::BeforeNotebook => {
                rows = rows.child(row(0, format!("Nombre: «{name}»"))).child(row(0, if self.encrypted { "Cifrada con contraseña".into() } else { "Sin cifrar".into() }));
                if self.encrypted {
                    rows = rows.child(row(2, "Contraseña y clave de recuperación".into()));
                }
            }
            Resume::AtKey => {
                rows = rows.child(row(0, format!("«{name}» está creada y cifrada"))).child(row(1, "Clave de recuperación sin confirmar".into()));
            }
            Resume::AfterNotebook => {
                rows = rows.child(row(0, format!("«{name}» creada")));
                if self.encrypted {
                    let has_key = self.created.as_ref().and_then(|i| keys::recovery_created_ms(&i.db)).is_some();
                    rows = rows.child(if has_key { row(0, "Clave de recuperación guardada".into()) } else { row(1, "Sin clave de recuperación".into()) });
                }
            }
        }
        rows = rows.child(row(2, steps_left(&self.settings)));
        let mut col = div().flex().flex_col().gap(t.space_3).child(parts::title(t, title)).child(parts::sub(t, sub)).child(rows);
        if resume == Resume::AtKey {
            col = col
                .child(div().pt(t.space_1).child(parts::field(t, "Tu contraseña, para crear una clave nueva", self.resume_pw.clone())))
                .child(parts::tip(t, IconName::Info, "La clave anterior deja de valer en cuanto se cree la nueva. Para seguir sin clave también hace falta la contraseña."));
        }
        col.children(self.error_line(t)).into_any_element()
    }
}

/// The settings steps from the one that was open when Folio closed.
fn steps_left(s: &Settings) -> String {
    let from = s.first_run.as_ref().and_then(|m| Step::from_key(&m.step)).map(Step::number).unwrap_or(0);
    [(Step::Look, "Hazlo tuyo"), (Step::Device, "En tu equipo"), (Step::Meet, "Reuniones"), (Step::Quill, "Quill")].into_iter().filter(|(s, _)| s.number() >= from).map(|(_, n)| n).collect::<Vec<_>>().join(", ")
}
