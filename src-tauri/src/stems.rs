//! Stem separation (vocals / drums / bass / …) via python-audio-separator.
//!
//! Why this and not something in-process: accurate separation needs a
//! neural model on the GPU, and the best open models (BS-/Mel-Band
//! RoFormer, Demucs v4) live in the PyTorch ecosystem. audio-separator is
//! MIT-licensed, actively released, and runs both families from one API.
//! Demucs on its own was the alternative, but Meta archived its repo in
//! January 2025 and the author's fork is maintained only lightly.
//!
//! The Python side is an isolated venv recast owns
//! (`%LOCALAPPDATA%\io.wavystack.recast\stems-env`), never the user's own Python. It is
//! optional: installed on demand from the Audio tab, about 3 GB with CUDA.
//! Python 3.10–3.13 only: `diffq-fixed` (a Demucs dependency) has no
//! 3.14 wheel and does not build from source without MSVC.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager, State};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio_util::sync::CancellationToken;

use crate::audio::AudioFormat;
use crate::run::{self, CANCELED, Jobs, Stage};
use crate::{args, media, tools};

const AUDIO_SEPARATOR: &str = "audio-separator[gpu]==0.47.0";
const SCRIPT: &str = include_str!("separate.py");

/// Which split to produce. The models behind each (chosen by published
/// SDR, one pass or two) are decided in separate.py's docstring.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StemModel {
    /// Vocals + instrumental.
    Vocals,
    /// Vocals, drums, bass, other.
    Four,
    /// The four plus guitar and piano.
    Six,
}

impl StemModel {
    fn mode(self) -> &'static str {
        match self {
            Self::Vocals => "vocals",
            Self::Four => "four",
            Self::Six => "six",
        }
    }
}

fn base_dir(app: &AppHandle) -> Result<PathBuf, String> {
    // The app data dir (%LOCALAPPDATA%\io.wavystack.recast), not
    // %LOCALAPPDATA%\recast: that is the installer's default *install* dir,
    // and ~3 GB of Python must not share a lifecycle with the program files.
    app.path().app_local_data_dir().map_err(|e| e.to_string())
}

fn python(base: &Path) -> PathBuf {
    if cfg!(windows) { base.join("stems-env/Scripts/python.exe") } else { base.join("stems-env/bin/python") }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StemsStatus {
    installed: bool,
    /// GPU name when CUDA is usable; `None` means separation runs on the
    /// CPU (works, but several times slower).
    gpu: Option<String>,
}

#[tauri::command]
pub async fn stems_status(app: AppHandle) -> Result<StemsStatus, String> {
    let py = python(&base_dir(&app)?);
    if !py.exists() {
        return Ok(StemsStatus { installed: false, gpu: None });
    }
    let out = tools::command_path(&py)
        .args(["-c", "import torch, audio_separator; print(torch.cuda.get_device_name(0) if torch.cuda.is_available() else '')"])
        .output()
        .await
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Ok(StemsStatus { installed: false, gpu: None });
    }
    let gpu = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok(StemsStatus { installed: true, gpu: (!gpu.is_empty()).then_some(gpu) })
}

/// Creates the venv and installs PyTorch + audio-separator. Progress is
/// reported per step (pip has no machine-readable progress).
#[tauri::command]
pub async fn stems_install(app: AppHandle, jobs: State<'_, Jobs>, id: String) -> Result<(), String> {
    let token = jobs.register(&id);
    let result = install(&app, &token, &id).await;
    jobs.finish(&id);
    result
}

async fn install(app: &AppHandle, token: &CancellationToken, id: &str) -> Result<(), String> {
    let base = base_dir(app)?;
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let env = base.join("stems-env");
    let step = |n: f64, label: &str| Stage { app, id, token, duration: 0.0, offset: n / 3.0, weight: 1.0 / 3.0, label }.report(0.0);

    step(0.0, "Creating Python environment");
    let mut created = false;
    for v in ["3.13", "3.12", "3.11", "3.10"] {
        let (prog, mut a): (String, Vec<OsString>) = if cfg!(windows) {
            ("py".into(), args![format!("-{v}")])
        } else {
            (format!("python{v}"), vec![])
        };
        a.extend(args!["-m", "venv", &env]);
        if setup_step(&prog, a, token).await.is_ok() {
            created = true;
            break;
        }
    }
    if !created {
        return Err("Stem separation needs Python 3.10–3.13 (3.14 is not supported yet). Install Python 3.13 from python.org and try again.".into());
    }
    let py = python(&base);

    // CUDA wheels only when an NVIDIA driver is present; otherwise the
    // default index gives the CPU build.
    step(1.0, "Installing PyTorch (large download)");
    let nvidia = tools::command_path("nvidia-smi").output().await.is_ok_and(|o| o.status.success());
    let mut a = args!["-m", "pip", "install", "--upgrade", "torch"];
    if nvidia {
        a.extend(args!["--index-url", "https://download.pytorch.org/whl/cu130"]);
    }
    setup_step(&py, a, token).await?;

    step(2.0, "Installing audio-separator");
    let pkg = if nvidia { AUDIO_SEPARATOR.to_string() } else { AUDIO_SEPARATOR.replace("[gpu]", "[cpu]") };
    // audioread: imported by audio-separator 0.47 but not declared (newer
    // librosa stopped pulling it in), so the import fails without it.
    setup_step(&py, args!["-m", "pip", "install", pkg, "audioread"], token).await?;
    Stage { app, id, token, duration: 0.0, offset: 0.0, weight: 1.0, label: "Installed" }.report(1.0);
    Ok(())
}

/// Runs a setup command to completion, cancellable, with the tail of its
/// stderr as the error.
async fn setup_step(program: impl AsRef<std::ffi::OsStr>, a: Vec<OsString>, token: &CancellationToken) -> Result<(), String> {
    let child = tools::command_path(program)
        .args(a).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let out = tokio::select! {
        _ = token.cancelled() => return Err(CANCELED.into()),
        o = child.wait_with_output() => o.map_err(|e| e.to_string())?,
    };
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    Err(err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("setup step failed").to_string())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StemJob {
    pub id: String,
    pub input: String,
    pub model: StemModel,
    pub format: AudioFormat,
    pub bitrate: u32,
    pub out_dir: Option<String>,
}

#[tauri::command]
pub async fn separate_stems(app: AppHandle, jobs: State<'_, Jobs>, job: StemJob) -> Result<Vec<String>, String> {
    let token = jobs.register(&job.id);
    let work = std::env::temp_dir().join(format!("recast-stems-{}", job.id));
    let result = separate(&app, &token, &job, &work).await;
    let _ = std::fs::remove_dir_all(&work);
    jobs.finish(&job.id);
    result
}

/// Separation takes this share of the progress bar; encoding the stems
/// to the chosen format takes the rest.
const SEPARATE_WEIGHT: f64 = 0.9;

async fn separate(app: &AppHandle, token: &CancellationToken, job: &StemJob, work: &Path) -> Result<Vec<String>, String> {
    let base = base_dir(app)?;
    let py = python(&base);
    if !py.exists() {
        return Err("stem separation is not installed".into());
    }
    let info = media::probe(&job.input).await?;
    if !info.has_audio {
        return Err("this file has no audio".into());
    }
    std::fs::create_dir_all(work).map_err(|e| e.to_string())?;
    let script = base.join("separate.py");
    std::fs::write(&script, SCRIPT).map_err(|e| e.to_string())?;

    // Decoded to 44.1 kHz stereo float WAV first: that is the rate the
    // models were trained at (they'd resample internally anyway, and the
    // stem arithmetic in separate.py needs every file at one rate), soxr is
    // a better resampler than the separator's, and it lets video files and
    // any codec ffmpeg reads go through the same path.
    let source = work.join("source.wav");
    let stage = Stage { app, id: &job.id, token, duration: info.duration, offset: 0.0, weight: 0.02, label: "Preparing" };
    run::ffmpeg(&stage, args![
        "-i", &job.input, "-map", "0:a:0",
        "-af", "aresample=44100:resampler=soxr:precision=28", "-ac", "2", "-c:a", "pcm_f32le", &source,
    ]).await?;

    let mut child = tools::command_path(&py)
        .arg(&script)
        .args(args![
            "--input", &source, "--mode", job.model.mode(),
            "--out-dir", work, "--model-dir", base.join("models"),
        ])
        .env("PYTHONIOENCODING", "utf-8")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start the separator: {e}"))?;
    let stderr = child.stderr.take().expect("piped");
    let errors = tokio::spawn(async move {
        let mut s = String::new();
        let _ = BufReader::new(stderr).read_to_string(&mut s).await;
        s
    });

    let mut files: BTreeMap<String, String> = BTreeMap::new();
    let mut failure = None;
    let mut lines = BufReader::new(child.stdout.take().expect("piped")).lines();
    let read = async {
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(ev) = serde_json::from_str::<Value>(&line) else { continue };
            match ev["event"].as_str() {
                Some("progress") => {
                    let v = ev["value"].as_f64().unwrap_or(0.0);
                    let (label, offset, weight) = if ev["stage"] == "download" {
                        ("Downloading model (first use)", 0.02, 0.0)
                    } else {
                        ("Separating", 0.02, SEPARATE_WEIGHT - 0.02)
                    };
                    Stage { app, id: &job.id, token, duration: 0.0, offset, weight, label }.report(v);
                }
                Some("done") => {
                    if let Some(m) = ev["files"].as_object() {
                        files = m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect();
                    }
                }
                Some("error") => failure = ev["message"].as_str().map(str::to_string),
                _ => {}
            }
        }
    };
    tokio::select! {
        _ = token.cancelled() => {
            let _ = child.kill().await;
            return Err(CANCELED.into());
        }
        _ = read => {}
    }
    let status = child.wait().await.map_err(|e| e.to_string())?;
    if !status.success() || files.is_empty() {
        let tail = errors.await.unwrap_or_default();
        let last = tail.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").to_string();
        return Err(failure.unwrap_or(if last.is_empty() { format!("separator exited with {status}") } else { last }));
    }

    // "<song> stems/<song> - Vocals.flac", one folder per song so a batch
    // doesn't pour dozens of loose files into the source folder.
    let input = Path::new(&job.input);
    let stem_name = input.file_stem().and_then(|s| s.to_str()).unwrap_or("audio");
    let parent = match job.out_dir.as_deref() {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => input.parent().map(Path::to_path_buf).unwrap_or_default(),
    };
    let mut folder = parent.join(format!("{stem_name} stems"));
    let mut n = 2;
    while folder.exists() {
        folder = parent.join(format!("{stem_name} stems ({n})"));
        n += 1;
    }
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;

    let mut outputs = vec![];
    let count = files.len() as f64;
    for (i, (stem, wav)) in files.iter().enumerate() {
        let out = folder.join(format!("{stem_name} - {stem}.{}", job.format.ext()));
        let label = format!("Saving {stem}");
        let w = (1.0 - SEPARATE_WEIGHT) / count;
        let stage = Stage { app, id: &job.id, token, duration: info.duration, offset: SEPARATE_WEIGHT + i as f64 * w, weight: w, label: &label };
        let mut a = args!["-i", wav];
        a.extend(job.format.codec_args(job.bitrate));
        a.push(OsString::from(&out));
        if let Err(e) = run::ffmpeg(&stage, a).await {
            let _ = std::fs::remove_dir_all(&folder);
            return Err(e);
        }
        outputs.push(out.to_string_lossy().into_owned());
    }
    Ok(outputs)
}
