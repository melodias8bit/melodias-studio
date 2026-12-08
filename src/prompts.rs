//! Versioned prompt files for every fixed text the pipeline sends to a
//! model or pastes into an artifact.
//!
//! One file per prompt family in `src/prompts/`, always the same path. The
//! version lives in the frontmatter, so iterating on wording means editing
//! the body and bumping `version`, never renaming files:
//!
//! ```md
//! ---
//! name: image_system
//! version: 2
//! description: What this prompt does.
//! date: 2026-12-08
//! ---
//!
//! Prompt body with {{placeholders}}...
//! ```
//!
//! TOML files carry the same metadata as `version`, `description` and
//! `date` keys. The files are embedded at compile time, so the binary
//! carries the exact text it ran with, and the version recorded in
//! `meta.json` makes prompt iteration measurable: join the versions stored
//! in the history blob against the scores and see which wording wins.
//!
//! Placeholders look like `{{name}}` and are filled with plain string
//! replacement, no template engine.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::retry::Patch;

/// Fill `{{name}}` placeholders in a prompt body. Unknown placeholders are
/// left as-is so a typo surfaces in review instead of silently vanishing.
pub fn render(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for (name, value) in vars {
        out = out.replace(&format!("{{{{{name}}}}}"), value);
    }
    out
}

/// Split a prompt file into its frontmatter version and its body. Leading
/// and trailing blank lines are structural (POSIX file ending, spacing after
/// the frontmatter), never prompt content, so the body is trimmed.
fn split_frontmatter(file: &str) -> (u64, String) {
    let mut lines = file.lines();
    assert_eq!(
        lines.next().unwrap_or(""),
        "---",
        "prompt file has no frontmatter"
    );
    let mut version = None;
    for line in lines.by_ref() {
        if line == "---" {
            break;
        }
        if let Some(value) = line.strip_prefix("version:") {
            version = value.trim().parse().ok();
        }
    }
    let body: String = lines.collect::<Vec<_>>().join("\n");
    (
        version.expect("prompt frontmatter has no version"),
        body.trim().to_string(),
    )
}

/// Every prompt family with the file that defines it. Versions are read
/// from the frontmatter, so this table cannot drift from the files.
const PROMPT_FILES: &[(&str, &str)] = &[
    ("image_system", include_str!("prompts/image_system.md")),
    (
        "audio_agent_harmony",
        include_str!("prompts/audio_agent_harmony.md"),
    ),
    (
        "audio_agent_melody",
        include_str!("prompts/audio_agent_melody.md"),
    ),
    (
        "audio_agent_rhythm",
        include_str!("prompts/audio_agent_rhythm.md"),
    ),
    (
        "audio_agent_production",
        include_str!("prompts/audio_agent_production.md"),
    ),
    (
        "audio_agent_orchestrator",
        include_str!("prompts/audio_agent_orchestrator.md"),
    ),
    ("compose_json", include_str!("prompts/compose_json.md")),
    (
        "audio_template_calm",
        include_str!("prompts/audio_template_calm.md"),
    ),
    (
        "audio_template_driving",
        include_str!("prompts/audio_template_driving.md"),
    ),
    ("audio_wrapper", include_str!("prompts/audio_wrapper.md")),
    ("youtube_system", include_str!("prompts/youtube_system.md")),
    ("youtube_user", include_str!("prompts/youtube_user.md")),
    ("channel_about", include_str!("prompts/channel_about.md")),
    (
        "youtube_fallback_intro",
        include_str!("prompts/youtube_fallback_intro.md"),
    ),
    ("judge_system", include_str!("prompts/judge_system.md")),
    ("judge_review", include_str!("prompts/judge_review.md")),
    ("judge_reasoner", include_str!("prompts/judge_reasoner.md")),
];

fn toml_version(file: &'static str, path: &str) -> u64 {
    let value: toml::Value = toml::from_str(file).expect(path);
    value
        .get("version")
        .and_then(toml::Value::as_integer)
        .unwrap_or(0) as u64
}

/// Version recorded in `meta.json` for every prompt family, as `vN`.
pub fn prompt_versions_json() -> serde_json::Value {
    let mut map = serde_json::Map::new();
    for (name, file) in PROMPT_FILES {
        let (version, _) = split_frontmatter(file);
        map.insert(
            (*name).to_string(),
            serde_json::Value::String(format!("v{version}")),
        );
    }
    for (name, file, path) in [
        (
            "shorts",
            include_str!("prompts/shorts.toml"),
            "prompts/shorts.toml",
        ),
        (
            "retry_patches",
            include_str!("prompts/retry_patches.toml"),
            "prompts/retry_patches.toml",
        ),
        (
            "ref_scenes",
            include_str!("prompts/ref_scenes.toml"),
            "prompts/ref_scenes.toml",
        ),
        (
            "calm_words",
            include_str!("prompts/calm_words.toml"),
            "prompts/calm_words.toml",
        ),
    ] {
        let version = toml_version(file, path);
        map.insert(
            name.to_string(),
            serde_json::Value::String(format!("v{version}")),
        );
    }
    serde_json::Value::Object(map)
}

fn body(name: &str) -> String {
    let (_, body) = PROMPT_FILES
        .iter()
        .find(|(entry, _)| *entry == name)
        .map(|(_, file)| split_frontmatter(file))
        .expect("unknown prompt family");
    body
}

pub fn image_system(style: &str, composition: &str) -> String {
    render(
        &body("image_system"),
        &[("style", style), ("composition", composition)],
    )
}

pub fn audio_agent_harmony(style: &str, vibe: &str) -> String {
    render(
        &body("audio_agent_harmony"),
        &[("style", style), ("vibe", vibe)],
    )
}

pub fn audio_agent_melody(style: &str, vibe: &str) -> String {
    render(
        &body("audio_agent_melody"),
        &[("style", style), ("vibe", vibe)],
    )
}

pub fn audio_agent_rhythm(style: &str, vibe: &str) -> String {
    render(
        &body("audio_agent_rhythm"),
        &[("style", style), ("vibe", vibe)],
    )
}

pub fn audio_agent_production(style: &str, vibe: &str) -> String {
    render(
        &body("audio_agent_production"),
        &[("style", style), ("vibe", vibe)],
    )
}

pub fn audio_agent_orchestrator(style: &str, vibe: &str) -> String {
    render(
        &body("audio_agent_orchestrator"),
        &[("style", style), ("vibe", vibe)],
    )
}

pub fn compose_json(bars: u32) -> String {
    render(&body("compose_json"), &[("bars", &bars.to_string())])
}

pub fn audio_template_calm(style: &str, vibe: &str) -> String {
    render(
        &body("audio_template_calm"),
        &[("style", style), ("vibe", vibe)],
    )
}

pub fn audio_template_driving(style: &str, vibe: &str) -> String {
    render(
        &body("audio_template_driving"),
        &[("style", style), ("vibe", vibe)],
    )
}

pub fn audio_wrapper(vibe: &str, style: &str, body_text: &str, detail: Option<&str>) -> String {
    let detail_block = match detail.map(str::trim).filter(|text| !text.is_empty()) {
        Some(detail) => format!("\n\nDETAIL\n{detail}"),
        None => String::new(),
    };
    render(
        &body("audio_wrapper"),
        &[
            ("vibe", vibe),
            ("style", style),
            ("body", body_text),
            ("detail_block", &detail_block),
        ],
    )
}

pub fn youtube_system() -> String {
    body("youtube_system")
}

pub fn youtube_user(vibe: &str) -> String {
    render(&body("youtube_user"), &[("vibe", vibe.trim())])
}

pub fn channel_about(image: &str, audio: &str, creative: &str) -> String {
    render(
        &body("channel_about"),
        &[
            ("image", image.trim()),
            ("audio", audio),
            ("creative", creative.trim()),
        ],
    )
}

pub fn youtube_fallback_intro(vibe: &str) -> String {
    render(&body("youtube_fallback_intro"), &[("vibe", vibe.trim())])
}

#[derive(Clone, Debug)]
pub struct Shorts {
    pub caption: String,
    pub header_tiktok: String,
    pub header_shorts: String,
    pub header_reels: String,
    pub cta_shorts: String,
    pub cta_default: String,
    pub max_hashtags: usize,
    pub fallback_hashtags: Vec<String>,
}

fn parse_shorts() -> Shorts {
    let value: toml::Value =
        toml::from_str(include_str!("prompts/shorts.toml")).expect("prompts/shorts.toml");
    let get = |key: &str| -> String {
        value
            .get(key)
            .and_then(|item| item.as_str())
            .unwrap_or_default()
            .to_string()
    };
    Shorts {
        caption: get("caption"),
        header_tiktok: get("header_tiktok"),
        header_shorts: get("header_shorts"),
        header_reels: get("header_reels"),
        cta_shorts: get("cta_shorts"),
        cta_default: get("cta_default"),
        max_hashtags: value
            .get("max_hashtags")
            .and_then(toml::Value::as_integer)
            .unwrap_or(5)
            .max(1) as usize,
        fallback_hashtags: value
            .get("fallback_hashtags")
            .and_then(|item| item.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
    }
}

static SHORTS: OnceLock<Shorts> = OnceLock::new();

pub fn shorts() -> &'static Shorts {
    SHORTS.get_or_init(parse_shorts)
}

pub fn judge_system() -> String {
    body("judge_system")
}

pub fn judge_review(vibe: &str, images: usize, audios: usize, measured: &str) -> String {
    render(
        &body("judge_review"),
        &[
            ("vibe", vibe),
            ("images", &images.to_string()),
            ("audios", &audios.to_string()),
            ("measured", measured),
        ],
    )
}

pub fn judge_reasoner(vibe: &str, omni: &str, measured: &str) -> String {
    render(
        &body("judge_reasoner"),
        &[("vibe", vibe), ("omni", omni), ("measured", measured)],
    )
}

fn leak_str(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn parse_patches() -> &'static [Patch] {
    let value: toml::Value = toml::from_str(include_str!("prompts/retry_patches.toml"))
        .expect("prompts/retry_patches.toml");
    let mut patches = Vec::new();
    for entry in value
        .get("patch")
        .and_then(|item| item.as_array())
        .cloned()
        .unwrap_or_default()
    {
        let get = |key: &str| -> &'static str {
            leak_str(
                entry
                    .get(key)
                    .and_then(|item| item.as_str())
                    .unwrap_or_default()
                    .to_string(),
            )
        };
        let codes: Vec<&'static str> = entry
            .get("codes")
            .and_then(|item| item.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(|code| leak_str(code.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        patches.push(Patch {
            key: get("key"),
            codes: Vec::leak(codes),
            positive: get("positive"),
            negative: get("negative"),
        });
    }
    Vec::leak(patches)
}

static PATCH_TABLE: OnceLock<&'static [Patch]> = OnceLock::new();

pub fn retry_patches() -> &'static [Patch] {
    PATCH_TABLE.get_or_init(parse_patches)
}

fn parse_calm_words() -> &'static [&'static str] {
    let value: toml::Value =
        toml::from_str(include_str!("prompts/calm_words.toml")).expect("prompts/calm_words.toml");
    let words: Vec<&'static str> = value
        .get("words")
        .and_then(|item| item.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|word| leak_str(word.to_string())))
                .collect()
        })
        .unwrap_or_default();
    Vec::leak(words)
}

static CALM_WORDS: OnceLock<&'static [&'static str]> = OnceLock::new();

pub fn calm_words() -> &'static [&'static str] {
    CALM_WORDS.get_or_init(parse_calm_words)
}

fn parse_ref_scenes() -> HashMap<String, String> {
    let value: toml::Value =
        toml::from_str(include_str!("prompts/ref_scenes.toml")).expect("prompts/ref_scenes.toml");
    value
        .get("scene")
        .and_then(|item| item.as_table())
        .map(|table| {
            table
                .iter()
                .filter_map(|(concept, scene)| {
                    scene
                        .as_str()
                        .map(|scene| (concept.clone(), scene.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

static REF_SCENES: OnceLock<HashMap<String, String>> = OnceLock::new();

fn ref_scenes() -> &'static HashMap<String, String> {
    REF_SCENES.get_or_init(parse_ref_scenes)
}

pub fn ref_scene(concept: &str) -> String {
    ref_scenes()
        .get(concept)
        .cloned()
        .unwrap_or_else(|| format!("a {concept} scene"))
}

pub fn ref_suffix() -> &'static str {
    // The style and scene are interpolated by the caller; the fixed tail is
    // the only part that needs to stay identical across concepts.
    "limited palette, hard edges, flat shading, no text, no watermark"
}

#[cfg(test)]
#[path = "tests/prompts.rs"]
mod tests;
