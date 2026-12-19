//! File name helpers, ported from the Node path and sanitizing logic.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub fn basename(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed.rsplit(['/', '\\']).next().unwrap_or("").to_string()
}

/// Node's `path.extname`: includes the leading dot, empty for dot files.
pub fn extname(path: &str) -> String {
    let base = basename(path);
    if base == "." || base == ".." {
        return String::new();
    }
    match base.rfind('.') {
        Some(index) if index > 0 => base[index..].to_string(),
        _ => String::new(),
    }
}

/// Strip the extension and trim; fall back to "datei".
pub fn strip_extension(name: &str) -> String {
    let ext = extname(name);
    let base = if ext.is_empty() {
        name.to_string()
    } else {
        name[..name.len() - ext.len()].to_string()
    };
    let trimmed = base.trim();
    if trimmed.is_empty() {
        "datei".to_string()
    } else {
        trimmed.to_string()
    }
}

fn replace_forbidden(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
                || (c as u32) <= 0x1f
            {
                '_'
            } else {
                c
            }
        })
        .collect()
}

fn strip_trailing_dots_spaces(text: &str) -> &str {
    text.trim_end_matches(['.', ' '])
}

fn is_reserved_name(base: &str) -> bool {
    let lower = base.to_ascii_lowercase();
    if matches!(lower.as_str(), "con" | "prn" | "aux" | "nul") {
        return true;
    }
    let bytes = lower.as_bytes();
    if bytes.len() == 4
        && (lower.starts_with("com") || lower.starts_with("lpt"))
        && (b'1'..=b'9').contains(&bytes[3])
    {
        return true;
    }
    false
}

/// Make a base name safe for use as a file name on Windows.
pub fn sanitize_base_name(raw: &str) -> String {
    let replaced = replace_forbidden(raw);
    let trimmed = strip_trailing_dots_spaces(&replaced).trim().to_string();
    if trimmed.is_empty() {
        return "datei".to_string();
    }
    let mut base = trimmed;
    if is_reserved_name(&base) {
        base.insert(0, '_');
    }
    let shortened: String = base.chars().take(140).collect();
    let final_base = strip_trailing_dots_spaces(&shortened).trim();
    if final_base.is_empty() {
        "datei".to_string()
    } else {
        final_base.to_string()
    }
}

/// Sanitize a complete output file name including its extension.
pub fn sanitize_output_name(raw: &str) -> String {
    let replaced = replace_forbidden(raw);
    let stripped = strip_trailing_dots_spaces(&replaced).trim().to_string();
    if stripped.is_empty() {
        return "datei".to_string();
    }
    let ext = extname(&stripped);
    let base_raw = if ext.is_empty() {
        stripped.clone()
    } else {
        stripped[..stripped.len() - ext.len()].to_string()
    };
    let mut base = strip_trailing_dots_spaces(&base_raw).trim().to_string();
    if base.is_empty() {
        base = "datei".to_string();
    }
    if is_reserved_name(&base) {
        base.insert(0, '_');
    }
    base = base.chars().take(150).collect();

    let safe_ext: String = ext
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.')
        .take(12)
        .collect();
    format!("{base}{safe_ext}").chars().take(170).collect()
}

/// Pick a free file name in `folder`, adding " (1)", " (2)", … when needed.
pub fn unique_destination(folder: &Path, file_name: &str, reserved: &mut HashSet<String>) -> PathBuf {
    let safe_name = sanitize_output_name(file_name);
    let ext = extname(&safe_name);
    let base = if ext.is_empty() {
        safe_name.clone()
    } else {
        safe_name[..safe_name.len() - ext.len()].to_string()
    };
    let mut attempt = 0usize;
    let mut candidate_name = safe_name;
    loop {
        let candidate = folder.join(&candidate_name);
        let key = candidate.to_string_lossy().to_lowercase();
        if !reserved.contains(&key) && !candidate.exists() {
            reserved.insert(key);
            return candidate;
        }
        attempt += 1;
        candidate_name = format!("{base} ({attempt}){ext}");
    }
}

fn fold_german(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.to_lowercase().chars() {
        match c {
            'ä' | 'á' | 'à' | 'â' | 'ã' | 'å' => out.push('a'),
            'ö' | 'ó' | 'ò' | 'ô' | 'õ' => out.push('o'),
            'ü' | 'ú' | 'ù' | 'û' => out.push('u'),
            'ß' => out.push_str("ss"),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'ñ' => out.push('n'),
            'ç' => out.push('c'),
            _ => out.push(c),
        }
    }
    out
}

/// Natural, case-insensitive order close to `localeCompare(…, 'de', { numeric: true })`.
pub fn natural_compare(a: &str, b: &str) -> Ordering {
    let fa = fold_german(a);
    let fb = fold_german(b);
    let ca: Vec<char> = fa.chars().collect();
    let cb: Vec<char> = fb.chars().collect();
    let (mut i, mut j) = (0usize, 0usize);

    while i < ca.len() && j < cb.len() {
        if ca[i].is_ascii_digit() && cb[j].is_ascii_digit() {
            let start_a = i;
            while i < ca.len() && ca[i].is_ascii_digit() {
                i += 1;
            }
            let start_b = j;
            while j < cb.len() && cb[j].is_ascii_digit() {
                j += 1;
            }
            let digits_a: String = ca[start_a..i].iter().collect();
            let digits_b: String = cb[start_b..j].iter().collect();
            let value_a = digits_a.trim_start_matches('0');
            let value_b = digits_b.trim_start_matches('0');
            let order = value_a
                .len()
                .cmp(&value_b.len())
                .then_with(|| value_a.cmp(value_b))
                .then_with(|| digits_a.len().cmp(&digits_b.len()));
            if order != Ordering::Equal {
                return order;
            }
        } else {
            let order = ca[i].cmp(&cb[j]);
            if order != Ordering::Equal {
                return order;
            }
            i += 1;
            j += 1;
        }
    }
    (ca.len() - i).cmp(&(cb.len() - j))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_names_like_node() {
        assert_eq!(basename(r"C:\Ordner\Bild.JPG"), "Bild.JPG");
        assert_eq!(basename("a/b/c.png"), "c.png");
        assert_eq!(extname("Bild.JPG"), ".JPG");
        assert_eq!(extname(".versteckt"), "");
        assert_eq!(extname("archiv.tar.gz"), ".gz");
        assert_eq!(strip_extension("  foto.png "), "foto");
        assert_eq!(strip_extension(".versteckt"), ".versteckt");
    }

    #[test]
    fn sanitizes_windows_names() {
        assert_eq!(sanitize_base_name("a<b>:c"), "a_b__c");
        assert_eq!(sanitize_base_name("CON"), "_CON");
        assert_eq!(sanitize_base_name(" ... "), "datei");
        assert_eq!(sanitize_base_name("name... "), "name");
        assert_eq!(sanitize_output_name("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_output_name("foto?.jpg"), "foto_.jpg");
        assert_eq!(sanitize_output_name(".."), "datei");
        assert_eq!(sanitize_output_name("bericht.pdf"), "bericht.pdf");
    }

    #[test]
    fn orders_naturally_and_ignores_case() {
        let mut names = vec!["Bild 10.jpg", "bild 2.jpg", "Bild 1.jpg", "apfel.jpg", "Äpfel.jpg"];
        names.sort_by(|a, b| natural_compare(a, b));
        assert_eq!(names[0], "apfel.jpg");
        assert_eq!(names[1], "Äpfel.jpg");
        assert_eq!(names[2], "Bild 1.jpg");
        assert_eq!(names[3], "bild 2.jpg");
        assert_eq!(names[4], "Bild 10.jpg");
    }
}
