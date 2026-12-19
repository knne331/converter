//! Tauri commands: dialogs, file description, conversions, saving and Explorer actions.

use crate::convert;
use crate::files;
use crate::formats::{self, format_label, normalize_format, MAX_INPUT_PATHS};
use crate::names::{basename, extname, sanitize_output_name, unique_destination};
use crate::types::{
    ConvertRequest, ConvertResult, DescribeResult, OutputFile, ProgressEvent, SaveResult,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager};

fn default_save_dir(app: &AppHandle) -> PathBuf {
    if let Ok(dir) = app.path().document_dir() {
        if !dir.as_os_str().is_empty() {
            return dir;
        }
    }
    if let Ok(dir) = app.path().download_dir() {
        if !dir.as_os_str().is_empty() {
            return dir;
        }
    }
    if let Ok(dir) = app.path().home_dir() {
        if !dir.as_os_str().is_empty() {
            return dir;
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn resolve_absolute(path: &Path) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|error| error.to_string())
}

/// Only files inside the app's temp root may be saved.
fn resolve_temp_file(candidate: &str) -> Result<PathBuf, String> {
    if candidate.is_empty() {
        return Err("Ungültiger Dateipfad.".to_string());
    }
    let target = resolve_absolute(Path::new(candidate))?;
    let root = convert::temp_root();
    let _ = std::fs::create_dir_all(&root);
    let root_canon =
        std::fs::canonicalize(&root).map_err(|_| "Ungültiger Dateipfad.".to_string())?;
    let target_canon =
        std::fs::canonicalize(&target).map_err(|_| "Ungültiger Dateipfad.".to_string())?;
    if target_canon == root_canon || !target_canon.starts_with(&root_canon) {
        return Err("Ungültiger Dateipfad.".to_string());
    }
    Ok(target)
}

#[tauri::command]
pub async fn select_files(category: String) -> DescribeResult {
    let category = if formats::is_category(&category) {
        category
    } else {
        "visual".to_string()
    };
    let (filter_name, extensions) = formats::open_filter(&category);
    let dialog = rfd::AsyncFileDialog::new()
        .set_title("Dateien auswählen")
        .add_filter(filter_name, extensions)
        .add_filter("Alle Dateien", &["*"]);
    let Some(handles) = dialog.pick_files().await else {
        return DescribeResult::default();
    };
    let paths: Vec<String> = handles
        .into_iter()
        .map(|handle| handle.path().to_string_lossy().to_string())
        .collect();
    if paths.is_empty() {
        return DescribeResult::default();
    }
    tauri::async_runtime::spawn_blocking(move || files::describe_paths(&paths))
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub async fn describe_paths(paths: Vec<String>) -> DescribeResult {
    let filtered: Vec<String> = paths
        .into_iter()
        .filter(|path| !path.is_empty())
        .take(MAX_INPUT_PATHS)
        .collect();
    if filtered.is_empty() {
        return DescribeResult::default();
    }
    tauri::async_runtime::spawn_blocking(move || files::describe_paths(&filtered))
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub async fn get_thumbnail(path: String) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    tauri::async_runtime::spawn_blocking(move || files::get_thumbnail(&path))
        .await
        .ok()
        .flatten()
}

#[tauri::command]
pub async fn convert_file(app: AppHandle, request: ConvertRequest) -> ConvertResult {
    convert::reset_cancel();
    let id = request.id.clone();
    let emit_app = app.clone();
    let emit_id = id.clone();
    let joined = tauri::async_runtime::spawn_blocking(move || {
        convert::convert_file(request, &move |progress, label| {
            let _ = emit_app.emit(
                "convert:progress",
                ProgressEvent {
                    id: emit_id.clone(),
                    progress,
                    label: label.map(str::to_string),
                },
            );
        })
    })
    .await;

    match joined {
        Ok(result) => result,
        Err(_) => ConvertResult {
            id,
            ok: false,
            outputs: None,
            error: Some("Bei der Umwandlung ist ein unerwarteter Fehler aufgetreten.".to_string()),
            meta: None,
        },
    }
}

#[tauri::command]
pub fn cancel_conversion() {
    convert::request_cancel();
}

fn existing_start_dir(start_dir: Option<String>, app: &AppHandle) -> PathBuf {
    if let Some(raw) = start_dir {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            if let Ok(path) = std::path::absolute(Path::new(trimmed)) {
                if path.is_dir() {
                    return path;
                }
            }
        }
    }
    default_save_dir(app)
}

fn checked_temp_outputs(
    outputs: Vec<OutputFile>,
    missing_message: &str,
) -> Result<Vec<(PathBuf, String)>, String> {
    let mut sources: Vec<(PathBuf, String)> = Vec::new();
    for output in outputs.into_iter().take(2000) {
        let source = resolve_temp_file(&output.path)?;
        let info = std::fs::metadata(&source).map_err(|_| missing_message.to_string())?;
        if !info.is_file() {
            return Err(missing_message.to_string());
        }
        let name = if output.name.is_empty() {
            basename(&source.to_string_lossy())
        } else {
            output.name
        };
        sources.push((source, name));
    }
    if sources.is_empty() {
        return Err("Keine Dateien zum Speichern.".to_string());
    }
    Ok(sources)
}

fn copy_outputs_to_folder(sources: Vec<(PathBuf, String)>, folder: &Path) -> Result<SaveResult, String> {
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let mut reserved: HashSet<String> = HashSet::new();
    let mut count = 0usize;
    let mut failed = 0usize;
    let mut saved_indices: Vec<usize> = Vec::new();
    let mut single_path: Option<String> = None;
    let total = sources.len();
    for (index, (source, name)) in sources.into_iter().enumerate() {
        let destination = unique_destination(folder, &name, &mut reserved);
        match std::fs::copy(&source, &destination) {
            Ok(_) => {
                count += 1;
                saved_indices.push(index);
                if total == 1 {
                    single_path = Some(destination.to_string_lossy().to_string());
                }
            }
            Err(_) => failed += 1,
        }
    }
    if count == 0 {
        return Err("Keine Datei konnte gespeichert werden.".to_string());
    }
    Ok(SaveResult {
        saved: true,
        path: single_path,
        folder: Some(folder.to_string_lossy().to_string()),
        count: Some(count),
        failed: if failed > 0 { Some(failed) } else { None },
        saved_indices: Some(saved_indices),
    })
}

#[tauri::command]
pub async fn choose_folder(start_dir: Option<String>, app: AppHandle) -> Option<String> {
    let dialog = rfd::AsyncFileDialog::new()
        .set_title("Speicherordner wählen")
        .set_directory(existing_start_dir(start_dir, &app));
    let handle = dialog.pick_folder().await?;
    Some(handle.path().to_string_lossy().to_string())
}

#[tauri::command]
pub async fn save_output(
    output: OutputFile,
    app: AppHandle,
    start_dir: Option<String>,
) -> Result<SaveResult, String> {
    let source = resolve_temp_file(&output.path)?;
    let info = std::fs::metadata(&source).map_err(|_| "Die Datei wurde nicht gefunden.".to_string())?;
    if !info.is_file() {
        return Err("Die Datei wurde nicht gefunden.".to_string());
    }

    let fallback_name = basename(&source.to_string_lossy());
    let raw_name = if output.name.is_empty() {
        fallback_name.as_str()
    } else {
        output.name.as_str()
    };
    let suggested_name = sanitize_output_name(raw_name);
    let ext_dot = extname(&suggested_name);
    let mut ext = normalize_format(&ext_dot);
    if ext.is_empty() {
        ext = ext_dot.trim_start_matches('.').to_lowercase();
    }

    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title("Datei speichern")
        .set_directory(existing_start_dir(start_dir, &app))
        .set_file_name(&suggested_name);
    if !ext.is_empty() {
        let filter_name = format!("{}-Datei", format_label(&ext));
        dialog = dialog.add_filter(filter_name, &[ext.as_str()]);
    }

    let Some(handle) = dialog.save_file().await else {
        return Ok(SaveResult::default());
    };
    let destination = handle.path().to_path_buf();
    std::fs::copy(&source, &destination).map_err(|error| error.to_string())?;
    Ok(SaveResult {
        saved: true,
        path: Some(destination.to_string_lossy().to_string()),
        folder: destination
            .parent()
            .map(|parent| parent.to_string_lossy().to_string()),
        count: Some(1),
        failed: None,
        saved_indices: Some(vec![0]),
    })
}

#[tauri::command]
pub async fn save_outputs(
    outputs: Vec<OutputFile>,
    app: AppHandle,
    start_dir: Option<String>,
) -> Result<SaveResult, String> {
    let sources = checked_temp_outputs(outputs, "Eine der Dateien wurde nicht gefunden.")?;
    let dialog = rfd::AsyncFileDialog::new()
        .set_title("Zielordner wählen")
        .set_directory(existing_start_dir(start_dir, &app));
    let Some(handle) = dialog.pick_folder().await else {
        return Ok(SaveResult::default());
    };
    let folder = handle.path().to_path_buf();
    copy_outputs_to_folder(sources, &folder)
}

#[tauri::command]
pub async fn save_outputs_to_folder(
    outputs: Vec<OutputFile>,
    folder: String,
) -> Result<SaveResult, String> {
    let trimmed = folder.trim();
    if trimmed.is_empty() {
        return Err("Kein Speicherordner ausgewählt.".to_string());
    }
    let sources = checked_temp_outputs(outputs, "Eine der Dateien wurde nicht gefunden.")?;
    let target = resolve_absolute(Path::new(trimmed))?;
    copy_outputs_to_folder(sources, &target)
}

#[cfg(windows)]
fn reveal_in_explorer(target: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", target.display()))
        .spawn()
        .map(|_| ())
}

#[tauri::command]
pub async fn show_in_folder(path: String) -> Result<(), String> {
    if path.is_empty() {
        return Ok(());
    }
    let target = resolve_absolute(Path::new(&path))?;
    if target.exists() {
        #[cfg(windows)]
        reveal_in_explorer(&target).map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub async fn open_folder(path: String) -> Result<(), String> {
    if path.is_empty() {
        return Ok(());
    }
    let target = resolve_absolute(Path::new(&path))?;
    let is_dir = std::fs::metadata(&target)
        .map(|meta| meta.is_dir())
        .unwrap_or(false);
    if !is_dir {
        return Ok(());
    }
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(&target)
            .spawn()
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_paths_outside_the_temp_root() {
        let outside = std::env::temp_dir().join("converter-not-inside.txt");
        std::fs::write(&outside, b"x").ok();
        assert!(resolve_temp_file(&outside.to_string_lossy()).is_err());
        assert!(resolve_temp_file("").is_err());
        assert!(resolve_temp_file("../secret.txt").is_err());
        let _ = std::fs::remove_file(&outside);

        let root = convert::temp_root();
        std::fs::create_dir_all(&root).expect("create temp root");
        let inside = root.join("save-test.txt");
        std::fs::write(&inside, b"ok").expect("write inside");
        let resolved = resolve_temp_file(&inside.to_string_lossy()).expect("inside is allowed");
        assert_eq!(
            resolved.to_string_lossy().to_lowercase(),
            inside.to_string_lossy().to_lowercase()
        );
        let _ = std::fs::remove_file(&inside);
    }

    #[test]
    fn saves_directly_into_folders_without_overwriting() {
        let root = convert::temp_root();
        std::fs::create_dir_all(&root).expect("create temp root");
        let stamp = format!("{}-direct", std::process::id());
        let source_a = root.join(format!("save-{stamp}-a.txt"));
        let source_b = root.join(format!("save-{stamp}-b.txt"));
        std::fs::write(&source_a, b"eins").expect("write source a");
        std::fs::write(&source_b, b"zwei").expect("write source b");
        let destination = std::env::temp_dir().join(format!("converter-save-direct-{stamp}"));
        let _ = std::fs::remove_dir_all(&destination);
        std::fs::create_dir_all(&destination).expect("create destination");
        std::fs::write(destination.join("name.txt"), b"alt").expect("write existing");

        let outputs = vec![
            OutputFile {
                name: "name.txt".to_string(),
                path: source_a.to_string_lossy().to_string(),
                size: 4,
            },
            OutputFile {
                name: "name.txt".to_string(),
                path: source_b.to_string_lossy().to_string(),
                size: 4,
            },
        ];
        let checked = checked_temp_outputs(outputs, "fehlt").expect("check outputs");
        let result = copy_outputs_to_folder(checked, &destination).expect("copy outputs");
        assert!(result.saved);
        assert_eq!(result.count, Some(2));
        assert_eq!(result.failed, None);
        assert_eq!(result.saved_indices, Some(vec![0, 1]));
        assert_eq!(result.folder.as_deref(), Some(destination.to_string_lossy().as_ref()));
        assert!(result.path.is_none());
        assert_eq!(std::fs::read(destination.join("name.txt")).unwrap(), b"alt");
        assert_eq!(std::fs::read(destination.join("name (1).txt")).unwrap(), b"eins");
        assert_eq!(std::fs::read(destination.join("name (2).txt")).unwrap(), b"zwei");

        let single = vec![OutputFile {
            name: "eins.txt".to_string(),
            path: source_a.to_string_lossy().to_string(),
            size: 4,
        }];
        let checked = checked_temp_outputs(single, "fehlt").expect("check single");
        let result = copy_outputs_to_folder(checked, &destination).expect("copy single");
        assert_eq!(result.count, Some(1));
        assert_eq!(result.saved_indices, Some(vec![0]));
        assert!(result.path.unwrap().ends_with("eins.txt"));

        let _ = std::fs::remove_file(&source_a);
        let _ = std::fs::remove_file(&source_b);
        let _ = std::fs::remove_dir_all(&destination);
    }
}
