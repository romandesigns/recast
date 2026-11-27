//! Video conversion: a WhatsApp mode (fit a size limit, split if needed)
//! and a general format conversion mode.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use tauri::{AppHandle, State};
use tokio_util::sync::CancellationToken;

use crate::media::{self, MediaInfo};
use crate::plan::{self, Plan, WhatsAppOpts};
use crate::run::{self, Jobs, Stage};
use crate::{args, paths};

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoFormat {
    Mp4H264,
    Mp4H265,
    WebmAv1,
    MkvH264,
    MovH264,
    Mp3,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    High,
    Balanced,
    Small,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertOpts {
    pub format: VideoFormat,
    pub quality: Quality,
    /// Short-side cap; `None` keeps the source resolution.
    pub short_side: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
pub enum VideoSettings {
    Whatsapp(WhatsAppOpts),
    Convert(ConvertOpts),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoJob {
    pub id: String,
    pub input: String,
    pub out_dir: Option<String>,
    pub settings: VideoSettings,
}

/// Previewed in the queue before anything runs, so the split is never a
/// surprise. Takes the already-probed info rather than re-probing on every
/// settings change.
#[tauri::command]
pub fn plan_whatsapp(info: MediaInfo, opts: WhatsAppOpts) -> Result<Plan, String> {
    plan::whatsapp(&info, &opts)
}

#[tauri::command]
pub async fn convert_video(app: AppHandle, jobs: State<'_, Jobs>, job: VideoJob) -> Result<Vec<String>, String> {
    let token = jobs.register(&job.id);
    let result = match &job.settings {
        VideoSettings::Whatsapp(opts) => whatsapp(&app, &token, &job, opts).await,
        VideoSettings::Convert(opts) => convert(&app, &token, &job, opts).await,
    };
    jobs.finish(&job.id);
    result
}

/// Deletes the half-written output if the encode doesn't finish.
struct Partial(Option<PathBuf>);
impl Drop for Partial {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn video_filter(info: &MediaInfo, width: u32, height: u32, fps: Option<f64>) -> Option<String> {
    let mut f = vec![];
    if (width, height) != (info.width, info.height) {
        f.push(format!("scale={width}:{height}:flags=lanczos"));
    }
    if let Some(fps) = fps {
        f.push(format!("fps={fps}"));
    }
    (!f.is_empty()).then(|| f.join(","))
}

async fn whatsapp(app: &AppHandle, token: &CancellationToken, job: &VideoJob, opts: &WhatsAppOpts) -> Result<Vec<String>, String> {
    let input = Path::new(&job.input);
    let info = media::probe(&job.input).await?;
    let plan = plan::whatsapp(&info, opts)?;
    let limit_bytes = (opts.limit_mb * 1_000_000.0) as u64;
    let out = paths::output_path(input, job.out_dir.as_deref(), " (WhatsApp)", "mp4");
    let mut partial = Partial(Some(out.clone()));
    let passlog = std::env::temp_dir().join(format!("recast-{}", job.id));

    let mut input_args = args!["-i", input, "-map", "0:v:0"];
    if let Some(vf) = video_filter(&info, plan.width, plan.height, plan.fps) {
        input_args.extend(args!["-vf", vf]);
    }

    // Two-pass x264: the only way to hit a byte target closely. One-pass
    // ABR either overshoots the limit or wastes a fifth of it.
    let pass1 = Stage { app, id: &job.id, token, duration: info.duration, offset: 0.0, weight: 0.5, label: "Analysing" };
    let mut a = input_args.clone();
    a.extend(x264_args(plan.video_kbps, &passlog, 1));
    a.extend(args!["-an", "-f", "null", "-"]);
    let analysed = run::ffmpeg(&pass1, a).await;
    if let Err(e) = analysed {
        cleanup_passlog(&passlog);
        return Err(e);
    }

    let mut kbps = plan.video_kbps;
    let mut result = Ok(());
    // Verify the size and re-run pass 2 a little lower if it overshot.
    // x264's first-pass stats stay valid for a different target bitrate.
    for _attempt in 0..3 {
        let pass2 = Stage { app, id: &job.id, token, duration: info.duration, offset: 0.5, weight: 0.5, label: "Encoding" };
        let mut a = input_args.clone();
        a.extend(x264_args(kbps, &passlog, 2));
        a.extend(args!["-map", "0:a:0?", "-c:a", "aac", "-b:a", format!("{}k", plan.audio_kbps.max(32)), "-ac", "2"]);
        a.extend(args!["-movflags", "+faststart", &out]);
        result = run::ffmpeg(&pass2, a).await;
        if result.is_err() {
            break;
        }
        let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
        if size <= limit_bytes {
            break;
        }
        kbps = (kbps as f64 * limit_bytes as f64 / size as f64 * 0.95) as u32;
    }
    cleanup_passlog(&passlog);
    result?;

    let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    if size > limit_bytes {
        return Err(format!("came out at {:.1} MB, over the {} MB limit", size as f64 / 1e6, opts.limit_mb));
    }
    partial.0 = None;
    Ok(vec![out.to_string_lossy().into_owned()])
}

/// WhatsApp-safe H.264: High profile, 8-bit 4:2:0. 10-bit or 4:4:4 sources
/// (common from newer phones) otherwise produce files that some phones
/// refuse to play inline.
#[rustfmt::skip]
fn x264_args(kbps: u32, passlog: &Path, pass: u8) -> Vec<OsString> {
    args![
        "-c:v", "libx264", "-preset", "medium", "-profile:v", "high", "-pix_fmt", "yuv420p",
        "-b:v", format!("{kbps}k"),
        "-maxrate", format!("{}k", kbps * 2), "-bufsize", format!("{}k", kbps * 4),
        "-pass", pass.to_string(), "-passlogfile", passlog,
    ]
}

fn cleanup_passlog(passlog: &Path) {
    for ext in ["-0.log", "-0.log.mbtree", "-0.log.temp", "-0.log.mbtree.temp"] {
        let mut p = passlog.as_os_str().to_owned();
        p.push(ext);
        let _ = std::fs::remove_file(PathBuf::from(p));
    }
}

async fn convert(app: &AppHandle, token: &CancellationToken, job: &VideoJob, opts: &ConvertOpts) -> Result<Vec<String>, String> {
    let input = Path::new(&job.input);
    let info = media::probe(&job.input).await?;
    let (ext, codec) = format_args(opts.format, opts.quality);
    let out = paths::output_path(input, job.out_dir.as_deref(), "", ext);
    let mut partial = Partial(Some(out.clone()));

    let mut a = args!["-i", input];
    if matches!(opts.format, VideoFormat::Mp3) {
        if !info.has_audio {
            return Err("this video has no audio track".into());
        }
        a.extend(args!["-map", "0:a:0", "-vn"]);
    } else {
        if info.width == 0 {
            return Err("no video stream".into());
        }
        a.extend(args!["-map", "0:v:0", "-map", "0:a:0?"]);
        let (w, h) = plan::fit_short_side(info.width, info.height, opts.short_side.unwrap_or(0));
        if let Some(vf) = video_filter(&info, w, h, None) {
            a.extend(args!["-vf", vf]);
        }
    }
    a.extend(codec);
    a.push(OsString::from(&out));

    let stage = Stage { app, id: &job.id, token, duration: info.duration, offset: 0.0, weight: 1.0, label: "Converting" };
    run::ffmpeg(&stage, a).await?;
    partial.0 = None;
    Ok(vec![out.to_string_lossy().into_owned()])
}

#[rustfmt::skip]
fn format_args(format: VideoFormat, quality: Quality) -> (&'static str, Vec<OsString>) {
    let pick = |h: u32, b: u32, s: u32| match quality {
        Quality::High => h,
        Quality::Balanced => b,
        Quality::Small => s,
    };
    let h264 = || {
        args![
            "-c:v", "libx264", "-preset", "medium", "-crf", pick(18, 23, 28).to_string(), "-pix_fmt", "yuv420p",
            "-c:a", "aac", "-b:a", "160k",
        ]
    };
    match format {
        VideoFormat::Mp4H264 => {
            let mut a = h264();
            a.extend(args!["-movflags", "+faststart"]);
            ("mp4", a)
        }
        // hvc1 tag: without it Apple devices (QuickTime, iOS Photos) refuse
        // the file even though the stream itself is fine.
        VideoFormat::Mp4H265 => ("mp4", args![
            "-c:v", "libx265", "-preset", "medium", "-crf", pick(20, 26, 30).to_string(), "-pix_fmt", "yuv420p",
            "-tag:v", "hvc1", "-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart",
        ]),
        VideoFormat::WebmAv1 => ("webm", args![
            "-c:v", "libsvtav1", "-preset", "7", "-crf", pick(28, 35, 42).to_string(), "-pix_fmt", "yuv420p",
            "-c:a", "libopus", "-b:a", "128k",
        ]),
        VideoFormat::MkvH264 => ("mkv", h264()),
        VideoFormat::MovH264 => ("mov", h264()),
        VideoFormat::Mp3 => ("mp3", args!["-c:a", "libmp3lame", "-q:a", pick(0, 2, 5).to_string()]),
    }
}
