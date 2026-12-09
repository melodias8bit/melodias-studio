---
name: melodias-pipeline
description: End-to-end map of the melodias-studio generation run, covering the 11 stages, the Msg channel, review selection, deterministic retries, score-v3 targets and meta.json. Use this whenever you change stage order or add a stage, debug a failed or partial run, touch src/pipeline.rs, src/retry.rs or src/score.rs, adjust retry budgets or patches, explain why a run stopped early, or need to know which services are up at each point.
---

# Melodias pipeline

The pipeline turns a vibe plus an optional source URL into a complete run directory. It is a single
linear function with one human decision in the middle. Any error aborts the run in place; the output
directory keeps whatever finished before the failure, and `--resume` (headless) or `Ctrl+U` (TUI)
reuses those saved stage outputs on the next run with the same vibe and URL.

## Control flow

1. `main` parses args. No args opens the TUI, `<url> <vibe>` or `<vibe> [--no-reference]` runs
   headless (both forms also accept `--resume`), and the remaining subcommands act on finished runs. `--headless` or a leading `--`
   forces the headless parser, so a subcommand word or a dash-leading string can be a vibe. A
   single URL is rejected, and the first of two positionals must look like a URL, so an
   unquoted multi-word vibe fails instead of becoming a `yt-dlp` download.
2. `pipeline::spawn(cfg, spec, tx)` starts the work on a thread and returns the
   `Sender<Selection>` used to answer the review. `RunSpec` carries the optional URL, the vibe and
   whether a reference is allowed.
3. `pipeline::run` resolves a `ReferencePlan` (`None`, `Source` or `Local`), sends progress through
   `Msg` and returns `Outcome`. `AUDIO_REFERENCE` wins over a URL; the run logs the ignored URL and
   writes `source_url: null` because no source was downloaded.
4. `step(tx, idx, f)` wraps each stage: it sends `Stage(idx, Running)`, then `Ok` or `Failed`, and
   logs the error. `skip(tx, idx)` sends `Skipped` for a stage that does not apply. A failed stage
   aborts `run`.

`Msg` variants:

- `Stage(usize, State)` with `State::{Pending, Running, Ok, Skipped, Failed}`
- `Log(String)`
- `Choose(ReviewRequest)` carrying the pool, the judge suggestion and the best-scored default
- `Done(Result<Outcome, String>)`

The TUI and the headless reporter consume the same channel. Headless accepts the judge
suggestion, or `default` when the judge did not answer. The TUI starts on the same selection and
allows `1-9`, `Tab` and `Enter` overrides.

Before stage 1, `run` calls `media::preflight(cfg, needs)` and `video::preflight()` (Remotion
project, pnpm and the overlays selected by `ASSEMBLY_PRESET`, or by `VIDEO_PARTICLES` in `manual`
mode, when the renderer is Remotion). `ffmpeg` and `ffprobe` are always required; `yt-dlp` only
for `ReferencePlan::Source`, `ssh` for a reference push or a non-empty lifecycle command (audio
commands excluded with `AUDIO_BACKEND=code`), and
`scp` only for the remote push. Both fail early on purpose so a missing tool does not waste GPU
time.

## The 11 stages

`STAGES` in `src/pipeline.rs` is the single source of order and labels. The TUI sizes its state
list from `STAGES.len()`, so do not hardcode the count outside the test assertions.

| # | Stage | What happens |
| --- | --- | --- |
| 1 | Image prompt | Starts `llm_start_cmd`, waits for llama-server, asks for the thumbnail prompt, asks for the YouTube title, intro and hashtags in the same loaded session, then runs the four Track A audio agents plus the orchestrator plus the structured harmony call (`MAX_HARMONY_REPAIRS = 1`) and the structured motif call (`MAX_MOTIF_REPAIRS = 3`) with deterministic realization into exact notes; any of those calls failing aborts the run in stage 0, there is no template fallback in the pipeline; writes `work/composition.json` and `work/validation.json` |
| 2 | Prepare image | Stops the LLM, starts `sd_start_cmd`, waits for sd-server |
| 3 | Image pool | Generates `CANDIDATES` images, post-quantizes each to `IMAGE_COLORS` unique colors (ImageMagick, fail-open), scores each one, runs the image retry rounds, keeps the grown pool. When the judge provider is configured, each batch also passes an images-only semantic gate for subject count, anatomy and spatial coherence; if every assessed candidate fails, the pool applies the `IMG_SEMANTIC` patch and regenerates, and no passing candidate after the retry budget fails the stage |
| 4 | Download | `yt-dlp` downloads the source audio into `work/` (`Skipped` without a URL) |
| 5 | Reference | Picks a window of the source, or normalizes `AUDIO_REFERENCE` when set (`Skipped` for vibe-only source window; the compose guide still exists) |
| 6 | Upload | Pushes the reference to the GPU host with `scp` and returns the remote path (`Skipped` for vibe-only) |
| 7 | Audio drafts | Stops sd-server and the LLM, starts `audio_start_cmd`, waits for ACE-Step, renders `work/composition-guide.wav` plus per-voice stems from stage 0, pushes the guide as `<slug>-guide.wav` and conditions drafts on that server-side path (`guide.or(remote)`), scores them, runs the audio retry round. With `AUDIO_BACKEND=code` no server starts: the stage renders one mix preset per draft with `render_long` in the vibe timbre (`Timbre`) and runs no retry |
| 8 | Review | Runs the optional judge, sends `Msg::Choose`, then blocks on `decisions.recv()` |
| 9 | Final take | Generates the full-length track with the selected draft seed, then stops the audio server even if generation failed |
| 10 | Master + save | Fade in/out, loudness normalization, 320 kbps MP3, copies `thumbnail.png` and `audio.mp3` into the run root |
| 11 | Video | Renders `video.mp4`, writes `youtube.txt`, `tags.txt` and `meta.json`, and only then records history |

The audio server stays loaded from stage 7 through stage 9 so the review does not pay a reload.
Everything else is stopped as soon as its consumer is done.

## Retry loop

The retry table is fixed data in `src/prompts/retry_patches.toml` (versioned, loaded once by `src/prompts.rs`), not a model. A finding code selects prompt text
that is appended before the next round. The caller owns the rounds, the budget and the
generation. All prompt text in the pipeline comes from versioned files in `src/prompts/`; the versions used land in `meta.json` under `prompts`, so wording changes are measurable against scores.

- Budget per side: `cfg.score_rounds.min(IMAGE_ROUNDS)` with `IMAGE_ROUNDS = 2`, and
  `cfg.score_rounds.min(AUDIO_ROUNDS)` with `AUDIO_ROUNDS = 1`. `SCORE_ROUNDS` defaults to 2 and
  `0` disables the loop.
- A round only starts when the best candidate is below `score::TARGET_TECHNICAL` (85).
- The chosen finding must lose at least `retry::MIN_LOSS` (4 points). The audio side also
  requires 8 points of its 50-point rubric, which is why the code checks
  `(100 - score) / 2 >= 8` instead of a strict high filter.
- The same patch key is never applied twice. `AUD_HIGHS` and `AUD_CENTROID` share `AUD_TIMBRE`,
  so fixing one blocks the other.
- The semantic image gate shares the image retry budget. A completed vision assessment with no
  passing candidate applies `IMG_SEMANTIC` once and regenerates; a missing key or failed gate call
  fails open, while no passing candidate after the shared budget fails the Image pool stage.
  Default image selection prefers a semantic pass over a higher technical score.
- The pool stops at `MAX_POOL = 9` per side so the review keys `1-9` still reach every candidate.
- The loop stops for one of four reasons, recorded in `meta.retry.stop`: target reached, no
  patchable finding, pool full, or budget exhausted. A run that misses the target after the loop
  is `accepted_by_limit`, not a failure.

Retry rounds run while the relevant service is still up: image rounds before stage 3 ends, audio
rounds inside stage 7. Do not move a round past its service stop without moving the stop too.

## Adding or reordering a stage

1. Edit `STAGES` and `run()` in `src/pipeline.rs`.
2. Update the hardcoded `1/11` assertions in `src/tests/main.rs` if the count or label changed.
3. Check whether the stage starts or stops a service, and whether the failure path must release
   it. `run` only guarantees the audio server stop after the final take.
4. Check the retry placement: image budgets belong before sd-server stops, audio budgets before
   the audio server stops.
5. Run `make check`.

Do not reorder `Review`, `Final take` or `Master + save` without checking `meta.json`, history,
and the subcommands that read `meta.image.selected` and `meta.audio.draft.selected`.

## Output contract

```text
output/<slug>/
  thumbnail.png          selected image, copied in stage 10
  audio.mp3              mastered track, copied in stage 10
  video.mp4              renderer output, stage 11
  video-ffmpeg.mp4       previous video kept on Remotion re-render
  youtube.txt            description for the upload, written in stage 11
  tags.txt               run hashtags comma-separated without #, shared content for youtube.tags and video.short.tags
  meta.json              written after the video, before history
  candidates/            image-NN.png and audio-NN.wav
  work/                  source, reference, take, master, score.json, judge/, video temp,
                         plus composition.json, validation.json, composition-guide.wav and stem-*.wav,
                         plus stage0.json and image-candidates.json (resume state)
```

`meta.json` keys that other code depends on:

- `slug`, `source_url`, `vibe`, `prompts`, `image_prompt`, `seed`
- `image.size`, `image.steps`, `image.negative_prompt`, `image.candidates[]`, `image.selected`,
  `image.file`
- `audio.backend` (`ace` or `code`), `audio.model`, `audio.prompt`, `audio.negative_prompt`, `audio.draft`, `audio.final`,
  `audio.master`, `audio.reference`, `audio.agents`, `audio.composition`, `audio.file`. `audio.reference` is the effective draft reference (`guide.or(remote)`, with the guide pushed as `<slug>-guide.wav`), not `"none"` for vibe-only; the guide exists in every run. `audio.agents` holds the four agent texts, `audio.composition` the 16-bar Composition mode, file and validation summary; `source_url` is JSON null when no source was downloaded.
- `video.file`, `video.size`, `video.renderer`, `video.particles`, `video.preset`
  (`id`, `particles`, `zoom`, `waveform`, `reason`)
- `youtube.title`, `youtube.description`, `youtube.hashtags`, `youtube.file`, `youtube.tags`
  (run `tags.txt`); `video.short.tags` points at the same content rewritten by `melodias short`
- `retry.rounds`, `retry.image_rounds`, `retry.audio_rounds`, `retry.stop`,
  `retry.patches[]`
- `judge`

Candidate entries keep `file`, `seed`, `prompt`, `negative_prompt`, `references`, `semantic_pass`
and `semantic_defects`. That is what
`melodias image` replays, so a patch applied during a retry is reproducible without the config
file.

Resume state: stage 0 saves its LLM outputs to `work/stage0.json`, and the finished image pool
saves `work/image-candidates.json` (file name, seed, prompt, negative, references and semantic
gate result; scores are recomputed from the candidate files on load). With `RunSpec.resume` set (`--resume` headless,
`Ctrl+U` in the TUI), `run()` reuses each artifact whose vibe and URL match the request,
revalidates `work/composition.json`, skips Download and Reference when `work/reference.wav`
exists, and continues at the first missing stage. A resumed pool whose candidates all fail the
semantic gate is regenerated instead of reused. A state file from another vibe or URL, or a
manifest naming a deleted candidate, fails loudly. Without the flag nothing is reused.

`melodias youtube <dir>` writes `youtube.txt` and `meta.youtube` for a finished run without a
GPU, using the static template built from the vibe. It keeps an existing `youtube.txt` or the
copy stored in `meta.json` unless `--force` is passed, so it never replaces the LLM-written or
hand-edited description of a run by accident. `--opencode` writes the title, intro and hashtags
with the judge's OpenCode Go key and model instead; it needs no GPU and falls back to the
existing copy when the call fails.

## Verification

- Full gate: `make check`.
- Stage label test: `cargo test writes_a_clean_log` asserts the `1/11` labels in
  `src/tests/main.rs`.
- TUI layout and snapshot test: `cargo test draws_without_leaving_the_terminal`.
- Score a finished run without a GPU: `make score DIR=output/<slug>` or
  `cargo run --release -- score output/<slug>`. It reads `audio.reference` and prints
  `reference: none`, the stored path, or `reference: (not recorded)` for an older run without the
  field; `--json` carries the same value with `null` for the missing case. The rubric (`score-v3`)
  is identical for both modes.
- Read the stop reason after a short run: `jq '.retry.stop' output/<slug>/meta.json`.
