//! Shared FFmpeg probing and job runner for audio and video conversions.

use crate::ffmpeg::hidden_command;
use regex::Regex;
use std::collections::HashSet;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

static ACTIVE_PIDS: LazyLock<Mutex<HashSet<u32>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static DURATION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"Duration:\s*(\d+):(\d+):(\d+(?:\.\d+)?)").expect("valid duration regex")
});
static STREAM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"Stream #\d+:\d+[^:]*: (Video|Audio): (.+)$").expect("valid stream regex")
});
static BITRATE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+)\s*kb/s").expect("valid bitrate regex"));
static RATE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d+\s*Hz$").expect("valid rate regex"));
static SAMPLE_FMT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(u8p?|s16p?|s32p?|fltp?|dblp?)(?:\s*\((\d+)\s*bit\))?$")
        .expect("valid sample format regex")
});
static SURROUND_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+)\.(\d+)$").expect("valid surround regex"));
static MANY_CHANNELS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+)\s+channels?$").expect("valid channels regex"));
static COMPACT_CHANNELS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+)ch$").expect("valid compact channels regex"));
static PCM_BITS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^pcm_[a-z](\d+)").expect("valid pcm regex"));

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaInfo {
    pub video_codec: Option<String>,
    pub video_pix_fmt: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<u32>,
    pub audio_sample_rate: Option<u32>,
    pub audio_sample_fmt: Option<String>,
    pub audio_bits: Option<u32>,
    pub audio_bitrate_kbps: Option<u32>,
}

struct PidGuard(u32);

impl Drop for PidGuard {
    fn drop(&mut self) {
        ACTIVE_PIDS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.0);
    }
}

/// Stop all running FFmpeg jobs, called when the app exits.
pub fn cancel_jobs() {
    let pids: Vec<u32> = {
        let mut set = ACTIVE_PIDS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        set.drain().collect()
    };
    for pid in pids {
        #[cfg(windows)]
        {
            let _ = hidden_command(Path::new("taskkill"))
                .args(["/F", "/PID", &pid.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        #[cfg(not(windows))]
        {
            let _ = pid;
        }
    }
}

fn parse_channel_count(layout: &str) -> Option<u32> {
    let raw = layout.trim().to_lowercase();
    let first_raw = raw.split_whitespace().next().unwrap_or("").to_string();
    let first = first_raw.split('(').next().unwrap_or("").to_string();
    match first.as_str() {
        "mono" => return Some(1),
        "stereo" | "downmix" => return Some(2),
        "quad" => return Some(4),
        _ => {}
    }
    if let Some(caps) = SURROUND_RE.captures(&first) {
        let left: u32 = caps[1].parse().ok()?;
        let right: u32 = caps[2].parse().ok()?;
        return Some(left + right);
    }
    if let Some(caps) = MANY_CHANNELS_RE.captures(&raw) {
        return caps[1].parse().ok();
    }
    if let Some(caps) = COMPACT_CHANNELS_RE.captures(&first) {
        return caps[1].parse().ok();
    }
    None
}

/// Read codec, pixel format, sample format and bitrate from FFmpeg's input description.
pub fn parse_media_info(stderr: &str) -> MediaInfo {
    let mut info = MediaInfo::default();
    for line in stderr.lines() {
        let Some(captures) = STREAM_RE.captures(line) else {
            continue;
        };
        let kind = &captures[1];
        let rest = captures[2].trim_end();
        let parts: Vec<&str> = rest.split(", ").map(str::trim).collect();
        let codec = parts
            .first()
            .unwrap_or(&"")
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_lowercase();

        if kind == "Video" {
            if info.video_codec.is_some() || rest.contains("(attached pic)") {
                continue;
            }
            let pix = parts
                .get(1)
                .unwrap_or(&"")
                .split(|c: char| c == '(' || c.is_whitespace())
                .next()
                .unwrap_or("")
                .to_lowercase();
            if !pix.is_empty() {
                info.video_pix_fmt = Some(pix);
            }
            info.video_codec = Some(codec);
            continue;
        }

        if info.audio_codec.is_some() {
            continue;
        }
        info.audio_codec = Some(codec.clone());
        if let Some(captures) = BITRATE_RE.captures(rest) {
            info.audio_bitrate_kbps = captures[1].parse().ok();
        }
        if let Some(rate_index) = parts.iter().position(|part| RATE_RE.is_match(part.trim())) {
            if let Some(rate) = parts[rate_index].split_whitespace().next() {
                info.audio_sample_rate = rate.parse().ok();
            }
            if let Some(layout) = parts.get(rate_index + 1) {
                info.audio_channels = parse_channel_count(layout);
            }
        }
        for part in parts.iter().skip(1) {
            if let Some(captures) = SAMPLE_FMT_RE.captures(part) {
                info.audio_sample_fmt = Some(captures[1].to_string());
                if let Some(bits) = captures.get(2) {
                    info.audio_bits = bits.as_str().parse().ok();
                }
            }
        }
        if info.audio_bits.is_none() {
            if let Some(captures) = PCM_BITS_RE.captures(&codec) {
                info.audio_bits = captures[1].parse().ok();
            } else if let Some(fmt) = info.audio_sample_fmt.as_deref() {
                if fmt.starts_with("flt") || fmt.starts_with("dbl") || fmt.starts_with("s32") {
                    info.audio_bits = Some(32);
                } else if fmt.starts_with("s16") {
                    info.audio_bits = Some(16);
                } else if fmt.starts_with("u8") {
                    info.audio_bits = Some(8);
                }
            }
        }
    }
    info
}

/// Ask FFmpeg for the stream properties of an input file. Never fails; returns defaults.
pub fn probe_media(input: &Path) -> MediaInfo {
    let Ok(ffmpeg) = crate::ffmpeg::ffmpeg_path() else {
        return MediaInfo::default();
    };
    let output = hidden_command(&ffmpeg)
        .args(["-hide_banner", "-nostdin", "-i"])
        .arg(input)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output();
    match output {
        Ok(result) => parse_media_info(&String::from_utf8_lossy(&result.stderr)),
        Err(_) => MediaInfo::default(),
    }
}

pub fn parse_duration_us(text: &str) -> Option<u64> {
    let captures = DURATION_RE.captures(text)?;
    let hours: f64 = captures.get(1)?.as_str().parse().ok()?;
    let minutes: f64 = captures.get(2)?.as_str().parse().ok()?;
    let seconds: f64 = captures.get(3)?.as_str().parse().ok()?;
    let total = hours * 3600.0 + minutes * 60.0 + seconds;
    if total.is_finite() && total > 0.0 {
        Some((total * 1_000_000.0) as u64)
    } else {
        None
    }
}

fn trim_stderr_tail(tail: &mut String) {
    if tail.len() <= 16_000 {
        return;
    }
    let mut cut = tail.len() - 8_000;
    while cut < tail.len() && !tail.is_char_boundary(cut) {
        cut += 1;
    }
    tail.drain(..cut);
}

struct StderrState {
    tail: String,
    duration_us: u64,
}

#[derive(Debug)]
pub struct JobOutcome {
    pub ok: bool,
    pub stderr_tail: String,
    pub start_error: bool,
}

/// Run FFmpeg with progress on stdout and capture the stderr tail for error messages.
#[allow(clippy::too_many_arguments)]
pub fn run_ffmpeg_job(
    ffmpeg: &Path,
    input: &Path,
    extra_args: &[OsString],
    destination: &Path,
    start_progress: f64,
    span: f64,
    converting_label: &str,
    progress: &dyn Fn(u8, Option<&str>),
) -> JobOutcome {
    if crate::convert::is_cancelled() {
        return JobOutcome {
            ok: false,
            stderr_tail: String::new(),
            start_error: false,
        };
    }
    let mut args: Vec<OsString> = vec![
        "-hide_banner".into(),
        "-nostdin".into(),
        "-y".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
        "-i".into(),
        input.as_os_str().to_os_string(),
    ];
    args.extend(extra_args.iter().cloned());
    args.push(destination.as_os_str().to_os_string());

    let mut child = match hidden_command(ffmpeg)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => {
            return JobOutcome {
                ok: false,
                stderr_tail: String::new(),
                start_error: true,
            };
        }
    };

    let pid = child.id();
    ACTIVE_PIDS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(pid);
    let _pid_guard = PidGuard(pid);
    // A cancel can arrive between the check above and the PID registration.
    if crate::convert::is_cancelled() {
        let _ = child.kill();
        let _ = child.wait();
        return JobOutcome {
            ok: false,
            stderr_tail: String::new(),
            start_error: false,
        };
    }

    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return JobOutcome {
            ok: false,
            stderr_tail: String::new(),
            start_error: true,
        };
    };

    let state = Arc::new(Mutex::new(StderrState {
        tail: String::new(),
        duration_us: 0,
    }));
    let stderr_state = Arc::clone(&state);
    let stderr_thread = thread::spawn(move || {
        let mut reader = BufReader::new(stderr);
        let mut buffer = [0u8; 4096];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    let chunk = String::from_utf8_lossy(&buffer[..count]);
                    let mut state = stderr_state
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    state.tail.push_str(&chunk);
                    if state.duration_us == 0 {
                        if let Some(duration) = parse_duration_us(&state.tail) {
                            state.duration_us = duration;
                        }
                    }
                    trim_stderr_tail(&mut state.tail);
                }
                Err(_) => break,
            }
        }
    });

    let mut last_sent: Option<Instant> = None;
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        let Some(rest) = trimmed
            .strip_prefix("out_time_us=")
            .or_else(|| trimmed.strip_prefix("out_time_ms="))
        else {
            continue;
        };
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        let Ok(micros) = digits.parse::<u64>() else {
            continue;
        };
        let duration_us = state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .duration_us;
        if duration_us == 0 {
            continue;
        }
        let seconds = micros as f64 / 1_000_000.0;
        let ratio = (seconds / (duration_us as f64 / 1_000_000.0)).min(1.0);
        let value = (start_progress + ratio * span).round().clamp(0.0, 100.0) as u8;
        let now = Instant::now();
        if last_sent.is_none_or(|sent| now.duration_since(sent) > Duration::from_millis(180)) {
            last_sent = Some(now);
            progress(value, Some(converting_label));
        }
    }
    drop(reader);

    let status = child.wait();
    let _ = stderr_thread.join();
    drop(_pid_guard);

    let tail = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .tail
        .clone();
    let ok = matches!(&status, Ok(exit) if exit.success());
    if ok {
        progress(100, None);
    }
    JobOutcome {
        ok,
        stderr_tail: tail,
        start_error: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_media_info_from_ffmpeg_output() {
        let sample = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'x.mp4':\n  Duration: 00:00:02.00, start: 0.000000, bitrate: 844 kb/s\n  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709, progressive), 1280x720 [SAR 1:1 DAR 16:9], 30 fps, 30 tbr, 15360 tbn (default)\n  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 44100 Hz, stereo, fltp, 128 kb/s (default)\n  Stream #0:2: Video: mjpeg (Baseline), yuvj420p(pc), 100x100, 90k tbn (attached pic)\n";
        let info = parse_media_info(sample);
        assert_eq!(info.video_codec.as_deref(), Some("h264"));
        assert_eq!(info.video_pix_fmt.as_deref(), Some("yuv420p"));
        assert_eq!(info.audio_codec.as_deref(), Some("aac"));
        assert_eq!(info.audio_channels, Some(2));
        assert_eq!(info.audio_sample_rate, Some(44100));
        assert_eq!(info.audio_sample_fmt.as_deref(), Some("fltp"));
        assert_eq!(info.audio_bits, Some(32));
        assert_eq!(info.audio_bitrate_kbps, Some(128));
        assert_eq!(info.video_codec.as_deref(), Some("h264"));
        let channels = parse_channel_count("5.1(side)");
        assert_eq!(channels, Some(6));
        assert_eq!(parse_channel_count("mono"), Some(1));
        assert_eq!(parse_channel_count("2 channels"), Some(2));
    }
}
