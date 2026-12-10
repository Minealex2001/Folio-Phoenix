//! The create-notebook flow: name and icon, protection, password, recovery key, done.
//! Four steps when the notebook is encrypted, two when it is not (the side stepper adapts).
//!
//! The notebook is created on the background executor as soon as the password is accepted (or at
//! the protection step for a plain one), so the recovery key shown in step 4 is real. Going back is
//! not possible after that point. "Ahora no" at the key step removes the key again and says so on
//! the last screen. The recovery key lives in a zeroizing buffer that is wiped when the flow ends.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use folio_ui::forms::{CheckRow, RadioCard, StepState, Stepper, StepperItem, StrengthMeter};
use folio_ui::motion::{Edge, Presence, fade_in, leave, replay_id, slide_in};
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, ControlSize};
use folio_ui::surfaces::CalloutTone;
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, EventEmitter, FontWeight, Render, SharedString, Subscription, Task, Window, div, px};
use zeroize::Zeroizing;

use crate::field::{FieldEvent, TextField};
use crate::keys;
use crate::nbmeta;
use crate::notebooks::NotebookInfo;
use crate::opener;
use crate::recovery_ui;
use crate::strength::{requirements, strength};

/// What the flow tells the app.
pub enum OnboardingEvent {
    /// The flow is gone (cancelled, or after opening).
    Closed,
    /// Open this notebook (by id): the user pressed "Abrir libreta".
    Open(String),
    /// «Restaurar una copia…»: pick a backup file (the restore dialog shows over this flow).
    RestoreBackup,
    /// «Papelera de libretas».
    NotebookTrash,
    /// «Importar…»: a new notebook from Markdown, a Notion export or a backup.
    Import,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Name,
    Protection,
    Password,
    Key,
    Done,
}

impl Step {
    fn number(self) -> usize {
        match self {
            Step::Name => 1,
            Step::Protection => 2,
            Step::Password => 3,
            Step::Key => 4,
            Step::Done => 5,
        }
    }
}

/// The steps of the path: all five for an encrypted notebook, three (with "Lista") for a plain one.
fn path(encrypted: bool) -> &'static [Step] {
    if encrypted {
        &[Step::Name, Step::Protection, Step::Password, Step::Key, Step::Done]
    } else {
        &[Step::Name, Step::Protection, Step::Done]
    }
}

/// "Paso 2 de 4" for `step` on this path (None on the last screen).
pub fn step_counter(encrypted: bool, step_number: usize) -> Option<(usize, usize)> {
    let p = path(encrypted);
    let total = p.len() - 1;
    let idx = p.iter().position(|s| s.number() == step_number)?;
    (idx < total).then_some((idx + 1, total))
}

fn icon_for(key: &str) -> IconName {
    match key {
        "book-open" => IconName::BookOpen,
        "folder" => IconName::Folder,
        "star" => IconName::Star,
        "rocket" => IconName::Rocket,
        "feather" => IconName::Feather,
        "sparkles" => IconName::Sparkles,
        "target" => IconName::Target,
        "zap" => IconName::Zap,
        "layers" => IconName::Layers,
        "house" => IconName::House,
        "file-text" => IconName::FileText,
        _ => IconName::Leaf,
    }
}

/// The create-notebook screen.
pub struct Onboarding {
    first_run: bool,
    data_dir: PathBuf,
    step: Step,
    /// Step being left (for its exit animation) and when that animation ends.
    leaving: Option<(Step, Instant)>,
    forward: bool,
    epoch: usize,
    presence: Presence,
    name: Entity<TextField>,
    pw1: Entity<TextField>,
    pw2: Entity<TextField>,
    icon: &'static str,
    encrypted: bool,
    busy: bool,
    error: Option<SharedString>,
    created: Option<NotebookInfo>,
    key: Option<Zeroizing<String>>,
    created_ms: i64,
    key_saved: bool,
    skipped_key: bool,
    copied: bool,
    note: Option<SharedString>,
    focus_request: Option<u8>,
    task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<OnboardingEvent> for Onboarding {}

impl Onboarding {
    /// The flow; `first_run` hides "Cancelar" (there is nothing to go back to).
    pub fn new(first_run: bool, data_dir: PathBuf, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| TextField::plain("onb-name", "Nombre de la libreta", cx).max_chars(40));
        name.update(cx, |f, cx| f.set_value("Libreta personal", cx));
        let pw1 = cx.new(|cx| TextField::secret("onb-pw1", "Al menos 10 caracteres", cx));
        let pw2 = cx.new(|cx| TextField::secret("onb-pw2", "", cx));
        let mut subs = Vec::new();
        for (f, which) in [(&name, 0u8), (&pw1, 1), (&pw2, 2)] {
            subs.push(cx.subscribe(f, move |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.next(cx),
                FieldEvent::Changed => cx.notify(),
                FieldEvent::Escape => {
                    let _ = which;
                }
            }));
        }
        let mut presence = Presence::new(false);
        let hold = tokens(cx).motion_base;
        presence.set(true, hold, cx);
        Self {
            first_run,
            data_dir,
            step: Step::Name,
            leaving: None,
            forward: true,
            epoch: 0,
            presence,
            name,
            pw1,
            pw2,
            icon: nbmeta::DEFAULT_ICON,
            encrypted: true,
            busy: false,
            error: None,
            created: None,
            key: None,
            created_ms: 0,
            key_saved: false,
            skipped_key: false,
            copied: false,
            note: None,
            focus_request: Some(0),
            task: None,
            _subs: subs,
        }
    }

    fn name_text(&self, cx: &Context<Self>) -> String {
        let n = self.name.read(cx).value().trim().to_string();
        if n.is_empty() { "Libreta sin nombre".to_string() } else { n }
    }

    fn valid(&self, cx: &Context<Self>) -> bool {
        match self.step {
            Step::Name => !self.name.read(cx).value().trim().is_empty(),
            Step::Password => requirements(self.pw1.read(cx).value(), self.pw2.read(cx).value()).ok(),
            Step::Key => self.key_saved,
            _ => true,
        }
    }

    fn go(&mut self, to: Step, cx: &mut Context<Self>) {
        let t = tokens(cx).clone();
        self.forward = to.number() > self.step.number();
        let hold = if t.reduce_motion { t.motion_fast } else { Duration::from_millis(160) };
        self.leaving = Some((self.step, Instant::now() + hold));
        self.step = to;
        self.epoch += 1;
        self.error = None;
        self.focus_request = Some(match to {
            Step::Name => 0,
            Step::Password => 1,
            _ => 9,
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(30)).await;
            this.update(cx, |this, cx| {
                this.leaving = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        if self.busy || !self.valid(cx) || self.leaving.is_some() {
            return;
        }
        match self.step {
            Step::Name => self.go(Step::Protection, cx),
            Step::Protection if !self.encrypted => self.create(None, cx),
            Step::Protection => self.go(Step::Password, cx),
            Step::Password => {
                let pw = Zeroizing::new(self.pw1.read(cx).value().to_string());
                self.create(Some(pw), cx);
            }
            Step::Key => self.finish_key(cx),
            Step::Done => {}
        }
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.created.is_some() || self.leaving.is_some() {
            return;
        }
        let p = path(self.encrypted);
        if let Some(i) = p.iter().position(|s| *s == self.step).filter(|i| *i > 0) {
            self.go(p[i - 1], cx);
        }
    }

    /// Make the notebook on the background executor.
    fn create(&mut self, password: Option<Zeroizing<String>>, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        let (data, name, icon) = (self.data_dir.clone(), self.name_text(cx), self.icon);
        let encrypted = password.is_some();
        self.task = Some(cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    opener::create_notebook(&data, &name, icon, password.as_ref().map(|p| p.as_str()), true)
                        .map(|c| (c.info, c.recovery.map(|k| k.to_text())))
                })
                .await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok((info, key)) => {
                        this.created = Some(info);
                        this.created_ms = keys::now_ms();
                        for f in [&this.pw1, &this.pw2] {
                            f.update(cx, |f, cx| f.clear(cx));
                        }
                        if encrypted {
                            this.key = key;
                            this.go(Step::Key, cx);
                        } else {
                            this.go(Step::Done, cx);
                        }
                    }
                    Err(e) => this.error = Some(format!("No se pudo crear la libreta: {e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// "Terminar" (key saved) or "Ahora no" (`skip`): the key is wiped from memory either way.
    fn finish_key(&mut self, cx: &mut Context<Self>) {
        self.key = None;
        self.go(Step::Done, cx);
    }

    fn skip_key(&mut self, cx: &mut Context<Self>) {
        let Some(info) = self.created.clone() else { return };
        self.busy = true;
        self.task = Some(cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { keys::drop_recovery_key(&info.db) }).await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(_) => {
                        this.skipped_key = true;
                        this.key = None;
                        this.go(Step::Done, cx);
                    }
                    Err(e) => this.error = Some(format!("No se pudo quitar la clave: {e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.key = None;
        for f in [&self.pw1, &self.pw2] {
            f.update(cx, |f, cx| f.clear(cx));
        }
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(OnboardingEvent::Closed)).ok();
        }));
    }

    fn open_created(&mut self, cx: &mut Context<Self>) {
        if let Some(info) = self.created.clone() {
            cx.emit(OnboardingEvent::Open(info.id));
            self.close(cx);
        }
    }

    // -- rendering of each step ------------------------------------------------------------------

    fn heading(&self, t: &folio_ui::Tokens, title: &str, sub: &str) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(
                div()
                    .font_family(t.title_family())
                    .text_size(px(28.))
                    .line_height(gpui::relative(t.line_tight))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_strong)
                    .child(title.to_string()),
            )
            .child(div().text_size(t.text_xl).line_height(gpui::relative(t.line_relaxed)).text_color(t.text_muted).child(sub.to_string()))
            .into_any_element()
    }

    fn step_body(&mut self, step: Step, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let label = |s: &'static str| div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_secondary).child(s);
        let error = self.error.clone().map(|e| {
            div()
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .text_size(t.text_sm)
                .text_color(t.danger_text)
                .child(Icon::new(IconName::CircleAlert).size(t.icon_sm).color(t.danger))
                .child(e)
        });
        let mut col = div().flex().flex_col().gap(t.space_5).w_full().max_w(px(540.));
        match step {
            Step::Name => {
                let mut grid = div().flex().flex_wrap().gap(t.space_2).max_w(px(330.));
                for key in nbmeta::ICONS {
                    let on = key == self.icon;
                    grid = grid.child(
                        div()
                            .id(SharedString::from(format!("onb-icon-{key}")))
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(44.))
                            .rounded(t.radius_md)
                            .border_1()
                            .border_color(if on { t.accent } else { t.border })
                            .bg(if on { t.accent_soft } else { t.surface })
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_hover))
                            .child(Icon::new(icon_for(key)).size(t.icon_lg).color(if on { t.accent_text } else { t.text_muted }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.icon = key;
                                cx.notify();
                            })),
                    );
                }
                let preview_name = self.name_text(cx);
                col = col
                    .child(self.heading(t, "Ponle nombre a tu libreta", "Una libreta es una colección independiente de páginas. Puedes tener tantas como quieras."))
                    .child(div().flex().flex_col().gap(t.space_2).child(label("Nombre")).child(self.name.clone()))
                    .child(div().flex().flex_col().gap(t.space_2).child(label("Icono")).child(grid))
                    .child(
                        div().flex().flex_col().gap(t.space_2).child(label("Así se verá en el selector")).child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.space_2_5)
                                .w(px(230.))
                                .h(t.control_lg)
                                .px(t.space_2_5)
                                .rounded(t.radius_md)
                                .border_1()
                                .border_color(t.border)
                                .bg(t.surface)
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(20.))
                                        .rounded(t.radius_xs)
                                        .bg(t.accent_soft)
                                        .child(Icon::new(icon_for(self.icon)).size(t.icon_xs).color(t.accent_text)),
                                )
                                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_color(t.text_strong).child(preview_name))
                                .child(Icon::new(IconName::ChevronDown).size(t.icon_sm).color(t.text_faint)),
                        ),
                    );
            }
            Step::Protection => {
                col = col
                    .child(self.heading(t, "¿Cómo quieres protegerla?", "Puedes cifrar esta libreta o dejarla como un archivo normal. Es decisión tuya, libreta a libreta."))
                    .child(
                        RadioCard::new(
                            "onb-enc",
                            IconName::Lock,
                            "Cifrada con contraseña",
                            "Todo lo que escribas, adjuntos incluidos, se guarda ilegible en tu disco y solo se abre con tu contraseña.",
                            self.encrypted,
                        )
                        .chip("Recomendada")
                        .on_select(cx.listener(|this, _, _, cx| {
                            this.encrypted = true;
                            cx.notify();
                        })),
                    )
                    .child(
                        RadioCard::new(
                            "onb-plain",
                            IconName::FileText,
                            "Sin cifrar",
                            "Se abre al instante, pero cualquiera con acceso a tu equipo, o a una copia de su carpeta, puede leerla.",
                            !self.encrypted,
                        )
                        .on_select(cx.listener(|this, _, _, cx| {
                            this.encrypted = false;
                            cx.notify();
                        })),
                    );
                if !self.encrypted {
                    col = col.child(fade_in(
                        Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(
                            "Sin contraseña no hay pantalla de bloqueo ni clave de recuperación. Podrás cifrarla más adelante desde Ajustes.",
                        ),
                        "onb-plain-warn",
                        t,
                    ));
                }
            }
            Step::Password => {
                let (p1, p2) = (Zeroizing::new(self.pw1.read(cx).value().to_string()), Zeroizing::new(self.pw2.read(cx).value().to_string()));
                let s = strength(&p1);
                let req = requirements(&p1, &p2);
                let mut reqs = div().flex().flex_col().gap(t.space_1_5);
                for (ok, text) in [
                    (req.long_enough, "10 caracteres como mínimo"),
                    (req.good_enough, "Nivel «Buena» o superior"),
                    (req.matches, "Las dos contraseñas coinciden"),
                ] {
                    reqs = reqs.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_2)
                            .text_size(t.text_sm)
                            .text_color(if ok { t.text } else { t.text_faint })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(16.))
                                    .rounded(t.radius_full)
                                    .bg(if ok { t.accent } else { t.chip })
                                    .child(Icon::new(IconName::Check).size(px(10.)).color(if ok { t.on_accent } else { t.text_faint })),
                            )
                            .child(text),
                    );
                }
                col = col
                    .child(self.heading(t, "Elige una contraseña", "Con ella se abrirá la libreta cada vez que Folio se bloquee. Una frase larga es mejor que una palabra rara."))
                    .child(div().flex().flex_col().gap(t.space_2).child(label("Contraseña")).child(self.pw1.clone()))
                    .child(StrengthMeter::new("onb-meter", s.level(), s.label()))
                    .child(div().flex().flex_col().gap(t.space_2).child(label("Repite la contraseña")).child(self.pw2.clone()))
                    .child(reqs)
                    .child(
                        Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(
                            "Folio no puede recuperar esta contraseña. No se guarda en ningún sitio. Si la olvidas, solo la clave de recuperación del paso siguiente abrirá tu libreta.",
                        ),
                    );
            }
            Step::Key => {
                if let Some(key) = self.key.clone() {
                    let (k1, k2) = (key.clone(), key.clone());
                    let (nb_name, created) = (self.name_text(cx), self.created_ms);
                    let me = cx.entity();
                    let me2 = cx.entity();
                    let panel = recovery_ui::key_panel(
                        "onb-key",
                        &key,
                        self.epoch,
                        self.copied,
                        move |_, _, cx| {
                            let (n, k) = (nb_name.clone(), k1.clone());
                            me.update(cx, |_, cx| {
                                recovery_ui::save_pdf(cx, n, created, k, |this: &mut Onboarding, res, cx| {
                                    match res {
                                        Ok(Some(p)) => this.note = Some(format!("PDF guardado en {}", p.display()).into()),
                                        Ok(None) => {}
                                        Err(e) => this.note = Some(e.into()),
                                    }
                                    cx.notify();
                                })
                            });
                        },
                        move |_, _, cx| {
                            recovery_ui::copy_key(cx, &k2);
                            me2.update(cx, |this, cx| {
                                this.copied = true;
                                cx.notify();
                            });
                        },
                        t,
                    );
                    col = col
                        .child(self.heading(t, "Guarda tu clave de recuperación", "Es la única forma de entrar si olvidas la contraseña. Se muestra ahora, una sola vez."))
                        .child(panel);
                }
                if let Some(n) = self.note.clone() {
                    col = col.child(div().text_size(t.text_xs).text_color(t.text_muted).child(n));
                }
                let me = cx.entity();
                col = col
                    .child(
                        div()
                            .text_size(t.text_md)
                            .line_height(gpui::relative(t.line_relaxed))
                            .text_color(t.text_muted)
                            .child("Quien tenga esta clave puede abrir tu libreta sin contraseña. Guárdala fuera de este equipo: impresa, o en tu gestor de contraseñas."),
                    )
                    .child(
                        CheckRow::new("onb-saved", self.key_saved, "La he guardado")
                            .detail("en un lugar que no es solo este equipo")
                            .on_change(move |v, _, cx| {
                                me.update(cx, |this, cx| {
                                    this.key_saved = v;
                                    cx.notify();
                                })
                            }),
                    );
            }
            Step::Done => {
                let name = self.name_text(cx);
                let plain = !self.encrypted;
                let sub = if plain {
                    format!("«{name}» se abrirá directamente, sin pantalla de bloqueo.")
                } else {
                    format!("«{name}» está creada y cifrada. La verás en el selector de libretas.")
                };
                let row = |icon: IconName, warn: bool, title: &str, detail: &str| {
                    div()
                        .flex()
                        .items_start()
                        .gap(t.space_3)
                        .px(t.space_4)
                        .py(t.space_3)
                        .child(Icon::new(icon).size(t.icon_lg).color(if warn { t.warning } else { t.accent_text }))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(div().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title.to_string()))
                                .children((!detail.is_empty()).then(|| div().text_size(t.text_sm).text_color(t.text_muted).child(detail.to_string()))),
                        )
                };
                let mut sum = div()
                    .flex()
                    .flex_col()
                    .rounded(t.radius_lg)
                    .border_1()
                    .border_color(t.border)
                    .bg(t.surface)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_3)
                            .px(t.space_4)
                            .py(t.space_3)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(28.))
                                    .rounded(t.radius_sm)
                                    .bg(t.accent_soft)
                                    .child(Icon::new(icon_for(self.icon)).size(t.icon_md).color(t.accent_text)),
                            )
                            .child(div().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(name)),
                    );
                sum = sum.child(div().h_px().bg(t.border_subtle));
                if plain {
                    sum = sum.child(row(IconName::TriangleAlert, true, "Sin cifrar", "Su contenido queda legible en el disco. Puedes cifrarla desde Ajustes."));
                } else {
                    sum = sum.child(row(IconName::Lock, false, "Cifrada con contraseña", "Base de datos y adjuntos")).child(div().h_px().bg(t.border_subtle));
                    sum = sum.child(if self.skipped_key {
                        row(IconName::TriangleAlert, true, "Sin clave de recuperación", "Puedes crearla cuando quieras en Ajustes. Hasta entonces, no olvides la contraseña.")
                    } else {
                        row(IconName::KeyRound, false, "Clave de recuperación guardada", "Está en tus manos: Folio no conserva copia legible.")
                    });
                }
                let mark = div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(56.))
                    .rounded(t.radius_lg)
                    .bg(t.accent_soft)
                    .child(Icon::new(IconName::Check).size(px(28.)).color(t.accent_text));
                let mark = folio_ui::motion::pop_in(mark, replay_id("onb-done-mark", self.epoch), t);
                col = col
                    .child(mark)
                    .child(self.heading(t, if plain { "Tu libreta está creada" } else { "Tu libreta está lista" }, &sub))
                    .child(sum)
                    .child(
                        Button::new("onb-open", "Abrir libreta")
                            .primary()
                            .size(ControlSize::Lg)
                            .trailing_icon(IconName::ArrowRight)
                            .on_click(cx.listener(|this, _, _, cx| this.open_created(cx))),
                    );
            }
        }
        if let Some(e) = error {
            col = col.child(e);
        }
        col.into_any_element()
    }
}

impl Render for Onboarding {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        if let Some(which) = self.focus_request.take() {
            let f = match which {
                0 => Some(&self.name),
                1 => Some(&self.pw1),
                _ => None,
            };
            if let Some(f) = f {
                f.update(cx, |f, cx| f.focus(window, cx));
            }
        }
        let leaving_out = self.leaving.filter(|(_, until)| Instant::now() < *until).map(|(s, _)| s);

        // -- left rail ----------------------------------------------------------------------
        let cur = self.step.number();
        let items: Vec<StepperItem> = path(self.encrypted)
            .iter()
            .map(|s| {
                let n = s.number();
                let state = if n < cur { StepState::Done } else if n == cur { StepState::Current } else { StepState::Todo };
                let (title, sub) = match s {
                    Step::Name => ("Tu libreta", Some("Nombre e icono")),
                    Step::Protection => ("Protección", Some("Cifrada o sin cifrar")),
                    Step::Password => ("Contraseña", Some("Con la que se abrirá")),
                    Step::Key => ("Clave de recuperación", Some("Tu red de seguridad")),
                    Step::Done => ("Lista", None),
                };
                let mut it = StepperItem::new(title, state);
                if let Some(sub) = sub {
                    it = it.subtitle(sub);
                }
                if *s == Step::Done {
                    it = it.icon(IconName::Leaf);
                }
                it
            })
            .collect();
        let can_jump = self.created.is_none() && !self.busy && cur < 5;
        let stepper = Stepper::new("onb-stepper", items).on_select(cx.listener_jump(can_jump));
        let rail = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(300.))
            .h_full()
            .p(t.space_6)
            .gap(t.space_5)
            .bg(t.bg_chrome)
            .border_r_1()
            .border_color(t.border_subtle)
            .child(BrandRow::new(crate::theme::APP_NAME))
            .child(div().text_size(t.text_caption).text_color(t.text_faint).child("NUEVA LIBRETA"))
            .child(stepper)
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(t.space_2)
                    .text_size(t.text_sm)
                    .text_color(t.text_muted)
                    .child(Icon::new(IconName::Info).size(t.icon_sm).color(t.text_faint))
                    .child(div().flex_1().min_w_0().child("Lo que elijas aquí se puede cambiar más tarde desde Ajustes.")),
            );

        // -- stage --------------------------------------------------------------------------
        let counter = step_counter(self.encrypted, cur).map(|(i, n)| format!("Paso {i} de {n}")).unwrap_or_else(|| "Listo".into());
        let can_cancel = !self.first_run && self.created.is_none() && !self.busy;
        let top = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(48.))
            .px(t.space_6)
            .child(div().text_size(t.text_sm).text_color(t.text_faint).child(counter))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    // A way back to data that already exists: a backup file, or a notebook in the trash.
                    .children((self.step == Step::Name && self.created.is_none() && !self.busy).then(|| {
                        [
                            Button::new("onb-import", "Importar…").ghost().sm().icon(IconName::Download)
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::Import))),
                            Button::new("onb-restore", "Restaurar una copia…").ghost().sm().icon(IconName::Upload)
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::RestoreBackup))),
                            Button::new("onb-trash", "Papelera de libretas").ghost().sm().icon(IconName::Trash2)
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::NotebookTrash))),
                        ]
                    }).into_iter().flatten())
                    .children(can_cancel.then(|| Button::new("onb-cancel", "Cancelar").ghost().sm().on_click(cx.listener(|this, _, _, cx| this.close(cx))))),
            );

        let dir_forward = self.forward;
        let (out_edge, in_edge) = if dir_forward { (Edge::Left, Edge::Right) } else { (Edge::Right, Edge::Left) };
        let body: AnyElement = if let Some(old) = leaving_out {
            let b = self.step_body(old, &t, cx);
            leave(div().w_full().child(b), replay_id("onb-out", self.epoch), &t, out_edge, px(24.)).into_any_element()
        } else {
            let b = self.step_body(self.step, &t, cx);
            slide_in(div().w_full().child(b), replay_id("onb-in", self.epoch), &t, in_edge, px(24.), Duration::from_millis(240)).into_any_element()
        };
        let stage = div()
            .id("onb-stage")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .justify_center()
            .px(t.space_6)
            .py(t.space_8)
            .child(div().w_full().max_w(px(560.)).child(body));

        // -- footer -------------------------------------------------------------------------
        let valid = self.valid(cx);
        let busy = self.busy;
        let step = self.step;
        let show_back = step != Step::Name && step != Step::Done && self.created.is_none();
        let next_label = if busy {
            "Creando…"
        } else {
            match step {
                Step::Key => "Terminar",
                Step::Protection if !self.encrypted => "Crear libreta",
                _ => "Continuar",
            }
        };
        let foot = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .h(px(64.))
            .px(t.space_6)
            .border_t_1()
            .border_color(t.border_subtle)
            .child(
                div().w(px(100.)).children(show_back.then(|| {
                    Button::new("onb-back", "Atrás").ghost().icon(IconName::ArrowLeft).disabled(busy).on_click(cx.listener(|this, _, _, cx| this.back(cx)))
                })),
            )
            .child(div().flex_1())
            .children((step == Step::Key).then(|| {
                Button::new("onb-skip", "Ahora no").ghost().disabled(busy).on_click(cx.listener(|this, _, _, cx| this.skip_key(cx)))
            }))
            .children((step != Step::Done).then(|| {
                Button::new("onb-next", next_label).primary().disabled(!valid || busy).on_click(cx.listener(|this, _, _, cx| this.next(cx)))
            }));
        let skip_hint = (step == Step::Key).then(|| {
            div()
                .px(t.space_6)
                .pb(t.space_2)
                .text_size(t.text_xs)
                .text_color(t.text_faint)
                .text_right()
                .child("Si eliges «Ahora no», solo tu contraseña abrirá la libreta: no podrás recuperarla si la olvidas.")
        });

        let main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(top)
            .child(stage)
            .children(skip_hint)
            .child(foot);
        let root = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .flex_row()
            .bg(t.bg_content)
            .font_family(t.sans.clone())
            .text_size(t.text_md)
            .text_color(t.text)
            .child(rail)
            .child(main);
        if self.presence.is_open() {
            fade_in(root, replay_id("onb-root-in", self.presence.epoch()), &t).into_any_element()
        } else {
            root.opacity(0.).into_any_element()
        }
    }
}

trait JumpExt {
    fn listener_jump(&self, enabled: bool) -> Box<dyn Fn(usize, &mut Window, &mut gpui::App) + 'static>;
}

impl JumpExt for Context<'_, Onboarding> {
    /// Click on a finished step of the side stepper: go back to it (only before the notebook exists).
    fn listener_jump(&self, enabled: bool) -> Box<dyn Fn(usize, &mut Window, &mut gpui::App) + 'static> {
        let me = self.entity();
        Box::new(move |i, _, cx| {
            if !enabled {
                return;
            }
            me.update(cx, |this, cx| {
                let p = path(this.encrypted);
                if let Some(s) = p.get(i).copied().filter(|s| s.number() < this.step.number()) {
                    this.go(s, cx);
                }
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_step_counter_adapts_to_the_choice() {
        assert_eq!(step_counter(true, 1), Some((1, 4)));
        assert_eq!(step_counter(true, 4), Some((4, 4)));
        assert_eq!(step_counter(true, 5), None);
        assert_eq!(step_counter(false, 2), Some((2, 2)));
        assert_eq!(step_counter(false, 5), None);
        // The password and key steps do not exist on the plain path.
        assert_eq!(step_counter(false, 3), None);
    }

    #[test]
    fn paths_end_on_the_done_screen() {
        assert_eq!(path(true).last(), Some(&Step::Done));
        assert_eq!(path(false), &[Step::Name, Step::Protection, Step::Done]);
        assert_eq!(path(true).len(), 5);
    }

    #[test]
    fn every_icon_of_the_picker_has_a_drawing() {
        for key in nbmeta::ICONS {
            if key != "leaf" {
                assert_ne!(format!("{:?}", icon_for(key)), format!("{:?}", IconName::Leaf), "{key}");
            }
        }
    }
}
