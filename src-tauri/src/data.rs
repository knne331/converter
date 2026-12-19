//! The Rust port of `src/main/convert/data.ts`.
//!
//! Data conversion between JSON, YAML, XML, CSV and TSV. Parsing and
//! serialization mirror the TypeScript source (js-yaml, fast-xml-parser,
//! PapaParse and the JSON/XML/CSV writers in `data.ts`).

#![forbid(unsafe_code)]

use crate::xml::{decode_xml, xml_attribute};
use crate::zip::{read_zip, write_zip};
use encoding_rs::WINDOWS_1252;
use indexmap::IndexMap;
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use regex::Regex;
use serde_json::Value as Json;
use std::collections::HashSet;
use std::sync::LazyLock;

const ERR_EMPTY: &str = "Die Datei ist leer.";
const ERR_JSON: &str = "Die JSON-Datei ist ungültig. Prüfe Klammern, Kommas und Anführungszeichen.";
const ERR_YAML: &str =
    "Die YAML-Datei ist ungültig. Prüfe Einrückung, Doppelpunkte und Bindestriche.";
const ERR_TARGET: &str = "Die Daten passen nicht in das gewählte Zielformat. Prüfe zum Beispiel, ob die Struktur für eine Tabelle geeignet ist.";
const ERR_UNDEFINED_TARGET: &str = "The first argument must be of type string or an instance of Buffer, ArrayBuffer, or Array or an Array-like Object. Received undefined";

fn user_error(message: &str) -> String {
    format!("UserError: {message}")
}

fn type_error(message: &str) -> String {
    format!("TypeError: {message}")
}

#[derive(Clone, Debug, PartialEq)]
enum DataValue {
    Undefined,
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<DataValue>),
    Obj(IndexMap<String, DataValue>),
}

fn js_trim(raw: &str) -> &str {
    raw.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}')
}

fn normalize_format(raw: &str) -> String {
    crate::formats::normalize_format(raw)
}

// ---- number formatting ----------------------------------------------------------------------

/// Splits a shortest round-trip decimal into significant digits and `n` such
/// that the value is `0.<digits> * 10^n`.
fn decimal_parts(text: &str) -> (String, i32) {
    let (mantissa, exponent) = match text.split_once('e') {
        Some((m, e)) => (m, e.parse::<i32>().unwrap_or(0)),
        None => (text, 0),
    };
    let (integer, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut digits = format!("{integer}{fraction}");
    let mut exp = exponent - fraction.len() as i32;
    let leading = digits.bytes().take_while(|b| *b == b'0').count();
    digits.drain(..leading);
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
        exp += 1;
    }
    if digits.is_empty() {
        return ("0".to_string(), 0);
    }
    let n = exp + digits.len() as i32;
    (digits, n)
}

/// JavaScript `String(number)` / `JSON.stringify(number)` for finite numbers.
fn js_number_string(number: f64) -> String {
    if number.is_nan() {
        return "NaN".to_string();
    }
    if number == f64::INFINITY {
        return "Infinity".to_string();
    }
    if number == f64::NEG_INFINITY {
        return "-Infinity".to_string();
    }
    if number == 0.0 {
        return "0".to_string();
    }
    let negative = number < 0.0;
    let mut buffer = ryu::Buffer::new();
    let shortest = buffer.format_finite(number.abs());
    let (digits, n) = decimal_parts(shortest);
    let k = digits.len() as i32;
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    if k <= n && n <= 21 {
        out.push_str(&digits);
        for _ in 0..(n - k) {
            out.push('0');
        }
    } else if 0 < n && n <= 21 {
        let split = n as usize;
        out.push_str(&digits[..split]);
        out.push('.');
        out.push_str(&digits[split..]);
    } else if -6 < n && n <= 0 {
        out.push_str("0.");
        for _ in 0..(-n) {
            out.push('0');
        }
        out.push_str(&digits);
    } else {
        out.push_str(&digits[..1]);
        if k > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        let exponent = n - 1;
        if exponent >= 0 {
            out.push('+');
        }
        out.push_str(&exponent.to_string());
    }
    out
}

fn yaml_number(number: f64) -> String {
    if number.is_nan() {
        return ".nan".to_string();
    }
    if number == f64::INFINITY {
        return ".inf".to_string();
    }
    if number == f64::NEG_INFINITY {
        return "-.inf".to_string();
    }
    if number == 0.0 {
        return if number.is_sign_negative() {
            "-0.0"
        } else {
            "0"
        }
        .to_string();
    }
    let text = js_number_string(number);
    match text.split_once('e') {
        Some((mantissa, exponent)) if !mantissa.contains('.') => {
            format!("{mantissa}.e{exponent}")
        }
        _ => text,
    }
}

// ---- JSON -----------------------------------------------------------------------------------

fn json_quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_scalar(value: &DataValue) -> Option<String> {
    match value {
        DataValue::Undefined | DataValue::Null => Some("null".to_string()),
        DataValue::Bool(flag) => Some(flag.to_string()),
        DataValue::Num(number) if number.is_finite() => Some(js_number_string(*number)),
        DataValue::Num(_) => Some("null".to_string()),
        DataValue::Str(text) => Some(json_quote(text)),
        _ => None,
    }
}

fn json_compact(value: &DataValue, out: &mut String) {
    if let Some(text) = json_scalar(value) {
        out.push_str(&text);
        return;
    }
    match value {
        DataValue::Arr(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                json_compact(item, out);
            }
            out.push(']');
        }
        DataValue::Obj(entries) => {
            out.push('{');
            let mut first = true;
            for (key, item) in entries {
                if matches!(item, DataValue::Undefined) {
                    continue;
                }
                if !first {
                    out.push(',');
                }
                first = false;
                out.push_str(&json_quote(key));
                out.push(':');
                json_compact(item, out);
            }
            out.push('}');
        }
        _ => {}
    }
}

fn json_pretty(value: &DataValue, indent: usize, level: usize, out: &mut String) {
    if let Some(text) = json_scalar(value) {
        out.push_str(&text);
        return;
    }
    match value {
        DataValue::Arr(items) if items.is_empty() => out.push_str("[]"),
        DataValue::Arr(items) => {
            out.push_str("[\n");
            let pad = " ".repeat((level + 1) * indent);
            for (index, item) in items.iter().enumerate() {
                out.push_str(&pad);
                json_pretty(item, indent, level + 1, out);
                if index + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&" ".repeat(level * indent));
            out.push(']');
        }
        DataValue::Obj(entries) => {
            let visible: Vec<(&String, &DataValue)> = entries
                .iter()
                .filter(|(_, item)| !matches!(item, DataValue::Undefined))
                .collect();
            if visible.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            let pad = " ".repeat((level + 1) * indent);
            for (index, (key, item)) in visible.iter().enumerate() {
                out.push_str(&pad);
                out.push_str(&json_quote(key));
                out.push_str(": ");
                json_pretty(item, indent, level + 1, out);
                if index + 1 < visible.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&" ".repeat(level * indent));
            out.push('}');
        }
        _ => {}
    }
}

fn serialize_json(value: &DataValue, indent: usize) -> String {
    let mut out = String::new();
    match value {
        DataValue::Undefined => out.push_str("null"),
        other => json_pretty(other, indent, 0, &mut out),
    }
    out.push('\n');
    out
}

fn from_json_value(value: Json) -> DataValue {
    match value {
        Json::Null => DataValue::Null,
        Json::Bool(flag) => DataValue::Bool(flag),
        Json::Number(number) => DataValue::Num(number.as_f64().unwrap_or(f64::NAN)),
        Json::String(text) => DataValue::Str(text),
        Json::Array(items) => DataValue::Arr(items.into_iter().map(from_json_value).collect()),
        Json::Object(entries) => DataValue::Obj(
            entries
                .into_iter()
                .map(|(key, item)| (key, from_json_value(item)))
                .collect(),
        ),
    }
}

// ---- YAML -----------------------------------------------------------------------------------

fn from_yaml_value(value: serde_yaml::Value) -> DataValue {
    match value {
        serde_yaml::Value::Null => DataValue::Null,
        serde_yaml::Value::Bool(flag) => DataValue::Bool(flag),
        serde_yaml::Value::Number(number) => DataValue::Num(number.as_f64().unwrap_or(f64::NAN)),
        serde_yaml::Value::String(text) => DataValue::Str(text),
        serde_yaml::Value::Sequence(items) => {
            DataValue::Arr(items.into_iter().map(from_yaml_value).collect())
        }
        serde_yaml::Value::Mapping(entries) => DataValue::Obj(
            entries
                .into_iter()
                .map(|(k, v)| (yaml_key_string(&k), from_yaml_value(v)))
                .collect(),
        ),
        serde_yaml::Value::Tagged(tagged) => from_yaml_value(tagged.value),
    }
}

fn yaml_key_string(key: &serde_yaml::Value) -> String {
    match key {
        serde_yaml::Value::Null => "null".to_string(),
        serde_yaml::Value::Bool(flag) => flag.to_string(),
        serde_yaml::Value::Number(number) => js_number_string(number.as_f64().unwrap_or(f64::NAN)),
        serde_yaml::Value::String(text) => text.clone(),
        serde_yaml::Value::Sequence(_) | serde_yaml::Value::Mapping(_) => {
            "[object Object]".to_string()
        }
        serde_yaml::Value::Tagged(tagged) => yaml_key_string(&tagged.value),
    }
}

fn parse_yaml(text: &str) -> Result<DataValue, String> {
    let has_content = text
        .lines()
        .any(|line| !js_trim(line).is_empty() && !js_trim(line).starts_with('#'));
    if !has_content {
        return Err(user_error(ERR_YAML));
    }
    let value: serde_yaml::Value = serde_yaml::from_str(text).map_err(|_| user_error(ERR_YAML))?;
    Ok(from_yaml_value(value))
}

fn yaml_looks_like_scalar(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "null"
            | "true"
            | "false"
            | "yes"
            | "no"
            | "on"
            | "off"
            | "y"
            | "n"
            | "~"
            | ".nan"
            | ".inf"
            | "-.inf"
            | "+.inf"
    ) {
        return true;
    }
    static NUMBER: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(r"^[+-]?(?:(?:[0-9][0-9_]*(?:\.[0-9_]*)?|\.[0-9][0-9_]*)(?:[eE][+-]?[0-9]+)?|0[xX][0-9a-fA-F_]+|0[oO][0-7_]+|0[bB][01_]+)$").ok()
    });
    static SEXAGESIMAL: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"^[+-]?[0-9][0-9_]*(?::[0-9][0-9_]*)+(?:\.[0-9_]+)?$").ok());
    static DATE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^[0-9]{4}-[0-9]").ok());
    [&*NUMBER, &*SEXAGESIMAL, &*DATE]
        .iter()
        .any(|re| re.as_ref().is_some_and(|re| re.is_match(text)))
}

fn yaml_plain_allowed(text: &str) -> bool {
    let Some(first) = text.chars().next() else {
        return false;
    };
    if ",[]{}#&*!|>'\"%@`".contains(first) || first.is_whitespace() {
        return false;
    }
    if matches!(first, '-' | '?' | ':') {
        let mut chars = text.chars();
        chars.next();
        match chars.next() {
            None => return false,
            Some(next) if next.is_whitespace() => return false,
            Some(':') if first == ':' => return false,
            _ => {}
        }
    }
    let last = text.chars().last().unwrap_or('\0');
    if last.is_whitespace() || last == ':' || text.contains(": ") || text.contains(" #") {
        return false;
    }
    !yaml_looks_like_scalar(text)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum YamlStyle {
    Plain,
    Single,
    Double,
    Block,
}

fn yaml_is_printable(c: char) -> bool {
    c == '\n'
        || (!c.is_control()
            && c != '\t'
            && !matches!(
                c,
                '\u{00A0}' | '\u{2028}' | '\u{2029}' | '\u{FEFF}' | '\u{0085}'
            ))
}

fn yaml_style(text: &str) -> YamlStyle {
    if text.is_empty() {
        return YamlStyle::Single;
    }
    let printable = text.chars().all(yaml_is_printable);
    let has_backslash = text.contains('\\');
    if text.contains('\n') {
        let clean = text
            .split('\n')
            .all(|line| !line.starts_with([' ', '\t']) && !line.ends_with([' ', '\t']));
        return if printable && !has_backslash && clean && !text.contains('\r') {
            YamlStyle::Block
        } else {
            YamlStyle::Double
        };
    }
    if !printable || has_backslash {
        YamlStyle::Double
    } else if yaml_plain_allowed(text) {
        YamlStyle::Plain
    } else {
        YamlStyle::Single
    }
}

fn yaml_double_quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        let simple = match c {
            '"' => Some("\\\""),
            '\\' => Some("\\\\"),
            '\0' => Some("\\0"),
            '\u{07}' => Some("\\a"),
            '\u{08}' => Some("\\b"),
            '\t' => Some("\\t"),
            '\n' => Some("\\n"),
            '\u{0b}' => Some("\\v"),
            '\u{0c}' => Some("\\f"),
            '\r' => Some("\\r"),
            '\u{1b}' => Some("\\e"),
            '\u{00A0}' => Some("\\_"),
            '\u{2028}' => Some("\\L"),
            '\u{2029}' => Some("\\P"),
            _ => None,
        };
        if let Some(simple) = simple {
            out.push_str(simple);
        } else if !yaml_is_printable(c) {
            let code = c as u32;
            out.push_str(&if code < 0x100 {
                format!("\\x{code:02x}")
            } else if code <= 0xFFFF {
                format!("\\u{code:04x}")
            } else {
                format!("\\U{code:08x}")
            });
        } else {
            out.push(c);
        }
    }
    out.push('"');
    out
}

fn yaml_inline_string(text: &str) -> String {
    match yaml_style(text) {
        YamlStyle::Plain => text.to_string(),
        YamlStyle::Single => format!("'{}'", text.replace('\'', "''")),
        YamlStyle::Double | YamlStyle::Block => yaml_double_quote(text),
    }
}

fn yaml_inline(value: &DataValue) -> String {
    match value {
        DataValue::Undefined | DataValue::Null => "null".to_string(),
        DataValue::Bool(flag) => flag.to_string(),
        DataValue::Num(number) => yaml_number(*number),
        DataValue::Str(text) => yaml_inline_string(text),
        DataValue::Arr(items) if items.is_empty() => "[]".to_string(),
        DataValue::Obj(entries) if entries.is_empty() => "{}".to_string(),
        DataValue::Arr(_) | DataValue::Obj(_) => String::new(),
    }
}

fn yaml_block(text: &str, content_level: usize, indent: usize, out: &mut String) {
    let trailing = text.chars().rev().take_while(|c| *c == '\n').count();
    out.push_str(match trailing {
        0 => "|-\n",
        1 => "|\n",
        _ => "|+\n",
    });
    let pad = " ".repeat(content_level * indent);
    for line in text.trim_end_matches('\n').split('\n') {
        if line.is_empty() {
            out.push('\n');
        } else {
            out.push_str(&pad);
            out.push_str(line);
            out.push('\n');
        }
    }
    for _ in 1..trailing {
        out.push('\n');
    }
}

fn yaml_emit_value_after_key(value: &DataValue, level: usize, indent: usize, out: &mut String) {
    match value {
        DataValue::Obj(entries) if !entries.is_empty() => {
            out.push('\n');
            yaml_emit_object(entries, level + 1, indent, out, false);
        }
        DataValue::Arr(items) if !items.is_empty() => {
            out.push('\n');
            yaml_emit_array(items, level + 1, indent, out, false);
        }
        DataValue::Str(text) if yaml_style(text) == YamlStyle::Block => {
            out.push(' ');
            yaml_block(text, level + 1, indent, out);
        }
        other => {
            out.push(' ');
            out.push_str(&yaml_inline(other));
            out.push('\n');
        }
    }
}

fn yaml_emit_object(
    entries: &IndexMap<String, DataValue>,
    level: usize,
    indent: usize,
    out: &mut String,
    first_inline: bool,
) {
    for (index, (key, value)) in entries.iter().enumerate() {
        if !(index == 0 && first_inline) {
            out.push_str(&" ".repeat(level * indent));
        }
        out.push_str(&yaml_inline_string(key));
        out.push(':');
        yaml_emit_value_after_key(value, level, indent, out);
    }
}

fn yaml_emit_array(
    items: &[DataValue],
    level: usize,
    indent: usize,
    out: &mut String,
    first_inline: bool,
) {
    for (index, item) in items.iter().enumerate() {
        let pad = if index == 0 && first_inline {
            String::new()
        } else {
            " ".repeat(level * indent)
        };
        let compact = format!("{pad}-{}", " ".repeat(indent - 1));
        match item {
            DataValue::Arr(inner) if !inner.is_empty() => {
                out.push_str(&compact);
                yaml_emit_array(inner, level + 1, indent, out, true);
            }
            DataValue::Obj(entries) if !entries.is_empty() => {
                out.push_str(&compact);
                yaml_emit_object(entries, level + 1, indent, out, true);
            }
            DataValue::Str(text) if yaml_style(text) == YamlStyle::Block => {
                out.push_str(&pad);
                out.push_str("- ");
                yaml_block(text, level + 1, indent, out);
            }
            other => {
                out.push_str(&pad);
                out.push_str("- ");
                out.push_str(&yaml_inline(other));
                out.push('\n');
            }
        }
    }
}

fn serialize_yaml(value: &DataValue, indent: usize) -> String {
    let mut out = String::new();
    match value {
        DataValue::Undefined | DataValue::Null => out.push_str("null\n"),
        DataValue::Obj(entries) if entries.is_empty() => out.push_str("{}\n"),
        DataValue::Arr(items) if items.is_empty() => out.push_str("[]\n"),
        DataValue::Obj(entries) => yaml_emit_object(entries, 0, indent, &mut out, false),
        DataValue::Arr(items) => yaml_emit_array(items, 0, indent, &mut out, false),
        DataValue::Str(text) if yaml_style(text) == YamlStyle::Block => {
            yaml_block(text, 1, indent, &mut out)
        }
        other => {
            out.push_str(&yaml_inline(other));
            out.push('\n');
        }
    }
    out
}

// ---- XML writing ----------------------------------------------------------------------------

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

fn sanitize_xml_name(raw: &str, fallback: &str) -> String {
    let mut name: String = js_trim(raw)
        .chars()
        .map(|c| {
            if c.is_alphabetic() || c.is_numeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() {
        return fallback.to_string();
    }
    let first = name.chars().next().unwrap_or('_');
    if !(first.is_alphabetic() || first == '_') {
        name.insert(0, '_');
    }
    if name.to_ascii_lowercase().starts_with("xml") {
        name.insert(0, '_');
    }
    name
}

fn primitive_text(value: &DataValue) -> String {
    match value {
        DataValue::Undefined | DataValue::Null => String::new(),
        DataValue::Bool(flag) => flag.to_string(),
        DataValue::Num(number) => js_number_string(*number),
        DataValue::Str(text) => text.clone(),
        DataValue::Arr(_) | DataValue::Obj(_) => String::new(),
    }
}

fn is_scalar(value: &DataValue) -> bool {
    !matches!(value, DataValue::Arr(_) | DataValue::Obj(_))
}

fn render_xml_node(tag: &str, value: &DataValue, level: usize, step: &str) -> String {
    let pad = step.repeat(level);
    match value {
        DataValue::Null | DataValue::Undefined => format!("{pad}<{tag}/>"),
        DataValue::Arr(items) if items.is_empty() => format!("{pad}<{tag}/>"),
        DataValue::Arr(items) => {
            let children: Vec<String> = items
                .iter()
                .map(|item| render_xml_node("item", item, level + 1, step))
                .collect();
            format!("{pad}<{tag}>\n{}\n{pad}</{tag}>", children.join("\n"))
        }
        DataValue::Obj(entries) => {
            let mut attributes: Vec<String> = Vec::new();
            let mut text = String::new();
            let mut children: Vec<(String, &DataValue)> = Vec::new();
            for (raw_key, raw_value) in entries {
                if is_scalar(raw_value) && raw_key.starts_with("@_") {
                    let attr_name = sanitize_xml_name(&raw_key[2..], "attribut");
                    attributes.push(format!(
                        "{attr_name}=\"{}\"",
                        xml_escape(&primitive_text(raw_value))
                    ));
                } else if is_scalar(raw_value) && raw_key == "#text" {
                    text.push_str(&xml_escape(&primitive_text(raw_value)));
                } else {
                    children.push((sanitize_xml_name(raw_key, "eintrag"), raw_value));
                }
            }
            let attribute_text = if attributes.is_empty() {
                String::new()
            } else {
                format!(" {}", attributes.join(" "))
            };
            if children.is_empty() {
                return if text.is_empty() {
                    format!("{pad}<{tag}{attribute_text}/>")
                } else {
                    format!("{pad}<{tag}{attribute_text}>{text}</{tag}>")
                };
            }
            let child_text = children
                .iter()
                .map(|(name, child)| render_xml_node(name, child, level + 1, step))
                .collect::<Vec<_>>()
                .join("\n");
            let body = if text.is_empty() {
                format!("\n{child_text}\n")
            } else {
                format!("{text}\n{child_text}\n")
            };
            format!("{pad}<{tag}{attribute_text}>{body}{pad}</{tag}>")
        }
        scalar => format!(
            "{pad}<{tag}>{}</{tag}>",
            xml_escape(&primitive_text(scalar))
        ),
    }
}

fn serialize_xml(value: &DataValue, indent: usize) -> String {
    let step = " ".repeat(indent);
    let mut root_tag = "daten".to_string();
    let mut body = value;
    if let DataValue::Obj(entries) = value {
        let meta_count = entries
            .keys()
            .filter(|key| key.starts_with("@_") || key.as_str() == "#text")
            .count();
        let element_keys: Vec<&String> = entries
            .iter()
            .filter(|(key, item)| {
                !key.starts_with("@_")
                    && key.as_str() != "#text"
                    && !matches!(item, DataValue::Undefined)
            })
            .map(|(key, _)| key)
            .collect();
        if meta_count == 0 && element_keys.len() == 1 {
            root_tag = sanitize_xml_name(element_keys[0], "daten");
            if let Some(inner) = entries.get(element_keys[0]) {
                body = inner;
            }
        }
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}\n",
        render_xml_node(&root_tag, body, 0, &step)
    )
}

// ---- XML parsing ----------------------------------------------------------------------------

struct XmlFrame {
    name: String,
    attrs: Vec<(String, DataValue)>,
    children: Vec<(String, DataValue)>,
    text: Vec<String>,
}

fn parse_xml_number(text: &str) -> Option<f64> {
    if text.is_empty() || text.contains('_') || text.contains(',') {
        return None;
    }
    static DECIMAL: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(r"^[+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?$").ok()
    });
    static HEX: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"^[+-]?0[xX][0-9a-fA-F]+$").ok());
    if HEX.as_ref().is_some_and(|re| re.is_match(text)) {
        let negative = text.starts_with('-');
        let unsigned = text.trim_start_matches(['+', '-']);
        let hex = unsigned.get(2..)?;
        let value = hex.chars().fold(0.0f64, |acc, c| {
            acc * 16.0 + c.to_digit(16).unwrap_or(0) as f64
        });
        return value
            .is_finite()
            .then_some(if negative { -value } else { value });
    }
    if !DECIMAL.as_ref().is_some_and(|re| re.is_match(text)) {
        return None;
    }
    let mut normalized = text.to_string();
    if normalized.starts_with('.') {
        normalized.insert(0, '0');
    }
    if normalized.starts_with("-.") || normalized.starts_with("+.") {
        normalized.insert(1, '0');
    }
    if let Some(dot) = normalized.find('.') {
        let next = normalized[dot + 1..].chars().next();
        if next.is_none_or(|c| c == 'e' || c == 'E') {
            normalized.insert(dot + 1, '0');
        }
    }
    normalized
        .trim_start_matches('+')
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

fn parse_xml_scalar(text: &str) -> DataValue {
    let trimmed = js_trim(text);
    if trimmed.is_empty() {
        return DataValue::Str(String::new());
    }
    match trimmed {
        "true" => return DataValue::Bool(true),
        "false" => return DataValue::Bool(false),
        _ => {}
    }
    match parse_xml_number(trimmed) {
        Some(number) => DataValue::Num(number),
        None => DataValue::Str(trimmed.to_string()),
    }
}

fn xml_invalid(text: &str, byte_pos: usize) -> String {
    let mut line = 1usize;
    let mut column = 1usize;
    for (index, c) in text.char_indices() {
        if index >= byte_pos {
            break;
        }
        if c == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    user_error(&format!(
        "Die XML-Datei ist ungültig (Zeile {line}, Spalte {column})."
    ))
}

fn xml_name(element: &BytesStart) -> Result<String, ()> {
    std::str::from_utf8(element.name().as_ref())
        .map(str::to_string)
        .map_err(|_| ())
}

fn xml_attrs(element: &BytesStart) -> Result<Vec<(String, DataValue)>, ()> {
    let mut attrs: Vec<(String, DataValue)> = Vec::new();
    for attr in element.attributes() {
        let attr = attr.map_err(|_| ())?;
        let name = std::str::from_utf8(attr.key.as_ref())
            .map_err(|_| ())?
            .to_string();
        let raw = std::str::from_utf8(attr.value.as_ref()).map_err(|_| ())?;
        if attrs.iter().any(|(existing, _)| existing == &name) {
            return Err(());
        }
        attrs.push((name, parse_xml_scalar(&decode_xml(raw))));
    }
    Ok(attrs)
}

fn finish_xml_frame(frame: XmlFrame) -> DataValue {
    let text = js_trim(&frame.text.concat()).to_string();
    if frame.children.is_empty() && frame.attrs.is_empty() {
        return parse_xml_scalar(&text);
    }
    let mut object: IndexMap<String, DataValue> = IndexMap::new();
    for (name, value) in frame.children {
        match object.get_mut(&name) {
            Some(DataValue::Arr(items)) => items.push(value),
            Some(existing) => {
                let previous = std::mem::replace(existing, DataValue::Undefined);
                *existing = DataValue::Arr(vec![previous, value]);
            }
            None => {
                object.insert(name, value);
            }
        }
    }
    if !text.is_empty() {
        object.insert("#text".to_string(), parse_xml_scalar(&text));
    }
    for (name, value) in frame.attrs {
        object.insert(format!("@_{name}"), value);
    }
    DataValue::Obj(object)
}

fn attach_xml(
    stack: &mut [XmlFrame],
    root: &mut Option<(String, DataValue)>,
    name: String,
    value: DataValue,
) {
    if let Some(parent) = stack.last_mut() {
        parent.children.push((name, value));
    } else {
        *root = Some((name, value));
    }
}

fn push_xml_text(
    stack: &mut [XmlFrame],
    raw: &str,
    fail: impl FnOnce() -> String,
) -> Result<(), String> {
    if !js_trim(raw).is_empty() {
        // Keep spacing between text and child elements; trim only the combined text.
        stack.last_mut().ok_or_else(fail)?.text.push(raw.to_string());
    }
    Ok(())
}

fn parse_xml(text: &str) -> Result<DataValue, String> {
    let mut reader = Reader::from_str(text);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<XmlFrame> = Vec::new();
    let mut root: Option<(String, DataValue)> = None;
    loop {
        let pos = reader.buffer_position() as usize;
        let fail = || xml_invalid(text, pos);
        let event = reader.read_event().map_err(|_| fail())?;
        let is_empty = matches!(&event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                if stack.is_empty() && root.is_some() {
                    return Err(fail());
                }
                let name = xml_name(&e).map_err(|_| fail())?;
                let attrs = xml_attrs(&e).map_err(|_| fail())?;
                let frame = XmlFrame {
                    name: name.clone(),
                    attrs,
                    children: Vec::new(),
                    text: Vec::new(),
                };
                if is_empty {
                    let value = finish_xml_frame(frame);
                    attach_xml(&mut stack, &mut root, name, value);
                } else {
                    stack.push(frame);
                }
            }
            Event::End(e) => {
                let Some(frame) = stack.pop() else {
                    return Err(fail());
                };
                if String::from_utf8_lossy(e.name().as_ref()) != frame.name {
                    return Err(fail());
                }
                let name = frame.name.clone();
                let value = finish_xml_frame(frame);
                attach_xml(&mut stack, &mut root, name, value);
            }
            Event::Text(e) => {
                let raw = std::str::from_utf8(e.as_ref()).map_err(|_| fail())?;
                push_xml_text(&mut stack, &decode_xml(raw), fail)?;
            }
            Event::CData(e) => {
                let raw = std::str::from_utf8(e.as_ref()).map_err(|_| fail())?;
                push_xml_text(&mut stack, raw, fail)?;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err(xml_invalid(text, text.len()));
    }
    let Some((name, value)) = root else {
        return Err(xml_invalid(text, 0));
    };
    let mut object = IndexMap::new();
    object.insert(name, value);
    Ok(DataValue::Obj(object))
}

// ---- CSV / TSV ------------------------------------------------------------------------------

fn detect_delimiter(text: &str) -> char {
    let mut best: Option<(usize, f64, char)> = None;
    for candidate in [',', '\t', '|', ';', '\u{1e}', '\u{1f}'] {
        let rows = parse_csv_rows(text, candidate);
        let preview: Vec<&Vec<String>> = rows.iter().take(10).collect();
        if preview.is_empty() {
            continue;
        }
        let mut delta = 0usize;
        let mut avg = 0.0f64;
        let mut previous: Option<usize> = None;
        for row in &preview {
            let count = row.len();
            avg += count as f64;
            if let Some(prev) = previous
                && count > 0
            {
                delta += count.abs_diff(prev);
            }
            previous = Some(count);
        }
        avg /= preview.len() as f64;
        if avg > 1.99 && best.is_none_or(|(bd, ba, _)| delta < bd || (delta == bd && avg > ba)) {
            best = Some((delta, avg, candidate));
        }
    }
    best.map_or(',', |(_, _, candidate)| candidate)
}

fn parse_csv_rows(text: &str, delimiter: char) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut field_started = false;
    let mut any = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' && chars.peek() == Some(&'"') {
                chars.next();
                field.push('"');
            } else if c == '"' {
                in_quotes = false;
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() && !field_started {
            in_quotes = true;
            field_started = true;
            any = true;
        } else if c == delimiter {
            row.push(std::mem::take(&mut field));
            field_started = false;
            any = true;
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            field_started = false;
            if row.iter().all(|cell| js_trim(cell).is_empty()) {
                row.clear();
            } else {
                rows.push(std::mem::take(&mut row));
            }
            any = false;
        } else {
            field.push(c);
            field_started = true;
            any = true;
        }
    }
    if any || !field.is_empty() || !row.is_empty() || field_started {
        row.push(field);
        if !row.iter().all(|cell| js_trim(cell).is_empty()) {
            rows.push(row);
        }
    }
    rows
}

fn parse_csv_like(text: &str, format: &str) -> DataValue {
    let delimiter = if format == "tsv" {
        '\t'
    } else {
        detect_delimiter(text)
    };
    let rows = parse_csv_rows(text, delimiter);
    if rows.is_empty() || rows[0].iter().all(|cell| js_trim(cell).is_empty()) {
        return DataValue::Arr(Vec::new());
    }
    let mut used: HashSet<String> = HashSet::new();
    let columns: Vec<String> = rows[0]
        .iter()
        .enumerate()
        .map(|(index, cell)| {
            let trimmed = js_trim(cell);
            let base = if trimmed.is_empty() {
                format!("spalte_{}", index + 1)
            } else {
                trimmed.to_string()
            };
            let mut name = base.clone();
            let mut suffix = 2usize;
            while used.contains(&name) {
                name = format!("{base}_{suffix}");
                suffix += 1;
            }
            used.insert(name.clone());
            name
        })
        .collect();
    if rows.len() == 1 {
        return DataValue::Arr(Vec::new());
    }
    let out: Vec<DataValue> = rows
        .iter()
        .skip(1)
        .filter_map(|row| {
            let entry: IndexMap<String, DataValue> = columns
                .iter()
                .enumerate()
                .map(|(index, column)| {
                    (
                        column.clone(),
                        DataValue::Str(row.get(index).cloned().unwrap_or_default()),
                    )
                })
                .collect();
            let has_content = entry.values().any(|value| match value {
                DataValue::Str(cell) => !js_trim(cell).is_empty(),
                _ => true,
            });
            has_content.then_some(DataValue::Obj(entry))
        })
        .collect();
    DataValue::Arr(out)
}

fn csv_cell(value: &DataValue) -> String {
    match value {
        DataValue::Undefined | DataValue::Null => String::new(),
        DataValue::Bool(flag) => flag.to_string(),
        DataValue::Num(number) => js_number_string(*number),
        DataValue::Str(text) => text.clone(),
        DataValue::Arr(_) | DataValue::Obj(_) => {
            let mut out = String::new();
            json_compact(value, &mut out);
            out
        }
    }
}

fn csv_quote(cell: &str, delimiter: char) -> String {
    let needs_quotes = cell.contains(delimiter)
        || cell.contains('"')
        || cell.contains('\n')
        || cell.contains('\r')
        || cell.starts_with(' ')
        || cell.ends_with(' ');
    if needs_quotes {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_string()
    }
}

fn serialize_delimited(value: &DataValue, delimiter: char) -> String {
    if matches!(value, DataValue::Arr(items) if items.is_empty())
        || matches!(value, DataValue::Obj(entries) if entries.is_empty())
    {
        return String::new();
    }
    let rows: Vec<IndexMap<String, String>> = match value {
        DataValue::Arr(items) if items.iter().all(|e| matches!(e, DataValue::Obj(_))) => items
            .iter()
            .map(|e| match e {
                DataValue::Obj(entries) => entries
                    .iter()
                    .map(|(k, v)| (k.clone(), csv_cell(v)))
                    .collect(),
                _ => IndexMap::new(),
            })
            .collect(),
        DataValue::Arr(items) if items.iter().all(|e| matches!(e, DataValue::Arr(_))) => {
            let width = items
                .iter()
                .map(|e| {
                    if let DataValue::Arr(row) = e {
                        row.len()
                    } else {
                        0
                    }
                })
                .max()
                .unwrap_or(0)
                .max(1);
            items
                .iter()
                .map(|e| {
                    (0..width)
                        .map(|i| {
                            let cell = if let DataValue::Arr(cells) = e {
                                cells.get(i).map(csv_cell).unwrap_or_default()
                            } else {
                                String::new()
                            };
                            (format!("spalte_{}", i + 1), cell)
                        })
                        .collect()
                })
                .collect()
        }
        DataValue::Arr(items) => items
            .iter()
            .map(|e| IndexMap::from([("wert".to_string(), csv_cell(e))]))
            .collect(),
        DataValue::Obj(entries) => {
            vec![
                entries
                    .iter()
                    .map(|(k, v)| (k.clone(), csv_cell(v)))
                    .collect(),
            ]
        }
        other => vec![IndexMap::from([("wert".to_string(), csv_cell(other))])],
    };
    let mut columns: Vec<String> = Vec::new();
    for row in &rows {
        for key in row.keys() {
            if !columns.contains(key) {
                columns.push(key.clone());
            }
        }
    }
    if columns.is_empty() {
        return String::new();
    }
    let delimiter_text = delimiter.to_string();
    let mut lines: Vec<String> = vec![
        columns
            .iter()
            .map(|c| csv_quote(c, delimiter))
            .collect::<Vec<_>>()
            .join(&delimiter_text),
    ];
    for row in &rows {
        lines.push(
            columns
                .iter()
                .map(|c| csv_quote(row.get(c).map(String::as_str).unwrap_or(""), delimiter))
                .collect::<Vec<_>>()
                .join(&delimiter_text),
        );
    }
    format!("{}\n", lines.join("\n"))
}

fn serialize_json_lines(value: &DataValue) -> String {
    let items: Vec<&DataValue> = match value {
        DataValue::Arr(items) => items.iter().collect(),
        DataValue::Undefined => vec![&DataValue::Null],
        other => vec![other],
    };
    if items.is_empty() {
        return String::new();
    }
    let lines: Vec<String> = items
        .iter()
        .map(|item| {
            let mut out = String::new();
            match item {
                DataValue::Undefined => out.push_str("null"),
                other => json_compact(other, &mut out),
            }
            out
        })
        .collect();
    format!("{}\n", lines.join("\n"))
}

fn ini_scalar(value: &DataValue) -> String {
    match value {
        DataValue::Undefined | DataValue::Null => String::new(),
        DataValue::Bool(flag) => flag.to_string(),
        DataValue::Num(number) => js_number_string(*number),
        DataValue::Str(text) => text.clone(),
        DataValue::Arr(_) | DataValue::Obj(_) => {
            let mut out = String::new();
            json_compact(value, &mut out);
            out
        }
    }
}

fn serialize_ini(value: &DataValue) -> String {
    let owned_source;
    let source: &DataValue = match value {
        DataValue::Arr(items) => {
            let entries: IndexMap<String, DataValue> = items
                .iter()
                .enumerate()
                .map(|(index, item)| (format!("eintrag_{}", index + 1), item.clone()))
                .collect();
            owned_source = DataValue::Obj(entries);
            &owned_source
        }
        other => other,
    };
    let DataValue::Obj(entries) = source else {
        return format!("wert={}\n", ini_scalar(source));
    };

    let mut root_pairs: Vec<(&String, &DataValue)> = Vec::new();
    let mut sections: Vec<(&String, &IndexMap<String, DataValue>)> = Vec::new();
    for (key, item) in entries {
        if matches!(item, DataValue::Undefined) {
            continue;
        }
        if let DataValue::Obj(section) = item {
            sections.push((key, section));
        } else {
            root_pairs.push((key, item));
        }
    }

    let mut lines: Vec<String> = Vec::new();
    for (key, item) in &root_pairs {
        lines.push(format!("{}={}", key, ini_scalar(item)));
    }
    if !root_pairs.is_empty() && !sections.is_empty() {
        lines.push(String::new());
    }
    for (section_index, (name, section)) in sections.iter().enumerate() {
        lines.push(format!("[{name}]"));
        for (key, item) in section.iter() {
            if matches!(item, DataValue::Undefined) {
                continue;
            }
            lines.push(format!("{}={}", key, ini_scalar(item)));
        }
        if section_index + 1 < sections.len() {
            lines.push(String::new());
        }
    }
    let text = lines.join("\n");
    if text.is_empty() {
        String::new()
    } else {
        format!("{text}\n")
    }
}

fn parse_json_lines(text: &str) -> Result<DataValue, String> {
    let mut items = Vec::new();
    for (index, line) in text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .enumerate()
    {
        let value: Json = serde_json::from_str(line).map_err(|_| {
            user_error(&format!(
                "Die JSONL-Datei ist ungültig (Zeile {}). Jede Zeile muss ein gültiges JSON sein.",
                index + 1
            ))
        })?;
        items.push(from_json_value(value));
    }
    Ok(DataValue::Arr(items))
}

fn parse_ini(text: &str) -> DataValue {
    let mut root: IndexMap<String, DataValue> = IndexMap::new();
    let mut current: Option<String> = None;
    for raw in text.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') && line.len() >= 3 {
            let name = line[1..line.len() - 1].trim().to_string();
            if !matches!(root.get(&name), Some(DataValue::Obj(_))) {
                root.insert(name.clone(), DataValue::Obj(IndexMap::new()));
            }
            current = Some(name);
            continue;
        }
        let Some(eq) = line.find(['=', ':']) else { continue };
        if eq == 0 {
            continue;
        }
        let key = line[..eq].trim().to_string();
        if key.is_empty() {
            continue;
        }
        let mut value = line[eq + 1..].trim();
        if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            value = &value[1..value.len() - 1];
        }
        let target = match &current {
            Some(name) => match root.get_mut(name) {
                Some(DataValue::Obj(map)) => map,
                _ => continue,
            },
            None => &mut root,
        };
        target.insert(key, DataValue::Str(value.to_string()));
    }
    DataValue::Obj(root)
}

fn toml_to_data(value: toml::Value) -> DataValue {
    match value {
        toml::Value::String(text) => DataValue::Str(text),
        toml::Value::Integer(number) => DataValue::Num(number as f64),
        toml::Value::Float(number) => DataValue::Num(number),
        toml::Value::Boolean(flag) => DataValue::Bool(flag),
        toml::Value::Datetime(datetime) => DataValue::Str(datetime.to_string()),
        toml::Value::Array(items) => DataValue::Arr(items.into_iter().map(toml_to_data).collect()),
        toml::Value::Table(entries) => DataValue::Obj(
            entries
                .into_iter()
                .map(|(key, item)| (key, toml_to_data(item)))
                .collect(),
        ),
    }
}

fn parse_toml(text: &str) -> Result<DataValue, String> {
    let value: toml::Value = toml::from_str(text).map_err(|_| {
        user_error("Die TOML-Datei ist ungültig. Prüfe Tabellen, Schlüssel und Anführungszeichen.")
    })?;
    Ok(toml_to_data(value))
}

fn data_to_toml(value: &DataValue) -> Result<toml::Value, ()> {
    match value {
        DataValue::Undefined | DataValue::Null => Err(()),
        DataValue::Bool(flag) => Ok(toml::Value::Boolean(*flag)),
        DataValue::Num(number) => {
            if !number.is_finite() {
                return Err(());
            }
            if number.fract() == 0.0 && number.abs() <= 9_007_199_254_740_991.0 {
                Ok(toml::Value::Integer(*number as i64))
            } else {
                Ok(toml::Value::Float(*number))
            }
        }
        DataValue::Str(text) => Ok(toml::Value::String(text.clone())),
        DataValue::Arr(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(data_to_toml(item)?);
            }
            Ok(toml::Value::Array(out))
        }
        DataValue::Obj(entries) => {
            let mut table = toml::map::Map::new();
            for (key, item) in entries {
                if matches!(item, DataValue::Undefined) {
                    continue;
                }
                table.insert(key.clone(), data_to_toml(item)?);
            }
            Ok(toml::Value::Table(table))
        }
    }
}

fn serialize_toml(value: &DataValue) -> Result<String, String> {
    let source = match value {
        DataValue::Arr(items) => DataValue::Obj(IndexMap::from([(
            "eintraege".to_string(),
            DataValue::Arr(items.clone()),
        )])),
        DataValue::Obj(_) => value.clone(),
        other => DataValue::Obj(IndexMap::from([("wert".to_string(), other.clone())])),
    };
    let converted = data_to_toml(&source).map_err(|_| user_error(ERR_TARGET))?;
    let text = toml::to_string(&converted).map_err(|_| user_error(ERR_TARGET))?;
    Ok(if text.ends_with('\n') {
        text
    } else {
        format!("{text}\n")
    })
}

fn column_index(reference: &str) -> usize {
    let letters: String = reference
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect::<String>()
        .to_uppercase();
    let letters = if letters.is_empty() {
        "A".to_string()
    } else {
        letters
    };
    let mut index = 0usize;
    for ch in letters.chars() {
        index = index * 26 + (ch as usize - '@' as usize);
    }
    index.saturating_sub(1)
}

fn parse_sheet(sheet_xml: &str, shared: &[String]) -> Vec<IndexMap<String, String>> {
    let row_re = Regex::new(r"(?s)<row[^>]*>(.*?)</row>").expect("valid row regex");
    let cell_re = Regex::new(r"(?s)<c\b([^>]*?)(?:/>|>(.*?)</c>)").expect("valid cell regex");
    let value_re = Regex::new(r"(?s)<v>(.*?)</v>").expect("valid value regex");
    let text_re = Regex::new(r"(?s)<t[^>]*>(.*?)</t>").expect("valid text regex");
    let mut rows: Vec<Vec<String>> = Vec::new();
    for row_caps in row_re.captures_iter(sheet_xml) {
        let mut cells: Vec<String> = Vec::new();
        for cell_caps in cell_re.captures_iter(&row_caps[1]) {
            let attrs = &cell_caps[1];
            let inner = cell_caps.get(2).map(|m| m.as_str()).unwrap_or("");
            let reference = xml_attribute(attrs, "r").unwrap_or_default();
            let cell_type = xml_attribute(attrs, "t").unwrap_or_default();
            let column = if reference.is_empty() {
                cells.len()
            } else {
                column_index(&reference)
            };
            let value = if cell_type == "s" {
                let raw = value_re
                    .captures(inner)
                    .map(|caps| caps[1].to_string())
                    .unwrap_or_default();
                raw.parse::<usize>()
                    .ok()
                    .and_then(|index| shared.get(index).cloned())
                    .unwrap_or_default()
            } else if cell_type == "inlineStr" {
                text_re
                    .captures_iter(inner)
                    .map(|caps| decode_xml(&caps[1]))
                    .collect::<Vec<_>>()
                    .join("")
            } else if cell_type == "b" {
                let raw = value_re
                    .captures(inner)
                    .map(|caps| caps[1].trim().to_string())
                    .unwrap_or_else(|| "0".to_string());
                if raw == "1" { "true" } else { "false" }.to_string()
            } else {
                value_re
                    .captures(inner)
                    .map(|caps| decode_xml(&caps[1]))
                    .unwrap_or_default()
            };
            if cells.len() <= column {
                cells.resize(column + 1, String::new());
            }
            cells[column] = value;
        }
        if cells.iter().any(|cell| !cell.trim().is_empty()) {
            rows.push(cells);
        }
    }
    if rows.len() < 2 {
        return Vec::new();
    }
    let mut used: HashSet<String> = HashSet::new();
    let headers: Vec<String> = rows[0]
        .iter()
        .enumerate()
        .map(|(index, cell)| {
            let base = if cell.trim().is_empty() {
                format!("spalte_{}", index + 1)
            } else {
                cell.trim().to_string()
            };
            let mut name = base.clone();
            let mut suffix = 2usize;
            while used.contains(&name) {
                name = format!("{base}_{suffix}");
                suffix += 1;
            }
            used.insert(name.clone());
            name
        })
        .collect();
    rows.iter()
        .skip(1)
        .map(|row| {
            let entry: IndexMap<String, String> = headers
                .iter()
                .enumerate()
                .map(|(index, header)| {
                    (
                        header.clone(),
                        row.get(index).cloned().unwrap_or_default(),
                    )
                })
                .collect();
            entry
        })
        .filter(|entry| entry.values().any(|cell| !cell.trim().is_empty()))
        .collect()
}

fn parse_xlsx(bytes: &[u8], target: &str) -> Result<DataValue, String> {
    let files = read_zip(bytes).map_err(|_| {
        user_error("Die Excel-Datei konnte nicht gelesen werden. Möglicherweise ist sie beschädigt oder kein XLSX.")
    })?;
    let read_entry = |name: &str| -> String {
        files
            .get(name)
            .map(|data| String::from_utf8_lossy(data).into_owned())
            .unwrap_or_default()
    };

    let mut shared: Vec<String> = Vec::new();
    let shared_xml = read_entry("xl/sharedStrings.xml");
    let si_re = Regex::new(r"(?s)<si[^>]*>(.*?)</si>").expect("valid si regex");
    let text_re = Regex::new(r"(?s)<t[^>]*>(.*?)</t>").expect("valid t regex");
    for caps in si_re.captures_iter(&shared_xml) {
        let parts: Vec<String> = text_re
            .captures_iter(&caps[1])
            .map(|part| decode_xml(&part[1]))
            .collect();
        shared.push(parts.join(""));
    }

    let mut rel_targets: IndexMap<String, String> = IndexMap::new();
    let rels_xml = read_entry("xl/_rels/workbook.xml.rels");
    let rel_re = Regex::new(r"<Relationship\b([^>]*)/?>").expect("valid rel regex");
    for caps in rel_re.captures_iter(&rels_xml) {
        let attrs = &caps[1];
        if let (Some(id), Some(target_path)) = (xml_attribute(attrs, "Id"), xml_attribute(attrs, "Target")) {
            rel_targets.insert(id, target_path);
        }
    }
    let mut sheet_entries: Vec<(String, String)> = Vec::new();
    let workbook_xml = read_entry("xl/workbook.xml");
    let sheet_re = Regex::new(r"<sheet\b([^>]*)/?>").expect("valid sheet regex");
    for caps in sheet_re.captures_iter(&workbook_xml) {
        let attrs = &caps[1];
        let name = decode_xml(&xml_attribute(attrs, "name").unwrap_or_default())
            .trim()
            .to_string();
        let rid = xml_attribute(attrs, "r:id");
        let Some(raw_target) = rid.and_then(|id| rel_targets.get(&id).cloned()) else {
            continue;
        };
        let mut entry_path = raw_target.replace('\\', "/");
        entry_path = entry_path.trim_start_matches('/').to_string();
        if !entry_path.starts_with("xl/") {
            entry_path = format!("xl/{entry_path}");
        }
        if files.contains_key(&entry_path) {
            let label = if name.is_empty() {
                format!("Tabelle {}", sheet_entries.len() + 1)
            } else {
                name
            };
            sheet_entries.push((label, entry_path));
        }
    }
    if sheet_entries.is_empty() {
        let mut fallback: Vec<(u32, String)> = files
            .keys()
            .filter_map(|name| {
                Regex::new(r"^xl/worksheets/sheet(\d+)\.xml$")
                    .ok()
                    .and_then(|regex| regex.captures(name))
                    .and_then(|caps| caps[1].parse::<u32>().ok())
                    .map(|index| (index, name.clone()))
            })
            .collect();
        fallback.sort_by_key(|(index, _)| *index);
        for (index, (_, name)) in fallback.into_iter().enumerate() {
            sheet_entries.push((format!("Tabelle {}", index + 1), name));
        }
    }
    if sheet_entries.is_empty() {
        return Err(user_error("Die Excel-Datei enthält keine lesbare Tabelle."));
    }

    let parsed_sheets: Vec<(String, Vec<IndexMap<String, String>>)> = sheet_entries
        .iter()
        .map(|(name, path)| {
            let xml = files
                .get(path)
                .map(|data| String::from_utf8_lossy(data).into_owned())
                .unwrap_or_default();
            (name.clone(), parse_sheet(&xml, &shared))
        })
        .filter(|(_, rows)| !rows.is_empty())
        .collect();
    if parsed_sheets.is_empty() {
        return Ok(DataValue::Arr(Vec::new()));
    }
    let to_value = |rows: &[IndexMap<String, String>]| -> DataValue {
        DataValue::Arr(
            rows.iter()
                .map(|row| {
                    DataValue::Obj(
                        row.iter()
                            .map(|(key, value)| (key.clone(), DataValue::Str(value.clone())))
                            .collect(),
                    )
                })
                .collect(),
        )
    };
    if parsed_sheets.len() == 1 {
        return Ok(to_value(&parsed_sheets[0].1));
    }
    if target == "csv" || target == "tsv" {
        let mut combined: Vec<IndexMap<String, String>> = Vec::new();
        for (name, rows) in &parsed_sheets {
            for row in rows {
                let mut entry = IndexMap::new();
                entry.insert("blatt".to_string(), name.clone());
                for (key, value) in row {
                    entry.insert(key.clone(), value.clone());
                }
                combined.push(entry);
            }
        }
        return Ok(to_value(&combined));
    }
    let mut result: IndexMap<String, DataValue> = IndexMap::new();
    for (name, rows) in &parsed_sheets {
        let mut key = name.clone();
        let mut suffix = 2usize;
        while result.contains_key(&key) {
            key = format!("{name} ({suffix})");
            suffix += 1;
        }
        result.insert(key, to_value(rows));
    }
    Ok(DataValue::Obj(result))
}

// ---- XLSX writing --------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum XlsxCell {
    Blank,
    Text(String),
    Number(f64),
    Bool(bool),
}

struct XlsxSheet {
    name: String,
    header: bool,
    rows: Vec<Vec<XlsxCell>>,
}

fn xlsx_clean_text(raw: &str) -> String {
    raw.chars()
        .filter(|c| {
            matches!(c, '\t' | '\n' | '\r')
                || (*c >= ' ' && *c != '\u{FFFE}' && *c != '\u{FFFF}')
        })
        .take(32_767)
        .collect()
}

fn xlsx_escape_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn xlsx_escape_attr(text: &str) -> String {
    xlsx_escape_text(text).replace('"', "&quot;")
}

fn xlsx_numeric_text(text: &str) -> Option<f64> {
    static PLAIN_NUMBER: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(r"^-?(?:0|[1-9][0-9]{0,9})(?:\.[0-9]{1,9})?$").ok()
    });
    if !PLAIN_NUMBER
        .as_ref()
        .is_some_and(|regex| regex.is_match(text))
    {
        return None;
    }
    text.parse::<f64>().ok().filter(|value| value.is_finite())
}

fn xlsx_text_cell(text: &str) -> XlsxCell {
    let cleaned = xlsx_clean_text(text);
    if cleaned.is_empty() {
        XlsxCell::Blank
    } else {
        XlsxCell::Text(cleaned)
    }
}

fn xlsx_cell(value: &DataValue) -> XlsxCell {
    match value {
        DataValue::Undefined | DataValue::Null => XlsxCell::Blank,
        DataValue::Bool(flag) => XlsxCell::Bool(*flag),
        DataValue::Num(number) if number.is_finite() => XlsxCell::Number(*number),
        DataValue::Num(number) => xlsx_text_cell(&js_number_string(*number)),
        DataValue::Str(text) => {
            if text.is_empty() {
                XlsxCell::Blank
            } else if let Some(number) = xlsx_numeric_text(text) {
                XlsxCell::Number(number)
            } else {
                xlsx_text_cell(text)
            }
        }
        DataValue::Arr(_) | DataValue::Obj(_) => {
            let mut out = String::new();
            json_compact(value, &mut out);
            xlsx_text_cell(&out)
        }
    }
}

fn xlsx_records_sheet(name: &str, records: &[IndexMap<String, DataValue>]) -> XlsxSheet {
    let mut columns: Vec<String> = Vec::new();
    for record in records {
        for (key, value) in record {
            if matches!(value, DataValue::Undefined) {
                continue;
            }
            if !columns.contains(key) {
                columns.push(key.clone());
            }
        }
    }
    if columns.is_empty() {
        return XlsxSheet {
            name: name.to_string(),
            header: false,
            rows: Vec::new(),
        };
    }
    let mut rows: Vec<Vec<XlsxCell>> = Vec::with_capacity(records.len() + 1);
    rows.push(columns.iter().map(|column| xlsx_text_cell(column)).collect());
    for record in records {
        rows.push(
            columns
                .iter()
                .map(|column| {
                    record
                        .get(column)
                        .map(xlsx_cell)
                        .unwrap_or(XlsxCell::Blank)
                })
                .collect(),
        );
    }
    XlsxSheet {
        name: name.to_string(),
        header: true,
        rows,
    }
}

fn xlsx_grid_sheet(name: &str, rows: &[Vec<DataValue>]) -> XlsxSheet {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    let cells = rows
        .iter()
        .map(|row| {
            (0..width)
                .map(|index| row.get(index).map(xlsx_cell).unwrap_or(XlsxCell::Blank))
                .collect()
        })
        .collect();
    XlsxSheet {
        name: name.to_string(),
        header: false,
        rows: cells,
    }
}

fn xlsx_array_sheet(name: &str, items: &[DataValue]) -> XlsxSheet {
    if items.is_empty() {
        return XlsxSheet {
            name: name.to_string(),
            header: false,
            rows: Vec::new(),
        };
    }
    if items.iter().all(|item| matches!(item, DataValue::Obj(_))) {
        let records: Vec<IndexMap<String, DataValue>> = items
            .iter()
            .filter_map(|item| match item {
                DataValue::Obj(entries) => Some(entries.clone()),
                _ => None,
            })
            .collect();
        return xlsx_records_sheet(name, &records);
    }
    if items.iter().all(|item| matches!(item, DataValue::Arr(_))) {
        let rows: Vec<Vec<DataValue>> = items
            .iter()
            .filter_map(|item| match item {
                DataValue::Arr(row) => Some(row.clone()),
                _ => None,
            })
            .collect();
        return xlsx_grid_sheet(name, &rows);
    }
    let mut rows: Vec<Vec<XlsxCell>> = vec![vec![XlsxCell::Text("Wert".to_string())]];
    rows.extend(items.iter().map(|item| vec![xlsx_cell(item)]));
    XlsxSheet {
        name: name.to_string(),
        header: true,
        rows,
    }
}

fn xlsx_multi_sheet(value: &DataValue) -> Option<&IndexMap<String, DataValue>> {
    let DataValue::Obj(entries) = value else {
        return None;
    };
    if entries.is_empty() {
        return None;
    }
    let mut has_rows = false;
    for (_, item) in entries {
        let DataValue::Arr(items) = item else {
            return None;
        };
        if items.is_empty() {
            continue;
        }
        has_rows = true;
        let all_objects = items.iter().all(|row| matches!(row, DataValue::Obj(_)));
        let all_arrays = items.iter().all(|row| matches!(row, DataValue::Arr(_)));
        if !all_objects && !all_arrays {
            return None;
        }
    }
    has_rows.then_some(entries)
}

fn sanitize_sheet_name(raw: &str) -> String {
    let replaced: String = raw
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = replaced.trim_matches(|c| c == '\'' || c == ' ');
    let truncated: String = trimmed.chars().take(31).collect();
    let final_name = truncated.trim_end_matches(['\'', ' ']);
    if final_name.is_empty() {
        "Tabelle".to_string()
    } else {
        final_name.to_string()
    }
}

fn unique_sheet_names(raw: &[String]) -> Vec<String> {
    let mut used: HashSet<String> = HashSet::new();
    let mut names = Vec::with_capacity(raw.len());
    for name in raw {
        let base = sanitize_sheet_name(name);
        let mut candidate = base.clone();
        let mut suffix = 2usize;
        while used.contains(&candidate.to_lowercase()) {
            let suffix_text = format!(" ({suffix})");
            let room = 31usize.saturating_sub(suffix_text.chars().count());
            let stem: String = base.chars().take(room).collect();
            candidate = format!("{}{suffix_text}", stem.trim_end());
            suffix += 1;
        }
        used.insert(candidate.to_lowercase());
        names.push(candidate);
    }
    names
}

fn build_xlsx_sheets(value: &DataValue) -> Vec<XlsxSheet> {
    if let Some(entries) = xlsx_multi_sheet(value) {
        let raw_names: Vec<String> = entries.keys().cloned().collect();
        let names = unique_sheet_names(&raw_names);
        let mut sheets = Vec::with_capacity(entries.len());
        for (index, (_, item)) in entries.iter().enumerate() {
            let DataValue::Arr(items) = item else {
                continue;
            };
            sheets.push(xlsx_array_sheet(&names[index], items));
        }
        return sheets;
    }
    let sheet = match value {
        DataValue::Arr(items) => xlsx_array_sheet("Tabelle1", items),
        DataValue::Obj(entries) => xlsx_records_sheet("Tabelle1", &[entries.clone()]),
        other => {
            let cell = xlsx_cell(other);
            let rows = if matches!(cell, XlsxCell::Blank) {
                Vec::new()
            } else {
                vec![vec![cell]]
            };
            XlsxSheet {
                name: "Tabelle1".to_string(),
                header: false,
                rows,
            }
        }
    };
    vec![sheet]
}

fn xlsx_column_name(mut index: usize) -> String {
    let mut letters: Vec<char> = Vec::new();
    loop {
        letters.push((b'A' + (index % 26) as u8) as char);
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    letters.iter().rev().collect()
}

fn xlsx_cell_text(cell: &XlsxCell) -> String {
    match cell {
        XlsxCell::Blank => String::new(),
        XlsxCell::Text(text) => text.clone(),
        XlsxCell::Number(number) => js_number_string(*number),
        XlsxCell::Bool(flag) => flag.to_string(),
    }
}

const XLSX_MAX_ROWS: usize = 1_048_576;
const XLSX_MAX_COLUMNS: usize = 16_384;

fn xlsx_check_limits(rows: usize, cols: usize) -> Result<(), String> {
    if rows > XLSX_MAX_ROWS || cols > XLSX_MAX_COLUMNS {
        return Err(user_error(
            "Die Tabelle ist zu groß für XLSX. Ein Blatt darf höchstens 1.048.576 Zeilen und 16.384 Spalten enthalten.",
        ));
    }
    Ok(())
}

fn xlsx_sheet_xml(sheet: &XlsxSheet) -> String {
    let rows = &sheet.rows;
    let max_cols = rows.iter().map(|row| row.len()).max().unwrap_or(0);
    let mut widths = vec![0usize; max_cols];
    for row in rows {
        for (column, cell) in row.iter().enumerate() {
            let text = xlsx_cell_text(cell);
            for line in text.lines() {
                widths[column] = widths[column].max(line.chars().count());
            }
        }
    }
    let last_cell = if rows.is_empty() || max_cols == 0 {
        "A1".to_string()
    } else {
        format!("A1:{}{}", xlsx_column_name(max_cols - 1), rows.len())
    };
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
    );
    xml.push_str(&format!("<dimension ref=\"{last_cell}\"/>"));
    if sheet.header && !rows.is_empty() {
        xml.push_str("<sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/><selection pane=\"bottomLeft\" activeCell=\"A2\" sqref=\"A2\"/></sheetView></sheetViews>");
    } else {
        xml.push_str("<sheetViews><sheetView workbookViewId=\"0\"/></sheetViews>");
    }
    xml.push_str("<sheetFormatPr defaultRowHeight=\"15\"/>");
    if max_cols > 0 && !rows.is_empty() {
        xml.push_str("<cols>");
        for column in 0..max_cols {
            let width = (widths[column] + 2).clamp(8, 50);
            xml.push_str(&format!(
                "<col min=\"{}\" max=\"{}\" width=\"{width}\" customWidth=\"1\"/>",
                column + 1,
                column + 1
            ));
        }
        xml.push_str("</cols>");
    }
    xml.push_str("<sheetData>");
    for (row_index, row) in rows.iter().enumerate() {
        let excel_row = row_index + 1;
        let is_header = sheet.header && row_index == 0;
        xml.push_str(&format!("<row r=\"{excel_row}\">"));
        for (column, cell) in row.iter().enumerate() {
            if matches!(cell, XlsxCell::Blank) {
                continue;
            }
            let reference = format!("{}{}", xlsx_column_name(column), excel_row);
            let style = if is_header { " s=\"1\"" } else { "" };
            match cell {
                XlsxCell::Blank => {}
                XlsxCell::Text(text) => {
                    xml.push_str(&format!(
                        "<c r=\"{reference}\"{style} t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                        xlsx_escape_text(text)
                    ));
                }
                XlsxCell::Number(number) => {
                    xml.push_str(&format!(
                        "<c r=\"{reference}\"{style}><v>{}</v></c>",
                        js_number_string(*number)
                    ));
                }
                XlsxCell::Bool(flag) => {
                    xml.push_str(&format!(
                        "<c r=\"{reference}\"{style} t=\"b\"><v>{}</v></c>",
                        if *flag { 1 } else { 0 }
                    ));
                }
            }
        }
        xml.push_str("</row>");
    }
    xml.push_str("</sheetData>");
    if sheet.header && !rows.is_empty() && max_cols > 0 {
        xml.push_str(&format!("<autoFilter ref=\"{last_cell}\"/>"));
    }
    xml.push_str("</worksheet>");
    xml
}

fn xlsx_styles_xml() -> String {
    String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><fonts count=\"2\"><font><sz val=\"11\"/><name val=\"Calibri\"/><family val=\"2\"/></font><font><b/><sz val=\"11\"/><name val=\"Calibri\"/><family val=\"2\"/></font></fonts><fills count=\"3\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill><fill><patternFill patternType=\"solid\"><fgColor rgb=\"FFE8EEE9\"/><bgColor indexed=\"64\"/></patternFill></fill></fills><borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"2\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"0\" fontId=\"1\" fillId=\"2\" borderId=\"0\" xfId=\"0\" applyFont=\"1\" applyFill=\"1\"/></cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>",
    )
}

fn serialize_xlsx(value: &DataValue) -> Result<Vec<u8>, String> {
    let sheets = build_xlsx_sheets(value);
    for sheet in &sheets {
        let columns = sheet.rows.iter().map(Vec::len).max().unwrap_or(0);
        xlsx_check_limits(sheet.rows.len(), columns)?;
    }
    let mut overrides = String::new();
    let mut workbook_sheets = String::new();
    let mut workbook_rels = String::new();
    let mut sheet_parts: Vec<(String, Vec<u8>)> = Vec::new();
    for (index, sheet) in sheets.iter().enumerate() {
        let number = index + 1;
        overrides.push_str(&format!(
            "<Override PartName=\"/xl/worksheets/sheet{number}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
        ));
        workbook_sheets.push_str(&format!(
            "<sheet name=\"{}\" sheetId=\"{number}\" r:id=\"rId{number}\"/>",
            xlsx_escape_attr(&sheet.name)
        ));
        workbook_rels.push_str(&format!(
            "<Relationship Id=\"rId{number}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{number}.xml\"/>"
        ));
        sheet_parts.push((
            format!("xl/worksheets/sheet{number}.xml"),
            xlsx_sheet_xml(sheet).into_bytes(),
        ));
    }
    let styles_id = sheets.len() + 1;
    workbook_rels.push_str(&format!(
        "<Relationship Id=\"rId{styles_id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>"
    ));

    let content_types = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>{overrides}<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/><Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/></Types>"
    );
    let root_rels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/><Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties\" Target=\"docProps/app.xml\"/></Relationships>",
    );
    let workbook = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>{workbook_sheets}</sheets></workbook>"
    );
    let workbook_rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{workbook_rels}</Relationships>"
    );
    let core = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><dc:title>Converter</dc:title><dc:creator>Converter</dc:creator></cp:coreProperties>",
    );
    let app = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\" xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\"><Application>Converter</Application></Properties>",
    );

    let mut parts: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".to_string(), content_types.into_bytes()),
        ("_rels/.rels".to_string(), root_rels.into_bytes()),
        ("docProps/core.xml".to_string(), core.into_bytes()),
        ("docProps/app.xml".to_string(), app.into_bytes()),
        ("xl/workbook.xml".to_string(), workbook.into_bytes()),
        ("xl/_rels/workbook.xml.rels".to_string(), workbook_rels.into_bytes()),
        ("xl/styles.xml".to_string(), xlsx_styles_xml().into_bytes()),
    ];
    parts.extend(sheet_parts);
    let entries: Vec<(&str, &[u8])> = parts
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    write_zip(&entries)
}

// ---- text decoding and conversion -----------------------------------------------------------

fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let (pairs, remainder) = bytes.as_chunks::<2>();
    let mut units: Vec<u16> = Vec::with_capacity(pairs.len());
    for pair in pairs {
        units.push(if little_endian {
            u16::from_le_bytes(*pair)
        } else {
            u16::from_be_bytes(*pair)
        });
    }
    let mut text = String::from_utf16_lossy(&units);
    if !remainder.is_empty() {
        text.push('\u{FFFD}');
    }
    if text.starts_with('\u{FEFF}') {
        text.remove(0);
    }
    text
}

pub(crate) fn decode_text_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return decode_utf16(&bytes[2..], true);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return decode_utf16(&bytes[2..], false);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.strip_prefix('\u{FEFF}').unwrap_or(text).to_string(),
        Err(_) => WINDOWS_1252.decode(bytes).0.into_owned(),
    }
}

fn parse_source(text: &str, format: &str, bytes: &[u8], target: &str) -> Result<DataValue, String> {
    if matches!(format, "json" | "yaml" | "toml" | "xml") && text.trim().is_empty() {
        return Err(user_error(ERR_EMPTY));
    }
    match format {
        "xlsx" => parse_xlsx(bytes, target),
        "toml" => parse_toml(text),
        "jsonl" => parse_json_lines(text),
        "ini" => Ok(parse_ini(text)),
        "json" => {
            let value: Json = serde_json::from_str(text).map_err(|_| user_error(ERR_JSON))?;
            Ok(from_json_value(value))
        }
        "yaml" => parse_yaml(text),
        "xml" => parse_xml(text),
        other => Ok(parse_csv_like(text, other)),
    }
}

fn serialize_target(value: &DataValue, target: &str, indent: usize) -> Result<Vec<u8>, String> {
    if target == "xlsx" {
        return serialize_xlsx(value);
    }
    let text = match target {
        "json" => serialize_json(value, indent),
        "jsonl" => serialize_json_lines(value),
        "yaml" => serialize_yaml(value, indent),
        "toml" => serialize_toml(value)?,
        "xml" => serialize_xml(value, indent),
        "csv" => serialize_delimited(value, ','),
        "tsv" => serialize_delimited(value, '\t'),
        "ini" => serialize_ini(value),
        _ => return Err(type_error(ERR_UNDEFINED_TARGET)),
    };
    Ok(text.into_bytes())
}

/// Converts data bytes between the supported data formats.
/// Errors keep the `UserError: ` / `TypeError: ` prefix of the ported source.
pub fn convert_data_bytes(
    bytes: &[u8],
    input_format: &str,
    target_format: &str,
    indent: usize,
) -> Result<Vec<u8>, String> {
    let input = normalize_format(input_format);
    let target = normalize_format(target_format);
    let text = decode_text_bytes(bytes);
    let value = parse_source(&text, &input, bytes, &target)?;
    serialize_target(&value, &target, indent)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert(text: &str, from: &str, to: &str) -> Result<String, String> {
        let bytes = convert_data_bytes(text.as_bytes(), from, to, 2)?;
        Ok(String::from_utf8(bytes).expect("utf8"))
    }

    #[test]
    fn converts_and_rejects_data() {
        assert_eq!(
            convert(r#"{"a":{"b":[1,2]}}"#, "json", "yaml").unwrap(),
            "a:\n  b:\n    - 1\n    - 2\n"
        );
        assert_eq!(
            convert("name;alter\nAnna;34\n", "csv", "json").unwrap(),
            "[\n  {\n    \"name\": \"Anna\",\n    \"alter\": \"34\"\n  }\n]\n"
        );
        assert_eq!(
            convert("<root a=\"1\">Text<b>2</b></root>", "xml", "json").unwrap(),
            "{\n  \"root\": {\n    \"b\": 2,\n    \"#text\": \"Text\",\n    \"@_a\": 1\n  }\n}\n"
        );
        assert!(
            convert("", "json", "yaml")
                .unwrap_err()
                .starts_with("UserError:")
        );
        assert!(
            convert("{\"a\":1}", "json", "txt")
                .unwrap_err()
                .starts_with("TypeError:")
        );
    }

    #[test]
    fn converts_new_data_formats() {
        assert_eq!(
            convert("{\"a\":1}\n{\"a\":2}\n", "jsonl", "json").unwrap(),
            "[\n  {\n    \"a\": 1\n  },\n  {\n    \"a\": 2\n  }\n]\n"
        );
        assert_eq!(
            convert("[1,2]\n", "json", "jsonl").unwrap(),
            "1\n2\n"
        );
        let toml_text = convert("name = \"Anna\"\n[server]\nport = 8080\n", "toml", "json").unwrap();
        assert!(toml_text.contains("\"name\": \"Anna\""));
        assert!(toml_text.contains("\"port\": 8080"));
        let back = convert("{\"name\":\"Anna\",\"server\":{\"port\":8080}}", "json", "toml").unwrap();
        assert!(back.contains("name = \"Anna\""));
        assert!(back.contains("port = 8080"));
        assert_eq!(
            convert("root=1\n[section]\nkey=wert\n", "ini", "json").unwrap(),
            "{\n  \"root\": \"1\",\n  \"section\": {\n    \"key\": \"wert\"\n  }\n}\n"
        );
        assert_eq!(
            convert("{\"a\":1,\"s\":{\"b\":\"x\"}}", "json", "ini").unwrap(),
            "a=1\n\n[s]\nb=x\n"
        );
        assert!(convert("a = ", "toml", "json").unwrap_err().starts_with("UserError:"));
        assert!(convert("{\"a\":null}", "json", "toml").unwrap_err().starts_with("UserError:"));
        assert_eq!(
            convert("<r>&#65;&#x42;&amp;</r>", "xml", "json").unwrap(),
            "{\n  \"r\": \"AB&\"\n}\n"
        );
        let mixed = convert("<p>Hello <b>x</b> world</p>", "xml", "json").unwrap();
        assert!(mixed.contains("\"#text\": \"Hello  world\""), "{mixed}");
        let cols = convert("a,a_2,a\n1,2,3\n", "csv", "json").unwrap();
        assert!(cols.contains("\"a\": \"1\"") && cols.contains("\"a_2\": \"2\"") && cols.contains("\"a_3\": \"3\""), "{cols}");
        let bom = convert("{\"a\":\"x\u{FEFF}\"}", "json", "yaml").unwrap();
        assert!(bom.contains("\\ufeff"), "{bom}");
    }

    #[test]
    fn writes_xlsx_with_types_formatting_and_roundtrips() {
        let json = r#"[{"name":"Anna","alter":34,"aktiv":true,"plz":"01234","notiz":"a & <b>"},{"name":"Ben","alter":28,"aktiv":false,"plz":"10115","notiz":null}]"#;
        let bytes = convert_data_bytes(json.as_bytes(), "json", "xlsx", 2).expect("json to xlsx");
        assert_eq!(&bytes[..2], b"PK");
        let files = read_zip(&bytes).expect("xlsx is a zip");
        for entry in [
            "[Content_Types].xml",
            "_rels/.rels",
            "xl/workbook.xml",
            "xl/_rels/workbook.xml.rels",
            "xl/styles.xml",
            "xl/worksheets/sheet1.xml",
            "docProps/core.xml",
        ] {
            assert!(files.contains_key(entry), "missing {entry}");
        }
        let sheet = String::from_utf8_lossy(&files["xl/worksheets/sheet1.xml"]);
        assert!(sheet.contains("<pane ySplit=\"1\""), "freeze header row: {sheet}");
        assert!(sheet.contains("<autoFilter ref=\"A1:E3\"/>"));
        assert!(sheet.contains("<c r=\"A1\" s=\"1\" t=\"inlineStr\"><is><t xml:space=\"preserve\">name</t></is></c>"));
        assert!(sheet.contains("<c r=\"B2\"><v>34</v></c>"), "number cell: {sheet}");
        assert!(sheet.contains("<c r=\"C2\" t=\"b\"><v>1</v></c>"), "bool cell: {sheet}");
        assert!(sheet.contains("<c r=\"D2\" t=\"inlineStr\"><is><t xml:space=\"preserve\">01234</t></is></c>"), "leading zero stays text: {sheet}");
        assert!(sheet.contains("a &amp; &lt;b&gt;"));
        assert!(!sheet.contains("<b>"));
        assert!(sheet.contains("<cols><col min=\"1\" max=\"1\" width=\"8\" customWidth=\"1\"/>"));
        let workbook = String::from_utf8_lossy(&files["xl/workbook.xml"]);
        assert!(workbook.contains("<sheet name=\"Tabelle1\" sheetId=\"1\" r:id=\"rId1\"/>"));

        let csv = convert_data_bytes(&bytes, "xlsx", "csv", 2).expect("xlsx back to csv");
        let csv = String::from_utf8(csv).expect("csv text");
        assert_eq!(csv, "name,alter,aktiv,plz,notiz\nAnna,34,true,01234,a & <b>\nBen,28,false,10115,\n");
    }

    #[test]
    fn writes_xlsx_multi_sheets_grids_and_names() {
        let json = r#"{"Kunden":[{"name":"Anna"}],"Bestellungen":[{"id":1},{"id":2}],"Sehr langer Name [mit] verbotenen Zeichen und mehr":[]}"#;
        let bytes = convert_data_bytes(json.as_bytes(), "json", "xlsx", 2).expect("multi sheet");
        let files = read_zip(&bytes).expect("zip");
        assert!(files.contains_key("xl/worksheets/sheet1.xml"));
        assert!(files.contains_key("xl/worksheets/sheet2.xml"));
        assert!(files.contains_key("xl/worksheets/sheet3.xml"));
        let workbook = String::from_utf8_lossy(&files["xl/workbook.xml"]);
        assert!(workbook.contains("name=\"Kunden\""));
        assert!(workbook.contains("name=\"Bestellungen\""));
        assert!(workbook.contains("Sehr langer Name _mit_ verboten\""));
        let back = convert_data_bytes(&bytes, "xlsx", "json", 2).expect("back to json");
        let back = String::from_utf8(back).expect("json");
        assert!(back.contains("\"Kunden\""));
        assert!(back.contains("\"Anna\""));
        assert!(back.contains("\"Bestellungen\""));

        let grid_bytes = convert_data_bytes(b"[[1,2],[3,4]]", "json", "xlsx", 2).expect("grid xlsx");
        let grid_files = read_zip(&grid_bytes).expect("grid zip");
        let grid_sheet = String::from_utf8_lossy(&grid_files["xl/worksheets/sheet1.xml"]);
        assert!(grid_sheet.contains("<c r=\"A1\"><v>1</v></c>"));
        assert!(grid_sheet.contains("<c r=\"B2\"><v>4</v></c>"));
        assert!(!grid_sheet.contains("<pane"));

        let scalar_bytes = convert_data_bytes(b"[\"x\",2]", "json", "xlsx", 2).expect("scalar xlsx");
        let scalar_files = read_zip(&scalar_bytes).expect("scalar zip");
        let scalar_sheet = String::from_utf8_lossy(&scalar_files["xl/worksheets/sheet1.xml"]);
        assert!(scalar_sheet.contains(">Wert</t>"));
        assert!(scalar_sheet.contains("<c r=\"A3\"><v>2</v></c>"));

        let object_bytes = convert_data_bytes(b"{\"a\":1,\"b\":\"zwei\"}", "json", "xlsx", 2).expect("object xlsx");
        let object_files = read_zip(&object_bytes).expect("object zip");
        let object_sheet = String::from_utf8_lossy(&object_files["xl/worksheets/sheet1.xml"]);
        assert!(object_sheet.contains(">a</t>"));
        assert!(object_sheet.contains(">zwei</t>"));
    }

    #[test]
    fn xlsx_keeps_blank_rows_and_checks_grid_limits() {
        let json = r#"[{"name":"Anna"},{"name":null},{"name":"Ben"}]"#;
        let bytes = convert_data_bytes(json.as_bytes(), "json", "xlsx", 2).expect("xlsx with blank record");
        let files = read_zip(&bytes).expect("zip");
        let sheet = String::from_utf8_lossy(&files["xl/worksheets/sheet1.xml"]);
        assert!(sheet.contains("<dimension ref=\"A1:A4\"/>"), "{sheet}");
        assert!(sheet.contains("<row r=\"3\"></row>"), "blank record row kept: {sheet}");
        assert!(sheet.contains("<c r=\"A4\" t=\"inlineStr\"><is><t xml:space=\"preserve\">Ben</t></is></c>"), "records after a blank row keep their row: {sheet}");
        assert_eq!(xlsx_check_limits(1_048_576, 16_384), Ok(()));
        assert!(xlsx_check_limits(1_048_577, 1).unwrap_err().contains("zu groß"));
        assert!(xlsx_check_limits(1, 16_385).unwrap_err().contains("zu groß"));
    }

    #[test]
    fn sanitizes_sheet_names_and_clean_text() {
        assert_eq!(sanitize_sheet_name("  [Test]: Blatt/1?* "), "_Test__ Blatt_1__");
        assert_eq!(sanitize_sheet_name("''"), "Tabelle");
        assert_eq!(sanitize_sheet_name(&"x".repeat(40)).chars().count(), 31);
        let names = unique_sheet_names(&["Daten".to_string(), "daten".to_string(), "Daten".to_string()]);
        assert_eq!(names, vec!["Daten", "daten (2)", "Daten (3)"]);
        let long = unique_sheet_names(&["a".repeat(31), "a".repeat(31)]);
        assert!(long[1].ends_with(" (2)"));
        assert_eq!(long[1].chars().count(), 31);
        let long_name = format!("{} bc", "a".repeat(30));
        assert_eq!(sanitize_sheet_name(&long_name), "a".repeat(30));
        let cleaned = xlsx_clean_text("a\u{0001}b\u{FFFF}c\n\td");
        assert_eq!(cleaned, "abc\n\td");
        assert_eq!(xlsx_numeric_text("0123"), None);
        assert_eq!(xlsx_numeric_text("12345678901"), None);
        assert_eq!(xlsx_numeric_text("-12.5"), Some(-12.5));
        assert_eq!(xlsx_numeric_text(" 12"), None);
    }
}
