//! Builders for Track B (RFC 0004, phase 2): a deterministic template from the
//! vibe (no LLM, for the standalone no-GPU path) and the two-call agent path:
//! a taste skeleton (sections, roots, voices) realized deterministically,
//! then a motif call realized onto the settled harmony. The two constraint
//! sets never fight in one reply.

use std::collections::HashSet;

use sha2::{Digest, Sha256};

use super::model::{
    Cadence, Chord, ChordQuality, Composition, DrumHit, DrumVoice, Harmony, Key, LEAD_HI, LEAD_LO,
    MAX_BARS, MAX_SECTIONS, MIN_BARS, Meter, Motif, Note, Section, SectionVoices, TICKS_PER_BEAT,
    Texture, Track, parse_key,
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

/// Deterministic loop from the vibe: the calm words pick a 3/4 waltz,
/// anything else a driving 4/4; the bright words pick a major key, anything
/// else minor. Key, tempo, progression cells, drum pattern and bass rhythm all
/// derive from the prompt hash, so nearby prompts diverge across every axis
/// at once. The output always passes [`validate`]; the template test suite
/// pins that contract.
pub fn template_for(prompt: &str, bars: u32) -> Composition {
    let bars = bars.clamp(MIN_TEMPLATE_BARS, MAX_TEMPLATE_BARS);
    let mut rng = Rng::from_seed(prompt);
    let calm = crate::prompts::is_calm(prompt);
    let minor = !crate::prompts::is_bright(prompt);
    let (key_name, tonic) = if minor {
        match rng.below(3) {
            0 => ("Am", 9),
            1 => ("Dm", 2),
            _ => ("Em", 4),
        }
    } else {
        match rng.below(3) {
            0 => ("C", 0),
            1 => ("G", 7),
            _ => ("F", 5),
        }
    };
    let meter = if calm {
        Meter {
            beats: 3,
            beat_unit: 4,
        }
    } else {
        Meter {
            beats: 4,
            beat_unit: 4,
        }
    };
    let tempo = if calm {
        76 + rng.below(21) as u32
    } else if minor {
        120 + rng.below(41) as u32
    } else {
        116 + rng.below(25) as u32
    };
    let per_bar = meter.ticks_per_bar().unwrap_or(1920);
    let quarter = TICKS_PER_BEAT;
    let eighth = TICKS_PER_BEAT / 2;
    // One character per song: the drum pattern and the bass rhythm come from
    // the same hash as the key, so a vibe owns its groove end to end.
    let drum_four = rng.below(3);
    let drum_three = rng.below(2);
    let bass_drive = rng.below(2);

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
    // then the closing pair is forced to the declared cadence. The cell
    // variant comes from the prompt hash; only the closing bars are judged
    // for diatonic fit, so restated cells may borrow freely.
    type BarCell = [(u8, ChordQuality); 2];
    let variant = rng.below(2);
    let (loop_a, loop_b): (BarCell, BarCell) = if minor {
        if variant == 0 {
            (
                [
                    (tonic, ChordQuality::Minor),
                    ((tonic + 5) % 12, ChordQuality::Minor),
                ],
                [
                    ((tonic + 8) % 12, ChordQuality::Major),
                    ((tonic + 5) % 12, ChordQuality::Minor),
                ],
            )
        } else {
            (
                [
                    (tonic, ChordQuality::Minor),
                    ((tonic + 8) % 12, ChordQuality::Major),
                ],
                [
                    ((tonic + 3) % 12, ChordQuality::Major),
                    ((tonic + 10) % 12, ChordQuality::Major),
                ],
            )
        }
    } else if variant == 0 {
        (
            [
                (tonic, ChordQuality::Major),
                ((tonic + 7) % 12, ChordQuality::Major),
            ],
            [
                ((tonic + 9) % 12, ChordQuality::Minor),
                ((tonic + 5) % 12, ChordQuality::Major),
            ],
        )
    } else {
        (
            [
                (tonic, ChordQuality::Major),
                ((tonic + 9) % 12, ChordQuality::Minor),
            ],
            [
                ((tonic + 5) % 12, ChordQuality::Major),
                ((tonic + 7) % 12, ChordQuality::Major),
            ],
        )
    };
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

    // Closing pairs per section cadence. The authentic close lands on the
    // tonic triad of the mode; the other closes are mode-agnostic.
    let seven = (tonic + 7) % 12;
    let one = if minor {
        ChordQuality::Minor
    } else {
        ChordQuality::Major
    };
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
                set(&mut chords, last, tonic, one);
            }
            Some(Cadence::Plagal) => {
                let four = if minor {
                    ChordQuality::Minor
                } else {
                    ChordQuality::Major
                };
                set(&mut chords, penult, (tonic + 5) % 12, four);
                set(&mut chords, last, tonic, one);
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
            // (tick offset, pitch class, duration): quarters walk, eighths
            // drive on 4/4, halves breathe on 3/4. Every note is a root or a
            // third, so the chord-tone rule holds in any rhythm.
            let line: Vec<(u64, u8, u64)> = if meter.beats == 3 {
                if bass_drive == 0 {
                    vec![
                        (0, chord.root, quarter),
                        (2 * quarter, (chord.root + third) % 12, quarter),
                    ]
                } else {
                    vec![
                        (0, chord.root, 2 * quarter),
                        (2 * quarter, (chord.root + third) % 12, quarter),
                    ]
                }
            } else if bass_drive == 0 {
                vec![
                    (0, chord.root, quarter),
                    (quarter, (chord.root + third) % 12, quarter),
                    (2 * quarter, chord.root, quarter),
                    (3 * quarter, (chord.root + third) % 12, quarter),
                ]
            } else {
                (0..8)
                    .map(|step| (step * eighth, chord.root, eighth))
                    .collect()
            };
            for (at, pc, duration) in line {
                bass.push(Note {
                    tick: tick + at,
                    midi: 36 + pc,
                    duration_ticks: duration,
                    velocity: 100,
                });
            }
        }
    }

    // Drums: one groove per song from the prompt hash (four-floor,
    // halftime or drive on 4/4; waltz or lofi on 3/4), a crash on section
    // starts and a unified fill on the last bar of each full section. Every
    // hit sits on the sixteenth grid and the fill only lands on last bars.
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
            if last {
                for beat in 0..u64::from(meter.beats) {
                    drums.push(DrumHit {
                        tick: tick + beat * quarter,
                        voice: DrumVoice::Kick,
                        velocity: 110,
                    });
                }
                let steps = if meter.beats == 3 { 6 } else { 16 };
                let unit = if meter.beats == 3 { eighth } else { sixteenth };
                for step in 0..steps {
                    drums.push(DrumHit {
                        tick: tick + step * unit,
                        voice: DrumVoice::Snare,
                        velocity: 100,
                    });
                }
                for step in 0..steps {
                    drums.push(DrumHit {
                        tick: tick + step * unit,
                        voice: DrumVoice::HatClosed,
                        velocity: 75,
                    });
                }
                continue;
            }
            if meter.beats == 3 {
                if drum_three == 0 {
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
                } else {
                    drums.push(DrumHit {
                        tick,
                        voice: DrumVoice::Kick,
                        velocity: 110,
                    });
                    drums.push(DrumHit {
                        tick: tick + quarter,
                        voice: DrumVoice::Snare,
                        velocity: 100,
                    });
                    for step in 0..6 {
                        drums.push(DrumHit {
                            tick: tick + step * eighth,
                            voice: DrumVoice::HatClosed,
                            velocity: 75,
                        });
                    }
                }
            } else if drum_four == 0 {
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
            } else if drum_four == 1 {
                drums.push(DrumHit {
                    tick,
                    voice: DrumVoice::Kick,
                    velocity: 110,
                });
                drums.push(DrumHit {
                    tick: tick + 2 * quarter,
                    voice: DrumVoice::Snare,
                    velocity: 105,
                });
                for step in 0..8 {
                    drums.push(DrumHit {
                        tick: tick + step * eighth,
                        voice: DrumVoice::HatClosed,
                        velocity: 75,
                    });
                }
            } else {
                for beat in 0..4 {
                    drums.push(DrumHit {
                        tick: tick + beat as u64 * quarter,
                        voice: DrumVoice::Kick,
                        velocity: 110,
                    });
                }
                drums.push(DrumHit {
                    tick: tick + 3 * quarter + eighth,
                    voice: DrumVoice::Kick,
                    velocity: 105,
                });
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

/// Turns Track A plans into a validated `Composition`: a structured harmony
/// call, deterministic realization, then a structured motif call for the
/// settled harmony, with per-call repair budgets (see `MAX_HARMONY_REPAIRS`
/// and `MAX_MOTIF_REPAIRS`) fed back as findings. Needs the GPU session from
/// stage 0; the deterministic [`template_for`] covers the no-GPU path.
/// Reply budget for the two structured calls. A harmony skeleton runs about
/// 2 KB of compact JSON and a motif about a dozen tokens; the cap stays far
/// above dense-token variance so a valid reply never truncates. Keep
/// `LLM_ARGS=-c` in `deploy/env.sh` above prompt plus worst-case reply.
pub(crate) const COMPOSE_MAX_TOKENS: u32 = 4096;

/// Chord tones of a chord as pitch classes.
fn chord_pcs(root: u8, quality: ChordQuality) -> Vec<u8> {
    quality
        .pitch_classes()
        .iter()
        .map(|interval| (root + interval) % 12)
        .collect()
}

/// Last chord sounding at `tick`, if any. Mirrors
/// [`Composition::chord_at`] over a chord slice while the voices are still
/// being built.
fn sounding_at(chords: &[Chord], tick: u64) -> Option<&Chord> {
    chords
        .iter()
        .filter(|chord| chord.tick <= tick && tick < chord.tick + chord.duration_ticks)
        .max_by_key(|chord| chord.tick)
}

/// Transpose a motif onto chord tones without touching its intervals: every
/// shift whose pitches all fit the sounding chords and the lead band, in
/// transposition order. `forbid_identity` forces a varied restatement (new
/// start pitch).
/// Rhythm is always quarters, derived in code: the model kept miscounting
/// rhythm values. `prev`/`bass_now` steer transpositions away from parallels
/// into the downbeat; when every fit parallels, the first fit wins and the
/// parallels pass fails loudly downstream.
/// When no transposition fits exactly, the closest shifts are retried with
/// their clashing notes nudged to the nearest chord tone (at most
/// `MAX_SNAP` semitones each, passing-tone scale): near misses still fit
/// instead of burning another LLM round. Exact fits outrank snapped ones,
/// and snaps keep transposition order, so taste changes are minimal.
/// On failure returns the closest shift tried with every clashing note and
/// its allowed chord tones, so the repair loop can tell the model exactly
/// what to change instead of guessing.
/// Filler downbeat pitch for a bar: chord tones cycled by bar index, in the
/// 60-71 octave so the bass (36-47) never crosses it. Shared by placement and
/// by the transposition search, so predictions match the rendered notes.
fn filler_pitch(chord: &Chord, bar: u32, beat: u64) -> u8 {
    let mut pcs = chord_pcs(chord.root, chord.quality);
    pcs.sort_unstable();
    60 + pcs[((bar as usize) + beat as usize) % pcs.len()]
}

/// True when moving from (prev_lead, prev_bass) to (next_lead, next_bass)
/// is a forbidden parallel fifth or octave: same direction, same interval
/// class, both voices moved. Mirrors the validator's rule so the builder
/// steers transpositions away from parallels before they need repair.
fn is_parallel(prev_lead: u8, prev_bass: u8, next_lead: u8, next_bass: u8) -> bool {
    if prev_lead == next_lead || prev_bass == next_bass {
        return false;
    }
    let before = (prev_lead.max(prev_bass) - prev_lead.min(prev_bass)) % 12;
    let after = (next_lead.max(next_bass) - next_lead.min(next_bass)) % 12;
    (before == 0 || before == 7)
        && before == after
        && (next_lead > prev_lead) == (next_bass > prev_bass)
}

/// Transpositions tried for every motif placement, in preference order:
/// identity and octaves first, then fifths, fourths, the tritone, and the
/// remaining steps. Covers all twelve pitch classes.
const SHIFTS: [i16; 17] = [0, 12, -12, 7, -7, 5, -5, 6, -6, 4, -4, 3, -3, 2, -2, 1, -1];

/// Snap scale for near-miss motifs: a clashing note moves at most two
/// semitones to its nearest chord tone. Mirrors the validator's passing-tone
/// step (`validate.rs`), so a snapped note is always theory the validator
/// already accepts. Anything farther out keeps failing loudly for the repair
/// loop instead of silently rewriting the motif.
const MAX_SNAP: i16 = 2;

/// Nearest lead-band pitch that is a chord tone of `chord`: smallest
/// semitone move from `pitch`, ties up. Every chord has tones inside the
/// 55-88 band, so this always resolves when a chord sounds at the tick.
fn snap_to_chord(pitch: i16, chord: &Chord) -> u8 {
    let pcs = chord_pcs(chord.root, chord.quality);
    let mut best_midi = LEAD_LO;
    let mut best_dist = i16::MAX;
    for midi in LEAD_LO..=LEAD_HI {
        if pcs.contains(&(midi % 12)) {
            let dist = (midi as i16 - pitch).abs();
            if dist < best_dist || (dist == best_dist && midi > best_midi) {
                best_dist = dist;
                best_midi = midi;
            }
        }
    }
    best_midi
}

/// Transpositions that would parallel into the downbeat are skipped in favor
/// of clean ones; when every fit parallels, the first fit wins and the
/// parallels pass fails loudly downstream. `prev` is the sounding
/// (lead, bass) at the previous bar start, if any. `bass_next` is the bass
/// pitch at the window's second bar start, or `None` when the section carries
/// no bass: parallels are checked at both bar starts inside the two-bar
/// window, since a motif note can never be rotated like filler.
/// `allow_snap` opens the near-miss pass for the statement; the restatement
/// stays exact-only so it repeats the realized statement walk.
/// Placement request for one two-bar motif window: the motif, the window
/// start, the sounding chords, and the parallel/snap policy. One struct
/// because the fitter needs nine inputs; functions with more than a few
/// parameters take a single named-params object.
struct FitWindow<'a> {
    motif: &'a Motif,
    at_tick: u64,
    chords: &'a [Chord],
    velocity: u8,
    forbid_identity: bool,
    prev: Option<(u8, u8)>,
    bass_now: u8,
    bass_next: Option<u8>,
    allow_snap: bool,
}

/// Every placement of the motif in one window that passes, in preference
/// order: exact transpositions first (transposition order), then snapped
/// near misses (fewest clashes, then transposition order). The caller picks
/// the first placement whose walk also fits the other window, so statement
/// and restatement always state one motif. Empty means the failure string.
fn fit_candidates(window: &FitWindow<'_>) -> Result<Vec<Vec<Note>>, String> {
    let FitWindow {
        motif,
        at_tick,
        chords,
        velocity,
        forbid_identity,
        prev,
        bass_now,
        bass_next,
        allow_snap,
    } = *window;
    let rhythm = vec![TICKS_PER_BEAT; motif.intervals.len() + 1];
    let mut onsets = vec![at_tick];
    for duration in rhythm.iter().take(rhythm.len().saturating_sub(1)) {
        onsets.push(onsets.last().unwrap_or(&at_tick) + duration);
    }
    // Second window bar, for interior parallel messages: chords run one per
    // bar from bar zero, so the chord sounding at the window start names it.
    let second_bar = chords
        .iter()
        .position(|chord| chord.tick == at_tick)
        .map(|index| index as u32 + 1);
    let mut best: Option<(i16, usize, Vec<String>)> = None;
    let mut fits: Vec<Vec<Note>> = Vec::new();
    // Every transposition tried, for the snap pass: fewest clashes first,
    // ties in transposition order.
    let mut tried: Vec<(usize, Vec<i16>)> = Vec::new();
    for shift in SHIFTS {
        if forbid_identity && shift == 0 {
            continue;
        }
        let mut pitches = Vec::with_capacity(onsets.len());
        let mut midi = motif.start_midi as i16 + shift;
        pitches.push(midi);
        for interval in &motif.intervals {
            midi += interval;
            pitches.push(midi);
        }
        let mut clashes = 0usize;
        let mut clash_list: Vec<String> = Vec::new();
        for (index, (tick, pitch)) in onsets.iter().zip(&pitches).enumerate() {
            let in_range = (LEAD_LO as i16..=LEAD_HI as i16).contains(pitch);
            if !in_range {
                clashes += 1;
                clash_list.push(format!(
                    "note {index} (midi {pitch}) outside lead {LEAD_LO}-{LEAD_HI}"
                ));
                continue;
            }
            let chord_hit = *pitch >= 0
                && sounding_at(chords, *tick).is_some_and(|chord| {
                    chord_pcs(chord.root, chord.quality).contains(&((*pitch % 12) as u8))
                });
            if !chord_hit {
                clashes += 1;
                let pc = ((pitch % 12 + 12) % 12) as usize;
                let chord_name = sounding_at(chords, *tick).map_or("no chord".to_string(), |c| {
                    let pcs: Vec<String> = chord_pcs(c.root, c.quality)
                        .iter()
                        .map(|p| NOTE_NAMES[*p as usize].to_string())
                        .collect();
                    format!(
                        "{} {:?} {{{}}}",
                        NOTE_NAMES[c.root as usize],
                        c.quality,
                        pcs.join(" ")
                    )
                });
                clash_list.push(format!(
                    "note {index} (midi {pitch}, {}) not in {} at tick {tick}",
                    NOTE_NAMES[pc], chord_name
                ));
            }
        }
        if clashes == 0 {
            // Parallels sound at bar starts, so a two-bar window has two
            // checks: the entry from the sounding voices, and the middle bar
            // inside the window. Both steer to another transposition; a motif
            // note can never be rotated like filler.
            let first = pitches.first().copied().unwrap_or(0);
            let second = pitches.get(pitches.len() / 2).copied().unwrap_or(first);
            let mut parallel: Option<String> = None;
            if let (Some((prev_lead, prev_bass)), true) = (prev, first >= 0)
                && is_parallel(prev_lead, prev_bass, first as u8, bass_now)
            {
                parallel = Some("downbeat parallels the previous bar".to_string());
            }
            if parallel.is_none()
                && let (Some(next_bass), true) = (bass_next, first >= 0 && second >= 0)
                && is_parallel(first as u8, bass_now, second as u8, next_bass)
            {
                parallel = Some(match second_bar {
                    Some(bar) => format!(
                        "parallel into bar {bar} runs through the motif; transpose the motif start"
                    ),
                    None => "parallel into the second motif bar runs through the motif".to_string(),
                });
            }
            if let Some(detail) = parallel {
                clash_list.push(detail);
                clashes += 1;
            } else {
                fits.push(
                    onsets
                        .iter()
                        .zip(rhythm.iter())
                        .zip(pitches.iter())
                        .map(|((tick, duration), pitch)| Note {
                            tick: *tick,
                            midi: *pitch as u8,
                            duration_ticks: *duration,
                            velocity,
                        })
                        .collect(),
                );
            }
        }
        tried.push((clashes, pitches));
        let is_closest = match &best {
            Some((_, n, _)) => clashes < *n,
            None => true,
        };
        if is_closest {
            best = Some((shift, clashes, clash_list));
        }
    }
    // Pass 2: snap near misses, statement only. Exact fits are already
    // collected above, so snapped placements append in lower preference;
    // here each clashing note moves to its nearest chord tone when that move
    // stays within passing-tone scale. The restatement skips this pass: it
    // must repeat the realized statement walk exactly, and a snapped
    // restatement would state a second motif. Snapped windows still steer
    // clear of entry and interior parallels; when every snap parallels, the
    // failure below stays loud.
    if allow_snap {
        tried.sort_by_key(|(clashes, _)| *clashes);
        for (_, pitches) in &tried {
            let mut snapped: Vec<u8> = Vec::with_capacity(pitches.len());
            let mut within_reach = true;
            for (tick, pitch) in onsets.iter().zip(pitches) {
                let Some(chord) = sounding_at(chords, *tick) else {
                    within_reach = false;
                    break;
                };
                let fixed = snap_to_chord(*pitch, chord);
                if (fixed as i16 - pitch).abs() > MAX_SNAP {
                    within_reach = false;
                    break;
                }
                snapped.push(fixed);
            }
            if !within_reach {
                continue;
            }
            let first = snapped.first().copied().unwrap_or(0);
            let second = snapped.get(snapped.len() / 2).copied().unwrap_or(first);
            if let Some((prev_lead, prev_bass)) = prev
                && is_parallel(prev_lead, prev_bass, first, bass_now)
            {
                continue;
            }
            if let Some(next_bass) = bass_next
                && is_parallel(first, bass_now, second, next_bass)
            {
                continue;
            }
            fits.push(
                onsets
                    .iter()
                    .zip(rhythm.iter())
                    .zip(snapped.iter())
                    .map(|((tick, duration), pitch)| Note {
                        tick: *tick,
                        midi: *pitch,
                        duration_ticks: *duration,
                        velocity,
                    })
                    .collect(),
            );
        }
    }
    if !fits.is_empty() {
        return Ok(fits);
    }
    let (shift, clashes, clash_list) =
        best.unwrap_or((0, usize::MAX, vec!["no shift tried".to_string()]));
    Err(format!(
        "tried {} transpositions of start {}; closest ({:+}): {} clashes: {}; transposition is exhausted, change intervals to the allowed chord tones",
        SHIFTS.len(),
        motif.start_midi,
        shift,
        clashes,
        clash_list.join("; ")
    ))
}

/// Last-resort joint solve for the two windows. The candidate pass covers
/// every walk reachable from one window alone; tonight's failures were walks
/// reachable only by solving both at once, where a note must move for the
/// second window while staying legal in the first. Choose statement pitches
/// (each a statement chord tone within `MAX_SNAP` of a model transposition)
/// whose single fixed transposition lands entirely on restatement chord
/// tones. Same snap budget and parallel steering as the other passes; only
/// the model's exact pitches bend, never by more than the snap distance.
fn joint_snap(
    comp: &Composition,
    per_bar: u64,
    statement: &FitWindow<'_>,
    rest: &FitWindow<'_>,
) -> Option<(Vec<Note>, Vec<Note>)> {
    let motif = statement.motif;
    let mut base: Vec<i16> = Vec::with_capacity(motif.intervals.len() + 1);
    let mut pitch = motif.start_midi as i16;
    base.push(pitch);
    for interval in &motif.intervals {
        pitch += interval;
        base.push(pitch);
    }
    let onsets = |at_tick: u64| -> Vec<u64> {
        (0..base.len() as u64)
            .map(|index| at_tick + index * TICKS_PER_BEAT)
            .collect()
    };
    let stmt_onsets = onsets(statement.at_tick);
    let rest_onsets = onsets(rest.at_tick);
    for shift in SHIFTS {
        let model: Vec<i16> = base.iter().map(|note| note + shift).collect();
        for delta in SHIFTS {
            if delta == 0 {
                continue;
            }
            let mut stmt_pitches: Vec<u8> = Vec::with_capacity(model.len());
            let mut feasible = true;
            for (index, target) in model.iter().enumerate() {
                let Some(stmt_chord) = sounding_at(statement.chords, stmt_onsets[index]) else {
                    feasible = false;
                    break;
                };
                let Some(rest_chord) = sounding_at(rest.chords, rest_onsets[index]) else {
                    feasible = false;
                    break;
                };
                let stmt_tones = chord_pcs(stmt_chord.root, stmt_chord.quality);
                let rest_tones = chord_pcs(rest_chord.root, rest_chord.quality);
                let mut best: Option<(i16, u8)> = None;
                for midi in LEAD_LO..=LEAD_HI {
                    let moved = midi as i16 + delta;
                    if !(LEAD_LO as i16..=LEAD_HI as i16).contains(&moved) {
                        continue;
                    }
                    if !stmt_tones.contains(&(midi % 12))
                        || !rest_tones.contains(&((moved % 12) as u8))
                    {
                        continue;
                    }
                    let dist = (midi as i16 - target).abs();
                    if dist > MAX_SNAP {
                        continue;
                    }
                    let better = match best {
                        Some((best_dist, best_midi)) => {
                            dist < best_dist || (dist == best_dist && midi > best_midi)
                        }
                        None => true,
                    };
                    if better {
                        best = Some((dist, midi));
                    }
                }
                match best {
                    Some((_, midi)) => stmt_pitches.push(midi),
                    None => {
                        feasible = false;
                        break;
                    }
                }
            }
            if !feasible {
                continue;
            }
            let build = |onsets: &[u64], pitches: &[u8], velocity: u8| -> Vec<Note> {
                onsets
                    .iter()
                    .zip(pitches)
                    .map(|(tick, midi)| Note {
                        tick: *tick,
                        midi: *midi,
                        duration_ticks: TICKS_PER_BEAT,
                        velocity,
                    })
                    .collect()
            };
            let stmt_notes = build(&stmt_onsets, &stmt_pitches, statement.velocity);
            let rest_pitches: Vec<u8> = stmt_pitches
                .iter()
                .map(|midi| (*midi as i16 + delta) as u8)
                .collect();
            let rest_notes = build(&rest_onsets, &rest_pitches, rest.velocity);
            let first = stmt_pitches.first().copied().unwrap_or(0);
            let second = stmt_pitches
                .get(stmt_pitches.len() / 2)
                .copied()
                .unwrap_or(first);
            if let Some((prev_lead, prev_bass)) = statement.prev
                && is_parallel(prev_lead, prev_bass, first, statement.bass_now)
            {
                continue;
            }
            if let Some(next_bass) = statement.bass_next
                && is_parallel(first, statement.bass_now, second, next_bass)
            {
                continue;
            }
            let rest_first = rest_pitches.first().copied().unwrap_or(0);
            let rest_second = rest_pitches
                .get(rest_pitches.len() / 2)
                .copied()
                .unwrap_or(rest_first);
            if let Some((prev_lead, prev_bass)) =
                prev_voices(comp, &stmt_notes, rest.at_tick, per_bar)
                && is_parallel(prev_lead, prev_bass, rest_first, rest.bass_now)
            {
                continue;
            }
            if let Some(next_bass) = rest.bass_next
                && is_parallel(rest_first, rest.bass_now, rest_second, next_bass)
            {
                continue;
            }
            return Some((stmt_notes, rest_notes));
        }
    }
    None
}

/// Note names for repair suggestions, indexed by pitch class.
const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Computed closings, derived from the key in code: the exact roots the
/// last bars of a section must use. Authentic closes V-I, plagal IV-I, half
/// holds the V chord, deceptive goes V-vi (major) or V-VI (minor).
pub(crate) fn closing_for(key: Key, cadence: Cadence) -> Vec<(u8, ChordQuality)> {
    let five = (key.tonic + 7) % 12;
    let one = key.tonic;
    let major_i = if key.minor {
        ChordQuality::Minor
    } else {
        ChordQuality::Major
    };
    match cadence {
        Cadence::Authentic => vec![(five, ChordQuality::Dominant7), (one, major_i)],
        Cadence::Half => vec![(five, ChordQuality::Major)],
        Cadence::Plagal => {
            let four = (key.tonic + 5) % 12;
            let major_iv = if key.minor {
                ChordQuality::Minor
            } else {
                ChordQuality::Major
            };
            vec![(four, major_iv), (one, major_i)]
        }
        Cadence::Deceptive if key.minor => {
            vec![
                (five, ChordQuality::Major),
                ((key.tonic + 8) % 12, ChordQuality::Major),
            ]
        }
        Cadence::Deceptive => {
            vec![
                (five, ChordQuality::Major),
                ((key.tonic + 9) % 12, ChordQuality::Minor),
            ]
        }
    }
}

/// Stage 1 of realization: expand harmony (sections, chords, bass, drums)
/// without any lead. The motif call runs after this validates, spelling out
/// the exact chord tones per bar, so the two constraint sets never fight in
/// one reply.
/// Voice list of one arrangement entry.
fn voices_of<'a>(arrangement: &'a [SectionVoices], name: &str) -> &'a [Track] {
    arrangement
        .iter()
        .find(|entry| entry.section == name)
        .map(|entry| entry.voices.as_slice())
        .unwrap_or(&[])
}

/// Statement section: the one named "A" carrying lead, else the first
/// lead-carrying section. Mirrors the motif brief; keep the two in sync.
fn statement_pick<'a>(
    sections: &'a [Section],
    arrangement: &[SectionVoices],
) -> Option<&'a Section> {
    sections
        .iter()
        .find(|s| s.name == "A" && voices_of(arrangement, &s.name).contains(&Track::Lead))
        .or_else(|| {
            sections
                .iter()
                .find(|s| voices_of(arrangement, &s.name).contains(&Track::Lead))
        })
}

/// First lead-carrying section starting after `after_bar`, for the varied
/// restatement. Mirrors the motif brief; keep the two in sync.
fn restatement_pick<'a>(
    sections: &'a [Section],
    arrangement: &[SectionVoices],
    after_bar: u32,
) -> Option<&'a Section> {
    sections
        .iter()
        .find(|s| s.start_bar > after_bar && voices_of(arrangement, &s.name).contains(&Track::Lead))
}

pub fn realize_harmony(harmony: &Harmony) -> anyhow::Result<Composition> {
    let key = parse_key(&harmony.key).ok_or_else(|| {
        anyhow::anyhow!(
            "key {:?} does not parse (like \"Am\" or \"F#\")",
            harmony.key
        )
    })?;
    if !(20..=220).contains(&harmony.tempo_bpm) {
        anyhow::bail!("tempo {} BPM is outside 20-220", harmony.tempo_bpm);
    }
    if harmony.meter.beat_unit != 4 {
        anyhow::bail!(
            "meter {}/{} is not a supported quarter-note meter",
            harmony.meter.beats,
            harmony.meter.beat_unit
        );
    }
    let per_bar = harmony.meter.ticks_per_bar().ok_or_else(|| {
        anyhow::anyhow!(
            "meter {}/{} has no even tick grid",
            harmony.meter.beats,
            harmony.meter.beat_unit
        )
    })?;
    if per_bar == 0 {
        anyhow::bail!(
            "meter {}/{} gives empty bars",
            harmony.meter.beats,
            harmony.meter.beat_unit
        );
    }
    if !(MIN_BARS..=MAX_BARS).contains(&harmony.total_bars) {
        anyhow::bail!(
            "total_bars {} is outside {MIN_BARS}-{MAX_BARS}",
            harmony.total_bars
        );
    }
    if harmony.sections.is_empty() || harmony.sections.len() > MAX_SECTIONS {
        anyhow::bail!(
            "section count {} is outside 1-{MAX_SECTIONS}",
            harmony.sections.len()
        );
    }
    // Closing bars are code-owned: the model lists every bar in order (plain
    // counting, no arithmetic), and the builder overwrites each section's
    // closing bars with the declared cadence. Stating the cadence type is
    // taste; the exact closing roots are grammar.
    let mut received: Vec<u32> = harmony.progression.iter().map(|c| c.bar).collect();
    received.sort_unstable();
    let expected: Vec<u32> = (0..harmony.total_bars).collect();
    if received != expected || harmony.progression.iter().any(|chord| chord.root > 11) {
        anyhow::bail!(
            "progression must list every bar 0-{} in order (one chord per bar); the builder writes the closings",
            harmony.total_bars - 1
        );
    }
    for section in &harmony.sections {
        if section.bar_count == 0 {
            anyhow::bail!(
                "section {:?} has zero bars; split all {} bars into 4-bar sections",
                section.name,
                harmony.total_bars
            );
        }
        if section.start_bar + section.bar_count > harmony.total_bars {
            anyhow::bail!(
                "section {:?} runs past total_bars {}",
                section.name,
                harmony.total_bars
            );
        }
        match harmony
            .arrangement
            .iter()
            .find(|entry| entry.section == section.name)
        {
            Some(entry) if !entry.voices.is_empty() => {}
            _ => anyhow::bail!("arrangement has no voices for section {:?}", section.name),
        }
    }
    for entry in &harmony.arrangement {
        if !harmony.sections.iter().any(|s| s.name == entry.section) {
            anyhow::bail!("arrangement entry {:?} names no section", entry.section);
        }
    }
    // The motif stage needs somewhere to state and, on longer loops,
    // restate: fail here, while the fix is an arrangement edit, not after
    // the motif call where nothing could fix it.
    let statement = statement_pick(&harmony.sections, &harmony.arrangement)
        .ok_or_else(|| anyhow::anyhow!("no section carries the lead voice"))?;
    if harmony.total_bars >= 12
        && restatement_pick(&harmony.sections, &harmony.arrangement, statement.start_bar).is_none()
    {
        anyhow::bail!("no later lead section for the varied restatement");
    }

    let mut by_bar: std::collections::HashMap<u32, (u8, ChordQuality)> =
        std::collections::HashMap::new();
    for entry in &harmony.progression {
        by_bar.insert(entry.bar, (entry.root, entry.quality));
    }
    for section in &harmony.sections {
        let cadence = section.cadence.ok_or_else(|| {
            anyhow::anyhow!("section {:?} declares no closing cadence", section.name)
        })?;
        let closing = closing_for(key, cadence);
        let last = section.start_bar + section.bar_count;
        let close_start = last.checked_sub(closing.len() as u32).ok_or_else(|| {
            anyhow::anyhow!(
                "section {:?} has {} bars, too short for its {:?} closing",
                section.name,
                section.bar_count,
                cadence
            )
        })?;
        for (offset, (root, quality)) in closing.iter().enumerate() {
            by_bar.insert(close_start + offset as u32, (*root, *quality));
        }
    }
    let mut chords: Vec<Chord> = Vec::with_capacity(harmony.total_bars as usize);
    for bar in 0..harmony.total_bars {
        let (root, quality) = by_bar.get(&bar).ok_or_else(|| {
            anyhow::anyhow!("no chord for bar {bar} after writing the closings (code bug)")
        })?;
        chords.push(Chord {
            tick: bar as u64 * per_bar,
            root: *root,
            quality: *quality,
            inversion: 0,
            duration_ticks: per_bar,
        });
    }
    let beats = u64::from(harmony.meter.beats);
    let mut bass: Vec<Note> = Vec::new();
    for section in &harmony.sections {
        if !voices_of(&harmony.arrangement, &section.name).contains(&Track::Bass) {
            continue;
        }
        for bar in section.start_bar..section.start_bar + section.bar_count {
            let root = chords[bar as usize].root;
            for beat in 0..beats {
                bass.push(Note {
                    tick: bar as u64 * per_bar + beat * TICKS_PER_BEAT,
                    midi: 36 + root,
                    duration_ticks: TICKS_PER_BEAT,
                    velocity: 90,
                });
            }
        }
    }
    let mut drums: Vec<DrumHit> = Vec::new();
    for section in &harmony.sections {
        if !voices_of(&harmony.arrangement, &section.name).contains(&Track::Drums) {
            continue;
        }
        let last = section.start_bar + section.bar_count - 1;
        for bar in section.start_bar..section.start_bar + section.bar_count {
            let start = bar as u64 * per_bar;
            if bar == last {
                drums.push(DrumHit {
                    tick: start,
                    voice: DrumVoice::Kick,
                    velocity: 100,
                });
                drums.push(DrumHit {
                    tick: start,
                    voice: DrumVoice::Crash,
                    velocity: 100,
                });
                let mut tick = start;
                while tick < start + per_bar {
                    drums.push(DrumHit {
                        tick,
                        voice: DrumVoice::Snare,
                        velocity: 100,
                    });
                    drums.push(DrumHit {
                        tick,
                        voice: DrumVoice::HatClosed,
                        velocity: 80,
                    });
                    tick += TICKS_PER_BEAT / 2;
                }
                continue;
            }
            for beat in 0..beats {
                let tick = start + beat * TICKS_PER_BEAT;
                drums.push(DrumHit {
                    tick,
                    voice: if beat % 2 == 0 {
                        DrumVoice::Kick
                    } else {
                        DrumVoice::Snare
                    },
                    velocity: 100,
                });
                if section.energy >= 50 {
                    drums.push(DrumHit {
                        tick,
                        voice: DrumVoice::HatClosed,
                        velocity: 80,
                    });
                }
            }
            if section.energy > 80 {
                let mut tick = start + TICKS_PER_BEAT / 2;
                while tick < start + per_bar {
                    drums.push(DrumHit {
                        tick,
                        voice: DrumVoice::HatClosed,
                        velocity: 80,
                    });
                    tick += TICKS_PER_BEAT / 2;
                }
            }
        }
    }
    bass.sort_by_key(|note| note.tick);
    drums.sort_by_key(|hit| hit.tick);
    Ok(Composition {
        title: harmony.title.clone(),
        key: harmony.key.clone(),
        tempo_bpm: harmony.tempo_bpm,
        meter: harmony.meter,
        total_bars: harmony.total_bars,
        sections: harmony.sections.clone(),
        chords,
        lead: Vec::new(),
        bass,
        drums,
        arrangement: harmony.arrangement.clone(),
    })
}

/// Stage 2 of realization: realize the lead onto settled harmony. The motif
/// is stated in the statement section transposed onto chord tones, restated
/// varied later, and the remaining lead bars get arpeggio filler. Exact
/// transposition wins, so the model's intervals survive untouched when they
/// fit; near misses are snapped to the nearest chord tone in code, and extra
/// trailing notes past the two-bar window are dropped in code (see
/// [`fit_candidates`]). Statement placements are matched jointly with the
/// restatement, which stays exact-only, so the validator always sees one
/// motif even when the statement needed snaps. When no candidate pair
/// matches, a joint solve picks pitches that satisfy both windows at once
/// within the same snap budget.
pub fn realize_melody(comp: &mut Composition, motif: &Motif) -> anyhow::Result<()> {
    let per_bar = comp.meter.ticks_per_bar().ok_or_else(|| {
        anyhow::anyhow!(
            "meter {}/{} has no even tick grid",
            comp.meter.beats,
            comp.meter.beat_unit
        )
    })?;
    if motif.intervals.is_empty() {
        anyhow::bail!("motif needs at least one interval");
    }
    // Extra notes past the window are a mechanical miscount, fixed in code:
    // keep the model's opening walk and drop the trailing notes, exactly what
    // the repair message used to ask the model to do by hand. Too few notes
    // still fails: the builder will not invent melody.
    let mut motif = motif.clone();
    let motif_beats = motif.intervals.len() as u64 + 1;
    let window_beats = 2 * per_bar / TICKS_PER_BEAT;
    if motif_beats > window_beats {
        motif
            .intervals
            .truncate(window_beats.saturating_sub(1) as usize);
    } else if motif_beats < window_beats {
        let mut pitch = motif.start_midi as i16;
        let mut notes = vec![pitch];
        for interval in &motif.intervals {
            pitch += interval;
            notes.push(pitch);
        }
        let notes_str = notes
            .iter()
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        anyhow::bail!(
            "motif has {} quarter notes [{}], need exactly {}; add {} more quarter note(s) continuing the walk, keep the rest identical",
            motif_beats,
            notes_str,
            window_beats,
            window_beats - motif_beats
        );
    }
    let motif = &motif;
    let chords = comp.chords.clone();
    let statement_section = statement_pick(&comp.sections, &comp.arrangement)
        .ok_or_else(|| anyhow::anyhow!("no section carries the lead voice"))?;
    if statement_section.bar_count < 2 {
        anyhow::bail!(
            "statement section {:?} is too short: the motif needs two full bars",
            statement_section.name
        );
    }
    let statement_bar = statement_section.start_bar;
    let statement_tick = u64::from(statement_bar) * per_bar;
    let no_motif_yet: Vec<Note> = Vec::new();
    let statement_prev = prev_voices(comp, &no_motif_yet, statement_tick, per_bar);
    let statement_bass = chords
        .get(statement_bar as usize)
        .map(|c| 36 + c.root)
        .unwrap_or(36);
    // Interior parallels only exist when the section carries bass; otherwise
    // the validator finds no bass voice and skips the bar pair.
    let statement_bass_next =
        if voices_of(&comp.arrangement, &statement_section.name).contains(&Track::Bass) {
            chords.get(statement_bar as usize + 1).map(|c| 36 + c.root)
        } else {
            None
        };
    let statement_fits = fit_candidates(&FitWindow {
        motif,
        at_tick: statement_tick,
        chords: &chords,
        velocity: 100,
        forbid_identity: false,
        prev: statement_prev,
        bass_now: statement_bass,
        bass_next: statement_bass_next,
        allow_snap: true,
    })
    .map_err(|detail| {
        anyhow::anyhow!("motif fits no transposition over the statement bars; {detail}")
    })?;
    // Joint window match: the restatement must repeat the realized statement
    // walk (snaps included), because the validator derives the motif from the
    // statement notes. Trying only the first statement placement makes the
    // restatement a lottery; walk every statement candidate in preference
    // order and keep the first pair that states one motif in both windows.
    let (statement, restatement) = if comp.total_bars >= 12 {
        let rest_section = restatement_pick(&comp.sections, &comp.arrangement, statement_bar)
            .ok_or_else(|| anyhow::anyhow!("no later lead section for the varied restatement"))?;
        if rest_section.bar_count < 2 {
            anyhow::bail!(
                "restatement section {:?} is too short: the motif needs two full bars",
                rest_section.name
            );
        }
        let rest_tick = u64::from(rest_section.start_bar) * per_bar;
        let rest_bar = rest_section.start_bar;
        let rest_bass = chords
            .get(rest_bar as usize)
            .map(|c| 36 + c.root)
            .unwrap_or(36);
        let rest_bass_next =
            if voices_of(&comp.arrangement, &rest_section.name).contains(&Track::Bass) {
                chords.get(rest_bar as usize + 1).map(|c| 36 + c.root)
            } else {
                None
            };
        let mut chosen = None;
        let mut last_detail = String::new();
        for candidate in &statement_fits {
            // The restatement repeats this candidate's realized walk, so it
            // is fitted from the candidate's notes, not the raw model motif.
            let effective = Motif {
                start_midi: candidate
                    .first()
                    .map(|note| note.midi)
                    .unwrap_or(motif.start_midi),
                intervals: candidate
                    .windows(2)
                    .map(|pair| pair[1].midi as i16 - pair[0].midi as i16)
                    .collect(),
            };
            let rest_prev = prev_voices(comp, candidate, rest_tick, per_bar);
            // Exact-only: snaps stay a statement privilege, because a snapped
            // restatement would state a second motif.
            match fit_candidates(&FitWindow {
                motif: &effective,
                at_tick: rest_tick,
                chords: &chords,
                velocity: 100,
                forbid_identity: true,
                prev: rest_prev,
                bass_now: rest_bass,
                bass_next: rest_bass_next,
                allow_snap: false,
            }) {
                Ok(mut fits) => {
                    chosen = Some((candidate.clone(), fits.remove(0)));
                    break;
                }
                Err(detail) => last_detail = detail,
            }
        }
        // Last resort: solve both windows at once. The candidate pass only
        // reaches walks one window can produce alone; a walk that must bend
        // for the second window while staying legal in the first needs the
        // joint solve before the repair loop spends another LLM round.
        let chosen = chosen.or_else(|| {
            joint_snap(
                comp,
                per_bar,
                &FitWindow {
                    motif,
                    at_tick: statement_tick,
                    chords: &chords,
                    velocity: 100,
                    forbid_identity: false,
                    prev: statement_prev,
                    bass_now: statement_bass,
                    bass_next: statement_bass_next,
                    allow_snap: true,
                },
                &FitWindow {
                    motif,
                    at_tick: rest_tick,
                    chords: &chords,
                    velocity: 100,
                    forbid_identity: true,
                    prev: None,
                    bass_now: rest_bass,
                    bass_next: rest_bass_next,
                    allow_snap: false,
                },
            )
        });
        match chosen {
            Some(pair) => pair,
            None => {
                anyhow::bail!("motif restatement fits nowhere later; {last_detail}");
            }
        }
    } else {
        (
            statement_fits.into_iter().next().ok_or_else(|| {
                anyhow::anyhow!("motif fits no transposition over the statement bars")
            })?,
            Vec::new(),
        )
    };
    let occupied = |tick: u64, duration: u64| -> bool {
        statement
            .iter()
            .chain(restatement.iter())
            .any(|note| tick < note.tick + note.duration_ticks && note.tick < tick + duration)
    };
    let mut filler_ticks: HashSet<u64> = HashSet::new();
    let mut lead: Vec<Note> = Vec::new();
    lead.extend(statement.iter().cloned());
    lead.extend(restatement.iter().cloned());
    let beats = u64::from(comp.meter.beats);
    for section in &comp.sections {
        if !voices_of(&comp.arrangement, &section.name).contains(&Track::Lead) {
            continue;
        }
        for bar in section.start_bar..section.start_bar + section.bar_count {
            for beat in 0..beats {
                let tick = bar as u64 * per_bar + beat * TICKS_PER_BEAT;
                if occupied(tick, TICKS_PER_BEAT) {
                    continue;
                }
                filler_ticks.insert(tick);
                lead.push(Note {
                    tick,
                    midi: filler_pitch(&chords[bar as usize], bar, beat),
                    duration_ticks: TICKS_PER_BEAT,
                    velocity: 90,
                });
            }
        }
    }
    lead.sort_by_key(|note| note.tick);
    comp.lead = lead;
    fix_filler_parallels(comp, &filler_ticks, per_bar)?;
    Ok(())
}

/// Sounding (lead, bass) at a bar-start tick from already-placed motif notes,
/// falling back to the deterministic filler downbeat when the bar carries
/// lead but no motif note sounds there. Returns None when neither voice
/// sounds (start of piece, or a lead-less bar), in which case no parallel
/// is possible.
fn prev_voices(comp: &Composition, placed: &[Note], tick: u64, per_bar: u64) -> Option<(u8, u8)> {
    if tick == 0 {
        return None;
    }
    let prev_tick = tick - per_bar;
    let prev_bar = (prev_tick / per_bar) as u32;
    let section = comp
        .sections
        .iter()
        .find(|s| prev_bar >= s.start_bar && prev_bar < s.start_bar + s.bar_count)?;
    let lead = placed
        .iter()
        .filter(|note| note.tick <= prev_tick)
        .max_by_key(|note| note.tick)
        .and_then(|note| (prev_tick < note.tick + note.duration_ticks).then_some(note.midi))
        .or_else(|| {
            if !voices_of(&comp.arrangement, &section.name).contains(&Track::Lead) {
                return None;
            }
            comp.chords
                .get(prev_bar as usize)
                .map(|chord| filler_pitch(chord, prev_bar, 0))
        })?;
    let bass = comp.sounding(Track::Bass, prev_tick)?;
    Some((lead, bass))
}

/// Concrete windows for the motif call: statement/restatement bars with the
/// chord pitch sets spelled out per bar, so the model picks from lists.
/// Mirrors the section choice in [`realize_melody`]; keep the two in sync.
fn motif_brief(comp: &Composition, vibe: &str) -> String {
    let mut out = format!("Vibe: {vibe}\n\n");
    let window = |section: &Section| -> String {
        let bars: Vec<String> = (section.start_bar..section.start_bar + section.bar_count.min(2))
            .map(|bar| {
                let chord = &comp.chords[bar as usize];
                let pcs: Vec<String> = chord_pcs(chord.root, chord.quality)
                    .iter()
                    .map(|p| NOTE_NAMES[*p as usize].to_string())
                    .collect();
                format!(
                    "bar {}: {} {:?} {{{}}}",
                    bar,
                    NOTE_NAMES[chord.root as usize],
                    chord.quality,
                    pcs.join(" ")
                )
            })
            .collect();
        format!(
            "section {:?}, bars {}-{}:\n{}",
            section.name,
            section.start_bar,
            section.start_bar + section.bar_count.min(2) - 1,
            bars.join("\n")
        )
    };
    match statement_pick(&comp.sections, &comp.arrangement) {
        Some(section) => {
            out.push_str(&format!("Statement: {}\n", window(section)));
        }
        None => out.push_str("Statement: no lead section available (fix the arrangement first).\n"),
    }
    if comp.total_bars >= 12 {
        let after = statement_pick(&comp.sections, &comp.arrangement)
            .map(|s| s.start_bar)
            .unwrap_or(0);
        match restatement_pick(&comp.sections, &comp.arrangement, after) {
            Some(section) => {
                out.push_str(&format!("Restatement: {}\n", window(section)));
            }
            None => {
                out.push_str("Restatement: no later lead section (fix the arrangement first).\n")
            }
        }
    } else {
        out.push_str("No restatement needed: under 12 bars.\n");
    }
    out.push_str("Choose the motif ONLY from the statement bars chord tones above.");
    out
}

/// Repair parallels that run through code-generated filler downbeats by
/// rotating them to the next chord tone. Motif and restatement notes are
/// taste: a parallel through them fails loudly for the repair loop instead
/// of mutating the agents' melody in silence.
fn fix_filler_parallels(
    composition: &mut Composition,
    filler_ticks: &HashSet<u64>,
    per_bar: u64,
) -> anyhow::Result<()> {
    for _ in 0..8 {
        let Some(finding) = validate(composition)
            .findings
            .into_iter()
            .find(|finding| finding.rule == "parallels")
        else {
            return Ok(());
        };
        let tick = finding.bar as u64 * per_bar;
        let onset = composition
            .lead
            .iter()
            .filter(|note| note.tick <= tick)
            .map(|note| note.tick)
            .max();
        match onset {
            Some(at) if filler_ticks.contains(&at) => {
                let chord = sounding_at(&composition.chords, at).ok_or_else(|| {
                    anyhow::anyhow!("no chord under the parallel at bar {}", finding.bar)
                })?;
                let mut pcs = chord_pcs(chord.root, chord.quality);
                pcs.sort_unstable();
                let position = composition
                    .lead
                    .iter()
                    .position(|note| note.tick == at)
                    .ok_or_else(|| anyhow::anyhow!("parallel fix hit a missing note (code bug)"))?;
                let current = pcs
                    .iter()
                    .position(|pc| 60 + pc == composition.lead[position].midi)
                    .ok_or_else(|| {
                        anyhow::anyhow!("parallel fix hit a non-filler note (code bug)")
                    })?;
                composition.lead[position].midi = 60 + pcs[(current + 1) % pcs.len()];
            }
            _ => {
                anyhow::bail!(
                    "parallel fifths/octaves into bar {} run through the motif; transpose the motif start",
                    finding.bar
                );
            }
        }
    }
    if validate(composition)
        .findings
        .iter()
        .any(|finding| finding.rule == "parallels")
    {
        anyhow::bail!("realizer left parallel fifths/octaves (code bug, not model output)");
    }
    Ok(())
}

pub fn from_agents(
    cfg: &crate::config::Config,
    prompt: &str,
    bars: u32,
    agents: &crate::clients::AgentOutputs,
    merged: &str,
) -> anyhow::Result<Composition> {
    // ---- Stage 1: harmony ----
    // Sections, roots and voices only. The motif call runs after this
    // validates, so the two constraint sets never fight in one reply.
    let h_system = crate::prompts::compose_harmony(bars);
    let base = crate::clients::orchestrator_user(prompt, agents);
    let h_user = format!(
        "{base}\n\nMerged arrangement:\n{merged}\n\nReply with ONLY the harmony JSON object."
    );
    let mut h_log: Vec<String> = Vec::new();
    let mut h_attempt: u32 = 0;
    let mut comp = loop {
        h_attempt += 1;
        let attempt = if h_log.is_empty() {
            h_user.clone()
        } else {
            repair_prompt(&h_user, &h_log)
        };
        let reply = crate::clients::chat(cfg, &h_system, &attempt, 0.5, COMPOSE_MAX_TOKENS)?;
        match extract_json(&reply).and_then(|text| {
            serde_json::from_str::<Harmony>(&text).map_err(|error| error.to_string())
        }) {
            Ok(harmony) => match realize_harmony(&harmony) {
                Ok(candidate) => {
                    // No lead exists yet: motif findings cannot apply. Closings
                    // are code-written, so a cadence finding here would be a
                    // code bug, not model output.
                    let findings: Vec<TheoryFinding> = validate(&candidate)
                        .findings
                        .into_iter()
                        .filter(|finding| finding.rule != "motif")
                        .collect();
                    if findings.is_empty() {
                        break candidate;
                    }
                    if findings.iter().any(|finding| finding.rule == "cadence") {
                        anyhow::bail!(
                            "realizer wrote a bad closing (code bug, not model output): {}",
                            findings_summary(&findings)
                        );
                    }
                    h_log.push(format!(
                        "attempt {}: validation failed:\n{}",
                        h_attempt,
                        findings_summary(&findings)
                    ));
                }
                Err(error) => h_log.push(format!(
                    "attempt {h_attempt}: realization failed: {error:#}"
                )),
            },
            Err(error) => h_log.push(format!(
                "attempt {h_attempt}: not valid harmony JSON (reply {} chars): {error}",
                reply.len()
            )),
        }
        if h_log.len() > crate::clients::MAX_HARMONY_REPAIRS as usize {
            anyhow::bail!(
                "the agents produced no valid harmony after {} repairs:\n{}",
                crate::clients::MAX_HARMONY_REPAIRS,
                h_log.join("\n")
            );
        }
    };
    // ---- Stage 2: motif ----
    // The harmony is settled: spell out the exact windows and chord tones so
    // the model picks from lists instead of computing pitch classes.
    let m_system = crate::prompts::compose_motif();
    let m_user = format!(
        "{}\n\nReply with ONLY the motif JSON object.",
        motif_brief(&comp, prompt)
    );
    let mut m_log: Vec<String> = Vec::new();
    let mut m_attempt: u32 = 0;
    loop {
        m_attempt += 1;
        let attempt = if m_log.is_empty() {
            m_user.clone()
        } else {
            repair_prompt(&m_user, &m_log)
        };
        let reply = crate::clients::chat(cfg, &m_system, &attempt, 0.5, COMPOSE_MAX_TOKENS)?;
        match extract_json(&reply).and_then(|text| {
            serde_json::from_str::<Motif>(&text).map_err(|error| error.to_string())
        }) {
            Ok(motif) => match realize_melody(&mut comp, &motif) {
                Ok(()) => {
                    let report = validate(&comp);
                    if report.is_clean() {
                        return Ok(comp);
                    }
                    m_log.push(format!(
                        "attempt {m_attempt}: validation failed:\n{}",
                        findings_summary(&report.findings)
                    ));
                }
                Err(error) => m_log.push(format!(
                    "attempt {m_attempt}: realization failed: {error:#}"
                )),
            },
            Err(error) => m_log.push(format!(
                "attempt {m_attempt}: not valid motif JSON (reply {} chars): {error}",
                reply.len()
            )),
        }
        if m_log.len() > crate::clients::MAX_MOTIF_REPAIRS as usize {
            anyhow::bail!(
                "the agents produced no valid motif after {} repairs:\n{}",
                crate::clients::MAX_MOTIF_REPAIRS,
                m_log.join("\n")
            );
        }
    }
}
/// Repair prompt with the full failure history: the model must satisfy every
/// past finding at once, so fixing one round cannot reintroduce an old one.
/// Repairs must be minimal edits, not rewrites, or each round re-rolls the
/// parts that already pass.
pub(crate) fn repair_prompt(user: &str, history: &[String]) -> String {
    format!(
        "{user}\n\nThe previous replies failed validation. Fix ALL of these at once with the SMALLEST possible change: keep everything that already passes and only adjust what the findings name. Do not rewrite from scratch.\n{}\nEmit the full corrected JSON object.",
        history
            .iter()
            .enumerate()
            .map(|(index, error)| format!("Round {}:\n{error}", index + 1))
            .collect::<Vec<_>>()
            .join("\n---\n")
    )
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
