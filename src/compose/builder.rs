//! Builders for Track B (RFC 0004, phase 2): a deterministic template from the
//! vibe (no LLM, fail-open like the keyword template) and the agent-to-JSON
//! path that turns Track A plans into a validated `Composition` with at most
//! two repairs.

use sha2::{Digest, Sha256};

use super::model::{
    Cadence, Chord, ChordQuality, Composition, DrumHit, DrumVoice, Meter, Note, Section,
    SectionVoices, TICKS_PER_BEAT, Texture, Track,
};
use super::validate::{Report, TheoryFinding, validate};

/// Template loops need at least two bars per section to close a cadence;
/// longer loops stay loops up to this cap.
pub const MIN_TEMPLATE_BARS: u32 = 8;
pub const MAX_TEMPLATE_BARS: u32 = 32;

/// Deterministic PRNG: xorshift64 seeded from the prompt hash. Same prompt,
/// same piece; nearby prompts diverge. No RNG crate, no wall clock.
struct Rng(u64);

impl Rng {
    fn from_seed(text: &str) -> Self {
        let hash = Sha256::digest(text.as_bytes());
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&hash[..8]);
        Self(u64::from_le_bytes(bytes).max(1))
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

fn is_calm(prompt: &str) -> bool {
    let haystack = prompt.to_ascii_lowercase();
    crate::prompts::calm_words()
        .iter()
        .any(|word| haystack.contains(word))
}

/// Deterministic loop from the vibe: calm prompts get a minor 3/4 waltz,
/// anything else a driving minor 4/4. Key, tempo jitter, motif contour and
/// arpeggio patterns all derive from the prompt hash. The output always
/// passes [`validate`]; the template test suite pins that contract.
pub fn template_for(prompt: &str, bars: u32) -> Composition {
    let bars = bars.clamp(MIN_TEMPLATE_BARS, MAX_TEMPLATE_BARS);
    let mut rng = Rng::from_seed(prompt);
    let calm = is_calm(prompt);
    let (key_name, tonic, meter, tempo) = if calm {
        let tonic = [9, 2, 4][rng.below(3) as usize];
        let name = match tonic {
            9 => "Am",
            2 => "Dm",
            _ => "Em",
        };
        (
            name,
            tonic,
            Meter {
                beats: 3,
                beat_unit: 4,
            },
            84 + rng.below(9) as u32,
        )
    } else {
        let tonic = [4, 9, 2][rng.below(3) as usize];
        let name = match tonic {
            4 => "Em",
            9 => "Am",
            _ => "Dm",
        };
        (
            name,
            tonic,
            Meter {
                beats: 4,
                beat_unit: 4,
            },
            132 + rng.below(17) as u32,
        )
    };
    let per_bar = meter.ticks_per_bar().unwrap_or(1920);
    let quarter = TICKS_PER_BEAT;
    let eighth = TICKS_PER_BEAT / 2;

    // Section layout: every section gets at least two bars so its closing
    // cadence has two chords to judge, and any section hosting a restatement
    // gets at least four so the restated cell never overlaps the cadence.
    let names: Vec<(&str, Cadence, u8, Texture, Vec<Track>)> = if bars >= 14 {
        vec![
            (
                "intro",
                Cadence::Half,
                20,
                Texture::Sparse,
                vec![Track::Lead],
            ),
            (
                "A",
                Cadence::Half,
                50,
                Texture::Normal,
                vec![Track::Lead, Track::Bass, Track::Drums],
            ),
            (
                "B",
                Cadence::Deceptive,
                60,
                Texture::Normal,
                vec![Track::Lead, Track::Bass, Track::Drums],
            ),
            (
                "break",
                Cadence::Half,
                15,
                Texture::Sparse,
                vec![Track::Lead],
            ),
            (
                "climax",
                Cadence::Authentic,
                90,
                Texture::Full,
                vec![Track::Lead, Track::Bass, Track::Drums],
            ),
            (
                "outro",
                Cadence::Authentic,
                30,
                Texture::Sparse,
                vec![Track::Lead, Track::Bass],
            ),
        ]
    } else if bars >= 12 {
        vec![
            (
                "intro",
                Cadence::Half,
                20,
                Texture::Sparse,
                vec![Track::Lead],
            ),
            (
                "A",
                Cadence::Half,
                55,
                Texture::Normal,
                vec![Track::Lead, Track::Bass, Track::Drums],
            ),
            (
                "B",
                Cadence::Deceptive,
                65,
                Texture::Full,
                vec![Track::Lead, Track::Bass, Track::Drums],
            ),
            (
                "climax",
                Cadence::Authentic,
                90,
                Texture::Full,
                vec![Track::Lead, Track::Bass, Track::Drums],
            ),
            (
                "outro",
                Cadence::Authentic,
                30,
                Texture::Sparse,
                vec![Track::Lead, Track::Bass],
            ),
        ]
    } else {
        vec![
            (
                "intro",
                Cadence::Half,
                20,
                Texture::Sparse,
                vec![Track::Lead],
            ),
            (
                "A",
                Cadence::Half,
                55,
                Texture::Normal,
                vec![Track::Lead, Track::Bass, Track::Drums],
            ),
            (
                "B",
                Cadence::Deceptive,
                65,
                Texture::Full,
                vec![Track::Lead, Track::Bass, Track::Drums],
            ),
            (
                "outro",
                Cadence::Authentic,
                30,
                Texture::Sparse,
                vec![Track::Lead, Track::Bass],
            ),
        ]
    };
    let rest = bars - 2 * names.len() as u32;
    let shares: Vec<u32> = match names.len() {
        6 => {
            // Climax always takes four bars to host the varied restatement;
            // the rest splits between A and B.
            let remaining = rest - 2;
            let a = remaining / 2;
            vec![0, a, remaining - a, 0, 2, 0]
        }
        5 => vec![0, rest.saturating_sub(2), 0, 2, 0],
        _ => {
            let a = rest.div_ceil(2);
            vec![0, a, rest - a, 0]
        }
    };
    let mut sections = Vec::new();
    let mut cursor = 0u32;
    for (index, (name, cadence, energy, texture, _)) in names.iter().enumerate() {
        let count = 2 + shares[index];
        sections.push(Section {
            name: name.to_string(),
            start_bar: cursor,
            bar_count: count,
            energy: *energy,
            texture: *texture,
            cadence: Some(*cadence),
        });
        cursor += count;
    }

    // Chord loops per section role: two-bar cells the melody is built from,
    // then the closing pair is forced to the declared cadence.
    let minor = true;
    let seven = (tonic + 7) % 12;
    let loop_a = [
        (tonic, ChordQuality::Minor),
        ((tonic + 5) % 12, ChordQuality::Minor),
    ];
    let loop_b = [
        ((tonic + 8) % 12, ChordQuality::Major),
        ((tonic + 5) % 12, ChordQuality::Minor),
    ];
    let mut chords: Vec<Chord> = Vec::new();
    let push_bar = |chords: &mut Vec<Chord>, bar: u32, root: u8, quality: ChordQuality| {
        chords.push(Chord {
            tick: bar as u64 * per_bar,
            root,
            quality,
            inversion: 0,
            duration_ticks: per_bar,
        });
    };
    for section in sections.iter() {
        let cell = if section.name == "B" || section.name == "climax" {
            &loop_b
        } else {
            &loop_a
        };
        for offset in 0..section.bar_count {
            let (root, quality) = cell[offset as usize % cell.len()];
            push_bar(&mut chords, section.start_bar + offset, root, quality);
        }
    }

    // Motif cell restatement: sections of four bars or more move section A's
    // first two bars up a fifth (+7 semitones: i->v, iv->i, all diatonic)
    // with their chords, so every restated note stays a chord tone by
    // construction. Runs after the cadence forcing below, on the first bars,
    // so the restated cell always matches the final harmony.
    let motif_start = sections
        .iter()
        .find(|section| section.name == "A")
        .map(|section| section.start_bar)
        .unwrap_or(0);
    let shift = 7u8;

    // Closing pairs per section cadence.
    let set = |chords: &mut Vec<Chord>, tick: u64, root: u8, quality: ChordQuality| {
        if let Some(chord) = chords.iter_mut().find(|chord| chord.tick == tick) {
            chord.root = root;
            chord.quality = quality;
        }
    };
    for section in &sections {
        let end = section.start_bar + section.bar_count;
        let last = (end - 1) as u64 * per_bar;
        let penult = end.saturating_sub(2).max(section.start_bar) as u64 * per_bar;
        match section.cadence {
            Some(Cadence::Half) => set(&mut chords, last, seven, ChordQuality::Dominant7),
            Some(Cadence::Authentic) => {
                set(&mut chords, penult, seven, ChordQuality::Dominant7);
                set(&mut chords, last, tonic, ChordQuality::Minor);
            }
            Some(Cadence::Plagal) => {
                set(&mut chords, penult, (tonic + 5) % 12, ChordQuality::Minor);
                set(&mut chords, last, tonic, ChordQuality::Minor);
            }
            Some(Cadence::Deceptive) => {
                set(&mut chords, penult, seven, ChordQuality::Dominant7);
                if minor {
                    set(&mut chords, last, (tonic + 8) % 12, ChordQuality::Major);
                } else {
                    set(&mut chords, last, (tonic + 9) % 12, ChordQuality::Minor);
                }
            }
            None => {}
        }
    }

    for name in ["B", "climax"] {
        let Some(target) = sections.iter().find(|section| section.name == name) else {
            continue;
        };
        if target.bar_count < 4 {
            continue;
        }
        for index in 0..2u32 {
            let from = (motif_start + index) as u64 * per_bar;
            let to = (target.start_bar + index) as u64 * per_bar;
            let Some(cell) = chords.iter().find(|chord| chord.tick == from).cloned() else {
                continue;
            };
            if let Some(chord) = chords.iter_mut().find(|chord| chord.tick == to) {
                chord.root = (cell.root + shift) % 12;
                chord.quality = cell.quality;
            }
        }
    }

    // Motif: two bars of chord-tone quarters over section A's first cell,
    // then the same walk up a fifth wherever a section restated its chords.
    let motif_chords: Vec<Chord> = chords
        .iter()
        .filter(|chord| {
            chord.tick >= motif_start as u64 * per_bar
                && chord.tick < (motif_start + 2) as u64 * per_bar
        })
        .cloned()
        .collect();
    let motif = write_melody(&mut rng, &motif_chords, per_bar, eighth, 60, 76, false);
    let mut lead = motif.clone();
    for name in ["B", "climax"] {
        let Some(target) = sections.iter().find(|section| section.name == name) else {
            continue;
        };
        if target.bar_count < 4 {
            continue;
        }
        for note in &motif {
            let tick = note.tick + (target.start_bar as i64 - motif_start as i64) as u64 * per_bar;
            if tick < (target.start_bar + 2) as u64 * per_bar {
                lead.push(Note {
                    tick,
                    midi: note.midi + shift,
                    duration_ticks: note.duration_ticks,
                    velocity: note.velocity,
                });
            }
        }
    }
    // Remaining lead: chord-tone arpeggios per bar, seeded per section.
    for section in &sections {
        for offset in 0..section.bar_count {
            let bar = section.start_bar + offset;
            let tick = bar as u64 * per_bar;
            if lead
                .iter()
                .any(|note| note.tick >= tick && note.tick < tick + per_bar)
            {
                continue;
            }
            let Some(chord) = chords.iter().find(|chord| chord.tick == tick).cloned() else {
                continue;
            };
            if !names
                .iter()
                .any(|(name, .., voices)| *name == section.name && voices.contains(&Track::Lead))
            {
                continue;
            }
            lead.extend(write_melody(
                &mut rng,
                std::slice::from_ref(&chord),
                per_bar,
                eighth,
                60,
                83,
                true,
            ));
        }
    }
    lead.sort_by_key(|note| note.tick);

    // Bass: root on the downbeat, chord tones after, low octave so the lead
    // never crosses it.
    let mut bass = Vec::new();
    for section in &sections {
        if !names
            .iter()
            .any(|(name, .., voices)| *name == section.name && voices.contains(&Track::Bass))
        {
            continue;
        }
        for offset in 0..section.bar_count {
            let bar = section.start_bar + offset;
            let tick = bar as u64 * per_bar;
            let Some(chord) = chords.iter().find(|chord| chord.tick == tick) else {
                continue;
            };
            let third = match chord.quality {
                ChordQuality::Major
                | ChordQuality::Major7
                | ChordQuality::Dominant7
                | ChordQuality::Augmented => 4,
                _ => 3,
            };
            let line: Vec<(u64, u8)> = if meter.beats == 3 {
                vec![(0, chord.root), (2 * quarter, (chord.root + third) % 12)]
            } else {
                vec![
                    (0, chord.root),
                    (quarter, (chord.root + third) % 12),
                    (2 * quarter, chord.root),
                    (3 * quarter, (chord.root + third) % 12),
                ]
            };
            for (at, pc) in line {
                bass.push(Note {
                    tick: tick + at,
                    midi: 36 + pc,
                    duration_ticks: quarter,
                    velocity: 100,
                });
            }
        }
    }

    // Drums: downbeat kick with hats, snare backbeats on 4/4, a crash on
    // section starts and a dense fill on the last bar of each full section.
    let mut drums = Vec::new();
    let sixteenth = TICKS_PER_BEAT / 4;
    for section in &sections {
        let full = names
            .iter()
            .any(|(name, .., voices)| *name == section.name && voices.contains(&Track::Drums));
        if !full {
            continue;
        }
        for offset in 0..section.bar_count {
            let bar = section.start_bar + offset;
            let tick = bar as u64 * per_bar;
            let last = offset + 1 == section.bar_count && section.bar_count > 1;
            if offset == 0 {
                drums.push(DrumHit {
                    tick,
                    voice: DrumVoice::Crash,
                    velocity: 100,
                });
            }
            if meter.beats == 3 {
                drums.push(DrumHit {
                    tick,
                    voice: DrumVoice::Kick,
                    velocity: 110,
                });
                drums.push(DrumHit {
                    tick: tick + quarter,
                    voice: DrumVoice::HatClosed,
                    velocity: 80,
                });
                drums.push(DrumHit {
                    tick: tick + 2 * quarter,
                    voice: DrumVoice::HatClosed,
                    velocity: 80,
                });
                if last {
                    for step in 0..6 {
                        drums.push(DrumHit {
                            tick: tick + step * eighth,
                            voice: DrumVoice::Snare,
                            velocity: 100,
                        });
                    }
                }
            } else {
                for beat in 0..4 {
                    drums.push(DrumHit {
                        tick: tick + beat as u64 * quarter,
                        voice: DrumVoice::Kick,
                        velocity: 110,
                    });
                }
                for beat in [1u64, 3] {
                    drums.push(DrumHit {
                        tick: tick + beat * quarter,
                        voice: DrumVoice::Snare,
                        velocity: 105,
                    });
                }
                for step in 0..8 {
                    drums.push(DrumHit {
                        tick: tick + step * eighth,
                        voice: DrumVoice::HatClosed,
                        velocity: 75,
                    });
                }
                if last {
                    for step in 0..16 {
                        drums.push(DrumHit {
                            tick: tick + step * sixteenth,
                            voice: DrumVoice::Snare,
                            velocity: 100,
                        });
                    }
                }
            }
        }
    }
    drums.sort_by_key(|hit| hit.tick);

    let arrangement = names
        .iter()
        .map(|(name, .., voices)| SectionVoices {
            section: name.to_string(),
            voices: voices.clone(),
        })
        .collect();

    Composition {
        title: prompt.trim().to_string(),
        key: key_name.to_string(),
        tempo_bpm: tempo,
        meter,
        total_bars: bars,
        sections,
        chords,
        lead,
        bass,
        drums,
        arrangement,
    }
}

/// Melody from chord tones only: quarter/eighth rhythm from the seed, pitch
/// walking the chord pitch classes in a seeded octave. Chord tones by
/// construction, so the chord-tone rule holds no matter the seed.
fn write_melody(
    rng: &mut Rng,
    chords: &[Chord],
    per_bar: u64,
    eighth: u64,
    lo: u8,
    hi: u8,
    vary: bool,
) -> Vec<Note> {
    let mut notes = Vec::new();
    for chord in chords {
        let pcs: Vec<u8> = chord
            .quality
            .pitch_classes()
            .iter()
            .map(|interval| (chord.root + interval) % 12)
            .collect();
        // Start every bar on the chord third: the bar-start interval against
        // the bass root is never a fifth or an octave, so consecutive bar
        // starts can never form parallels no matter the seed.
        let mut degree = 1 % pcs.len();
        let mut tick = chord.tick;
        let end = chord.tick + chord.duration_ticks.min(per_bar);
        while tick < end {
            let long = !vary || rng.below(3) > 0;
            let duration = if long { eighth * 2 } else { eighth };
            let midi = 60 + pcs[degree % pcs.len()];
            let midi = midi.min(hi).max(lo);
            notes.push(Note {
                tick,
                midi,
                duration_ticks: duration.min(end - tick),
                velocity: 96 + rng.below(25) as u8,
            });
            degree = (degree + 1 + rng.below(3) as usize) % (pcs.len() + 1);
            if degree >= pcs.len() {
                degree = rng.below(pcs.len() as u64) as usize;
            }
            tick += duration;
        }
    }
    notes
}

/// Turns Track A plans into a typed `Composition`: one structured call with
/// the JSON schema, serde parse, validation, and at most two repairs fed
/// back as findings. Needs the GPU session from stage 0; the deterministic
/// [`template_for`] covers the no-GPU path.
pub fn from_agents(
    cfg: &crate::config::Config,
    prompt: &str,
    bars: u32,
    agents: &crate::clients::AgentOutputs,
    merged: &str,
) -> anyhow::Result<Composition> {
    let system = crate::prompts::compose_json(bars);
    let user = format!(
        "Vibe: {prompt}\n\nHarmony plan:\n{}\n\nMelody plan:\n{}\n\nRhythm plan:\n{}\n\nProduction plan:\n{}\n\nMerged arrangement:\n{merged}\n\nReply with ONLY the JSON object.",
        agents.harmony, agents.melody, agents.rhythm, agents.production
    );
    let mut last_error = String::new();
    for _ in 0..3 {
        let attempt = if last_error.is_empty() {
            user.clone()
        } else {
            format!(
                "{user}\n\nThe previous reply failed validation:\n{last_error}\nEmit the full corrected JSON object."
            )
        };
        let reply = crate::clients::chat(cfg, &system, &attempt, 0.5, 2000)?;
        match extract_json(&reply).and_then(|text| {
            serde_json::from_str::<Composition>(&text).map_err(|error| error.to_string())
        }) {
            Ok(comp) => {
                let report = validate(&comp);
                if report.is_clean() {
                    return Ok(comp);
                }
                last_error = report
                    .findings
                    .iter()
                    .map(|finding| {
                        format!("[{} bar {}] {}", finding.code, finding.bar, finding.message)
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            Err(error) => last_error = format!("not valid Composition JSON: {error}"),
        }
    }
    anyhow::bail!("the agents produced no valid composition after two repairs:\n{last_error}")
}

/// Outermost JSON object of a reply, ignoring markdown fences and prose.
fn extract_json(reply: &str) -> Result<String, String> {
    let start = reply.find('{').ok_or("the reply has no JSON object")?;
    let end = reply.rfind('}').ok_or("the reply has no closing brace")?;
    if end <= start {
        return Err("the reply has an empty JSON object".to_string());
    }
    Ok(reply[start..=end].to_string())
}

/// `work/validation.json`: every measured rule with its outcome plus the
/// findings the next repair or human reads.
pub fn report_json(comp: &Composition, report: &Report) -> serde_json::Value {
    serde_json::json!({
        "title": comp.title,
        "bars": comp.total_bars,
        "tempo_bpm": comp.tempo_bpm,
        "meter": format!("{}/{}", comp.meter.beats, comp.meter.beat_unit),
        "rules_passed": report.passed,
        "clean": report.is_clean(),
        "findings": report.findings.iter().map(|finding| serde_json::json!({
            "code": finding.code,
            "bar": finding.bar,
            "rule": finding.rule,
            "message": finding.message,
        })).collect::<Vec<_>>(),
    })
}

pub fn findings_summary(findings: &[TheoryFinding]) -> String {
    findings
        .iter()
        .map(|finding| format!("[{} bar {}] {}", finding.code, finding.bar, finding.message))
        .collect::<Vec<_>>()
        .join("\n")
}
