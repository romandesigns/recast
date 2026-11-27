//! ffprobe wrapper and thumbnails.

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::tools;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaInfo {
    /// Seconds; 0 for still images.
    pub duration: f64,
    /// Display dimensions, i.e. after applying rotation metadata. Phones
    /// record portrait video as landscape frames plus a 90° tag, and ffmpeg
    /// autorotates on decode, so every size decision has to use these.
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub size_bytes: u64,
    /// Whole-file bitrate, when ffprobe reports one.
    pub bitrate_kbps: Option<u32>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub has_audio: bool,
    pub has_alpha: bool,
    /// Of the first audio stream; 0 when there is none.
    #[serde(default)]
    pub sample_rate: u32,
    #[serde(default)]
    pub channels: u32,
    /// Variable frame rate: the average rate is well below the stream's
    /// base rate (phones drop frames in low light). Anything that steps or
    /// resamples by frames has to treat `fps` as approximate.
    #[serde(default)]
    pub vfr: bool,
}

#[tauri::command]
pub async fn probe_media(path: String) -> Result<MediaInfo, String> {
    probe(&path).await
}

pub async fn probe(path: &str) -> Result<MediaInfo, String> {
    let out = tools::command("ffprobe")
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"])
        .arg(path)
        .output()
        .await
        .map_err(|e| format!("could not run ffprobe: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("not a readable image or video: {}", err.trim()));
    }
    let json: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    Ok(parse_probe(&json))
}

fn parse_probe(json: &Value) -> MediaInfo {
    let streams = json["streams"].as_array().cloned().unwrap_or_default();
    let format = &json["format"];
    let mut info = MediaInfo {
        duration: num(&format["duration"]).unwrap_or(0.0),
        size_bytes: num(&format["size"]).unwrap_or(0.0) as u64,
        bitrate_kbps: num(&format["bit_rate"]).map(|b| (b / 1000.0) as u32),
        ..Default::default()
    };

    // Skip embedded cover art (an MJPEG "video" stream in many MP3/M4A files).
    let video = streams.iter().find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"].as_i64() != Some(1));
    if let Some(v) = video {
        let (w, h) = (v["width"].as_u64().unwrap_or(0) as u32, v["height"].as_u64().unwrap_or(0) as u32);
        let quarter_turn = rotation(v).map(|r| (r.round() as i64).rem_euclid(180) == 90).unwrap_or(false);
        (info.width, info.height) = if quarter_turn { (h, w) } else { (w, h) };
        let (avg, base) = (rate(&v["avg_frame_rate"]), rate(&v["r_frame_rate"]));
        info.fps = avg.or(base).unwrap_or(0.0);
        info.vfr = matches!((avg, base), (Some(a), Some(b)) if (b - a).abs() / b > 0.05);
        info.video_codec = v["codec_name"].as_str().map(str::to_string);
        // VP8/VP9 WebM carries alpha as side data: pix_fmt says yuv420p and
        // only the `alpha_mode` tag tells (and libvpx must decode it).
        info.has_alpha = v["pix_fmt"].as_str().is_some_and(pix_fmt_has_alpha) || v["tags"]["alpha_mode"].as_str() == Some("1");
    }
    if let Some(a) = streams.iter().find(|s| s["codec_type"] == "audio") {
        info.has_audio = true;
        info.audio_codec = a["codec_name"].as_str().map(str::to_string);
        info.sample_rate = num(&a["sample_rate"]).unwrap_or(0.0) as u32;
        info.channels = a["channels"].as_u64().unwrap_or(0) as u32;
    }
    info
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.parse().ok())
}

/// "30000/1001" → 29.97. "0/0" (unknown) → None.
fn rate(v: &Value) -> Option<f64> {
    let (n, d) = v.as_str()?.split_once('/')?;
    let (n, d): (f64, f64) = (n.parse().ok()?, d.parse().ok()?);
    (d > 0.0 && n > 0.0).then_some(n / d)
}

/// Display-matrix side data (current ffmpeg) or the legacy `rotate` tag.
fn rotation(stream: &Value) -> Option<f64> {
    stream["side_data_list"]
        .as_array()
        .and_then(|list| list.iter().find_map(|sd| num(&sd["rotation"])))
        .or_else(|| num(&stream["tags"]["rotate"]))
}

/// pal8 counts: GIF and palette PNG carry transparency in the palette.
fn pix_fmt_has_alpha(fmt: &str) -> bool {
    fmt == "pal8" || ["rgba", "bgra", "argb", "abgr", "yuva", "gbrap", "ya8", "ya16", "rgba64", "bgra64"].iter().any(|p| fmt.starts_with(p))
}

/// A small JPEG preview as a data URL. `at` seeks into a video so the
/// preview isn't the (often black) first frame.
#[tauri::command]
#[rustfmt::skip]
pub async fn thumbnail(path: String, at: Option<f64>) -> Result<String, String> {
    let mut cmd = tools::command("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error"]);
    if let Some(t) = at.filter(|t| *t > 0.0) {
        cmd.args(["-ss", &format!("{t:.2}")]);
    }
    let out = cmd
        .arg("-i")
        .arg(&path)
        .args([
            "-frames:v", "1",
            "-vf", "scale=160:160:force_original_aspect_ratio=increase,crop=160:160",
            "-f", "image2pipe", "-c:v", "mjpeg", "-q:v", "5", "-",
        ])
        .output()
        .await
        .map_err(|e| e.to_string())?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err("no preview".into());
    }
    Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(&out.stdout)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn portrait_phone_video_swaps_dimensions() {
        let probe = json!({
            "streams": [
                {"codec_type": "video", "codec_name": "h264", "width": 1920, "height": 1080,
                 "avg_frame_rate": "30000/1001", "pix_fmt": "yuv420p",
                 "side_data_list": [{"side_data_type": "Display Matrix", "rotation": -90}]},
                {"codec_type": "audio", "codec_name": "aac"}
            ],
            "format": {"duration": "61.5", "size": "80000000", "bit_rate": "10406504"}
        });
        let info = parse_probe(&probe);
        assert_eq!((info.width, info.height), (1080, 1920));
        assert!((info.fps - 29.97).abs() < 0.01);
        assert!(info.has_audio && !info.has_alpha);
        assert_eq!(info.bitrate_kbps, Some(10406));
    }

    #[test]
    fn webm_alpha_and_variable_frame_rate() {
        let probe = json!({
            "streams": [{"codec_type": "video", "codec_name": "vp9", "width": 640, "height": 360,
                         "avg_frame_rate": "24/1", "r_frame_rate": "24/1", "pix_fmt": "yuv420p",
                         "tags": {"alpha_mode": "1"}}],
            "format": {"duration": "3"}
        });
        let info = parse_probe(&probe);
        assert!(info.has_alpha && !info.vfr);

        let phone = json!({
            "streams": [{"codec_type": "video", "codec_name": "hevc", "width": 1920, "height": 1080,
                         "avg_frame_rate": "1811/76", "r_frame_rate": "30/1", "pix_fmt": "yuv420p"}],
            "format": {"duration": "3"}
        });
        assert!(parse_probe(&phone).vfr);
    }

    #[test]
    fn cover_art_is_not_video() {
        let probe = json!({
            "streams": [
                {"codec_type": "audio", "codec_name": "mp3"},
                {"codec_type": "video", "codec_name": "mjpeg", "width": 500, "height": 500,
                 "disposition": {"attached_pic": 1}}
            ],
            "format": {"duration": "200"}
        });
        assert_eq!(parse_probe(&probe).width, 0);
    }
}
