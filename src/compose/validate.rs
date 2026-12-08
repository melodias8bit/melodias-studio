//! Music-theory validation in code (RFC 0004, Track B, phase 2).
//!
//! Every rule below is a pure function over the typed [`Composition`]: chord
//! membership with passing-tone resolution, parallel fifths and octaves,
//! declared cadences per section, motivic development, meter grids and
//! fills, voice ranges and global bounds. A composition that fails returns
//! findings; the builder feeds them back to the agents for at most two
//! repairs, exactly like the 0003 compose-mode loop.

use super::model::{ChordQuality, Composition, Key, Section, TICKS_PER_BEAT, Track, parse_key};

/// One broken rule: stable machine `code`, the bar where it was heard, the
/// human rule name and what the agents should change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TheoryFinding {
    pub code: &'static str,
    pub bar: u32,
    pub rule: &'static str,
    pub message: String,
}

/// The full validation report: every measured rule with its outcome, so the
/// report lists what was checked, not just what failed.
#[derive(Clone, Debug)]
pub struct Report {
    pub passed: Vec<&'static str>,
    pub findings: Vec<TheoryFinding>,
}

impl Report {
    pub fn is_clean(&self) -> bool {
        self.findings.is_empty()
    }
}

const RULES: [&str; 7] = [
    "bounds",
    "chord_tone",
    "parallels",
    "cadence",
    "motif",
    "meter_fill",
    "range",
];

/// Runs every rule: structural bounds from `Composition::check` plus the six
/// theory rules. Deterministic, no model, no I/O.
pub fn validate(comp: &Composition) -> Report {
    let mut findings: Vec<TheoryFinding> = comp
        .check()
        .into_iter()
        .map(|message| TheoryFinding {
            code: "BOUNDS",
            bar: 0,
            rule: "bounds",
            message,
        })
        .collect();
    findings.extend(chord_tones(comp));
    findings.extend(parallels(comp));
    findings.extend(cadences(comp));
    findings.extend(motif(comp));
    findings.extend(meter_fill(comp));
    findings.extend(ranges(comp));
    findings.sort_by_key(|finding| (finding.bar, finding.code));
    let failed: std::collections::HashSet<&str> =
        findings.iter().map(|finding| finding.rule).collect();
    Report {
        passed: RULES
            .iter()
            .filter(|rule| !failed.contains(**rule))
            .copied()
            .collect(),
        findings,
    }
}

/// Every lead and bass note belongs to the sounding chord, or it is an
/// explicit passing tone: same voice, next onset within one beat, a step of
/// at most two semitones, landing on a chord tone of that tick.
fn chord_tones(comp: &Composition) -> Vec<TheoryFinding> {
    let mut findings = Vec::new();
    for (track, notes) in [(Track::Lead, &comp.lead), (Track::Bass, &comp.bass)] {
        let voice = match track {
            Track::Lead => "lead",
            Track::Bass => "bass",
            Track::Drums => continue,
        };
        for (index, note) in notes.iter().enumerate() {
            let Some(chord) = comp.chord_at(note.tick) else {
                findings.push(TheoryFinding {
                    code: "CHORD_TONE",
                    bar: comp.bar_of(note.tick).unwrap_or(0),
                    rule: "chord_tone",
                    message: format!("{voice} note {index} sounds with no chord"),
                });
                continue;
            };
            let pcs: Vec<u8> = chord
                .quality
                .pitch_classes()
                .iter()
                .map(|interval| (chord.root + interval) % 12)
                .collect();
            if pcs.contains(&(note.midi % 12)) {
                continue;
            }
            let resolves = {
                let mut resolved = None;
                for next in &notes[index + 1..] {
                    if next.tick > note.tick + TICKS_PER_BEAT {
                        break;
                    }
                    let step = next.midi.abs_diff(note.midi);
                    let landing =
                        comp.chord_at(next.tick)
                            .map(|next_chord| {
                                next_chord.quality.pitch_classes().iter().any(|interval| {
                                    (next_chord.root + interval) % 12 == next.midi % 12
                                })
                            })
                            .unwrap_or(false);
                    if step <= 2 && landing {
                        resolved = Some(next.tick);
                        break;
                    }
                }
                resolved
            };
            if resolves.is_none() {
                findings.push(TheoryFinding {
                    code: "CHORD_TONE",
                    bar: comp.bar_of(note.tick).unwrap_or(0),
                    rule: "chord_tone",
                    message: format!(
                        "{voice} note {index} (midi {}) is outside the sounding chord with no stepwise resolution",
                        note.midi
                    ),
                });
            }
        }
    }
    findings
}

/// No parallel fifths or octaves between lead and bass on consecutive bar
/// starts: same perfect interval at both ticks, both voices moved, same
/// direction. A held voice against a moving one is oblique motion, not
/// parallel, and stays legal.
fn parallels(comp: &Composition) -> Vec<TheoryFinding> {
    let Some(per_bar) = comp.meter.ticks_per_bar() else {
        return Vec::new();
    };
    if per_bar == 0 {
        return Vec::new();
    }
    let mut findings = Vec::new();
    for bar in 0..comp.total_bars.saturating_sub(1) {
        let first = bar as u64 * per_bar;
        let second = (bar + 1) as u64 * per_bar;
        let (Some(lead_first), Some(lead_second), Some(bass_first), Some(bass_second)) = (
            comp.sounding(Track::Lead, first),
            comp.sounding(Track::Lead, second),
            comp.sounding(Track::Bass, first),
            comp.sounding(Track::Bass, second),
        ) else {
            continue;
        };
        if lead_first == lead_second || bass_first == bass_second {
            continue;
        }
        let interval = |high: u8, low: u8| (high.wrapping_sub(low)) % 12;
        let before = interval(lead_first.max(bass_first), lead_first.min(bass_first));
        let after = interval(lead_second.max(bass_second), lead_second.min(bass_second));
        if (before == 0 || before == 7)
            && before == after
            && (lead_second > lead_first) == (bass_second > bass_first)
        {
            findings.push(TheoryFinding {
                code: "PARALLEL",
                bar: bar + 1,
                rule: "parallels",
                message: format!(
                    "parallel {} between lead and bass into bar {}",
                    if before == 7 { "fifths" } else { "octaves" },
                    bar + 1
                ),
            });
        }
    }
    findings
}

/// Scale degree of a chord root in a key, following the RFC rule set: major
/// accepts the diatonic seven, minor accepts natural plus the harmonic V and
/// leading vii. Returns the degree number 1-7, or `None` when chromatic.
fn degree(key: Key, root: u8, quality: ChordQuality) -> Option<u8> {
    let offset = (root + 12 - key.tonic) % 12;
    if key.minor {
        match offset {
            0 => matches!(quality, ChordQuality::Minor | ChordQuality::Minor7).then_some(1),
            2 => matches!(
                quality,
                ChordQuality::Diminished | ChordQuality::HalfDiminished
            )
            .then_some(2),
            3 => matches!(quality, ChordQuality::Major | ChordQuality::Major7).then_some(3),
            5 => matches!(quality, ChordQuality::Minor | ChordQuality::Minor7).then_some(4),
            7 => match quality {
                ChordQuality::Major | ChordQuality::Dominant7 => Some(5),
                ChordQuality::Minor | ChordQuality::Minor7 => Some(50),
                _ => None,
            },
            8 => matches!(quality, ChordQuality::Major | ChordQuality::Major7).then_some(6),
            10 => matches!(quality, ChordQuality::Major | ChordQuality::Dominant7).then_some(70),
            11 => matches!(
                quality,
                ChordQuality::Diminished | ChordQuality::HalfDiminished
            )
            .then_some(7),
            _ => None,
        }
    } else {
        match offset {
            0 => matches!(quality, ChordQuality::Major | ChordQuality::Major7).then_some(1),
            2 => matches!(quality, ChordQuality::Minor | ChordQuality::Minor7).then_some(2),
            4 => matches!(quality, ChordQuality::Minor | ChordQuality::Minor7).then_some(3),
            5 => matches!(quality, ChordQuality::Major | ChordQuality::Major7).then_some(4),
            7 => matches!(quality, ChordQuality::Major | ChordQuality::Dominant7).then_some(5),
            9 => matches!(quality, ChordQuality::Minor | ChordQuality::Minor7).then_some(6),
            11 => matches!(
                quality,
                ChordQuality::Diminished | ChordQuality::HalfDiminished
            )
            .then_some(7),
            _ => None,
        }
    }
}

/// Every section ends with its declared cadence, confirmed by the last two
/// chords overlapping the section. A section without a declared cadence, with
/// fewer than two chords to judge, or with the wrong closing pair fails.
fn cadences(comp: &Composition) -> Vec<TheoryFinding> {
    let Some(key) = parse_key(&comp.key) else {
        return Vec::new();
    };
    let Some(per_bar) = comp.meter.ticks_per_bar() else {
        return Vec::new();
    };
    let mut findings = Vec::new();
    for section in &comp.sections {
        let end_bar = section.start_bar + section.bar_count;
        let Some(want) = section.cadence else {
            findings.push(TheoryFinding {
                code: "CADENCE",
                bar: end_bar.saturating_sub(1),
                rule: "cadence",
                message: format!("section {:?} declares no closing cadence", section.name),
            });
            continue;
        };
        let window_start = section.start_bar as u64 * per_bar;
        let window_end = end_bar as u64 * per_bar;
        let mut closing: Vec<_> = comp
            .chords
            .iter()
            .filter(|chord| {
                chord.tick < window_end && chord.tick + chord.duration_ticks > window_start
            })
            .collect();
        closing.sort_by_key(|chord| chord.tick);
        if closing.len() < 2 {
            findings.push(TheoryFinding {
                code: "CADENCE",
                bar: end_bar.saturating_sub(1),
                rule: "cadence",
                message: format!(
                    "section {:?} has fewer than two chords to confirm its cadence",
                    section.name
                ),
            });
            continue;
        }
        let penult = &closing[closing.len() - 2];
        let last = &closing[closing.len() - 1];
        let from = degree(key, penult.root, penult.quality);
        let to = degree(key, last.root, last.quality);
        let ok = match want {
            super::model::Cadence::Authentic => {
                (from == Some(5) || from == Some(7)) && to == Some(1)
            }
            super::model::Cadence::Half => to == Some(5) || to == Some(50) || to == Some(70),
            super::model::Cadence::Plagal => from == Some(4) && to == Some(1),
            super::model::Cadence::Deceptive => {
                from == Some(5)
                    && ((key.minor && to == Some(6))
                        || (!key.minor
                            && last.root == (key.tonic + 9) % 12
                            && last.quality == ChordQuality::Minor))
            }
        };
        if !ok {
            findings.push(TheoryFinding {
                code: "CADENCE",
                bar: end_bar.saturating_sub(1),
                rule: "cadence",
                message: format!(
                    "section {:?} wants {want:?} but closes {from:?}->{to:?}",
                    section.name
                ),
            });
        }
    }
    findings
}

/// Motivic development: section A states a lead motif (first lead-carrying
/// section when a file names no A), no literal restatement may span eight
/// bars or more, and pieces of twelve bars or more must restate the motif
/// varied (same intervals, new start or new rhythm).
fn motif(comp: &Composition) -> Vec<TheoryFinding> {
    let Some(per_bar) = comp.meter.ticks_per_bar() else {
        return Vec::new();
    };
    let lead_in = |section: &Section| {
        let start = section.start_bar as u64 * per_bar;
        let end = (section.start_bar + section.bar_count.min(2)) as u64 * per_bar;
        comp.lead
            .iter()
            .filter(|note| note.tick >= start && note.tick < end)
            .count()
            >= 2
    };
    let Some(first) = comp
        .sections
        .iter()
        .find(|section| section.name == "A" && lead_in(section))
        .or_else(|| comp.sections.iter().find(|section| lead_in(section)))
    else {
        return vec![TheoryFinding {
            code: "MOTIF",
            bar: 0,
            rule: "motif",
            message: "no section states a lead motif".to_string(),
        }];
    };
    let motif_end = (first.start_bar + first.bar_count.min(2)) as u64 * per_bar;
    let motif_start = first.start_bar as u64 * per_bar;
    let motif_notes: Vec<_> = comp
        .lead
        .iter()
        .filter(|note| note.tick >= motif_start && note.tick < motif_end)
        .collect();
    if motif_notes.len() < 2 {
        return vec![TheoryFinding {
            code: "MOTIF",
            bar: first.start_bar,
            rule: "motif",
            message: format!("section {:?} states no lead motif", first.name),
        }];
    }
    let intervals: Vec<i16> = motif_notes
        .windows(2)
        .map(|pair| pair[1].midi as i16 - pair[0].midi as i16)
        .collect();
    let rhythm: Vec<u64> = motif_notes.iter().map(|note| note.duration_ticks).collect();
    let onsets: Vec<(u64, u8)> = comp
        .lead
        .iter()
        .map(|note| (note.tick, note.midi))
        .collect();
    // Every transposed statement: same interval walk, any start pitch.
    let mut statements: Vec<(u64, u64)> = Vec::new();
    for window in onsets.windows(intervals.len() + 1) {
        let walk: Vec<i16> = window
            .windows(2)
            .map(|pair| pair[1].1 as i16 - pair[0].1 as i16)
            .collect();
        if walk == intervals {
            let span = window.last().map(|last| last.0).unwrap_or(0)
                - window.first().map(|first| first.0).unwrap_or(0)
                + motif_notes
                    .last()
                    .map(|note| note.duration_ticks)
                    .unwrap_or(0);
            statements.push((window[0].0, span));
        }
    }
    let motif_start_midi = motif_notes[0].midi;
    let own_span = motif_notes
        .last()
        .map(|note| note.tick + note.duration_ticks)
        .unwrap_or(motif_start)
        - motif_start;
    let at = |tick: u64| {
        onsets
            .iter()
            .find(|(time, _)| *time == tick)
            .map(|(_, midi)| *midi)
    };
    // Literal runs: the same pitches back to back. One 2-bar statement is a
    // restatement; chained statements covering eight bars are a stall.
    let mut lits: Vec<u64> = statements
        .iter()
        .filter(|(tick, _)| at(*tick) == Some(motif_start_midi))
        .map(|(tick, _)| *tick)
        .collect();
    lits.sort_unstable();
    let eight_bars = 8 * per_bar;
    let mut findings = Vec::new();
    let mut run_start = None;
    let mut prev = 0u64;
    let close = |run_start: Option<u64>, prev: u64, findings: &mut Vec<TheoryFinding>| {
        if let Some(start) = run_start
            && prev + own_span - start >= eight_bars
        {
            findings.push(TheoryFinding {
                code: "MOTIF",
                bar: comp.bar_of(start).unwrap_or(0),
                rule: "motif",
                message: "literal motif restatement spans eight bars or more".to_string(),
            });
        }
    };
    for tick in lits {
        match run_start {
            Some(_) if tick - prev <= own_span => prev = tick,
            _ => {
                close(run_start, prev, &mut findings);
                run_start = Some(tick);
                prev = tick;
            }
        }
    }
    close(run_start, prev, &mut findings);
    if comp.total_bars >= 12 {
        let varied = statements.iter().any(|(tick, _)| {
            let same_pitch = onsets
                .iter()
                .find(|(time, _)| *time == *tick)
                .map(|(_, midi)| *midi)
                == Some(motif_notes[0].midi);
            let same_rhythm = comp
                .lead
                .iter()
                .filter(|note| note.tick >= *tick)
                .take(rhythm.len())
                .map(|note| note.duration_ticks)
                .collect::<Vec<_>>()
                == rhythm;
            *tick > motif_start && (!same_pitch || !same_rhythm)
        });
        if !varied {
            findings.push(TheoryFinding {
                code: "MOTIF",
                bar: first.start_bar + first.bar_count,
                rule: "motif",
                message: "no varied motif restatement after section A".to_string(),
            });
        }
    }
    findings
}

/// Drum discipline: every hit sits on the sixteenth grid, and a bar denser
/// than twice its section median is a fill, only legal on the last bar.
fn meter_fill(comp: &Composition) -> Vec<TheoryFinding> {
    let Some(per_bar) = comp.meter.ticks_per_bar() else {
        return Vec::new();
    };
    let grid = TICKS_PER_BEAT / 4;
    let mut findings = Vec::new();
    for hit in &comp.drums {
        if hit.tick % grid != 0 {
            findings.push(TheoryFinding {
                code: "METER_FILL",
                bar: comp.bar_of(hit.tick).unwrap_or(0),
                rule: "meter_fill",
                message: format!("drum hit at tick {} is off the sixteenth grid", hit.tick),
            });
        }
    }
    for section in &comp.sections {
        let mut counts = vec![0u32; section.bar_count as usize];
        for hit in &comp.drums {
            let bar = hit.tick / per_bar;
            if bar >= section.start_bar as u64
                && bar < (section.start_bar + section.bar_count) as u64
            {
                counts[(bar - section.start_bar as u64) as usize] += 1;
            }
        }
        let mut sorted = counts.clone();
        sorted.sort_unstable();
        // Lower median: in a two-bar section the upper median is the dense
        // bar itself and no fill could ever trip.
        let median = sorted
            .get(sorted.len().saturating_sub(1) / 2)
            .copied()
            .unwrap_or(0);
        if median == 0 {
            continue;
        }
        for (offset, count) in counts.iter().enumerate() {
            if *count > 2 * median && offset as u32 + 1 < section.bar_count {
                findings.push(TheoryFinding {
                    code: "METER_FILL",
                    bar: section.start_bar + offset as u32,
                    rule: "meter_fill",
                    message: format!(
                        "bar {} of {:?} reads as a fill outside the last bar",
                        section.start_bar + offset as u32,
                        section.name
                    ),
                });
            }
        }
    }
    findings
}

/// Tessitura plus voice crossing: lead and bass stay in their chiptune
/// bands, and at any lead onset the sounding bass stays below the lead.
fn ranges(comp: &Composition) -> Vec<TheoryFinding> {
    let mut findings = Vec::new();
    for (voice, notes, lo, hi) in [
        (
            "lead",
            &comp.lead,
            super::model::LEAD_LO,
            super::model::LEAD_HI,
        ),
        (
            "bass",
            &comp.bass,
            super::model::BASS_LO,
            super::model::BASS_HI,
        ),
    ] {
        for (index, note) in notes.iter().enumerate() {
            if !(lo..=hi).contains(&note.midi) {
                findings.push(TheoryFinding {
                    code: "RANGE",
                    bar: comp.bar_of(note.tick).unwrap_or(0),
                    rule: "range",
                    message: format!(
                        "{voice} note {index} midi {} is outside {lo}-{hi}",
                        note.midi
                    ),
                });
            }
        }
    }
    for note in &comp.lead {
        if let Some(bass) = comp.sounding(Track::Bass, note.tick)
            && bass >= note.midi
        {
            findings.push(TheoryFinding {
                code: "RANGE",
                bar: comp.bar_of(note.tick).unwrap_or(0),
                rule: "range",
                message: format!(
                    "voice crossing at tick {}: bass {} at or above lead {}",
                    note.tick, bass, note.midi
                ),
            });
        }
    }
    findings
}
