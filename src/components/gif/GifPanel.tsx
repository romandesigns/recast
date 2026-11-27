import { openPath, revealItemInDir } from "@tauri-apps/plugin-opener";
import { ChevronDown } from "lucide-react";
import { useState } from "react";

import { Field, LimitInput } from "@/components/fields";
import { FolderIcon, GifIcon, OpenIcon, OptionsIcon, StopIcon, WarningIcon } from "@/components/icons";
import { VideoModeField } from "@/components/Settings";
import { Button } from "@/components/ui/button";
import { Collapse } from "@/components/ui/collapse";
import { Progress } from "@/components/ui/progress";
import { Segmented } from "@/components/ui/segmented";
import { Slider } from "@/components/ui/slider";
import { Switch } from "@/components/ui/switch";
import { basename, cn, formatBytes } from "@/lib/utils";
import { type GifUi, useStore } from "@/store";

const SPEEDS = [0.25, 0.5, 1, 1.5, 2, 4];
const WIDTHS = [
  { value: "0", label: "Original" },
  { value: "720", label: "720" },
  { value: "480", label: "480" },
  { value: "320", label: "320" },
];
const RATES = [10, 12, 15, 24];
/** gif.rs `quality()`: what each step spends. */
const QUALITY: Record<number, [string, string]> = {
  1: ["Smallest", "64 colours, coarse ordered dither"],
  2: ["Small", "128 colours, ordered dither"],
  3: ["Balanced", "256 colours, ordered dither"],
  4: ["High", "256 colours, fine ordered dither"],
  5: ["Best", "256 colours, error-diffusion dither (bigger, can shimmer)"],
};

/** The GIF mode's side panel: speed, loop, output options, the size
 *  estimate and the encode itself. */
export function GifPanel() {
  const gif = useStore((s) => s.gif);
  const setGif = useStore((s) => s.setGif);
  const plan = useStore((s) => s.gifPlan);
  const planError = useStore((s) => s.gifPlanError);
  const job = useStore((s) => s.gifJob);
  const target = useStore((s) => s.items.find((i) => i.id === s.gifTarget));
  const ffmpegOk = useStore((s) => s.ffmpeg?.ok ?? true);
  const makeGif = useStore((s) => s.makeGif);
  const cancelGif = useStore((s) => s.cancelGif);
  const outDir = useStore((s) => s.outDir);
  const [options, setOptions] = useState(false);

  const running = job?.status === "running";
  const set = (patch: Partial<GifUi>) => setGif(patch);
  const customSpeed = !SPEEDS.includes(gif.speed);
  const selection = gif.end - gif.start;

  return (
    <div className="flex h-full flex-col">
      <div className="flex-1 overflow-y-auto px-4 pb-4">
        <VideoModeField disabled={running} />

        <Field
          label="Speed"
          hint={
            plan && (
              <>
                {selection.toFixed(2)} s of video plays in <span className="text-dim">{plan.duration.toFixed(2)} s</span>
              </>
            )
          }
        >
          <div className="grid grid-cols-[1fr_auto] gap-1.5">
            <Segmented
              aria-label="Speed"
              value={customSpeed ? "custom" : String(gif.speed)}
              onChange={(v) => v !== "custom" && set({ speed: Number(v) })}
              disabled={running}
              className="grid grid-cols-6"
              itemClassName="px-1"
              options={SPEEDS.map((s) => ({ value: String(s), label: `${s}×` }))}
            />
            <div className={cn("relative mt-0.5 w-14 self-start transition-opacity", !customSpeed && "opacity-40 focus-within:opacity-100")} title="Custom speed, 0.1–10×">
              <LimitInput
                aria-label="Custom speed"
                value={gif.speed}
                min={0.1}
                max={10}
                onChange={(speed) => set({ speed })}
                disabled={running}
                className="pr-5"
              />
              <span className="pointer-events-none absolute top-1/2 right-1.5 -translate-y-1/2 text-[10px] text-faint">×</span>
            </div>
          </div>
        </Field>

        <Field label="Loop" hint={loopHint(gif)}>
          <div className="grid grid-cols-[1fr_auto] gap-1.5">
            <Segmented<GifUi["loop"]>
              aria-label="Loop"
              value={gif.loop}
              onChange={(loop) => set({ loop })}
              disabled={running}
              className="grid grid-cols-3"
              options={[
                { value: "forever", label: "Forever" },
                { value: "once", label: "Play once" },
                { value: "count", label: "Repeat", title: "Play a set number of times" },
              ]}
            />
            <div className={cn("relative mt-0.5 w-14 self-start transition-opacity", gif.loop !== "count" && "opacity-40 focus-within:opacity-100")}>
              <LimitInput
                aria-label="Number of plays"
                value={gif.plays}
                min={1}
                max={1000}
                onChange={(plays) => set({ plays: Math.round(plays), loop: "count" })}
                disabled={running}
                className="pr-5"
              />
              <span className="pointer-events-none absolute top-1/2 right-1.5 -translate-y-1/2 text-[10px] text-faint">×</span>
            </div>
          </div>
        </Field>

        <label className="flex items-center justify-between gap-3 pt-4">
          <span className="flex min-w-0 flex-col">
            <span className="text-xs font-medium text-dim">Ping-pong</span>
            <span className={cn("text-[11px]", plan?.pingpongBlocked && gif.pingpong ? "text-danger" : "text-faint")}>
              {plan?.pingpongBlocked ?? "Plays forward, then backward. The preview shows forward only."}
            </span>
          </span>
          <Switch
            aria-label="Ping-pong"
            checked={gif.pingpong && !plan?.pingpongBlocked}
            onChange={(pingpong) => set({ pingpong })}
            disabled={running || !!plan?.pingpongBlocked}
          />
        </label>

        <Button
          variant="ghost"
          aria-expanded={options}
          onClick={() => setOptions(!options)}
          className="mt-4 h-8 w-full justify-start gap-2 px-2 text-xs font-normal aria-expanded:text-fg"
        >
          <OptionsIcon />
          <span className="font-medium">Options</span>
          <span className="min-w-0 flex-1 truncate text-left text-[11px] text-faint">
            {plan ? `${plan.width}×${plan.height} · ${gif.fps} fps · ${QUALITY[gif.quality][0]}` : ""}
          </span>
          <ChevronDown className={cn("!size-3 text-faint transition-transform duration-200", options && "rotate-180")} />
        </Button>
        <Collapse open={options}>
          <div className="px-0.5">
            <Field label="Width" hint="Height follows the aspect ratio. Never upscales.">
              <Segmented
                aria-label="Width"
                value={String(gif.width)}
                onChange={(v) => set({ width: Number(v) })}
                disabled={running}
                className="grid grid-cols-4"
                options={WIDTHS}
              />
            </Field>
            <Field label="Frame rate" hint="12–15 fps looks smooth for most GIFs; 24 doubles the size of 12.">
              <Segmented
                aria-label="Frame rate"
                value={String(gif.fps)}
                onChange={(v) => set({ fps: Number(v) })}
                disabled={running}
                className="grid grid-cols-4"
                options={RATES.map((r) => ({ value: String(r), label: `${r}` }))}
              />
            </Field>
            <Field label="Quality" hint={QUALITY[gif.quality][1]}>
              <div className="flex items-center gap-3">
                <Slider aria-label="Quality" value={gif.quality} min={1} max={5} step={1} onChange={(quality) => set({ quality })} disabled={running} />
                <span className="w-14 shrink-0 text-right text-xs">{QUALITY[gif.quality][0]}</span>
              </div>
            </Field>
          </div>
        </Collapse>

        <Estimate />

        {plan && plan.warnings.length > 0 && (
          <ul className="mt-2 flex flex-col gap-1.5">
            {plan.warnings.map((w) => (
              <li key={w} className="fade-in flex gap-1.5 text-[11px] leading-relaxed text-dim">
                <WarningIcon className="mt-px size-3.5 shrink-0 text-danger" />
                {w}
              </li>
            ))}
          </ul>
        )}
        {planError && <p className="mt-2 text-[11px] text-danger">{planError}</p>}
      </div>

      <div className="flex shrink-0 flex-col gap-2 p-3">
        <Result />
        {running ? (
          <div className="flex items-center gap-2">
            <div className="flex min-w-0 flex-1 flex-col gap-1">
              <Progress value={job.progress} />
              <span className="text-[11px] tabular-nums text-dim">
                {job.label ?? "Starting"} · {Math.round(job.progress * 100)}%
              </span>
            </div>
            <Button size="lg" onClick={cancelGif}>
              <StopIcon />
              Stop
            </Button>
          </div>
        ) : (
          <Button
            variant="accent"
            size="lg"
            className="w-full"
            disabled={!target?.info || !plan || !!planError || !ffmpegOk}
            onClick={makeGif}
            title={outDir ? `Saves to ${outDir}` : "Saves next to the video"}
          >
            <GifIcon />
            {target?.info ? "Make GIF" : "Add a video to start"}
          </Button>
        )}
      </div>
    </div>
  );
}

function loopHint(g: GifUi): string {
  if (g.loop === "forever") return "Loops until it's closed, like most GIFs.";
  if (g.loop === "once") return "Stops on the last frame. A few old viewers loop anyway.";
  return g.plays <= 1 ? "Plays once." : `Plays ${g.plays} times in total, then stops on the last frame.`;
}

function Estimate() {
  const plan = useStore((s) => s.gifPlan);
  const est = useStore((s) => s.gifEstimate);
  if (!plan) return null;
  const bytes = est?.bytes ?? plan.estBytes;
  return (
    <div className="mt-4 flex flex-col gap-1 rounded-md bg-row px-3 py-2.5">
      <div className="flex items-baseline justify-between gap-2">
        <span className="text-xs text-dim">Estimated size</span>
        <span className={cn("text-sm tabular-nums transition-opacity", !est && "opacity-60")}>≈ {formatBytes(bytes)}</span>
      </div>
      <p className="text-[11px] tabular-nums text-faint">
        {plan.width}×{plan.height} · {plan.fps} fps · {plan.frames} frames · {plan.duration.toFixed(2)} s
      </p>
      <p className="text-[11px] text-faint">{est ? `Measured from a ${est.sampled}-frame sample` : "Rough guess; measuring a sample…"}</p>
    </div>
  );
}

function Result() {
  const job = useStore((s) => s.gifJob);
  if (!job || job.status === "running") return null;
  if (job.status === "canceled") return <p className="fade-in text-[11px] text-faint">Canceled; the partial file was deleted.</p>;
  if (job.status === "error")
    return (
      <p className="fade-in truncate text-[11px] text-danger" title={job.error}>
        {job.error}
      </p>
    );
  const r = job.result!;
  return (
    <div className="fade-in flex flex-col gap-2 rounded-md bg-row p-2.5">
      <p className="truncate text-xs" title={r.path}>
        {basename(r.path)}
      </p>
      <p className="text-[11px] tabular-nums text-dim">
        {formatBytes(r.bytes)} · {r.frames} frames · {r.duration.toFixed(2)} s
      </p>
      <div className="grid grid-cols-2 gap-1.5">
        <Button size="sm" onClick={() => openPath(r.path)}>
          <OpenIcon />
          Open
        </Button>
        <Button size="sm" onClick={() => revealItemInDir(r.path)}>
          <FolderIcon />
          Show in folder
        </Button>
      </div>
    </div>
  );
}
