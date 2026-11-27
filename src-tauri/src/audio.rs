//! Audio processing: format conversion plus the common clean-up steps
//! (loudness normalisation, silence trimming, noise reduction, speed,
//! fades, mono) and joining several files into one.
//!
//! Everything for a job is one filter graph, built once and run up to
//! twice. Loudness normalisation is two-pass on purpose: one-pass
//! `loudnorm` is a dynamic compressor that audibly pumps on music, while
//! measuring first lets pass two apply a single linear gain.

use std::ffi::OsString;
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;
use tauri::{AppHandle, State};
use tokio_util::sync::CancellationToken;

use crate::media::{self, MediaInfo};
use crate::run::{self, Jobs, Stage};
use crate::{args, paths};

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum AudioFormat {
    Mp3,
    M4a,
    Opus,
    Ogg,
    Flac,
    Wav,
}

impl AudioFormat {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::M4a => "m4a",
            Self::Opus => "opus",
            Self::Ogg => "ogg",
            Self::Flac => "flac",
            Self::Wav => "wav",
        }
    }

    /// Output sample rate for a source at `src` Hz. Opus only runs at 48 kHz;
    /// the lossy encoders top out at 48 kHz; lossless keeps the source.
    fn sample_rate(self, src: u32) -> u32 {
        let src = if src == 0 { 44_100 } else { src };
        match self {
            Self::Opus => 48_000,
            Self::Flac | Self::Wav => src,
            _ => src.min(48_000),
        }
    }

    /// `kbps` is ignored by the lossless formats.
    pub fn codec_args(self, kbps: u32) -> Vec<OsString> {
        match self {
            // Clamped to what each encoder accepts: MP3 tops out at 320,
            // Opus at 512 (and is transparent far below that).
            Self::Mp3 => args!["-c:a", "libmp3lame", "-b:a", format!("{}k", kbps.clamp(32, 320))],
            Self::M4a => args!["-c:a", "aac", "-b:a", format!("{}k", kbps.clamp(32, 512)), "-movflags", "+faststart"],
            Self::Opus => args!["-c:a", "libopus", "-b:a", format!("{}k", kbps.clamp(6, 512))],
            Self::Ogg => args!["-c:a", "libvorbis", "-b:a", format!("{}k", kbps.clamp(45, 500))],
            Self::Flac => args!["-c:a", "flac", "-compression_level", "8"],
            Self::Wav => args!["-c:a", "pcm_s16le"],
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioOpts {
    pub format: AudioFormat,
    /// Target bitrate in kbps for the lossy formats.
    pub bitrate: u32,
    /// Integrated loudness target in LUFS (e.g. -14), or `None` to leave
    /// levels alone.
    pub normalize: Option<f64>,
    pub trim_silence: bool,
    pub denoise: bool,
    pub mono: bool,
    /// Playback speed, pitch preserved. 1.0 = unchanged.
    pub speed: f64,
    pub fade_in: f64,
    pub fade_out: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioJob {
    pub id: String,
    /// More than one input joins them, in order, into a single output.
    pub inputs: Vec<String>,
    pub out_dir: Option<String>,
    pub opts: AudioOpts,
}

#[tauri::command]
pub async fn convert_audio(app: AppHandle, jobs: State<'_, Jobs>, job: AudioJob) -> Result<Vec<String>, String> {
    let token = jobs.register(&job.id);
    let result = process(&app, &token, &job).await;
    jobs.finish(&job.id);
    result
}

/// Silence quieter than this, for at least this long, is trimmed.
const SILENCE_DB: i32 = -50;
const SILENCE_MIN_S: f64 = 0.5;
/// Left in place at each cut so speech doesn't start on a hard edge.
const SILENCE_PAD_S: f64 = 0.1;

async fn process(app: &AppHandle, token: &CancellationToken, job: &AudioJob) -> Result<Vec<String>, String> {
    let opts = &job.opts;
    if job.inputs.is_empty() {
        return Err("nothing to process".into());
    }
    if !(0.5..=2.0).contains(&opts.speed) {
        return Err("speed must be between 0.5× and 2×".into());
    }

    let mut infos: Vec<MediaInfo> = vec![];
    for input in &job.inputs {
        let info = media::probe(input).await?;
        if !info.has_audio {
            return Err(format!("{} has no audio", file_name(input)));
        }
        infos.push(info);
    }

    // Stage weights: silence scans are cheap (decode only), a loudness
    // measurement costs about as much as the encode.
    let scans = if opts.trim_silence { job.inputs.len() as f64 * 0.15 } else { 0.0 };
    let measure = if opts.normalize.is_some() { 1.0 } else { 0.0 };
    let total = scans + measure + 1.0;
    let mut offset = 0.0;

    let mut ranges = vec![];
    for (input, info) in job.inputs.iter().zip(&infos) {
        if !opts.trim_silence {
            ranges.push((0.0, info.duration));
            continue;
        }
        let w = 0.15 / total;
        let stage = Stage { app, id: &job.id, token, duration: info.duration, offset, weight: w, label: "Finding silence" };
        #[rustfmt::skip]
        let a = args![
            "-i", input, "-map", "0:a:0",
            "-af", format!("silencedetect=n={SILENCE_DB}dB:d={SILENCE_MIN_S}"),
            "-f", "null", "-",
        ];
        let log = run::ffmpeg_capture(&stage, a).await?;
        ranges.push(trim_bounds(&log, info.duration));
        offset += w;
    }

    let kept: f64 = ranges.iter().map(|(s, e)| e - s).sum();
    let out_duration = kept / opts.speed;
    let rate = opts.format.sample_rate(infos[0].sample_rate);
    let graph = filter_graph(opts, &ranges, rate, out_duration);

    let mut inputs = vec![];
    for i in &job.inputs {
        inputs.extend(args!["-i", i]);
    }

    let mut loudnorm = String::new();
    if let Some(target) = opts.normalize {
        let w = measure / total;
        let stage = Stage { app, id: &job.id, token, duration: out_duration, offset, weight: w, label: "Measuring loudness" };
        let mut a = inputs.clone();
        #[rustfmt::skip]
        a.extend(args![
            "-filter_complex", format!("{graph},{}[out]", loudnorm_filter(target, None)),
            "-map", "[out]", "-f", "null", "-",
        ]);
        let log = run::ffmpeg_capture(&stage, a).await?;
        let measured = parse_loudnorm(&log).ok_or("could not measure loudness")?;
        loudnorm = format!(",{},aresample={rate}", loudnorm_filter(target, Some(&measured)));
        offset += w;
    }

    let first = Path::new(&job.inputs[0]);
    let suffix = if job.inputs.len() > 1 { " (joined)" } else { "" };
    let out = paths::output_path(first, job.out_dir.as_deref(), suffix, opts.format.ext());

    let stage = Stage { app, id: &job.id, token, duration: out_duration, offset, weight: 1.0 / total, label: "Encoding" };
    let mut a = inputs;
    a.extend(args!["-filter_complex", format!("{graph}{loudnorm}[out]"), "-map", "[out]", "-map_metadata", "0"]);
    a.extend(opts.format.codec_args(opts.bitrate));
    a.push(OsString::from(&out));
    if let Err(e) = run::ffmpeg(&stage, a).await {
        let _ = std::fs::remove_file(&out);
        return Err(e);
    }
    // Tags and cover from the (first) source. Best effort: a source with
    // no tags, or a container lofty can't read, just leaves them empty.
    let (src, dst) = (first.to_path_buf(), out.clone());
    let _ = tauri::async_runtime::spawn_blocking(move || crate::tags::copy_tags(&src, &dst)).await;
    Ok(vec![out.to_string_lossy().into_owned()])
}

fn file_name(p: &str) -> String {
    Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string())
}

/// The graph up to (not including) loudnorm and the `[out]` label, so the
/// measuring pass and the encoding pass see exactly the same audio.
///
/// Every input is trimmed, then resampled to one rate and channel layout
/// so `concat` accepts them, whatever mix of files was dropped in.
fn filter_graph(opts: &AudioOpts, ranges: &[(f64, f64)], rate: u32, out_duration: f64) -> String {
    let layout = if opts.mono { "mono" } else { "stereo" };
    let mut parts = vec![];
    let mut labels = String::new();
    for (i, (start, end)) in ranges.iter().enumerate() {
        let trim = if opts.trim_silence { format!("atrim=start={start:.3}:end={end:.3},asetpts=PTS-STARTPTS,") } else { String::new() };
        parts.push(format!("[{i}:a:0]{trim}aresample={rate},aformat=sample_fmts=fltp:channel_layouts={layout}[a{i}]"));
        labels.push_str(&format!("[a{i}]"));
    }
    let mut chain = vec![];
    if ranges.len() > 1 {
        chain.push(format!("concat=n={}:v=0:a=1", ranges.len()));
    } else {
        chain.push("anull".to_string());
    }
    if opts.denoise {
        // FFT denoiser tuned gently: removes steady hiss/hum (fans, room
        // tone) without the underwater artefacts of aggressive settings.
        chain.push("afftdn=nr=12:nf=-40:tn=1".to_string());
    }
    if (opts.speed - 1.0).abs() > 1e-6 {
        chain.push(format!("atempo={}", opts.speed));
    }
    if opts.fade_in > 0.0 {
        chain.push(format!("afade=t=in:d={}", opts.fade_in));
    }
    if opts.fade_out > 0.0 && out_duration > opts.fade_out {
        chain.push(format!("afade=t=out:st={:.3}:d={}", out_duration - opts.fade_out, opts.fade_out));
    }
    format!("{};{labels}{}", parts.join(";"), chain.join(","))
}

/// Streaming-service style targets: -1 dBTP ceiling, LRA left wide so
/// music keeps its dynamics.
fn loudnorm_filter(target: f64, measured: Option<&Value>) -> String {
    let base = format!("loudnorm=I={target}:TP=-1.0:LRA=20");
    match measured {
        None => format!("{base}:print_format=json"),
        Some(m) => format!(
            "{base}:measured_I={}:measured_TP={}:measured_LRA={}:measured_thresh={}:offset={}:linear=true",
            m["input_i"].as_str().unwrap_or("0"),
            m["input_tp"].as_str().unwrap_or("0"),
            m["input_lra"].as_str().unwrap_or("0"),
            m["input_thresh"].as_str().unwrap_or("-70"),
            m["target_offset"].as_str().unwrap_or("0"),
        ),
    }
}

/// loudnorm prints its measurement as a JSON object at the end of stderr.
fn parse_loudnorm(stderr: &str) -> Option<Value> {
    let start = stderr.rfind("{\n").or_else(|| stderr.rfind('{'))?;
    let end = stderr[start..].find('}')? + start + 1;
    let v: Value = serde_json::from_str(&stderr[start..end]).ok()?;
    // Silence measures as "-inf"; normalising it would divide by nothing.
    v["input_i"].as_str().filter(|s| s.parse::<f64>().is_ok_and(f64::is_finite))?;
    Some(v)
}

/// Keep range from silencedetect's log: drop leading silence that starts at
/// 0 and trailing silence that runs to the end. Silence in the middle stays
/// (a pause in speech or a quiet passage in music is content).
fn trim_bounds(log: &str, duration: f64) -> (f64, f64) {
    let mut spans: Vec<(f64, Option<f64>)> = vec![];
    for line in log.lines() {
        if let Some(v) = field(line, "silence_start: ") {
            spans.push((v, None));
        } else if let Some(v) = field(line, "silence_end: ")
            && let Some(last) = spans.last_mut()
        {
            last.1 = Some(v);
        }
    }
    let mut start = 0.0;
    let mut end = duration;
    if let Some((s, Some(e))) = spans.first()
        && *s <= 0.05
    {
        start = (e - SILENCE_PAD_S).max(0.0);
    }
    if let Some((s, e)) = spans.last()
        && *s > start
        && e.is_none_or(|e| e >= duration - 0.05)
    {
        end = (s + SILENCE_PAD_S).min(duration);
    }
    // All silent, or nothing worth keeping: leave the file as it is.
    if end - start < 0.2 { (0.0, duration) } else { (start, end) }
}

fn field(line: &str, key: &str) -> Option<f64> {
    let rest = &line[line.find(key)? + key.len()..];
    rest.split(|c: char| c.is_whitespace() || c == '|').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_leading_and_trailing_silence_only() {
        let log = "\
[silencedetect @ 0x1] silence_start: 0
[silencedetect @ 0x1] silence_end: 2.5 | silence_duration: 2.5
[silencedetect @ 0x1] silence_start: 30
[silencedetect @ 0x1] silence_end: 31 | silence_duration: 1
[silencedetect @ 0x1] silence_start: 55.2
";
        let (s, e) = trim_bounds(log, 60.0);
        assert!((s - 2.4).abs() < 1e-9 && (e - 55.3).abs() < 1e-9, "{s} {e}");
    }

    #[test]
    fn no_silence_keeps_everything() {
        assert_eq!(trim_bounds("", 10.0), (0.0, 10.0));
        let mid = "silence_start: 4\nsilence_end: 5 | silence_duration: 1\n";
        assert_eq!(trim_bounds(mid, 10.0), (0.0, 10.0));
    }

    #[test]
    fn fully_silent_file_is_left_alone() {
        assert_eq!(trim_bounds("silence_start: 0\n", 10.0), (0.0, 10.0));
    }

    #[test]
    fn parses_loudnorm_json() {
        let log = "frame stuff\n[Parsed_loudnorm_0 @ 0x1] \n{\n\t\"input_i\" : \"-23.51\",\n\t\"input_tp\" : \"-5.02\",\n\t\"input_lra\" : \"7.80\",\n\t\"input_thresh\" : \"-34.0\",\n\t\"target_offset\" : \"0.31\"\n}\n";
        let v = parse_loudnorm(log).unwrap();
        assert_eq!(v["input_i"], "-23.51");
        assert!(parse_loudnorm("{\n\"input_i\" : \"-inf\"\n}").is_none());
    }

    #[test]
    fn join_graph_concats_in_order() {
        #[rustfmt::skip]
        let opts = AudioOpts {
            format: AudioFormat::Mp3, bitrate: 320, normalize: None, trim_silence: false,
            denoise: false, mono: true, speed: 1.5, fade_in: 0.0, fade_out: 2.0,
        };
        let g = filter_graph(&opts, &[(0.0, 10.0), (0.0, 20.0)], 44_100, 20.0);
        assert!(g.contains("[a0][a1]concat=n=2:v=0:a=1,atempo=1.5,afade=t=out:st=18.000:d=2"), "{g}");
        assert!(g.contains("channel_layouts=mono"));
    }
}
