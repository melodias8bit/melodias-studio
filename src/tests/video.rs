use super::*;

#[test]
fn parses_the_particle_option() {
    assert_eq!(particles_value("both").unwrap(), "both");
    assert_eq!(particles_value("BOKEH").unwrap(), "bokeh");
    assert_eq!(particles_value(" sparks ").unwrap(), "sparks");
    assert_eq!(particles_value("").unwrap(), "both");
    assert!(particles_value("neon").is_err());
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

fn preset(id: &str) -> crate::assembly::Preset {
    crate::assembly::choose("ignored", id, "both").unwrap()
}

fn graph(preset: &crate::assembly::Preset) -> String {
    crate::media::ffmpeg_graph(1920, 1080, 210.0, preset, "particles", "base")
}

#[test]
fn the_standard_assembly_keeps_the_historical_shape() {
    let graph = graph(&preset("standard"));
    assert!(graph.contains("s=1920x1080"));
    assert!(graph.contains("fps=30"));
    assert!(graph.contains("min(zoom+0.00015,1.08)"));
    assert!(graph.contains("mode=cline"));
    assert!(graph.contains("overlay=0:H-h-30"));
}

#[test]
fn each_preset_changes_only_the_zoom_and_the_waveform() {
    let calm = graph(&preset("calm"));
    let standard = graph(&preset("standard"));
    let driving = graph(&preset("driving"));

    assert!(calm.contains("min(zoom+0.000075,1.04)"));
    assert!(calm.contains("mode=p2p"));
    assert!(standard.contains("min(zoom+0.00015,1.08)"));
    assert!(standard.contains("mode=cline"));
    assert!(driving.contains("min(zoom+0.000225,1.12)"));
    assert!(driving.contains("mode=bars"));

    let preset_tokens = [
        "min(zoom+0.000075,1.04)",
        "min(zoom+0.00015,1.08)",
        "min(zoom+0.000225,1.12)",
        "mode=p2p",
        "mode=cline",
        "mode=bars",
    ];
    let without_preset = |text: &str| {
        preset_tokens
            .iter()
            .fold(text.to_string(), |text, token| text.replace(token, ""))
    };
    assert_eq!(without_preset(&calm), without_preset(&standard));
    assert_eq!(without_preset(&driving), without_preset(&standard));
}

#[test]
fn the_manual_preset_keeps_the_configured_particle_layer() {
    let manual = crate::assembly::choose("epic battle", "manual", "bokeh").unwrap();
    assert_eq!(manual.particles, "bokeh");
    assert!(graph(&manual).contains("mode=cline"));
    assert_eq!(graph(&manual), graph(&preset("standard")));
}
