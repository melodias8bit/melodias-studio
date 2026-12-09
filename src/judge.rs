use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use base64::Engine;
use serde_json::{Value, json};

use crate::config::Config;
use crate::media;
use crate::pipeline::Candidate;
use crate::prompts;

const OPENROUTER_ENDPOINT: &str = "https://openrouter.ai/api/v1/chat/completions";
const OPENCODE_BASE: &str = "https://opencode.ai/inference/go/google/v1beta";

/// Reviewer scope shared by both judge backends. Text lives in
/// `src/prompts/judge_system.md`.
fn system() -> String {
    prompts::judge_system()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MustFix {
    pub code: String,
    pub target: String,
    pub reason: String,
}

/// The five editorial axes, from RFC 0002. Weights live in
/// `crate::score::EDITORIAL_WEIGHTS`; the keys here must match them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditorialAxes {
    pub style: f64,
    pub composition: f64,
    pub eyes: f64,
    pub retro: f64,
    pub coherence: f64,
}

impl EditorialAxes {
    fn from_value(value: &Value) -> Option<Self> {
        let get = |key: &str| value.get(key).and_then(Value::as_f64);
        Some(Self {
            style: get("style")?,
            composition: get("composition")?,
            eyes: get("eyes")?,
            retro: get("retro")?,
            coherence: get("coherence")?,
        })
    }

    fn as_json(&self) -> Value {
        json!({
            "style": self.style,
            "composition": self.composition,
            "eyes": self.eyes,
            "retro": self.retro,
            "coherence": self.coherence,
        })
    }
}

/// Weighted editorial score over the five axes. Same weights as
/// `crate::score::EDITORIAL_WEIGHTS`, kept local to avoid a module cycle
/// through the pipeline.
fn editorial_score(axes: &EditorialAxes) -> f64 {
    let total = axes.style * 0.25
        + axes.composition * 0.25
        + axes.eyes * 0.20
        + axes.retro * 0.15
        + axes.coherence * 0.15;
    (total.clamp(0.0, 100.0) * 100.0).round() / 100.0
}

pub struct Verdict {
    pub image: usize,
    pub audio: usize,
    pub score: u8,
    pub reason: String,
    pub must_fix: Vec<MustFix>,
    pub axes: Option<EditorialAxes>,
}

impl Verdict {
    pub fn summary(&self) -> Value {
        let must_fix: Vec<Value> = self
            .must_fix
            .iter()
            .map(|item| {
                json!({
                    "code": item.code,
                    "target": item.target,
                    "reason": item.reason,
                })
            })
            .collect();
        let mut summary = json!({
            "image": self.image + 1,
            "audio": self.audio + 1,
            "score": self.score,
            "reason": self.reason,
            "must_fix": must_fix,
        });
        if let Some(axes) = &self.axes {
            summary["axes"] = axes.as_json();
        }
        summary
    }

    /// Appends " · must fix: ..." for logs, or nothing when the judge is happy.
    pub fn must_fix_suffix(&self) -> String {
        if self.must_fix.is_empty() {
            return String::new();
        }
        let codes = self
            .must_fix
            .iter()
            .map(|item| item.code.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        format!(" · must fix: {codes}")
    }
}

/// Everything the judge needs. `findings` is the compact deterministic report
/// so the model does not repeat what the rubric already measured.
pub struct Request<'a> {
    pub vibe: &'a str,
    pub images: &'a [Candidate],
    pub audios: &'a [Candidate],
    pub work: &'a Path,
    pub findings: Option<&'a str>,
}

/// One thumbnail through the semantic gate: the visible scene is coherent
/// enough to publish, or it carries major defects the deterministic image
/// rubric cannot see. Defect codes come from the `image_semantic` prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageAssessment {
    pub pass: bool,
    pub defects: Vec<String>,
    pub reason: String,
}

const SEMANTIC_DEFECT_CODES: &[&str] = &[
    "subject_count",
    "separation",
    "anatomy",
    "object_position",
    "interaction",
    "eyes",
    "text",
    "other",
];

fn parse_image_assessments(value: &Value, count: usize) -> Result<Vec<ImageAssessment>> {
    let items = value["images"]
        .as_array()
        .context("semantic judge response has no images array")?;
    let mut by_index: Vec<Option<ImageAssessment>> = vec![None; count];
    for item in items {
        let Some(index) = pick_index(&item["index"], count) else {
            continue;
        };
        if by_index[index].is_some() {
            bail!("semantic judge repeated image {}", index + 1);
        }
        let pass = item["pass"]
            .as_bool()
            .with_context(|| format!("semantic judge omitted pass for image {}", index + 1))?;
        let mut defects = Vec::new();
        if !pass {
            if let Some(values) = item["defects"].as_array() {
                for value in values {
                    let code = normalize_code(value.as_str().unwrap_or(""));
                    let code = if SEMANTIC_DEFECT_CODES.contains(&code.as_str()) {
                        code
                    } else {
                        "other".to_string()
                    };
                    if !defects.contains(&code) {
                        defects.push(code);
                    }
                    if defects.len() == 5 {
                        break;
                    }
                }
            }
            if defects.is_empty() {
                defects.push("other".to_string());
            }
        }
        by_index[index] = Some(ImageAssessment {
            pass,
            defects,
            reason: clean(item["reason"].as_str().unwrap_or(""), 200),
        });
    }
    by_index
        .into_iter()
        .enumerate()
        .map(|(index, assessment)| {
            assessment.with_context(|| format!("semantic judge omitted image {}", index + 1))
        })
        .collect()
}

/// Images-only semantic gate used while sd-server is still up. Unlike the
/// final pair review, this call has no audio to judge: it only decides
/// whether each thumbnail is visibly coherent enough to keep.
pub fn assess_images(
    cfg: &Config,
    vibe: &str,
    image_prompt: &str,
    images: &[Candidate],
    work: &Path,
) -> Result<Vec<ImageAssessment>> {
    if images.is_empty() {
        bail!("semantic judge received no images");
    }
    let dir = work.join("judge");
    std::fs::create_dir_all(&dir).context("creating the judge directory")?;
    let parts = evidence(cfg, images, &[], &dir)?;
    let brief = prompts::image_semantic(vibe, image_prompt, images.len());
    let value = match provider(cfg) {
        Provider::OpenCode => generate_with_brief(cfg, &parts, &brief)?.0,
        Provider::OpenRouter => chat(
            cfg,
            &cfg.judge_omni_model,
            openrouter_content_with_brief(&parts, &brief),
        )?,
    };
    let assessments = parse_image_assessments(&value, images.len())?;
    let recorded: Vec<Value> = assessments
        .iter()
        .enumerate()
        .map(|(index, assessment)| {
            json!({
                "image": index + 1,
                "pass": assessment.pass,
                "defects": assessment.defects,
                "reason": assessment.reason,
            })
        })
        .collect();
    std::fs::write(
        dir.join("semantic.json"),
        serde_json::to_vec_pretty(&json!({
            "provider": provider(cfg).label(),
            "model": model(cfg),
            "images": recorded,
        }))?,
    )
    .context("writing the semantic judge result")?;
    Ok(assessments)
}

/// The two backends are not interchangeable in shape: OpenCode Go exposes
/// Gemini's native `generateContent` and takes inline bytes, while OpenRouter
/// speaks the OpenAI chat format and takes data URLs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Provider {
    OpenCode,
    OpenRouter,
}

impl Provider {
    fn label(self) -> &'static str {
        match self {
            Provider::OpenCode => "opencode",
            Provider::OpenRouter => "openrouter",
        }
    }
}

fn provider(cfg: &Config) -> Provider {
    resolve(&cfg.judge_provider, !cfg.opencode_api_key.trim().is_empty())
}

fn resolve(choice: &str, has_opencode_key: bool) -> Provider {
    match choice.trim().to_ascii_lowercase().as_str() {
        "opencode" => Provider::OpenCode,
        "openrouter" => Provider::OpenRouter,
        // Auto: prefer the subscription that is actually configured.
        _ if has_opencode_key => Provider::OpenCode,
        _ => Provider::OpenRouter,
    }
}

fn api_key(cfg: &Config) -> &str {
    match provider(cfg) {
        Provider::OpenCode => cfg.opencode_api_key.trim(),
        Provider::OpenRouter => cfg.openrouter_api_key.trim(),
    }
}

fn model(cfg: &Config) -> String {
    match provider(cfg) {
        Provider::OpenCode => cfg.judge_model.clone(),
        Provider::OpenRouter => cfg.judge_omni_model.clone(),
    }
}

pub fn enabled(cfg: &Config) -> bool {
    cfg.judge_enabled && !api_key(cfg).is_empty()
}

/// Human-readable description of the active backend, for the run log.
pub fn describe(cfg: &Config) -> String {
    format!("{} · {}", provider(cfg).label(), model(cfg))
}

/// Sends compressed evidence to the perception model, then asks the text judge
/// for the final pair. The caller decides what to do when this fails.
pub fn decide(cfg: &Config, request: Request<'_>) -> Result<Verdict> {
    let Request {
        vibe,
        images,
        audios,
        work,
        findings,
    } = request;
    let dir = work.join("judge");
    std::fs::create_dir_all(&dir).context("creating the judge directory")?;
    let evidence = evidence(cfg, images, audios, &dir)?;

    let (omni, judge, usage) = match provider(cfg) {
        Provider::OpenCode => {
            let (omni, usage) = generate(cfg, &evidence, vibe, findings)?;
            (omni, Value::Null, usage)
        }
        Provider::OpenRouter => {
            let omni = chat(
                cfg,
                &cfg.judge_omni_model,
                openrouter_content(&evidence, vibe, findings),
            )?;
            let measured = findings_section(findings);
            let judge_prompt = prompts::judge_reasoner(vibe, &omni.to_string(), &measured);
            let judge = chat(cfg, &cfg.judge_reasoner_model, vec![text(judge_prompt)])
                .unwrap_or(Value::Null);
            (omni, judge, Value::Null)
        }
    };

    let image = pick_index(&judge["image"], images.len())
        .or_else(|| pick_index(&omni["best"]["image"], images.len()))
        .unwrap_or(0);
    let audio = pick_index(&judge["audio"], audios.len())
        .or_else(|| pick_index(&omni["best"]["audio"], audios.len()))
        .unwrap_or(0);
    let axes = EditorialAxes::from_value(&judge["axes"])
        .or_else(|| EditorialAxes::from_value(&omni["axes"]));
    let score = match &axes {
        Some(axes) => editorial_score(axes).round().clamp(0.0, 100.0) as u8,
        None => judge["score"]
            .as_u64()
            .or_else(|| omni["best"]["score"].as_u64())
            .unwrap_or(0)
            .min(100) as u8,
    };
    let reason = judge["reason"]
        .as_str()
        .or_else(|| omni["reason"].as_str())
        .unwrap_or("no reason")
        .to_string();
    let must_fix = if judge["must_fix"].is_array() {
        parse_must_fix(&judge["must_fix"])
    } else {
        parse_must_fix(&omni["must_fix"])
    };

    std::fs::write(
        dir.join("verdict.json"),
        serde_json::to_vec_pretty(&json!({
            "provider": provider(cfg).label(),
            "model": model(cfg),
            "usage": usage,
            "omni": omni,
            "judge": judge,
            "selection": { "image": image + 1, "audio": audio + 1 },
        }))?,
    )?;

    Ok(Verdict {
        image,
        audio,
        score,
        reason,
        must_fix,
        axes,
    })
}

/// The judge returns up to five fixes the deterministic rubric cannot see.
/// Objects are the current shape; a bare string is accepted from older
/// prompts. Codes are normalized and truncated so one odd answer cannot bloat
/// the report.
fn parse_must_fix(value: &Value) -> Vec<MustFix> {
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut fixes = Vec::new();
    for item in items {
        let (code, target, reason) = if let Some(text) = item.as_str() {
            (normalize_code(text), String::new(), String::new())
        } else {
            (
                normalize_code(item["code"].as_str().unwrap_or("")),
                clean(item["target"].as_str().unwrap_or(""), 40),
                clean(item["reason"].as_str().unwrap_or(""), 200),
            )
        };
        if code.is_empty() || !seen.insert(code.clone()) {
            continue;
        }
        fixes.push(MustFix {
            code,
            target,
            reason,
        });
        if fixes.len() == 5 {
            break;
        }
    }
    fixes
}

fn normalize_code(text: &str) -> String {
    text.trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || *character == '_')
        .take(24)
        .collect()
}

fn clean(text: &str, limit: usize) -> String {
    text.trim().chars().take(limit).collect()
}

fn findings_section(findings: Option<&str>) -> String {
    match findings.map(str::trim) {
        Some(text) if !text.is_empty() => format!(
            "\n\nDeterministic findings already measured locally. Do not repeat them in must_fix:\n{text}"
        ),
        _ => String::new(),
    }
}

enum Part {
    Image { label: String, path: PathBuf },
    Audio { label: String, path: PathBuf },
}

fn evidence(
    cfg: &Config,
    images: &[Candidate],
    audios: &[Candidate],
    dir: &Path,
) -> Result<Vec<Part>> {
    let mut parts = Vec::with_capacity(images.len() + audios.len());
    for (index, candidate) in images.iter().enumerate() {
        parts.push(Part::Image {
            label: format!("Image {}", index + 1),
            path: prepare_image(cfg, candidate, dir, index)?,
        });
    }
    for (index, candidate) in audios.iter().enumerate() {
        parts.push(Part::Audio {
            label: format!("Audio {}", index + 1),
            path: prepare_audio(cfg, candidate, dir, index)?,
        });
    }
    Ok(parts)
}

fn brief(vibe: &str, images: usize, audios: usize, findings: Option<&str>) -> String {
    prompts::judge_review(vibe, images, audios, &findings_section(findings))
}

fn openrouter_content(parts: &[Part], vibe: &str, findings: Option<&str>) -> Vec<Value> {
    let images = parts
        .iter()
        .filter(|part| matches!(part, Part::Image { .. }))
        .count();
    let audios = parts.len() - images;
    openrouter_content_with_brief(parts, &brief(vibe, images, audios, findings))
}

fn openrouter_content_with_brief(parts: &[Part], brief: &str) -> Vec<Value> {
    let mut content = vec![text(brief.to_string())];
    for part in parts {
        match part {
            Part::Image { label, path } => {
                content.push(text(label.clone()));
                content.push(json!({
                    "type": "image_url",
                    "image_url": { "url": data_url(path) }
                }));
            }
            Part::Audio { label, path } => {
                content.push(text(label.clone()));
                content.push(json!({
                    "type": "input_audio",
                    "input_audio": { "data": base64_file(path), "format": "mp3" }
                }));
            }
        }
    }
    content
}

fn gemini_parts_with_brief(parts: &[Part], brief: &str) -> Value {
    let mut out = vec![json!({ "text": brief })];
    for part in parts {
        match part {
            Part::Image { label, path } => {
                out.push(json!({ "text": label }));
                out.push(json!({
                    "inline_data": {
                        "mime_type": "image/jpeg",
                        "data": base64_file(path),
                    }
                }));
            }
            Part::Audio { label, path } => {
                out.push(json!({ "text": label }));
                out.push(json!({
                    "inline_data": {
                        "mime_type": "audio/mp3",
                        "data": base64_file(path),
                    }
                }));
            }
        }
    }
    json!(out)
}

fn text(value: impl Into<String>) -> Value {
    json!({ "type": "text", "text": value.into() })
}

fn pick_index(value: &Value, count: usize) -> Option<usize> {
    let index = value.as_u64()? as usize;
    if (1..=count).contains(&index) {
        Some(index - 1)
    } else {
        None
    }
}

fn prepare_image(cfg: &Config, candidate: &Candidate, dir: &Path, index: usize) -> Result<PathBuf> {
    let path = dir.join(format!("image-{:02}.jpg", index + 1));
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-y", "-i"])
        .arg(&candidate.file)
        .args([
            "-vf",
            &format!("scale={}:-2", cfg.judge_image_px.max(256)),
            "-q:v",
            "4",
        ])
        .arg(&path);
    let output = cmd.output().context("preparing the judge image")?;
    if !output.status.success() {
        bail!(
            "ffmpeg failed preparing the judge image: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(path)
}

fn prepare_audio(cfg: &Config, candidate: &Candidate, dir: &Path, index: usize) -> Result<PathBuf> {
    let duration = media::duration_secs(&candidate.file).unwrap_or(60.0);
    let start = (duration / 3.0).max(0.0);
    let seconds = cfg.judge_audio_sec.clamp(5, 30);
    let path = dir.join(format!("audio-{:02}.mp3", index + 1));
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-y", "-ss"])
        .arg(format!("{start:.2}"))
        .args(["-t", &seconds.to_string(), "-i"])
        .arg(&candidate.file)
        .args(["-ac", "1", "-ar", "22050", "-b:a", "64k", "-f", "mp3"])
        .arg(&path);
    let output = cmd.output().context("preparing the judge clip")?;
    if !output.status.success() {
        bail!(
            "ffmpeg failed preparing the judge clip: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(path)
}

fn data_url(path: &Path) -> String {
    format!("data:image/jpeg;base64,{}", base64_file(path))
}

fn base64_file(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap_or_default();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn client(cfg: &Config) -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(cfg.judge_timeout_sec.max(30)))
        .build()
        .context("creating the judge client")
}

/// One-shot request to Gemini's native endpoint through OpenCode Go. The model
/// sees the images and hears the clips, so it answers the whole verdict itself.
fn generate(
    cfg: &Config,
    parts: &[Part],
    vibe: &str,
    findings: Option<&str>,
) -> Result<(Value, Value)> {
    let images = parts
        .iter()
        .filter(|part| matches!(part, Part::Image { .. }))
        .count();
    let audios = parts.len() - images;
    generate_with_brief(cfg, parts, &brief(vibe, images, audios, findings))
}

fn generate_with_brief(cfg: &Config, parts: &[Part], brief: &str) -> Result<(Value, Value)> {
    let parsed = opencode_request(cfg, &system(), gemini_parts_with_brief(parts, brief))?;
    let usage = parsed.get("usageMetadata").cloned().unwrap_or(Value::Null);
    Ok((extract_json(&answer_text(&parsed)?)?, usage))
}

/// Text-only request through OpenCode Go. `melodias youtube --opencode` uses
/// it when the local LLM is off, so it only needs the API key and not the GPU.
pub fn ask_opencode(cfg: &Config, system: &str, prompt: &str) -> Result<String> {
    if cfg.opencode_api_key.trim().is_empty() {
        bail!("OPENCODE_API_KEY is not set");
    }
    let parsed = opencode_request(cfg, system, json!([{ "text": prompt }]))?;
    answer_text(&parsed)
}

fn opencode_request(cfg: &Config, system: &str, parts: Value) -> Result<Value> {
    let body = json!({
        "systemInstruction": { "parts": [{ "text": system }] },
        "contents": [{ "role": "user", "parts": parts }],
        "generationConfig": { "responseMimeType": "application/json" }
    });
    let url = format!(
        "{OPENCODE_BASE}/models/{}:generateContent",
        cfg.judge_model.trim()
    );
    let response = client(cfg)?
        .post(&url)
        .header(
            "Authorization",
            format!("Bearer {}", cfg.opencode_api_key.trim()),
        )
        .header("x-opencode-session", session())
        .header("User-Agent", "melodias-studio/0.1")
        .json(&body)
        .send()
        .context("calling OpenCode Go")?;
    let status = response.status();
    let text = response
        .text()
        .context("reading the OpenCode Go response")?;
    if !status.is_success() {
        bail!("OpenCode Go {status}: {}", truncate(&text, 500));
    }
    serde_json::from_str(&text).context("OpenCode Go returned invalid JSON")
}

fn answer_text(parsed: &Value) -> Result<String> {
    let parts = parsed
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
        .context("OpenCode Go response has no content")?;
    let answer = parts
        .iter()
        .filter(|part| part["thought"] != json!(true))
        .filter_map(|part| part["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    if answer.trim().is_empty() {
        let blocked = parsed
            .pointer("/promptFeedback/blockReason")
            .and_then(Value::as_str)
            .unwrap_or("empty answer");
        bail!("OpenCode Go returned no text ({blocked})");
    }
    Ok(answer)
}

/// Stable per-process id so the gateway can route and cache the session.
fn session() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    format!("melodias-{:x}-{:x}", std::process::id(), nanos)
}

fn chat(cfg: &Config, model: &str, content: Vec<Value>) -> Result<Value> {
    let body = json!({
        "model": model,
        "temperature": 0.1,
        "max_tokens": 2000,
        "messages": [
            { "role": "system", "content": system() },
            { "role": "user", "content": content }
        ]
    });
    let response = client(cfg)?
        .post(OPENROUTER_ENDPOINT)
        .header(
            "Authorization",
            format!("Bearer {}", cfg.openrouter_api_key.trim()),
        )
        .header("X-Title", "melodias-studio")
        .json(&body)
        .send()
        .context("calling OpenRouter")?;
    let status = response.status();
    let body = response.text().context("reading the OpenRouter response")?;
    if !status.is_success() {
        let hint = if status.as_u16() == 402 && body.contains("audio") {
            " (audio input requires at least $0.50 in OpenRouter balance)"
        } else {
            ""
        };
        bail!("OpenRouter {status}{hint}: {}", truncate(&body, 500));
    }
    let parsed: Value = serde_json::from_str(&body).context("OpenRouter returned invalid JSON")?;
    let content = &parsed["choices"][0]["message"]["content"];
    let text = match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => bail!("OpenRouter response has no content"),
    };
    extract_json(&text)
}

fn truncate(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        text.to_string()
    } else {
        format!("{}...", &text[..limit])
    }
}

fn extract_json(text: &str) -> Result<Value> {
    let text = text.trim();
    if let Ok(value) = serde_json::from_str(text) {
        return Ok(value);
    }
    let start = text.find('{').context("no JSON object in the response")?;
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escape = false;
    for (offset, character) in text[start..].char_indices() {
        if in_string {
            if escape {
                escape = false;
            } else if character == '\\' {
                escape = true;
            } else if character == '"' {
                in_string = false;
            }
            continue;
        }
        match character {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let slice = &text[start..=start + offset];
                    return serde_json::from_str(slice)
                        .context("invalid JSON object in the response");
                }
            }
            _ => {}
        }
    }
    bail!("unterminated JSON object in the response")
}

#[cfg(test)]
#[path = "tests/judge.rs"]
mod tests;
