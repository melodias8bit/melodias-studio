use super::*;
use std::collections::HashSet;

#[test]
fn every_prompt_family_has_a_versioned_source_file() {
    let names: HashSet<&str> = PROMPT_FILES.iter().map(|(name, _)| *name).collect();
    assert!(
        names.len() >= 11,
        "a prompt family lost its file: {names:?}"
    );
    for (name, file) in PROMPT_FILES {
        let (version, body) = split_frontmatter(file);
        assert!(version >= 1, "{name} has no version");
        assert!(!body.trim().is_empty(), "{name} has an empty body");
    }
}

#[test]
fn placeholders_fill_without_leftovers() {
    let rendered = image_system("8-bit pixel art", "one anime character in a scene");
    assert!(rendered.contains("8-bit pixel art"));
    assert!(rendered.contains("one anime character in a scene"));
    assert!(!rendered.contains("{{"));

    let rendered = audio_wrapper(
        "epic finale",
        "8-bit chiptune",
        "LOUD MOTIF",
        Some("117 BPM"),
    );
    assert!(rendered.starts_with("epic finale, 8-bit chiptune instrumental track."));
    assert!(rendered.contains("DETAIL\n117 BPM"));
    assert!(!rendered.contains("{{"));

    let plain = audio_wrapper("epic finale", "8-bit chiptune", "LOUD MOTIF", Some("   "));
    assert!(!plain.contains("DETAIL"));
    assert!(plain.ends_with("LOUD MOTIF"));
}

#[test]
fn judge_templates_keep_their_json_shapes() {
    let review = judge_review("epic finale", 3, 3, "");
    assert!(review.contains("Brief: epic finale"));
    assert!(review.contains("\"must_fix\""));
    let reasoner = judge_reasoner("epic finale", "{\"best\":{}}", "");
    assert!(reasoner.contains("final judge"));
    assert!(reasoner.contains("\"verdict\":\"approve\""));
}

#[test]
fn semantic_template_names_the_scene_checks() {
    let rendered = image_semantic("volleyball final", "two players across a net", 3);
    assert!(rendered.contains("Brief: volleyball final"));
    assert!(rendered.contains("two players across a net"));
    assert!(rendered.contains("You will receive 3 generated thumbnails"));
    assert!(rendered.contains("object_position"));
}

#[test]
fn retry_table_matches_the_hardcoded_vocabulary() {
    let patches = retry_patches();
    assert!(!patches.is_empty());
    let mut keys = HashSet::new();
    for patch in patches {
        assert!(!patch.key.is_empty());
        assert!(keys.insert(patch.key), "duplicate patch key: {}", patch.key);
        assert!(!patch.codes.is_empty());
    }
    for code in [
        "IMG_PALETTE",
        "IMG_CONTRAST",
        "IMG_GLOW",
        "IMG_TEXT",
        "AUD_HIGHS",
        "AUD_CENTROID",
        "AUD_BUILD",
        "AUD_SILENCE",
        "AUD_REPEAT",
        "AUD_VARIETY",
    ] {
        assert!(
            patches.iter().any(|patch| patch.codes.contains(&code)),
            "{code} has no patch"
        );
    }
}

#[test]
fn calm_words_and_scenes_cover_the_known_vocabulary() {
    let calm = calm_words();
    assert!(calm.contains(&"chill"));
    assert!(calm.contains(&"lullaby"));
    assert_eq!(ref_scene("volcano"), super::ref_scenes()["volcano"]);
    assert!(ref_scene("volcano").contains("lava"));
    assert_eq!(ref_scene("lighthouse"), "a lighthouse scene");
}

#[test]
fn bright_words_switch_the_template_to_major() {
    assert!(bright_words().contains(&"sun"));
    assert!(bright_words().contains(&"pop"));
    assert!(is_bright("sunny summer pop parade"));
    assert!(is_bright("uplifting festival anthem"));
    assert!(!is_bright("epic dungeon boss battle"));
    assert!(!is_bright("quiet moss garden"));
    assert!(!is_bright("haunted music box waltz"));
}

#[test]
fn shorts_config_parses_with_sane_defaults() {
    let shorts = shorts();
    assert!(shorts.caption.contains("{{title}}"));
    assert!(shorts.caption.contains("{{tags}}"));
    assert_eq!(shorts.max_hashtags, 5);
    assert!(shorts.fallback_hashtags.contains(&"#chiptune".to_string()));
}

#[test]
fn versioned_data_files_cover_copy_and_gates() {
    assert_eq!(image_compositions().len(), 4);
    assert!(image_compositions().contains(&"one anime character in a scene"));
    assert_eq!(
        audio_sections(),
        &[
            "TEMPO AND RHYTHM",
            "LEAD",
            "RHYTHM SECTION",
            "LAYERS",
            "HARMONY",
            "ARRANGEMENT",
            "PRODUCTION",
            "STRUCTURE"
        ]
    );
    let eyes = eye_replacements();
    assert!(eyes.len() >= 11);
    assert!(eyes.contains(&("glowing red eyes", "soft green eyes")));
    let youtube = youtube_defaults();
    assert_eq!(youtube.title_max, 100);
    assert_eq!(youtube.title_fallback, "8-bit music");
    assert_eq!(youtube.min_hashtags, 6);
    assert_eq!(youtube.max_hashtags, 8);
    assert!(youtube.default_hashtags.contains(&"#8BitMusic".to_string()));
}

#[test]
fn versions_cover_every_family() {
    let versions = prompt_versions_json();
    let map = versions.as_object().unwrap();
    assert!(map.len() >= 15, "a prompt family lost its version: {map:?}");
    for (name, version) in map {
        let text = version.as_str().unwrap();
        assert!(text.starts_with('v'), "{name} version is not vN: {text}");
    }
    for name in [
        "audio_agent_harmony",
        "audio_agent_melody",
        "audio_agent_rhythm",
        "audio_agent_production",
        "audio_agent_orchestrator",
    ] {
        assert!(map.contains_key(name), "{name} has no recorded version");
    }
}
