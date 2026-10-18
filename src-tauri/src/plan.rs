//! Fitting a video into ONE file under a size limit, looking as good as
//! that limit allows.
//!
//! The size limit fixes the bitrate: bits available ÷ duration. What's left
//! to choose is how to spend them. Each resolution has a *quality floor*,
//! the H.264 bitrate below which it visibly breaks into blocks. Spreading
//! too few bits over 1080p gives a blocky 1080p, while the same bits on
//! 720p give a clean 720p, which looks better on a phone. So the planner
//! walks down a resolution ladder from the user's cap and takes the first
//! rung whose floor fits the budget.
//!
//! Splitting into several files was tried first (each part kept the 1080p
//! floor) and removed at the user's request (2026-10-18): one file is what
//! they want to send. When even the lowest rung can't reach its floor, the
//! video is still made, and the plan says so (`below_floor`) so the UI can
//! suggest a bigger limit.

use serde::{Deserialize, Serialize};

use crate::media::MediaInfo;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WhatsAppOpts {
    /// Size limit in MB (10^6 bytes — the smaller reading of "MB", so the
    /// file can't miss the limit by a units disagreement).
    pub limit_mb: f64,
    /// Highest short side allowed: 1080 means 1080p for landscape and
    /// 1080-wide portrait alike. 0 = the source's own. Never upscales;
    /// the planner may go lower to keep the picture clean.
    pub short_side: u32,
    /// Drop >30 fps sources to 30. Halves the bits needed for 60 fps
    /// phone footage, which rarely needs 60 fps in a chat.
    pub cap_fps: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub video_kbps: u32,
    pub audio_kbps: u32,
    pub width: u32,
    pub height: u32,
    /// Output frame rate when it is being reduced, otherwise `None`.
    pub fps: Option<f64>,
    pub est_mb: f64,
    /// Resolution was lowered below the cap to keep quality.
    pub downscaled: bool,
    /// Even the lowest rung is under its quality floor: the result will
    /// look poor, and a larger limit is the fix.
    pub below_floor: bool,
}

/// Kept back for MP4 container overhead and encoder overshoot. The encode
/// is also verified afterwards and redone if it still lands over the limit.
const HEADROOM: f64 = 0.96;
const FPS_CAP: f64 = 30.0;
/// Short sides tried, best first. 540p sits between 720p and 480p because
/// the jump between those is large for long videos.
const LADDER: [u32; 6] = [2160, 1440, 1080, 720, 540, 480];
const LOWEST: u32 = 360;
const MIN_VIDEO_KBPS: f64 = 150.0;

/// Bitrate below which H.264 (x264 medium, ~30 fps) visibly degrades at
/// this short-side resolution. Conservative "looks good" values, not
/// "barely watchable" ones.
fn quality_floor_kbps(short: u32, fps: f64) -> f64 {
    let base = match short {
        s if s >= 2160 => 14000.0,
        s if s >= 1440 => 8000.0,
        s if s >= 1080 => 4000.0,
        s if s >= 720 => 2200.0,
        s if s >= 540 => 1500.0,
        s if s >= 480 => 1100.0,
        _ => 700.0,
    };
    if fps > 40.0 { base * 1.5 } else { base }
}

fn even(x: f64) -> u32 {
    (((x / 2.0).round() as u32) * 2).max(2)
}

/// Scale (w, h) so the short side is at most `cap`, keeping aspect and even
/// dimensions (yuv420p requires both to be even).
pub fn fit_short_side(w: u32, h: u32, cap: u32) -> (u32, u32) {
    let short = w.min(h);
    if short <= cap || cap == 0 {
        return (even(w as f64), even(h as f64));
    }
    let scale = cap as f64 / short as f64;
    (even(w as f64 * scale), even(h as f64 * scale))
}

pub fn whatsapp(info: &MediaInfo, opts: &WhatsAppOpts) -> Result<Plan, String> {
    if info.width == 0 || info.height == 0 {
        return Err("no video stream".into());
    }
    if info.duration <= 0.0 {
        return Err("unknown duration".into());
    }
    if opts.limit_mb < 1.0 {
        return Err("size limit must be at least 1 MB".into());
    }

    let fps_reduced = opts.cap_fps && info.fps > FPS_CAP + 0.5;
    let out_fps = if fps_reduced { FPS_CAP } else { info.fps };

    // Kilobits per second the whole file may average.
    let budget = opts.limit_mb * 8000.0 * HEADROOM / info.duration;
    // Audio gives way only when the budget is genuinely tight.
    let audio = if !info.has_audio {
        0.0
    } else if budget >= 1000.0 {
        128.0
    } else if budget >= 400.0 {
        96.0
    } else {
        64.0
    };
    let video_budget = budget - audio;
    // Below this even 360p is mush; refuse rather than promise a file that
    // either looks like noise or cannot reach the limit at all.
    if video_budget < MIN_VIDEO_KBPS {
        let need = (MIN_VIDEO_KBPS + audio) * info.duration / (8000.0 * HEADROOM);
        return Err(format!("too long for {} MB: needs at least {need:.0} MB", opts.limit_mb));
    }
    // Re-encoding can't add detail the source never had: never spend more
    // than the source did, and treat a lean source's own bitrate as enough.
    let source_video = info.bitrate_kbps.map(|b| b as f64 - audio).filter(|b| *b > 100.0);

    let source_short = info.width.min(info.height);
    let cap = if opts.short_side == 0 { source_short } else { opts.short_side.min(source_short) };
    let rungs: Vec<u32> = std::iter::once(cap).chain(LADDER.into_iter().filter(|r| *r < cap)).chain([LOWEST]).collect();

    let mut chosen = None;
    for &short in &rungs {
        let mut floor = quality_floor_kbps(short, out_fps);
        if let Some(src) = source_video {
            floor = floor.min(src);
        }
        if video_budget >= floor {
            chosen = Some((short, floor));
            break;
        }
    }
    let below_floor = chosen.is_none();
    let (short, floor) = chosen.unwrap_or((LOWEST.min(cap), quality_floor_kbps(LOWEST, out_fps)));

    // Don't bloat a short clip to fill a big limit: twice the floor is
    // already visually transparent.
    let mut video = video_budget.min(floor * 2.0);
    if let Some(src) = source_video {
        video = video.min(src);
    }

    let (width, height) = fit_short_side(info.width, info.height, short);
    Ok(Plan {
        video_kbps: video.round() as u32,
        audio_kbps: audio as u32,
        width,
        height,
        fps: fps_reduced.then_some(FPS_CAP),
        est_mb: (video + audio) * info.duration / 8000.0,
        downscaled: short < cap,
        below_floor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(duration: f64, w: u32, h: u32, fps: f64, kbps: Option<u32>) -> MediaInfo {
        MediaInfo { duration, width: w, height: h, fps, has_audio: true, bitrate_kbps: kbps, ..Default::default() }
    }

    fn opts(limit_mb: f64, short_side: u32) -> WhatsAppOpts {
        WhatsAppOpts { limit_mb, short_side, cap_fps: true }
    }

    #[test]
    fn short_clip_keeps_resolution_and_is_not_bloated() {
        let p = whatsapp(&clip(20.0, 1920, 1080, 30.0, Some(12_000)), &opts(100.0, 1080)).unwrap();
        assert_eq!((p.width, p.height, p.downscaled), (1920, 1080, false));
        assert_eq!(p.video_kbps, 8000, "capped at 2x floor, not the whole 100 MB budget");
    }

    #[test]
    fn long_video_is_one_file_at_a_lower_resolution() {
        // The reported case: ~1.5 GB, ~25 minutes of 1080p. Into 500 MB:
        // ~2.5 Mbps total, enough for a clean 720p but not 1080p.
        let p = whatsapp(&clip(1500.0, 1920, 1080, 30.0, Some(8000)), &opts(500.0, 1080)).unwrap();
        assert_eq!((p.width, p.height), (1280, 720), "{p:?}");
        assert!(p.downscaled && !p.below_floor);
        assert!(p.est_mb <= 500.0 * HEADROOM + 0.01, "fits in one file: {p:?}");
    }

    #[test]
    fn long_video_into_small_limit_warns() {
        // Same video into 100 MB: ~512 kbps total, under even 360p's floor.
        let p = whatsapp(&clip(1500.0, 1920, 1080, 30.0, Some(8000)), &opts(100.0, 1080)).unwrap();
        assert_eq!(p.height, 360);
        assert!(p.below_floor);
        assert!(p.est_mb <= 100.0 * HEADROOM + 0.01, "{p:?}");
    }

    #[test]
    fn impossible_limit_is_refused_with_the_size_needed() {
        // Two hours into 16 MB is ~17 kbps: no encoder can make that.
        let e = whatsapp(&clip(7200.0, 1920, 1080, 30.0, None), &opts(16.0, 1080)).unwrap_err();
        assert!(e.contains("needs at least"), "{e}");
    }

    #[test]
    fn two_gb_limit_keeps_full_quality() {
        let p = whatsapp(&clip(1500.0, 1920, 1080, 30.0, Some(8000)), &opts(2000.0, 1080)).unwrap();
        assert_eq!(p.height, 1080);
        assert!(!p.downscaled && !p.below_floor);
    }

    #[test]
    fn portrait_caps_the_short_side() {
        let p = whatsapp(&clip(10.0, 2160, 3840, 30.0, None), &opts(16.0, 720)).unwrap();
        assert_eq!((p.width, p.height), (720, 1280));
    }

    #[test]
    fn never_upscales() {
        assert_eq!(fit_short_side(640, 360, 1080), (640, 360));
        assert_eq!(fit_short_side(853, 480, 1080), (854, 480), "odd widths round to even");
    }

    #[test]
    fn sixty_fps_is_capped_when_asked() {
        let p = whatsapp(&clip(10.0, 1920, 1080, 59.94, None), &opts(16.0, 1080)).unwrap();
        assert_eq!(p.fps, Some(30.0));
        let p = whatsapp(&clip(10.0, 1920, 1080, 59.94, None), &WhatsAppOpts { cap_fps: false, ..opts(16.0, 1080) }).unwrap();
        assert_eq!(p.fps, None);
    }

    #[test]
    fn lean_source_is_not_downscaled_for_nothing() {
        // A 1080p screen recording at 1.5 Mbps already fits 100 MB as-is.
        let p = whatsapp(&clip(500.0, 1920, 1080, 30.0, Some(1500)), &opts(100.0, 1080)).unwrap();
        assert_eq!(p.height, 1080);
        assert!(p.video_kbps <= 1500 - 128);
    }

    #[test]
    fn rejects_stills() {
        assert!(whatsapp(&clip(0.0, 100, 100, 0.0, None), &opts(16.0, 1080)).is_err());
    }
}
