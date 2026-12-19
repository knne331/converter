//! The embedded FFmpeg binary: extracted on first use and started without a console window.

use crate::error::AppError;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

const FFMPEG_BYTES: &[u8] = include_bytes!("../../node_modules/ffmpeg-static/ffmpeg.exe");

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Path to the FFmpeg binary extracted from the embedded copy on first use.
pub fn ffmpeg_path() -> Result<PathBuf, AppError> {
    static CACHE: Mutex<Option<PathBuf>> = Mutex::new(None);
    let mut guard = CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(path) = guard.as_ref() {
        if path.is_file() {
            return Ok(path.clone());
        }
    }

    let dir = crate::convert::temp_root().join("bin");
    std::fs::create_dir_all(&dir).map_err(|error| AppError::other(error.to_string()))?;
    let path = dir.join("ffmpeg.exe");
    let needs_write = match std::fs::metadata(&path) {
        Ok(meta) => meta.len() != FFMPEG_BYTES.len() as u64,
        Err(_) => true,
    };
    if needs_write {
        std::fs::write(&path, FFMPEG_BYTES).map_err(|error| AppError::other(error.to_string()))?;
    }
    *guard = Some(path.clone());
    Ok(path)
}

/// Build a command for FFmpeg that opens no console window on Windows.
pub fn hidden_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}
