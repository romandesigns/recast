//! Reading and editing song tags (title, artist, album, cover art, …).
//!
//! lofty (MIT/Apache-2.0, pure Rust, actively released) writes tags in
//! place, so the audio itself is never touched or re-encoded. One API
//! covers ID3v2 (MP3, WAV, AIFF), Vorbis comments (FLAC, OGG, Opus), MP4
//! atoms (M4A, and MP4 video) and APE. Tags are edited through lofty's
//! generic `ItemKey`s, which it maps to each format's own field names.

use std::path::Path;

use base64::Engine;
use lofty::config::WriteOptions;
use lofty::file::TaggedFileExt;
use lofty::picture::{Picture, PictureType};
use lofty::tag::{ItemKey, Tag, TagExt};
use serde::{Deserialize, Serialize};

/// The editable fields, in form order. Keys are the camelCase names the
/// frontend uses in both directions.
const FIELDS: &[(&str, ItemKey)] = &[
    ("title", ItemKey::TrackTitle),
    ("artist", ItemKey::TrackArtist),
    ("album", ItemKey::AlbumTitle),
    ("albumArtist", ItemKey::AlbumArtist),
    ("genre", ItemKey::Genre),
    ("year", ItemKey::RecordingDate),
    ("track", ItemKey::TrackNumber),
    ("trackTotal", ItemKey::TrackTotal),
    ("disc", ItemKey::DiscNumber),
    ("composer", ItemKey::Composer),
    ("comment", ItemKey::Comment),
];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tags {
    /// field name → value; absent fields are simply missing.
    fields: std::collections::BTreeMap<String, String>,
    /// Front cover as a data URL.
    cover: Option<String>,
    /// e.g. "ID3v2", so it's clear what will be written.
    tag_type: String,
}

#[tauri::command]
pub async fn read_tags(path: String) -> Result<Tags, String> {
    tauri::async_runtime::spawn_blocking(move || read(&path)).await.map_err(|e| e.to_string())?
}

fn read(path: &str) -> Result<Tags, String> {
    let file = lofty::read_from_path(path).map_err(|e| e.to_string())?;
    let tag_type = format!("{:?}", file.primary_tag_type());
    let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else {
        return Ok(Tags { fields: Default::default(), cover: None, tag_type });
    };
    let mut fields = std::collections::BTreeMap::new();
    for (name, key) in FIELDS {
        let value = tag.get_string(*key).or_else(|| (*name == "year").then(|| tag.get_string(ItemKey::Year)).flatten());
        if let Some(v) = value.filter(|v| !v.trim().is_empty()) {
            fields.insert(name.to_string(), v.to_string());
        }
    }
    let cover = tag
        .pictures()
        .iter()
        .find(|p| p.pic_type() == PictureType::CoverFront)
        .or_else(|| tag.pictures().first())
        .map(|p| {
            let mime = p.mime_type().map(|m| m.as_str().to_string()).unwrap_or_else(|| "image/jpeg".into());
            format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(p.data()))
        });
    Ok(Tags { fields, cover, tag_type })
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum CoverChange {
    /// Use this image file (JPEG/PNG) as the front cover.
    Set { path: String },
    Remove,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagPatch {
    /// Only fields present here change. An empty string clears the field;
    /// anything else replaces it. That's what makes bulk edits safe: set
    /// the album on twenty songs without touching their titles.
    pub fields: std::collections::HashMap<String, String>,
    pub cover: Option<CoverChange>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteResult {
    path: String,
    error: Option<String>,
}

/// Applies one patch to every file. Each file succeeds or fails on its
/// own; one unreadable file doesn't stop the rest.
#[tauri::command]
pub async fn write_tags(paths: Vec<String>, patch: TagPatch) -> Result<Vec<WriteResult>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let picture = match &patch.cover {
            Some(CoverChange::Set { path }) => Some(load_picture(path)?),
            _ => None,
        };
        Ok(paths
            .into_iter()
            .map(|path| {
                let error = write(&path, &patch, picture.as_ref()).err();
                WriteResult { path, error }
            })
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Copies every tag field and picture from `src` onto `dst`, translated to
/// `dst`'s own tag format.
///
/// Conversions call this instead of relying on ffmpeg's `-map_metadata`:
/// that only carries container-level tags, so it drops everything from
/// Opus/OGG (whose tags live on the stream), and the cover art never
/// survives an audio-only filter graph. Measured: Opus → MP3 came out with
/// no tags at all, and no conversion kept its cover.
pub fn copy_tags(src: &Path, dst: &Path) -> Result<(), String> {
    let from = lofty::read_from_path(src).map_err(|e| e.to_string())?;
    let Some(tag) = from.primary_tag().or_else(|| from.first_tag()) else { return Ok(()) };
    let tag_type = lofty::read_from_path(dst).map_err(|e| e.to_string())?.primary_tag_type();
    let mut copy = tag.clone();
    copy.re_map(tag_type);
    copy.save_to_path(dst, WriteOptions::default()).map_err(|e| e.to_string())
}

fn load_picture(path: &str) -> Result<Picture, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("cover image: {e}"))?;
    let mut pic = Picture::from_reader(&mut f).map_err(|e| format!("cover image must be a JPEG or PNG ({e})"))?;
    pic.set_pic_type(PictureType::CoverFront);
    Ok(pic)
}

fn write(path: &str, patch: &TagPatch, picture: Option<&Picture>) -> Result<(), String> {
    let mut file = lofty::read_from_path(path).map_err(|e| e.to_string())?;
    let tag_type = file.primary_tag_type();
    if file.tag(tag_type).is_none() {
        // No tag of the format's preferred kind yet: start one, seeded from
        // any other tag present (e.g. an MP3 with only ID3v1) so its
        // existing values carry over instead of vanishing.
        let seeded = match file.first_tag() {
            Some(other) => {
                let mut t = other.clone();
                t.re_map(tag_type);
                t
            }
            None => Tag::new(tag_type),
        };
        file.insert_tag(seeded);
    }
    let tag = file.tag_mut(tag_type).expect("inserted above");

    for (name, key) in FIELDS {
        let Some(value) = patch.fields.get(*name) else { continue };
        let value = value.trim();
        tag.remove_key(*key);
        if *name == "year" {
            tag.remove_key(ItemKey::Year);
        }
        if !value.is_empty() {
            tag.insert_text(*key, value.to_string());
        }
    }
    match &patch.cover {
        Some(CoverChange::Remove) => tag.remove_picture_type(PictureType::CoverFront),
        Some(CoverChange::Set { .. }) => {
            tag.remove_picture_type(PictureType::CoverFront);
            if let Some(p) = picture {
                tag.push_picture(p.clone());
            }
        }
        None => {}
    }
    tag.save_to_path(path, WriteOptions::default()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Round trip on a real MP3 made by ffmpeg: bulk-style patch sets some
    /// fields, clears one, leaves the rest alone, and the audio survives.
    #[test]
    fn patch_sets_clears_and_leaves_fields() {
        let dir = std::env::temp_dir().join("recast-tags-test");
        std::fs::create_dir_all(&dir).unwrap();
        let mp3 = dir.join("t.mp3");
        let ok = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=d=1", "-metadata", "title=Old", "-metadata", "genre=Pop", "-metadata", "artist=Someone"])
            .arg(&mp3)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            eprintln!("ffmpeg unavailable, skipping");
            return;
        }
        let before = std::fs::metadata(&mp3).unwrap().len();
        let path = mp3.to_string_lossy().to_string();
        let fields = [("album", "New Album"), ("year", "2024"), ("genre", ""), ("track", "3")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        write(&path, &TagPatch { fields, cover: None }, None).unwrap();

        let t = read(&path).unwrap();
        assert_eq!(t.fields.get("title").map(String::as_str), Some("Old"), "untouched");
        assert_eq!(t.fields.get("artist").map(String::as_str), Some("Someone"));
        assert_eq!(t.fields.get("album").map(String::as_str), Some("New Album"));
        assert_eq!(t.fields.get("year").map(String::as_str), Some("2024"));
        assert_eq!(t.fields.get("track").map(String::as_str), Some("3"));
        assert!(!t.fields.contains_key("genre"), "cleared");
        // Audio is untouched: only the tag grew or shrank.
        let after = std::fs::metadata(&mp3).unwrap().len();
        assert!((after as i64 - before as i64).abs() < 4096);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
