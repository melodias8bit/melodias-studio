# Setup

## Requirements

- Rust 1.90+ (`rustup default stable`) to build from source.
- `ffmpeg` and `ffprobe` on `PATH`, plus ImageMagick (`magick` or `convert`) for the thumbnail post-quantize to `IMAGE_COLORS` (fail-open: without it the run keeps the full-color render with a warning). `yt-dlp` is only needed for a reference URL: it pulls the timbre reference, and a vibe-only run (`melodias '<vibe>' --no-reference`) skips the download. The thumbnail and the track are generated from scratch.
- Three local HTTP services for the prompt, the image and the music, with their default ports in [Local services](#local-services).
- `ssh` and `scp` only for lifecycle commands on another host, or for a reference uploaded to another host. A local vibe-only run needs neither.
- Node 24+ and pnpm only for the produced Remotion video.

No particular GPU or model is required.

## Local services

Three HTTP services do the model work. These are the default ports:

| Service | Default port | Used for |
| --- | --- | --- |
| `llama-server` (llama.cpp) | `8080` | Chat completions for the thumbnail prompt, the YouTube copy, the four audio agents plus orchestrator, and the structured Composition call; any OpenAI-compatible endpoint works. |
| `sd-server` (stable-diffusion.cpp) | `1234` | Image generation through the OpenAI images API. |
| `audiocpp_server` (audio.cpp) | `8090` | Music generation with the ACE-Step family through `/v1/tasks/run`. |

The defaults come from `deploy/env.sh` and `deploy/audio-server.json`. Override the endpoints with `LLM_URL`, `SD_URL` and `AUDIO_URL`; see [configuration.md](configuration.md).

## Install

```bash
make install
melodias
```

`make install` builds the release binary and copies it to `~/.local/bin/melodias`. Override `BINDIR` or `PREFIX` if you keep binaries elsewhere, and make sure that folder is on `PATH`. `make uninstall` removes it. `cargo run` still works for development.

To run everything on this machine, set `ssh_host = ""` in `config.toml` and empty the lifecycle commands. See [configuration.md](configuration.md).

## Example setup

The defaults describe one machine with a single 24 GB P40: `llama-server` with `Qwen3.6-35B-A3B` on `:8080`, `sd-server` with MOSS-Image on `:1234` and `audiocpp_server` with ACE-Step on `:8090`, all reached over SSH. The 35B model keeps ~17 GB busy at `-c 16384`, so the pipeline serializes it with the other servers: stage 1 stops the LLM before `sd-server` (11.4 GB) starts, and the audio stage stops both `sd-server` and the LLM, because ACE-Step with a timbre reference needs the whole card. `deploy/audio-server.json` enables `ace_step.mem_saver`, which returns the session to ~14.7 GB between requests. Use it as a reference, not as a requirement.

## Deploy the server scripts

The scripts in [`deploy/`](../deploy/) start, stop and report the three services. They are optional: if you start the servers yourself, leave the lifecycle commands empty.

`deploy/env.sh` holds the host layout: binary paths, model paths, ports, and the run and log folders. The `serve-*.sh` scripts source it, so a different machine only needs different values there. Edit the deployed copy, or export the variables before running a script.

```bash
make deploy
```

That copies `env.sh`, the scripts and `audio-server.json` to `REMOTE_BIN_DIR` and `REMOTE_CONFIG_DIR` (`/home/ubuntu/bin` and `/home/ubuntu` by default) on `SSH_HOST`, then fixes permissions. If you move them, update the lifecycle commands in your config so the app calls the new paths. Each script answers `start`, `stop` and `status`.
