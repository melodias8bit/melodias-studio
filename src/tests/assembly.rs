use super::*;

fn choose_auto(vibe: &str) -> Preset {
    choose(vibe, "auto", "both").unwrap()
}

#[test]
fn calm_vibes_pick_the_calm_preset() {
    let preset = choose_auto("chill pastoral village lullaby");
    assert_eq!(preset.id, "calm");
    assert_eq!(preset.particles, "bokeh");
    assert_eq!(preset.zoom, 0.04);
    assert_eq!(preset.waveform, "p2p");
}

#[test]
fn driving_vibes_pick_the_driving_preset() {
    let preset = choose_auto("epic 8bit battle theme");
    assert_eq!(preset.id, "driving");
    assert_eq!(preset.particles, "sparks");
    assert_eq!(preset.zoom, 0.12);
    assert_eq!(preset.waveform, "bars");
}

#[test]
fn unmatched_vibes_fall_back_to_standard() {
    let preset = choose_auto("abstract geometric texture");
    assert_eq!(preset.id, "standard");
    assert_eq!(preset.particles, "both");
    assert_eq!(preset.zoom, 0.08);
    assert_eq!(preset.waveform, "cline");
    assert!(preset.reason.contains("standard fallback"));
}

#[test]
fn the_earliest_keyword_wins() {
    let calm_first = choose_auto("gentle chase through a storm");
    assert_eq!(calm_first.id, "calm");
    assert!(calm_first.reason.contains("gentle"));

    let driving_first = choose_auto("epic calm meadow");
    assert_eq!(driving_first.id, "driving");
    assert!(driving_first.reason.contains("epic"));
}

#[test]
fn the_reason_records_the_matched_keyword() {
    let preset = choose_auto("slow nostalgic piano");
    assert_eq!(preset.id, "calm");
    assert_eq!(preset.reason, "vibe keyword 'slow'");
}

#[test]
fn the_reason_expands_a_stem_to_the_whole_word() {
    let preset = choose_auto("energetic festival");
    assert_eq!(preset.id, "driving");
    assert_eq!(preset.reason, "vibe keyword 'energetic'");
}

#[test]
fn an_explicit_preset_overrides_the_vibe() {
    let preset = choose("epic battle", "calm", "both").unwrap();
    assert_eq!(preset.id, "calm");
    assert_eq!(preset.particles, "bokeh");
    assert_eq!(preset.reason, "ASSEMBLY_PRESET=calm");
}

#[test]
fn the_setting_is_trimmed_and_case_insensitive() {
    let preset = choose("epic battle", "  CALM  ", "both").unwrap();
    assert_eq!(preset.id, "calm");
    assert_eq!(preset.reason, "ASSEMBLY_PRESET=calm");
}

#[test]
fn manual_mode_defaults_to_both_particles() {
    let preset = choose("anything", "manual", "").unwrap();
    assert_eq!(preset.particles, "both");
    assert_eq!(preset.reason, "manual mode: VIDEO_PARTICLES=both");
}

#[test]
fn manual_mode_keeps_the_configured_particles() {
    let preset = choose("epic battle", "manual", "sparks").unwrap();
    assert_eq!(preset.id, "manual");
    assert_eq!(preset.particles, "sparks");
    assert_eq!(preset.zoom, 0.08);
    assert_eq!(preset.waveform, "cline");
    assert!(preset.reason.contains("manual mode"));
    assert!(preset.reason.contains("VIDEO_PARTICLES=sparks"));
}

#[test]
fn manual_mode_still_validates_the_particles() {
    assert!(choose("anything", "manual", "neon").is_err());
}

#[test]
fn rejects_an_unknown_preset() {
    let error = choose("anything", "cinematic", "both").unwrap_err();
    assert!(error.to_string().contains("ASSEMBLY_PRESET"));
}

#[test]
fn a_preset_serializes_for_meta_json() {
    let value = serde_json::to_value(choose_auto("epic battle")).unwrap();
    assert_eq!(value["id"], "driving");
    assert_eq!(value["particles"], "sparks");
    assert_eq!(value["zoom"], 0.12);
    assert_eq!(value["waveform"], "bars");
    assert!(value["reason"].as_str().unwrap().contains("epic"));
}
