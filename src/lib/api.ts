// Typed wrappers over the Rust commands in src-tauri/src. Field names are
// the camelCase serde renames there; keep the two in step.
import { invoke } from "@tauri-apps/api/core";

export interface MediaInfo {
  duration: number;
  width: number;
  height: number;
  fps: number;
  sizeBytes: number;
  bitrateKbps: number | null;
  videoCodec: string | null;
  audioCodec: string | null;
  hasAudio: boolean;
  hasAlpha: boolean;
  sampleRate: number;
  channels: number;
  /** Variable frame rate: `fps` is an average. */
  vfr: boolean;
}

export interface Plan {
  videoKbps: number;
  audioKbps: number;
  width: number;
  height: number;
  fps: number | null;
  estMb: number;
  /** Resolution lowered below the cap to keep the picture clean. */
  downscaled: boolean;
  /** Even 360p is under its quality floor: a bigger limit would help. */
  belowFloor: boolean;
}

export type ImageFormat = "jpg" | "png" | "webp" | "avif" | "gif" | "bmp" | "tiff";
export type VideoFormat = "mp4_h264" | "mp4_h265" | "webm_av1" | "mkv_h264" | "mov_h264" | "mp3";
export type Quality = "high" | "balanced" | "small";

export interface WhatsAppOpts {
  limitMb: number;
  shortSide: number;
  capFps: boolean;
}

export type VideoSettings =
  | ({ mode: "whatsapp" } & WhatsAppOpts)
  | { mode: "convert"; format: VideoFormat; quality: Quality; shortSide: number | null };

export interface ImageJob {
  id: string;
  input: string;
  format: ImageFormat;
  quality: number;
  maxDim: number | null;
  outDir: string | null;
}

export interface VideoJob {
  id: string;
  input: string;
  outDir: string | null;
  settings: VideoSettings;
}

export interface ProgressEvent {
  id: string;
  progress: number;
  label: string;
}

/** What a cancelled job rejects with (run::CANCELED). */
export const CANCELED = "canceled";

export const api = {
  toolsStatus: () => invoke<string>("tools_status"),
  probe: (path: string) => invoke<MediaInfo>("probe_media", { path }),
  thumbnail: (path: string, at?: number) => invoke<string>("thumbnail", { path, at: at ?? null }),
  convertImage: (job: ImageJob) => invoke<string[]>("convert_image", { job }),
  planWhatsapp: (info: MediaInfo, opts: WhatsAppOpts) => invoke<Plan>("plan_whatsapp", { info, opts }),
  convertVideo: (job: VideoJob) => invoke<string[]>("convert_video", { job }),
  cancel: (id: string) => invoke<boolean>("cancel_job", { id }),
};

export type AudioFormat = "mp3" | "m4a" | "opus" | "ogg" | "flac" | "wav";
export type StemModel = "vocals" | "four" | "six";

export interface AudioOpts {
  format: AudioFormat;
  /** kbps, for the lossy formats. */
  bitrate: number;
  /** Target LUFS, or null to leave levels alone. */
  normalize: number | null;
  trimSilence: boolean;
  denoise: boolean;
  mono: boolean;
  speed: number;
  fadeIn: number;
  fadeOut: number;
}

export interface AudioJob {
  id: string;
  /** More than one joins them, in order, into one file. */
  inputs: string[];
  outDir: string | null;
  opts: AudioOpts;
}

export interface StemJob {
  id: string;
  input: string;
  model: StemModel;
  format: AudioFormat;
  bitrate: number;
  outDir: string | null;
}

export interface StemsStatus {
  installed: boolean;
  gpu: string | null;
}

export const audioApi = {
  convert: (job: AudioJob) => invoke<string[]>("convert_audio", { job }),
  stemsStatus: () => invoke<StemsStatus>("stems_status"),
  stemsInstall: (id: string) => invoke<void>("stems_install", { id }),
  separate: (job: StemJob) => invoke<string[]>("separate_stems", { job }),
};

/** Tag field names, in form order (tags.rs FIELDS). */
export const TAG_FIELDS = [
  "title",
  "artist",
  "album",
  "albumArtist",
  "genre",
  "year",
  "track",
  "trackTotal",
  "disc",
  "composer",
  "comment",
] as const;
export type TagField = (typeof TAG_FIELDS)[number];

export interface Tags {
  fields: Partial<Record<TagField, string>>;
  cover: string | null;
  tagType: string;
}

export type CoverChange = { action: "set"; path: string } | { action: "remove" };

export interface TagPatch {
  /** Only these change; "" clears a field. */
  fields: Partial<Record<TagField, string>>;
  cover: CoverChange | null;
}

export const tagsApi = {
  read: (path: string) => invoke<Tags>("read_tags", { path }),
  write: (paths: string[], patch: TagPatch) => invoke<{ path: string; error: string | null }[]>("write_tags", { paths, patch }),
};

export interface OutputSettings {
  /** Where outputs go; null = next to the originals. */
  outputDir: string | null;
  /** recast's own folder (Documents\recast). */
  defaultDir: string;
}

export const settingsApi = {
  get: () => invoke<OutputSettings>("get_output_settings"),
  set: (mode: "default" | "beside" | "folder", dir?: string) => invoke<OutputSettings>("set_output", { mode, dir: dir ?? null }),
};

/** Total plays, not repeats: gif.rs turns it into ffmpeg's -loop value. */
export type GifLoop = { kind: "forever" } | { kind: "once" } | { kind: "count"; plays: number };

export interface GifOpts {
  /** Selection in source seconds. */
  start: number;
  end: number;
  speed: number;
  loop: GifLoop;
  pingpong: boolean;
  /** Output width; 0 = original. Never upscales. */
  width: number;
  fps: number;
  /** 1 (smallest) ..= 5 (best). */
  quality: number;
}

export interface GifPlan {
  width: number;
  height: number;
  fps: number;
  sourceSeconds: number;
  /** One play of the GIF, in seconds. */
  duration: number;
  frames: number;
  estBytes: number;
  loopValue: number;
  pingpongBlocked: string | null;
  warnings: string[];
}

export interface GifEstimate {
  bytes: number;
  sampled: number;
}

export interface GifResult {
  path: string;
  bytes: number;
  frames: number;
  duration: number;
}

export const gifApi = {
  plan: (info: MediaInfo, opts: GifOpts) => invoke<GifPlan>("gif_plan", { info, opts }),
  allowPreview: (path: string) => invoke<void>("gif_allow_preview", { path }),
  previewProxy: (id: string, path: string) => invoke<string>("gif_preview_proxy", { id, path }),
  filmstrip: (path: string, duration: number, count: number) => invoke<string[]>("gif_filmstrip", { path, duration, count }),
  estimate: (input: string, info: MediaInfo, opts: GifOpts) => invoke<GifEstimate>("gif_estimate", { input, info, opts }),
  make: (job: { id: string; input: string; outDir: string | null; opts: GifOpts }) => invoke<GifResult>("make_gif", { job }),
};
