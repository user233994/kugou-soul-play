//! Independently implemented local LRC/enhanced-LRC and embedded text lyrics.
use lofty::TaggedFileExt;
use serde::{Deserialize, Serialize};
use std::{fs, io::Read, path::Path};
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Word {
    pub start_ms: u64,
    pub text: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub start_ms: u64,
    pub text: String,
    pub words: Vec<Word>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub lines: Vec<Line>,
    pub plain_text: String,
    pub offset_ms: i64,
    pub source: String,
    pub warnings: Vec<String>,
}
pub fn timestamp(value: &str) -> Option<u64> {
    let parts: Vec<_> = value.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let digits = |s: &str| -> Option<u64> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            None
        } else {
            s.parse().ok()
        }
    };
    let (seconds, fraction) = parts.last()?.split_once('.').unwrap_or((parts.last()?, ""));
    let seconds = digits(seconds)?;
    if seconds >= 60 || fraction.len() > 3 {
        return None;
    }
    let millis = if fraction.is_empty() {
        0
    } else {
        digits(fraction)? * 10u64.pow(3 - fraction.len() as u32)
    };
    let minutes = digits(parts[parts.len() - 2])?;
    if parts.len() == 3 && minutes >= 60 {
        return None;
    }
    let hours = if parts.len() == 3 {
        digits(parts[0])?
    } else {
        0
    };
    hours
        .checked_mul(3600)?
        .checked_add(minutes.checked_mul(60)?)?
        .checked_add(seconds)?
        .checked_mul(1000)?
        .checked_add(millis)
        .filter(|t| *t <= 7 * 24 * 3600 * 1000)
}
fn words(text: &str) -> (String, Vec<Word>) {
    let mut result = String::new();
    let mut segments: Vec<Word> = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let before = &rest[..open];
        result.push_str(before);
        if let Some(last) = segments.last_mut() {
            last.text.push_str(before);
        }
        let candidate = &rest[open + 1..];
        if let Some(close) = candidate.find('>') {
            if let Some(t) = timestamp(&candidate[..close]) {
                if segments.last().is_none_or(|s| s.start_ms <= t) {
                    segments.push(Word {
                        start_ms: t,
                        text: String::new(),
                    });
                    rest = &candidate[close + 1..];
                    continue;
                }
            }
        }
        result.push('<');
        if let Some(last) = segments.last_mut() {
            last.text.push('<');
        }
        rest = candidate;
    }
    result.push_str(rest);
    if let Some(last) = segments.last_mut() {
        last.text.push_str(rest);
    }
    (result, segments)
}
pub fn parse(text: &str) -> Result<Document, String> {
    if text.len() > MAX_BYTES {
        return Err("Lyrics exceed 2 MiB".into());
    }
    let mut doc = Document::default();
    let mut plain = Vec::new();
    let mut tags = 0usize;
    let mut expanded = 0usize;
    let mut expanded_words = 0usize;
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        let mut metadata = false;
        while let Some(candidate) = rest.strip_prefix('[') {
            let Some(end) = candidate.find(']') else {
                break;
            };
            let tag = &candidate[..end];
            if let Some(t) = timestamp(tag) {
                stamps.push(t);
                tags += 1;
            } else if let Some((key, value)) = tag.split_once(':') {
                if key.eq_ignore_ascii_case("offset") {
                    if let Ok(offset) = value.trim().parse::<i64>() {
                        doc.offset_ms = offset.clamp(-600_000, 600_000);
                    }
                    metadata = true;
                } else if ["ti", "ar", "al", "by", "re", "ve", "length", "id"]
                    .contains(&key.to_ascii_lowercase().as_str())
                {
                    metadata = true;
                } else {
                    break;
                }
            } else {
                break;
            }
            rest = &candidate[end + 1..];
        }
        if tags > 20_000 {
            return Err("Too many lyric timestamps".into());
        }
        if !stamps.is_empty() {
            let first = stamps[0];
            let (content, segments) = words(rest.trim());
            expanded_words =
                expanded_words.saturating_add(segments.len().saturating_mul(stamps.len()));
            if expanded_words > 100_000 {
                return Err("Too many word timestamps".into());
            }
            expanded = expanded.saturating_add(content.len().saturating_mul(stamps.len()));
            if expanded > MAX_BYTES * 2 {
                return Err("Expanded lyrics exceed size limit".into());
            }
            for t in stamps {
                let shifted = segments
                    .iter()
                    .map(|w| Word {
                        start_ms: w.start_ms.saturating_add(t).saturating_sub(first),
                        text: w.text.clone(),
                    })
                    .collect();
                doc.lines.push(Line {
                    start_ms: t,
                    text: content.clone(),
                    words: shifted,
                });
            }
        } else if !metadata && !raw.trim().is_empty() {
            plain.push(raw.trim().to_string());
        }
    }
    doc.lines.sort_by_key(|l| l.start_ms);
    if doc.lines.is_empty() {
        doc.plain_text = plain.join("\n");
    }
    if doc.lines.is_empty() && doc.plain_text.is_empty() {
        doc.warnings.push("No lyric text found".into());
    }
    Ok(doc)
}
pub fn decode(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > MAX_BYTES {
        return Err("Lyrics exceed 2 MiB".into());
    }
    let decoded = if let Some(v) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        String::from_utf8(v.to_vec()).map_err(|_| "Invalid UTF-8".to_string())?
    } else if let Some(v) = bytes.strip_prefix(&[0xff, 0xfe]) {
        let (s, errors) = encoding_rs::UTF_16LE.decode_without_bom_handling(v);
        if errors {
            return Err("Invalid UTF-16".into());
        }
        s.into_owned()
    } else if let Some(v) = bytes.strip_prefix(&[0xfe, 0xff]) {
        let (s, errors) = encoding_rs::UTF_16BE.decode_without_bom_handling(v);
        if errors {
            return Err("Invalid UTF-16".into());
        }
        s.into_owned()
    } else if let Ok(s) = std::str::from_utf8(bytes) {
        s.to_string()
    } else {
        let (s, _, errors) = encoding_rs::GB18030.decode(bytes);
        if errors {
            return Err("Cannot decode lyrics; use UTF-8".into());
        }
        s.into_owned()
    };
    if decoded.contains('\0') {
        return Err("Invalid null character".into());
    }
    Ok(decoded)
}
pub fn read_text(path: &Path) -> Result<String, String> {
    let f = fs::File::open(path).map_err(|e| e.to_string())?;
    if f.metadata().map_err(|e| e.to_string())?.len() > MAX_BYTES as u64 {
        return Err("Lyrics exceed 2 MiB".into());
    }
    let mut bytes = Vec::new();
    f.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    decode(&bytes)
}
pub fn load(audio: &Path, imported: &Path) -> Document {
    let mut warnings = Vec::new();
    for (path, label) in [
        (imported.to_path_buf(), "imported"),
        (audio.with_extension("lrc"), "sidecar"),
        (audio.with_extension("LRC"), "sidecar"),
    ] {
        if !path.is_file() {
            continue;
        }
        match read_text(&path).and_then(|s| parse(&s)) {
            Ok(mut d) if !d.lines.is_empty() || !d.plain_text.is_empty() => {
                d.source = label.into();
                d.warnings.extend(warnings);
                return d;
            }
            Ok(_) => warnings.push(format!("{label}: no lyric text")),
            Err(e) => warnings.push(format!("{label}: {e}")),
        }
    }
    let mut plain_candidate = None;
    match lofty::read_from_path(audio) {
        Ok(tagged) => {
            for tag in tagged.tags() {
                for item in tag.items() {
                    let lyric = matches!(item.key(), lofty::ItemKey::Lyrics)
                        || matches!(item.key(), lofty::ItemKey::Unknown(k) if k.eq_ignore_ascii_case("UNSYNCEDLYRICS") || k.eq_ignore_ascii_case("SYNCEDLYRICS"));
                    if !lyric {
                        continue;
                    }
                    if let Some(text) = item.value().text() {
                        match parse(text) {
                            Ok(mut d) if !d.lines.is_empty() => {
                                // Some files contain both an untimed LYRICS tag and timed
                                // SYNCEDLYRICS. Prefer actual synchronization, not tag order.
                                d.source = "embedded".into();
                                d.warnings.extend(warnings);
                                return d;
                            }
                            Ok(mut d) if !d.plain_text.is_empty() && plain_candidate.is_none() => {
                                d.source = "embedded".into();
                                plain_candidate = Some(d);
                            }
                            Err(e) => warnings.push(format!("内嵌歌词读取失败：{e}")),
                            _ => {}
                        }
                    }
                }
            }
        }
        Err(e) => warnings.push(format!("无法读取音频标签：{e}")),
    }
    if let Some(mut d) = plain_candidate {
        d.warnings.extend(warnings);
        return d;
    }

    Document {
        warnings,
        ..Document::default()
    }
}
