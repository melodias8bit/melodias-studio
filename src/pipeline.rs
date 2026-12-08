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
/// optional source URL and whether a reference may be used at all.
#[derive(Clone, Debug)]
pub struct RunSpec {
    pub url: Option<String>,
    pub vibe: String,
    pub reference: bool,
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

    log(tx, format!("working in {}", root.display()));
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
    let tools = match &plan {
        ReferencePlan::None => media::Preflight {
            download: false,
            upload: false,
        },
        ReferencePlan::Source(_) => media::Preflight {
            download: true,
            upload: true,
        },
        ReferencePlan::Local(_) => media::Preflight {
            download: false,
            upload: true,
        },
    };
    media::preflight(cfg, tools)?;
    video::preflight(cfg, vibe)?;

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
    // specialist agents plus the orchestrator); any failure falls back to
    // the local keyword template, never to a partial merge.
    let (image_prompt_text, youtube_draft, audio_arrangement_pair, audio_agents, composition) =
        step(tx, 0, || {
            media::ssh_run(cfg, &cfg.llm_start_cmd)?;
            clients::wait_llm(cfg, Duration::from_secs(180))?;
            let prompt = clients::ask_image_prompt(cfg, vibe)?;
            let youtube = match clients::ask_youtube(cfg, vibe) {
                Ok(draft) => Some(draft),
                Err(error) => {
                    log(
                        tx,
                        format!("youtube: keeping the static template: {error:#}"),
                    );
                    None
                }
            };
            let (agents, arrangement) = match clients::ask_audio_arrangement(cfg, vibe) {
                Ok(result) => (
                    agents_json(Some(&result.agents), None),
                    Some((result.merged, result.agents)),
                ),
                Err(error) => {
                    let reason = format!("{error:#}");
                    log(
                        tx,
                        format!("arrangement: keeping the local template: {reason}"),
                    );
                    (agents_json(None, Some(&reason)), None)
                }
            };
            // Track B, phase 3: with COMPOSE_MODE=agents the same LLM session
            // also writes a validated symbolic loop. The builder repairs against
            // its own findings; the template stands in when the model is gone or
            // the JSON never validates, so the run never blocks on theory.
            let composition = if compose_mode_on(&cfg.compose_mode) {
                Some(build_composition(cfg, vibe, &arrangement, &work, tx)?)
            } else {
                None
            };
            Ok((prompt, youtube, arrangement, agents, composition))
        })?;
    let audio_arrangement = audio_arrangement_pair.map(|(merged, _)| merged);
    let mut image_prompt = retry::Prompt::new(image_prompt_text, cfg.image_negative_prompt.clone());
    let youtube_models = youtube::Models {
        image: &cfg.image_model,
        audio: &cfg.audio_model,
        creative: &cfg.creative_model,
    };
    let youtube = youtube::compose(vibe, youtube_draft.as_ref(), &youtube_models);
    log(tx, format!("image prompt: {}", image_prompt.positive));

    // Free the LLM, then bring up the image server.
    step(tx, 1, || {
        media::ssh_run(cfg, &cfg.llm_stop_cmd)?;
        media::ssh_run(cfg, &cfg.sd_start_cmd)?;
        clients::wait_sd(cfg, Duration::from_secs(180))
    })?;

    let image_started = std::time::Instant::now();
    let (image_scored, image_patches, image_rounds, image_reason) = step(tx, 2, || {
        image_pool(
            cfg,
            tx,
            &candidates_dir,
            &mut image_prompt,
            image_seed,
            count as usize,
            &image_references,
        )
    })?;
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

    let remote = match &plan {
        ReferencePlan::None => {
            skip(tx, 3);
            skip(tx, 4);
            skip(tx, 5);
            log(tx, "reference: none (vibe-only)");
            None
        }
        ReferencePlan::Source(url) => {
            let source = step(tx, 3, || media::download_audio(url, &work))?;
            log(tx, format!("source: {}", source.display()));
            let reference = step(tx, 4, || media::pick_reference(cfg, &source, &work))?;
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
            let reference = step(tx, 4, || {
                media::prepare_reference(path, &work, cfg.reference_sec)
            })?;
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
    let guide_str = guide.as_ref().map(|path| path.display().to_string());
    let drafts_result = step(tx, 6, || {
        // The timbre reference pushes ACE-Step past what fits next to the 4B,
        // so both the image model and the LLM go away before the audio stage.
        media::ssh_run(cfg, &cfg.sd_stop_cmd)?;
        media::ssh_run(cfg, &cfg.llm_stop_cmd)?;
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
            let _ = media::ssh_run(cfg, &cfg.audio_stop_cmd);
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
        image: best_index(&image_scored).unwrap_or(0),
        audio: best_index(&audio_scored).unwrap_or(0),
    };
    let deterministic = findings_brief(&image_scored, &audio_scored);
    let (selection, judge_summary) = step(tx, 7, || {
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
    })?;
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
    let stopped = media::ssh_run(cfg, &cfg.audio_stop_cmd);
    if let Err(err) = &stopped {
        log(
            tx,
            format!("warning: the audio server is still up: {err:#}"),
        );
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
        std::fs::copy(&selected_image.file, &final_image)?;
        Ok((final_audio, final_image))
    })?;

    let video = step(tx, 10, || {
        let video::Rendered {
            file: video,
            renderer,
            preset,
        } = video::render(cfg, vibe, &final_image, &final_audio, &root, &mut |line| {
            log(tx, line)
        })?;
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
                "model": cfg.audio_model,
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
                "reference": reference_value(draft_reference(
                    guide_str.as_deref(),
                    remote.as_deref()
                )),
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
/// round can change it.
struct Scored {
    candidate: Candidate,
    side: Option<score::SideScore>,
    prompt: String,
    negative: String,
    references: Vec<PathBuf>,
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

/// Eight points of the 66-point audio side, in normalized terms.
fn audio_lost_enough(score: f64) -> bool {
    (100.0 - score) / 2.0 >= 8.0
}

fn log_best(tx: &Sender<Msg>, label: &str, pool: &[Scored]) {
    if let Some(index) = best_index(pool)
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
        };
        match score::gated_draft_side(
            &item.candidate.file,
            round.cfg.audio_draft_sec.max(10) as f64,
        ) {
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

/// Generates the image pool and retries it while sd-server is still up. The
/// best candidate of the grown pool is kept; the review sees all of them.
fn image_pool(
    cfg: &Config,
    tx: &Sender<Msg>,
    dir: &Path,
    prompt: &mut retry::Prompt,
    seed: u32,
    count: usize,
    refs: &[PathBuf],
) -> Result<(Vec<Scored>, Vec<retry::Applied>, u32, String)> {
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
    log_best(tx, "image", &pool);

    for round in 1..=budget {
        let Some(best) = best_index(&pool) else {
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
        pool.extend(generate_images(ImageRound {
            cfg,
            tx,
            dir,
            prompt,
            seed,
            start: pool.len(),
            count: add,
            references: &retry_refs,
        })?);
        patches.push(applied);
        rounds = round;
        log_best(tx, "image", &pool);
    }

    if reason.is_empty() {
        reason = match best_index(&pool).and_then(|index| pool[index].side.as_ref()) {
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

/// Scores the finished run and appends it to the local database. Failures are
/// logged and never abort the run, the same way the judge fails open.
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

/// Words that switch the arrangement to the calm variant live in
/// `src/prompts/calm_words.toml`. The vibe carries the mood, so a chill brief
/// must not get the driving drums and maximum-intensity climax of the
/// default arrangement.
fn vibe_is_calm(vibe: &str) -> bool {
    let haystack = vibe.to_ascii_lowercase();
    prompts::calm_words()
        .iter()
        .any(|word| haystack.contains(word))
}

/// `COMPOSE_MODE=agents` (Track B, phase 3): render a validated symbolic
/// loop in stage 0 and condition the ACE-Step drafts on the synth guide.
/// Anything else keeps the current source-window behavior.
fn compose_mode_on(mode: &str) -> bool {
    mode.eq_ignore_ascii_case("agents")
}

/// A validated loop plus how it was built. The composition always validates
/// before it reaches stage 6: agents repair twice inside `from_agents`, the
/// template is test-pinned clean, and anything else bails loudly as a bug.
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
    let (composition, mode) = match arrangement {
        Some((merged, agents)) => {
            match crate::compose::builder::from_agents(cfg, vibe, BARS, agents, merged) {
                Ok(composition) => (composition, "agents"),
                Err(error) => {
                    log(
                        tx,
                        format!("composition: agents failed ({error:#}), using the template"),
                    );
                    (
                        crate::compose::builder::template_for(vibe, BARS),
                        "template",
                    )
                }
            }
        }
        None => {
            log(
                tx,
                "composition: no arrangement, using the template".to_string(),
            );
            (
                crate::compose::builder::template_for(vibe, BARS),
                "template",
            )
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
            "composition: {} ({} bars, {} rules passed)",
            mode,
            composition.total_bars,
            report.passed.len()
        ),
    );
    let meta = serde_json::json!({
        "mode": mode,
        "bars": composition.total_bars,
        "key": composition.key,
        "tempo_bpm": composition.tempo_bpm,
        "file": work.join("composition.json").display().to_string(),
        "validation": {
            "clean": true,
            "rules_passed": report.passed,
        },
    });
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

/// `meta.json` audio.agents: the per-agent texts on success, or the recorded
/// fallback reason when the agent chain failed and the keyword template
/// stood in. One of the two arms is always present.
fn agents_json(
    agents: Option<&clients::AgentOutputs>,
    fallback: Option<&str>,
) -> serde_json::Value {
    match agents {
        Some(outputs) => serde_json::json!({
            "harmony": outputs.harmony,
            "melody": outputs.melody,
            "rhythm": outputs.rhythm,
            "production": outputs.production,
        }),
        None => serde_json::json!({
            "fallback": fallback.unwrap_or("unknown error"),
        }),
    }
}

/// Named brief for the audio prompt: over three params, so they travel as one
/// object. `arrangement` is the LLM-written sectional body from stage 0, which
/// covers arbitrary vibes; when that call failed, the local keyword template
/// below stands in as the offline fallback.
pub struct AudioBrief<'a> {
    pub vibe: &'a str,
    pub style: &'a str,
    pub arrangement: Option<&'a str>,
    pub detail: &'a str,
}

/// The channel medium is a rule: the vibe adds mood, the style is always there.
/// The skeleton is fixed (style, tempo, lead, rhythm, layers, harmony, dynamics,
/// production, structure); the content comes from the LLM arrangement when
/// stage 0 produced one, else from the keyword template. `detail` holds run-
/// specific extras (BPM, instruments) and is appended verbatim; it stays empty
/// unless the run needs it. Instrumental only, always.
fn keyword_template(vibe: &str, style: &str) -> String {
    if vibe_is_calm(vibe) {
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
