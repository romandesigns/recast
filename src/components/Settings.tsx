import { Square } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";

import { Button } from "@/components/ui/button";
import { Collapse } from "@/components/ui/collapse";
import { Input } from "@/components/ui/input";
import { Segmented } from "@/components/ui/segmented";
import { Slider } from "@/components/ui/slider";
import { Switch } from "@/components/ui/switch";
import { TagEditor } from "@/components/TagEditor";
import { Progress } from "@/components/ui/progress";
import type { AudioFormat, ImageFormat, Quality, StemModel, VideoFormat } from "@/lib/api";
import { type Kind, useStore } from "@/store";

function Field({ label, hint, children }: { label: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1.5 pt-4">
      <span className="text-xs font-medium text-dim">{label}</span>
      {children}
      {hint && <p className="text-[11px] leading-relaxed text-faint">{hint}</p>}
    </div>
  );
}

const IMAGE_FORMATS: { value: ImageFormat; label: string }[] = [
  { value: "jpg", label: "JPG" },
  { value: "png", label: "PNG" },
  { value: "webp", label: "WebP" },
  { value: "avif", label: "AVIF" },
  { value: "gif", label: "GIF" },
  { value: "bmp", label: "BMP" },
  { value: "tiff", label: "TIFF" },
];

const FORMAT_HINT: Record<ImageFormat, string> = {
  jpg: "Photos. Transparent areas become white.",
  png: "Lossless; keeps transparency. Large for photos.",
  webp: "Smaller than JPG at the same quality; keeps transparency.",
  avif: "Smallest files; slower to encode. Not every app opens it yet.",
  gif: "256 colours. Animated GIFs stay animated.",
  bmp: "Uncompressed. Only for software that needs it.",
  tiff: "Lossless, for print and editing.",
};

const LOSSY: ImageFormat[] = ["jpg", "webp", "avif"];

function ImageSettings({ disabled }: { disabled: boolean }) {
  const image = useStore((s) => s.image);
  const setImage = useStore((s) => s.setImage);
  return (
    <>
      <Field label="Convert to" hint={FORMAT_HINT[image.format]}>
        <Segmented
          aria-label="Image format"
          value={image.format}
          onChange={(format) => setImage({ format })}
          options={IMAGE_FORMATS}
          disabled={disabled}
          className="grid grid-cols-4"
        />
      </Field>
      <Collapse open={LOSSY.includes(image.format)}>
        <Field label="Quality">
          <div className="flex items-center gap-3">
            <Slider aria-label="Quality" value={image.quality} min={1} max={100} onChange={(quality) => setImage({ quality })} disabled={disabled} />
            <span className="w-8 shrink-0 text-right text-xs tabular-nums">{image.quality}</span>
          </div>
        </Field>
      </Collapse>
      <Field label="Longest side">
        <Segmented
          aria-label="Maximum size"
          value={String(image.maxDim)}
          onChange={(v) => setImage({ maxDim: Number(v) })}
          disabled={disabled}
          className="grid grid-cols-4"
          options={[
            { value: "0", label: "Original" },
            { value: "3840", label: "3840" },
            { value: "2048", label: "2048" },
            { value: "1280", label: "1280" },
          ]}
        />
      </Field>
    </>
  );
}

const LIMITS = [16, 64, 100, 2000];

/** Holds the text being typed so the field can be emptied mid-edit; only a
 *  valid number reaches the store, and leaving the field restores it. */
function LimitInput({
  value,
  onChange,
  disabled,
  "aria-label": ariaLabel = "Custom size limit in MB",
}: {
  value: number;
  onChange: (n: number) => void;
  disabled: boolean;
  "aria-label"?: string;
}) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => setDraft(String(value)), [value]);
  return (
    <Input
      aria-label={ariaLabel}
      inputMode="numeric"
      value={draft}
      disabled={disabled}
      onChange={(e) => {
        const text = e.target.value.replace(/[^\d.]/g, "");
        setDraft(text);
        const n = Number(text);
        if (n >= 1) onChange(n);
      }}
      onBlur={() => setDraft(String(value))}
      className="pr-7"
    />
  );
}

const VIDEO_FORMATS: { value: VideoFormat; label: string; title: string }[] = [
  { value: "mp4_h264", label: "MP4", title: "MP4 · H.264 — plays everywhere" },
  { value: "mp4_h265", label: "HEVC", title: "MP4 · H.265 — about half the size, newer devices" },
  { value: "webm_av1", label: "WebM", title: "WebM · AV1 — smallest, slowest to encode" },
  { value: "mkv_h264", label: "MKV", title: "MKV · H.264" },
  { value: "mov_h264", label: "MOV", title: "MOV · H.264" },
  { value: "mp3", label: "MP3", title: "Audio only" },
];

const RESOLUTIONS = [
  { value: "0", label: "Original" },
  { value: "1080", label: "1080p" },
  { value: "720", label: "720p" },
  { value: "480", label: "480p" },
];

function VideoSettings({ disabled }: { disabled: boolean }) {
  const video = useStore((s) => s.video);
  const setVideo = useStore((s) => s.setVideo);
  const whatsapp = video.mode === "whatsapp";

  return (
    <>
      <Field label="Mode">
        <Segmented
          aria-label="Video mode"
          value={video.mode}
          onChange={(mode) => setVideo({ mode })}
          disabled={disabled}
          className="grid grid-cols-2"
          options={[
            { value: "whatsapp", label: "WhatsApp" },
            { value: "convert", label: "Convert" },
          ]}
        />
      </Field>

      <Collapse open={whatsapp}>
        <Field
          label="Max file size"
          hint="Always one file. Long videos are lowered in resolution rather than blurred, so they stay sharp. Send it as Document (up to 2 GB) so WhatsApp doesn't compress it again."
        >
          <div className="flex gap-1.5">
            <Segmented
              aria-label="Size limit presets"
              value={LIMITS.includes(video.limitMb) ? String(video.limitMb) : "custom"}
              onChange={(v) => v !== "custom" && setVideo({ limitMb: Number(v) })}
              disabled={disabled}
              className="grid flex-1 grid-cols-4"
              options={LIMITS.map((mb) => ({ value: String(mb), label: mb >= 1000 ? `${mb / 1000} GB` : `${mb}` }))}
            />
            <div className="relative w-20 shrink-0">
              <LimitInput value={video.limitMb} onChange={(limitMb) => setVideo({ limitMb })} disabled={disabled} />
              <span className="pointer-events-none absolute top-1/2 right-2 -translate-y-1/2 text-[11px] text-faint">MB</span>
            </div>
          </div>
        </Field>
        <Field label="Max resolution" hint="Never upscales. Goes lower automatically when the size limit needs it.">
          <Segmented
            aria-label="Resolution"
            value={String(video.shortSide)}
            onChange={(v) => setVideo({ shortSide: Number(v) })}
            disabled={disabled}
            className="grid grid-cols-4"
            options={RESOLUTIONS}
          />
        </Field>
        <label className="flex items-center justify-between gap-3 pt-4">
          <span className="flex flex-col">
            <span className="text-xs font-medium text-dim">Limit to 30 fps</span>
            <span className="text-[11px] text-faint">Halves the size of 60 fps phone video</span>
          </span>
          <Switch aria-label="Limit to 30 fps" checked={video.capFps} onChange={(capFps) => setVideo({ capFps })} disabled={disabled} />
        </label>
      </Collapse>

      <Collapse open={!whatsapp}>
        <Field label="Convert to" hint={VIDEO_FORMATS.find((f) => f.value === video.format)?.title}>
          <Segmented
            aria-label="Video format"
            value={video.format}
            onChange={(format) => setVideo({ format })}
            disabled={disabled}
            className="grid grid-cols-3"
            options={VIDEO_FORMATS}
          />
        </Field>
        <Field label="Quality">
          <Segmented<Quality>
            aria-label="Quality"
            value={video.quality}
            onChange={(quality) => setVideo({ quality })}
            disabled={disabled}
            className="grid grid-cols-3"
            options={[
              { value: "high", label: "High" },
              { value: "balanced", label: "Balanced" },
              { value: "small", label: "Small" },
            ]}
          />
        </Field>
        <Collapse open={video.format !== "mp3"}>
          <Field label="Resolution">
            <Segmented
              aria-label="Resolution"
              value={String(video.shortSide)}
              onChange={(v) => setVideo({ shortSide: Number(v) })}
              disabled={disabled}
              className="grid grid-cols-4"
              options={RESOLUTIONS}
            />
          </Field>
        </Collapse>
      </Collapse>
    </>
  );
}

const AUDIO_FORMATS: { value: AudioFormat; label: string; title: string }[] = [
  { value: "mp3", label: "MP3", title: "Plays everywhere" },
  { value: "m4a", label: "M4A", title: "AAC. Smaller than MP3 at the same quality; Apple's default" },
  { value: "opus", label: "Opus", title: "Best quality per MB, ideal for voice; newer players" },
  { value: "ogg", label: "OGG", title: "Vorbis. Open format, games and Linux" },
  { value: "flac", label: "FLAC", title: "Lossless, about half the size of WAV" },
  { value: "wav", label: "WAV", title: "Uncompressed, for editing software" },
];
const LOSSLESS: AudioFormat[] = ["flac", "wav"];
const BITRATES = [96, 128, 160, 192, 256, 320];
const MAX_KBPS: Partial<Record<AudioFormat, number>> = { mp3: 320 };

function bitrateHint(format: AudioFormat, kbps: number, sourceKbps: number): string {
  const max = MAX_KBPS[format];
  if (max && kbps > max) return `MP3 tops out at ${max} kbps; that's what you'll get.`;
  if (sourceKbps > 0 && kbps > sourceKbps * 1.05)
    return `Above the source's ~${sourceKbps} kbps: the file gets bigger, not better.`;
  if (format === "opus" && kbps >= 160) return "Opus is already transparent around 128–160 kbps.";
  return kbps >= 256 ? "Transparent for almost all listeners." : kbps >= 160 ? "Very good; hard to tell from the source." : kbps >= 128 ? "Good for most listening." : "Small files; fine for speech.";
}

function Toggle({ label, hint, checked, onChange, disabled }: { label: string; hint: string; checked: boolean; onChange: (v: boolean) => void; disabled: boolean }) {
  return (
    <label className="flex items-center justify-between gap-3 pt-3">
      <span className="flex min-w-0 flex-col">
        <span className="text-xs font-medium text-dim">{label}</span>
        <span className="text-[11px] text-faint">{hint}</span>
      </span>
      <Switch aria-label={label} checked={checked} onChange={onChange} disabled={disabled} />
    </label>
  );
}

const FADES = [
  { value: "0", label: "Off" },
  { value: "1", label: "1s" },
  { value: "3", label: "3s" },
  { value: "5", label: "5s" },
];

function AudioSettings({ disabled }: { disabled: boolean }) {
  const audio = useStore((s) => s.audio);
  const setAudio = useStore((s) => s.setAudio);
  const stems = useStore((s) => s.stems);
  const install = useStore((s) => s.stemsInstall);
  const installStems = useStore((s) => s.installStems);
  const ready = useStore((s) => s.items.filter((i) => i.kind === "audio" && i.info?.hasAudio).length);
  const process = audio.mode === "process";
  const tags = audio.mode === "tags";
  // Highest source bitrate among the queued files, to warn when a target
  // would only add size.
  const sourceKbps = useStore((s) =>
    Math.max(0, ...s.items.filter((i) => i.kind === "audio" && i.info?.bitrateKbps && !i.info.width).map((i) => i.info!.bitrateKbps!)),
  );

  return (
    <>
      <Field label="Mode">
        <Segmented
          aria-label="Audio mode"
          value={audio.mode}
          onChange={(mode) => setAudio({ mode })}
          disabled={disabled}
          className="grid grid-cols-3"
          options={[
            { value: "process", label: "Convert", title: "Convert & clean up" },
            { value: "stems", label: "Stems", title: "Separate vocals, drums, bass…" },
            { value: "tags", label: "Tags", title: "Edit title, artist, album, cover…" },
          ]}
        />
      </Field>

      <Collapse open={audio.mode === "stems"}>
        {stems.installed ? (
          <Field
            label="Split into"
            hint={
              <>
                Vocals come from a Mel-Band RoFormer, the instruments from Demucs v4 run on what's left, and the stems add back up to the
                original exactly. {stems.gpu ? `Running on ${stems.gpu}.` : "No NVIDIA GPU found: runs on the CPU, several times slower."}
              </>
            }
          >
            <Segmented<StemModel>
              aria-label="Stems"
              value={audio.stemModel}
              onChange={(stemModel) => setAudio({ stemModel })}
              disabled={disabled}
              className="grid grid-cols-3"
              options={[
                { value: "vocals", label: "2 stems", title: "Vocals · Instrumental (karaoke / acapella)" },
                { value: "four", label: "4 stems", title: "Vocals · Drums · Bass · Other" },
                { value: "six", label: "6 stems", title: "Vocals · Drums · Bass · Guitar · Piano · Other" },
              ]}
            />
            <p className="text-[11px] text-dim">
              {
                { vocals: "Vocals · Instrumental", four: "Vocals · Drums · Bass · Other", six: "Vocals · Drums · Bass · Guitar · Piano · Other" }[
                  audio.stemModel
                ]
              }
            </p>
          </Field>
        ) : (
          <div className="mt-4 flex flex-col gap-2 rounded-md bg-row p-3">
            <p className="text-xs">{stems.checking ? "Checking for the separation engine…" : "Stem separation needs a one-time setup"}</p>
            {!stems.checking && (
              <>
                <p className="text-[11px] leading-relaxed text-faint">
                  Installs open-source models (audio-separator: RoFormer + Demucs) into recast's own Python environment. About 3 GB with
                  GPU support. Needs Python 3.10–3.13.
                </p>
                {install && !install.error ? (
                  <div className="flex flex-col gap-1.5">
                    <Progress value={install.progress} />
                    <span className="text-[11px] text-dim">{install.label}…</span>
                  </div>
                ) : (
                  <Button size="sm" onClick={installStems}>
                    Set up stem separation
                  </Button>
                )}
                {install?.error && <p className="text-[11px] text-danger">{install.error}</p>}
              </>
            )}
          </div>
        )}
      </Collapse>

      <Collapse open={!tags}>
        <Field label={process ? "Convert to" : "Save stems as"} hint={AUDIO_FORMATS.find((f) => f.value === audio.format)?.title}>
          <Segmented
            aria-label="Audio format"
            value={audio.format}
            onChange={(format) => setAudio({ format })}
            disabled={disabled}
            className="grid grid-cols-3"
            options={AUDIO_FORMATS}
          />
        </Field>
        <Collapse open={!LOSSLESS.includes(audio.format)}>
          <Field label="Bitrate" hint={bitrateHint(audio.format, audio.bitrate, sourceKbps)}>
            <div className="grid grid-cols-4 gap-1.5">
              <Segmented
                aria-label="Bitrate presets"
                value={BITRATES.includes(audio.bitrate) ? String(audio.bitrate) : "custom"}
                onChange={(v) => v !== "custom" && setAudio({ bitrate: Number(v) })}
                disabled={disabled}
                className="col-span-3 grid grid-cols-3"
                options={BITRATES.map((b) => ({ value: String(b), label: String(b) }))}
              />
              <div className="relative mt-0.5 self-start">
                <LimitInput
                  aria-label="Custom bitrate in kbps"
                  value={audio.bitrate}
                  onChange={(bitrate) => setAudio({ bitrate })}
                  disabled={disabled}
                />
                <span className="pointer-events-none absolute top-1/2 right-1.5 -translate-y-1/2 text-[10px] text-faint">k</span>
              </div>
            </div>
          </Field>
        </Collapse>
      </Collapse>

      <Collapse open={tags}>
        <TagEditor disabled={disabled} />
      </Collapse>

      <Collapse open={process}>
        <Field label="Normalize loudness" hint="Measures first, then applies one even gain: no pumping.">
          <Segmented
            aria-label="Loudness target"
            value={String(audio.normalize)}
            onChange={(v) => setAudio({ normalize: Number(v) })}
            disabled={disabled}
            className="grid grid-cols-4"
            options={[
              { value: "0", label: "Off" },
              { value: "-14", label: "Music", title: "−14 LUFS: Spotify, YouTube, Apple Music" },
              { value: "-16", label: "Podcast", title: "−16 LUFS: podcasts and spoken word" },
              { value: "-23", label: "Broadcast", title: "−23 LUFS: EBU R128 TV/radio" },
            ]}
          />
        </Field>
        <Field label="Speed" hint="Pitch stays the same.">
          <Segmented
            aria-label="Speed"
            value={String(audio.speed)}
            onChange={(v) => setAudio({ speed: Number(v) })}
            disabled={disabled}
            className="grid grid-cols-6"
            itemClassName="px-1"
            options={[0.5, 0.75, 1, 1.25, 1.5, 2].map((s) => ({ value: String(s), label: `${s}×` }))}
          />
        </Field>
        <div className="grid grid-cols-2 gap-2">
          <Field label="Fade in">
            <Segmented
              aria-label="Fade in"
              value={String(audio.fadeIn)}
              onChange={(v) => setAudio({ fadeIn: Number(v) })}
              disabled={disabled}
              className="grid grid-cols-4"
              itemClassName="px-1"
              options={FADES}
            />
          </Field>
          <Field label="Fade out">
            <Segmented
              aria-label="Fade out"
              value={String(audio.fadeOut)}
              onChange={(v) => setAudio({ fadeOut: Number(v) })}
              disabled={disabled}
              className="grid grid-cols-4"
              itemClassName="px-1"
              options={FADES}
            />
          </Field>
        </div>
        <div className="pt-1">
          <Toggle
            label="Trim silence"
            hint="Cuts dead air at the start and end"
            checked={audio.trimSilence}
            onChange={(trimSilence) => setAudio({ trimSilence })}
            disabled={disabled}
          />
          <Toggle
            label="Reduce background noise"
            hint="Hiss, hum, fans and room tone"
            checked={audio.denoise}
            onChange={(denoise) => setAudio({ denoise })}
            disabled={disabled}
          />
          <Toggle label="Mono" hint="One channel, half the size" checked={audio.mono} onChange={(mono) => setAudio({ mono })} disabled={disabled} />
          <Collapse open={ready > 1}>
            <Toggle
              label="Join into one file"
              hint="In list order, with the steps above applied to the result"
              checked={audio.join}
              onChange={(join) => setAudio({ join })}
              disabled={disabled}
            />
          </Collapse>
        </div>
      </Collapse>
    </>
  );
}

const NOUNS: Record<Kind, [string, string]> = { image: ["image", "images"], video: ["video", "videos"], audio: ["file", "files"] };

export function Settings({ kind }: { kind: Kind }) {
  const items = useStore((s) => s.items).filter((i) => i.kind === kind);
  const running = useStore((s) => s.running[kind]);
  const start = useStore((s) => s.start);
  const stop = useStore((s) => s.stop);
  const ffmpegOk = useStore((s) => s.ffmpeg?.ok ?? true);
  const audio = useStore((s) => s.audio);
  const stemsReady = useStore((s) => s.stems.installed);

  const usable = (i: (typeof items)[number]) => i.info && (kind !== "audio" || i.info.hasAudio);
  const pending = items.filter((i) => i.status === "ready").length;
  const redo = items.filter((i) => ["done", "error", "canceled"].includes(i.status) && usable(i)).length;
  const n = pending || redo;
  const noun = NOUNS[kind][n === 1 ? 0 : 1];
  const stemMode = kind === "audio" && audio.mode === "stems";
  const joining = kind === "audio" && audio.mode === "process" && audio.join && n > 1;
  const verb = stemMode ? "Separate" : joining ? "Join" : "Convert";
  const blocked = n === 0 || !ffmpegOk || (stemMode && !stemsReady);

  const tagMode = kind === "audio" && audio.mode === "tags";
  const selected = useStore((s) => s.selected.filter((id) => s.items.some((i) => i.id === id && i.tags)).length);
  const draft = useStore((s) => s.tagDraft);
  const saving = useStore((s) => s.savingTags);
  const saveTags = useStore((s) => s.saveTags);
  const dirty = Object.keys(draft.fields).length > 0 || draft.cover !== null;

  let label = `Add ${NOUNS[kind][1]} to start`;
  if (stemMode && !stemsReady) label = "Set up stem separation first";
  else if (n > 0) label = `${verb}${pending ? "" : " again"} · ${n} ${noun}`;

  return (
    <div className="flex h-full flex-col">
      <div className="flex-1 overflow-y-auto px-4 pb-4">
        {kind === "image" ? (
          <ImageSettings disabled={running} />
        ) : kind === "video" ? (
          <VideoSettings disabled={running} />
        ) : (
          <AudioSettings disabled={running || saving} />
        )}
      </div>
      <div className="shrink-0 p-3">
        {tagMode ? (
          <Button variant="accent" size="lg" className="w-full" disabled={!dirty || selected === 0 || saving} onClick={saveTags}>
            {saving
              ? "Saving…"
              : !dirty
                ? selected === 0
                  ? "Select songs to edit"
                  : "No changes yet"
                : `Save tags · ${selected} ${selected === 1 ? "song" : "songs"}`}
          </Button>
        ) : running ? (
          <Button size="lg" className="w-full" onClick={() => stop(kind)}>
            <Square className="fill-current" />
            Stop
          </Button>
        ) : (
          <Button variant="accent" size="lg" className="w-full" disabled={blocked} onClick={() => start(kind)}>
            {label}
          </Button>
        )}
      </div>
    </div>
  );
}
