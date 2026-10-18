//! Running ffmpeg with live progress and cancellation.

use std::collections::HashMap;
use std::ffi::OsString;
use std::process::Stdio;
use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio_util::sync::CancellationToken;

use crate::tools;

/// The error string a cancelled job resolves with. The frontend matches on
/// it to show "Canceled" instead of an error.
pub const CANCELED: &str = "canceled";

#[derive(Default)]
pub struct Jobs(Mutex<HashMap<String, CancellationToken>>);

impl Jobs {
    pub fn register(&self, id: &str) -> CancellationToken {
        let token = CancellationToken::new();
        self.0.lock().unwrap().insert(id.to_string(), token.clone());
        token
    }

    pub fn finish(&self, id: &str) {
        self.0.lock().unwrap().remove(id);
    }
}

#[tauri::command]
pub fn cancel_job(id: String, jobs: State<'_, Jobs>) -> bool {
    match jobs.0.lock().unwrap().get(&id) {
        Some(token) => {
            token.cancel();
            true
        }
        None => false,
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgressEvent<'a> {
    id: &'a str,
    /// 0..=1 across the whole job, not just this ffmpeg run.
    progress: f64,
    label: &'a str,
}

/// One ffmpeg invocation within a job. A WhatsApp split is several of these
/// (two passes per part), so each maps its own 0..1 onto the slice
/// `offset..offset+weight` of the job's overall progress bar.
pub struct Stage<'a> {
    pub app: &'a AppHandle,
    pub id: &'a str,
    pub token: &'a CancellationToken,
    /// Seconds of media this run will produce; 0 when it isn't time-based.
    pub duration: f64,
    pub offset: f64,
    pub weight: f64,
    pub label: &'a str,
}

impl Stage<'_> {
    pub fn report(&self, fraction: f64) {
        let progress = self.offset + fraction.clamp(0.0, 1.0) * self.weight;
        let _ = self.app.emit("job-progress", ProgressEvent { id: self.id, progress, label: self.label });
    }
}

pub async fn ffmpeg(stage: &Stage<'_>, args: Vec<OsString>) -> Result<(), String> {
    ffmpeg_inner(stage, args, "error").await.map(|_| ())
}

/// Like [`ffmpeg`] but at `info` level, returning stderr: analysis filters
/// (loudnorm, silencedetect) report their results there, not on stdout.
pub async fn ffmpeg_capture(stage: &Stage<'_>, args: Vec<OsString>) -> Result<String, String> {
    ffmpeg_inner(stage, args, "info").await
}

async fn ffmpeg_inner(stage: &Stage<'_>, args: Vec<OsString>, loglevel: &str) -> Result<String, String> {
    stage.report(0.0);
    let mut child = tools::command("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-y", "-loglevel", loglevel, "-progress", "pipe:1", "-nostats"])
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start ffmpeg: {e}"))?;

    // stderr must be drained concurrently: if its pipe fills up, ffmpeg
    // blocks writing to it and stdout (our progress) stops with it.
    let stderr = child.stderr.take().expect("piped");
    let errors = tokio::spawn(async move {
        let mut s = String::new();
        let _ = BufReader::new(stderr).read_to_string(&mut s).await;
        s
    });

    let mut lines = BufReader::new(child.stdout.take().expect("piped")).lines();
    let read_progress = async {
        while let Ok(Some(line)) = lines.next_line().await {
            // Despite the name, out_time_ms is also microseconds; out_time_us
            // is the unambiguous one. "N/A" before the first frame.
            if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok())
                && stage.duration > 0.0
            {
                stage.report(us / 1_000_000.0 / stage.duration);
            }
        }
    };

    tokio::select! {
        _ = stage.token.cancelled() => {
            let _ = child.kill().await;
            return Err(CANCELED.into());
        }
        _ = read_progress => {}
    }

    let status = child.wait().await.map_err(|e| e.to_string())?;
    if stage.token.is_cancelled() {
        return Err(CANCELED.into());
    }
    let stderr = errors.await.unwrap_or_default();
    if !status.success() {
        let tail: Vec<&str> = stderr.lines().filter(|l| !l.trim().is_empty()).rev().take(3).collect();
        let msg = tail.into_iter().rev().collect::<Vec<_>>().join(" · ");
        return Err(if msg.is_empty() { format!("ffmpeg exited with {status}") } else { msg });
    }
    stage.report(1.0);
    Ok(stderr)
}

/// `OsString` args from mixed string-ish pieces.
#[macro_export]
macro_rules! args {
    ($($a:expr),* $(,)?) => { vec![$(std::ffi::OsString::from($a)),*] };
}
