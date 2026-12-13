//! What updates show: the «Actualizaciones» section of Ajustes › Acerca de and the status-bar entry. The logic is
//! in `updates.rs`.

use folio_ui::forms::{Segmented, SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{Edge, fade_in, replay_id, slide_in};
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, ProgressBar, Switch};
use folio_ui::surfaces::CalloutTone;
use folio_ui::Tokens;
use folio_update::Channel;
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, px};

use crate::app::FolioApp;
use crate::settings_view::{SettingsEvent, SettingsView};
use crate::updates::{self, Stage, StatusKind, UpdateAction, UpdatePane};

// ------------------------------------------------------------------ Ajustes › Acerca de › Actualizaciones

impl SettingsView {
    /// The app's current update state (also every 120 ms while downloading or applying).
    pub fn set_updates(&mut self, pane: Option<UpdatePane>, cx: &mut Context<Self>) {
        self.upd = pane;
        cx.notify();
    }

    fn emit_update(cx: &Context<Self>, a: UpdateAction) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
        let f = Self::bind(cx, move |_: &mut Self, _: (), cx| cx.emit(SettingsEvent::Update(a.clone())));
        move |_, w, cx| f((), w, cx)
    }

    /// The «Actualizaciones» section, shown under «Acerca de Folio».
    pub(crate) fn updates_section(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = self.upd.clone() else {
            return SettingsSection::new("Actualizaciones")
                .child(SettingsGroup::new().row(
                    SettingsRow::new("No disponibles").description("No se encuentra la carpeta de datos de Folio, así que no hay dónde guardar las actualizaciones."),
                ))
                .into_any_element();
        };
        let red = |s: String| div().pt(t.space_1).text_size(t.text_sm).text_color(t.danger).child(s);
        let mut col = div().flex().flex_col().gap(t.space_6);

        if let Some(v) = &p.just_updated {
            col = col.child(slide_in(
                Callout::new().tone(CalloutTone::Accent).icon(IconName::CircleCheck).text(format!("Folio se ha actualizado a {v}.")),
                replay_id("upd-just", 0),
                t,
                Edge::Top,
                px(6.),
                t.motion_base,
            ));
        }
        if let Some(b) = &p.blocker {
            col = col.child(fade_in(
                Callout::new().tone(CalloutTone::Info).icon(IconName::Info).text(b.clone()),
                replay_id("upd-blocker", 0),
                t,
            ));
            if p.download_page {
                col = col.child(fade_in(
                    div().flex().child(
                        Button::new("set-upd-releases", "Abrir la página de descargas")
                            .icon(IconName::Download)
                            .on_click(|_, _, cx| crate::kinds::open_url(cx, folio_update::updater::RELEASES_PAGE_URL)),
                    ),
                    replay_id("upd-releases", 0),
                    t,
                ));
            }
        }

        // -- version and channel --
        let channels = Channel::ALL;
        let selected = channels.iter().position(|c| *c == p.channel).unwrap_or(1);
        let seg = Segmented::new("set-upd-channel", channels.iter().map(|c| (SharedString::from(c.label()), None)).collect(), selected)
            .on_select(Self::bind(cx, |_: &mut Self, i: usize, cx| {
                cx.emit(SettingsEvent::Update(UpdateAction::SetChannel(Channel::ALL[i.min(2)])));
            }));
        let channel_desc = match p.channel {
            Channel::Stable => "Las versiones que llevan días sin fallos graves.",
            Channel::Beta => "Las candidatas a la próxima versión, y también las estables cuando son más nuevas.",
            Channel::Nightly => "Lo último, compilado cada noche.",
        };
        let mut channel_row = SettingsRow::new("Canal").description(channel_desc).control(seg);
        if let Some(note) = updates::channel_note(p.edition, p.channel) {
            channel_row = channel_row.below(fade_in(
                div().w_full().pt(t.space_2).child(Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(note)),
                replay_id("upd-channel-note", selected),
                t,
            ));
        }
        let auto = Switch::new("set-upd-auto", p.auto_check)
            .on_change(Self::bind(cx, |_: &mut Self, v: bool, cx| cx.emit(SettingsEvent::Update(UpdateAction::SetAuto(v)))));

        // -- check now --
        let last = match &p.last_check {
            Some(l) => format!("Última comprobación: {l}"),
            None => "Todavía no se ha comprobado.".into(),
        };
        let blocked = p.blocker.is_some();
        let busy_engine = matches!(p.stage, Stage::Downloading { running: true, .. } | Stage::Applying { .. });
        let check_btn = Button::new("set-upd-check", if p.checking { "Buscando…" } else { "Buscar ahora" })
            .icon(IconName::RefreshCw)
            .disabled(blocked || p.checking || busy_engine)
            .tooltip(if blocked { "Esta compilación no puede actualizarse sola" } else { "Comprueba ahora si hay una versión nueva en tu canal" })
            .on_click(Self::emit_update(cx, UpdateAction::CheckNow));
        let mut check_ctl = div().flex().items_center().gap(t.space_2);
        if p.checking {
            check_ctl = check_ctl.child(fade_in(
                div().child(Icon::new(IconName::LoaderCircle).size(t.icon_md).color(t.text_muted).spin(true)),
                replay_id("upd-spin", 0),
                t,
            ));
        }
        check_ctl = check_ctl.child(check_btn);
        let mut check_row = SettingsRow::new("Buscar actualizaciones").description(last).control(check_ctl);
        if let Some(r) = &p.result {
            check_row = check_row.below(fade_in(
                div().pt(t.space_1).text_size(t.text_sm).text_color(t.text_secondary).child(r.clone()),
                replay_id("upd-result", p.last_check_ms as usize),
                t,
            ));
        }
        if let Some(e) = &p.last_error {
            check_row = check_row.below(fade_in(red(format!("Último error: {e}")), replay_id("upd-error", e.len()), t));
        }
        // The version itself is the «Versión» row of «Acerca de Folio», just above.
        col = col.child(
            div().w_full().child(
                SettingsGroup::new()
                    .row(channel_row)
                    .row(
                        SettingsRow::new("Buscar actualizaciones automáticamente")
                            .description("Cada pocas horas mientras Folio está abierto. Si hay una versión nueva, se descarga sola; instalarla lo decides tú.")
                            .control(auto),
                    )
                    .row(check_row),
            ),
        );

        // -- the new version --
        if let Some(section) = self.release_section(&p, t, cx) {
            col = col.child(slide_in(div().w_full().child(section), replay_id("upd-stage", p.stage.key()), t, Edge::Top, px(6.), t.motion_base));
        }
        SettingsSection::new("Actualizaciones").child(col).into_any_element()
    }

    /// The card of the release found, downloading, ready or being installed.
    fn release_section(&self, p: &UpdatePane, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rel = match &p.stage {
            Stage::Nothing => return None,
            Stage::Offered(r) | Stage::Downloading { rel: r, .. } | Stage::Ready { rel: r, .. } | Stage::Applying { rel: r, .. } => r.clone(),
        };
        let small = |s: String| div().text_size(t.text_xs).text_color(t.text_muted).child(s);
        let mut head = format!("Folio {} · {}", rel.version, updates::release_date(&rel.date));
        if rel.side_install {
            head = format!("{} {} · {}", rel.other_app(), rel.version, updates::release_date(&rel.date));
        }
        let mut card = div().flex().flex_col().gap(t.space_3).w_full();
        card = card.child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(head));
        if rel.side_install {
            card = card.child(div().text_size(t.text_sm).text_color(t.text_muted).child(format!(
                "Se instala aparte, como «{}», con sus propias libretas. Esta copia de Folio no cambia.",
                rel.other_app()
            )));
        }
        // Notes: scroll inside their own box when long. A column whose child keeps its height, so it
        // can overflow and scroll (see the GPUI notes in CLAUDE.md).
        let lines = updates::note_lines(&rel.notes);
        if lines.is_empty() {
            card = card.child(small("Esta versión no trae notas.".into()));
        } else {
            let mut body = div().flex_none().flex().flex_col().gap(t.space_1).w_full();
            for (heading, text) in lines {
                body = body.child(if text.is_empty() {
                    div().h(t.space_1)
                } else if heading {
                    div().pt(t.space_1).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(text)
                } else {
                    div().text_size(t.text_sm).text_color(t.text).child(text)
                });
            }
            card = card.child(
                div()
                    .id("set-upd-notes")
                    .w_full()
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .p(t.space_3)
                    .rounded(t.radius_md)
                    .bg(t.surface_sunken)
                    .border_1()
                    .border_color(t.border_subtle)
                    .child(body),
            );
        }
        if let Some(why) = &p.install_problem {
            card = card.child(Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(why.clone()));
        }

        // -- action --
        let progress = |id: &'static str, frac: f32, label: String| {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(t.space_1)
                .child(ProgressBar::new(frac).animated(id))
                .child(div().text_size(t.text_xs).text_color(t.text_muted).child(label))
        };
        let action: AnyElement = match &p.stage {
            Stage::Nothing => return None,
            Stage::Offered(_) => {
                let label = if rel.side_install { format!("Descargar {}", rel.other_app()) } else { "Descargar".into() };
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .child(Button::new("set-upd-download", label).primary().icon(IconName::Download).disabled(p.blocker.is_some() || p.install_problem.is_some()).on_click(Self::emit_update(cx, UpdateAction::Download)))
                    .child(small("Se comprueba la firma y el tamaño antes de guardarla.".into()))
                    .into_any_element()
            }
            Stage::Downloading { done, total, running: true, .. } => div()
                .flex()
                .items_center()
                .gap(t.space_3)
                .child(div().flex_1().child(progress("set-upd-dl", updates::percent(*done, *total) as f32 / 100., format!("Descargando… {}", updates::bytes_progress(*done, *total)))))
                .child(Button::new("set-upd-cancel", "Cancelar").sm().on_click(Self::emit_update(cx, UpdateAction::Cancel)))
                .into_any_element(),
            Stage::Downloading { done, total, running: false, .. } => div()
                .flex()
                .items_center()
                .gap(t.space_3)
                .child(div().flex_1().child(progress("set-upd-dl", updates::percent(*done, *total) as f32 / 100., "Descarga interrumpida. Se puede reanudar donde se quedó.".into())))
                .child(Button::new("set-upd-resume", "Reanudar").sm().primary().icon(IconName::Download).disabled(p.blocker.is_some()).on_click(Self::emit_update(cx, UpdateAction::Resume)))
                .into_any_element(),
            Stage::Ready { needs_backup, .. } => {
                let label = if rel.side_install { format!("Instalar {}", rel.other_app()) } else { "Reiniciar para actualizar".into() };
                let blocked = p.busy_reason.is_some() || p.install_problem.is_some() || p.blocker.is_some();
                let mut c = div().flex().flex_col().gap(t.space_2);
                if *needs_backup {
                    c = c.child(div().text_size(t.text_sm).text_color(t.text_secondary).child(
                        "Esta versión guarda las libretas en un formato nuevo: antes de instalarla se hará una copia de seguridad de cada libreta, en la carpeta de las copias. Si alguna falla, no se instala nada.",
                    ));
                } else if !rel.side_install {
                    c = c.child(small("Folio se cerrará y se abrirá solo con la versión nueva. Lo que no se haya guardado se guarda antes.".into()));
                }
                if let Some(why) = p.busy_reason {
                    c = c.child(fade_in(div().text_size(t.text_sm).text_color(t.warning).child(format!("Espera: {why}.")), replay_id("upd-busy", why.len()), t));
                }
                c.child(
                    div().child(
                        Button::new("set-upd-apply", label)
                            .primary()
                            .icon(IconName::Rocket)
                            .disabled(blocked)
                            .on_click(Self::emit_update(cx, UpdateAction::Apply)),
                    ),
                )
                .into_any_element()
            }
            Stage::Applying { step, .. } => {
                let (label, frac) = updates::apply_label(*step);
                let backing_up = matches!(step, Some(folio_update::ApplyStep::BackingUp { .. }));
                let mut row = div().flex().items_center().gap(t.space_3).child(div().flex_1().child(progress("set-upd-apply-p", frac, label)));
                if backing_up {
                    row = row.child(Button::new("set-upd-apply-cancel", "Cancelar").sm().on_click(Self::emit_update(cx, UpdateAction::Cancel)));
                }
                row.into_any_element()
            }
        };
        card = card.child(fade_in(div().w_full().child(action), replay_id("upd-action", p.stage.key()), t));
        let title = match &p.stage {
            Stage::Ready { .. } => "Lista para instalar",
            Stage::Applying { .. } => "Instalando",
            Stage::Downloading { .. } => "Descargando",
            _ => "Versión nueva",
        };
        Some(SettingsSection::new(title).child(SettingsGroup::new().row(div().px(t.space_4).py(t.space_3_5).child(card))).into_any_element())
    }
}

// ------------------------------------------------------------------ status bar

impl FolioApp {
    /// Quiet when up to date: downloading (with %), ready (opens Ajustes › Actualizaciones), installing,
    /// or an error.
    pub(crate) fn update_status_items(&self, t: &Tokens, cx: &Context<Self>) -> Vec<AnyElement> {
        let Some(kind) = self.update_status(cx) else { return Vec::new() };
        let open = cx.listener(|this, _, _, cx| this.open_update_settings(cx));
        let (item, key) = match kind {
            StatusKind::Downloading(pct) => (StatusItem::new(format!("Descargando actualización {pct} %")).icon(IconName::LoaderCircle).spin(true), 0),
            StatusKind::Ready => (StatusItem::new("Actualización lista").icon(IconName::Rocket).color(t.accent_text), 1),
            StatusKind::Applying => (StatusItem::new("Actualizando…").icon(IconName::LoaderCircle).spin(true), 2),
            StatusKind::Error => (StatusItem::new("Actualizaciones").icon(IconName::CircleAlert).color(t.warning), 3),
        };
        vec![fade_in(div().child(item.on_click(open)), replay_id("upd-status", key), t).into_any_element()]
    }
}
