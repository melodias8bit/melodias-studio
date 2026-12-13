use super::*;

#[test]
fn writes_a_clean_log() {
    let path = std::env::temp_dir().join(format!("melodias-studio-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut out = Reporter::new(Some(path.clone())).unwrap();
    out.stage(0, State::Running);
    out.stage(0, State::Ok);
    out.stage(3, State::Skipped);
    out.log_line("image prompt: pixel art castle");

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("▶ 1/11 Image prompt"));
    assert!(text.contains("✔ 1/11 Image prompt"));
    assert!(text.contains("- 4/11 Download (skipped)"));
    assert!(text.contains("   · image prompt: pixel art castle"));
    let _ = std::fs::remove_file(path);
}

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

#[test]
fn one_positional_is_a_vibe_only_run() {
    let spec = parse_headless_args(&args(&["epic 8-bit finale"])).unwrap();
    assert_eq!(spec.url, None);
    assert_eq!(spec.vibe, "epic 8-bit finale");
    assert!(spec.reference);
}

#[test]
fn no_reference_marks_a_vibe_only_run() {
    let spec = parse_headless_args(&args(&["epic 8-bit finale", "--no-reference"])).unwrap();
    assert_eq!(spec.url, None);
    assert!(!spec.reference);
}

#[test]
fn audio_only_marks_a_soundtrack_only_run() {
    let spec = parse_headless_args(&args(&["epic 8-bit finale", "--audio-only"])).unwrap();
    assert!(spec.audio_only);
    let fresh = parse_headless_args(&args(&["epic 8-bit finale"])).unwrap();
    assert!(!fresh.audio_only);
    let referenced = parse_headless_args(&args(&[
        "https://youtu.be/x",
        "epic 8-bit finale",
        "--audio-only",
    ]))
    .unwrap();
    assert!(referenced.audio_only);
    assert_eq!(referenced.url.as_deref(), Some("https://youtu.be/x"));
}

#[test]
fn resume_marks_a_reuse_run() {
    let spec = parse_headless_args(&args(&[
        "https://youtu.be/x",
        "epic 8-bit finale",
        "--resume",
    ]))
    .unwrap();
    assert_eq!(spec.url.as_deref(), Some("https://youtu.be/x"));
    assert!(spec.resume);
    let fresh = parse_headless_args(&args(&["epic 8-bit finale"])).unwrap();
    assert!(!fresh.resume);
}

#[test]
fn a_url_and_a_vibe_keep_the_reference_path() {
    let spec = parse_headless_args(&args(&["https://youtu.be/x", "epic 8-bit finale"])).unwrap();
    assert_eq!(spec.url.as_deref(), Some("https://youtu.be/x"));
    assert_eq!(spec.vibe, "epic 8-bit finale");
    assert!(spec.reference);
}

#[test]
fn no_reference_with_a_url_is_a_usage_error() {
    let error =
        parse_headless_args(&args(&["https://youtu.be/x", "vibe", "--no-reference"])).unwrap_err();
    assert!(error.contains("--no-reference"));
}

#[test]
fn a_lone_url_is_not_used_as_a_vibe() {
    let error = parse_headless_args(&args(&["https://youtu.be/x"])).unwrap_err();
    assert!(error.contains("also needs a vibe"));
}

#[test]
fn url_detection_is_case_insensitive_and_accepts_scheme_less_hosts() {
    for value in [
        "HTTP://youtu.be/x",
        "https://youtu.be/x",
        "youtu.be/x",
        "www.youtube.com/watch?v=x",
        "music.youtube.com/watch?v=x",
    ] {
        let error = parse_headless_args(&args(&[value])).unwrap_err();
        assert!(error.contains("also needs a vibe"), "{value}");
    }
    assert!(looks_like_url("HTTP://youtu.be/x"));
    assert!(looks_like_url("youtu.be/x"));
    assert!(!looks_like_url("epic 8-bit finale"));
}

#[test]
fn an_unquoted_two_word_vibe_is_rejected_instead_of_downloaded() {
    let error = parse_headless_args(&args(&["epic", "finale"])).unwrap_err();
    assert!(error.contains("must be a reference URL"));
    assert!(error.contains("quote"));
}

#[test]
fn a_scheme_less_url_is_the_reference_of_a_two_argument_run() {
    let spec = parse_headless_args(&args(&["youtu.be/x", "epic finale"])).unwrap();
    assert_eq!(spec.url.as_deref(), Some("youtu.be/x"));
    assert_eq!(spec.vibe, "epic finale");
}

#[test]
fn unknown_headless_flags_are_rejected() {
    let error = parse_headless_args(&args(&["vibe", "--loud"])).unwrap_err();
    assert!(error.contains("--loud"));
}

#[test]
fn headless_is_accepted_as_a_noop() {
    let spec = parse_headless_args(&args(&["--headless", "vibe"])).unwrap();
    assert_eq!(spec.vibe, "vibe");
}

#[test]
fn headless_forces_a_command_word_to_be_a_vibe() {
    assert!(forces_headless(&args(&["--headless", "score"])));
    let spec = parse_headless_args(&args(&["--headless", "score"])).unwrap();
    assert_eq!(spec.vibe, "score");
    assert_eq!(spec.url, None);
}

#[test]
fn a_double_dash_ends_the_options() {
    assert!(forces_headless(&args(&["--", "score"])));
    let spec = parse_headless_args(&args(&["--", "-epic drone"])).unwrap();
    assert_eq!(spec.vibe, "-epic drone");
    assert_eq!(spec.url, None);
}

#[test]
fn subcommand_words_are_not_forced_headless_by_default() {
    assert!(!forces_headless(&args(&["history"])));
    assert!(!forces_headless(&args(&["score", "output/slug"])));
}

#[test]
fn a_trailing_headless_flag_does_not_hijack_subcommands() {
    assert!(!forces_headless(&args(&["score", "--headless"])));
    assert!(!forces_headless(&args(&["dashboard", "--headless"])));
}

#[test]
fn a_missing_reference_is_not_mistaken_for_none() {
    assert_eq!(reference_label(Some("none")), "none");
    assert_eq!(
        reference_label(Some("/models/ref/epic.wav")),
        "/models/ref/epic.wav"
    );
    assert_eq!(reference_label(None), "(not recorded)");
}
