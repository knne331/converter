//! Video conversion through the embedded FFmpeg binary, ported from Mini Converter.
//!
//! Compatible streams are copied without re-encoding; otherwise FFmpeg encodes
//! with high-quality settings and preserves resolution, frame rate and pixel format.

use crate::audio::{
    is_float_sample_fmt, is_lossless_codec, lossy_bitrate, PCM_BIG_FLOAT, PCM_BIG_INT, PCM_LITTLE,
};
use crate::error::AppError;
use crate::ffmpeg::ffmpeg_path;
use crate::media::{probe_media, run_ffmpeg_job, MediaInfo};
use std::cell::Cell;
use std::ffi::OsString;
use std::path::Path;

fn video_codec_fits(target: &str, codec: &str) -> bool {
    let fits = |list: &[&str]| list.contains(&codec);
    match target {
        "mp4" => fits(&["h264", "hevc", "mpeg4", "av1", "vp9", "mjpeg"]),
        "mov" => fits(&["h264", "hevc", "mpeg4", "av1", "mjpeg", "prores", "dvvideo", "mpeg2video"]),
        "mkv" => fits(&[
            "h264", "hevc", "mpeg4", "mpeg2video", "mpeg1video", "vp8", "vp9", "av1", "theora",
            "wmv1", "wmv2", "wmv3", "flv1", "msmpeg4v3", "mjpeg", "prores", "dvvideo", "h263",
            "vc1", "rv10", "rv20", "rawvideo",
        ]),
        "webm" => fits(&["vp8", "vp9", "av1"]),
        "ts" => fits(&["h264", "hevc", "mpeg2video", "mpeg1video"]),
        "avi" => fits(&["mpeg4", "mjpeg", "msmpeg4v3", "msvideo1", "rawvideo"]),
        "wmv" => fits(&["wmv1", "wmv2", "wmv3", "msmpeg4v3"]),
        "flv" => fits(&["h264", "flv1"]),
        "mpg" => fits(&["mpeg1video", "mpeg2video"]),
        "ogv" => fits(&["theora"]),
        "3gp" => fits(&["h264", "mpeg4", "h263"]),
        _ => false,
    }
}

fn audio_codec_fits(target: &str, codec: &str, channels: u32) -> bool {
    if target == "3gp" && channels > 2 {
        return false;
    }
    let fits = |list: &[&str]| list.contains(&codec);
    match target {
        "mp4" => {
            fits(&["aac", "mp3", "ac3", "eac3", "alac", "flac", "opus"])
                || PCM_LITTLE.contains(&codec)
                || PCM_BIG_INT.contains(&codec)
                || PCM_BIG_FLOAT.contains(&codec)
        }
        "mov" => {
            fits(&["aac", "mp3", "ac3", "eac3", "alac"])
                || PCM_LITTLE.contains(&codec)
                || PCM_BIG_INT.contains(&codec)
                || PCM_BIG_FLOAT.contains(&codec)
        }
        "mkv" => {
            fits(&[
                "aac", "mp3", "ac3", "eac3", "flac", "vorbis", "opus", "alac", "mp2", "wmav1",
                "wmav2", "dts", "truehd", "wavpack", "tta",
            ]) || PCM_LITTLE.contains(&codec)
                || PCM_BIG_INT.contains(&codec)
        }
        "webm" => fits(&["vorbis", "opus"]),
        "ts" => fits(&["aac", "mp3", "ac3", "eac3", "mp2"]),
        "avi" => fits(&["mp3", "ac3", "mp2"]) || PCM_LITTLE.contains(&codec),
        "wmv" => fits(&["wmav1", "wmav2", "mp3"]),
        "flv" => fits(&["aac", "mp3"]),
        "mpg" => fits(&["mp2", "mp3", "ac3"]),
        "ogv" => fits(&["vorbis", "opus", "flac"]),
        "3gp" => fits(&["aac", "amr_nb", "amr_wb"]),
        _ => false,
    }
}

fn h264_pixel_format(source: Option<&str>) -> String {
    const SUPPORTED: &[&str] = &[
        "yuv420p", "yuvj420p", "yuv422p", "yuvj422p", "yuv444p", "yuvj444p", "nv12", "nv16",
        "nv21", "yuv420p10le", "yuv422p10le", "yuv444p10le", "nv20le", "gray", "gray10le",
    ];
    match source {
        Some(pix) if SUPPORTED.contains(&pix) => pix.to_string(),
        _ => "yuv420p".to_string(),
    }
}

const VP9_PIXEL_FORMATS: &[&str] = &[
    "yuv420p", "yuva420p", "yuv422p", "yuv440p", "yuv444p", "yuv420p10le", "yuv422p10le",
    "yuv440p10le", "yuv444p10le", "yuv420p12le", "yuv422p12le", "yuv440p12le", "yuv444p12le",
    "gbrp", "gbrp10le", "gbrp12le",
];

fn vp9_pixel_format(source: Option<&str>) -> String {
    match source {
        Some(pix) if VP9_PIXEL_FORMATS.contains(&pix) => pix.to_string(),
        _ => "yuv420p".to_string(),
    }
}

fn video_encode_args(target: &str, info: &MediaInfo) -> Result<Vec<String>, AppError> {
    let args: Vec<String> = match target {
        "mp4" | "mov" | "mkv" | "ts" => vec![
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "medium".into(),
            "-crf".into(),
            "15".into(),
            "-pix_fmt".into(),
            h264_pixel_format(info.video_pix_fmt.as_deref()),
        ],
        "webm" => vec![
            "-c:v".into(),
            "libvpx-vp9".into(),
            "-crf".into(),
            "16".into(),
            "-b:v".into(),
            "0".into(),
            "-row-mt".into(),
            "1".into(),
            "-deadline".into(),
            "good".into(),
            "-cpu-used".into(),
            "3".into(),
            "-pix_fmt".into(),
            vp9_pixel_format(info.video_pix_fmt.as_deref()),
        ],
        "avi" => vec!["-c:v".into(), "mpeg4".into(), "-q:v".into(), "1".into()],
        "wmv" => vec!["-c:v".into(), "wmv2".into(), "-q:v".into(), "1".into()],
        "flv" => vec!["-c:v".into(), "flv".into(), "-q:v".into(), "1".into()],
        "mpg" => vec!["-c:v".into(), "mpeg2video".into(), "-q:v".into(), "1".into()],
        "3gp" => vec![
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "medium".into(),
            "-crf".into(),
            "15".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
        ],
        "ogv" => vec!["-c:v".into(), "libtheora".into(), "-q:v".into(), "9".into()],
        _ => {
            return Err(AppError::user(
                "Dieses Videoformat wird als Ziel nicht unterstützt.",
            ))
        }
    };
    Ok(args)
}

fn vorbis_quality(info: &MediaInfo) -> &'static str {
    if is_lossless_codec(info.audio_codec.as_deref())
        || info.audio_bitrate_kbps.unwrap_or(0) >= 320
    {
        "10"
    } else {
        "9"
    }
}

/// Little-endian PCM codec that keeps the source bit depth and number format.
fn lossless_pcm_le(info: &MediaInfo) -> &'static str {
    if is_float_sample_fmt(info) {
        if info.audio_sample_fmt.as_deref().is_some_and(|fmt| fmt.starts_with("dbl")) {
            "pcm_f64le"
        } else {
            "pcm_f32le"
        }
    } else {
        let bits = info.audio_bits.unwrap_or(16);
        if bits >= 32 {
            "pcm_s32le"
        } else if bits > 16 {
            "pcm_s24le"
        } else {
            "pcm_s16le"
        }
    }
}

fn video_audio_encode_args(target: &str, info: &MediaInfo) -> Vec<String> {
    let downmix = if info.audio_channels.unwrap_or(0) > 2 {
        vec!["-ac".to_string(), "2".to_string()]
    } else {
        Vec::new()
    };
    let lossless = is_lossless_codec(info.audio_codec.as_deref());
    let kbps = |codec: &str, floor: f64| format!("{}k", lossy_bitrate(codec, info, floor));
    match target {
        "mp4" | "mov" | "mkv" | "ts" => {
            if lossless && target != "ts" {
                if target == "mkv" {
                    if is_float_sample_fmt(info) {
                        vec!["-c:a".into(), lossless_pcm_le(info).into()]
                    } else {
                        vec!["-c:a".into(), "flac".into(), "-compression_level".into(), "5".into()]
                    }
                } else if is_float_sample_fmt(info) {
                    vec!["-c:a".into(), lossless_pcm_le(info).into()]
                } else {
                    vec!["-c:a".into(), "alac".into()]
                }
            } else {
                vec!["-c:a".into(), "aac".into(), "-b:a".into(), kbps("aac", 320.0)]
            }
        }
        "webm" => vec![
            "-c:a".into(),
            "libopus".into(),
            "-b:a".into(),
            kbps("opus", 320.0),
        ],
        "avi" => {
            if lossless {
                vec!["-c:a".into(), lossless_pcm_le(info).into()]
            } else if info.audio_channels.unwrap_or(0) > 2 {
                vec!["-c:a".into(), "ac3".into(), "-b:a".into(), kbps("ac3", 448.0)]
            } else {
                vec![
                    "-c:a".into(),
                    "libmp3lame".into(),
                    "-b:a".into(),
                    kbps("mp3", 320.0),
                ]
            }
        }
        "wmv" => {
            let mut args = vec![
                "-c:a".into(),
                "wmav2".into(),
                "-b:a".into(),
                kbps("wma", 320.0),
            ];
            args.extend(downmix);
            args
        }
        "flv" | "3gp" => {
            let mut args = vec![
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                kbps("aac", 320.0),
            ];
            args.extend(downmix);
            args
        }
        "mpg" => {
            let mut args = vec![
                "-c:a".into(),
                "mp2".into(),
                "-b:a".into(),
                kbps("mp2", 320.0),
            ];
            args.extend(downmix);
            args
        }
        "ogv" => {
            if lossless {
                vec!["-c:a".into(), "flac".into(), "-compression_level".into(), "5".into()]
            } else {
                vec![
                    "-c:a".into(),
                    "libvorbis".into(),
                    "-q:a".into(),
                    vorbis_quality(info).into(),
                ]
            }
        }
        _ => Vec::new(),
    }
}

fn gif_args() -> Vec<String> {
    // Keep the source resolution and frame rate; GIF only reduces the colours to 256.
    vec![
        "-map".into(),
        "0:v:0".into(),
        "-vf".into(),
        "split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse".into(),
        "-loop".into(),
        "0".into(),
        "-an".into(),
    ]
}

fn can_copy_video(target: &str, info: &MediaInfo) -> bool {
    info.video_codec
        .as_deref()
        .is_some_and(|codec| video_codec_fits(target, codec))
}

fn can_copy_video_audio(target: &str, info: &MediaInfo) -> bool {
    match info.audio_codec.as_deref() {
        None => false,
        Some(codec) => audio_codec_fits(target, codec, info.audio_channels.unwrap_or(2)),
    }
}

fn build_video_args(
    target: &str,
    info: &MediaInfo,
    copy_video: bool,
    copy_audio: bool,
) -> Result<Vec<String>, AppError> {
    let mut args: Vec<String> = vec!["-map".into(), "0:v:0".into(), "-map".into(), "0:a:0?".into()];
    if copy_video {
        args.extend(["-c:v".into(), "copy".into()]);
        if info.video_codec.as_deref() == Some("hevc") && matches!(target, "mp4" | "mov") {
            args.extend(["-tag:v".into(), "hvc1".into()]);
        }
    } else {
        args.extend(video_encode_args(target, info)?);
    }
    if info.audio_codec.is_some() {
        if copy_audio {
            args.extend(["-c:a".into(), "copy".into()]);
        } else {
            args.extend(video_audio_encode_args(target, info));
        }
    }
    args.extend(["-map_metadata".into(), "0".into()]);
    if target == "mp4" || target == "mov" {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }
    Ok(args)
}

/// Conversion plans in order of quality: try copying every compatible stream
/// first, then keep the video stream while encoding only audio, then keep audio
/// while encoding only video, and re-encode everything last.
fn conversion_plans(target: &str, info: &MediaInfo) -> Vec<(bool, bool)> {
    if target == "gif" {
        return vec![(false, false)];
    }
    let video_fit = can_copy_video(target, info);
    let audio_fit = can_copy_video_audio(target, info);
    let mut plans: Vec<(bool, bool)> = vec![(video_fit, audio_fit)];
    if video_fit {
        plans.push((true, false));
    }
    if audio_fit {
        plans.push((false, true));
    }
    plans.push((false, false));
    let mut unique: Vec<(bool, bool)> = Vec::new();
    for plan in plans {
        if !unique.contains(&plan) {
            unique.push(plan);
        }
    }
    unique
}

#[cfg(test)]
fn video_args(target: &str, info: &MediaInfo, allow_copy: bool) -> Result<(Vec<String>, bool), AppError> {
    if target == "gif" {
        return Ok((gif_args(), false));
    }
    let video_copy = allow_copy && can_copy_video(target, info);
    let audio_copy = allow_copy && can_copy_video_audio(target, info);
    let args = build_video_args(target, info, video_copy, audio_copy)?;
    Ok((args, video_copy || audio_copy))
}

fn video_error_message(stderr: &str) -> &'static str {
    let lower = stderr.to_lowercase();
    if lower.contains("invalid data found")
        || lower.contains("error opening input")
        || lower.contains("failed to read frame")
        || lower.contains("does not contain any stream")
        || lower.contains("matches no streams")
        || lower.contains("moov atom not found")
        || lower.contains("could not find codec parameters")
    {
        "Das Video konnte nicht gelesen werden. Möglicherweise ist es beschädigt oder enthält keine Bildspur."
    } else if lower.contains("not currently supported in container")
        || lower.contains("could not find tag")
        || lower.contains("too many channels")
        || lower.contains("error selecting an encoder")
        || lower.contains("error while opening encoder")
        || lower.contains("error initializing output stream")
    {
        "Das Video kann nicht in dieses Format umgewandelt werden. Das Zielformat unterstützt diese Datei nicht."
    } else {
        "Das Video konnte nicht umgewandelt werden. Prüfe, ob die Datei lesbar ist."
    }
}

pub fn convert_video(
    input: &Path,
    target: &str,
    destination: &Path,
    progress: &dyn Fn(u8, Option<&str>),
) -> Result<(), AppError> {
    crate::convert::ensure_not_cancelled()?;
    let target = crate::formats::normalize_format(target);
    let info = probe_media(input);
    crate::convert::ensure_not_cancelled()?;
    let ffmpeg = ffmpeg_path()
        .map_err(|_| AppError::user("Der Video-Konverter konnte nicht gestartet werden."))?;

    progress(3, Some("Video wird gelesen…"));
    let last = Cell::new(3u8);
    let send = |value: u8, label: Option<&str>| {
        if value <= last.get() && value < 100 {
            return;
        }
        last.set(value);
        progress(value, label);
    };

    let plans = conversion_plans(&target, &info);
    let starts = [5.0f64, 10.0, 15.0, 20.0, 25.0];
    let spans = [90.0f64, 85.0, 80.0, 75.0, 70.0];
    let mut outcome = None;
    for (index, (copy_video, copy_audio)) in plans.iter().enumerate() {
        if crate::convert::is_cancelled() {
            let _ = std::fs::remove_file(destination);
            return Err(AppError::user("Umwandlung abgebrochen."));
        }
        if index > 0 {
            progress(8 + (index as u8) * 4, Some("Video wird umgewandelt…"));
        }
        let args = if target == "gif" {
            gif_args()
        } else {
            build_video_args(&target, &info, *copy_video, *copy_audio)?
        };
        let result = run_ffmpeg_job(
            &ffmpeg,
            input,
            &args.iter().map(OsString::from).collect::<Vec<_>>(),
            destination,
            starts[index.min(starts.len() - 1)],
            spans[index.min(spans.len() - 1)],
            "Video wird umgewandelt…",
            &send,
        );
        if crate::convert::is_cancelled() {
            let _ = std::fs::remove_file(destination);
            return Err(AppError::user("Umwandlung abgebrochen."));
        }
        if result.ok || result.start_error {
            outcome = Some(result);
            break;
        }
        outcome = Some(result);
    }
    let outcome = outcome.unwrap_or(crate::media::JobOutcome {
        ok: false,
        stderr_tail: String::new(),
        start_error: false,
    });

    if !outcome.ok {
        let _ = std::fs::remove_file(destination);
        if outcome.start_error {
            return Err(AppError::user(
                "Der Video-Konverter konnte nicht gestartet werden.",
            ));
        }
        return Err(AppError::user(video_error_message(&outcome.stderr_tail)));
    }

    if std::fs::metadata(destination).is_ok_and(|meta| meta.is_file()) {
        Ok(())
    } else {
        Err(AppError::user(
            "Die umgewandelte Videodatei konnte nicht gespeichert werden.",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_stream_copy_when_codecs_fit() {
        let mp4 = MediaInfo {
            video_codec: Some("h264".into()),
            audio_codec: Some("aac".into()),
            audio_channels: Some(2),
            video_pix_fmt: Some("yuv420p".into()),
            ..MediaInfo::default()
        };
        let (args, used_copy) = video_args("mkv", &mp4, true).expect("mkv args");
        assert!(used_copy);
        assert!(args.windows(2).any(|w| w == ["-c:v", "copy"]));
        assert!(args.windows(2).any(|w| w == ["-c:a", "copy"]));

        let (args, used_copy) = video_args("webm", &mp4, true).expect("webm args");
        assert!(!used_copy);
        assert!(args.windows(2).any(|w| w == ["-c:v", "libvpx-vp9"]));
        assert!(args.windows(2).any(|w| w == ["-c:a", "libopus"]));

        let (args, used_copy) = video_args("mp4", &mp4, false).expect("no copy");
        assert!(!used_copy);
        assert!(args.windows(2).any(|w| w == ["-c:v", "libx264"]));

        let (args, used_copy) = video_args("gif", &mp4, true).expect("gif args");
        assert!(!used_copy);
        assert!(args.iter().any(|a| a.contains("palettegen")));
        assert!(!args.iter().any(|a| a.contains("fps=") || a.contains("scale=")));
        assert!(video_codec_fits("gif", "anything") == false);

        let ten_bit = MediaInfo {
            video_codec: Some("hevc".into()),
            video_pix_fmt: Some("yuv420p10le".into()),
            ..MediaInfo::default()
        };
        let (args, _) = video_args("webm", &ten_bit, false).expect("webm 10-bit");
        assert!(args.windows(2).any(|w| w == ["-pix_fmt", "yuv420p10le"]));
        assert!(args.windows(2).any(|w| w == ["-crf", "16"]));
        assert_eq!(vp9_pixel_format(Some("rgb24")), "yuv420p");

        let (h264_args, _) = video_args("mkv", &mp4, false).expect("h264 encode");
        assert!(h264_args.windows(2).any(|w| w == ["-crf", "15"]));
        let (audio_args, _) = video_args("mp4", &MediaInfo { audio_codec: Some("ac3".into()), audio_bitrate_kbps: Some(448), audio_channels: Some(6), ..mp4.clone() }, false).expect("audio args");
        assert!(audio_args.windows(2).any(|w| w == ["-b:a", "448k"]));
        let (lossless_args, _) = video_args("mp4", &MediaInfo { audio_codec: Some("flac".into()), audio_channels: Some(6), ..mp4.clone() }, false).expect("lossless audio args");
        assert!(lossless_args.windows(2).any(|w| w == ["-c:a", "alac"]));
        assert_eq!(vorbis_quality(&ten_bit), "9");
        assert_eq!(vorbis_quality(&MediaInfo { audio_codec: Some("flac".into()), ..MediaInfo::default() }), "10");
    }

    #[test]
    fn plans_keep_compatible_streams_and_mp4_accepts_flac_opus_vp9() {
        assert!(video_codec_fits("mp4", "vp9"));
        assert!(video_codec_fits("mp4", "h264"));
        assert!(audio_codec_fits("mp4", "flac", 2));
        assert!(audio_codec_fits("mp4", "opus", 2));
        assert!(!audio_codec_fits("mov", "flac", 2));
        assert!(!audio_codec_fits("mov", "opus", 2));

        let mkvmix = MediaInfo {
            video_codec: Some("h264".into()),
            audio_codec: Some("flac".into()),
            audio_channels: Some(2),
            ..MediaInfo::default()
        };
        let plans = conversion_plans("mp4", &mkvmix);
        assert_eq!(plans[0], (true, true));
        assert!(plans.contains(&(true, false)));
        assert!(plans.contains(&(false, true)));
        assert_eq!(plans.last(), Some(&(false, false)));

        let webm_audio = MediaInfo { audio_codec: Some("opus".into()), audio_channels: Some(2), ..mkvmix.clone() };
        assert_eq!(conversion_plans("mp4", &webm_audio)[0], (true, true));
        assert_eq!(conversion_plans("gif", &mkvmix), vec![(false, false)]);

        // Lossless PCM audio is copied where the container supports it and kept lossless otherwise.
        let f32be = MediaInfo {
            audio_codec: Some("pcm_f32be".into()),
            audio_sample_fmt: Some("flt".into()),
            audio_bits: Some(32),
            audio_channels: Some(2),
            ..MediaInfo::default()
        };
        assert!(audio_codec_fits("mp4", "pcm_f32be", 2));
        assert!(audio_codec_fits("mov", "pcm_f32be", 2));
        assert!(!audio_codec_fits("mkv", "pcm_f32be", 2));
        assert!(audio_codec_fits("mkv", "pcm_s24be", 2));
        assert!(audio_codec_fits("avi", "pcm_f64le", 2));
        assert!(!audio_codec_fits("avi", "pcm_s24be", 2));
        assert!(video_audio_encode_args("mkv", &f32be).windows(2).any(|w| w == ["-c:a", "pcm_f32le"]));
        assert!(video_audio_encode_args("mp4", &f32be).windows(2).any(|w| w == ["-c:a", "pcm_f32le"]));
        let s24be = MediaInfo { audio_codec: Some("pcm_s24be".into()), audio_bits: Some(24), audio_channels: Some(2), ..MediaInfo::default() };
        assert!(video_audio_encode_args("mp4", &s24be).windows(2).any(|w| w == ["-c:a", "alac"]));
        assert!(video_audio_encode_args("mkv", &s24be).windows(2).any(|w| w == ["-c:a", "flac"]));
        assert!(video_audio_encode_args("avi", &s24be).windows(2).any(|w| w == ["-c:a", "pcm_s24le"]));
        assert!(video_audio_encode_args("ogv", &s24be).windows(2).any(|w| w == ["-c:a", "flac"]));
        let pcm_video = MediaInfo { video_codec: Some("h264".into()), ..f32be.clone() };
        assert_eq!(conversion_plans("mkv", &pcm_video), vec![(true, false), (false, false)]);
    }
}
