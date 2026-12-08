# Video

## Two renderers

Both take the chosen `thumbnail.png` and the mastered `audio.mp3` and write `video.mp4`.

### ffmpeg (fast, explicit)

`media::assemble_video` builds a 1080p30 video in about two minutes. Slow zoom, soft sprite particles, waveform band and fades. It is deterministic and needs no Node.

```bash
melodias video output/<slug>
# or
VIDEO_RENDERER=ffmpeg make generate URL='...' VIBE='...'
```

It is used only when requested. The pipeline does not fall back to it.

### Remotion (default)

The `video/` project renders a richer composition in about twelve minutes:

- Slow pan and zoom (Ken Burns) on the still; the drift direction comes from the preset (`driving` sweeps sideways, `calm` tilts up, anything else drifts the other way).
- A subtle cinematic screen shake (`ScreenShake`, `subtle` preset) over the zoom.
- A few procedural dust motes (`Dust`, screen blended, density by preset), no video assets.
- The same `showwaves` waveform line as the fast renderer, with the preset waveform mode, rendered by ffmpeg as a screen-blended overlay.
- A subtle channel label and fades.

The pipeline uses this renderer at the end of every run. If `video/node_modules` or `pnpm` is missing, the run fails in the preflight, before the GPU work, with the command to fix it. There is no silent fallback.

```bash
cd video
pnpm install
cd ..
melodias render output/<slug>
```

`melodias render` copies the still and track into `video/public/current/`, writes `video/props.json` with the duration, channel, particles, preset and zoom, renders the waveform overlay from the audio, and runs `pnpm exec remotion render` with four workers. The previous `video.mp4` is kept as `video-ffmpeg.mp4`.

### Screen shake demo

`ScreenShakeDemo` is a standalone composition, not part of the pipeline. It demonstrates the
reusable `ScreenShake` component (`video/src/ScreenShake.tsx`) on a static JPG: 6 s per preset
(`subtle`, `medium`, `heavy`), with deterministic seeded motion, `translate3d` plus rotation and
an ease-in plus decay envelope. Render it with any still placed under `video/public/`:

```bash
cd video && pnpm exec remotion render src/index.ts ScreenShakeDemo /tmp/shake.mp4 --props='{"src":"current/thumbnail.png"}'
```

### Parallax camera demo

`ParallaxDemo` is a standalone composition, not part of the pipeline. It demonstrates the
reusable `ParallaxCamera` component (`video/src/ParallaxCamera.tsx`) on a static JPG: 4.8 s per
move (`push-in`, `pull-out`, `orbit`, `dolly`, `float`). Two copies of the picture form depth
planes inside a real CSS perspective (the back plane is enlarged, softened and darkened and
travels at 0.4x speed), with a perpetual seeded float under every move:

```bash
cd video && pnpm exec remotion render src/index.ts ParallaxDemo /tmp/parallax.mp4 --props='{"src":"current/thumbnail.png"}'
```

A single move renders as a seamless ping-pong loop (`loop` folds time forth and back, so the
last frame matches the first). Pass `move`, `durationSec` and `cycles`:

```bash
cd video && pnpm exec remotion render src/index.ts ParallaxDemo /tmp/dolly.mp4 --props='{"src":"current/thumbnail.png","move":"dolly","durationSec":60,"cycles":4}'
```

## Assembly presets

Before either renderer runs, the assembly preset reads the vibe and picks the particle layer, the zoom depth and the waveform style. The mapping is deterministic: no model call is involved.

| Preset | Vibe keywords | Particles | Zoom | Waveform |
| --- | --- | --- | --- | --- |
| `calm` | `calm`, `chill`, `soft`, `slow`, `lullaby`, `dream`, `ambient`, `relax` | `bokeh` | `0.04` | `p2p` |
| `standard` | no keyword matched | `both` | `0.08` | `cline` |
| `driving` | `epic`, `fast`, `battle`, `power`, `drums`, `dance`, `storm` | `sparks` | `0.12` | `line` |

The earliest keyword in the vibe wins, so `gentle chase` is calm and `epic calm` is driving. `ASSEMBLY_PRESET` forces `calm`, `driving` or `standard`. `ASSEMBLY_PRESET=manual` keeps the old behavior: `VIDEO_PARTICLES` (`both`, `bokeh` or `sparks`) with the standard zoom and `cline` waveform. The resolved preset is recorded under `video.preset` in `meta.json`, next to `video.particles`, with the matched keyword, `ASSEMBLY_PRESET`, or `manual mode` as its `reason`.

The preset never changes the output shape: width, height, 30 fps, codec, audio and duration stay as configured. On the ffmpeg path it changes the `zoompan` step and ceiling and the `showwaves` mode; the generic sprite particles stay the same. On Remotion it changes the zoom depth, the pan direction and the waveform overlay.

## Short (TikTok vertical)

`melodias short` cuts a 1080x1920 TikTok/Shorts version out of a finished run, with ffmpeg only and no LLMs. It picks the loudest window with `ffmpeg ebur128` unless `--start` is given, then assembles slow zoom, dark bands, waveform and channel titles.

```bash
melodias short output/<slug>
# or
make short DIR=output/<slug>
make short DIR=output/<slug> ARGS="--sec 32 --start 103 --platform tiktok"
make short DIR=output/<slug> ARGS="--sec 32 --start 103 --focus 0.31"
```

Use `--focus left|center|right` (0.25, 0.5, 0.75) or a 0.0-1.0 float when the character sits off-center; the crop and the slow zoom both track that point. The default is `center`.

It writes `short.mp4` plus `work/short-audio.mp3` and records `video.short` with `file`, `start_sec`, `duration_sec`, `focus`, `caption`, `tags` and `platforms` in `meta.json`. It also writes `short.txt` with paste-ready English captions: TikTok and YouTube Shorts sections by default, or a single section with `--platform tiktok|shorts|reels`. The caption reuses the stored YouTube title, one context line from the vibe and at most five discovery hashtags, so the long YouTube description is never pasted as is. It also writes `tags.txt` (same content as the run `tags.txt`, via the shared `youtube::tags_line`) with the run hashtags comma-separated and without `#`, ready for the YouTube tags field; the paths are recorded as `youtube.tags` and `video.short.tags`.

The 1080p overlay clips in `video/public/overlays/` are no longer used by the composition (the still itself pans and zooms); they stay on disk because the site build copies `birds.mp4` from there. The 4K masters in `assets/videos/` are local only and ignored by git.

## Setup notes

- Node 24+ and pnpm are required by default; only the explicit ffmpeg path avoids them.
- `pnpm-workspace.yaml` allows esbuild's build script, which pnpm blocks by default.
- The first render downloads a Headless Shell for Remotion.
- Remotion writes a ~120 MB file for a three minute track, compared to ~42 MB for the ffmpeg version.

## Why a sprite for the ffmpeg path

`drawbox` positions are evaluated once, which produced static squares. The overlay filter with `eval=frame` evaluates the position on every frame, so the particles move. The sprite is a 128x128 radial alpha generated with ffmpeg `geq`, tinted per particle with `colorchannelmixer`.

## Options for richer effects

| Option | What it gives | Cost |
| --- | --- | --- |
| **Remotion** (implemented) | Animated titles, transitions, branded intros and outros, audio-reactive scenes, any CSS/SVG effect | Node project, ~12 min render |
| **Motion Canvas / Revideo** (TS) | Canvas animation with a scene graph | Another rendering pipeline |
| **Kdenlive, Shotcut, DaVinci** | Full manual editing for one-offs | Manual, not reproducible |
| **Blender, MLT, VapourSynth** | Scripted compositing, 3D scenes | Heavy, complex setup |

## Open items

- Title and channel overlays are fixed; they can move to `config.toml` when the video gets more settings.
