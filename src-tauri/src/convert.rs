//! Conversion pipeline: validation, temporary job folders and dispatch to the converters.

use crate::audio;
use crate::data;
use crate::error::{friendly_error, AppError};
use crate::formats::{category_for_format, normalize_format, output_options_for};
use crate::imaging;
use crate::names::{basename, sanitize_base_name, strip_extension};
use crate::pdf;
use crate::types::{ConvertRequest, ConvertResult, OutputFile, Settings};
use std::sync::atomic::{AtomicBool, Ordering};

static CANCEL_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Allow a new conversion to run after a previous cancel.
pub fn reset_cancel() {
    CANCEL_REQUESTED.store(false, Ordering::SeqCst);
}

/// Ask the running conversion to stop and terminate its FFmpeg process.
pub fn request_cancel() {
    CANCEL_REQUESTED.store(true, Ordering::SeqCst);
    crate::media::cancel_jobs();
}

pub fn is_cancelled() -> bool {
    CANCEL_REQUESTED.load(Ordering::SeqCst)
}

pub(crate) fn ensure_not_cancelled() -> Result<(), AppError> {
    if is_cancelled() {
        Err(AppError::user("Umwandlung abgebrochen."))
    } else {
        Ok(())
    }
}

/// Temporary root shared with FFmpeg extraction and the save commands.
pub fn temp_root() -> std::path::PathBuf {
    std::env::temp_dir().join("Converter")
}

/// Remove leftovers of an older session and create an empty temp root.
pub fn reset_temp_root() {
    let root = temp_root();
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::create_dir_all(&root);
}

/// Best-effort cleanup when the app exits.
pub fn cleanup_temp_root() {
    let _ = std::fs::remove_dir_all(temp_root());
}

fn ensure_temp_root() -> Result<std::path::PathBuf, AppError> {
    let root = temp_root();
    std::fs::create_dir_all(&root).map_err(|error| AppError::other(error.to_string()))?;
    Ok(root)
}

/// True only for files strictly inside the app's temp root (symlinks resolved).
pub fn is_inside_temp_root(candidate: &str) -> bool {
    if candidate.is_empty() || candidate.contains('\0') {
        return false;
    }
    let Ok(root) = std::fs::canonicalize(temp_root()) else {
        return false;
    };
    let Ok(target) = std::fs::canonicalize(candidate) else {
        return false;
    };
    target != root && target.starts_with(&root)
}

fn valid_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    (4..=80).contains(&bytes.len())
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_' || *byte == b'-')
}

fn failure(id: String, message: impl Into<String>) -> ConvertResult {
    ConvertResult {
        id,
        ok: false,
        outputs: None,
        error: Some(message.into()),
        meta: None,
    }
}

fn describe_output(
    path: &std::path::Path,
    name_override: Option<&str>,
) -> Result<OutputFile, AppError> {
    let info = std::fs::metadata(path).map_err(|error| AppError::other(error.to_string()))?;
    let name = match name_override {
        Some(name) => name.to_string(),
        None => basename(&path.to_string_lossy()),
    };
    Ok(OutputFile {
        name,
        path: path.to_string_lossy().to_string(),
        size: info.len(),
    })
}

fn convert_image_file(
    input_path: &std::path::Path,
    input_format: &str,
    target: &str,
    settings: &Settings,
    base_name: &str,
    out_dir: &std::path::Path,
    progress: &dyn Fn(u8, Option<&str>),
) -> Result<Vec<OutputFile>, AppError> {
    progress(12, Some("Bild wird gelesen…"));
    let loaded = imaging::decode_input_image(input_path, input_format)?;
    ensure_not_cancelled()?;

    progress(38, Some("Bild wird umgewandelt…"));
    let destination = out_dir.join(format!("{base_name}.{target}"));
    imaging::encode_image_to_file(
        &loaded.image,
        loaded.has_alpha,
        loaded.icc_profile.as_deref(),
        target,
        settings,
        &destination,
        out_dir,
    )?;

    progress(100, None);
    Ok(vec![describe_output(&destination, None)?])
}

fn convert_image_to_pdf(
    input_path: &std::path::Path,
    input_format: &str,
    settings: &Settings,
    base_name: &str,
    out_dir: &std::path::Path,
    progress: &dyn Fn(u8, Option<&str>),
) -> Result<Vec<OutputFile>, AppError> {
    progress(12, Some("Bild wird gelesen…"));
    let loaded = match imaging::decode_input_image(input_path, input_format) {
        Ok(loaded) => loaded,
        Err(AppError::User(message)) => return Err(AppError::user(message)),
        Err(AppError::Other(_)) => {
            return Err(AppError::user(
                "Das Bild konnte nicht gelesen werden. Möglicherweise ist es beschädigt.",
            ));
        }
    };
    ensure_not_cancelled()?;

    progress(38, Some("PDF wird erstellt…"));
    let destination = out_dir.join(format!("{base_name}.pdf"));
    let raw_jpeg = if input_format == "jpg"
        && settings.max_width.is_none()
        && imaging::jpeg_is_direct(input_path)
    {
        std::fs::read(input_path).ok()
    } else {
        None
    };
    pdf::write_image_pdf(
        &loaded.image,
        loaded.has_alpha,
        loaded.icc_profile.as_deref(),
        input_format == "jpg",
        raw_jpeg.as_deref(),
        settings,
        base_name,
        &destination,
    )?;
    progress(82, Some("PDF wird gespeichert…"));
    progress(100, None);
    Ok(vec![describe_output(&destination, None)?])
}

fn convert_data_file(
    input_path: &std::path::Path,
    input_format: &str,
    target: &str,
    settings: &Settings,
    base_name: &str,
    out_dir: &std::path::Path,
    progress: &dyn Fn(u8, Option<&str>),
) -> Result<Vec<OutputFile>, AppError> {
    progress(22, Some("Daten werden gelesen…"));
    let buffer = std::fs::read(input_path).map_err(|error| AppError::other(error.to_string()))?;
    ensure_not_cancelled()?;

    progress(58, Some("Format wird umgewandelt…"));
    let output = data::convert_data_bytes(&buffer, input_format, target, usize::from(settings.indent))
        .map_err(|message| {
            if let Some(rest) = message.strip_prefix("UserError: ") {
                AppError::user(rest)
            } else {
                AppError::other(message)
            }
        })?;

    let destination = out_dir.join(format!("{base_name}.{target}"));
    std::fs::write(&destination, output).map_err(|error| AppError::other(error.to_string()))?;

    progress(100, None);
    Ok(vec![describe_output(&destination, None)?])
}

fn run_conversion(
    request: &ConvertRequest,
    emit: &dyn Fn(u8, Option<&str>),
    job_dir: &mut Option<std::path::PathBuf>,
) -> Result<(Vec<OutputFile>, Option<String>), AppError> {
    ensure_not_cancelled()?;
    let category = request.category.as_str();
    let input_format = normalize_format(&request.input_format);
    let target_format = normalize_format(&request.target_format);

    if category_for_format(&input_format) != Some(category) {
        return Err(AppError::user(
            "Dieses Ausgangsformat passt nicht zum gewählten Bereich.",
        ));
    }
    if !output_options_for(category, &input_format).contains(&target_format.as_str()) {
        return Err(AppError::user("Diese Umwandlung wird nicht unterstützt."));
    }
    if request.path.is_empty() {
        return Err(AppError::user("Die Datei wurde nicht gefunden."));
    }

    let input_path = std::path::PathBuf::from(&request.path);
    let is_file = std::fs::metadata(&input_path)
        .map(|meta| meta.is_file())
        .unwrap_or(false);
    if !is_file {
        return Err(AppError::user(
            "Die Datei wurde nicht gefunden. Wurde sie verschoben oder umbenannt?",
        ));
    }

    let settings = Settings::normalize(request.settings.as_ref());
    let root = ensure_temp_root()?;
    let dir = root.join(&request.id);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|error| AppError::other(error.to_string()))?;
    *job_dir = Some(dir.clone());
    ensure_not_cancelled()?;

    let name = if request.name.trim().is_empty() {
        basename(&request.path)
    } else {
        request.name.clone()
    };
    let base_name = sanitize_base_name(&strip_extension(&name));

    let progress = |value: u8, label: Option<&str>| {
        emit(value.min(100), label);
    };

    let gif_to_video = category == "visual"
        && input_format == "gif"
        && crate::formats::VIDEO_OUTPUTS.contains(&target_format.as_str());
    let (outputs, meta) = if category == "visual" {
        if gif_to_video {
            let destination = dir.join(format!("{base_name}.{target_format}"));
            crate::video::convert_video(&input_path, &target_format, &destination, &progress)?;
            (vec![describe_output(&destination, None)?], None)
        } else if input_format == "pdf" {
            let (outputs, meta) = pdf::convert_pdf_to_images(
                &input_path,
                &target_format,
                &settings,
                &base_name,
                &dir,
                &progress,
            )?;
            (outputs, Some(meta))
        } else if target_format == "pdf" {
            let outputs = convert_image_to_pdf(
                &input_path,
                &input_format,
                &settings,
                &base_name,
                &dir,
                &progress,
            )?;
            (outputs, None)
        } else {
            let outputs = convert_image_file(
                &input_path,
                &input_format,
                &target_format,
                &settings,
                &base_name,
                &dir,
                &progress,
            )?;
            (outputs, None)
        }
    } else if category == "audio" {
        let destination = dir.join(format!("{base_name}.{target_format}"));
        audio::convert_audio(
            &input_path,
            &target_format,
            settings.bitrate,
            &destination,
            &progress,
        )?;
        (vec![describe_output(&destination, None)?], None)
    } else if category == "video" {
        let destination = dir.join(format!("{base_name}.{target_format}"));
        if crate::formats::AUDIO_OUTPUTS.contains(&target_format.as_str()) {
            audio::convert_video_audio(
                &input_path,
                &target_format,
                settings.bitrate,
                &destination,
                &progress,
            )?;
        } else {
            crate::video::convert_video(&input_path, &target_format, &destination, &progress)?;
        }
        (vec![describe_output(&destination, None)?], None)
    } else if category == "text" {
        let destination = crate::text::convert_text(
            &input_path,
            &input_format,
            &target_format,
            &base_name,
            &dir,
            &progress,
        )?;
        (vec![describe_output(&destination, None)?], None)
    } else if category == "subtitle" {
        let destination = crate::subtitle::convert_subtitle(
            &input_path,
            &input_format,
            &target_format,
            &base_name,
            &dir,
            &progress,
        )?;
        (vec![describe_output(&destination, None)?], None)
    } else {
        let outputs = convert_data_file(
            &input_path,
            &input_format,
            &target_format,
            &settings,
            &base_name,
            &dir,
            &progress,
        )?;
        (outputs, None)
    };

    ensure_not_cancelled()?;
    let mut final_outputs = Vec::with_capacity(outputs.len());
    for output in outputs {
        if !is_inside_temp_root(&output.path) {
            return Err(AppError::other("Ungültiger Ausgabepfad."));
        }
        final_outputs.push(OutputFile {
            name: basename(&output.name),
            path: output.path,
            size: output.size,
        });
    }

    Ok((final_outputs, meta))
}

/// Convert one file. Never panics into the IPC layer: errors are returned as `ok: false`.
pub fn convert_file(request: ConvertRequest, emit: &dyn Fn(u8, Option<&str>)) -> ConvertResult {
    let id = request.id.clone();
    if !valid_id(&id) {
        return failure(id, "Ungültige Anfrage.");
    }

    let mut job_dir: Option<std::path::PathBuf> = None;
    let result = run_conversion(&request, emit, &mut job_dir);
    if is_cancelled() {
        if let Some(dir) = job_dir {
            let _ = std::fs::remove_dir_all(dir);
        }
        return failure(id, "Umwandlung abgebrochen.");
    }
    match result {
        Ok((outputs, meta)) => ConvertResult {
            id,
            ok: true,
            outputs: Some(outputs),
            error: None,
            meta,
        },
        Err(error) => {
            if let Some(dir) = job_dir {
                let _ = std::fs::remove_dir_all(dir);
            }
            let message = friendly_error(error);
            failure(id, message)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_cancelled_conversions_and_resets() {
        reset_cancel();
        request_cancel();
        assert!(is_cancelled());
        match ensure_not_cancelled() {
            Err(AppError::User(message)) => assert_eq!(message, "Umwandlung abgebrochen."),
            other => panic!("unerwartetes Ergebnis: {other:?}"),
        }
        let request = ConvertRequest {
            id: "test-cancel-1".to_string(),
            path: "C:/does-not-matter.json".to_string(),
            name: "daten.json".to_string(),
            category: "data".to_string(),
            input_format: "json".to_string(),
            target_format: "yaml".to_string(),
            settings: None,
        };
        let result = convert_file(request, &|_, _| {});
        assert!(!result.ok);
        assert_eq!(result.error.as_deref(), Some("Umwandlung abgebrochen."));
        reset_cancel();
        assert!(!is_cancelled());
        assert!(ensure_not_cancelled().is_ok());
    }

    #[test]
    fn validates_ids() {
        assert!(valid_id("abcd"));
        assert!(valid_id("550e8400-e29b-41d4-a716-446655440000"));
        assert!(valid_id("test_1-2"));
        assert!(!valid_id("abc"));
        assert!(!valid_id("bad/id"));
        assert!(!valid_id(&"a".repeat(81)));
    }

    #[test]
    fn converts_json_to_yaml_through_the_pipeline() {
        let dir = std::env::temp_dir().join(format!(
            "converter-convert-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test dir");
        let input = dir.join("daten.json");
        std::fs::write(&input, r#"{"name":"Anna","alter":34}"#).expect("write input");

        let request = ConvertRequest {
            id: "test-json-yaml-1".to_string(),
            path: input.to_string_lossy().to_string(),
            name: "daten.json".to_string(),
            category: "data".to_string(),
            input_format: "json".to_string(),
            target_format: "yaml".to_string(),
            settings: None,
        };
        let events = std::cell::RefCell::new(Vec::new());
        let result = convert_file(request, &|progress, label| {
            events.borrow_mut().push((progress, label.map(str::to_string)));
        });
        assert!(result.ok, "{:?}", result.error);
        let outputs = result.outputs.expect("outputs");
        assert_eq!(outputs.len(), 1);
        assert_eq!(outputs[0].name, "daten.yaml");
        let content = std::fs::read_to_string(&outputs[0].path).expect("read output");
        assert_eq!(content, "name: Anna\nalter: 34\n");
        assert!(
            events
                .borrow()
                .iter()
                .any(|(progress, _)| *progress == 100)
        );

        let invalid = ConvertRequest {
            id: "test-invalid-1".to_string(),
            path: input.to_string_lossy().to_string(),
            name: "daten.json".to_string(),
            category: "data".to_string(),
            input_format: "json".to_string(),
            target_format: "json".to_string(),
            settings: None,
        };
        let rejected = convert_file(invalid, &|_, _| {});
        assert!(!rejected.ok);
        assert_eq!(
            rejected.error.as_deref(),
            Some("Diese Umwandlung wird nicht unterstützt.")
        );

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(temp_root().join("test-json-yaml-1"));
    }

    #[test]
    fn extracts_audio_from_video_and_rejects_video_without_audio() {
        let ffmpeg = crate::ffmpeg::ffmpeg_path().expect("ffmpeg");
        let dir = std::env::temp_dir().join(format!(
            "converter-video-audio-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test dir");
        let clip = dir.join("clip.mp4");
        let status = crate::ffmpeg::hidden_command(&ffmpeg)
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "color=c=blue:s=64x48:r=10:d=0.4",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=0.4",
                "-shortest", "-c:v", "mpeg4", "-c:a", "aac",
            ])
            .arg(&clip)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .expect("generate clip");
        assert!(status.success(), "generate clip failed: {status}");

        let silent = dir.join("still.mp4");
        let status = crate::ffmpeg::hidden_command(&ffmpeg)
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "color=c=red:s=64x48:r=10:d=0.4",
                "-c:v", "mpeg4",
            ])
            .arg(&silent)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .expect("generate silent clip");
        assert!(status.success(), "generate silent clip failed: {status}");

        let broken = dir.join("broken.mp4");
        std::fs::write(&broken, b"not a video file").expect("write broken clip");

        let request = |id: &str, path: &std::path::Path, target: &str| ConvertRequest {
            id: id.to_string(),
            path: path.to_string_lossy().to_string(),
            name: "clip.mp4".to_string(),
            category: "video".to_string(),
            input_format: "mp4".to_string(),
            target_format: target.to_string(),
            settings: None,
        };

        let mp3 = convert_file(request("test-video-mp3-1", &clip, "mp3"), &|_, _| {});
        assert!(mp3.ok, "{:?}", mp3.error);
        let outputs = mp3.outputs.expect("mp3 outputs");
        assert_eq!(outputs[0].name, "clip.mp3");
        let bytes = std::fs::read(&outputs[0].path).expect("read mp3");
        assert!(bytes.len() > 500);
        assert!(bytes.starts_with(b"ID3") || (bytes[0] == 0xFF && bytes[1] & 0xE0 == 0xE0));

        let wav = convert_file(request("test-video-wav-1", &clip, "wav"), &|_, _| {});
        assert!(wav.ok, "{:?}", wav.error);
        let wav_outputs = wav.outputs.expect("wav outputs");
        assert_eq!(wav_outputs[0].name, "clip.wav");
        let wav_bytes = std::fs::read(&wav_outputs[0].path).expect("read wav");
        assert!(wav_bytes.starts_with(b"RIFF"));

        let no_audio = convert_file(request("test-video-silent-1", &silent, "mp3"), &|_, _| {});
        assert!(!no_audio.ok);
        assert_eq!(no_audio.error.as_deref(), Some("Das Video enthält keine Audiospur."));

        let corrupt = convert_file(request("test-video-broken-1", &broken, "mp3"), &|_, _| {});
        assert!(!corrupt.ok);
        assert_eq!(
            corrupt.error.as_deref(),
            Some("Das Video konnte nicht gelesen werden. Möglicherweise ist es beschädigt.")
        );

        let _ = std::fs::remove_dir_all(&dir);
        for id in ["test-video-mp3-1", "test-video-wav-1", "test-video-silent-1", "test-video-broken-1"] {
            let _ = std::fs::remove_dir_all(temp_root().join(id));
        }
    }
}
