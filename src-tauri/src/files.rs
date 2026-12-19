//! File scanning and thumbnail cache, ported from `src/main/files.ts`.

use crate::formats::{
    category_for_format, has_image_thumbnail, normalize_format, MAX_FOLDER_FILES, MAX_INPUT_PATHS,
};
use crate::imaging;
use crate::names::{basename, extname, natural_compare};
use crate::types::{DescribeResult, FileDescriptor};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::UNIX_EPOCH;

static THUMB_CACHE: LazyLock<Mutex<HashMap<String, Option<String>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn describe_file(path: &Path, name: &str, size: u64) -> FileDescriptor {
    let ext = normalize_format(&extname(name));
    let category = category_for_format(&ext).map(str::to_string);
    FileDescriptor {
        path: path.to_string_lossy().to_string(),
        name: name.to_string(),
        size,
        ext,
        supported: category.is_some(),
        category,
    }
}

/// Resolve dropped paths, scan folders (up to 200 supported files) and keep the input order.
pub fn describe_paths(raw_paths: &[String]) -> DescribeResult {
    let mut files: Vec<FileDescriptor> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut folders_scanned = 0usize;
    let mut truncated = false;

    for raw in raw_paths.iter().filter(|p| !p.is_empty()).take(MAX_INPUT_PATHS) {
        let Ok(full_path) = std::path::absolute(Path::new(raw)) else {
            continue;
        };
        let Ok(info) = std::fs::metadata(&full_path) else {
            continue;
        };

        if info.is_dir() {
            folders_scanned += 1;
            let mut names: Vec<String> = std::fs::read_dir(&full_path)
                .map(|entries| {
                    entries
                        .filter_map(|entry| entry.ok())
                        .filter(|entry| entry.file_type().map(|kind| kind.is_file()).unwrap_or(false))
                        .map(|entry| entry.file_name().to_string_lossy().to_string())
                        .collect()
                })
                .unwrap_or_default();
            names.sort_by(|a, b| natural_compare(a, b));

            let supported_names: Vec<String> = names
                .into_iter()
                .filter(|name| category_for_format(&normalize_format(&extname(name))).is_some())
                .collect();
            let room = MAX_FOLDER_FILES.saturating_sub(files.len());
            if supported_names.len() > room {
                truncated = true;
            }

            for name in supported_names.into_iter().take(room) {
                let candidate = full_path.join(&name);
                let key = candidate.to_string_lossy().to_lowercase();
                if seen.contains(&key) {
                    continue;
                }
                let Ok(entry_info) = std::fs::metadata(&candidate) else {
                    continue;
                };
                if !entry_info.is_file() {
                    continue;
                }
                seen.insert(key);
                files.push(describe_file(&candidate, &name, entry_info.len()));
            }
            continue;
        }

        if info.is_file() {
            let key = full_path.to_string_lossy().to_lowercase();
            if seen.contains(&key) {
                continue;
            }
            seen.insert(key);
            let name = basename(&full_path.to_string_lossy());
            files.push(describe_file(&full_path, &name, info.len()));
        }
    }

    DescribeResult {
        files,
        folders_scanned,
        truncated,
    }
}

/// Cached 96×96 PNG thumbnail as data URL, or None when no preview is available.
pub fn get_thumbnail(path: &str) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    let candidate = Path::new(path);
    let info = std::fs::metadata(candidate).ok()?;
    if !info.is_file() {
        return None;
    }
    let ext = normalize_format(&extname(path));
    if !has_image_thumbnail(&ext) {
        return None;
    }

    let absolute = std::path::absolute(candidate).unwrap_or_else(|_| candidate.to_path_buf());
    let modified_ms = info
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let cache_key = format!(
        "{}|{}|{}",
        absolute.to_string_lossy().to_lowercase(),
        modified_ms,
        info.len()
    );

    {
        let cache = THUMB_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(hit) = cache.get(&cache_key) {
            return hit.clone();
        }
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        imaging::create_thumbnail_data_url(&absolute, &ext)
    }))
    .ok()
    .flatten();

    let mut cache = THUMB_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if cache.len() > 400 {
        let removable: Vec<String> = cache.keys().take(100).cloned().collect();
        for key in removable {
            cache.remove(&key);
        }
    }
    cache.insert(cache_key, result.clone());
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("converter-files-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test dir");
        dir
    }

    #[test]
    fn describes_files_and_scans_folders_in_natural_order() {
        let dir = temp_dir("scan");
        std::fs::write(dir.join("Bild 10.png"), b"x").unwrap();
        std::fs::write(dir.join("Bild 2.png"), b"xx").unwrap();
        std::fs::write(dir.join("notiz.exe"), b"x").unwrap();
        let raw = vec![
            dir.to_string_lossy().to_string(),
            dir.join("Bild 2.png").to_string_lossy().to_string(),
            dir.join("gibtsnicht.png").to_string_lossy().to_string(),
        ];
        let described = describe_paths(&raw);
        assert_eq!(described.folders_scanned, 1);
        assert!(!described.truncated);
        let names: Vec<&str> = described.files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["Bild 2.png", "Bild 10.png"]);
        assert_eq!(described.files[0].ext, "png");
        assert_eq!(described.files[0].category.as_deref(), Some("visual"));
        assert!(described.files[0].supported);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn marks_truncated_folders() {
        let dir = temp_dir("truncate");
        for index in 0..205 {
            std::fs::write(dir.join(format!("f{index:03}.png")), b"x").unwrap();
        }
        let described = describe_paths(&[dir.to_string_lossy().to_string()]);
        assert_eq!(described.files.len(), 200);
        assert!(described.truncated);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
