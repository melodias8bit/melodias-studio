use super::*;

#[test]
fn glowing_eyes_are_sanitized() {
    let prompt = sanitize_eye_prompt("a girl with glowing red eyes in a forest");
    assert_eq!(prompt, "a girl with soft green eyes in a forest");
}

#[test]
fn glowing_pixel_eyes_are_sanitized() {
    let prompt = sanitize_eye_prompt(
        "Anime girl with glowing pixel eyes stands in a pixelated forest, 8-bit hues",
    );
    assert_eq!(
        prompt,
        "Anime girl with soft eyes stands in a pixelated forest, 8-bit hues"
    );
}

#[test]
fn image_extra_args_carry_seed_and_steps() {
    let prompt = with_extra_args("pixel art", 42, 12, "glowing eyes");
    assert!(prompt.starts_with("pixel art <sd_cpp_extra_args>"));
    assert!(prompt.contains("\"seed\":42"));
    assert!(prompt.contains("\"sample_steps\":12"));
    assert!(prompt.contains("\"negative_prompt\":\"glowing eyes\""));
    assert!(prompt.ends_with("</sd_cpp_extra_args>"));
}

#[test]
fn parses_youtube_json_even_with_a_fence() {
    let raw = "```json\n{\"title\":\"night drive\",\"intro\":\"Hello.\",\"hashtags\":[\"#8BitMusic\"]}\n```";
    let draft = parse_youtube(raw).unwrap();
    assert_eq!(draft.title, "night drive");
    assert_eq!(draft.intro, "Hello.");
    assert_eq!(draft.hashtags, vec!["#8BitMusic"]);
}

#[test]
fn parses_youtube_json_with_missing_keys() {
    let draft = parse_youtube("Here is your title: {\"title\": \"night drive\"} enjoy").unwrap();
    assert_eq!(draft.title, "night drive");
    assert!(draft.intro.is_empty());
    assert!(draft.hashtags.is_empty());
}

#[test]
fn parses_hashtags_given_as_one_string() {
    let draft =
        parse_youtube("{\"title\":\"night\",\"hashtags\":\"#8BitMusic, #ChillMusic #PixelArt\"}")
            .unwrap();
    assert_eq!(
        draft.hashtags,
        vec!["#8BitMusic", "#ChillMusic", "#PixelArt"]
    );
}

#[test]
fn rejects_an_empty_youtube_reply() {
    assert!(parse_youtube("no json here").is_err());
    assert!(parse_youtube("{}").is_err());
}

#[test]
fn parses_youtube_json_with_raw_controls_inside_strings() {
    let raw =
        "{\"title\":\"night\ndrive\",\"intro\":\"soft\tlullaby\",\"hashtags\":[\"#8BitMusic\"]}";
    let draft = parse_youtube(raw).unwrap();
    assert_eq!(draft.title, "night drive");
    assert_eq!(draft.intro, "soft lullaby");
    assert_eq!(draft.hashtags, vec!["#8BitMusic"]);
}

#[test]
fn sanitizer_keeps_structure_and_escapes() {
    let cleaned = sanitize_json_controls("{\"a\":\"x\\n\\\"y\"}\n{\"b\":1}");
    assert_eq!(cleaned, "{\"a\":\"x\\n\\\"y\"}\n{\"b\":1}");
}

#[test]
fn full_section_headers_make_a_valid_arrangement() {
    let text = "TEMPO AND RHYTHM\nSlow.\nLEAD\nFlute.\nRHYTHM SECTION\nSoft bass.\nLAYERS\nPads.\nHARMONY\nGentle.\nARRANGEMENT\nSparse.\nPRODUCTION\nMellow.\nSTRUCTURE\n[End]";
    assert!(valid_audio_arrangement(text));
}

#[test]
fn a_partial_arrangement_falls_back_to_the_template() {
    assert!(!valid_audio_arrangement(
        "TEMPO AND RHYTHM\nSlow.\nLEAD\nFlute."
    ));
    assert!(!valid_audio_arrangement(""));
}

#[test]
fn the_common_arrangment_typo_still_counts_as_full() {
    let text = "TEMPO AND RHYTHM\nSlow.\nLEAD\nFlute.\nRHYTHM SECTION\nSoft bass.\nLAYERS\nPads.\nHARMONY\nGentle.\nARRANGMENT\nSparse.\nPRODUCTION\nMellow.\nSTRUCTURE\n[End]";
    assert!(valid_audio_arrangement(text));
}

fn agent_fixtures() -> AgentOutputs {
    AgentOutputs {
        harmony: "KEY\nA minor, aeolian.\nPROGRESSION\nA: | Am | Dm | E7 | Am |.\nCADENCES\nAuthentic into the climax, half into the break.".to_string(),
        melody: "MOTIF\nE5 G5 A5 G5 over two bars.\nRANGE\nA4 to C6.\nPHRASING\nCall-and-response, varied by inversion in B.".to_string(),
        rhythm: "METER AND TEMPO\n3/4 at 90 BPM.\nPATTERNS\nSoft felt pulse, shaker on 2 and 3.\nBREAKS\nDrums drop, motif alone.".to_string(),
        production: "TEXTURE\nSparse intro, normal A, full B.\nENERGY CURVE\nWarmest return at 75 percent.\nTRANSITIONS\nNear-silence break before the climax.".to_string(),
    }
}

#[test]
fn agent_prompts_carry_the_vibe_and_their_own_theory() {
    let style = "8-bit chiptune";
    let vibe = "haunted music box waltz";
    for (rendered, marker) in [
        (crate::prompts::audio_agent_harmony(style, vibe), "CADENCES"),
        (crate::prompts::audio_agent_melody(style, vibe), "MOTIF"),
        (
            crate::prompts::audio_agent_rhythm(style, vibe),
            "METER AND TEMPO",
        ),
        (
            crate::prompts::audio_agent_production(style, vibe),
            "ENERGY CURVE",
        ),
        (
            crate::prompts::audio_agent_orchestrator(style, vibe),
            "TEMPO AND RHYTHM",
        ),
    ] {
        assert!(rendered.contains(style), "agent prompt lost the style");
        assert!(rendered.contains(vibe), "agent prompt lost the vibe");
        assert!(rendered.contains(marker), "agent prompt lost {marker}");
        assert!(!rendered.contains("{{"), "agent prompt has leftovers");
    }
}

#[test]
fn the_orchestrator_sees_every_specialist_plan() {
    let agents = agent_fixtures();
    let user = orchestrator_user("haunted music box waltz", &agents);
    assert!(user.contains("haunted music box waltz"));
    assert!(user.contains("A minor, aeolian"));
    assert!(user.contains("E5 G5 A5 G5"));
    assert!(user.contains("3/4 at 90 BPM"));
    assert!(user.contains("Warmest return at 75 percent"));
}

#[test]
fn the_waltz_shape_passes_the_header_gate() {
    // The documented haunted-waltz example: 3/4 meter, Roman numerals,
    // declared cadences. The gate cannot hear harmony, but it guarantees
    // the orchestrator kept the 8-header contract the prompt wraps.
    let merged = "TEMPO AND RHYTHM\nA haunted music box waltz in 3/4 at 90 BPM with a soft felt pulse.\nLEAD\nA four-bar box motif E5 G5 A5 G5 in A minor, varied by inversion in B.\nRHYTHM SECTION\nShaker on beats 2 and 3, soft bass on beat 1, no kick.\nLAYERS\nSparse intro with the motif alone, normal A, full B with pads.\nHARMONY\nA: | Am | Dm | E7 | Am |, B: | F | Dm | Bdim | E7 |, authentic cadence into the climax.\nARRANGEMENT\nCall-and-response between lead and glockenspiel layer across A and B.\nPRODUCTION\nNear-silence break before the warmest return at 75 percent, resolved outro with box decay.\nSTRUCTURE\nIntro, A, B, break, climax, outro.";
    assert!(valid_audio_arrangement(merged));
    assert!(merged.contains("3/4"));
    assert!(merged.contains("| Am | Dm | E7 | Am |"));
}

fn take(reference: Option<&str>) -> AudioRequest<'_> {
    AudioRequest {
        prompt: "epic 8-bit finale",
        reference,
        seed: 42,
        duration_sec: 60,
        steps: 16,
        sampler: "euler",
    }
}

#[test]
fn the_audio_body_omits_reference_audio_for_a_vibe_only_take() {
    let cfg = Config::from_env();
    let body = audio_body(&cfg, &take(None));
    let options = &body["request"]["options"];
    assert!(options.get("reference_audio").is_none());
    assert_eq!(body["request"]["route"], "text2music");
    assert_eq!(body["request"]["text"], "epic 8-bit finale");
    assert_eq!(body["request"]["seed"], 42);
    assert_eq!(body["request"]["num_inference_steps"], 16);
    assert_eq!(options["duration_sec"], 60);
    assert_eq!(options["sampler_mode"], "euler");
    assert_eq!(
        options["negative_prompt"].as_str(),
        Some(cfg.audio_negative_prompt.as_str())
    );
}

#[test]
fn the_audio_body_adds_reference_audio_only_when_it_exists() {
    let cfg = Config::from_env();
    let body = audio_body(&cfg, &take(Some("/models/ref/epic.wav")));
    assert_eq!(
        body["request"]["options"]["reference_audio"],
        "/models/ref/epic.wav"
    );
    let empty = audio_body(&cfg, &take(Some("  ")));
    assert!(empty["request"]["options"].get("reference_audio").is_none());
}

#[test]
fn an_explicit_composition_is_sent_verbatim() {
    assert_eq!(
        image_composition_value("two anime characters in a snowy shrine"),
        "two anime characters in a snowy shrine"
    );
}

#[test]
fn auto_composition_draws_from_the_known_options() {
    use crate::prompts::image_compositions;
    for configured in ["auto", "AUTO", "", "   "] {
        let picked = image_composition_value(configured);
        assert!(
            image_compositions().contains(&picked.as_str()),
            "unexpected composition for {configured:?}: {picked:?}"
        );
    }
}

#[test]
fn sections_match_the_orchestrator_contract() {
    use crate::prompts::{audio_agent_orchestrator, audio_sections};
    let system = audio_agent_orchestrator("8-bit chiptune", "epic finale");
    for section in audio_sections() {
        assert!(
            system
                .to_ascii_uppercase()
                .contains(&section.to_ascii_uppercase()),
            "orchestrator prompt lost section {section}"
        );
    }
}
