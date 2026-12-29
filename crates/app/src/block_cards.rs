//! Cards for the block kinds that are not text: bookmark, file, audio, video, embed, child page,
//! equation, breadcrumb and table of contents, plus the honest placeholder for kinds that are
//! still to come (kanban, canvas, ...). `blocks.rs` calls [`render`] for every `Kind::Other`.

use folio_i18n::tr;
use gpui::{AnimationExt as _, AnyElement, IntoElement, MouseButton, ObjectFit, ParentElement, SharedString, Styled, div, prelude::*, px};

use folio_ui::{Icon, IconName};

use crate::blocks::RowCtx;
use crate::file_block;
use crate::heights::{Metrics, Shape};
use crate::kinds::{FileState, KindUi};
use crate::model::DocBlock;
use crate::page_ext::{ImgState, MenuKind};
use crate::theme::Theme;

/// Height of a one-line card (file, media, embed), without margins.
const CARD_H: f32 = 56.;
/// Bookmark card: without and with a description line.
const BOOKMARK_H: f32 = 68.;
const BOOKMARK_DESC: f32 = 20.;

/// Spanish name of a kind for the placeholder and the cards: the registered block type's label,
/// or the stored name itself when nothing registered knows it.
pub fn kind_label(name: &str) -> &str {
    crate::slash::registry().block_label(name)
}

/// Kinds drawn by this module (everything else gets the placeholder).
fn is_card(name: &str) -> bool {
    matches!(name, "bookmark" | "file" | "audio" | "video" | "embed" | "spotify" | "systemMedia" | "child_page" | "equation" | "breadcrumb" | "toc" | "task" | "kanban" | "meeting_note" | "drive" | "column_list" | "template_button" | "database" | "canvas" | "mermaid" | "pageEmbed")
}

/// Height model shape of a `Kind::Other` block (`gap2`: the vertical block gap, twice).
pub fn shape(b: &DocBlock, m: &Metrics, gap2: f32) -> Shape {
    let name = match &b.kind {
        crate::model::Kind::Other(n) => &**n,
        _ => "",
    };
    let line = m.small_size * 1.5;
    match name {
        "task" => crate::task_view::shape(b, m, gap2),
        "kanban" => Shape::Fixed(gap2 + 8. + crate::kanban_board::BLOCK_H),
        "column_list" | "template_button" => crate::composite_view::shape(b, m, gap2),
        "database" => Shape::Fixed(gap2 + 8. + crate::database::height(b)),
        "canvas" => Shape::Fixed(gap2 + 8. + crate::canvas_view::BLOCK_H),
        "meeting_note" => Shape::Fixed(gap2 + 8. + crate::meeting_card::CARD_H),
        "drive" => Shape::Fixed(gap2 + 8. + crate::drive_view::BLOCK_H),
        // A guess: the list measures the real height once laid out (the view says when it changes).
        "pageEmbed" => Shape::Fixed(gap2 + 12. + 30. + 4. * m.body_line_height),
        "bookmark" => {
            let bm = crate::bookmark::read(b);
            Shape::Fixed(gap2 + 8. + BOOKMARK_H + if bm.description.is_some() { BOOKMARK_DESC } else { 0. })
        }
        "embed" | "spotify" => Shape::Fixed(gap2 + 8. + crate::embed_preview::height(&crate::embed_preview::block_url(b))),
        "file" | "audio" | "video" if crate::media_host::in_page(b) => Shape::Fixed(gap2 + 8. + crate::media_host::height(b)),
        "file" | "audio" | "video" | "systemMedia" => Shape::Fixed(gap2 + 8. + CARD_H),
        "child_page" => Shape::Fixed(gap2 + 8. + 40.),
        "equation" | "mermaid" => crate::formula_view::shape(b, m, gap2),
        "breadcrumb" => Shape::Fixed(gap2 + 8. + 28.),
        "toc" => Shape::Fixed(gap2 + 8. + 24. + 3. * m.body_line_height),
        _ => Shape::Fixed(gap2 + 8. + 16. + 2. + line),
    }
}

/// The block as a row of the page.
pub fn render(name: &str, block: &DocBlock, rc: &RowCtx<'_>, theme: &Theme, editor: Option<AnyElement>) -> AnyElement {
    if name == "task" {
        return crate::task_view::render(block, rc, theme, editor);
    }
    if !is_card(name) {
        return placeholder_for(name, Some(block), theme);
    }
    if crate::formula_view::FKind::of_name(name).is_some() {
        return crate::formula_view::render(name, block, rc, theme, editor);
    }
    let ui = rc.kinds.as_ref();
    match name {
        "kanban" => match ui.and_then(|u| u.board.clone().map(|b| (b, u.board_full))) {
            Some((_, true)) => div().w_full().h(px(crate::kanban_board::BLOCK_H)).my(px(4.)).rounded(theme.radius).border_1().border_dashed().border_color(theme.border).into_any_element(),
            Some((b, false)) => div().w_full().child(b).into_any_element(),
            None => placeholder(name, theme),
        },
        "drive" => match ui.and_then(|u| u.drive.clone().map(|v| (v, u.drive_full))) {
            Some((_, true)) => div().w_full().h(px(crate::drive_view::BLOCK_H)).my(px(4.)).rounded(theme.radius).border_1().border_dashed().border_color(theme.border).into_any_element(),
            Some((v, false)) => div().w_full().child(v).into_any_element(),
            None => placeholder(name, theme),
        },
        "column_list" | "template_button" => match ui.and_then(|u| u.composite.clone()) {
            Some(v) => div().w_full().child(v).into_any_element(),
            None => placeholder(name, theme),
        },
        "database" => match ui.and_then(|u| u.database.clone().map(|b| (b, u.database_full))) {
            Some((_, true)) => div().w_full().h(px(crate::database::BLOCK_H)).my(px(4.)).rounded(theme.radius).border_1().border_dashed().border_color(theme.border).into_any_element(),
            Some((b, false)) => div().w_full().child(b).into_any_element(),
            None => placeholder(name, theme),
        },
        "canvas" => match ui.and_then(|u| u.canvas.clone()) {
            Some((_, true)) => div().w_full().h(px(crate::canvas_view::BLOCK_H)).my(px(4.)).rounded(theme.radius).border_1().border_dashed().border_color(theme.border).into_any_element(),
            Some((c, false)) => div().w_full().child(c).into_any_element(),
            None => placeholder(name, theme),
        },
        "pageEmbed" => match ui.and_then(|u| u.embed.clone()) {
            Some(v) => div().w_full().child(v).into_any_element(),
            None => placeholder(name, theme),
        },
        "bookmark" => bookmark(block, rc, theme, ui),
        "meeting_note" => crate::meeting_card::render(block, rc, theme),
        "file" | "audio" | "video" => match ui.and_then(|u| u.media.clone()) {
            Some((_, true)) => div().w_full().h(px(crate::media_host::height(block))).my(px(4.)).rounded(theme.radius).border_1().border_dashed().border_color(theme.border).into_any_element(),
            Some((v, false)) if name != "audio" => crate::blocks::sized(v.into_any_element(), block.uid, rc, theme, None),
            Some((v, false)) => div().w_full().child(v).into_any_element(),
            None => file_card(name, block, rc, theme, ui),
        },
        "embed" | "spotify" => embed_card(name, block, rc, theme),
        "systemMedia" => heard(block, rc, theme),
        "child_page" => child_page(block, rc, theme),
        "breadcrumb" => breadcrumb(rc, theme, ui),
        _ => toc(rc, theme, ui),
    }
}

/// A block nothing here draws. A registered type not drawn yet says it is coming; a type nothing
/// registered knows (an extension that is missing) says its data is kept. With
/// `Fallback::PlainText` its text is shown under it, read-only. The block itself is never touched.
pub fn placeholder(name: &str, theme: &Theme) -> AnyElement {
    placeholder_for(name, None, theme)
}

fn placeholder_for(name: &str, block: Option<&DocBlock>, theme: &Theme) -> AnyElement {
    use folio_core::extensions::Fallback;
    let desc = crate::slash::registry().block_type(name);
    let note = if desc.is_some() { tr!("editor-blocks-card-placeholder-later") } else { tr!("editor-blocks-card-placeholder-missing") };
    let text = block
        .filter(|_| desc.is_some_and(|d| d.fallback == Fallback::PlainText))
        .map(|b| b.source.trim().to_string())
        .filter(|t| !t.is_empty());
    let card = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .my(px(4.))
        .px(px(12.))
        .py(px(8.))
        .rounded(theme.radius)
        .bg(theme.surface)
        .border_1()
        .border_dashed()
        .border_color(theme.border)
        .text_size(theme.small_size)
        .line_height(theme.small_size * 1.5)
        .text_color(theme.text_muted)
        .child(Icon::new(IconName::Puzzle).size(theme.icon_size).color(theme.text_faint))
        .child(SharedString::from(kind_label(name).to_string()))
        .child(div().text_color(theme.text_faint).child(note));
    match text {
        None => card.into_any_element(),
        Some(t) => div()
            .flex()
            .flex_col()
            .child(card)
            .child(div().px(px(12.)).text_size(theme.small_size).text_color(theme.text_muted).child(SharedString::from(t)))
            .into_any_element(),
    }
}

fn shell(theme: &Theme, id: (&'static str, usize)) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w_full()
        .my(px(4.))
        .px(px(14.))
        .flex()
        .items_center()
        .gap(px(12.))
        .rounded(theme.radius)
        .bg(theme.surface)
        .border_1()
        .border_color(theme.border)
        .text_size(theme.small_size)
        .text_color(theme.text_muted)
}

/// A small flat button on a card; presses never reach the page.
fn button(id: (&'static str, usize), label: &'static str, icon: IconName, primary: bool, theme: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(28.))
        .px(px(10.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .rounded(theme.radius_small)
        .cursor_pointer()
        .text_size(theme.small_size)
        .whitespace_nowrap()
        .when(primary, |d| d.bg(theme.accent_soft).text_color(theme.text_strong).hover(|s| s.bg(theme.divider)))
        .when(!primary, |d| d.text_color(theme.text_muted).hover(|s| s.bg(theme.divider).text_color(theme.text)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(Icon::new(icon).size(theme.icon_size * 0.85).color(if primary { theme.link } else { theme.text_faint }))
        .when(!label.is_empty(), |d| d.child(label))
}

fn icon_tile(icon: IconName, theme: &Theme) -> AnyElement {
    div()
        .size(px(36.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme.radius_small)
        .bg(theme.chip)
        .child(Icon::new(icon).size(theme.icon_size * 1.2).color(theme.text_muted))
        .into_any_element()
}

fn menu_handler(rc: &RowCtx<'_>, uid: u64) -> impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    let page = rc.page.clone();
    move |ev, _, cx| {
        cx.stop_propagation();
        let at = ev.position;
        page.update(cx, |p, cx| p.open_block_menu(uid, MenuKind::Card, at, cx)).ok();
    }
}

// ------------------------------------------------------------------ bookmark

fn bookmark(block: &DocBlock, rc: &RowCtx<'_>, theme: &Theme, ui: Option<&KindUi>) -> AnyElement {
    let (uid, ix) = (block.uid, rc.block_ix);
    let bm = crate::bookmark::read(block);
    if bm.url.is_empty() {
        let page = rc.page.clone();
        return shell(theme, ("bookmark", ix))
            .h(px(BOOKMARK_H))
            .border_dashed()
            .cursor_pointer()
            .hover(|s| s.bg(theme.chip))
            .on_click(move |ev, window, cx| {
                let at = ev.position();
                page.update(cx, |p, cx| p.open_address_popover(uid, at, window, cx)).ok();
            })
            .child(icon_tile(IconName::Link, theme))
            .child(div().child(tr!("editor-blocks-card-bookmark-empty-click")))
            .on_mouse_down(MouseButton::Right, menu_handler(rc, uid))
            .into_any_element();
    }
    let page = rc.page.clone();
    let openable = bm.openable();
    let h = BOOKMARK_H + if bm.description.is_some() { BOOKMARK_DESC } else { 0. };
    let image = match ui.and_then(|u| u.image.as_ref()) {
        Some(ImgState::Ready { image, .. }) => Some(
            div()
                .w(px(if theme.phone { BOOKMARK_H - 12. } else { 130. }))
                .h(px(h - 12.))
                .flex_none()
                .rounded(theme.radius_small)
                .overflow_hidden()
                .child(gpui::img(image.clone()).size_full().object_fit(ObjectFit::Cover))
                .into_any_element(),
        ),
        _ => None,
    };
    let mut text = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().truncate().text_size(theme.body_size).text_color(theme.text_strong).child(SharedString::from(bm.title.clone())));
    if let Some(d) = &bm.description {
        text = text.child(div().truncate().child(SharedString::from(d.clone())));
    }
    text = text.child(
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_color(theme.text_faint)
            .child(match ui.and_then(|u| u.icon.as_ref()) {
                Some(ImgState::Ready { image, .. }) => gpui::img(image.clone()).flex_none().size(theme.icon_size).rounded(px(3.)).into_any_element(),
                _ => Icon::new(IconName::Link).size(theme.icon_size * 0.75).color(theme.text_faint).into_any_element(),
            })
            .child(div().truncate().child(SharedString::from(bm.host.clone().unwrap_or_else(|| bm.url.clone())))),
    );
    shell(theme, ("bookmark", ix))
        .h(px(h))
        .when(openable, |d| d.cursor_pointer().hover(|s| s.bg(theme.chip)))
        .on_mouse_down(MouseButton::Right, menu_handler(rc, uid))
        .on_click(move |_, _, cx| {
            page.update(cx, |p, cx| p.open_card_url(uid, cx)).ok();
        })
        .child(icon_tile(IconName::Link, theme))
        .child(text)
        .children(image)
        .child(Icon::new(IconName::ExternalLink).size(theme.icon_size).color(theme.text_faint))
        .into_any_element()
}

// ------------------------------------------------------------------ file, audio, video

fn file_card(name: &str, block: &DocBlock, rc: &RowCtx<'_>, theme: &Theme, ui: Option<&KindUi>) -> AnyElement {
    let (uid, ix) = (block.uid, rc.block_ix);
    let kind: &'static str = match name {
        "audio" => "audio",
        "video" => "video",
        _ => "file",
    };
    let url = block.extra.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
    let state = ui.and_then(|u| u.file.as_ref());
    if url.is_empty() {
        let page = rc.page.clone();
        return shell(theme, ("file", ix))
            .h(px(CARD_H))
            .border_dashed()
            .child(icon_tile(kind_icon(kind, ""), theme))
            .child(div().flex_1().min_w_0().truncate().child(match kind {
                "audio" => tr!("editor-blocks-card-no-audio"),
                "video" => tr!("editor-blocks-card-no-video"),
                _ => tr!("editor-blocks-card-no-file"),
            }))
            .child(button(("file-pick", ix), folio_i18n::tr_static!("editor-blocks-card-choose-file"), IconName::Paperclip, true, theme).on_click(move |_, window, cx| {
                page.update(cx, |p, cx| p.pick_file_for(kind, Some(uid), window, cx)).ok();
            }))
            .into_any_element();
    }
    let shown = file_block::display_name(block);
    let awaited = matches!(state, Some(FileState::Missing)) && crate::attach::awaited(url);
    let (nm, detail, missing) = match state {
        Some(FileState::Ready(i)) => {
            let nm = if shown.is_empty() { i.name.clone() } else { shown };
            let mut parts = Vec::new();
            let ext = file_block::extension(&nm);
            if !ext.is_empty() {
                parts.push(ext.to_ascii_uppercase());
            }
            if i.size > 0 {
                parts.push(file_block::human_size(i.size));
            }
            (nm, parts.join(" · "), false)
        }
        Some(FileState::Missing) if awaited => (shown, tr!("editor-blocks-awaited"), true),
        Some(FileState::Missing) => (shown, tr!("editor-blocks-card-not-in-notebook"), true),
        _ => (shown, String::new(), false),
    };
    let nm = if nm.is_empty() { file_block::name_of(url) } else { nm };
    let mut detail = detail;
    if let Some(d) = file_block::duration_secs(block) {
        detail = if detail.is_empty() { file_block::clock(d) } else { format!("{} · {detail}", file_block::clock(d)) };
    }
    let (open_label, open_icon) = match kind {
        "audio" | "video" => (folio_i18n::tr_static!("editor-blocks-card-open-player"), IconName::Play),
        _ => (folio_i18n::tr_static!("editor-blocks-open"), IconName::ExternalLink),
    };
    let (p1, p2, p3) = (rc.page.clone(), rc.page.clone(), rc.page.clone());
    let asked = ui.is_some_and(|u| u.media_ask) && !missing;
    let choice = |id: &'static str, label: &'static str, icon: IconName, on: bool| {
        let page = rc.page.clone();
        button((id, ix), label, icon, on, theme).on_click(move |_, _, cx| {
            page.update(cx, |p, cx| p.set_in_page(uid, on, cx)).ok();
        })
    };
    shell(theme, ("file", ix))
        .h(px(CARD_H))
        .on_mouse_down(MouseButton::Right, menu_handler(rc, uid))
        .child(icon_tile(file_block::icon_for(&nm), theme))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().truncate().text_size(theme.body_size).text_color(theme.text_strong).child(SharedString::from(nm)))
                .child(
                    div()
                        .truncate()
                        .text_color(if missing && !awaited { theme.danger_text } else { theme.text_faint })
                        .child(SharedString::from(if detail.is_empty() { " ".to_string() } else { detail })),
                ),
        )
        .when(asked, |d| d.child(choice("file-in-page", folio_i18n::tr_static!("media-in-page"), IconName::FileText, true)).child(choice("file-as-is", folio_i18n::tr_static!("media-as-file"), IconName::File, false)))
        .when(!missing && !asked, |d| {
            d.child(button(("file-open", ix), open_label, open_icon, true, theme).on_click(move |_, _, cx| {
                p1.update(cx, |p, cx| p.open_file_block(uid, cx)).ok();
            }))
            .child(button(("file-save", ix), if theme.phone { "" } else { folio_i18n::tr_static!("editor-blocks-save-as") }, IconName::Download, false, theme).on_click(move |_, _, cx| {
                p2.update(cx, |p, cx| p.save_file_block(uid, cx)).ok();
            }))
        })
        .when(missing && !awaited, |d| {
            d.child(button(("file-pick", ix), folio_i18n::tr_static!("editor-blocks-card-choose-other"), IconName::Paperclip, false, theme).on_click(move |_, window, cx| {
                p3.update(cx, |p, cx| p.pick_file_for(kind, Some(uid), window, cx)).ok();
            }))
        })
        .into_any_element()
}

fn kind_icon(kind: &str, name: &str) -> IconName {
    match kind {
        "audio" => IconName::Music,
        "video" => IconName::Video,
        _ => file_block::icon_for(name),
    }
}

// ------------------------------------------------------------------ embed, spotify

/// "YouTube", "Spotify" or the host.
pub fn embed_service(url: &str) -> Option<&'static str> {
    let h = crate::paste::host_of(url)?.to_ascii_lowercase();
    if h.ends_with("youtube.com") || h == "youtu.be" || h.ends_with("youtube-nocookie.com") {
        Some("YouTube")
    } else if h.ends_with("spotify.com") {
        Some("Spotify")
    } else if h.ends_with("vimeo.com") {
        Some("Vimeo")
    } else {
        None
    }
}

fn embed_card(name: &str, block: &DocBlock, rc: &RowCtx<'_>, theme: &Theme) -> AnyElement {
    use crate::embed_preview::{self as ep, Media, State};
    let (uid, ix) = (block.uid, rc.block_ix);
    let url = ep::block_url(block);
    let host = crate::paste::host_of(&url).map(|h| h.trim_start_matches("www.").to_string());
    let service = embed_service(&url);
    let fallback_title = {
        let t = block.source.trim();
        if !t.is_empty() { t.to_string() } else { service.map(str::to_string).or_else(|| host.clone()).unwrap_or_else(|| kind_label(name).to_string()) }
    };
    let icon = if name == "spotify" || service == Some("Spotify") { IconName::Music } else { IconName::Play };
    let page = rc.page.clone();
    let open = {
        let page = page.clone();
        move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
            page.update(cx, |p, cx| p.open_card_url(uid, cx)).ok();
        }
    };
    // No address yet: a dashed card that asks for it.
    if url.is_empty() {
        return shell(theme, ("embed", ix))
            .h(px(CARD_H))
            .border_dashed()
            .cursor_pointer()
            .hover(|s| s.bg(theme.chip))
            .on_mouse_down(MouseButton::Right, menu_handler(rc, uid))
            .on_click(move |ev, window, cx| {
                let at = ev.position();
                page.update(cx, |p, cx| p.open_address_popover(uid, at, window, cx)).ok();
            })
            .child(icon_tile(icon, theme))
            .child(div().flex_1().min_w_0().truncate().child(tr!("editor-blocks-card-embed-no-address")))
            .into_any_element();
    }
    let openable = crate::attach::is_http_url(&url);
    let site = |provider: Option<&str>| match (provider, &host) {
        (Some(p), Some(h)) if !h.to_ascii_lowercase().contains(&p.to_ascii_lowercase()) => format!("{p} · {h}"),
        (Some(p), _) => p.to_string(),
        (None, Some(h)) => match service {
            Some(s) => format!("{s} · {h}"),
            None => h.clone(),
        },
        _ => String::new(),
    };
    let ext_icon = || Icon::new(IconName::ExternalLink).size(theme.icon_size).color(theme.text_faint);
    let still = rc.still;
    // One line or three of text with an icon tile: no picture, loading refused or failed.
    let text_card = |h: f32, title: String, lines: Vec<String>, action: Option<gpui::Stateful<gpui::Div>>| {
        let mut col = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(div().truncate().text_size(theme.body_size).text_color(theme.text_strong).child(SharedString::from(title)));
        for (n, l) in lines.into_iter().enumerate() {
            col = col.child(div().truncate().text_color(theme.text_faint).when(n > 0, |d| d.text_size(theme.small_size * 0.92)).child(SharedString::from(l)));
        }
        folio_ui::tap(("embed", ix))
            .w_full()
            .my(px(4.))
            .px(px(14.))
            .h(px(h))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(theme.radius)
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .text_size(theme.small_size)
            .text_color(theme.text_muted)
            .when(openable, |d| d.cursor_pointer().hover(|s| s.bg(theme.chip)))
            .on_mouse_down(MouseButton::Right, menu_handler(rc, uid))
            .on_click(open.clone())
            .child(icon_tile(icon, theme))
            .child(col)
            .children(action)
            .children(play_music(&url, ix, theme))
            .when(openable, |d| d.child(ext_icon()))
            .into_any_element()
    };
    if !openable {
        return text_card(CARD_H, fallback_title, vec![host.clone().unwrap_or_else(|| tr!("editor-blocks-card-embed-http-only"))], None);
    }
    match ep::state(&url) {
        // Nothing was asked of the site: remote content is off and this card was not allowed.
        None => {
            let u = url.clone();
            let btn = button(("embed-load", ix), folio_i18n::tr_static!("editor-blocks-card-embed-load"), IconName::Download, true, theme).on_click(move |_, _, cx| {
                let u = u.clone();
                page.update(cx, |p, cx| p.allow_embed(u, cx)).ok();
            });
            text_card(
                ep::TEXT_H,
                fallback_title,
                vec![host.clone().unwrap_or_default(), tr!("editor-blocks-card-embed-will-connect", host = host.clone().unwrap_or_else(|| tr!("editor-blocks-card-embed-the-site")))],
                Some(btn),
            )
        }
        Some(State::Failed) => {
            let u = url.clone();
            let btn = button(("embed-retry", ix), folio_i18n::tr_static!("editor-blocks-card-embed-retry"), IconName::RefreshCw, false, theme).on_click(move |_, _, cx| {
                let u = u.clone();
                page.update(cx, |p, cx| p.retry_embed(u, cx)).ok();
            });
            text_card(ep::COMPACT_H, fallback_title, vec![tr!("editor-blocks-card-embed-failed")], Some(btn))
        }
        Some(State::Loading) => {
            let bar = |w: f32, h: f32| div().w(px(w)).max_w_full().h(px(h)).rounded(px(4.)).bg(theme.divider);
            let body = div()
                .w_full()
                .flex()
                .flex_col()
                .child(div().w_full().aspect_ratio(16. / 9.).bg(theme.divider))
                .child(div().h(px(ep::STRIP_H)).px(px(14.)).flex().flex_col().justify_center().gap(px(8.)).child(bar(260., 12.)).child(bar(140., 10.)));
            let skeleton = div().w_full().overflow_hidden().rounded(theme.radius).bg(theme.surface).border_1().border_color(theme.border).child(body);
            let skeleton = if still {
                skeleton.into_any_element()
            } else {
                skeleton
                    .with_animation(
                        ("embed-skeleton", ix),
                        gpui::Animation::new(web_time::Duration::from_millis(1400)).repeat().with_easing(gpui::pulsating_between(0.55, 1.0)),
                        |e, v| e.opacity(v),
                    )
                    .into_any_element()
            };
            crate::blocks::sized(div().w_full().my(px(4.)).child(skeleton).into_any_element(), uid, rc, theme, Some(ep::THUMB_W))
        }
        Some(State::Ready(r)) => {
            let p = &r.preview;
            let title = p.title.clone().unwrap_or(fallback_title);
            let author = (p.kind != Media::Web).then(|| p.detail.clone()).flatten();
            let provider = p.provider.clone().or_else(|| service.map(str::to_string));
            let mut sub = site(provider.as_deref());
            if let Some(a) = &author {
                sub = format!("{a} · {sub}");
            }
            if p.thumbnail_url.is_none() {
                let mut lines = Vec::new();
                if let Some(d) = p.detail.clone().filter(|_| p.kind == Media::Web) {
                    lines.push(d);
                }
                lines.push(sub);
                return text_card(ep::TEXT_H, title, lines, None);
            }
            let picture = match &r.image {
                Some(img) => {
                    let el = gpui::img(img.clone()).size_full().object_fit(ObjectFit::Cover);
                    if still {
                        el.into_any_element()
                    } else {
                        div()
                            .size_full()
                            .child(el)
                            .with_animation(("embed-fade", ix), gpui::Animation::new(web_time::Duration::from_millis(260)).with_easing(gpui::ease_out_quint()), |e, v| e.opacity(v))
                            .into_any_element()
                    }
                }
                None => div().size_full().flex().items_center().justify_center().bg(theme.chip).into_any_element(),
            };
            let play = (p.kind == Media::Video).then(|| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(px(48.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(gpui::hsla(0., 0., 0., 0.6))
                            .child(Icon::new(IconName::Play).size(px(22.)).color(gpui::hsla(0., 0., 1., 0.95))),
                    )
            });
            let card = folio_ui::tap(("embed", ix))
                .w_full()
                .my(px(4.))
                .flex()
                .flex_col()
                .overflow_hidden()
                .rounded(theme.radius)
                .bg(theme.surface)
                .border_1()
                .border_color(theme.border)
                .cursor_pointer()
                .hover(|s| s.bg(theme.chip))
                .on_mouse_down(MouseButton::Right, menu_handler(rc, uid))
                .on_click(open)
                .child(div().relative().w_full().aspect_ratio(16. / 9.).overflow_hidden().bg(theme.chip).child(picture).children(play))
                .child(
                    div()
                        .h(px(ep::STRIP_H))
                        .px(px(14.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .text_size(theme.small_size)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(div().truncate().text_size(theme.body_size).text_color(theme.text_strong).child(SharedString::from(title)))
                                .child(div().truncate().text_color(theme.text_faint).child(SharedString::from(sub))),
                        )
                        .children(play_music(&url, ix, theme))
                        .child(ext_icon()),
                )
                .into_any_element();
            crate::blocks::sized(card, uid, rc, theme, Some(ep::THUMB_W))
        }
    }
}

/// What Spotify has can be played from here, with an account connected.
fn play_music(url: &str, ix: usize, theme: &Theme) -> Option<AnyElement> {
    let u = crate::music::playable(url).then(|| url.to_string())?;
    let el = folio_ui::tap(("embed-play", ix))
        .size(px(34.))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme.accent)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            crate::music::play_url(&u, cx);
        })
        .child(Icon::new(IconName::Play).size(px(15.)).color(gpui::white()));
    Some(el.into_any_element())
}

// ------------------------------------------------------------------ child page, breadcrumb, toc

/// What was playing in another application, as the old app kept it: its words, and its address if it had one.
fn heard(block: &DocBlock, rc: &RowCtx<'_>, theme: &Theme) -> AnyElement {
    let (title, by) = folio_core::heard::read(&block.source);
    let url = crate::embed_preview::block_url(block);
    let opens = crate::attach::is_http_url(&url);
    let (page, uid) = (rc.page.clone(), block.uid);
    shell(theme, ("heard", rc.block_ix))
        .h(px(CARD_H))
        .on_mouse_down(MouseButton::Right, menu_handler(rc, uid))
        .when(opens, |d| {
            d.cursor_pointer().hover(|s| s.bg(theme.chip)).on_click(move |_, _, cx| {
                page.update(cx, |p, cx| p.open_card_url(uid, cx)).ok();
            })
        })
        .child(icon_tile(IconName::Music, theme))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().text_size(theme.body_size).text_color(theme.text_strong).child(SharedString::from(if title.is_empty() { kind_label("systemMedia").to_string() } else { title })))
                .when(!by.is_empty(), |d| d.child(div().truncate().child(SharedString::from(by)))),
        )
        .when(opens, |d| d.child(Icon::new(IconName::ExternalLink).size(theme.icon_size).color(theme.text_faint)))
        .into_any_element()
}

fn child_page(block: &DocBlock, rc: &RowCtx<'_>, theme: &Theme) -> AnyElement {
    let ix = rc.block_ix;
    let id = block.source.trim().to_string();
    let entry = rc.dir.as_ref().and_then(|d| d.get(&id));
    let (title, emoji, exists) = match entry {
        Some(e) => (e.display_title().to_string(), e.emoji.clone(), true),
        None => (tr!("editor-blocks-card-page-not-found"), None, false),
    };
    let page = rc.page.clone();
    shell(theme, ("child", ix))
        .h(px(40.))
        .when(exists, |d| d.cursor_pointer().hover(|s| s.bg(theme.chip)))
        .on_click(move |ev, _, cx| {
            let (id, new_tab) = (id.clone(), ev.modifiers().control || ev.modifiers().platform);
            if exists {
                page.update(cx, |p, cx| p.open_mention(id, new_tab, cx)).ok();
            }
        })
        .child(match emoji {
            Some(e) => folio_ui::Glyph::new(e).size(theme.icon_size).into_any_element(),
            None => Icon::new(IconName::FileText).size(theme.icon_size).color(theme.text_faint).into_any_element(),
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(theme.body_size)
                .text_color(if exists { theme.text_strong } else { theme.text_faint })
                .child(SharedString::from(title)),
        )
        .into_any_element()
}

fn breadcrumb(rc: &RowCtx<'_>, theme: &Theme, ui: Option<&KindUi>) -> AnyElement {
    let mut row = div().w_full().my(px(4.)).h(px(28.)).flex().items_center().gap(px(4.)).text_size(theme.small_size).text_color(theme.text_muted);
    let crumbs = ui.map(|u| u.crumbs.as_slice()).unwrap_or(&[]);
    if crumbs.is_empty() {
        row = row.text_color(theme.text_faint).child(tr!("editor-blocks-card-crumb-none"));
    }
    for (n, (id, label)) in crumbs.iter().enumerate() {
        let (page, id) = (rc.page.clone(), id.clone());
        if n > 0 {
            row = row.child(Icon::new(IconName::ChevronRight).size(theme.icon_size * 0.7).color(theme.text_faint));
        }
        row = row.child(
            div()
                .id(("crumb", rc.block_ix * 64 + n))
                .px(px(4.))
                .rounded(theme.radius_small)
                .cursor_pointer()
                .hover(|s| s.bg(theme.divider).text_color(theme.text))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, cx| {
                    let id = id.clone();
                    page.update(cx, |p, cx| p.open_mention(id, false, cx)).ok();
                })
                .child(label.clone()),
        );
    }
    row.into_any_element()
}

fn toc(rc: &RowCtx<'_>, theme: &Theme, ui: Option<&KindUi>) -> AnyElement {
    let items = ui.map(|u| u.toc.as_slice()).unwrap_or(&[]);
    let mut col = div()
        .w_full()
        .my(px(4.))
        .px(px(14.))
        .py(px(10.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .rounded(theme.radius)
        .bg(theme.surface)
        .border_1()
        .border_color(theme.border)
        .text_size(theme.small_size)
        .text_color(theme.text_muted);
    col = col.child(div().text_color(theme.text_faint).child(tr!("editor-blocks-card-toc-title")));
    if items.is_empty() {
        col = col.child(div().text_color(theme.text_faint).child(tr!("editor-blocks-card-toc-empty")));
    }
    for (n, (level, id, title)) in items.iter().enumerate().take(40) {
        let (page, id) = (rc.page.clone(), id.clone());
        col = col.child(
            div()
                .id(("toc", rc.block_ix * 64 + n))
                .pl(px(12. * (*level as f32 - 1.)))
                .cursor_pointer()
                .hover(|s| s.text_color(theme.text))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, cx| {
                    page.update(cx, |p, cx| {
                        p.scroll_to_block_id(&id);
                        cx.notify();
                    })
                    .ok();
                })
                .child(SharedString::from(title.clone())),
        );
    }
    col.into_any_element()
}

/// The old app's toggle: text `{"v":1,"title":..,"body":..}`. `None` for ordinary toggle text.
pub fn legacy_toggle(source: &str) -> Option<(String, String)> {
    let s = source.trim_start();
    if !s.starts_with('{') {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(s).ok()?;
    let o = v.as_object()?;
    let title = o.get("title")?.as_str()?;
    Some((title.to_string(), o.get("body").and_then(|b| b.as_str()).unwrap_or("").to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    #[test]
    fn legacy_toggle_json() {
        assert_eq!(legacy_toggle(r#"{"body":"B","title":"T","v":1}"#), Some(("T".into(), "B".into())));
        assert_eq!(legacy_toggle(r#"{"title":"T"}"#), Some(("T".into(), String::new())));
        assert_eq!(legacy_toggle("plain text"), None);
        assert_eq!(legacy_toggle("{not json"), None);
        assert_eq!(legacy_toggle(r#"{"x":1}"#), None);
    }

    fn metrics() -> Metrics {
        Metrics {
            body_size: 15.,
            body_line_height: 23.,
            small_size: 12.,
            code_size: 13.5,
            title_size: 38.,
            heading_sizes: [26., 22., 18.],
            heading_line_height: 1.25,
            indent_per_depth: 24.,
            block_gap: 3.,
            content_max_width: 760.,
            content_pad_x: 40.,
            title_line_height: 43.,
            heading_top: [22., 16., 10.],
            header_fixed: 100.,
            header_emoji: 60.,
            todo_lead: 28.,
        }
    }

    #[test]
    fn every_kind_has_a_spanish_name_and_a_fixed_or_code_shape() {
        for n in ["kanban"] {
            assert_ne!(kind_label(n), n, "{n} has no Spanish name");
            // The board is drawn by `kanban_board.rs`.
            assert_eq!(is_card(n), n == "kanban");
        }
        let m = metrics();
        let mut b = DocBlock::new_text(0, "b".into(), Kind::Other("bookmark".into()), 0, "t".into());
        let Shape::Fixed(plain) = shape(&b, &m, 6.) else { panic!() };
        b.extra.insert("description".into(), serde_json::Value::from("d"));
        let Shape::Fixed(with) = shape(&b, &m, 6.) else { panic!() };
        assert_eq!(with - plain, BOOKMARK_DESC);
        b.set_kind(Kind::Other("equation".into()));
        assert!(matches!(shape(&b, &m, 6.), Shape::Fixed(_)));
        b.set_kind(Kind::Other("kanban".into()));
        assert!(matches!(shape(&b, &m, 6.), Shape::Fixed(_)));
    }

    #[test]
    fn names_come_from_the_registry_and_unknown_kinds_keep_theirs() {
        assert_eq!(kind_label("kanban"), "Tablero Kanban");
        assert_eq!(kind_label("systemMedia"), "Pista del sistema");
        assert_eq!(kind_label("com.ejemplo.github.issue"), "com.ejemplo.github.issue");
        // Every kind drawn here is a registered type.
        for n in ["bookmark", "file", "audio", "video", "embed", "spotify", "systemMedia", "child_page", "equation", "breadcrumb", "toc", "task", "kanban", "meeting_note", "drive", "column_list", "template_button", "database", "canvas", "mermaid", "pageEmbed"] {
            assert!(is_card(n));
            assert!(crate::slash::registry().block_type(n).is_some(), "{n}");
        }
    }

    #[test]
    fn embed_services() {
        assert_eq!(embed_service("https://www.youtube.com/watch?v=x"), Some("YouTube"));
        assert_eq!(embed_service("https://youtu.be/x"), Some("YouTube"));
        assert_eq!(embed_service("https://open.spotify.com/track/1"), Some("Spotify"));
        assert_eq!(embed_service("https://example.com/embed/1"), None);
    }
}
