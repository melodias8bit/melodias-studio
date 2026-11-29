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
fn unknown_headless_flags_are_rejected() {
    let error = parse_headless_args(&args(&["vibe", "--loud"])).unwrap_err();
    assert!(error.contains("--loud"));
}

#[test]
fn headless_is_accepted_as_a_noop() {
    let spec = parse_headless_args(&args(&["--headless", "vibe"])).unwrap();
    assert_eq!(spec.vibe, "vibe");
}
