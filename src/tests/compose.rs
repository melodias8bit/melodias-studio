use super::builder;
use super::model::*;
use super::parse_compose_args;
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
    assert!((76..=96).contains(&calm.tempo_bpm));
    let driving = builder::template_for("epic dungeon boss battle", 16);
    assert_eq!((driving.meter.beats, driving.meter.beat_unit), (4, 4));
    assert!((120..=160).contains(&driving.tempo_bpm));
    let bright = builder::template_for("sunny summer pop parade", 16);
    assert_eq!((bright.meter.beats, bright.meter.beat_unit), (4, 4));
    assert!(parse_key(&bright.key).is_some_and(|key| !key.minor));
    assert!(parse_key(&driving.key).is_some_and(|key| key.minor));
    let bright_waltz = builder::template_for("calm sunny lullaby", 16);
    assert_eq!(
        (bright_waltz.meter.beats, bright_waltz.meter.beat_unit),
        (3, 4)
    );
    assert!(parse_key(&bright_waltz.key).is_some_and(|key| !key.minor));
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
        "sunny summer pop parade",
        "uplifting festival anthem",
        "cheerful wedding dance",
        "midnight graveyard doom march",
        "calm sunny lullaby",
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
fn the_long_render_covers_the_target_length() {
    let comp = builder::template_for("pixel tavern dance", 16);
    for target in [5u32, 60, 210] {
        let pcm = render::render_long(
            &comp,
            render::SAMPLE_RATE,
            target,
            render::Mix::BALANCED,
            render::Timbre::CHIPTUNE,
        );
        assert_eq!(pcm.len(), target as usize * render::SAMPLE_RATE as usize);
        assert!(pcm.iter().any(|sample| *sample != 0));
    }
}

#[test]
fn the_long_render_is_deterministic() {
    let comp = builder::template_for("pixel tavern dance", 16);
    let timbre = render::Timbre::for_prompt("pixel tavern dance");
    let first = render::render_long(
        &comp,
        render::SAMPLE_RATE,
        60,
        render::Mix::BALANCED,
        timbre,
    );
    let second = render::render_long(
        &comp,
        render::SAMPLE_RATE,
        60,
        render::Mix::BALANCED,
        timbre,
    );
    assert_eq!(first, second);
}

#[test]
fn candidate_mixes_cycle_and_differ() {
    let comp = builder::template_for("pixel tavern dance", 16);
    let timbre = render::Timbre::for_prompt("pixel tavern dance");
    assert_eq!(render::Mix::PRESET_COUNT, 4);
    assert_eq!(
        render::Mix::for_candidate(0),
        render::Mix::for_candidate(render::Mix::PRESET_COUNT)
    );
    let base = render::render_long(
        &comp,
        render::SAMPLE_RATE,
        30,
        render::Mix::for_candidate(0),
        timbre,
    );
    let other = render::render_long(
        &comp,
        render::SAMPLE_RATE,
        30,
        render::Mix::for_candidate(1),
        timbre,
    );
    assert_eq!(base.len(), other.len());
    assert_ne!(base, other);
}

#[test]
fn vibe_timbres_are_deterministic_and_distinct() {
    let calm = render::Timbre::for_prompt("quiet moss garden");
    assert!(!calm.free);
    assert_eq!(calm, render::Timbre::for_prompt("quiet moss garden"));
    let driving = render::Timbre::for_prompt("epic dungeon boss battle");
    let bright = render::Timbre::for_prompt("sunny summer pop parade");
    assert_ne!(calm.bass, driving.bass);
    assert_ne!(driving, bright);
    assert_eq!(render::Timbre::CHIPTUNE.lead, render::LeadWave::Square);
    let free = calm.free();
    assert!(free.free);
    assert_eq!(free.lead, calm.lead);
    assert_eq!(free.bass, calm.bass);
}

#[test]
fn free_rendering_differs_from_chip_but_stays_deterministic() {
    let comp = builder::template_for("pixel tavern dance", 16);
    let timbre = render::Timbre::for_prompt("pixel tavern dance");
    let dry = render::render_long(
        &comp,
        render::SAMPLE_RATE,
        30,
        render::Mix::BALANCED,
        timbre,
    );
    let free = render::render_long(
        &comp,
        render::SAMPLE_RATE,
        30,
        render::Mix::BALANCED,
        timbre.free(),
    );
    assert_eq!(dry.len(), free.len());
    assert_ne!(dry, free);
    let again = render::render_long(
        &comp,
        render::SAMPLE_RATE,
        30,
        render::Mix::BALANCED,
        timbre.free(),
    );
    assert_eq!(free, again);
}

#[test]
fn different_vibes_render_different_songs() {
    // The user-facing variety contract: two far-apart vibes must differ in
    // character (mode, meter, tempo, timbre), not just in motif contour.
    let epic = builder::template_for("epic 8bit battle theme", 16);
    let lofi = builder::template_for("lofi chill study music", 16);
    let pop = builder::template_for("sunny summer pop parade", 16);
    assert!(parse_key(&epic.key).is_some_and(|key| key.minor));
    assert!(parse_key(&lofi.key).is_some_and(|key| key.minor));
    assert!(parse_key(&pop.key).is_some_and(|key| !key.minor));
    assert_eq!((epic.meter.beats, epic.meter.beat_unit), (4, 4));
    assert_eq!((lofi.meter.beats, lofi.meter.beat_unit), (3, 4));
    assert_ne!(epic.chords, pop.chords);
    for (vibe, comp) in [
        ("epic 8bit battle theme", &epic),
        ("lofi chill study music", &lofi),
        ("sunny summer pop parade", &pop),
    ] {
        let pcm = render::render_long(
            comp,
            render::SAMPLE_RATE,
            30,
            render::Mix::BALANCED,
            render::Timbre::for_prompt(vibe),
        );
        assert_eq!(pcm.len(), 30 * render::SAMPLE_RATE as usize);
    }
    let render = |vibe: &str, comp: &Composition| {
        render::render_long(
            comp,
            render::SAMPLE_RATE,
            30,
            render::Mix::BALANCED,
            render::Timbre::for_prompt(vibe),
        )
    };
    assert_ne!(
        render("epic 8bit battle theme", &epic),
        render("lofi chill study music", &lofi)
    );
    assert_ne!(
        render("epic 8bit battle theme", &epic),
        render("sunny summer pop parade", &pop)
    );
}

#[test]
fn a_custom_mix_changes_the_balance() {
    let comp = builder::template_for("pixel tavern dance", 16);
    let plain = render::render_pcm(&comp, render::SAMPLE_RATE);
    let lead_only = render::render_pcm_with_mix(
        &comp,
        render::SAMPLE_RATE,
        render::Mix {
            lead: 1.0,
            bass: 0.0,
            drums: 0.0,
        },
    );
    assert_eq!(plain.len(), lead_only.len());
    assert_ne!(plain, lead_only);
}

#[test]
#[ignore = "needs ffmpeg and ffprobe on PATH"]
fn a_code_song_renders_drafts_and_a_mastered_mp3() {
    // What `melodias compose --song` (and `make code-audio`) writes: four
    // full-length mix drafts plus the selected mix mastered to MP3, both in
    // chiptune and in free rendering.
    for (suffix, free) in [("song", false), ("free", true)] {
        let dir =
            std::env::temp_dir().join(format!("melodias-code-{suffix}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let comp = builder::template_for("pixel tavern dance", 16);
        let report = validate::validate(&comp);
        assert!(report.is_clean());
        let cfg = crate::config::Config::from_env();
        super::write_song(super::SongRequest {
            cfg: &cfg,
            dir: &dir,
            composition: &comp,
            report: &report,
            mode: "template",
            sec: 60,
            preset: 1,
            free,
        })
        .unwrap();
        for name in [
            "composition.json",
            "composition.mid",
            "draft-01.wav",
            "draft-02.wav",
            "draft-03.wav",
            "draft-04.wav",
            "take.wav",
            "master.wav",
            "audio.mp3",
            "meta.json",
            "work/validation.json",
        ] {
            assert!(dir.join(name).is_file(), "{name} is missing");
        }
        let meta: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("meta.json")).unwrap()).unwrap();
        assert_eq!(meta["backend"], "code");
        assert_eq!(meta["song"], true);
        assert_eq!(meta["sec"], 60);
        assert_eq!(meta["mix"], 2);
        assert_eq!(meta["free"], free);
        assert_eq!(meta["files"]["drafts"].as_array().unwrap().len(), 4);
        let secs = crate::media::duration_secs(&dir.join("audio.mp3")).unwrap();
        assert!((secs - 60.0).abs() < 1.0, "mastered song is {secs:.2} s");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn compose_args(flags: &[&str]) -> Vec<String> {
    flags.iter().map(|flag| flag.to_string()).collect()
}

#[test]
fn compose_flags_default_to_a_short_loop() {
    let parsed = parse_compose_args(&compose_args(&["haunted music box waltz"])).unwrap();
    assert_eq!(parsed.prompt.as_deref(), Some("haunted music box waltz"));
    assert_eq!(parsed.bars, 16);
    assert!(!parsed.song);
    assert_eq!(parsed.sec, None);
    assert_eq!(parsed.mix, 0);
    assert!(!parsed.free);
    assert_eq!(parsed.from, None);
    assert_eq!(parsed.out, None);
}

#[test]
fn compose_song_flags_parse() {
    let parsed = parse_compose_args(&compose_args(&[
        "epic battle",
        "--song",
        "--sec",
        "60",
        "--mix",
        "2",
        "--bars",
        "8",
        "--out",
        "/tmp/song",
    ]))
    .unwrap();
    assert!(parsed.song);
    assert_eq!(parsed.sec, Some(60));
    assert_eq!(parsed.mix, 2);
    assert_eq!(parsed.bars, 8);
    assert_eq!(parsed.out.as_deref(), Some("/tmp/song"));
}

#[test]
fn compose_free_flag_needs_a_song() {
    let parsed = parse_compose_args(&compose_args(&["epic battle", "--song", "--free"])).unwrap();
    assert!(parsed.song);
    assert!(parsed.free);
    let error = format!(
        "{:#}",
        parse_compose_args(&compose_args(&["epic battle", "--free"])).unwrap_err()
    );
    assert!(error.contains("--free needs --song"), "{error}");
}

#[test]
fn compose_flags_reject_bad_values() {
    for flags in [
        vec!["--song", "--sec"],
        vec!["--sec", "ten"],
        vec!["--mix", "-1"],
        vec!["--bars", "x"],
        vec!["--unknown"],
        vec!["one", "two"],
    ] {
        let error = format!(
            "{:#}",
            parse_compose_args(&compose_args(&flags)).unwrap_err()
        );
        assert!(
            error.contains("usage: melodias compose") || error.contains("invalid"),
            "{flags:?}: {error}"
        );
    }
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
fn the_harmony_prompt_names_the_bar_count() {
    let rendered = crate::prompts::compose_harmony(16);
    assert!(rendered.contains("\"total_bars\": 16"));
    assert!(!rendered.contains("{{"));
    let motif = crate::prompts::compose_motif();
    assert!(motif.contains("start_midi"));
    assert!(!motif.contains("{{"));
}

#[test]
fn a_harmony_fits_the_reply_budget_with_room_to_spare() {
    // The structured calls send taste, not notes: a 16-bar harmony stays
    // near 1 KB, so the reply budget must exceed its byte size even at a
    // pessimistic one token per char.
    let compact = serde_json::to_string(&harmony_16()).unwrap();
    assert!(compact.len() as u32 <= builder::COMPOSE_MAX_TOKENS);
}

#[test]
fn the_harmony_example_realizes_clean() {
    // The few-shot example in compose_harmony.md must itself realize to a
    // clean (motif-less) composition, or it teaches violations. Parsed from
    // the file so the two cannot drift.
    let md = include_str!("../prompts/compose_harmony.md");
    let marker = "Minimal valid example";
    let at = md.find(marker).expect("prompt lost its example");
    let json: &str = md[at..].find('{').map(|i| md[at + i..].trim()).unwrap();
    let harmony: Harmony = serde_json::from_str(json).expect("example is not JSON");
    let comp = builder::realize_harmony(&harmony).expect("example does not realize");
    let report = validate::validate(&comp);
    let findings: Vec<_> = report
        .findings
        .iter()
        .filter(|finding| finding.rule != "motif")
        .collect();
    assert!(findings.is_empty(), "example fails: {:?}", findings);
}

#[test]
fn the_repair_prompt_carries_every_past_failure() {
    // Regression test for repair oscillation: fixing the fit must not
    // reintroduce a shape error, so every round travels in the prompt.
    let prompt = builder::repair_prompt(
        "base",
        &[
            "round one failed".to_string(),
            "round two failed".to_string(),
        ],
    );
    assert!(prompt.starts_with("base"));
    assert!(prompt.contains("round one failed"));
    assert!(prompt.contains("round two failed"));
    assert!(prompt.contains("ALL of these"));
    assert!(prompt.contains("SMALLEST"));
}

// ---------------------------------------------------------------------------
// Realization
// ---------------------------------------------------------------------------

/// A valid 16-bar taste harmony: intro, A, B and outro with V-I closings
/// and lead voices in A and B for the restatement.
fn harmony_16() -> Harmony {
    let sections = ["intro", "A", "B", "outro"];
    let chords = [
        (9u8, ChordQuality::Minor),
        (5, ChordQuality::Major),
        (2, ChordQuality::Minor),
        (4, ChordQuality::Dominant7),
        (9, ChordQuality::Minor),
        (2, ChordQuality::Minor),
        (4, ChordQuality::Dominant7),
        (9, ChordQuality::Minor),
        (9, ChordQuality::Minor),
        (2, ChordQuality::Minor),
        (4, ChordQuality::Dominant7),
        (9, ChordQuality::Minor),
        (5, ChordQuality::Major),
        (2, ChordQuality::Minor),
        (4, ChordQuality::Dominant7),
        (9, ChordQuality::Minor),
    ];
    Harmony {
        title: "test battle".to_string(),
        key: "Am".to_string(),
        tempo_bpm: 147,
        meter: Meter {
            beats: 4,
            beat_unit: 4,
        },
        total_bars: 16,
        sections: sections
            .iter()
            .enumerate()
            .map(|(index, name)| Section {
                name: name.to_string(),
                start_bar: (index as u32) * 4,
                bar_count: 4,
                energy: 70,
                texture: Texture::Normal,
                cadence: Some(if index == 0 {
                    Cadence::Half
                } else {
                    Cadence::Authentic
                }),
            })
            .collect(),
        progression: chords
            .iter()
            .enumerate()
            .map(|(bar, (root, quality))| HarmonyChord {
                bar: bar as u32,
                root: *root,
                quality: *quality,
            })
            .collect(),
        arrangement: sections
            .iter()
            .map(|name| SectionVoices {
                section: name.to_string(),
                voices: vec![Track::Lead, Track::Bass, Track::Drums],
            })
            .collect(),
    }
}

fn test_motif() -> Motif {
    // Stated in A (bars 4-5, Am then Dm): every note is a chord tone at
    // offset 0, and the 64 downbeat breaks the parallel with bar 3
    // (filler E at 64 over bass 40). Restated +12 in B, up-beat free.
    // Exactly two bars: shorter would leave filler inside the validator
    // window, longer would spill past it.
    Motif {
        start_midi: 64,
        intervals: vec![-4, 4, 5, -7, 3, 4, -4],
    }
}

fn realized_16() -> Composition {
    let mut comp = builder::realize_harmony(&harmony_16()).expect("valid harmony must realize");
    builder::realize_melody(&mut comp, &test_motif()).expect("valid motif must realize");
    comp
}

#[test]
fn realization_renders_a_clean_16_bar_loop() {
    let comp = realized_16();
    assert_eq!(comp.total_bars, 16);
    assert_eq!(comp.chords.len(), 16);
    let report = validate::validate(&comp);
    assert!(report.is_clean(), "realized: {:?}", report.findings);
    assert_eq!(report.passed.len(), 7);
}

#[test]
fn realization_plays_root_bass_and_varied_motif() {
    let comp = realized_16();
    // Bass is always the root on the beat: 36 + root, beat quarters.
    for note in &comp.bass {
        let chord = comp.chord_at(note.tick).expect("bass outside any chord");
        assert_eq!(note.midi, 36 + chord.root);
        assert_eq!(note.tick % 480, 0);
    }
    // The restatement restates the motif a full section later, transposed.
    let rest_tick = 8 * 1920;
    let first = comp
        .lead
        .iter()
        .find(|note| note.tick == rest_tick)
        .expect("no restatement");
    assert_ne!(first.midi, 69, "restatement must vary the start pitch");
    assert!((55..=88).contains(&first.midi));
}

#[test]
fn realization_rejects_a_zero_bar_section() {
    let mut harmony = harmony_16();
    harmony.sections[2].bar_count = 0;
    let error = format!("{:#}", builder::realize_harmony(&harmony).unwrap_err());
    assert!(error.contains("zero bars"), "{error}");
}

#[test]
fn realization_rejects_a_section_shorter_than_its_closing() {
    let mut harmony = harmony_16();
    harmony.sections[0].bar_count = 1;
    harmony.sections[0].cadence = Some(Cadence::Authentic);
    let error = format!("{:#}", builder::realize_harmony(&harmony).unwrap_err());
    assert!(error.contains("too short"), "{error}");
}

#[test]
fn realization_rejects_a_bad_key() {
    let mut harmony = harmony_16();
    harmony.key = "Hm".to_string();
    assert!(builder::realize_harmony(&harmony).is_err());
}

#[test]
fn realization_rejects_a_short_progression() {
    let mut harmony = harmony_16();
    harmony.progression.pop();
    let error = format!("{:#}", builder::realize_harmony(&harmony).unwrap_err());
    assert!(error.contains("every bar 0-15 in order"), "{error}");
}

#[test]
fn realization_rejects_a_misaligned_bar() {
    let mut harmony = harmony_16();
    harmony.progression[4].bar = 3;
    let error = format!("{:#}", builder::realize_harmony(&harmony).unwrap_err());
    assert!(error.contains("every bar 0-15 in order"), "{error}");
}

#[test]
fn realization_rejects_a_voiceless_lead() {
    let mut harmony = harmony_16();
    for entry in &mut harmony.arrangement {
        entry.voices.retain(|voice| *voice != Track::Lead);
    }
    let error = format!("{:#}", builder::realize_harmony(&harmony).unwrap_err());
    assert!(error.contains("lead voice"), "{error}");
}

#[test]
fn realization_rejects_a_missing_restatement_section() {
    let mut harmony = harmony_16();
    harmony.sections.retain(|s| s.name != "B");
    harmony.arrangement.retain(|e| e.section != "B");
    // Close the gap: outro moves to bars 8-12 so coverage stays valid and
    // only the restatement section is missing (A still states the motif).
    // Caught in the harmony stage, where the fix is an arrangement edit.
    for section in &mut harmony.sections {
        if section.name == "outro" {
            section.start_bar = 8;
        }
    }
    for entry in &mut harmony.arrangement {
        if entry.section == "outro" {
            entry.voices.retain(|voice| *voice != Track::Lead);
        }
    }
    harmony.total_bars = 12;
    // Drop out-of-range bars so coverage stays valid and only the restatement
    // section is missing.
    harmony.progression.retain(|c| c.bar < 12);
    let error = format!("{:#}", builder::realize_harmony(&harmony).unwrap_err());
    assert!(error.contains("restatement"), "{error}");
}

#[test]
fn realization_derives_quarters_from_intervals() {
    // The builder owns rhythm: N intervals always render N+1 quarters,
    // so there is no count for the model to get wrong.
    let motif = test_motif();
    assert_eq!(motif.intervals.len() + 1, 8);
    let mut comp = builder::realize_harmony(&harmony_16()).expect("harmony must realize");
    builder::realize_melody(&mut comp, &motif).expect("full motif must realize");
    let statement: Vec<_> = comp
        .lead
        .iter()
        .filter(|n| (4 * 1920..6 * 1920).contains(&n.tick))
        .collect();
    assert_eq!(statement.len(), 8);
    assert!(statement.windows(2).all(|w| w[1].tick - w[0].tick == 480));
}

#[test]
fn realization_rejects_an_unplaceable_motif() {
    // An 8-note motif that fits no transposition: a leap out of the lead
    // band wherever it starts.
    let mut comp = builder::realize_harmony(&harmony_16()).expect("harmony must realize");
    let motif = Motif {
        start_midi: 80,
        intervals: vec![1, 1, 1, 1, 1, 1, 20],
    };
    let error = format!(
        "{:#}",
        builder::realize_melody(&mut comp, &motif).unwrap_err()
    );
    assert!(error.contains("transposition"), "{error}");
}

#[test]
fn realization_steers_away_from_interior_parallels() {
    // Shift 0 fits every chord tone (Am then Dm) but walks a parallel fifth
    // into bar 5 (lead 64 to 57 down, bass 45 to 38 down, fifth to fifth).
    // The fitter must not place that shift: the finished loop has to
    // validate clean, with no parallel smuggled through the motif.
    let mut comp = builder::realize_harmony(&harmony_16()).expect("harmony must realize");
    let motif = Motif {
        start_midi: 64,
        intervals: vec![-4, 4, 5, -12, 5, 3, 4],
    };
    builder::realize_melody(&mut comp, &motif)
        .expect("motif must realize without an interior parallel");
    let report = validate::validate(&comp);
    assert!(report.is_clean(), "steered: {:?}", report.findings);
}

#[test]
fn realization_joint_solves_both_windows() {
    // The restatement window (G then Dm) differs from the statement's
    // (Am then Dm), and no statement candidate walk, exact or snapped, fits
    // it exactly: only solving both windows at once finds pitches legal in
    // each. Without the joint solve this motif dies with "restatement fits
    // nowhere later", the failure mode of the live runs.
    let mut harmony = harmony_16();
    harmony.progression[8].root = 7;
    harmony.progression[8].quality = ChordQuality::Major;
    let mut comp = builder::realize_harmony(&harmony).expect("harmony must realize");
    let motif = Motif {
        start_midi: 62,
        intervals: vec![4, -1, 2, -2, 1, -4, 4],
    };
    builder::realize_melody(&mut comp, &motif).expect("joint solve must place the motif");
    let report = validate::validate(&comp);
    assert!(report.is_clean(), "joint: {:?}", report.findings);
}

#[test]
fn realization_snaps_a_near_miss_to_chord_tones() {
    // Option B: a chromatic walk fits no transposition exactly, but every
    // leftover clash is within passing-tone reach, so the builder nudges the
    // notes in code instead of burning an LLM round. The realized loop must
    // validate clean, restatement included.
    let mut comp = builder::realize_harmony(&harmony_16()).expect("harmony must realize");
    let motif = Motif {
        start_midi: 60,
        intervals: vec![1, 1, 1, 1, 1, 1, 1],
    };
    builder::realize_melody(&mut comp, &motif).expect("near miss must snap");
    let report = validate::validate(&comp);
    assert!(report.is_clean(), "snapped: {:?}", report.findings);
}

#[test]
fn realization_reports_the_closest_transposition() {
    // The repair loop needs copy-paste fuel: the failure names the tried
    // shifts and every clashing note with its sounding chord, so fixing one
    // round cannot reintroduce another. Far-off motifs still fail loudly:
    // snaps cover passing-tone scale only, never rewrites.
    let mut comp = builder::realize_harmony(&harmony_16()).expect("harmony must realize");
    let motif = Motif {
        start_midi: 80,
        intervals: vec![1, 1, 1, 1, 1, 1, 20],
    };
    let error = format!(
        "{:#}",
        builder::realize_melody(&mut comp, &motif).unwrap_err()
    );
    assert!(error.contains("closest"), "{error}");
    assert!(error.contains("not in"), "{error}");
    assert!(error.contains("tried 17 transpositions"), "{error}");
    assert!(error.contains("transposition is exhausted"), "{error}");
    // More than one note clashes for a far-off motif: the message must list
    // every clash, not just the first, or the model plays whack-a-mole.
    assert!(error.contains("; note "), "{error}");
}

#[test]
fn realization_rejects_a_short_motif() {
    // Fewer notes than two bars would leave filler inside the validator's
    // motif window, so the builder refuses instead of guessing. The error
    // echoes the received notes and states the exact fix.
    let mut comp = builder::realize_harmony(&harmony_16()).expect("harmony must realize");
    let motif = Motif {
        start_midi: 69,
        intervals: vec![2; 6],
    };
    let error = format!(
        "{:#}",
        builder::realize_melody(&mut comp, &motif).unwrap_err()
    );
    assert!(error.contains("need exactly 8"), "{error}");
    assert!(error.contains("69, 71, 73, 75, 77, 79, 81"), "{error}");
    assert!(error.contains("add 1 more quarter note"), "{error}");
}

#[test]
fn realization_truncates_an_oversized_motif() {
    // Extra trailing notes are a mechanical miscount: the builder keeps the
    // opening walk and drops the rest in code instead of burning an LLM
    // repair round on counting. The first eight notes still rule.
    let mut comp = builder::realize_harmony(&harmony_16()).expect("harmony must realize");
    let motif = Motif {
        start_midi: 69,
        intervals: vec![2; 9],
    };
    builder::realize_melody(&mut comp, &motif).expect("oversized motif must truncate");
    let report = validate::validate(&comp);
    assert!(report.is_clean(), "truncated: {:?}", report.findings);
}

#[test]
fn closings_derive_the_exact_roots_from_the_key() {
    use super::model::{Cadence, parse_key};
    let minor = parse_key("Am").unwrap();
    assert_eq!(
        builder::closing_for(minor, Cadence::Authentic),
        vec![(4, ChordQuality::Dominant7), (9, ChordQuality::Minor)]
    );
    assert_eq!(
        builder::closing_for(minor, Cadence::Deceptive),
        vec![(4, ChordQuality::Major), (5, ChordQuality::Major)]
    );
    let major = parse_key("C").unwrap();
    assert_eq!(
        builder::closing_for(major, Cadence::Plagal),
        vec![(5, ChordQuality::Major), (0, ChordQuality::Major)]
    );
    assert_eq!(
        builder::closing_for(major, Cadence::Half),
        vec![(7, ChordQuality::Major)]
    );
}

#[test]
fn realization_tiers_drums_by_energy() {
    let mut harmony = harmony_16();
    harmony.sections[0].energy = 30;
    harmony.sections[1].energy = 70;
    harmony.sections[2].energy = 95;
    let comp = builder::realize_harmony(&harmony).expect("valid harmony must realize");
    let count = |bar: u32| {
        comp.drums
            .iter()
            .filter(|hit| hit.tick >= bar as u64 * 1920 && hit.tick < (bar + 1) as u64 * 1920)
            .count()
    };
    // Sparse quarter pattern, hats added, eighth hats; last bar is the fill.
    assert_eq!(count(0), 4);
    assert_eq!(count(4), 8);
    assert!(count(8) > count(4));
    assert!(count(11) > count(8));
    assert!(count(3) > count(0));
}
