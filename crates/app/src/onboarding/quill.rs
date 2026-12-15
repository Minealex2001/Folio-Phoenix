//! «Quill»: what it thinks with, what it remembers and what it may do. The set-up is the one of `QuillHub`
//! (`quill/setup.rs`), shown inside the card. Nothing turns Quill on unless something is picked here.

use folio_quill::tools::{Action, Rule};
use folio_ui::Tokens;
use folio_ui::forms::Segmented;
use folio_ui::motion::slide_in;

use super::frame::{Pill, PillState};
use super::*;
use crate::meeting_models::size_label;
use crate::onb_scene;
use crate::quill::changes::rule_label;
use crate::quill::engine_impl::{self, DlView};
use crate::quill::learn;
use crate::quill::service::{cloud_kinds, fake_mode, model_display, recommended, short_label};
use crate::quill::setup::{self, Path as Way};

const RULES: [Rule; 3] = [Rule::Ask, Rule::Always, Rule::Never];

/// The sample of the scene for an action (the ones without one keep the last sample).
fn sample_of(a: Action) -> Option<Act> {
    match a {
        Action::CreatePage => Some(Act::Create),
        Action::EditPage => Some(Act::Edit),
        Action::Tasks => Some(Act::Tasks),
        Action::OrganizePages => Some(Act::Organise),
        _ => None,
    }
}

/// The rule of the action the scene shows.
pub(super) fn rule_shown(act: Act, p: &QuillPrefs) -> onb_scene::Rule {
    let a = match act {
        Act::Create => Action::CreatePage,
        Act::Edit => Action::EditPage,
        Act::Tasks => Action::Tasks,
        Act::Organise => Action::OrganizePages,
    };
    match p.rule(a) {
        Rule::Ask => onb_scene::Rule::Ask,
        Rule::Always => onb_scene::Rule::Always,
        Rule::Never => onb_scene::Rule::Never,
    }
}

impl Onboarding {
    fn change_quill(&mut self, f: impl FnOnce(&mut QuillPrefs), cx: &mut Context<Self>) {
        self.hub.update(cx, |h, cx| h.change_prefs(f, cx));
        cx.notify();
    }

    pub(super) fn quill_body(&mut self, tab: usize, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        match tab {
            0 => self.quill_brain(t, cx),
            1 => self.quill_memory(t, cx),
            _ => self.quill_rules(t, cx),
        }
    }

    // -- what it thinks with -------------------------------------------------------------------------

    fn pick_brain(&mut self, way: Way, cx: &mut Context<Self>) {
        if self.brain == Some(way) {
            return;
        }
        self.brain = Some(way);
        self.hub.update(cx, |h, cx| h.setup_inline(way, cx));
        self.say(lines::brain(way), None, cx);
        cx.notify();
    }

    fn quill_brain(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut ways = vec![
            (Way::Engine, IconName::Leaf, "En este equipo", "Con el motor de Folio. Recomendado: nada sale de aquí."),
            (Way::Server, IconName::Monitor, "Ollama o LM Studio", "Si ya los usas. Tampoco sale nada."),
            (Way::Key, IconName::KeyRound, "Con mi clave", "Lo que lea va a ese proveedor."),
            (Way::Copilot, IconName::BrandCopilot, "GitHub Copilot", "Con tu licencia, también la de empresa."),
        ];
        if fake_mode() {
            ways.push((Way::Fake, IconName::Puzzle, "Proveedor de prueba", "Respuestas fijas, sin modelo."));
        }
        let mut col = div().flex().flex_col().gap(t.space_2);
        let p = crate::quill::prefs::get(cx);
        if let Some(c) = p.active_connection().filter(|_| p.enabled && self.brain.is_none()) {
            col = col.child(parts::note(t, IconName::CircleCheck, t.accent_text, t.text_secondary, format!("Ahora usa {}. Elige solo si quieres cambiarlo.", c.display_name())));
        }
        for (way, icon, name, detail) in ways {
            let on = self.brain == Some(way);
            // With one picked the others shrink to their name: its form needs the room.
            let detail = if on || self.brain.is_none() { detail } else { "" };
            col = col.child(parts::option(t, SharedString::from(format!("onb-way-{way:?}")), icon, name, detail, Some(on), cx.listener(move |this, _, _, cx| this.pick_brain(way, cx))));
            if on {
                let more = match way {
                    Way::Engine => self.engine_more(t, cx),
                    _ => self.hub_more(way, t, cx),
                };
                col = col.child(slide_in(div().pb(t.space_2).child(more), SharedString::from(format!("onb-more-{way:?}")), t, Edge::Top, px(8.), Duration::from_millis(220)));
            }
        }
        if let Some(text) = self.brain_missing(cx) {
            col = col.child(parts::tip(t, IconName::Info, text));
        }
        col.into_any_element()
    }

    /// Folio's engine: whether this computer can, and the models with their size.
    fn engine_more(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let h = self.hub.read(cx);
        let Some(v) = h.setup.verdict.clone() else { return setup::busy_line(t, "Mirando qué puede este equipo…").into_any_element() };
        let verdict = if v.can { parts::note(t, IconName::CircleCheck, t.accent_text, t.text_secondary, v.why.clone()) } else { parts::warn(t, v.why.clone()) };
        let mut col = div().flex().flex_col().gap(t.space_2);
        if v.recommended.is_some() {
            let cur = h.setup.engine_model.clone().unwrap_or_default();
            let models: Vec<_> = engine_impl::catalog().into_iter().filter(|m| !m.embedding).collect();
            let note = models.iter().find(|m| m.id == cur).map(|m| m.note.to_string()).unwrap_or_default();
            let chips = models.into_iter().map(|m| {
                let ready = engine_impl::model_ready(&m.id);
                let best = v.recommended.as_ref().is_some_and(|r| r.id == m.id);
                let id = m.id.clone();
                let chip = parts::Choice::new(t, format!("{} · {}", m.name, if ready { "descargado".into() } else { size_label(m.bytes) }));
                let chip = if best { chip.icon(IconName::Star) } else { chip };
                chip.selected(m.id == cur)
                    .on_click(
                        SharedString::from(format!("onb-qm-{}", m.id)),
                        cx.listener(move |this, _, _, cx| {
                            let id = id.clone();
                            this.hub.update(cx, |h, cx| {
                                h.setup.engine_model = Some(id.clone());
                                h.setup_pick_model(id, cx);
                            });
                        }),
                    )
                    .into_any_element()
            });
            col = col.child(parts::chips(t, chips)).child(parts::tip(t, IconName::Info, format!("{}. La estrella marca el recomendado para este equipo.", note.trim_end_matches('.'))));
            match engine_impl::dl_state(&cur) {
                DlView::Failed(e) => col = col.child(parts::warn(t, format!("La descarga falló: {e}"))).child(crate::model_source_ui::compact(cx)),
                DlView::DiskLow { need_mb, free_mb } => col = col.child(parts::warn(t, format!("No hay espacio: hacen falta {need_mb} MB y quedan {free_mb} MB."))),
                _ => {}
            }
        }
        col.child(verdict).children(self.test_button(t, cx)).into_any_element()
    }

    /// The other ways: the provider here, the rest is the set-up's own.
    fn hub_more(&mut self, way: Way, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().flex().flex_col().gap(t.space_3);
        if way == Way::Key {
            let cur = self.hub.read(cx).setup.key_kind;
            let chips = cloud_kinds().into_iter().map(|k| {
                let chip = parts::Choice::new(t, short_label(k));
                let chip = if recommended(k) { chip.icon(IconName::Star) } else { chip };
                chip.selected(cur == Some(k))
                    .on_click(
                        SharedString::from(format!("onb-prov-{}", k.id())),
                        cx.listener(move |this, _, _, cx| {
                            this.hub.update(cx, |h, cx| h.setup_key_kind(k, cx));
                            this.say(lines::provider(k), None, cx);
                        }),
                    )
                    .into_any_element()
            });
            col = col.child(parts::chips(t, chips));
        }
        let body = self.hub.update(cx, |h, cx| h.setup_inline_body(t, cx));
        col.child(body).children(self.test_button(t, cx)).into_any_element()
    }

    /// «Probar», once there is something to try. (The list of models has its own line for the answer.)
    fn test_button(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let h = self.hub.read(cx);
        if !h.setup_ready() {
            return None;
        }
        let testing = h.setup.testing;
        let line = matches!(self.brain, Some(Way::Engine | Way::Copilot)).then(|| h.test_line(t));
        let b = Button::new("onb-q-test", if testing { "Probando…" } else { "Probar" }).outline().sm().icon(IconName::Zap).disabled(testing).on_click(cx.listener(|this, _, _, cx| this.hub.update(cx, |h, cx| h.setup_test(cx))));
        Some(div().flex().flex_col().gap(t.space_1_5).child(div().flex().child(b)).children(line).into_any_element())
    }

    /// The model Folio's engine would use and whether it has to be fetched.
    fn engine_pick(&self, cx: &gpui::App) -> Option<(engine_impl::ModelChoice, bool)> {
        let h = self.hub.read(cx);
        if self.brain != Some(Way::Engine) || h.setup.verdict.as_ref().is_none_or(|v| v.recommended.is_none()) {
            return None;
        }
        let id = h.setup.engine_model.clone()?;
        let m = engine_impl::catalog().into_iter().find(|m| m.id == id)?;
        let ready = engine_impl::model_ready(&m.id);
        Some((m, ready))
    }

    /// Why the way picked cannot be used yet.
    fn brain_missing(&self, cx: &gpui::App) -> Option<&'static str> {
        let h = self.hub.read(cx);
        let way = self.brain?;
        if h.setup_ready() || self.engine_pick(cx).is_some() {
            return None;
        }
        Some(match way {
            Way::Engine if h.setup.verdict.is_none() => return None,
            Way::Engine => "Aquí el motor de Folio no puede. Prueba otra opción, o entra sin conectar a Quill.",
            Way::Server if h.setup.scanning => return None,
            Way::Server => "Falta un servidor en marcha con algún modelo. También puedes entrar y conectarlo luego.",
            Way::Key if h.setup.key_place.is_none() => "Falta guardar la clave. También puedes entrar y conectarlo luego.",
            Way::Key => "Falta elegir un modelo de los que da esa clave.",
            Way::Copilot => "Falta iniciar la sesión de Copilot. También puedes entrar y conectarlo luego.",
            Way::Fake => "Falta elegir un modelo.",
        })
    }

    pub(super) fn quill_button(&self, cx: &gpui::App) -> SharedString {
        let enter = if self.mode == Mode::Replay { "Listo" } else { "Entrar en Folio" };
        match (self.brain, self.engine_pick(cx)) {
            (None, _) => enter.into(),
            (_, Some((m, false))) if !engine_impl::any_downloading() => format!("Descargar ({})", size_label(m.bytes)).into(),
            (_, Some(_)) => enter.into(),
            _ if self.hub.read(cx).setup_ready() => enter.into(),
            _ if self.mode == Mode::Replay => "Dejarlo sin conectar".into(),
            _ => "Entrar sin conectar".into(),
        }
    }

    /// The last button: Quill uses what was picked, if it can. A model not here yet is fetched behind Folio.
    pub(super) fn connect_quill(&mut self, cx: &mut Context<Self>) {
        if self.brain.is_none() {
            return;
        }
        let pick = self.engine_pick(cx);
        if pick.is_none() && !self.hub.read(cx).setup_ready() {
            return;
        }
        if let Some((m, false)) = &pick {
            self.dl_quill = Some(m.id.clone());
            let id = m.id.clone();
            self.hub.update(cx, |h, cx| h.setup_download(id, cx));
            self.keep_repainting(cx);
        }
        self.hub.update(cx, |h, cx| h.setup_finish(cx));
        self.brain = None;
    }

    /// The foot of the scene's sample answer, and whether that answer leaves this computer.
    pub(super) fn brain_for_scene(&self, p: &QuillPrefs, cx: &gpui::App) -> (SharedString, bool) {
        let h = self.hub.read(cx);
        let here = |what: String| (format!("En este equipo · {what}").into(), false);
        match self.brain {
            Some(Way::Engine) => here(self.engine_pick(cx).map(|(m, _)| m.name.to_string()).unwrap_or_else(|| "motor de Folio".into())),
            Some(Way::Server) => here(h.setup.server.map(|k| k.label().to_string()).unwrap_or_else(|| "tu servidor".into())),
            Some(Way::Fake) => here("proveedor de prueba".into()),
            Some(Way::Copilot) => ("GitHub Copilot".into(), true),
            Some(Way::Key) => {
                let k = h.setup.key_kind.unwrap_or(cloud_kinds()[0]);
                match h.setup.region.filter(|_| !k.regions().is_empty()) {
                    Some(r) => (format!("{} · región {}", short_label(k), r.label()).into(), true),
                    None => (short_label(k).into(), true),
                }
            }
            None => match p.active_connection().filter(|_| p.enabled) {
                Some(c) if c.kind.needs_key() || c.kind == folio_llm::ProviderKind::Copilot => (c.display_name().into(), true),
                Some(c) => here(p.active.as_ref().map(|a| model_display(c.kind, &a.model)).unwrap_or_else(|| c.display_name())),
                None => here("motor de Folio".into()),
            },
        }
    }

    pub(super) fn quill_pill(&mut self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.dl_quill.clone()?;
        let (detail, state) = match engine_impl::dl_state(&id) {
            DlView::Ready => ("Listo.".to_string(), PillState::Done),
            DlView::Downloading(a, b) => (format!("{} de {}", size_label(a), size_label(b)), PillState::Running(a as f32 / b.max(1) as f32)),
            DlView::Verifying => ("Comprobando el archivo…".into(), PillState::Running(1.)),
            DlView::Failed(e) => (format!("La descarga falló: {e}"), PillState::Stopped),
            DlView::DiskLow { need_mb, free_mb } => (format!("Hacen falta {need_mb} MB y quedan {free_mb} MB."), PillState::Stopped),
            DlView::Missing | DlView::Paused(..) => ("Empezando…".into(), PillState::Running(0.)),
        };
        let action = matches!(state, PillState::Running(_)).then(|| IconButton::new("onb-dq-stop", IconName::Pause).sm().tooltip("Parar; se reanuda en Ajustes › Quill").on_click(cx.listener(|this, _, _, cx| {
            this.dl_quill = None;
            this.hub.update(cx, |h, cx| h.setup_pause(cx));
            cx.notify();
        })).into_any_element());
        Some(self.pill(t, "onb-dl-quill", Pill { title: "El modelo de Quill".into(), detail: detail.into(), state }, action))
    }

    // -- memory --------------------------------------------------------------------------------------

    fn quill_memory(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let p = crate::quill::prefs::get(cx);
        let m = &p.memory;
        let rows = [
            parts::switch_row(t, "onb-mem-notes", "Tus notas", "Nombres, proyectos, fechas, preferencias.", m.pages, parts::select(cx, |this, v, cx| {
                this.change_quill(|p| p.memory.pages = v, cx);
                this.say(lines::switch("notes", v), None, cx);
            }))
            .into_any_element(),
            parts::switch_row(t, "onb-mem-meet", "Tus reuniones", "Lo que se acordó y quién lo lleva.", m.meetings, parts::select(cx, |this, v, cx| {
                this.change_quill(|p| p.memory.meetings = v, cx);
                this.say(lines::switch("meetings", v), None, cx);
            }))
            .into_any_element(),
            parts::switch_row(t, "onb-mem-chats", "Nuestros chats", "Lo que me cuentas al preguntarme.", m.chats, parts::select(cx, |this, v, cx| {
                this.change_quill(|p| p.memory.chats = v, cx);
                this.say(lines::switch("chats", v), None, cx);
            }))
            .into_any_element(),
        ];
        // Only a model on this computer learns, whatever answers the questions.
        let local = match self.brain {
            Some(way) => matches!(way, Way::Engine | Way::Server | Way::Fake),
            None => learn::memory_kind(&p).is_some(),
        };
        let tip = if local {
            parts::tip(t, IconName::Lock, "Se aprende siempre en este equipo y se guarda dentro de la libreta.")
        } else {
            parts::tip(t, IconName::Lock, "Solo aprendo con un modelo de este equipo: con un proveedor de fuera, esto espera a que haya uno. Lo aprendido se guarda dentro de la libreta.")
        };
        div()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .child(parts::sub(t, "Puedes ver, corregir y borrar todo lo que recuerde."))
            .child(div().flex().flex_col().child(parts::label(t, "Aprender de")).child(parts::rows(t, rows)))
            .child(tip)
            .into_any_element()
    }

    // -- permissions ---------------------------------------------------------------------------------

    fn quill_rules(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let p = crate::quill::prefs::get(cx);
        let rows = Action::ALL.into_iter().filter(|a| *a != Action::DeleteForever).map(|a| {
            let seg = Segmented::new(SharedString::from(format!("onb-rule-{}", a.id())), RULES.iter().map(|r| (rule_label(*r).into(), None)).collect(), RULES.iter().position(|r| *r == p.rule(a)).unwrap_or(0)).on_select(parts::select(cx, move |this, i, cx| {
                let r = RULES[i];
                if let Some(act) = sample_of(a) {
                    this.act = act;
                }
                this.change_quill(|p| p.set_rule(a, r), cx);
                this.say(lines::rule(r), None, cx);
            }));
            div().flex().items_center().gap(t.space_2).py(t.space_1_5).child(div().flex_1().min_w_0().text_size(t.text_meta).text_color(t.text_strong).child(a.label())).child(seg).into_any_element()
        });
        div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(parts::sub(t, "Leer no pregunta. Para cambiar algo, tú mandas."))
            .child(parts::rows(t, rows))
            .child(parts::tip(t, IconName::Trash2, "Borrar para siempre pregunta siempre."))
            .into_any_element()
    }
}
