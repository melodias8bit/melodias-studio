use super::*;

#[test]
fn calm_vibes_pick_bokeh_and_a_soft_zoom() {
    let chosen = choose("chill pastoral lullaby", "auto", "", None).unwrap();
    assert_eq!(chosen.preset.name, "calm");
    assert_eq!(chosen.preset.particles, "bokeh");
    assert_eq!(chosen.preset.zoom, Zoom::Subtle);
    assert_eq!(chosen.preset.waveform, Waveform::Line);
    assert_eq!(
        chosen.reason,
        "matched calm keywords: chill, lullaby, pastoral"
    );
}

#[test]
fn driving_vibes_pick_sparks_and_a_strong_zoom() {
    let chosen = choose("epic boss battle", "auto", "", None).unwrap();
    assert_eq!(chosen.preset.name, "driving");
    assert_eq!(chosen.preset.particles, "sparks");
    assert_eq!(chosen.preset.zoom, Zoom::Strong);
    assert_eq!(chosen.preset.waveform, Waveform::Mirror);
    assert!(chosen.reason.contains("battle"));
}

#[test]
fn cinematic_vibes_pick_both_and_a_strong_zoom() {
    let chosen = choose("cinematic space journey", "auto", "", None).unwrap();
    assert_eq!(chosen.preset.name, "cinematic");
    assert_eq!(chosen.preset.particles, "both");
    assert_eq!(chosen.preset.zoom, Zoom::Strong);
    assert_eq!(chosen.preset.waveform, Waveform::Line);
    assert!(chosen.reason.contains("cinematic"));
}

#[test]
fn unknown_vibes_keep_the_classic_look() {
    let chosen = choose("untitled sketch", "auto", "", None).unwrap();
    assert_eq!(chosen.preset.name, "classic");
    assert_eq!(chosen.preset.particles, "both");
    assert_eq!(chosen.preset.zoom, Zoom::Medium);
    assert_eq!(chosen.preset.waveform, Waveform::Line);
    assert_eq!(chosen.reason, "no preset keywords matched; classic look");
}

#[test]
fn the_highest_keyword_count_wins() {
    let chosen = choose("calm chill lullaby battle", "auto", "", None).unwrap();
    assert_eq!(chosen.preset.name, "calm");
    let tie = choose("calm battle", "auto", "", None).unwrap();
    assert_eq!(tie.preset.name, "driving");
}

#[test]
fn an_explicit_preset_beats_the_keywords() {
    let chosen = choose("epic battle", "cinematic", "", None).unwrap();
    assert_eq!(chosen.preset.name, "cinematic");
    assert_eq!(chosen.reason, "ASSEMBLY_PRESET=cinematic");
}

#[test]
fn an_explicit_particle_override_still_wins() {
    let chosen = choose("chill lullaby", "classic", "sparks", None).unwrap();
    assert_eq!(chosen.preset.name, "classic");
    assert_eq!(chosen.preset.particles, "sparks");
    assert_eq!(chosen.preset.zoom, Zoom::Medium);
    assert_eq!(chosen.preset.waveform, Waveform::Line);
    assert!(chosen.reason.contains("VIDEO_PARTICLES=sparks override"));
    assert!(chosen.reason.contains("ASSEMBLY_PRESET=classic"));
}

#[test]
fn a_stored_preset_is_reused_on_a_rerender() {
    let chosen = choose("epic battle", "auto", "", Some("calm")).unwrap();
    assert_eq!(chosen.preset.name, "calm");
    assert_eq!(chosen.reason, "reusing stored preset calm");
}

#[test]
fn an_invalid_stored_preset_is_ignored() {
    let chosen = choose("epic battle", "auto", "", Some("broken")).unwrap();
    assert_eq!(chosen.preset.name, "driving");
}

#[test]
fn the_reason_names_the_matched_keywords() {
    let chosen = choose("soft rain and a quiet village", "auto", "", None).unwrap();
    assert!(chosen.reason.starts_with("matched calm keywords:"));
    assert!(chosen.reason.contains("rain"));
    assert!(chosen.reason.contains("village"));
}

#[test]
fn invalid_preset_names_the_accepted_values() {
    let error = choose("", "neon", "", None).unwrap_err().to_string();
    assert!(error.contains("auto, classic, calm, driving or cinematic"));
    assert!(error.contains("neon"));
}

#[test]
fn parses_the_particle_option() {
    assert_eq!(particles("both").unwrap(), "both");
    assert_eq!(particles("BOKEH").unwrap(), "bokeh");
    assert_eq!(particles(" sparks ").unwrap(), "sparks");
    assert_eq!(particles("").unwrap(), "both");
    assert!(particles("neon").is_err());
}
