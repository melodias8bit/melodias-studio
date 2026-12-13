use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

use crate::{
    assembly, clients, config::Config, history, judge, media, prompts, references, retry, score,
    video, youtube,
};

pub const STAGES: [&str; 11] = [
    "Image prompt",
    "Prepare image",
    "Image pool",
    "Download",
    "Reference",
    "Upload",
    "Audio drafts",
    "Review",
    "Final take",
    "Master + save",
    "Video",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Pending,
    Running,
    Ok,
    Skipped,
    Failed,
}

/// What the caller asked for before the reference is resolved: a vibe, an
/// optional source URL, whether a reference may be used at all, whether saved
/// stage outputs in the run directory may be reused (`--resume`), and whether
/// only the soundtrack is regenerated (`--audio-only`, reusing the thumbnail
/// and video of the existing run in the same directory).
#[derive(Clone, Debug)]
pub struct RunSpec {
    pub url: Option<String>,
    pub vibe: String,
    pub reference: bool,
    pub resume: bool,
    pub audio_only: bool,
}

/// `AUDIO_BACKEND` names the audio engine: `ace` (default, ACE-Step on the
/// GPU host) or `code` (the CPU synth, no audio server). Anything else fails
/// the run before any GPU stage. Returns true for the code backend.
fn check_audio_backend(cfg: &Config) -> Result<bool> {
    if cfg.audio_backend.trim().eq_ignore_ascii_case("ace") {
        Ok(false)
    } else if cfg.code_audio() {
        Ok(true)
    } else {
        anyhow::bail!(
            "unknown AUDIO_BACKEND {:?}: expected \"ace\" or \"code\"",
            cfg.audio_backend
        );
    }
}

/// Provenance for `meta.json` and the run log.
fn audio_backend_name(code: bool) -> &'static str {
    if code { "code" } else { "ace" }
}

/// Honest model label for `meta.json` and the YouTube copy: the code backend
/// never touches ACE-Step.
fn audio_model_label(cfg: &Config) -> &str {
    if cfg.code_audio() {
        "code-synth"
    } else {
        &cfg.audio_model
    }
}

/// The `meta.json` audio reference: the code backend renders the loop, so no
/// timbre reference applies. `"code"` keeps it apart from the ACE `"none"`.
fn audio_reference_value(code: bool, ace: Option<&str>) -> String {
    if code {
        "code".to_string()
    } else {
        reference_value(ace).to_string()
    }
}

/// How the run gets its timbre reference. `Source` downloads the URL first,
/// `Local` normalizes `AUDIO_REFERENCE`, and `None` is the vibe-only request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReferencePlan {
    None,
    Source(String),
    Local(PathBuf),
}

/// Resolution order: an explicit `--no-reference` wins, then `AUDIO_REFERENCE`,
/// then the source URL. Without any of them the run is vibe-only.
fn reference_plan(cfg: &Config, spec: &RunSpec) -> ReferencePlan {
    if !spec.reference {
        return ReferencePlan::None;
    }
    if !cfg.audio_reference.as_os_str().is_empty() {
        return ReferencePlan::Local(cfg.audio_reference.clone());
    }
    match spec.url.as_deref().map(str::trim) {
        Some(url) if !url.is_empty() => ReferencePlan::Source(url.to_string()),
        _ => ReferencePlan::None,
    }
}

/// The remote reference stored in `meta.json`; `none` marks a vibe-only run.
fn reference_value(remote: Option<&str>) -> &str {
    remote.unwrap_or("none")
}

/// `source_url` is JSON null when the run did not consume a source. A
/// `Local` plan may have received a URL, but it is ignored, so the run must not
/// claim it as provenance.
fn source_url_value(plan: &ReferencePlan) -> serde_json::Value {
    match plan {
        ReferencePlan::Source(url) => serde_json::json!(url),
        ReferencePlan::Local(_) | ReferencePlan::None => serde_json::Value::Null,
    }
}

/// A URL is ignored when `AUDIO_REFERENCE` is configured. Say so instead of
/// silently dropping the explicit argument.
fn local_reference_warning(plan: &ReferencePlan, requested: Option<&str>) -> Option<String> {
    let ReferencePlan::Local(path) = plan else {
        return None;
    };
    let requested = requested?.trim();
    if requested.is_empty() {
        return None;
    }
    Some(format!(
        "warning: AUDIO_REFERENCE ({}) is set; ignoring the source URL {requested}",
        path.display()
    ))
}

/// Referenced and vibe-only runs share `output/<slug>`. Warn before a rerun
/// replaces an existing `meta.json` instead of silently mixing the two modes.
fn existing_run_warning(root: &Path) -> Option<String> {
    root.join("meta.json").is_file().then(|| {
        format!(
            "warning: {} already has a run; this one replaces its files",
            root.display()
        )
    })
}

/// Per-agent texts in serializable form, mirroring `clients::AgentOutputs`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct AgentState {
    harmony: String,
    melody: String,
    rhythm: String,
    production: String,
}

impl From<&clients::AgentOutputs> for AgentState {
    fn from(agents: &clients::AgentOutputs) -> Self {
        Self {
            harmony: agents.harmony.clone(),
            melody: agents.melody.clone(),
            rhythm: agents.rhythm.clone(),
            production: agents.production.clone(),
        }
    }
}

impl From<AgentState> for clients::AgentOutputs {
    fn from(state: AgentState) -> Self {
        Self {
            harmony: state.harmony,
            melody: state.melody,
            rhythm: state.rhythm,
            production: state.production,
        }
    }
}

/// Stage 0 outputs persisted for `--resume`: everything the LLM produced
/// before the GPU-heavy stages, so a rerun can skip the whole first stage.
/// The composition itself lives in `work/composition.json` next to it.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Stage0State {
    vibe: String,
    url: Option<String>,
    image_prompt: String,
    youtube: Option<youtube::Draft>,
    arrangement: String,
    agents: AgentState,
}

fn save_stage0_state(
    work: &Path,
    spec: &RunSpec,
    image_prompt: &str,
    youtube: &Option<youtube::Draft>,
    arrangement: &str,
    agents: &clients::AgentOutputs,
) -> Result<()> {
    let state = Stage0State {
        vibe: spec.vibe.clone(),
        url: spec.url.clone(),
        image_prompt: image_prompt.to_string(),
        youtube: youtube.clone(),
        arrangement: arrangement.to_string(),
        agents: agents.into(),
    };
    std::fs::write(work.join("stage0.json"), serde_json::to_vec_pretty(&state)?)
        .context("writing work/stage0.json")
}

/// Saved stage 0 outputs, or `None` when no earlier run saved them. A state
/// file that names another vibe or reference URL fails loudly: reusing it
/// would silently mix two runs in one output directory.
fn load_stage0_state(work: &Path, spec: &RunSpec) -> Result<Option<Stage0State>> {
    let path = work.join("stage0.json");
    if !path.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path).context("reading work/stage0.json")?;
    let state: Stage0State = serde_json::from_str(&text).context("parsing work/stage0.json")?;
    if state.vibe != spec.vibe || state.url != spec.url {
        anyhow::bail!(
            "work/stage0.json belongs to a different vibe or reference URL; rerun without --resume to start over"
        );
    }
    Ok(Some(state))
}

/// One image candidate in the pool manifest: the file name inside the
/// candidates directory plus everything needed to rebuild its `Scored`
/// entry without regenerating it. Scores are re-derived from the file.
#[derive(serde::Serialize, serde::Deserialize)]
struct ImageCandidateState {
    file: String,
    seed: u32,
    prompt: String,
    negative: String,
    references: Vec<String>,
    #[serde(default)]
    semantic_pass: Option<bool>,
    #[serde(default)]
    semantic_defects: Vec<String>,
}

fn save_image_manifest(work: &Path, pool: &[Scored]) -> Result<()> {
    let items: Vec<ImageCandidateState> = pool
        .iter()
        .map(|item| ImageCandidateState {
            file: item
                .candidate
                .file
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            seed: item.candidate.seed,
            prompt: item.prompt.clone(),
            negative: item.negative.clone(),
            references: item
                .references
                .iter()
                .map(|path| path.display().to_string())
                .collect(),
            semantic_pass: item.semantic_pass,
            semantic_defects: item.semantic_defects.clone(),
        })
        .collect();
    std::fs::write(
        work.join("image-candidates.json"),
        serde_json::to_vec_pretty(&items)?,
    )
    .context("writing work/image-candidates.json")
}

/// The saved image pool, or `None` when the pool never completed. Scores
/// are recomputed from the candidate files, so the manifest cannot drift
/// from the bytes on disk; a missing candidate file fails loudly.
fn load_image_manifest(work: &Path, dir: &Path) -> Result<Option<Vec<Scored>>> {
    let path = work.join("image-candidates.json");
    if !path.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path).context("reading work/image-candidates.json")?;
    let items: Vec<ImageCandidateState> =
        serde_json::from_str(&text).context("parsing work/image-candidates.json")?;
    let mut scored = Vec::with_capacity(items.len());
    for item in items {
        let file = dir.join(&item.file);
        if !file.is_file() {
            anyhow::bail!(
                "work/image-candidates.json names a missing candidate {}; rerun without --resume",
                file.display()
            );
        }
        let side = score::gated_image_side(&file).ok().map(|(side, _)| side);
        scored.push(Scored {
            candidate: Candidate {
                file,
                seed: item.seed,
            },
            side,
            prompt: item.prompt,
            negative: item.negative,
            references: item.references.iter().map(PathBuf::from).collect(),
            semantic_pass: item.semantic_pass,
            semantic_defects: item.semantic_defects,
        });
    }
    Ok(Some(scored))
}

/// The saved composition revalidated, with the same `meta.json` block a
/// fresh stage 0 would produce. A composition that no longer validates
/// fails loudly instead of conditioning drafts on a stale loop.
fn load_composition(work: &Path) -> Result<ComposedRun> {
    let text = std::fs::read_to_string(work.join("composition.json"))
        .context("reading work/composition.json")?;
    let composition: crate::compose::model::Composition =
        serde_json::from_str(&text).context("parsing work/composition.json")?;
    let report = crate::compose::validate::validate(&composition);
    if !report.is_clean() {
        anyhow::bail!(
            "the saved composition in work/composition.json no longer validates; rerun without --resume"
        );
    }
    Ok(ComposedRun {
        meta: composition_meta(work, &composition, &report),
        composition,
    })
}

/// The `meta.json` composition block, shared by a fresh stage 0 and a
/// resumed one so both runs record identical provenance.
fn composition_meta(
    work: &Path,
    composition: &crate::compose::model::Composition,
    report: &crate::compose::validate::Report,
) -> serde_json::Value {
    serde_json::json!({
        "mode": "agents",
        "bars": composition.total_bars,
        "key": composition.key,
        "tempo_bpm": composition.tempo_bpm,
        "file": work.join("composition.json").display().to_string(),
        "validation": {
            "clean": true,
            "rules_passed": report.passed,
        },
    })
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub file: PathBuf,
    pub seed: u32,
}

#[derive(Clone, Debug)]
pub struct Pool {
    pub images: Vec<Candidate>,
    pub audios: Vec<Candidate>,
}

#[derive(Clone, Copy, Debug)]
pub struct Selection {
    pub image: usize,
    pub audio: usize,
}

pub struct Outcome {
    pub audio: PathBuf,
    pub image: PathBuf,
    pub video: PathBuf,
    pub seed: u32,
    pub image_prompt: String,
}

#[derive(Clone, Debug)]
pub struct ReviewRequest {
    pub pool: Pool,
    /// Indices suggested by the cloud judge, if it ran and answered.
    pub suggestion: Option<Selection>,
    /// Best-scored pair when the judge did not answer.
    pub default: Selection,
    pub note: Option<String>,
}

pub enum Msg {
    Stage(usize, State),
    Log(String),
    Choose(ReviewRequest),
    Done(Result<Outcome, String>),
}

/// Starts the run and returns the channel the UI uses to answer the review.
pub fn spawn(cfg: Config, spec: RunSpec, tx: Sender<Msg>) -> Sender<Selection> {
    let (decision_tx, decision_rx) = channel();
    thread::spawn(move || {
        let result = run(&cfg, &spec, &tx, &decision_rx).map_err(|error| format!("{error:#}"));
        let _ = tx.send(Msg::Done(result));
    });
    decision_tx
}

fn step<T>(tx: &Sender<Msg>, idx: usize, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let _ = tx.send(Msg::Stage(idx, State::Running));
    match f() {
        Ok(value) => {
            let _ = tx.send(Msg::Stage(idx, State::Ok));
            Ok(value)
        }
        Err(err) => {
            let _ = tx.send(Msg::Stage(idx, State::Failed));
            let _ = tx.send(Msg::Log(format!("{}: {err:#}", STAGES[idx])));
            Err(err)
        }
    }
}

/// Reports a stage that does not apply to this run, keeping the 11-stage layout.
fn skip(tx: &Sender<Msg>, idx: usize) {
    let _ = tx.send(Msg::Stage(idx, State::Skipped));
}

fn log(tx: &Sender<Msg>, text: impl Into<String>) {
    let _ = tx.send(Msg::Log(text.into()));
}

/// One line per stage transition, shared by the TUI log and the headless view.
pub fn stage_label(idx: usize, state: State) -> Option<String> {
    let name = STAGES.get(idx)?;
    let number = idx + 1;
    let total = STAGES.len();
    match state {
        State::Pending => None,
        State::Running => Some(format!("▶ {number}/{total} {name}")),
        State::Ok => Some(format!("✔ {number}/{total} {name}")),
        State::Skipped => Some(format!("- {number}/{total} {name} (skipped)")),
        State::Failed => Some(format!("✖ {number}/{total} {name}")),
    }
}

fn run(
    cfg: &Config,
    spec: &RunSpec,
    tx: &Sender<Msg>,
    decisions: &Receiver<Selection>,
) -> Result<Outcome> {
    let vibe = spec.vibe.as_str();
    let count = cfg.candidates.max(1);
    let slug = slugify(vibe);
    let root = cfg.out_dir.join(&slug);
    let work = root.join("work");
    let candidates_dir = root.join("candidates");
    std::fs::create_dir_all(&work).context("creating the work directory")?;
    std::fs::create_dir_all(&candidates_dir).context("creating the candidates directory")?;
    let seed = random_seed();
    let image_seed = cfg.image_seed.unwrap_or_else(random_seed);
    let started_at = history::now_iso8601();
    let clock = Instant::now();
    let plan = reference_plan(cfg, spec);
    let code = check_audio_backend(cfg)?;
    let audio_only = spec.audio_only;
    if code {
        log(
            tx,
            "audio backend: code (CPU synth, no audio server)".to_string(),
        );
    }
    if audio_only {
        for name in ["thumbnail.png", "video.mp4"] {
            if !root.join(name).is_file() {
                anyhow::bail!(
                    "audio-only needs an existing run in {} with thumbnail.png and video.mp4; run the full pipeline first",
                    root.display()
                );
            }
        }
        log(
            tx,
            "audio-only: reusing thumbnail.png and video.mp4, regenerating only the audio"
                .to_string(),
        );
    }

    log(tx, format!("working in {}", root.display()));
    // Record the exact embedded prompt versions first: a failed run leaves
    // no meta.json, and without this line there is no way to tell which
    // binary (and which prompt iteration) produced a dead log.
    log(tx, format!("prompts: {}", prompts::prompt_versions_json()));
    if let Some(warning) = existing_run_warning(&root) {
        log(tx, warning);
    }
    if let Some(warning) = local_reference_warning(&plan, spec.url.as_deref()) {
        log(tx, warning);
    }
    log(
        tx,
        format!("audio seed {seed} · image seed {image_seed} · {count} candidates"),
    );
    let tools = if code {
        // The code backend renders the loop locally: no source download, no
        // reference push, no audio server lifecycle.
        media::Preflight {
            download: false,
            upload: false,
        }
    } else {
        match &plan {
            ReferencePlan::None => media::Preflight {
                download: false,
                // The composition guide is pushed for the drafts in every mode,
                // so a remote run needs the upload tools even without a source.
                upload: true,
            },
            ReferencePlan::Source(_) => media::Preflight {
                download: true,
                upload: true,
            },
            ReferencePlan::Local(_) => media::Preflight {
                download: false,
                upload: true,
            },
        }
    };
    media::preflight(cfg, tools)?;
    if !audio_only {
        video::preflight(cfg, vibe)?;
    }

    let image_references =
        match references::images(&cfg.image_references, vibe, &cfg.image_reference_concept) {
            Ok(files) if !files.is_empty() => {
                log(
                    tx,
                    format!(
                        "references: {} images from {}",
                        files.len(),
                        cfg.image_references.display()
                    ),
                );
                files
            }
            Ok(files) => {
                if !cfg.image_references.as_os_str().is_empty() && files.is_empty() {
                    log(
                        tx,
                        format!(
                            "references: no images in {} (check the concept folder)",
                            cfg.image_references.display()
                        ),
                    );
                }
                files
            }
            Err(error) => {
                log(tx, format!("warning: references disabled: {error:#}"));
                Vec::new()
            }
        };

    // The LLM writes the thumbnail prompt while it still owns the GPU. It also
    // writes the YouTube copy and the audio arrangement here so no other stage
    // pays for a second load. The arrangement is five small calls (four
    // specialist agents plus the orchestrator); any failure aborts the run,
    // never a partial merge.
    let resumed_stage0 = if spec.resume {
        load_stage0_state(&work, spec)?
    } else {
        None
    };
    if spec.resume && resumed_stage0.is_none() {
        log(tx, "resume: no saved stage 0 state, running from the top");
    }
    let (image_prompt_text, youtube_draft, audio_arrangement_pair, audio_agents, composition) =
        if let Some(state) = resumed_stage0 {
            skip(tx, 0);
            log(tx, "resume: reusing the saved stage 0 outputs");
            let agent_outputs: clients::AgentOutputs = state.agents.into();
            let composed = load_composition(&work)?;
            (
                state.image_prompt,
                state.youtube,
                Some((state.arrangement, agent_outputs.clone())),
                agents_json(&agent_outputs),
                Some(composed),
            )
        } else {
            let stage0 = step(tx, 0, || {
                media::ssh_run(cfg, &cfg.llm_start_cmd)?;
                clients::wait_llm(cfg, Duration::from_secs(180))?;
                let prompt = clients::ask_image_prompt(cfg, vibe)?;
                let youtube =
                    Some(clients::ask_youtube(cfg, vibe).context("the YouTube copy failed")?);
                let (agents, arrangement) = match clients::ask_audio_arrangement(cfg, vibe) {
                    Ok(result) => (
                        agents_json(&result.agents),
                        Some((result.merged, result.agents)),
                    ),
                    Err(error) => {
                        anyhow::bail!("arrangement agents failed: {error:#}");
                    }
                };
                // Track B, phase 3: the same LLM session also writes a validated
                // symbolic loop. Any failure aborts the run here, in stage 0,
                // before the GPU image and audio work, so a broken agentic path
                // never pays for a full run on fallback content.
                let composition = Some(build_composition(cfg, vibe, &arrangement, &work, tx)?);
                Ok((prompt, youtube, arrangement, agents, composition))
            });
            // Stage 0 owns the LLM: when it fails, stop the server the step
            // started, or it keeps holding the GPU after the abort.
            match stage0 {
                Ok(values) => {
                    // Persist stage 0 so a later `--resume` can skip the whole
                    // LLM stage; a failed save only costs that convenience.
                    if let Some((merged, agents)) = &values.2
                        && let Err(error) =
                            save_stage0_state(&work, spec, &values.0, &values.1, merged, agents)
                    {
                        log(
                            tx,
                            format!("warning: could not save the resume state: {error:#}"),
                        );
                    }
                    values
                }
                Err(error) => {
                    log(tx, "stopping the LLM after the stage 0 failure");
                    let _ = media::ssh_run(cfg, &cfg.llm_stop_cmd);
                    return Err(error);
                }
            }
        };
    let audio_arrangement = audio_arrangement_pair.map(|(merged, _)| merged);
    let mut image_prompt = retry::Prompt::new(image_prompt_text, cfg.image_negative_prompt.clone());
    let youtube_models = youtube::Models {
        image: &cfg.image_model,
        audio: audio_model_label(cfg),
        creative: &cfg.creative_model,
    };
    let youtube = youtube::compose(vibe, youtube_draft.as_ref(), &youtube_models);
    log(tx, format!("image prompt: {}", image_prompt.positive));

    // Free the LLM, then bring up the image server. Audio-only runs keep
    // the image server down: the thumbnail is reused, so only the LLM needs
    // releasing before the audio stage takes the GPU.
    step(tx, 1, || {
        media::ssh_run(cfg, &cfg.llm_stop_cmd)?;
        if !audio_only {
            media::ssh_run(cfg, &cfg.sd_start_cmd)?;
            clients::wait_sd(cfg, Duration::from_secs(180))?;
        }
        Ok(())
    })?;

    let image_started = std::time::Instant::now();
    let resumed_images = if spec.resume {
        load_image_manifest(&work, &candidates_dir)?
    } else {
        None
    };
    let (image_scored, image_patches, image_rounds, image_reason) = if audio_only {
        skip(tx, 2);
        let reused = reused_thumbnail(&root)?;
        log(
            tx,
            format!(
                "image pool: reusing {} (audio-only)",
                reused.candidate.file.display()
            ),
        );
        (vec![reused], Vec::new(), 0, "reused".to_string())
    } else if let Some(mut scored) = resumed_images {
        // Pools saved before the semantic gate have no result stored. Assess
        // them once instead of silently bypassing the gate. A resumed pool
        // with no passing candidate is not reused: regenerate it while the
        // saved stage 0 outputs still spare the LLM work.
        let mut regenerate = false;
        if judge::enabled(cfg) {
            if scored.iter().any(|item| item.semantic_pass.is_none()) {
                let assessed = assess_image_batch(
                    cfg,
                    tx,
                    vibe,
                    &image_prompt.positive,
                    &work,
                    &mut scored,
                    0,
                );
                if assessed {
                    if has_semantic_pass(&scored) {
                        if let Err(error) = save_image_manifest(&work, &scored) {
                            log(
                                tx,
                                format!("warning: could not save the image manifest: {error:#}"),
                            );
                        }
                    } else {
                        regenerate = true;
                    }
                }
            } else if semantic_pool_failed(&scored) {
                regenerate = true;
            }
        }
        if regenerate {
            log(
                tx,
                format!(
                    "resume: saved image pool failed the semantic gate ({}); regenerating it",
                    semantic_failure_summary(&scored)
                ),
            );
            let pool = step(tx, 2, || {
                image_pool(ImagePool {
                    cfg,
                    tx,
                    dir: &candidates_dir,
                    work: &work,
                    vibe,
                    prompt: &mut image_prompt,
                    seed: image_seed,
                    count: count as usize,
                    refs: &image_references,
                })
            })?;
            if let Err(error) = save_image_manifest(&work, &pool.0) {
                log(
                    tx,
                    format!("warning: could not save the image manifest: {error:#}"),
                );
            }
            pool
        } else {
            skip(tx, 2);
            log(
                tx,
                format!("resume: reusing {} saved image candidates", scored.len()),
            );
            log_image_best(tx, &scored);
            (scored, Vec::new(), 0, "resumed".to_string())
        }
    } else {
        let pool = step(tx, 2, || {
            image_pool(ImagePool {
                cfg,
                tx,
                dir: &candidates_dir,
                work: &work,
                vibe,
                prompt: &mut image_prompt,
                seed: image_seed,
                count: count as usize,
                refs: &image_references,
            })
        })?;
        // Persist the pool so a later `--resume` can skip regenerating
        // it; a failed save only costs that convenience.
        if let Err(error) = save_image_manifest(&work, &pool.0) {
            log(
                tx,
                format!("warning: could not save the image manifest: {error:#}"),
            );
        }
        pool
    };
    let images: Vec<Candidate> = image_scored
        .iter()
        .map(|item| item.candidate.clone())
        .collect();
    log(
        tx,
        format!(
            "image pool: {} candidates in {:.1} min · {}",
            images.len(),
            image_started.elapsed().as_secs_f64() / 60.0,
            image_reason
        ),
    );

    let remote = if code {
        // The code backend renders the loop itself: no timbre reference is
        // downloaded, cut or pushed. A URL or AUDIO_REFERENCE only stays as
        // provenance in `source_url`.
        skip(tx, 3);
        skip(tx, 4);
        skip(tx, 5);
        log(tx, "reference: ignored (code backend renders the loop)");
        None
    } else {
        match &plan {
            ReferencePlan::None => {
                skip(tx, 3);
                skip(tx, 4);
                skip(tx, 5);
                log(tx, "reference: none (vibe-only)");
                None
            }
            ReferencePlan::Source(url) => {
                let reference_file = work.join("reference.wav");
                let reference = if spec.resume && reference_file.is_file() {
                    skip(tx, 3);
                    skip(tx, 4);
                    log(tx, "resume: reusing the saved reference window");
                    reference_file
                } else {
                    let source = step(tx, 3, || media::download_audio(url, &work))?;
                    log(tx, format!("source: {}", source.display()));
                    step(tx, 4, || media::pick_reference(cfg, &source, &work))?
                };
                log(
                    tx,
                    format!(
                        "reference (source window): {} ({:.0} s)",
                        reference.display(),
                        media::duration_secs(&reference)?
                    ),
                );
                let remote = step(tx, 5, || media::push_reference(cfg, &reference, &slug))?;
                log(tx, format!("remote reference: {remote}"));
                Some(remote)
            }
            ReferencePlan::Local(path) => {
                skip(tx, 3);
                let reference_file = work.join("reference.wav");
                let reference = if spec.resume && reference_file.is_file() {
                    skip(tx, 4);
                    log(tx, "resume: reusing the saved reference window");
                    reference_file
                } else {
                    step(tx, 4, || {
                        media::prepare_reference(path, &work, cfg.reference_sec)
                    })?
                };
                log(
                    tx,
                    format!(
                        "reference (AUDIO_REFERENCE): {} ({:.0} s)",
                        reference.display(),
                        media::duration_secs(&reference)?
                    ),
                );
                let remote = step(tx, 5, || media::push_reference(cfg, &reference, &slug))?;
                log(tx, format!("remote reference: {remote}"));
                Some(remote)
            }
        }
    };

    let mut audio_prompt = retry::Prompt::new(
        compose_audio_prompt(AudioBrief {
            vibe,
            style: &cfg.audio_style,
            arrangement: audio_arrangement.as_deref(),
            detail: &cfg.audio_detail,
        }),
        cfg.audio_negative_prompt.clone(),
    );
    log(tx, format!("prompt audio: {}", audio_prompt.positive));

    // The composed loop renders to a synth guide that conditions the
    // ACE-Step drafts instead of the source window. The guide wins over the
    // remote reference because the symbolic score now owns the composition;
    // a vibe-only run simply gains its first reference.
    let guide = composition
        .as_ref()
        .map(|composed| write_compose_guide(&work, &composed.composition))
        .transpose()?;
    if let Some(path) = &guide {
        log(tx, format!("composition guide: {}", path.display()));
    }
    // The audio server opens `reference_audio` as a path on the GPU host, so
    // the guide must be pushed like the source window; handing it the local
    // client path makes every draft fail with a server 500. The guide keeps
    // its own remote name so it never overwrites the source reference. The
    // code backend renders locally, so it skips the push.
    let guide_str = match &guide {
        Some(path) if !code => {
            let remote_guide = media::push_reference(cfg, path, &format!("{slug}-guide"))?;
            log(tx, format!("remote guide: {remote_guide}"));
            Some(remote_guide)
        }
        _ => None,
    };
    let drafts_result = step(tx, 6, || {
        // The timbre reference pushes ACE-Step past what fits next to the 4B,
        // so both the image model and the LLM go away before the audio stage.
        media::ssh_run(cfg, &cfg.sd_stop_cmd)?;
        media::ssh_run(cfg, &cfg.llm_stop_cmd)?;
        if code {
            let composed = composition
                .as_ref()
                .context("the code backend needs the stage 0 composition, but none was built")?;
            let timbre = crate::compose::render::Timbre::for_prompt(vibe);
            return code_audio_pool(CodePool {
                cfg,
                tx,
                dir: &candidates_dir,
                composition: &composed.composition,
                timbre,
                seed,
                count: count as usize,
            });
        }
        media::ssh_run(cfg, &cfg.audio_start_cmd)?;
        clients::wait_audio(cfg, Duration::from_secs(180))?;
        audio_pool(AudioPool {
            cfg,
            tx,
            dir: &candidates_dir,
            prompt: &mut audio_prompt,
            reference: draft_reference(guide_str.as_deref(), remote.as_deref()),
            seed,
            count: count as usize,
        })
    });
    let (audio_scored, audio_patches, audio_rounds, audio_reason) = match drafts_result {
        Ok(pool) => pool,
        Err(err) => {
            if !code {
                let _ = media::ssh_run(cfg, &cfg.audio_stop_cmd);
            }
            return Err(err);
        }
    };
    let audios: Vec<Candidate> = audio_scored
        .iter()
        .map(|item| item.candidate.clone())
        .collect();
    let rounds = image_rounds.max(audio_rounds);
    let stop = format!("image: {image_reason}; audio: {audio_reason}");
    let mut patches = image_patches;
    patches.extend(audio_patches);

    // The audio server stays loaded while the review is open and the final
    // take runs, then it is released even if something fails.
    let pool = Pool {
        images: images.clone(),
        audios: audios.clone(),
    };
    let default = Selection {
        image: image_best_index(&image_scored).unwrap_or(0),
        audio: best_index(&audio_scored).unwrap_or(0),
    };
    let deterministic = findings_brief(&image_scored, &audio_scored);
    let review = step(tx, 7, || {
        let mut suggestion = None;
        let mut summary = None;
        let mut note = None;
        if judge::enabled(cfg) {
            log(
                tx,
                format!(
                    "judge: reviewing thumbnails and clips with {}",
                    judge::describe(cfg)
                ),
            );
            let request = judge::Request {
                vibe,
                images: &images,
                audios: &audios,
                work: &work,
                findings: Some(&deterministic),
            };
            match judge::decide(cfg, request) {
                Ok(verdict) => {
                    let detail = format!(
                        "image {} · audio {} · score {}{} · {}",
                        verdict.image + 1,
                        verdict.audio + 1,
                        verdict.score,
                        verdict.must_fix_suffix(),
                        verdict.reason
                    );
                    log(tx, format!("judge: {detail}"));
                    suggestion = Some(Selection {
                        image: verdict.image,
                        audio: verdict.audio,
                    });
                    note = Some(detail);
                    summary = Some(verdict.summary());
                }
                Err(error) => log(
                    tx,
                    format!("judge: failed, keeping the manual pick: {error:#}"),
                ),
            }
        } else if cfg.judge_enabled {
            log(
                tx,
                format!("judge: enabled but no API key for {}", judge::describe(cfg)),
            );
        }
        let request = ReviewRequest {
            pool: pool.clone(),
            suggestion,
            default,
            note,
        };
        let _ = tx.send(Msg::Choose(request));
        let selection = decisions.recv().context("the review was cancelled")?;
        Ok((selection, summary))
    });
    // The audio server stays loaded through the review: when it is cancelled,
    // stop the server the drafts stage started, or it keeps holding the GPU.
    // The code backend started no server, so there is nothing to stop.
    let (selection, judge_summary) = match review {
        Ok(values) => values,
        Err(error) => {
            if !code {
                log(tx, "stopping the audio server after the cancelled review");
                let _ = media::ssh_run(cfg, &cfg.audio_stop_cmd);
            }
            return Err(error);
        }
    };
    let selected_image = images
        .get(selection.image)
        .context("the selected image does not exist")?;
    let selected_audio = audios
        .get(selection.audio)
        .context("the selected audio draft does not exist")?;
    log(
        tx,
        format!(
            "selected image {} and audio draft {}",
            selection.image + 1,
            selection.audio + 1
        ),
    );

    let final_result = step(tx, 8, || {
        if code {
            // The final take reuses the selected draft's mix, so the review
            // hears what ships. Same vibe timbre as the drafts.
            let composed = composition
                .as_ref()
                .context("the code backend needs the stage 0 composition, but none was built")?;
            let mix = crate::compose::render::Mix::for_candidate(selection.audio);
            let timbre = crate::compose::render::Timbre::for_prompt(vibe);
            let pcm = crate::compose::render::render_long(
                &composed.composition,
                crate::compose::render::SAMPLE_RATE,
                cfg.duration_sec,
                mix,
                timbre,
            );
            let take = work.join("take.wav");
            std::fs::write(
                &take,
                crate::compose::render::write_wav(&pcm, crate::compose::render::SAMPLE_RATE),
            )
            .context("saving the take")?;
            let bytes = std::fs::metadata(&take).map(|meta| meta.len()).unwrap_or(0);
            log(
                tx,
                format!(
                    "final take: {} ({:.1} MB, code render)",
                    take.display(),
                    bytes as f64 / 1e6
                ),
            );
            return Ok(take);
        }
        let bytes = clients::generate_audio(
            cfg,
            clients::AudioRequest {
                prompt: &audio_prompt.positive,
                reference: remote.as_deref(),
                seed: selected_audio.seed,
                duration_sec: cfg.duration_sec,
                steps: cfg.steps,
                sampler: &cfg.sampler,
            },
        )?;
        let take = work.join("take.wav");
        std::fs::write(&take, &bytes).context("saving the take")?;
        log(
            tx,
            format!(
                "final take: {} ({:.1} MB)",
                take.display(),
                bytes.len() as f64 / 1e6
            ),
        );
        Ok(take)
    });
    if !code {
        let stopped = media::ssh_run(cfg, &cfg.audio_stop_cmd);
        if let Err(err) = &stopped {
            log(
                tx,
                format!("warning: the audio server is still up: {err:#}"),
            );
        }
    }
    let take = final_result?;

    let master = format!(
        "fade-in {} s, fade-out {} s, {} LUFS",
        cfg.fade_in_sec, cfg.fade_out_sec, cfg.loudness_lufs
    );

    let (final_audio, final_image) = step(tx, 9, || {
        let mastered = media::master_take(cfg, &take, &work)?;
        let mp3 = media::encode_mp3(&mastered, &work, 320)?;
        log(
            tx,
            format!(
                "master: {} ({:.0} s)",
                mp3.display(),
                media::duration_secs(&mp3)?
            ),
        );

        let final_audio = root.join("audio.mp3");
        std::fs::copy(&mp3, &final_audio)?;
        let final_image = root.join("thumbnail.png");
        if selected_image.file != final_image {
            std::fs::copy(&selected_image.file, &final_image)?;
        }
        Ok((final_audio, final_image))
    })?;

    let video = step(tx, 10, || {
        let video::Rendered {
            file: video,
            renderer,
            preset,
        } = if audio_only {
            reuse_saved_video(cfg, &root, vibe, tx)?
        } else {
            video::render(cfg, vibe, &final_image, &final_audio, &root, &mut |line| {
                log(tx, line)
            })?
        };
        let megabytes = std::fs::metadata(&video)
            .map(|meta| meta.len())
            .unwrap_or(0) as f64
            / 1e6;
        log(
            tx,
            format!("video: {} ({megabytes:.1} MB)", video.display()),
        );

        let image_candidates: Vec<_> = image_scored
            .iter()
            .map(|item| {
                serde_json::json!({
                    "file": item.candidate.file.display().to_string(),
                    "seed": item.candidate.seed,
                    "prompt": item.prompt,
                    "negative_prompt": item.negative,
                    "references": item
                        .references
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect::<Vec<_>>(),
                    "semantic_pass": item.semantic_pass,
                    "semantic_defects": item.semantic_defects,
                })
            })
            .collect();
        let audio_candidates: Vec<_> = audios
            .iter()
            .map(|candidate| {
                serde_json::json!({
                    "file": candidate.file.display().to_string(),
                    "seed": candidate.seed,
                })
            })
            .collect();

        let youtube_file = root.join("youtube.txt");
        std::fs::write(&youtube_file, &youtube.description)
            .context("saving the YouTube description")?;
        let tags_file = root.join("tags.txt");
        std::fs::write(&tags_file, youtube::tags_line(&youtube.hashtags))
            .context("saving the YouTube tags")?;
        log(
            tx,
            format!("youtube: {} ({})", youtube.title, youtube_file.display()),
        );

        let meta = serde_json::json!({
            "slug": slug,
            "source_url": source_url_value(&plan),
            "vibe": vibe,
            "audio_only": audio_only,
            "prompts": prompts::prompt_versions_json(),
            "image_prompt": &image_prompt.positive,
            "seed": selected_audio.seed,
            "image": {
                "size": format!("{}x{}", cfg.width, cfg.height),
                "steps": cfg.image_steps,
                "negative_prompt": &image_prompt.negative,
                "candidates": image_candidates,
                "selected": selection.image + 1,
                "file": final_image.display().to_string(),
            },
            "audio": {
                "backend": audio_backend_name(code),
                "model": audio_model_label(cfg),
                "prompt": &audio_prompt.positive,
                "negative_prompt": &audio_prompt.negative,
                "agents": audio_agents,
                "draft": {
                    "duration_sec": cfg.audio_draft_sec,
                    "steps": cfg.audio_draft_steps,
                    "sampler": cfg.audio_draft_sampler,
                    "candidates": audio_candidates,
                    "selected": selection.audio + 1,
                },
                "final": {
                    "duration_sec": cfg.duration_sec,
                    "steps": cfg.steps,
                    "guidance": cfg.guidance,
                    "sampler": cfg.sampler,
                    "seed": selected_audio.seed,
                },
                "master": master,
                "reference": audio_reference_value(
                    code,
                    draft_reference(guide_str.as_deref(), remote.as_deref()),
                ),
                "composition": composition
                    .as_ref()
                    .map(|run| run.meta.clone())
                    .unwrap_or(serde_json::Value::Null),
                "file": final_audio.display().to_string(),
            },
            "video": video_entry(
                &video,
                format!("{}x{}", cfg.video_width, cfg.video_height),
                renderer,
                &preset,
            ),
            "youtube": {
                "title": &youtube.title,
                "description": &youtube.description,
                "hashtags": &youtube.hashtags,
                "file": youtube_file.display().to_string(),
                "tags": tags_file.display().to_string(),
            },
            "retry": {
                "rounds": rounds,
                "image_rounds": image_rounds,
                "audio_rounds": audio_rounds,
                "stop": { "image": image_reason, "audio": audio_reason },
                "patches": patches,
            },
            "judge": judge_summary,
        });
        std::fs::write(root.join("meta.json"), serde_json::to_vec_pretty(&meta)?)?;
        Ok(video)
    })?;

    let seconds = clock.elapsed().as_secs_f64();
    record_history(
        cfg,
        tx,
        HistoryInput {
            root: &root,
            slug: &slug,
            vibe,
            started_at: &started_at,
            seconds,
            rounds,
            patches: &patches,
            stop: &stop,
        },
    );

    Ok(Outcome {
        audio: final_audio,
        image: final_image,
        video,
        seed: selected_audio.seed,
        image_prompt: image_prompt.positive,
    })
}

/// The TUI selects with 1-9, so the pool never grows past nine per side.
const MAX_POOL: usize = 9;

/// The video block of `meta.json`, next to the renderer and the particle layer
/// that the assembly preset selected.
fn video_entry(
    file: &Path,
    size: String,
    renderer: &str,
    preset: &assembly::Preset,
) -> serde_json::Value {
    serde_json::json!({
        "file": file.display().to_string(),
        "size": size,
        "renderer": renderer,
        "particles": &preset.particles,
        "preset": preset,
    })
}

/// A candidate with its deterministic score, when scoring did not fail, and
/// the prompt that produced it. The prompt is per candidate because a retry
/// round can change it. Image candidates also carry the semantic gate result
/// when the vision judge was available; audio candidates leave it unset.
struct Scored {
    candidate: Candidate,
    side: Option<score::SideScore>,
    prompt: String,
    negative: String,
    references: Vec<PathBuf>,
    semantic_pass: Option<bool>,
    semantic_defects: Vec<String>,
}

fn best_index(pool: &[Scored]) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (index, item) in pool.iter().enumerate() {
        let Some(side) = &item.side else { continue };
        let better = best.is_none_or(|current: usize| {
            let current_score = pool[current]
                .side
                .as_ref()
                .map_or(f64::MIN, |value| value.score);
            side.score > current_score
        });
        if better {
            best = Some(index);
        }
    }
    best
}

/// Image selection prefers a semantic pass over a higher technical score:
/// palette and contrast cannot see a broken hand or a limb through a prop.
/// When no candidate was assessed, or none passed, this falls back to the
/// technical ranking so the review still has a default.
fn image_best_index(pool: &[Scored]) -> Option<usize> {
    if !pool.iter().any(|item| item.semantic_pass == Some(true)) {
        return best_index(pool);
    }
    let mut best: Option<usize> = None;
    for (index, item) in pool.iter().enumerate() {
        if item.semantic_pass != Some(true) {
            continue;
        }
        let score = item.side.as_ref().map_or(f64::MIN, |side| side.score);
        let better = best.is_none_or(|current: usize| {
            score
                > pool[current]
                    .side
                    .as_ref()
                    .map_or(f64::MIN, |side| side.score)
        });
        if better {
            best = Some(index);
        }
    }
    best.or_else(|| {
        pool.iter()
            .position(|item| item.semantic_pass == Some(true))
    })
}

fn has_semantic_pass(pool: &[Scored]) -> bool {
    pool.iter().any(|item| item.semantic_pass == Some(true))
}

fn semantic_pool_failed(pool: &[Scored]) -> bool {
    !pool.is_empty() && pool.iter().all(|item| item.semantic_pass == Some(false))
}

/// Eight points of the 66-point audio side, in normalized terms.
fn audio_lost_enough(score: f64) -> bool {
    (100.0 - score) / 2.0 >= 8.0
}

fn log_best(tx: &Sender<Msg>, label: &str, pool: &[Scored]) {
    log_best_at(tx, label, pool, best_index(pool));
}

fn log_image_best(tx: &Sender<Msg>, pool: &[Scored]) {
    log_best_at(tx, "image", pool, image_best_index(pool));
}

fn log_best_at(tx: &Sender<Msg>, label: &str, pool: &[Scored], index: Option<usize>) {
    if let Some(index) = index
        && let Some(side) = &pool[index].side
    {
        let name = pool[index]
            .candidate
            .file
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("?");
        log(tx, format!("{label} best: {:.1} ({name})", side.score));
    }
}

struct ImageRound<'a> {
    cfg: &'a Config,
    tx: &'a Sender<Msg>,
    dir: &'a Path,
    prompt: &'a retry::Prompt,
    seed: u32,
    start: usize,
    count: usize,
    references: &'a [PathBuf],
}

fn generate_images(round: ImageRound<'_>) -> Result<Vec<Scored>> {
    let mut scored = Vec::with_capacity(round.count);
    for offset in 0..round.count {
        let position = round.start + offset;
        let candidate_seed = round.seed.wrapping_add(position as u32);
        let bytes = clients::generate_image(
            round.cfg,
            &round.prompt.positive,
            &round.prompt.negative,
            candidate_seed,
            round.references,
        )?;
        let path = round.dir.join(format!("image-{:02}.png", position + 1));
        std::fs::write(&path, &bytes).context("saving an image candidate")?;
        if round.cfg.image_colors > 0
            && let Err(error) = media::quantize_png(&path, round.cfg.image_colors)
        {
            log(
                round.tx,
                format!("warning: keeping the full-color candidate: {error:#}"),
            );
        }
        let (width, height) = media::png_size(&path)?;
        if (width, height) != (round.cfg.width, round.cfg.height) {
            log(
                round.tx,
                format!(
                    "warning: candidate {} returned {width}x{height} instead of {}x{}",
                    position + 1,
                    round.cfg.width,
                    round.cfg.height
                ),
            );
        }
        log(
            round.tx,
            format!(
                "image candidate {}: {} (seed {candidate_seed}, {:.1} MB)",
                position + 1,
                path.display(),
                bytes.len() as f64 / 1e6
            ),
        );
        let candidate = Candidate {
            file: path,
            seed: candidate_seed,
        };
        let mut item = Scored {
            candidate,
            side: None,
            prompt: round.prompt.positive.clone(),
            negative: round.prompt.negative.clone(),
            references: round.references.to_vec(),
            semantic_pass: None,
            semantic_defects: Vec::new(),
        };
        match score::gated_image_side(&item.candidate.file) {
            Ok((side, gates)) if gates.is_empty() => item.side = Some(side),
            Ok((_, gates)) => {
                let codes = gates
                    .iter()
                    .map(|gate| gate.code)
                    .collect::<Vec<_>>()
                    .join(",");
                log(
                    round.tx,
                    format!(
                        "warning: discarded {}: gate {codes}",
                        item.candidate.file.display()
                    ),
                );
            }
            Err(error) => log(
                round.tx,
                format!(
                    "warning: could not score {}: {error:#}",
                    item.candidate.file.display()
                ),
            ),
        }
        scored.push(item);
    }
    Ok(scored)
}

struct AudioRound<'a> {
    cfg: &'a Config,
    tx: &'a Sender<Msg>,
    dir: &'a Path,
    prompt: &'a retry::Prompt,
    reference: Option<&'a str>,
    seed: u32,
    start: usize,
    count: usize,
}

fn generate_drafts(round: AudioRound<'_>) -> Result<Vec<Scored>> {
    let mut scored = Vec::with_capacity(round.count);
    for offset in 0..round.count {
        let position = round.start + offset;
        let candidate_seed = round.seed.wrapping_add(position as u32);
        let bytes = clients::generate_audio(
            round.cfg,
            clients::AudioRequest {
                prompt: &round.prompt.positive,
                reference: round.reference,
                seed: candidate_seed,
                duration_sec: round.cfg.audio_draft_sec.max(10),
                steps: round.cfg.audio_draft_steps.max(1),
                sampler: &round.cfg.audio_draft_sampler,
            },
        )?;
        let path = round.dir.join(format!("audio-{:02}.wav", position + 1));
        std::fs::write(&path, &bytes).context("saving an audio draft")?;
        log(
            round.tx,
            format!(
                "audio draft {}: {} (seed {candidate_seed}, {:.0} s)",
                position + 1,
                path.display(),
                media::duration_secs(&path)?
            ),
        );
        let candidate = Candidate {
            file: path,
            seed: candidate_seed,
        };
        let mut item = Scored {
            candidate,
            side: None,
            prompt: round.prompt.positive.clone(),
            negative: round.prompt.negative.clone(),
            references: Vec::new(),
            semantic_pass: None,
            semantic_defects: Vec::new(),
        };
        score_draft_side(
            round.tx,
            &mut item,
            round.cfg.audio_draft_sec.max(10) as f64,
        );
        scored.push(item);
    }
    Ok(scored)
}

/// Scores one audio draft against the deterministic rubric. A gated or
/// unscorable file only warns: the review still hears it, like the ACE path.
fn score_draft_side(tx: &Sender<Msg>, item: &mut Scored, expected_sec: f64) {
    match score::gated_draft_side(&item.candidate.file, expected_sec) {
        Ok((side, gates)) if gates.is_empty() => item.side = Some(side),
        Ok((_, gates)) => {
            let codes = gates
                .iter()
                .map(|gate| gate.code)
                .collect::<Vec<_>>()
                .join(",");
            log(
                tx,
                format!(
                    "warning: discarded {}: gate {codes}",
                    item.candidate.file.display()
                ),
            );
        }
        Err(error) => log(
            tx,
            format!(
                "warning: could not score {}: {error:#}",
                item.candidate.file.display()
            ),
        ),
    }
}

/// Runs the vision gate over one freshly generated batch and records the
/// result on each candidate. Returns false when the gate was available at
/// entry but the call failed; the caller then keeps the technical pool,
/// matching the judge's fail-open rule.
fn assess_image_batch(
    cfg: &Config,
    tx: &Sender<Msg>,
    vibe: &str,
    image_prompt: &str,
    work: &Path,
    pool: &mut [Scored],
    start: usize,
) -> bool {
    let candidates: Vec<Candidate> = pool.iter().map(|item| item.candidate.clone()).collect();
    match judge::assess_images(cfg, vibe, image_prompt, &candidates, work) {
        Ok(assessments) => {
            for (offset, (item, assessment)) in pool.iter_mut().zip(&assessments).enumerate() {
                item.semantic_pass = Some(assessment.pass);
                item.semantic_defects = assessment.defects.clone();
                if assessment.pass {
                    log(tx, format!("semantic image {}: pass", start + offset + 1));
                } else {
                    log(
                        tx,
                        format!(
                            "semantic image {}: fail ({}) {}",
                            start + offset + 1,
                            assessment.defects.join(", "),
                            assessment.reason
                        ),
                    );
                }
            }
            true
        }
        Err(error) => {
            log(
                tx,
                format!("semantic image gate: failed, keeping the technical pool: {error:#}"),
            );
            false
        }
    }
}

fn semantic_failure_summary(pool: &[Scored]) -> String {
    pool.iter()
        .enumerate()
        .filter(|(_, item)| item.semantic_pass == Some(false))
        .take(3)
        .map(|(index, item)| format!("image {}: {}", index + 1, item.semantic_defects.join(", ")))
        .collect::<Vec<_>>()
        .join("; ")
}

struct ImagePool<'a> {
    cfg: &'a Config,
    tx: &'a Sender<Msg>,
    dir: &'a Path,
    work: &'a Path,
    vibe: &'a str,
    prompt: &'a mut retry::Prompt,
    seed: u32,
    count: usize,
    refs: &'a [PathBuf],
}

/// Generates the image pool and retries it while sd-server is still up. The
/// deterministic rubric ranks palette and readability; the semantic gate then
/// checks whether any candidate is visibly coherent. When every assessed
/// candidate fails, the pool regenerates with a layout patch before the run
/// is allowed to spend time on audio.
fn image_pool(request: ImagePool<'_>) -> Result<(Vec<Scored>, Vec<retry::Applied>, u32, String)> {
    let ImagePool {
        cfg,
        tx,
        dir,
        work,
        vibe,
        prompt,
        seed,
        count,
        refs,
    } = request;
    let budget = cfg.score_rounds.min(retry::IMAGE_ROUNDS);
    let reference_count = cfg.image_reference_count as usize;
    let initial_refs = references::pick(refs, 0, reference_count);
    let mut pool = generate_images(ImageRound {
        cfg,
        tx,
        dir,
        prompt,
        seed,
        start: 0,
        count,
        references: &initial_refs,
    })?;
    let mut patches = Vec::new();
    let mut used = BTreeSet::new();
    let mut rounds = 0;
    let mut reason = if budget == 0 {
        "the image retry is disabled".to_string()
    } else {
        String::new()
    };
    let mut semantic_gate = judge::enabled(cfg);
    if semantic_gate {
        semantic_gate = assess_image_batch(cfg, tx, vibe, &prompt.positive, work, &mut pool, 0);
    } else if cfg.judge_enabled {
        log(
            tx,
            format!(
                "semantic image gate: no API key for {}, using the technical pool only",
                judge::describe(cfg)
            ),
        );
    } else {
        log(
            tx,
            "semantic image gate: disabled, using the technical pool only",
        );
    }
    log_image_best(tx, &pool);

    if semantic_gate && !has_semantic_pass(&pool) {
        let semantic_patch = retry::patch_for("IMG_SEMANTIC");
        while rounds < budget && pool.len() < MAX_POOL {
            rounds += 1;
            if let Some(patch) = semantic_patch
                && used.insert(patch.key)
            {
                patches.push(prompt.apply(patch, "IMG_SEMANTIC"));
            }
            let add = count.min(MAX_POOL - pool.len());
            let start = pool.len();
            log(
                tx,
                format!(
                    "semantic image retry {rounds}/{budget}: no candidate passed, {add} new candidate(s)"
                ),
            );
            let retry_refs =
                references::pick(refs, rounds as usize * reference_count, reference_count);
            pool.extend(generate_images(ImageRound {
                cfg,
                tx,
                dir,
                prompt,
                seed,
                start,
                count: add,
                references: &retry_refs,
            })?);
            semantic_gate = assess_image_batch(
                cfg,
                tx,
                vibe,
                &prompt.positive,
                work,
                &mut pool[start..],
                start,
            );
            log_image_best(tx, &pool);
            if !semantic_gate || has_semantic_pass(&pool) {
                break;
            }
        }
        if semantic_gate && !has_semantic_pass(&pool) {
            anyhow::bail!(
                "semantic image gate: no candidate passed after {rounds} retry round(s); {}",
                semantic_failure_summary(&pool)
            );
        }
    }

    for round in (rounds + 1)..=budget {
        let Some(best) = image_best_index(&pool) else {
            reason = "no image candidate could be scored".to_string();
            break;
        };
        let Some(side) = pool[best].side.as_ref() else {
            break;
        };
        if side.score >= score::TARGET_TECHNICAL {
            reason = format!("the best image scores {:.1}", side.score);
            break;
        }
        let Some((patch, finding)) = retry::choose(&side.findings, &used) else {
            reason = format!("no patchable finding at {:.1}", side.score);
            break;
        };
        if pool.len() >= MAX_POOL {
            reason = format!("the pool is full ({MAX_POOL})");
            break;
        }
        let applied = prompt.apply(patch, finding.code);
        used.insert(patch.key);
        let add = count.min(MAX_POOL - pool.len());
        log(
            tx,
            format!(
                "retry image {round}/{budget}: {} {:+.1}, {add} new candidate(s)",
                finding.code, finding.delta
            ),
        );
        let retry_refs =
            references::pick(refs, (round as usize) * reference_count, reference_count);
        let start = pool.len();
        pool.extend(generate_images(ImageRound {
            cfg,
            tx,
            dir,
            prompt,
            seed,
            start,
            count: add,
            references: &retry_refs,
        })?);
        patches.push(applied);
        rounds = round;
        if semantic_gate {
            semantic_gate = assess_image_batch(
                cfg,
                tx,
                vibe,
                &prompt.positive,
                work,
                &mut pool[start..],
                start,
            );
        }
        log_image_best(tx, &pool);
    }

    if reason.is_empty() {
        reason = match image_best_index(&pool).and_then(|index| pool[index].side.as_ref()) {
            Some(side) if side.score >= score::TARGET_TECHNICAL => {
                format!("the best image scores {:.1}", side.score)
            }
            Some(side) => format!("the image budget is exhausted at {:.1}", side.score),
            None => "no image candidate could be scored".to_string(),
        };
    }
    Ok((pool, patches, rounds, reason))
}

struct AudioPool<'a> {
    cfg: &'a Config,
    tx: &'a Sender<Msg>,
    dir: &'a Path,
    prompt: &'a mut retry::Prompt,
    reference: Option<&'a str>,
    seed: u32,
    count: usize,
}

/// Generates the drafts and runs at most one audio round when the audio lost
/// eight points or more of its 50. The image side does not gate it.
fn audio_pool(request: AudioPool<'_>) -> Result<(Vec<Scored>, Vec<retry::Applied>, u32, String)> {
    let AudioPool {
        cfg,
        tx,
        dir,
        prompt,
        reference,
        seed,
        count,
    } = request;
    let budget = cfg.score_rounds.min(retry::AUDIO_ROUNDS);
    let mut pool = generate_drafts(AudioRound {
        cfg,
        tx,
        dir,
        prompt,
        reference,
        seed,
        start: 0,
        count,
    })?;
    let mut patches = Vec::new();
    let mut used = BTreeSet::new();
    let mut rounds = 0;
    let mut reason = if budget == 0 {
        "the audio retry is disabled".to_string()
    } else {
        String::new()
    };
    log_best(tx, "audio", &pool);

    for round in 1..=budget {
        let Some(best) = best_index(&pool) else {
            reason = "no audio candidate could be scored".to_string();
            break;
        };
        let Some(side) = pool[best].side.as_ref() else {
            break;
        };
        if side.score >= score::TARGET_TECHNICAL {
            reason = format!("the best audio scores {:.1}", side.score);
            break;
        }
        let lost = (100.0 - side.score) / 2.0;
        if !audio_lost_enough(side.score) {
            reason = format!("the audio lost {lost:.1} points, under the 8-point rule");
            break;
        }
        let Some((patch, finding)) = retry::choose(&side.findings, &used) else {
            reason = format!("no patchable finding at {:.1}", side.score);
            break;
        };
        if pool.len() >= MAX_POOL {
            reason = format!("the pool is full ({MAX_POOL})");
            break;
        }
        let applied = prompt.apply(patch, finding.code);
        used.insert(patch.key);
        let add = count.min(MAX_POOL - pool.len());
        log(
            tx,
            format!(
                "retry audio {round}/{budget}: {} {:+.1}, {add} new candidate(s)",
                finding.code, finding.delta
            ),
        );
        pool.extend(generate_drafts(AudioRound {
            cfg,
            tx,
            dir,
            prompt,
            reference,
            seed,
            start: pool.len(),
            count: add,
        })?);
        patches.push(applied);
        rounds = round;
        log_best(tx, "audio", &pool);
    }

    if reason.is_empty() {
        reason = match best_index(&pool).and_then(|index| pool[index].side.as_ref()) {
            Some(side) if side.score >= score::TARGET_TECHNICAL => {
                format!("the best audio scores {:.1}", side.score)
            }
            Some(side) => format!("the audio budget is exhausted at {:.1}", side.score),
            None => "no audio candidate could be scored".to_string(),
        };
    }
    Ok((pool, patches, rounds, reason))
}

struct CodePool<'a> {
    cfg: &'a Config,
    tx: &'a Sender<Msg>,
    dir: &'a Path,
    composition: &'a crate::compose::model::Composition,
    timbre: crate::compose::render::Timbre,
    seed: u32,
    count: usize,
}

/// Renders the validated loop with the CPU synth, one mix preset per
/// candidate. No server, no retry: the composition is valid by construction,
/// so another render would only remix the same notes. Draft `index` and the
/// final take share the candidate mix, so the review hears what ships.
fn code_audio_pool(
    request: CodePool<'_>,
) -> Result<(Vec<Scored>, Vec<retry::Applied>, u32, String)> {
    let CodePool {
        cfg,
        tx,
        dir,
        composition,
        timbre,
        seed,
        count,
    } = request;
    use crate::compose::render;
    let draft_sec = cfg.audio_draft_sec.max(10);
    let mut scored = Vec::with_capacity(count);
    for index in 0..count {
        let candidate_seed = seed.wrapping_add(index as u32);
        let preset = index % render::Mix::PRESET_COUNT;
        let pcm = render::render_long(
            composition,
            render::SAMPLE_RATE,
            draft_sec,
            render::Mix::for_candidate(index),
            timbre,
        );
        let path = dir.join(format!("audio-{:02}.wav", index + 1));
        std::fs::write(&path, render::write_wav(&pcm, render::SAMPLE_RATE))
            .context("saving a code audio draft")?;
        let actual = media::duration_secs(&path)?;
        log(
            tx,
            format!(
                "audio draft {}: {} (seed {candidate_seed}, mix {preset}, {actual:.0} s)",
                index + 1,
                path.display(),
            ),
        );
        let mut item = Scored {
            candidate: Candidate {
                file: path,
                seed: candidate_seed,
            },
            side: None,
            prompt: format!("code render, mix {preset}"),
            negative: String::new(),
            references: Vec::new(),
            semantic_pass: None,
            semantic_defects: Vec::new(),
        };
        score_draft_side(tx, &mut item, draft_sec as f64);
        scored.push(item);
    }
    log_best(tx, "audio", &scored);
    Ok((
        scored,
        Vec::new(),
        0,
        "the code backend renders the validated loop directly".to_string(),
    ))
}

/// Compact text for the judge so it does not repeat what the rubric measured.
/// The worst findings across both sides survive the 16-line cap.
fn findings_brief(images: &[Scored], audios: &[Scored]) -> String {
    let mut lines: Vec<(f64, String)> = Vec::new();
    for (label, pool) in [("image", images), ("audio", audios)] {
        for (index, item) in pool.iter().enumerate() {
            let Some(side) = &item.side else { continue };
            for finding in &side.findings {
                if finding.delta > -retry::MIN_LOSS {
                    continue;
                }
                lines.push((
                    finding.delta,
                    format!(
                        "{} {}: {} {} (lost {:.1})",
                        label,
                        index + 1,
                        finding.code,
                        finding.message,
                        finding.delta
                    ),
                ));
            }
        }
    }
    lines.sort_by(|left, right| left.0.total_cmp(&right.0));
    lines.truncate(16);
    if lines.is_empty() {
        "none".to_string()
    } else {
        lines
            .into_iter()
            .map(|(_, line)| line)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

struct HistoryInput<'a> {
    root: &'a Path,
    slug: &'a str,
    vibe: &'a str,
    started_at: &'a str,
    seconds: f64,
    rounds: u32,
    patches: &'a [retry::Applied],
    stop: &'a str,
}

/// Scores the finished run and appends it to the local database. A failure
/// here is one loud log line and never aborts the run: the artifacts are
/// already valid at that point, and only the cloud judge is allowed to
/// fail open mid-run.
fn record_history(cfg: &Config, tx: &Sender<Msg>, input: HistoryInput<'_>) {
    log(tx, "history: scoring the run for the local database");
    let result = (|| -> Result<(i64, score::RunScore, String)> {
        let score = score::score_run(input.root)?;
        score::write_json(input.root, &score)?;
        let outcome = if score.accepted {
            "accepted"
        } else {
            "accepted_by_limit"
        }
        .to_string();
        let reason = if score.accepted {
            None
        } else {
            Some(format!(
                "{}; technical {:.1}, total {:.1}",
                input.stop, score.technical, score.total
            ))
        };
        let record = history::RunRecord {
            db: &cfg.db_path,
            dir: input.root,
            slug: input.slug,
            vibe: input.vibe,
            started_at: input.started_at,
            seconds: input.seconds,
            rounds: input.rounds,
            patches: input.patches,
            outcome: &outcome,
            outcome_reason: reason.as_deref(),
        };
        let id = history::insert(&record, &score)?;
        Ok((id, score, outcome))
    })();
    match result {
        Ok((id, score, outcome)) => {
            let editorial = score
                .editorial
                .map(|value| format!("{value:.1}"))
                .unwrap_or_else(|| "-".to_string());
            log(
                tx,
                format!(
                    "history: run {id} · technical {:.1} · editorial {editorial} · total {:.1} · {outcome}",
                    score.technical, score.total
                ),
            );
            if !score.accepted {
                log(tx, format!("history: accepted by limit: {}", input.stop));
            }
            let worst = score
                .final_image
                .findings
                .iter()
                .chain(score.final_audio.findings.iter())
                .min_by(|a, b| a.delta.total_cmp(&b.delta));
            if let Some(finding) = worst {
                log(
                    tx,
                    format!(
                        "history: worst finding {} {:+.1} ({})",
                        finding.code, finding.delta, finding.message
                    ),
                );
            }
        }
        Err(error) => log(
            tx,
            format!("warning: the history was not written: {error:#}"),
        ),
    }
}

fn random_seed() -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(1);
    nanos.max(1)
}

pub fn slugify(text: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in text.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
        if out.len() >= 40 {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "take".to_string()
    } else {
        trimmed
    }
}

/// A validated agents loop always runs in stage 0: structured harmony and
/// motif calls, deterministic realization into exact notes, then validation,
/// with per-call repair budgets inside `from_agents`. Anything else bails
/// loudly. There is no template fallback in the pipeline; the standalone
/// `melodias compose` keeps one for the no-GPU path.
struct ComposedRun {
    composition: crate::compose::model::Composition,
    meta: serde_json::Value,
}

fn build_composition(
    cfg: &Config,
    vibe: &str,
    arrangement: &Option<(String, clients::AgentOutputs)>,
    work: &Path,
    tx: &Sender<Msg>,
) -> Result<ComposedRun> {
    const BARS: u32 = 16;
    let (merged, agents) = arrangement.as_ref().ok_or_else(|| {
        anyhow::anyhow!("composition has no arrangement: the Track A agents must succeed first")
    })?;
    let composition = match crate::compose::builder::from_agents(cfg, vibe, BARS, agents, merged) {
        Ok(composition) => composition,
        Err(error) => {
            anyhow::bail!("composition agents failed: {error:#}");
        }
    };
    let report = crate::compose::validate::validate(&composition);
    if !report.is_clean() {
        anyhow::bail!(
            "the composed loop failed validation:\n{}",
            crate::compose::builder::findings_summary(&report.findings)
        );
    }
    std::fs::create_dir_all(work).context("creating the work dir")?;
    std::fs::write(
        work.join("composition.json"),
        serde_json::to_vec_pretty(&composition)?,
    )
    .context("writing work/composition.json")?;
    std::fs::write(
        work.join("validation.json"),
        serde_json::to_vec_pretty(&crate::compose::builder::report_json(&composition, &report))?,
    )
    .context("writing work/validation.json")?;
    log(
        tx,
        format!(
            "composition: agents ({} bars, {} rules passed)",
            composition.total_bars,
            report.passed.len()
        ),
    );
    let meta = composition_meta(work, &composition, &report);
    Ok(ComposedRun { composition, meta })
}

/// The composed guide plus one stem per voice, next to the other work
/// artifacts. Pure synth, no GPU: the files double as the validator's
/// reproducible proof.
fn write_compose_guide(work: &Path, comp: &crate::compose::model::Composition) -> Result<PathBuf> {
    use crate::compose::model::Track;
    std::fs::create_dir_all(work).context("creating the work dir")?;
    let guide = work.join("composition-guide.wav");
    std::fs::write(
        &guide,
        crate::compose::render::write_wav(
            &crate::compose::render::render_pcm(comp, crate::compose::render::SAMPLE_RATE),
            crate::compose::render::SAMPLE_RATE,
        ),
    )
    .context("writing the composition guide")?;
    for (voice, name) in [
        (Track::Lead, "stem-lead.wav"),
        (Track::Bass, "stem-bass.wav"),
        (Track::Drums, "stem-drums.wav"),
    ] {
        std::fs::write(
            work.join(name),
            crate::compose::render::write_wav(
                &crate::compose::render::render_stem(
                    comp,
                    voice,
                    crate::compose::render::SAMPLE_RATE,
                ),
                crate::compose::render::SAMPLE_RATE,
            ),
        )
        .with_context(|| format!("writing {name}"))?;
    }
    Ok(guide)
}

/// The composed guide conditions the drafts when it exists; otherwise the
/// source window (or nothing for a vibe-only run) plays as before.
fn draft_reference<'a>(guide: Option<&'a str>, remote: Option<&'a str>) -> Option<&'a str> {
    guide.or(remote)
}

/// Audio-only runs skip the image pool and review the new audio drafts
/// against the thumbnail of the existing run in the same directory. The
/// prompt details ride along from the previous `meta.json` so the record
/// keeps its shape; scoring is skipped (side `None`) because no new pixels
/// were generated.
fn reused_thumbnail(root: &Path) -> Result<Scored> {
    let file = root.join("thumbnail.png");
    let saved: serde_json::Value = std::fs::read_to_string(root.join("meta.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let selected = saved["image"]["selected"].as_u64().unwrap_or(1) as usize;
    let entry = saved["image"]["candidates"]
        .as_array()
        .and_then(|candidates| candidates.get(selected.saturating_sub(1)));
    Ok(Scored {
        candidate: Candidate {
            file,
            seed: entry.and_then(|value| value["seed"].as_u64()).unwrap_or(0) as u32,
        },
        side: None,
        prompt: entry
            .and_then(|value| value["prompt"].as_str())
            .unwrap_or_default()
            .to_string(),
        negative: entry
            .and_then(|value| value["negative_prompt"].as_str())
            .unwrap_or_default()
            .to_string(),
        references: entry
            .and_then(|value| value["references"].as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|value| value.as_str())
                    .map(PathBuf::from)
                    .collect()
            })
            .unwrap_or_default(),
        semantic_pass: entry
            .and_then(|value| value.get("semantic_pass"))
            .and_then(serde_json::Value::as_bool),
        semantic_defects: entry
            .and_then(|value| value["semantic_defects"].as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|value| value.as_str())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
    })
}

/// Audio-only runs keep the video file of the existing run in the same
/// directory and regenerate only the soundtrack. The preset is recomputed
/// deterministically so `meta.json` keeps its shape; the file itself and its
/// original renderer label are untouched.
fn reuse_saved_video(
    cfg: &Config,
    root: &Path,
    vibe: &str,
    tx: &Sender<Msg>,
) -> Result<video::Rendered> {
    let file = root.join("video.mp4");
    let saved: serde_json::Value = std::fs::read_to_string(root.join("meta.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let renderer = match saved
        .pointer("/video/renderer")
        .and_then(|value| value.as_str())
    {
        Some("ffmpeg") => "ffmpeg",
        _ => "remotion",
    };
    let preset = assembly::choose(vibe, &cfg.assembly_preset, &cfg.video_particles)?;
    log(
        tx,
        format!("video: reusing {} (audio-only)", file.display()),
    );
    Ok(video::Rendered {
        file,
        renderer,
        preset,
    })
}

/// `meta.json` audio.agents: the per-agent texts. The pipeline aborts when
/// the agent chain fails, so this constructor only ever sees success.
fn agents_json(agents: &clients::AgentOutputs) -> serde_json::Value {
    serde_json::json!({
        "harmony": agents.harmony,
        "melody": agents.melody,
        "rhythm": agents.rhythm,
        "production": agents.production,
    })
}

/// Named brief for the audio prompt: over three params, so they travel as one
/// object. `arrangement` is the LLM-written sectional body from stage 0; the
/// pipeline aborts when that call fails, so `None` only survives for tests.
pub struct AudioBrief<'a> {
    pub vibe: &'a str,
    pub style: &'a str,
    pub arrangement: Option<&'a str>,
    pub detail: &'a str,
}

/// The channel medium is a rule: the vibe adds mood, the style is always there.
/// The skeleton is fixed (style, tempo, lead, rhythm, layers, harmony, dynamics,
/// production, structure); the content always comes from the LLM arrangement
/// stage 0 produced, and the run aborts when that call fails. `detail` holds run-
/// specific extras (BPM, instruments) and is appended verbatim; it stays empty
/// unless the run needs it. Instrumental only, always.
fn keyword_template(vibe: &str, style: &str) -> String {
    if prompts::is_calm(vibe) {
        prompts::audio_template_calm(style, vibe)
    } else {
        prompts::audio_template_driving(style, vibe)
    }
}

pub fn compose_audio_prompt(brief: AudioBrief<'_>) -> String {
    let AudioBrief {
        vibe,
        style,
        arrangement,
        detail,
    } = brief;
    let body = match arrangement {
        Some(text) => text.trim().to_string(),
        None => keyword_template(vibe, style),
    };
    prompts::audio_wrapper(vibe, style, &body, Some(detail))
}

#[cfg(test)]
#[path = "tests/pipeline.rs"]
mod tests;
