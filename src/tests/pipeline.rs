use super::*;

fn finding(code: &'static str, delta: f64) -> score::Finding {
    score::Finding {
        code,
        source: "deterministic",
        severity: if delta <= -10.0 {
            "high"
        } else if delta <= -4.0 {
            "medium"
        } else {
            "low"
        },
        metric: "test",
        value: 0.0,
        threshold: 0.0,
        delta,
        message: format!("{code} {delta}"),
    }
}

fn scored(name: &str, value: Option<f64>, findings: Vec<score::Finding>) -> Scored {
    Scored {
        candidate: Candidate {
            file: PathBuf::from(name),
            seed: 1,
        },
        side: value.map(|score| score::SideScore {
            score,
            points: 0.0,
            evaluated: 50.0,
            findings,
            skipped: Vec::new(),
        }),
        prompt: String::new(),
        negative: String::new(),
        references: Vec::new(),
        semantic_pass: None,
        semantic_defects: Vec::new(),
    }
}

fn brief<'a>(vibe: &'a str, detail: &'a str) -> AudioBrief<'a> {
    AudioBrief {
        vibe,
        style: "8-bit chiptune",
        arrangement: None,
        detail,
    }
}

#[test]
fn meta_agents_keep_the_per_agent_texts() {
    let agents = clients::AgentOutputs {
        harmony: "A minor".to_string(),
        melody: "box motif".to_string(),
        rhythm: "3/4 at 90 BPM".to_string(),
        production: "sparse to full".to_string(),
    };
    let kept = agents_json(&agents);
    assert_eq!(kept["harmony"], "A minor");
    assert_eq!(kept["melody"], "box motif");
    assert_eq!(kept["rhythm"], "3/4 at 90 BPM");
    assert_eq!(kept["production"], "sparse to full");
}

#[test]
fn the_guide_wins_over_the_source_window() {
    assert_eq!(
        draft_reference(Some("guide.wav"), Some("remote.wav")),
        Some("guide.wav")
    );
    assert_eq!(
        draft_reference(None, Some("remote.wav")),
        Some("remote.wav")
    );
    assert_eq!(draft_reference(Some("guide.wav"), None), Some("guide.wav"));
    assert_eq!(draft_reference(None, None), None);
}

#[test]
fn the_guide_writer_leaves_mix_plus_stems() {
    let dir = std::env::temp_dir().join(format!("melodias-compose-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let comp = crate::compose::builder::template_for("quiet moss garden", 8);
    let guide = write_compose_guide(&dir, &comp).unwrap();
    assert_eq!(guide, dir.join("composition-guide.wav"));
    for name in [
        "composition-guide.wav",
        "stem-lead.wav",
        "stem-bass.wav",
        "stem-drums.wav",
    ] {
        let bytes = std::fs::read(dir.join(name)).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF", "{name} has no WAV header");
    }
    // The break has no drums: the drums stem is silent on its frames.
    let drums = crate::compose::render::render_stem(
        &comp,
        crate::compose::model::Track::Drums,
        crate::compose::render::SAMPLE_RATE,
    );
    assert!(drums.iter().any(|sample| *sample != 0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_medium_is_always_in_the_audio_prompt() {
    let prompt = compose_audio_prompt(brief("epic orchestral", ""));
    assert!(prompt.starts_with("epic orchestral, 8-bit chiptune"));
    assert!(prompt.contains("instrumental"));
    assert!(prompt.contains("No vocals"));
    assert!(prompt.contains("TEMPO AND RHYTHM"));
    assert!(prompt.contains("STRUCTURE"));
    assert!(prompt.contains("[Theme A]"));
}

#[test]
fn a_chill_vibe_gets_the_calm_arrangement() {
    let prompt = compose_audio_prompt(brief(
        "chill pastoral village lullaby, warm shepherd flute",
        "",
    ));
    assert!(prompt.contains("slow tempo"));
    assert!(prompt.contains("still gentle"));
    assert!(!prompt.contains("powerful kick drum patterns"));
    assert!(!prompt.contains("maximum intensity"));
}

#[test]
fn an_epic_vibe_keeps_the_driving_arrangement() {
    let prompt = compose_audio_prompt(brief("epic 8bit battle theme", ""));
    assert!(prompt.contains("powerful kick drum patterns"));
    assert!(prompt.contains("maximum intensity"));
    assert!(!prompt.contains("slow tempo"));
}

#[test]
fn an_llm_arrangement_replaces_the_keyword_template() {
    let arrangement = "TEMPO AND RHYTHM\nA haunted music box waltz in 3/4.\nLEAD\nA detuned music box.\nRHYTHM SECTION\nSparse pizzicato.\nLAYERS\nCold pads.\nHARMONY\nMinor lament.\nARRANGEMENT\nSlow build.\nPRODUCTION\nLo-fi hiss.\nSTRUCTURE\n[Intro] Box alone. [End]";
    let prompt = compose_audio_prompt(AudioBrief {
        vibe: "haunted music box waltz",
        style: "8-bit chiptune",
        arrangement: Some(arrangement),
        detail: "",
    });
    assert!(prompt.starts_with("haunted music box waltz, 8-bit chiptune"));
    assert!(prompt.contains("haunted music box waltz in 3/4"));
    assert!(!prompt.contains("powerful kick drum patterns"));
    assert!(!prompt.contains("slow tempo"));
}

#[test]
fn the_audio_detail_is_appended_verbatim() {
    let prompt = compose_audio_prompt(brief("epic orchestral", "117 BPM, lead guitars"));
    assert!(prompt.contains("DETAIL\n117 BPM, lead guitars"));
    let plain = compose_audio_prompt(brief("epic orchestral", "  "));
    assert!(!plain.contains("DETAIL"));
}

#[test]
fn the_best_index_skips_unscored_candidates() {
    let pool = vec![
        scored("a.png", None, Vec::new()),
        scored("b.png", Some(70.0), Vec::new()),
        scored("c.png", Some(85.0), Vec::new()),
    ];
    assert_eq!(best_index(&pool), Some(2));
    assert_eq!(best_index(&pool[..1]), None);
}

#[test]
fn the_image_best_index_prefers_a_semantic_pass() {
    let mut pool = vec![
        scored("broken.png", Some(100.0), Vec::new()),
        scored("coherent.png", Some(70.0), Vec::new()),
    ];
    pool[0].semantic_pass = Some(false);
    pool[1].semantic_pass = Some(true);
    assert_eq!(image_best_index(&pool), Some(1));
    pool[1].semantic_pass = None;
    assert_eq!(image_best_index(&pool), Some(0));
}

#[test]
fn a_semantic_pool_fails_only_when_every_candidate_failed() {
    let mut pool = vec![
        scored("a.png", Some(90.0), Vec::new()),
        scored("b.png", Some(80.0), Vec::new()),
    ];
    assert!(!semantic_pool_failed(&pool));
    pool[0].semantic_pass = Some(false);
    assert!(!semantic_pool_failed(&pool));
    pool[1].semantic_pass = Some(false);
    assert!(semantic_pool_failed(&pool));
    pool[1].semantic_pass = Some(true);
    assert!(!semantic_pool_failed(&pool));
}

#[test]
fn the_audio_round_needs_eight_points() {
    assert!(audio_lost_enough(84.0));
    assert!(!audio_lost_enough(84.1));
    assert!(!audio_lost_enough(85.0));
    assert!(audio_lost_enough(70.0));
}

#[test]
fn the_judge_brief_keeps_measurable_losses() {
    let images = vec![scored(
        "image.png",
        Some(58.0),
        vec![
            finding("IMG_PALETTE", -20.0),
            finding("IMG_SATURATION", -2.0),
        ],
    )];
    let audios = vec![scored(
        "audio.wav",
        Some(86.0),
        vec![finding("AUD_BUILD", -5.0)],
    )];
    let brief = findings_brief(&images, &audios);
    assert!(brief.contains("image 1: IMG_PALETTE"));
    assert!(brief.contains("audio 1: AUD_BUILD"));
    assert!(!brief.contains("IMG_SATURATION"));
}

#[test]
fn the_video_meta_records_the_preset_and_its_reason() {
    let preset = assembly::choose("epic 8bit battle", "auto", "both").unwrap();
    let video = video_entry(
        Path::new("output/battle/video.mp4"),
        "1920x1080".to_string(),
        "remotion",
        &preset,
    );
    assert_eq!(video["renderer"], "remotion");
    assert_eq!(video["particles"], video["preset"]["particles"]);
    assert_eq!(video["preset"]["id"], "driving");
    assert_eq!(video["preset"]["zoom"], 0.12);
    assert_eq!(video["preset"]["waveform"], "line");
    assert!(video["preset"]["reason"].as_str().unwrap().contains("epic"));
}

fn spec(url: Option<&str>, reference: bool) -> RunSpec {
    RunSpec {
        url: url.map(str::to_string),
        vibe: "epic 8-bit finale".to_string(),
        reference,
        resume: false,
        audio_only: false,
    }
}

#[test]
fn no_reference_skips_even_a_configured_reference_file() {
    let mut cfg = Config::from_env();
    cfg.audio_reference = PathBuf::from("/tmp/loop.wav");
    let plan = reference_plan(&cfg, &spec(Some("https://youtu.be/x"), false));
    assert_eq!(plan, ReferencePlan::None);
}

#[test]
fn resume_state_roundtrips_and_checks_identity() {
    let work = std::env::temp_dir().join(format!("melodias-resume-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let mut wanted = spec(Some("https://youtu.be/x"), true);
    wanted.resume = true;
    // Nothing saved yet: resume runs from the top.
    assert!(load_stage0_state(&work, &wanted).unwrap().is_none());
    let agents = clients::AgentOutputs {
        harmony: "h".to_string(),
        melody: "m".to_string(),
        rhythm: "r".to_string(),
        production: "p".to_string(),
    };
    save_stage0_state(&work, &wanted, "a prompt", &None, "merged", &agents).unwrap();
    let loaded = load_stage0_state(&work, &wanted)
        .unwrap()
        .expect("saved state");
    assert_eq!(loaded.image_prompt, "a prompt");
    assert_eq!(loaded.arrangement, "merged");
    let outputs: clients::AgentOutputs = loaded.agents.into();
    assert_eq!(outputs.harmony, "h");
    // Another vibe in the same directory must not reuse the state.
    let mut other = spec(None, true);
    other.vibe = "another vibe".to_string();
    other.resume = true;
    let error = format!("{:#}", load_stage0_state(&work, &other).unwrap_err());
    assert!(error.contains("different vibe"), "{error}");
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn image_manifest_roundtrips_and_rejects_missing_files() {
    let root = std::env::temp_dir().join(format!("melodias-manifest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let work = root.join("work");
    let dir = root.join("candidates");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    assert!(load_image_manifest(&work, &dir).unwrap().is_none());
    std::fs::write(dir.join("image-01.png"), b"not a real png").unwrap();
    let pool = vec![Scored {
        candidate: Candidate {
            file: dir.join("image-01.png"),
            seed: 42,
        },
        side: None,
        prompt: "p".to_string(),
        negative: "n".to_string(),
        references: Vec::new(),
        semantic_pass: Some(false),
        semantic_defects: vec!["anatomy".to_string()],
    }];
    save_image_manifest(&work, &pool).unwrap();
    let loaded = load_image_manifest(&work, &dir)
        .unwrap()
        .expect("saved manifest");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].candidate.seed, 42);
    assert_eq!(loaded[0].prompt, "p");
    assert_eq!(loaded[0].semantic_pass, Some(false));
    assert_eq!(loaded[0].semantic_defects, vec!["anatomy".to_string()]);
    std::fs::remove_file(dir.join("image-01.png")).unwrap();
    let error = match load_image_manifest(&work, &dir) {
        Ok(_) => panic!("a missing candidate file must fail"),
        Err(error) => format!("{error:#}"),
    };
    assert!(error.contains("missing candidate"), "{error}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_local_audio_reference_skips_the_download() {
    let mut cfg = Config::from_env();
    cfg.audio_reference = PathBuf::from("/tmp/loop.wav");
    let plan = reference_plan(&cfg, &spec(Some("https://youtu.be/x"), true));
    assert_eq!(plan, ReferencePlan::Local(PathBuf::from("/tmp/loop.wav")));
}

#[test]
fn a_source_url_plans_the_download_path() {
    let mut cfg = Config::from_env();
    cfg.audio_reference = PathBuf::new();
    let plan = reference_plan(&cfg, &spec(Some("https://youtu.be/x"), true));
    assert_eq!(
        plan,
        ReferencePlan::Source("https://youtu.be/x".to_string())
    );
}

#[test]
fn a_vibe_without_a_url_or_reference_file_is_vibe_only() {
    let mut cfg = Config::from_env();
    cfg.audio_reference = PathBuf::new();
    assert_eq!(reference_plan(&cfg, &spec(None, true)), ReferencePlan::None);
}

#[test]
fn meta_marks_a_vibe_only_run_as_none() {
    assert_eq!(reference_value(None), "none");
    assert_eq!(
        reference_value(Some("/models/ref/epic.wav")),
        "/models/ref/epic.wav"
    );
}

#[test]
fn source_url_only_records_a_downloaded_source() {
    assert!(source_url_value(&ReferencePlan::None).is_null());
    assert!(source_url_value(&ReferencePlan::Local(PathBuf::from("/tmp/loop.wav"))).is_null());
    assert_eq!(
        source_url_value(&ReferencePlan::Source("https://youtu.be/x".to_string())),
        "https://youtu.be/x"
    );
}

#[test]
fn an_ignored_url_is_reported_when_audio_reference_wins() {
    let plan = ReferencePlan::Local(PathBuf::from("/tmp/loop.wav"));
    let warning = local_reference_warning(&plan, Some("https://youtu.be/x")).unwrap();
    assert!(warning.contains("AUDIO_REFERENCE"));
    assert!(warning.contains("ignoring the source URL"));
    assert_eq!(local_reference_warning(&plan, None), None);
    assert_eq!(
        local_reference_warning(&ReferencePlan::None, Some("https://youtu.be/x")),
        None
    );
}

#[test]
fn an_existing_run_is_announced_before_it_is_replaced() {
    let root =
        std::env::temp_dir().join(format!("melodias-studio-existing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    assert_eq!(existing_run_warning(&root), None);
    std::fs::write(root.join("meta.json"), b"{}").unwrap();
    let warning = existing_run_warning(&root).unwrap();
    assert!(warning.contains("already has a run"));
    assert!(warning.contains("replaces its files"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_pipeline_has_no_template_fallback() {
    use std::sync::mpsc::channel;
    let cfg = Config::from_env();
    let (tx, _rx) = channel();
    let work = std::env::temp_dir().join(format!("melodias-no-fallback-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    let result = build_composition(&cfg, "epic test", &None, &work, &tx);
    assert!(result.is_err());
    let message = match result {
        Ok(_) => panic!("a missing arrangement must fail, not fall back to the template"),
        Err(error) => format!("{error:#}"),
    };
    assert!(message.contains("no arrangement"));
    assert!(!work.join("composition.json").exists());
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn the_audio_backend_accepts_ace_and_code() {
    let mut cfg = Config::from_env();
    cfg.audio_backend = "ace".to_string();
    assert!(!check_audio_backend(&cfg).unwrap());
    cfg.audio_backend = "ACE".to_string();
    assert!(!check_audio_backend(&cfg).unwrap());
    cfg.audio_backend = "code".to_string();
    assert!(check_audio_backend(&cfg).unwrap());
    assert!(cfg.code_audio());
    cfg.audio_backend = "ace-step".to_string();
    let error = format!("{:#}", check_audio_backend(&cfg).unwrap_err());
    assert!(error.contains("AUDIO_BACKEND"));
}

#[test]
fn the_code_backend_labels_its_audio_honestly() {
    let mut cfg = Config::from_env();
    cfg.audio_model = "ace-step".to_string();
    cfg.audio_backend = "ace".to_string();
    assert_eq!(audio_backend_name(false), "ace");
    assert_eq!(audio_model_label(&cfg), "ace-step");
    assert_eq!(
        audio_reference_value(false, Some("/models/ref/x.wav")),
        "/models/ref/x.wav"
    );
    assert_eq!(audio_reference_value(false, None), "none");
    cfg.audio_backend = "code".to_string();
    assert_eq!(audio_backend_name(true), "code");
    assert_eq!(audio_model_label(&cfg), "code-synth");
    assert_eq!(
        audio_reference_value(true, Some("/models/ref/x.wav")),
        "code"
    );
}

#[test]
#[ignore = "needs ffmpeg and ffprobe on PATH"]
fn the_code_pool_renders_scorable_drafts() {
    use std::sync::mpsc::channel;
    let root = std::env::temp_dir().join(format!("melodias-code-pool-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("candidates");
    std::fs::create_dir_all(&dir).unwrap();
    let (tx, _rx) = channel();
    let comp = crate::compose::builder::template_for("epic 8bit battle theme", 16);
    let mut cfg = Config::from_env();
    cfg.audio_draft_sec = 30;
    let (pool, patches, rounds, reason) = code_audio_pool(CodePool {
        cfg: &cfg,
        tx: &tx,
        dir: &dir,
        composition: &comp,
        timbre: crate::compose::render::Timbre::for_prompt("epic 8bit battle theme"),
        seed: 7,
        count: 3,
    })
    .unwrap();
    assert_eq!(pool.len(), 3);
    assert!(patches.is_empty());
    assert_eq!(rounds, 0);
    assert!(reason.contains("code backend"), "{reason}");
    assert!(
        pool.iter().all(|item| item.side.is_some()),
        "a code draft failed to score"
    );
    let _ = std::fs::remove_dir_all(&root);
}
