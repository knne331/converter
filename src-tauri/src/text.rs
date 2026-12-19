//! Text and document conversion: plain text, Markdown, HTML, RTF, DOCX, ODT,
//! PPTX and EPUB. Office and EPUB inputs are parsed into a small document
//! model (headings, lists, quotes, code, tables and links) and rendered to
//! TXT, Markdown or HTML.

use crate::data::decode_text_bytes;
use crate::error::AppError;
use crate::names::natural_compare;
use crate::xml::{decode_html, decode_xml};
use crate::zip::read_zip;
use encoding_rs::WINDOWS_1252;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use regex::{Captures, Regex};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("valid regex")
}

fn tidy(text: &str) -> String {
    let mut cleaned = text.replace("\r\n", "\n").replace('\r', "\n");
    cleaned = re(r"[ \t]+\n").replace_all(&cleaned, "\n").into_owned();
    cleaned = re(r"\n{3,}").replace_all(&cleaned, "\n\n").into_owned();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}\n")
    }
}

fn parse_rtf_unicode(chars: &[char], start: usize, uc_skip: usize) -> Option<(u32, usize)> {
    if start + 1 >= chars.len() || chars[start] != '\\' || chars[start + 1] != 'u' {
        return None;
    }
    let mut k = start + 2;
    let mut negative = false;
    if k < chars.len() && chars[k] == '-' {
        negative = true;
        k += 1;
    }
    let digits_start = k;
    while k < chars.len() && chars[k].is_ascii_digit() {
        k += 1;
    }
    if k == digits_start {
        return None;
    }
    let num_text: String = chars[digits_start..k].iter().collect();
    let value = num_text.parse::<i64>().ok()?;
    let value = if negative { -value } else { value };
    if k < chars.len() && chars[k] == ' ' {
        k += 1;
    }
    let unit = if value < 0 {
        (value + 65536) as u32
    } else {
        value as u32
    };
    let mut skip = uc_skip;
    while skip > 0 && k < chars.len() {
        if k + 3 < chars.len()
            && chars[k] == '\\'
            && chars[k + 1] == '\''
            && chars[k + 2].is_ascii_hexdigit()
            && chars[k + 3].is_ascii_hexdigit()
        {
            k += 4;
        } else if chars[k] == '\\' && k + 1 < chars.len() {
            k += 2;
        } else {
            k += 1;
        }
        skip -= 1;
    }
    Some((unit, k))
}

fn rtf_to_text(rtf: &str) -> String {
    let chars: Vec<char> = rtf.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    let mut uc_skip = 1usize;
    let mut ignorable = 0usize;
    // Each group restores its parent's ignorable state and `\ucN` fallback count.
    let mut stack: Vec<(usize, usize)> = Vec::new();

    while i < chars.len() {
        let ch = chars[i];
        if ch == '{' {
            stack.push((ignorable, uc_skip));
            i += 1;
            continue;
        }
        if ch == '}' {
            if let Some((previous_ignorable, previous_uc_skip)) = stack.pop() {
                ignorable = previous_ignorable;
                uc_skip = previous_uc_skip;
            }
            i += 1;
            continue;
        }
        if ch == '\\' {
            if i + 3 < chars.len()
                && chars[i + 1] == '\''
                && chars[i + 2].is_ascii_hexdigit()
                && chars[i + 3].is_ascii_hexdigit()
            {
                if ignorable == 0 {
                    let hex: String = chars[i + 2..i + 4].iter().collect();
                    if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                        out.push_str(&WINDOWS_1252.decode(&[byte]).0);
                    }
                }
                i += 4;
                continue;
            }
            if i + 1 < chars.len() && chars[i + 1] == '*' {
                ignorable += 1;
                i += 2;
                continue;
            }
            if i + 2 < chars.len()
                && chars[i + 1] == 'u'
                && (chars[i + 2].is_ascii_digit() || chars[i + 2] == '-')
            {
                if let Some((unit, next_i)) = parse_rtf_unicode(&chars, i, uc_skip) {
                    i = next_i;
                    if ignorable == 0 {
                        if (0xD800..=0xDBFF).contains(&unit) {
                            // Non-BMP characters are stored as two UTF-16 surrogate `\uN` units.
                            if let Some((low, after_low)) = parse_rtf_unicode(&chars, i, uc_skip) {
                                if (0xDC00..=0xDFFF).contains(&low) {
                                    let combined =
                                        0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                                    if let Some(c) = char::from_u32(combined) {
                                        out.push(c);
                                    }
                                    i = after_low;
                                    continue;
                                }
                            }
                            out.push('\u{FFFD}');
                        } else if (0xDC00..=0xDFFF).contains(&unit) {
                            out.push('\u{FFFD}');
                        } else if let Some(c) = char::from_u32(unit) {
                            out.push(c);
                        }
                    }
                    continue;
                }
            }
            if i + 1 < chars.len() && chars[i + 1].is_ascii_alphabetic() {
                let mut j = i + 1;
                while j < chars.len() && chars[j].is_ascii_alphabetic() {
                    j += 1;
                }
                let word: String = chars[i + 1..j].iter().collect();
                let mut k = j;
                if k < chars.len() && (chars[k] == '-' || chars[k].is_ascii_digit()) {
                    if chars[k] == '-' {
                        k += 1;
                    }
                    while k < chars.len() && chars[k].is_ascii_digit() {
                        k += 1;
                    }
                }
                let num_text: String = chars[j..k].iter().collect();
                let num = if num_text.is_empty() || num_text == "-" {
                    None
                } else {
                    num_text.parse::<i64>().ok()
                };
                if k < chars.len() && chars[k] == ' ' {
                    k += 1;
                }
                i = k;
                match word.as_str() {
                    "par" | "line" => {
                        if ignorable == 0 {
                            out.push('\n');
                        }
                    }
                    "tab" => {
                        if ignorable == 0 {
                            out.push('\t');
                        }
                    }
                    "uc" => {
                        if let Some(value) = num {
                            uc_skip = value.max(0) as usize;
                        }
                    }
                    "fonttbl" | "colortbl" | "stylesheet" | "info" | "pict" | "object"
                    | "header" | "footer" | "field" => {
                        ignorable += 1;
                    }
                    _ => {}
                }
                continue;
            }
            if i + 1 < chars.len() && matches!(chars[i + 1], '\\' | '{' | '}') {
                if ignorable == 0 {
                    out.push(chars[i + 1]);
                }
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if ch == '\r' || ch == '\n' {
            i += 1;
            continue;
        }
        if ignorable == 0 {
            out.push(ch);
        }
        i += 1;
    }
    tidy(&out)
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn inline_markdown(text: &str) -> String {
    let mut s = escape_html(text);
    s = re(r"`([^`]+)`").replace_all(&s, "<code>$1</code>").into_owned();
    s = re(r"!\[([^\]]*)\]\(([^)\s]+)\)").replace_all(&s, "$1").into_owned();
    s = re(r"\[([^\]]+)\]\(([^)\s]+)\)")
        .replace_all(&s, |caps: &Captures| {
            let label = &caps[1];
            let url = &caps[2];
            let lower = url.to_ascii_lowercase();
            if lower.starts_with("http:") || lower.starts_with("https:") || lower.starts_with("mailto:") {
                format!("<a href=\"{}\">{}</a>", url.replace('"', "%22"), label)
            } else {
                label.to_string()
            }
        })
        .into_owned();
    s = re(r"\*\*([^*]+)\*\*").replace_all(&s, "<strong>$1</strong>").into_owned();
    s = re(r"__([^_]+)__").replace_all(&s, "<strong>$1</strong>").into_owned();
    s = re(r"(^|[^*])\*([^*\n]+)\*").replace_all(&s, "$1<em>$2</em>").into_owned();
    s = re(r"~~([^~]+)~~").replace_all(&s, "<del>$1</del>").into_owned();
    s
}

fn markdown_to_html(markdown: &str) -> String {
    let normalized = markdown.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut out: Vec<String> = Vec::new();
    let mut list_type: Option<&'static str> = None;
    let mut in_code = false;
    let mut paragraph: Vec<String> = Vec::new();

    let flush_paragraph = |out: &mut Vec<String>, paragraph: &mut Vec<String>| {
        if !paragraph.is_empty() {
            let joined = paragraph
                .iter()
                .map(|line| inline_markdown(line))
                .collect::<Vec<_>>()
                .join("<br>");
            out.push(format!("<p>{joined}</p>"));
            paragraph.clear();
        }
    };
    let close_list = |out: &mut Vec<String>, list_type: &mut Option<&'static str>| {
        if let Some(kind) = list_type.take() {
            out.push(format!("</{kind}>"));
        }
    };

    for line in lines {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            flush_paragraph(&mut out, &mut paragraph);
            close_list(&mut out, &mut list_type);
            if in_code {
                out.push("</code></pre>".to_string());
                in_code = false;
            } else {
                out.push("<pre><code>".to_string());
                in_code = true;
            }
            continue;
        }
        if in_code {
            out.push(escape_html(line));
            continue;
        }
        if trimmed.is_empty() {
            flush_paragraph(&mut out, &mut paragraph);
            close_list(&mut out, &mut list_type);
            continue;
        }
        if let Some(caps) = re(r"^(#{1,6})\s+(.*)$").captures(trimmed) {
            flush_paragraph(&mut out, &mut paragraph);
            close_list(&mut out, &mut list_type);
            let level = caps[1].len();
            out.push(format!(
                "<h{level}>{}</h{level}>",
                inline_markdown(&caps[2])
            ));
            continue;
        }
        if re(r"^(-{3,}|\*{3,}|_{3,})$").is_match(trimmed) {
            flush_paragraph(&mut out, &mut paragraph);
            close_list(&mut out, &mut list_type);
            out.push("<hr>".to_string());
            continue;
        }
        let bullet = re(r"^[-*+]\s+(.*)$").captures(trimmed);
        let ordered = re(r"^\d+[.)]\s+(.*)$").captures(trimmed);
        if bullet.is_some() || ordered.is_some() {
            flush_paragraph(&mut out, &mut paragraph);
            let next_type = if bullet.is_some() { "ul" } else { "ol" };
            if list_type != Some(next_type) {
                close_list(&mut out, &mut list_type);
                list_type = Some(next_type);
                out.push(format!("<{next_type}>"));
            }
            let content = bullet
                .as_ref()
                .or(ordered.as_ref())
                .map(|caps| caps[1].to_string())
                .unwrap_or_default();
            out.push(format!("<li>{}</li>", inline_markdown(&content)));
            continue;
        }
        if let Some(caps) = re(r"^>\s?(.*)$").captures(trimmed) {
            flush_paragraph(&mut out, &mut paragraph);
            close_list(&mut out, &mut list_type);
            out.push(format!("<blockquote>{}</blockquote>", inline_markdown(&caps[1])));
            continue;
        }
        if list_type.is_some() {
            close_list(&mut out, &mut list_type);
        }
        paragraph.push(trimmed.to_string());
    }

    flush_paragraph(&mut out, &mut paragraph);
    close_list(&mut out, &mut list_type);
    if in_code {
        out.push("</code></pre>".to_string());
    }
    out.join("\n")
}

fn markdown_to_text(markdown: &str) -> String {
    let normalized = markdown.replace("\r\n", "\n").replace('\r', "\n");
    let text = normalized
        .split('\n')
        .filter(|line| !re(r"^\s*```").is_match(line))
        .map(|line| {
            let mut s = re(r"^\s{0,3}#{1,6}\s+").replace(line, "").into_owned();
            s = re(r"^\s*>\s?").replace(&s, "").into_owned();
            s = re(r"!\[([^\]]*)\]\(([^)\s]+)\)").replace_all(&s, "$1").into_owned();
            s = re(r"\[([^\]]+)\]\(([^)\s]+)\)").replace_all(&s, "$1").into_owned();
            for pattern in [r"\*\*(.*?)\*\*", r"__(.*?)__", r"~~(.*?)~~", r"`(.*?)`"] {
                s = re(pattern).replace_all(&s, "$1").into_owned();
            }
            s = re(r"(^|[^*])\*([^*\n]+)\*").replace_all(&s, "$1$2").into_owned();
            s
        })
        .collect::<Vec<_>>()
        .join("\n");
    tidy(&text)
}

fn text_to_html(text: &str, title: &str) -> String {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let blocks = re(r"\n{2,}")
        .split(&normalized)
        .map(str::trim)
        .filter(|block| !block.is_empty())
        .map(|block| {
            let lines = block
                .split('\n')
                .map(escape_html)
                .collect::<Vec<_>>()
                .join("<br>");
            format!("<p>{lines}</p>")
        })
        .collect::<Vec<_>>()
        .join("\n");
    wrapper(&blocks, title)
}

fn wrapper(body: &str, title: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"de\">\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n</head>\n<body>\n{}\n</body>\n</html>\n",
        escape_html(title),
        body
    )
}

// ---------- Document model ----------

#[derive(Clone, Debug, Default, PartialEq)]
struct Inline {
    text: String,
    bold: bool,
    italic: bool,
    code: bool,
    href: Option<String>,
}

impl Inline {
    fn plain(text: impl Into<String>) -> Self {
        Inline {
            text: text.into(),
            ..Inline::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct TableBlock {
    rows: Vec<Vec<Vec<Inline>>>,
    header_rows: usize,
}

#[derive(Clone, Debug, PartialEq)]
enum Block {
    Heading(u8, Vec<Inline>),
    Paragraph(Vec<Inline>),
    ListItem {
        depth: u8,
        ordered: bool,
        number: Option<u32>,
        content: Vec<Inline>,
    },
    Quote(Vec<Block>),
    Code(String),
    Table(TableBlock),
    Rule,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Document {
    title: Option<String>,
    blocks: Vec<Block>,
}

#[derive(Default)]
struct TableBuilder {
    rows: Vec<Vec<Vec<Inline>>>,
    headers: Vec<bool>,
}

impl TableBuilder {
    fn new() -> Self {
        Self::default()
    }

    fn push_row(&mut self, mut cells: Vec<Vec<Inline>>, header: bool) {
        for cell in cells.iter_mut() {
            *cell = normalize_inlines(cell);
        }
        while cells.last().is_some_and(|cell| cell.is_empty()) {
            cells.pop();
        }
        if cells.is_empty() {
            return;
        }
        self.rows.push(cells);
        self.headers.push(header);
    }

    fn finish(self) -> Option<TableBlock> {
        if self.rows.is_empty() {
            return None;
        }
        let header_rows = self.headers.iter().take_while(|header| **header).count();
        Some(TableBlock {
            rows: self.rows,
            header_rows,
        })
    }
}

fn push_inline(out: &mut Vec<Inline>, mut item: Inline) {
    if item.text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.bold == item.bold
            && last.italic == item.italic
            && last.code == item.code
            && last.href == item.href
        {
            last.text.push_str(&item.text);
            return;
        }
    }
    item.text.shrink_to_fit();
    out.push(item);
}

/// Add text with the formatting from `style` (the text field is ignored).
fn add_text(out: &mut Vec<Inline>, style: &Inline, text: &str) {
    if text.is_empty() {
        return;
    }
    let mut item = style.clone();
    item.text = text.to_string();
    push_inline(out, item);
}

fn trim_trailing_spaces(out: &mut Vec<Inline>) {
    while let Some(last) = out.last_mut() {
        while last.text.ends_with(' ') {
            last.text.pop();
        }
        if last.text.is_empty() {
            out.pop();
        } else {
            break;
        }
    }
}

/// Collapse whitespace, trim paragraph ends and merge equal adjacent styles.
fn normalize_inlines(items: &[Inline]) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    let mut previous_space = true;
    let mut previous_newline = false;
    for item in items {
        let mut text = String::new();
        for ch in item.text.chars() {
            match ch {
                '\r' => {}
                '\n' => {
                    if previous_newline {
                        continue;
                    }
                    if text.ends_with(' ') {
                        text.pop();
                    } else if text.is_empty() {
                        trim_trailing_spaces(&mut out);
                    }
                    text.push('\n');
                    previous_space = true;
                    previous_newline = true;
                }
                ' ' | '\t' => {
                    if previous_space {
                        continue;
                    }
                    text.push(' ');
                    previous_space = true;
                    previous_newline = false;
                }
                other => {
                    text.push(other);
                    previous_space = false;
                    previous_newline = false;
                }
            }
        }
        if text.is_empty() {
            continue;
        }
        let mut cleaned = item.clone();
        cleaned.text = text;
        push_inline(&mut out, cleaned);
    }
    while let Some(last) = out.last_mut() {
        while last.text.ends_with(' ') || last.text.ends_with('\n') {
            last.text.pop();
        }
        if last.text.is_empty() {
            out.pop();
        } else {
            break;
        }
    }
    out
}

fn plain_inline(items: &[Inline]) -> String {
    items.iter().map(|item| item.text.as_str()).collect()
}

fn list_marker(
    counters: &mut HashMap<u8, u32>,
    depth: u8,
    ordered: bool,
    number: Option<u32>,
) -> String {
    counters.retain(|level, _| *level <= depth);
    if ordered {
        let next = counters.entry(depth).or_insert(1);
        let value = number.unwrap_or(*next);
        *next = value + 1;
        format!("{value}. ")
    } else {
        "- ".to_string()
    }
}

fn quote_lines(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            if line.is_empty() {
                ">".to_string()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn collapse_html_ws(text: &str) -> String {
    let mut out = String::new();
    let mut in_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !in_space {
                out.push(' ');
                in_space = true;
            }
        } else {
            out.push(ch);
            in_space = false;
        }
    }
    out
}

// ---------- Renderers ----------

fn tx_blocks(blocks: &[Block]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < blocks.len() {
        if matches!(blocks[index], Block::ListItem { .. }) {
            let mut chunk: Vec<String> = Vec::new();
            let mut counters: HashMap<u8, u32> = HashMap::new();
            while index < blocks.len() {
                let Block::ListItem {
                    depth,
                    ordered,
                    number,
                    content,
                } = &blocks[index]
                else {
                    break;
                };
                let indent = "  ".repeat(usize::from(*depth));
                let marker = list_marker(&mut counters, *depth, *ordered, *number);
                let text = plain_inline(content);
                let mut lines = text.split('\n');
                let first = lines.next().unwrap_or("");
                chunk.push(format!("{indent}{marker}{first}"));
                for line in lines {
                    chunk.push(format!("{indent}  {line}"));
                }
                index += 1;
            }
            parts.push(chunk.join("\n"));
            continue;
        }
        let rendered = match &blocks[index] {
            Block::Heading(_, content) => plain_inline(content),
            Block::Paragraph(content) => plain_inline(content),
            Block::Quote(inner) => quote_lines(&tx_blocks(inner)),
            Block::Code(code) => code.trim_end_matches('\n').to_string(),
            Block::Table(table) => table
                .rows
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|cell| plain_inline(cell))
                        .collect::<Vec<_>>()
                        .join(" | ")
                })
                .collect::<Vec<_>>()
                .join("\n"),
            Block::Rule => "---".to_string(),
            Block::ListItem { .. } => String::new(),
        };
        if !rendered.is_empty() {
            parts.push(rendered);
        }
        index += 1;
    }
    parts.join("\n\n")
}

fn render_txt_document(doc: &Document) -> String {
    tidy(&tx_blocks(&doc.blocks))
}

fn escape_md(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if matches!(ch, '\\' | '*' | '_' | '`' | '[' | ']' | '<') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn encode_md_url(url: &str) -> String {
    url.replace(' ', "%20")
        .replace('(', "%28")
        .replace(')', "%29")
}

fn markdown_code_span(text: &str) -> String {
    let single_line = text.replace('\n', " ");
    let mut longest = 0usize;
    let mut run = 0usize;
    for ch in single_line.chars() {
        if ch == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat(longest + 1);
    if single_line.starts_with('`') || single_line.ends_with('`') {
        format!("{fence} {single_line} {fence}")
    } else {
        format!("{fence}{single_line}{fence}")
    }
}

fn wrap_md_marker(text: &str, marker: &str) -> String {
    let start = text.len() - text.trim_start().len();
    let end = text.trim_end().len();
    if end <= start {
        return text.to_string();
    }
    let leading = &text[..start];
    let trailing = &text[end..];
    format!("{leading}{marker}{}{marker}{trailing}", &text[start..end])
}

fn render_inline_md(items: &[Inline]) -> String {
    let mut out = String::new();
    for item in items {
        let body = if item.code {
            markdown_code_span(&item.text)
        } else {
            escape_md(&item.text).replace('\n', "<br>")
        };
        let mut text = body;
        if item.italic {
            text = wrap_md_marker(&text, "*");
        }
        if item.bold {
            text = wrap_md_marker(&text, "**");
        }
        if let Some(href) = &item.href {
            let label = if item.text.trim().is_empty() {
                escape_md(href)
            } else {
                text
            };
            text = format!("[{label}]({})", encode_md_url(href));
        }
        out.push_str(&text);
    }
    out
}

fn md_code_block(code: &str) -> String {
    let trimmed = code.trim_end_matches('\n');
    let mut longest = 0usize;
    let mut run = 0usize;
    for ch in trimmed.chars() {
        if ch == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat((longest + 1).max(3));
    format!("{fence}\n{trimmed}\n{fence}")
}

fn md_table_cell(items: &[Inline]) -> String {
    let text = render_inline_md(&normalize_inlines(items));
    text.replace('\n', "<br>").replace('|', "\\|")
}

fn md_table(table: &TableBlock) -> String {
    let columns = table
        .rows
        .iter()
        .map(|row| row.len())
        .max()
        .unwrap_or(0);
    if columns == 0 {
        return String::new();
    }
    let mut lines: Vec<String> = Vec::new();
    let cell_at = |row: &[Vec<Inline>], column: usize| -> String {
        row.get(column)
            .map(|cell| md_table_cell(cell))
            .unwrap_or_default()
    };
    let header = &table.rows[0];
    let mut header_line = String::from("|");
    for column in 0..columns {
        header_line.push(' ');
        header_line.push_str(&cell_at(header, column));
        header_line.push_str(" |");
    }
    lines.push(header_line);
    let mut separator = String::from("|");
    for _ in 0..columns {
        separator.push_str(" --- |");
    }
    lines.push(separator);
    for row in table.rows.iter().skip(1) {
        let mut line = String::from("|");
        for column in 0..columns {
            line.push(' ');
            line.push_str(&cell_at(row, column));
            line.push_str(" |");
        }
        lines.push(line);
    }
    lines.join("\n")
}

fn md_blocks(blocks: &[Block]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < blocks.len() {
        if matches!(blocks[index], Block::ListItem { .. }) {
            let mut lines: Vec<String> = Vec::new();
            let mut counters: HashMap<u8, u32> = HashMap::new();
            while index < blocks.len() {
                let Block::ListItem {
                    depth,
                    ordered,
                    number,
                    content,
                } = &blocks[index]
                else {
                    break;
                };
                let indent = "  ".repeat(usize::from(*depth));
                let marker = list_marker(&mut counters, *depth, *ordered, *number);
                let content_md = render_inline_md(content).replace('\n', "<br>");
                lines.push(format!("{indent}{marker}{content_md}"));
                index += 1;
            }
            parts.push(lines.join("\n"));
            continue;
        }
        let rendered = match &blocks[index] {
            Block::Heading(level, content) => {
                let depth = usize::from((*level).clamp(1, 6));
                format!("{} {}", "#".repeat(depth), render_inline_md(content))
            }
            Block::Paragraph(content) => render_inline_md(content),
            Block::Quote(inner) => quote_lines(&md_blocks(inner)),
            Block::Code(code) => md_code_block(code),
            Block::Table(table) => md_table(table),
            Block::Rule => "---".to_string(),
            Block::ListItem { .. } => String::new(),
        };
        if !rendered.trim().is_empty() {
            parts.push(rendered);
        }
        index += 1;
    }
    parts.join("\n\n")
}

fn render_md_document(doc: &Document) -> String {
    tidy(&md_blocks(&doc.blocks))
}

fn render_inline_html(items: &[Inline]) -> String {
    let mut out = String::new();
    for item in items {
        let mut body = escape_html(&item.text).replace('\n', "<br>");
        if item.code {
            body = format!("<code>{body}</code>");
        }
        if item.italic {
            body = format!("<em>{body}</em>");
        }
        if item.bold {
            body = format!("<strong>{body}</strong>");
        }
        if let Some(href) = &item.href {
            body = format!("<a href=\"{}\">{body}</a>", escape_html(href));
        }
        out.push_str(&body);
    }
    out
}

fn html_list_markup(blocks: &[Block], index: &mut usize, depth: u8) -> String {
    let mut out = String::new();
    while *index < blocks.len() {
        let Block::ListItem {
            depth: current_depth,
            ordered,
            ..
        } = &blocks[*index]
        else {
            break;
        };
        let current_depth = *current_depth;
        let ordered = *ordered;
        if current_depth < depth {
            break;
        }
        if current_depth > depth {
            out.push_str(&html_list_markup(blocks, index, current_depth));
            continue;
        }
        let start = if ordered {
            match &blocks[*index] {
                Block::ListItem {
                    number: Some(value),
                    ..
                } if *value != 1 => Some(*value),
                _ => None,
            }
        } else {
            None
        };
        let mut list = match start {
            Some(value) => format!("<ol start=\"{value}\">"),
            None if ordered => "<ol>".to_string(),
            None => "<ul>".to_string(),
        };
        let mut last_number: Option<u32> = None;
        while *index < blocks.len() {
            let Block::ListItem {
                depth: item_depth,
                ordered: item_ordered,
                number: item_number,
                content: item_content,
                ..
            } = &blocks[*index]
            else {
                break;
            };
            if *item_depth != depth || *item_ordered != ordered {
                break;
            }
            if ordered
                && let Some(value) = *item_number
            {
                if last_number.is_some_and(|last| value != last.saturating_add(1)) {
                    break;
                }
                last_number = Some(value);
            }
            let content_html = render_inline_html(item_content);
            *index += 1;
            let mut inner = String::new();
            if *index < blocks.len()
                && let Block::ListItem {
                    depth: child_depth, ..
                } = &blocks[*index]
                && *child_depth > depth
            {
                inner = html_list_markup(blocks, index, *child_depth);
            }
            list.push_str(&format!("<li>{content_html}{inner}</li>"));
        }
        let tag = if ordered { "ol" } else { "ul" };
        list.push_str(&format!("</{tag}>"));
        out.push_str(&list);
    }
    out
}

fn html_blocks_markup(blocks: &[Block]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < blocks.len() {
        if matches!(blocks[index], Block::ListItem { .. }) {
            let start_depth = match &blocks[index] {
                Block::ListItem { depth, .. } => *depth,
                _ => 0,
            };
            parts.push(html_list_markup(blocks, &mut index, start_depth));
            continue;
        }
        let rendered = match &blocks[index] {
            Block::Heading(level, content) => {
                let depth = (*level).clamp(1, 6);
                format!(
                    "<h{depth}>{}</h{depth}>",
                    render_inline_html(content)
                )
            }
            Block::Paragraph(content) => format!("<p>{}</p>", render_inline_html(content)),
            Block::Quote(inner) => format!("<blockquote>{}</blockquote>", html_blocks_markup(inner)),
            Block::Code(code) => {
                format!(
                    "<pre><code>{}</code></pre>",
                    escape_html(code.trim_end_matches('\n'))
                )
            }
            Block::Table(table) => {
                let header_count = table.header_rows.min(table.rows.len());
                let mut html = String::from("<table>");
                if header_count > 0 {
                    html.push_str("<thead>");
                    for row in &table.rows[..header_count] {
                        html.push_str("<tr>");
                        for cell in row {
                            html.push_str(&format!("<th>{}</th>", render_inline_html(cell)));
                        }
                        html.push_str("</tr>");
                    }
                    html.push_str("</thead>");
                }
                if header_count < table.rows.len() {
                    html.push_str("<tbody>");
                    for row in &table.rows[header_count..] {
                        html.push_str("<tr>");
                        for cell in row {
                            html.push_str(&format!("<td>{}</td>", render_inline_html(cell)));
                        }
                        html.push_str("</tr>");
                    }
                    html.push_str("</tbody>");
                }
                html.push_str("</table>");
                html
            }
            Block::Rule => "<hr>".to_string(),
            Block::ListItem { .. } => String::new(),
        };
        if !rendered.is_empty() {
            parts.push(rendered);
        }
        index += 1;
    }
    parts.join("\n")
}

fn render_html_document(doc: &Document, fallback_title: &str) -> String {
    let title = doc
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or(fallback_title);
    wrapper(&html_blocks_markup(&doc.blocks), title)
}

fn safe_href(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let compact: String = trimmed
        .to_ascii_lowercase()
        .chars()
        .filter(|ch| !ch.is_whitespace() && !ch.is_control())
        .collect();
    if compact.starts_with("javascript:")
        || compact.starts_with("vbscript:")
        || compact.starts_with("data:")
    {
        return None;
    }
    Some(trimmed.to_string())
}

// ---------- HTML parser (tolerant) ----------

#[derive(Debug, Clone)]
enum HtmlNode {
    Text(String),
    Element {
        tag: String,
        attrs: HashMap<String, String>,
        children: Vec<HtmlNode>,
    },
}

#[derive(Debug)]
enum HtmlToken {
    Start(String, HashMap<String, String>, bool),
    End(String),
    Text(String),
}

const HTML_VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

const HTML_RAW: &[&str] = &[
    "script", "style", "template", "noscript", "iframe", "object", "canvas", "svg", "math",
];

const HTML_SKIP: &[&str] = &[
    "head",
    "script",
    "style",
    "nav",
    "svg",
    "math",
    "template",
    "noscript",
    "iframe",
    "object",
    "canvas",
    "title",
    "meta",
    "link",
    "base",
    "button",
    "select",
    "option",
    "dialog",
    "input",
    "textarea",
];

fn is_tag_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b':' | b'_' | b'.')
}

/// Find a raw-text end tag such as `</script>`; `</scriptx>` does not count.
fn find_raw_close(lower: &str, from: usize, name: &str) -> Option<usize> {
    let pattern = format!("</{name}");
    let bytes = lower.as_bytes();
    let mut search = from;
    while let Some(offset) = lower[search..].find(&pattern) {
        let start = search + offset;
        let after = start + pattern.len();
        let boundary = after >= bytes.len()
            || matches!(bytes[after], b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n' | 0x0c);
        if boundary {
            return Some(start);
        }
        search = start + 1;
    }
    None
}

fn tokenize_html(html: &str) -> Vec<HtmlToken> {
    let lower = html.to_ascii_lowercase();
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut tokens: Vec<HtmlToken> = Vec::new();
    let mut i = 0usize;
    while i < len {
        if bytes[i] != b'<' {
            let start = i;
            i += 1;
            while i < len && bytes[i] != b'<' {
                i += 1;
            }
            tokens.push(HtmlToken::Text(decode_html(&html[start..i])));
            continue;
        }
        if lower[i..].starts_with("<!--") {
            if let Some(end) = lower[i + 4..].find("-->") {
                i = i + 4 + end + 3;
            } else {
                i = len;
            }
            continue;
        }
        if lower[i..].starts_with("<![cdata[") {
            let content_start = i + 9;
            if let Some(end) = lower[content_start..].find("]]>") {
                tokens.push(HtmlToken::Text(
                    html[content_start..content_start + end].to_string(),
                ));
                i = content_start + end + 3;
            } else {
                tokens.push(HtmlToken::Text(html[content_start..].to_string()));
                i = len;
            }
            continue;
        }
        if lower[i..].starts_with("<!") || lower[i..].starts_with("<?") {
            if let Some(end) = lower[i..].find('>') {
                i += end + 1;
            } else {
                i = len;
            }
            continue;
        }
        if lower[i..].starts_with("</") {
            let mut j = i + 2;
            while j < len && is_tag_name_byte(bytes[j]) {
                j += 1;
            }
            let raw_name = &lower[i + 2..j];
            let name = raw_name.rsplit(':').next().unwrap_or(raw_name).to_string();
            if let Some(end) = lower[j..].find('>') {
                i = j + end + 1;
            } else {
                i = len;
            }
            if !name.is_empty() {
                tokens.push(HtmlToken::End(name));
            }
            continue;
        }
        if i + 1 < len && bytes[i + 1].is_ascii_alphabetic() {
            let name_start = i + 1;
            let mut j = name_start;
            while j < len && is_tag_name_byte(bytes[j]) {
                j += 1;
            }
            let raw_name = &lower[name_start..j];
            let name = raw_name.rsplit(':').next().unwrap_or(raw_name).to_string();
            let mut attrs: HashMap<String, String> = HashMap::new();
            let mut self_closing = false;
            loop {
                while j < len && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j >= len {
                    break;
                }
                if bytes[j] == b'>' {
                    j += 1;
                    break;
                }
                if bytes[j] == b'/' {
                    if j + 1 < len && bytes[j + 1] == b'>' {
                        self_closing = true;
                        j += 2;
                        break;
                    }
                    j += 1;
                    continue;
                }
                let attr_start = j;
                while j < len
                    && !bytes[j].is_ascii_whitespace()
                    && bytes[j] != b'='
                    && bytes[j] != b'>'
                    && bytes[j] != b'/'
                {
                    j += 1;
                }
                if j == attr_start {
                    j += 1;
                    continue;
                }
                let key = lower[attr_start..j].to_string();
                while j < len && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                let mut value = String::new();
                if j < len && bytes[j] == b'=' {
                    j += 1;
                    while j < len && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < len && (bytes[j] == b'"' || bytes[j] == b'\'') {
                        let quote = bytes[j];
                        j += 1;
                        let value_start = j;
                        while j < len && bytes[j] != quote {
                            j += 1;
                        }
                        value = decode_html(&html[value_start..j]);
                        if j < len {
                            j += 1;
                        }
                    } else {
                        let value_start = j;
                        while j < len && !bytes[j].is_ascii_whitespace() && bytes[j] != b'>' {
                            j += 1;
                        }
                        value = decode_html(&html[value_start..j]);
                    }
                }
                if !key.is_empty() {
                    attrs.entry(key).or_insert(value);
                }
            }
            let raw_tag = HTML_RAW.contains(&name.as_str());
            tokens.push(HtmlToken::Start(name.clone(), attrs, self_closing));
            i = j;
            if raw_tag && !self_closing {
                i = find_raw_close(&lower, i, &name).unwrap_or(len);
            }
            continue;
        }
        tokens.push(HtmlToken::Text("<".to_string()));
        i += 1;
    }
    tokens
}

fn build_html_dom(tokens: &[HtmlToken]) -> Vec<HtmlNode> {
    struct Frame {
        tag: String,
        attrs: HashMap<String, String>,
        children: Vec<HtmlNode>,
    }
    let mut stack: Vec<Frame> = vec![Frame {
        tag: "#root".to_string(),
        attrs: HashMap::new(),
        children: Vec::new(),
    }];
    for token in tokens {
        match token {
            HtmlToken::Start(tag, attrs, self_closing) => {
                if *self_closing || HTML_VOID.contains(&tag.as_str()) {
                    if let Some(frame) = stack.last_mut() {
                        frame.children.push(HtmlNode::Element {
                            tag: tag.clone(),
                            attrs: attrs.clone(),
                            children: Vec::new(),
                        });
                    }
                } else {
                    stack.push(Frame {
                        tag: tag.clone(),
                        attrs: attrs.clone(),
                        children: Vec::new(),
                    });
                }
            }
            HtmlToken::End(tag) => {
                if let Some(position) = stack.iter().rposition(|frame| frame.tag == *tag) {
                    if position == 0 {
                        continue;
                    }
                    while stack.len() > position {
                        if let Some(frame) = stack.pop() {
                            let node = HtmlNode::Element {
                                tag: frame.tag,
                                attrs: frame.attrs,
                                children: frame.children,
                            };
                            if let Some(parent) = stack.last_mut() {
                                parent.children.push(node);
                            }
                        }
                    }
                }
            }
            HtmlToken::Text(text) => {
                if let Some(frame) = stack.last_mut() {
                    frame.children.push(HtmlNode::Text(text.clone()));
                }
            }
        }
    }
    while stack.len() > 1 {
        if let Some(frame) = stack.pop() {
            let node = HtmlNode::Element {
                tag: frame.tag,
                attrs: frame.attrs,
                children: frame.children,
            };
            if let Some(parent) = stack.last_mut() {
                parent.children.push(node);
            }
        }
    }
    stack.pop().map(|frame| frame.children).unwrap_or_default()
}

fn html_find_element<'a>(nodes: &'a [HtmlNode], tag: &str) -> Option<(&'a HashMap<String, String>, &'a [HtmlNode])> {
    for node in nodes {
        if let HtmlNode::Element {
            tag: node_tag,
            attrs,
            children,
        } = node
        {
            if node_tag == tag {
                return Some((attrs, children));
            }
            if let Some(found) = html_find_element(children, tag) {
                return Some(found);
            }
        }
    }
    None
}

fn html_dom_text(nodes: &[HtmlNode], out: &mut String, preserve: bool) {
    for node in nodes {
        match node {
            HtmlNode::Text(text) => {
                if preserve {
                    out.push_str(text);
                } else {
                    out.push_str(&collapse_html_ws(text));
                }
            }
            HtmlNode::Element {
                tag,
                children,
                attrs: _,
            } => {
                if HTML_SKIP.contains(&tag.as_str()) {
                    continue;
                }
                if tag == "br" {
                    out.push('\n');
                } else if tag == "img" {
                    continue;
                } else {
                    html_dom_text(children, out, preserve || tag == "pre");
                }
            }
        }
    }
}

fn html_text_of(nodes: &[HtmlNode]) -> String {
    let mut out = String::new();
    html_dom_text(nodes, &mut out, false);
    out
}

fn html_has_block(nodes: &[HtmlNode]) -> bool {
    const BLOCKS: &[&str] = &[
        "p", "div", "ul", "ol", "li", "table", "blockquote", "pre", "hr", "h1", "h2", "h3", "h4",
        "h5", "h6", "section", "article", "main", "header", "footer", "aside", "figure", "dl",
    ];
    nodes.iter().any(|node| match node {
        HtmlNode::Element { tag, children, .. } => {
            BLOCKS.contains(&tag.as_str()) || html_has_block(children)
        }
        HtmlNode::Text(_) => false,
    })
}

fn html_inline(nodes: &[HtmlNode], style: &Inline, depth: u8) -> Vec<Inline> {
    if depth > 128 {
        return Vec::new();
    }
    let mut out: Vec<Inline> = Vec::new();
    for node in nodes {
        match node {
            HtmlNode::Text(text) => {
                add_text(&mut out, style, &collapse_html_ws(text));
            }
            HtmlNode::Element {
                tag,
                attrs,
                children,
            } => {
                if HTML_SKIP.contains(&tag.as_str()) {
                    continue;
                }
                match tag.as_str() {
                    "br" => add_text(&mut out, style, "\n"),
                    "img" => {
                        if let Some(alt) = attrs.get("alt") {
                            if !alt.trim().is_empty() {
                                add_text(&mut out, style, alt);
                            }
                        }
                    }
                    "b" | "strong" => {
                        let mut next = style.clone();
                        next.bold = true;
                        out.extend(html_inline(children, &next, depth + 1));
                    }
                    "i" | "em" | "cite" | "var" | "dfn" => {
                        let mut next = style.clone();
                        next.italic = true;
                        out.extend(html_inline(children, &next, depth + 1));
                    }
                    "code" | "kbd" | "samp" | "tt" => {
                        let mut next = style.clone();
                        next.code = true;
                        out.extend(html_inline(children, &next, depth + 1));
                    }
                    "a" => {
                        let mut next = style.clone();
                        if let Some(href) = attrs.get("href").and_then(|href| safe_href(href)) {
                            next.href = Some(href);
                        }
                        out.extend(html_inline(children, &next, depth + 1));
                    }
                    "ul" | "ol" => {
                        for child in children {
                            if let HtmlNode::Element {
                                tag: child_tag,
                                children: child_children,
                                ..
                            } = child
                            {
                                if child_tag == "li" {
                                    if !out.is_empty() {
                                        add_text(&mut out, style, "\n");
                                    }
                                    add_text(&mut out, style, "- ");
                                    out.extend(html_inline(child_children, style, depth + 1));
                                }
                            }
                        }
                    }
                    tag if html_is_inline_separator(tag) => {
                        if !out.is_empty() {
                            add_text(&mut out, style, "\n");
                        }
                        out.extend(html_inline(children, style, depth + 1));
                    }
                    _ => out.extend(html_inline(children, style, depth + 1)),
                }
            }
        }
    }
    out
}

fn html_is_inline_separator(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "div"
            | "li"
            | "tr"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "blockquote"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "table"
            | "thead"
            | "tbody"
            | "tfoot"
            | "pre"
    )
}

fn flush_pending(pending: &mut Vec<Inline>, blocks: &mut Vec<Block>) {
    let cleaned = normalize_inlines(pending.as_slice());
    pending.clear();
    if !cleaned.is_empty() {
        blocks.push(Block::Paragraph(cleaned));
    }
}

fn html_blocks(nodes: &[HtmlNode], style: &Inline, depth: u8) -> Vec<Block> {
    if depth > 120 {
        return Vec::new();
    }
    let mut blocks: Vec<Block> = Vec::new();
    let mut pending: Vec<Inline> = Vec::new();
    for node in nodes {
        match node {
            HtmlNode::Text(text) => {
                let collapsed = collapse_html_ws(text);
                if !collapsed.is_empty() {
                    add_text(&mut pending, style, &collapsed);
                }
            }
            HtmlNode::Element {
                tag,
                attrs,
                children,
            } => {
                if HTML_SKIP.contains(&tag.as_str()) {
                    continue;
                }
                if attrs.get("role").is_some_and(|role| role == "doc-toc") {
                    continue;
                }
                match tag.as_str() {
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        flush_pending(&mut pending, &mut blocks);
                        let level = tag[1..].parse::<u8>().unwrap_or(1).clamp(1, 6);
                        let inlines = normalize_inlines(&html_inline(children, style, depth + 1));
                        if !inlines.is_empty() {
                            blocks.push(Block::Heading(level, inlines));
                        }
                    }
                    "p" => {
                        flush_pending(&mut pending, &mut blocks);
                        let inlines = normalize_inlines(&html_inline(children, style, depth + 1));
                        if !inlines.is_empty() {
                            blocks.push(Block::Paragraph(inlines));
                        }
                    }
                    "ul" | "ol" => {
                        flush_pending(&mut pending, &mut blocks);
                        html_list(children, tag == "ol", 0, style, depth + 1, &mut blocks, attrs);
                    }
                    "li" => {
                        flush_pending(&mut pending, &mut blocks);
                        let inlines = normalize_inlines(&html_inline(children, style, depth + 1));
                        if !inlines.is_empty() {
                            blocks.push(Block::ListItem {
                                depth: 0,
                                ordered: false,
                                number: None,
                                content: inlines,
                            });
                        }
                    }
                    "blockquote" => {
                        flush_pending(&mut pending, &mut blocks);
                        let inner = html_blocks(children, style, depth + 1);
                        if !inner.is_empty() {
                            blocks.push(Block::Quote(inner));
                        }
                    }
                    "pre" => {
                        flush_pending(&mut pending, &mut blocks);
                        let mut raw = String::new();
                        html_dom_text(children, &mut raw, true);
                        let raw = raw.trim_matches('\n').to_string();
                        if !raw.trim().is_empty() {
                            blocks.push(Block::Code(raw));
                        }
                    }
                    "table" => {
                        flush_pending(&mut pending, &mut blocks);
                        if let Some(table) = html_table(children, style, depth + 1) {
                            blocks.push(Block::Table(table));
                        }
                    }
                    "hr" => {
                        flush_pending(&mut pending, &mut blocks);
                        blocks.push(Block::Rule);
                    }
                    "br" => add_text(&mut pending, style, "\n"),
                    "img" => {
                        if let Some(alt) = attrs.get("alt") {
                            if !alt.trim().is_empty() {
                                add_text(&mut pending, style, alt);
                            }
                        }
                    }
                    "dl" => {
                        flush_pending(&mut pending, &mut blocks);
                        blocks.extend(html_definition_list(children, style, depth + 1));
                    }
                    "caption" => {
                        flush_pending(&mut pending, &mut blocks);
                        let inlines = normalize_inlines(&html_inline(children, style, depth + 1));
                        if !inlines.is_empty() {
                            blocks.push(Block::Paragraph(inlines));
                        }
                    }
                    "tr" | "td" | "th" | "thead" | "tbody" | "tfoot" => {}
                    "div" | "section" | "article" | "main" | "header" | "footer" | "aside"
                    | "body" | "html" | "figure" | "figcaption" | "address" | "center" | "form"
                    | "fieldset" | "details" | "summary" | "search" => {
                        flush_pending(&mut pending, &mut blocks);
                        blocks.extend(html_blocks(children, style, depth + 1));
                    }
                    tag if html_is_inline_element(tag) => {
                        pending.extend(html_inline(std::slice::from_ref(node), style, depth + 1));
                    }
                    _ => {
                        if html_has_block(children) {
                            flush_pending(&mut pending, &mut blocks);
                            blocks.extend(html_blocks(children, style, depth + 1));
                        } else {
                            pending.extend(html_inline(std::slice::from_ref(node), style, depth + 1));
                        }
                    }
                }
            }
        }
    }
    flush_pending(&mut pending, &mut blocks);
    blocks
}

fn html_is_inline_element(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "b"
            | "strong"
            | "i"
            | "em"
            | "cite"
            | "var"
            | "code"
            | "kbd"
            | "samp"
            | "tt"
            | "u"
            | "s"
            | "del"
            | "ins"
            | "span"
            | "font"
            | "small"
            | "big"
            | "mark"
            | "abbr"
            | "sup"
            | "sub"
            | "time"
            | "label"
            | "q"
            | "dfn"
            | "bdi"
            | "bdo"
            | "wbr"
    )
}

fn html_list(
    children: &[HtmlNode],
    ordered: bool,
    depth: u8,
    style: &Inline,
    guard: u8,
    out: &mut Vec<Block>,
    attrs: &HashMap<String, String>,
) {
    let mut number = if ordered {
        attrs
            .get("start")
            .and_then(|value| value.trim().parse::<u32>().ok())
            .unwrap_or(1)
    } else {
        1
    };
    for child in children {
        match child {
            HtmlNode::Text(text) if text.trim().is_empty() => {}
            HtmlNode::Element {
                tag,
                attrs: child_attrs,
                children: child_children,
            } => {
                if tag == "li" {
                    let current = number;
                    if ordered {
                        number = number.saturating_add(1);
                    }
                    let mut inlines: Vec<Inline> = Vec::new();
                    let mut child_lists: Vec<(bool, &HashMap<String, String>, &[HtmlNode])> =
                        Vec::new();
                    for item in child_children {
                        if let HtmlNode::Element {
                            tag: item_tag,
                            attrs: item_attrs,
                            children: item_children,
                        } = item
                        {
                            if item_tag == "ul" || item_tag == "ol" {
                                child_lists.push((
                                    item_tag == "ol",
                                    item_attrs,
                                    item_children.as_slice(),
                                ));
                                continue;
                            }
                        }
                        inlines.extend(html_inline(std::slice::from_ref(item), style, guard + 1));
                    }
                    let cleaned = normalize_inlines(&inlines);
                    if !cleaned.is_empty() {
                        out.push(Block::ListItem {
                            depth,
                            ordered,
                            number: if ordered { Some(current) } else { None },
                            content: cleaned,
                        });
                    }
                    for (nested_ordered, nested_attrs, nested_children) in child_lists {
                        html_list(
                            nested_children,
                            nested_ordered,
                            depth.saturating_add(1),
                            style,
                            guard + 1,
                            out,
                            nested_attrs,
                        );
                    }
                } else if tag == "ul" || tag == "ol" {
                    html_list(
                        child_children,
                        tag == "ol",
                        depth.saturating_add(1),
                        style,
                        guard + 1,
                        out,
                        child_attrs,
                    );
                } else {
                    let inlines =
                        normalize_inlines(&html_inline(std::slice::from_ref(child), style, guard + 1));
                    if !inlines.is_empty() {
                        out.push(Block::ListItem {
                            depth,
                            ordered: false,
                            number: None,
                            content: inlines,
                        });
                    }
                }
            }
            _ => {}
        }
    }
}

fn html_definition_list(children: &[HtmlNode], style: &Inline, guard: u8) -> Vec<Block> {
    let mut blocks = Vec::new();
    for child in children {
        if let HtmlNode::Element {
            tag, children: inner, ..
        } = child
        {
            match tag.as_str() {
                "dt" | "dd" => {
                    let inlines = normalize_inlines(&html_inline(inner, style, guard + 1));
                    if !inlines.is_empty() {
                        blocks.push(Block::Paragraph(inlines));
                    }
                }
                _ => {
                    blocks.extend(html_blocks(
                        std::slice::from_ref(child),
                        style,
                        guard + 1,
                    ));
                }
            }
        }
    }
    blocks
}

fn collect_html_rows<'a>(
    nodes: &'a [HtmlNode],
    in_thead: bool,
    rows: &mut Vec<(&'a [HtmlNode], bool)>,
) {
    for node in nodes {
        if let HtmlNode::Element {
            tag, children, ..
        } = node
        {
            match tag.as_str() {
                "tr" => rows.push((children.as_slice(), in_thead)),
                "thead" => collect_html_rows(children, true, rows),
                "tbody" | "tfoot" => collect_html_rows(children, false, rows),
                _ => collect_html_rows(children, in_thead, rows),
            }
        }
    }
}

fn html_table(nodes: &[HtmlNode], style: &Inline, guard: u8) -> Option<TableBlock> {
    let mut raw_rows: Vec<(&[HtmlNode], bool)> = Vec::new();
    collect_html_rows(nodes, false, &mut raw_rows);
    let mut builder = TableBuilder::new();
    for (cells_children, in_thead) in raw_rows {
        let mut cells: Vec<Vec<Inline>> = Vec::new();
        let mut any_cell = false;
        let mut all_th = true;
        for node in cells_children {
            if let HtmlNode::Element {
                tag,
                attrs,
                children,
            } = node
            {
                if tag != "td" && tag != "th" {
                    continue;
                }
                any_cell = true;
                if tag != "th" {
                    all_th = false;
                }
                let mut inlines = Vec::new();
                inlines.extend(html_inline(children, style, guard + 1));
                let cleaned = normalize_inlines(&inlines);
                let colspan = attrs
                    .get("colspan")
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, 20);
                for _ in 0..colspan {
                    cells.push(cleaned.clone());
                }
            }
        }
        if !any_cell {
            continue;
        }
        let header = in_thead || all_th;
        builder.push_row(cells, header);
    }
    builder.finish()
}

fn parse_html_document(raw: &str) -> Document {
    let tokens = tokenize_html(raw);
    let dom = build_html_dom(&tokens);
    let title = html_find_element(&dom, "title")
        .map(|(_, children)| html_text_of(children).trim().to_string())
        .filter(|title| !title.is_empty());
    let blocks = html_blocks(&dom, &Inline::default(), 0);
    Document { title, blocks }
}

// ---------- XML DOM helpers for Office formats ----------

#[derive(Debug, Clone)]
enum XmlItem {
    Node(XmlNode),
    Text(String),
}

#[derive(Debug, Clone)]
struct XmlNode {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<XmlItem>,
}

impl XmlNode {
    fn local(&self) -> &str {
        self.name.rsplit(':').next().unwrap_or(&self.name)
    }

    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn attr_local(&self, local: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == local || key.rsplit(':').next() == Some(local))
            .map(|(_, value)| value.as_str())
    }

    fn children_nodes(&self) -> impl Iterator<Item = &XmlNode> {
        self.children.iter().filter_map(|child| match child {
            XmlItem::Node(node) => Some(node),
            XmlItem::Text(_) => None,
        })
    }

    fn find_child(&self, local: &str) -> Option<&XmlNode> {
        self.children_nodes().find(|node| node.local() == local)
    }

    fn find_descendant(&self, local: &str) -> Option<&XmlNode> {
        for child in self.children_nodes() {
            if child.local() == local {
                return Some(child);
            }
            if let Some(found) = child.find_descendant(local) {
                return Some(found);
            }
        }
        None
    }

    fn text_content(&self) -> String {
        let mut out = String::new();
        for child in &self.children {
            match child {
                XmlItem::Text(text) => out.push_str(text),
                XmlItem::Node(node) => out.push_str(&node.text_content()),
            }
        }
        out
    }
}

fn node_from_start(element: &BytesStart) -> XmlNode {
    let name = String::from_utf8_lossy(element.name().as_ref()).to_string();
    let mut attrs: Vec<(String, String)> = Vec::new();
    for attr in element.attributes().flatten() {
        let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
        let value = decode_xml(&String::from_utf8_lossy(attr.value.as_ref()));
        attrs.push((key, value));
    }
    XmlNode {
        name,
        attrs,
        children: Vec::new(),
    }
}

fn attach_xml_node(stack: &mut Vec<XmlNode>, root: &mut Option<XmlNode>, node: XmlNode) {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(XmlItem::Node(node));
    } else if root.is_none() {
        *root = Some(node);
    }
}

fn parse_xml_dom(text: &str) -> Result<XmlNode, String> {
    let mut reader = Reader::from_str(text);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<XmlNode> = Vec::new();
    let mut root: Option<XmlNode> = None;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => stack.push(node_from_start(&element)),
            Ok(Event::Empty(element)) => {
                let node = node_from_start(&element);
                attach_xml_node(&mut stack, &mut root, node);
            }
            Ok(Event::End(_)) => {
                if let Some(node) = stack.pop() {
                    attach_xml_node(&mut stack, &mut root, node);
                }
            }
            Ok(Event::Text(text)) => {
                let raw = String::from_utf8_lossy(text.as_ref());
                let decoded = decode_xml(&raw);
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(XmlItem::Text(decoded));
                }
            }
            Ok(Event::CData(data)) => {
                let raw = String::from_utf8_lossy(data.as_ref()).into_owned();
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(XmlItem::Text(raw));
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    root.ok_or_else(|| "XML ist leer.".to_string())
}

fn collect_descendants<'a>(node: &'a XmlNode, local: &str, out: &mut Vec<&'a XmlNode>) {
    for child in node.children_nodes() {
        if child.local() == local {
            out.push(child);
        }
        collect_descendants(child, local, out);
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parent_dir(path: &str) -> &str {
    match path.rfind('/') {
        Some(index) => &path[..=index],
        None => "",
    }
}

fn resolve_part_path(base_dir: &str, target: &str) -> String {
    let without_fragment = target.split('#').next().unwrap_or("");
    let decoded = percent_decode(without_fragment);
    let combined = if let Some(stripped) = decoded.strip_prefix('/') {
        stripped.to_string()
    } else {
        format!("{base_dir}{decoded}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in combined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn core_title(files: &HashMap<String, Vec<u8>>) -> Option<String> {
    let data = files.get("docProps/core.xml")?;
    let root = parse_xml_dom(&String::from_utf8_lossy(data)).ok()?;
    let mut titles: Vec<&XmlNode> = Vec::new();
    collect_descendants(&root, "title", &mut titles);
    titles
        .into_iter()
        .map(|node| node.text_content().trim().to_string())
        .find(|title| !title.is_empty())
}

fn parse_relationships(root: &XmlNode) -> HashMap<String, (String, String)> {
    let mut relationships: HashMap<String, (String, String)> = HashMap::new();
    let mut nodes: Vec<&XmlNode> = Vec::new();
    for child in root.children_nodes() {
        if child.local() == "Relationship" {
            nodes.push(child);
        }
    }
    for node in nodes {
        let Some(id) = node.attr("Id").or_else(|| node.attr("id")) else {
            continue;
        };
        let target = node.attr("Target").or_else(|| node.attr("target")).unwrap_or("");
        let kind = node.attr("Type").or_else(|| node.attr("type")).unwrap_or("");
        if !target.is_empty() {
            relationships.insert(id.to_string(), (kind.to_string(), target.to_string()));
        }
    }
    relationships
}

fn rels_for_part(files: &HashMap<String, Vec<u8>>, part_path: &str) -> HashMap<String, (String, String)> {
    let base_name = part_path.rsplit('/').next().unwrap_or(part_path);
    let rels_path = format!("{}_rels/{}.rels", parent_dir(part_path), base_name);
    files
        .get(&rels_path)
        .and_then(|data| parse_xml_dom(&String::from_utf8_lossy(data)).ok())
        .map(|root| parse_relationships(&root))
        .unwrap_or_default()
}

// ---------- DOCX ----------

fn toggle_on(node: &XmlNode) -> bool {
    match node.attr_local("val") {
        Some(value) => !matches!(
            value.to_ascii_lowercase().as_str(),
            "0" | "false" | "off" | "none"
        ),
        None => true,
    }
}

fn normalize_style_name(value: &str) -> String {
    let lower = value.to_lowercase().replace("_20_", " ");
    lower
        .chars()
        .filter(|ch| !matches!(ch, ' ' | '_' | '-'))
        .collect()
}

const HEADING_PREFIXES: &[&str] = &["heading", "überschrift", "berschrift", "titre"];

fn docx_heading_from_name(raw: &str) -> Option<u8> {
    let normalized = normalize_style_name(raw);
    for &prefix in HEADING_PREFIXES {
        if let Some(rest) = normalized.strip_prefix(prefix) {
            if let Ok(level) = rest.parse::<u8>() {
                return Some(level.clamp(1, 6));
            }
        }
    }
    if normalized == "title" || normalized == "titel" {
        return Some(1);
    }
    None
}

#[derive(Clone, Debug, Default)]
struct DocxStyleInfo {
    name: String,
    based_on: Option<String>,
    outline: Option<u8>,
}

type DocxStyles = HashMap<String, DocxStyleInfo>;

fn docx_styles_from_root(root: &XmlNode) -> DocxStyles {
    let mut styles = DocxStyles::new();
    let mut nodes: Vec<&XmlNode> = Vec::new();
    collect_descendants(root, "style", &mut nodes);
    for node in nodes {
        if node
            .attr_local("type")
            .is_some_and(|kind| kind != "paragraph")
        {
            continue;
        }
        let Some(style_id) = node.attr_local("styleId") else {
            continue;
        };
        let name = node
            .find_child("name")
            .and_then(|child| child.attr_local("val"))
            .unwrap_or(style_id)
            .to_string();
        let based_on = node
            .find_child("basedOn")
            .and_then(|child| child.attr_local("val"))
            .map(str::to_string);
        let outline = node
            .find_child("pPr")
            .and_then(|props| props.find_child("outlineLvl"))
            .and_then(|outline| outline.attr_local("val"))
            .and_then(|value| value.parse::<u8>().ok())
            .filter(|value| *value < 9)
            .map(|value| (value + 1).clamp(1, 6));
        styles.insert(
            style_id.to_string(),
            DocxStyleInfo {
                name,
                based_on,
                outline,
            },
        );
    }
    styles
}

fn docx_style_heading(style_id: &str, styles: &DocxStyles) -> Option<u8> {
    if let Some(level) = docx_heading_from_name(style_id) {
        return Some(level);
    }
    let mut current = Some(style_id);
    let mut visited: HashSet<String> = HashSet::new();
    while let Some(id) = current {
        if !visited.insert(id.to_string()) || visited.len() > 16 {
            break;
        }
        let Some(info) = styles.get(id) else {
            break;
        };
        if let Some(level) = docx_heading_from_name(&info.name).or(info.outline) {
            return Some(level);
        }
        current = info.based_on.as_deref();
    }
    None
}

fn docx_heading_level(paragraph: &XmlNode, styles: &DocxStyles) -> Option<u8> {
    let props = paragraph.find_child("pPr")?;
    if let Some(outline) = props.find_child("outlineLvl") {
        if let Some(value) = outline.attr_local("val").and_then(|v| v.parse::<u8>().ok()) {
            if value < 9 {
                return Some((value + 1).clamp(1, 6));
            }
        }
    }
    let style = props.find_child("pStyle")?.attr_local("val")?;
    docx_style_heading(style, styles)
}

fn numbering_from_root(root: &XmlNode) -> HashMap<String, HashMap<u8, (bool, u32)>> {
    let mut abstracts: HashMap<String, HashMap<u8, (bool, u32)>> = HashMap::new();
    for node in root.children_nodes() {
        if node.local() != "abstractNum" {
            continue;
        }
        let Some(id) = node.attr_local("abstractNumId") else {
            continue;
        };
        let mut levels: HashMap<u8, (bool, u32)> = HashMap::new();
        for level in node.children_nodes().filter(|child| child.local() == "lvl") {
            let Some(ilvl) = level
                .attr_local("ilvl")
                .and_then(|value| value.parse::<u8>().ok())
            else {
                continue;
            };
            let format = level
                .find_child("numFmt")
                .and_then(|child| child.attr_local("val"))
                .unwrap_or("decimal");
            let ordered = !matches!(format, "bullet" | "none");
            let start = level
                .find_child("start")
                .and_then(|child| child.attr_local("val"))
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(1);
            levels.insert(ilvl, (ordered, start));
        }
        abstracts.insert(id.to_string(), levels);
    }
    let mut numbering: HashMap<String, HashMap<u8, (bool, u32)>> = HashMap::new();
    let mut nums: Vec<&XmlNode> = Vec::new();
    collect_descendants(root, "num", &mut nums);
    for num in nums {
        let Some(num_id) = num.attr_local("numId") else {
            continue;
        };
        let Some(abs_id) = num
            .find_child("abstractNumId")
            .and_then(|child| child.attr_local("val"))
        else {
            continue;
        };
        if let Some(levels) = abstracts.get(abs_id) {
            numbering.insert(num_id.to_string(), levels.clone());
        }
    }
    numbering
}

#[derive(Clone)]
struct DocxListInfo {
    depth: u8,
    ordered: bool,
    number: Option<u32>,
}

fn docx_list_info(
    paragraph: &XmlNode,
    numbering: &HashMap<String, HashMap<u8, (bool, u32)>>,
    counters: &mut HashMap<(String, u8), u32>,
) -> Option<DocxListInfo> {
    let props = paragraph.find_child("pPr")?;
    if let Some(num_pr) = props.find_child("numPr") {
        let num_id = num_pr
            .find_child("numId")
            .and_then(|node| node.attr_local("val"))
            .unwrap_or("");
        if num_id.is_empty() || num_id == "0" {
            return None;
        }
        let depth = num_pr
            .find_child("ilvl")
            .and_then(|node| node.attr_local("val"))
            .and_then(|value| value.parse::<u8>().ok())
            .unwrap_or(0)
            .min(8);
        let (ordered, start) = numbering
            .get(num_id)
            .and_then(|levels| levels.get(&depth))
            .copied()
            .unwrap_or((true, 1));
        counters.retain(|(key, level), _| key.as_str() != num_id || *level <= depth);
        if ordered {
            let counter = counters
                .entry((num_id.to_string(), depth))
                .or_insert(start);
            let number = *counter;
            *counter += 1;
            return Some(DocxListInfo {
                depth,
                ordered: true,
                number: Some(number),
            });
        }
        return Some(DocxListInfo {
            depth,
            ordered: false,
            number: None,
        });
    }
    let style = props.find_child("pStyle")?.attr_local("val")?;
    let normalized = normalize_style_name(style);
    let (ordered, rest) = if let Some(rest) = normalized.strip_prefix("listnumber") {
        (true, rest)
    } else if let Some(rest) = normalized.strip_prefix("listbullet") {
        (false, rest)
    } else {
        return None;
    };
    let depth = rest
        .parse::<u8>()
        .ok()
        .map(|level| level.saturating_sub(1))
        .unwrap_or(0)
        .min(8);
    let key = format!("style-{style}");
    counters.retain(|(entry_key, level), _| entry_key != &key || *level <= depth);
    if ordered {
        let counter = counters.entry((key, depth)).or_insert(1);
        let number = *counter;
        *counter += 1;
        Some(DocxListInfo {
            depth,
            ordered: true,
            number: Some(number),
        })
    } else {
        Some(DocxListInfo {
            depth,
            ordered: false,
            number: None,
        })
    }
}

fn docx_run_style(run: &XmlNode, base: &Inline) -> Inline {
    let mut style = base.clone();
    if let Some(props) = run.find_child("rPr") {
        if let Some(bold) = props.find_child("b") {
            style.bold = toggle_on(bold);
        }
        if let Some(italic) = props.find_child("i") {
            style.italic = toggle_on(italic);
        }
    }
    style
}

fn docx_run_inline(
    run: &XmlNode,
    base: &Inline,
    notes: &HashMap<String, String>,
    out: &mut Vec<Inline>,
) {
    let style = docx_run_style(run, base);
    for child in run.children_nodes() {
        match child.local() {
            "t" => add_text(out, &style, &child.text_content()),
            "tab" => add_text(out, &style, "\t"),
            "br" | "cr" => add_text(out, &style, "\n"),
            "noBreakHyphen" => add_text(out, &style, "-"),
            "footnoteReference" | "endnoteReference" => {
                let prefix = if child.local() == "footnoteReference" { "f" } else { "e" };
                if let Some(id) = child.attr_local("id") {
                    if let Some(note) = notes.get(&format!("{prefix}:{id}")) {
                        add_text(out, &style, &format!(" [Anmerkung: {note}]"));
                    }
                }
            }
            "AlternateContent" => {
                for choice in child.children_nodes() {
                    if choice.local() != "Fallback" {
                        docx_inline_container(choice, &style, &HashMap::new(), notes, out);
                    }
                }
            }
            _ => {}
        }
    }
}

fn docx_inline_container(
    container: &XmlNode,
    style: &Inline,
    rels: &HashMap<String, (String, String)>,
    notes: &HashMap<String, String>,
    out: &mut Vec<Inline>,
) {
    for child in container.children_nodes() {
        match child.local() {
            "r" => docx_run_inline(child, style, notes, out),
            "hyperlink" => {
                let mut next = style.clone();
                if let Some(rel_id) = child
                    .attr("r:id")
                    .or_else(|| child.attr("id"))
                {
                    if let Some((_, target)) = rels.get(rel_id) {
                        if let Some(href) = safe_href(target) {
                            next.href = Some(href);
                        }
                    }
                }
                docx_inline_container(child, &next, rels, notes, out);
            }
            "ins" | "moveTo" | "smartTag" | "customXml" | "sdt" | "sdtContent" | "fldSimple"
            | "dir" | "bdo" | "Choice" => docx_inline_container(child, style, rels, notes, out),
            "AlternateContent" => {
                for choice in child.children_nodes() {
                    if choice.local() != "Fallback" {
                        docx_inline_container(choice, style, rels, notes, out);
                    }
                }
            }
            _ => {}
        }
    }
}

fn docx_paragraph_inlines(
    paragraph: &XmlNode,
    rels: &HashMap<String, (String, String)>,
    notes: &HashMap<String, String>,
) -> Vec<Inline> {
    let mut raw: Vec<Inline> = Vec::new();
    docx_inline_container(paragraph, &Inline::default(), rels, notes, &mut raw);
    normalize_inlines(&raw)
}

fn docx_cell_collect(
    parent: &XmlNode,
    rels: &HashMap<String, (String, String)>,
    notes: &HashMap<String, String>,
    out: &mut Vec<Inline>,
    wrote: &mut bool,
) {
    for child in parent.children_nodes() {
        match child.local() {
            "p" => {
                let inlines = docx_paragraph_inlines(child, rels, notes);
                if !inlines.is_empty() {
                    if *wrote {
                        add_text(out, &Inline::default(), "\n");
                    }
                    out.extend(inlines);
                    *wrote = true;
                }
            }
            "tbl" => {
                if let Some(table) = docx_table(child, rels, notes) {
                    for row in &table.rows {
                        let line = row
                            .iter()
                            .map(|cell| plain_inline(cell))
                            .collect::<Vec<_>>()
                            .join(" | ");
                        if !line.trim().is_empty() {
                            if *wrote {
                                add_text(out, &Inline::default(), "\n");
                            }
                            add_text(out, &Inline::default(), &line);
                            *wrote = true;
                        }
                    }
                }
            }
            "sdt" => {
                if let Some(content) = child.find_child("sdtContent") {
                    docx_cell_collect(content, rels, notes, out, wrote);
                }
            }
            "customXml" => docx_cell_collect(child, rels, notes, out, wrote),
            _ => {}
        }
    }
}

fn collect_docx_rows<'a>(nodes: &'a XmlNode, rows: &mut Vec<&'a XmlNode>) {
    for child in nodes.children_nodes() {
        match child.local() {
            "tr" => rows.push(child),
            "sdt" => {
                if let Some(content) = child.find_child("sdtContent") {
                    collect_docx_rows(content, rows);
                }
            }
            "customXml" => collect_docx_rows(child, rows),
            _ => {}
        }
    }
}

fn docx_table(
    table: &XmlNode,
    rels: &HashMap<String, (String, String)>,
    notes: &HashMap<String, String>,
) -> Option<TableBlock> {
    let mut row_nodes: Vec<&XmlNode> = Vec::new();
    collect_docx_rows(table, &mut row_nodes);
    let mut builder = TableBuilder::new();
    let mut first_row = true;
    for row in row_nodes {
        let mut cells: Vec<Vec<Inline>> = Vec::new();
        let mut any = false;
        for cell in row.children_nodes().filter(|node| node.local() == "tc") {
            let mut inlines: Vec<Inline> = Vec::new();
            let mut wrote = false;
            docx_cell_collect(cell, rels, notes, &mut inlines, &mut wrote);
            let cleaned = normalize_inlines(&inlines);
            if !cleaned.is_empty() {
                any = true;
            }
            let span = cell
                .find_child("tcPr")
                .and_then(|props| props.find_child("gridSpan"))
                .and_then(|span| span.attr_local("val"))
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(1)
                .clamp(1, 20);
            for _ in 0..span {
                cells.push(cleaned.clone());
            }
        }
        if !any {
            continue;
        }
        let marked_header = row
            .find_child("trPr")
            .and_then(|props| props.find_child("tblHeader"))
            .is_some_and(toggle_on);
        let all_bold = cells.iter().all(|cell| {
            !cell.is_empty() && cell.iter().all(|inline| inline.bold)
        }) && cells.iter().any(|cell| !cell.is_empty());
        let header = marked_header || (first_row && all_bold);
        first_row = false;
        builder.push_row(cells, header);
    }
    builder.finish()
}

fn docx_collect_blocks(
    parent: &XmlNode,
    blocks: &mut Vec<Block>,
    numbering: &HashMap<String, HashMap<u8, (bool, u32)>>,
    rels: &HashMap<String, (String, String)>,
    styles: &DocxStyles,
    notes: &HashMap<String, String>,
    counters: &mut HashMap<(String, u8), u32>,
) {
    for child in parent.children_nodes() {
        match child.local() {
            "p" => {
                let inlines = docx_paragraph_inlines(child, rels, notes);
                if inlines.is_empty() {
                    continue;
                }
                if let Some(level) = docx_heading_level(child, styles) {
                    blocks.push(Block::Heading(level, inlines));
                } else if let Some(info) = docx_list_info(child, numbering, counters) {
                    blocks.push(Block::ListItem {
                        depth: info.depth,
                        ordered: info.ordered,
                        number: info.number,
                        content: inlines,
                    });
                } else {
                    blocks.push(Block::Paragraph(inlines));
                }
            }
            "tbl" => {
                if let Some(table) = docx_table(child, rels, notes) {
                    blocks.push(Block::Table(table));
                }
            }
            "sdt" => {
                if let Some(content) = child.find_child("sdtContent") {
                    docx_collect_blocks(content, blocks, numbering, rels, styles, notes, counters);
                }
            }
            "customXml" => {
                docx_collect_blocks(child, blocks, numbering, rels, styles, notes, counters)
            }
            "AlternateContent" => {
                for choice in child.children_nodes() {
                    if choice.local() != "Fallback" {
                        docx_collect_blocks(choice, blocks, numbering, rels, styles, notes, counters);
                    }
                }
            }
            _ => {}
        }
    }
}

fn docx_notes_from_files(files: &HashMap<String, Vec<u8>>) -> HashMap<String, String> {
    let mut notes = HashMap::new();
    for (part, prefix, tag) in [
        ("word/footnotes.xml", "f", "footnote"),
        ("word/endnotes.xml", "e", "endnote"),
    ] {
        let Some(data) = files.get(part) else {
            continue;
        };
        let Ok(root) = parse_xml_dom(&String::from_utf8_lossy(data)) else {
            continue;
        };
        for node in root.children_nodes().filter(|node| node.local() == tag) {
            if node
                .attr_local("type")
                .is_some_and(|kind| kind != "normal")
            {
                continue;
            }
            let Some(id) = node.attr_local("id") else {
                continue;
            };
            if id == "0" || id.starts_with('-') {
                continue;
            }
            let text = node
                .text_content()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !text.is_empty() {
                notes.insert(format!("{prefix}:{id}"), text);
            }
        }
    }
    notes
}

fn parse_docx(buffer: &[u8]) -> Result<Document, AppError> {
    let error = || {
        AppError::user(
            "Die Word-Datei konnte nicht gelesen werden. Möglicherweise ist sie beschädigt oder kein DOCX.",
        )
    };
    let files = read_zip(buffer).map_err(|_| error())?;
    let document = files.get("word/document.xml").ok_or_else(error)?;
    let root = parse_xml_dom(&String::from_utf8_lossy(document)).map_err(|_| error())?;
    let numbering = files
        .get("word/numbering.xml")
        .and_then(|data| parse_xml_dom(&String::from_utf8_lossy(data)).ok())
        .map(|numbering_root| numbering_from_root(&numbering_root))
        .unwrap_or_default();
    let styles = files
        .get("word/styles.xml")
        .and_then(|data| parse_xml_dom(&String::from_utf8_lossy(data)).ok())
        .map(|styles_root| docx_styles_from_root(&styles_root))
        .unwrap_or_default();
    let notes = docx_notes_from_files(&files);
    let rels = rels_for_part(&files, "word/document.xml");
    let body = root.find_descendant("body").unwrap_or(&root);
    let mut blocks = Vec::new();
    let mut counters: HashMap<(String, u8), u32> = HashMap::new();
    docx_collect_blocks(
        body,
        &mut blocks,
        &numbering,
        &rels,
        &styles,
        &notes,
        &mut counters,
    );
    Ok(Document {
        title: core_title(&files),
        blocks,
    })
}

// ---------- ODT ----------

#[derive(Clone, Debug, Default)]
struct OdtRawStyle {
    family: String,
    bold: bool,
    italic: bool,
    parent: Option<String>,
    heading: Option<u8>,
}

#[derive(Clone, Debug, Default)]
struct OdtListLevel {
    ordered: bool,
    start: u32,
}

#[derive(Default)]
struct OdtStyles {
    paragraph: HashMap<String, (bool, bool, Option<u8>)>,
    text: HashMap<String, (bool, bool)>,
    lists: HashMap<String, Vec<OdtListLevel>>,
}

fn odt_heading_from_name(name: &str) -> Option<u8> {
    let decoded = name.replace("_20_", " ");
    let lower = decoded.trim().to_lowercase();
    for &prefix in HEADING_PREFIXES {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let digits: String = rest.chars().filter(|ch| ch.is_ascii_digit()).collect();
            if let Ok(level) = digits.parse::<u8>() {
                return Some(level.clamp(1, 6));
            }
        }
    }
    if lower.starts_with("title") || lower.starts_with("titel") {
        return Some(1);
    }
    None
}

fn odt_raw_style(node: &XmlNode) -> Option<(String, OdtRawStyle)> {
    let name = node.attr_local("name")?.to_string();
    let family = node.attr_local("family").unwrap_or("paragraph").to_string();
    let mut style = OdtRawStyle {
        family: family.clone(),
        bold: false,
        italic: false,
        parent: node.attr_local("parent-style-name").map(str::to_string),
        heading: odt_heading_from_name(&name),
    };
    if let Some(props) = node.find_child("text-properties") {
        if let Some(weight) = props.attr_local("font-weight") {
            let lower = weight.trim().to_ascii_lowercase();
            style.bold = lower == "bold" || lower == "bolder"
                || lower.parse::<u32>().is_ok_and(|value| value >= 600);
        }
        if let Some(shape) = props.attr_local("font-style") {
            let lower = shape.trim().to_ascii_lowercase();
            style.italic = lower == "italic" || lower == "oblique";
        }
    }
    Some((name, style))
}

fn odt_collect_styles_from_root(root: &XmlNode, raw: &mut HashMap<String, OdtRawStyle>, lists: &mut HashMap<String, Vec<OdtListLevel>>) {
    let mut style_nodes: Vec<&XmlNode> = Vec::new();
    collect_descendants(root, "style", &mut style_nodes);
    for node in style_nodes {
        if let Some((name, style)) = odt_raw_style(node) {
            raw.insert(name, style);
        }
    }
    let mut list_nodes: Vec<&XmlNode> = Vec::new();
    collect_descendants(root, "list-style", &mut list_nodes);
    for node in list_nodes {
        let Some(name) = node.attr_local("name") else {
            continue;
        };
        let mut levels: Vec<OdtListLevel> = Vec::new();
        for level in node.children_nodes() {
            let level_number = level
                .attr_local("level")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(1)
                .max(1);
            let kind = level.local();
            let is_ordered = kind == "list-level-style-number"
                && !matches!(
                    level.attr_local("num-format").unwrap_or("1"),
                    "bullet" | "none" | "string"
                );
            let start = level
                .attr_local("start-value")
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(1);
            if levels.len() < level_number {
                levels.resize(level_number, OdtListLevel { ordered: false, start: 1 });
            }
            levels[level_number - 1] = OdtListLevel {
                ordered: is_ordered,
                start,
            };
        }
        lists.insert(name.to_string(), levels);
    }
}

fn odt_resolve_style(
    name: &str,
    raw: &HashMap<String, OdtRawStyle>,
    cache: &mut HashMap<String, (bool, bool, Option<u8>)>,
    visiting: &mut Vec<String>,
) -> (bool, bool, Option<u8>) {
    if let Some(found) = cache.get(name) {
        return *found;
    }
    if visiting.iter().any(|item| item == name) {
        return (false, false, None);
    }
    let Some(style) = raw.get(name) else {
        return (false, false, None);
    };
    visiting.push(name.to_string());
    let (parent_bold, parent_italic, parent_heading) = style
        .parent
        .as_deref()
        .map(|parent| odt_resolve_style(parent, raw, cache, visiting))
        .unwrap_or((false, false, None));
    visiting.pop();
    let resolved = (
        style.bold || parent_bold,
        style.italic || parent_italic,
        style.heading.or(parent_heading),
    );
    cache.insert(name.to_string(), resolved);
    resolved
}

fn build_odt_styles(files: &HashMap<String, Vec<u8>>) -> OdtStyles {
    let mut raw: HashMap<String, OdtRawStyle> = HashMap::new();
    let mut lists: HashMap<String, Vec<OdtListLevel>> = HashMap::new();
    for name in ["content.xml", "styles.xml"] {
        if let Some(data) = files.get(name) {
            if let Ok(root) = parse_xml_dom(&String::from_utf8_lossy(data)) {
                odt_collect_styles_from_root(&root, &mut raw, &mut lists);
            }
        }
    }
    let mut cache: HashMap<String, (bool, bool, Option<u8>)> = HashMap::new();
    let mut resolved: HashMap<String, (bool, bool, Option<u8>)> = HashMap::new();
    let names: Vec<String> = raw.keys().cloned().collect();
    for name in names {
        let mut visiting = Vec::new();
        let value = odt_resolve_style(&name, &raw, &mut cache, &mut visiting);
        resolved.insert(name, value);
    }
    let mut styles = OdtStyles {
        lists,
        ..OdtStyles::default()
    };
    for (name, (bold, italic, heading)) in resolved {
        let family = raw.get(&name).map(|style| style.family.as_str()).unwrap_or("paragraph");
        if family == "text" {
            styles.text.insert(name, (bold, italic));
        } else if family == "paragraph" || family == "heading" {
            styles.paragraph.insert(name, (bold, italic, heading));
        } else {
            styles.text.insert(name.clone(), (bold, italic));
            styles.paragraph.insert(name, (bold, italic, heading));
        }
    }
    styles
}

fn odt_apply_style(base: &Inline, name: Option<&str>, styles: &OdtStyles, paragraph: bool) -> Inline {
    let mut style = base.clone();
    if let Some(name) = name {
        if paragraph {
            if let Some((bold, italic, _)) = styles.paragraph.get(name) {
                style.bold |= *bold;
                style.italic |= *italic;
            }
        } else if let Some((bold, italic)) = styles.text.get(name) {
            style.bold |= *bold;
            style.italic |= *italic;
        }
    }
    style
}

fn odt_inline(
    parent: &XmlNode,
    style: &Inline,
    styles: &OdtStyles,
    out: &mut Vec<Inline>,
    depth: u8,
) {
    if depth > 128 {
        return;
    }
    for child in &parent.children {
        match child {
            XmlItem::Text(text) => add_text(out, style, text),
            XmlItem::Node(node) => match node.local() {
                "span" => {
                    let next = odt_apply_style(style, node.attr_local("style-name"), styles, false);
                    odt_inline(node, &next, styles, out, depth + 1);
                }
                "a" => {
                    let mut next = style.clone();
                    if let Some(href) = node.attr_local("href").and_then(safe_href) {
                        next.href = Some(href);
                    }
                    odt_inline(node, &next, styles, out, depth + 1);
                }
                "s" => {
                    let count = node
                        .attr_local("c")
                        .and_then(|value| value.parse::<usize>().ok())
                        .unwrap_or(1)
                        .clamp(1, 200);
                    add_text(out, style, &" ".repeat(count));
                }
                "tab" => add_text(out, style, "\t"),
                "line-break" => add_text(out, style, "\n"),
                "note" => {
                    if let Some(body) = node.find_child("note-body") {
                        let mut inner: Vec<Inline> = Vec::new();
                        odt_inline(body, &Inline::default(), styles, &mut inner, depth + 1);
                        let cleaned = normalize_inlines(&inner);
                        let text = plain_inline(&cleaned);
                        if !text.trim().is_empty() {
                            add_text(out, style, &format!(" [Anmerkung: {text}]"));
                        }
                    }
                }
                "annotation" | "annotation-end" | "bookmark" | "bookmark-start" | "bookmark-end"
                | "reference-mark" | "reference-mark-start" | "reference-mark-end"
                | "tracked-changes" | "changed-region" | "change" | "soft-page-break"
                | "index-mark" | "note-citation" | "page-number" | "page-count" => {}
                "ruby" => {
                    if let Some(base) = node.find_child("ruby-base") {
                        odt_inline(base, style, styles, out, depth + 1);
                    }
                }
                "frame" => {
                    let alt = node
                        .find_child("title")
                        .or_else(|| node.find_child("desc"))
                        .map(|title| title.text_content().trim().to_string())
                        .filter(|title| !title.is_empty());
                    if let Some(alt) = alt {
                        add_text(out, style, &alt);
                    }
                }
                _ => odt_inline(node, style, styles, out, depth + 1),
            },
        }
    }
}

fn odt_paragraph_style(node: &XmlNode, styles: &OdtStyles) -> Inline {
    odt_apply_style(&Inline::default(), node.attr_local("style-name"), styles, true)
}

fn odt_paragraph_inlines(node: &XmlNode, styles: &OdtStyles) -> Vec<Inline> {
    let base = odt_paragraph_style(node, styles);
    let mut raw = Vec::new();
    odt_inline(node, &base, styles, &mut raw, 0);
    normalize_inlines(&raw)
}

fn odt_list(
    list: &XmlNode,
    depth: u8,
    inherited_style: Option<&str>,
    styles: &OdtStyles,
    counters: &mut HashMap<u8, u32>,
    out: &mut Vec<Block>,
) {
    if depth > 16 {
        return;
    }
    let current_style = list.attr_local("style-name").or(inherited_style);
    let (ordered, start) = current_style
        .and_then(|name| styles.lists.get(name))
        .and_then(|levels| levels.get(usize::from(depth)))
        .map(|level| (level.ordered, level.start))
        .unwrap_or((false, 1));
    for child in list.children_nodes() {
        match child.local() {
            "list-item" | "list-header" => {
                let mut inlines: Vec<Inline> = Vec::new();
                let mut nested_lists: Vec<&XmlNode> = Vec::new();
                for item in child.children_nodes() {
                    match item.local() {
                        "p" | "h" => {
                            let norm = odt_paragraph_inlines(item, styles);
                            if !norm.is_empty() {
                                if !inlines.is_empty() {
                                    add_text(&mut inlines, &Inline::default(), "\n");
                                }
                                inlines.extend(norm);
                            }
                        }
                        "list" => nested_lists.push(item),
                        "annotation" | "annotation-end" | "soft-page-break" => {}
                        _ => {
                            let mut inner = Vec::new();
                            odt_inline(item, &Inline::default(), styles, &mut inner, 0);
                            let norm = normalize_inlines(&inner);
                            if !norm.is_empty() {
                                if !inlines.is_empty() {
                                    add_text(&mut inlines, &Inline::default(), "\n");
                                }
                                inlines.extend(norm);
                            }
                        }
                    }
                }
                let cleaned = normalize_inlines(&inlines);
                counters.retain(|level, _| *level <= depth);
                let number = if ordered {
                    let counter = counters.entry(depth).or_insert(start);
                    let value = *counter;
                    *counter += 1;
                    Some(value)
                } else {
                    None
                };
                if !cleaned.is_empty() {
                    out.push(Block::ListItem {
                        depth,
                        ordered,
                        number,
                        content: cleaned,
                    });
                }
                for nested in nested_lists {
                    odt_list(nested, depth + 1, current_style, styles, counters, out);
                }
            }
            "list-item-body" => {
                odt_list(child, depth, current_style, styles, counters, out);
            }
            _ => {}
        }
    }
}

fn odt_cell_inlines(cell: &XmlNode, styles: &OdtStyles) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    let mut wrote = false;
    for child in cell.children_nodes() {
        match child.local() {
            "p" | "h" => {
                let cleaned = odt_paragraph_inlines(child, styles);
                if !cleaned.is_empty() {
                    if wrote {
                        add_text(&mut out, &Inline::default(), "\n");
                    }
                    out.extend(cleaned);
                    wrote = true;
                }
            }
            "list" => {
                let mut blocks = Vec::new();
                let mut counters = HashMap::new();
                odt_list(child, 0, None, styles, &mut counters, &mut blocks);
                let text = tx_blocks(&blocks);
                if !text.trim().is_empty() {
                    if wrote {
                        add_text(&mut out, &Inline::default(), "\n");
                    }
                    add_text(&mut out, &Inline::default(), &text);
                    wrote = true;
                }
            }
            "table" => {
                if let Some(table) = odt_table(child, styles) {
                    let text = table
                        .rows
                        .iter()
                        .map(|row| {
                            row.iter()
                                .map(|cell| plain_inline(cell))
                                .collect::<Vec<_>>()
                                .join(" | ")
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    if !text.trim().is_empty() {
                        if wrote {
                            add_text(&mut out, &Inline::default(), "\n");
                        }
                        add_text(&mut out, &Inline::default(), &text);
                        wrote = true;
                    }
                }
            }
            "annotation" | "annotation-end" => {}
            _ => {}
        }
    }
    normalize_inlines(&out)
}

fn collect_odt_rows<'a>(
    node: &'a XmlNode,
    in_header: bool,
    rows: &mut Vec<(&'a XmlNode, bool)>,
) {
    for child in node.children_nodes() {
        match child.local() {
            "table-header-rows" => collect_odt_rows(child, true, rows),
            "table-row" => rows.push((child, in_header)),
            "table-rows" | "table-row-group" => collect_odt_rows(child, in_header, rows),
            _ => {}
        }
    }
}

fn odt_table(table: &XmlNode, styles: &OdtStyles) -> Option<TableBlock> {
    let mut raw_rows: Vec<(&XmlNode, bool)> = Vec::new();
    collect_odt_rows(table, false, &mut raw_rows);
    let mut builder = TableBuilder::new();
    let mut first_row = true;
    for (row, in_header) in raw_rows {
        let mut cells: Vec<Vec<Inline>> = Vec::new();
        let mut any = false;
        for cell in row.children_nodes() {
            let kind = cell.local();
            if kind != "table-cell" && kind != "covered-table-cell" {
                continue;
            }
            let cleaned = if kind == "covered-table-cell" {
                Vec::new()
            } else {
                odt_cell_inlines(cell, styles)
            };
            if !cleaned.is_empty() {
                any = true;
            }
            let span = cell
                .attr_local("number-columns-spanned")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(1)
                .clamp(1, 20);
            let repeat = cell
                .attr_local("number-columns-repeated")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(1);
            let count = repeat.clamp(1, 1024);
            for _ in 0..count {
                for _ in 0..span {
                    cells.push(cleaned.clone());
                }
            }
        }
        if !any {
            continue;
        }
        let all_bold = cells.iter().all(|cell| {
            !cell.is_empty() && cell.iter().all(|inline| inline.bold)
        }) && cells.iter().any(|cell| !cell.is_empty());
        let header = in_header || (first_row && all_bold);
        first_row = false;
        let row_repeat = row
            .attr_local("number-rows-repeated")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, 8);
        for _ in 0..row_repeat {
            builder.push_row(cells.clone(), header);
        }
    }
    builder.finish()
}

fn odt_collect_blocks(parent: &XmlNode, depth: u8, styles: &OdtStyles, out: &mut Vec<Block>) {
    if depth > 40 {
        return;
    }
    for child in parent.children_nodes() {
        match child.local() {
            "h" => {
                let level = child
                    .attr_local("outline-level")
                    .and_then(|value| value.parse::<u8>().ok())
                    .unwrap_or(1)
                    .clamp(1, 6);
                let inlines = odt_paragraph_inlines(child, styles);
                if !inlines.is_empty() {
                    out.push(Block::Heading(level, inlines));
                }
            }
            "p" => {
                let inlines = odt_paragraph_inlines(child, styles);
                if inlines.is_empty() {
                    continue;
                }
                let heading = child.attr_local("style-name").and_then(|name| {
                    styles
                        .paragraph
                        .get(name)
                        .and_then(|(_, _, heading)| *heading)
                        .or_else(|| odt_heading_from_name(name))
                });
                if let Some(level) = heading {
                    out.push(Block::Heading(level.clamp(1, 6), inlines));
                } else {
                    out.push(Block::Paragraph(inlines));
                }
            }
            "list" => {
                let mut counters = HashMap::new();
                odt_list(child, 0, None, styles, &mut counters, out);
            }
            "table" => {
                if let Some(table) = odt_table(child, styles) {
                    out.push(Block::Table(table));
                }
            }
            "section" => odt_collect_blocks(child, depth + 1, styles, out),
            "table-of-content" | "alphabetical-index" | "illustration-index" | "object-index"
            | "user-index" | "bibliography" | "sequence-decls" | "variable-decls"
            | "user-field-decls" | "tracked-changes" | "soft-page-break" | "annotation"
            | "annotation-end" | "bookmark" | "bookmark-start" | "bookmark-end" => {}
            _ => {}
        }
    }
}

fn parse_odt(buffer: &[u8]) -> Result<Document, AppError> {
    let error = || {
        AppError::user(
            "Die OpenDocument-Datei konnte nicht gelesen werden. Möglicherweise ist sie beschädigt oder kein ODT.",
        )
    };
    let files = read_zip(buffer).map_err(|_| error())?;
    let content = files.get("content.xml").ok_or_else(error)?;
    let root = parse_xml_dom(&String::from_utf8_lossy(content)).map_err(|_| error())?;
    let styles = build_odt_styles(&files);
    let body = root.find_descendant("body").unwrap_or(&root);
    let text = body.find_child("text").unwrap_or(body);
    let mut blocks = Vec::new();
    odt_collect_blocks(text, 0, &styles, &mut blocks);
    let title = files
        .get("meta.xml")
        .and_then(|data| parse_xml_dom(&String::from_utf8_lossy(data)).ok())
        .and_then(|meta| {
            let mut titles: Vec<&XmlNode> = Vec::new();
            collect_descendants(&meta, "title", &mut titles);
            titles
                .into_iter()
                .map(|node| node.text_content().trim().to_string())
                .find(|title| !title.is_empty())
        });
    Ok(Document { title, blocks })
}

// ---------- PPTX ----------

fn pptx_shape_placeholder(shape: &XmlNode) -> (bool, Option<String>) {
    let Some(nv) = shape.find_child("nvSpPr") else {
        return (false, None);
    };
    let Some(nv_pr) = nv.find_child("nvPr") else {
        return (false, None);
    };
    let Some(ph) = nv_pr.find_child("ph") else {
        return (false, None);
    };
    (true, ph.attr_local("type").map(str::to_string))
}

fn pptx_paragraph_inline(paragraph: &XmlNode, out: &mut Vec<Inline>) {
    for child in paragraph.children_nodes() {
        match child.local() {
            "r" => {
                let mut style = Inline::default();
                if let Some(props) = child.find_child("rPr") {
                    if let Some(bold) = props.attr_local("b") {
                        style.bold = bold == "1" || bold.eq_ignore_ascii_case("true");
                    }
                    if let Some(italic) = props.attr_local("i") {
                        style.italic = italic == "1" || italic.eq_ignore_ascii_case("true");
                    }
                }
                for text in child.children_nodes().filter(|node| node.local() == "t") {
                    add_text(out, &style, &text.text_content());
                }
            }
            "br" => add_text(out, &Inline::default(), "\n"),
            "fld" | "pPr" | "endParaRPr" | "m" => {}
            "AlternateContent" => {
                for choice in child.children_nodes() {
                    if choice.local() != "Fallback" {
                        pptx_paragraph_inline(choice, out);
                    }
                }
            }
            _ => {}
        }
    }
}

fn pptx_text_body_blocks(
    body: &XmlNode,
    is_title: bool,
    body_placeholder: bool,
    out: &mut Vec<Block>,
) {
    let mut counters: HashMap<u8, u32> = HashMap::new();
    for paragraph in body.children_nodes().filter(|node| node.local() == "p") {
        let mut raw = Vec::new();
        pptx_paragraph_inline(paragraph, &mut raw);
        let inlines = normalize_inlines(&raw);
        if inlines.is_empty() {
            continue;
        }
        if is_title {
            out.push(Block::Heading(1, inlines));
            continue;
        }
        let props = paragraph.find_child("pPr");
        let has_lvl = props.and_then(|node| node.attr_local("lvl")).is_some();
        let level = props
            .and_then(|node| node.attr_local("lvl"))
            .and_then(|value| value.parse::<u8>().ok())
            .unwrap_or(0)
            .min(8);
        counters.retain(|entry_level, _| *entry_level <= level);
        let bullet_none = props.is_some_and(|node| node.find_child("buNone").is_some());
        let bullet_char = props.is_some_and(|node| node.find_child("buChar").is_some());
        let bullet_blip = props.is_some_and(|node| node.find_child("buBlip").is_some());
        let auto_number = props.and_then(|node| node.find_child("buAutoNum"));
        if bullet_none {
            out.push(Block::Paragraph(inlines));
        } else if let Some(auto) = auto_number {
            let start = auto
                .attr_local("startAt")
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(1);
            let counter = counters.entry(level).or_insert(start);
            let number = *counter;
            *counter += 1;
            out.push(Block::ListItem {
                depth: level,
                ordered: true,
                number: Some(number),
                content: inlines,
            });
        } else if bullet_char || bullet_blip || body_placeholder || has_lvl {
            out.push(Block::ListItem {
                depth: level,
                ordered: false,
                number: None,
                content: inlines,
            });
        } else {
            out.push(Block::Paragraph(inlines));
        }
    }
}

const PPTX_SKIP_PLACEHOLDERS: &[&str] = &["sldNum", "ftr", "dt", "hdr", "sldImg"];

fn pptx_skipped_placeholder(placeholder: Option<&str>) -> bool {
    placeholder.is_some_and(|value| PPTX_SKIP_PLACEHOLDERS.contains(&value))
}

fn pptx_shape_blocks(shape: &XmlNode, out: &mut Vec<Block>) {
    let (has_placeholder, placeholder) = pptx_shape_placeholder(shape);
    if pptx_skipped_placeholder(placeholder.as_deref()) {
        return;
    }
    let Some(text_body) = shape.find_child("txBody") else {
        return;
    };
    let is_title = matches!(placeholder.as_deref(), Some("title" | "ctrTitle"));
    let body_placeholder = matches!(placeholder.as_deref(), Some("body" | "obj"))
        || (has_placeholder && placeholder.is_none());
    pptx_text_body_blocks(text_body, is_title, body_placeholder, out);
}

fn pptx_table(table: &XmlNode) -> Option<TableBlock> {
    let mut builder = TableBuilder::new();
    let mut first_row = true;
    for row in table.children_nodes().filter(|node| node.local() == "tr") {
        let mut cells: Vec<Vec<Inline>> = Vec::new();
        let mut any = false;
        for cell in row.children_nodes().filter(|node| node.local() == "tc") {
            if cell.attr("hMerge") == Some("1") || cell.attr("vMerge") == Some("1") {
                cells.push(Vec::new());
                continue;
            }
            let mut inlines: Vec<Inline> = Vec::new();
            let mut wrote = false;
            if let Some(body) = cell.find_child("txBody") {
                for paragraph in body.children_nodes().filter(|node| node.local() == "p") {
                    let mut raw = Vec::new();
                    pptx_paragraph_inline(paragraph, &mut raw);
                    let cleaned = normalize_inlines(&raw);
                    if !cleaned.is_empty() {
                        if wrote {
                            add_text(&mut inlines, &Inline::default(), "\n");
                        }
                        inlines.extend(cleaned);
                        wrote = true;
                    }
                }
            }
            let cleaned = normalize_inlines(&inlines);
            if !cleaned.is_empty() {
                any = true;
            }
            cells.push(cleaned);
        }
        if !any {
            continue;
        }
        builder.push_row(cells, first_row);
        first_row = false;
    }
    builder.finish()
}

fn pptx_tree_blocks(container: &XmlNode, out: &mut Vec<Block>) {
    for child in container.children_nodes() {
        match child.local() {
            "sp" => pptx_shape_blocks(child, out),
            "grpSp" => pptx_tree_blocks(child, out),
            "graphicFrame" => {
                if let Some(table_node) = child.find_descendant("tbl") {
                    if let Some(table) = pptx_table(table_node) {
                        out.push(Block::Table(table));
                    }
                }
            }
            "AlternateContent" => {
                for choice in child.children_nodes() {
                    if choice.local() != "Fallback" {
                        pptx_tree_blocks(choice, out);
                    }
                }
            }
            _ => {}
        }
    }
}

fn pptx_notes_collect(container: &XmlNode, out: &mut Vec<Block>) {
    for child in container.children_nodes() {
        match child.local() {
            "sp" => {
                let (_, placeholder) = pptx_shape_placeholder(child);
                if pptx_skipped_placeholder(placeholder.as_deref()) {
                    continue;
                }
                let Some(body) = child.find_child("txBody") else {
                    continue;
                };
                for paragraph in body.children_nodes().filter(|node| node.local() == "p") {
                    let mut raw = Vec::new();
                    pptx_paragraph_inline(paragraph, &mut raw);
                    let cleaned = normalize_inlines(&raw);
                    if !cleaned.is_empty() {
                        out.push(Block::Paragraph(cleaned));
                    }
                }
            }
            "grpSp" => pptx_notes_collect(child, out),
            "AlternateContent" => {
                for choice in child.children_nodes() {
                    if choice.local() != "Fallback" {
                        pptx_notes_collect(choice, out);
                    }
                }
            }
            _ => {}
        }
    }
}

fn pptx_slide_paths(files: &HashMap<String, Vec<u8>>) -> Vec<String> {
    let mut ordered: Vec<String> = Vec::new();
    if let Some(presentation) = files.get("ppt/presentation.xml") {
        if let Ok(root) = parse_xml_dom(&String::from_utf8_lossy(presentation)) {
            let rels = rels_for_part(files, "ppt/presentation.xml");
            if let Some(list) = root.find_descendant("sldIdLst") {
                for slide_id in list.children_nodes().filter(|node| node.local() == "sldId") {
                    let Some(rel_id) = slide_id.attr("r:id").or_else(|| slide_id.attr("id")) else {
                        continue;
                    };
                    let Some((_, target)) = rels.get(rel_id) else {
                        continue;
                    };
                    let path = resolve_part_path(parent_dir("ppt/presentation.xml"), target);
                    if files.contains_key(&path) && !ordered.contains(&path) {
                        ordered.push(path);
                    }
                }
            }
        }
    }
    let mut fallback: Vec<(String, u32)> = files
        .keys()
        .filter_map(|name| {
            re(r"^ppt/slides/slide(\d+)\.xml$")
                .captures(name)
                .and_then(|caps| caps[1].parse::<u32>().ok())
                .map(|index| (name.clone(), index))
        })
        .collect();
    fallback.sort_by_key(|(_, index)| *index);
    for (path, _) in fallback {
        if !ordered.contains(&path) {
            ordered.push(path);
        }
    }
    ordered
}

fn parse_pptx(buffer: &[u8]) -> Result<Document, AppError> {
    let files = read_zip(buffer).map_err(|_| {
        AppError::user(
            "Die PowerPoint-Datei konnte nicht gelesen werden. Möglicherweise ist sie beschädigt oder kein PPTX.",
        )
    })?;
    let slides = pptx_slide_paths(&files);
    if slides.is_empty() {
        return Err(AppError::user(
            "Die PowerPoint-Datei enthält keine lesbaren Folien.",
        ));
    }
    let mut blocks: Vec<Block> = Vec::new();
    for name in &slides {
        let Some(data) = files.get(name) else {
            continue;
        };
        let Ok(root) = parse_xml_dom(&String::from_utf8_lossy(data)) else {
            continue;
        };
        if let Some(tree) = root.find_descendant("spTree") {
            pptx_tree_blocks(tree, &mut blocks);
        }
        let rels = rels_for_part(&files, name);
        if let Some((_, target)) = rels
            .values()
            .find(|(kind, _)| kind.ends_with("/notesSlide"))
        {
            let notes_path = resolve_part_path(parent_dir(name), target);
            if let Some(notes_data) = files.get(&notes_path) {
                if let Ok(notes_root) = parse_xml_dom(&String::from_utf8_lossy(notes_data)) {
                    let mut notes = Vec::new();
                    if let Some(tree) = notes_root.find_descendant("spTree") {
                        pptx_notes_collect(tree, &mut notes);
                    }
                    if !notes.is_empty() {
                        blocks.push(Block::Heading(3, vec![Inline::plain("Notizen")]));
                        blocks.extend(notes);
                    }
                }
            }
        }
    }
    if blocks.is_empty() {
        return Err(AppError::user(
            "Die PowerPoint-Datei enthält keinen lesbaren Text.",
        ));
    }
    Ok(Document {
        title: core_title(&files),
        blocks,
    })
}

// ---------- EPUB ----------

fn parse_epub(buffer: &[u8]) -> Result<Document, AppError> {
    let files = read_zip(buffer).map_err(|_| {
        AppError::user(
            "Die EPUB-Datei konnte nicht gelesen werden. Möglicherweise ist sie beschädigt.",
        )
    })?;
    let container = files
        .get("META-INF/container.xml")
        .map(|data| String::from_utf8_lossy(data).into_owned())
        .unwrap_or_default();
    let mut opf_path: Option<String> = parse_xml_dom(&container).ok().and_then(|root| {
        let mut rootfiles: Vec<&XmlNode> = Vec::new();
        collect_descendants(&root, "rootfile", &mut rootfiles);
        rootfiles
            .into_iter()
            .find_map(|node| node.attr("full-path").map(str::to_string))
    });
    if opf_path.is_none() {
        opf_path = re(r#"full-path="([^"]+)""#)
            .captures(&container)
            .map(|caps| decode_html(&caps[1]));
    }

    let mut blocks: Vec<Block> = Vec::new();
    let mut title: Option<String> = None;
    if let Some(opf_path) = opf_path {
        let opf_path = percent_decode(&opf_path);
        if let Some(data) = files.get(&opf_path) {
            let raw = String::from_utf8_lossy(data);
            if let Ok(root) = parse_xml_dom(&raw) {
                let mut titles: Vec<&XmlNode> = Vec::new();
                collect_descendants(&root, "title", &mut titles);
                title = titles
                    .into_iter()
                    .map(|node| node.text_content().trim().to_string())
                    .find(|title| !title.is_empty());
                let mut manifest: HashMap<String, (String, bool, String)> = HashMap::new();
                let mut items: Vec<&XmlNode> = Vec::new();
                collect_descendants(&root, "item", &mut items);
                for item in items {
                    let Some(id) = item.attr("id") else {
                        continue;
                    };
                    let Some(href) = item.attr("href") else {
                        continue;
                    };
                    let properties = item.attr("properties").unwrap_or("");
                    let media = item.attr("media-type").unwrap_or("").to_string();
                    let skip = properties.split_whitespace().any(|value| value == "nav")
                        || re(r"(?i)(^|/)(nav|toc)\.(x?html?|htm)$").is_match(href);
                    manifest.insert(id.to_string(), (href.to_string(), skip, media));
                }
                let base_dir = parent_dir(&opf_path);
                let mut itemrefs: Vec<&XmlNode> = Vec::new();
                collect_descendants(&root, "itemref", &mut itemrefs);
                for itemref in itemrefs {
                    let Some(idref) = itemref.attr("idref") else {
                        continue;
                    };
                    if itemref.attr("linear") == Some("no") {
                        continue;
                    }
                    let Some((href, skip, media)) = manifest.get(idref) else {
                        continue;
                    };
                    if *skip {
                        continue;
                    }
                    let href_path = href.split('#').next().unwrap_or("").to_lowercase();
                    if !(re(r"\.(x?html?|htm)$").is_match(&href_path)
                        || media.contains("html"))
                    {
                        continue;
                    }
                    let resolved = resolve_part_path(base_dir, href);
                    if let Some(chapter_data) = files.get(&resolved) {
                        let chapter = parse_html_document(&String::from_utf8_lossy(chapter_data));
                        blocks.extend(chapter.blocks);
                    }
                }
            }
        }
    }

    if blocks.is_empty() {
        let mut names: Vec<String> = files
            .keys()
            .filter(|name| {
                re(r"(?i)\.(x?html?|htm)$").is_match(name)
                    && !name.starts_with("__MACOSX/")
                    && !re(r"(?i)(^|/)(nav|toc)\.(x?html?|htm)$").is_match(name)
            })
            .cloned()
            .collect();
        names.sort_by(|a, b| natural_compare(a, b));
        for name in names {
            if let Some(data) = files.get(&name) {
                let chapter = parse_html_document(&String::from_utf8_lossy(data));
                blocks.extend(chapter.blocks);
            }
        }
    }

    if blocks.is_empty() {
        return Err(AppError::user("Die EPUB-Datei enthält keinen lesbaren Text."));
    }
    Ok(Document {
        title: title.or_else(|| core_title(&files)),
        blocks,
    })
}

// ---------- Source loading and conversion ----------

enum Source {
    Markdown(String),
    Plain(String),
    Structured(Document),
}

fn load_source(buffer: &[u8], input: &str) -> Result<Source, AppError> {
    match input {
        "epub" => Ok(Source::Structured(parse_epub(buffer)?)),
        "pptx" => Ok(Source::Structured(parse_pptx(buffer)?)),
        "docx" => Ok(Source::Structured(parse_docx(buffer)?)),
        "odt" => Ok(Source::Structured(parse_odt(buffer)?)),
        "html" => {
            let raw = decode_text_bytes(buffer);
            Ok(Source::Structured(parse_html_document(&raw)))
        }
        "rtf" => {
            let raw = decode_text_bytes(buffer);
            Ok(Source::Plain(rtf_to_text(&raw)))
        }
        "md" => {
            let raw = decode_text_bytes(buffer);
            Ok(Source::Markdown(raw))
        }
        _ => {
            let raw = decode_text_bytes(buffer);
            Ok(Source::Plain(raw))
        }
    }
}

/// Convert a text or document file and return the output path.
pub fn convert_text(
    input_path: &Path,
    input_format: &str,
    target_format: &str,
    base_name: &str,
    out_dir: &Path,
    progress: &dyn Fn(u8, Option<&str>),
) -> Result<PathBuf, AppError> {
    let input = crate::formats::normalize_format(input_format);
    let target = crate::formats::normalize_format(target_format);

    progress(15, Some("Text wird gelesen…"));
    let buffer = std::fs::read(input_path).map_err(|error| AppError::other(error.to_string()))?;
    let source = load_source(&buffer, &input)?;

    progress(55, Some("Text wird umgewandelt…"));
    let output = match target.as_str() {
        "txt" => match source {
            Source::Markdown(text) => tidy(&markdown_to_text(&text)),
            Source::Plain(text) => tidy(&text),
            Source::Structured(doc) => render_txt_document(&doc),
        },
        "md" => match source {
            Source::Markdown(text) | Source::Plain(text) => tidy(&text),
            Source::Structured(doc) => render_md_document(&doc),
        },
        "html" => match source {
            Source::Markdown(text) => wrapper(&markdown_to_html(&text), base_name),
            Source::Plain(text) => text_to_html(&text, base_name),
            Source::Structured(doc) => render_html_document(&doc, base_name),
        },
        _ => {
            return Err(AppError::user(
                "Dieses Textformat wird als Ziel nicht unterstützt.",
            ));
        }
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
    use crate::zip::write_zip;

    fn docx_fixture() -> Vec<u8> {
        let document = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">
<w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Bericht</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">Hallo &amp; </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>Welt</w:t></w:r><w:r><w:t>, </w:t></w:r><w:hyperlink r:id="rId5"><w:r><w:t>Link</w:t></w:r></w:hyperlink><w:del><w:r><w:delText>weg</w:delText></w:r></w:del><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PAGE</w:instrText></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Erster Punkt</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Zweiter Punkt</w:t></w:r></w:p>
<w:tbl>
<w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:p><w:r><w:t>Name</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Wert</w:t></w:r></w:p></w:tc></w:tr>
<w:tr><w:tc><w:p><w:r><w:t>Alpha</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>1</w:t></w:r></w:p></w:tc></w:tr>
</w:tbl>
</w:body></w:document>"#;
        let numbering = r#"<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#;
        let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com" TargetMode="External"/></Relationships>"#;
        let core = r#"<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Mein Bericht</dc:title></cp:coreProperties>"#;
        write_zip(&[
            ("word/document.xml", document.as_bytes()),
            ("word/numbering.xml", numbering.as_bytes()),
            ("word/_rels/document.xml.rels", rels.as_bytes()),
            ("docProps/core.xml", core.as_bytes()),
        ])
        .expect("docx zip")
    }

    #[test]
    fn converts_html_rtf_and_markdown() {
        let rtf = r"{\rtf1\ansi{\fonttbl\f0 Arial;}\f0 Hallo\par Welt\tab 2 \'e4}";
        assert_eq!(rtf_to_text(rtf), "Hallo\nWelt\t2 ä\n");
        let unicode_rtf = r"{\rtf1\ansi\uc1 Hallo \u228\'e4 und \u8364\'80!}";
        assert_eq!(rtf_to_text(unicode_rtf), "Hallo ä und €!\n");
        let emoji_rtf = r"{\rtf1\ansi\uc1 \u-10179?\u-8704? ok}";
        assert_eq!(rtf_to_text(emoji_rtf), "😀 ok\n");
        let scoped_uc = r"{\rtf1\ansi{\uc0\u233}\u8364?}";
        assert_eq!(rtf_to_text(scoped_uc), "é€\n");
        let md = "# Titel\n\n**fett** und *kursiv* mit [Link](https://example.com)\n\n- Eins\n- Zwei\n";
        let html = markdown_to_html(md);
        assert!(html.contains("<h1>Titel</h1>"));
        assert!(html.contains("<strong>fett</strong>"));
        assert!(html.contains("<a href=\"https://example.com\">Link</a>"));
        assert!(html.contains("<ul>\n<li>Eins</li>\n<li>Zwei</li>\n</ul>"));
        assert_eq!(
            markdown_to_text("# Titel\n\n**fett** und *kursiv*\n"),
            "Titel\n\nfett und kursiv\n"
        );
        assert_eq!(
            markdown_to_text("![Alt](bild.png) und [Link](https://example.com)\n"),
            "Alt und Link\n"
        );
    }

    #[test]
    fn html_is_parsed_into_structured_blocks() {
        let html = "<html><head><title>Seite</title><style>p{color:red}</style></head><body><nav><a href=\"/\">Menü</a></nav><h1>Titel</h1><p>Hallo &amp; Welt</p><ul><li>Eins</li></ul></body></html>";
        let doc = parse_html_document(html);
        assert_eq!(doc.title.as_deref(), Some("Seite"));
        assert_eq!(render_txt_document(&doc), "Titel\n\nHallo & Welt\n\n- Eins\n");

        let rich = r##"<h2>Abschnitt</h2><p><strong>Fett</strong> und <em>kursiv</em> mit <a href="https://example.com/a b(c)">Link</a> und <a href="javascript:alert(1)">böse</a>.<br>Zweite Zeile</p><ol start="3"><li>Drei<ol><li>Innen</li></ol></li><li>Vier</li></ol><blockquote><p>Zitat</p></blockquote><pre><code>fn main() {
    x &lt; 1;
}</code></pre><table><thead><tr><th>Name</th><th>Wert</th></tr></thead><tbody><tr><td>A | B</td><td>1</td></tr></tbody></table>"##;
        let doc = parse_html_document(rich);
        let txt = render_txt_document(&doc);
        assert!(txt.contains("Abschnitt"));
        assert!(txt.contains("Fett und kursiv mit Link und böse."));
        assert!(txt.contains("> Zitat"));
        assert!(txt.contains("3. Drei"));
        assert!(txt.contains("1. Innen") || txt.contains("   - Innen") || txt.contains("  1. Innen"));
        assert!(txt.contains("Name | Wert"));
        let md = render_md_document(&doc);
        assert!(md.contains("## Abschnitt"));
        assert!(md.contains("**Fett**"));
        assert!(md.contains("*kursiv*"));
        assert!(md.contains("[Link](https://example.com/a%20b%28c%29)"));
        assert!(md.contains("böse"));
        assert!(!md.contains("javascript:"));
        assert!(md.contains("```\nfn main() {\n    x < 1;\n}\n```"));
        assert!(md.contains("| Name | Wert |"));
        assert!(md.contains("A \\| B"));
        let html = render_html_document(&doc, "Fallback");
        assert!(html.contains("<title>Fallback</title>"));
        assert!(html.contains("<h2>Abschnitt</h2>"));
        assert!(html.contains("<strong>Fett</strong>"));
        assert!(html.contains("<a href=\"https://example.com/a b(c)\">Link</a>"));
        assert!(!html.contains("javascript:"));
        assert!(html.contains("<thead><tr><th>Name</th><th>Wert</th></tr></thead>"));
        assert!(
            html.contains("<ol start=\"3\"><li>Drei<ol><li>Innen</li></ol></li><li>Vier</li></ol>"),
            "{html}"
        );
        let restarted = render_html_document(
            &parse_html_document("<ol start=\"3\"><li>Drei</li></ol><ol><li>Eins</li></ol>"),
            "x",
        );
        assert!(
            restarted.contains("<ol start=\"3\"><li>Drei</li></ol><ol><li>Eins</li></ol>"),
            "{restarted}"
        );
        let scripted = render_txt_document(&parse_html_document(
            "<p>Vorher</p><script>var s = \"</scriptx>\";</script><p>Nachher</p>",
        ));
        assert_eq!(scripted, "Vorher\n\nNachher\n");
    }

    #[test]
    fn docx_extracts_structure_links_lists_tables_and_skips_deleted() {
        let archive = docx_fixture();
        let doc = parse_docx(&archive).expect("parse docx");
        assert_eq!(doc.title.as_deref(), Some("Mein Bericht"));
        let txt = render_txt_document(&doc);
        assert!(txt.starts_with("Bericht\n\nHallo & Welt, Link"));
        assert!(!txt.contains("weg"));
        assert!(txt.contains("1. Erster Punkt"));
        assert!(txt.contains("2. Zweiter Punkt"));
        assert!(txt.contains("Name | Wert"));
        assert!(txt.contains("Alpha | 1"));
        let md = render_md_document(&doc);
        assert!(md.contains("# Bericht"));
        assert!(md.contains("**Welt**"));
        assert!(md.contains("[Link](https://example.com)"));
        assert!(md.contains("1. Erster Punkt"));
        assert!(md.contains("| Name | Wert |"));
        let html = render_html_document(&doc, "fallback");
        assert!(html.contains("<title>Mein Bericht</title>"));
        assert!(html.contains("<a href=\"https://example.com\">Link</a>"));
        assert!(html.contains("Hallo &amp; <strong>Welt</strong>"));
        assert!(html.contains("<th>Name</th>"));
    }

    #[test]
    fn odt_handles_styles_lists_tables_and_notes() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:xlink="http://www.w3.org/1999/xlink">
<office:automatic-styles>
<style:style style:name="P1" style:family="paragraph"/>
<style:style style:name="T0" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>
<style:style style:name="T1" style:family="text"><style:text-properties fo:font-style="italic"/></style:style>
<text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1" text:start-value="1"/></text:list-style>
</office:automatic-styles>
<office:body><office:text>
<text:h text:outline-level="1">Titel</text:h>
<text:p text:style-name="P1"><text:span text:style-name="T0">Fett</text:span> <text:span text:style-name="T1">kursiv</text:span> <text:span>und</text:span><text:s/>mehr <text:a xlink:href="https://example.org">Link</text:a><text:note text:note-class="footnote"><text:note-body><text:p>Fußnote</text:p></text:note-body></text:note></text:p>
<text:list text:style-name="L1"><text:list-item><text:p>Eins</text:p><text:list><text:list-item><text:p>Innen</text:p></text:list-item></text:list></text:list-item><text:list-item><text:p>Zwei</text:p></text:list-item></text:list>
<table:table><table:table-header-rows><table:table-row><table:table-cell><text:p>Spalte</text:p></table:table-cell><table:table-cell><text:p>Wert</text:p></table:table-cell></table:table-row></table:table-header-rows><table:table-row><table:table-cell><text:p>A</text:p></table:table-cell><table:table-cell><text:p>2</text:p></table:table-cell></table:table-row></table:table>
</office:text></office:body></office:document-content>"#;
        let meta = r#"<office:document-meta xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/"><office:meta><dc:title>ODT Titel</dc:title></office:meta></office:document-meta>"#;
        let archive = write_zip(&[
            ("content.xml", content.as_bytes()),
            ("meta.xml", meta.as_bytes()),
        ])
        .expect("odt zip");
        let doc = parse_odt(&archive).expect("parse odt");
        assert_eq!(doc.title.as_deref(), Some("ODT Titel"));
        let txt = render_txt_document(&doc);
        assert!(txt.contains("Titel"));
        assert!(txt.contains("Fett kursiv und mehr Link [Anmerkung: Fußnote]"));
        assert!(txt.contains("1. Eins"));
        assert!(txt.contains("Innen"));
        assert!(txt.contains("2. Zwei"));
        assert!(txt.contains("Spalte | Wert"));
        let md = render_md_document(&doc);
        assert!(md.contains("# Titel"));
        assert!(md.contains("**Fett**"));
        assert!(md.contains("[Link](https://example.org)"));
    }

    #[test]
    fn pptx_extracts_titles_bullets_tables_and_notes() {
        let slide = r#"<?xml version="1.0" encoding="UTF-8"?>
<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
<p:cSld><p:spTree>
<p:sp><p:nvSpPr><p:cNvPr id="1" name="Titel"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:txBody><a:bodyPr/><a:p><a:r><a:rPr b="1"/><a:t>Folientitel</a:t></a:r></a:p></p:txBody></p:sp>
<p:sp><p:nvSpPr><p:cNvPr id="2" name="Inhalt"/><p:cNvSpPr/><p:nvPr><p:ph type="body" idx="1"/></p:nvPr></p:nvSpPr><p:txBody><a:bodyPr/><a:p><a:r><a:t>Punkt eins</a:t></a:r></a:p><a:p><a:pPr lvl="1"/><a:r><a:t>Unterpunkt</a:t></a:r></a:p><a:p><a:pPr><a:buAutoNum type="arabicPeriod"/></a:pPr><a:r><a:t>Schritt</a:t></a:r></a:p><a:p><a:pPr><a:buNone/></a:pPr><a:r><a:t>Ohne Punkt</a:t></a:r></a:p><a:p><a:r><a:fld type="slidenum"><a:t>7</a:t></a:fld><a:t>Text</a:t></a:r></a:p></p:txBody></p:sp>
<p:sp><p:nvSpPr><p:cNvPr id="3" name="Nummer"/><p:nvSpPr/><p:nvPr><p:ph type="sldNum"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>99</a:t></a:r></a:p></p:txBody></p:sp>
<p:graphicFrame><p:nvGraphicFramePr/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tr><a:tc><a:txBody><a:p><a:r><a:t>Kopf</a:t></a:r></a:p></a:txBody></a:tc><a:tc><a:txBody><a:p><a:r><a:t>Wert</a:t></a:r></a:p></a:txBody></a:tc></a:tr><a:tr><a:tc><a:txBody><a:p><a:r><a:t>A</a:t></a:r></a:p></a:txBody></a:tc><a:tc><a:txBody><a:p><a:r><a:t>3</a:t></a:r></a:p></a:txBody></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>
</p:spTree></p:cSld></p:sld>"#;
        let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide" Target="../notesSlides/notesSlide1.xml"/></Relationships>"#;
        let notes = r#"<p:notes xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:spTree>
<p:sp><p:nvSpPr><p:cNvPr id="1"/><p:nvPr><p:ph type="body"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>Sprecher notiz</a:t></a:r></a:p></p:txBody></p:sp>
<p:sp><p:nvSpPr><p:cNvPr id="2"/><p:nvPr><p:ph type="sldNum"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>1</a:t></a:r></a:p></p:txBody></p:sp>
</p:spTree></p:cSld></p:notes>"#;
        let archive = write_zip(&[
            ("ppt/slides/slide1.xml", slide.as_bytes()),
            ("ppt/slides/_rels/slide1.xml.rels", rels.as_bytes()),
            ("ppt/notesSlides/notesSlide1.xml", notes.as_bytes()),
        ])
        .expect("pptx zip");
        let doc = parse_pptx(&archive).expect("parse pptx");
        let txt = render_txt_document(&doc);
        assert!(txt.contains("Folientitel"));
        assert!(txt.contains("- Punkt eins"));
        assert!(txt.contains("  - Unterpunkt"));
        assert!(txt.contains("1. Schritt"));
        assert!(txt.contains("Ohne Punkt"));
        assert!(txt.contains("Text"));
        assert!(!txt.contains("99"));
        assert!(!txt.contains("7Text"));
        assert!(txt.contains("Kopf | Wert"));
        assert!(txt.contains("Notizen"));
        assert!(txt.contains("Sprecher notiz"));
        let md = render_md_document(&doc);
        assert!(md
            .lines()
            .any(|line| line.starts_with("# ") && line.contains("Folientitel")));
        assert!(md.contains("### Notizen"));
        assert!(md.contains("| Kopf | Wert |"));
    }

    #[test]
    fn docx_resolves_heading_styles_footnotes_and_resets_nested_lists() {
        let document = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:pPr><w:pStyle w:val="CustomHead"/></w:pPr><w:r><w:t>Mein Titel</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="OutlineStyle"/></w:pPr><w:r><w:t>Gliederung</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">Text </w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r><w:r><w:t xml:space="preserve"> und </w:t></w:r><w:r><w:endnoteReference w:id="1"/></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Aussen eins</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Innen eins</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Aussen zwei</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Innen zwei</w:t></w:r></w:p>
</w:body></w:document>"#;
        let styles = r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:style w:type="paragraph" w:styleId="berschrift1"><w:name w:val="heading 1"/></w:style>
<w:style w:type="paragraph" w:styleId="CustomHead"><w:name w:val="Eigene Überschrift"/><w:basedOn w:val="berschrift1"/></w:style>
<w:style w:type="paragraph" w:styleId="OutlineStyle"><w:name w:val="Gliederung"/><w:pPr><w:outlineLvl w:val="2"/></w:pPr></w:style>
</w:styles>"#;
        let numbering = r#"<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#;
        let footnotes = r#"<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:id="1"><w:p><w:r><w:t>Erste Fußnote</w:t></w:r></w:p></w:footnote></w:footnotes>"#;
        let endnotes = r#"<w:endnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:endnote w:id="1"><w:p><w:r><w:t>Endnotiz</w:t></w:r></w:p></w:endnote></w:endnotes>"#;
        let archive = write_zip(&[
            ("word/document.xml", document.as_bytes()),
            ("word/styles.xml", styles.as_bytes()),
            ("word/numbering.xml", numbering.as_bytes()),
            ("word/footnotes.xml", footnotes.as_bytes()),
            ("word/endnotes.xml", endnotes.as_bytes()),
        ])
        .expect("docx zip");
        let doc = parse_docx(&archive).expect("parse styled docx");
        let txt = render_txt_document(&doc);
        assert!(txt.contains("Mein Titel"), "{txt}");
        assert!(txt.contains("Text [Anmerkung: Erste Fußnote] und [Anmerkung: Endnotiz]"), "{txt}");
        assert!(txt.contains("1. Aussen eins"), "{txt}");
        assert!(txt.contains("  1. Innen eins"), "{txt}");
        assert!(txt.contains("2. Aussen zwei"), "{txt}");
        assert!(txt.contains("  1. Innen zwei"), "{txt}");
        assert!(!txt.contains("  2. Innen zwei"), "nested list counter resets: {txt}");
        let md = render_md_document(&doc);
        assert!(md.contains("# Mein Titel"), "{md}");
        assert!(md.contains("### Gliederung"), "{md}");
    }

    #[test]
    fn odt_resets_nested_numbers_and_keeps_repeated_empty_cells() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0">
<office:automatic-styles><text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1" text:start-value="1"/><text:list-level-style-number text:level="2" style:num-format="1" text:start-value="1"/></text:list-style></office:automatic-styles>
<office:body><office:text>
<text:list text:style-name="L1"><text:list-item><text:p>Aussen eins</text:p><text:list><text:list-item><text:p>Innen eins</text:p></text:list-item></text:list></text:list-item><text:list-item><text:p>Aussen zwei</text:p><text:list><text:list-item><text:p>Innen zwei</text:p></text:list-item></text:list></text:list-item></text:list>
<table:table><table:table-row><table:table-cell><text:p>Spalte</text:p></table:table-cell><table:table-cell><text:p>Wert</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell table:number-columns-repeated="2"/><table:table-cell><text:p>C</text:p></table:table-cell></table:table-row></table:table>
</office:text></office:body></office:document-content>"#;
        let archive = write_zip(&[("content.xml", content.as_bytes())]).expect("odt zip");
        let doc = parse_odt(&archive).expect("parse odt");
        let txt = render_txt_document(&doc);
        assert!(txt.contains("1. Aussen eins"), "{txt}");
        assert!(txt.contains("  1. Innen eins"), "{txt}");
        assert!(txt.contains("2. Aussen zwei"), "{txt}");
        assert!(txt.contains("  1. Innen zwei"), "{txt}");
        assert!(!txt.contains("  2. Innen zwei"), "nested list counter resets: {txt}");
        assert!(txt.lines().any(|line| line == " |  | C"), "repeated empty cells keep columns: {txt}");
    }

    #[test]
    fn pptx_uses_presentation_order_and_resets_nested_numbers() {
        let slide1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:spTree>
<p:sp><p:nvSpPr><p:cNvPr id="1"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:txBody><a:bodyPr/><a:p><a:r><a:t>Erste Folie</a:t></a:r></a:p></p:txBody></p:sp>
<p:sp><p:nvSpPr><p:cNvPr id="2"/><p:cNvSpPr/><p:nvPr><p:ph type="body"/></p:nvPr></p:nvSpPr><p:txBody><a:bodyPr/>
<a:p><a:pPr><a:buAutoNum type="arabicPeriod"/></a:pPr><a:r><a:t>Aussen A</a:t></a:r></a:p>
<a:p><a:pPr lvl="1"><a:buAutoNum type="arabicPeriod"/></a:pPr><a:r><a:t>Innen A</a:t></a:r></a:p>
<a:p><a:pPr><a:buAutoNum type="arabicPeriod"/></a:pPr><a:r><a:t>Aussen B</a:t></a:r></a:p>
<a:p><a:pPr lvl="1"><a:buAutoNum type="arabicPeriod"/></a:pPr><a:r><a:t>Innen B</a:t></a:r></a:p>
</p:txBody></p:sp>
</p:spTree></p:cSld></p:sld>"#;
        let slide2 = r#"<?xml version="1.0" encoding="UTF-8"?>
<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:spTree>
<p:sp><p:nvSpPr><p:cNvPr id="1"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:txBody><a:bodyPr/><a:p><a:r><a:t>Zweite Folie</a:t></a:r></a:p></p:txBody></p:sp>
</p:spTree></p:cSld></p:sld>"#;
        let presentation = r#"<p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldIdLst><p:sldId id="257" r:id="rId2"/><p:sldId id="256" r:id="rId1"/></p:sldIdLst></p:presentation>"#;
        let pres_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide2.xml"/></Relationships>"#;
        let archive = write_zip(&[
            ("ppt/presentation.xml", presentation.as_bytes()),
            ("ppt/_rels/presentation.xml.rels", pres_rels.as_bytes()),
            ("ppt/slides/slide1.xml", slide1.as_bytes()),
            ("ppt/slides/slide2.xml", slide2.as_bytes()),
        ])
        .expect("pptx zip");
        let doc = parse_pptx(&archive).expect("parse pptx");
        let txt = render_txt_document(&doc);
        let second = txt.find("Zweite Folie").expect("second slide present");
        let first = txt.find("Erste Folie").expect("first slide present");
        assert!(second < first, "presentation order is used: {txt}");
        assert!(txt.contains("1. Aussen A"), "{txt}");
        assert!(txt.contains("  1. Innen A"), "{txt}");
        assert!(txt.contains("2. Aussen B"), "{txt}");
        assert!(txt.contains("  1. Innen B"), "{txt}");
        assert!(!txt.contains("  2. Innen B"), "nested list counter resets: {txt}");
    }

    #[test]
    fn epub_uses_spine_order_title_and_skips_nav() {
        let container = r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
        let opf = r#"<package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/"><metadata><dc:title>Ein Buch</dc:title></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="c1" href="Text/kapitel1.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="Text/kapitel2.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="nav"/><itemref idref="c1"/><itemref idref="c2" linear="no"/></spine></package>"#;
        let nav = r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><nav epub:type="toc" xmlns:epub="http://www.idpf.org/2007/ops"><ol><li><a href="Text/kapitel1.xhtml">Inhalt</a></li></ol></nav></body></html>"#;
        let chapter = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Kapitel</title></head><body><h1>Kapitel eins</h1><p>Text &mdash; mit <em>Stil</em>.</p></body></html>"#;
        let archive = write_zip(&[
            ("META-INF/container.xml", container.as_bytes()),
            ("OEBPS/content.opf", opf.as_bytes()),
            ("OEBPS/nav.xhtml", nav.as_bytes()),
            ("OEBPS/Text/kapitel1.xhtml", chapter.as_bytes()),
            ("OEBPS/Text/kapitel2.xhtml", b"<html><body><p>Versteckt</p></body></html>"),
        ])
        .expect("epub zip");
        let doc = parse_epub(&archive).expect("parse epub");
        assert_eq!(doc.title.as_deref(), Some("Ein Buch"));
        let txt = render_txt_document(&doc);
        assert!(txt.contains("Kapitel eins"));
        assert!(txt.contains("Text — mit Stil."));
        assert!(!txt.contains("Inhalt"));
        assert!(!txt.contains("Versteckt"));
        let html = render_html_document(&doc, "fallback");
        assert!(html.contains("<title>Ein Buch</title>"));
        assert!(html.contains("<em>Stil</em>"));
    }
}
