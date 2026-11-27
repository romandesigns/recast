# recast

Desktop app for converting images, video and audio locally: long videos
fitted into one WhatsApp-sized file without turning to mush, GIFs from any
part of a video, audio clean-up, tag editing, and stem separation.

Tauri 2 (Rust) + React 19 + Tailwind 4 + shadcn/ui on Base UI. Every
conversion is an `ffmpeg` call; nothing leaves the machine.

## Run

Needs `ffmpeg` and `ffprobe` on PATH (or `RECAST_FFMPEG_DIR` pointing at the
folder holding them). They are not bundled: the builds with libx264/libx265
are GPL, and a system install updates on its own schedule.

```sh
bun install
bun run app       # dev window with hot reload
bun run bundle    # release build + NSIS installer in src-tauri/target/release/bundle/
```

Rust tests: `cargo test --manifest-path src-tauri/Cargo.toml`.

## What it does

**Images** → JPG, PNG, WebP, AVIF, GIF, BMP, TIFF, with quality and an
optional longest-side cap. Transparent images going to JPG/BMP are composited
onto white (not the black ffmpeg would leave). Animated GIFs stay animated
when the target is GIF or WebP.

**Video, WhatsApp mode.** Always **one file** under a size limit (16 MB, 64,
100, 2 GB, or any number). The limit fixes the bitrate; what's left to choose
is resolution. Each resolution has a *quality floor*, the H.264 bitrate below
which it visibly breaks into blocks (`src-tauri/src/plan.rs`). The planner
walks down from your max resolution (1080 → 720 → 540 → 480 → 360) and takes
the first rung the budget can keep clean, since a sharp 720p beats a blocky
1080p. If even 360p falls short, the row warns that a bigger limit would
help. If the limit is physically impossible for the length, the row says
what size it needs. The queue shows the plan (size, resolution, bitrate)
before anything runs. (An earlier version split long videos into parts;
removed 2026-10-18, since one file is what gets sent.)

Encodes are two-pass x264 (High profile, 8-bit 4:2:0, AAC, `+faststart`),
which is what hits a byte target precisely. The file's size is checked
afterwards, and pass 2 is redone a little lower if it overshot.

Tip: send it as **Document**, not Gallery (up to 2 GB), and WhatsApp will
not recompress it a second time.

**Video, Convert mode** → MP4 (H.264 or HEVC), WebM (AV1), MKV, MOV, or MP3
audio, at High / Balanced / Small quality and an optional resolution cap.

**Video, Make a GIF** (the GIF mode, or "Make a GIF" on any video in the
list). Pick a section on a timeline with a filmstrip: drag the start and end
handles (or the whole selection), type exact times (`mm:ss.mmm`), use "Set
start/end here" at the playhead, and step or nudge one frame at a time
(Space plays, ←/→ step, I/O set start/end). The preview plays the selection
at the chosen speed and loops the way the GIF will.

- Speed 0.25×–4× or any value from 0.1× to 10×; the GIF's length is shown.
- Loop forever, play once, or play N times in total. GIF stores *repeats*
  (NETSCAPE2.0 count N plays N+1 times), so "3 times" is written as
  `-loop 2`, and "once" writes no loop block at all.
- Ping-pong (forward, then backward), for selections short enough to hold
  in memory (600 frames / 512 MB at output size).
- Options: width (Original, 720, 480, 320; never upscales, keeps the aspect
  ratio), 10/12/15/24 fps, and five quality steps from 64 colours with a
  coarse ordered dither to 256 colours with error diffusion.
- A size estimate measured from a quick 16-frame sample encode at the real
  settings. Long (> 60 s), very large or alpha sources get a warning.
- Two-pass palette: `palettegen=stats_mode=diff`, then `paletteuse` with
  `diff_mode=rectangle`, so still areas stay identical between frames.
  Speed is `setpts`, then `fps`, then lanczos scaling, before the palette.
  The cut is an input seek (`-ss`/`-t`), frame-accurate and fast.
- Variable-frame-rate phone video comes out at a steady rate, rotated phone
  video comes out upright, transparency (tested with VP9 WebM alpha)
  is kept as GIF's on/off kind, and audio is ignored.
- Formats the preview can't play (HEVC without the Windows extension, AVI,
  WMV…) get a temporary low-res H.264 preview copy; the GIF is still made
  from the original.
- Progress for both passes, Stop deletes the partial file, and the result
  has Open and Show in folder. GIFs go wherever converted files go.

**Audio, Convert & clean up** → MP3, M4A (AAC), Opus, OGG, FLAC or WAV, at
any bitrate (presets 96–320 kbps or a custom number; each encoder's ceiling
is enforced, and the panel warns when the target exceeds the source's).
Tags and cover art are copied from the source onto every output with lofty,
since ffmpeg's `-map_metadata` loses Opus/OGG tags and all covers.
Videos dropped on the Audio tab are processed for their soundtrack. Optional
steps, all in one ffmpeg filter graph:

- Loudness normalisation to −14 (music), −16 (podcast) or −23 LUFS
  (broadcast). Two-pass: measure, then one linear gain, so music doesn't pump.
- Trim silence at the start and end (a `silencedetect` scan, then an exact
  cut; pauses in the middle are kept).
- Background noise reduction (`afftdn`, gentle settings).
- Speed 0.5×–2× with pitch preserved, fade in/out, mono.
- Join several files into one, in list order.

**Audio, Separate stems**: 2 (vocals / instrumental), 4 (vocals, drums,
bass, other) or 6 (adds guitar, piano). Runs
[python-audio-separator](https://github.com/nomadkaraoke/python-audio-separator)
(MIT) in a Python environment recast owns, at
`%LOCALAPPDATA%\io.wavystack.recast\stems-env`. Set it up from the Audio tab (one click,
~3 GB with CUDA, needs Python 3.10–3.13), and models download on first use.

Each stem comes from the strongest open model for it, by the SDR scores in
audio-separator's model list: Mel-Band RoFormer (Kim) for vocals (12.6 dB,
vs 10.8 for Demucs), then Demucs v4 (`htdemucs_ft`, or `htdemucs_6s` for
6 stems) on the remaining instrumental. The complementary stems
(instrumental, other) are computed by subtraction, so the stems sum back to
the original exactly. Measured: 108 dB reconstruction SNR, against 12 dB
when using the models' own complement outputs. On an RTX 5090 a minute of
music separates in about 10 seconds. See `src-tauri/src/separate.py`.

**Audio, Tags**: edit title, artist, album, album artist, genre, year,
track/total, disc, composer, comment and cover art on one song or many.
Written in place by [lofty](https://github.com/Serial-ATA/lofty-rs)
(MIT/Apache-2.0), so the audio is never re-encoded. Covers ID3v2 (MP3, WAV,
AIFF), Vorbis comments (FLAC, OGG, Opus) and MP4 (M4A). With several songs
selected, fields that differ show "Multiple values", and only fields you
touch are written: set the album on twenty songs and their titles stay.
"Number tracks in list order" fills in track 1..N and the total.

## Install

`bun run bundle` produces
`src-tauri/target/release/bundle/nsis/recast_0.2.0_x64-setup.exe`. It is a
per-user install (no admin) with a Choose Install Location page, defaulting
to `%LOCALAPPDATA%\recast`.

The installer also creates recast's own output folder, `Documents\recast`
(`src-tauri/windows/hooks.nsh`); the app re-creates it on launch if needed.
Where outputs go is chosen from the folder menu in the header: the recast
folder, next to the originals, or any other folder. The choice is saved in
`settings.json` under `%APPDATA%\io.wavystack.recast`. Uninstalling keeps
`Documents\recast`, since it holds your files.

Where things live:

| What | Where |
|---|---|
| Program | install dir, default `%LOCALAPPDATA%\recast` |
| Converted files | `Documents\recast` by default (changeable) |
| Settings | `%APPDATA%\io.wavystack.recast\settings.json` |
| Stems engine + models (~3 GB) | `%LOCALAPPDATA%\io.wavystack.recast` |

Outputs never overwrite anything; names are numbered ` (2)`, ` (3)` on collision. Cancelled or failed
encodes delete their partial file.

## Layout

```
src-tauri/src/
  plan.rs    WhatsApp resolution/bitrate planner (pure, unit-tested)
  video.rs   WhatsApp + convert pipelines
  gif.rs     GIF planner, ffmpeg graphs, preview copy, filmstrip, size probe
  image.rs   image filter graphs and codec args
  audio.rs   audio clean-up graph, two-pass loudnorm, silence trim, join
  stems.rs   stems venv status/install, separation job
  tags.rs    tag read/write/copy (lofty)
  separate.py  Python worker (embedded in the binary), JSON-lines protocol
  media.rs   ffprobe parsing (rotation-aware), thumbnails
  run.rs     ffmpeg runner: -progress parsing, events, cancellation
src/
  store.ts   queue, settings, job runner (zustand)
  components/ui/  vendored shadcn components on Base UI
  components/gif/ GIF editor (preview, timeline) and its settings panel
```

The palette follows the workspace 60/30/10 rule and has no borders anywhere;
see the comment block in `src/index.css`.
