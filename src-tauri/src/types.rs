//! Shared data types between the Tauri commands and the React UI.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileDescriptor {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub ext: String,
    pub category: Option<String>,
    pub supported: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DescribeResult {
    pub files: Vec<FileDescriptor>,
    pub folders_scanned: usize,
    pub truncated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct OutputFile {
    pub name: String,
    pub path: String,
    pub size: u64,
}

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ConvertResult {
    pub id: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outputs: Option<Vec<OutputFile>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProgressEvent {
    pub id: String,
    pub progress: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SaveResult {
    pub saved: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_indices: Option<Vec<usize>>,
}

/// A setting value as sent over IPC. Missing fields stay `Undefined`; explicit
/// JSON values (including `null`, strings and booleans) are kept so normalize
/// can coerce them like `Number(value)` in the Electron backend.
#[derive(Clone, Debug, Default)]
pub enum SettingValue {
    #[default]
    Undefined,
    Value(Value),
}

impl<'de> Deserialize<'de> for SettingValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Ok(Self::Value(Value::deserialize(deserializer)?))
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsInput {
    pub quality: SettingValue,
    pub max_width: SettingValue,
    pub pdf_scale: SettingValue,
    pub bitrate: SettingValue,
    pub indent: SettingValue,
    pub pages: SettingValue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub quality: u8,
    pub max_width: Option<u32>,
    pub pdf_scale: u8,
    pub bitrate: u16,
    pub indent: u8,
    pub pages: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            quality: 100,
            max_width: None,
            pdf_scale: 4,
            bitrate: 320,
            indent: 2,
            pages: String::new(),
        }
    }
}

/// JavaScript `Number(value)` for the JSON types a caller can send.
fn js_number(value: &Value) -> f64 {
    match value {
        Value::Null => 0.0,
        Value::Bool(true) => 1.0,
        Value::Bool(false) => 0.0,
        Value::Number(number) => number.as_f64().unwrap_or(f64::NAN),
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                0.0
            } else {
                trimmed.parse::<f64>().unwrap_or(f64::NAN)
            }
        }
        Value::Array(_) | Value::Object(_) => f64::NAN,
    }
}

fn clamp_number(value: &SettingValue, min: f64, max: f64, fallback: f64) -> f64 {
    let number = match value {
        SettingValue::Undefined => return fallback,
        SettingValue::Value(value) => js_number(value),
    };
    if number.is_finite() {
        number.clamp(min, max)
    } else {
        fallback
    }
}

fn numeric_four(value: &SettingValue) -> bool {
    matches!(value, SettingValue::Value(Value::Number(number)) if number.as_f64() == Some(4.0))
}

impl Settings {
    /// Clamps the settings from the UI the same way as the original backend.
    pub fn normalize(input: Option<&SettingsInput>) -> Self {
        let Some(input) = input else {
            return Self::default();
        };

        let max_width = match &input.max_width {
            SettingValue::Undefined => None,
            SettingValue::Value(value) => {
                let number = js_number(value);
                if !number.is_finite() || number <= 0.0 {
                    None
                } else {
                    Some(number.clamp(64.0, 12_000.0).round() as u32)
                }
            }
        };

        let pages = match &input.pages {
            SettingValue::Value(Value::String(text)) => text.trim().chars().take(80).collect(),
            _ => String::new(),
        };

        Self {
            quality: clamp_number(&input.quality, 1.0, 100.0, 100.0).round() as u8,
            max_width,
            pdf_scale: clamp_number(&input.pdf_scale, 1.0, 4.0, 4.0).round() as u8,
            bitrate: clamp_number(&input.bitrate, 64.0, 320.0, 320.0).round() as u16,
            indent: if numeric_four(&input.indent) { 4 } else { 2 },
            pages,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ConvertRequest {
    pub id: String,
    pub path: String,
    pub name: String,
    pub category: String,
    pub input_format: String,
    pub target_format: String,
    pub settings: Option<SettingsInput>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_settings(value: serde_json::Value) -> SettingsInput {
        serde_json::from_value(value).expect("settings input")
    }

    #[test]
    fn normalizes_settings_like_the_ui_contract() {
        let defaults = Settings::normalize(None);
        assert_eq!(defaults, Settings::default());

        let input = parse_settings(serde_json::json!({
            "quality": 250.4,
            "maxWidth": 10.0,
            "pdfScale": 9.0,
            "bitrate": 20.0,
            "indent": 4,
            "pages": "  1-3, 5  "
        }));
        let normalized = Settings::normalize(Some(&input));
        assert_eq!(normalized.quality, 100);
        assert_eq!(normalized.max_width, Some(64));
        assert_eq!(normalized.pdf_scale, 4);
        assert_eq!(normalized.bitrate, 64);
        assert_eq!(normalized.indent, 4);
        assert_eq!(normalized.pages, "1-3, 5");

        let numeric_pages = parse_settings(serde_json::json!({ "pages": 123 }));
        assert_eq!(Settings::normalize(Some(&numeric_pages)).pages, "");

        let zero = parse_settings(serde_json::json!({
            "maxWidth": 0,
            "indent": 3
        }));
        let normalized = Settings::normalize(Some(&zero));
        assert_eq!(normalized.max_width, None);
        assert_eq!(normalized.indent, 2);
        assert_eq!(normalized.quality, 100);
    }

    #[test]
    fn coerces_foreign_settings_values_like_javascript() {
        let input = parse_settings(serde_json::json!({
            "quality": "abc",
            "maxWidth": "200",
            "pdfScale": "x",
            "bitrate": " 99 ",
            "indent": "4"
        }));
        let normalized = Settings::normalize(Some(&input));
        assert_eq!(normalized.quality, 100);
        assert_eq!(normalized.max_width, Some(200));
        assert_eq!(normalized.pdf_scale, 4);
        assert_eq!(normalized.bitrate, 99);
        assert_eq!(normalized.indent, 2);

        let typed = parse_settings(serde_json::json!({
            "quality": "75",
            "maxWidth": null,
            "pdfScale": true,
            "bitrate": null,
            "indent": 4
        }));
        let normalized = Settings::normalize(Some(&typed));
        assert_eq!(normalized.quality, 75);
        assert_eq!(normalized.max_width, None);
        assert_eq!(normalized.pdf_scale, 1);
        assert_eq!(normalized.bitrate, 64);
        assert_eq!(normalized.indent, 4);

        let missing = parse_settings(serde_json::json!({}));
        assert_eq!(Settings::normalize(Some(&missing)), Settings::default());

        let explicit_null = parse_settings(serde_json::json!({ "quality": null }));
        assert_eq!(Settings::normalize(Some(&explicit_null)).quality, 1);

        let request: ConvertRequest = serde_json::from_value(serde_json::json!({
            "id": "abcd",
            "path": "C:/tmp/daten.json",
            "name": "daten.json",
            "category": "data",
            "inputFormat": "json",
            "targetFormat": "yaml",
            "settings": { "quality": "abc", "maxWidth": "200", "indent": "4" }
        }))
        .expect("convert request with foreign settings types");
        let normalized = Settings::normalize(request.settings.as_ref());
        assert_eq!(normalized.quality, 100);
        assert_eq!(normalized.max_width, Some(200));
        assert_eq!(normalized.indent, 2);
    }
}
