//! Subtitle conversion, ported from `mini-converter/src/main/convert/subtitle.ts`.

use crate::data::decode_text_bytes;
use crate::error::AppError;
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const READ_ERROR: &str = "Die Untertiteldatei konnte nicht gelesen werden. Möglicherweise ist sie beschädigt oder hat ein unbekanntes Format.";

static TIMESTAMP_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:(\d+):)?(\d{1,2}):(\d{1,2})(?:\.(\d{1,3}))?$").expect("valid timestamp regex")
});
static TAGS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").expect("valid tags regex"));
static VTT_HEADER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^WEBVTT[^\n]*\n?").expect("valid vtt header regex"));
static VTT_NOTE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?im)^NOTE[\s\S]*?(?:\n{2,}|$)").expect("valid note regex"));
static VTT_STYLE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?im)^STYLE[\s\S]*?(?:\n{2,}|$)").expect("valid style regex"));
static ASS_SECTION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[.*\]$").expect("valid section regex"));
static ASS_FORMAT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^format:").expect("valid format regex"));
static ASS_DIALOGUE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^dialogue:").expect("valid dialogue regex"));
static ASS_OVERRIDE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{[^}]*\}").expect("valid override regex"));
static ASS_NEWLINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\[Nn]").expect("valid newline regex"));
static ASS_HARDSPACE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\h").expect("valid hardspace regex"));
static BLOCK_SPLIT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\n{2,}").expect("valid block regex"));
static NEWLINES_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\n+").expect("valid newline regex"));

#[derive(Clone, Debug, PartialEq)]
struct Cue {
    start: u64,
    end: u64,
    text: String,
}

fn parse_timestamp(raw: &str) -> Option<u64> {
    let cleaned = raw.trim().replace(',', ".");
    let caps = TIMESTAMP_RE.captures(&cleaned)?;
    let hours: u64 = caps.get(1).map_or(Some(0), |m| m.as_str().parse().ok())?;
    let minutes: u64 = caps[2].parse().ok()?;
    let seconds: u64 = caps[3].parse().ok()?;
    let millis: u64 = caps
        .get(4)
        .map(|m| {
            let text = m.as_str();
            format!("{text:0<3}").parse::<u64>().ok()
        })
        .unwrap_or(Some(0))?;
    Some(hours * 3_600_000 + minutes * 60_000 + seconds * 1000 + millis)
}

fn parse_timing(line: &str) -> Option<(u64, u64)> {
    let mut parts = line.split("-->");
    let start = parse_timestamp(parts.next()?)?;
    let rest = parts.next()?;
    let end_raw = rest.trim().split_whitespace().next().unwrap_or("");
    let end = parse_timestamp(end_raw)?;
    Some((start, end))
}

fn parse_srt_like(text: &str) -> Vec<Cue> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut cues = Vec::new();
    for block in BLOCK_SPLIT_RE.split(&normalized) {
        let lines: Vec<&str> = block.split('\n').map(|line| line.trim_end()).collect();
        let Some(timing_index) = lines.iter().position(|line| line.contains("-->")) else {
            continue;
        };
        let Some((start, end)) = parse_timing(lines[timing_index]) else {
            continue;
        };
        let body = TAGS_RE
            .replace_all(&lines[timing_index + 1..].join("\n"), "")
            .trim()
            .to_string();
        cues.push(Cue { start, end, text: body });
    }
    cues
}

fn parse_vtt(text: &str) -> Vec<Cue> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let cleaned = VTT_HEADER_RE.replace(&normalized, "");
    let cleaned = VTT_NOTE_RE.replace_all(&cleaned, "");
    let cleaned = VTT_STYLE_RE.replace_all(&cleaned, "");
    parse_srt_like(&cleaned)
}

fn parse_ass(text: &str) -> Vec<Cue> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut in_events = false;
    let mut fields: Vec<String> = Vec::new();
    let mut cues = Vec::new();

    for raw in normalized.split('\n') {
        let line = raw.trim();
        if ASS_SECTION_RE.is_match(line) {
            in_events = line.to_lowercase() == "[events]";
            continue;
        }
        if !in_events {
            continue;
        }
        if ASS_FORMAT_RE.is_match(line) {
            if let Some(index) = line.find(':') {
                fields = line[index + 1..]
                    .split(',')
                    .map(|field| field.trim().to_lowercase())
                    .collect();
            }
            continue;
        }
        if !ASS_DIALOGUE_RE.is_match(line) {
            continue;
        }
        let Some(colon) = line.find(':') else { continue };
        let payload = line[colon + 1..].trim_start();
        let parts: Vec<&str> = payload.split(',').collect();
        let Some(text_index) = fields.iter().position(|field| field == "text") else {
            continue;
        };
        let Some(start_index) = fields.iter().position(|field| field == "start") else {
            continue;
        };
        let Some(end_index) = fields.iter().position(|field| field == "end") else {
            continue;
        };
        let mut values: Vec<String> = parts
            .iter()
            .take(text_index)
            .map(|part| part.to_string())
            .collect();
        values.push(parts.iter().skip(text_index).copied().collect::<Vec<_>>().join(","));
        let start = values
            .get(start_index)
            .and_then(|value| parse_timestamp(value));
        let end = values.get(end_index).and_then(|value| parse_timestamp(value));
        let (Some(start), Some(end)) = (start, end) else {
            continue;
        };
        let body = values.get(text_index).cloned().unwrap_or_default();
        let body = ASS_OVERRIDE_RE.replace_all(&body, "");
        let body = ASS_NEWLINE_RE.replace_all(&body, "\n");
        let body = ASS_HARDSPACE_RE.replace_all(&body, " ");
        cues.push(Cue {
            start,
            end,
            text: body.trim().to_string(),
        });
    }
    cues
}

fn format_time(ms: u64, separator: char) -> String {
    let total = ms;
    let hours = total / 3_600_000;
    let minutes = (total % 3_600_000) / 60_000;
    let seconds = (total % 60_000) / 1000;
    let millis = total % 1000;
    format!("{hours:02}:{minutes:02}:{seconds:02}{separator}{millis:03}")
}

fn serialize_srt(cues: &[Cue]) -> String {
    cues.iter()
        .enumerate()
        .map(|(index, cue)| {
            format!(
                "{}\n{} --> {}\n{}\n",
                index + 1,
                format_time(cue.start, ','),
                format_time(cue.end, ','),
                cue.text
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn serialize_vtt(cues: &[Cue]) -> String {
    let body = cues
        .iter()
        .map(|cue| {
            format!(
                "{} --> {}\n{}\n",
                format_time(cue.start, '.'),
                format_time(cue.end, '.'),
                cue.text
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!("WEBVTT\n\n{body}")
}

fn serialize_text(cues: &[Cue]) -> String {
    let text = cues
        .iter()
        .map(|cue| NEWLINES_RE.replace_all(&cue.text, " ").trim().to_string())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if text.is_empty() {
        String::new()
    } else {
        format!("{text}\n")
    }
}

/// Convert a subtitle file and return the output path.
pub fn convert_subtitle(
    input_path: &Path,
    input_format: &str,
    target_format: &str,
    base_name: &str,
    out_dir: &Path,
    progress: &dyn Fn(u8, Option<&str>),
) -> Result<PathBuf, AppError> {
    let input = crate::formats::normalize_format(input_format);
    let target = crate::formats::normalize_format(target_format);

    progress(15, Some("Untertitel werden gelesen…"));
    let bytes = std::fs::read(input_path).map_err(|error| AppError::other(error.to_string()))?;
    let text = decode_text_bytes(&bytes);

    let cues = if input == "srt" {
        parse_srt_like(&text)
    } else if input == "ass" {
        parse_ass(&text)
    } else {
        parse_vtt(&text)
    };
    if cues.is_empty() {
        return Err(AppError::user(READ_ERROR));
    }

    progress(55, Some("Untertitel werden umgewandelt…"));
    let output = if target == "srt" {
        serialize_srt(&cues)
    } else if target == "vtt" {
        serialize_vtt(&cues)
    } else if target == "txt" {
        serialize_text(&cues)
    } else {
        return Err(AppError::user(
            "Dieses Untertitelformat wird als Ziel nicht unterstützt.",
        ));
    };

    let destination = out_dir.join(format!("{base_name}.{target}"));
    std::fs::write(&destination, output.as_bytes())
        .map_err(|error| AppError::other(error.to_string()))?;
    progress(100, None);
    Ok(destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_serializes_subtitles() {
        let srt = "1\n00:00:01,000 --> 00:00:02,500\nHallo <i>Welt</i>\n\n2\n00:00:03,000 --> 00:00:04,000\nZweite Zeile\n";
        let cues = parse_srt_like(srt);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text, "Hallo Welt");
        assert_eq!(cues[0].start, 1000);
        assert_eq!(cues[0].end, 2500);
        assert_eq!(serialize_vtt(&cues), "WEBVTT\n\n00:00:01.000 --> 00:00:02.500\nHallo Welt\n\n00:00:03.000 --> 00:00:04.000\nZweite Zeile\n");
        assert_eq!(serialize_text(&cues), "Hallo Welt\nZweite Zeile\n");

        let ass = "[Script Info]\nTitle: Test\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:02.50,Default,,0,0,0,,{\\i1}Hallo\\Nwelt\n";
        let cues = parse_ass(ass);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "Hallo\nwelt");
        assert_eq!(cues[0].start, 1000);
        assert_eq!(cues[0].end, 2500);

        let vtt = "WEBVTT\n\nNOTE Kommentar\n\n00:01.000 --> 00:02.000\nText\n";
        let cues = parse_vtt(vtt);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].start, 1000);
    }
}
