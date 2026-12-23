//! A meeting's recording as a file: cut it to a stretch (`Recortar audio`) and copy it out (`Exportar ›
//! Audio`). Both read through any `Read + Seek` (a plain file or the notebook's decrypting reader), a
//! piece at a time, so an hour of audio is never held in memory.

use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use folio_meeting::wav;

/// How much is copied at once.
const PIECE: usize = 256 * 1024;

/// Write `from_ms..to_ms` of the 16-bit WAV in `src` to a new WAV at `dest`. Returns the new length in
/// milliseconds. The ends are clamped to the recording; an empty stretch is an error.
pub fn cut_wav(mut src: impl Read + Seek, from_ms: i64, to_ms: i64, dest: &Path) -> io::Result<i64> {
    let l = wav::layout(&mut src)?;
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
    let mut out = wav::WavWriter::create(dest, l.channels, l.rate)?;
    let mut left = (b - a) * frame;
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

/// Copy the whole recording to `dest` (through a temporary file next to it, so a failed copy leaves
/// nothing half written).
pub fn export(mut src: impl Read + Seek, dest: &Path) -> io::Result<u64> {
    src.seek(SeekFrom::Start(0))?;
    let tmp = dest.with_extension("wav.part");
    let r = (|| {
        let mut f = folio_store::fs::File::create(&tmp)?;
        let n = io::copy(&mut src, &mut f)?;
        f.flush()?;
        f.sync_all()?;
        Ok(n)
    })();
    match r {
        Ok(n) => {
            folio_store::fs::rename(&tmp, dest)?;
            Ok(n)
        }
        Err(e) => {
            let _ = folio_store::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// A file name for the exported audio from the meeting's title (no characters a file system refuses).
pub fn file_name(title: &str) -> String {
    let clean: String = title.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{}.wav", if clean.is_empty() { folio_i18n::tr!("meet-audio-default-name") } else { clean })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One second of a 1 kHz-rate stereo ramp: sample k of channel c is `k * 2 + c`.
    fn ramp() -> Vec<u8> {
        let samples: Vec<i16> = (0..1000).flat_map(|k| [k * 2, k * 2 + 1]).map(|v| v as i16).collect();
        wav::encode_i16(2, 1000, &samples)
    }

    #[test]
    fn a_stretch_is_cut_to_the_frame() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("cut.wav");
        assert_eq!(cut_wav(io::Cursor::new(ramp()), 250, 400, &dest).unwrap(), 150);
        let (ch, rate, s) = wav::read_i16(&dest).unwrap();
        assert_eq!((ch, rate, s.len()), (2, 1000, 300));
        assert_eq!((s[0], s[1], s[299]), (500, 501, 799), "starts at frame 250, ends before 400");
        assert_eq!(cut_wav(io::Cursor::new(ramp()), 900, 5_000, &dest).unwrap(), 100, "clamped to the end");
        assert!(cut_wav(io::Cursor::new(ramp()), 400, 400, &dest).is_err());
    }

    #[test]
    fn export_copies_and_names_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("x.wav");
        let data = ramp();
        export(io::Cursor::new(data.clone()), &dest).unwrap();
        assert_eq!(folio_store::fs::read(&dest).unwrap(), data);
        assert!(!dir.path().join("x.wav.part").exists());
        assert_eq!(file_name("Revisión: Q4 / ventas"), "Revisión Q4 ventas.wav");
        assert_eq!(file_name("  "), "Reunión.wav");
    }
}
