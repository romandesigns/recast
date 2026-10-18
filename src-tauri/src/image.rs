//! Image conversion.

use std::ffi::OsString;
use std::path::Path;

use serde::Deserialize;
use tauri::{AppHandle, State};

use crate::run::{self, Jobs, Stage};
use crate::{args, media, paths};

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    Jpg,
    Png,
    Webp,
    Avif,
    Gif,
    Bmp,
    Tiff,
}

impl ImageFormat {
    fn ext(self) -> &'static str {
        match self {
            Self::Jpg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Avif => "avif",
            Self::Gif => "gif",
            Self::Bmp => "bmp",
            Self::Tiff => "tiff",
        }
    }

    fn keeps_alpha(self) -> bool {
        !matches!(self, Self::Jpg | Self::Bmp)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageJob {
    pub id: String,
    pub input: String,
    pub format: ImageFormat,
    /// 1..=100. Ignored by the lossless formats (PNG, GIF, BMP, TIFF).
    pub quality: u8,
    /// Longest side in pixels; never upscales.
    pub max_dim: Option<u32>,
    pub out_dir: Option<String>,
}

#[tauri::command]
pub async fn convert_image(app: AppHandle, jobs: State<'_, Jobs>, job: ImageJob) -> Result<Vec<String>, String> {
    let token = jobs.register(&job.id);
    let result = convert(&app, &token, &job).await;
    jobs.finish(&job.id);
    result
}

async fn convert(app: &AppHandle, token: &tokio_util::sync::CancellationToken, job: &ImageJob) -> Result<Vec<String>, String> {
    let input = Path::new(&job.input);
    let info = media::probe(&job.input).await?;
    let animated = is_gif(input) && matches!(job.format, ImageFormat::Gif | ImageFormat::Webp);
    let out = paths::output_path(input, job.out_dir.as_deref(), "", job.format.ext());

    let mut args = args!["-i", input];
    let graph = filter_graph(job, info.has_alpha, animated);
    args.extend(args!["-filter_complex", graph, "-map", "[out]"]);
    if !animated {
        args.extend(args!["-frames:v", "1"]);
    }
    args.extend(codec_args(job.format, job.quality, info.has_alpha, animated));
    args.push(OsString::from(&out));

    let stage = Stage { app, id: &job.id, token, duration: 0.0, offset: 0.0, weight: 1.0, label: "Converting" };
    if let Err(e) = run::ffmpeg(&stage, args).await {
        let _ = std::fs::remove_file(&out);
        return Err(e);
    }
    Ok(vec![out.to_string_lossy().into_owned()])
}

fn is_gif(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("gif"))
}

/// Always a `-filter_complex` graph ending in `[out]`, because two of the
/// steps need more than a linear chain.
fn filter_graph(job: &ImageJob, has_alpha: bool, animated: bool) -> String {
    let mut chain = vec![];
    if let Some(max) = job.max_dim.filter(|m| *m > 0) {
        chain.push(format!(
            "scale='min(iw,{max})':'min(ih,{max})':force_original_aspect_ratio=decrease:flags=lanczos"
        ));
    }
    let scaled = if chain.is_empty() { "null".to_string() } else { chain.join(",") };

    if has_alpha && !job.format.keeps_alpha() {
        // JPG/BMP have no alpha channel. Dropping it exposes whatever RGB
        // sits under transparent pixels — usually black — so transparent
        // PNG logos and screenshots come out on a black slab. Composite
        // onto white instead: a white copy of the frame (lutrgb) underneath.
        return format!(
            "[0:v]{scaled},format=rgba,split[fg][bg];[bg]format=rgb24,lutrgb=r=255:g=255:b=255[white];\
             [white][fg]overlay=format=auto,format=rgb24[out]"
        );
    }
    if animated && job.format == ImageFormat::Gif {
        // GIF is 256 colours; a palette built from this image beats the
        // default web-safe one by a wide margin.
        return format!("[0:v]{scaled},split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a[out]");
    }
    if job.format == ImageFormat::Gif {
        return format!("[0:v]{scaled},split[a][b];[a]palettegen[p];[b][p]paletteuse[out]");
    }
    format!("[0:v]{scaled}[out]")
}

fn codec_args(format: ImageFormat, quality: u8, has_alpha: bool, animated: bool) -> Vec<OsString> {
    let q = quality.clamp(1, 100) as u32;
    match format {
        // mjpeg's qscale runs 2 (best) to 31 (worst).
        ImageFormat::Jpg => {
            let qscale = 2 + (100 - q) * 29 / 99;
            let pix = if q >= 90 { "yuvj444p" } else { "yuvj420p" };
            args!["-c:v", "mjpeg", "-q:v", qscale.to_string(), "-pix_fmt", pix, "-update", "1"]
        }
        ImageFormat::Png => args!["-c:v", "png", "-update", "1"],
        ImageFormat::Webp => {
            let codec = if animated { "libwebp_anim" } else { "libwebp" };
            let mut a = args!["-c:v", codec, "-quality", q.to_string()];
            if q == 100 {
                a.extend(args!["-lossless", "1"]);
            }
            if animated {
                a.extend(args!["-loop", "0"]);
            }
            a
        }
        // crf 10 (near-lossless) to 50 (small).
        ImageFormat::Avif => {
            let crf = 10 + (100 - q) * 40 / 99;
            let pix = if has_alpha { "yuva420p" } else { "yuv420p" };
            args!["-c:v", "libaom-av1", "-still-picture", "1", "-crf", crf.to_string(), "-cpu-used", "6", "-pix_fmt", pix]
        }
        ImageFormat::Gif => args!["-c:v", "gif", "-loop", "0"],
        ImageFormat::Bmp => args!["-c:v", "bmp", "-update", "1"],
        ImageFormat::Tiff => args!["-c:v", "tiff", "-compression_algo", "lzw", "-update", "1"],
    }
}
