import { create } from "zustand";

import {
  api,
  type AudioFormat,
  audioApi,
  CANCELED,
  type GifEstimate,
  gifApi,
  type GifOpts,
  type GifPlan,
  type GifResult,
  type ImageFormat,
  type MediaInfo,
  type Plan,
  type ProgressEvent,
  settingsApi,
  type Quality,
  type StemModel,
  type StemsStatus,
  type TagPatch,
  type Tags,
  tagsApi,
  type VideoFormat,
  type VideoSettings,
} from "@/lib/api";
import { basename, extension } from "@/lib/utils";

export type Kind = "image" | "video" | "audio";
export type Status = "probing" | "ready" | "running" | "done" | "error" | "canceled";

export interface Item {
  id: string;
  path: string;
  name: string;
  kind: Kind;
  status: Status;
  info?: MediaInfo;
  thumb?: string;
  progress: number;
  label?: string;
  outputs: string[];
  error?: string;
  plan?: Plan;
  planError?: string;
  /** Audio only: current tags, read when the file is added. */
  tags?: Tags;
}

export const IMAGE_EXT = ["jpg", "jpeg", "png", "webp", "avif", "gif", "bmp", "tif", "tiff", "heic", "heif", "jxl", "tga", "ico"];
export const VIDEO_EXT = ["mp4", "mov", "m4v", "mkv", "webm", "avi", "wmv", "flv", "3gp", "mts", "m2ts", "ts", "mpg", "mpeg", "ogv"];
export const AUDIO_EXT = ["mp3", "m4a", "aac", "wav", "flac", "ogg", "oga", "opus", "wma", "aif", "aiff", "alac", "amr", "ape", "mka", "caf", "wv", "ac3"];

export interface ImageOpts {
  format: ImageFormat;
  quality: number;
  /** Longest side; 0 keeps the original size. */
  maxDim: number;
}

export interface VideoOpts {
  mode: "whatsapp" | "convert" | "gif";
  limitMb: number;
  /** Short-side cap; 0 keeps the original resolution. */
  shortSide: number;
  capFps: boolean;
  format: VideoFormat;
  quality: Quality;
}

export interface AudioUiOpts {
  mode: "process" | "stems" | "tags";
  format: AudioFormat;
  /** kbps for the lossy formats. */
  bitrate: number;
  /** Target LUFS; 0 = off. */
  normalize: number;
  trimSilence: boolean;
  denoise: boolean;
  mono: boolean;
  speed: number;
  fadeIn: number;
  fadeOut: number;
  join: boolean;
  stemModel: StemModel;
}

/** GIF settings as the panel holds them. `loop` is flattened so the play
 *  count survives switching to Forever and back. */
export interface GifUi {
  start: number;
  end: number;
  speed: number;
  loop: "forever" | "once" | "count";
  plays: number;
  pingpong: boolean;
  width: number;
  fps: number;
  quality: number;
}

export interface GifJobState {
  id: string;
  status: "running" | "done" | "error" | "canceled";
  progress: number;
  label?: string;
  result?: GifResult;
  error?: string;
}

/** The webview can't decode every format: those get an H.264 preview copy. */
export interface GifPreview {
  itemId: string;
  /** File the <video> plays: the source, or the proxy once made. */
  src: string | null;
  proxy?: { id: string; progress: number; error?: string };
}

export type StemsState = (StemsStatus & { checking?: false }) | { checking: true; installed: false; gpu: null };

interface State {
  tab: Kind;
  items: Item[];
  image: ImageOpts;
  video: VideoOpts;
  audio: AudioUiOpts;
  outDir: string | null;
  running: Record<Kind, boolean>;
  ffmpeg: { ok: boolean; text: string } | null;
  stems: StemsState;
  stemsInstall: { progress: number; label: string; error?: string } | null;
  /** Audio rows the tag editor applies to. */
  selected: string[];
  /** Unsaved tag edits for the selection: only touched fields. */
  tagDraft: TagPatch;
  savingTags: boolean;
  toggleSelected: (id: string) => void;
  selectAll: (on: boolean) => void;
  editTag: (patch: Partial<TagPatch>) => void;
  saveTags: () => Promise<void>;
  numberTracks: () => Promise<void>;
  setTab: (tab: Kind) => void;
  setImage: (patch: Partial<ImageOpts>) => void;
  setVideo: (patch: Partial<VideoOpts>) => void;
  setAudio: (patch: Partial<AudioUiOpts>) => void;
  /** recast's own folder; null until loaded from settings. */
  defaultDir: string | null;
  loadOutput: () => Promise<void>;
  setOutput: (mode: "default" | "beside" | "folder", dir?: string) => Promise<void>;
  add: (paths: string[], prefer?: Kind) => { added: number; skipped: number };
  remove: (id: string) => void;
  clearFinished: (kind: Kind) => void;
  update: (id: string, patch: Partial<Item>) => void;
  onProgress: (e: ProgressEvent) => void;
  refreshPlans: () => void;
  checkStems: () => Promise<void>;
  installStems: () => Promise<void>;
  start: (kind: Kind) => Promise<void>;
  stop: (kind: Kind) => void;
  cancel: (id: string) => void;
  /** The video the GIF editor works on. */
  gifTarget: string | null;
  gif: GifUi;
  gifPlan: GifPlan | null;
  gifPlanError: string | null;
  /** Measured by a probe encode; null while it runs or is stale. */
  gifEstimate: (GifEstimate & { key: string }) | null;
  gifJob: GifJobState | null;
  gifPreview: GifPreview | null;
  gifFilmstrip: { itemId: string; frames: string[] } | null;
  openGif: (id: string) => void;
  setGif: (patch: Partial<GifUi>) => void;
  makeGif: () => Promise<void>;
  cancelGif: () => void;
  usePreviewProxy: () => Promise<void>;
}

let nextId = 0;
const newId = () => `${Date.now().toString(36)}-${(nextId++).toString(36)}`;

/** Images are quick and single-threaded in ffmpeg, so a few run at once.
 *  Video encodes already use every core; running two just halves both.
 *  Stem separation saturates the GPU, so it is one at a time too. */
const CONCURRENCY: Record<Kind, number> = { image: 3, video: 1, audio: 2 };

/** A join is one backend job feeding several rows: job id → row ids. */
const joined = new Map<string, string[]>();
const STEMS_INSTALL_ID = "stems-install";

export function kindOf(path: string): Kind | null {
  const ext = extension(path);
  if (IMAGE_EXT.includes(ext)) return "image";
  if (VIDEO_EXT.includes(ext)) return "video";
  if (AUDIO_EXT.includes(ext)) return "audio";
  return null;
}

export function videoSettings(v: VideoOpts): VideoSettings {
  return v.mode === "whatsapp"
    ? { mode: "whatsapp", limitMb: v.limitMb, shortSide: v.shortSide, capFps: v.capFps }
    : { mode: "convert", format: v.format, quality: v.quality, shortSide: v.shortSide || null };
}

const FINISHED: Status[] = ["done", "error", "canceled"];

export const useStore = create<State>((set, get) => ({
  tab: "image",
  items: [],
  image: { format: "jpg", quality: 85, maxDim: 0 },
  video: { mode: "whatsapp", limitMb: 100, shortSide: 1080, capFps: true, format: "mp4_h264", quality: "balanced" },
  audio: {
    mode: "process",
    format: "mp3",
    bitrate: 320,
    normalize: 0,
    trimSilence: false,
    denoise: false,
    mono: false,
    speed: 1,
    fadeIn: 0,
    fadeOut: 0,
    join: false,
    stemModel: "four",
  },
  outDir: null,
  defaultDir: null,
  running: { image: false, video: false, audio: false },
  ffmpeg: null,
  stems: { checking: true, installed: false, gpu: null },
  stemsInstall: null,
  selected: [],
  tagDraft: { fields: {}, cover: null },
  savingTags: false,
  gifTarget: null,
  gif: { start: 0, end: 0, speed: 1, loop: "forever", plays: 3, pingpong: false, width: 480, fps: 15, quality: 4 },
  gifPlan: null,
  gifPlanError: null,
  gifEstimate: null,
  gifJob: null,
  gifPreview: null,
  gifFilmstrip: null,

  // Changing the selection drops unsaved edits: they were made against the
  // old selection's values and would silently land on different files.
  toggleSelected: (id) =>
    set((s) => ({
      selected: s.selected.includes(id) ? s.selected.filter((x) => x !== id) : [...s.selected, id],
      tagDraft: { fields: {}, cover: null },
    })),
  selectAll: (on) =>
    set((s) => ({
      selected: on ? s.items.filter((i) => i.kind === "audio" && i.tags).map((i) => i.id) : [],
      tagDraft: { fields: {}, cover: null },
    })),
  editTag: (patch) =>
    set((s) => ({ tagDraft: { fields: { ...s.tagDraft.fields, ...patch.fields }, cover: patch.cover !== undefined ? patch.cover : s.tagDraft.cover } })),

  saveTags: async () => {
    const { items, selected, tagDraft } = get();
    const rows = items.filter((i) => selected.includes(i.id) && i.tags);
    if (rows.length === 0) return;
    set({ savingTags: true });
    try {
      const results = await tagsApi.write(rows.map((r) => r.path), tagDraft);
      await Promise.all(
        rows.map(async (r, n) => {
          const err = results[n]?.error;
          const tags = await tagsApi.read(r.path).catch(() => r.tags);
          get().update(r.id, { tags, error: err ?? undefined, status: err ? "error" : r.status === "error" ? "ready" : r.status });
        }),
      );
      set({ tagDraft: { fields: {}, cover: null } });
    } finally {
      set({ savingTags: false });
    }
  },

  /** Track 1..N (and the total) in list order across the selection. */
  numberTracks: async () => {
    const { items, selected } = get();
    const rows = items.filter((i) => selected.includes(i.id) && i.tags);
    set({ savingTags: true });
    try {
      for (const [n, r] of rows.entries()) {
        await tagsApi.write([r.path], { fields: { track: String(n + 1), trackTotal: String(rows.length) }, cover: null });
        get().update(r.id, { tags: await tagsApi.read(r.path) });
      }
    } finally {
      set({ savingTags: false });
    }
  },

  setTab: (tab) => set({ tab }),
  setImage: (patch) => set((s) => ({ image: { ...s.image, ...patch } })),
  setVideo: (patch) => {
    set((s) => ({ video: { ...s.video, ...patch } }));
    get().refreshPlans();
    // Entering GIF mode: work on the first usable video if none is picked.
    if (patch.mode === "gif") {
      const { gifTarget, items } = get();
      const target = items.find((i) => i.id === gifTarget && i.info) ?? items.find((i) => i.kind === "video" && i.info);
      if (target) get().openGif(target.id);
    }
  },
  setAudio: (patch) => {
    set((s) => ({ audio: { ...s.audio, ...patch } }));
    // Entering the tag editor with nothing picked: edit everything.
    if (patch.mode === "tags" && get().selected.length === 0) get().selectAll(true);
  },
  loadOutput: async () => {
    const s = await settingsApi.get();
    set({ outDir: s.outputDir, defaultDir: s.defaultDir });
  },
  setOutput: async (mode, dir) => {
    const s = await settingsApi.set(mode, dir);
    set({ outDir: s.outputDir, defaultDir: s.defaultDir });
  },

  add: (paths, prefer) => {
    const have = new Set(get().items.filter((i) => !prefer || i.kind === prefer).map((i) => i.path));
    const fresh: Item[] = [];
    let skipped = 0;
    for (const path of paths) {
      let kind = kindOf(path);
      // Videos added on the Audio tab are there for their soundtrack.
      if (prefer === "audio" && kind === "video") kind = "audio";
      if (!kind || have.has(path)) {
        skipped++;
        continue;
      }
      have.add(path);
      fresh.push({ id: newId(), path, name: basename(path), kind, status: "probing", progress: 0, outputs: [] });
    }
    if (fresh.length === 0) return { added: 0, skipped };
    set((s) => ({ items: [...s.items, ...fresh], tab: fresh[fresh.length - 1].kind }));

    for (const item of fresh) {
      api
        .probe(item.path)
        .then((info) => {
          if (item.kind === "audio" && !info.hasAudio) {
            get().update(item.id, { info, status: "error", error: "No audio track" });
            return;
          }
          get().update(item.id, { info, status: "ready" });
          if (item.kind === "video") get().refreshPlans();
          if (item.kind === "video" && get().video.mode === "gif" && !get().items.some((i) => i.id === get().gifTarget))
            get().openGif(item.id);
          if (item.kind === "audio") {
            tagsApi
              .read(item.path)
              .then((tags) => {
                const cur = get().items.find((i) => i.id === item.id);
                // The tag's own cover beats an ffmpeg frame grab.
                get().update(item.id, { tags, thumb: tags.cover ?? cur?.thumb });
                if (get().audio.mode === "tags" && get().selected.length === 0) get().selectAll(true);
              })
              .catch(() => {}); // untaggable container: editing is just unavailable
          }
          // Video: 10% in skips black intro frames and fade-ins. Audio:
          // the embedded cover art, when there is one.
          const at = info.width && info.duration ? info.duration * 0.1 : undefined;
          if (item.kind === "audio" && !info.width) return;
          return api
            .thumbnail(item.path, item.kind === "image" ? undefined : at)
            .then((thumb) => get().update(item.id, { thumb: get().items.find((i) => i.id === item.id)?.tags?.cover ?? thumb }));
        })
        .catch((e) => {
          // A failed probe is fatal for the item; a failed thumbnail is not.
          const cur = get().items.find((i) => i.id === item.id);
          if (cur && !cur.info) get().update(item.id, { status: "error", error: String(e) });
        });
    }
    return { added: fresh.length, skipped };
  },

  remove: (id) => {
    set((s) => ({ items: s.items.filter((i) => i.id !== id), selected: s.selected.filter((x) => x !== id) }));
    if (get().gifTarget === id) {
      const next = get().items.find((i) => i.kind === "video" && i.info);
      if (next) get().openGif(next.id);
      else set({ gifTarget: null, gifPlan: null, gifPreview: null, gifFilmstrip: null, gifJob: null });
    }
  },

  clearFinished: (kind) => set((s) => ({ items: s.items.filter((i) => i.kind !== kind || !FINISHED.includes(i.status)) })),

  update: (id, patch) => set((s) => ({ items: s.items.map((i) => (i.id === id ? { ...i, ...patch } : i)) })),

  onProgress: ({ id, progress, label }) => {
    const { gifJob, gifPreview } = get();
    if (gifJob?.id === id) {
      if (gifJob.status === "running") set({ gifJob: { ...gifJob, progress, label } });
      return;
    }
    if (gifPreview?.proxy?.id === id) {
      set({ gifPreview: { ...gifPreview, proxy: { ...gifPreview.proxy, progress } } });
      return;
    }
    if (id === STEMS_INSTALL_ID) {
      set({ stemsInstall: { progress, label } });
      return;
    }
    const ids = joined.get(id) ?? [id];
    set((s) => ({
      // A late event must not move a finished or cancelled row back.
      items: s.items.map((i) => (ids.includes(i.id) && i.status === "running" ? { ...i, progress, label } : i)),
    }));
  },

  refreshPlans: () => {
    const { video, items, update } = get();
    if (video.mode !== "whatsapp") return;
    const opts = { limitMb: video.limitMb, shortSide: video.shortSide, capFps: video.capFps };
    for (const item of items) {
      if (item.kind !== "video" || !item.info) continue;
      api
        .planWhatsapp(item.info, opts)
        .then((plan) => update(item.id, { plan, planError: undefined }))
        .catch((e) => update(item.id, { plan: undefined, planError: String(e) }));
    }
  },

  checkStems: async () => {
    try {
      set({ stems: await audioApi.stemsStatus() });
    } catch {
      set({ stems: { installed: false, gpu: null } });
    }
  },

  installStems: async () => {
    set({ stemsInstall: { progress: 0, label: "Starting" } });
    try {
      await audioApi.stemsInstall(STEMS_INSTALL_ID);
      set({ stemsInstall: null, stems: { checking: true, installed: false, gpu: null } });
      await get().checkStems();
    } catch (e) {
      set({ stemsInstall: String(e) === CANCELED ? null : { progress: 0, label: "", error: String(e) } });
    }
  },

  start: async (kind) => {
    const s = get();
    if (s.running[kind]) return;
    // "Convert again": nothing pending, so rerun whatever already finished
    // (typically after changing the format).
    if (!s.items.some((i) => i.kind === kind && i.status === "ready")) {
      set((st) => ({
        items: st.items.map((i) =>
          i.kind === kind && FINISHED.includes(i.status) && i.info && (kind !== "audio" || i.info.hasAudio)
            ? { ...i, status: "ready" as const, progress: 0, outputs: [], error: undefined, label: undefined }
            : i,
        ),
      }));
    }
    set((st) => ({ running: { ...st.running, [kind]: true } }));

    const { audio } = get();
    if (kind === "audio" && audio.mode === "process" && audio.join) {
      await runJoin();
    } else {
      const lanes = kind === "audio" && audio.mode === "stems" ? 1 : CONCURRENCY[kind];
      await Promise.all(Array.from({ length: lanes }, () => worker(kind)));
    }
    set((st) => ({ running: { ...st.running, [kind]: false } }));
  },

  stop: (kind) => {
    set((s) => ({ running: { ...s.running, [kind]: false } }));
    for (const i of get().items) if (i.kind === kind && i.status === "running") get().cancel(i.id);
  },

  cancel: (id) => {
    for (const [job, ids] of joined) if (ids.includes(id)) id = job;
    api.cancel(id);
  },

  openGif: (id) => {
    const item = get().items.find((i) => i.id === id);
    if (!item?.info || get().gifJob?.status === "running") return;
    set((s) => ({ tab: "video", video: { ...s.video, mode: "gif" } }));
    if (get().gifTarget === id && get().gifPreview) return;
    // A fresh selection: the first few seconds, or all of a short clip.
    set((s) => ({
      gifTarget: id,
      gif: { ...s.gif, start: 0, end: Math.min(item.info!.duration, 4), pingpong: false },
      gifJob: null,
      gifEstimate: null,
      gifFilmstrip: null,
      gifPreview: { itemId: id, src: null },
    }));
    gifApi
      .allowPreview(item.path)
      .then(() => {
        if (get().gifPreview?.itemId === id) set({ gifPreview: { itemId: id, src: item.path } });
      })
      .catch((e) => set({ gifPreview: { itemId: id, src: null, proxy: { id: "", progress: 0, error: String(e) } } }));
    gifApi
      .filmstrip(item.path, item.info.duration, 12)
      .then((frames) => {
        if (get().gifTarget === id) set({ gifFilmstrip: { itemId: id, frames } });
      })
      .catch(() => {});
    refreshGifPlan();
  },

  setGif: (patch) => {
    set((s) => ({ gif: { ...s.gif, ...patch } }));
    refreshGifPlan();
  },

  usePreviewProxy: async () => {
    const { gifPreview, items } = get();
    if (!gifPreview || gifPreview.proxy) return;
    const item = items.find((i) => i.id === gifPreview.itemId);
    if (!item) return;
    const id = `preview-${newId()}`;
    set({ gifPreview: { ...gifPreview, src: null, proxy: { id, progress: 0 } } });
    try {
      const proxy = await gifApi.previewProxy(id, item.path);
      const cur = get().gifPreview;
      if (cur?.proxy?.id === id) set({ gifPreview: { ...cur, src: proxy } });
    } catch (e) {
      const cur = get().gifPreview;
      if (cur?.proxy?.id === id) set({ gifPreview: { ...cur, proxy: { id, progress: 0, error: String(e) } } });
    }
  },

  makeGif: async () => {
    const { gifTarget, items, outDir, gifJob } = get();
    const item = items.find((i) => i.id === gifTarget);
    if (!item?.info || gifJob?.status === "running") return;
    const id = `gif-${newId()}`;
    set({ gifJob: { id, status: "running", progress: 0 } });
    try {
      const result = await gifApi.make({ id, input: item.path, outDir, opts: gifOpts(get().gif) });
      set({ gifJob: { id, status: "done", progress: 1, result } });
    } catch (e) {
      const err = String(e);
      set({ gifJob: err === CANCELED ? { id, status: "canceled", progress: 0 } : { id, status: "error", progress: 0, error: err } });
    }
  },

  cancelGif: () => {
    const job = get().gifJob;
    if (job?.status === "running") api.cancel(job.id);
  },
}));

export function gifOpts(g: GifUi): GifOpts {
  return {
    start: g.start,
    end: g.end,
    speed: g.speed,
    loop: g.loop === "count" ? { kind: "count", plays: g.plays } : { kind: g.loop },
    pingpong: g.pingpong,
    width: g.width,
    fps: g.fps,
    quality: g.quality,
  };
}

/** What the measured estimate depends on (not the loop flag). */
function estimateKey(target: string | null, g: GifUi): string {
  const { loop: _loop, plays: _plays, ...rest } = g;
  return JSON.stringify([target, rest]);
}

let estimateTimer: ReturnType<typeof setTimeout> | undefined;

/** The plan is instant (pure Rust); the measured estimate encodes a small
 *  sample, so it waits until the settings stop changing. */
function refreshGifPlan() {
  const { gifTarget, items, gif } = useStore.getState();
  const item = items.find((i) => i.id === gifTarget);
  const info = item?.info;
  if (!item || !info) return;
  const opts = gifOpts(gif);
  const key = estimateKey(gifTarget, gif);
  gifApi
    .plan(info, opts)
    .then((gifPlan) => useStore.setState({ gifPlan, gifPlanError: null }))
    .catch((e) => useStore.setState({ gifPlanError: String(e) }));
  if (useStore.getState().gifEstimate?.key !== key) useStore.setState({ gifEstimate: null });
  clearTimeout(estimateTimer);
  estimateTimer = setTimeout(() => {
    if (useStore.getState().gifEstimate?.key === key) return;
    gifApi
      .estimate(item.path, info, opts)
      .then((est) => {
        const now = useStore.getState();
        if (estimateKey(now.gifTarget, now.gif) === key) useStore.setState({ gifEstimate: { ...est, key } });
      })
      .catch(() => {});
  }, 450);
}

function audioOpts() {
  const a = useStore.getState().audio;
  return {
    format: a.format,
    bitrate: a.bitrate,
    normalize: a.normalize || null,
    trimSilence: a.trimSilence,
    denoise: a.denoise,
    mono: a.mono,
    speed: a.speed,
    fadeIn: a.fadeIn,
    fadeOut: a.fadeOut,
  };
}

/** One conversion lane. Settings are read as each item starts, and the
 *  panel is locked while running, so every item in a run gets the same. */
async function worker(kind: Kind) {
  const get = useStore.getState;
  while (get().running[kind]) {
    const next = get().items.find((i) => i.kind === kind && i.status === "ready");
    if (!next) return;
    get().update(next.id, { status: "running", progress: 0, label: undefined, error: undefined });
    const { image, video, audio, outDir } = get();
    try {
      let outputs: string[];
      if (kind === "image") {
        outputs = await api.convertImage({
          id: next.id,
          input: next.path,
          format: image.format,
          quality: image.quality,
          maxDim: image.maxDim || null,
          outDir,
        });
      } else if (kind === "video") {
        outputs = await api.convertVideo({ id: next.id, input: next.path, outDir, settings: videoSettings(video) });
      } else if (audio.mode === "stems") {
        outputs = await audioApi.separate({
          id: next.id,
          input: next.path,
          model: audio.stemModel,
          format: audio.format,
          bitrate: audio.bitrate,
          outDir,
        });
      } else {
        outputs = await audioApi.convert({ id: next.id, inputs: [next.path], outDir, opts: audioOpts() });
      }
      get().update(next.id, { status: "done", progress: 1, outputs, label: undefined });
    } catch (e) {
      const err = String(e);
      get().update(next.id, err === CANCELED ? { status: "canceled", label: undefined } : { status: "error", error: err });
    }
  }
}

/** Every ready audio row, in list order, into one file. */
async function runJoin() {
  const { items, update, outDir } = useStore.getState();
  const rows = items.filter((i) => i.kind === "audio" && i.status === "ready");
  if (rows.length === 0) return;
  const id = newId();
  joined.set(id, rows.map((r) => r.id));
  for (const r of rows) update(r.id, { status: "running", progress: 0, error: undefined });
  try {
    const outputs = await audioApi.convert({ id, inputs: rows.map((r) => r.path), outDir, opts: audioOpts() });
    for (const r of rows) update(r.id, { status: "done", progress: 1, outputs, label: undefined });
  } catch (e) {
    const err = String(e);
    for (const r of rows)
      update(r.id, err === CANCELED ? { status: "canceled", label: undefined } : { status: "error", error: err });
  } finally {
    joined.delete(id);
  }
}
