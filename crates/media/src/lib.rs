//! Video and audio played by what each system brings: Media Foundation on Windows, AVFoundation on macOS, GStreamer on
//! Linux and the browser's own player on the web. The sound goes out by itself; the pictures are asked for with
//! [`Movie::frame`]. Nothing here waits: it is used from the interface's thread, and only from it.

use std::path::PathBuf;

#[cfg_attr(windows, path = "sys/windows.rs")]
#[cfg_attr(target_os = "macos", path = "sys/macos.rs")]
#[cfg_attr(target_os = "linux", path = "sys/linux.rs")]
#[cfg_attr(target_arch = "wasm32", path = "sys/web.rs")]
#[cfg_attr(not(any(windows, target_os = "macos", target_os = "linux", target_arch = "wasm32")), path = "sys/none.rs")]
mod sys;

/// Pictures never come larger than this.
pub const MAX_WIDTH: u32 = 1920;
pub const MAX_HEIGHT: u32 = 1080;

pub enum Source {
    File(PathBuf),
    /// For a browser, that has no files.
    Bytes(Vec<u8>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The system has no player (a Linux without GStreamer, a Windows «N»).
    NoPlayer,
    /// It cannot play this file.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Loading,
    Ready,
    Failed(Problem),
}

/// Four bytes a pixel: blue, green, red and alpha.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

pub struct Movie {
    sys: sys::Player,
    playing: bool,
}

impl Movie {
    pub fn open(source: Source) -> Result<Self, Problem> {
        Ok(Self { sys: sys::Player::open(source)?, playing: false })
    }

    pub fn state(&mut self) -> State {
        self.sys.state()
    }

    /// From the beginning, when it had ended.
    pub fn play(&mut self) {
        if self.ended() {
            self.seek_ms(0);
        }
        self.playing = true;
        self.sys.play();
    }

    pub fn pause(&mut self) {
        self.playing = false;
        self.sys.pause();
    }

    pub fn is_playing(&mut self) -> bool {
        self.playing = self.playing && !self.ended();
        self.playing
    }

    fn ended(&mut self) -> bool {
        self.sys.ended()
    }

    pub fn duration_ms(&self) -> i64 {
        self.sys.duration_ms().max(0)
    }

    pub fn position_ms(&self) -> i64 {
        self.sys.position_ms().max(0)
    }

    pub fn seek_ms(&mut self, ms: i64) {
        let ms = ms.clamp(0, self.duration_ms());
        self.sys.seek_ms(ms);
    }

    /// From half to double.
    pub fn set_speed(&mut self, speed: f32) {
        self.sys.set_speed(speed.clamp(0.5, 2.));
    }

    /// From 0 to 1.
    pub fn set_volume(&mut self, volume: f32) {
        self.sys.set_volume(volume.clamp(0., 1.));
    }

    /// The picture of now, if it is not the one given before.
    pub fn frame(&mut self) -> Option<Frame> {
        self.sys.frame()
    }
}

/// The largest size with the same shape that fits.
#[allow(dead_code)]
fn fitted(w: u32, h: u32) -> (u32, u32) {
    let k = (MAX_WIDTH as f64 / w.max(1) as f64).min(MAX_HEIGHT as f64 / h.max(1) as f64).min(1.);
    (((w as f64 * k) as u32).max(1), ((h as f64 * k) as u32).max(1))
}

#[cfg(test)]
mod tests {
    #[test]
    fn large_pictures_keep_their_shape() {
        assert_eq!(super::fitted(640, 360), (640, 360));
        assert_eq!(super::fitted(3840, 2160), (1920, 1080));
        assert_eq!(super::fitted(1080, 1920), (607, 1080));
    }
}
