//! Deterministic assembly preset selection.
//!
//! The vibe selects the particle layer, the zoom depth and the waveform style.
//! The mapping is plain keywords so a run is reproducible without a model call.
//! `ASSEMBLY_PRESET` can force a preset; `manual` keeps the old
//! `VIDEO_PARTICLES` behavior.

use anyhow::{Result, bail};
use serde::Serialize;

use crate::video::particles_value;

/// A resolved assembly treatment. `zoom` is a renderer-neutral depth: the
/// ffmpeg path adds it to 1.0, and Remotion scales its historical range from it
/// (the standard `0.08` keeps the old `1.03` to `1.10` zoom).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Preset {
    pub id: &'static str,
    pub particles: String,
    pub zoom: f64,
    pub waveform: &'static str,
    pub reason: String,
}

const CALM_ZOOM: f64 = 0.04;
const STANDARD_ZOOM: f64 = 0.08;
const DRIVING_ZOOM: f64 = 0.12;
const CALM_WAVEFORM: &str = "p2p";
const STANDARD_WAVEFORM: &str = "cline";
/// `line` draws a vertical line per sample, the closest `showwaves` look to a
/// bar meter. `showwaves` only accepts point, line, p2p and cline: a `bars`
/// value fails every render that uses the driving preset.
const DRIVING_WAVEFORM: &str = "line";

/// Vibe words that ask for a softer treatment. Stems catch the inflected forms
/// without turning into a full stemmer.
const CALM_KEYWORDS: &[&str] = &[
    "calm",
    "calma",
    "chill",
    "relax",
    "relaj",
    "soft",
    "suave",
    "gentle",
    "slow",
    "lento",
    "dream",
    "ambient",
    "lullaby",
    "peace",
    "quiet",
    "serene",
    "tranquil",
    "sleep",
    "study",
    "meditat",
    "mellow",
    "warm",
    "nostalg",
    "melanchol",
    "tender",
    "cozy",
    "pastoral",
    "rainy",
    "acoustic",
    "lo-fi",
    "lofi",
];

/// Vibe words that ask for a more energetic treatment.
const DRIVING_KEYWORDS: &[&str] = &[
    "driv",
    "energ",
    "epic",
    "epico",
    "fast",
    "rapid",
    "hype",
    "intense",
    "intenso",
    "battle",
    "batalla",
    "chase",
    "frantic",
    "power",
    "drum",
    "club",
    "dance",
    "rave",
    "action",
    "urgent",
    "banger",
    "trap",
    "metal",
    "punk",
    "rock",
    "aggressive",
    "explos",
    "triumph",
    "heroic",
    "storm",
    "rush",
    "thunder",
    "fury",
    "wild",
    "stomp",
];

/// Resolves the preset from `ASSEMBLY_PRESET` and the vibe.
///
/// `auto` (the default) maps vibe keywords, one of the named presets forces it,
/// and `manual` keeps `VIDEO_PARTICLES` with the standard zoom and waveform.
pub fn choose(vibe: &str, setting: &str, video_particles: &str) -> Result<Preset> {
    match setting.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => Ok(from_vibe(vibe)),
        "calm" => Ok(named("calm", "ASSEMBLY_PRESET=calm")),
        "driving" => Ok(named("driving", "ASSEMBLY_PRESET=driving")),
        "standard" => Ok(named("standard", "ASSEMBLY_PRESET=standard")),
        "manual" => {
            let particles = particles_value(video_particles)?;
            let mut preset = named("manual", "manual mode");
            preset.particles = particles.to_string();
            preset.reason = format!("manual mode: VIDEO_PARTICLES={particles}");
            Ok(preset)
        }
        other => {
            bail!("ASSEMBLY_PRESET must be auto, calm, driving, standard or manual, got {other}")
        }
    }
}

/// Picks the preset with the earliest keyword in the vibe. A vibe that names a
/// calm word before a driving word gets the calm treatment, and the reverse.
fn from_vibe(vibe: &str) -> Preset {
    let haystack = vibe.to_ascii_lowercase();
    let calm = earliest(&haystack, CALM_KEYWORDS);
    let driving = earliest(&haystack, DRIVING_KEYWORDS);
    match (calm, driving) {
        (Some((calm_at, calm_word)), Some((driving_at, driving_word))) => {
            if calm_at <= driving_at {
                named("calm", &format!("vibe keyword '{calm_word}'"))
            } else {
                named("driving", &format!("vibe keyword '{driving_word}'"))
            }
        }
        (Some((_, word)), None) => named("calm", &format!("vibe keyword '{word}'")),
        (None, Some((_, word))) => named("driving", &format!("vibe keyword '{word}'")),
        (None, None) => named("standard", "no vibe keyword matched: standard fallback"),
    }
}

fn earliest(haystack: &str, keywords: &[&str]) -> Option<(usize, String)> {
    keywords
        .iter()
        .filter_map(|keyword| {
            haystack
                .find(keyword)
                .map(|at| (at, matched_word(haystack, at, keyword.len())))
        })
        .min_by_key(|(at, _)| *at)
}

/// Expands a keyword hit to the whole word, so a stem such as `energ` is
/// reported as `energetic` in `meta.json`.
fn matched_word(haystack: &str, at: usize, len: usize) -> String {
    let bytes = haystack.as_bytes();
    let mut start = at;
    while start > 0 && bytes[start - 1].is_ascii_alphabetic() {
        start -= 1;
    }
    let mut end = at + len;
    while end < bytes.len() && bytes[end].is_ascii_alphabetic() {
        end += 1;
    }
    haystack[start..end].to_string()
}

fn named(id: &'static str, reason: &str) -> Preset {
    let (particles, zoom, waveform) = match id {
        "calm" => ("bokeh", CALM_ZOOM, CALM_WAVEFORM),
        "driving" => ("sparks", DRIVING_ZOOM, DRIVING_WAVEFORM),
        _ => ("both", STANDARD_ZOOM, STANDARD_WAVEFORM),
    };
    Preset {
        id,
        particles: particles.to_string(),
        zoom,
        waveform,
        reason: reason.to_string(),
    }
}

#[cfg(test)]
#[path = "tests/assembly.rs"]
mod tests;
