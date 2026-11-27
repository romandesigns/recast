//! Running ffmpeg with live progress and cancellation.

use std::collections::HashMap;
use std::ffi::OsString;
use std::process::Stdio;
use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tokio::io::{AsyncBufReadExt, BufReader};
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
    ffmpeg_inner(stage, args, "error", false).await.map(|_| ())
}

/// Like [`ffmpeg`] but at `info` level, returning stderr: analysis filters
/// (loudnorm, silencedetect) report their results there, not on stdout.
pub async fn ffmpeg_capture(stage: &Stage<'_>, args: Vec<OsString>) -> Result<String, String> {
    ffmpeg_inner(stage, args, "info", false).await
}

/// Like [`ffmpeg`], for graphs whose output only appears at the very end
/// (a `palettegen` pass writes one image after the last frame). ffmpeg
/// prints no `-progress` report until every output has started, so the
/// graph must carry a `showinfo` filter and progress is read from its
/// per-frame `pts_time:` lines on stderr instead.
pub async fn ffmpeg_showinfo(stage: &Stage<'_>, args: Vec<OsString>) -> Result<(), String> {
    ffmpeg_inner(stage, args, "info", true).await.map(|_| ())
}

/// What one line of ffmpeg output says about progress.
#[derive(Debug, PartialEq)]
pub enum Progress {
    /// Seconds of output produced so far.
    At(f64),
    /// `progress=end`: the run has finished writing.
    End,
}

/// `-progress pipe:1` key=value lines. Despite the name, `out_time_ms` is
/// also microseconds; `out_time_us` is the unambiguous one. Its value is
/// "N/A" before the first frame, and briefly negative with some inputs.
pub fn parse_progress(line: &str) -> Option<Progress> {
    let line = line.trim();
    if line == "progress=end" {
        return Some(Progress::End);
    }
    let us: f64 = line.strip_prefix("out_time_us=")?.parse().ok()?;
    (us >= 0.0).then(|| Progress::At(us / 1_000_000.0))
}

/// showinfo's per-frame log line: `[Parsed_showinfo_3 @ 0x..] n: 12 pts: 12
/// pts_time:0.8 duration: ...`. Only `n:` lines are frames; showinfo also
/// logs its config ("config in time_base: ...") on the same prefix.
pub fn parse_showinfo(line: &str) -> Option<f64> {
    if !line.contains("Parsed_showinfo") || !line.contains(" n:") {
        return None;
    }
    let rest = &line[line.find("pts_time:")? + "pts_time:".len()..];
    let t: f64 = rest.split_whitespace().next()?.parse().ok()?;
    t.is_finite().then_some(t.max(0.0))
}

async fn ffmpeg_inner(stage: &Stage<'_>, args: Vec<OsString>, loglevel: &str, showinfo: bool) -> Result<String, String> {
    stage.report(0.0);
    let mut child = tools::command("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-y", "-loglevel", loglevel, "-progress", "pipe:1", "-nostats"])
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start ffmpeg: {e}"))?;

    let report = |seconds: f64| {
        if stage.duration > 0.0 {
            stage.report(seconds / stage.duration);
        }
    };

    let mut out_lines = BufReader::new(child.stdout.take().expect("piped")).lines();
    let read_progress = async {
        while let Ok(Some(line)) = out_lines.next_line().await {
            if let Some(Progress::At(t)) = parse_progress(&line) {
                report(t);
            }
        }
    };
    // stderr must be drained concurrently: if its pipe fills up, ffmpeg
    // blocks writing to it and stdout (our progress) stops with it.
    let mut err_lines = BufReader::new(child.stderr.take().expect("piped")).lines();
    let read_errors = async {
        let mut kept = String::new();
        while let Ok(Some(line)) = err_lines.next_line().await {
            if showinfo && let Some(t) = parse_showinfo(&line) {
                report(t); // one per frame: not worth keeping
                continue;
            }
            kept.push_str(&line);
            kept.push('\n');
        }
        kept
    };

    let stderr = tokio::select! {
        _ = stage.token.cancelled() => {
            let _ = child.kill().await;
            return Err(CANCELED.into());
        }
        (_, kept) = async { tokio::join!(read_progress, read_errors) } => kept,
    };

    let status = child.wait().await.map_err(|e| e.to_string())?;
    if stage.token.is_cancelled() {
        return Err(CANCELED.into());
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_lines() {
        assert_eq!(parse_progress("out_time_us=2500000"), Some(Progress::At(2.5)));
        assert_eq!(parse_progress("out_time_us=N/A"), None);
        assert_eq!(parse_progress("out_time_us=-23220"), None);
        assert_eq!(parse_progress("progress=end\r"), Some(Progress::End));
        assert_eq!(parse_progress("progress=continue"), None);
        // out_time_ms is microseconds too, but out_time_us is the one used.
        assert_eq!(parse_progress("out_time_ms=2500000"), None);
        assert_eq!(parse_progress("frame=12"), None);
    }

    #[test]
    fn showinfo_lines() {
        let frame = "[Parsed_showinfo_2 @ 0000027f5be8fe00] n:  14 pts:     14 pts_time:0.933333 duration:      1 \
                     duration_time:0.0666667 fmt:yuv420p cl:left sar:1/1 s:1280x720 i:P iskey:0 type:B";
        assert!((parse_showinfo(frame).unwrap() - 0.933333).abs() < 1e-9);
        let config = "[Parsed_showinfo_2 @ 0000027f5be8fe00] config in time_base: 1/15, frame_rate: 15/1";
        assert_eq!(parse_showinfo(config), None);
        assert_eq!(parse_showinfo("[gif @ 000001] some warning pts_time:3"), None);
        let nopts = "[Parsed_showinfo_2 @ 0] n:   0 pts: NOPTS pts_time:NOPTS duration: 1";
        assert_eq!(parse_showinfo(nopts), None);
    }
}
