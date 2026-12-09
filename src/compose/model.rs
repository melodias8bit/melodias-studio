//! Typed symbolic composition for Track B of RFC 0004 (phase 2).
//!
//! The agents write this JSON, a validator checks music theory in code, and a
//! CPU synth renders it. Ticks are exact integers (`TICKS_PER_BEAT` per beat)
//! so the same file always renders the same bytes: no floats in the schema,
//! no floats in the synth clock.

use serde::{Deserialize, Serialize};

/// Pulses per beat for every tick math in this module. MIDI files use the
/// same division, so the writer maps ticks one to one.
pub const TICKS_PER_BEAT: u64 = 480;

/// A composition shorter than this has no room for a motif plus a varied
/// restatement; longer than the max it stops being a loop.
pub const MIN_BARS: u32 = 4;
pub const MAX_BARS: u32 = 64;
/// Intro, A, B, break, climax and outro fit; more sections stop being a loop.
pub const MAX_SECTIONS: usize = 8;

/// Chiptune-friendly tessitura. The lead stays in the mids where a square
/// wave reads as melody, the bass below it where a triangle fills without
/// masking. The validator enforces both plus no voice crossing.
pub const LEAD_LO: u8 = 55;
pub const LEAD_HI: u8 = 88;
pub const BASS_LO: u8 = 28;
pub const BASS_HI: u8 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChordQuality {
    Major,
    Minor,
    Diminished,
    Augmented,
    Major7,
    Minor7,
    Dominant7,
    HalfDiminished,
}

impl ChordQuality {
    /// Semitone offsets from the root that must sound for the quality.
    pub fn pitch_classes(self) -> &'static [u8] {
        match self {
            ChordQuality::Major => &[0, 4, 7],
            ChordQuality::Minor => &[0, 3, 7],
            ChordQuality::Diminished => &[0, 3, 6],
            ChordQuality::Augmented => &[0, 4, 8],
            ChordQuality::Major7 => &[0, 4, 7, 11],
            ChordQuality::Minor7 => &[0, 3, 7, 10],
            ChordQuality::Dominant7 => &[0, 4, 7, 10],
            ChordQuality::HalfDiminished => &[0, 3, 6, 10],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cadence {
    Authentic,
    Plagal,
    Half,
    Deceptive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Texture {
    Sparse,
    Normal,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Track {
    Lead,
    Bass,
    Drums,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DrumVoice {
    Kick,
    Snare,
    HatClosed,
    HatOpen,
    Crash,
}

impl DrumVoice {
    /// General MIDI percussion note for the drum track (channel 9).
    pub fn gm_note(self) -> u8 {
        match self {
            DrumVoice::Kick => 36,
            DrumVoice::Snare => 38,
            DrumVoice::HatClosed => 42,
            DrumVoice::HatOpen => 46,
            DrumVoice::Crash => 49,
        }
    }
}

/// Parsed key: tonic pitch class plus mode. `parse_key` accepts `C`, `Am`,
/// `F#m` and `Bb`; anything else is `None` and the validator reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub tonic: u8,
    pub minor: bool,
}

pub fn parse_key(text: &str) -> Option<Key> {
    let text = text.trim();
    let (root, minor) = text
        .strip_suffix('m')
        .map(|stem| (stem, true))
        .unwrap_or((text, false));
    let root = root.trim();
    let (letter, accidental) = match root.as_bytes() {
        [letter, rest @ ..] => (*letter, rest),
        [] => return None,
    };
    let base = match letter.to_ascii_uppercase() {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => return None,
    };
    let shift = match accidental {
        b"#" => 1,
        b"b" => 11,
        [] => 0,
        _ => return None,
    };
    Some(Key {
        tonic: (base + shift) % 12,
        minor,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meter {
    pub beats: u8,
    pub beat_unit: u8,
}

impl Meter {
    /// Ticks in one bar. Only duple-power units divide evenly; anything else
    /// is a structural error so triplets never smuggle floats into the grid.
    pub fn ticks_per_bar(self) -> Option<u64> {
        if self.beats == 0 || !matches!(self.beat_unit, 2 | 4 | 8 | 16) {
            return None;
        }
        Some(u64::from(self.beats) * TICKS_PER_BEAT * 4 / u64::from(self.beat_unit))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub name: String,
    pub start_bar: u32,
    pub bar_count: u32,
    pub energy: u8,
    pub texture: Texture,
    pub cadence: Option<Cadence>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chord {
    pub tick: u64,
    pub root: u8,
    pub quality: ChordQuality,
    pub inversion: u8,
    pub duration_ticks: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub tick: u64,
    pub midi: u8,
    pub duration_ticks: u64,
    pub velocity: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrumHit {
    pub tick: u64,
    pub voice: DrumVoice,
    pub velocity: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionVoices {
    pub section: String,
    pub voices: Vec<Track>,
}

/// What the harmony call writes (RFC 0004 realization mode): taste without
/// arithmetic. Sections, one chord root per bar, and which voices each
/// section carries. The builder expands it deterministically; the motif
/// arrives in a second call once this harmony validates, so the two
/// constraint sets never fight in one reply.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarmonyChord {
    pub bar: u32,
    pub root: u8,
    pub quality: ChordQuality,
}

/// Motif statement: absolute start pitch plus the interval walk. Every note
/// is a quarter note; the builder derives all onsets. The motif is decided
/// in its own structured call, after the harmony validates, with the
/// sounding chord tones spelled out per bar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Motif {
    pub start_midi: u8,
    pub intervals: Vec<i16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Harmony {
    pub title: String,
    pub key: String,
    pub tempo_bpm: u32,
    pub meter: Meter,
    pub total_bars: u32,
    pub sections: Vec<Section>,
    pub progression: Vec<HarmonyChord>,
    pub arrangement: Vec<SectionVoices>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Composition {
    pub title: String,
    pub key: String,
    pub tempo_bpm: u32,
    pub meter: Meter,
    pub total_bars: u32,
    pub sections: Vec<Section>,
    pub chords: Vec<Chord>,
    pub lead: Vec<Note>,
    pub bass: Vec<Note>,
    pub drums: Vec<DrumHit>,
    pub arrangement: Vec<SectionVoices>,
}

impl Composition {
    pub fn total_ticks(&self) -> Option<u64> {
        self.meter
            .ticks_per_bar()
            .map(|per_bar| per_bar * u64::from(self.total_bars))
    }

    pub fn bar_of(&self, tick: u64) -> Option<u32> {
        self.meter
            .ticks_per_bar()
            .filter(|per_bar| *per_bar > 0)
            .map(|per_bar| (tick / per_bar) as u32)
    }

    /// Last chord sounding at `tick`, if any.
    pub fn chord_at(&self, tick: u64) -> Option<&Chord> {
        self.chords
            .iter()
            .filter(|chord| chord.tick <= tick && tick < chord.tick + chord.duration_ticks)
            .max_by_key(|chord| chord.tick)
    }

    /// MIDI pitch of the newest sounding note of a voice at `tick`, if any.
    pub fn sounding(&self, track: Track, tick: u64) -> Option<u8> {
        let notes = match track {
            Track::Lead => &self.lead,
            Track::Bass => &self.bass,
            Track::Drums => return None,
        };
        notes
            .iter()
            .filter(|note| note.tick <= tick && tick < note.tick + note.duration_ticks)
            .max_by_key(|note| note.tick)
            .map(|note| note.midi)
    }

    /// Structural integrity: counts, ranges, contiguity and ordering. Theory
    /// (chord tones, cadences, parallels) lives in `validate.rs`; this only
    /// rejects files the renderer cannot trust.
    pub fn check(&self) -> Vec<String> {
        let mut issues = Vec::new();
        if self.title.trim().is_empty() {
            issues.push("title is empty".to_string());
        }
        if parse_key(&self.key).is_none() {
            issues.push(format!(
                "key {:?} does not parse (like \"Am\" or \"F#\")",
                self.key
            ));
        }
        if !(20..=220).contains(&self.tempo_bpm) {
            issues.push(format!("tempo {} BPM is outside 20-220", self.tempo_bpm));
        }
        let Some(per_bar) = self.meter.ticks_per_bar() else {
            issues.push(format!(
                "meter {}/{} has no even tick grid",
                self.meter.beats, self.meter.beat_unit
            ));
            return issues;
        };
        if !(MIN_BARS..=MAX_BARS).contains(&self.total_bars) {
            issues.push(format!(
                "total_bars {} is outside {MIN_BARS}-{MAX_BARS}",
                self.total_bars
            ));
        }
        if self.sections.is_empty() || self.sections.len() > MAX_SECTIONS {
            issues.push(format!(
                "section count {} is outside 1-{MAX_SECTIONS}",
                self.sections.len()
            ));
        }
        let total = per_bar * u64::from(self.total_bars);
        let mut cursor = 0u32;
        let mut names = std::collections::HashSet::new();
        for section in &self.sections {
            if section.name.trim().is_empty() || !names.insert(section.name.clone()) {
                issues.push(format!(
                    "section {:?} has an empty or duplicate name",
                    section.name
                ));
            }
            if section.start_bar != cursor {
                issues.push(format!(
                    "section {:?} starts at bar {}, expected {cursor}",
                    section.name, section.start_bar
                ));
            }
            if section.bar_count == 0 {
                issues.push(format!("section {:?} has zero bars", section.name));
            }
            if section.energy > 100 {
                issues.push(format!(
                    "section {:?} energy {} is above 100",
                    section.name, section.energy
                ));
            }
            cursor += section.bar_count;
        }
        if cursor != self.total_bars {
            issues.push(format!(
                "sections cover {cursor} bars, total_bars is {}",
                self.total_bars
            ));
        }
        for (index, chord) in self.chords.iter().enumerate() {
            if chord.root > 11 {
                issues.push(format!(
                    "chord {index} root {} is not a pitch class",
                    chord.root
                ));
            }
            if chord.inversion > 3 {
                issues.push(format!(
                    "chord {index} inversion {} is above 3",
                    chord.inversion
                ));
            }
            if chord.duration_ticks == 0 || chord.tick + chord.duration_ticks > total {
                issues.push(format!("chord {index} has an empty or overflowing span"));
            }
        }
        for (voice, notes) in [("lead", &self.lead), ("bass", &self.bass)] {
            let mut last_tick = 0u64;
            for (index, note) in notes.iter().enumerate() {
                if note.midi > 127 {
                    issues.push(format!(
                        "{voice} note {index} midi {} is above 127",
                        note.midi
                    ));
                }
                if !(1..=127).contains(&note.velocity) {
                    issues.push(format!(
                        "{voice} note {index} velocity {} is outside 1-127",
                        note.velocity
                    ));
                }
                if note.duration_ticks == 0 || note.tick + note.duration_ticks > total {
                    issues.push(format!(
                        "{voice} note {index} has an empty or overflowing span"
                    ));
                }
                if note.tick < last_tick {
                    issues.push(format!("{voice} notes are not in tick order at {index}"));
                }
                last_tick = note.tick;
            }
        }
        let mut last_hit = 0u64;
        for (index, hit) in self.drums.iter().enumerate() {
            if hit.tick >= total {
                issues.push(format!("drum hit {index} is past the last bar"));
            }
            if !(1..=127).contains(&hit.velocity) {
                issues.push(format!(
                    "drum hit {index} velocity {} is outside 1-127",
                    hit.velocity
                ));
            }
            if hit.tick < last_hit {
                issues.push(format!("drum hits are not in tick order at {index}"));
            }
            last_hit = hit.tick;
        }
        for entry in &self.arrangement {
            if !names.contains(&entry.section) {
                issues.push(format!(
                    "arrangement entry {:?} names no section",
                    entry.section
                ));
            }
            if entry.voices.is_empty() {
                issues.push(format!(
                    "arrangement entry {:?} has no voices",
                    entry.section
                ));
            }
        }
        issues
    }
}
