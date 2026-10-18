//! Locating and spawning ffmpeg / ffprobe.
//!
//! recast does no decoding of its own: every conversion is an ffmpeg
//! invocation, the same way Soundbox shells out to ffmpeg rather than linking
//! a codec library. The binaries are looked up on PATH, or in
//! `RECAST_FFMPEG_DIR` when set. They are deliberately not bundled: the full
//! builds that carry libx264/libx265 are GPL, and a system install is
//! updated independently of this app.

use std::path::PathBuf;
use std::process::Stdio;

use tokio::process::Command;

fn binary(name: &str) -> PathBuf {
    let file = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    if let Some(dir) = std::env::var_os("RECAST_FFMPEG_DIR") {
        let candidate = PathBuf::from(dir).join(&file);
        if candidate.exists() {
            return candidate;
        }
    }
    PathBuf::from(file)
}

/// A command for `name` with no stdin and, on Windows, no console window.
/// Without CREATE_NO_WINDOW every conversion would flash a terminal in a
/// release build, where the app itself has no console to inherit.
pub fn command(name: &str) -> Command {
    command_path(binary(name))
}

/// [`command`] for an exact executable path (the stems Python, the `py`
/// launcher), with the same no-stdin / no-console-window setup.
pub fn command_path(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    cmd
}

/// First line of `ffmpeg -version`, or why it could not be run. ffprobe is
/// checked too because probing fails without it even when ffmpeg is present.
#[tauri::command]
pub async fn tools_status() -> Result<String, String> {
    let mut version = String::new();
    for name in ["ffmpeg", "ffprobe"] {
        let out = command(name)
            .arg("-version")
            .output()
            .await
            .map_err(|e| format!("{name} was not found on PATH ({e}). Install ffmpeg or set RECAST_FFMPEG_DIR."))?;
        if !out.status.success() {
            return Err(format!("{name} -version exited with {}", out.status));
        }
        if name == "ffmpeg" {
            version = String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("ffmpeg").to_string();
        }
    }
    Ok(version)
}
