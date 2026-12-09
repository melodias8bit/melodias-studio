# Configuration

Settings come from three places, in this order: environment variables, then `~/.config/melodias-studio/config.toml`, then the built-in defaults. `XDG_CONFIG_HOME` is respected and `MELODIAS_CONFIG` overrides the file path.

Start from the commented example:

```bash
mkdir -p ~/.config/melodias-studio
cp config.example.toml ~/.config/melodias-studio/config.toml
```

## Environment variables

| Variable | Default | Meaning |
| --- | --- | --- |
| `AUDIO_URL` | `http://ai.local:8090` | `audiocpp_server` |
| `AUDIO_MODEL` | `ace-step` | model id registered on the server |
| `AUDIO_BACKEND` | `ace` | `ace` renders with ACE-Step on the GPU host, `code` renders the validated loop with the CPU synth: no audio server, no reference push, one mix preset per draft, and `meta.json` records `audio.backend: code`, `audio.model: code-synth` and `audio.reference: code` |
| `SD_URL` | `http://ai.local:1234` | `sd-server` |
| `LLM_URL` | `http://ai.local:8080` | `llama-server` |
| `LLM_MODEL` | `local` | model name the server expects |
| `SSH_HOST` | `root@ai.local` | target for the reference upload and lifecycle commands; empty runs locally |
| `REMOTE_REF_DIR` | `/models/ref` | remote folder for references |
| `OUT_DIR` | `output` | local output |
| `MELODIAS_DB` | `history.db` next to `config.toml` | SQLite file behind `melodias history` |
| `GPU_LABEL` | `local models` | label in the header and the splash |
| `AUDIO_STYLE` | `8-bit chiptune` | fixed medium added to every audio prompt |
| `AUDIO_DETAIL` | empty | run-specific extras (BPM, instruments) appended verbatim to the audio prompt |
| `IMAGE_STYLE` | `8-bit pixel art` | style pinned in the image prompt system message |
| `IMAGE_COMPOSITION` | `auto` | cast framing; `auto` draws single, duo, group or landscape per run, any other text is sent verbatim |
| `IMAGE_COLORS` | `256` | unique colors per thumbnail after the ImageMagick post-quantize; `0` disables the step, keeps the full-color render and leaves the `IMG_PALETTE` retry patch reachable (with quantize on, `IMG_PALETTE` almost always scores full and rarely triggers) |
| `IMAGE_MODEL` | `MOSS-Image-SFT-UD-Q4_K_XL` | image model label in the YouTube description |
| `CREATIVE_MODEL` | `Qwen3.6-35B-A3B` | LLM model label in the YouTube description |
| `IMAGE_NEGATIVE_PROMPT` | `glowing eyes, neon eyes, empty eyes, oversaturated eyes, text, watermark, signature, extra fingers, deformed hands` | negative prompt sent to sd-server |
| `DURATION_SEC` | `210` | take length |
| `STEPS` | `32` | diffusion steps |
| `GUIDANCE` | `5` | CFG |
| `SAMPLER` | `heun` | `euler` or `heun` |
| `WIDTH` / `HEIGHT` | `1280` / `720` | thumbnail size |
| `VIDEO_WIDTH` / `VIDEO_HEIGHT` | `1920` / `1080` | final video canvas |
| `VIDEO_RENDERER` | `remotion` | `remotion` or `ffmpeg`; ffmpeg is explicit only |
| `VIDEO_PARTICLES` | `both` | `both`, `bokeh` or `sparks` in `manual` assembly mode |
| `ASSEMBLY_PRESET` | `auto` | `auto`, `calm`, `driving`, `standard` or `manual`; `auto` reads the vibe |
| `VIDEO_PROJECT` | `video` | Remotion project path, relative to the working directory |
| `JUDGE_ENABLED` | `true` | runs the judge when the provider has a key |
| `JUDGE_PROVIDER` | `auto` | `opencode`, `openrouter` or `auto` (OpenCode when its key is set) |
| `OPENCODE_API_KEY` | empty | OpenCode Go key; the default backend |
| `OPENROUTER_API_KEY` | empty | alternative backend; export it in the shell that runs `melodias` |
| `PIXABAY_API_KEY` | empty | key for `melodias refs fetch --source pixabay`; `pixabay.key` also works |
| `JUDGE_MODEL` | `gemini-4-argon` | OpenCode Go model, native Gemini API |
| `JUDGE_OMNI_MODEL` | `nvidia/nemotron-3-nano-omni-30b-a3b-reasoning:free` | OpenRouter perception model |
| `JUDGE_REASONER_MODEL` | `nvidia/nemotron-3-ultra-550b-a55b:free` | OpenRouter text-only final choice |
| `JUDGE_IMAGE_PX` | `768` | JPEG size sent to the judge |
| `JUDGE_AUDIO_SEC` | `15` | clip length sent to the judge |
| `JUDGE_TIMEOUT_SEC` | `300` | per-call timeout |
| `IMAGE_STEPS` | `20` | diffusion steps for the thumbnail |
| `IMAGE_SEED` | random | fixed seed to reproduce a thumbnail |
| `IMAGE_REFERENCES` | empty | optional folder of reference thumbnails, grouped by concept |
| `IMAGE_REFERENCE_COUNT` | `3` | references sent per image generation |
| `IMAGE_REFERENCE_CONCEPT` | empty | force a concept subfolder instead of matching the vibe |
| `CANDIDATES` | `3` | candidates per modality |
| `SCORE_ROUNDS` | `2` | deterministic retry rounds; `0` disables the loop |
| `AUDIO_DRAFT_SEC` | `60` | length of each audio draft |
| `AUDIO_DRAFT_STEPS` | `16` | steps for the audio drafts |
| `AUDIO_DRAFT_SAMPLER` | `euler` | sampler for the audio drafts |
| `REFERENCE_SEC` | `60` | length of the timbre reference, clamped to 5..120 |
| `AUDIO_REFERENCE` | empty | WAV used as the ACE-Step reference instead of a window of the source video |
| `FADE_IN_SEC` | `1.5` | master fade-in |
| `FADE_OUT_SEC` | `3.0` | master fade-out |
| `LOUDNESS_LUFS` | `-15` | master loudness target |

The judge is optional: it runs when `JUDGE_ENABLED` is not `false` and the selected provider has a key. It compresses the candidates to 768 px JPEGs and 15 s mono clips, sends them to a model that can see and hear, and preselects the best pair in the review; `Enter` accepts it. If the key is missing, the API fails or the JSON is invalid, the run falls back to the manual pick and logs it.

The same provider also runs a semantic image gate while the image pool is being built. Each generated batch is checked for visible scene defects that the deterministic image rubric cannot see: wrong or merged subjects, broken anatomy, limbs passing through objects, impossible object placement, ambiguous hand contact and deformed eyes. If every assessed candidate fails, the pool applies a layout patch and generates another batch, up to the normal image retry budget and the nine-candidate pool cap. If no candidate passes after that budget, the Image pool stage fails instead of spending GPU time on audio drafts. Semantic results are stored in `work/judge/semantic.json`, in each candidate entry in `meta.json`, and in the resume manifest. When the judge is disabled, has no key or its call fails, the gate fails open and the technical pool continues with a warning.

The judge also receives the deterministic findings and returns up to five `must_fix` codes for what the rubric cannot measure. They are normalized to the vocabulary `eyes`, `composition`, `style`, `retro`, `coherence` or `other`, and kept in `work/judge/verdict.json` and `meta.json`. They do not change the editorial score yet.

`JUDGE_PROVIDER=auto` uses OpenCode Go when `OPENCODE_API_KEY` is set and OpenRouter otherwise. The OpenCode backend is a single `generateContent` call to `gemini-4-argon`, which accepts images and MP3 in the same request (about 20 s and $0.019 of list cost per run, drawn from the Go monthly allowance). The OpenRouter backend is two stages: the free omni model perceives, the free text model decides. OpenRouter requires at least **$0.50 of balance for audio inputs**, even on a free model; image-only requests work without balance.

Keys are read from the environment of the process that runs `melodias` (or from `opencode_api_key` / `openrouter_api_key` in this file). They do not belong in the `video/` Remotion project, which only renders local assets.

#### What the judge costs

Measured on real runs with `gemini-4-argon`; the gateway reports the debit in `usage.opencode.allowance`, and `work/judge/verdict.json` stores it:

| Pool | Input tokens | Output | Allowance | List price | Time |
| --- | --- | --- | --- | --- | --- |
| 3 images + 3 clips | 5,303 (3,300 image, 1,353 audio, 650 text) | 517 | $0.0316 | $0.0158 | ~30 s |
| 4 images + 3 clips | 6,384 | 632 | $0.0382 | $0.0191 | ~20 s |

Each extra image adds about 1,100 input tokens and one row per clip in the verdict; each extra 15 s clip adds about 450. The debit follows `(650 + 1100·images + 451·clips) × $4/M + (175 + 38·images·clips) × $20/M`.

Go includes $30 of Argon usage per month ($120 on Go Plus), so the default 3 + 3 pool is about 950 runs per month, 190 per five-hour window and 475 per week. Those caps are shared with every other Go model, so a month of daily coding spends more than the judge. The advertised list price is half the debit until November 30, 2026; from December 1 the two match, and the debit is the number that decides when requests start failing.

A run costs about $0.03 of the allowance for 20 to 30 s of judge time, next to roughly 36 minutes of GPU work. The semantic image gate adds one images-only call per generated image batch, so its cost grows when semantic or technical retry rounds generate more thumbnails.

The channel medium is a hard rule: the audio prompt always gets `AUDIO_STYLE`, even when the vibe does not mention it, and the image system message always pins `IMAGE_STYLE` with a cast framing from `IMAGE_COMPOSITION` (`auto` by default). The vibe adds mood and references, not the medium. Five small LLM calls write the arrangement content from the vibe in the same loaded session as the thumbnail prompt: four specialist agents (harmony, melody, rhythm, production, each seeing the previous outputs) plus an orchestrator that merges them under the fixed 8-section skeleton; the per-agent texts are stored in `meta.json` under `audio.agents`. When any call fails, the run aborts in stage 0 instead of falling back: there is no keyword-template fallback in the pipeline (the template only survives in unit tests as the offline arrangement shape). `compose_audio_prompt` wraps the vibe with the full arrangement arc (motif first, development, dynamic break, climactic return, decisive ending) and the production bar, so a short vibe still gets a detailed prompt, and the detailed `AUDIO_NEGATIVE_PROMPT` goes on every audio request, reference or not.

`AUDIO_REFERENCE` replaces the window taken from the source video as the ACE-Step reference. Point it at a WAV you already have, for example a ChipForge render, a Wario Synth export or a MIDI-driven chip bounce. The file is normalized to 48 kHz stereo PCM and cut to `REFERENCE_SEC`, then pushed to the GPU host like the normal reference. The rest of the pipeline is unchanged, so the score and the retry rounds still apply. When both `AUDIO_REFERENCE` and a URL are set, the file wins: the URL is logged as ignored and `meta.json` stores `"source_url": null`, because no source was downloaded. Without a URL and without this key, a run is vibe-only for the source window: stages 4 to 6 report `Skipped` for the download, but stage 0 still composes the validated loop, the guide is pushed as `<slug>-guide.wav` and the drafts condition on that server-side path, so `audio.reference` holds the guide path instead of `"none"`. `melodias '<vibe>' --no-reference` forces that path even when `AUDIO_REFERENCE` is set.

`AUDIO_BACKEND=code` renders the whole soundtrack with the CPU synth instead of ACE-Step: stage 0 still composes the validated loop with the LLM, but stages 3 to 5 report `Skipped` (no download, no reference, no push), stage 7 renders one mix preset per draft with `render_long` instead of starting the audio server, and stage 9 tiles the selected mix to `DURATION_SEC`. Candidates differ in balance, not in composition, and there is no audio retry round. The `code` drafts and take use the vibe timbre (hollow pulse over sine sub for calm vibes, saw over triangle for driving ones, square or pulse over triangle or sine for bright ones), so different vibes sound apart even before the mix presets. The image stages are unchanged, so the run still needs sd-server, and the master, video, score and history stages work as usual.

Every run composes a validated symbolic loop in stage 0 (Track B, always 16 bars): the agents plus two structured calls, first a harmony skeleton (sections, all chord roots in order, voices) with at most one repair (`MAX_HARMONY_REPAIRS`), then a motif for the settled harmony with the chord tones spelled out and at most three repairs (`MAX_MOTIF_REPAIRS`). A deterministic realization step expands everything into exact notes (root bass, chord-tone lead from a transposed motif, energy-patterned drums, code-written closing cadences) before validation. Any Track A or Track B failure aborts the run in stage 0, before the GPU image and audio work: there is no template fallback in the pipeline, so a broken agentic path never pays for a full run on fallback content. (The standalone `melodias compose` keeps a deterministic template for the no-GPU path.) Stage 6 renders it to `work/composition-guide.wav` plus one stem per voice, pushes the guide as `<slug>-guide.wav` and the drafts condition on that server-side guide path instead of the source window (`guide.or(remote)`); a vibe-only run simply gains its first reference. The retry loop is unchanged on purpose: compositions reaching stage 6 are always clean by construction, so symbolic findings never enter `retry.rs` and the audio rounds keep operating on the measured ACE-Step score. The composition, its mode and its validation summary are stored under `audio.composition` in `meta.json` (and therefore in the history `config_json` blob). There is no `COMPOSE_MODE` flag; Track B is always on.

An empty environment variable is ignored, so to run locally use `ssh_host = ""` in `config.toml` instead of `SSH_HOST=`.

The pipeline renders with Remotion by default. Before the GPU stages it checks `VIDEO_PROJECT/node_modules` and `pnpm` on PATH; if something is missing the run fails there with the command to fix it. It never falls back to ffmpeg on its own. `VIDEO_RENDERER=ffmpeg` or `melodias video <dir>` is the explicit fast path.

The assembly preset reads the vibe before rendering. `auto` picks `calm` for words like `chill`, `soft` or `lullaby`, `driving` for words like `epic`, `battle` or `fast`, and `standard` when no keyword matches; the earliest keyword wins. `ASSEMBLY_PRESET=calm|driving|standard` forces one, and `manual` keeps the old `VIDEO_PARTICLES` behavior with the standard zoom and waveform. The choice and its reason are recorded under `video.preset` in `meta.json`.

## Reference library

`IMAGE_REFERENCES` points at a folder of reference thumbnails. It is only a path: a normal folder or a mounted SMB share. The app does not mount it, copy it into the repository, or handle credentials.

```text
references/
  battle/     ...
  forest/     ...
  castle/     ...
```

The subfolder whose name (letters and digits only) is contained in the vibe wins, longest match first. For `8bit jrpg battle theme`, `jrpg-battle` beats `battle`. `IMAGE_REFERENCE_CONCEPT=battle` forces one. If no subfolder matches, the images directly in the root are used; if there are none, the run continues without references.

`IMAGE_REFERENCE_COUNT` (3 by default) references are sent per generation through the sd-server image API (`extra_images`). Each reference costs conditioning time, so 2 to 4 is the practical range. The retry rounds rotate through the library, and `meta.json` records the references used by every image candidate. `melodias image` reuses the selected candidate's references.

Use images you have the rights to, for example your own art or CC0 packs. The app never downloads or scrapes anything.

### Building a library

`melodias refs fetch --source NAME` fills the folder. A source only discovers candidates; the app downloads, normalizes, deduplicates and writes the manifest. Adding a site means one module that implements `Source` in `src/refs/`, plus one line in the registry.

```bash
melodias refs fetch --source pixabay --count 40
melodias refs fetch --source pixabay --concept forest --count 40
melodias refs fetch --source opengameart --concept castle --count 20
melodias refs fetch --source opengameart --concept battle --count 5 --dry-run
```

The defaults come from the source: 18 concept folders (`battle`, `forest`, `castle`, `jrpg`, `boss`, `dungeon`, `cave`, `village`, `desert`, `snow`, `volcano`, `space`, `sky`, `underwater`, `swamp`, `graveyard`, `temple`, `city`), each with a query. The list and the per-source queries live in `src/refs/mod.rs`; adding a folder is one line there. `--concept` and `--query` override them (a custom `--query` needs exactly one `--concept`). `--out` falls back to `IMAGE_REFERENCES`, then `image_references` in `config.toml`, then `~/.local/share/melodias-studio/references`. `make refs ARGS="fetch ..."` wraps the command.

Common options: `--count N` files per concept (40), `--max-files-per-pack N` files taken from one zip (60), `--max-bytes N` for a single image (6000000), `--max-pack-bytes N` for a zip (40000000), `--size N` for images inside a zip (768), `--delay S` between downloads (0.2), `--tag TEXT` to keep only candidates whose tags contain TEXT (repeatable), `--packs` to also import the zip behind an entry, and `--dry-run`.

Packs are off by default. A pack usually mixes scenes with body parts, single props and sheets, so the default keeps one representative image per entry. `--packs` is for when you want the raw assets, and it still deduplicates and caps every pack.

Pixabay reads `PIXABAY_API_KEY`, then `pixabay_api_key` in `config.toml`, then `$XDG_CONFIG_HOME/melodias-studio/pixabay.key`:

```bash
install -m 600 /dev/null ~/.config/melodias-studio/pixabay.key
$EDITOR ~/.config/melodias-studio/pixabay.key
```

Its images are the 640 px rendition and it skips hits narrower than 400 px. `--tag pixel` drops some stock photos but is not a quality filter. Pixabay is a stock site, so expect single objects and UI icons next to scenes, and check for recognizable characters or brands before using a hit.

OpenGameArt searches only CC0 entries (license id 4, 2D art) and checks the license again on every art page. It sends a browser user agent and waits between pages. The first word of the query has to appear in the entry title or slug, because the search also matches descriptions and otherwise returns unrelated packs. Each entry offers one representative image, the original attachment when the preview points to one, otherwise the preview itself. Entries that are not CC0 are skipped and reported on stderr. With `--packs`, the zip behind an entry is imported too, normalized to PNG and capped.

`melodias refs generate` creates the references with the local sd-server instead of downloading them. They are yours, so no third-party license is involved, and they match the channel style:

```bash
melodias refs generate --concept volcano --count 5
melodias refs generate --concept boss --count 3 --out /tmp/refs
melodias refs generate --dry-run --concept city
```

It needs sd-server up, the same one the pipeline uses. Each concept has a scene prompt in `src/refs/generate.rs` and gets `IMAGE_STYLE` appended. Images are normalized to 768 px and recorded with `license: "generated"` and `author: "melodias-studio"`. `IMAGE_SEED` makes a batch reproducible; `--count` defaults to 3 and is capped at 50 per concept.

`melodias refs import` imports what you downloaded by hand, including `.zip` packs:

```bash
melodias refs import --concept castle --license CC0-1.0 \
  --author "Kenney" --source-url https://kenney.nl/assets/castle-kit \
  ~/Downloads/castle-kit.zip
```

It requires an explicit `--license`, normalizes to PNG with a 768 px longest side (`--size`), deduplicates by sha256, and names the files `<prefix>-<hash>.png` (`--prefix` defaults to `import`). Re-importing the same pack is harmless. It also accepts `--dry-run`.

Every accepted file is appended to `<out>/sources.jsonl`: concept, file, source, license, author, page URL, tags, archive member and hash. Keep that manifest with the library, it is the license record. Both commands need ImageMagick for the images that come from a pack; zip archives are read in process. Pixabay results use the Pixabay Content License: free use and adaptation, no attribution, no standalone redistribution, and no logos, brands or recognizable people.

## History

Every finished run scores itself and appends the result to a local SQLite database, again without a GPU or a cloud call. The file is `history.db` next to `config.toml` (`$XDG_CONFIG_HOME/melodias-studio/history.db` by default). `MELODIAS_DB` or the `db_path` key move it, for example into a checkout during development:

```bash
MELODIAS_DB=./local.db melodias 'https://www.youtube.com/watch?v=...' 'epic 8-bit orchestral finale'
```

The write happens after the video stage, with the score computed from the finished `thumbnail.png` and `audio.mp3`; `work/score.json` gets the same report. A failed write is a line in the run log and never aborts the run. The database uses WAL, one writer at a time, and is created with mode 0600. `.gitignore` covers `*.db`, `*.db-wal` and `*.db-shm` so a database inside the repo stays untracked.

Each `runs` row carries the `rubric` version, so a trend only compares runs scored with the same one. The pool candidates and the findings of the final pair are stored next to it.

`runs.outcome` is `accepted`, `accepted_by_limit` or `below_target` (the last one is what the backfill writes for runs made before the loop). `accepted_by_limit` means the run finished the retry budget without reaching the target; `outcome_reason` says which side stopped it. The applied prompt patches live in the `patches` table, with the positive and negative prompt as a JSON object.

Older databases are migrated on the next write: the outcome columns are added and existing accepted rows are mapped back. Readers such as `melodias history` and the dashboard tolerate a database that has not been migrated yet.

`melodias history` reads the file and never writes:

| Command | What it shows |
| --- | --- |
| `melodias history` | the last 20 runs |
| `melodias history --json` / `--csv` | the same rows for a script |
| `melodias history findings` | hits, average and total lost points per finding code |
| `melodias history trend --by day` | average technical and total per day, also `week` or `month` |

`make history ARGS=findings` is the shortcut. Runs made before the write existed are added with `make backfill`, which writes the same tables.

### Retry loop

The run scores each side before the review. If the best image is under 85, it applies the patch for the worst actionable finding and regenerates that side while sd-server is still up, up to two rounds. The audio side gets one round at most when it lost eight points or more of its 50; a weak image does not block it.

- `SCORE_ROUNDS` caps the rounds per side; the image budget is two and the audio budget is one.
- The same finding code never triggers twice. Codes that share a patch (`AUD_HIGHS` and `AUD_CENTROID`) count as one.
- The audio metrics top out at eight points, so their findings are `medium`, not `high`. The loop accepts medium or worse (a loss of four points or more); otherwise every audio patch would be unreachable.
- The pool caps at nine candidates per side, which is what the TUI can select with `1-9`.
- The review opens on the judge suggestion; without a judge it opens on the best-scored pair, not candidate 1.

The judge receives the deterministic findings and returns `must_fix` codes in `verdict.json` and `meta.json`, so it does not spend its answer repeating the rubric.

`melodias dashboard` serves a read-only page over the same file at `http://127.0.0.1:7373/`. It binds localhost only, opens the database for reading and polls it once a minute, so new runs appear without a reload. `--port` changes the address and `--limit` the run window (200 by default). The page is a Rust binary plus static files in `dashboard/`; there is no Node and no build step.

The run detail reads the stored documents next to the database: `meta.json`, `work/score.json` and `work/judge/verdict.json`, plus every image, audio and video under the run directory. The server finds the directory by slug under `OUT_DIR`, serves the files itself only inside that directory and supports HTTP byte ranges for the video. It never writes to the run directory.

## Prompts

Every fixed text the pipeline sends to a model or pastes into an artifact lives in `src/prompts/`, one file per prompt family, always the same path. The version travels in the frontmatter, so iterating on wording means editing the body and bumping `version`, never renaming files:

```md
---
name: image_system
version: 2
description: What this prompt does.
date: 2026-12-08
---

Prompt body with {{placeholders}}...
```

TOML files (`shorts.toml`, `retry_patches.toml`, `ref_scenes.toml`, `calm_words.toml`, `image_composition.toml`, `audio_sections.toml`, `eye_replacements.toml`, `youtube_defaults.toml`) carry the same metadata as `version`, `description` and `date` keys. Placeholders look like `{{name}}` and are filled by `src/prompts.rs` with plain string replacement, no template engine. The files are embedded at compile time, so the binary carries the exact text it ran with.

Each run records the versions it used in `meta.json` under `prompts`, next to the vibe and the seeds. The history write copies the whole `meta.json` into the database blob, so prompt iteration is measurable with a query:

```sql
select json_extract(config_json, '$.prompts.image_system'),
       round(avg(technical), 1), count(*)
from runs group by 1;
```

To add a prompt family: add the file under `src/prompts/`, expose a constructor in `src/prompts.rs`, list it in `prompt_versions_json`, and cover it in `src/tests/prompts.rs`. To change the wording of an existing one: edit the body, bump `version`, run `make check`. A version bump with no body change, or a body change with no version bump, is a bug: the database can no longer tell which runs used which wording.

## GPU lifecycle commands

They run between stages, over SSH when `SSH_HOST` is set. The defaults point at the `deploy/` scripts; override or empty them to manage the servers by hand:

| Variable | Default | When it runs |
| --- | --- | --- |
| `LLM_START_CMD` | `/home/ubuntu/bin/serve-llm.sh start` | before the thumbnail prompt |
| `LLM_STOP_CMD` | `/home/ubuntu/bin/serve-llm.sh stop` | before the audio stage, to free 3.4 GB |
| `SD_START_CMD` | `/home/ubuntu/bin/serve-sd.sh start` | before the thumbnail |
| `SD_STOP_CMD` | `/home/ubuntu/bin/serve-sd.sh stop` | before the audio stage |
| `AUDIO_START_CMD` | `/home/ubuntu/bin/serve-audio.sh start` | before the audio stage |
| `AUDIO_STOP_CMD` | `/home/ubuntu/bin/serve-audio.sh stop` | after the take, even if it failed |
| `AUDIO_NEGATIVE_PROMPT` | vocals, singing, rap, spoken words, choir, ... amateur production (full list in `config.example.toml`) | detailed steering text sent on every audio request, reference or not |

The app waits for `/health` on the service it just started, up to 180 s, before moving on. With `SSH_HOST` empty the reference is not copied and the audio server reads it from the local path.
