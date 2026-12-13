mod app;
mod assembly;
mod backfill;
mod banner;
mod clients;
mod compose;
mod config;
mod dashboard;
mod export;
mod history;
mod judge;
mod media;
mod pipeline;
mod prompts;
mod references;
mod refs;
mod retry;
mod score;
mod sketch;
mod video;
mod youtube;

use std::fs::{File, OpenOptions};
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::time::Duration;

use crossterm::style::Stylize;

use pipeline::{Msg, State};

const USAGE: &str = "usage: melodias                 (TUI)\n       melodias <url> <vibe> [--resume] [--audio-only] (headless, with a timbre reference)\n       melodias <vibe> [--no-reference] [--resume] [--audio-only] (headless, vibe-only)\n       melodias --headless <vibe> [--no-reference] [--audio-only] (headless, even for a command word)\n       melodias image <dir>      (regenerate the thumbnail of a run)\n       melodias judge <dir>      (review a finished run with the judge)\n       melodias score <dir>      (score a finished run, no GPU)\n       melodias youtube <dir>    (YouTube copy for a finished run, no GPU)\n       melodias history [view]   (runs, findings or trend, from the local database)
       melodias backfill [dir]   (score finished runs into the history database)\n       melodias dashboard        (local read-only charts over the database)
       melodias export <runs-csv> <out-dir> (static overview from history CSV, no server)\n       melodias render <dir>     (produced video with Remotion)\n       melodias video <dir>      (fast video with ffmpeg)\n       melodias short <dir>      (vertical cut + captions with ffmpeg)
       melodias compose <prompt> [--bars 16] [--song --sec 210 --mix 0 --free] (loop or full song, no GPU)
       melodias sketch <vibe> [--seed N] [--variant N] (procedural thumbnail, no GPU)\n       melodias refs fetch       (fill the reference library from a source)\n       melodias refs import      (import files or packs into the library)\n       melodias refs generate    (generate reference images with sd-server)";

fn main() -> io::Result<()> {
    let cfg = config::Config::from_env();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args
        .first()
        .is_some_and(|arg| arg == "-h" || arg == "--help")
    {
        println!("{USAGE}");
        return Ok(());
    }
    if !forces_headless(&args) {
        if args.first().is_some_and(|arg| arg == "image") {
            return run_image(cfg, &args);
        }
        if args.first().is_some_and(|arg| arg == "judge") {
            return run_judge(cfg, &args);
        }
        if args.first().is_some_and(|arg| arg == "score") {
            return run_score(cfg, &args);
        }
        if args.first().is_some_and(|arg| arg == "youtube") {
            return run_youtube(cfg, &args);
        }
        if args.first().is_some_and(|arg| arg == "history") {
            return run_history(cfg, &args);
        }
        if args.first().is_some_and(|arg| arg == "backfill") {
            return run_backfill(cfg, &args);
        }
        if args.first().is_some_and(|arg| arg == "dashboard") {
            return run_dashboard(cfg, &args);
        }
        if args.first().is_some_and(|arg| arg == "export") {
            return run_export(&args);
        }
        if args.first().is_some_and(|arg| arg == "render") {
            return run_render(cfg, &args);
        }
        if args.first().is_some_and(|arg| arg == "video") {
            return run_video(cfg, &args);
        }
        if args.first().is_some_and(|arg| arg == "short") {
            return run_short(cfg, &args);
        }
        if args.first().is_some_and(|arg| arg == "compose") {
            return compose::run_compose(&cfg, &args[1..])
                .map_err(|error| io::Error::other(format!("{error:#}")));
        }
        if args.first().is_some_and(|arg| arg == "sketch") {
            return sketch::run_sketch(&cfg, &args[1..])
                .map_err(|error| io::Error::other(format!("{error:#}")));
        }
        if args.first().is_some_and(|arg| arg == "refs") {
            return run_refs(cfg, &args);
        }
    }
    if !args.is_empty() {
        return run_headless(cfg, &args);
    }

    let mut terminal = ratatui::init();
    let result = app::run(&mut terminal, cfg);
    ratatui::restore();
    result
}

/// Subcommand words are also valid vibes. A leading `--headless` or `--`
/// forces the headless parser instead of the subcommand dispatch, so
/// `melodias --headless score` runs the vibe `score`. A trailing flag must
/// not hijack subcommands: `melodias score --headless` stays a `score`
/// invocation (usage error) instead of a costly GPU run.
fn forces_headless(args: &[String]) -> bool {
    args.first()
        .is_some_and(|arg| arg == "--headless" || arg == "--")
}

/// A scheme, a `www.` host or a common YouTube host counts as a URL. The check
/// is case-insensitive and also catches scheme-less links users paste without
/// `https://`.
fn looks_like_url(value: &str) -> bool {
    let value = value.trim().to_ascii_lowercase();
    value.contains("://")
        || value.starts_with("www.")
        || value == "youtu.be"
        || value.starts_with("youtu.be/")
        || value == "youtube.com"
        || value.starts_with("youtube.com/")
        || value.starts_with("m.youtube.com/")
        || value.starts_with("music.youtube.com/")
}

/// Parses the headless forms: `<url> <vibe>`, `<vibe>` and `<vibe>
/// --no-reference`. `--headless` forces this parser and `--` ends the options,
/// so a vibe may start with a dash. `--resume` reuses the saved stage outputs
/// of a dead run in the same output directory. `--audio-only` regenerates only
/// the soundtrack of an existing run, reusing its thumbnail and video instead
/// of running the image pool and the video render. A single URL is rejected
/// instead of being used as a vibe, and the first of two positionals must
/// look like a URL.
fn parse_headless_args(args: &[String]) -> Result<pipeline::RunSpec, String> {
    let mut reference = true;
    let mut resume = false;
    let mut audio_only = false;
    let mut end_of_options = false;
    let mut positional: Vec<&str> = Vec::new();
    for arg in args {
        if !end_of_options && arg == "--" {
            end_of_options = true;
        } else if !end_of_options && arg == "--headless" {
            continue;
        } else if !end_of_options && arg == "--no-reference" {
            reference = false;
        } else if !end_of_options && arg == "--resume" {
            resume = true;
        } else if !end_of_options && arg == "--audio-only" {
            audio_only = true;
        } else if !end_of_options && arg.starts_with('-') {
            return Err(format!("unknown option: {arg}"));
        } else {
            positional.push(arg.trim());
        }
    }
    let (url, vibe) = match positional.as_slice() {
        [] => return Err("missing the vibe".to_string()),
        [vibe] => (None, *vibe),
        [url, vibe] => (Some(*url), *vibe),
        [_, _, ..] => return Err("too many arguments: expected <url> <vibe> or <vibe>".to_string()),
    };
    if vibe.is_empty() {
        return Err("the vibe cannot be empty".to_string());
    }
    if let Some(url) = url {
        if url.is_empty() {
            return Err("the reference URL cannot be empty".to_string());
        }
        if !looks_like_url(url) {
            return Err(
                "the first of two arguments must be a reference URL; quote a multi-word vibe as \
                 one argument"
                    .to_string(),
            );
        }
        if !reference {
            return Err("--no-reference cannot be combined with a reference URL".to_string());
        }
        return Ok(pipeline::RunSpec {
            url: Some(url.to_string()),
            vibe: vibe.to_string(),
            reference,
            resume,
            audio_only,
        });
    }
    if looks_like_url(vibe) {
        return Err("a reference URL also needs a vibe".to_string());
    }
    Ok(pipeline::RunSpec {
        url: None,
        vibe: vibe.to_string(),
        reference,
        resume,
        audio_only,
    })
}

/// Runs the same pipeline the TUI drives, with a compact terminal view. Stages
/// are printed as groups with icons and color, and the plain text goes to the
/// file named by MELODIAS_LOG when it is set.
fn run_headless(cfg: config::Config, args: &[String]) -> io::Result<()> {
    let spec = parse_headless_args(args).unwrap_or_else(|error| {
        eprintln!("{error}");
        eprintln!("{USAGE}");
        std::process::exit(2);
    });

    let host = cfg.ssh_host.clone();
    let gpu = cfg.gpu_label.clone();
    let log_path = std::env::var_os("MELODIAS_LOG").map(PathBuf::from);
    if let Some(path) = &log_path {
        println!("log: {}", path.display());
    }
    let mut out = Reporter::new(log_path)?;

    banner::print(out.pretty, &gpu);

    let title = format!("♪ melodias-studio · {host}");
    let colored = out.pretty.then(|| title.as_str().cyan().bold().to_string());
    out.line(&title, colored);
    let separator = "────────────────────────────────────────";
    let colored = out.pretty.then(|| separator.dark_grey().to_string());
    out.line(separator, colored);

    let (tx, rx) = channel();
    let decisions = pipeline::spawn(cfg, spec, tx);

    for msg in rx {
        match msg {
            Msg::Stage(idx, state) => out.stage(idx, state),
            Msg::Log(text) => out.log_line(&text),
            Msg::Choose(request) => {
                out.line("", None);
                let pool = &request.pool;
                let header = format!(
                    "Review: {} images and {} audio drafts",
                    pool.images.len(),
                    pool.audios.len()
                );
                let colored = out
                    .pretty
                    .then(|| header.as_str().cyan().bold().to_string());
                out.line(&header, colored);
                for (index, candidate) in pool.images.iter().enumerate() {
                    out.log_line(&format!(
                        "image {}: {} (seed {})",
                        index + 1,
                        candidate.file.display(),
                        candidate.seed
                    ));
                }
                for (index, candidate) in pool.audios.iter().enumerate() {
                    out.log_line(&format!(
                        "audio {}: {} (seed {})",
                        index + 1,
                        candidate.file.display(),
                        candidate.seed
                    ));
                }
                if let Some(note) = &request.note {
                    out.log_line(&format!("review: {note}"));
                }
                let selection = request.suggestion.unwrap_or(request.default);
                let _ = decisions.send(selection);
                out.log_line(&format!(
                    "selected image {} and audio draft {} (headless)",
                    selection.image + 1,
                    selection.audio + 1
                ));
            }
            Msg::Done(Ok(outcome)) => {
                out.line("", None);
                let line = format!(
                    "✔ done · seed {} · {}",
                    outcome.seed,
                    outcome.audio.display()
                );
                let colored = out.pretty.then(|| line.as_str().green().bold().to_string());
                out.line(&line, colored);
                let image = format!("✔ thumbnail · {}", outcome.image.display());
                let colored = out.pretty.then(|| image.as_str().green().to_string());
                out.line(&image, colored);
                let video = format!("✔ video · {}", outcome.video.display());
                let colored = out.pretty.then(|| video.as_str().green().to_string());
                out.line(&video, colored);
                return Ok(());
            }
            Msg::Done(Err(err)) => {
                out.error(&format!("✖ failed: {err}"));
                std::process::exit(1);
            }
        }
    }
    Ok(())
}

/// Serves the read-only dashboard on localhost. It never writes the database.
fn run_dashboard(cfg: config::Config, args: &[String]) -> io::Result<()> {
    let mut port = dashboard::DEFAULT_PORT;
    let mut limit = dashboard::DEFAULT_LIMIT;
    let mut index = 1;
    while let Some(arg) = args.get(index) {
        match arg.as_str() {
            "--port" => port = next_value(args, &mut index, "--port"),
            "--limit" => limit = next_value(args, &mut index, "--limit"),
            other => {
                eprintln!("usage: melodias dashboard [--port {port}] [--limit {limit}]");
                eprintln!("unknown option: {other}");
                std::process::exit(2);
            }
        }
        index += 1;
    }
    if port == 0 {
        eprintln!("--port must be between 1 and 65535");
        std::process::exit(2);
    }
    dashboard::serve(cfg.db_path.clone(), cfg.out_dir.clone(), port, limit.max(1))
        .map_err(|error| io::Error::other(format!("{error:#}")))
}

/// Renders the static dashboard overview from history CSV files. It only
/// reads the given CSVs and writes `index.html` into the out directory.
fn run_export(args: &[String]) -> io::Result<()> {
    let mut runs_csv = None;
    let mut findings_csv = None;
    let mut trend_csv = None;
    let mut out_dir = None;
    let mut index = 1;
    while let Some(arg) = args.get(index) {
        match arg.as_str() {
            "--findings" => {
                index += 1;
                findings_csv = args.get(index);
            }
            "--trend" => {
                index += 1;
                trend_csv = args.get(index);
            }
            other if other.starts_with('-') => {
                eprintln!(
                    "usage: melodias export <runs-csv> <out-dir> \
                     [--findings <findings-csv>] [--trend <trend-csv>]"
                );
                eprintln!("unknown option: {other}");
                std::process::exit(2);
            }
            other => {
                if runs_csv.is_none() {
                    runs_csv = Some(other);
                } else if out_dir.is_none() {
                    out_dir = Some(other);
                } else {
                    eprintln!(
                        "usage: melodias export <runs-csv> <out-dir> \
                         [--findings <findings-csv>] [--trend <trend-csv>]"
                    );
                    std::process::exit(2);
                }
            }
        }
        index += 1;
    }
    let (Some(runs_csv), Some(out_dir)) = (runs_csv, out_dir) else {
        eprintln!(
            "usage: melodias export <runs-csv> <out-dir> \
             [--findings <findings-csv>] [--trend <trend-csv>]"
        );
        std::process::exit(2);
    };
    export::export_to_dir(
        PathBuf::from(runs_csv).as_path(),
        findings_csv.map(PathBuf::from).as_deref(),
        trend_csv.map(PathBuf::from).as_deref(),
        PathBuf::from(out_dir).as_path(),
    )
    .map_err(|error| io::Error::other(format!("{error:#}")))?;
    println!(
        "export: {}",
        PathBuf::from(out_dir).join("index.html").display()
    );
    Ok(())
}

fn next_value<T: std::str::FromStr>(args: &[String], index: &mut usize, flag: &str) -> T {
    *index += 1;
    let Some(value) = args.get(*index).and_then(|value| value.parse::<T>().ok()) else {
        eprintln!("{flag} needs a valid value");
        std::process::exit(2);
    };
    value
}

/// Scores a finished run with the deterministic rubric: every candidate and
/// the final pair. No GPU, no cloud, and the only write is work/score.json.
fn run_score(cfg: config::Config, args: &[String]) -> io::Result<()> {
    let as_json = args.iter().any(|arg| arg == "--json");
    let Some(target) = args.get(1).filter(|arg| !arg.starts_with("--")) else {
        eprintln!("usage: melodias score <output-dir> [--json]");
        std::process::exit(2);
    };
    let requested = PathBuf::from(target);
    let dir = if requested.is_dir() {
        requested
    } else {
        cfg.out_dir.join(target)
    };
    let dir = std::fs::canonicalize(&dir)?;
    let run = score::score_run(&dir).map_err(|error| io::Error::other(format!("{error:#}")))?;
    let path =
        score::write_json(&dir, &run).map_err(|error| io::Error::other(format!("{error:#}")))?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&run)?);
        return Ok(());
    }
    print_score(&run);
    println!("wrote {}", path.display());
    Ok(())
}

/// Writes the YouTube copy for a finished run without touching the GPU. An
/// existing `youtube.txt` or the copy in `meta.json` (for example, the one the
/// pipeline wrote with the LLM) is kept; `--force` rebuilds the static template
/// from the vibe, and `--opencode` asks the cloud model for the copy.
fn run_youtube(cfg: config::Config, args: &[String]) -> io::Result<()> {
    let mut force = false;
    let mut opencode = false;
    let mut target = None;
    for arg in &args[1..] {
        match arg.as_str() {
            "--force" => force = true,
            "--opencode" => opencode = true,
            other if other.starts_with('-') => {
                eprintln!("unknown option: {other}");
                std::process::exit(2);
            }
            other => target = Some(other),
        }
    }
    let Some(target) = target else {
        eprintln!("usage: melodias youtube <output-dir> [--force] [--opencode]");
        std::process::exit(2);
    };
    let requested = PathBuf::from(target);
    let dir = if requested.is_dir() {
        requested
    } else {
        cfg.out_dir.join(target)
    };
    let dir = std::fs::canonicalize(&dir)?;
    let meta_path = dir.join("meta.json");
    let text = std::fs::read_to_string(&meta_path)?;
    let mut meta: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| io::Error::other(format!("invalid {}: {error}", meta_path.display())))?;
    let vibe = meta["vibe"].as_str().unwrap_or("8-bit instrumental");
    let file = dir.join("youtube.txt");
    let (draft, cloud_ok) = if opencode {
        match judge::ask_opencode(&cfg, &youtube::system(), &youtube::user_prompt(vibe)) {
            Ok(reply) => match clients::parse_youtube(&reply) {
                Ok(draft) => (Some(draft), true),
                Err(error) => {
                    eprintln!("warning: youtube: {error:#}");
                    (None, false)
                }
            },
            Err(error) => {
                eprintln!("warning: opencode: {error:#}");
                (None, false)
            }
        }
    } else {
        (None, false)
    };
    let models = youtube::Models {
        image: &cfg.image_model,
        audio: &cfg.audio_model,
        creative: &cfg.creative_model,
    };
    let generated = youtube::compose(vibe, draft.as_ref(), &models);
    let overwrite = force || (opencode && cloud_ok);
    let stored = if overwrite {
        None
    } else {
        youtube::from_meta(&meta)
    };
    let saved = if overwrite {
        None
    } else {
        std::fs::read_to_string(&file)
            .ok()
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
    };
    let metadata = if overwrite {
        generated
    } else if let Some(description) = saved {
        // A hand-edited youtube.txt wins over the copy stored in meta.json.
        let fallback = stored.unwrap_or(generated);
        youtube::Metadata {
            title: fallback.title,
            description: format!("{description}\n"),
            hashtags: fallback.hashtags,
        }
    } else if let Some(copy) = stored {
        copy
    } else {
        generated
    };
    std::fs::write(&file, &metadata.description)?;
    let tags_file = dir.join("tags.txt");
    std::fs::write(&tags_file, youtube::tags_line(&metadata.hashtags))?;
    meta["youtube"] = serde_json::json!({
        "title": &metadata.title,
        "description": &metadata.description,
        "hashtags": &metadata.hashtags,
        "file": file.display().to_string(),
        "tags": tags_file.display().to_string(),
    });
    std::fs::write(&meta_path, serde_json::to_vec_pretty(&meta)?)?;
    println!("youtube: {}", metadata.title);
    println!("path: {}", file.display());
    println!("tags: {}", tags_file.display());
    println!("hashtags: {}", metadata.hashtags.join(" "));
    println!();
    print!("{}", metadata.description);
    Ok(())
}

/// Reads the local history database. Never writes to it.
fn run_history(cfg: config::Config, args: &[String]) -> io::Result<()> {
    let mut mode = "runs";
    let mut format = history::Format::Table;
    let mut by = history::By::Day;
    let mut index = 1;
    while let Some(arg) = args.get(index) {
        match arg.as_str() {
            "--json" => format = history::Format::Json,
            "--csv" => format = history::Format::Csv,
            "--by" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("usage: melodias history trend --by day|week|month");
                    std::process::exit(2);
                };
                by = history::By::parse(value).unwrap_or_else(|| {
                    eprintln!("unknown period: {value}, expected day, week or month");
                    std::process::exit(2);
                });
            }
            other if other.starts_with('-') => {
                eprintln!("unknown option: {other}");
                std::process::exit(2);
            }
            other => mode = other,
        }
        index += 1;
    }
    let db = &cfg.db_path;
    if !db.is_file() && format == history::Format::Table {
        println!("no history at {}", db.display());
        println!("the next finished run writes it, or use make backfill");
        return Ok(());
    }
    let text = (|| -> anyhow::Result<String> {
        match mode {
            "runs" => history::render_runs(&history::recent(db, 20)?, format),
            "findings" => history::render_findings(&history::findings(db)?, format),
            "trend" => history::render_trend(&history::trend(db, by)?, format),
            other => {
                eprintln!("unknown history view: {other}, expected runs, findings or trend");
                std::process::exit(2);
            }
        }
    })()
    .map_err(|error| io::Error::other(format!("{error:#}")))?;
    println!("{}", text.trim_end_matches('\n'));
    Ok(())
}

/// Human-readable reference for the score report. A missing field is an older
/// run, which must not be confused with the explicit `none` of a vibe-only run.
fn reference_label(reference: Option<&str>) -> &str {
    reference.unwrap_or("(not recorded)")
}

fn print_score(run: &score::RunScore) {
    println!("score: {}", run.dir);
    println!("reference: {}", reference_label(run.reference.as_deref()));
    for candidate in &run.images {
        println!(
            "  image {:>2} {:>5.1}  {}{}",
            candidate.index,
            candidate.score,
            file_name(&candidate.file),
            if candidate.selected {
                "  (selected)"
            } else {
                ""
            }
        );
    }
    for candidate in &run.audios {
        println!(
            "  audio {:>2} {:>5.1}  {}",
            candidate.index,
            candidate.score,
            file_name(&candidate.file)
        );
    }
    println!(
        "final: image {:.1} and audio {:.1}",
        run.final_image.score, run.final_audio.score
    );
    let editorial = run
        .editorial
        .map(|value| format!("{value:.1}"))
        .unwrap_or_else(|| "-".to_string());
    println!(
        "technical {:.1} · editorial {} · total {:.1} · {}",
        run.technical,
        editorial,
        run.total,
        if run.accepted {
            "accepted"
        } else {
            "below target"
        }
    );
    if !run.gates.is_empty() {
        println!("gates");
        for gate in &run.gates {
            println!("  {}  {}", gate.code, gate.message);
        }
    }
    let mut findings: Vec<&score::Finding> = run
        .final_image
        .findings
        .iter()
        .chain(run.final_audio.findings.iter())
        .collect();
    findings.sort_by(|a, b| a.delta.total_cmp(&b.delta));
    if !findings.is_empty() {
        println!("findings");
        for finding in findings.iter().take(6) {
            println!(
                "  {:<14} {:>6.1}  {}",
                finding.code, finding.delta, finding.message
            );
        }
    }
    let skipped: Vec<&str> = run
        .final_image
        .skipped
        .iter()
        .chain(run.final_audio.skipped.iter())
        .copied()
        .collect();
    if !skipped.is_empty() {
        println!("not evaluated: {}", skipped.join(", "));
    }
}

fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

/// Runs the OpenRouter judge on the candidates of a finished run.
fn run_judge(cfg: config::Config, args: &[String]) -> io::Result<()> {
    let [_, target] = args else {
        eprintln!("usage: melodias judge <output-dir>");
        std::process::exit(2);
    };
    if !judge::enabled(&cfg) {
        eprintln!(
            "the judge has no API key: set OPENCODE_API_KEY (preferred) or OPENROUTER_API_KEY"
        );
        std::process::exit(2);
    }
    let requested = PathBuf::from(target);
    let dir = if requested.is_dir() {
        requested
    } else {
        cfg.out_dir.join(target)
    };
    let dir = std::fs::canonicalize(&dir)?;
    let meta: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("meta.json"))?)?;
    let vibe = meta["vibe"]
        .as_str()
        .unwrap_or("original 8-bit instrumental");
    let candidates = |value: &serde_json::Value| -> Vec<pipeline::Candidate> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|candidate| {
                let file = PathBuf::from(candidate["file"].as_str()?);
                let file = dir
                    .join("candidates")
                    .join(file.file_name().unwrap_or_default());
                Some(pipeline::Candidate {
                    file,
                    seed: candidate["seed"].as_u64()? as u32,
                })
            })
            .collect()
    };
    let images = candidates(&meta["image"]["candidates"]);
    let audios = candidates(&meta["audio"]["draft"]["candidates"]);
    if images.is_empty() || audios.is_empty() {
        eprintln!("meta.json has no image or audio candidates");
        std::process::exit(2);
    }
    let work = dir.join("work");
    let verdict = judge::decide(
        &cfg,
        judge::Request {
            vibe,
            images: &images,
            audios: &audios,
            work: &work,
            findings: None,
        },
    )
    .map_err(|error| io::Error::other(format!("{error:#}")))?;
    println!(
        "judge: image {} · audio {} · score {}{} · {}",
        verdict.image + 1,
        verdict.audio + 1,
        verdict.score,
        verdict.must_fix_suffix(),
        verdict.reason
    );
    println!("raw: {}", dir.join("work/judge/verdict.json").display());
    Ok(())
}

/// Renders the produced video with the Remotion project: overlay clips, an
/// audio-reactive waveform and a slow zoom. Slower than ffmpeg.
fn run_render(cfg: config::Config, args: &[String]) -> io::Result<()> {
    let [_, target] = args else {
        eprintln!("usage: melodias render <output-dir>");
        std::process::exit(2);
    };
    let requested = PathBuf::from(target);
    let dir = if requested.is_dir() {
        requested
    } else {
        cfg.out_dir.join(target)
    };
    let dir = std::fs::canonicalize(&dir)?;
    let image = dir.join("thumbnail.png");
    let audio = dir.join("audio.mp3");
    for path in [&image, &audio] {
        if !path.is_file() {
            eprintln!("missing {}", path.display());
            std::process::exit(2);
        }
    }
    std::fs::create_dir_all(dir.join("work"))?;
    let meta_path = dir.join("meta.json");
    let mut meta = std::fs::read_to_string(&meta_path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
    let vibe = meta
        .as_ref()
        .and_then(|value| value["vibe"].as_str())
        .unwrap_or("");
    let temp = dir.join("work").join("video-remotion.mp4");
    let preset = video::render_remotion(&cfg, vibe, &image, &audio, &temp, &mut |line| {
        println!("{line}")
    })
    .map_err(|error| io::Error::other(format!("{error:#}")))?;
    let output = dir.join("video.mp4");
    if output.is_file() {
        let _ = std::fs::copy(&output, dir.join("video-ffmpeg.mp4"));
    }
    std::fs::rename(&temp, &output)?;
    if let Some(meta) = meta.as_mut() {
        meta["video"]["renderer"] = serde_json::json!("remotion");
        meta["video"]["particles"] = serde_json::json!(preset.particles);
        meta["video"]["preset"] = serde_json::to_value(&preset)?;
        meta["video"]["file"] = serde_json::json!(output.display().to_string());
        std::fs::write(&meta_path, serde_json::to_vec_pretty(&meta)?)?;
    }
    println!("video: {}", output.display());
    Ok(())
}

/// Regenerates the thumbnail of a finished run from its stored prompt, keeping
/// the chosen seed, then rebuilds the video. It only uses sd-server.
fn run_image(cfg: config::Config, args: &[String]) -> io::Result<()> {
    let [_, target] = args else {
        eprintln!("usage: melodias image <output-dir>");
        std::process::exit(2);
    };
    let requested = PathBuf::from(target);
    let dir = if requested.is_dir() {
        requested
    } else {
        cfg.out_dir.join(target)
    };
    let meta_path = dir.join("meta.json");
    let text = std::fs::read_to_string(&meta_path)?;
    let mut meta: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| io::Error::other(format!("invalid {}: {error}", meta_path.display())))?;
    let selected = meta["image"]["selected"].as_u64().unwrap_or(1) as usize;
    let entry = meta["image"]["candidates"]
        .as_array()
        .and_then(|candidates| candidates.get(selected.saturating_sub(1)));
    let prompt = entry
        .and_then(|candidate| candidate["prompt"].as_str())
        .or_else(|| meta["image_prompt"].as_str())
        .ok_or_else(|| io::Error::other("meta.json has no image prompt"))?
        .to_string();
    let prompt = clients::sanitize_eye_prompt(&prompt);
    let negative = entry
        .and_then(|candidate| candidate["negative_prompt"].as_str())
        .or_else(|| meta["image"]["negative_prompt"].as_str())
        .unwrap_or(&cfg.image_negative_prompt)
        .to_string();
    let count = meta["image"]["candidates"]
        .as_array()
        .map(|candidates| candidates.len() + 1)
        .unwrap_or(1);
    let seed = entry
        .and_then(|candidate| candidate["seed"].as_u64())
        .unwrap_or(1) as u32;
    let references: Vec<PathBuf> = entry
        .and_then(|candidate| candidate["references"].as_array())
        .map(|list| {
            list.iter()
                .filter_map(|value| value.as_str())
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default();
    let candidate = dir.join("candidates").join(format!("image-{count:02}.png"));

    media::ssh_run(&cfg, &cfg.audio_stop_cmd)
        .map_err(|error| io::Error::other(format!("{error:#}")))?;
    media::ssh_run(&cfg, &cfg.sd_start_cmd)
        .map_err(|error| io::Error::other(format!("{error:#}")))?;
    let generated = (|| -> anyhow::Result<()> {
        clients::wait_sd(&cfg, Duration::from_secs(180))?;
        let bytes = clients::generate_image(&cfg, &prompt, &negative, seed, &references)?;
        if let Some(parent) = candidate.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&candidate, &bytes)?;
        media::png_size(&candidate)?;
        Ok(())
    })();
    let stopped = media::ssh_run(&cfg, &cfg.sd_stop_cmd);
    generated.map_err(|error| io::Error::other(format!("{error:#}")))?;
    if let Err(error) = stopped {
        eprintln!("warning: sd-server: {error:#}");
    }

    let thumbnail = dir.join("thumbnail.png");
    let backup = dir.join("thumbnail-old.png");
    if thumbnail.is_file() {
        std::fs::copy(&thumbnail, &backup)?;
    }
    std::fs::copy(&candidate, &thumbnail)?;

    if let Some(candidates) = meta["image"]["candidates"].as_array_mut() {
        candidates.push(serde_json::json!({
            "file": candidate.display().to_string(),
            "seed": seed,
            "prompt": prompt,
            "negative_prompt": negative,
            "references": references
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>(),
        }));
    }
    meta["image"]["selected"] = serde_json::json!(count);
    meta["image"]["file"] = serde_json::json!(thumbnail.display().to_string());
    meta["image_prompt"] = serde_json::json!(prompt);
    std::fs::write(&meta_path, serde_json::to_vec_pretty(&meta)?)?;

    println!("image: {}", thumbnail.display());
    let audio = dir.join("audio.mp3");
    let vibe = meta["vibe"].as_str().unwrap_or("").to_string();
    let rendered = video::render(&cfg, &vibe, &thumbnail, &audio, &dir, &mut |line| {
        println!("{line}")
    })
    .map_err(|error| io::Error::other(format!("{error:#}")))?;
    meta["video"]["file"] = serde_json::json!(rendered.file.display().to_string());
    meta["video"]["renderer"] = serde_json::json!(rendered.renderer);
    meta["video"]["particles"] = serde_json::json!(rendered.preset.particles);
    meta["video"]["preset"] = serde_json::to_value(&rendered.preset)?;
    std::fs::write(&meta_path, serde_json::to_vec_pretty(&meta)?)?;
    println!("video: {}", rendered.file.display());
    Ok(())
}

/// Assembles the video of a finished run without touching the GPU.
fn run_video(cfg: config::Config, args: &[String]) -> io::Result<()> {
    let [_, target] = args else {
        eprintln!("usage: melodias video <output-dir>");
        std::process::exit(2);
    };
    let requested = std::path::PathBuf::from(target);
    let dir = if requested.is_dir() {
        requested
    } else {
        cfg.out_dir.join(target)
    };
    let image = dir.join("thumbnail.png");
    let audio = dir.join("audio.mp3");
    for path in [&image, &audio] {
        if !path.is_file() {
            eprintln!("missing {}", path.display());
            std::process::exit(2);
        }
    }
    let video = {
        let meta_path = dir.join("meta.json");
        let mut meta = std::fs::read_to_string(&meta_path)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
        let vibe = meta
            .as_ref()
            .and_then(|value| value["vibe"].as_str())
            .unwrap_or("");
        let preset = assembly::choose(vibe, &cfg.assembly_preset, &cfg.video_particles)
            .map_err(|error| io::Error::other(format!("{error:#}")))?;
        let video = media::assemble_video(&cfg, &preset, &image, &audio, &dir)
            .map_err(|error| io::Error::other(format!("{error:#}")))?;
        if let Some(meta) = meta.as_mut() {
            meta["video"]["file"] = serde_json::json!(video.display().to_string());
            meta["video"]["renderer"] = serde_json::json!("ffmpeg");
            meta["video"]["particles"] = serde_json::json!(preset.particles);
            meta["video"]["preset"] = serde_json::to_value(&preset)?;
            std::fs::write(&meta_path, serde_json::to_vec_pretty(&meta)?)?;
        }
        video
    };
    println!("video: {}", video.display());
    Ok(())
}

/// Cuts a vertical TikTok short out of a finished run, without touching the
/// GPU and without LLMs. It picks the loudest `sec` window with ffmpeg
/// ebur128 unless `--start` is given, then assembles 1080x1920 with ffmpeg.
fn run_short(cfg: config::Config, args: &[String]) -> io::Result<()> {
    let mut target: Option<String> = None;
    let mut sec = 32.0;
    let mut start: Option<f64> = None;
    let mut platform: Option<String> = None;
    let mut focus = 0.5;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--sec" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("{SHORT_USAGE}");
                    std::process::exit(2);
                }
                sec = args[i].parse().unwrap_or_else(|_| {
                    eprintln!("invalid --sec {}", args[i]);
                    std::process::exit(2);
                });
            }
            "--start" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("{SHORT_USAGE}");
                    std::process::exit(2);
                }
                start = Some(args[i].parse().unwrap_or_else(|_| {
                    eprintln!("invalid --start {}", args[i]);
                    std::process::exit(2);
                }));
            }
            "--platform" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("{SHORT_USAGE}");
                    std::process::exit(2);
                }
                let value = args[i].to_ascii_lowercase();
                if !youtube::SHORT_PLATFORMS.contains(&value.as_str()) {
                    eprintln!("--platform must be tiktok, shorts or reels");
                    std::process::exit(2);
                }
                platform = Some(value);
            }
            "--focus" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("{SHORT_USAGE}");
                    std::process::exit(2);
                }
                focus = parse_focus(&args[i]).unwrap_or_else(|_| {
                    eprintln!("invalid --focus {}", args[i]);
                    std::process::exit(2);
                });
            }
            other if other.starts_with("--") => {
                eprintln!("unknown flag {other}");
                eprintln!("{SHORT_USAGE}");
                std::process::exit(2);
            }
            _ => {
                if target.is_none() {
                    target = Some(args[i].clone());
                }
            }
        }
        i += 1;
    }
    let Some(target) = target else {
        eprintln!("{SHORT_USAGE}");
        std::process::exit(2);
    };
    let requested = std::path::PathBuf::from(target);
    let dir = if requested.is_dir() {
        requested
    } else {
        cfg.out_dir.join(requested)
    };
    let image = dir.join("thumbnail.png");
    let audio = dir.join("audio.mp3");
    for path in [&image, &audio] {
        if !path.is_file() {
            eprintln!("missing {}", path.display());
            std::process::exit(2);
        }
    }
    if !(5.0..=180.0).contains(&sec) {
        eprintln!("--sec must be between 5 and 180");
        std::process::exit(2);
    }
    let total =
        media::duration_secs(&audio).map_err(|error| io::Error::other(format!("{error:#}")))?;
    if total < sec + 1.0 {
        eprintln!("the track is {total:.1} s long, too short for a {sec:.0} s short");
        std::process::exit(2);
    }
    let start = match start {
        Some(value) => value.clamp(0.0, total - sec),
        None => media::loudest_window(&audio, sec)
            .map_err(|error| io::Error::other(format!("{error:#}")))?
            .clamp(0.0, total - sec),
    };
    let clip = dir.join("work").join("short-audio.mp3");
    media::extract_short_audio(&audio, &clip, start, sec)
        .map_err(|error| io::Error::other(format!("{error:#}")))?;
    let (title, subtitle, vibe, hashtags) = short_copy(&dir);
    let out = dir.join("short.mp4");
    media::assemble_short(&image, &clip, &out, &title, &subtitle, focus)
        .map_err(|error| io::Error::other(format!("{error:#}")))?;
    let platforms: Vec<String> = match platform.clone() {
        Some(value) => vec![value],
        None => vec!["tiktok".to_string(), "shorts".to_string()],
    };
    let mut caption = String::new();
    for (idx, platform) in platforms.iter().enumerate() {
        if platforms.len() > 1 {
            if idx > 0 {
                caption.push_str("\n---\n\n");
            }
            caption.push_str(youtube::short_header(platform));
            caption.push_str("\n\n");
        }
        caption.push_str(&youtube::short_caption(&title, &vibe, &hashtags, platform));
        caption.push('\n');
    }
    let caption_path = dir.join("short.txt");
    std::fs::write(&caption_path, &caption)
        .map_err(|error| io::Error::other(format!("{error:#}")))?;
    let tags_path = dir.join("tags.txt");
    std::fs::write(&tags_path, youtube::tags_line(&hashtags))
        .map_err(|error| io::Error::other(format!("{error:#}")))?;
    let meta_path = dir.join("meta.json");
    if let Ok(text) = std::fs::read_to_string(&meta_path)
        && let Ok(mut meta) = serde_json::from_str::<serde_json::Value>(&text)
    {
        meta["video"]["short"] = serde_json::json!({
            "file": out.display().to_string(),
            "start_sec": start,
            "duration_sec": sec,
            "focus": focus,
            "caption": caption_path.display().to_string(),
            "tags": tags_path.display().to_string(),
            "platforms": platforms,
        });
        if let Ok(pretty) = serde_json::to_vec_pretty(&meta) {
            let _ = std::fs::write(&meta_path, pretty);
        }
    }
    println!("short: {} (start {start:.1}s, {sec:.0}s)", out.display());
    println!("caption: {}", caption_path.display());
    println!("tags: {}", tags_path.display());
    Ok(())
}

/// Usage for `melodias short`, kept in one place so every flag error matches.
const SHORT_USAGE: &str = "usage: melodias short <output-dir> [--sec 32] [--start 103.0] [--focus 0.31|left|center|right] [--platform tiktok|shorts|reels]";

/// Parses the horizontal focus for the vertical crop: `left` is 0.25,
/// `center` is 0.5, `right` is 0.75, or a 0.0-1.0 float.
fn parse_focus(raw: &str) -> Result<f64, String> {
    match raw.to_ascii_lowercase().as_str() {
        "left" => Ok(0.25),
        "center" => Ok(0.5),
        "right" => Ok(0.75),
        _ => raw
            .parse::<f64>()
            .map_err(|_| format!("invalid --focus {raw}"))
            .and_then(|value| {
                if (0.0..=1.0).contains(&value) {
                    Ok(value)
                } else {
                    Err(format!("invalid --focus {raw}"))
                }
            }),
    }
}

/// Title, overlay subtitle, vibe and hashtags for the vertical cut and its
/// caption, read from a finished run.
fn short_copy(dir: &std::path::Path) -> (String, String, String, Vec<String>) {
    let text = std::fs::read_to_string(dir.join("meta.json")).unwrap_or_default();
    let meta: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let title = meta
        .pointer("/youtube/title")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    let vibe = meta
        .pointer("/vibe")
        .and_then(|value| value.as_str())
        .unwrap_or("");
    let subtitle = vibe
        .split(',')
        .next()
        .unwrap_or("8-bit chiptune")
        .trim()
        .to_string();
    let slug = dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("melodias8bit");
    let title = if title.is_empty() {
        slug.to_string()
    } else {
        title
    };
    let subtitle = if subtitle.is_empty() {
        "8-bit chiptune".to_string()
    } else {
        subtitle
    };
    let hashtags = meta
        .pointer("/youtube/hashtags")
        .and_then(|value| value.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|value| value.as_str())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    (title, subtitle, vibe.to_string(), hashtags)
}

struct Reporter {
    log: Option<File>,
    pretty: bool,
}

impl Reporter {
    fn new(path: Option<PathBuf>) -> io::Result<Self> {
        let log = match path {
            Some(path) => {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                media::set_child_log(path.clone());
                Some(OpenOptions::new().create(true).append(true).open(path)?)
            }
            None => None,
        };
        Ok(Self {
            log,
            pretty: io::stdout().is_terminal(),
        })
    }

    fn line(&mut self, plain: &str, colored: Option<String>) {
        if let Some(file) = self.log.as_mut() {
            let _ = writeln!(file, "{plain}");
        }
        match colored {
            Some(text) => println!("{text}"),
            None => println!("{plain}"),
        }
    }

    fn error(&mut self, plain: &str) {
        if let Some(file) = self.log.as_mut() {
            let _ = writeln!(file, "{plain}");
        }
        if self.pretty {
            eprintln!("{}", plain.red().bold());
        } else {
            eprintln!("{plain}");
        }
    }

    fn stage(&mut self, idx: usize, state: State) {
        let Some(plain) = pipeline::stage_label(idx, state) else {
            return;
        };
        if state == State::Running {
            self.line("", None);
        }
        let colored = match state {
            State::Running => self
                .pretty
                .then(|| plain.as_str().yellow().bold().to_string()),
            State::Ok => self.pretty.then(|| plain.as_str().green().to_string()),
            State::Skipped => self.pretty.then(|| plain.as_str().dark_grey().to_string()),
            State::Failed => self.pretty.then(|| plain.as_str().red().bold().to_string()),
            State::Pending => None,
        };
        self.line(&plain, colored);
    }

    fn log_line(&mut self, text: &str) {
        let plain = format!("   · {text}");
        let colored = self.pretty.then(|| plain.as_str().dark_grey().to_string());
        self.line(&plain, colored);
    }
}

fn run_refs(cfg: config::Config, args: &[String]) -> io::Result<()> {
    refs::cli::run(&cfg, &args[1..]).map_err(|error| io::Error::other(format!("{error:#}")))
}

fn run_backfill(cfg: config::Config, args: &[String]) -> io::Result<()> {
    backfill::run(&cfg, &args[1..]).map_err(|error| io::Error::other(format!("{error:#}")))
}

#[cfg(test)]
#[path = "tests/main.rs"]
mod tests;
