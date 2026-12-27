//! WAV files: 16-bit PCM writing (whole files written atomically, and a streaming writer whose header
//! is fixed at the end), reading of PCM 8/16/24/32-bit and 32-bit float (plain or extensible header),
//! and header repair from the file length after a crash.

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// Decoded audio: interleaved samples in -1..=1.
#[derive(Clone, Debug, PartialEq)]
pub struct Wav {
    pub rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
}

impl Wav {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1) as usize
    }

    /// Channel `c` (0-based) as mono; a missing channel is silence.
    pub fn channel(&self, c: usize) -> Vec<f32> {
        let n = self.channels.max(1) as usize;
        if c >= n {
            return vec![0.0; self.frames()];
        }
        self.samples.iter().skip(c).step_by(n).copied().collect()
    }

    /// All channels averaged.
    pub fn mono(&self) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.frames());
        crate::dsp::downmix_to_mono(&self.samples, self.channels as usize, &mut out);
        out
    }

    /// Mono at `rate` Hz.
    pub fn mono_at(&self, rate: u32) -> Vec<f32> {
        let m = self.mono();
        if self.rate == rate {
            return m;
        }
        let mut r = crate::dsp::Resampler::new(self.rate, rate);
        let mut out = Vec::new();
        r.process(&m, &mut out);
        // flush the resampler's tail with silence
        r.process(&vec![0.0; 64], &mut out);
        out.truncate((m.len() as u64 * rate as u64 / self.rate as u64) as usize);
        out
    }
}

fn header(channels: u16, rate: u32, data_bytes: u32) -> [u8; 44] {
    let mut h = [0u8; 44];
    let block = channels as u32 * 2;
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&data_bytes.saturating_add(36).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes());
    h[22..24].copy_from_slice(&channels.to_le_bytes());
    h[24..28].copy_from_slice(&rate.to_le_bytes());
    h[28..32].copy_from_slice(&(rate * block).to_le_bytes());
    h[32..34].copy_from_slice(&(block as u16).to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    h
}

/// The bytes of a 16-bit PCM WAV file.
pub fn encode_i16(channels: u16, rate: u32, samples: &[i16]) -> Vec<u8> {
    let mut v = Vec::with_capacity(44 + samples.len() * 2);
    v.extend_from_slice(&header(channels, rate, (samples.len() * 2) as u32));
    for s in samples {
        v.extend_from_slice(&s.to_le_bytes());
    }
    v
}

/// Write a whole file so that it is either complete or absent: a temporary file, flushed to disk,
/// then renamed over `path`.
pub fn write_atomic(path: &Path, channels: u16, rate: u32, samples: &[i16]) -> io::Result<()> {
    let tmp = path.with_extension("wav.tmp");
    {
        let mut f = File::create(&tmp)?;
        f.write_all(&encode_i16(channels, rate, samples))?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

/// A 16-bit PCM file written as it goes; [`WavWriter::finish`] puts the real sizes in the header.
pub struct WavWriter {
    f: BufWriter<File>,
    channels: u16,
    rate: u32,
    bytes: u64,
}

impl WavWriter {
    pub fn create(path: &Path, channels: u16, rate: u32) -> io::Result<Self> {
        let mut f = BufWriter::new(File::create(path)?);
        f.write_all(&header(channels, rate, 0))?;
        Ok(Self { f, channels, rate, bytes: 0 })
    }

    pub fn write(&mut self, samples: &[i16]) -> io::Result<()> {
        for s in samples {
            self.f.write_all(&s.to_le_bytes())?;
        }
        self.bytes += samples.len() as u64 * 2;
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<u64> {
        let data = self.bytes.min(u32::MAX as u64 - 36) as u32;
        self.f.seek(SeekFrom::Start(0))?;
        self.f.write_all(&header(self.channels, self.rate, data))?;
        self.f.flush()?;
        self.f.get_ref().sync_all()?;
        Ok(self.bytes)
    }
}

/// Fix the RIFF and data sizes of a 16-bit file from its length (a writer killed before `finish`).
/// Returns the data bytes now declared.
pub fn repair(path: &Path) -> io::Result<u64> {
    let mut f = OpenOptions::new().read(true).write(true).open(path)?;
    let len = f.metadata()?.len();
    let mut head = [0u8; 44];
    f.read_exact(&mut head)?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" || &head[36..40] != b"data" {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not a simple 16-bit WAV file"));
    }
    let block = u16::from_le_bytes([head[32], head[33]]).max(1) as u64;
    let data = ((len - 44) / block * block).min(u32::MAX as u64 - 36);
    f.seek(SeekFrom::Start(4))?;
    f.write_all(&((data + 36) as u32).to_le_bytes())?;
    f.seek(SeekFrom::Start(40))?;
    f.write_all(&(data as u32).to_le_bytes())?;
    f.sync_all()?;
    Ok(data)
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

/// Decode a WAV file in memory.
pub fn decode(b: &[u8]) -> io::Result<Wav> {
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(bad("not a WAV file"));
    }
    let mut at = 12;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    while at + 8 <= b.len() {
        let id = &b[at..at + 4];
        let size = u32::from_le_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]) as usize;
        let body = at + 8;
        if id == b"fmt " {
            if body + 16 > b.len() {
                return Err(bad("short fmt chunk"));
            }
            let mut tag = u16::from_le_bytes([b[body], b[body + 1]]);
            let channels = u16::from_le_bytes([b[body + 2], b[body + 3]]);
            let rate = u32::from_le_bytes([b[body + 4], b[body + 5], b[body + 6], b[body + 7]]);
            let bits = u16::from_le_bytes([b[body + 14], b[body + 15]]);
            if tag == 0xFFFE && size >= 40 && body + 26 <= b.len() {
                // WAVE_FORMAT_EXTENSIBLE: the real format is the first two bytes of the sub-format GUID.
                tag = u16::from_le_bytes([b[body + 24], b[body + 25]]);
            }
            fmt = Some((tag, channels, rate, bits));
        } else if id == b"data" {
            let (tag, channels, rate, bits) = fmt.ok_or_else(|| bad("data before fmt"))?;
            if channels == 0 || rate == 0 {
                return Err(bad("no channels or no rate"));
            }
            // A size of 0 or past the end (a writer that never finished): read to the end of the file.
            let end = if size == 0 || body + size > b.len() { b.len() } else { body + size };
            let d = &b[body..end];
            let samples: Vec<f32> = match (tag, bits) {
                (1, 8) => d.iter().map(|&x| (x as f32 - 128.0) / 128.0).collect(),
                (1, 16) => d.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect(),
                (1, 24) => d.chunks_exact(3).map(|c| (i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32 / 8_388_608.0).collect(),
                (1, 32) => d.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32 / 2_147_483_648.0).collect(),
                (3, 32) => d.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect(),
                _ => return Err(bad(&format!("unsupported WAV format {tag} / {bits} bits"))),
            };
            let whole = samples.len() / channels as usize * channels as usize;
            let mut samples = samples;
            samples.truncate(whole);
            return Ok(Wav { rate, channels, samples });
        }
        at = body + size + (size & 1);
    }
    Err(bad("no data chunk"))
}

/// Where the samples of a WAV file are, found by reading only its header (no audio is loaded).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub rate: u32,
    pub channels: u16,
    pub bits: u16,
    /// Format tag (1 = PCM, 3 = float; the extensible tag is resolved).
    pub tag: u16,
    /// Byte offset of the first sample.
    pub data_start: u64,
    /// Bytes of samples (whole frames). A size of 0 or past the end of the stream (a recording that
    /// never got its header fixed) means "up to the end".
    pub data_len: u64,
}

impl Layout {
    pub fn frame_bytes(&self) -> u64 {
        (self.bits as u64 / 8).max(1) * self.channels.max(1) as u64
    }

    pub fn frames(&self) -> u64 {
        self.data_len / self.frame_bytes()
    }
}

/// Read the layout of a WAV stream by walking its chunks with seeks.
pub fn layout<R: Read + Seek>(r: &mut R) -> io::Result<Layout> {
    let len = r.seek(SeekFrom::End(0))?;
    r.seek(SeekFrom::Start(0))?;
    let mut h = [0u8; 12];
    r.read_exact(&mut h).map_err(|_| bad("not a WAV file"))?;
    if &h[0..4] != b"RIFF" || &h[8..12] != b"WAVE" {
        return Err(bad("not a WAV file"));
    }
    let mut at = 12u64;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    while at + 8 <= len {
        r.seek(SeekFrom::Start(at))?;
        let mut c = [0u8; 8];
        r.read_exact(&mut c)?;
        let size = u32::from_le_bytes([c[4], c[5], c[6], c[7]]) as u64;
        let body = at + 8;
        if &c[0..4] == b"fmt " {
            let mut f = [0u8; 40];
            let n = size.min(40) as usize;
            if n < 16 || body + n as u64 > len {
                return Err(bad("short fmt chunk"));
            }
            r.read_exact(&mut f[..n])?;
            let mut tag = u16::from_le_bytes([f[0], f[1]]);
            if tag == 0xFFFE && n >= 26 {
                tag = u16::from_le_bytes([f[24], f[25]]);
            }
            fmt = Some((tag, u16::from_le_bytes([f[2], f[3]]), u32::from_le_bytes([f[4], f[5], f[6], f[7]]), u16::from_le_bytes([f[14], f[15]])));
        } else if &c[0..4] == b"data" {
            let (tag, channels, rate, bits) = fmt.ok_or_else(|| bad("data before fmt"))?;
            if channels == 0 || rate == 0 || bits == 0 {
                return Err(bad("no channels or no rate"));
            }
            let end = if size == 0 || body + size > len { len } else { body + size };
            let mut l = Layout { rate, channels, bits, tag, data_start: body, data_len: 0 };
            l.data_len = (end - body) / l.frame_bytes() * l.frame_bytes();
            return Ok(l);
        }
        at = body + size + (size & 1);
    }
    Err(bad("no data chunk"))
}
pub fn read(path: &Path) -> io::Result<Wav> {
    decode(&std::fs::read(path)?)
}

/// 16-bit samples of a file written by this module (fast path for the session's own segments).
pub fn read_i16(path: &Path) -> io::Result<(u16, u32, Vec<i16>)> {
    let b = std::fs::read(path)?;
    if b.len() < 44 || &b[0..4] != b"RIFF" || &b[36..40] != b"data" || u16::from_le_bytes([b[34], b[35]]) != 16 {
        let w = decode(&b)?;
        return Ok((w.channels, w.rate, w.samples.iter().map(|&x| crate::dsp::to_i16(x)).collect()));
    }
    let channels = u16::from_le_bytes([b[22], b[23]]);
    let rate = u32::from_le_bytes([b[24], b[25], b[26], b[27]]);
    let s = b[44..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>();
    let whole = s.len() / channels.max(1) as usize * channels.max(1) as usize;
    let mut s = s;
    s.truncate(whole);
    Ok((channels, rate, s))
}

/// Write `from_ms..to_ms` of the 16-bit WAV in `src` to a new WAV at `dest`. Returns the new length in
/// milliseconds. The ends are clamped to the recording; an empty stretch is an error.
pub fn cut_wav(mut src: impl Read + Seek, from_ms: i64, to_ms: i64, dest: &Path) -> io::Result<i64> {
    let l = layout(&mut src)?;
    if l.tag != 1 || l.bits != 16 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, folio_i18n::tr!("meet-audio-only-wav16")));
    }
    let frame = u64::from(l.channels) * 2;
    let end = src.seek(SeekFrom::End(0))?;
    let data_len = if l.data_len == 0 || l.data_start + l.data_len > end { end.saturating_sub(l.data_start) } else { l.data_len };
    let frames = data_len / frame;
    let at = |ms: i64| ((ms.max(0) as u64) * u64::from(l.rate) / 1000).min(frames);
    let (a, b) = (at(from_ms), at(to_ms));
    if b <= a {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, folio_i18n::tr!("meet-audio-empty-range")));
    }
    src.seek(SeekFrom::Start(l.data_start + a * frame))?;
    let mut out = WavWriter::create(dest, l.channels, l.rate)?;
    let mut left = (b - a) * frame;
    /// How much is copied at once.
    const PIECE: usize = 256 * 1024;
    let mut buf = vec![0u8; PIECE];
    let mut samples: Vec<i16> = Vec::with_capacity(PIECE / 2);
    while left > 0 {
        let n = (left as usize).min(PIECE);
        src.read_exact(&mut buf[..n])?;
        samples.clear();
        samples.extend(buf[..n].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])));
        out.write(&samples)?;
        left -= n as u64;
    }
    out.finish()?;
    Ok(((b - a) * 1000 / u64::from(l.rate)) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_reads_back_16_bit() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.wav");
        let s: Vec<i16> = (0..3200).map(|i| ((i % 100) * 300 - 15000) as i16).collect();
        write_atomic(&p, 2, 16_000, &s).unwrap();
        assert!(!p.with_extension("wav.tmp").exists());
        let w = read(&p).unwrap();
        assert_eq!((w.rate, w.channels, w.frames()), (16_000, 2, 1600));
        assert_eq!(read_i16(&p).unwrap().2, s);
        assert_eq!(w.channel(1).len(), 1600);
        assert_eq!(w.channel(5), vec![0.0; 1600]);
    }

    #[test]
    fn a_streaming_writer_killed_before_finish_is_repaired() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("b.wav");
        let mut w = WavWriter::create(&p, 1, 16_000).unwrap();
        w.write(&[1, 2, 3, 4, 5]).unwrap();
        drop(w); // no finish: header says 0 bytes
        // decoding is tolerant anyway
        assert_eq!(read(&p).unwrap().frames(), 5);
        assert_eq!(repair(&p).unwrap(), 10);
        let b = std::fs::read(&p).unwrap();
        assert_eq!(u32::from_le_bytes([b[40], b[41], b[42], b[43]]), 10);
        let mut w = WavWriter::create(&p, 1, 8_000).unwrap();
        w.write(&[7; 8]).unwrap();
        assert_eq!(w.finish().unwrap(), 16);
        assert_eq!(read(&p).unwrap().rate, 8_000);
    }

    #[test]
    fn reads_float_24_bit_and_extensible_files_and_resamples() {
        // 32-bit float, extensible header, 48 kHz stereo
        let frames = 4800usize;
        let mut data = Vec::new();
        for i in 0..frames {
            let v = (i as f32 / 10.0).sin() * 0.5;
            data.extend_from_slice(&v.to_le_bytes());
            data.extend_from_slice(&(-v).to_le_bytes());
        }
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&((4 + 8 + 40 + 8 + data.len()) as u32).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&40u32.to_le_bytes());
        b.extend_from_slice(&0xFFFEu16.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&48_000u32.to_le_bytes());
        b.extend_from_slice(&(48_000u32 * 8).to_le_bytes());
        b.extend_from_slice(&8u16.to_le_bytes());
        b.extend_from_slice(&32u16.to_le_bytes());
        b.extend_from_slice(&22u16.to_le_bytes());
        b.extend_from_slice(&32u16.to_le_bytes());
        b.extend_from_slice(&3u32.to_le_bytes());
        b.extend_from_slice(&3u16.to_le_bytes()); // sub-format: IEEE float
        b.extend_from_slice(&[0u8; 14]);
        b.extend_from_slice(b"LIST");
        b.extend_from_slice(&4u32.to_le_bytes());
        b.extend_from_slice(b"INFO");
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(data.len() as u32).to_le_bytes());
        b.extend_from_slice(&data);
        let w = decode(&b).unwrap();
        assert_eq!((w.rate, w.channels, w.frames()), (48_000, 2, frames));
        assert!(w.mono().iter().all(|x| x.abs() < 1e-6), "opposite channels cancel");
        assert_eq!(w.channel(0).len(), frames);
        assert_eq!(w.mono_at(16_000).len(), 1600);
        // 24-bit PCM
        let mut b24 = encode_i16(1, 16_000, &[]);
        b24[34] = 24;
        b24[32] = 3;
        b24.extend_from_slice(&[0x00, 0x00, 0x40, 0x00, 0x00, 0xC0]);
        let w = decode(&b24).unwrap();
        assert_eq!(w.samples, vec![0.5, -0.5]);
        assert!(decode(b"RIFF....WAVEjunk").is_err());
    }

    #[test]
    fn layout_finds_the_samples_without_reading_them_and_survives_a_wrong_data_size() {
        let s: Vec<i16> = (0..1000).collect();
        let good = encode_i16(1, 16_000, &s);
        let l = layout(&mut std::io::Cursor::new(&good)).unwrap();
        assert_eq!((l.rate, l.channels, l.bits, l.tag, l.data_start, l.data_len, l.frames()), (16_000, 1, 16, 1, 44, 2000, 1000));
        // crash-recovered: size 0, and size larger than the file, and an odd trailing byte
        for size in [0u32, 0xFFFF_FFFF, 5_000_000] {
            let mut b = good.clone();
            b[40..44].copy_from_slice(&size.to_le_bytes());
            b.push(7);
            let l = layout(&mut std::io::Cursor::new(&b)).unwrap();
            assert_eq!((l.data_start, l.frames()), (44, 1000), "size {size}");
        }
        // an extra chunk before data (odd-sized, padded) moves the offset
        let mut b = good[..36].to_vec();
        b.extend_from_slice(b"LIST\x03\0\0\0abc\0");
        b.extend_from_slice(&good[36..]);
        assert_eq!(layout(&mut std::io::Cursor::new(&b)).unwrap().data_start, 44 + 12);
        assert!(layout(&mut std::io::Cursor::new(b"RIFF....WAVEjunk".to_vec())).is_err());
        assert!(layout(&mut std::io::Cursor::new(Vec::new())).is_err());
    }}
