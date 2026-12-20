//! The file, audio and video blocks: what they store and how their size and type are told.
//!
//! The old app keeps the attachment in the block's `url` (`attachments/<name>` in a v1 vault,
//! `attachments/<hash>.<ext>` once the store has it) and leaves `text` empty; blocks made here
//! also put the file name in `text` so the card can show it before the store has answered.
//! Pure logic, no GPUI.

use folio_i18n::tr;
use folio_ui::IconName;
use serde_json::Value;

use crate::model::DocBlock;

/// Last path segment of an address or path (query and fragment dropped).
pub fn name_of(addr: &str) -> String {
    let a = addr.split(['?', '#']).next().unwrap_or("");
    a.rsplit(['/', '\\']).next().unwrap_or("").to_string()
}

/// Lowercase extension of a file name, without the dot.
pub fn extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 8 => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// Which block kind a file of this name becomes when dropped: audio and video by extension,
/// anything else a plain file block.
pub fn kind_for_name(name: &str) -> &'static str {
    match extension(name).as_str() {
        "mp3" | "wav" | "ogg" | "oga" | "m4a" | "aac" | "flac" | "opus" | "wma" => "audio",
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" | "wmv" => "video",
        _ => "file",
    }
}

/// Icon of a file by extension.
pub fn icon_for(name: &str) -> IconName {
    match kind_for_name(name) {
        "audio" => IconName::Music,
        "video" => IconName::Video,
        _ => match extension(name).as_str() {
            "pdf" | "doc" | "docx" | "txt" | "md" | "rtf" | "odt" | "xls" | "xlsx" | "csv" | "ppt" | "pptx" => IconName::FileText,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" => IconName::Image,
            "zip" | "rar" | "7z" | "tar" | "gz" => IconName::Folder,
            _ => IconName::File,
        },
    }
}

/// "12 B", "3,4 KB", "1,2 MB", "2,0 GB" (Spanish decimal comma, one decimal from KB up).
pub fn human_size(bytes: u64) -> String {
    const U: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return tr!("common-size-bytes", n = bytes);
    }
    let mut v = bytes as f64 / 1024.;
    let mut i = 0;
    while v >= 1024. && i < U.len() - 1 {
        v /= 1024.;
        i += 1;
    }
    let n = folio_i18n::decimal(v, 1);
    match i {
        0 => tr!("common-size-kb", n = n),
        1 => tr!("common-size-mb", n = n),
        2 => tr!("common-size-gb", n = n),
        _ => format!("{n} {}", U[i]),
    }
}

/// "3:07" or "1:02:03" from seconds.
pub fn clock(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// A stored duration (`duration` in seconds or `durationMs`), if the block has one. The old app
/// stores none; this reads what other tools may have written.
pub fn duration_secs(b: &DocBlock) -> Option<u64> {
    let num = |k: &str| b.extra.get(k).and_then(Value::as_f64).filter(|v| *v >= 0. && v.is_finite());
    num("durationMs").map(|ms| (ms / 1000.) as u64).or_else(|| num("duration").map(|s| s as u64))
}

/// The name a card shows: the block text when it has one, else the file name of the address.
pub fn display_name(b: &DocBlock) -> String {
    let t = b.source.trim();
    if !t.is_empty() {
        return t.to_string();
    }
    name_of(b.extra.get("url").and_then(Value::as_str).unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    #[test]
    fn names_and_extensions() {
        assert_eq!(name_of("attachments/informe final.pdf"), "informe final.pdf");
        assert_eq!(name_of("C:\\docs\\a.txt"), "a.txt");
        assert_eq!(name_of("https://x.org/v/clip.mp4?t=3#x"), "clip.mp4");
        assert_eq!(name_of(""), "");
        assert_eq!(extension("Foto.PNG"), "png");
        assert_eq!(extension(".bashrc"), "");
        assert_eq!(extension("sin"), "");
        assert_eq!(extension("a.tar.gz"), "gz");
    }

    #[test]
    fn kind_by_extension() {
        assert_eq!(kind_for_name("a.MP3"), "audio");
        assert_eq!(kind_for_name("a.mkv"), "video");
        assert_eq!(kind_for_name("a.pdf"), "file");
        assert_eq!(kind_for_name("noext"), "file");
        assert_eq!(icon_for("a.pdf"), IconName::FileText);
        assert_eq!(icon_for("a.mp3"), IconName::Music);
        assert_eq!(icon_for("a.bin"), IconName::File);
    }

    #[test]
    fn sizes_and_clock() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(1023), "1023 B");
        assert_eq!(human_size(1536), "1,5 KB");
        assert_eq!(human_size(5 * 1024 * 1024), "5,0 MB");
        assert_eq!(human_size(3 * 1024 * 1024 * 1024), "3,0 GB");
        assert_eq!(clock(7), "0:07");
        assert_eq!(clock(187), "3:07");
        assert_eq!(clock(3723), "1:02:03");
    }

    #[test]
    fn stored_duration_and_display_name() {
        let mut b = DocBlock::new_text(0, "b".into(), Kind::Other("audio".into()), 0, String::new());
        assert_eq!(duration_secs(&b), None);
        assert_eq!(display_name(&b), "");
        b.extra.insert("url".into(), Value::from("attachments/nota.mp3"));
        assert_eq!(display_name(&b), "nota.mp3");
        b.extra.insert("durationMs".into(), Value::from(61_500));
        assert_eq!(duration_secs(&b), Some(61));
        b.source = "Mi nota".into();
        assert_eq!(display_name(&b), "Mi nota");
    }
}
