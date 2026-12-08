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
    for configured in ["auto", "AUTO", "", "   "] {
        let picked = image_composition_value(configured);
        assert!(
            IMAGE_COMPOSITIONS.contains(&picked.as_str()),
            "unexpected composition for {configured:?}: {picked:?}"
        );
    }
}
