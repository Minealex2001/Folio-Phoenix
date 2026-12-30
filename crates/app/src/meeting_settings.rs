//! The "Reuniones" section of Ajustes: what exists today is saved (audio retention, language, the floating
//! window); what needs the audio engine (devices, models, disk use) is listed with an honest "not installed yet".

use folio_ui::forms::{Segmented, SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::prelude::*;
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use crate::engine::{EngineStatus, MeetingEngine, NoEngine};
use crate::meeting_prefs::{self, Retention};
use crate::settings_view::SettingsView;

/// Whisper models of the old app (name, size in MB, label). Shown so the choice is visible; they can only
/// be downloaded once the engine exists.
pub const MODELS: [(&str, u32, &str); 5] = [
    ("Whisper Tiny", 75, "tiny"),
    ("Whisper Base", 78, "base"),
    ("Whisper Small", 252, "small"),
    ("Whisper Medium", 785, "medium"),
    ("Whisper Large v3 Turbo", 834, "large"),
];

/// The model the recording in progress (or being processed) uses: it cannot be deleted meanwhile.
static RECORDING_MODEL: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// The model whose "Borrar" is waiting for a confirmation (its id).
static CONFIRM_DELETE: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);
/// «Descargar o borrar modelos» is unfolded (once a model is on disk, the full list hides behind it).
static ALL_MODELS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tell Settings which model a recording is using now (`None` when nothing records).
pub fn set_recording_model(name: Option<String>) {
    *RECORDING_MODEL.lock().unwrap() = name;
}

/// How a model reads in the list: "en uso" only once it is on disk; a model chosen but not downloaded
/// is "elegido" and waiting for its download.
pub fn model_label(name: &str, chosen: &str, on_disk: bool) -> String {
    match (name == chosen, on_disk) {
        (true, true) => format!(" · {}", folio_i18n::tr!("meet-settings-in-use")),
        (true, false) => format!(" · {}", folio_i18n::tr!("meet-settings-chosen")),
        _ => String::new(),
    }
}

/// A callback that edits the saved preferences and repaints.
fn edit<T: 'static>(cx: &Context<SettingsView>, f: impl Fn(&mut meeting_prefs::MeetingPrefs, T) + 'static) -> impl Fn(T, &mut gpui::Window, &mut gpui::App) + 'static {
    let me = cx.entity();
    move |v, _, app| {
        meeting_prefs::update(app, |p| f(p, v));
        me.update(app, |_, cx| cx.notify());
    }
}

/// A click that edits the saved preferences and repaints.
fn edit_click(cx: &Context<SettingsView>, f: impl Fn(&mut meeting_prefs::MeetingPrefs) + 'static) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    let me = cx.entity();
    move |_, _, app| {
        meeting_prefs::update(app, |p| f(p));
        me.update(app, |_, cx| cx.notify());
    }
}

/// The device dropdown that is open in Ajustes › Reuniones › Grabación (one at a time).
pub(crate) struct DeviceMenu {
    presence: folio_ui::motion::Presence,
    pos: gpui::Point<gpui::Pixels>,
    /// Which one: the trigger's id (`mt-mic` / `mt-sys` / `mt-model`).
    of: &'static str,
    /// Where each trigger was drawn (microphone, system, model), so the list opens right under it.
    at: std::rc::Rc<std::cell::Cell<[gpui::Bounds<gpui::Pixels>; 3]>>,
}

impl Default for DeviceMenu {
    fn default() -> Self {
        Self { presence: folio_ui::motion::Presence::new(false), pos: gpui::point(px(0.), px(0.)), of: "", at: Default::default() }
    }
}

/// The choices of a device dropdown: the system default first (stored as ""), then each device.
fn device_options(list: &[String]) -> Vec<(String, String)> {
    let mut options = vec![(String::new(), folio_i18n::tr!("meet-settings-default-device", name = list[0].as_str()))];
    options.extend(list.iter().map(|d| (d.clone(), d.clone())));
    options
}

fn close_device_menu(this: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let hold = folio_ui::tokens(cx).motion_base;
    this.dev_menu.presence.set(false, hold, cx);
}

/// A dropdown: the chosen device in a button; a click opens the list under it.
fn device_list(t: &folio_ui::Tokens, menu: &DeviceMenu, id: &'static str, cur: &str, list: &[String], installed: bool, cx: &Context<SettingsView>, set: fn(&mut meeting_prefs::MeetingPrefs, String)) -> AnyElement {
    if list.is_empty() {
        let text = if installed { crate::wording::no_devices() } else { folio_i18n::tr!("meet-settings-no-engine-short") };
        return div().text_size(t.text_sm).text_color(t.text_faint).child(text).into_any_element();
    }
    let chosen = if list.iter().any(|d| d == cur) { cur.to_string() } else { String::new() };
    let (slot, icon) = if id == "mt-mic" { (0, IconName::Mic) } else { (1, IconName::Volume2) };
    dropdown(t, menu, id, slot, icon, device_options(list), &chosen, cx, set)
}

/// A dropdown over `options` (value, label): the chosen one in a button; a click opens the list under it.
/// `slot` is where `DeviceMenu::at` keeps this trigger's place.
#[allow(clippy::too_many_arguments)]
fn dropdown(t: &folio_ui::Tokens, menu: &DeviceMenu, id: &'static str, slot: usize, icon: IconName, options: Vec<(String, String)>, chosen: &str, cx: &Context<SettingsView>, set: fn(&mut meeting_prefs::MeetingPrefs, String)) -> AnyElement {
    let chosen = chosen.to_string();
    let label = options.iter().find(|(v, _)| *v == chosen).map_or_else(|| folio_i18n::tr!("meet-settings-choose"), |(_, l)| l.clone());
    let open = menu.presence.is_open() && menu.of == id;
    let at = menu.at.clone();
    // records where the button is drawn (the list opens under it)
    let spot = gpui::canvas(move |b, _, _| {
        let mut all = at.get();
        all[slot] = b;
        at.set(all);
    }, |_, _, _, _| {})
    .absolute()
    .size_full();
    let trigger = folio_ui::tap(SharedString::from(id))
        .flex()
        .flex_none()
        .items_center()
        .gap(t.space_1_5)
        .w(px(320.))
        .h(px(30.))
        .px(t.space_2)
        .rounded(t.radius_md)
        .border_1()
        .border_color(if open { t.accent_border } else { t.border })
        .bg(if open { t.surface_hover } else { t.bg_content })
        .cursor_pointer()
        .hover(|s| s.bg(t.surface_hover))
        .text_size(t.text_sm)
        .text_color(t.text)
        .relative()
        .child(spot)
        .child(Icon::new(icon).size(t.icon_xs).color(t.text_faint))
        .child(div().flex_1().min_w_0().truncate().child(SharedString::from(label)))
        .child(Icon::new(if open { IconName::ChevronUp } else { IconName::ChevronDown }).size(t.icon_xs).color(t.text_faint))
        .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
            let hold = folio_ui::tokens(cx).motion_base;
            if this.dev_menu.presence.is_open() && this.dev_menu.of == id {
                this.dev_menu.presence.set(false, hold, cx);
                return;
            }
            let b = this.dev_menu.at.get()[slot];
            this.dev_menu.pos = gpui::point(b.origin.x, b.origin.y + b.size.height + px(4.));
            this.dev_menu.of = id;
            this.dev_menu.presence.set(true, hold, cx);
        }));
    let popup = (menu.of == id).then(|| {
        let rows = options.into_iter().enumerate().map(|(i, (value, label))| {
            let on = value == chosen;
            folio_ui::tap(SharedString::from(format!("{id}-{i}")))
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space_2)
                .px(t.space_2)
                .min_h(t.tree_row)
                .rounded(t.radius_sm)
                .cursor_pointer()
                .text_size(t.text_sm)
                .text_color(if on { t.text_strong } else { t.text })
                .when(on, |d| d.bg(t.accent_soft))
                .when(!on, |d| d.hover(|s| s.bg(t.surface_raised_hover)))
                .child(div().flex_1().min_w_0().truncate().child(SharedString::from(label)))
                .children(on.then(|| Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let v = value.clone();
                    meeting_prefs::update(cx, |p| set(p, v));
                    close_device_menu(this, cx);
                    cx.notify();
                }))
        });
        let list = div().id(SharedString::from(format!("{id}-list"))).flex().flex_col().max_h(px(320.)).overflow_y_scroll().children(rows);
        // (a press inside never takes the focus away from what had it)
        let card = div().capture_any_mouse_down(|_, w, _| w.prevent_default()).child(folio_ui::overlays::Popover::new().width(px(320.)).padding(t.space_1).child(list));
        let me = cx.entity();
        folio_ui::overlays::floating_presence(menu.pos, card, &menu.presence, move |_, cx| me.update(cx, |this, cx| close_device_menu(this, cx)), cx)
    });
    div().child(trigger).children(popup.flatten()).into_any_element()
}

/// The sub-pages of Ajustes › Reuniones, listed under it in the sidebar (same pattern as `quill::SettingsPage`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MeetingsPage {
    /// Devices and language, floating window, shortcuts.
    #[default]
    Recording,
    /// Whisper models and where they come from.
    Transcription,
    /// Speaker separation and known voices.
    Speakers,
    /// From the calendar, call detection.
    Calendar,
    /// What happens to the audio.
    Storage,
}

impl MeetingsPage {
    pub fn offered() -> &'static [MeetingsPage] {
        &[MeetingsPage::Recording, MeetingsPage::Transcription, MeetingsPage::Speakers, MeetingsPage::Calendar, MeetingsPage::Storage]
    }
    pub fn label(self) -> &'static str {
        match self {
            MeetingsPage::Recording => folio_i18n::tr_static!("meet-settings-page-recording"),
            MeetingsPage::Transcription => folio_i18n::tr_static!("meet-settings-page-transcription"),
            MeetingsPage::Speakers => folio_i18n::tr_static!("meet-settings-page-speakers"),
            MeetingsPage::Calendar => folio_i18n::tr_static!("meet-settings-page-calendar"),
            MeetingsPage::Storage => folio_i18n::tr_static!("meet-settings-page-storage"),
        }
    }
    /// Extra words for the Ajustes search.
    pub fn keywords(self) -> &'static str {
        match self {
            MeetingsPage::Recording => "dispositivos microfono salida del sistema idioma ventana flotante pildora atajos marcador teclado devices microphone system output language floating window pill shortcuts marker keyboard",
            MeetingsPage::Transcription => "modelo transcripcion whisper tinyasr texto en vivo live text descargar origen hugging face replica importar fichero motor model transcription download source mirror import file engine",
            MeetingsPage::Speakers => "hablantes separar voces conocidas diarizacion nombres speakers separate voices known diarization names",
            MeetingsPage::Calendar => "calendario eventos avisar grabar sin preguntar deteccion llamadas teams zoom meet nota preparada calendar events notify record without asking call detection prepared note",
            MeetingsPage::Storage => "almacenamiento audio conservar borrar retencion disco storage audio keep delete retention disk",
        }
    }
}

#[derive(Clone, Copy, Default)]
struct MeetingsPageGlobal(MeetingsPage);
impl gpui::Global for MeetingsPageGlobal {}

/// The current sub-page of Ajustes › Reuniones.
pub fn settings_page(cx: &gpui::App) -> MeetingsPage {
    cx.try_global::<MeetingsPageGlobal>().map(|g| g.0).unwrap_or_default()
}

/// Remember the sub-page (the settings view redraws itself).
pub fn set_settings_page(page: MeetingsPage, cx: &mut gpui::App) {
    cx.set_global(MeetingsPageGlobal(page));
}

pub fn pane(t: &folio_ui::Tokens, status: &EngineStatus, menu: &DeviceMenu, cx: &mut Context<SettingsView>) -> AnyElement {
    let p = meeting_prefs::get(cx);
    let installed = status.installed;
    let mut col = div().flex().flex_col().gap(t.space_6);
    let page = settings_page(cx);
    if page == MeetingsPage::Recording {
        col = col.child(
            div().text_color(t.text_muted).text_size(t.text_sm).child(folio_i18n::tr!("meet-settings-intro")),
        );
    }

    if page == MeetingsPage::Calendar {
        col = col.child(from_calendar(t, &p, cx));
        col = col.child(call_detection(t, &p, cx));
    }

    // Model
    if page == MeetingsPage::Transcription {
    let mut models = SettingsGroup::new().row(
        SettingsRow::new(folio_i18n::tr!("meet-settings-auto-model"))
            .description(folio_i18n::tr!("meet-settings-auto-model-desc"))
            .control(Switch::new("mt-auto", p.auto_model).on_change(edit(cx, |p, v: bool| p.auto_model = v))),
    );
    models = models.row(
        SettingsRow::new(if installed { folio_i18n::tr!("meet-settings-engine") } else { folio_i18n::tr!("meet-settings-engine-missing") })
            .description(status.hardware.clone().unwrap_or_else(|| folio_i18n::tr!("meet-settings-engine-missing-desc", exe = crate::engine_worker::EXE))),
    );
    if installed && !crate::engine::fake_enabled() {
        // the real models: size, state, download / pause / delete, and the one in use
        let in_use = status.model.as_ref().map(|m| m.name.clone()).unwrap_or_default();
        let recording = RECORDING_MODEL.lock().unwrap().clone();
        let confirming = *CONFIRM_DELETE.lock().unwrap();
        // once a model is on disk: a dropdown of those, and the full list folded under «Descargar o borrar modelos»
        let on_disk: Vec<_> = folio_meeting::models::CATALOG.iter().filter(|s| crate::meeting_models::state(s) == crate::meeting_models::ModelState::Ready).collect();
        let picker = !on_disk.is_empty();
        let unfolded = !picker || ALL_MODELS.load(std::sync::atomic::Ordering::Relaxed);
        let mut live_row = None;
        // the text while somebody talks, when the model in use is not light enough for it
        let lang = Some(p.language.as_str()).filter(|l| *l != "auto");
        if let Some(live) = folio_meeting::models::CATALOG.iter().find(|s| s.name == in_use).and_then(|m| crate::meeting_models::live(m, lang)) {
            let ready = crate::meeting_models::state(live) == crate::meeting_models::ModelState::Ready;
            let ctl = if ready { Chip::new(folio_i18n::tr!("meet-settings-in-use-chip")).into_any_element() } else { div().w(gpui::px(300.)).child(crate::meetings_glue::model_download_row(t, live, None, cx)).into_any_element() };
            live_row = Some(SettingsRow::new(folio_i18n::tr!("meet-settings-live-text")).description(SharedString::from(folio_i18n::tr!("meet-settings-live-text-desc", model = live.name))).control(ctl));
        }
        if picker {
            let chosen = on_disk.iter().find(|s| s.name == in_use).map_or(p.model.as_str(), |s| s.id);
            let ctl = if p.auto_model {
                let missing = if on_disk.iter().any(|s| s.name == in_use) { String::new() } else { format!(" ({})", folio_i18n::tr!("meet-settings-missing-suffix")) };
                div().text_size(t.text_sm).text_color(t.text_muted).child(SharedString::from(if in_use.is_empty() { folio_i18n::tr!("meet-lang-auto") } else { folio_i18n::tr!("meet-settings-auto-in-use", model = in_use.as_str(), missing = missing.as_str()) })).into_any_element()
            } else {
                let options = on_disk.iter().map(|s| (s.id.to_string(), format!("{} · {}", s.name, s.label_text()))).collect();
                dropdown(t, menu, "mt-model", 2, IconName::Brain, options, chosen, cx, |p, v| p.model = v)
            };
            let me = cx.entity();
            models = models
                .row(crate::cloud::prefs_sync::only_here(SettingsRow::new(folio_i18n::tr!("meet-settings-model")).description(folio_i18n::tr!("meet-settings-model-desc")).control(ctl), cx));
            if let Some(row) = live_row.take() {
                models = models.row(row);
            }
            models = models
                .row(
                    SettingsRow::new(folio_i18n::tr!("meet-settings-manage-models")).description(folio_i18n::tr!("meet-settings-manage-models-desc")).control(
                        Button::new("mt-all-models", if unfolded { folio_i18n::tr!("meet-settings-hide") } else { folio_i18n::tr!("meet-settings-show") }).ghost().sm().icon(if unfolded { IconName::ChevronUp } else { IconName::ChevronDown }).on_click(move |_, _, app| {
                            ALL_MODELS.fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
                            me.update(app, |_, cx| cx.notify());
                        }),
                    ),
                );
        }
        if let Some(row) = live_row {
            models = models.row(row);
        }
        for spec in folio_meeting::models::CATALOG.iter().filter(|_| unfolded) {
            let st = crate::meeting_models::state(spec);
            let ready = st == crate::meeting_models::ModelState::Ready;
            // chosen (by hand or automatically) is not the same as in use: that needs the file on disk
            let chosen = spec.name == in_use;
            let mut ctl = div().flex().items_center().gap(t.space_2);
            if ready {
                // (choosing among the ones on disk is the dropdown's job)
                if chosen {
                    ctl = ctl.child(Chip::new(folio_i18n::tr!("meet-settings-in-use-chip")));
                }
                let me = cx.entity();
                if recording.as_deref() == Some(spec.name) {
                    ctl = ctl
                        .child(div().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr!("meet-settings-recording-with-it")))
                        .child(Button::new(SharedString::from(format!("mt-del-{}", spec.id)), folio_i18n::tr!("common-delete")).ghost().sm().icon(IconName::Trash2).disabled(true));
                } else if confirming == Some(spec.id) {
                    let (me2, id) = (me.clone(), spec.id);
                    ctl = ctl
                        .child(div().text_size(t.text_xs).text_color(t.danger_text).child(SharedString::from(folio_i18n::tr!("meet-settings-confirm-delete", size = crate::meeting_models::size_label(spec.bytes)))))
                        .child(Button::new(SharedString::from(format!("mt-delno-{id}")), folio_i18n::tr!("common-cancel")).ghost().sm().on_click(move |_, _, app| {
                            *CONFIRM_DELETE.lock().unwrap() = None;
                            me2.update(app, |_, cx| cx.notify());
                        }))
                        .child(Button::new(SharedString::from(format!("mt-delyes-{id}")), folio_i18n::tr!("common-delete")).danger().sm().icon(IconName::Trash2).on_click(move |_, _, app| {
                            *CONFIRM_DELETE.lock().unwrap() = None;
                            if RECORDING_MODEL.lock().unwrap().as_deref() != Some(spec.name)
                                && let Err(e) = crate::meeting_models::delete(spec)
                            {
                                crate::diag::warn("meetings: could not delete the model", &[("model", crate::diag::text(spec.name)), ("error", crate::diag::err(&e))]);
                            } else {
                                crate::diag::info("meetings: model deleted", &[("model", crate::diag::text(spec.name)), ("bytes", spec.bytes.into())]);
                            }
                            me.update(app, |_, cx| cx.notify());
                        }));
                } else {
                    let id = spec.id;
                    ctl = ctl.child(Button::new(SharedString::from(format!("mt-del-{id}")), folio_i18n::tr!("common-delete")).ghost().sm().icon(IconName::Trash2).on_click(move |_, _, app| {
                        *CONFIRM_DELETE.lock().unwrap() = Some(id);
                        me.update(app, |_, cx| cx.notify());
                    }));
                }
            } else {
                if !chosen && !p.auto_model {
                    let id = spec.id;
                    ctl = ctl.child(Button::new(SharedString::from(format!("mt-use-{id}")), folio_i18n::tr!("meet-settings-pick")).ghost().sm().on_click(edit_click(cx, move |p| p.model = id.to_string())));
                }
                ctl = ctl.child(div().w(gpui::px(300.)).child(crate::meetings_glue::model_download_row(t, spec, None, cx)));
            }
            let title = format!("{}{}", spec.name, model_label(spec.name, &in_use, ready));
            models = models.row(SettingsRow::new(SharedString::from(title)).description(SharedString::from(format!("{} · {}{}{}", spec.label_text(), crate::meeting_models::size_label(spec.bytes), if chosen && !ready { format!(" · {}", folio_i18n::tr!("meet-settings-pending-download")) } else { String::new() }, model_license_note(spec)))).control(ctl));
        }
        if crate::meeting_models::downloading() {
            // repaint the progress while a download runs
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(web_time::Duration::from_millis(400)).await;
                this.update(cx, |_, cx| cx.notify()).ok();
            })
            .detach();
        }
        if let Some(d) = crate::meeting_models::dir() {
            models = models.row(SettingsRow::new(folio_i18n::tr!("meet-settings-where-saved")).description(SharedString::from(folio_i18n::tr!("meet-settings-where-saved-desc", dir = d.display().to_string()))));
        }
    } else {
        let list = MODELS.iter().map(|(n, mb, l)| format!("{} ({}, {mb} MB)", n.trim_start_matches("Whisper "), folio_i18n::tr(&format!("meet-settings-model-{l}")))).collect::<Vec<_>>().join(" · ");
        models = models.row(SettingsRow::new(folio_i18n::tr!("meet-settings-models-row")).description(list).control(div().text_size(t.text_xs).text_color(t.text_faint).child(if installed { folio_i18n::tr!("meet-settings-available") } else { folio_i18n::tr!("meet-settings-unavailable") })));
    }
    col = col.child(SettingsSection::new(folio_i18n::tr!("meet-settings-section-model")).child(models));
    // Hugging Face or the organisation's mirror, and «Importar desde un fichero» (shared with Quill)
    if crate::meeting_models::dir().is_some() {
        col = col.child(crate::model_source_ui::section(cx));
    }
    }

    // Speakers: the switch, and while it is on, the download of what is missing (same rows as Whisper's)
    if page == MeetingsPage::Speakers && installed && !crate::engine::fake_enabled() {
        use folio_meeting::models::SPEAKER_MODELS;
        let missing: Vec<&'static folio_meeting::models::ModelSpec> = SPEAKER_MODELS.iter().filter(|m| crate::meeting_models::state(m) != crate::meeting_models::ModelState::Ready).collect();
        let size = crate::meeting_models::size_label(SPEAKER_MODELS.iter().map(|m| m.bytes).sum());
        let desc = match (p.speakers, missing.is_empty()) {
            (false, _) => folio_i18n::tr!("meet-settings-speakers-off"),
            (true, true) => folio_i18n::tr!("meet-settings-speakers-on"),
            (true, false) => folio_i18n::tr!("meet-settings-speakers-missing", size = size.as_str()),
        };
        let me = cx.entity();
        let mut g = SettingsGroup::new().row(SettingsRow::new(folio_i18n::tr!("meet-settings-split-speakers")).description(SharedString::from(desc)).control(Switch::new("mt-speakers", p.speakers).on_change(move |v: bool, _, app| {
            meeting_prefs::update(app, |p| p.speakers = v);
            if v {
                crate::meeting_models::download_all(&SPEAKER_MODELS);
            }
            me.update(app, |_, cx| cx.notify());
        })));
        if p.speakers {
            for m in missing {
                g = g.row(SettingsRow::new(m.name_text()).description(SharedString::from(format!("{} · {}{}", m.label_text(), crate::meeting_models::size_label(m.bytes), model_license_note(m)))).control(div().w(px(300.)).child(crate::meetings_glue::model_download_row(t, m, None, cx))));
            }
        }
        g = g.row(SettingsRow::new(folio_i18n::tr!("meet-settings-licenses")).description(SharedString::from(SPEAKER_MODELS.iter().map(|m| format!("{}{}", m.name_text(), model_license_note(m))).collect::<Vec<_>>().join(" · "))));
        // (the models section above already repaints while a download runs)
        col = col.child(SettingsSection::new(folio_i18n::tr!("meet-settings-section-voices")).child(g));
    }
    // «Voces conocidas» (under «Hablantes»; with the simulated engine too, which separates speakers)
    if page == MeetingsPage::Speakers {
        col = col.child(crate::voices_settings::section(cx));
    }

    // Devices and language
    let lang_list = crate::meetings_glue::sheet_langs();
    let lang_ix = lang_list.iter().position(|(k, _)| *k == p.language).unwrap_or(0);
    let langs = folio_ui::Dropdown::new("mt-lang", lang_list.iter().map(|(_, l)| SharedString::from(l.clone())).collect(), lang_ix).icon(IconName::Languages).width(px(220.)).on_select({
        let f = edit(cx, move |p, ix: usize| p.language = lang_list[ix].0.to_string());
        move |ix, w, app| f(ix, w, app)
    });
    if page == MeetingsPage::Recording {
    col = col.child(
        SettingsSection::new(folio_i18n::tr!("meet-settings-section-devices")).child(
            SettingsGroup::new()
                .row(crate::cloud::prefs_sync::only_here(SettingsRow::new(folio_i18n::tr!("meet-settings-mic")).description(folio_i18n::tr!("meet-settings-mic-desc")).control(
                    device_list(t, menu, "mt-mic", &p.mic, &status.mic_devices, installed, cx, |p, v| p.mic = v),
                ), cx))
                .row(crate::cloud::prefs_sync::only_here(SettingsRow::new(folio_i18n::tr!("meet-settings-system")).description(folio_i18n::tr!("meet-settings-system-desc")).control(
                    device_list(t, menu, "mt-sys", &p.system, &status.system_devices, installed, cx, |p, v| p.system = v),
                ), cx))
                .row(SettingsRow::new(folio_i18n::tr!("meet-settings-language")).description(folio_i18n::tr!("meet-settings-language-desc")).control(langs)),
        ),
    );

    }

    // Storage
    if page == MeetingsPage::Storage {
    let ret_ix = Retention::ALL.iter().position(|r| *r == p.retention).unwrap_or(0);
    let retention = Segmented::new("mt-ret", Retention::ALL.iter().map(|r| (SharedString::from(r.label()), None)).collect(), ret_ix).on_select({
        let f = edit(cx, |p, ix: usize| p.retention = Retention::ALL[ix]);
        move |ix, w, app| f(ix, w, app)
    });
    col = col.child(
        SettingsSection::new(folio_i18n::tr!("meet-settings-section-audio")).child(
            SettingsGroup::new()
                .row(SettingsRow::new(folio_i18n::tr!("meet-settings-keep-audio")).description(p.retention.explain()).control(retention))
                .row(SettingsRow::new(folio_i18n::tr!("meet-settings-when-deleted")).description(folio_i18n::tr!("meet-settings-when-deleted-desc")))
                .row(
                    SettingsRow::new(folio_i18n::tr!("meet-settings-upload"))
                        .badge(crate::notebook_prefs::chip())
                        .description(folio_i18n::tr!("meet-settings-upload-desc"))
                        .control(Switch::new("mt-upload", p.upload_audio).on_change(edit(cx, |p, v: bool| p.upload_audio = v))),
                ),
        ),
    );

    }

    // Shortcuts and the floating window: a phone has neither.
    if page == MeetingsPage::Recording && t.phone.is_none() {
    col = col.child(
        SettingsSection::new(folio_i18n::tr!("meet-settings-section-shortcuts")).child(
            SettingsGroup::new()
                .row(
                    SettingsRow::new(folio_i18n::tr!("meet-settings-add-marker"))
                        .description(folio_i18n::tr!("meet-settings-add-marker-desc"))
                        .control(div().flex().gap(t.space_1).children(crate::keymap::caps(&crate::keymap::keys_of("meeting-mark")).into_iter().map(Kbd::new))),
                ),
        ),
    );

    // Floating window
    col = col.child(
        SettingsSection::new(folio_i18n::tr!("meet-settings-section-popup")).child(
            SettingsGroup::new()
                .row(
                    SettingsRow::new(folio_i18n::tr!("meet-settings-popup-blur"))
                        .description(folio_i18n::tr!("meet-settings-popup-blur-desc"))
                        .control(Switch::new("mt-blur", p.popup_on_blur).on_change(edit(cx, |p, v: bool| p.popup_on_blur = v))),
                )
                .row(
                    SettingsRow::new(folio_i18n::tr!("meet-settings-popup-collapsed"))
                        .description(folio_i18n::tr!("meet-settings-popup-collapsed-desc"))
                        .control(Switch::new("mt-collapsed", p.popup_collapsed).on_change(edit(cx, |p, v: bool| p.popup_collapsed = v))),
                )
                .row(
                    SettingsRow::new(folio_i18n::tr!("meet-settings-popup-top"))
                        .description(folio_i18n::tr!("meet-settings-popup-top-desc"))
                        .control(Switch::new("mt-top", p.popup_on_top).on_change(edit(cx, |p, v: bool| p.popup_on_top = v))),
                ),
        ),
    );
    }
    col = col.child(div().flex().items_center().gap(t.space_2).text_size(t.text_sm).text_color(t.text_muted).child(Icon::new(IconName::ShieldCheck).size(t.icon_sm).color(t.text_faint)).child(folio_i18n::tr!("meet-settings-local")));
    col.into_any_element()
}

/// «Desde el calendario»: what Folio does when an event with a meeting link comes (`cal_meet.rs`).
fn from_calendar(t: &folio_ui::Tokens, p: &meeting_prefs::MeetingPrefs, cx: &mut Context<SettingsView>) -> AnyElement {
    use crate::meeting_prefs::{PREP_MINS, WARN_MINS};
    let warn_label = |m: u32| if m == 0 { folio_i18n::tr!("meet-settings-at-start") } else { folio_i18n::tr!("meet-settings-minutes-before", n = m) };
    let warn_ix = WARN_MINS.iter().position(|m| *m == p.cal_warn_min).unwrap_or(0);
    let prep_ix = PREP_MINS.iter().position(|m| *m == p.cal_prep_min).unwrap_or(0);
    let mut warn = SettingsRow::new(folio_i18n::tr!("meet-settings-warn"))
        .description(folio_i18n::tr!("meet-settings-warn-desc"))
        .control(Switch::new("mc-warn", p.cal_warn).on_change(edit(cx, |p, v: bool| p.cal_warn = v)));
    if p.cal_warn {
        warn = warn.below(
            Segmented::new("mc-warn-min", WARN_MINS.iter().map(|m| (SharedString::from(warn_label(*m)), None)).collect(), warn_ix).on_select({
                let f = edit(cx, |p, ix: usize| p.cal_warn_min = WARN_MINS[ix]);
                move |ix, w, app| f(ix, w, app)
            }),
        );
    }
    let mut prep = SettingsRow::new(folio_i18n::tr!("meet-settings-prep"))
        .description(folio_i18n::tr!("meet-settings-prep-desc"))
        .control(Switch::new("mc-prep", p.cal_prep).on_change(edit(cx, |p, v: bool| p.cal_prep = v)));
    if p.cal_prep {
        prep = prep.below(
            Segmented::new("mc-prep-min", PREP_MINS.iter().map(|m| (SharedString::from(folio_i18n::tr!("meet-settings-minutes-before", n = *m)), None)).collect(), prep_ix).on_select({
                let f = edit(cx, |p, ix: usize| p.cal_prep_min = PREP_MINS[ix]);
                move |ix, w, app| f(ix, w, app)
            }),
        );
    }
    let end = SettingsRow::new(folio_i18n::tr!("meet-settings-end"))
        .description(if p.cal_end_ask {
            folio_i18n::tr!("meet-settings-end-ask")
        } else {
            folio_i18n::tr!("meet-settings-end-no-ask")
        })
        .control(Switch::new("mc-end", p.cal_end_ask).on_change(edit(cx, |p, v: bool| p.cal_end_ask = v)));
    let notes = SettingsRow::new(folio_i18n::tr!("meet-settings-notes-tab"))
        .description(folio_i18n::tr!("meet-settings-notes-tab-desc"))
        .control(
            Segmented::new("mc-notes-tab", vec![(SharedString::from(folio_i18n::tr!("meet-settings-notes-new")), None), (SharedString::from(folio_i18n::tr!("meet-settings-notes-current")), None)], if p.cal_notes_new_tab { 0 } else { 1 }).on_select({
                let f = edit(cx, |p, ix: usize| p.cal_notes_new_tab = ix == 0);
                move |ix, w, app| f(ix, w, app)
            }),
        );

    // «Grabar sin preguntar»: the calendars it applies to, a summary and the duty to tell the others
    let links = crate::cal_meet::links(cx);
    let marked: Vec<&crate::cal_meet::CalChoice> = links.calendars.iter().filter(|c| p.cal_auto_calendars.contains(&c.id)).collect();
    let chips = div().flex().flex_wrap().gap(t.space_2).children(links.calendars.iter().map(|c| {
        let on = p.cal_auto_calendars.contains(&c.id);
        let id = c.id.clone();
        let dot = crate::calendar_view::cal_color(t, &c.color);
        folio_ui::tap(SharedString::from(format!("mc-cal-{}", c.id)))
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .h(t.control_sm)
            .px(t.space_2_5)
            .rounded(t.radius_full)
            .border_1()
            .border_color(if on { t.accent_border } else { t.border })
            .bg(if on { t.accent_soft } else { t.surface })
            .text_size(t.text_sm)
            .text_color(if on { t.text_strong } else { t.text_muted })
            .when(!p.cal_auto, |d| d.opacity(0.5))
            .when(p.cal_auto, |d| d.cursor_pointer().hover(|s| s.bg(t.surface_hover)))
            .child(div().size(px(8.)).rounded(t.radius_full).bg(dot))
            .when(on, |d| d.child(Icon::new(IconName::Check).size(t.icon_xs).color(t.accent)))
            .child(SharedString::from(c.name.clone()))
            .when(p.cal_auto, |d| {
                d.on_click(edit_click(cx, move |p| {
                    if let Some(i) = p.cal_auto_calendars.iter().position(|x| *x == id) {
                        p.cal_auto_calendars.remove(i);
                    } else {
                        p.cal_auto_calendars.push(id.clone());
                    }
                }))
            })
    }));
    let names: Vec<String> = marked.iter().map(|c| c.name.clone()).collect();
    let summary = if !p.cal_auto {
        folio_i18n::tr!("meet-settings-auto-off")
    } else if names.is_empty() {
        folio_i18n::tr!("meet-settings-auto-none")
    } else {
        let list = match names.split_last() {
            Some((last, [])) => last.clone(),
            Some((last, rest)) => folio_i18n::tr!("meet-settings-and", rest = rest.join(", "), last = last.as_str()),
            None => String::new(),
        };
        folio_i18n::tr!("meet-settings-auto-list", list = list.as_str())
    };
    let warning = div()
        .flex()
        .items_start()
        .gap(t.space_2)
        .p(t.space_2_5)
        .rounded(t.radius_md)
        .border_1()
        .border_color(if p.cal_auto { t.warning_border } else { t.border })
        .bg(if p.cal_auto { t.warning_soft } else { t.surface_sunken })
        .text_size(t.text_sm)
        .text_color(if p.cal_auto { t.text } else { t.text_muted })
        .child(Icon::new(IconName::TriangleAlert).size(t.icon_sm).color(if p.cal_auto { t.warning } else { t.text_faint }))
        .child(folio_i18n::tr!("meet-settings-auto-warning"));
    let auto = SettingsRow::new(folio_i18n::tr!("meet-settings-auto"))
        .badge(crate::notebook_prefs::chip_with(Chip::new(folio_i18n::tr!("meet-settings-off-default"))))
        .description(folio_i18n::tr!("meet-settings-auto-desc"))
        .control(Switch::new("mc-auto", p.cal_auto).on_change(edit(cx, |p, v: bool| p.cal_auto = v)))
        .below(
            div()
                .flex()
                .flex_col()
                .gap(t.space_2_5)
                .child(if links.calendars.is_empty() {
                    div().text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr!("meet-settings-auto-open-notebook")).into_any_element()
                } else {
                    chips.into_any_element()
                })
                .child(div().text_size(t.text_sm).text_color(if p.cal_auto && !names.is_empty() { t.text_strong } else { t.text_muted }).child(SharedString::from(summary)))
                .child(warning),
        );
    SettingsSection::new(folio_i18n::tr!("meet-settings-section-calendar"))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(t.space_3)
                .child(div().text_size(t.text_sm).text_color(t.text_muted).child(folio_i18n::tr!("meet-settings-section-calendar-desc")))
                .child(SettingsGroup::new().row(warn).row(prep).row(end).row(notes).row(auto)),
        )
        .into_any_element()
}

/// «Detección de llamadas» (`call_detect.rs`): ask to record when a meeting app starts using the microphone.
fn call_detection(t: &folio_ui::Tokens, p: &meeting_prefs::MeetingPrefs, cx: &mut Context<SettingsView>) -> AnyElement {
    use crate::call_detect::{CallAvailability, Service};
    let unavailable = cx.try_global::<CallAvailability>().and_then(|a| a.0.clone());
    let mut row = SettingsRow::new(folio_i18n::tr!("meet-settings-detect"))
        .badge(Chip::new(folio_i18n::tr!("meet-settings-on-default")))
        .description(folio_i18n::tr!("meet-settings-detect-desc"))
        .control(Switch::new("mcd-on", p.call_detect).on_change(edit(cx, |p, v: bool| p.call_detect = v)));
    let mut below = div().flex().flex_col().gap(t.space_2_5);
    let mut has_below = false;
    if p.call_detect && unavailable.is_some() {
        has_below = true;
        below = below.child(
            div()
                .flex()
                .items_start()
                .gap(t.space_2)
                .p(t.space_2_5)
                .rounded(t.radius_md)
                .border_1()
                .border_color(t.warning_border)
                .bg(t.warning_soft)
                .text_size(t.text_sm)
                .text_color(t.text)
                .child(Icon::new(IconName::TriangleAlert).size(t.icon_sm).color(t.warning))
                .child(folio_i18n::tr!("meet-settings-detect-unavailable")),
        );
    }
    if !p.call_muted.is_empty() {
        has_below = true;
        let chips = div().flex().flex_wrap().gap(t.space_2).children(p.call_muted.iter().map(|id| {
            let name = Service::from_id(id).map(|s| s.name().to_string()).unwrap_or_else(|| id.clone());
            let rid = id.clone();
            div()
                .flex()
                .items_center()
                .gap(t.space_1)
                .h(t.control_sm)
                .pl(t.space_2_5)
                .pr(t.space_1)
                .rounded(t.radius_full)
                .border_1()
                .border_color(t.border)
                .bg(t.surface)
                .text_size(t.text_sm)
                .text_color(t.text)
                .child(SharedString::from(name.clone()))
                .child(
                    IconButton::new(SharedString::from(format!("mcd-unmute-{id}")), IconName::X)
                        .tooltip(SharedString::from(folio_i18n::tr!("meet-settings-ask-again", name = name.as_str())))
                        .on_click(edit_click(cx, move |p| p.call_muted.retain(|m| *m != rid))),
                )
        }));
        below = below.child(div().flex().flex_col().gap(t.space_1_5).child(div().text_size(t.text_sm).text_color(t.text_muted).child(folio_i18n::tr!("meet-settings-dont-ask-for"))).child(chips));
    }
    if has_below {
        row = row.below(below);
    }
    SettingsSection::new(folio_i18n::tr!("meet-settings-section-detect")).child(SettingsGroup::new().row(row)).into_any_element()
}

/// The status the pane shows, without starting a recording engine: the debug fake's; else what the worker
/// said last (asked once in the background when nothing is known yet); else "not installed".
pub fn current_status(cx: &gpui::App) -> EngineStatus {
    if crate::engine::fake_enabled() {
        let mut e: Box<dyn MeetingEngine> = crate::engine::engine_for_run(None);
        return e.status();
    }
    let Some(exe) = crate::engine_worker::worker_exe() else { return NoEngine.status() };
    if let Some(d) = meeting_prefs::dir(cx).or_else(|| crate::paths::data_dir().ok()) {
        if crate::meeting_models::dir().is_none() {
            crate::meeting_models::init(&d);
        }
    }
    crate::engine_worker::probe_status(exe);
    crate::engine_worker::build_status(&meeting_prefs::choice(cx))
}

/// « · Licencia MIT · huggingface.co/ggerganov/whisper.cpp» for a model (from the embedded notices).
fn model_license_note(m: &folio_meeting::models::ModelSpec) -> String {
    crate::about_view::model_license(&m.url(folio_meeting::models::BASE_URL)).map(|(l, src)| format!(" · {}", folio_i18n::tr!("meet-settings-license-note", license = l.to_string(), source = src.to_string()))).unwrap_or_default()
}
#[cfg(test)]
mod tests {
    #[test]
    fn a_model_is_in_use_only_when_it_is_on_disk() {
        assert_eq!(super::model_label("A", "A", true), " · en uso");
        assert_eq!(super::model_label("A", "A", false), " · elegido");
        assert_eq!(super::model_label("A", "B", true), "");
    }
}
