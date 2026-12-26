//! The browser's player, out of sight: it plays the sound and each picture is copied from it through a canvas.

use js_sys::{Array, Uint8Array};
use wasm_bindgen::JsCast;
use web_sys::{Blob, CanvasRenderingContext2d, HtmlCanvasElement, HtmlVideoElement, Url};

use crate::{Frame, Problem, Source, State};

pub struct Player {
    video: HtmlVideoElement,
    url: String,
    brush: Option<(HtmlCanvasElement, CanvasRenderingContext2d)>,
    /// The time of the last picture given.
    last: f64,
}

impl Player {
    pub fn open(source: Source) -> Result<Self, Problem> {
        let make = || {
            let page = web_sys::window()?.document()?;
            let far = matches!(source, Source::Url(_));
            let url = match &source {
                Source::Bytes(bytes) => Url::create_object_url_with_blob(&Blob::new_with_u8_array_sequence(&Array::of1(&Uint8Array::from(&bytes[..]))).ok()?).ok()?,
                Source::Url(url) => url.clone(),
                Source::File(_) => return None,
            };
            let video: HtmlVideoElement = page.create_element("video").ok()?.dyn_into().ok()?;
            video.set_preload("auto");
            video.set_attribute("playsinline", "").ok()?;
            // Without this its pictures cannot be taken out of the player.
            if far {
                video.set_attribute("crossorigin", "anonymous").ok()?;
            }
            video.set_src(&url);
            let canvas: HtmlCanvasElement = page.create_element("canvas").ok()?.dyn_into().ok()?;
            let brush = canvas.get_context("2d").ok().flatten().and_then(|c| c.dyn_into().ok()).map(|c| (canvas, c));
            Some(Self { video, url, brush, last: -1. })
        };
        make().ok_or(Problem::NoPlayer)
    }

    pub fn state(&mut self) -> State {
        if self.video.error().is_some() {
            State::Failed(Problem::Unknown)
        } else if self.video.ready_state() >= 2 {
            State::Ready
        } else {
            State::Loading
        }
    }

    pub fn play(&mut self) {
        // What it answers (a promise) only says when it starts.
        drop(self.video.play());
    }

    pub fn pause(&mut self) {
        drop(self.video.pause());
    }

    pub fn ended(&self) -> bool {
        self.video.ended()
    }

    pub fn duration_ms(&self) -> i64 {
        let s = self.video.duration();
        if s.is_finite() { (s * 1000.) as i64 } else { 0 }
    }

    pub fn position_ms(&self) -> i64 {
        (self.video.current_time() * 1000.) as i64
    }

    pub fn seek_ms(&mut self, ms: i64) {
        self.video.set_current_time(ms as f64 / 1000.);
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.video.set_default_playback_rate(speed.into());
        self.video.set_playback_rate(speed.into());
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.video.set_volume(f64::from(volume).powi(3));
    }

    pub fn frame(&mut self) -> Option<Frame> {
        let (w, h) = (self.video.video_width(), self.video.video_height());
        let now = self.video.current_time();
        if self.video.ready_state() < 2 || self.video.seeking() || w == 0 || h == 0 || now == self.last {
            return None;
        }
        self.last = now;
        let (w, h) = crate::fitted(w, h);
        let (canvas, brush) = self.brush.as_ref()?;
        if (canvas.width(), canvas.height()) != (w, h) {
            canvas.set_width(w);
            canvas.set_height(h);
        }
        brush.draw_image_with_html_video_element_and_dw_and_dh(&self.video, 0., 0., w.into(), h.into()).ok()?;
        let mut bgra = brush.get_image_data(0., 0., w.into(), h.into()).ok()?.data().0;
        bgra.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        Some(Frame { width: w, height: h, bgra })
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.pause();
        self.video.set_src("");
        Url::revoke_object_url(&self.url).ok();
    }
}
