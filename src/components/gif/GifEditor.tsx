import { convertFileSrc } from "@tauri-apps/api/core";
import { ChevronDown, Film, Upload } from "lucide-react";
import { type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent, useCallback, useEffect, useRef, useState } from "react";

import { FrameBackIcon, FrameForwardIcon, MarkInIcon, MarkOutIcon, PauseIcon, PlayIcon } from "@/components/icons";
import { pickFiles } from "@/components/Queue";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Progress } from "@/components/ui/progress";
import { cn, formatDuration, formatTime, parseTime } from "@/lib/utils";
import { useStore } from "@/store";

/** The GIF mode's main area: preview with custom transport controls, a
 *  timeline with a draggable selection, and exact start/end fields. All
 *  numbers that matter for the output (frames, duration, size) come from
 *  gif.rs via the store; this only drives the <video> and the selection. */
export function GifEditor() {
  const items = useStore((s) => s.items);
  const videos = items.filter((i) => i.kind === "video" && i.info?.width);
  const target = useStore((s) => s.items.find((i) => i.id === s.gifTarget));
  const openGif = useStore((s) => s.openGif);
  const busy = useStore((s) => s.gifJob?.status === "running");

  if (!target?.info) {
    return (
      <div className="fade-in flex flex-1 flex-col items-center justify-center gap-3 p-6 text-center">
        <div className="flex size-12 items-center justify-center rounded-xl bg-row text-dim">
          <Film className="size-5" />
        </div>
        <div>
          <p className="text-sm">Add a video to make a GIF from</p>
          <p className="mt-1 text-xs text-faint">Pick a section, set the speed and how it loops</p>
        </div>
        <Button size="sm" onClick={() => pickFiles("video")}>
          <Upload />
          Choose a video
        </Button>
      </div>
    );
  }

  const info = target.info;
  return (
    <div className="@container flex min-h-0 flex-1 flex-col gap-2 p-2">
      <div className="flex h-8 shrink-0 items-center gap-2 px-1">
        {videos.length > 1 ? (
          <DropdownMenu>
            <DropdownMenuTrigger
              disabled={busy}
              className="inline-flex h-7 min-w-0 items-center gap-1.5 rounded-md px-2 text-sm outline-none transition-colors hover:bg-row focus-visible:ring-2 focus-visible:ring-accent/60 disabled:opacity-40 data-[popup-open]:bg-row"
            >
              <span className="truncate">{target.name}</span>
              <ChevronDown className="size-3 shrink-0 text-faint" />
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start">
              <DropdownMenuRadioGroup value={target.id}>
                {videos.map((v) => (
                  <DropdownMenuRadioItem key={v.id} value={v.id} onClick={() => openGif(v.id)}>
                    <span className="truncate">{v.name}</span>
                  </DropdownMenuRadioItem>
                ))}
              </DropdownMenuRadioGroup>
            </DropdownMenuContent>
          </DropdownMenu>
        ) : (
          <span className="truncate px-1 text-sm" title={target.path}>
            {target.name}
          </span>
        )}
        <span className="hidden shrink-0 text-xs text-faint @md:inline">
          {info.width}×{info.height} · {formatDuration(info.duration)}
          {info.fps ? ` · ${Math.round(info.fps)} fps` : ""}
        </span>
      </div>
      <Player key={target.id} />
    </div>
  );
}

function Player() {
  const target = useStore((s) => s.items.find((i) => i.id === s.gifTarget)!);
  const info = target.info!;
  const preview = useStore((s) => s.gifPreview);
  const film = useStore((s) => s.gifFilmstrip);
  const gif = useStore((s) => s.gif);
  const setGif = useStore((s) => s.setGif);
  const plan = useStore((s) => s.gifPlan);
  const usePreviewProxy = useStore((s) => s.usePreviewProxy);
  const busy = useStore((s) => s.gifJob?.status === "running");

  const video = useRef<HTMLVideoElement>(null);
  const [playing, setPlaying] = useState(false);
  const [current, setCurrent] = useState(0);
  const playsLeft = useRef(0);
  // One source frame. VFR sources make this an average, which is as close
  // as a <video> can step anyway.
  const step = 1 / (info.fps > 0 ? info.fps : 30);
  const duration = info.duration;

  const seek = useCallback((t: number) => {
    const v = video.current;
    const clamped = Math.min(Math.max(t, 0), duration);
    if (v) v.currentTime = clamped;
    setCurrent(clamped);
  }, [duration]);

  // The preview plays the selection at the GIF's speed and stops or loops
  // the way the GIF will. Ping-pong isn't previewed: browsers can't play
  // backwards.
  useEffect(() => {
    const v = video.current;
    if (v) v.playbackRate = gif.speed;
  }, [gif.speed, preview?.src]);

  useEffect(() => {
    if (!playing) return;
    let raf = 0;
    const tick = () => {
      const v = video.current;
      if (!v) return;
      const { start, end, loop } = useStore.getState().gif;
      if (v.currentTime >= end - 1e-3 || v.ended) {
        playsLeft.current -= 1;
        if (loop === "forever" || playsLeft.current > 0) {
          v.currentTime = start;
        } else {
          v.pause();
          v.currentTime = end;
          setPlaying(false);
        }
      }
      setCurrent(v.currentTime);
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [playing]);

  const toggle = () => {
    const v = video.current;
    if (!v) return;
    if (playing) {
      v.pause();
      setPlaying(false);
      return;
    }
    const { start, end, loop, plays } = useStore.getState().gif;
    if (v.currentTime < start || v.currentTime >= end - 1e-3) v.currentTime = start;
    playsLeft.current = loop === "count" ? plays : 1;
    v.playbackRate = gif.speed;
    v.play().then(() => setPlaying(true)).catch(() => setPlaying(false));
  };

  const frame = (dir: 1 | -1) => {
    video.current?.pause();
    setPlaying(false);
    seek((video.current?.currentTime ?? current) + dir * step);
  };

  const setRange = (start: number, end: number, moved: "start" | "end" | null) => {
    const s = Math.max(0, Math.min(start, duration - step));
    const e = Math.min(duration, Math.max(end, s + step));
    setGif({ start: round3(s), end: round3(e) });
    // Show the frame under the handle being moved.
    if (moved) {
      video.current?.pause();
      setPlaying(false);
      seek(moved === "start" ? s : e);
    }
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.target as HTMLElement)?.closest("input, [role=slider], [role=menu]")) return;
      if (e.key === " ") (e.preventDefault(), toggle());
      else if (e.key === "ArrowLeft") (e.preventDefault(), frame(-1));
      else if (e.key === "ArrowRight") (e.preventDefault(), frame(1));
      else if (e.key === "i") setRange(current, gif.end, null);
      else if (e.key === "o") setRange(gif.start, current, null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const selection = gif.end - gif.start;
  const proxy = preview?.proxy;

  return (
    <>
      <div className="relative flex min-h-0 flex-1 items-center justify-center overflow-hidden rounded-md bg-bg">
        {preview?.src && (
          <video
            ref={video}
            src={convertFileSrc(preview.src)}
            muted
            playsInline
            preload="auto"
            className="fade-in size-full object-contain"
            onLoadedMetadata={(e) => {
              // Audio-only decode (an unsupported video codec) reports no size.
              if (e.currentTarget.videoWidth === 0) usePreviewProxy();
              else {
                e.currentTarget.playbackRate = gif.speed;
                seek(gif.start);
              }
            }}
            onError={() => usePreviewProxy()}
            onPause={() => setPlaying(false)}
            onSeeked={(e) => setCurrent(e.currentTarget.currentTime)}
          />
        )}
        {proxy && !preview?.src && (
          <div className="flex w-64 max-w-[80%] flex-col items-center gap-2 text-center">
            {proxy.error ? (
              <p className="text-xs text-danger">{proxy.error}</p>
            ) : (
              <>
                <p className="text-xs">This format can't play in the preview</p>
                <p className="text-[11px] text-faint">Making a quick preview copy. The GIF is still made from the original.</p>
                <Progress value={proxy.progress} className="mt-1" />
              </>
            )}
          </div>
        )}
        {proxy && preview?.src && (
          <span className="absolute top-2 left-2 rounded bg-bg/70 px-1.5 py-0.5 text-[10px] text-dim">Preview copy</span>
        )}
      </div>

      <div className="flex shrink-0 items-center gap-1">
        <Button variant="ghost" size="icon" aria-label="Previous frame" title="Previous frame (←)" onClick={() => frame(-1)}>
          <FrameBackIcon />
        </Button>
        <Button
          variant="default"
          size="icon"
          className="size-8"
          aria-label={playing ? "Pause" : "Play selection"}
          title={playing ? "Pause (Space)" : "Play selection (Space)"}
          onClick={toggle}
        >
          {playing ? <PauseIcon /> : <PlayIcon />}
        </Button>
        <Button variant="ghost" size="icon" aria-label="Next frame" title="Next frame (→)" onClick={() => frame(1)}>
          <FrameForwardIcon />
        </Button>
        <span className="ml-1.5 truncate text-xs tabular-nums">
          {formatTime(current)}
          <span className="text-faint"> / {formatTime(duration)}</span>
        </span>
        {gif.speed !== 1 && <span className="hidden shrink-0 text-[11px] text-faint @md:inline">· preview at {gif.speed}×</span>}
        <div className="flex-1" />
        <Button size="sm" disabled={busy} title="Set start here (I)" onClick={() => setRange(current, Math.max(gif.end, current + step), null)}>
          <MarkInIcon />
          <span className="hidden @lg:inline">Set start here</span>
          <span className="@lg:hidden">Start</span>
        </Button>
        <Button size="sm" disabled={busy} title="Set end here (O)" onClick={() => setRange(Math.min(gif.start, current - step), current, null)}>
          <MarkOutIcon />
          <span className="hidden @lg:inline">Set end here</span>
          <span className="@lg:hidden">End</span>
        </Button>
      </div>

      <Timeline
        duration={duration}
        start={gif.start}
        end={gif.end}
        current={current}
        step={step}
        frames={film?.itemId === target.id ? film.frames : []}
        disabled={busy}
        onRange={setRange}
        onSeek={(t) => {
          video.current?.pause();
          setPlaying(false);
          seek(t);
        }}
      />

      <div className="grid shrink-0 grid-cols-2 items-end gap-x-3 gap-y-2 px-1 pb-1 @xl:grid-cols-[auto_1fr_auto]">
        <TimeField
          label="Start"
          value={gif.start}
          disabled={busy}
          onCommit={(t) => setRange(t, Math.max(gif.end, t + step), "start")}
          onNudge={(d) => setRange(gif.start + d * step, gif.end, "start")}
        />
        <p className="order-last col-span-2 text-center text-[11px] text-dim @xl:order-none @xl:col-span-1 @xl:self-center">
          <span className="tabular-nums text-fg">{selection.toFixed(3)} s</span> selected
          {plan && (
            <>
              {" "}
              → <span className="tabular-nums text-fg">{plan.duration.toFixed(2)} s</span> GIF
              {gif.speed !== 1 && <span className="text-faint"> at {gif.speed}×</span>}
            </>
          )}
        </p>
        <TimeField
          label="End"
          align="end"
          value={gif.end}
          disabled={busy}
          onCommit={(t) => setRange(Math.min(gif.start, t - step), t, "end")}
          onNudge={(d) => setRange(gif.start, gif.end + d * step, "end")}
        />
      </div>
    </>
  );
}

const round3 = (t: number) => Math.round(t * 1000) / 1000;

/** mm:ss.mmm with one-frame nudges. The text is a draft until Enter or
 *  leaving the field; anything that isn't a time puts the value back. */
function TimeField({
  label,
  value,
  onCommit,
  onNudge,
  disabled,
  align = "start",
}: {
  label: string;
  value: number;
  onCommit: (t: number) => void;
  onNudge: (frames: -1 | 1) => void;
  disabled: boolean;
  align?: "start" | "end";
}) {
  const [draft, setDraft] = useState(formatTime(value));
  useEffect(() => setDraft(formatTime(value)), [value]);
  const commit = () => {
    const t = parseTime(draft);
    if (t === null) setDraft(formatTime(value));
    else onCommit(t);
  };
  return (
    <div className={cn("flex flex-col gap-1", align === "end" && "items-end")}>
      <span className="text-[11px] font-medium text-dim">{label}</span>
      <div className="flex items-center gap-0.5">
        <Button variant="ghost" size="icon" aria-label={`${label} one frame earlier`} title="One frame earlier" disabled={disabled} onClick={() => onNudge(-1)}>
          <FrameBackIcon />
        </Button>
        <Input
          aria-label={`${label} time`}
          value={draft}
          disabled={disabled}
          className="w-[5.75rem] text-center"
          onChange={(e) => setDraft(e.target.value)}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === "Enter") commit();
            if (e.key === "Escape") setDraft(formatTime(value));
          }}
        />
        <Button variant="ghost" size="icon" aria-label={`${label} one frame later`} title="One frame later" disabled={disabled} onClick={() => onNudge(1)}>
          <FrameForwardIcon />
        </Button>
      </div>
    </div>
  );
}

/** Filmstrip track with the selection between two handles. Outside the
 *  selection is dimmed (surface contrast, no outlines); the playhead is the
 *  accent. Handles are sliders for the keyboard: arrows move one frame,
 *  Shift+arrows one second. */
function Timeline({
  duration,
  start,
  end,
  current,
  step,
  frames,
  disabled,
  onRange,
  onSeek,
}: {
  duration: number;
  start: number;
  end: number;
  current: number;
  step: number;
  frames: string[];
  disabled: boolean;
  onRange: (start: number, end: number, moved: "start" | "end") => void;
  onSeek: (t: number) => void;
}) {
  const track = useRef<HTMLDivElement>(null);
  const pct = (t: number) => `${(duration > 0 ? (t / duration) * 100 : 0).toFixed(3)}%`;

  const timeAt = (clientX: number) => {
    const r = track.current!.getBoundingClientRect();
    return Math.min(Math.max((clientX - r.left) / r.width, 0), 1) * duration;
  };

  const drag = (e: ReactPointerEvent, what: "start" | "end" | "head" | "range") => {
    if (disabled && what !== "head") return;
    e.preventDefault();
    e.stopPropagation();
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    const grab = timeAt(e.clientX);
    const [s0, e0] = [start, end];
    const move = (x: number) => {
      const t = timeAt(x);
      if (what === "head") onSeek(t);
      else if (what === "start") onRange(Math.min(t, e0 - step), e0, "start");
      else if (what === "end") onRange(s0, Math.max(t, s0 + step), "end");
      else {
        // Drag the whole selection, keeping its length.
        const d = Math.min(Math.max(t - grab, -s0), duration - e0);
        onRange(s0 + d, e0 + d, "start");
      }
    };
    if (what === "head") move(e.clientX);
    const onMove = (ev: PointerEvent) => move(ev.clientX);
    const onUp = () => {
      el.removeEventListener("pointermove", onMove);
      el.removeEventListener("pointerup", onUp);
      el.removeEventListener("pointercancel", onUp);
    };
    el.addEventListener("pointermove", onMove);
    el.addEventListener("pointerup", onUp);
    el.addEventListener("pointercancel", onUp);
  };

  const keys = (e: ReactKeyboardEvent, which: "start" | "end") => {
    const d = (e.shiftKey ? 1 : step) * (e.key === "ArrowLeft" || e.key === "ArrowDown" ? -1 : e.key === "ArrowRight" || e.key === "ArrowUp" ? 1 : 0);
    if (!d) return;
    e.preventDefault();
    if (which === "start") onRange(Math.min(start + d, end - step), end, "start");
    else onRange(start, Math.max(end + d, start + step), "end");
  };

  const handle = "absolute top-0 bottom-0 z-10 flex w-3 cursor-ew-resize touch-none items-center justify-center bg-fg outline-none transition-[filter] hover:brightness-90 focus-visible:ring-2 focus-visible:ring-accent/60";

  return (
    <div className="shrink-0 px-1.5">
      <div
        ref={track}
        className="relative h-14 cursor-pointer touch-none overflow-hidden rounded-md bg-row"
        onPointerDown={(e) => drag(e, "head")}
      >
        <div className="absolute inset-0 flex">
          {frames.map((src, i) =>
            src ? (
              <img key={i} src={src} alt="" draggable={false} className="fade-in h-full min-w-0 flex-1 object-cover" />
            ) : (
              <div key={i} className="h-full flex-1" />
            ),
          )}
        </div>
        {/* Outside the selection is dimmed. */}
        <div className="pointer-events-none absolute inset-y-0 left-0 bg-bg/75" style={{ width: pct(start) }} />
        <div className="pointer-events-none absolute inset-y-0 right-0 bg-bg/75" style={{ left: pct(end) }} />
        {/* The selection itself: grab its middle to move it. */}
        <div
          className={cn("absolute inset-y-0", !disabled && "cursor-grab active:cursor-grabbing")}
          style={{ left: pct(start), width: `calc(${pct(end)} - ${pct(start)})` }}
          onPointerDown={(e) => (e.altKey ? drag(e, "head") : drag(e, "range"))}
          onDoubleClick={(e) => onSeek(timeAt(e.clientX))}
        />
        <div
          role="slider"
          tabIndex={disabled ? -1 : 0}
          aria-label="Selection start"
          aria-valuemin={0}
          aria-valuemax={duration}
          aria-valuenow={start}
          aria-valuetext={formatTime(start)}
          className={cn(handle, "rounded-l-md")}
          style={{ left: pct(start) }}
          onPointerDown={(e) => drag(e, "start")}
          onKeyDown={(e) => keys(e, "start")}
        >
          <span className="h-5 w-0.5 rounded-full bg-bg/50" />
        </div>
        <div
          role="slider"
          tabIndex={disabled ? -1 : 0}
          aria-label="Selection end"
          aria-valuemin={0}
          aria-valuemax={duration}
          aria-valuenow={end}
          aria-valuetext={formatTime(end)}
          className={cn(handle, "-translate-x-full rounded-r-md")}
          style={{ left: pct(end) }}
          onPointerDown={(e) => drag(e, "end")}
          onKeyDown={(e) => keys(e, "end")}
        >
          <span className="h-5 w-0.5 rounded-full bg-bg/50" />
        </div>
        <div className="pointer-events-none absolute inset-y-0 z-20 w-0.5 -translate-x-1/2 bg-accent" style={{ left: pct(current) }} />
      </div>
      <div className="mt-1 flex justify-between text-[10px] tabular-nums text-faint">
        <span>0:00</span>
        <span>{formatDuration(duration / 2)}</span>
        <span>{formatDuration(duration)}</span>
      </div>
    </div>
  );
}
