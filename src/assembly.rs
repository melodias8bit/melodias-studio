//! Deterministic assembly presets. The vibe selects the particle layer, zoom
//! and waveform before either renderer runs. No model is involved: a keyword
//! table keeps the choice reproducible, and the reason is recorded in
//! `meta.json` so a surprising preset can be traced back to its vibe.

use anyhow::{Result, bail};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zoom {
    Subtle,
    Medium,
    Strong,
}

impl Zoom {
    pub fn name(self) -> &'static str {
        match self {
            Self::Subtle => "subtle",
            Self::Medium => "medium",
            Self::Strong => "strong",
        }
    }

    /// Final scale for the Remotion composition.
    pub fn remotion_end(self) -> f64 {
        match self {
            Self::Subtle => 1.05,
            Self::Medium => 1.10,
            Self::Strong => 1.15,
        }
    }

    /// Step and maximum for the ffmpeg `zoompan` expression. `Medium` is the
    /// historical value, so the classic preset still renders exactly as before.
    pub fn ffmpeg(self) -> (&'static str, &'static str) {
        match self {
            Self::Subtle => ("0.00008", "1.05"),
            Self::Medium => ("0.00015", "1.08"),
            Self::Strong => ("0.00025", "1.15"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waveform {
    Line,
    Mirror,
}

impl Waveform {
    pub fn name(self) -> &'static str {
        match self {
            Self::Line => "line",
            Self::Mirror => "mirror",
        }
    }

    /// `showwaves` mode used by ffmpeg.
    pub fn mode(self) -> &'static str {
        match self {
            Self::Line => "cline",
            Self::Mirror => "p2p",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub name: &'static str,
    pub particles: &'static str,
    pub zoom: Zoom,
    pub waveform: Waveform,
}

pub const CLASSIC: Preset = Preset {
    name: "classic",
    particles: "both",
    zoom: Zoom::Medium,
    waveform: Waveform::Line,
};

pub const CALM: Preset = Preset {
    name: "calm",
    particles: "bokeh",
    zoom: Zoom::Subtle,
    waveform: Waveform::Line,
};

pub const DRIVING: Preset = Preset {
    name: "driving",
    particles: "sparks",
    zoom: Zoom::Strong,
    waveform: Waveform::Mirror,
};

pub const CINEMATIC: Preset = Preset {
    name: "cinematic",
    particles: "both",
    zoom: Zoom::Strong,
    waveform: Waveform::Line,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chosen {
    pub preset: Preset,
    pub reason: String,
}

struct Rule {
    preset: Preset,
    keywords: &'static [&'static str],
}

/// Order is also the tie-break order: driving, calm, cinematic.
const RULES: [Rule; 3] = [
    Rule {
        preset: DRIVING,
        keywords: &[
            "action",
            "adrenaline",
            "battle",
            "boss",
            "chase",
            "dance",
            "drum",
            "epic",
            "festival",
            "fight",
            "fury",
            "metal",
            "party",
            "power",
            "race",
            "speed",
            "sport",
            "storm",
        ],
    },
    Rule {
        preset: CALM,
        keywords: &[
            "ambient", "calm", "chill", "cozy", "dream", "gentle", "lullaby", "mellow", "pastoral",
            "peace", "quiet", "rain", "relax", "serene", "sleep", "slow", "soft", "tranquil",
            "village",
        ],
    },
    Rule {
        preset: CINEMATIC,
        keywords: &[
            "cinematic",
            "cosmic",
            "finale",
            "forest",
            "haunted",
            "journey",
            "mystery",
            "ocean",
            "orchestra",
            "space",
            "sky",
            "story",
            "temple",
        ],
    },
];

/// Resolves the preset from the vibe. Explicit configuration wins over a
/// stored preset, which wins over the keyword table. `stored` is the preset
/// recorded by a previous render, so a re-render keeps the same look when the
/// table changes.
pub fn choose(
    vibe: &str,
    setting: &str,
    particles_override: &str,
    stored: Option<&str>,
) -> Result<Chosen> {
    let setting = setting.trim().to_ascii_lowercase();
    let explicit = match setting.as_str() {
        "" | "auto" => None,
        other => Some(preset_named(other)?),
    };
    let stored =
        stored.and_then(|name| preset_named(name.trim().to_ascii_lowercase().as_str()).ok());
    let (base, reason) = match (explicit, stored) {
        (Some(preset), _) => (preset, format!("ASSEMBLY_PRESET={}", preset.name)),
        (None, Some(preset)) => (preset, format!("reusing stored preset {}", preset.name)),
        (None, None) => from_vibe(vibe),
    };
    let override_value = particles_override.trim();
    let particles = if override_value.is_empty() {
        base.particles
    } else {
        particles(override_value)?
    };
    let reason = if override_value.is_empty() {
        reason
    } else {
        format!("VIDEO_PARTICLES={particles} override; {reason}")
    };
    Ok(Chosen {
        preset: Preset { particles, ..base },
        reason,
    })
}

fn from_vibe(vibe: &str) -> (Preset, String) {
    let haystack = vibe.to_ascii_lowercase();
    let mut best: Option<(Preset, Vec<&'static str>)> = None;
    for rule in RULES {
        let matched: Vec<&'static str> = rule
            .keywords
            .iter()
            .copied()
            .filter(|keyword| haystack.contains(keyword))
            .collect();
        if matched.is_empty() {
            continue;
        }
        if best
            .as_ref()
            .is_none_or(|(_, current)| matched.len() > current.len())
        {
            best = Some((rule.preset, matched));
        }
    }
    match best {
        Some((preset, matched)) => {
            let reason = format!("matched {} keywords: {}", preset.name, matched.join(", "));
            (preset, reason)
        }
        None => (
            CLASSIC,
            "no preset keywords matched; classic look".to_string(),
        ),
    }
}

fn preset_named(name: &str) -> Result<Preset> {
    match name {
        "classic" => Ok(CLASSIC),
        "calm" => Ok(CALM),
        "driving" => Ok(DRIVING),
        "cinematic" => Ok(CINEMATIC),
        other => {
            bail!("ASSEMBLY_PRESET must be auto, classic, calm, driving or cinematic, got {other}")
        }
    }
}

pub fn particles(value: &str) -> Result<&'static str> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "both" => Ok("both"),
        "bokeh" => Ok("bokeh"),
        "sparks" => Ok("sparks"),
        other => bail!("VIDEO_PARTICLES must be both, bokeh or sparks, got {other}"),
    }
}

#[cfg(test)]
#[path = "tests/assembly.rs"]
mod tests;
