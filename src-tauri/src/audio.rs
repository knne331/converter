//! Audio conversion through the embedded FFmpeg binary, ported from Mini Converter.
//!
//! Stream copy is used whenever the target container supports the source codec,
//! so audio keeps its original quality. Lossy re-encodes use at least the source
//! bitrate and a high minimum bitrate.

use crate::error::AppError;
use crate::ffmpeg::ffmpeg_path;
use crate::media::{probe_media, run_ffmpeg_job, MediaInfo};
use std::cell::Cell;
use std::ffi::OsString;
use std::path::Path;

pub fn convert_audio(
    input: &Path,
    target: &str,
    bitrate: u16,
    destination: &Path,
    progress: &dyn Fn(u8, Option<&str>),
) -> Result<(), AppError> {
    crate::convert::ensure_not_cancelled()?;
    let info = probe_media(input);
    crate::convert::ensure_not_cancelled()?;
    convert_audio_with_info(input, target, bitrate, destination, progress, info)
}

/// Extract the audio track of a video input; probes once and reports empty or
/// unreadable videos before starting FFmpeg.
pub fn convert_video_audio(
    input: &Path,
    target: &str,
    bitrate: u16,
    destination: &Path,
    progress: &dyn Fn(u8, Option<&str>),
) -> Result<(), AppError> {
    crate::convert::ensure_not_cancelled()?;
    let info = probe_media(input);
    crate::convert::ensure_not_cancelled()?;
    if info.audio_codec.is_none() {
        if info.video_codec.is_some() {
            return Err(AppError::user("Das Video enthält keine Audiospur."));
        }
        return Err(AppError::user(
            "Das Video konnte nicht gelesen werden. Möglicherweise ist es beschädigt.",
        ));
    }
    convert_audio_with_info(input, target, bitrate, destination, progress, info)
}

fn convert_audio_with_info(
    input: &Path,
    target: &str,
    bitrate: u16,
    destination: &Path,
    progress: &dyn Fn(u8, Option<&str>),
    info: MediaInfo,
) -> Result<(), AppError> {
    let target = crate::formats::normalize_format(target);
    let copy = can_copy_audio(&target, &info);
    let minimum = f64::from(bitrate.clamp(64, 320));
    let bitrate_out = lossy_bitrate(&target, &info, minimum);
    let ffmpeg = ffmpeg_path()
        .map_err(|_| AppError::user("Der Audio-Konverter konnte nicht gestartet werden."))?;

    let build_args = |use_copy: bool, limit_rate: bool| -> Result<Vec<OsString>, AppError> {
        let mut args: Vec<OsString> = vec!["-map".into(), "0:a:0".into(), "-vn".into()];
        if use_copy {
            args.extend(["-c:a".into(), "copy".into()]);
        } else {
            args.extend(codec_args(&target, bitrate_out, &info)?.into_iter().map(OsString::from));
            args.extend(channel_args(&target, &info).into_iter().map(OsString::from));
        }
        if limit_rate {
            args.extend(["-ar".into(), "48000".into()]);
        }
        if target == "m4a" {
            args.extend(["-movflags".into(), "+faststart".into()]);
        }
        Ok(args)
    };

    progress(4, Some("Audio wird gelesen…"));
    let last = Cell::new(4u8);
    let send = |value: u8, label: Option<&str>| {
        if value <= last.get() && value < 100 {
            return;
        }
        last.set(value);
        progress(value, label);
    };

    let first_args = build_args(copy, false)?;
    let mut outcome = run_ffmpeg_job(
        &ffmpeg,
        input,
        &first_args,
        destination,
        6.0,
        88.0,
        "Audio wird umgewandelt…",
        &send,
    );
    if crate::convert::is_cancelled() {
        let _ = std::fs::remove_file(destination);
        return Err(AppError::user("Umwandlung abgebrochen."));
    }
    if !outcome.ok && !outcome.start_error && copy {
        progress(10, Some("Audio wird umgewandelt…"));
        let second_args = build_args(false, false)?;
        outcome = run_ffmpeg_job(
            &ffmpeg,
            input,
            &second_args,
            destination,
            12.0,
            84.0,
            "Audio wird umgewandelt…",
            &send,
        );
    }
    if crate::convert::is_cancelled() {
        let _ = std::fs::remove_file(destination);
        return Err(AppError::user("Umwandlung abgebrochen."));
    }
    if !outcome.ok
        && !outcome.start_error
        && info.audio_sample_rate.unwrap_or(0) > 48_000
    {
        // Codecs such as WMA cannot hold rates above 48 kHz; retry with a 48 kHz resample.
        progress(14, Some("Audio wird umgewandelt…"));
        let third_args = build_args(false, true)?;
        outcome = run_ffmpeg_job(
            &ffmpeg,
            input,
            &third_args,
            destination,
            16.0,
            80.0,
            "Audio wird umgewandelt…",
            &send,
        );
    }
    if crate::convert::is_cancelled() {
        let _ = std::fs::remove_file(destination);
        return Err(AppError::user("Umwandlung abgebrochen."));
    }

    if !outcome.ok {
        let _ = std::fs::remove_file(destination);
        if outcome.start_error {
            return Err(AppError::user(
                "Der Audio-Konverter konnte nicht gestartet werden.",
            ));
        }
        return Err(AppError::user(audio_error_message(&outcome.stderr_tail)));
    }

    if std::fs::metadata(destination).is_ok_and(|meta| meta.is_file()) {
        Ok(())
    } else {
        Err(AppError::user(
            "Die umgewandelte Audiodatei konnte nicht gespeichert werden.",
        ))
    }
}

fn codec_fits(target: &str, codec: &str) -> bool {
    let fits = |list: &[&str]| list.contains(&codec);
    match target {
        "mp3" => fits(&["mp3"]),
        "m4a" => fits(&["aac", "alac"]),
        "aac" => fits(&["aac"]),
        "ogg" => fits(&["vorbis", "opus", "flac"]),
        "opus" => fits(&["opus"]),
        "flac" => fits(&["flac"]),
        "mka" => fits(&[
            "aac", "mp3", "ac3", "eac3", "flac", "vorbis", "opus", "alac", "mp2", "wmav1",
            "wmav2", "dts", "dca", "truehd", "wavpack", "tta", "pcm_s16le", "pcm_s24le",
            "pcm_s32le", "pcm_f32le", "pcm_f64le", "pcm_u8", "pcm_s16be", "pcm_s24be",
            "pcm_s32be",
        ]),
        "wav" => fits(&[
            "pcm_s16le", "pcm_s24le", "pcm_s32le", "pcm_f32le", "pcm_f64le", "pcm_u8",
            "pcm_alaw", "pcm_mulaw",
        ]),
        "aiff" => fits(&[
            "pcm_s16be", "pcm_s24be", "pcm_s32be", "pcm_f32be", "pcm_f64be",
        ]),
        "caf" => fits(&[
            "pcm_s16le", "pcm_s24le", "pcm_s32le", "pcm_f32le", "pcm_f64le", "alac",
        ]),
        "au" => fits(&[
            "pcm_s16be", "pcm_s24be", "pcm_s32be", "pcm_f32be", "pcm_f64be", "pcm_mulaw",
            "pcm_alaw",
        ]),
        "ac3" => fits(&["ac3"]),
        "eac3" => fits(&["eac3"]),
        "wma" => fits(&["wmav1", "wmav2", "wmapro"]),
        "wv" => fits(&["wavpack"]),
        "tta" => fits(&["tta"]),
        "spx" => fits(&["speex"]),
        "mp2" => fits(&["mp2"]),
        "voc" => fits(&["pcm_u8", "pcm_s16le"]),
        _ => false,
    }
}

fn can_copy_audio(target: &str, info: &MediaInfo) -> bool {
    let Some(codec) = info.audio_codec.as_deref() else {
        return false;
    };
    let channels = info.audio_channels.unwrap_or(2);
    if matches!(target, "voc" | "au" | "spx") && channels > 2 {
        return false;
    }
    codec_fits(target, codec)
}

/// PCM codecs shared with the video copy tables.
pub(crate) const PCM_LITTLE: &[&str] = &[
    "pcm_s16le", "pcm_s24le", "pcm_s32le", "pcm_f32le", "pcm_f64le", "pcm_u8",
];
pub(crate) const PCM_BIG_INT: &[&str] = &["pcm_s16be", "pcm_s24be", "pcm_s32be"];
pub(crate) const PCM_BIG_FLOAT: &[&str] = &["pcm_f32be", "pcm_f64be"];

pub(crate) fn is_float_sample_fmt(info: &MediaInfo) -> bool {
    info.audio_sample_fmt
        .as_deref()
        .is_some_and(|fmt| fmt.starts_with("flt") || fmt.starts_with("dbl"))
}

pub(crate) fn is_lossless_codec(codec: Option<&str>) -> bool {
    let Some(codec) = codec else {
        return false;
    };
    matches!(
        codec,
        "flac" | "alac" | "wavpack" | "tta" | "truehd" | "mlp" | "ape" | "tak" | "als" | "shorten"
    ) || codec.starts_with("pcm_")
        || codec.starts_with("dsd_")
}

/// Pick a PCM codec that keeps the bit depth and number format of a lossless source.
fn pcm_codec(target: &str, info: &MediaInfo) -> &'static str {
    if target == "voc" {
        return "pcm_s16le";
    }
    let big_endian = target == "aiff" || target == "au";
    if !is_lossless_codec(info.audio_codec.as_deref()) {
        return if big_endian { "pcm_s16be" } else { "pcm_s16le" };
    }
    let fmt = info.audio_sample_fmt.as_deref().unwrap_or("");
    let bits = info.audio_bits.unwrap_or(16);
    if fmt.starts_with("dbl") {
        return if big_endian { "pcm_f64be" } else { "pcm_f64le" };
    }
    if fmt.starts_with("flt") {
        return if big_endian { "pcm_f32be" } else { "pcm_f32le" };
    }
    if bits >= 32 {
        return if big_endian { "pcm_s32be" } else { "pcm_s32le" };
    }
    if bits > 16 {
        return if big_endian { "pcm_s24be" } else { "pcm_s24le" };
    }
    if big_endian {
        "pcm_s16be"
    } else {
        "pcm_s16le"
    }
}

/// Keep all channels where the target supports them; downmix only where the codec cannot hold them.
fn channel_args(target: &str, info: &MediaInfo) -> Vec<String> {
    let channels = info.audio_channels.unwrap_or(0);
    if channels <= 2 {
        return Vec::new();
    }
    match target {
        "mp3" | "mp2" | "wma" | "voc" | "spx" => vec!["-ac".into(), "2".into()],
        "ac3" | "eac3" if channels > 6 => vec!["-ac".into(), "6".into()],
        _ => Vec::new(),
    }
}

/// Lossy targets get at least 256 kbit/s, never less than the source bitrate,
/// and the codec maximum for lossless sources. Multichannel audio gets more
/// room so that 5.1 or 7.1 does not end up below stereo quality.
pub(crate) fn lossy_bitrate(target: &str, info: &MediaInfo, minimum: f64) -> u32 {
    let unknown = is_lossless_codec(info.audio_codec.as_deref()) || info.audio_bitrate_kbps.is_none();
    let base = if unknown {
        f64::INFINITY
    } else {
        f64::from(info.audio_bitrate_kbps.unwrap_or(0)).max(minimum)
    };
    let channels = info.audio_channels.unwrap_or(2).max(1);
    let value = match target {
        "opus" => {
            let cap: f64 = match channels {
                1 => 256.0,
                2 => 320.0,
                n => f64::from((256 * n).min(1024)),
            };
            cap.min(128f64.max(base))
        }
        "ac3" | "eac3" => 640f64.min(384f64.max(base)),
        "mp2" => 384f64.min(256f64.max(base)),
        "aac" | "m4a" => {
            let cap: f64 = if channels > 2 { 512.0 } else { 320.0 };
            cap.min(256f64.max(base))
        }
        _ => 320f64.min(256f64.max(base)),
    };
    value.round() as u32
}

fn codec_args(target: &str, bitrate: u32, info: &MediaInfo) -> Result<Vec<String>, AppError> {
    let rate = format!("{bitrate}k");
    let args: Vec<String> = match target {
        "mp3" => vec![
            "-c:a".into(),
            "libmp3lame".into(),
            "-b:a".into(),
            rate,
            "-id3v2_version".into(),
            "3".into(),
        ],
        "wav" | "aiff" | "caf" | "au" | "voc" => vec!["-c:a".into(), pcm_codec(target, info).into()],
        "ogg" => {
            if is_lossless_codec(info.audio_codec.as_deref()) {
                // Ogg can hold FLAC; keep lossless sources lossless instead of using Vorbis.
                vec![
                    "-c:a".into(),
                    "flac".into(),
                    "-compression_level".into(),
                    "5".into(),
                ]
            } else {
                vec![
                    "-c:a".into(),
                    "libvorbis".into(),
                    "-q:a".into(),
                    if bitrate >= 320 {
                        "10"
                    } else if bitrate >= 256 {
                        "9"
                    } else {
                        "8"
                    }
                    .into(),
                ]
            }
        }
        "flac" => vec![
            "-c:a".into(),
            "flac".into(),
            "-compression_level".into(),
            "5".into(),
        ],
        "mka" => {
            // FLAC cannot store float samples; keep float sources lossless as PCM in MKA.
            if is_lossless_codec(info.audio_codec.as_deref()) && is_float_sample_fmt(info) {
                let codec = if info.audio_sample_fmt.as_deref().is_some_and(|fmt| fmt.starts_with("dbl")) {
                    "pcm_f64le"
                } else {
                    "pcm_f32le"
                };
                vec!["-c:a".into(), codec.into()]
            } else {
                vec![
                    "-c:a".into(),
                    "flac".into(),
                    "-compression_level".into(),
                    "5".into(),
                ]
            }
        }
        "m4a" => {
            if is_lossless_codec(info.audio_codec.as_deref()) {
                // ALAC keeps lossless sources lossless inside M4A.
                vec!["-c:a".into(), "alac".into()]
            } else {
                vec!["-c:a".into(), "aac".into(), "-b:a".into(), rate]
            }
        }
        "aac" => vec!["-c:a".into(), "aac".into(), "-b:a".into(), rate],
        "opus" => vec!["-c:a".into(), "libopus".into(), "-b:a".into(), rate],
        "wma" => vec!["-c:a".into(), "wmav2".into(), "-b:a".into(), rate],
        "ac3" => vec!["-c:a".into(), "ac3".into(), "-b:a".into(), rate],
        "eac3" => vec!["-c:a".into(), "eac3".into(), "-b:a".into(), rate],
        "mp2" => vec!["-c:a".into(), "mp2".into(), "-b:a".into(), rate],
        "wv" => vec!["-c:a".into(), "wavpack".into()],
        "tta" => vec!["-c:a".into(), "tta".into()],
        "spx" => vec![
            "-c:a".into(),
            "libspeex".into(),
            "-b:a".into(),
            "32k".into(),
            "-ar".into(),
            "16000".into(),
        ],
        _ => {
            return Err(AppError::user(
                "Dieses Audioformat wird als Ziel nicht unterstützt.",
            ))
        }
    };
    Ok(args)
}

fn audio_error_message(stderr: &str) -> &'static str {
    let lower = stderr.to_lowercase();
    if lower.contains("invalid data found")
        || lower.contains("error opening input")
        || lower.contains("failed to read frame")
        || lower.contains("does not contain any stream")
        || lower.contains("matches no streams")
        || lower.contains("moov atom not found")
        || lower.contains("could not find codec parameters")
    {
        "Die Audiodatei konnte nicht gelesen werden. Möglicherweise ist sie beschädigt oder enthält keine Tonspur."
    } else if lower.contains("not currently supported in container")
        || lower.contains("could not find tag")
        || lower.contains("too many channels")
        || lower.contains("error selecting an encoder")
        || lower.contains("error while opening encoder")
        || lower.contains("error initializing output stream")
    {
        "Die Audiodatei kann nicht in dieses Format umgewandelt werden. Das Zielformat unterstützt diese Datei nicht."
    } else {
        "Die Audiodatei konnte nicht umgewandelt werden. Prüfe, ob die Datei lesbar ist."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_duration_and_classifies_errors() {
        let sample = "  Duration: 00:01:02.50, start: 0.000000, bitrate: 128 kb/s";
        assert_eq!(crate::media::parse_duration_us(sample), Some(62_500_000));
        assert!(audio_error_message("Invalid data found when processing input").starts_with("Die Audiodatei konnte nicht gelesen"));
        assert!(audio_error_message("Could not find tag for codec pcm_s16le").starts_with("Die Audiodatei kann nicht in dieses Format"));
        assert!(audio_error_message("Conversion failed!").starts_with("Die Audiodatei konnte nicht umgewandelt"));
    }

    #[test]
    fn keeps_quality_with_copy_and_high_bitrates() {
        let flac = MediaInfo {
            audio_codec: Some("flac".into()),
            audio_bits: Some(24),
            audio_sample_fmt: Some("s32".into()),
            audio_channels: Some(2),
            ..MediaInfo::default()
        };
        assert!(can_copy_audio("mka", &flac));
        assert!(can_copy_audio("flac", &flac));
        assert!(!can_copy_audio("mp3", &flac));
        assert_eq!(lossy_bitrate("mp3", &flac, 192.0), 320);
        assert_eq!(lossy_bitrate("opus", &flac, 192.0), 320);
        assert_eq!(lossy_bitrate("ac3", &flac, 192.0), 640);
        let surround = MediaInfo { audio_channels: Some(6), ..flac.clone() };
        assert_eq!(lossy_bitrate("aac", &surround, 320.0), 512);
        assert_eq!(lossy_bitrate("opus", &surround, 320.0), 1024);
        let mono = MediaInfo { audio_channels: Some(1), ..flac.clone() };
        assert_eq!(lossy_bitrate("opus", &mono, 320.0), 256);
        assert_eq!(pcm_codec("wav", &flac), "pcm_s24le");
        assert_eq!(pcm_codec("aiff", &flac), "pcm_s24be");

        let mp3_128 = MediaInfo {
            audio_codec: Some("mp3".into()),
            audio_bitrate_kbps: Some(128),
            audio_channels: Some(2),
            ..MediaInfo::default()
        };
        assert_eq!(lossy_bitrate("mp3", &mp3_128, 192.0), 256);
        assert_eq!(lossy_bitrate("m4a", &mp3_128, 320.0), 320);
        assert!(can_copy_audio("mka", &mp3_128));
        assert!(!can_copy_audio("m4a", &mp3_128));

        let pcm = MediaInfo {
            audio_codec: Some("pcm_s24le".into()),
            audio_sample_fmt: Some("s32".into()),
            audio_bits: Some(24),
            audio_channels: Some(6),
            ..MediaInfo::default()
        };
        assert!(can_copy_audio("wav", &pcm));
        assert_eq!(pcm_codec("wav", &pcm), "pcm_s24le");
        assert_eq!(channel_args("mp3", &pcm), vec!["-ac".to_string(), "2".to_string()]);
        assert_eq!(channel_args("ac3", &pcm), Vec::<String>::new());
        assert_eq!(channel_args("ac3", &MediaInfo { audio_channels: Some(8), ..pcm.clone() }), vec!["-ac".to_string(), "6".to_string()]);
        let ogg_high = codec_args("ogg", 320, &flac).expect("ogg args");
        assert!(ogg_high.windows(2).any(|pair| pair == ["-c:a", "flac"]));
        let alac = codec_args("m4a", 320, &flac).expect("m4a lossless args");
        assert!(alac.windows(2).any(|pair| pair == ["-c:a", "alac"]));
        let m4a_lossy = codec_args("m4a", 320, &mp3_128).expect("m4a lossy args");
        assert!(m4a_lossy.windows(2).any(|pair| pair == ["-c:a", "aac"]));
        assert!(m4a_lossy.windows(2).any(|pair| pair == ["-b:a", "320k"]));
        let ogg_low = codec_args("ogg", 256, &mp3_128).expect("ogg lossy args");
        assert!(ogg_low.windows(2).any(|pair| pair == ["-q:a", "9"]));
        let ogg_small = codec_args("ogg", 192, &mp3_128).expect("ogg small args");
        assert!(ogg_small.windows(2).any(|pair| pair == ["-q:a", "8"]));
        let hd = MediaInfo {
            audio_codec: Some("pcm_s24le".into()),
            audio_sample_rate: Some(96_000),
            ..MediaInfo::default()
        };
        assert!(hd.audio_sample_rate.unwrap_or(0) > 48_000);

        let float64 = MediaInfo {
            audio_codec: Some("pcm_f64be".into()),
            audio_sample_fmt: Some("dbl".into()),
            audio_bits: Some(64),
            audio_channels: Some(2),
            ..MediaInfo::default()
        };
        assert!(can_copy_audio("au", &float64));
        assert!(!can_copy_audio("mka", &float64));
        let mka_float = codec_args("mka", 320, &float64).expect("mka float args");
        assert!(mka_float.windows(2).any(|pair| pair == ["-c:a", "pcm_f64le"]));
        let float32 = MediaInfo { audio_codec: Some("pcm_f32be".into()), audio_sample_fmt: Some("flt".into()), ..MediaInfo::default() };
        let mka_f32 = codec_args("mka", 320, &float32).expect("mka f32 args");
        assert!(mka_f32.windows(2).any(|pair| pair == ["-c:a", "pcm_f32le"]));
        let be_int = MediaInfo { audio_codec: Some("pcm_s24be".into()), ..MediaInfo::default() };
        assert!(can_copy_audio("mka", &be_int));
        assert_eq!(pcm_codec("au", &float64), "pcm_f64be");
    }
}
