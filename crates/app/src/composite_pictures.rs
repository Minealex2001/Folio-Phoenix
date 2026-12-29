//! The pictures inside columns, template buttons and documents (`composite_view.rs`): where they come from and
//! how they are drawn. A picture on the web asks before it is brought, as on the page.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use folio_i18n::tr;
use folio_ui::{Icon, IconName};
use gpui::prelude::*;
use gpui::{AnyElement, Context, ObjectFit, SharedString, div, px, relative};

use crate::attach;
use crate::composite_view::{CompositeEvent, CompositeView};
use crate::image::{self, Source};
use crate::model::{DocBlock, Kind};
use crate::page_ext::{ImgState, image_key};
use crate::theme::Theme;
use crate::writer::WriterHandle;

#[derive(Default)]
pub struct Pictures {
    writer: Option<WriterHandle>,
    cache_dir: Option<PathBuf>,
    remote_auto: bool,
    allowed: HashSet<String>,
    states: HashMap<String, ImgState>,
    arrivals: attach::Arrivals,
}

impl CompositeView {
    /// Where the pictures inside are read from, and whether those on the web load by themselves.
    pub fn set_pictures(&mut self, writer: Option<WriterHandle>, cache_dir: Option<PathBuf>, remote_auto: bool, cx: &mut Context<Self>) {
        let p = &mut self.pictures;
        if p.writer.is_some() == writer.is_some() && p.cache_dir == cache_dir && p.remote_auto == remote_auto {
            return;
        }
        (p.writer, p.cache_dir, p.remote_auto) = (writer, cache_dir, remote_auto);
        p.states.retain(|_, s| matches!(s, ImgState::Ready { .. }));
        cx.notify();
    }

    /// Ask for the pictures that are not here yet.
    pub(crate) fn want_pictures(&mut self, cx: &mut Context<Self>) {
        if self.pictures.writer.is_none() {
            return;
        }
        if self.pictures.arrivals.news() {
            self.pictures.states.retain(|k, s| attach::is_http_url(k) || !matches!(s, ImgState::Broken(_) | ImgState::Awaited));
        }
        let sources: Vec<Source> = self.inner_blocks().filter(|b| matches!(b.kind, Kind::Image)).map(|b| image::resolve(&b.source, &b.extra).source).collect();
        for src in sources {
            let Some(key) = image_key(&src).filter(|k| !self.pictures.states.contains_key(k)) else { continue };
            let p = &mut self.pictures;
            if matches!(&src, Source::Remote(u) if !p.remote_auto && !p.allowed.contains(u)) {
                p.states.insert(key, ImgState::RemoteOff);
                continue;
            }
            p.states.insert(key.clone(), ImgState::Loading);
            let (writer, cache) = (p.writer.clone(), p.cache_dir.clone());
            let since = attach::Arrivals::now();
            cx.spawn(async move |this, cx| {
                let got = cx
                    .background_spawn(async move {
                        match &src {
                            Source::Remote(url) => attach::fetch_remote(url, cache.as_deref()),
                            _ => attach::fetch(&src, writer.as_ref()),
                        }
                    })
                    .await;
                this.update(cx, |v, cx| {
                    let state = match got {
                        Ok(l) => ImgState::Ready { image: l.image, size: l.size },
                        Err(e) if e.is::<attach::Absent>() && attach::awaited(&format!("attachments/{key}")) => ImgState::Awaited,
                        Err(e) => {
                            crate::trace!("inner picture: {e:#}");
                            ImgState::Broken(folio_i18n::tr_static!("editor-blocks-image-failed").into())
                        }
                    };
                    if !matches!(state, ImgState::Ready { .. }) && !attach::is_http_url(&key) && since.stale() {
                        v.pictures.states.remove(&key);
                    } else {
                        v.pictures.states.insert(key, state);
                    }
                    cx.emit(CompositeEvent::Resized);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    pub(crate) fn picture_part(&self, b: &DocBlock, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let r = image::resolve(&b.source, &b.extra);
        let state = image_key(&r.source).and_then(|k| self.pictures.states.get(&k));
        let card = |icon: IconName, title: SharedString| {
            div()
                .w_full()
                .min_h(px(44.))
                .px(px(10.))
                .py(px(6.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(theme.radius)
                .bg(theme.surface)
                .border_1()
                .border_dashed()
                .border_color(theme.border)
                .text_size(theme.small_size)
                .text_color(theme.text_muted)
                .child(Icon::new(icon).size(theme.icon_size).color(theme.text_faint))
                .child(div().flex_1().min_w_0().child(title))
        };
        match (&r.source, state) {
            (Source::Remote(url), Some(ImgState::RemoteOff)) => {
                let (u, host) = (url.clone(), crate::paste::host_of(url).unwrap_or(url).to_string());
                card(IconName::ExternalLink, tr!("editor-blocks-remote-image", host = host.as_str()).into())
                    .id(("inner-remote", b.uid as usize))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.divider))
                    .child(div().flex_none().text_color(theme.text).child(tr!("editor-blocks-load-image")))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.pictures.allowed.insert(u.clone());
                        v.pictures.states.remove(&u);
                        cx.notify();
                    }))
                    .into_any_element()
            }
            (_, Some(ImgState::Ready { image, size })) => {
                let (w, h) = size.map_or((16., 9.), |(w, h)| (w.max(1) as f32, h.max(1) as f32));
                let caption = image::caption(&r, &b.extra);
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .w(relative(image::width_factor(&b.extra)))
                            .aspect_ratio(w / h)
                            .max_h(px(image::MAX_HEIGHT))
                            .rounded(theme.radius)
                            .overflow_hidden()
                            .child(gpui::img(image.clone()).size_full().object_fit(ObjectFit::Contain)),
                    )
                    .when(!caption.is_empty(), |d| d.child(div().text_size(theme.small_size).text_color(theme.text_muted).child(SharedString::from(caption))))
                    .into_any_element()
            }
            (_, Some(ImgState::Broken(_))) => card(IconName::TriangleAlert, folio_i18n::tr_static!("editor-blocks-image-failed").into()).into_any_element(),
            (_, Some(ImgState::Awaited)) => card(IconName::RefreshCw, folio_i18n::tr_static!("editor-blocks-awaited").into()).into_any_element(),
            // (nobody said where from: a description, a preview)
            (_, None) => card(IconName::Image, crate::block_cards::kind_label("image").to_string().into()).into_any_element(),
            _ => div()
                .w_full()
                .aspect_ratio(16. / 9.)
                .rounded(theme.radius)
                .bg(theme.surface)
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(IconName::LoaderCircle).size(theme.icon_size * 1.4).color(theme.text_faint).spin(true))
                .into_any_element(),
        }
    }
}
