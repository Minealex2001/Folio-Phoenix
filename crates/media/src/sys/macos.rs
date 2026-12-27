//! AVFoundation: an `AVPlayer` plays the sound and an `AVPlayerItemVideoOutput` gives the pictures.
//! <https://developer.apple.com/documentation/avfoundation/avplayeritemvideooutput>

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_av_foundation::{AVPlayer, AVPlayerActionAtItemEnd, AVPlayerItem, AVPlayerItemStatus, AVPlayerItemVideoOutput};
use objc2_core_media::CMTime;
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

use crate::{Frame, Problem, Source, State};

/// Thousandths of a second.
const SCALE: i32 = 1000;

pub struct Player {
    player: Retained<AVPlayer>,
    item: Retained<AVPlayerItem>,
    output: Retained<AVPlayerItemVideoOutput>,
    playing: bool,
    speed: f32,
}

fn ms(t: CMTime) -> i64 {
    // SAFETY: only reads the value given.
    let s = unsafe { t.seconds() };
    if s.is_finite() { (s * 1000.) as i64 } else { 0 }
}

impl Player {
    pub fn open(source: Source) -> Result<Self, Problem> {
        let main = MainThreadMarker::new().ok_or(Problem::NoPlayer)?;
        // SAFETY: on the main thread, with objects made here.
        unsafe {
            let url = match source {
                Source::File(path) => NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy())),
                Source::Url(url) => NSURL::URLWithString(&NSString::from_str(&url)).ok_or(Problem::Unknown)?,
                Source::Bytes(_) => return Err(Problem::Unknown),
            };
            let item = AVPlayerItem::initWithURL(AVPlayerItem::alloc(main), &url);
            // The Core Video key is a CFString, that is an NSString too.
            let key: &NSString = &*(kCVPixelBufferPixelFormatTypeKey as *const _ as *const NSString);
            let format = NSNumber::new_u32(kCVPixelFormatType_32BGRA);
            let look = NSDictionary::<NSString, AnyObject>::from_slices::<NSString>(&[key], &[&*format as &AnyObject]);
            let output = AVPlayerItemVideoOutput::initWithPixelBufferAttributes(AVPlayerItemVideoOutput::alloc(), Some(&look));
            item.addOutput(&output);
            let player = AVPlayer::initWithPlayerItem(AVPlayer::alloc(main), Some(&item));
            player.setActionAtItemEnd(AVPlayerActionAtItemEnd::Pause);
            Ok(Self { player, item, output, playing: false, speed: 1. })
        }
    }

    pub fn state(&mut self) -> State {
        match unsafe { self.item.status() } {
            AVPlayerItemStatus::ReadyToPlay => State::Ready,
            AVPlayerItemStatus::Failed => State::Failed(Problem::Unknown),
            _ => State::Loading,
        }
    }

    pub fn play(&mut self) {
        self.playing = true;
        unsafe { self.player.setRate(self.speed) };
    }

    pub fn pause(&mut self) {
        self.playing = false;
        unsafe { self.player.pause() };
    }

    pub fn ended(&self) -> bool {
        let all = self.duration_ms();
        // (it stops by itself at the end)
        all > 0 && self.position_ms() >= all - 20 && unsafe { self.player.rate() } == 0.
    }

    pub fn duration_ms(&self) -> i64 {
        ms(unsafe { self.item.duration() })
    }

    pub fn position_ms(&self) -> i64 {
        ms(unsafe { self.player.currentTime() })
    }

    pub fn seek_ms(&mut self, at: i64) {
        unsafe {
            let zero = CMTime::new(0, SCALE);
            self.player.seekToTime_toleranceBefore_toleranceAfter(CMTime::new(at, SCALE), zero, zero);
        }
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.speed = speed;
        if self.playing {
            unsafe { self.player.setRate(speed) };
        }
    }

    pub fn set_volume(&mut self, volume: f32) {
        unsafe { self.player.setVolume(volume.powi(3)) };
    }

    pub fn frame(&mut self) -> Option<Frame> {
        unsafe {
            let now = self.player.currentTime();
            if !self.output.hasNewPixelBufferForItemTime(now) {
                return None;
            }
            let buffer = self.output.copyPixelBufferForItemTime_itemTimeForDisplay(now, std::ptr::null_mut())?;
            read(&buffer)
        }
    }
}

/// The picture, half as large as many times as needed.
///
/// # Safety
/// `buffer` has to be of 32-bit BGRA.
unsafe fn read(buffer: &CVPixelBuffer) -> Option<Frame> {
    let (w, h, row) = (CVPixelBufferGetWidth(buffer), CVPixelBufferGetHeight(buffer), CVPixelBufferGetBytesPerRow(buffer));
    if w == 0 || h == 0 {
        return None;
    }
    unsafe {
        if CVPixelBufferLockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly) != 0 {
            return None;
        }
        let from = CVPixelBufferGetBaseAddress(buffer) as *const u8;
        let step = w.div_ceil(crate::MAX_WIDTH as usize).max(h.div_ceil(crate::MAX_HEIGHT as usize)).max(1);
        let (width, height) = (w / step, h / step);
        let mut bgra = Vec::with_capacity(width * height * 4);
        if !from.is_null() {
            for y in 0..height {
                let line = std::slice::from_raw_parts(from.add(y * step * row), w * 4);
                if step == 1 {
                    bgra.extend_from_slice(line);
                } else {
                    line.chunks_exact(4).step_by(step).take(width).for_each(|p| bgra.extend_from_slice(p));
                }
            }
        }
        CVPixelBufferUnlockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly);
        (bgra.len() == width * height * 4).then_some(Frame { width: width as u32, height: height as u32, bgra })
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            self.player.pause();
            self.player.replaceCurrentItemWithPlayerItem(None);
        }
    }
}
