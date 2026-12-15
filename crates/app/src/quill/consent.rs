//! The sheets over the window: the consent asked before the first request to each cloud provider (what is
//! sent, and to whom), the conversation delete confirmation, and the set-up flow (`setup.rs`).

use folio_ui::overlays::{ConfirmDialog, Dialog};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Window, div, px, relative};

use super::service::{AfterConsent, QuillHub};

impl QuillHub {
    pub(crate) fn render_overlays(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(el) = self.render_setup(cx) {
            // The consent sheet can open from the set-up flow's «Probar»: it goes on top.
            let consent = self.render_consent(cx);
            return Some(div().size_full().child(el).children(consent).into_any_element());
        }
        if let Some(el) = self.render_consent(cx) {
            return Some(el);
        }
        // connections: «Eliminar» a connection (Ajustes)
        if let Some(el) = self.render_conn_delete(cx) {
            return Some(el);
        }
        if self.delete_presence.mounted() {
            let title = self.delete_target.as_ref().map(|d| d.1.clone()).unwrap_or_default();
            let title = if title.trim().is_empty() { "Sin título".to_string() } else { title };
            return Some(
                ConfirmDialog::new("¿Borrar la conversación?", format!("Se borra «{title}» de la libreta, con sus respuestas. No se puede deshacer."))
                    .confirm_label("Borrar")
                    .danger(true)
                    .layer(true)
                    .leaving(!self.delete_presence.is_open())
                    .epoch(self.delete_presence.epoch())
                    .on_confirm(cx.listener(|this, _, _, cx| this.confirm_delete(cx)))
                    .on_cancel(cx.listener(|this, _, _, cx| this.cancel_delete(cx)))
                    .into_any_element(),
            );
        }
        None
    }

    /// The sheet is waiting for an answer.
    pub(crate) fn consent_open(&self) -> bool {
        self.consent_presence.is_open()
    }

    fn render_consent(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.consent_presence.mounted() {
            return None;
        }
        let ask = self.consent.clone()?;
        let t = tokens(cx).clone();
        let name = ask.kind.label();
        // Where it will really go: the address the set-up flow is testing, or the saved one.
        let url = match ask.then {
            AfterConsent::Test => self.setup_target().map(|s| s.base_url).unwrap_or_else(|| self.prefs.base_url_for(ask.kind)),
            AfterConsent::Ask(..) | AfterConsent::Inline | AfterConsent::Summarize { .. } => ask.url.clone().unwrap_or_else(|| self.prefs.base_url_for(ask.kind)),
        };
        let host = super::prefs::host_of(&url);
        let (region, via) = super::service::endpoint_of(ask.kind, &url);
        let where_note = if via.is_some() {
            Some(format!("{host} es una dirección que pusiste tú, no la oficial de {name}: Folio no sabe dónde se procesa."))
        } else {
            super::service::provider_note(ask.kind, region).map(str::to_string)
        };
        // (the first use sets Quill up before any notebook is open)
        let nb = self.nb.as_ref().map(|n| format!("«{}»", n.name)).unwrap_or_else(|| "tu libreta".into());
        let item = |icon: IconName, title: String, detail: &str| {
            div()
                .flex()
                .items_start()
                .gap(t.space_2_5)
                .child(div().pt(px(2.)).child(Icon::new(icon).size(t.icon_sm).color(t.accent_text)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_color(t.text_strong).font_weight(FontWeight::MEDIUM).child(title))
                        .child(div().text_size(t.text_sm).text_color(t.text_muted).child(detail.to_string())),
                )
        };
        let meeting = matches!(ask.then, AfterConsent::Summarize { .. });
        let sent_meeting = div()
            .flex()
            .flex_col()
            .gap(t.space_2_5)
            .p(t.space_3)
            .rounded(t.radius_md)
            .bg(t.surface_sunken)
            .border_1()
            .border_color(t.border_subtle)
            .child(item(IconName::FileText, "La transcripción de la reunión".into(), "Entera, en partes si es larga, con los nombres de los hablantes."))
            .child(item(IconName::Pin, "Tus notas preparadas y los marcadores".into(), "Y los invitados del evento del calendario, si la reunión viene de uno."));
        let sent = div()
            .flex()
            .flex_col()
            .gap(t.space_2_5)
            .p(t.space_3)
            .rounded(t.radius_md)
            .bg(t.surface_sunken)
            .border_1()
            .border_color(t.border_subtle)
            .child(item(IconName::MessageSquare, "Tu pregunta".into(), "Y las anteriores de la misma conversación, para que entienda el hilo."))
            .child(item(IconName::FileText, format!("Unos pocos fragmentos de {nb}"), "Los párrafos que Quill encuentre sobre lo que preguntas, no la libreta entera."))
            .child(item(IconName::PanelRight, "Parte de las páginas que añadas".into(), "La página abierta y las que añadas a la conversación con «@» o con «+»."))
            // a provider that is never given pictures (DeepSeek, Copilot) does not get them
            .when(ask.kind.sees_images(), |d| d.child(item(IconName::Image, "Las imágenes que adjuntes".into(), "Solo con la pregunta a la que las adjuntas, reducidas de tamaño.")));
        let never = div()
            .flex()
            .items_start()
            .gap(t.space_2)
            .text_size(t.text_sm)
            .line_height(relative(t.line_normal))
            .text_color(t.text_muted)
            .child(div().pt(px(2.)).child(Icon::new(IconName::ShieldCheck).size(t.icon_sm).color(t.text_faint)))
            .child(div().flex_1().min_w_0().child("Nunca se envían la libreta entera, tus claves ni nada de otras libretas. El índice se hace siempre en este equipo, y cada respuesta dice qué salió y adónde."));
        let then = match ask.then {
            AfterConsent::Ask(..) => "Permitir y preguntar",
            AfterConsent::Test => "Permitir y probar",
            AfterConsent::Inline => "Permitir y escribir",
            AfterConsent::Summarize { names: true, .. } => "Permitir y buscar los nombres",
            AfterConsent::Summarize { .. } => "Permitir y escribir el resumen",
        };
        // With the user's own address it goes to that host, not to the provider: say so first.
        let to = match (via.is_some(), host.is_empty()) {
            (true, _) => host.clone(),
            // no address of its own (GitHub Copilot goes through its CLI)
            (false, true) => name.to_string(),
            (false, false) => format!("{name} ({host})"),
        };
        let d = Dialog::new(if meeting { format!("Antes de enviar la reunión a {name}") } else { format!("Antes de preguntar a {name}") })
            .subtitle(format!(
                "Para {}, Quill enviará a {to} lo que hace falta. {name} lo trata según sus condiciones.{}",
                match ask.then {
                    AfterConsent::Summarize { names: true, .. } => "buscar los nombres de los hablantes",
                    AfterConsent::Summarize { .. } => "escribir el resumen",
                    _ => "responder",
                },
                where_note.map(|n| format!(" {n}")).unwrap_or_default()
            ))
            .icon(IconName::Cloud, false)
            .width(px(520.))
            .layer(true)
            .leaving(!self.consent_presence.is_open())
            .epoch(self.consent_presence.epoch())
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.consent_answer(false, cx)))
            .child(if meeting { sent_meeting } else { sent })
            .child(never)
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child("Se pregunta una vez por proveedor. Puedes retirar el permiso en Ajustes › Quill."))
            .action(Button::new("quill-consent-no", "Cancelar").ghost().on_click(cx.listener(|this, _, _, cx| this.consent_answer(false, cx))))
            .action(Button::new("quill-consent-yes", then).primary().on_click(cx.listener(|this, _, _, cx| this.consent_answer(true, cx))));
        Some(d.into_any_element())
    }
}
