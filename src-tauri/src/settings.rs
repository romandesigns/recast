//! Persistent settings: where converted files go.
//!
//! By default recast keeps its own folder, `Documents\recast`. The
//! installer creates it (windows/hooks.nsh); the app re-creates it on
//! launch in case it was deleted since. The user can point output at any
//! other folder, or back next to the originals, and the choice is saved
//! in `settings.json` under the app's config dir, not in the webview's
//! storage, which is easy to lose on a reinstall.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    /// A folder the user picked; `None` means recast's own folder.
    output_dir: Option<String>,
    /// Save each output beside its source instead of in a folder.
    next_to_originals: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputSettings {
    /// Where outputs go now; `None` = next to the originals.
    output_dir: Option<String>,
    /// recast's own folder, for the "reset" option.
    default_dir: String,
}

fn file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_config_dir().map_err(|e| e.to_string())?.join("settings.json"))
}

pub fn default_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().document_dir().map_err(|e| e.to_string())?.join("recast"))
}

fn load(app: &AppHandle) -> Stored {
    file(app)
        .ok()
        .and_then(|f| std::fs::read(f).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save(app: &AppHandle, s: &Stored) -> Result<(), String> {
    let f = file(app)?;
    if let Some(dir) = f.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(f, serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// Resolves the stored choice and makes sure the folder exists.
fn view(app: &AppHandle, s: &Stored) -> Result<OutputSettings, String> {
    let default_dir = default_dir(app)?;
    let output_dir = if s.next_to_originals {
        None
    } else {
        let dir = s.output_dir.as_ref().map(PathBuf::from).unwrap_or_else(|| default_dir.clone());
        std::fs::create_dir_all(&dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        Some(dir.to_string_lossy().into_owned())
    };
    Ok(OutputSettings { output_dir, default_dir: default_dir.to_string_lossy().into_owned() })
}

#[tauri::command]
pub fn get_output_settings(app: AppHandle) -> Result<OutputSettings, String> {
    view(&app, &load(&app))
}

/// `mode`: "default" (recast's folder), "beside" (next to originals), or
/// "folder" with `dir`.
#[tauri::command]
pub fn set_output(app: AppHandle, mode: String, dir: Option<String>) -> Result<OutputSettings, String> {
    let s = match mode.as_str() {
        "default" => Stored::default(),
        "beside" => Stored { next_to_originals: true, ..Default::default() },
        "folder" => Stored { output_dir: Some(dir.ok_or("no folder given")?), next_to_originals: false },
        other => return Err(format!("unknown output mode {other}")),
    };
    let v = view(&app, &s)?;
    save(&app, &s)?;
    Ok(v)
}
