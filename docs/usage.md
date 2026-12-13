# Usage

## TUI

![melodias-studio TUI](assets/tui.png)

```bash
melodias
```

The reference URL is optional. Leave it empty to run from the vibe alone; a configured `AUDIO_REFERENCE` is still used when it is set, so press `Ctrl+R` to force vibe-only. The URL only conditions timbre. The cast selector sets `IMAGE_COMPOSITION` for this run without touching env or config.

- `Tab` switches between the URL, the vibe and the cast.
- `Enter` moves to the next field, then starts the run from the cast field.
- `Left`/`Right` (or `1`...`5`) on the cast field cycles `Auto`, `Solo`, `Duo`, `Group`, `Landscape`. `Auto` keeps the configured `IMAGE_COMPOSITION`; `Duo` is `two anime characters in a scene`.
- `Ctrl+R` toggles vibe-only, which passes `reference: false` and skips the reference stages even when `AUDIO_REFERENCE` is set. A non-empty URL and vibe-only cannot be combined.
- `Esc` or `Ctrl+C` quits, only once the run finished.

When the pools are ready the run pauses on a review screen. Pick one image and one audio draft with `1-9`, switch sections with `Tab`, and continue with `Enter`. The candidates live under `output/<slug>/candidates/`; open them to compare.

![Review screen](assets/tui-review.png)

Each stage shows its state, the progress bar tracks how many are done, and the log prints every step, including the prompt the LLM wrote and the seed of the take. A splash with the version appears for a moment on start.

## Headless run

Passing the reference URL and the vibe as arguments runs the same pipeline without the full screen UI. Each stage is printed as its own colored group with an icon, and tool output from `yt-dlp`, `ffmpeg` and `ssh` goes to the run log instead of the screen:

```bash
MELODIAS_LOG=output/run.log melodias 'https://www.youtube.com/watch?v=...' 'epic 8-bit orchestral finale'
```

A vibe on its own is a vibe-only run. Stages 4 to 6 (Download, Reference, Upload) report `skipped` for the source window, but stage 0 still composes a validated symbolic loop and stage 6 renders it to `work/composition-guide.wav`, pushes it as `<slug>-guide.wav` and conditions the ACE-Step drafts on that server-side guide path instead of running without `reference_audio`. `meta.json` stores `"source_url": null`, `audio.reference` holds the effective reference (the guide path when no remote reference exists), and `audio.composition` holds the mode, file and validation summary:

```bash
melodias 'epic 8-bit orchestral finale'
melodias 'epic 8-bit orchestral finale' --no-reference
```

`--no-reference` makes the intent explicit and overrides a configured `AUDIO_REFERENCE`. Combining it with a URL is a usage error, and a single argument that looks like a URL (`https://`, any scheme, `www.`, `youtu.be/` or `youtube.com/`) is rejected instead of being used as a vibe. The first of two arguments must also look like a URL, so `melodias epic finale` without quotes is rejected with a hint to quote the multi-word vibe.

`--audio-only` regenerates only the soundtrack of an existing run in the same output directory. The image pool and the video render report `skipped`: the thumbnail and `video.mp4` must already exist from a full run, the new audio drafts are reviewed against the reused thumbnail, and `meta.json` records `"audio_only": true`. It combines with a URL, `--no-reference` and `--resume` like a normal run:

```bash
melodias 'dark driving EDM yandere anthem, scarlet rose obsession' --no-reference --audio-only
# or
make generate VIBE='...' NO_REFERENCE=1 AUDIO_ONLY=1
```

Without the flag, a URL runs the download path only when `AUDIO_REFERENCE` is empty. When both are set, `AUDIO_REFERENCE` wins, the log warns that the URL was ignored, and `meta.json` records `"source_url": null` because no source was downloaded. In every mode the pushed composition guide wins over the remote reference for the drafts (`guide.or(remote)` in `src/pipeline.rs`): the symbolic score owns the composition, the remote window only conditions the final take.

A subcommand word can also be a vibe. Prefix the run with `--headless`, or put `--` before the vibe, so `melodias score` stays the scoring command while `melodias --headless score` generates a track from the vibe `score`. The same `--` lets a vibe start with a dash: `melodias -- '-epic drone'`.

The headless mode auto-selects the judge suggestion, or the best-scored pair when the judge is off, so use the TUI when you want to choose. The log receives the same lines as plain text, so it can be read later without escape codes. Quote the URL: a YouTube link copied from a playlist carries `&list=` and `&index=`, which the shell would otherwise split. The exit code is non-zero when a stage fails.

A run that dies mid-pipeline can be resumed instead of restarted. Every run saves its stage 0 outputs (image prompt, YouTube draft, arrangement, agents) to `work/stage0.json`, the finished image pool to `work/image-candidates.json`, and the reference window to `work/reference.wav`. Re-running the same vibe and URL with `--resume` reuses each saved artifact it finds and continues at the first missing stage, so a run that died at Audio drafts keeps its composed loop and its generated thumbnails:

```bash
melodias 'https://www.youtube.com/watch?v=...' 'epic 8-bit orchestral finale' --resume
```

In the TUI the same toggle is `Ctrl+U` (the footer shows `resume on`). Resume only reuses artifacts whose vibe and URL match the new request; a state file from another vibe or URL aborts with an explanation instead of mixing runs. A saved image pool that fails the semantic gate is regenerated while the saved stage 0 outputs are still reused. Without `--resume` nothing is reused and the run starts over as before. Runs from before this feature have no saved state, so their first `--resume` runs from the top and saves state for the next one.

The image stage reports its own duration and the size of the PNG it got back, and warns when the server returned something other than the requested size.

## Video

See [video.md](video.md) for how the renderer works and which options exist for richer effects.

Every finished run leaves `video.mp4` next to the audio. If you have a run from before the video stage, assemble it without touching the GPU:

```bash
melodias video output/<slug>
# or
make video DIR=output/<slug>
```

The video is the chosen still with a slow zoom, glowing pixel particles, the audio waveform and edge fades, at `VIDEO_WIDTH` x `VIDEO_HEIGHT` (1920x1080 by default).

### Vertical short

`melodias short` cuts a 1080x1920 vertical out of a finished run with ffmpeg only and no LLM, for TikTok and YouTube Shorts. It picks the loudest window with `ffmpeg ebur128` unless `--start` is given, burns in the short title with a border and shadow, and writes `short.txt` with paste-ready English captions: TikTok and YouTube Shorts sections by default, or one section with `--platform`:

```bash
melodias short output/<slug>
melodias short output/<slug> --sec 32 --platform tiktok
melodias short output/<slug> --sec 32 --start 103 --focus 0.31
# or
make short DIR=output/<slug>
```

The caption reuses the stored YouTube title, one context line from the vibe and at most five discovery hashtags, so the long YouTube description is never pasted as is. Use `--focus left|center|right` (0.25, 0.5, 0.75) or a 0.0-1.0 float to shift the vertical crop when the character is off-center; the default is `center`. It is stored as `video.short.focus` in `meta.json`. The command also writes `tags.txt` with the run hashtags comma-separated and without `#`, ready for the YouTube tags field; the path is recorded as `video.short.tags`. See [video.md](video.md).

### YouTube copy

Every finished run leaves `youtube.txt` next to the video. It is the full description, ready to paste into the upload form, and ends with the hashtags on the last line. Next to it, `tags.txt` holds the same hashtags comma-separated and without `#`, ready for the tags field. The title is stored in `meta.json` under `youtube.title` (plus the tags path under `youtube.tags`) and printed in the run log when the file is written.

The pipeline asks llama-server for the title, the two opening paragraphs and 6 to 8 hashtags while it is already loaded for the thumbnail prompt, so the copy costs no extra model load. If the answer is missing or not valid JSON, the run keeps a static template and uses the vibe as the title instead of failing. The fixed project block and the `#8BitMusic` family of tags live in `src/prompts/channel_about.md`, `src/prompts/youtube_system.md`, `src/prompts/youtube_user.md` and `src/prompts/shorts.toml`; `src/youtube.rs` only renders them, so edit the prompt files to change the channel copy for every future run. The three tool lines take their model labels from `IMAGE_MODEL`, `AUDIO_MODEL` and `CREATIVE_MODEL`.

A finished run can get the copy without the GPU. The command reads `meta.json`, writes `youtube.txt` and updates `meta.youtube` with the static template built from the vibe. It keeps the `youtube.txt` or the copy already stored in `meta.json`, so it does not replace an LLM-written or hand-edited description; `--force` rebuilds the template:

```bash
melodias youtube output/<slug>
melodias youtube output/<slug> --force
# or
make youtube DIR=output/<slug>
make youtube DIR=output/<slug> ARGS=--force
```

`--opencode` asks OpenCode Go for a model-written title, intro and hashtags instead of using the template. It reuses `OPENCODE_API_KEY` and `JUDGE_MODEL`, the same backend as the judge, draws from the Go allowance and needs no GPU. If the key is missing or the call fails, the command keeps the existing copy and logs a warning. A successful call overwrites the run copy, like `--force`:

```bash
melodias youtube output/<slug> --opencode
make youtube DIR=output/<slug> ARGS=--opencode
```

### Judge

Before the review, the run sends the image and audio candidates (three per side by default, more after retry rounds) to a multimodal model as 768 px JPEGs and 15 s clips, and preselects the best pair. The review screen opens with that image and audio selected and a yellow line with the score and reason. Press `Enter` to accept, or pick another pair.

The default backend is OpenCode Go with `gemini-4-argon`, which sees the images and hears the clips in a single call:

```bash
export OPENCODE_API_KEY="..."   # the key from OpenCode Console › Go
melodias
```

With `OPENCODE_API_KEY` absent it uses OpenRouter instead, but OpenRouter requires at least $0.50 in balance for audio inputs, even on the free omni model:

```bash
export OPENROUTER_API_KEY="sk-or-..."
JUDGE_PROVIDER=openrouter melodias
```

The keys can also live in `~/.config/melodias-studio/config.toml`. If neither is set, the judge is skipped and the manual review still works. `JUDGE_ENABLED=false` turns it off explicitly.

To review a finished run without regenerating anything:

```bash
melodias judge output/<slug>
# or
make judge DIR=output/<slug>
```

### Score

`melodias score <dir>` applies the deterministic rubric to a finished run without a GPU or a cloud call. It scores every thumbnail in the pool, every draft and the final pair, prints the per-candidate scores with the worst findings, and writes `work/score.json`.

```bash
melodias score output/<slug>
melodias score output/<slug> --json
# or
make score DIR=output/<slug>
```

The image side is palette, contrast at 168 px, text, glow and saturation. The audio side is loudness, true peak, spectral centroid, energy above 5 kHz, build, silence and length. The run score is 60 % technical and 40 % editorial (the judge verdict, when it exists). A run is accepted at 80 total, 85 technical and 70 editorial; without a verdict, the total equals the technical score. The report prints `reference: none` for a vibe-only run, the stored remote path for a referenced run, or `reference: (not recorded)` for a pre-feature run without the field. `--json` carries the same value, with `null` for a missing field.

The text check uses `tesseract`. Without it, `IMG_TEXT` is skipped and the image side is renormalized over the remaining metrics.

### Symbolic compose

`melodias compose` renders a validated symbolic loop with the CPU synth, no GPU and no network beyond the optional LLM call. It writes `composition.json` (the typed score), `composition.mid`, `audio.wav`, `master.wav` when ffmpeg answers, `work/validation.json` and `meta.json`, then masters through the channel loudnorm chain when ffmpeg answers:

```bash
melodias compose "haunted music box waltz" --bars 16
melodias compose --from work/composition.json --out output/fixed-take
# or
make compose PROMPT="haunted music box waltz" BARS=16
```

Three modes: `--from` renders a hand-written file as is (it still validates before rendering); a prompt with a reachable llama-server runs the Track A agents plus two structured calls (harmony skeleton with at most one repair, motif with at most two) which the builder realizes into exact notes before validating, falling back to the deterministic template when the model answers nothing valid; a prompt without a model falls back to the deterministic template directly (minor 3/4 waltz for calm vibes, driving minor 4/4 otherwise). `--bars` is clamped to 8..32 (`MIN_TEMPLATE_BARS`/`MAX_TEMPLATE_BARS`); the pipeline always builds 16 bars. Every mode validates before rendering, so a file that breaks a theory rule never reaches the synth.

`--song` renders a full-length offline song instead of the short loop: the deterministic template (never an LLM call, so it works with every server down), looped to `--sec` seconds (default `DURATION_SEC`, at least 10) with all four mix presets as `draft-01.wav` to `draft-04.wav`, then the `--mix` preset (default 0, the balanced mix) mastered through the channel loudnorm chain to `audio.mp3`:

```bash
melodias compose "epic 8bit battle theme" --song --sec 210 --mix 0
melodias compose --from work/composition.json --song --sec 60 --out output/fixed-song
# or
make code-audio VIBE="epic 8bit battle theme" SEC=210 MIX=0
```

The song directory is `song-<slug>` by default (`--out` overrides it) and holds `composition.json`, `composition.mid`, the four drafts, `take.wav`, `master.wav`, `audio.mp3`, `work/validation.json` and `meta.json` (with `backend: code`, `song: true`, the seconds and the 1-based mix). `--from` with `--song` renders a hand-written file as a full song the same way.

`--free` renders the same notes produced instead of chiptune: detuned lead, soft pad-like envelopes, a dulled kit and a dotted-eighth echo (`make code-audio VIBE="..." FREE=1`). It is the experimental sandbox outside the channel identity: the pipeline code backend always renders dry, and nothing else in the system assumes the free sound.

The template gives each vibe its own character: the calm words pick a 3/4 waltz, anything else a driving 4/4; the bright words (`sun`, `pop`, `dance`, `summer` and friends in `src/prompts/mood_words.toml`) pick a major key, anything else minor. Tempo, progression cells, drum groove (four-floor, halftime or drive; waltz or lofi) and bass rhythm (walking quarters, eighth drive or breathing halves) all derive from the prompt hash, and the synth voice follows the vibe too (hollow pulse over sine sub for calm, saw over triangle for driving, square or pulse over triangle or sine for bright). Same prompt, same song; nearby prompts diverge across every axis at once.

### Retry loop

The run scores the pool before the review and, when a side misses, regenerates only that side with a patched prompt. The patch is versioned data in `src/prompts/retry_patches.toml` (see `docs/configuration.md` for the prompts layout): `IMG_PALETTE` appends the limited-palette text, `IMG_GLOW` adds the neon negative and the natural-eye positive, and the audio codes append the chiptune, build or continuity text. Every image candidate is post-quantized to `IMAGE_COLORS` unique colors right after generation, so the scored pixels are the shipped pixel art.

The image pool also runs a semantic gate when the judge provider is configured. A vision model checks each batch for subject count, merged bodies, broken hands, limbs through objects, impossible prop placement and ambiguous contact. If every candidate fails, the pool appends the `IMG_SEMANTIC` layout patch and generates another batch. If no candidate passes within the image retry budget, the Image pool stage fails before any audio work. The per-candidate result is kept as `semantic_pass` and `semantic_defects` in `meta.json`; without a judge key, or when the call fails, the gate logs a warning and the deterministic pool continues.

- The image side runs up to two rounds while sd-server is up; the audio side runs at most one when it lost eight points or more, independently of the image result.
- The same code never triggers twice, and the pool stops growing at nine candidates per side.
- `SCORE_ROUNDS` caps the rounds per side; set it to `0` to keep the phase 1 behavior and skip the loop.
- The review opens on the judge suggestion or, without one, on the best-scored pair. The log shows each patch, the scores after each round and why the loop stopped.
- A run that ends below the target is still saved and marked `accepted_by_limit`; `melodias history` and the dashboard show the outcome, and the run log says which side hit its budget.

### Reference library

To condition the thumbnails on a curated set, point `IMAGE_REFERENCES` at a folder (local or mounted SMB) and group the images in concept subfolders:

```bash
export IMAGE_REFERENCES=/mnt/owncloud/melodias-refs
melodias 'https://www.youtube.com/watch?v=...' 'epic 8bit battle theme'
```

The subfolder whose name matches the vibe (longest match) is used; `IMAGE_REFERENCE_CONCEPT=battle` forces one, and `IMAGE_REFERENCE_COUNT=3` changes how many go per generation. The references are sent as `extra_images` to sd-server, rotate between retry rounds, and are recorded per candidate in `meta.json`. The app never mounts the share or copies the images into the repository.

`melodias refs fetch --source pixabay|opengameart` fills the folder and `melodias refs import` imports your own or CC0 packs; both write `sources.jsonl` with the license of every image. See [configuration.md](configuration.md#building-a-library).

### History

Every finished run records itself in a local SQLite database after the video stage, so the next command does not need the run directory. `melodias history` shows the last 20 runs with their outcome (`accepted`, `accepted_by_limit` or `below_target`); `findings` ranks the codes by the points they cost; `trend` averages by day, week or month. `--json` and `--csv` feed a script, and the whole view only reads:

```bash
melodias history
melodias history findings
melodias history trend --by week
melodias history --json
# or
make history ARGS=findings
```

The file is `history.db` next to `config.toml`, and `MELODIAS_DB` overrides it. Runs made before the write existed are added with `make backfill`. See [configuration.md](configuration.md#history) for the schema, permissions and failure behavior.

### Dashboard

`melodias dashboard` serves a read-only page at `http://127.0.0.1:7373/` with the score over runs, the findings that cost the most, the outcome mix and the run table. The home also shows totals for runs, acceptance, spend, time, findings, lost points, candidates and retry patches. A left sidebar filters the runs table by outcome and the findings chart by source, and links to the latest and best run. Clicking a run opens its own screen, replacing the overview in the same page: thumbnail, video and audio, the judge verdict, the candidates with their scores and prompts, the findings, the applied patches, every file saved under the run directory and the raw `meta.json`, `score.json` and `verdict.json`. The `All runs` link, `Escape` and the browser back button return to the overview. The media is served by the same process with byte-range support, so the video can seek. It opens the database for reading only, never creates or migrates it, and refreshes the summary once a minute; the detail refreshes on demand. It binds localhost only.

```bash
melodias dashboard
melodias dashboard --port 8080 --limit 500
# or
make dashboard
```

The page is served by the binary from `dashboard/`, with no Node, no build step and no network. `--limit` sets how many runs the charts and the API read (200 by default). The files are looked up under `OUT_DIR` by slug, so the detail also works for a run nested one level deeper, like `output/retry-check/<slug>/`. The URL `?run=<id>` opens the run screen directly, and the media links use inline content disposition, so a `.wav` plays in the browser instead of downloading.

See [dashboard/README.md](../dashboard/README.md) for screenshots and the endpoint list.

### Static export

`melodias export` renders the same overview from history CSV files as static
`index.html`: totals, the score trend, the findings that cost the most, the
outcome mix and the run table, with no server and no database. The score
trend, the outcomes and the run table only need the runs CSV; pass `--findings`
and `--trend` to include those sections too. Judge spend, run time, candidate
and patch counts and the editorial axes need the live dashboard, because the
CSV carries no cost, timing or verdict data:

```bash
melodias history --csv > /tmp/runs.csv
melodias history findings --csv > /tmp/findings.csv
melodias history trend --csv > /tmp/trend.csv
melodias export /tmp/runs.csv /tmp/overview --findings /tmp/findings.csv --trend /tmp/trend.csv
# or
MELODIAS_DB=/path/to/history.db melodias history --csv > /tmp/runs.csv
```

The page is one self-contained file with inline CSS and inline SVG, so it can
be attached to a release or shared offline without the database.

### Produced video with Remotion

For the richer composition (slow pan and zoom, audio-reactive waveform, channel label):

```bash
cd video && pnpm install && cd ..
melodias render output/<slug>
```

That takes about twelve minutes and keeps the previous ffmpeg video as `video-ffmpeg.mp4`. See [video.md](video.md).

### Regenerate the thumbnail

To replace the chosen image of a finished run, reuse its prompt and seed, and rebuild the video without touching the rest:

```bash
melodias image output/<slug>
# or
make image DIR=output/<slug>
```

It keeps the old file as `thumbnail-old.png`, appends the new image to `candidates/`, updates `meta.json` and rebuilds `video.mp4`. The current prompt is sanitized so the eyes stay natural and the configured image negative prompt is applied.

### Procedural sketch

`melodias sketch` renders a thumbnail with no GPU, no model and no network: a deterministic pixel-art landscape from the vibe, painted lo-res and upscaled 4x for chunky pixels. Keywords pick one of eight palettes (night, sunset, ember, snow, desert, forest, ocean, day) and one of eleven compositions allowed by the palette (peaks, dunes, pines, lake, night-dome, hilltop keep, waterfall, village, erupting volcano, floating islands, canyon); sun or moon position, ridge shapes, clouds, birds, weather (rain, snow, embers) and shimmer all derive from the seed, and gradients use ordered Bayer dithering so they stay band-free without adding colors. It writes `sketch-<slug>/thumbnail.png` (1280x720), three geometry variants under `candidates/` and a `meta.json` with the palette, the per-candidate layouts and the pick:

```bash
melodias sketch "volcano ascent battle" --seed 7
melodias sketch "quiet moss garden" --variant 2 --out output/cover
# or
make code-image VIBE="volcano ascent battle" SEED=7
```

Without `--seed` the seed is the vibe hash, so the same vibe paints the same pixels; `--seed` re-rolls the geometry, `--variant` (1-based) forces one of the three candidates instead of the auto pick, which prefers the channel rubric (`score-v3` pick) when ffmpeg answers and otherwise the highest-contrast of the three by a luminance and colorfulness heuristic. Scenes keep small flat palettes, comfortably under the `IMAGE_COLORS` post-quantize, draw no text and keep glowing pixels to stars and embers, so they pass the deterministic image gates. The PNG encoder is hand-rolled (zlib stored blocks, table CRC32), like the WAV and MIDI writers: no new crates, no subprocess.

## Make shortcuts

| Target | What it does |
| --- | --- |
| `make run` | Opens the TUI |
| `make install` / `make uninstall` | Installs or removes `~/.local/bin/melodias` |
| `make generate VIBE='...' [URL='...'] [NO_REFERENCE=1] [AUDIO_ONLY=1]` | Runs headless and writes `output/run-<timestamp>.log` |
| `make image DIR=output/<slug>` | Regenerates the thumbnail of a finished run |
| `make score DIR=output/<slug>` | Scores a finished run, no GPU |
| `make judge DIR=output/<slug>` | Reviews a finished run with the judge |
| `make youtube DIR=output/<slug>` | Writes the YouTube copy of a finished run, no GPU |
| `make compose PROMPT="..." [BARS=16]` | Renders a validated symbolic loop, no GPU |
| `make code-audio VIBE="..." [SEC=210] [MIX=0] [BARS=16] [FREE=1]` | Renders a full-length song with the CPU synth, no GPU |
| `make code-image VIBE="..." [SEED=7] [VARIANT=2]` | Renders a procedural thumbnail, no GPU |
| `make export CSV=... OUT=...` | Renders the static history overview |
| `make backfill [ARGS=--replace]` | Scores the runs in `output/` into the history DB |
| `make refs ARGS="..."` | Fills the reference library |
| `make render DIR=output/<slug>` | Produces the Remotion video |
| `make video DIR=output/<slug>` | Assembles the fast ffmpeg video |
| `make short DIR=output/<slug>` | Cuts the 9:16 vertical with captions |
| `make log` | Prints the last 40 lines of the newest log |
| `make check` | `fmt --check`, build, `clippy -D warnings` and tests |
| `make status` | Service state on the host over SSH |
| `make deploy` | Copies `deploy/` to the host and fixes permissions |

`make generate` builds the release binary first, so the run does not pay debug overhead. With no `URL` it runs vibe-only; `NO_REFERENCE=1` passes `--no-reference` explicitly, and a configured `AUDIO_REFERENCE` would otherwise be used. `NO_REFERENCE=1` with a non-empty `URL` is rejected, matching the CLI. `AUDIO_ONLY=1` passes `--audio-only` and needs a finished run in the same output directory; the thumbnail and video are reused while the audio is regenerated.

## Output

```
output/<slug>/
├── audio.mp3      # 3 min song, 320 kbps, -15 LUFS
├── thumbnail.png  # the chosen 1280x720 candidate
├── meta.json      # candidates, seeds, prompts, audio.agents, audio.composition, selection, YouTube copy and source URL (null when no source was downloaded)
├── youtube.txt    # description ready to paste into the upload form
├── tags.txt       # run hashtags, comma-separated without #, for the tags field (same content `melodias short` rewrites after the cut; see `youtube.tags` vs `video.short.tags`)
├── candidates/    # N image candidates and N audio drafts
├── video.mp4      # 1920x1080, image + particles + waveform
├── video-ffmpeg.mp4  # only when Remotion rendered over the fast version
├── short.mp4      # 1080x1920 vertical cut for TikTok and Shorts
├── short.txt      # paste-ready English captions per platform
└── work/          # source, reference, take, master, score.json, judge/, video temp, plus composition.json, validation.json, composition-guide.wav and stem-lead/bass/drums.wav when the composed loop rendered (source and reference only with a URL or AUDIO_REFERENCE; the guide exists in every run)
```

The folder is derived from the vibe, so a referenced run and a vibe-only run with the same vibe share `output/<slug>/`. When `meta.json` is already there, the log warns that the new run replaces its files.

## Screenshots

The images in these docs come from the test backend, not from a manual capture. Regenerate them with:

```bash
DUMP_TUI_HTML_DIR=/tmp/tui cargo test draws_without_leaving_the_terminal
```

That writes `tui.html` and `tui-splash.html`; render them with a browser at the size you need.
