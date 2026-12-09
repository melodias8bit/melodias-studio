use super::{
    Layout, encode_png_rgb, layout_for, palette_for, parse_sketch_args, render_scene, scene_score,
};

fn sketch_args(flags: &[&str]) -> Vec<String> {
    flags.iter().map(|flag| flag.to_string()).collect()
}

#[test]
fn sketch_flags_default_to_an_auto_pick() {
    let parsed = parse_sketch_args(&sketch_args(&["epic 8bit battle theme"])).unwrap();
    assert_eq!(parsed.vibe.as_deref(), Some("epic 8bit battle theme"));
    assert_eq!(parsed.out, None);
    assert_eq!(parsed.seed, None);
    assert_eq!(parsed.variant, None);
}

#[test]
fn sketch_flags_parse_seed_variant_and_out() {
    let parsed = parse_sketch_args(&sketch_args(&[
        "quiet moss garden",
        "--seed",
        "42",
        "--variant",
        "2",
        "--out",
        "/tmp/thumb",
    ]))
    .unwrap();
    assert_eq!(parsed.seed, Some(42));
    assert_eq!(parsed.variant, Some(2));
    assert_eq!(parsed.out.as_deref(), Some("/tmp/thumb"));
}

#[test]
fn sketch_flags_reject_bad_values() {
    for flags in [
        vec!["--seed"],
        vec!["--seed", "ten"],
        vec!["--variant", "0"],
        vec!["--variant", "x"],
        vec!["--unknown"],
        vec!["one", "two"],
    ] {
        let error = format!("{:#}", parse_sketch_args(&sketch_args(&flags)).unwrap_err());
        assert!(
            error.contains("usage: melodias sketch") || error.contains("invalid"),
            "{flags:?}: {error}"
        );
    }
}

#[test]
fn palettes_follow_the_vibe_words() {
    assert_eq!(palette_for("midnight graveyard doom").name, "night");
    assert_eq!(palette_for("volcano ascent battle").name, "ember");
    assert_eq!(palette_for("sunset over the lake").name, "sunset");
    assert_eq!(palette_for("snowy mountain pass").name, "snow");
    assert_eq!(palette_for("desert caravan").name, "desert");
    assert_eq!(palette_for("quiet moss garden").name, "forest");
    assert_eq!(palette_for("ocean voyage").name, "ocean");
    assert_eq!(palette_for("pixel tavern dance").name, "day");
}

#[test]
fn the_same_vibe_renders_the_same_pixels() {
    let palette = palette_for("epic 8bit battle theme");
    let layout = layout_for(&palette, 1234, 0);
    let first = render_scene(&palette, 1234, layout);
    let second = render_scene(&palette, 1234, layout);
    assert_eq!(first, second);
    let other = render_scene(&palette, 1235, layout);
    assert_ne!(first, other);
    let other_layout = render_scene(&palette, 1234, Layout::Lake);
    assert_ne!(first, other_layout);
}

#[test]
fn encoded_pngs_carry_a_valid_header() {
    let palette = palette_for("epic 8bit battle theme");
    let layout = layout_for(&palette, 99, 0);
    let scene = render_scene(&palette, 99, layout);
    let bytes = encode_png_rgb(320, 180, &scene);
    assert_eq!(&bytes[0..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&bytes[12..16], b"IHDR");
    assert_eq!(&bytes[bytes.len() - 8..bytes.len() - 4], b"IEND");
    let dir = std::env::temp_dir().join(format!("melodias-sketch-png-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("tiny.png");
    std::fs::write(&file, &bytes).unwrap();
    assert_eq!(crate::media::png_size(&file).unwrap(), (320, 180));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dither_bands_stay_inside_the_gradient() {
    use super::dither_band;
    assert_eq!(dither_band(0.0, 24, 0, 0), 0.0);
    assert_eq!(dither_band(1.0, 24, 0, 0), 1.0);
    for y in 0..180usize {
        for x in 0..320usize {
            let band = dither_band(0.37, 24, x, y);
            assert!((0.0..=1.0).contains(&band));
        }
    }
    let palette = palette_for("epic 8bit battle theme");
    let flat = vec![128u8; 320 * 180 * 3];
    let scene = render_scene(&palette, 7, Layout::Peaks);
    assert!(scene_score(&scene) > scene_score(&flat));
}

#[test]
fn every_layout_stays_inside_a_small_palette() {
    use super::Layout;
    let palettes = [
        "midnight graveyard doom",
        "volcano ascent battle",
        "ocean voyage",
        "desert caravan",
        "pixel tavern dance",
        "quiet moss garden",
        "sunset over the lake",
        "snowy mountain pass",
    ];
    let layouts = [
        Layout::Peaks,
        Layout::Dunes,
        Layout::Pines,
        Layout::Lake,
        Layout::NightDome,
        Layout::Keep,
        Layout::Falls,
        Layout::Village,
        Layout::Eruption,
        Layout::Isles,
        Layout::Canyon,
    ];
    for vibe in palettes {
        let palette = palette_for(vibe);
        for layout in layouts {
            let scene = super::render_scene(&palette, 11, layout);
            let mut colors = scene.as_chunks::<3>().0.iter().collect::<Vec<_>>();
            colors.sort_unstable();
            colors.dedup();
            assert!(
                colors.len() <= 128,
                "{vibe} {:?}: {} colors",
                layout,
                colors.len()
            );
        }
    }
}

#[test]
fn weather_is_deterministic_per_seed() {
    use super::{paint_weather, weather_for};
    let palette = palette_for("ocean voyage");
    let first = weather_for(&palette, 5, Layout::Lake);
    assert_eq!(first, weather_for(&palette, 5, Layout::Lake));
    let mut one = vec![0u8; 320 * 180 * 3];
    let mut two = vec![0u8; 320 * 180 * 3];
    paint_weather(&mut one, &palette, 5, first);
    paint_weather(&mut two, &palette, 5, first);
    assert_eq!(one, two);
}

#[test]
fn layouts_vary_by_seed_and_respect_the_palette() {
    let day = palette_for("pixel tavern dance");
    let mut seen: Vec<Layout> = Vec::new();
    for seed in 0..60u64 {
        let layout = layout_for(&day, seed, 0);
        if !seen.contains(&layout) {
            seen.push(layout);
        }
    }
    assert!(seen.len() >= 4, "day layouts: {seen:?}");
    // Rotation spreads one family across its allowed layouts.
    let family: Vec<Layout> = (0..3).map(|index| layout_for(&day, 7, index)).collect();
    let mut distinct = family.clone();
    distinct.dedup();
    assert_eq!(
        distinct.len(),
        family.len(),
        "one family should spread layouts: {family:?}"
    );
    // Rotation spreads one family across its allowed layouts.
    let mut family: Vec<Layout> = Vec::new();
    for variant in 0..3usize {
        let layout = layout_for(&day, 7, variant);
        if !family.contains(&layout) {
            family.push(layout);
        }
    }
    assert_eq!(family.len(), 3, "family layouts: {family:?}");
    let ocean = palette_for("ocean voyage");
    for seed in 0..60u64 {
        assert!(
            matches!(
                layout_for(&ocean, seed, 0),
                Layout::Lake | Layout::Peaks | Layout::Isles | Layout::Falls
            ),
            "water stays on the shore"
        );
    }
    let night = palette_for("midnight graveyard doom");
    for seed in 0..60u64 {
        assert!(
            !matches!(layout_for(&night, seed, 0), Layout::Lake | Layout::Dunes),
            "night never floods or dries"
        );
    }
    let ember = palette_for("volcano ascent battle");
    for seed in 0..60u64 {
        assert!(
            matches!(
                layout_for(&ember, seed, 0),
                Layout::Keep | Layout::Peaks | Layout::Dunes | Layout::Eruption | Layout::Canyon
            ),
            "ember keeps its ruins"
        );
    }
    let desert = palette_for("desert caravan");
    for seed in 0..60u64 {
        assert!(
            matches!(
                layout_for(&desert, seed, 0),
                Layout::Dunes | Layout::Peaks | Layout::Keep | Layout::Village | Layout::Canyon
            ),
            "desert keeps its dunes"
        );
    }
    let forest = palette_for("quiet moss garden");
    for seed in 0..60u64 {
        assert!(
            matches!(
                layout_for(&forest, seed, 0),
                Layout::Pines | Layout::Peaks | Layout::Keep | Layout::Village | Layout::Falls
            ),
            "forest keeps its pines"
        );
    }
    let snow = palette_for("snowy mountain pass");
    for seed in 0..60u64 {
        assert!(
            matches!(
                layout_for(&snow, seed, 0),
                Layout::Peaks | Layout::Dunes | Layout::Pines
            ),
            "snow stays cold"
        );
    }
}

#[test]
fn sketch_writes_candidates_and_picks_one() {
    let dir = std::env::temp_dir().join(format!("melodias-sketch-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cfg = crate::config::Config::from_env();
    let out = dir.join("out");
    super::run_sketch(
        &cfg,
        &sketch_args(&[
            "epic 8bit battle theme",
            "--out",
            out.to_str().unwrap(),
            "--seed",
            "7",
        ]),
    )
    .unwrap();
    for name in [
        "candidates/sketch-01.png",
        "candidates/sketch-02.png",
        "candidates/sketch-03.png",
        "thumbnail.png",
        "meta.json",
    ] {
        assert!(out.join(name).is_file(), "{name} is missing");
    }
    let thumb = std::fs::read(out.join("thumbnail.png")).unwrap();
    let first = std::fs::read(out.join("candidates/sketch-01.png")).unwrap();
    let second = std::fs::read(out.join("candidates/sketch-02.png")).unwrap();
    let third = std::fs::read(out.join("candidates/sketch-03.png")).unwrap();
    assert_ne!(first, second);
    assert_ne!(second, third);
    assert!([first, second, third].contains(&thumb));
    assert_eq!(
        crate::media::png_size(&out.join("thumbnail.png")).unwrap(),
        (1280, 720)
    );
    let meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out.join("meta.json")).unwrap()).unwrap();
    assert_eq!(meta["vibe"], "epic 8bit battle theme");
    assert_eq!(meta["seed"], 7);
    assert_eq!(meta["files"]["candidates"].as_array().unwrap().len(), 3);
    assert_eq!(meta["layouts"].as_array().unwrap().len(), 3);
    assert!(["score-v3", "heuristic", "forced"].contains(&meta["pick"].as_str().unwrap()));
    // Same seed, same bytes: the family is stable.
    let again = dir.join("again");
    super::run_sketch(
        &cfg,
        &sketch_args(&[
            "epic 8bit battle theme",
            "--out",
            again.to_str().unwrap(),
            "--seed",
            "7",
        ]),
    )
    .unwrap();
    assert_eq!(std::fs::read(again.join("thumbnail.png")).unwrap(), thumb);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sketch_variant_flag_forces_the_pick() {
    let dir = std::env::temp_dir().join(format!("melodias-sketch-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cfg = crate::config::Config::from_env();
    let out = dir.join("out");
    super::run_sketch(
        &cfg,
        &sketch_args(&[
            "epic 8bit battle theme",
            "--out",
            out.to_str().unwrap(),
            "--seed",
            "7",
            "--variant",
            "2",
        ]),
    )
    .unwrap();
    assert_eq!(
        std::fs::read(out.join("thumbnail.png")).unwrap(),
        std::fs::read(out.join("candidates/sketch-02.png")).unwrap()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "needs ffprobe on PATH"]
fn sketch_thumbnails_decode_with_ffmpeg() {
    let dir = std::env::temp_dir().join(format!("melodias-sketch-ff-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cfg = crate::config::Config::from_env();
    let out = dir.join("out");
    super::run_sketch(
        &cfg,
        &sketch_args(&["volcano ascent battle", "--out", out.to_str().unwrap()]),
    )
    .unwrap();
    let probe = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0",
            out.join("thumbnail.png").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(probe.status.success());
    assert_eq!(String::from_utf8_lossy(&probe.stdout).trim(), "1280,720");
    // ffmpeg answers here, so the run prefers the channel rubric.
    let meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out.join("meta.json")).unwrap()).unwrap();
    assert_eq!(meta["pick"], "score-v3");
    let _ = std::fs::remove_dir_all(&dir);
}
