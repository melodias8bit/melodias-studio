//! Track B entry point (RFC 0004, phase 2): `melodias compose` renders a
//! validated symbolic loop with the CPU synth, no GPU, no network.
//!
//! Three modes: `--from file.json` renders a hand-written composition,
//! a prompt with a reachable llama-server runs the Track A agents plus one
//! structured harmony and motif calls that the builder realizes into validated notes,
//! and a prompt without a model falls back to the deterministic template.
//! Every mode validates before rendering.

pub mod builder;
pub mod model;
pub mod render;
pub mod validate;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::{clients, config::Config, media, pipeline};

const COMPOSE_USAGE: &str = "usage: melodias compose \"<prompt>\" [--bars 16] [--from file.json] [--out dir] [--song [--sec 210] [--mix 0] [--free]]";

/// Parsed `melodias compose` flags. `--song` renders a full-length offline
/// song (every mix preset plus a mastered final) instead of the short loop;
/// `--free` renders it produced instead of chiptune (needs `--song`).
#[derive(Debug)]
struct ComposeArgs {
    prompt: Option<String>,
    bars: u32,
    from: Option<String>,
    out: Option<String>,
    song: bool,
    sec: Option<u32>,
    mix: usize,
    free: bool,
}

fn parse_compose_args(args: &[String]) -> Result<ComposeArgs> {
    let mut parsed = ComposeArgs {
        prompt: None,
        bars: 16,
        from: None,
        out: None,
        song: false,
        sec: None,
        mix: 0,
        free: false,
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--bars" => {
                i += 1;
                let value = args.get(i).context(COMPOSE_USAGE)?;
                parsed.bars = value.parse().context("invalid --bars")?;
            }
            "--from" => {
                i += 1;
                parsed.from = Some(args.get(i).context(COMPOSE_USAGE)?.clone());
            }
            "--out" => {
                i += 1;
                parsed.out = Some(args.get(i).context(COMPOSE_USAGE)?.clone());
            }
            "--song" => parsed.song = true,
            "--sec" => {
                i += 1;
                let value = args.get(i).context(COMPOSE_USAGE)?;
                parsed.sec = Some(value.parse().context("invalid --sec")?);
            }
            "--mix" => {
                i += 1;
                let value = args.get(i).context(COMPOSE_USAGE)?;
                parsed.mix = value.parse().context("invalid --mix")?;
            }
            "--free" => parsed.free = true,
            other if other.starts_with("--") => {
                anyhow::bail!("{COMPOSE_USAGE}\nunknown flag {other}")
            }
            other => {
                if parsed.prompt.is_some() {
                    anyhow::bail!("{COMPOSE_USAGE}\ntoo many arguments: expected one prompt");
                }
                parsed.prompt = Some(other.to_string());
            }
        }
        i += 1;
    }
    if parsed.free && !parsed.song {
        anyhow::bail!("{COMPOSE_USAGE}\n--free needs --song");
    }
    Ok(parsed)
}

/// Renders a symbolic loop: validates first, writes `composition.json`,
/// `composition.mid`, `audio.wav`, `work/validation.json` and `meta.json`,
/// then masters through the channel loudnorm chain when ffmpeg answers.
pub fn run_compose(cfg: &Config, args: &[String]) -> Result<()> {
    let parsed = parse_compose_args(args)?;
    let prompt = parsed.prompt;
    let bars = parsed.bars;
    let from = parsed.from;
    let out = parsed.out;

    let (composition, mode) = match (from, prompt) {
        (Some(path), _) => {
            let text = std::fs::read_to_string(&path).with_context(|| format!("reading {path}"))?;
            let composition: model::Composition =
                serde_json::from_str(&text).context("parsing the composition JSON")?;
            (composition, "file")
        }
        (None, Some(prompt)) => {
            if !(builder::MIN_TEMPLATE_BARS..=builder::MAX_TEMPLATE_BARS).contains(&bars) {
                anyhow::bail!(
                    "{COMPOSE_USAGE}\n--bars must be between {} and {}",
                    builder::MIN_TEMPLATE_BARS,
                    builder::MAX_TEMPLATE_BARS
                );
            }
            if parsed.song {
                // Song mode is the offline path: the deterministic template,
                // never an LLM call, so it works with every server down.
                (builder::template_for(&prompt, bars), "template")
            } else if clients::check_llm(cfg).is_ok() {
                match agents_composition(cfg, &prompt, bars) {
                    Ok(composition) => (composition, "agents"),
                    Err(error) => {
                        eprintln!(
                            "warning: compose: agents failed ({error:#}), using the template"
                        );
                        (builder::template_for(&prompt, bars), "template")
                    }
                }
            } else {
                eprintln!("warning: compose: no LLM reachable, using the template");
                (builder::template_for(&prompt, bars), "template")
            }
        }
        (None, None) => anyhow::bail!("{COMPOSE_USAGE}\nmissing the prompt or --from"),
    };

    let report = validate::validate(&composition);
    if !report.is_clean() {
        anyhow::bail!(
            "the composition failed validation:\n{}",
            builder::findings_summary(&report.findings)
        );
    }

    let slug = pipeline::slugify(&composition.title);
    if parsed.song {
        let sec = parsed.sec.unwrap_or(cfg.duration_sec);
        if sec < 10 {
            anyhow::bail!("--sec must be at least 10 to survive mastering");
        }
        let dir = match out {
            Some(path) => PathBuf::from(path),
            None => cfg.out_dir.join(format!("song-{slug}")),
        };
        let preset = parsed.mix % render::Mix::PRESET_COUNT;
        return write_song(SongRequest {
            cfg,
            dir: &dir,
            composition: &composition,
            report: &report,
            mode,
            sec,
            preset,
            free: parsed.free,
        });
    }
    let dir = match out {
        Some(path) => PathBuf::from(path),
        None => cfg.out_dir.join(format!("compose-{slug}")),
    };
    std::fs::create_dir_all(dir.join("work")).context("creating the output dir")?;
    std::fs::write(
        dir.join("composition.json"),
        serde_json::to_vec_pretty(&composition)?,
    )
    .context("writing composition.json")?;
    std::fs::write(dir.join("composition.mid"), render::to_midi(&composition))
        .context("writing composition.mid")?;
    let pcm = render::render_pcm(&composition, render::SAMPLE_RATE);
    std::fs::write(
        dir.join("audio.wav"),
        render::write_wav(&pcm, render::SAMPLE_RATE),
    )
    .context("writing audio.wav")?;
    match media::master_take(cfg, &dir.join("audio.wav"), &dir) {
        Ok(master) => println!("master: {}", master.display()),
        Err(error) => eprintln!("warning: compose: mastering skipped: {error:#}"),
    }
    std::fs::write(
        dir.join("work").join("validation.json"),
        serde_json::to_vec_pretty(&builder::report_json(&composition, &report))?,
    )
    .context("writing validation.json")?;
    let meta = serde_json::json!({
        "prompt": composition.title,
        "bars": composition.total_bars,
        "mode": mode,
        "key": composition.key,
        "tempo_bpm": composition.tempo_bpm,
        "meter": format!("{}/{}", composition.meter.beats, composition.meter.beat_unit),
        "validation": {
            "clean": true,
            "rules_passed": report.passed,
        },
        "prompts": crate::prompts::prompt_versions_json(),
        "files": {
            "composition": dir.join("composition.json").display().to_string(),
            "midi": dir.join("composition.mid").display().to_string(),
            "audio": dir.join("audio.wav").display().to_string(),
        },
    });
    std::fs::write(dir.join("meta.json"), serde_json::to_vec_pretty(&meta)?)
        .context("writing meta.json")?;
    println!(
        "compose: {} ({} bars, {}, {} BPM)",
        composition.title, composition.total_bars, mode, composition.tempo_bpm
    );
    println!("dir: {}", dir.display());
    Ok(())
}

/// Named brief for a full-length offline song: `write_song` takes one object,
/// not eight parameters.
struct SongRequest<'a> {
    cfg: &'a Config,
    dir: &'a Path,
    composition: &'a model::Composition,
    report: &'a validate::Report,
    mode: &'a str,
    sec: u32,
    preset: usize,
    free: bool,
}

/// Full-length offline song: every mix preset rendered at `sec` for
/// auditioning, the selected preset mastered to `audio.mp3`. The template (or
/// the `--from` file) owns the music, so this needs no LLM and no server,
/// only ffmpeg for the master chain. Louder than the loop path on purpose:
/// without a master there is no deliverable. With `free` the same notes
/// render produced (detuned lead, soft envelopes, dull drums, echo) instead
/// of chiptune.
fn write_song(request: SongRequest<'_>) -> Result<()> {
    let SongRequest {
        cfg,
        dir,
        composition,
        report,
        mode,
        sec,
        preset,
        free,
    } = request;
    std::fs::create_dir_all(dir.join("work")).context("creating the output dir")?;
    std::fs::write(
        dir.join("composition.json"),
        serde_json::to_vec_pretty(composition)?,
    )
    .context("writing composition.json")?;
    std::fs::write(dir.join("composition.mid"), render::to_midi(composition))
        .context("writing composition.mid")?;
    let mut drafts = Vec::with_capacity(render::Mix::PRESET_COUNT);
    let timbre = {
        let base = render::Timbre::for_prompt(&composition.title);
        if free { base.free() } else { base }
    };
    for index in 0..render::Mix::PRESET_COUNT {
        let pcm = render::render_long(
            composition,
            render::SAMPLE_RATE,
            sec,
            render::Mix::for_candidate(index),
            timbre,
        );
        let file = dir.join(format!("draft-{:02}.wav", index + 1));
        std::fs::write(&file, render::write_wav(&pcm, render::SAMPLE_RATE))
            .with_context(|| format!("writing {}", file.display()))?;
        drafts.push(file.display().to_string());
    }
    let take_pcm = render::render_long(
        composition,
        render::SAMPLE_RATE,
        sec,
        render::Mix::for_candidate(preset),
        timbre,
    );
    let take = dir.join("take.wav");
    std::fs::write(&take, render::write_wav(&take_pcm, render::SAMPLE_RATE))
        .context("writing take.wav")?;
    let mastered = media::master_take(cfg, &take, dir)?;
    let mp3 = media::encode_mp3(&mastered, dir, 320)?;
    std::fs::write(
        dir.join("work").join("validation.json"),
        serde_json::to_vec_pretty(&builder::report_json(composition, report))?,
    )
    .context("writing validation.json")?;
    let meta = serde_json::json!({
        "prompt": composition.title,
        "bars": composition.total_bars,
        "mode": mode,
        "backend": "code",
        "song": true,
        "sec": sec,
        "mix": preset + 1,
        "free": free,
        "key": composition.key,
        "tempo_bpm": composition.tempo_bpm,
        "meter": format!("{}/{}", composition.meter.beats, composition.meter.beat_unit),
        "validation": {
            "clean": true,
            "rules_passed": report.passed,
        },
        "prompts": crate::prompts::prompt_versions_json(),
        "files": {
            "composition": dir.join("composition.json").display().to_string(),
            "midi": dir.join("composition.mid").display().to_string(),
            "drafts": drafts,
            "take": take.display().to_string(),
            "master": mastered.display().to_string(),
            "audio": mp3.display().to_string(),
        },
    });
    std::fs::write(dir.join("meta.json"), serde_json::to_vec_pretty(&meta)?)
        .context("writing meta.json")?;
    println!(
        "compose song: {} ({} bars, {}, mix {}/{}, {sec} s, {} BPM{})",
        composition.title,
        composition.total_bars,
        mode,
        preset + 1,
        render::Mix::PRESET_COUNT,
        composition.tempo_bpm,
        if free { ", free" } else { "" }
    );
    println!("dir: {}", dir.display());
    Ok(())
}

/// Prompt mode with a reachable model: Track A agents, then the structured
/// harmony and motif calls with deterministic realization and per-call
/// repair budgets inside `from_agents`.
fn agents_composition(cfg: &Config, prompt: &str, bars: u32) -> Result<model::Composition> {
    let arrangement = clients::ask_audio_arrangement(cfg, prompt)?;
    builder::from_agents(cfg, prompt, bars, &arrangement.agents, &arrangement.merged)
}

#[cfg(test)]
#[path = "tests/compose.rs"]
mod tests;
