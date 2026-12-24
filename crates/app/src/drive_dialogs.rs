//! The dialogs and the side panel of the `drive` block: asking before a delete, «Desde la
//! libreta» (add files that are already in the notebook, as the old app's «Importar de la
//! libreta») and the properties of a file or folder (the old app's «Detalles» panel).

use folio_i18n::tr;
use std::collections::HashSet;

use folio_ui::motion::{self, Edge, Presence};
use folio_ui::overlays::{ConfirmDialog, Dialog, DialogButton, DialogButtonKind};
use folio_ui::primitives::Checkbox;
use folio_ui::{Icon, IconName, Tokens, tokens};
use gpui::{AnyElement, Context, FontWeight, KeyDownEvent, MouseButton, ParentElement, SharedString, Styled, Window, div, prelude::*, px};

use crate::attach;
use crate::clock::{self, Clock};
use crate::drive_data::{Entry, FileType, file_type_for};
use crate::drive_extra::{self, Candidate};
use crate::drive_view::DriveView;
use crate::drive_viewer::window_layer;
use crate::file_block;
use crate::image::{self, Source};

/// «Desde la libreta»: the files found and which are ticked.
pub struct ImportDialog {
    pub loading: bool,
    pub items: Vec<Candidate>,
    pub picked: HashSet<usize>,
    pub presence: Presence,
    pub error: Option<String>,
}

impl DriveView {
    // ------------------------------------------------------------------ delete

    /// Delete, asking first when files are involved (as the old app did; folders alone go at
    /// once, their files are kept). «Deshacer» is offered afterwards either way.
    pub(crate) fn request_delete(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.data else { return };
        let ids: Vec<String> = ids.into_iter().filter(|i| d.entry(i).is_some() || d.folder(i).is_some()).collect();
        if ids.is_empty() {
            return;
        }
        if ids.iter().any(|i| d.entry(i).is_some()) {
            self.confirm = Some(ids);
            self.confirm_presence.set(true, tokens(cx).motion_base, cx);
            self.menu = None;
            window.focus(&self.dialog_focus, cx);
            cx.notify();
        } else {
            self.delete_items(ids, cx);
        }
    }

    fn close_confirm(&mut self, delete: bool, window: &mut Window, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.confirm_presence.set(false, hold, cx);
        if let Some(ids) = self.confirm.clone()
            && delete
        {
            self.delete_items(ids, cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(crate) fn render_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.confirm_presence.mounted() {
            self.confirm = None;
            return None;
        }
        let ids = self.confirm.clone()?;
        let d = self.data.as_ref()?;
        let files = ids.iter().filter(|i| d.entry(i).is_some()).count();
        let folders = ids.iter().filter(|i| d.folder(i).is_some()).count();
        let title = if ids.len() == 1 {
            let name = d.entry(&ids[0]).map(|e| e.name.clone()).unwrap_or_default();
            tr!("views-drive-del-title-one", name = name.as_str())
        } else {
            tr!("views-drive-del-title-many", count = ids.len())
        };
        let mut msg = tr!("views-drive-del-msg", count = files);
        if folders > 0 {
            msg.push_str(&format!(" {}", tr!("views-drive-del-folders-note")));
        }
        msg.push_str(&format!(" {}", tr!("views-drive-del-undo-note")));
        let dialog = ConfirmDialog::new(title, msg)
            .confirm_label(folio_i18n::tr_static!("common-delete"))
            .cancel_label(folio_i18n::tr_static!("common-cancel"))
            .danger(true)
            .leaving(!self.confirm_presence.is_open())
            .epoch(self.confirm_presence.epoch())
            .on_confirm(cx.listener(|this, _, window, cx| this.close_confirm(true, window, cx)))
            .on_cancel(cx.listener(|this, _, window, cx| this.close_confirm(false, window, cx)));
        let layer = div()
            .id("dv-confirm")
            .track_focus(&self.dialog_focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| match ev.keystroke.key.as_str() {
                "escape" => {
                    cx.stop_propagation();
                    this.close_confirm(false, window, cx);
                }
                "enter" => {
                    cx.stop_propagation();
                    this.close_confirm(true, window, cx);
                }
                _ => {}
            }))
            .size_full()
            .child(dialog);
        Some(window_layer(window, layer))
    }

    // ------------------------------------------------------------------ «Desde la libreta»

    pub(crate) fn open_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(writer) = self.host.writer.clone() else {
            self.say(folio_i18n::tr_static!("views-drive-no-notebook"), None, cx);
            return;
        };
        let Some(data) = self.data.clone() else { return };
        let mut presence = Presence::new(false);
        presence.set(true, tokens(cx).motion_base, cx);
        self.import = Some(ImportDialog { loading: true, items: Vec::new(), picked: HashSet::new(), presence, error: None });
        self.menu = None;
        window.focus(&self.dialog_focus, cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move {
                    attach::on_writer(&writer, move |s| {
                        let mut pages = Vec::new();
                        for p in s.page_tree()? {
                            let blocks = s.load_blocks(&p.meta.id)?;
                            pages.push((p.meta.id.clone(), p.meta.title.clone(), blocks));
                        }
                        let mut found = drive_extra::candidates(&pages, &data);
                        // Pictures keep only the stored address (`attachments/<hash>.png`): show the real name.
                        for c in &mut found {
                            let src = image::classify(&c.url);
                            if matches!(src, Source::Attachment(_) | Source::V1Path(_))
                                && (c.kind == "image" || c.name.len() > 40)
                                && let Ok(info) = attach::file_info(s, &src)
                            {
                                c.name = info.name;
                            }
                        }
                        Ok(found)
                    })
                    .map_err(|e| format!("{e:#}"))
                })
                .await;
            this.update(cx, |t, cx| {
                if let Some(dlg) = &mut t.import {
                    dlg.loading = false;
                    match found {
                        Ok(items) => dlg.items = items,
                        Err(e) => {
                            crate::diag::warn("drive: could not list the notebook files", &[("error", crate::diag::text(&e))]);
                            dlg.error = Some(folio_i18n::tr!("views-drive-err-read-files").into());
                        }
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn close_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        if let Some(d) = &mut self.import {
            d.presence.set(false, hold, cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Add the ticked files: the same attachment, with where it came from (`sourcePageId`,
    /// `sourceBlockId`), so it is not offered twice. The real name and size come from the store.
    fn finish_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dlg) = &self.import else { return };
        let mut picked: Vec<Candidate> = dlg.picked.iter().filter_map(|i| dlg.items.get(*i).cloned()).collect();
        picked.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        self.close_import(window, cx);
        if picked.is_empty() {
            return;
        }
        let Some(writer) = self.host.writer.clone() else { return };
        let (page, block) = (self.host.page_id.clone(), self.host.block_id.clone());
        let folder = self.cwd.clone();
        let n = picked.len();
        self.busy += n;
        cx.spawn(async move |this, cx| {
            let w = writer.clone();
            let resolved: Vec<(Candidate, Option<(String, attach::FileInfo)>)> = cx
                .background_spawn(async move {
                    picked
                        .into_iter()
                        .map(|c| {
                            let src = image::classify(&c.url);
                            let info = match src {
                                Source::Attachment(_) | Source::V1Path(_) => attach::on_writer(&w, move |s| {
                                    let hash = attach::resolve_hash(s, &src)?;
                                    Ok((hash, attach::file_info(s, &src)?))
                                })
                                .ok(),
                                _ => None,
                            };
                            (c, info)
                        })
                        .collect()
                })
                .await;
            this.update(cx, |t, cx| {
                t.busy = t.busy.saturating_sub(n);
                let now = Clock::now().now_ms;
                let mut added = Vec::new();
                let mut refs = Vec::new();
                let target = folder.clone();
                let ok = t.mutate(cx, |d| {
                    let parent = d.valid_folder(target.as_deref()).map(str::to_string);
                    for (c, info) in resolved {
                        // A block made here already shows the real name; the store's is better than a hash.
                        let name = match &info {
                            Some((_, i)) if c.name.starts_with(|ch: char| ch.is_ascii_hexdigit()) && c.name.len() > 40 => i.name.clone(),
                            _ => c.name.clone(),
                        };
                        let mut e = Entry::new(&name, &c.url, parent.clone(), info.as_ref().map(|(_, i)| i.size), now);
                        e.file_type = match c.kind.as_str() {
                            "image" => FileType::Image,
                            "video" => FileType::Video,
                            "audio" => FileType::Audio,
                            _ => file_type_for(&name),
                        };
                        e.source_page = Some(c.page_id.clone());
                        e.source_block = Some(c.block_id.clone());
                        if let Some((h, _)) = info {
                            refs.push(h);
                        }
                        added.push(e.id.clone());
                        d.entries.push(e);
                    }
                    !added.is_empty()
                });
                if ok {
                    t.fresh.extend(added);
                    if let Some(page) = page.clone() {
                        for h in refs {
                            attach::record_ref(&writer, h, page.clone(), block.clone());
                        }
                    }
                    t.say(tr!("views-drive-imp-added", count = n), None, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn render_import(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.import.as_ref().is_some_and(|d| !d.presence.mounted()) {
            self.import = None;
        }
        let dlg = self.import.as_ref()?;
        let n_picked = dlg.picked.len();
        let total = dlg.items.len();
        let mut body: Vec<AnyElement> = Vec::new();
        if dlg.loading {
            body.push(
                div()
                    .h(px(120.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(t.space_2)
                    .child(Icon::new(IconName::LoaderCircle).size(t.icon_md).color(t.accent).spin(true))
                    .child(folio_i18n::tr_static!("views-drive-imp-searching"))
                    .into_any_element(),
            );
        } else if let Some(e) = &dlg.error {
            body.push(div().text_color(t.danger_text).child(SharedString::from(e.clone())).into_any_element());
        } else if total == 0 {
            body.push(
                div()
                    .h(px(100.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(t.space_1)
                    .child(Icon::new(IconName::Inbox).size(t.icon_lg).color(t.text_faint))
                    .child(folio_i18n::tr_static!("views-drive-imp-none"))
                    .child(div().text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("views-drive-imp-none-hint")))
                    .into_any_element(),
            );
        } else {
            let all = n_picked == total;
            body.push(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(Checkbox::new("dv-imp-all", all).label(if all { folio_i18n::tr_static!("views-drive-imp-unselect-all") } else { folio_i18n::tr_static!("views-drive-imp-select-all") }).on_change({
                        let w = cx.entity().downgrade();
                        move |v, _, cx| {
                            w.update(cx, |this, cx| {
                                if let Some(d) = &mut this.import {
                                    d.picked = if v { (0..d.items.len()).collect() } else { HashSet::new() };
                                    cx.notify();
                                }
                            })
                            .ok();
                        }
                    }))
                    .child(div().text_size(t.text_sm).text_color(t.text_faint).child(SharedString::from(tr!("views-drive-imp-total", count = total))))
                    .into_any_element(),
            );
            let mut list = div().flex().flex_col().flex_none();
            let mut last_page = String::new();
            for (i, c) in dlg.items.iter().enumerate() {
                if c.page_id != last_page {
                    last_page = c.page_id.clone();
                    list = list.child(
                        div()
                            .pt(t.space_2)
                            .pb(t.space_1)
                            .flex()
                            .items_center()
                            .gap(t.space_1_5)
                            .text_size(t.text_xs)
                            .text_color(t.text_faint)
                            .child(Icon::new(IconName::FileText).size(t.icon_xs).color(t.text_faint))
                            .child(div().truncate().child(SharedString::from(c.page_title.clone()))),
                    );
                }
                let on = dlg.picked.contains(&i);
                let icon = if c.kind == "image" { IconName::Image } else { file_block::icon_for(&c.name) };
                let kind = match c.kind.as_str() {
                    "image" => folio_i18n::tr_static!("views-drive-type-image"),
                    "video" => folio_i18n::tr_static!("views-drive-type-video"),
                    "audio" => folio_i18n::tr_static!("views-drive-type-audio"),
                    _ => folio_i18n::tr_static!("views-drive-type-file"),
                };
                let hover = t.surface_hover;
                list = list.child(
                    folio_ui::tap(("dv-imp", i))
                        .h(px(34.))
                        .px(t.space_2)
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(t.space_2)
                        .rounded(t.radius_sm)
                        .cursor_pointer()
                        .when(on, |d| d.bg(t.accent_soft))
                        .when(!on, move |d| d.hover(move |s| s.bg(hover)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(d) = &mut this.import {
                                if !d.picked.remove(&i) {
                                    d.picked.insert(i);
                                }
                                cx.notify();
                            }
                        }))
                        .child(Icon::new(if on { IconName::SquareCheck } else { IconName::Square }).size(t.icon_md).color(if on { t.accent } else { t.text_faint }))
                        .child(Icon::new(icon).size(t.icon_md).color(t.text_muted))
                        .child(div().flex_1().min_w_0().truncate().text_color(t.text_strong).child(SharedString::from(c.name.clone())))
                        .child(div().text_size(t.text_xs).text_color(t.text_faint).child(kind)),
                );
            }
            body.push(div().id("dv-imp-list").max_h(px(340.)).overflow_y_scroll().flex().flex_col().child(list).into_any_element());
        }
        let place = self.data.as_ref().map(|d| d.path_label(self.cwd.as_deref())).filter(|p| !p.is_empty()).unwrap_or_else(|| folio_i18n::tr!("views-drive-all-files").into());
        // Nothing picked: an outlined button that does nothing (the dialogs have no disabled state).
        let add_label = if n_picked == 0 { folio_i18n::tr!("views-drive-imp-pick").to_string() } else { tr!("views-drive-imp-add-n", count = n_picked) };
        let mut add = DialogButton::new(add_label).kind(if n_picked == 0 { DialogButtonKind::Secondary } else { DialogButtonKind::Primary });
        if n_picked > 0 {
            add = add.on_click(cx.listener(|this, _, window, cx| this.finish_import(window, cx)));
        }
        let dialog = Dialog::new(folio_i18n::tr_static!("views-drive-imp-title"))
            .icon(IconName::Link, false)
            .subtitle(tr!("views-drive-imp-subtitle", place = place.as_str()))
            .width(px(540.))
            .leaving(!dlg.presence.is_open())
            .epoch(dlg.presence.epoch())
            .on_backdrop_click(cx.listener(|this, _, window, cx| this.close_import(window, cx)))
            .children(body)
            .action(DialogButton::new(folio_i18n::tr_static!("common-cancel")).on_click(cx.listener(|this, _, window, cx| this.close_import(window, cx))))
            .action(add);
        let layer = div()
            .id("dv-import")
            .track_focus(&self.dialog_focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| match ev.keystroke.key.as_str() {
                "escape" => {
                    cx.stop_propagation();
                    this.close_import(window, cx);
                }
                "enter" => {
                    cx.stop_propagation();
                    this.finish_import(window, cx);
                }
                _ => {}
            }))
            .size_full()
            .child(dialog);
        Some(window_layer(window, layer))
    }

    // ------------------------------------------------------------------ properties

    pub(crate) fn show_props(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.props.as_deref() != Some(id) {
            self.props_epoch += 1;
        }
        self.props = Some(id.to_string());
        self.menu = None;
        if !self.selected.iter().any(|s| s == id) {
            self.selected = vec![id.to_string()];
        }
        cx.notify();
    }

    /// The properties panel (right side of the block), for the item in `props`.
    pub(crate) fn render_props(&self, t: &Tokens, cx: &Context<Self>) -> Option<AnyElement> {
        let id = self.props.clone()?;
        let d = self.data.as_ref()?;
        let clock = Clock::now();
        let date = |ms: i64| {
            let local = ms + clock.offset_ms;
            let day = local.div_euclid(clock::DAY_MS);
            let mins = local.rem_euclid(clock::DAY_MS) / 60_000;
            let when = format!("{}, {:02}:{:02}", clock::short_date(day, -1), mins / 60, mins % 60);
            let rel = clock::relative(&clock, ms);
            if clock.today() - day < 7 { format!("{when} · {}", rel.to_lowercase()) } else { when }
        };
        let row = |label: &str, value: String| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .py(t.space_1_5)
                .border_b_1()
                .border_color(t.border_subtle)
                .child(div().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(label.to_string())))
                .child(div().text_size(t.text_sm).text_color(t.text_strong).child(SharedString::from(value)))
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        let (title, icon, color) = if let Some(e) = d.entry(&id) {
            rows.push(row(&tr!("views-drive-prop-type"), format!("{} · {}", e.file_type.label(), file_block::extension(&e.name).to_uppercase()).trim_end_matches(" · ").to_string()).into_any_element());
            rows.push(row(&tr!("views-drive-prop-size"), e.size.map(file_block::human_size).unwrap_or_else(|| folio_i18n::tr!("views-drive-unknown").into())).into_any_element());
            rows.push(row(&tr!("views-drive-prop-added"), e.added_ms.map(date).unwrap_or_else(|| folio_i18n::tr!("views-drive-no-date").into())).into_any_element());
            let place = d.path_label(d.entry_folder(e));
            rows.push(row(&tr!("views-drive-prop-folder"), if place.is_empty() { folio_i18n::tr!("views-drive-all-files").into() } else { place }).into_any_element());
            rows.push(row(&tr!("views-drive-prop-origin"), if e.source_page.is_some() { folio_i18n::tr!("views-drive-origin-notebook").into() } else { folio_i18n::tr!("views-drive-origin-uploaded").into() }).into_any_element());
            let where_ = match image::classify(&e.url) {
                Source::Remote(u) => tr!("views-drive-loc-url", url = u.as_str()),
                Source::File(p) => tr!("views-drive-loc-file", path = p.as_str()),
                _ => match self.present.get(&e.url) {
                    Some(false) if crate::attach::awaited(&e.url) => folio_i18n::tr!("editor-blocks-awaited").into(),
                    Some(false) => folio_i18n::tr!("views-drive-loc-missing").into(),
                    Some(true) => folio_i18n::tr!("views-drive-loc-saved").into(),
                    None => folio_i18n::tr!("views-drive-loc-checking").into(),
                },
            };
            rows.push(row(&tr!("views-drive-prop-location"), where_).into_any_element());
            let icon = if e.file_type == FileType::Image { IconName::Image } else { file_block::icon_for(&e.name) };
            (e.name.clone(), icon, t.text_muted)
        } else if let Some(f) = d.folder(&id) {
            let (files, folders) = d.counts(Some(&f.id));
            rows.push(row(&tr!("views-drive-prop-type"), tr!("views-drive-kind-folder")).into_any_element());
            rows.push(row(&tr!("views-drive-prop-contains"), tr!("views-drive-contains", files = files, folders = folders)).into_any_element());
            let place = d.path_label(d.valid_folder(f.parent.as_deref()));
            rows.push(row(&tr!("views-drive-prop-inside"), if place.is_empty() { folio_i18n::tr!("views-drive-all-files").into() } else { place }).into_any_element());
            let color = f.color.map(|c| gpui::rgb((c & 0x00FF_FFFF) as u32).into()).unwrap_or(t.accent);
            (if f.name.is_empty() { folio_i18n::tr!("views-drive-no-name").into() } else { f.name.clone() }, IconName::Folder, color)
        } else {
            return None;
        };
        let is_entry = d.entry(&id).is_some();
        let missing = self.is_missing(&id);
        let hover = t.surface_hover;
        let action = |key: &'static str, icon: IconName, label: &'static str| {
            folio_ui::tap(key)
                .h(t.control_sm)
                .px(t.space_2)
                .flex()
                .items_center()
                .gap(t.space_2)
                .rounded(t.radius_sm)
                .text_size(t.text_sm)
                .text_color(t.text)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(Icon::new(icon).size(t.icon_sm).color(t.text_secondary))
                .child(label)
        };
        let i1 = id.clone();
        let i2 = id.clone();
        let panel = div()
            .id("dv-props")
            .occlude()
            .w(px(250.))
            .h_full()
            .p(t.space_3)
            .flex()
            .flex_col()
            .rounded(t.radius_md)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_raised())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .pb(t.space_2)
                    .child(Icon::new(icon).size(t.icon_md).color(color))
                    .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(SharedString::from(title)))
                    .child(self.icon_btn(t, "dv-props-x", IconName::X, false).on_click(cx.listener(|this, _, _, cx| {
                        this.props = None;
                        cx.notify();
                    }))),
            )
            .child(div().id("dv-props-rows").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().child(div().flex().flex_col().flex_none().children(rows)))
            .child(
                div()
                    .pt(t.space_2)
                    .flex()
                    .flex_col()
                    .when(is_entry && !missing, |d| {
                        d.child(action("dv-props-open", IconName::ExternalLink, folio_i18n::tr_static!("common-open")).on_click(cx.listener(move |this, _, window, cx| this.activate(&i1, window, cx))))
                            .child(action("dv-props-save", IconName::Download, folio_i18n::tr_static!("views-drive-save-copy")).on_click(cx.listener(move |this, _, _, cx| this.save_entry(&i2, cx))))
                    })
                    .when(!is_entry, |d| {
                        let i = id.clone();
                        d.child(action("dv-props-open", IconName::FolderOpen, folio_i18n::tr_static!("views-drive-open-folder")).on_click(cx.listener(move |this, _, _, cx| {
                            this.clear_search(cx);
                            this.navigate(Some(i.clone()), cx);
                        })))
                    }),
            );
        let panel = motion::slide_in(panel, motion::replay_id("dv-props-in", self.props_epoch), t, Edge::Right, px(12.), t.motion_base);
        Some(div().absolute().top(px(12.)).bottom(px(12.)).right(px(12.)).child(panel).into_any_element())
    }
}

/// Ajustes › Editor › «Archivos (bloque Drive)»: delete the originals after uploading (the old
/// app's «Eliminar originales al importar», in its own «Drive» subsection).
pub fn delete_originals_section(on: bool, change: impl Fn(bool, &mut Window, &mut gpui::App) + 'static) -> AnyElement {
    use folio_ui::forms::{SettingsGroup, SettingsRow, SettingsSection};
    use folio_ui::primitives::Switch;
    SettingsSection::new(folio_i18n::tr_static!("views-drive-set-title"))
        .child(SettingsGroup::new().row(
            SettingsRow::new(folio_i18n::tr_static!("views-drive-set-delete-originals"))
                .description(
                    folio_i18n::tr_static!("views-drive-set-delete-originals-desc"),
                )
                .control(Switch::new("set-drive-originals", on).on_change(change)),
        ))
        .into_any_element()
}
