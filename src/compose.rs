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

use std::path::PathBuf;

use anyhow::{Context, Result};

use crate::{clients, config::Config, media, pipeline};

const COMPOSE_USAGE: &str =
    "usage: melodias compose \"<prompt>\" [--bars 16] [--from composition.json] [--out dir]";

/// Renders a symbolic loop: validates first, writes `composition.json`,
/// `composition.mid`, `audio.wav`, `work/validation.json` and `meta.json`,
/// then masters through the channel loudnorm chain when ffmpeg answers.
pub fn run_compose(cfg: &Config, args: &[String]) -> Result<()> {
    let mut prompt: Option<String> = None;
    let mut bars = 16u32;
    let mut from: Option<String> = None;
    let mut out: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--bars" => {
                i += 1;
                let value = args.get(i).context(COMPOSE_USAGE)?;
                bars = value.parse().context("invalid --bars")?;
            }
            "--from" => {
                i += 1;
                from = Some(args.get(i).context(COMPOSE_USAGE)?.clone());
            }
            "--out" => {
                i += 1;
                out = Some(args.get(i).context(COMPOSE_USAGE)?.clone());
            }
            other if other.starts_with("--") => {
                anyhow::bail!("{COMPOSE_USAGE}\nunknown flag {other}")
            }
            other => {
                if prompt.is_some() {
                    anyhow::bail!("{COMPOSE_USAGE}\ntoo many arguments: expected one prompt");
                }
                prompt = Some(other.to_string());
            }
        }
        i += 1;
    }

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
            if clients::check_llm(cfg).is_ok() {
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
