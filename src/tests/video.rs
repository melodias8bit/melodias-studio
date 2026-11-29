use super::*;

#[test]
fn parses_the_particle_option() {
    assert_eq!(crate::assembly::particles("both").unwrap(), "both");
    assert_eq!(crate::assembly::particles("BOKEH").unwrap(), "bokeh");
    assert_eq!(crate::assembly::particles(" sparks ").unwrap(), "sparks");
    assert_eq!(crate::assembly::particles("").unwrap(), "both");
    assert!(crate::assembly::particles("neon").is_err());
}

#[test]
fn requires_the_overlays_of_the_selected_particles() {
    assert!(required_overlays("bokeh").contains(&"particles-bokeh.mp4"));
    assert!(!required_overlays("bokeh").contains(&"particles-sparks.mp4"));
    assert!(required_overlays("sparks").contains(&"particles-sparks.mp4"));
    assert!(!required_overlays("sparks").contains(&"particles-bokeh.mp4"));
    assert_eq!(required_overlays("both").len(), 3);
}

#[test]
fn resolves_a_relative_render_output_against_the_caller() {
    let abs = std::path::Path::new("/tmp/run/work/video-remotion.mp4");
    assert_eq!(absolute(abs).unwrap(), abs);
    let relative = std::path::Path::new("output/anime/work/video-remotion.mp4");
    let resolved = absolute(relative).unwrap();
    assert!(resolved.is_absolute());
    assert!(resolved.ends_with(relative));
}

#[test]
fn video_meta_records_the_preset_beside_renderer_and_particles() {
    let rendered = Rendered {
        file: PathBuf::from("output/demo/video.mp4"),
        renderer: "remotion",
        chosen: crate::assembly::Chosen {
            preset: crate::assembly::CALM,
            reason: "matched calm keywords: lullaby".to_string(),
        },
    };
    let meta = rendered.meta(1920, 1080);
    assert_eq!(meta["renderer"], "remotion");
    assert_eq!(meta["particles"], "bokeh");
    assert_eq!(meta["preset"], "calm");
    assert_eq!(meta["preset_reason"], "matched calm keywords: lullaby");
    assert_eq!(meta["zoom"], "subtle");
    assert_eq!(meta["waveform"], "line");
}

#[test]
fn video_meta_keeps_the_existing_keys() {
    let rendered = Rendered {
        file: PathBuf::from("output/demo/video.mp4"),
        renderer: "ffmpeg",
        chosen: crate::assembly::Chosen {
            preset: crate::assembly::CLASSIC,
            reason: "no preset keywords matched; classic look".to_string(),
        },
    };
    let meta = rendered.meta(1920, 1080);
    for key in [
        "file",
        "size",
        "renderer",
        "particles",
        "preset",
        "preset_reason",
        "zoom",
        "waveform",
    ] {
        assert!(meta.get(key).is_some(), "missing video.{key}");
    }
    assert_eq!(meta["file"], "output/demo/video.mp4");
    assert_eq!(meta["size"], "1920x1080");
    assert_eq!(meta["particles"], "both");
}

#[test]
fn applying_video_meta_keeps_unrelated_keys() {
    let rendered = Rendered {
        file: PathBuf::from("output/demo/video.mp4"),
        renderer: "ffmpeg",
        chosen: crate::assembly::Chosen {
            preset: crate::assembly::CLASSIC,
            reason: "no preset keywords matched; classic look".to_string(),
        },
    };
    let mut meta = serde_json::json!({
        "video": {
            "short": { "file": "output/demo/short.mp4" },
            "file": "old.mp4"
        }
    });
    rendered.apply_meta(&mut meta, 1920, 1080);
    assert_eq!(meta["video"]["file"], "output/demo/video.mp4");
    assert_eq!(meta["video"]["short"]["file"], "output/demo/short.mp4");
    assert_eq!(meta["video"]["preset"], "classic");
}
