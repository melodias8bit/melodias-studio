use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine;
use serde_json::json;

use crate::config::Config;
use crate::prompts;

fn short_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .connect_timeout(Duration::from_secs(5))
        .build()
        .context("creating the HTTP client")
}

/// One generation on the P40 takes about six minutes for a 210 s take at 32
/// steps including the model load (measured 2026-11-25), so generation requests
/// get their own budget instead of the short one used by the health probes.
fn long_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(3600))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .context("creating the HTTP client")
}

pub fn check_audio(cfg: &Config) -> Result<()> {
    let url = format!("{}/health", cfg.audio_url.trim_end_matches('/'));
    let body = short_client()?
        .get(&url)
        .send()
        .and_then(|r| r.error_for_status())
        .with_context(|| format!("audio.cpp does not answer at {url}"))?
        .text()?;
    if !body.contains("\"ok\"") {
        bail!("audio.cpp returned something unexpected: {body}");
    }
    Ok(())
}

pub fn check_llm(cfg: &Config) -> Result<()> {
    let url = format!("{}/health", cfg.llm_url.trim_end_matches('/'));
    short_client()?
        .get(&url)
        .send()
        .and_then(|r| r.error_for_status())
        .with_context(|| format!("llama-server does not answer at {url}"))?;
    Ok(())
}

pub fn check_sd(cfg: &Config) -> Result<()> {
    let url = format!("{}/v1/models", cfg.sd_url.trim_end_matches('/'));
    short_client()?
        .get(&url)
        .send()
        .and_then(|r| r.error_for_status())
        .with_context(|| format!("sd-server does not answer at {url}"))?;
    Ok(())
}

pub fn wait_audio(cfg: &Config, timeout: Duration) -> Result<()> {
    wait("audio.cpp", timeout, || check_audio(cfg))
}

pub fn wait_llm(cfg: &Config, timeout: Duration) -> Result<()> {
    wait("llama-server", timeout, || check_llm(cfg))
}

pub fn wait_sd(cfg: &Config, timeout: Duration) -> Result<()> {
    wait("sd-server", timeout, || check_sd(cfg))
}

fn wait(name: &str, timeout: Duration, probe: impl Fn() -> Result<()>) -> Result<()> {
    let start = std::time::Instant::now();
    loop {
        if probe().is_ok() {
            return Ok(());
        }
        if start.elapsed() > timeout {
            bail!("{name} did not answer within {} s", timeout.as_secs());
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

/// Cast options used when `IMAGE_COMPOSITION` is `auto`. The draw is per run,
/// so a channel gets single-character portraits, duos, groups and landscapes
/// over time instead of the same framing every thumbnail.
pub const IMAGE_COMPOSITIONS: &[&str] = &[
    "one anime character in a scene",
    "two anime characters in a scene",
    "a small group of anime characters in a scene",
    "a scenic landscape with no characters",
];

/// Resolves the composition sent to the thumbnail prompt. `auto` (or empty)
/// picks one entry at random per run; any other text is sent verbatim so a run
/// can force its framing.
pub fn image_composition_value(configured: &str) -> String {
    let trimmed = configured.trim();
    if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("auto") {
        return trimmed.to_string();
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as usize)
        .unwrap_or(0);
    IMAGE_COMPOSITIONS[nanos % IMAGE_COMPOSITIONS.len()].to_string()
}

pub fn ask_image_prompt(cfg: &Config, vibe: &str) -> Result<String> {
    let url = format!("{}/v1/chat/completions", cfg.llm_url.trim_end_matches('/'));
    let composition = image_composition_value(&cfg.image_composition);
    let system = prompts::image_system(&cfg.image_style, &composition);
    let user =
        format!("Thumbnail concept, keep the scene but adapt the palette and props to it: {vibe}");
    let body = json!({
        "model": cfg.llm_model,
        "temperature": 0.5,
        "max_tokens": 500,
        // The host now runs a Qwen3 thinking model: without this flag the
        // 500-token budget is spent on reasoning_content and the reply comes
        // back with an empty content and finish_reason length.
        "chat_template_kwargs": {"enable_thinking": false},
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user}
        ]
    });
    let resp: serde_json::Value = long_client()?
        .post(&url)
        .json(&body)
        .send()
        .and_then(|r| r.error_for_status())
        .with_context(|| format!("llama-server failed at {url}"))?
        .json()?;
    let raw = resp["choices"][0]["message"]["content"]
        .as_str()
        .context("LLM response without content")?;
    let text = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches('"')
        .to_string();
    if text.is_empty() {
        bail!("the LLM returned an empty prompt");
    }
    Ok(sanitize_eye_prompt(&text))
}

/// The 4B likes to write "glowing red eyes" for dramatic prompts, and the image
/// model renders it literally as pixel crosses. Keep the eyes natural without
/// touching the rest of the scene. Longest phrases go first so the generic
/// "eyes" rules do not leave a half-replaced phrase behind.
pub fn sanitize_eye_prompt(prompt: &str) -> String {
    prompt
        .replace("glowing red eyes", "soft green eyes")
        .replace("Glowing red eyes", "soft green eyes")
        .replace("glowing pixel eyes", "soft eyes")
        .replace("Glowing pixel eyes", "soft eyes")
        .replace("pixel eyes", "soft eyes")
        .replace("Pixel eyes", "soft eyes")
        .replace("glowing eyes", "soft eyes")
        .replace("Glowing eyes", "soft eyes")
        .replace("neon eyes", "soft eyes")
        .replace("empty eyes", "soft eyes")
        .replace("red eyes", "soft green eyes")
}

/// Section headers of the audio arrangement, in order. The skeleton is fixed;
/// the LLM writes the content of each section from the vibe, so an arbitrary
/// brief ("haunted music box waltz") gets its own tempo and dynamics instead
/// of falling into a hardcoded branch.
pub const AUDIO_SECTIONS: &[&str] = &[
    "TEMPO AND RHYTHM",
    "LEAD",
    "RHYTHM SECTION",
    "LAYERS",
    "HARMONY",
    "ARRANGEMENT",
    "PRODUCTION",
    "STRUCTURE",
];

/// Asks the LLM for the sectional arrangement of the track. The style medium
/// and the instrumental-only rule are pinned here, so the reply only decides
/// the musical content, never the channel constraints.
///
/// Track A of RFC 0004: four specialist agents (Harmony, Melody, Rhythm,
/// Production) plus one Orchestrator that merges their outputs into the
/// single arrangement the pipeline already sends. Each agent sees the vibe
/// plus the outputs of the agents before it and may open with one CORRECTION
/// line instead of silently continuing. At most one repair attempt per agent:
/// a failed or empty reply retries that call once, then the whole chain fails
/// open and the pipeline falls back to the local keyword template.
pub fn ask_audio_arrangement(cfg: &Config, vibe: &str) -> Result<Arrangement> {
    let style = cfg.audio_style.as_str();
    let harmony = agent_call(
        cfg,
        &prompts::audio_agent_harmony(style, vibe),
        &format!("Vibe: {vibe}"),
        250,
    )?;
    let melody = agent_call(
        cfg,
        &prompts::audio_agent_melody(style, vibe),
        &format!("Vibe: {vibe}\n\nHarmony plan:\n{harmony}"),
        250,
    )?;
    let rhythm = agent_call(
        cfg,
        &prompts::audio_agent_rhythm(style, vibe),
        &format!("Vibe: {vibe}\n\nHarmony plan:\n{harmony}\n\nMelody plan:\n{melody}"),
        250,
    )?;
    let production = agent_call(
        cfg,
        &prompts::audio_agent_production(style, vibe),
        &format!(
            "Vibe: {vibe}\n\nHarmony plan:\n{harmony}\n\nMelody plan:\n{melody}\n\nRhythm plan:\n{rhythm}"
        ),
        250,
    )?;
    let agents = AgentOutputs {
        harmony,
        melody,
        rhythm,
        production,
    };
    let merged = agent_call(
        cfg,
        &prompts::audio_agent_orchestrator(style, vibe),
        &orchestrator_user(vibe, &agents),
        900,
    )?;
    if valid_audio_arrangement(&merged) {
        Ok(Arrangement { merged, agents })
    } else {
        bail!("the orchestrator reply has no full 8-section arrangement")
    }
}

/// Per-agent texts from one Track A run, stored in `meta.json` under
/// `audio.agents` so a run stays reproducible without the config file.
#[derive(Clone, Debug)]
pub struct AgentOutputs {
    pub harmony: String,
    pub melody: String,
    pub rhythm: String,
    pub production: String,
}

/// The merged 8-section arrangement plus the per-agent texts behind it.
#[derive(Clone, Debug)]
pub struct Arrangement {
    pub merged: String,
    pub agents: AgentOutputs,
}

/// User message for the orchestrator: the four specialist plans to merge.
/// Kept as a pure function so the contract is testable without the GPU.
fn orchestrator_user(vibe: &str, agents: &AgentOutputs) -> String {
    format!(
        "Vibe: {vibe}\n\nHarmony plan:\n{}\n\nMelody plan:\n{}\n\nRhythm plan:\n{}\n\nProduction plan:\n{}",
        agents.harmony, agents.melody, agents.rhythm, agents.production
    )
}

/// One agent call with at most one repair: a failed or empty reply retries
/// that call once, then the error propagates and the pipeline falls back to
/// the local keyword template.
fn agent_call(cfg: &Config, system: &str, user: &str, max_tokens: u32) -> Result<String> {
    match chat(cfg, system, user, 0.7, max_tokens) {
        Ok(text) => Ok(text),
        Err(_) => chat(cfg, system, user, 0.7, max_tokens),
    }
}

/// One chat completion against the local LLM. Same thinking-model guard as
/// the other local calls: the tokens are for the answer, not for
/// reasoning_content. An empty reply is an error so the caller can repair.
/// `pub(crate)` so the Track B builder reuses the same session shape.
pub(crate) fn chat(
    cfg: &Config,
    system: &str,
    user: &str,
    temperature: f32,
    max_tokens: u32,
) -> Result<String> {
    let url = format!("{}/v1/chat/completions", cfg.llm_url.trim_end_matches('/'));
    let body = json!({
        "model": cfg.llm_model,
        "temperature": temperature,
        "max_tokens": max_tokens,
        // The host now runs a Qwen3 thinking model: without this flag the
        // token budget is spent on reasoning_content and the reply comes
        // back with an empty content and finish_reason length.
        "chat_template_kwargs": {"enable_thinking": false},
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user}
        ]
    });
    let resp: serde_json::Value = long_client()?
        .post(&url)
        .json(&body)
        .send()
        .and_then(|r| r.error_for_status())
        .with_context(|| format!("llama-server failed at {url}"))?
        .json()?;
    let raw = resp["choices"][0]["message"]["content"]
        .as_str()
        .context("LLM response without content")?;
    let text = raw.trim().to_string();
    if text.is_empty() {
        bail!("the LLM returned an empty reply")
    } else {
        Ok(text)
    }
}

/// The reply is only usable when every section header survived, in any letter
/// case. A partial answer falls back to the local keyword template instead of
/// producing a lopsided prompt.
fn valid_audio_arrangement(text: &str) -> bool {
    let upper = text.to_ascii_uppercase();
    AUDIO_SECTIONS.iter().all(|section| {
        // Models often misspell ARRANGEMENT as ARRANGMENT; accept either, the
        // musical content is what matters.
        if *section == "ARRANGEMENT" {
            upper.contains("ARRANGEMENT") || upper.contains("ARRANGMENT")
        } else {
            upper.contains(section)
        }
    })
}

/// Asks for the YouTube copy in the same loaded LLM session as the thumbnail
/// prompt. The reply is a JSON object so the fixed template can stay in
/// `youtube.rs` instead of inside the prompt. Small local models mangle the
/// JSON often enough (raw control characters, cut replies) that one bad
/// answer retries instead of silently downgrading the run to the static
/// template: three short attempts cost seconds next to a 36-minute run.
pub fn ask_youtube(cfg: &Config, vibe: &str) -> Result<crate::youtube::Draft> {
    const ATTEMPTS: u32 = 3;
    let url = format!("{}/v1/chat/completions", cfg.llm_url.trim_end_matches('/'));
    let body = json!({
        "model": cfg.llm_model,
        "temperature": 0.8,
        "max_tokens": 700,
        // Same thinking-model guard as ask_image_prompt: keep the tokens for
        // the JSON answer instead of reasoning_content.
        "chat_template_kwargs": {"enable_thinking": false},
        "messages": [
            {"role": "system", "content": crate::youtube::system()},
            {"role": "user", "content": crate::youtube::user_prompt(vibe)}
        ]
    });
    let mut last_error: Option<anyhow::Error> = None;
    for _ in 0..ATTEMPTS {
        let attempt: Result<crate::youtube::Draft> = (|| {
            let resp: serde_json::Value = long_client()?
                .post(&url)
                .json(&body)
                .send()
                .and_then(|r| r.error_for_status())
                .with_context(|| format!("llama-server failed at {url}"))?
                .json()?;
            let raw = resp["choices"][0]["message"]["content"]
                .as_str()
                .context("LLM response without content")?;
            parse_youtube(raw)
        })();
        match attempt {
            Ok(draft) => return Ok(draft),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| anyhow::anyhow!("no youtube attempt ran")))
        .context(format!("youtube copy failed after {ATTEMPTS} attempts"))
}

/// Models sometimes wrap the JSON in a markdown fence or add a sentence around
/// it. Take the outermost object and ignore the rest.
pub fn parse_youtube(raw: &str) -> Result<crate::youtube::Draft> {
    let start = raw.find('{').context("the LLM reply has no JSON object")?;
    let end = raw
        .rfind('}')
        .context("the LLM reply has no closing brace")?;
    if end <= start {
        bail!("the LLM reply has an empty JSON object");
    }
    let cleaned = sanitize_json_controls(&raw[start..=end]);
    let draft: crate::youtube::Draft =
        serde_json::from_str(&cleaned).context("the LLM reply is not valid JSON")?;
    if draft.title.trim().is_empty() && draft.intro.trim().is_empty() && draft.hashtags.is_empty() {
        bail!("the LLM returned an empty metadata object");
    }
    Ok(draft)
}

/// Replaces raw control characters inside JSON strings with a space. Small
/// local models sometimes emit a literal newline or tab inside a value, which
/// serde rejects even though the object is otherwise fine. Structural
/// whitespace outside strings is kept untouched.
fn sanitize_json_controls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_string = false;
    let mut escaped = false;
    for ch in text.chars() {
        if in_string {
            if escaped {
                out.push(ch);
                escaped = false;
            } else if ch == '\\' {
                out.push(ch);
                escaped = true;
            } else if ch == '"' {
                out.push(ch);
                in_string = false;
            } else if ch.is_control() {
                out.push(' ');
            } else {
                out.push(ch);
            }
        } else {
            out.push(ch);
            if ch == '"' {
                in_string = true;
            }
        }
    }
    out
}

/// One take: drafts and the final share the same request shape, only the
/// duration, steps and sampler change.
pub struct AudioRequest<'a> {
    pub prompt: &'a str,
    /// A remote WAV that conditions timbre; `None` is the vibe-only request.
    pub reference: Option<&'a str>,
    pub seed: u32,
    pub duration_sec: u32,
    pub steps: u32,
    pub sampler: &'a str,
}

/// The request body for one take, shared by the drafts and the final. The
/// server only forwards the nested `options` object to the ACE-Step parser.
/// duration_sec, reference_audio and sampler_mode are ignored when they sit at
/// the top level of `request`. A vibe-only take omits `reference_audio` and
/// keeps every other field identical.
pub(crate) fn audio_body(cfg: &Config, take: &AudioRequest<'_>) -> serde_json::Value {
    let mut options = serde_json::Map::new();
    if let Some(reference) = take.reference.filter(|value| !value.trim().is_empty()) {
        options.insert("reference_audio".to_string(), json!(reference));
    }
    options.insert("duration_sec".to_string(), json!(take.duration_sec));
    options.insert("sampler_mode".to_string(), json!(take.sampler));
    options.insert(
        "negative_prompt".to_string(),
        json!(cfg.audio_negative_prompt),
    );
    json!({
        "model": cfg.audio_model,
        "request": {
            "route": "text2music",
            "text": take.prompt,
            "seed": take.seed,
            "num_inference_steps": take.steps,
            "guidance_scale": cfg.guidance,
            "options": options,
        }
    })
}

pub fn generate_audio(cfg: &Config, take: AudioRequest<'_>) -> Result<Vec<u8>> {
    let url = format!("{}/v1/tasks/run", cfg.audio_url.trim_end_matches('/'));
    let body = audio_body(cfg, &take);
    let resp: serde_json::Value = long_client()?
        .post(&url)
        .json(&body)
        .send()
        .and_then(|r| r.error_for_status())
        .with_context(|| format!("audio.cpp failed at {url}"))?
        .json()?;
    let b64 = resp["audio"]
        .as_str()
        .context("response without an audio field")?;
    base64::engine::general_purpose::STANDARD
        .decode(b64)
        .context("invalid base64 audio")
}

/// sd-server strips this block before generation. It carries the native
/// stable-diffusion.cpp fields that the OpenAI endpoint does not expose.
fn with_extra_args(prompt: &str, seed: u32, steps: u32, negative_prompt: &str) -> String {
    let mut extra = json!({
        "seed": seed,
        "sample_params": { "sample_steps": steps }
    });
    if !negative_prompt.trim().is_empty() {
        extra["negative_prompt"] = json!(negative_prompt);
    }
    format!("{prompt} <sd_cpp_extra_args>{extra}</sd_cpp_extra_args>")
}

/// One image with an explicit negative prompt, so a retry can add to the
/// configured one without mutating the config. A non-empty reference list uses
/// the sdapi endpoint, which is the one that carries `extra_images`.
pub fn generate_image(
    cfg: &Config,
    prompt: &str,
    negative_prompt: &str,
    seed: u32,
    references: &[PathBuf],
) -> Result<Vec<u8>> {
    if !references.is_empty() {
        return generate_image_with_references(cfg, prompt, negative_prompt, seed, references);
    }
    let url = format!("{}/v1/images/generations", cfg.sd_url.trim_end_matches('/'));
    let prompt = with_extra_args(prompt, seed, cfg.image_steps, negative_prompt);
    let body = json!({
        "prompt": prompt,
        "n": 1,
        "size": format!("{}x{}", cfg.width, cfg.height),
        "output_format": "png"
    });
    let resp: serde_json::Value = long_client()?
        .post(&url)
        .json(&body)
        .send()
        .and_then(|r| r.error_for_status())
        .with_context(|| format!("sd-server failed at {url}"))?
        .json()?;
    let b64 = resp["data"][0]["b64_json"]
        .as_str()
        .context("response without data[0].b64_json")?;
    base64::engine::general_purpose::STANDARD
        .decode(b64)
        .context("invalid base64 image")
}

fn generate_image_with_references(
    cfg: &Config,
    prompt: &str,
    negative_prompt: &str,
    seed: u32,
    references: &[PathBuf],
) -> Result<Vec<u8>> {
    let url = format!("{}/sdapi/v1/txt2img", cfg.sd_url.trim_end_matches('/'));
    let extra_images = references
        .iter()
        .map(|path| {
            let bytes = std::fs::read(path)
                .with_context(|| format!("reading reference {}", path.display()))?;
            Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
        })
        .collect::<Result<Vec<String>>>()?;
    let body = json!({
        "prompt": prompt,
        "negative_prompt": negative_prompt,
        "width": cfg.width,
        "height": cfg.height,
        "steps": cfg.image_steps,
        "seed": seed,
        "extra_images": extra_images,
    });
    let resp: serde_json::Value = long_client()?
        .post(&url)
        .json(&body)
        .send()
        .and_then(|r| r.error_for_status())
        .with_context(|| format!("sd-server (references) failed at {url}"))?
        .json()?;
    let b64 = resp["images"][0]
        .as_str()
        .context("sdapi response without images[0]")?;
    base64::engine::general_purpose::STANDARD
        .decode(b64)
        .context("invalid base64 image")
}

#[cfg(test)]
#[path = "tests/clients.rs"]
mod tests;
