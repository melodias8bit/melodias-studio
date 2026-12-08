//! YouTube title and description for a run. The LLM writes the title, the
//! opening and the hashtags while llama-server is loaded for the thumbnail
//! prompt; the rest is a fixed template so the channel copy stays consistent
//! between runs.

use serde::{Deserialize, Deserializer, Serialize};

/// Limits and fallbacks for the YouTube copy, versioned in
/// `prompts/youtube_defaults.toml` (long copy) and `prompts/shorts.toml`
/// (short caps). The dedupe helper below is shared; the caps stay different
/// by design: 8 tags for the upload form, 5 for a caption.
fn defaults() -> &'static crate::prompts::YoutubeDefaults {
    crate::prompts::youtube_defaults()
}

/// Shared by the local LLM and the cloud fallback (`--opencode`). The reply
/// must be one JSON object so both paths can parse the same way. Text lives
/// in `src/prompts/youtube_system.md` and `src/prompts/youtube_user.md`.
pub fn system() -> String {
    crate::prompts::youtube_system()
}

pub fn user_prompt(vibe: &str) -> String {
    crate::prompts::youtube_user(vibe)
}

/// Tool and model labels for the fixed part of the description. They are copy,
/// not request parameters, so they can differ from `llm_model` and the server
/// aliases.
#[derive(Clone, Copy, Debug)]
pub struct Models<'a> {
    pub image: &'a str,
    pub audio: &'a str,
    pub creative: &'a str,
}

impl Default for Models<'_> {
    fn default() -> Self {
        Self {
            image: "MOSS-Image-SFT-UD-Q4_K_XL",
            audio: "ace-step",
            creative: "Qwen3-4B-Instruct-2507",
        }
    }
}

fn about(models: &Models<'_>) -> String {
    crate::prompts::channel_about(
        models.image.trim(),
        &audio_label(models.audio),
        models.creative.trim(),
    )
}

fn audio_label(model: &str) -> String {
    let model = model.trim();
    if model.eq_ignore_ascii_case("ace-step") {
        "ACE-Step".to_string()
    } else {
        model.to_string()
    }
}

/// What the LLM returns. Every field is optional so a partial answer still
/// helps instead of throwing the whole reply away.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Draft {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub intro: String,
    #[serde(default, deserialize_with = "hashtags_or_text")]
    pub hashtags: Vec<String>,
}

/// Some models answer with a single comma-separated string instead of the array
/// the prompt asks for. Accept both shapes.
fn hashtags_or_text<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Shape {
        List(Vec<String>),
        Text(String),
    }

    Ok(match Shape::deserialize(deserializer)? {
        Shape::List(tags) => tags,
        Shape::Text(text) => text
            .split([' ', ','])
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(str::to_string)
            .collect(),
    })
}

/// The stored artifact: a title for the upload form and a description that is
/// ready to paste into YouTube.
#[derive(Clone, Debug, Serialize)]
pub struct Metadata {
    pub title: String,
    pub description: String,
    pub hashtags: Vec<String>,
}

/// Fills the missing pieces of a draft with the fixed template. It never fails:
/// a bad or absent LLM answer still leaves a usable title and description.
pub fn compose(vibe: &str, draft: Option<&Draft>, models: &Models<'_>) -> Metadata {
    let vibe = vibe.trim();
    let title = clean_title(draft.map(|draft| draft.title.as_str()).unwrap_or(""), vibe);
    let intro = draft
        .map(|draft| draft.intro.trim())
        .filter(|intro| !intro.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| fallback_intro(vibe));
    let hashtags = clean_hashtags(
        draft
            .map(|draft| draft.hashtags.as_slice())
            .unwrap_or_default(),
    );
    let description = format!("{intro}\n\n{}\n\n{}\n", about(models), hashtags.join(" "));
    Metadata {
        title,
        description,
        hashtags,
    }
}

/// Reads a copy that is already stored in `meta.json`. `melodias youtube` uses
/// this to keep an LLM-written description instead of replacing it with the
/// static template; `--force` skips it.
pub fn from_meta(meta: &serde_json::Value) -> Option<Metadata> {
    let block = meta.get("youtube")?;
    let description = block.get("description")?.as_str()?.trim();
    if description.is_empty() {
        return None;
    }
    let title = block
        .get("title")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or(defaults().title_fallback.as_str());
    let hashtags = block
        .get("hashtags")
        .and_then(serde_json::Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Some(Metadata {
        title: title.to_string(),
        description: format!("{description}\n"),
        hashtags,
    })
}

fn clean_title(raw: &str, vibe: &str) -> String {
    let title_max = defaults().title_max;
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text
        .trim_matches(|character| matches!(character, '"' | '\'' | '`'))
        .trim();
    let text = if text.is_empty() {
        fallback_title(vibe)
    } else {
        text.to_string()
    };
    text.chars()
        .take(title_max)
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// The channel publishes 8-bit music, so the fallback title says it when the
/// vibe does not. An LLM title is used as written. The fallback wording lives
/// in `prompts/youtube_defaults.toml`.
fn fallback_title(vibe: &str) -> String {
    let vibe = vibe.trim();
    if vibe.is_empty() {
        return defaults().title_fallback.clone();
    }
    let lower = vibe.to_ascii_lowercase();
    if lower.contains("8-bit") || lower.contains("8bit") || lower.contains("chiptune") {
        vibe.to_string()
    } else {
        format!("{vibe} · 8-bit chiptune")
    }
}

/// Case-insensitive push with a cap, shared by `clean_hashtags`,
/// `short_hashtags` and `tags_line` so the three writers dedupe the same way.
fn push_unique(tags: &mut Vec<String>, tag: String, max: usize) -> bool {
    if tags.iter().any(|seen| seen.eq_ignore_ascii_case(&tag)) {
        return false;
    }
    if tags.len() >= max {
        return false;
    }
    tags.push(tag);
    true
}

/// Fills a tag list up to `min` from a fallback roster, skipping
/// case-insensitive duplicates. Shared by the long copy (floor from
/// `youtube_defaults.toml`) and the short caption (roster from `shorts.toml`).
fn fill_with_fallback(tags: &mut Vec<String>, min: usize, fallback: &[String]) {
    for tag in fallback {
        if tags.len() >= min {
            break;
        }
        push_unique(tags, tag.clone(), min);
    }
}

fn clean_hashtags(raw: &[String]) -> Vec<String> {
    let max = defaults().max_hashtags;
    let min = defaults().min_hashtags;
    let mut tags: Vec<String> = Vec::new();
    for item in raw {
        let body: String = item
            .trim()
            .trim_start_matches('#')
            .chars()
            .filter(|character| character.is_alphanumeric() || *character == '_')
            .collect();
        if body.is_empty() {
            continue;
        }
        let tag = format!("#{body}");
        push_unique(&mut tags, tag, max);
        if tags.len() == max {
            break;
        }
    }
    fill_with_fallback(&mut tags, min, &defaults().default_hashtags);
    tags
}

fn fallback_intro(vibe: &str) -> String {
    crate::prompts::youtube_fallback_intro(vibe)
}

/// Vertical-caption support for TikTok, YouTube Shorts and Reels. It is a
/// static English template over the stored YouTube copy: hook title, one
/// context line from the vibe, a per-platform call to action and at most five
/// discovery hashtags. No LLM is involved.
pub const SHORT_PLATFORMS: [&str; 3] = ["tiktok", "shorts", "reels"];

/// Builds the paste-ready caption for one vertical platform. Shape and calls
/// to action live in `src/prompts/shorts.toml`; only trimming, the context line
/// and the tag fill stay in code.
pub fn short_caption(title: &str, vibe: &str, hashtags: &[String], platform: &str) -> String {
    let title = title.trim();
    let title = if title.is_empty() {
        defaults().title_fallback.as_str()
    } else {
        title
    };
    let tags = short_hashtags(hashtags);
    let shorts = crate::prompts::shorts();
    crate::prompts::render(
        &shorts.caption,
        &[
            ("title", title),
            ("context", &short_context(vibe)),
            ("cta", short_cta(platform)),
            ("tags", &tags.join(" ")),
        ],
    )
}

/// Comma-separated tag list for the YouTube "tags" field: the run hashtags
/// without the leading `#`. One file per run, shared by the long video and
/// the short, so every writer produces the same content.
pub fn tags_line(hashtags: &[String]) -> String {
    let mut tags: Vec<String> = Vec::new();
    for item in hashtags {
        let tag = item.trim().trim_start_matches('#').trim().to_string();
        if tag.is_empty() {
            continue;
        }
        push_unique(&mut tags, tag, usize::MAX);
    }
    tags.join(", ")
}

/// Human header for a `short.txt` section.
pub fn short_header(platform: &str) -> &str {
    let shorts = crate::prompts::shorts();
    match platform {
        "shorts" => &shorts.header_shorts,
        "reels" => &shorts.header_reels,
        _ => &shorts.header_tiktok,
    }
}

fn short_context(vibe: &str) -> String {
    let parts: Vec<&str> = vibe
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let body: String = match parts.as_slice() {
        [] => "8-bit chiptune track".to_string(),
        [first] => (*first).to_string(),
        [first, second, ..] => format!("{first} with {second}"),
    };
    let article = match body.chars().next() {
        Some(letter) if "aeiouAEIOU".contains(letter) => "An",
        _ => "A",
    };
    let sentence = format!("{article} {body}");
    let sentence = sentence.strip_suffix('.').unwrap_or(&sentence);
    format!("{sentence}.")
}

fn short_cta(platform: &str) -> &str {
    let shorts = crate::prompts::shorts();
    match platform {
        "shorts" => &shorts.cta_shorts,
        _ => &shorts.cta_default,
    }
}

fn short_hashtags(hashtags: &[String]) -> Vec<String> {
    let shorts = crate::prompts::shorts();
    let max = shorts.max_hashtags;
    let mut tags: Vec<String> = Vec::new();
    for item in hashtags {
        let tag = item.trim();
        if tag.is_empty() {
            continue;
        }
        let tag = if tag.starts_with('#') {
            tag.to_string()
        } else {
            format!("#{tag}")
        };
        push_unique(&mut tags, tag, max);
        if tags.len() == max {
            break;
        }
    }
    fill_with_fallback(&mut tags, max, &shorts.fallback_hashtags);
    tags
}

#[cfg(test)]
#[path = "tests/youtube.rs"]
mod tests;
