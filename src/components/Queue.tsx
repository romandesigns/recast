import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { AudioLines, Check, Film, FolderOpen, ImageIcon, Plus, Upload, X } from "lucide-react";

import { GifIcon } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import { cn, formatBytes, formatDuration } from "@/lib/utils";
import { AUDIO_EXT, IMAGE_EXT, type Item, type Kind, useStore, VIDEO_EXT } from "@/store";

const NOUN: Record<Kind, [string, string]> = { image: ["image", "images"], video: ["video", "videos"], audio: ["file", "files"] };
const ICON: Record<Kind, typeof Film> = { image: ImageIcon, video: Film, audio: AudioLines };
const FILTERS: Record<Kind, { name: string; extensions: string[] }[]> = {
  image: [{ name: "Images", extensions: IMAGE_EXT }],
  video: [{ name: "Videos", extensions: VIDEO_EXT }],
  // Videos too: their soundtrack is processed like any audio file.
  audio: [{ name: "Audio and video", extensions: [...AUDIO_EXT, ...VIDEO_EXT] }],
};
const HINT: Record<Kind, string> = {
  image: "JPG, PNG, WebP, AVIF, HEIC, GIF, TIFF and more",
  video: "MP4, MOV, MKV, WebM, AVI and more",
  audio: "MP3, WAV, FLAC, M4A, OGG, or a video to take its audio from",
};

export async function pickFiles(kind: Kind) {
  const paths = await open({
    multiple: true,
    title: `Add ${NOUN[kind][1]}`,
    filters: FILTERS[kind],
  });
  if (paths) useStore.getState().add(Array.isArray(paths) ? paths : [paths], kind);
}

export function Queue() {
  const tab = useStore((s) => s.tab);
  const items = useStore((s) => s.items).filter((i) => i.kind === tab);
  const running = useStore((s) => s.running[tab]);
  const clearFinished = useStore((s) => s.clearFinished);
  const tagMode = useStore((s) => tab === "audio" && s.audio.mode === "tags");

  const total = items.reduce((n, i) => n + (i.info?.sizeBytes ?? 0), 0);
  const finished = items.some((i) => ["done", "error", "canceled"].includes(i.status));

  if (items.length === 0) return <Empty kind={tab} />;

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex h-10 shrink-0 items-center gap-2 px-3">
        <span className="text-xs text-dim">
          {items.length} {NOUN[tab][items.length === 1 ? 0 : 1]}
          {total > 0 && <span className="text-faint"> · {formatBytes(total)}</span>}
        </span>
        <div className="flex-1" />
        {tagMode && <SelectAll />}
        {finished && !running && (
          <Button variant="ghost" size="sm" onClick={() => clearFinished(tab)}>
            Clear finished
          </Button>
        )}
        <Button size="sm" onClick={() => pickFiles(tab)}>
          <Plus />
          Add
        </Button>
      </div>
      <ul className="flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto px-2 pb-2">
        {items.map((item) => (
          <Row key={item.id} item={item} />
        ))}
      </ul>
    </div>
  );
}

function SelectAll() {
  const taggable = useStore((s) => s.items.filter((i) => i.kind === "audio" && i.tags).length);
  const selected = useStore((s) => s.selected.length);
  const selectAll = useStore((s) => s.selectAll);
  if (taggable === 0) return null;
  const all = selected >= taggable;
  return (
    <Button variant="ghost" size="sm" onClick={() => selectAll(!all)}>
      {all ? "Select none" : "Select all"}
    </Button>
  );
}

function Empty({ kind }: { kind: Kind }) {
  const Icon = ICON[kind];
  return (
    <div className="fade-in flex flex-1 flex-col items-center justify-center gap-3 p-6 text-center">
      <div className="flex size-12 items-center justify-center rounded-xl bg-row text-dim">
        <Icon className="size-5" />
      </div>
      <div>
        <p className="text-sm">Drop {kind === "audio" ? "audio" : NOUN[kind][1]} anywhere</p>
        <p className="mt-1 text-xs text-faint">
          {HINT[kind]}
        </p>
      </div>
      <Button size="sm" onClick={() => pickFiles(kind)}>
        <Upload />
        Choose files
      </Button>
    </div>
  );
}

function meta(item: Item): string {
  const i = item.info;
  if (!i) return item.status === "probing" ? "Reading…" : "";
  const parts = [];
  if (item.kind === "audio") {
    if (i.duration) parts.push(formatDuration(i.duration));
    if (i.sampleRate) parts.push(`${(i.sampleRate / 1000).toFixed(1).replace(/\.0$/, "")} kHz`);
    if (i.channels) parts.push(i.channels === 1 ? "Mono" : i.channels === 2 ? "Stereo" : `${i.channels} ch`);
    if (i.audioCodec) parts.push(i.width ? `${i.audioCodec} from video` : i.audioCodec);
    if (i.bitrateKbps && !i.width) parts.push(`${i.bitrateKbps} kbps`);
    parts.push(formatBytes(i.sizeBytes));
    return parts.join(" · ");
  }
  if (i.width) parts.push(`${i.width}×${i.height}`);
  if (item.kind === "video" && i.duration) parts.push(formatDuration(i.duration));
  if (item.kind === "video" && i.fps) parts.push(`${Math.round(i.fps)} fps`);
  parts.push(formatBytes(i.sizeBytes));
  return parts.join(" · ");
}

function savedText(item: Item): string {
  const out = item.outputs;
  if (item.kind === "audio") {
    if (out.length > 1) return `Saved ${out.length} stems`;
    const others = useStore.getState().items.filter((i) => i.id !== item.id && i.outputs[0] === out[0]).length;
    return others > 0 ? "Joined into one file" : "Saved";
  }
  return "Saved";
}

function Row({ item }: { item: Item }) {
  const remove = useStore((s) => s.remove);
  const cancel = useStore((s) => s.cancel);
  const openGif = useStore((s) => s.openGif);
  const mode = useStore((s) => s.video.mode);
  const showPlan = item.kind === "video" && mode === "whatsapp" && item.status !== "done";
  // In the tag editor, rows are a multi-select list.
  const tagMode = useStore((s) => item.kind === "audio" && s.audio.mode === "tags");
  const selectable = tagMode && !!item.tags;
  const selected = useStore((s) => s.selected.includes(item.id));
  const toggle = useStore((s) => s.toggleSelected);
  const t = item.tags?.fields;
  const tagLine = t && (t.artist || t.title) ? [t.artist, t.title].filter(Boolean).join(" — ") : null;

  return (
    <li
      role={selectable ? "checkbox" : undefined}
      aria-checked={selectable ? selected : undefined}
      tabIndex={selectable ? 0 : undefined}
      onClick={selectable ? () => toggle(item.id) : undefined}
      onKeyDown={selectable ? (e) => (e.key === " " || e.key === "Enter") && (e.preventDefault(), toggle(item.id)) : undefined}
      className={cn(
        "row-in grid grid-cols-[2.5rem_minmax(0,1fr)_auto] items-center gap-3 rounded-md px-2 py-2 outline-none transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-accent/60",
        selected && tagMode ? "bg-raised" : "bg-row",
        selectable && "cursor-pointer hover:bg-raised/70",
      )}
    >
      <div className="relative flex size-10 items-center justify-center overflow-hidden rounded-md bg-raised text-faint">
        {item.thumb ? (
          <img src={item.thumb} alt="" className="fade-in size-full object-cover" draggable={false} />
        ) : (
          item.kind === "audio" && <AudioLines className="size-4" />
        )}
        {tagMode && (
          <span
            className={cn(
              "absolute inset-0 flex items-center justify-center bg-bg/60 transition-opacity duration-150",
              selected ? "opacity-100" : "opacity-0",
            )}
          >
            <span className="flex size-5 items-center justify-center rounded-full bg-accent text-accent-fg">
              <Check className="size-3" strokeWidth={3} />
            </span>
          </span>
        )}
      </div>

      <div className="min-w-0">
        <p className="truncate text-sm" title={item.path}>
          {item.name}
        </p>
        {item.kind === "audio" && tagLine && <p className="truncate text-xs text-fg/80">{tagLine}</p>}
        <p className="truncate text-xs text-dim">{meta(item)}</p>
        {tagMode && !item.tags && item.info && <p className="text-xs text-faint">This file type can't hold tags</p>}
        {showPlan && item.plan && <PlanLine item={item} />}
        {showPlan && item.planError && <p className="truncate text-xs text-danger">{item.planError}</p>}
        {item.status === "running" && (
          <div className="mt-1.5 flex items-center gap-2">
            <Progress value={item.progress} />
            <span className="shrink-0 text-[11px] tabular-nums text-dim">
              {item.label ? `${item.label} · ` : ""}
              {Math.round(item.progress * 100)}%
            </span>
          </div>
        )}
        {item.status === "error" && (
          <p className="truncate text-xs text-danger" title={item.error}>
            {item.error}
          </p>
        )}
        {item.status === "canceled" && <p className="text-xs text-faint">Canceled</p>}
        {item.status === "done" && (
          <p className="flex items-center gap-1 truncate text-xs text-dim">
            <Check className="size-3 shrink-0 text-accent" />
            {savedText(item)}
          </p>
        )}
      </div>

      <div className="flex items-center">
        {item.kind === "video" && item.info?.width && item.status !== "running" && (
          <Button variant="ghost" size="sm" className="px-2" title="Make a GIF from part of this video" onClick={(e) => (e.stopPropagation(), openGif(item.id))}>
            <GifIcon />
            <span className="hidden sm:inline">Make a GIF</span>
          </Button>
        )}
        {item.status === "done" && item.outputs[0] && (
          <Button variant="ghost" size="icon" aria-label="Show in folder" title="Show in folder" onClick={(e) => (e.stopPropagation(), revealItemInDir(item.outputs[0]))}>
            <FolderOpen />
          </Button>
        )}
        {item.status === "running" ? (
          <Button variant="ghost" size="icon" aria-label="Cancel" title="Cancel" onClick={(e) => (e.stopPropagation(), cancel(item.id))}>
            <X />
          </Button>
        ) : (
          <Button variant="ghost" size="icon" aria-label="Remove" title="Remove from list" onClick={(e) => (e.stopPropagation(), remove(item.id))}>
            <X />
          </Button>
        )}
      </div>
    </li>
  );
}

function PlanLine({ item }: { item: Item }) {
  const p = item.plan!;
  const mbps = (p.videoKbps / 1000).toFixed(1);
  const res = `${Math.min(p.width, p.height)}p`;
  return (
    <>
      <p className="truncate text-xs text-dim" title="What will be produced with the current WhatsApp settings">
        → <span className="text-fg">≈{p.estMb.toFixed(p.estMb < 10 ? 1 : 0)} MB</span> · {res}
        {p.downscaled && " (lowered to stay sharp)"}
        {p.fps ? ` · ${p.fps} fps` : ""} · {mbps} Mbps
      </p>
      {p.belowFloor && (
        <p className="truncate text-xs text-danger" title="The video is long for this size limit. A bigger limit (e.g. 2 GB as a Document) keeps it sharp.">
          Will look soft at this size: raise the limit for better quality
        </p>
      )}
    </>
  );
}
