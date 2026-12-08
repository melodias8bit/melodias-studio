use super::builder;
use super::model::*;
use super::render;
use super::validate;

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

/// One chord tone pair per bar: the third then the fifth, quarter notes.
fn bar_lead(chord: &Chord, tick: u64, per_bar: u64) -> Vec<Note> {
    let pcs: Vec<u8> = chord
        .quality
        .pitch_classes()
        .iter()
        .map(|interval| (chord.root + interval) % 12)
        .collect();
    vec![
        Note {
            tick,
            midi: 60 + pcs[1 % pcs.len()],
            duration_ticks: per_bar / 4,
            velocity: 100,
        },
        Note {
            tick: tick + per_bar / 4,
            midi: 60 + pcs[2 % pcs.len()],
            duration_ticks: per_bar / 4,
            velocity: 100,
        },
    ]
}

/// 8-bar C major loop with a closed cadence per section and chord-tone
/// melody everywhere: the shape every other test mutates to break one rule.
fn tiny() -> Composition {
    let meter = Meter {
        beats: 4,
        beat_unit: 4,
    };
    let per_bar = meter.ticks_per_bar().unwrap();
    let quarter = TICKS_PER_BEAT;
    // intro C G | A F G | B G Am | outro G C
    let bars: Vec<(u8, ChordQuality)> = vec![
        (0, ChordQuality::Major),
        (7, ChordQuality::Dominant7),
        (5, ChordQuality::Major),
        (7, ChordQuality::Dominant7),
        (7, ChordQuality::Dominant7),
        (9, ChordQuality::Minor),
        (7, ChordQuality::Dominant7),
        (0, ChordQuality::Major),
    ];
    let chords: Vec<Chord> = bars
        .iter()
        .enumerate()
        .map(|(bar, (root, quality))| Chord {
            tick: bar as u64 * per_bar,
            root: *root,
            quality: *quality,
            inversion: 0,
            duration_ticks: per_bar,
        })
        .collect();
    let mut lead = Vec::new();
    for chord in &chords {
        lead.extend(bar_lead(chord, chord.tick, per_bar));
    }
    let mut bass = Vec::new();
    for chord in &chords {
        for beat in 0..4u64 {
            bass.push(Note {
                tick: chord.tick + beat * quarter,
                midi: 36 + chord.root,
                duration_ticks: quarter,
                velocity: 100,
            });
        }
    }
    let mut drums = Vec::new();
    for chord in &chords {
        let tick = chord.tick;
        drums.push(DrumHit {
            tick,
            voice: DrumVoice::Kick,
            velocity: 110,
        });
        drums.push(DrumHit {
            tick: tick + quarter,
            voice: DrumVoice::Snare,
            velocity: 105,
        });
        drums.push(DrumHit {
            tick: tick + 2 * quarter,
            voice: DrumVoice::Kick,
            velocity: 110,
        });
        drums.push(DrumHit {
            tick: tick + 3 * quarter,
            voice: DrumVoice::Snare,
            velocity: 105,
        });
        for step in 0..8u64 {
            drums.push(DrumHit {
                tick: tick + step * quarter / 2,
                voice: DrumVoice::HatClosed,
                velocity: 75,
            });
        }
    }
    drums.sort_by_key(|hit| hit.tick);
    let section = |name: &str, start: u32, bars: u32, cadence: Option<Cadence>| Section {
        name: name.to_string(),
        start_bar: start,
        bar_count: bars,
        energy: 50,
        texture: Texture::Normal,
        cadence,
    };
    Composition {
        title: "tiny loop".to_string(),
        key: "C".to_string(),
        tempo_bpm: 120,
        meter,
        total_bars: 8,
        sections: vec![
            section("intro", 0, 2, Some(Cadence::Half)),
            section("A", 2, 2, Some(Cadence::Half)),
            section("B", 4, 2, Some(Cadence::Deceptive)),
            section("outro", 6, 2, Some(Cadence::Authentic)),
        ],
        chords,
        lead,
        bass,
        drums,
        arrangement: ["intro", "A", "B", "outro"]
            .iter()
            .map(|name| SectionVoices {
                section: name.to_string(),
                voices: vec![Track::Lead, Track::Bass, Track::Drums],
            })
            .collect(),
    }
}

// ---------------------------------------------------------------------------
// Model
// ---------------------------------------------------------------------------

#[test]
fn keys_parse_with_sharps_flats_and_minor() {
    assert_eq!(
        parse_key("Am"),
        Some(Key {
            tonic: 9,
            minor: true
        })
    );
    assert_eq!(
        parse_key("C"),
        Some(Key {
            tonic: 0,
            minor: false
        })
    );
    assert_eq!(
        parse_key("F#"),
        Some(Key {
            tonic: 6,
            minor: false
        })
    );
    assert_eq!(
        parse_key("Bb"),
        Some(Key {
            tonic: 10,
            minor: false
        })
    );
    assert_eq!(
        parse_key("  dm "),
        Some(Key {
            tonic: 2,
            minor: true
        })
    );
    assert_eq!(parse_key("H"), None);
    assert_eq!(parse_key(""), None);
    assert_eq!(parse_key("Am7"), None);
}

#[test]
fn meters_map_to_an_exact_tick_grid() {
    assert_eq!(
        Meter {
            beats: 3,
            beat_unit: 4
        }
        .ticks_per_bar(),
        Some(1440)
    );
    assert_eq!(
        Meter {
            beats: 4,
            beat_unit: 4
        }
        .ticks_per_bar(),
        Some(1920)
    );
    assert_eq!(
        Meter {
            beats: 6,
            beat_unit: 8
        }
        .ticks_per_bar(),
        Some(1440)
    );
    assert_eq!(
        Meter {
            beats: 3,
            beat_unit: 5
        }
        .ticks_per_bar(),
        None
    );
    assert_eq!(
        Meter {
            beats: 0,
            beat_unit: 4
        }
        .ticks_per_bar(),
        None
    );
}

#[test]
fn structure_check_catches_gaps_overlaps_and_bad_spans() {
    let mut comp = tiny();
    assert!(comp.check().is_empty());
    comp.sections[1].start_bar = 5;
    assert!(
        comp.check()
            .iter()
            .any(|issue| issue.contains("expected 2"))
    );
    comp.sections[1].start_bar = 2;
    comp.lead[0].midi = 200;
    assert!(comp.check().iter().any(|issue| issue.contains("above 127")));
}

#[test]
fn composition_survives_a_json_round_trip() {
    let comp = builder::template_for("haunted music box waltz", 16);
    let text = serde_json::to_string(&comp).unwrap();
    assert_eq!(serde_json::from_str::<Composition>(&text).unwrap(), comp);
}

// ---------------------------------------------------------------------------
// Validator: accepts and rejects
// ---------------------------------------------------------------------------

#[test]
fn a_correct_ii_v_i_passes_every_rule() {
    let mut comp = tiny();
    // A: Dm7 G7 with an authentic close into the outro C.
    comp.chords[2] = Chord {
        tick: comp.chords[2].tick,
        root: 2,
        quality: ChordQuality::Minor7,
        inversion: 0,
        duration_ticks: comp.chords[2].duration_ticks,
    };
    comp.chords[3] = Chord {
        tick: comp.chords[3].tick,
        root: 7,
        quality: ChordQuality::Dominant7,
        inversion: 0,
        duration_ticks: comp.chords[3].duration_ticks,
    };
    comp.lead.clear();
    for chord in &comp.chords {
        comp.lead.extend(bar_lead(chord, chord.tick, 1920));
    }
    let report = validate::validate(&comp);
    assert!(
        report.is_clean(),
        "unexpected findings: {:?}",
        report.findings
    );
    assert_eq!(report.passed.len(), 7);
}

#[test]
fn parallel_fifths_between_lead_and_bass_fail() {
    let mut comp = tiny();
    // Bar 0: G4 over C3 (fifth), bar 1: A4 over D3 (fifth), both up.
    comp.lead[0].midi = 67;
    comp.lead[1].midi = 67;
    comp.lead[2].midi = 69;
    comp.lead[3].midi = 69;
    comp.chords[1].root = 2;
    comp.chords[1].quality = ChordQuality::Minor;
    comp.bass[4].midi = 38;
    comp.bass[5].midi = 38;
    comp.bass[6].midi = 38;
    comp.bass[7].midi = 38;
    let report = validate::validate(&comp);
    assert!(
        report
            .findings
            .iter()
            .any(|finding| finding.code == "PARALLEL")
    );
}

#[test]
fn a_section_without_cadence_fails() {
    let mut comp = tiny();
    comp.sections[0].cadence = None;
    let report = validate::validate(&comp);
    assert!(
        report
            .findings
            .iter()
            .any(|finding| finding.code == "CADENCE")
    );
}

#[test]
fn a_wrong_closing_pair_fails() {
    let mut comp = tiny();
    comp.chords[7].root = 5;
    comp.chords[7].quality = ChordQuality::Major;
    let report = validate::validate(&comp);
    assert!(
        report
            .findings
            .iter()
            .any(|finding| finding.code == "CADENCE")
    );
}

#[test]
fn a_literal_eight_bar_repeat_fails_the_motif_rule() {
    // 16 bars where the 2-bar motif repeats literally back to back for the
    // first eight: a stall, not development.
    let meter = Meter {
        beats: 4,
        beat_unit: 4,
    };
    let per_bar = meter.ticks_per_bar().unwrap();
    let quarter = TICKS_PER_BEAT;
    let mut comp = tiny();
    comp.meter = meter;
    comp.total_bars = 16;
    comp.sections = vec![
        Section {
            name: "intro".to_string(),
            start_bar: 0,
            bar_count: 4,
            energy: 20,
            texture: Texture::Sparse,
            cadence: Some(Cadence::Half),
        },
        Section {
            name: "A".to_string(),
            start_bar: 4,
            bar_count: 4,
            energy: 50,
            texture: Texture::Normal,
            cadence: Some(Cadence::Half),
        },
        Section {
            name: "B".to_string(),
            start_bar: 8,
            bar_count: 4,
            energy: 60,
            texture: Texture::Normal,
            cadence: Some(Cadence::Deceptive),
        },
        Section {
            name: "outro".to_string(),
            start_bar: 12,
            bar_count: 4,
            energy: 30,
            texture: Texture::Sparse,
            cadence: Some(Cadence::Authentic),
        },
    ];
    // Chords: C G C G | F G F G | F G G Am | C F G C.
    let roots: Vec<(u8, ChordQuality)> = vec![
        (0, ChordQuality::Major),
        (7, ChordQuality::Dominant7),
        (0, ChordQuality::Major),
        (7, ChordQuality::Dominant7),
        (5, ChordQuality::Major),
        (7, ChordQuality::Dominant7),
        (5, ChordQuality::Major),
        (7, ChordQuality::Dominant7),
        (5, ChordQuality::Major),
        (7, ChordQuality::Dominant7),
        (7, ChordQuality::Dominant7),
        (9, ChordQuality::Minor),
        (0, ChordQuality::Major),
        (5, ChordQuality::Major),
        (7, ChordQuality::Dominant7),
        (0, ChordQuality::Major),
    ];
    comp.chords = roots
        .iter()
        .enumerate()
        .map(|(bar, (root, quality))| Chord {
            tick: bar as u64 * per_bar,
            root: *root,
            quality: *quality,
            inversion: 0,
            duration_ticks: per_bar,
        })
        .collect();
    // Motif E4 G4 | B4 D5 over C and G, stamped literally on bars 0-7.
    let motif = [
        (64u8, 0u64),
        (67, quarter),
        (71, 2 * quarter),
        (74, 3 * quarter),
    ];
    comp.lead.clear();
    for bar in 0..8u64 {
        for (midi, at) in motif {
            comp.lead.push(Note {
                tick: bar * per_bar + at,
                midi,
                duration_ticks: quarter,
                velocity: 100,
            });
        }
    }
    // Remaining bars: plain chord-tone quarters, different walk.
    for bar in 8..16u64 {
        let chord = &comp.chords[bar as usize];
        comp.lead.push(Note {
            tick: bar * per_bar,
            midi: 60 + chord.root,
            duration_ticks: quarter,
            velocity: 100,
        });
        comp.lead.push(Note {
            tick: bar * per_bar + quarter,
            midi: 60 + (chord.root + 4) % 12,
            duration_ticks: quarter,
            velocity: 100,
        });
    }
    comp.bass.clear();
    for chord in comp.chords.clone() {
        for beat in 0..4u64 {
            comp.bass.push(Note {
                tick: chord.tick + beat * quarter,
                midi: 36 + chord.root,
                duration_ticks: quarter,
                velocity: 100,
            });
        }
    }
    comp.drums.clear();
    for chord in &comp.chords {
        let tick = chord.tick;
        comp.drums.push(DrumHit {
            tick,
            voice: DrumVoice::Kick,
            velocity: 110,
        });
        comp.drums.push(DrumHit {
            tick: tick + quarter,
            voice: DrumVoice::Snare,
            velocity: 105,
        });
        comp.drums.push(DrumHit {
            tick: tick + 2 * quarter,
            voice: DrumVoice::Kick,
            velocity: 110,
        });
        comp.drums.push(DrumHit {
            tick: tick + 3 * quarter,
            voice: DrumVoice::Snare,
            velocity: 105,
        });
    }
    comp.lead.sort_by_key(|note| note.tick);
    let report = validate::validate(&comp);
    assert!(
        report
            .findings
            .iter()
            .any(|finding| { finding.code == "MOTIF" && finding.message.contains("eight bars") }),
        "expected a literal-repeat finding, got {:?}",
        report.findings
    );
}

#[test]
fn a_dense_mid_section_bar_reads_as_a_fill() {
    let mut comp = tiny();
    let per_bar = 1920u64;
    for step in 0..16u64 {
        comp.drums.push(DrumHit {
            tick: 2 * per_bar + step * 120,
            voice: DrumVoice::Snare,
            velocity: 100,
        });
    }
    let report = validate::validate(&comp);
    assert!(
        report
            .findings
            .iter()
            .any(|finding| finding.code == "METER_FILL")
    );
}

#[test]
fn an_off_grid_hit_fails() {
    let mut comp = tiny();
    comp.drums.push(DrumHit {
        tick: 100,
        voice: DrumVoice::Kick,
        velocity: 100,
    });
    let report = validate::validate(&comp);
    assert!(
        report
            .findings
            .iter()
            .any(|finding| finding.code == "METER_FILL")
    );
}

#[test]
fn out_of_range_and_crossing_voices_fail() {
    let mut comp = tiny();
    comp.lead[0].midi = 40;
    let report = validate::validate(&comp);
    assert!(
        report
            .findings
            .iter()
            .any(|finding| finding.code == "RANGE")
    );
    let mut comp = tiny();
    comp.bass[0].midi = 70;
    let report = validate::validate(&comp);
    assert!(
        report
            .findings
            .iter()
            .any(|finding| finding.code == "RANGE")
    );
}

#[test]
fn a_resolving_passing_tone_passes_an_unresolved_one_fails() {
    let mut comp = tiny();
    // E4, passing D4 on the off-beat, landing C4: stepwise, inside one beat.
    comp.lead[0].duration_ticks = 240;
    comp.lead.insert(
        1,
        Note {
            tick: 240,
            midi: 62,
            duration_ticks: 240,
            velocity: 100,
        },
    );
    comp.lead[2].midi = 60;
    let report = validate::validate(&comp);
    assert!(
        !report
            .findings
            .iter()
            .any(|finding| finding.code == "CHORD_TONE"),
        "unexpected findings: {:?}",
        report.findings
    );
    // F#4 over C leaping to A4: chromatic with no stepwise landing.
    let mut comp = tiny();
    comp.lead[0].midi = 66;
    comp.lead[1].midi = 69;
    let report = validate::validate(&comp);
    assert!(
        report
            .findings
            .iter()
            .any(|finding| finding.code == "CHORD_TONE")
    );
}

// ---------------------------------------------------------------------------
// Template builder
// ---------------------------------------------------------------------------

#[test]
fn calm_prompts_waltz_and_driving_prompts_drive() {
    let calm = builder::template_for("haunted music box waltz", 16);
    assert_eq!((calm.meter.beats, calm.meter.beat_unit), (3, 4));
    assert!(calm.tempo_bpm < 100);
    let driving = builder::template_for("epic dungeon boss battle", 16);
    assert_eq!((driving.meter.beats, driving.meter.beat_unit), (4, 4));
    assert!(driving.tempo_bpm >= 130);
}

#[test]
fn the_template_is_deterministic_per_prompt() {
    let first = serde_json::to_string(&builder::template_for("neon rain pursuit", 16)).unwrap();
    let second = serde_json::to_string(&builder::template_for("neon rain pursuit", 16)).unwrap();
    assert_eq!(first, second);
    let other = serde_json::to_string(&builder::template_for("quiet moss garden", 16)).unwrap();
    assert_ne!(first, other);
}

#[test]
fn every_template_passes_validation() {
    let prompts = [
        "haunted music box waltz",
        "epic dungeon boss battle",
        "chill station lofi",
        "driving midnight chase",
        "peaceful lake sunrise",
        "neon rain pursuit",
        "quiet moss garden",
        "lullaby for a golem",
        "volcano ascent",
        "pixel tavern dance",
    ];
    for bars in [8u32, 12, 16, 24, 32] {
        for prompt in prompts {
            let comp = builder::template_for(prompt, bars);
            let report = validate::validate(&comp);
            assert!(
                report.is_clean(),
                "{prompt} {bars} bars failed: {:?}",
                report.findings
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Render
// ---------------------------------------------------------------------------

#[test]
fn midi_bytes_carry_four_tracks_at_480() {
    let comp = tiny();
    let bytes = render::to_midi(&comp);
    assert_eq!(&bytes[0..4], b"MThd");
    assert_eq!(u16::from_be_bytes([bytes[8], bytes[9]]), 1);
    assert_eq!(u16::from_be_bytes([bytes[10], bytes[11]]), 4);
    assert_eq!(u16::from_be_bytes([bytes[12], bytes[13]]), 480);
    assert_eq!(
        bytes.windows(4).filter(|window| *window == b"MTrk").count(),
        4
    );
}

#[test]
fn wav_bytes_have_a_valid_header_and_the_expected_frames() {
    let comp = tiny();
    let pcm = render::render_pcm(&comp, render::SAMPLE_RATE);
    // 8 bars of 4/4 at 120 BPM = 16 seconds.
    assert_eq!(pcm.len(), 16 * render::SAMPLE_RATE as usize);
    let wav = render::write_wav(&pcm, render::SAMPLE_RATE);
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    assert_eq!(&wav[12..16], b"fmt ");
    assert_eq!(&wav[36..40], b"data");
    assert!(pcm.iter().any(|sample| *sample != 0));
    assert!(pcm.iter().all(|sample| *sample != i16::MIN));
}

#[test]
fn the_synth_is_deterministic() {
    let comp = builder::template_for("pixel tavern dance", 16);
    let first = render::render_pcm(&comp, render::SAMPLE_RATE);
    let second = render::render_pcm(&comp, render::SAMPLE_RATE);
    assert_eq!(first, second);
}

#[test]
fn stems_match_the_mix_clock_and_mute_missing_voices() {
    let comp = builder::template_for("quiet moss garden", 8);
    let mix = render::render_pcm(&comp, render::SAMPLE_RATE);
    for voice in [Track::Lead, Track::Bass, Track::Drums] {
        let stem = render::render_stem(&comp, voice, render::SAMPLE_RATE);
        assert_eq!(stem.len(), mix.len());
        assert!(stem.iter().any(|sample| *sample != 0));
    }
    // The intro carries lead only: bass and drums stay silent on its bars.
    let per_bar = comp.meter.ticks_per_bar().unwrap() as f64;
    let bar_frames =
        (per_bar / 480.0 * 60.0 / comp.tempo_bpm as f64 * render::SAMPLE_RATE as f64) as usize;
    let bass = render::render_stem(&comp, Track::Bass, render::SAMPLE_RATE);
    assert!(bass[..2 * bar_frames].iter().all(|sample| *sample == 0));
    let drums = render::render_stem(&comp, Track::Drums, render::SAMPLE_RATE);
    assert!(drums[..2 * bar_frames].iter().all(|sample| *sample == 0));
    let lead = render::render_stem(&comp, Track::Lead, render::SAMPLE_RATE);
    assert!(lead[..2 * bar_frames].iter().any(|sample| *sample != 0));
}

// ---------------------------------------------------------------------------
// Report and prompts
// ---------------------------------------------------------------------------

#[test]
fn the_report_lists_every_rule_with_its_outcome() {
    let comp = tiny();
    let report = validate::validate(&comp);
    assert!(report.is_clean());
    let json = builder::report_json(&comp, &report);
    assert_eq!(json["clean"], true);
    assert_eq!(json["bars"], 8);
    assert_eq!(json["rules_passed"].as_array().unwrap().len(), 7);
    assert_eq!(json["findings"].as_array().unwrap().len(), 0);
    let mut dirty = tiny();
    dirty.sections[0].cadence = None;
    let report = validate::validate(&dirty);
    let json = builder::report_json(&dirty, &report);
    assert_eq!(json["clean"], false);
    assert_eq!(json["findings"].as_array().unwrap().len(), 1);
}

#[test]
fn the_json_builder_prompt_names_the_bar_count() {
    let rendered = crate::prompts::compose_json(16);
    assert!(rendered.contains("\"total_bars\": 16"));
    assert!(rendered.contains("authentic|plagal|half|deceptive"));
    assert!(!rendered.contains("{{"));
}
