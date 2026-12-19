//! Format catalog, ported from `mini-converter/src/shared/formats.ts`.

pub const MAX_FOLDER_FILES: usize = 200;
pub const MAX_INPUT_PATHS: usize = 400;

pub const CATEGORY_IDS: [&str; 6] = ["visual", "audio", "video", "text", "subtitle", "data"];

pub const VISUAL_INPUTS: &[&str] = &[
    "jpg", "png", "webp", "avif", "gif", "tiff", "bmp", "svg", "heic", "pdf", "tga", "psd", "qoi",
    "pcx", "ppm", "pgm", "pbm", "exr", "hdr", "sgi", "dds", "dpx", "jp2", "jls", "pfm", "pam",
    "wbmp", "xbm", "xpm", "xwd", "fits", "ico",
];
pub const IMAGE_OUTPUTS: &[&str] = &[
    "jpg", "png", "webp", "avif", "tiff", "gif", "bmp", "pdf", "tga", "qoi", "pcx", "ppm", "exr",
    "sgi", "dpx", "jp2", "ico",
];
pub const PDF_OUTPUTS: &[&str] = &[
    "jpg", "png", "webp", "avif", "tiff", "gif", "bmp", "tga", "qoi", "pcx", "ppm", "exr", "sgi",
    "dpx", "jp2",
];
pub const AUDIO_INPUTS: &[&str] = &[
    "mp3", "wav", "ogg", "m4a", "aac", "flac", "opus", "aiff", "wma", "amr", "mka", "ac3", "eac3",
    "ape", "wv", "tta", "caf", "au", "voc", "dsf", "dts", "spx", "mp2",
];
pub const AUDIO_OUTPUTS: &[&str] = &[
    "mp3", "wav", "ogg", "opus", "flac", "m4a", "aac", "aiff", "wma", "ac3", "eac3", "mp2", "mka",
    "caf", "au", "wv", "tta", "spx", "voc",
];
pub const VIDEO_INPUTS: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "flv", "mpg", "mpeg", "3gp", "3g2", "ts",
    "m2ts", "vob", "asf", "ogv", "m2v", "nut", "rm", "ivf", "y4m", "mxf", "dv",
];
pub const VIDEO_OUTPUTS: &[&str] = &[
    "mp4", "mkv", "mov", "webm", "avi", "wmv", "flv", "mpg", "ts", "3gp", "ogv", "gif",
];
pub const TEXT_INPUTS: &[&str] = &[
    "txt", "md", "html", "log", "rtf", "docx", "odt", "epub", "pptx",
];
pub const TEXT_OUTPUTS: &[&str] = &["txt", "md", "html"];
pub const SUBTITLE_INPUTS: &[&str] = &["srt", "vtt", "ass"];
pub const SUBTITLE_OUTPUTS: &[&str] = &["srt", "vtt", "txt"];
pub const DATA_INPUTS: &[&str] = &[
    "json", "jsonl", "yaml", "toml", "xml", "csv", "tsv", "ini", "xlsx",
];
pub const DATA_OUTPUTS: &[&str] = &["json", "jsonl", "yaml", "toml", "xml", "csv", "tsv", "ini", "xlsx"];

const THUMBNAIL_FORMATS: &[&str] = &["jpg", "png", "webp", "avif", "gif", "tiff", "bmp", "svg", "heic"];

/// Extension aliases mapped to canonical names (same entries as `FORMAT_ALIASES` in `src/shared/formats.ts`).
const FORMAT_ALIASES: &[(&str, &str)] = &[
    ("jpeg", "jpg"),
    ("jpe", "jpg"),
    ("jfif", "jpg"),
    ("tif", "tiff"),
    ("heif", "heic"),
    ("apng", "png"),
    ("yml", "yaml"),
    ("oga", "ogg"),
    ("aif", "aiff"),
    ("m4b", "m4a"),
    ("m4r", "m4a"),
    ("aifc", "aiff"),
    ("adts", "aac"),
    ("snd", "au"),
    ("ndjson", "jsonl"),
    ("htm", "html"),
    ("xhtml", "html"),
    ("markdown", "md"),
    ("properties", "ini"),
    ("j2k", "jp2"),
    ("jpx", "jp2"),
    ("jpf", "jp2"),
    ("jpm", "jp2"),
    ("mts", "m2ts"),
    ("m2t", "m2ts"),
    ("ogm", "ogv"),
    ("f4v", "mp4"),
    ("docm", "docx"),
    ("dotx", "docx"),
    ("ott", "odt"),
    ("ssa", "ass"),
];

pub fn is_category(value: &str) -> bool {
    CATEGORY_IDS.contains(&value)
}

pub fn normalize_format(raw: &str) -> String {
    let without_dot = raw.strip_prefix('.').unwrap_or(raw);
    let lower = without_dot.trim().to_lowercase();
    match FORMAT_ALIASES
        .iter()
        .find(|(alias, _)| *alias == lower.as_str())
    {
        Some((_, canonical)) => (*canonical).to_string(),
        None => lower,
    }
}

pub fn category_for_format(format: &str) -> Option<&'static str> {
    let canonical = normalize_format(format);
    for category in CATEGORY_IDS {
        if inputs_for(category).contains(&canonical.as_str()) {
            return Some(category);
        }
    }
    None
}

pub fn inputs_for(category: &str) -> &'static [&'static str] {
    match category {
        "visual" => VISUAL_INPUTS,
        "audio" => AUDIO_INPUTS,
        "video" => VIDEO_INPUTS,
        "text" => TEXT_INPUTS,
        "subtitle" => SUBTITLE_INPUTS,
        "data" => DATA_INPUTS,
        _ => &[],
    }
}

pub fn has_image_thumbnail(format: &str) -> bool {
    THUMBNAIL_FORMATS.contains(&normalize_format(format).as_str())
}

pub fn format_label(format: &str) -> String {
    normalize_format(format).to_uppercase()
}

pub fn output_options_for(category: &str, input_format: &str) -> Vec<&'static str> {
    let input = normalize_format(input_format);
    let pool: Vec<&'static str> = match category {
        "visual" => {
            if input == "gif" {
                IMAGE_OUTPUTS
                    .iter()
                    .chain(VIDEO_OUTPUTS.iter())
                    .copied()
                    .collect()
            } else if input == "pdf" {
                PDF_OUTPUTS.to_vec()
            } else {
                IMAGE_OUTPUTS.to_vec()
            }
        }
        "audio" => AUDIO_OUTPUTS.to_vec(),
        // Videos can also be used as an audio source (for example MP4 -> MP3).
        "video" => VIDEO_OUTPUTS
            .iter()
            .chain(AUDIO_OUTPUTS.iter())
            .copied()
            .collect(),
        "text" => TEXT_OUTPUTS.to_vec(),
        "subtitle" => SUBTITLE_OUTPUTS.to_vec(),
        "data" => DATA_OUTPUTS.to_vec(),
        _ => Vec::new(),
    };
    pool.into_iter().filter(|item| *item != input).collect()
}

const VISUAL_OPEN: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "apng", "webp", "avif", "gif", "tiff", "tif", "bmp",
    "svg", "heic", "heif", "pdf", "tga", "psd", "qoi", "pcx", "ppm", "pgm", "pbm", "exr",
    "hdr", "sgi", "dds", "dpx", "jp2", "j2k", "jpx", "jpf", "jpm", "jls", "pfm", "pam", "wbmp",
    "xbm", "xpm", "xwd", "fits", "ico",
];
const AUDIO_OPEN: &[&str] = &[
    "mp3", "wav", "ogg", "oga", "m4a", "m4b", "m4r", "aac", "adts", "flac", "opus", "aiff",
    "aif", "aifc", "wma", "amr", "mka", "ac3", "eac3", "ape", "wv", "tta", "caf", "au", "snd",
    "voc", "dsf", "dts", "spx", "mp2",
];
const VIDEO_OPEN: &[&str] = &[
    "mp4", "f4v", "m4v", "mov", "mkv", "webm", "avi", "wmv", "flv", "mpg", "mpeg", "3gp",
    "3g2", "ts", "m2ts", "mts", "m2t", "vob", "asf", "ogv", "ogm", "m2v", "nut", "rm", "ivf",
    "y4m", "mxf", "dv",
];
const TEXT_OPEN: &[&str] = &[
    "txt", "md", "markdown", "html", "htm", "xhtml", "log", "rtf", "docx", "docm", "dotx",
    "odt", "ott", "epub", "pptx",
];
const SUBTITLE_OPEN: &[&str] = &["srt", "vtt", "ass", "ssa"];
const DATA_OPEN: &[&str] = &[
    "json", "jsonl", "ndjson", "yaml", "yml", "toml", "xml", "csv", "tsv", "ini", "properties",
    "xlsx",
];

/// Filter for the open dialog: display name and file extensions (including aliases).
pub fn open_filter(category: &str) -> (&'static str, &'static [&'static str]) {
    match category {
        "audio" => ("Audiodateien", AUDIO_OPEN),
        "video" => ("Videodateien", VIDEO_OPEN),
        "text" => ("Text- und Dokumentdateien", TEXT_OPEN),
        "subtitle" => ("Untertiteldateien", SUBTITLE_OPEN),
        "data" => ("Datendateien", DATA_OPEN),
        _ => ("Bilder & PDF", VISUAL_OPEN),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    const TS_FORMATS: &str = include_str!("../../src/shared/formats.ts");

    struct TsScanner {
        chars: Vec<char>,
        pos: usize,
    }

    impl TsScanner {
        fn new(source: &str) -> Self {
            Self {
                chars: source.chars().collect(),
                pos: 0,
            }
        }

        fn peek(&self) -> Option<char> {
            self.chars.get(self.pos).copied()
        }

        fn starts_with(&self, text: &str) -> bool {
            text.chars()
                .enumerate()
                .all(|(offset, ch)| self.chars.get(self.pos + offset) == Some(&ch))
        }

        fn skip_ws_and_comments(&mut self) {
            loop {
                while self.peek().is_some_and(|ch| ch.is_whitespace()) {
                    self.pos += 1;
                }
                if self.starts_with("//") {
                    self.pos += 2;
                    while let Some(ch) = self.peek() {
                        self.pos += 1;
                        if ch == '\n' {
                            break;
                        }
                    }
                } else if self.starts_with("/*") {
                    self.pos += 2;
                    while self.pos < self.chars.len() {
                        if self.starts_with("*/") {
                            self.pos += 2;
                            break;
                        }
                        self.pos += 1;
                    }
                } else {
                    break;
                }
            }
        }

        fn quoted(&mut self, quote: char) -> String {
            let mut value = String::new();
            while let Some(next) = self.peek() {
                self.pos += 1;
                if next == '\\' {
                    if let Some(escaped) = self.peek() {
                        self.pos += 1;
                        value.push(escaped);
                    }
                } else if next == quote {
                    break;
                } else {
                    value.push(next);
                }
            }
            value
        }

        fn advance_to(&mut self, wanted: char, context: &str) {
            loop {
                self.skip_ws_and_comments();
                if self.peek() == Some(wanted) {
                    self.pos += 1;
                    return;
                }
                if self.peek().is_none() {
                    panic!("{context}: '{wanted}' fehlt in src/shared/formats.ts");
                }
                self.pos += 1;
            }
        }
    }

    fn ts_string_list(source: &str, anchor: &str) -> Vec<String> {
        let start = source
            .find(anchor)
            .unwrap_or_else(|| panic!("{anchor} fehlt in src/shared/formats.ts"));
        let mut scanner = TsScanner::new(&source[start + anchor.len()..]);
        scanner.advance_to('=', anchor);
        scanner.advance_to('[', anchor);
        let mut values = Vec::new();
        loop {
            scanner.skip_ws_and_comments();
            match scanner.peek() {
                Some(']') => {
                    scanner.pos += 1;
                    break;
                }
                Some(',') => {
                    scanner.pos += 1;
                }
                Some(quote @ ('\'' | '"')) => {
                    scanner.pos += 1;
                    values.push(scanner.quoted(quote));
                }
                Some(other) => panic!("{anchor}: unerwartetes Zeichen {other:?} in der Liste"),
                None => panic!("{anchor}: Liste in src/shared/formats.ts nicht geschlossen"),
            }
        }
        values
    }

    fn ts_alias_entries(source: &str, anchor: &str) -> Vec<(String, String)> {
        let start = source
            .find(anchor)
            .unwrap_or_else(|| panic!("{anchor} fehlt in src/shared/formats.ts"));
        let mut scanner = TsScanner::new(&source[start + anchor.len()..]);
        scanner.advance_to('=', anchor);
        scanner.advance_to('{', anchor);
        let mut entries = Vec::new();
        loop {
            scanner.skip_ws_and_comments();
            match scanner.peek() {
                Some('}') => {
                    scanner.pos += 1;
                    break;
                }
                Some(',') => {
                    scanner.pos += 1;
                    continue;
                }
                Some(_) => {}
                None => panic!("{anchor}: Map in src/shared/formats.ts nicht geschlossen"),
            }
            let key_start = scanner.pos;
            while let Some(ch) = scanner.peek() {
                if ch == ':' || ch == ',' || ch == '}' || ch == '\n' {
                    break;
                }
                scanner.pos += 1;
            }
            let raw_key: String = scanner.chars[key_start..scanner.pos].iter().collect();
            let key = raw_key
                .trim()
                .trim_matches(|ch| ch == '\'' || ch == '"')
                .to_string();
            assert!(!key.is_empty(), "{anchor}: leerer Schlüssel");
            scanner.skip_ws_and_comments();
            assert_eq!(scanner.peek(), Some(':'), "{anchor}: Schlüssel {key} ohne ':'");
            scanner.pos += 1;
            scanner.skip_ws_and_comments();
            let value = match scanner.peek() {
                Some(quote @ ('\'' | '"')) => {
                    scanner.pos += 1;
                    scanner.quoted(quote)
                }
                Some(_) => {
                    let value_start = scanner.pos;
                    while scanner
                        .peek()
                        .is_some_and(|ch| !ch.is_whitespace() && ch != ',' && ch != '}')
                    {
                        scanner.pos += 1;
                    }
                    scanner.chars[value_start..scanner.pos].iter().collect()
                }
                None => panic!("{anchor}: Wert für {key} fehlt"),
            };
            assert!(!value.is_empty(), "{anchor}: leerer Wert für {key}");
            entries.push((key, value));
            scanner.skip_ws_and_comments();
            match scanner.peek() {
                Some(',') => {
                    scanner.pos += 1;
                }
                Some('}') => {
                    scanner.pos += 1;
                    break;
                }
                _ => panic!("{anchor}: Eintrag für Schlüssel ohne ',' oder '}}'"),
            }
        }
        entries
    }

    fn ts_quoted_value(text: &str) -> Option<String> {
        let mut scanner = TsScanner::new(text);
        scanner.skip_ws_and_comments();
        match scanner.peek() {
            Some(quote @ ('\'' | '"')) => {
                scanner.pos += 1;
                Some(scanner.quoted(quote))
            }
            _ => None,
        }
    }

    fn assert_catalog_list(name: &str, rust_values: &[&str]) {
        let anchor = format!("export const {name}");
        let ts_values = ts_string_list(TS_FORMATS, &anchor);
        let rust_values: Vec<String> = rust_values.iter().map(|value| (*value).to_string()).collect();
        assert!(
            !ts_values.is_empty(),
            "{name}: TS-Liste in src/shared/formats.ts ist leer"
        );
        assert_eq!(
            rust_values, ts_values,
            "Formatliste {name} weicht zwischen src/shared/formats.ts und src-tauri/src/formats.rs ab"
        );
    }

    #[test]
    fn format_lists_match_the_typescript_catalog() {
        let lists: [(&str, &[&str]); 13] = [
            ("VISUAL_INPUTS", VISUAL_INPUTS),
            ("IMAGE_OUTPUTS", IMAGE_OUTPUTS),
            ("PDF_OUTPUTS", PDF_OUTPUTS),
            ("AUDIO_INPUTS", AUDIO_INPUTS),
            ("AUDIO_OUTPUTS", AUDIO_OUTPUTS),
            ("VIDEO_INPUTS", VIDEO_INPUTS),
            ("VIDEO_OUTPUTS", VIDEO_OUTPUTS),
            ("TEXT_INPUTS", TEXT_INPUTS),
            ("TEXT_OUTPUTS", TEXT_OUTPUTS),
            ("SUBTITLE_INPUTS", SUBTITLE_INPUTS),
            ("SUBTITLE_OUTPUTS", SUBTITLE_OUTPUTS),
            ("DATA_INPUTS", DATA_INPUTS),
            ("DATA_OUTPUTS", DATA_OUTPUTS),
        ];
        for (name, rust_values) in lists {
            assert_catalog_list(name, rust_values);
        }

        let thumbnail_ts = ts_string_list(TS_FORMATS, "const THUMBNAIL_FORMATS");
        let thumbnail_rust: Vec<String> = THUMBNAIL_FORMATS
            .iter()
            .map(|value| (*value).to_string())
            .collect();
        assert_eq!(
            thumbnail_rust, thumbnail_ts,
            "Thumbnail-Formatliste weicht zwischen src/shared/formats.ts und src-tauri/src/formats.rs ab"
        );

        let categories_start = TS_FORMATS
            .find("export const CATEGORIES")
            .expect("CATEGORIES fehlt in src/shared/formats.ts");
        let categories_end = TS_FORMATS[categories_start..]
            .find("export const CATEGORY_BY_ID")
            .map(|offset| categories_start + offset)
            .expect("CATEGORY_BY_ID fehlt in src/shared/formats.ts");
        let ts_categories: Vec<String> = TS_FORMATS[categories_start..categories_end]
            .lines()
            .filter_map(|line| line.trim().strip_prefix("id:"))
            .filter_map(ts_quoted_value)
            .collect();
        let rust_categories: Vec<String> = CATEGORY_IDS
            .iter()
            .map(|value| (*value).to_string())
            .collect();
        assert_eq!(
            rust_categories, ts_categories,
            "Kategorienliste weicht zwischen src/shared/formats.ts und src-tauri/src/formats.rs ab"
        );

        let aliases = ts_alias_entries(TS_FORMATS, "export const FORMAT_ALIASES");
        assert!(!aliases.is_empty(), "FORMAT_ALIASES ist leer");
        let ts_alias_map: BTreeMap<String, String> = aliases.iter().cloned().collect();
        assert_eq!(
            ts_alias_map.len(),
            aliases.len(),
            "TS FORMAT_ALIASES enthält doppelte Schlüssel"
        );
        let rust_alias_map: BTreeMap<String, String> = FORMAT_ALIASES
            .iter()
            .map(|(alias, canonical)| ((*alias).to_string(), (*canonical).to_string()))
            .collect();
        assert_eq!(
            rust_alias_map.len(),
            FORMAT_ALIASES.len(),
            "Rust FORMAT_ALIASES enthält doppelte Schlüssel"
        );
        assert_eq!(
            rust_alias_map, ts_alias_map,
            "Alias-Tabelle weicht zwischen src/shared/formats.ts und src-tauri/src/formats.rs ab"
        );

        let open_lists: [(&str, &[&str]); 6] = [
            ("visual", VISUAL_INPUTS),
            ("audio", AUDIO_INPUTS),
            ("video", VIDEO_INPUTS),
            ("text", TEXT_INPUTS),
            ("subtitle", SUBTITLE_INPUTS),
            ("data", DATA_INPUTS),
        ];
        let all_inputs: BTreeSet<&str> = open_lists
            .iter()
            .flat_map(|(_, formats)| formats.iter().copied())
            .collect();
        for (alias, canonical) in &aliases {
            assert!(
                all_inputs.contains(canonical.as_str()),
                "Alias {alias} zeigt auf unbekanntes Format {canonical}"
            );
            assert_eq!(
                normalize_format(alias),
                *canonical,
                "Alias {alias} → {canonical} weicht in src-tauri/src/formats.rs ab"
            );
        }
        for (category, formats) in open_lists {
            let (_, filter) = open_filter(category);
            let mut rust_open: Vec<String> = filter.iter().map(|value| (*value).to_string()).collect();
            let rust_open_len = rust_open.len();
            rust_open.sort();
            rust_open.dedup();
            assert_eq!(
                rust_open.len(),
                rust_open_len,
                "Öffnen-Filter für {category} enthält doppelte Einträge"
            );
            let mut expected_open: Vec<String> =
                formats.iter().map(|value| (*value).to_string()).collect();
            for (alias, canonical) in &aliases {
                if formats.contains(&canonical.as_str()) {
                    expected_open.push(alias.clone());
                }
            }
            expected_open.sort();
            expected_open.dedup();
            assert_eq!(
                rust_open, expected_open,
                "Öffnen-Filter für {category} weicht zwischen TS-Liste/Aliasen und src-tauri/src/formats.rs ab"
            );
        }
    }

    #[test]
    fn normalizes_and_maps_formats() {
        assert_eq!(normalize_format(" .JPEG "), ".jpeg");
        assert_eq!(normalize_format(".JPEG"), "jpg");
        assert_eq!(normalize_format("HEIF"), "heic");
        assert_eq!(normalize_format("yml"), "yaml");
        assert_eq!(normalize_format("htm"), "html");
        assert_eq!(normalize_format("mts"), "m2ts");
        assert_eq!(normalize_format("ssa"), "ass");
        assert_eq!(category_for_format("MP3"), Some("audio"));
        assert_eq!(category_for_format("tif"), Some("visual"));
        assert_eq!(category_for_format("mp4"), Some("video"));
        assert_eq!(category_for_format("docx"), Some("text"));
        assert_eq!(category_for_format("srt"), Some("subtitle"));
        assert_eq!(category_for_format("xlsx"), Some("data"));
        assert_eq!(category_for_format("exe"), None);
        assert!(has_image_thumbnail("svg"));
        assert!(!has_image_thumbnail("pdf"));
        assert_eq!(format_label("jpeg"), "JPG");
        assert_eq!(category_for_format("jpg"), Some("visual"));
        assert_eq!(category_for_format("ico"), Some("visual"));
        assert_eq!(output_options_for("visual", "pdf").len(), PDF_OUTPUTS.len());
        let gif_options = output_options_for("visual", "gif");
        assert!(gif_options.contains(&"mp4"));
        assert!(!gif_options.contains(&"gif"));
        let image_options = output_options_for("visual", "png");
        assert!(image_options.contains(&"ico"));
        assert!(!output_options_for("visual", "ico").contains(&"ico"));
        let video_options = output_options_for("video", "mp4");
        assert_eq!(
            video_options.len(),
            VIDEO_OUTPUTS.len() + AUDIO_OUTPUTS.len() - 1
        );
        assert!(video_options.contains(&"mp3"));
        assert!(video_options.contains(&"wav"));
        assert!(!video_options.contains(&"mp4"));
        assert_eq!(output_options_for("data", "json").len(), DATA_OUTPUTS.len() - 1);
        assert!(output_options_for("data", "json").contains(&"xlsx"));
        assert!(!output_options_for("data", "xlsx").contains(&"xlsx"));
        assert_eq!(output_options_for("data", "xlsx"), vec!["json", "jsonl", "yaml", "toml", "xml", "csv", "tsv", "ini"]);
        assert_eq!(
            output_options_for("subtitle", "srt"),
            vec!["vtt", "txt"]
        );
        assert_eq!(open_filter("text").0, "Text- und Dokumentdateien");
    }
}
