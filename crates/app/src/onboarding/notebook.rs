//! The notebook itself: name and icon, protection, password, recovery key, and the end of «Nueva libreta».

use folio_ui::forms::{CheckRow, KeyGrid, StrengthMeter};
use folio_ui::motion::pop_in;
use folio_ui::Tokens;

use super::*;
use crate::strength::strength;
use crate::{recovery_pdf, recovery_ui};

impl Onboarding {
    pub(super) fn name_body(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        if self.import_tab {
            return self.import_body(t, cx);
        }
        let typed = self.name.read(cx).value().trim().to_string();
        let ideas = ["Personal", "Trabajo", "Estudios", "Diario"].map(|n| {
            parts::Choice::new(t, n)
                .selected(typed == n)
                .on_click(
                    SharedString::from(format!("onb-name-{n}")),
                    cx.listener(move |this, _, _, cx| {
                        this.name.update(cx, |f, cx| f.set_value(n, cx));
                        cx.notify();
                    }),
                )
                .into_any_element()
        });
        let icon = |key: &'static str, cx: &mut Context<Self>| {
            let on = key == self.icon;
            parts::control(t, SharedString::from(format!("onb-icon-{key}")))
                .flex()
                .items_center()
                .justify_center()
                .flex_1()
                .h(px(40.))
                .rounded(t.radius_md)
                .border_1()
                .border_color(if on { t.accent } else { t.border })
                .bg(if on { t.accent_soft } else { t.bg_content })
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_hover))
                .child(Icon::new(icon_for(key)).size(t.icon_lg).color(if on { t.accent_text } else { t.text_muted }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.icon != key {
                        this.icon = key;
                        this.say("Ese le queda bien.", Some(Gesture::Happy), cx);
                        this.save_mark(cx);
                        cx.notify();
                    }
                }))
        };
        let icons: Vec<_> = nbmeta::ICONS.chunks(6).map(|row| div().flex().gap(t.space_1_5).children(row.iter().map(|k| icon(k, cx)).collect::<Vec<_>>())).collect();
        div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .children(self.new_or_import(t, cx))
            .child(parts::title(t, "Tu libreta"))
            .child(parts::sub(t, "Es donde vivirán tus notas, tareas y reuniones."))
            .child(div().pt(t.space_3).child(self.name.clone()))
            .child(parts::chips(t, ideas))
            .child(div().pt(t.space_3).child(parts::label(t, "Icono")))
            .child(div().flex().flex_col().gap(t.space_1_5).children(icons))
            .children(self.error_line(t))
            .into_any_element()
    }

    pub(super) fn protection_body(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(parts::title(t, "¿La protegemos?"))
            .child(div().pb(t.space_3).child(parts::sub(t, "Más tarde se puede cambiar en Ajustes.")))
            .child(parts::option(t, "onb-enc", IconName::Lock, "Cifrada con contraseña", "Nadie puede leerla sin ella, ni copiando los archivos.", Some(self.encrypted), cx.listener(|this, _, _, cx| this.protect(true, cx))))
            .child(parts::option(t, "onb-plain", IconName::BookOpen, "Sin cifrar", "Se abre directamente. Quien use este equipo puede leerla.", Some(!self.encrypted), cx.listener(|this, _, _, cx| this.protect(false, cx))))
            .children(self.error_line(t))
            .into_any_element()
    }

    fn protect(&mut self, encrypted: bool, cx: &mut Context<Self>) {
        if self.encrypted == encrypted || self.busy {
            return;
        }
        self.encrypted = encrypted;
        if encrypted {
            self.say("Buena elección. Nadie la abre sin ti.", Some(Gesture::Happy), cx);
        } else {
            self.say("Vale, sin candado. Cualquiera que use este equipo podrá leerla.", Some(Gesture::Oops), cx);
        }
        self.save_mark(cx);
        cx.notify();
    }

    pub(super) fn password_body(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (p1, p2) = (Zeroizing::new(self.pw1.read(cx).value().to_string()), Zeroizing::new(self.pw2.read(cx).value().to_string()));
        let s = strength(&p1);
        let req = requirements(&p1, &p2);
        let check = |ok: bool, text: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .text_size(t.text_meta)
                .text_color(if ok { t.accent_text } else { t.text_muted })
                .child(Icon::new(if ok { IconName::Check } else { IconName::Circle }).size(t.icon_xs).color(if ok { t.accent_text } else { t.text_faint }))
                .child(text)
        };
        div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(parts::title(t, "Tu contraseña"))
            .child(parts::sub(t, format!("La pedirá Folio al abrir «{}».", self.name_text(cx))))
            .child(div().pt(t.space_3).child(self.pw1.clone()))
            .child(StrengthMeter::new("onb-meter", s.level(), s.label()))
            .child(check(req.long_enough && req.good_enough, "10 caracteres o más, y «Buena» o mejor"))
            .child(div().pt(t.space_1).child(self.pw2.clone()))
            .child(check(req.matches, if req.matches { "Coinciden" } else if p2.is_empty() { "Las dos iguales" } else { "Todavía no coinciden" }))
            .children(self.error_line(t))
            .into_any_element()
    }

    pub(super) fn key_body(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().flex().flex_col().gap(t.space_2).child(parts::title(t, "Clave de recuperación")).child(parts::sub(t, "Si olvidas la contraseña, solo ella abre tu libreta. Guárdala fuera de este equipo: no se volverá a enseñar."));
        if let Some(key) = self.key.clone() {
            let for_copy = key.clone();
            let groups = recovery_pdf::key_groups(&key).into_iter().map(SharedString::from).collect();
            let pdf = Button::new("onb-key-pdf", "Guardar PDF").outline().sm().icon(IconName::Download).on_click(cx.listener(move |this, _, _, cx| {
                let (name, made) = (this.name_text(cx), this.created_ms);
                recovery_ui::save_pdf(cx, name, made, key.clone(), |this: &mut Onboarding, res, cx| {
                    match res {
                        Ok(Some(p)) => this.note = Some(format!("PDF guardado en {}", p.display()).into()),
                        Ok(None) => {}
                        Err(e) => this.note = Some(e.into()),
                    }
                    cx.notify();
                })
            }));
            let copy = Button::new("onb-key-copy", if self.copied { "Copiada" } else { "Copiar" }).outline().sm().icon(if self.copied { IconName::Check } else { IconName::Copy }).on_click(cx.listener(move |this, _, _, cx| {
                recovery_ui::copy_key(cx, &for_copy);
                this.copied = true;
                cx.notify();
            }));
            col = col.child(div().pt(t.space_2).child(KeyGrid::new("onb-key", groups).epoch(self.entry))).child(div().flex().gap(t.space_2).pt(t.space_1).child(pdf).child(copy));
        }
        if let Some(n) = self.note.clone() {
            col = col.child(fade_in(parts::tip(t, IconName::Info, n), "onb-key-note", t));
        }
        let saved = CheckRow::new("onb-saved", self.key_saved, "La tengo guardada en un sitio seguro").on_change(parts::select(cx, |this, v, cx| {
            this.key_saved = v;
            if v {
                this.say("Perfecto. Yo no guardo copia, así que cuídala.", Some(Gesture::Happy), cx);
            }
            cx.notify();
        }));
        col.child(div().pt(t.space_2).child(saved)).children(self.error_line(t)).into_any_element()
    }

    /// «Nueva libreta» ends here; the first use goes on to its settings.
    pub(super) fn done_body(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let name = self.name_text(cx);
        let sub = if self.encrypted { format!("«{name}» está creada y cifrada.") } else { format!("«{name}» se abrirá directamente, sin pantalla de bloqueo.") };
        let mark = div().flex().items_center().justify_center().size(px(44.)).rounded(t.radius_lg).bg(t.accent_soft).child(Icon::new(IconName::Check).size(px(24.)).color(t.accent_text));
        let note = match (self.encrypted, self.skipped_key) {
            (false, _) => parts::warn(t, "Su contenido queda legible en el disco. Puedes cifrarla desde Ajustes."),
            (_, true) => parts::warn(t, "Sin clave de recuperación: puedes crearla en Ajustes. Hasta entonces, no olvides la contraseña."),
            _ => parts::tip(t, IconName::KeyRound, "La clave de recuperación está en tus manos: Folio no conserva copia legible."),
        };
        div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(div().flex().pb(t.space_2).child(pop_in(mark, replay_id("onb-done-mark", self.entry), t)))
            .child(parts::title(t, "Tu libreta está lista"))
            .child(div().pb(t.space_2).child(parts::sub(t, sub)))
            .child(note)
            .children(self.error_line(t))
            .into_any_element()
    }
}
