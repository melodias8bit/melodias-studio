//! The video stage. Remotion is the default and there is no silent fallback:
//! if the project or pnpm is missing, the stage fails with the command to fix
//! it. ffmpeg is used only when `VIDEO_RENDERER=ffmpeg` or through
//! `melodias video`, which is the explicit fast path.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::assembly::{Chosen, Preset};
use crate::config::Config;
use crate::media;

pub struct Rendered {
    pub file: PathBuf,
    pub renderer: &'static str,
    pub chosen: Chosen,
}

impl Rendered {
    /// The `video` object written to `meta.json`, additive to the old keys.
    pub fn meta(&self, width: u32, height: u32) -> serde_json::Value {
        serde_json::json!({
            "file": self.file.display().to_string(),
            "size": format!("{width}x{height}"),
            "renderer": self.renderer,
            "particles": self.chosen.preset.particles,
            "preset": self.chosen.preset.name,
            "preset_reason": self.chosen.reason,
            "zoom": self.chosen.preset.zoom.name(),
            "waveform": self.chosen.preset.waveform.name(),
        })
    }

    /// Updates an existing `meta.json` value without dropping keys such as
    /// `video.short` that another command may have written.
    pub fn apply_meta(&self, meta: &mut serde_json::Value, width: u32, height: u32) {
        if !meta["video"].is_object() {
            meta["video"] = serde_json::json!({});
        }
        if let (Some(target), serde_json::Value::Object(source)) =
            (meta["video"].as_object_mut(), self.meta(width, height))
        {
            for (key, value) in source {
                target.insert(key, value);
            }
        }
    }
}

/// Checks the renderer before the GPU work starts, so a missing Remotion
/// project does not waste a whole run.
pub fn preflight(cfg: &Config, chosen: &Chosen) -> Result<()> {
    if renderer(cfg)? == "ffmpeg" {
        return Ok(());
    }
    check_remotion(cfg, chosen.preset.particles)
}

pub fn render(
    cfg: &Config,
    chosen: &Chosen,
    image: &Path,
    audio: &Path,
    dir: &Path,
    log: &mut dyn FnMut(&str),
) -> Result<Rendered> {
    if renderer(cfg)? == "ffmpeg" {
        let file = media::assemble_video(cfg, chosen.preset, image, audio, dir)?;
        return Ok(Rendered {
            file,
            renderer: "ffmpeg",
            chosen: chosen.clone(),
        });
    }

    let particles = chosen.preset.particles;
    let output = dir.join("video.mp4");
    if output.is_file() {
        std::fs::copy(&output, dir.join("video-ffmpeg.mp4"))
            .context("keeping the previous video")?;
    }
    let temp = dir.join("work").join("video-remotion.mp4");
    if let Some(parent) = temp.parent() {
        std::fs::create_dir_all(parent)?;
    }
    log(&format!(
        "remotion: rendering preset={} particles={particles}, this takes about 12 minutes",
        chosen.preset.name
    ));
    if let Err(error) = render_remotion(cfg, chosen.preset, image, audio, &temp, log) {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    std::fs::rename(&temp, &output).with_context(|| {
        format!(
            "moving the Remotion video from {} to {}",
            temp.display(),
            output.display()
        )
    })?;
    Ok(Rendered {
        file: output,
        renderer: "remotion",
        chosen: chosen.clone(),
    })
}

/// Explicit Remotion render for `melodias render`, regardless of
/// `VIDEO_RENDERER`.
pub fn render_remotion(
    cfg: &Config,
    preset: Preset,
    image: &Path,
    audio: &Path,
    output: &Path,
    log: &mut dyn FnMut(&str),
) -> Result<()> {
    // Remotion runs with the project as its working directory, so a relative
    // output path would land inside the project instead of the run directory.
    let output = absolute(output)?;
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let particles = preset.particles;
    check_remotion(cfg, particles)?;
    let project = project_dir(cfg);
    let current = project.join("public").join("current");
    std::fs::create_dir_all(&current)?;
    std::fs::copy(image, current.join("thumbnail.png")).context("copying the thumbnail")?;
    std::fs::copy(audio, current.join("audio.mp3")).context("copying the audio")?;
    media::waveform_overlay(
        &current.join("audio.mp3"),
        &current.join("waveform.mp4"),
        cfg.video_width,
        cfg.video_height,
        preset.waveform,
    )
    .context("rendering the waveform overlay")?;
    let duration = media::duration_secs(audio)?;
    let props = project.join("props.json");
    std::fs::write(
        &props,
        serde_json::to_vec(&serde_json::json!({
            "durationSec": duration,
            "channel": "melodias8bit",
            "particles": particles,
            "zoomEnd": preset.zoom.remotion_end(),
        }))?,
    )?;
    log(&format!(
        "remotion: rendering {} with preset={} particles={particles}",
        output.display(),
        preset.name
    ));
    let mut cmd = Command::new("pnpm");
    cmd.current_dir(&project)
        .args([
            "exec",
            "remotion",
            "render",
            "src/index.ts",
            "MelodiasVideo",
        ])
        .arg(output)
        .arg(format!("--props={}", props.display()))
        .arg("--concurrency=4");
    media::attach_output(&mut cmd);
    let status = cmd.status().context("running the Remotion renderer")?;
    if !status.success() {
        bail!("the Remotion renderer failed");
    }
    Ok(())
}

fn check_remotion(cfg: &Config, particles: &str) -> Result<()> {
    let project = project_dir(cfg);
    if !project.join("node_modules").is_dir() {
        bail!(
            "the Remotion project is not installed: run cd {} && pnpm install",
            project.display()
        );
    }
    if !pnpm_available() {
        bail!("pnpm is not on PATH; install it or set VIDEO_RENDERER=ffmpeg");
    }
    for name in required_overlays(particles) {
        let path = project.join("public").join("overlays").join(name);
        if !path.is_file() {
            bail!("missing Remotion overlay: {}", path.display());
        }
    }
    Ok(())
}

fn renderer(cfg: &Config) -> Result<&str> {
    let value = cfg.video_renderer.trim();
    if value.eq_ignore_ascii_case("ffmpeg") {
        Ok("ffmpeg")
    } else if value.eq_ignore_ascii_case("remotion") {
        Ok("remotion")
    } else {
        bail!("VIDEO_RENDERER must be remotion or ffmpeg, got {value}");
    }
}

fn required_overlays(particles: &str) -> &'static [&'static str] {
    match particles {
        "bokeh" => &["particles-bokeh.mp4", "birds.mp4"],
        "sparks" => &["particles-sparks.mp4", "birds.mp4"],
        _ => &["particles-bokeh.mp4", "particles-sparks.mp4", "birds.mp4"],
    }
}

fn project_dir(cfg: &Config) -> PathBuf {
    if cfg.video_project.is_absolute() {
        cfg.video_project.clone()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(&cfg.video_project)
    }
}

/// Resolves a path against the working directory without requiring the file to
/// exist, so relative run directories keep working next to the Remotion project.
fn absolute(path: &Path) -> Result<PathBuf> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    Ok(std::env::current_dir()
        .context("resolving the working directory")?
        .join(path))
}

fn pnpm_available() -> bool {
    Command::new("pnpm")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
}

#[cfg(test)]
#[path = "tests/video.rs"]
mod tests;
