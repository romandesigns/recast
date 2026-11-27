//! Make a GIF from a section of a video.
//!
//! The user picks a span on a timeline, a speed and a loop mode; this module
//! turns that into ffmpeg runs. Everything about the result (size, frame
//! count, duration, what to warn about) is computed here so the UI only
//! renders it.
//!
//! The filter chain, in order, and why:
//! 1. input `-ss`/`-t`: with `-ss` before `-i` ffmpeg seeks to the keyframe
//!    before the start and decodes up to the exact frame (accurate_seek is
//!    on by default when transcoding), so the cut is frame-accurate *and*
//!    fast on long files. `-t` (a duration) rather than `-to`, because
//!    `-to` as an input option was added late and has differed between
//!    builds; a length is unambiguous.
//! 2. `setpts=(PTS-STARTPTS)/speed`: speed is a timestamp change, so...
//! 3. `fps=N` comes after it and picks evenly spaced frames from the
//!    sped-up stream. That also turns variable-frame-rate phone video into
//!    a steady rate, which GIF needs (one delay per frame, in centiseconds).
//! 4. `scale=W:H:flags=lanczos` after fps, so only kept frames are scaled.
//! 5. optional ping-pong: `split`, `reverse` one copy, drop its first frame
//!    (the turn-around frame would otherwise show twice), `concat`.
//! 6. the palette: two passes. Pass 1 `palettegen=stats_mode=diff` builds
//!    one 256-colour palette weighted to what moves; pass 2 `paletteuse`
//!    with `diff_mode=rectangle` re-dithers only the changed rectangle of
//!    each frame, so static areas stay identical between frames and
//!    compress to almost nothing. A one-pass `split` graph would hold every
//!    frame in memory until the palette exists (palettegen emits at EOF),
//!    which is gigabytes for a long 720p selection.
//!
//! Rotation needs nothing: ffmpeg autorotates on decode and `MediaInfo`
//! already reports display dimensions. Audio is never mapped.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use base64::Engine;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tokio::task::JoinSet;

use crate::media::{self, MediaInfo};
use crate::run::{self, Jobs, Stage};
use crate::{args, paths, tools};

pub const SPEED_MIN: f64 = 0.1;
pub const SPEED_MAX: f64 = 10.0;
/// Netscape loop counts are 16-bit; anything near that is "forever" anyway.
pub const PLAYS_MAX: u32 = 1000;
/// Ping-pong holds every frame of the selection in memory for `reverse`.
/// Capped by frame count and by memory at 4 bytes a pixel (RGBA, the
/// worst case: yuv420p frames take 1.5).
pub const PINGPONG_MAX_FRAMES: u32 = 600;
pub const PINGPONG_MAX_BYTES: u64 = 512 * 1024 * 1024;
/// Beyond these the UI warns; nothing is refused.
const LONG_SECONDS: f64 = 60.0;
const LARGE_PIXELS: u32 = 1280 * 720;
const LARGE_BYTES: u64 = 40_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Loop {
    Forever,
    Once,
    /// Plays this many times in total (the first play included).
    Count {
        plays: u32,
    },
}

impl Loop {
    /// The gif muxer's `-loop`: 0 writes a NETSCAPE2.0 block with count 0
    /// (forever), -1 writes no block at all (viewers play once), and N
    /// writes count N, which browsers read as N *repeats* after the first
    /// play. So "plays 3 times" is `-loop 2`, and "plays once" must be -1,
    /// not 1 (that would play twice).
    pub fn ffmpeg_value(self) -> i32 {
        match self {
            Loop::Forever => 0,
            Loop::Once => -1,
            Loop::Count { plays } if plays <= 1 => -1,
            Loop::Count { plays } => plays.min(PLAYS_MAX) as i32 - 1,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GifOpts {
    /// Selection in source seconds.
    pub start: f64,
    pub end: f64,
    /// 1 = real time, 2 = twice as fast.
    pub speed: f64,
    #[serde(rename = "loop")]
    pub repeat: Loop,
    /// Forward then backward.
    pub pingpong: bool,
    /// Output width in pixels, height follows the aspect ratio. 0 or
    /// anything at or above the source width keeps the source size.
    pub width: u32,
    pub fps: u32,
    /// 1 (smallest) ..= 5 (best). See [`Quality`].
    pub quality: u8,
}

/// What each quality step spends. Ordered (bayer) dithering is a fixed
/// pattern, so it changes little between frames and compresses far better
/// than error diffusion, whose noise shimmers and defeats `diff_mode`.
/// Larger bayer scales mean a coarser pattern but smaller files.
struct Quality {
    colors: u32,
    dither: &'static str,
}

fn quality(level: u8) -> Quality {
    match level {
        0 | 1 => Quality { colors: 64, dither: "bayer:bayer_scale=5" },
        2 => Quality { colors: 128, dither: "bayer:bayer_scale=4" },
        3 => Quality { colors: 256, dither: "bayer:bayer_scale=3" },
        4 => Quality { colors: 256, dither: "bayer:bayer_scale=2" },
        _ => Quality { colors: 256, dither: "sierra2_4a" },
    }
}

/// Rough bytes per pixel per frame for a fresh (pre-probe) estimate, by
/// quality. Measured probes replace it within a second.
fn bytes_per_pixel(level: u8) -> f64 {
    [0.05, 0.07, 0.10, 0.13, 0.17][level.clamp(1, 5) as usize - 1]
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GifPlan {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Seconds of source the selection covers.
    pub source_seconds: f64,
    /// How long one play of the GIF lasts.
    pub duration: f64,
    pub frames: u32,
    /// Heuristic; [`gif_estimate`] measures a sample instead.
    pub est_bytes: u64,
    /// The `-loop` value that will be written.
    pub loop_value: i32,
    /// Why ping-pong can't be used for this selection, if it can't.
    pub pingpong_blocked: Option<String>,
    pub warnings: Vec<String>,
}

/// Output size: never upscales, keeps the aspect ratio. GIF has no
/// even-dimension rule, so the height is just rounded.
pub fn output_size(info: &MediaInfo, width: u32) -> (u32, u32) {
    if width == 0 || width >= info.width || info.width == 0 {
        return (info.width, info.height);
    }
    let h = (info.height as f64 * width as f64 / info.width as f64).round().max(1.0) as u32;
    (width, h)
}

/// Output frames for `seconds` of source at this speed and rate: what the
/// fps filter emits for the span, at least one.
fn forward_frames(seconds: f64, speed: f64, fps: u32) -> u32 {
    ((seconds / speed * fps as f64).round() as u32).max(1)
}

pub fn validate(info: &MediaInfo, o: &GifOpts) -> Result<(), String> {
    if info.width == 0 {
        return Err("this file has no video stream".into());
    }
    if !(o.start.is_finite() && o.end.is_finite()) || o.start < 0.0 {
        return Err("the selection start is not a valid time".into());
    }
    if info.duration > 0.0 && o.end > info.duration + 0.05 {
        return Err("the selection ends after the video does".into());
    }
    let min = if info.fps > 0.0 { 1.0 / info.fps } else { 0.04 };
    if o.end - o.start < min - 1e-6 {
        return Err("select at least one frame".into());
    }
    if !(SPEED_MIN..=SPEED_MAX).contains(&o.speed) {
        return Err(format!("speed must be between {SPEED_MIN}× and {SPEED_MAX}×"));
    }
    if !(1..=50).contains(&o.fps) {
        return Err("frame rate must be 1–50 fps".into());
    }
    if !(1..=5).contains(&o.quality) {
        return Err("quality must be 1–5".into());
    }
    if let Loop::Count { plays } = o.repeat
        && !(1..=PLAYS_MAX).contains(&plays)
    {
        return Err(format!("play count must be 1–{PLAYS_MAX}"));
    }
    Ok(())
}

pub fn plan(info: &MediaInfo, o: &GifOpts) -> Result<GifPlan, String> {
    validate(info, o)?;
    let (width, height) = output_size(info, o.width);
    let source_seconds = o.end - o.start;
    let forward = forward_frames(source_seconds, o.speed, o.fps);

    let frame_bytes = width as u64 * height as u64 * 4;
    let pingpong_blocked = if forward < 2 {
        Some("Needs at least two frames".to_string())
    } else if forward > PINGPONG_MAX_FRAMES || forward as u64 * frame_bytes > PINGPONG_MAX_BYTES {
        let max_frames = PINGPONG_MAX_FRAMES.min((PINGPONG_MAX_BYTES / frame_bytes.max(1)) as u32);
        let max_seconds = max_frames as f64 / o.fps as f64 * o.speed;
        Some(format!("Ping-pong keeps every frame in memory: select {max_seconds:.1} s or less at this size and frame rate"))
    } else {
        None
    };
    let pingpong = o.pingpong && pingpong_blocked.is_none();
    // The reversed half drops its first frame (the turn-around).
    let frames = if pingpong { forward * 2 - 1 } else { forward };
    let duration = frames as f64 / o.fps as f64;
    let est_bytes = GIF_OVERHEAD + (bytes_per_pixel(o.quality) * width as f64 * height as f64 * frames as f64) as u64;

    let mut warnings = vec![];
    if duration > LONG_SECONDS {
        warnings.push(format!(
            "{:.0} s is long for a GIF: they hold every frame as an image, so expect a big file. A shorter selection or a higher speed helps.",
            duration
        ));
    }
    if width * height > LARGE_PIXELS {
        warnings.push(format!("{width}×{height} is large for a GIF and makes big files. 480 or 720 wide is plenty for most uses."));
    } else if est_bytes > LARGE_BYTES && duration <= LONG_SECONDS {
        warnings.push("This will be a large file. Lower the width, frame rate or quality to shrink it.".into());
    }
    if info.has_alpha {
        warnings.push("Transparency is kept, but GIF only has on/off transparency: soft edges turn hard.".into());
    }
    if info.vfr {
        warnings.push(format!("The video has a variable frame rate; the GIF gets a steady {} fps.", o.fps));
    }
    Ok(GifPlan {
        width,
        height,
        fps: o.fps,
        source_seconds,
        duration,
        frames,
        est_bytes,
        loop_value: o.repeat.ffmpeg_value(),
        pingpong_blocked,
        warnings,
    })
}

/// GIF header, global palette and trailer, roughly.
const GIF_OVERHEAD: u64 = 1_000;

/// From two probe encodes: `first` = bytes of a 1-frame GIF, `sample` =
/// bytes of an `n`-frame GIF from the same spot. The difference is what
/// each further frame costs.
pub fn estimate_from_probe(first: u64, sample: u64, n: u32, frames: u32) -> u64 {
    if n <= 1 || frames <= 1 {
        return first.max(GIF_OVERHEAD);
    }
    let per_frame = sample.saturating_sub(first) as f64 / (n - 1) as f64;
    first + (per_frame * (frames - 1) as f64) as u64
}

/// The decoder to force for this input, if any. libavcodec's native VP8/VP9
/// decoders ignore the alpha side data in WebM; libvpx reads it.
fn decoder(info: &MediaInfo) -> Option<&'static str> {
    if !info.has_alpha {
        return None;
    }
    match info.video_codec.as_deref() {
        Some("vp9") => Some("libvpx-vp9"),
        Some("vp8") => Some("libvpx"),
        _ => None,
    }
}

/// `-ss S -t D [-c:v dec] -i input`: the trimmed input.
pub fn input_args(info: &MediaInfo, start: f64, seconds: f64, input: &Path) -> Vec<OsString> {
    let mut a = args!["-ss", format!("{start:.3}"), "-t", format!("{seconds:.3}")];
    if let Some(dec) = decoder(info) {
        a.extend(args!["-c:v", dec]);
    }
    a.extend(args!["-i", input]);
    a
}

/// Steps 2–5 of the module doc, from `[0:v]` to an unlabelled output.
/// `showinfo` (for pass-1 progress) goes before the ping-pong so its
/// timestamps run 0..forward duration in order.
pub fn chain(info: &MediaInfo, o: &GifOpts, plan: &GifPlan, showinfo: bool) -> String {
    let mut f = vec![];
    if (o.speed - 1.0).abs() < 1e-9 {
        f.push("setpts=PTS-STARTPTS".to_string());
    } else {
        f.push(format!("setpts=(PTS-STARTPTS)/{}", trim_float(o.speed)));
    }
    f.push(format!("fps={}", plan.fps));
    if (plan.width, plan.height) != (info.width, info.height) {
        f.push(format!("scale={}:{}:flags=lanczos", plan.width, plan.height));
    }
    if info.has_alpha {
        // Keep alpha through to palettegen, which needs RGBA to reserve
        // the transparent entry.
        f.push("format=rgba".into());
    }
    if showinfo {
        f.push("showinfo=checksum=0".into());
    }
    let mut graph = format!("[0:v]{}", f.join(","));
    if o.pingpong && plan.pingpong_blocked.is_none() {
        graph.push_str(",split[fw][bw];[bw]reverse,trim=start_frame=1,setpts=PTS-STARTPTS[rv];[fw][rv]concat=n=2:v=1:a=0");
    }
    graph
}

fn trim_float(x: f64) -> String {
    let s = format!("{x:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn palettegen(info: &MediaInfo, level: u8) -> String {
    let q = quality(level);
    // An opaque source would waste one of the palette entries on a
    // transparent colour it never uses.
    let reserve = if info.has_alpha { 1 } else { 0 };
    format!("palettegen=stats_mode=diff:max_colors={}:reserve_transparent={reserve}", q.colors)
}

fn paletteuse(level: u8) -> String {
    format!("paletteuse=dither={}:diff_mode=rectangle", quality(level).dither)
}

/// Pass 1: the palette image.
pub fn palette_args(info: &MediaInfo, o: &GifOpts, plan: &GifPlan, input: &Path, palette: &Path) -> Vec<OsString> {
    let mut a = input_args(info, o.start, plan.source_seconds, input);
    let graph = format!("{},{}[p]", chain(info, o, plan, true), palettegen(info, o.quality));
    a.extend(args!["-filter_complex", graph, "-map", "[p]", "-frames:v", "1", "-update", "1", palette]);
    a
}

/// Pass 2: the GIF itself, with the palette as the second input.
pub fn encode_args(info: &MediaInfo, o: &GifOpts, plan: &GifPlan, input: &Path, palette: &Path, out: &Path) -> Vec<OsString> {
    let mut a = input_args(info, o.start, plan.source_seconds, input);
    a.extend(args!["-i", palette]);
    let graph = format!("{}[x];[x][1:v]{}[out]", chain(info, o, plan, false), paletteuse(o.quality));
    a.extend(args!["-filter_complex", graph, "-map", "[out]", "-c:v", "gif", "-loop", plan.loop_value.to_string(), "-f", "gif", out]);
    a
}

/// One-pass graph for a short probe sample: holding a few frames for the
/// palette is fine, and one run is quicker than two.
/// `window` is the sample's (start, seconds) in the source.
fn probe_args(info: &MediaInfo, o: &GifOpts, plan: &GifPlan, input: &Path, window: (f64, f64), frames: u32, out: &Path) -> Vec<OsString> {
    let mut a = input_args(info, window.0, window.1, input);
    let mut sample = o.clone();
    sample.pingpong = false;
    let graph = format!(
        "{},split[a][b];[a]{}[p];[b][p]{}[out]",
        chain(info, &sample, plan, false),
        palettegen(info, o.quality),
        paletteuse(o.quality)
    );
    a.extend(args!["-filter_complex", graph, "-map", "[out]", "-frames:v", frames.to_string(), "-c:v", "gif", "-f", "gif", out]);
    a
}

#[tauri::command]
pub fn gif_plan(info: MediaInfo, opts: GifOpts) -> Result<GifPlan, String> {
    plan(&info, &opts)
}

/// Lets the webview's `<video>` read this one file through the asset
/// protocol. The protocol's static scope is empty: files are allowed one at
/// a time as the user opens them, never the whole disk.
#[tauri::command]
pub fn gif_allow_preview(app: AppHandle, path: String) -> Result<(), String> {
    app.asset_protocol_scope().allow_file(&path).map_err(|e| e.to_string())
}

/// recast's scratch folder in %TEMP%: preview copies, palettes, probe
/// samples. One folder so a run that was killed mid-encode (no Drop) is
/// still cleaned up at the next launch.
fn preview_dir() -> PathBuf {
    std::env::temp_dir().join("recast-previews")
}

fn scratch(name: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(preview_dir()).map_err(|e| e.to_string())?;
    Ok(preview_dir().join(name))
}

/// Removes scratch files left by earlier runs. Called at startup.
pub fn clear_previews() {
    let _ = std::fs::remove_dir_all(preview_dir());
}

/// An H.264 copy of a video the webview can't decode (HEVC without the
/// Windows extension, AVI, WMV, ProRes...), on the same timeline so times
/// picked on it apply to the original. Small, with a keyframe every half
/// second so scrubbing and frame steps stay quick.
#[tauri::command]
pub async fn gif_preview_proxy(app: AppHandle, jobs: State<'_, Jobs>, id: String, path: String) -> Result<String, String> {
    let token = jobs.register(&id);
    let result = async {
        let info = media::probe(&path).await?;
        let out = scratch(&format!("{id}.mp4"))?;
        let mut partial = paths::Partial(Some(out.clone()));
        let stage =
            Stage { app: &app, id: &id, token: &token, duration: info.duration, offset: 0.0, weight: 1.0, label: "Preparing preview" };
        #[rustfmt::skip]
        let a = args![
            "-i", &path, "-map", "0:v:0", "-an",
            "-vf", "scale=-2:'min(540,ih)':flags=bilinear",
            "-c:v", "libx264", "-preset", "veryfast", "-crf", "26", "-g", "15", "-pix_fmt", "yuv420p",
            "-movflags", "+faststart", &out,
        ];
        run::ffmpeg(&stage, a).await?;
        partial.0 = None;
        app.asset_protocol_scope().allow_file(&out).map_err(|e| e.to_string())?;
        Ok(out.to_string_lossy().into_owned())
    }
    .await;
    jobs.finish(&id);
    result
}

/// `count` small frames spread over the video, for the timeline. Each is
/// its own fast seek (`-noaccurate_seek` lands on the nearest keyframe,
/// fine for a thumbnail), run in parallel; one decode of the whole file
/// would take as long as the video on long sources.
#[tauri::command]
pub async fn gif_filmstrip(path: String, duration: f64, count: u32) -> Result<Vec<String>, String> {
    let count = count.clamp(1, 24);
    let mut set = JoinSet::new();
    for i in 0..count {
        let at = duration * (i as f64 + 0.5) / count as f64;
        let path = path.clone();
        set.spawn(async move {
            #[rustfmt::skip]
            let out = tools::command("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-noaccurate_seek", "-ss", &format!("{at:.2}")])
                .arg("-i").arg(&path)
                .args(["-frames:v", "1", "-vf", "scale=-2:96", "-f", "image2pipe", "-c:v", "mjpeg", "-q:v", "6", "-"])
                .output()
                .await;
            let url = match out {
                Ok(o) if o.status.success() && !o.stdout.is_empty() => {
                    format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(&o.stdout))
                }
                _ => String::new(),
            };
            (i, url)
        });
    }
    let mut frames = vec![String::new(); count as usize];
    while let Some(r) = set.join_next().await {
        if let Ok((i, url)) = r {
            frames[i as usize] = url;
        }
    }
    Ok(frames)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GifEstimate {
    pub bytes: u64,
    /// Frames the probe encoded.
    pub sampled: u32,
}

/// Frames encoded for a probe: enough to see the per-frame cost.
const PROBE_FRAMES: u32 = 16;

/// A measured size estimate: encodes a 1-frame and a short GIF from the
/// middle of the selection at the real settings, and extrapolates the cost
/// per extra frame. About a second even for 4K sources.
#[tauri::command]
pub async fn gif_estimate(input: String, info: MediaInfo, opts: GifOpts) -> Result<GifEstimate, String> {
    let plan = plan(&info, &opts)?;
    let n = PROBE_FRAMES.min(forward_frames(plan.source_seconds, opts.speed, opts.fps));
    let seconds = (n as f64 / opts.fps as f64 * opts.speed).min(plan.source_seconds);
    let start = opts.start + (plan.source_seconds - seconds) / 2.0;
    let tag = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
    );
    let one = paths::Partial(Some(scratch(&format!("probe-{tag}-1.gif"))?));
    let many = paths::Partial(Some(scratch(&format!("probe-{tag}-n.gif"))?));
    let input = Path::new(&input);
    let mut sizes = [0u64; 2];
    for (slot, (frames, out)) in [(1, one.0.as_ref().unwrap()), (n, many.0.as_ref().unwrap())].into_iter().enumerate() {
        let a = probe_args(&info, &opts, &plan, input, (start, seconds), frames, out);
        let res = tools::command("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error"])
            .args(&a)
            .output()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status.success() {
            return Err(String::from_utf8_lossy(&res.stderr).lines().last().unwrap_or("probe failed").to_string());
        }
        sizes[slot] = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
        if n <= 1 {
            sizes[1] = sizes[0];
            break;
        }
    }
    Ok(GifEstimate { bytes: estimate_from_probe(sizes[0], sizes[1], n, plan.frames), sampled: n })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GifJob {
    pub id: String,
    pub input: String,
    pub out_dir: Option<String>,
    pub opts: GifOpts,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GifResult {
    pub path: String,
    pub bytes: u64,
    pub frames: u32,
    pub duration: f64,
}

#[tauri::command]
pub async fn make_gif(app: AppHandle, jobs: State<'_, Jobs>, job: GifJob) -> Result<GifResult, String> {
    let token = jobs.register(&job.id);
    let result = make(&app, &token, &job).await;
    jobs.finish(&job.id);
    result
}

async fn make(app: &AppHandle, token: &tokio_util::sync::CancellationToken, job: &GifJob) -> Result<GifResult, String> {
    let input = Path::new(&job.input);
    let info = media::probe(&job.input).await?;
    let plan = plan(&info, &job.opts)?;
    // Never overwrites: numbered " (2)" on collision, like every output.
    let out = paths::output_path(input, job.out_dir.as_deref(), "", "gif");
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    }
    let mut partial = paths::Partial(Some(out.clone()));
    let _palette_file = paths::Partial(Some(scratch(&format!("palette-{}.png", job.id))?));
    let palette = _palette_file.0.clone().unwrap();

    // Pass 1 only decodes and counts colours; pass 2 also dithers and
    // compresses, roughly twice the work.
    let forward = plan.source_seconds / job.opts.speed;
    let pass1 = Stage { app, id: &job.id, token, duration: forward, offset: 0.0, weight: 0.35, label: "Building palette" };
    run::ffmpeg_showinfo(&pass1, palette_args(&info, &job.opts, &plan, input, &palette)).await?;
    let pass2 = Stage { app, id: &job.id, token, duration: plan.duration, offset: 0.35, weight: 0.65, label: "Encoding" };
    run::ffmpeg(&pass2, encode_args(&info, &job.opts, &plan, input, &palette, &out)).await?;

    let bytes = std::fs::metadata(&out).map(|m| m.len()).map_err(|e| e.to_string())?;
    partial.0 = None;
    Ok(GifResult { path: out.to_string_lossy().into_owned(), bytes, frames: plan.frames, duration: plan.duration })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip() -> MediaInfo {
        MediaInfo { duration: 12.0, width: 1280, height: 720, fps: 30.0, video_codec: Some("h264".into()), ..Default::default() }
    }

    fn opts() -> GifOpts {
        GifOpts { start: 2.0, end: 6.0, speed: 1.0, repeat: Loop::Forever, pingpong: false, width: 480, fps: 15, quality: 4 }
    }

    fn joined(a: &[OsString]) -> String {
        a.iter().map(|s| s.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn loop_values_follow_the_netscape_semantics() {
        assert_eq!(Loop::Forever.ffmpeg_value(), 0);
        assert_eq!(Loop::Once.ffmpeg_value(), -1);
        assert_eq!(Loop::Count { plays: 1 }.ffmpeg_value(), -1);
        assert_eq!(Loop::Count { plays: 3 }.ffmpeg_value(), 2);
        assert_eq!(Loop::Count { plays: 5000 }.ffmpeg_value(), PLAYS_MAX as i32 - 1);
    }

    #[test]
    fn duration_is_selection_over_speed() {
        for (speed, frames, secs) in [(0.5, 120, 8.0), (1.0, 60, 4.0), (2.0, 30, 2.0), (4.0, 15, 1.0)] {
            let p = plan(&clip(), &GifOpts { speed, ..opts() }).unwrap();
            assert_eq!(p.frames, frames, "speed {speed}");
            assert!((p.duration - secs).abs() < 1e-9, "speed {speed}: {}", p.duration);
            assert!((p.source_seconds - 4.0).abs() < 1e-9);
        }
    }

    #[test]
    fn scale_keeps_aspect_and_never_upscales() {
        assert_eq!(output_size(&clip(), 480), (480, 270));
        assert_eq!(output_size(&clip(), 0), (1280, 720));
        assert_eq!(output_size(&clip(), 1920), (1280, 720));
        // Portrait phone video: probe already swapped to display dims.
        let portrait = MediaInfo { width: 1080, height: 1920, ..clip() };
        assert_eq!(output_size(&portrait, 320), (320, 569));
    }

    #[test]
    fn trim_is_an_input_seek_before_the_input() {
        let p = plan(&clip(), &opts()).unwrap();
        let a = joined(&encode_args(&clip(), &opts(), &p, Path::new("in.mp4"), Path::new("pal.png"), Path::new("out.gif")));
        assert!(a.starts_with("-ss 2.000 -t 4.000 -i in.mp4 -i pal.png "), "{a}");
        assert!(!a.contains("-map 0:a"), "audio is ignored: {a}");
    }

    #[test]
    fn chain_order_speed_then_fps_then_scale() {
        let o = GifOpts { speed: 2.0, ..opts() };
        let p = plan(&clip(), &o).unwrap();
        assert_eq!(chain(&clip(), &o, &p, false), "[0:v]setpts=(PTS-STARTPTS)/2,fps=15,scale=480:270:flags=lanczos");
        let slow = GifOpts { speed: 0.25, width: 0, fps: 24, ..opts() };
        let p = plan(&clip(), &slow).unwrap();
        // Original size: no scale filter at all.
        assert_eq!(chain(&clip(), &slow, &p, false), "[0:v]setpts=(PTS-STARTPTS)/0.25,fps=24");
        let one = GifOpts { speed: 1.0, ..opts() };
        let p = plan(&clip(), &one).unwrap();
        assert!(chain(&clip(), &one, &p, true).starts_with("[0:v]setpts=PTS-STARTPTS,fps=15,"));
        assert!(chain(&clip(), &one, &p, true).ends_with(",showinfo=checksum=0"));
    }

    #[test]
    fn two_pass_palette_and_loop_flags() {
        let o = GifOpts { repeat: Loop::Once, quality: 5, ..opts() };
        let p = plan(&clip(), &o).unwrap();
        let pass1 = joined(&palette_args(&clip(), &o, &p, Path::new("in.mp4"), Path::new("pal.png")));
        assert!(pass1.contains("palettegen=stats_mode=diff:max_colors=256:reserve_transparent=0[p]"), "{pass1}");
        assert!(pass1.contains("showinfo=checksum=0"));
        assert!(pass1.ends_with("-map [p] -frames:v 1 -update 1 pal.png"));
        let pass2 = joined(&encode_args(&clip(), &o, &p, Path::new("in.mp4"), Path::new("pal.png"), Path::new("o.gif")));
        assert!(pass2.contains("[x][1:v]paletteuse=dither=sierra2_4a:diff_mode=rectangle[out]"), "{pass2}");
        assert!(pass2.ends_with("-loop -1 -f gif o.gif"), "{pass2}");
        let forever = plan(&clip(), &opts()).unwrap();
        let a = joined(&encode_args(&clip(), &opts(), &forever, Path::new("i"), Path::new("p"), Path::new("o")));
        assert!(a.contains("-loop 0 "), "{a}");
        let thrice = GifOpts { repeat: Loop::Count { plays: 3 }, ..opts() };
        let p = plan(&clip(), &thrice).unwrap();
        assert!(joined(&encode_args(&clip(), &thrice, &p, Path::new("i"), Path::new("p"), Path::new("o"))).contains("-loop 2 "));
    }

    #[test]
    fn quality_maps_to_palette_and_dither() {
        let small = GifOpts { quality: 1, ..opts() };
        let p = plan(&clip(), &small).unwrap();
        let a = joined(&encode_args(&clip(), &small, &p, Path::new("i"), Path::new("p"), Path::new("o")));
        assert!(a.contains("dither=bayer:bayer_scale=5"), "{a}");
        assert!(joined(&palette_args(&clip(), &small, &p, Path::new("i"), Path::new("p"))).contains("max_colors=64"));
    }

    #[test]
    fn pingpong_doubles_less_the_turnaround_frame() {
        let o = GifOpts { pingpong: true, ..opts() };
        let p = plan(&clip(), &o).unwrap();
        assert_eq!(p.frames, 119);
        assert!(p.pingpong_blocked.is_none());
        let g = chain(&clip(), &o, &p, false);
        assert!(g.ends_with(",split[fw][bw];[bw]reverse,trim=start_frame=1,setpts=PTS-STARTPTS[rv];[fw][rv]concat=n=2:v=1:a=0"), "{g}");
    }

    #[test]
    fn pingpong_is_capped_by_frames_and_memory() {
        // 4K, 24 fps, 10 s: 240 frames × 33 MB is far over the memory cap.
        let uhd = MediaInfo { width: 3840, height: 2160, duration: 30.0, ..clip() };
        let o = GifOpts { start: 0.0, end: 10.0, width: 0, fps: 24, pingpong: true, ..opts() };
        let p = plan(&uhd, &o).unwrap();
        assert!(p.pingpong_blocked.is_some());
        assert_eq!(p.frames, 240, "falls back to forward only");
        assert!(!chain(&uhd, &o, &p, false).contains("reverse"));
        assert!(p.warnings.iter().any(|w| w.contains("3840×2160")));
    }

    #[test]
    fn warnings_for_long_alpha_and_vfr() {
        let long = MediaInfo { duration: 200.0, has_alpha: true, vfr: true, video_codec: Some("vp9".into()), ..clip() };
        let o = GifOpts { start: 0.0, end: 90.0, ..opts() };
        let p = plan(&long, &o).unwrap();
        assert!(p.warnings.iter().any(|w| w.starts_with("90 s is long")), "{:?}", p.warnings);
        assert!(p.warnings.iter().any(|w| w.contains("transparency")));
        assert!(p.warnings.iter().any(|w| w.contains("variable frame rate")));
        // Alpha WebM: libvpx decoder before -i, RGBA kept, transparent slot reserved.
        let a = joined(&palette_args(&long, &o, &p, Path::new("a.webm"), Path::new("p.png")));
        assert!(a.starts_with("-ss 0.000 -t 90.000 -c:v libvpx-vp9 -i a.webm"), "{a}");
        assert!(a.contains("format=rgba") && a.contains("reserve_transparent=1"));
    }

    #[test]
    fn rejects_bad_selections() {
        assert!(plan(&clip(), &GifOpts { end: 2.0, ..opts() }).is_err());
        assert!(plan(&clip(), &GifOpts { end: 13.0, ..opts() }).is_err());
        assert!(plan(&clip(), &GifOpts { start: -1.0, ..opts() }).is_err());
        assert!(plan(&clip(), &GifOpts { speed: 0.0, ..opts() }).is_err());
        assert!(plan(&clip(), &GifOpts { speed: 20.0, ..opts() }).is_err());
        assert!(plan(&clip(), &GifOpts { fps: 0, ..opts() }).is_err());
        assert!(plan(&clip(), &GifOpts { repeat: Loop::Count { plays: 0 }, ..opts() }).is_err());
        assert!(plan(&MediaInfo { width: 0, ..clip() }, &opts()).is_err());
        // One source frame is the shortest selection allowed.
        assert!(plan(&clip(), &GifOpts { start: 2.0, end: 2.0 + 1.0 / 30.0, ..opts() }).is_ok());
    }

    #[test]
    fn probe_extrapolation() {
        // 20 KB first frame, 16 frames = 50 KB: 2 KB per further frame.
        assert_eq!(estimate_from_probe(20_000, 50_000, 16, 61), 20_000 + 2_000 * 60);
        assert_eq!(estimate_from_probe(20_000, 20_000, 1, 1), 20_000);
    }

    #[test]
    fn custom_speed_is_written_compactly() {
        let o = GifOpts { speed: 1.5, ..opts() };
        let p = plan(&clip(), &o).unwrap();
        assert!(chain(&clip(), &o, &p, false).contains("setpts=(PTS-STARTPTS)/1.5,"));
        assert_eq!(trim_float(0.3333333), "0.3333");
    }

    /// What a GIF file says about itself: the NETSCAPE2.0 loop count (None
    /// when the block is absent, i.e. plays once), frame count and the sum
    /// of the frame delays in centiseconds.
    fn read_gif(b: &[u8]) -> (Option<u16>, u32, u32) {
        assert_eq!(&b[..3], b"GIF");
        let mut i = 13;
        if b[10] & 0x80 != 0 {
            i += 3 * (1 << ((b[10] & 7) + 1));
        }
        let skip_sub_blocks = |mut i: usize| {
            while b[i] != 0 {
                i += b[i] as usize + 1;
            }
            i + 1
        };
        let (mut looping, mut frames, mut delay) = (None, 0, 0u32);
        loop {
            match b[i] {
                0x21 => {
                    let label = b[i + 1];
                    if label == 0xF9 {
                        delay += u16::from_le_bytes([b[i + 4], b[i + 5]]) as u32;
                    } else if label == 0xFF && &b[i + 3..i + 14] == b"NETSCAPE2.0" {
                        looping = Some(u16::from_le_bytes([b[i + 16], b[i + 17]]));
                    }
                    i = skip_sub_blocks(i + 2);
                }
                0x2C => {
                    frames += 1;
                    let packed = b[i + 9];
                    i += 10;
                    if packed & 0x80 != 0 {
                        i += 3 * (1 << ((packed & 7) + 1));
                    }
                    i = skip_sub_blocks(i + 1);
                }
                0x3B => return (looping, frames, delay),
                x => panic!("bad block {x:#x} at {i}"),
            }
        }
    }

    /// Real encodes through the same argument builders the app uses, on a
    /// generated test pattern. Skipped when ffmpeg isn't installed. Set
    /// RECAST_GIF_PROOF_DIR to keep the GIFs.
    #[test]
    fn encodes_real_gifs_with_the_right_duration_and_loop_flag() {
        let ffmpeg = |a: &[OsString]| std::process::Command::new("ffmpeg").args(["-hide_banner", "-v", "error", "-y"]).args(a).status();
        let keep = std::env::var_os("RECAST_GIF_PROOF_DIR").map(PathBuf::from);
        let dir = keep.clone().unwrap_or_else(|| std::env::temp_dir().join("recast-gif-test"));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("testsrc.mp4");
        #[rustfmt::skip]
        let gen_args = args![
            "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=30:duration=8",
            "-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "60", &src,
        ];
        let made = ffmpeg(&gen_args);
        if !made.is_ok_and(|s| s.success()) {
            eprintln!("ffmpeg not available; skipping");
            return;
        }
        let info = MediaInfo { duration: 8.0, width: 640, height: 360, fps: 30.0, video_codec: Some("h264".into()), ..Default::default() };
        for speed in [0.5, 1.0, 2.0] {
            for (repeat, name, flag) in
                [(Loop::Forever, "forever", Some(0)), (Loop::Once, "once", None), (Loop::Count { plays: 3 }, "x3", Some(2))]
            {
                let o = GifOpts { start: 2.0, end: 6.0, speed, repeat, pingpong: false, width: 320, fps: 10, quality: 4 };
                let p = plan(&info, &o).unwrap();
                let palette = dir.join(format!("pal-{speed}-{name}.png"));
                let out = dir.join(format!("speed{speed}x-{name}.gif"));
                let _ = std::fs::remove_file(&out);
                assert!(ffmpeg(&palette_args(&info, &o, &p, &src, &palette)).unwrap().success());
                assert!(ffmpeg(&encode_args(&info, &o, &p, &src, &palette, &out)).unwrap().success());
                let _ = std::fs::remove_file(&palette);
                let (looping, frames, delay_cs) = read_gif(&std::fs::read(&out).unwrap());
                let expect = 4.0 / speed;
                eprintln!(
                    "{}: loop={looping:?} frames={frames} delay={}s bytes={}",
                    out.display(),
                    delay_cs as f64 / 100.0,
                    std::fs::metadata(&out).unwrap().len()
                );
                assert_eq!(looping, flag, "{name}");
                assert_eq!(frames, p.frames, "speed {speed}");
                assert!((delay_cs as f64 / 100.0 - expect).abs() < 0.011, "speed {speed}: {delay_cs} cs");
            }
        }
        // Ping-pong: forward + reverse less the turn-around frame.
        let o = GifOpts { start: 2.0, end: 4.0, speed: 1.0, repeat: Loop::Forever, pingpong: true, width: 320, fps: 10, quality: 3 };
        let p = plan(&info, &o).unwrap();
        let (palette, out) = (dir.join("pal-pp.png"), dir.join("pingpong.gif"));
        assert!(ffmpeg(&palette_args(&info, &o, &p, &src, &palette)).unwrap().success());
        assert!(ffmpeg(&encode_args(&info, &o, &p, &src, &palette, &out)).unwrap().success());
        let _ = std::fs::remove_file(&palette);
        let (_, frames, delay_cs) = read_gif(&std::fs::read(&out).unwrap());
        assert_eq!((frames, delay_cs), (39, 390));
        if keep.is_none() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
