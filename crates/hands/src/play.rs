//! Samples to the speakers. The device is open only while there is something to play.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, SampleFormat, SizedSample, StreamConfig};

use crate::Failed;

/// What gives the next sample; `None`: there is no more.
pub(crate) type Source = Box<dyn FnMut() -> Option<f32> + Send>;

/// Something that sounds. Dropping it closes the device.
pub(crate) struct Playing {
    _stream: cpal::Stream,
    /// The source gave the last one, or the device is gone.
    pub over: Arc<AtomicBool>,
}

/// There is somewhere to play.
#[cfg(windows)]
pub(crate) fn there() -> bool {
    cpal::default_host().default_output_device().is_some()
}

/// The rate and the samples, in mono, of a WAV of 16 bits.
#[cfg(any(windows, test))]
pub(crate) fn wav(b: &[u8]) -> Option<(u32, Vec<f32>)> {
    let u16_at = |i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?));
    let u32_at = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    if b.get(..4)? != b"RIFF" || b.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut at, mut kind) = (12, None);
    loop {
        let (id, len) = (b.get(at..at + 4)?, u32_at(at + 4)? as usize);
        let body = at + 8;
        if id == b"fmt " {
            kind = Some((u16_at(body + 2)?.max(1) as usize, u32_at(body + 4)?, u16_at(body + 14)?));
        } else if id == b"data" {
            let (channels, rate, bits) = kind?;
            let data = &b[body..body.saturating_add(len).min(b.len())];
            let frame = |f: &[u8]| f.as_chunks().0.iter().map(|s| i16::from_le_bytes(*s) as f32 / 32768.).sum::<f32>() / channels as f32;
            return (bits == 16 && rate > 0).then(|| (rate, data.chunks_exact(2 * channels).map(frame).collect()));
        }
        at = body.checked_add(len + len % 2)?;
    }
}

/// Mono, at `rate` or at the one of the device (`None`), which `source` is told.
pub(crate) fn play(rate: Option<u32>, source: impl FnOnce(u32) -> Source) -> Result<Playing, Failed> {
    let device = cpal::default_host().default_output_device().ok_or(Failed::NotHere)?;
    let its = device.default_output_config().map_err(other)?;
    let format = its.sample_format();
    let mut config: StreamConfig = its.into();
    if let Some(r) = rate {
        config.sample_rate = r;
    }
    let source = source(config.sample_rate);
    match format {
        SampleFormat::F32 => run::<f32>(&device, config, source),
        SampleFormat::I16 => run::<i16>(&device, config, source),
        SampleFormat::I32 => run::<i32>(&device, config, source),
        SampleFormat::I24 => run::<cpal::I24>(&device, config, source),
        SampleFormat::F64 => run::<f64>(&device, config, source),
        SampleFormat::U8 => run::<u8>(&device, config, source),
        f => Err(Failed::Other(format!("sample format {f}"))),
    }
}

fn other(e: cpal::Error) -> Failed {
    match e.kind() {
        cpal::ErrorKind::DeviceNotAvailable | cpal::ErrorKind::HostUnavailable => Failed::NotHere,
        cpal::ErrorKind::PermissionDenied => Failed::Refused,
        _ => Failed::Other(e.to_string()),
    }
}

fn run<T: SizedSample + FromSample<f32>>(device: &Device, config: StreamConfig, mut source: Source) -> Result<Playing, Failed> {
    let over = Arc::new(AtomicBool::new(false));
    let (o, broken) = (over.clone(), over.clone());
    let channels = config.channels.max(1) as usize;
    let stream = device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                for frame in data.chunks_mut(channels) {
                    let next = if o.load(Relaxed) { None } else { source() };
                    if next.is_none() {
                        o.store(true, Relaxed);
                    }
                    frame.fill(T::from_sample(next.unwrap_or(0.)));
                }
            },
            move |e| match e.kind() {
                cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied | cpal::ErrorKind::DeviceChanged => {}
                _ => {
                    folio_log::warn("hands: the sound device failed", &[("error", folio_log::err(&e))]);
                    broken.store(true, Relaxed);
                }
            },
            Some(Duration::from_secs(2)),
        )
        .map_err(other)?;
    stream.play().map_err(other)?;
    Ok(Playing { _stream: stream, over })
}

/// A sound to its end; at most a few seconds, so that a device that does not answer is not kept.
pub(crate) fn whole(make: impl FnOnce(u32) -> Vec<f32>) -> Result<(), Failed> {
    let mut long = Duration::ZERO;
    let p = play(None, |rate| {
        let s = make(rate);
        long = Duration::from_secs_f32(s.len() as f32 / rate as f32);
        let mut s = s.into_iter();
        Box::new(move || s.next())
    })?;
    let end = Instant::now() + long + Duration::from_secs(1);
    while !p.over.load(Relaxed) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    // What the device still has.
    std::thread::sleep(Duration::from_millis(200));
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_wav() {
        let mut b = b"RIFF\0\0\0\0WAVELIST\x03\0\0\0abc\0fmt \x10\0\0\0\x01\0\x02\0".to_vec();
        b.extend(16_000u32.to_le_bytes());
        b.extend([0; 6]);
        b.extend(16u16.to_le_bytes());
        b.extend(b"data\xff\xff\0\0");
        b.extend([0, 0x40, 0, 0x20, 0, 0, 0, 0, 9]);
        assert_eq!(super::wav(&b), Some((16_000, vec![0.375, 0.])));
        assert_eq!(super::wav(b"RIFF"), None);
    }
}
