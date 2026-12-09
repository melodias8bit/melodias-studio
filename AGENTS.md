# melodias-studio

Rust 1.90+ (edition 2024) TUI + CLI (binary `melodias`). A vibe, with an optional source URL, produces `output/<slug>/` with `thumbnail.png`, `audio.mp3`, `video.mp4`, `short.mp4`, `youtube.txt`, `tags.txt`, `meta.json`, `candidates/` and `work/` (including `composition.json`, `validation.json` and `composition-guide.wav` in every run). The reference only conditions timbre: the thumbnail and track are new material. No args opens the TUI, `<url> <vibe>` or `<vibe> [--no-reference]` runs headless, and the remaining subcommands inspect or rework runs, history, references, or a single track.

## Commands

- Gate: `make check` runs `cargo fmt --check`, `cargo build`, `cargo clippy --all-targets -- -D warnings`, then `cargo test`, then `scripts/check-skills.sh`, in that order. There is no CI. Run it before finishing; do not reformat unrelated files.
- Single test: `cargo test <name>`. The suite needs no services, GPU or network. Tests live in `src/tests/<module>.rs` and are wired with `#[path = "..."] mod tests;`; `src/refs/*` points at `../tests/`.
- `make run` (TUI); `make generate URL='...' VIBE='...'` (release headless, log `output/run-<timestamp>.log`); `make log` tails the newest; `make install` copies the release binary to `~/.local/bin/melodias`.
- `make image|judge|score|youtube|render|video|short|compose DIR=output/<slug>`, `make history [ARGS='findings']`, `make export CSV=... OUT=...`, `make dashboard`, `make backfill [ARGS=--replace]`, `make refs ARGS=...`. They use `cargo run --release`, so the first one builds release.
- `make site` stages the screenshots and the birds overlay into `site/assets` and serves the static project page on `127.0.0.1:4000`. It is plain HTML, CSS and JS: no Jekyll, no build step. `.github/workflows/pages.yml` deploys `site/` to GitHub Pages.
- `make backfill` needs `ffmpeg`, ImageMagick and `tesseract`; `make refs` needs ImageMagick for images inside packs; every run also needs ImageMagick for the thumbnail post-quantize (`IMAGE_COLORS`, fail-open with a warning); `make deploy` and `make status` need SSH to the GPU host; the rest runs locally.
- `make dashboard` serves read-only charts on `http://127.0.0.1:7373/`.
- TUI screenshots are generated, not hand-captured: `DUMP_TUI_HTML_DIR=/tmp/tui cargo test draws_without_leaving_the_terminal`; `PRINT_TUI=1` prints the buffer as ASCII.
- Start config from `config.example.toml` at `$XDG_CONFIG_HOME/melodias-studio/config.toml` (`MELODIAS_CONFIG` overrides the path).

## Wiring

- `src/pipeline.rs` owns the 11-stage order in `STAGES` and `run()`. The TUI and headless reporter share the `Msg` channel and answer the review through the `Sender<Selection>` from `pipeline::spawn`. Adding a stage touches `STAGES`, `run()`, and the hardcoded `1/11` assertions in `src/tests/main.rs`. The retry loop lives in the image pool and audio drafts stages.
- Entry points: `src/main.rs` dispatches TUI/headless/subcommands and is the headless reporter; `src/app.rs` is the TUI; `src/config.rs` handles precedence; `src/clients.rs` speaks HTTP to llama-server, sd-server and audiocpp; `src/media.rs` shells out to `yt-dlp`, `ffmpeg`, `ffprobe`, `ssh` and `scp`. `parse_headless_args` accepts `<url> <vibe>` or `<vibe> [--no-reference]`, plus `--resume` on both forms; `--headless` or a leading `--` forces a command word or dash-leading string to be read as a vibe. `pipeline::RunSpec` and `ReferencePlan` decide whether stages 4 to 6 run, are skipped, or use `AUDIO_REFERENCE`; the TUI exposes the same modes with `Ctrl+R` (vibe-only) and `Ctrl+U` (resume).
- Features: `src/judge.rs` (cloud review), `src/score.rs` (deterministic `score-v3` rubric behind `melodias score`, writes `work/score.json`), `src/retry.rs` (patch table and finding picker), `src/history.rs` (SQLite schema v2 and read views), `src/dashboard.rs` (server), `src/video.rs` (Remotion/ffmpeg), `src/references.rs` (reference selection), `src/refs/` (reference library) and `src/backfill.rs`.
- Config precedence is env var > `config.toml` > defaults. The judge is enabled by default but no-ops without a key; `auto` prefers `OPENCODE_API_KEY`, then `OPENROUTER_API_KEY`. A failed judge call is logged and does not abort the run. The same provider runs the semantic image gate during the pool: a missing key or failed call fails open, but a completed assessment with no passing candidate after the retry budget fails the Image pool stage.
- The default final judge is one `generateContent` call to `gemini-4-argon` through OpenCode Go. It sees 768 px JPEGs, hears 15 s MP3s, receives the deterministic findings, and returns a verdict plus up to five `must_fix` codes in `work/judge/verdict.json` and `meta.json`. `JUDGE_PROVIDER=openrouter` keeps the older two-stage path. The semantic gate is a separate images-only call per generated batch and writes `work/judge/semantic.json`.
- Headless accepts the judge suggestion, or the best-scored pair when the judge is off. The TUI starts the same way and still allows `1-9`/`Tab`/`Enter` overrides.
- Child process output goes to the run log through `media::set_child_log` (TUI: `output/run-<unix>.log`, headless: `MELODIAS_LOG`). Use `attach_output`/`attach_stderr` for new subprocesses so they do not fight the TUI.
- `docs/architecture/arquitectura.html` is generated from `docs/architecture/arquitectura.json` with the archify skill (command in `docs/architecture/README.md`); edit the JSON, not the HTML. `.archify/` is gitignored.

## Reliability

- The local GPU pipeline fails fast and loud. Any failure in the LLM, image, audio, composition, YouTube copy or video stages aborts the run in place with the error in the log. There are no template fallbacks and no silent defaults in `run()`; when something breaks we fix the root cause instead of hiding it behind a fallback that burns GPU time.
- The only stage allowed to fail open is the cloud judge (`src/judge.rs`): a missing key or a bad verdict is logged and the review falls back to the manual pick (or the best-scored pair headless). Post-run bookkeeping (history write) and optional extras (reference library, ImageMagick post-quantize) warn loudly and continue, because the run artifacts are already valid at that point.

## Gotchas

Runtime and config:

- Empty environment variables are ignored (`config.rs::env` filters them), so `SSH_HOST=` does not switch to local mode: it falls back to the file and then to `root@ai.local`. Disable SSH and lifecycle commands in `config.toml` (`ssh_host = ""`, `*_cmd = ""`).
- `media::preflight` requires `ffmpeg` and `ffprobe` on `PATH`; `yt-dlp` only when the run downloads a reference, `ssh` only when a lifecycle command or a reference push targets a non-empty `SSH_HOST`, and `scp` only for that push. `video::preflight` adds `pnpm` and `VIDEO_PROJECT/node_modules`.
- ACE-Step only reads the nested `options` object: `duration_sec`, `reference_audio`, `sampler_mode` and `negative_prompt` are silently dropped at the top level of `request`.
- A thumbnail size mismatch is only a warning; `media::png_size` validates the PNG header, not the pixels, so trust the log or `meta.json` for the real size.
- A failed stage aborts the run in place; `--resume` (headless) or `Ctrl+U` (TUI) reuses the saved stage outputs of a dead run in the same output directory (stage 0 texts in `work/stage0.json`, the image pool in `work/image-candidates.json`, the reference window in `work/reference.wav`) and continues at the first missing stage. A resumed image pool with no semantic pass is regenerated instead of reused. Without the flag nothing is reused. `output/` and `target/` are gitignored; generated `docs/` images and HTML are committed. Candidates and drafts live in `output/<slug>/candidates/`.
- Remotion is the default renderer and takes about 12 minutes. There is no silent fallback: `VIDEO_RENDERER=ffmpeg` or `melodias video` is the explicit fast path. `ASSEMBLY_PRESET` maps the vibe to particles, zoom and waveform (`auto` by default, `calm`, `driving`, `standard`, or `manual` for the old `VIDEO_PARTICLES` behavior); the composition always adds the birds layer.
- `melodias render` resolves `VIDEO_PROJECT` from the current directory (run it from the repo root), copies the still and track into ignored `video/public/current/`, writes ignored `video/props.json`, renders the `showwaves` waveform overlay, writes `work/video-remotion.mp4`, then moves it to `video.mp4`, keeping a previous file as `video-ffmpeg.mp4`.
- `AUDIO_REFERENCE` replaces the source window as the ACE-Step reference; `ffmpeg` normalizes it to 48 kHz stereo PCM and cuts it to `REFERENCE_SEC` before it is pushed to the GPU host. When both the key and a URL are set it wins, logs the ignored URL and writes `source_url: null`. Without a URL and without that key, stages 4 to 6 report `Skipped` for the source window, but the run still renders `work/composition-guide.wav`, pushes it as `<slug>-guide.wav` and conditions the drafts on that server-side guide path, so `audio.reference` holds the guide path the audio server can open. `--no-reference` forces that path.
- `melodias judge` only prints the verdict and writes `work/judge/verdict.json`; it does not update `meta.json`. OpenCode Go needs `x-opencode-session` and a non-generic User-Agent, otherwise 400 `MissingSessionID`. OpenRouter audio input needs at least $0.50 of balance.
- `melodias youtube <dir>` writes the copy offline from the static template; `--opencode` reuses `OPENCODE_API_KEY` and `JUDGE_MODEL` and needs no GPU. Both keep an existing copy unless `--force` or a successful `--opencode` run overwrites it.

Scoring and history:

- `SCORE_ROUNDS` defaults to 2 and caps the deterministic retry rounds per side (budgets: 2 image, 1 audio); `0` disables the loop. Rounds run while the relevant GPU service is up, image before audio.
- The loop acts on `medium` or worse (`delta <= -4`), not only `high`: audio metrics top out at 8 points, so a strict high filter would never reach the audio patches. The pool stops at 9 per side so `1-9` still selects everything in the review.
- The same patch key is never applied twice; `AUD_HIGHS` and `AUD_CENTROID` share `AUD_TIMBRE`. `patches.prompt_before` and `prompt_after` hold the positive and negative prompt as a JSON object.
- History schema v2 adds `runs.outcome` and `runs.outcome_reason`. `open()` migrates old files on the next write; readers tolerate the missing columns. A run that misses the target after the loop is `accepted_by_limit`, not a failure. Backfill writes `below_target` for legacy rows.
- The history write happens after the video and re-scores the run with `ffmpeg` (about 20 s more). It is best effort: a failure is one log line and the run stays valid. The write also refreshes `work/score.json`.
- `melodias history` never creates or migrates the database; on a machine without the file it prints a hint and exits 0. `make dashboard` opens the database read-only (with a read-write fallback for a WAL edge case), never migrates it, and reads it on every request.
- The dashboard has no Node or build step; its HTML, CSS and JS in `dashboard/` are `include_str!`, so editing them needs a rebuild. A database without the expected tables answers 500 and logs the SQL error; a missing file renders an empty state.
- `melodias backfill` writes through the same `history::insert` as the pipeline, so findings attach to the run with a null `candidate_id` like the normal write.
- `melodias image` regenerates from the selected candidate's stored `prompt`, `negative_prompt`, seed and references, falling back to the global prompt when the candidate has none. A patched retry is reproducible without the config file.
- `rusqlite` is pinned to 0.40 with `bundled`. Keep Rust 1.90 as the floor: `Cargo.toml` declares it.

References and optional commands:

- The reference library is optional and user supplied: `IMAGE_REFERENCES` is a normal folder or mounted SMB share grouped in concept subfolders. The app never mounts it, copies it into the repo, or handles credentials. The longest concept name contained in the vibe wins; `IMAGE_REFERENCE_CONCEPT` forces one; `IMAGE_REFERENCE_COUNT` defaults to 3 and retry rounds rotate the subset. Use own or CC0 images.
- Reference images go to sd-server `/sdapi/v1/txt2img` as `extra_images` (base64); the no-reference path keeps `/v1/images/generations` with `sd_cpp_extra_args`. The field is `extra_images`, not `ref_images` (that one is for video models). `meta.image.candidates[].references` records the files and `melodias image` reuses them.
- `melodias refs` builds that library: `src/refs/` owns the `Source` trait, download, normalization, dedupe and `<out>/sources.jsonl`; `pixabay.rs` and `opengameart.rs` are the sources, `import.rs` handles files/folders/zips, and `generate.rs` uses sd-server. Pack members are read with the `zip` crate, so `unzip` is not required. Pixabay reads `PIXABAY_API_KEY`, `pixabay_api_key` or `~/.config/melodias-studio/pixabay.key`; OpenGameArt is CC0 only and needs a browser user agent. `--out` falls back to `IMAGE_REFERENCES`, then `image_references`, then `~/.local/share/melodias-studio/references`.
- `CONCEPTS` in `src/refs/mod.rs` is the fixed vocabulary (18 folders, each with a Pixabay and OpenGameArt query). Packs are opt-in with `--packs` because their members are often body parts or single props, not scenes. `IMAGE_SEED` makes a generated batch reproducible.

## Ops and docs

- Defaults point at one GPU box (`ai.local`). `deploy/env.sh` holds host paths, ports and model paths; `serve-{llm,sd,audio}.sh` each answer `start|stop|status`; `make deploy` copies them plus `audio-server.json` to `REMOTE_BIN_DIR`/`REMOTE_CONFIG_DIR`.
- `docs/configuration.md` is the reference for every env var, config key and output format. `docs/setup.md` covers services, `docs/usage.md` covers flows, `docs/video.md` covers the renderer, and `dashboard/README.md` covers the charts.
- Docs can lag the code: trust `src/` (`src/video.rs`, `src/pipeline.rs`) and update the docs when behavior is confirmed. The five editorial axes and their weights from RFC 0002 are implemented (`score-v3`, `EDITORIAL_WEIGHTS` in `src/score.rs`).
- Publishing a video means updating the site: `make site-videos` refreshes More from the channel from the live channel, add the pool stills to Selected creations (`docs/assets/gallery-<prefix>-NN.webp`, one `figure.creation` per still, filter button and counts, `scripts/prepare-site.sh`), then push: Pages deploys `site/` on pushes that touch the page or its assets.

## Agent skills

- Repo-owned skills live in `.agents/skills/`: `melodias-pipeline`, `melodias-render`, `melodias-config`, `melodias-testing`, `melodias-history`, `melodias-refs` and `web3d`. They encode the 11 stages, the Remotion/ffmpeg split, config precedence, the inline test layout, the history/dashboard rules, the reference library and the WebGL patterns for the page and video; update them when that behavior changes.
- `make skills-check` (also the last step of `make check`) validates every skill's frontmatter, the repository paths it cites, and the `make` targets and test names it mentions. Keep skills in English and without em dashes.
- Registry skills (`rust-best-practices`, `rust-testing`, `ratatui-tui`, `ffmpeg`) are pinned by source commit in `skills-lock.json`. Refresh with `npx skills add <repo> -s <skill> -a opencode -y` and review the diff.
- `ratatui-tui` targets 0.30 and the repo pins 0.30, and `rust-testing` suggests crates that are not dependencies. Use their patterns, not their setup steps.
