//! «Reuniones»: what transcribes, where the sound comes from, and when Folio speaks up. The download is the real
//! one; it starts with the last button and goes on behind the steps.

use std::sync::atomic::Ordering;

use folio_meeting::models::{CATALOG, ModelSpec, SPEAKER_MODELS, by_id};
use folio_ui::Tokens;
use folio_ui::motion::slide_in;

use super::frame::{Pill, PillState};
use super::*;
use crate::call_detect::CallAvailability;
use crate::engine_worker;
use crate::first_run;
use crate::meeting_models::{self as mm, ModelState};
use crate::meeting_prefs::Retention;

/// What the last button has to do.
pub(super) enum Need {
    /// Everything is here (or on its way, or there is no engine to fetch it for).
    Nothing,
    /// Bytes to fetch.
    Download(u64),
}

impl Need {
    pub(super) fn button(&self) -> SharedString {
        match self {
            Need::Nothing => "Continuar".into(),
            Need::Download(b) => format!("Descargar ({})", mm::size_label(*b)).into(),
        }
    }
}

impl Onboarding {
    fn change_meet(&mut self, f: impl FnOnce(&mut MeetingPrefs), cx: &mut Context<Self>) {
        meeting_prefs::update(cx, f);
        cx.notify();
    }

    pub(super) fn meeting_model(&self, cx: &gpui::App) -> &'static ModelSpec {
        let p = meeting_prefs::get(cx);
        let gpus = engine_worker::info().status.map(|s| s.gpus).unwrap_or_default();
        mm::chosen(p.auto_model, &p.model, &gpus)
    }

    /// The chosen model and, if voices are told apart, theirs: the ones not on disk.
    fn missing(&self, cx: &gpui::App) -> Vec<&'static ModelSpec> {
        let speakers = meeting_prefs::get(cx).speakers;
        std::iter::once(self.meeting_model(cx)).chain(SPEAKER_MODELS.iter().filter(|_| speakers)).filter(|m| mm::state(m) != ModelState::Ready).collect()
    }

    pub(super) fn meeting_need(&self, cx: &gpui::App) -> Need {
        let missing = self.missing(cx);
        if missing.is_empty() || engine_worker::worker_exe().is_none() || mm::downloading() { Need::Nothing } else { Need::Download(missing.iter().map(|m| m.bytes).sum()) }
    }

    pub(super) fn meet_body(&mut self, tab: usize, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        match tab {
            0 => self.meet_write(t, cx),
            1 => self.meet_audio(t, cx),
            _ => self.meet_alerts(t, cx),
        }
    }

    // -- transcribe ----------------------------------------------------------------------------------

    fn meet_write(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let p = meeting_prefs::get(cx);
        let status = engine_worker::info().status;
        let gpus = status.as_ref().map(|s| s.gpus.clone()).unwrap_or_default();
        let auto = mm::chosen(true, "", &gpus);
        let on_disk = |m: &'static ModelSpec| if mm::state(m) == ModelState::Ready { "ya descargado".to_string() } else { mm::size_label(m.bytes) };
        let why = match status.is_some() {
            true if !gpus.is_empty() => "El mejor para tu tarjeta gráfica",
            true => "El más preciso que va bien aquí",
            false => "El que mejor va en este equipo",
        };
        let mut col = div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(parts::label(t, "Modelo"))
            .child(parts::option(t, "onb-m-auto", IconName::Star, auto.name, format!("{why} · {}", on_disk(auto)), Some(p.auto_model), cx.listener(|this, _, _, cx| {
                this.change_meet(|p| p.auto_model = true, cx);
                this.say("El que mejor le va a este equipo.", None, cx);
            })))
            .child(parts::option(t, "onb-m-other", IconName::List, "Elegir otro modelo", "Más ligero, o más preciso si tienes paciencia.", Some(!p.auto_model), cx.listener(move |this, _, _, cx| {
                this.change_meet(
                    |p| {
                        p.auto_model = false;
                        if by_id(&p.model).is_none() {
                            p.model = auto.id.into();
                        }
                    },
                    cx,
                );
            })));
        if !p.auto_model {
            let cur = self.meeting_model(cx);
            let chips = CATALOG.iter().map(|m| {
                parts::Choice::new(t, format!("{} · {}", m.name.trim_start_matches("Whisper "), mm::size_label(m.bytes)))
                    .selected(m.id == cur.id)
                    .on_click(SharedString::from(format!("onb-model-{}", m.id)), cx.listener(move |this, _, _, cx| this.change_meet(|p| p.model = m.id.into(), cx)))
                    .into_any_element()
            });
            let more = div().flex().flex_col().gap(t.space_1_5).pb(t.space_1).child(parts::chips(t, chips)).child(parts::tip(t, IconName::Info, format!("{}: {}.", cur.name, cur.label)));
            col = col.child(slide_in(more, "onb-m-more", t, Edge::Top, px(8.), Duration::from_millis(200)));
        }
        if engine_worker::worker_exe().is_none() {
            col = col.child(parts::warn(t, "El motor de grabación no está junto a esta copia de Folio: aquí no se puede grabar ni descargar el modelo. Lo demás se guarda igual."));
        } else if let Some(text) = self.download_trouble(cx) {
            col = col.child(parts::warn(t, text));
        }
        let langs = [("auto", "Automático"), ("es", "Español"), ("en", "English")].map(|(code, label)| {
            parts::Choice::new(t, label)
                .selected(p.language == code)
                .on_click(
                    SharedString::from(format!("onb-lang-{code}")),
                    cx.listener(move |this, _, _, cx| {
                        this.change_meet(|p| p.language = code.into(), cx);
                        this.say(lines::language(code), None, cx);
                    }),
                )
                .into_any_element()
        });
        col.child(parts::switch_row(t, "onb-speakers", "Separar quién habla", "Cada voz con su nombre, que luego puedes cambiar.", p.speakers, parts::select(cx, |this, v, cx| {
            this.change_meet(|p| p.speakers = v, cx);
            this.say(lines::switch("speakers", v), None, cx);
        })))
        .child(parts::field(t, "Idioma", parts::chips(t, langs)))
        .into_any_element()
    }

    /// Why the last download did not end.
    fn download_trouble(&self, cx: &gpui::App) -> Option<String> {
        self.missing(cx).into_iter().find_map(|m| match mm::state(m) {
            ModelState::Failed(e) => Some(format!("La descarga falló: {e}.")),
            ModelState::DiskLow(need, free) => Some(format!("No hay espacio: hacen falta {need} MB y quedan {free} MB.")),
            _ => None,
        })
    }

    // -- audio ---------------------------------------------------------------------------------------

    fn meet_audio(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let p = meeting_prefs::get(cx);
        let status = engine_worker::build_status(&meeting_prefs::choice(cx));
        let keeps = Retention::ALL.map(|r| {
            parts::Choice::new(t, r.label())
                .selected(r == p.retention)
                .on_click(
                    SharedString::from(format!("onb-keep-{}", r.label())),
                    cx.listener(move |this, _, _, cx| {
                        this.change_meet(|p| p.retention = r, cx);
                        this.say(lines::retention(r), None, cx);
                    }),
                )
                .into_any_element()
        });
        div()
            .flex()
            .flex_col()
            .gap(t.space_4)
            .child(parts::field(t, "Micrófono", self.device_row(0, IconName::Mic, &p.mic, &status.mic_devices, status.installed, t, cx)))
            .child(parts::field(t, "Sonido de los demás", self.device_row(1, IconName::Volume2, &p.system, &status.system_devices, status.installed, t, cx)))
            .child(parts::field(t, "Conservar el audio", parts::chips(t, keeps)).child(parts::tip(t, IconName::Lock, p.retention.explain())))
            .child(parts::tip(t, IconName::Info, format!("{} {}", first_run::mic_permission(), first_run::system_audio_note())))
            .into_any_element()
    }

    /// The device in use and, open, every one there is (the first of the list is the system's own choice, kept
    /// as ""). Only names: nothing is listened to here.
    fn device_row(&self, which: u8, icon: IconName, cur: &str, list: &[String], installed: bool, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        if list.is_empty() {
            let text = if installed { crate::wording::no_devices() } else { "Sin motor de grabación no puedo ver los dispositivos.".into() };
            return parts::tip(t, icon, text).into_any_element();
        }
        let chosen = list.iter().find(|d| *d == cur).cloned().unwrap_or_default();
        let default = format!("Predeterminado del sistema · {}", list[0]);
        let shown = if chosen.is_empty() { default.clone() } else { chosen.clone() };
        let open = self.devices == Some(which);
        let head = parts::path_row(t, ("onb-dev", which as usize), icon, shown, if open { "Cerrar" } else { "Cambiar…" }, cx.listener(move |this, _, _, cx| {
            this.devices = (this.devices != Some(which)).then_some(which);
            cx.notify();
        }));
        let mut col = div().flex().flex_col().gap(t.space_1).child(head);
        if open {
            let options = std::iter::once((String::new(), default)).chain(list.iter().map(|d| (d.clone(), d.clone())));
            let rows = options.enumerate().map(|(i, (value, label))| {
                let on = value == chosen;
                parts::control(t, SharedString::from(format!("onb-dev-{which}-{i}")))
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .px(t.space_3)
                    .h(t.control_md)
                    .rounded(t.radius_sm)
                    .text_size(t.text_meta)
                    .text_color(if on { t.text_strong } else { t.text })
                    .hover(|s| s.bg(t.surface_hover))
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .children(on.then(|| Icon::new(IconName::Check).size(t.icon_sm).color(t.accent_text)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let v = value.clone();
                        this.devices = None;
                        this.change_meet(|p| if which == 0 { p.mic = v } else { p.system = v }, cx);
                        this.say("Apuntado.", None, cx);
                    }))
            });
            let rows: Vec<_> = rows.collect();
            let box_ = div().flex().flex_col().p(t.space_1).rounded(t.radius_md).border_1().border_color(t.border).children(rows);
            col = col.child(slide_in(box_, ("onb-dev-list", which as usize), t, Edge::Top, px(8.), Duration::from_millis(200)));
        }
        col.into_any_element()
    }

    // -- alerts --------------------------------------------------------------------------------------

    fn meet_alerts(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let p = meeting_prefs::get(cx);
        let blind = cx.try_global::<CallAvailability>().and_then(|a| a.0.clone());
        let detect = match blind {
            Some(_) => parts::tip(t, IconName::Info, "En este equipo no se puede saber qué programas usan el micrófono, así que Folio no puede avisar de una llamada.").into_any_element(),
            None => parts::switch_row(t, "onb-detect", "Detectar llamadas", "Cuando Teams, Zoom o Meet usan el micrófono, te pregunto si la grabo. Nunca grabo por mi cuenta.", p.call_detect, parts::select(cx, |this, v, cx| {
                this.change_meet(|p| p.call_detect = v, cx);
                this.say(lines::switch("detect", v), None, cx);
            }))
            .into_any_element(),
        };
        let rows = [
            detect,
            parts::switch_row(t, "onb-warn", "Avisar al empezar un evento", "Si en tu calendario hay una reunión con enlace.", p.cal_warn, parts::select(cx, |this, v, cx| {
                this.change_meet(|p| p.cal_warn = v, cx);
                this.say(lines::switch("warn", v), None, cx);
            }))
            .into_any_element(),
            parts::switch_row(t, "onb-float", "Ventana flotante", "Se queda a la vista mientras grabas y usas otra app.", p.popup_on_blur, parts::select(cx, |this, v, cx| {
                this.change_meet(|p| p.popup_on_blur = v, cx);
                this.say(lines::switch("float", v), None, cx);
            }))
            .into_any_element(),
        ];
        div().child(parts::rows(t, rows)).into_any_element()
    }

    // -- the download --------------------------------------------------------------------------------

    pub(super) fn start_download(&mut self, cx: &mut Context<Self>) {
        let model = self.meeting_model(cx);
        let speakers = self.missing(cx).iter().any(|m| m.id != model.id);
        self.dl_cancel.store(false, Ordering::SeqCst);
        self.dl_meet = true;
        if mm::state(model) != ModelState::Ready {
            mm::download(model);
        }
        // The speaker models follow the transcription model; this keeps going after entering Folio.
        if speakers {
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
        self.dl_meet = false;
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
        cx.notify();
    }

    /// Repaint while a download runs (progress), and then until its pill says goodbye.
    pub(super) fn keep_repainting(&mut self, cx: &mut Context<Self>) {
        self.repaint = Some(cx.spawn(async move |this, cx| {
            let mut quiet = 0;
            loop {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                quiet = if mm::downloading() || crate::quill::engine_impl::any_downloading() { 0 } else { quiet + 1 };
                let on = this.update(cx, |this, cx| {
                    if quiet > 9 {
                        this.dl_meet &= !this.missing(cx).is_empty();
                        this.dl_quill = None;
                    }
                    cx.notify();
                });
                if on.is_err() || quiet > 9 {
                    break;
                }
            }
        }));
        cx.notify();
    }

    pub(super) fn meeting_pill(&mut self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.dl_meet {
            return None;
        }
        let missing = self.missing(cx);
        let title = "Reuniones";
        let (detail, state) = match missing.first().map(|m| mm::state(m)) {
            None => ("Lista para grabar y escribir.".to_string(), PillState::Done),
            Some(ModelState::Downloading(a, b)) => (format!("{} de {}", mm::size_label(a), mm::size_label(b)), PillState::Running(a as f32 / b.max(1) as f32)),
            Some(ModelState::Verifying) => ("Comprobando el archivo…".to_string(), PillState::Running(1.)),
            Some(ModelState::Failed(_) | ModelState::DiskLow(..)) => (self.download_trouble(cx).unwrap_or_default(), PillState::Stopped),
            // Between one file and the next.
            Some(_) => ("Descargando…".to_string(), PillState::Running(0.)),
        };
        let action = match state {
            PillState::Done => None,
            PillState::Running(_) => Some(IconButton::new("onb-dl-cancel", IconName::X).sm().tooltip("Cancelar la descarga").on_click(cx.listener(|this, _, _, cx| this.cancel_download(cx))).into_any_element()),
            PillState::Stopped => Some(Button::new("onb-dl-again", "Reintentar").ghost().sm().on_click(cx.listener(|this, _, _, cx| this.start_download(cx))).into_any_element()),
        };
        Some(self.pill(t, "onb-dl-meet", Pill { title: title.into(), detail: detail.into(), state }, action))
    }
}
