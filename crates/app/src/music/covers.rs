//! The covers that are seen, read away from the interface and kept in memory only.

use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use folio_music::system::Art;
use folio_ui::prelude::*;
use folio_ui::{Tokens, mix};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Hsla, Pixels, RenderImage, div, img, px};

use super::{Music, Pic};

const AT_ONCE: usize = 6;
const KEPT: usize = 260;

type Key = (u64, u32);

enum State {
    Loading,
    Ready(Arc<RenderImage>, Hsla),
    Failed,
}

#[derive(Default)]
pub struct Covers {
    all: HashMap<Key, State>,
    /// The ones used last, at the end.
    order: VecDeque<Key>,
    waiting: Vec<(Key, Pic)>,
    running: usize,
}

fn key(p: &Pic, side: u32) -> Option<Key> {
    let mut h = std::hash::DefaultHasher::new();
    match p {
        Pic::Web(c) => c.at(side)?.hash(&mut h),
        Pic::Here(Art::File(f)) => f.hash(&mut h),
        Pic::Here(Art::Bytes(b)) => b.hash(&mut h),
        _ => return None,
    }
    Some((h.finish(), side))
}

/// The picture and its colour, for what is behind it.
fn read(p: &Pic, side: u32) -> Option<(Arc<RenderImage>, Hsla)> {
    let bytes = match p {
        Pic::Web(c) => folio_music::spotify::picture(c.at(side)?).ok()?,
        Pic::Here(Art::File(f)) => {
            let len = std::fs::metadata(f).ok()?.len();
            (len < 16 << 20).then(|| std::fs::read(f).ok())??
        }
        Pic::Here(Art::Bytes(b)) => b.to_vec(),
        _ => return None,
    };
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(6000), Some(6000));
    r.limits(limits);
    let i = r.decode().ok()?.resize_to_fill(side, side, image::imageops::FilterType::CatmullRom);
    let mut buf = i.into_rgba8();
    let mut sum = [0u64; 3];
    buf.chunks_exact(4).for_each(|p| (0..3).for_each(|c| sum[c] += u64::from(p[c])));
    let n = (side as f32 * side as f32 * 255.).max(1.);
    let mut tint = Hsla::from(gpui::Rgba { r: sum[0] as f32 / n, g: sum[1] as f32 / n, b: sum[2] as f32 / n, a: 1. });
    (tint.s, tint.l) = ((tint.s * 1.4).min(0.75), tint.l.clamp(0.32, 0.55));
    buf.chunks_exact_mut(4).for_each(|p| {
        p[3] = 255;
        p.swap(0, 2);
    });
    Some((Arc::new(RenderImage::new(smallvec::SmallVec::from_elem(image::Frame::new(buf), 1))), tint))
}

impl Covers {
    pub fn clear(&mut self, cx: &mut App) {
        for (_, s) in self.all.drain() {
            if let State::Ready(i, _) = s {
                cx.drop_image(i, None);
            }
        }
        self.order.clear();
        self.waiting.clear();
    }
}

impl Music {
    /// `side`: device pixels.
    fn cover(&mut self, p: &Pic, side: u32, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        let k = key(p, side)?;
        let c = &mut self.covers;
        match c.all.get(&k) {
            Some(State::Ready(i, _)) => {
                if c.order.back() != Some(&k) {
                    c.order.retain(|o| *o != k);
                    c.order.push_back(k);
                }
                Some(i.clone())
            }
            Some(_) => None,
            None => {
                c.all.insert(k, State::Loading);
                c.waiting.push((k, p.clone()));
                self.read_covers(cx);
                None
            }
        }
    }

    /// The colour of a cover that is already there.
    pub(super) fn tint(&self, p: &Pic, side: u32) -> Option<Hsla> {
        match self.covers.all.get(&key(p, side)?)? {
            State::Ready(_, t) => Some(*t),
            _ => None,
        }
    }

    /// The last one asked for goes first: it is the one being looked at.
    fn read_covers(&mut self, cx: &mut Context<Self>) {
        while self.covers.running < AT_ONCE {
            let Some((k, p)) = self.covers.waiting.pop() else { return };
            self.covers.running += 1;
            cx.spawn(async move |this, cx| {
                let r = cx.background_spawn(async move { read(&p, k.1) }).await;
                this.update(cx, |this, cx| {
                    let c = &mut this.covers;
                    c.running -= 1;
                    // (disconnected meanwhile: it is not kept)
                    if let Some(s) = c.all.get_mut(&k) {
                        *s = match r {
                            Some((i, tint)) => {
                                c.order.push_back(k);
                                State::Ready(i, tint)
                            }
                            None => State::Failed,
                        };
                    }
                    while c.order.len() > KEPT {
                        if let Some(old) = c.order.pop_front()
                            && let Some(State::Ready(i, _)) = c.all.remove(&old)
                        {
                            cx.drop_image(i, None);
                        }
                    }
                    this.read_covers(cx);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }
}

/// (few sizes: the same picture serves for those that are close)
pub fn pixels(side: Pixels, scale: f32) -> u32 {
    ((f32::from(side) * scale / 32.).ceil() as u32 * 32).max(32)
}

/// A square cover, or its place while there is none.
pub fn cover(m: &Entity<Music>, p: &Pic, side: Pixels, radius: Pixels, t: &Tokens, scale: f32, cx: &mut App) -> gpui::Div {
    let want = pixels(side, scale);
    let image = m.update(cx, |m, cx| m.cover(p, want, cx));
    let inside: AnyElement = match image {
        Some(i) => img(i).size_full().rounded(radius).into_any_element(),
        None => div()
            .size_full()
            .rounded(radius)
            .flex()
            .items_center()
            .justify_center()
            .bg(mix(t.accent, t.surface_sunken, 0.22))
            .child(Icon::new(IconName::Music).size((side * 0.38).clamp(px(12.), px(64.))).color(t.accent_text))
            .into_any_element(),
    };
    div().size(side).flex_none().rounded(radius).overflow_hidden().child(inside)
}

/// «Canciones que te gustan», which has no cover.
pub fn liked(side: Pixels, radius: Pixels, t: &Tokens) -> gpui::Div {
    let bg = gpui::linear_gradient(135., gpui::linear_color_stop(mix(gpui::white(), t.accent, 0.12), 0.), gpui::linear_color_stop(mix(gpui::black(), t.accent, 0.45), 1.));
    div().size(side).flex_none().rounded(radius).bg(bg).flex().items_center().justify_center().child(Icon::new(IconName::HeartFilled).size(side * 0.4).color(gpui::white()))
}
