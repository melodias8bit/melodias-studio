//! Procedural thumbnails (no GPU, no model, no network): a deterministic
//! pixel-art landscape from the vibe, rendered lo-res and upscaled with
//! nearest neighbor for chunky pixels. The PNG encoder is hand-rolled
//! (zlib stored blocks, table CRC32), like the WAV and MIDI writers: no new
//! crates, no subprocess, so `make code-image` works with every server down.
//! Same prompt, same pixels; `--seed` re-rolls the geometry.

use std::path::PathBuf;

use anyhow::{Context, Result};

use sha2::Digest;

use crate::{config::Config, media, pipeline};

const SKETCH_USAGE: &str = "usage: melodias sketch \"<vibe>\" [--out dir] [--seed N] [--variant N]";

/// Channel thumbnail size. The scene renders at a quarter of this and
/// upscales with nearest neighbor, which is what makes the chunky pixels.
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
const LO_W: usize = 320;
const LO_H: usize = 180;
const SCALE: usize = 4;

/// How many geometry variants a run renders before picking one.
pub const VARIANTS: usize = 3;

#[derive(Debug)]
struct SketchArgs {
    vibe: Option<String>,
    out: Option<String>,
    seed: Option<u64>,
    variant: Option<usize>,
}

fn parse_sketch_args(args: &[String]) -> Result<SketchArgs> {
    let mut parsed = SketchArgs {
        vibe: None,
        out: None,
        seed: None,
        variant: None,
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                i += 1;
                parsed.out = Some(args.get(i).context(SKETCH_USAGE)?.clone());
            }
            "--seed" => {
                i += 1;
                let value = args.get(i).context(SKETCH_USAGE)?;
                parsed.seed = Some(value.parse().context("invalid --seed")?);
            }
            "--variant" => {
                i += 1;
                let value = args.get(i).context(SKETCH_USAGE)?;
                let variant: usize = value.parse().context("invalid --variant")?;
                if variant == 0 {
                    anyhow::bail!("{SKETCH_USAGE}\n--variant starts at 1");
                }
                parsed.variant = Some(variant);
            }
            other if other.starts_with("--") => {
                anyhow::bail!("{SKETCH_USAGE}\nunknown flag {other}")
            }
            other => {
                if parsed.vibe.is_some() {
                    anyhow::bail!("{SKETCH_USAGE}\ntoo many arguments: expected one vibe");
                }
                parsed.vibe = Some(other.to_string());
            }
        }
        i += 1;
    }
    Ok(parsed)
}

/// Palette and mood of one scene, picked from vibe keywords. Colors are flat
/// on purpose: few unique colors survive the channel post-quantize untouched.
struct Palette {
    name: &'static str,
    sky_top: [u8; 3],
    sky_bottom: [u8; 3],
    sun: [u8; 3],
    halo: [u8; 3],
    far: [u8; 3],
    near: [u8; 3],
    ground_top: [u8; 3],
    ground_bottom: [u8; 3],
    water: bool,
    stars: bool,
}

fn palette_for(vibe: &str) -> Palette {
    let haystack = vibe.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| haystack.contains(word));
    if has(&[
        "night", "midnight", "dark", "space", "cosmos", "void", "grave",
    ]) {
        Palette {
            name: "night",
            sky_top: [8, 12, 40],
            sky_bottom: [30, 50, 100],
            sun: [235, 240, 250],
            halo: [120, 140, 200],
            far: [25, 35, 80],
            near: [15, 25, 60],
            ground_top: [12, 20, 45],
            ground_bottom: [8, 12, 30],
            water: false,
            stars: true,
        }
    } else if has(&["sunset", "dusk", "dawn", "twilight", "evening"]) {
        Palette {
            name: "sunset",
            sky_top: [40, 30, 90],
            sky_bottom: [250, 140, 80],
            sun: [255, 200, 120],
            halo: [250, 160, 110],
            far: [90, 60, 120],
            near: [60, 40, 90],
            ground_top: [50, 40, 70],
            ground_bottom: [30, 25, 50],
            water: false,
            stars: false,
        }
    } else if has(&[
        "volcano", "lava", "magma", "inferno", "boss", "battle", "war",
    ]) {
        Palette {
            name: "ember",
            sky_top: [30, 10, 15],
            sky_bottom: [140, 50, 30],
            sun: [255, 90, 40],
            halo: [200, 60, 40],
            far: [70, 25, 25],
            near: [45, 15, 18],
            ground_top: [35, 15, 15],
            ground_bottom: [20, 8, 10],
            water: false,
            stars: false,
        }
    } else if has(&["snow", "ice", "winter", "frozen", "arctic", "glacier"]) {
        Palette {
            name: "snow",
            sky_top: [120, 170, 220],
            sky_bottom: [225, 240, 248],
            sun: [250, 250, 245],
            halo: [235, 242, 250],
            far: [150, 180, 215],
            near: [110, 140, 180],
            ground_top: [200, 220, 235],
            ground_bottom: [170, 195, 220],
            water: false,
            stars: false,
        }
    } else if has(&["desert", "sand", "dune", "canyon"]) {
        Palette {
            name: "desert",
            sky_top: [90, 170, 220],
            sky_bottom: [245, 220, 170],
            sun: [255, 240, 180],
            halo: [250, 225, 180],
            far: [200, 150, 110],
            near: [170, 120, 85],
            ground_top: [225, 185, 130],
            ground_bottom: [190, 150, 105],
            water: false,
            stars: false,
        }
    } else if has(&["forest", "jungle", "garden", "village", "swamp", "moss"]) {
        Palette {
            name: "forest",
            sky_top: [70, 150, 190],
            sky_bottom: [200, 240, 220],
            sun: [250, 240, 170],
            halo: [240, 235, 190],
            far: [60, 120, 100],
            near: [40, 90, 75],
            ground_top: [50, 110, 70],
            ground_bottom: [30, 70, 50],
            water: false,
            stars: false,
        }
    } else if has(&[
        "ocean",
        "sea",
        "beach",
        "island",
        "lake",
        "river",
        "water",
        "underwater",
    ]) {
        Palette {
            name: "ocean",
            sky_top: [58, 110, 200],
            sky_bottom: [190, 225, 240],
            sun: [250, 230, 140],
            halo: [240, 225, 170],
            far: [90, 130, 170],
            near: [60, 100, 140],
            ground_top: [60, 140, 190],
            ground_bottom: [20, 60, 120],
            water: true,
            stars: false,
        }
    } else {
        Palette {
            name: "day",
            sky_top: [58, 110, 200],
            sky_bottom: [190, 225, 240],
            sun: [250, 230, 140],
            halo: [240, 225, 170],
            far: [90, 130, 170],
            near: [60, 100, 140],
            ground_top: [70, 140, 80],
            ground_bottom: [40, 90, 55],
            water: false,
            stars: false,
        }
    }
}

/// Deterministic 64-bit mixer (splitmix64 finalizer) for geometry and stars.
/// Same inputs, same outputs; no tables, no RNG crate.
fn hash2(x: u64, y: u64, seed: u64) -> u64 {
    let mut h = seed
        .wrapping_add(x.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add(y.wrapping_mul(0xBF58_476D_1CE4_E5B9));
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    h
}

fn hash01(x: usize, y: usize, seed: u64) -> f64 {
    (hash2(x as u64, y as u64, seed) % 1000) as f64 / 1000.0
}

fn blend(from: [u8; 3], to: [u8; 3], t: f64) -> [u8; 3] {
    let mix = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * t).round() as u8;
    [
        mix(from[0], to[0]),
        mix(from[1], to[1]),
        mix(from[2], to[2]),
    ]
}

/// Ordered Bayer 4x4 dither between adjacent gradient bands: smooths the
/// retro banding without adding colors, since only existing band colors ever
/// paint. Same inputs, same pixels.
const BAYER: [[f64; 4]; 4] = [
    [0.0, 8.0, 2.0, 10.0],
    [12.0, 4.0, 14.0, 6.0],
    [3.0, 11.0, 1.0, 9.0],
    [15.0, 7.0, 13.0, 5.0],
];

fn dither_band(t: f64, bands: u32, x: usize, y: usize) -> f64 {
    let scaled = (t * bands as f64).clamp(0.0, bands as f64 - 0.001);
    let lo = scaled.floor();
    let frac = scaled - lo;
    let threshold = (BAYER[y % 4][x % 4] + 0.5) / 16.0;
    let band = if frac >= threshold { lo + 1.0 } else { lo };
    (band / (bands as f64 - 1.0)).min(1.0)
}

fn shade(color: [u8; 3], num: u16, den: u16) -> [u8; 3] {
    let dim = |channel: u8| (u16::from(channel) * num / den) as u8;
    [dim(color[0]), dim(color[1]), dim(color[2])]
}

/// Clamped pixel write for shapes that may clip the frame.
fn put(px: &mut [u8], x: isize, y: isize, color: [u8; 3]) {
    if x < 0 || y < 0 || x >= LO_W as isize || y >= LO_H as isize {
        return;
    }
    let i = (y as usize * LO_W + x as usize) * 3;
    px[i..i + 3].copy_from_slice(&color);
}

fn fill_rect(px: &mut [u8], x0: isize, y0: isize, x1: isize, y1: isize, color: [u8; 3]) {
    for y in y0.max(0)..y1.min(LO_H as isize) {
        for x in x0.max(0)..x1.min(LO_W as isize) {
            let i = (y as usize * LO_W + x as usize) * 3;
            px[i..i + 3].copy_from_slice(&color);
        }
    }
}

/// Scene composition. The palette picks the colors, the seed picks one of
/// the layouts the palette allows, so the same vibe family never repeats
/// one postcard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Layout {
    Peaks,
    Dunes,
    Pines,
    Lake,
    NightDome,
    Keep,
    Falls,
    Village,
    Eruption,
    Isles,
    Canyon,
}

impl Layout {
    fn name(self) -> &'static str {
        match self {
            Layout::Peaks => "peaks",
            Layout::Dunes => "dunes",
            Layout::Pines => "pines",
            Layout::Lake => "lake",
            Layout::NightDome => "night-dome",
            Layout::Keep => "keep",
            Layout::Falls => "falls",
            Layout::Village => "village",
            Layout::Eruption => "eruption",
            Layout::Isles => "isles",
            Layout::Canyon => "canyon",
        }
    }
}

fn layout_for(palette: &Palette, seed: u64, variant: usize) -> Layout {
    let options: &[Layout] = match palette.name {
        "ocean" => &[Layout::Lake, Layout::Peaks, Layout::Isles, Layout::Falls],
        "night" => &[
            Layout::NightDome,
            Layout::Peaks,
            Layout::Pines,
            Layout::Keep,
        ],
        "ember" => &[
            Layout::Keep,
            Layout::Peaks,
            Layout::Dunes,
            Layout::Eruption,
            Layout::Canyon,
        ],
        "desert" => &[
            Layout::Dunes,
            Layout::Peaks,
            Layout::Keep,
            Layout::Village,
            Layout::Canyon,
        ],
        "snow" => &[Layout::Peaks, Layout::Dunes, Layout::Pines],
        "forest" => &[
            Layout::Pines,
            Layout::Peaks,
            Layout::Keep,
            Layout::Village,
            Layout::Falls,
        ],
        "sunset" => &[
            Layout::Peaks,
            Layout::Dunes,
            Layout::Pines,
            Layout::Keep,
            Layout::Village,
            Layout::Falls,
            Layout::Isles,
        ],
        _ => &[
            Layout::Peaks,
            Layout::Dunes,
            Layout::Pines,
            Layout::Keep,
            Layout::Village,
            Layout::Falls,
            Layout::Isles,
        ],
    };
    // Rotation over the variant index from the family seed: one family
    // always spreads its allowed layouts instead of rolling one three times.
    // With 2 options the family alternates; with 3+ every variant differs.
    let base = (hash2(101, 202, seed) % options.len() as u64) as usize;
    options[(base + variant) % options.len()]
}

/// Banded sky gradient. Flat bands read as retro dither and keep the palette tiny.
fn paint_sky(px: &mut [u8], palette: &Palette, horizon: usize) {
    let at = |x: usize, y: usize| (y * LO_W + x) * 3;
    for y in 0..horizon {
        for x in 0..LO_W {
            let band = dither_band(y as f64 / horizon.max(1) as f64, 24, x, y);
            let color = blend(palette.sky_top, palette.sky_bottom, band);
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&color);
        }
    }
}

fn paint_stars(px: &mut [u8], seed: u64, horizon: usize, count: u64) {
    let at = |x: usize, y: usize| (y * LO_W + x) * 3;
    for i in 0..count {
        let x = (hash2(i, 1, seed) % LO_W as u64) as usize;
        let y = (hash2(i, 2, seed) % horizon.saturating_sub(20).max(1) as u64) as usize;
        let star = if hash01(i as usize, 3, seed) > 0.8 {
            [255, 255, 255]
        } else {
            [200, 220, 255]
        };
        px[at(x, y)..at(x, y) + 3].copy_from_slice(&star);
    }
}

/// Sun or moon disc with halo, clipped to the sky.
fn paint_sun(px: &mut [u8], palette: &Palette, seed: u64, horizon: usize, radius_bonus: u64) {
    let at = |x: usize, y: usize| (y * LO_W + x) * 3;
    let (sun_x, sun_y, sun_r) = sun_geometry(seed);
    let sun_r = sun_r + radius_bonus as usize;
    for y in 0..horizon {
        for x in 0..LO_W {
            let dist = (x as f64 - sun_x as f64).hypot(y as f64 - sun_y as f64);
            if dist <= sun_r as f64 {
                px[at(x, y)..at(x, y) + 3].copy_from_slice(&palette.sun);
            } else if dist <= sun_r as f64 + 2.0 {
                px[at(x, y)..at(x, y) + 3].copy_from_slice(&palette.halo);
            }
        }
    }
}

/// Flat cloud cluster: light ellipse with a shaded belly.
fn paint_cloud(px: &mut [u8], cx: isize, cy: isize, rx: isize, light: [u8; 3], shade: [u8; 3]) {
    let ry = (rx / 3).max(2);
    for dy in -ry..=ry {
        let dx = (rx as f64 * (1.0 - (dy as f64 / ry as f64).powi(2)).sqrt().max(0.0)) as isize;
        let color = if dy >= ry - 1 { shade } else { light };
        for x in cx - dx..=cx + dx {
            put(px, x, cy + dy, color);
        }
    }
}

fn paint_clouds(px: &mut [u8], palette: &Palette, seed: u64, horizon: usize, count: u64) {
    let light = blend(palette.sky_bottom, [255, 250, 240], 0.55);
    let shade = blend(light, palette.far, 0.35);
    for i in 0..count {
        let cx = (hash2(31, i, seed) % LO_W as u64) as isize;
        let cy = (12 + hash2(32, i, seed) % (horizon.saturating_sub(40).max(1)) as u64) as isize;
        let rx = 14 + (hash2(33, i, seed) % 18) as isize;
        paint_cloud(px, cx - rx / 2, cy + 2, rx * 2 / 3, light, shade);
        paint_cloud(px, cx + rx / 2, cy + 3, rx / 2, light, shade);
        paint_cloud(px, cx, cy, rx, light, shade);
    }
}

/// Five-pixel gull arch.
fn paint_bird(px: &mut [u8], x: usize, y: usize, color: [u8; 3]) {
    let x = x as isize;
    let y = y as isize;
    put(px, x - 2, y, color);
    put(px, x - 1, y - 1, color);
    put(px, x, y, color);
    put(px, x + 1, y - 1, color);
    put(px, x + 2, y, color);
}

fn paint_birds(px: &mut [u8], palette: &Palette, seed: u64, horizon: usize, count: u64) {
    let color = shade(palette.near, 2, 3);
    for i in 0..count {
        let x = (hash2(41, i, seed) % LO_W as u64) as usize;
        let y = (15 + hash2(42, i, seed) % (horizon.saturating_sub(30).max(1)) as u64) as usize;
        paint_bird(px, x, y, color);
    }
}

/// Pine silhouette: 3-wide trunk plus a filled triangle canopy.
fn paint_pine(px: &mut [u8], x: usize, base: usize, height: usize, canopy: [u8; 3]) {
    let trunk = shade(canopy, 1, 2);
    fill_rect(
        px,
        x as isize - 1,
        base.saturating_sub(4) as isize,
        x as isize + 2,
        base as isize,
        trunk,
    );
    let top = base.saturating_sub(height);
    for y in top..base.saturating_sub(3) {
        let half = ((y - top) * 3 / height.max(1)).min(7);
        for dx in 0..=half {
            put(px, x as isize - dx as isize, y as isize, canopy);
            put(px, x as isize + dx as isize, y as isize, canopy);
        }
    }
}

/// Blocky hilltop keep: side towers, central keep, battlements, gate, lit
/// windows and a pennant. All rectangles, all on the pixel grid.
fn paint_tower(px: &mut [u8], x0: isize, x1: isize, top: isize, base: isize, dark: [u8; 3]) {
    fill_rect(px, x0, top, x1, base, dark);
    let mut merlon = x0;
    while merlon < x1 {
        fill_rect(px, merlon, top - 4, (merlon + 4).min(x1), top, dark);
        merlon += 6;
    }
}

fn paint_keep(px: &mut [u8], palette: &Palette, cx: usize, base: usize) {
    let dark = shade(palette.near, 1, 2);
    let darker = shade(palette.near, 1, 3);
    let lit = palette.stars || palette.name == "ember";
    let window = if lit { palette.sun } else { darker };
    let cx = cx as isize;
    let base = base as isize;
    fill_rect(px, cx - 26, base - 20, cx + 26, base, dark);
    paint_tower(px, cx - 42, cx - 28, base - 34, base, dark);
    paint_tower(px, cx + 28, cx + 42, base - 34, base, dark);
    fill_rect(px, cx - 20, base - 46, cx + 20, base - 20, dark);
    let mut merlon = cx - 20;
    while merlon < cx + 20 {
        fill_rect(
            px,
            merlon,
            base - 50,
            (merlon + 4).min(cx + 20),
            base - 46,
            dark,
        );
        merlon += 6;
    }
    fill_rect(px, cx - 6, base - 14, cx + 6, base, darker);
    fill_rect(px, cx - 8, base - 40, cx - 4, base - 32, window);
    fill_rect(px, cx + 4, base - 40, cx + 8, base - 32, window);
    fill_rect(px, cx - 36, base - 28, cx - 33, base - 22, window);
    fill_rect(px, cx + 33, base - 28, cx + 36, base - 22, window);
    fill_rect(px, cx - 1, base - 60, cx + 1, base - 50, dark);
    for row in 0..4 {
        fill_rect(
            px,
            cx + 1,
            base - 60 + row,
            cx + 7 - row * 2,
            base - 59 + row,
            palette.sun,
        );
    }
}

/// Ridge top for column `x`: two sine octaves plus hash jitter, so far and
/// near layers never repeat exactly. Deterministic per seed.
fn ridge_top(x: usize, seed: u64, horizon: f64, height: f64, phase: f64) -> f64 {
    let wave = (2.0 * std::f64::consts::PI * (x as f64 / LO_W as f64) + phase).sin();
    let wave2 = (2.0 * std::f64::consts::PI * (x as f64 / 47.0) + phase * 1.7).sin();
    let jitter = (hash01(x, 7, seed) - 0.5) * height * 0.45;
    horizon - height * (0.55 + 0.28 * wave + 0.17 * wave2) - jitter
}

/// Weather over a finished scene: diagonal rain, falling snow or rising
/// embers, all from the seed. Clear palettes stay untouched.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Weather {
    Clear,
    Rain,
    Snow,
    Embers,
}

fn weather_for(palette: &Palette, seed: u64, layout: Layout) -> Weather {
    if layout == Layout::Eruption {
        return Weather::Embers;
    }
    if layout == Layout::NightDome {
        return Weather::Clear;
    }
    let roll = hash01(77, 7, seed);
    match palette.name {
        "snow" => {
            if roll > 0.3 {
                Weather::Snow
            } else {
                Weather::Clear
            }
        }
        "ember" => {
            if roll > 0.3 {
                Weather::Embers
            } else {
                Weather::Clear
            }
        }
        "ocean" | "night" => {
            if roll > 0.6 {
                Weather::Rain
            } else {
                Weather::Clear
            }
        }
        _ => Weather::Clear,
    }
}

fn paint_weather(px: &mut [u8], palette: &Palette, seed: u64, weather: Weather) {
    match weather {
        Weather::Clear => {}
        Weather::Rain => {
            let drop = blend(palette.sky_bottom, [240, 244, 250], 0.6);
            for i in 0..130u64 {
                let x = (hash2(91, i, seed) % LO_W as u64) as isize;
                let y = (15 + hash2(92, i, seed) % 115) as isize;
                put(px, x, y, drop);
                put(px, x - 1, y + 1, drop);
                put(px, x - 2, y + 2, drop);
            }
        }
        Weather::Snow => {
            for i in 0..110u64 {
                let x = (hash2(93, i, seed) % LO_W as u64) as isize;
                let y = (hash2(94, i, seed) % LO_H as u64) as isize;
                put(px, x, y, [255, 255, 255]);
            }
        }
        Weather::Embers => {
            for i in 0..70u64 {
                let x = (hash2(95, i, seed) % LO_W as u64) as isize;
                let y = (90 + hash2(96, i, seed) % 90) as isize;
                put(px, x, y, palette.sun);
            }
        }
    }
}

/// Renders one 320x180 scene: the palette picks the colors, `layout` picks
/// one of the compositions, all geometry from `seed`. Weather falls last.
fn render_scene(palette: &Palette, seed: u64, layout: Layout) -> Vec<u8> {
    let mut px = vec![0u8; LO_W * LO_H * 3];
    match layout {
        Layout::Peaks => draw_peaks(&mut px, palette, seed),
        Layout::Dunes => draw_dunes(&mut px, palette, seed),
        Layout::Pines => draw_pines(&mut px, palette, seed),
        Layout::Lake => draw_lake(&mut px, palette, seed),
        Layout::NightDome => draw_night_dome(&mut px, palette, seed),
        Layout::Keep => draw_keep(&mut px, palette, seed),
        Layout::Falls => draw_falls(&mut px, palette, seed),
        Layout::Village => draw_village(&mut px, palette, seed),
        Layout::Eruption => draw_eruption(&mut px, palette, seed),
        Layout::Isles => draw_isles(&mut px, palette, seed),
        Layout::Canyon => draw_canyon(&mut px, palette, seed),
    }
    paint_weather(&mut px, palette, seed, weather_for(palette, seed, layout));
    px
}

fn draw_peaks(px: &mut [u8], palette: &Palette, seed: u64) {
    let at = |x: usize, y: usize| (y * LO_W + x) * 3;
    let horizon = 100 + (hash2(3, 11, seed) % 30) as usize;
    paint_sky(px, palette, horizon);
    if palette.stars {
        paint_stars(px, seed, horizon, 140);
    }
    paint_sun(px, palette, seed, horizon, 0);
    // Ridges occlude the sun: far layer first, near layer over it.
    let phase_far = hash01(11, 13, seed) * std::f64::consts::TAU;
    let phase_near = hash01(17, 19, seed) * std::f64::consts::TAU;
    for x in 0..LO_W {
        let far_top = ridge_top(x, seed, horizon as f64, 62.0, phase_far).max(8.0) as usize;
        let near_top = ridge_top(x, seed.wrapping_add(99), horizon as f64, 34.0, phase_near)
            .max(far_top as f64 + 4.0) as usize;
        for y in far_top.min(horizon)..horizon {
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&palette.far);
        }
        for y in near_top.min(horizon)..horizon {
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&palette.near);
        }
    }
    paint_ground(px, palette, seed, horizon, false);
}

/// Smooth dune seas under a big sun: three low sine bands, no jitter.
fn draw_dunes(px: &mut [u8], palette: &Palette, seed: u64) {
    let at = |x: usize, y: usize| (y * LO_W + x) * 3;
    let horizon = 110 + (hash2(3, 11, seed) % 20) as usize;
    paint_sky(px, palette, horizon);
    paint_sun(px, palette, seed, horizon, 8);
    if !palette.stars {
        paint_clouds(px, palette, seed, horizon, 3);
    }
    let dune = |x: usize, height: f64, phase: f64| {
        let wave = (2.0 * std::f64::consts::PI * (x as f64 / LO_W as f64) + phase).sin();
        let wave2 = (2.0 * std::f64::consts::PI * (x as f64 / 97.0) + phase * 1.7).sin();
        (horizon as f64 - height * (0.6 + 0.25 * wave + 0.15 * wave2)).max(8.0) as usize
    };
    let d1 = blend(palette.far, palette.ground_top, 0.3);
    let d2 = blend(palette.far, palette.ground_top, 0.6);
    let base_phase = hash01(61, 62, seed) * std::f64::consts::TAU;
    for x in 0..LO_W {
        let y1 = dune(x, 14.0, base_phase).min(horizon);
        let y2 = dune(x, 26.0, base_phase + 2.1).min(horizon);
        let y3 = dune(x, 40.0, base_phase + 4.2).min(horizon);
        for y in y1..y2.min(horizon) {
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&d1);
        }
        for y in y2..y3.min(horizon) {
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&d2);
        }
    }
    paint_ground(px, palette, seed, horizon, false);
}

/// Pine forest: low ridge, two rows of triangle silhouettes receding.
fn draw_pines(px: &mut [u8], palette: &Palette, seed: u64) {
    let horizon = 95 + (hash2(3, 11, seed) % 25) as usize;
    paint_sky(px, palette, horizon);
    paint_sun(px, palette, seed, horizon, 0);
    paint_far_ridge(px, palette, seed, horizon, 30.0);
    paint_ground(px, palette, seed, horizon, false);
    let back = blend(palette.near, palette.far, 0.4);
    let front = shade(palette.near, 2, 3);
    for (row, base_off, spacing, h_lo, h_hi, color) in [
        (0u64, 12usize, 18usize, 10usize, 17usize, back),
        (1u64, 30usize, 26usize, 18usize, 29usize, front),
    ] {
        let mut x = (hash2(71, row, seed) % spacing as u64) as usize;
        while x < LO_W {
            let height = h_lo + (hash2(x as u64, row, seed) % (h_hi - h_lo) as u64) as usize;
            paint_pine(px, x, horizon + base_off, height, color);
            x += spacing;
        }
    }
}

/// Open water: high horizon, small far shore, wide reflection.
fn draw_lake(px: &mut [u8], palette: &Palette, seed: u64) {
    let horizon = 60 + (hash2(3, 11, seed) % 20) as usize;
    paint_sky(px, palette, horizon);
    paint_sun(px, palette, seed, horizon, 2);
    paint_clouds(px, palette, seed, horizon, 2);
    paint_far_ridge(px, palette, seed, horizon, 30.0);
    paint_ground(px, palette, seed, horizon, true);
    paint_birds(px, palette, seed, horizon, 4);
}

/// Night dome: low horizon, big moon, dense stars, one streak, dark strip
/// with a few black pines.
fn draw_night_dome(px: &mut [u8], palette: &Palette, seed: u64) {
    let horizon = 135 + (hash2(3, 11, seed) % 15) as usize;
    paint_sky(px, palette, horizon);
    paint_stars(px, seed, horizon, 250);
    let sx = 60 + (hash2(81, 82, seed) % 200) as isize;
    let sy = 15 + (hash2(83, 84, seed) % 40) as isize;
    for i in 0..8 {
        put(px, sx + i * 3, sy + i * 2, [255, 255, 255]);
    }
    paint_sun(px, palette, seed, horizon, 8);
    paint_ground(px, palette, seed, horizon, false);
    let black = shade(palette.near, 1, 3);
    for i in 0..5 {
        let x = (hash2(91, i, seed) % LO_W as u64) as usize;
        let height = 20 + (hash2(92, i, seed) % 11) as usize;
        paint_pine(px, x, horizon + 10, height, black);
    }
}

/// Hilltop keep: distant ridge, gaussian hill, blocky castle with lit
/// windows and a pennant.
fn draw_keep(px: &mut [u8], palette: &Palette, seed: u64) {
    let horizon = 105 + (hash2(3, 11, seed) % 20) as usize;
    paint_sky(px, palette, horizon);
    if palette.stars {
        paint_stars(px, seed, horizon, 140);
    }
    paint_sun(px, palette, seed, horizon, 0);
    if !palette.stars {
        paint_clouds(px, palette, seed, horizon, 2);
    }
    paint_far_ridge(px, palette, seed, horizon, 28.0);
    paint_ground(px, palette, seed, horizon, false);
    let cx = 90 + (hash2(51, 61, seed) % 140) as usize;
    let at = |x: usize, y: usize| (y * LO_W + x) * 3;
    for x in 0..LO_W {
        let bump = 26.0 * (-((x as f64 - cx as f64).powi(2)) / (2.0 * 55.0 * 55.0)).exp();
        let top = (horizon as f64 - bump).max(8.0) as usize;
        for y in top..horizon {
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&palette.near);
        }
    }
    let base = horizon.saturating_sub(24);
    paint_keep(px, palette, cx, base);
    if !palette.stars {
        paint_birds(px, palette, seed, horizon, 3);
    }
}

/// Waterfall off a banded cliff: rock column with strata, falling sheet with
/// streaks, foam ellipse and its own river pool below.
fn draw_falls(px: &mut [u8], palette: &Palette, seed: u64) {
    let at = |x: usize, y: usize| (y * LO_W + x) * 3;
    let horizon = 105 + (hash2(3, 11, seed) % 15) as usize;
    paint_sky(px, palette, horizon);
    paint_sun(px, palette, seed, horizon, 0);
    paint_clouds(px, palette, seed, horizon, 2);
    let cliff = blend(palette.near, palette.far, 0.4);
    let strata = shade(cliff, 1, 2);
    let x0 = 90 + (hash2(51, 52, seed) % 80) as usize;
    let x1 = x0 + 44;
    for y in 20..horizon {
        for x in x0..x1 {
            let color = if y % 8 == 0 { strata } else { cliff };
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&color);
        }
    }
    let light = blend(palette.sky_bottom, [255, 255, 255], 0.7);
    for y in 20..horizon {
        for x in x0 + 14..x0 + 30 {
            let color = if hash2(x as u64, y as u64, seed).is_multiple_of(3) {
                [255, 255, 255]
            } else {
                light
            };
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&color);
        }
    }
    paint_ground(px, palette, seed, horizon, false);
    let foam = blend(palette.sky_bottom, [255, 255, 255], 0.5);
    for dy in 0..7isize {
        let dx = (20.0 * (1.0 - (dy as f64 / 7.0).powi(2)).sqrt()) as isize;
        for x in x0 as isize + 22 - dx..=x0 as isize + 22 + dx {
            put(px, x, horizon as isize + dy, foam);
        }
    }
    let river = blend(palette.sky_bottom, palette.ground_bottom, 0.4);
    for y in horizon..LO_H {
        for x in x0 + 10..x0 + 34 {
            let mut pixel = river;
            if hash01(x, y, seed) > 0.7 {
                pixel = blend(pixel, [255, 255, 255], 0.4);
            }
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&pixel);
        }
    }
}

/// Hamlet on the flats: four huts with lit windows, smoking chimneys.
fn draw_village(px: &mut [u8], palette: &Palette, seed: u64) {
    let horizon = 110 + (hash2(3, 11, seed) % 15) as usize;
    paint_sky(px, palette, horizon);
    paint_sun(px, palette, seed, horizon, 0);
    paint_clouds(px, palette, seed, horizon, 2);
    paint_far_ridge(px, palette, seed, horizon, 22.0);
    paint_ground(px, palette, seed, horizon, false);
    let hut = blend(palette.ground_top, [130, 85, 50], 0.5);
    let roof = shade(hut, 2, 3);
    let door = shade(palette.near, 1, 3);
    let smoke = blend(palette.sky_bottom, [210, 210, 210], 0.5);
    for i in 0..4u64 {
        let hx = 30 + i as usize * 65 + (hash2(61, i, seed) % 20) as usize;
        let base = horizon + 26 + (hash2(62, i, seed) % 12) as usize;
        fill_rect(
            px,
            hx as isize,
            (base - 16) as isize,
            hx as isize + 26,
            base as isize,
            hut,
        );
        let cx = hx as isize + 13;
        for row in 0..9isize {
            let half = row * 14 / 9;
            fill_rect(
                px,
                cx - half,
                base as isize - 25 + row,
                cx + half + 1,
                base as isize - 24 + row,
                roof,
            );
        }
        fill_rect(px, cx - 2, base as isize - 8, cx + 2, base as isize, door);
        fill_rect(
            px,
            cx - 9,
            base as isize - 12,
            cx - 6,
            base as isize - 9,
            palette.sun,
        );
        fill_rect(
            px,
            cx - 1,
            base as isize - 30,
            cx + 2,
            base as isize - 24,
            hut,
        );
        for puff in 0..5isize {
            let drift = (hash2(63, i * 5 + puff as u64, seed) % 3) as isize - 1;
            put(
                px,
                cx + drift * puff / 2,
                base as isize - 32 - puff * 4,
                smoke,
            );
            put(
                px,
                cx + drift * puff / 2 + 1,
                base as isize - 32 - puff * 4,
                smoke,
            );
        }
    }
    if !palette.stars {
        paint_birds(px, palette, seed, horizon, 2);
    }
}

/// Volcano cone with a glowing crater, lava river and forced embers.
fn draw_eruption(px: &mut [u8], palette: &Palette, seed: u64) {
    let at = |x: usize, y: usize| (y * LO_W + x) * 3;
    let horizon = 120 + (hash2(3, 11, seed) % 10) as usize;
    paint_sky(px, palette, horizon);
    paint_sun(px, palette, seed, horizon, 4);
    paint_ground(px, palette, seed, horizon, false);
    let cx = 90 + (hash2(51, 61, seed) % 140) as usize;
    let cone = shade(palette.far, 2, 3);
    let top = horizon.saturating_sub(70);
    for y in top..horizon {
        let half = ((y - top) * 75 / 70).min(75);
        for x in cx.saturating_sub(half)..(cx + half).min(LO_W) {
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&cone);
        }
    }
    for x in cx.saturating_sub(10)..(cx + 10).min(LO_W) {
        for y in top..top + 8 {
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&palette.sun);
        }
    }
    let core = blend(palette.sun, [255, 220, 150], 0.5);
    let mut x = cx as isize;
    let mut y = top as isize + 8;
    while y < horizon as isize {
        for dx in -2..=2 {
            let color = if dx == 0 { core } else { palette.sun };
            put(px, x + dx, y, color);
        }
        x += ((hash2(x as u64, y as u64, seed) % 3) as isize) - 1;
        y += 2;
    }
    for i in 0..25u64 {
        let gx = cx as isize - 14 + (hash2(71, i, seed) % 29) as isize;
        let gy = top as isize - 2 - (hash2(72, i, seed) % 8) as isize;
        put(px, gx, gy, palette.halo);
    }
}

/// Floating islands over a cloud sea, one with a falling cataract.
fn draw_isles(px: &mut [u8], palette: &Palette, seed: u64) {
    let horizon = 140 + (hash2(3, 11, seed) % 15) as usize;
    paint_sky(px, palette, horizon);
    paint_sun(px, palette, seed, horizon, 2);
    paint_clouds(px, palette, seed, horizon, 3);
    paint_birds(px, palette, seed, horizon, 3);
    let sea = blend(palette.sky_bottom, [245, 248, 252], 0.45);
    let at = |x: usize, y: usize| (y * LO_W + x) * 3;
    for y in horizon..LO_H {
        let t = (y - horizon) as f64 / (LO_H - horizon).max(1) as f64;
        let band = (t * 8.0).floor().min(7.0) / 7.0;
        let color = blend(sea, palette.sky_bottom, band * 0.5);
        for x in 0..LO_W {
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&color);
        }
    }
    paint_clouds(px, palette, seed.wrapping_add(9), LO_H, 4);
    let rock = blend(palette.near, palette.ground_bottom, 0.5);
    for (slot, wide) in [(0u64, 64usize), (1u64, 44usize)] {
        let cx = 60 + slot as usize * 130 + (hash2(81, slot, seed) % 40) as usize;
        let top = 45 + (hash2(82, slot, seed) % 30) as usize;
        for dy in 0..8 {
            let dx = wide / 2;
            fill_rect(
                px,
                cx as isize - dx as isize,
                (top + dy) as isize,
                cx as isize + dx as isize + 1,
                (top + dy + 1) as isize,
                palette.ground_top,
            );
        }
        for dy in 8..30usize {
            let half = (wide / 2).saturating_sub(dy / 2);
            fill_rect(
                px,
                cx as isize - half as isize,
                (top + dy) as isize,
                cx as isize + half as isize + 1,
                (top + dy + 1) as isize,
                rock,
            );
        }
        if slot == 0 {
            for y in top + 30..top + 62 {
                for x in cx.saturating_sub(3)..(cx + 3).min(LO_W) {
                    if !hash2(x as u64, y as u64, seed).is_multiple_of(4) {
                        px[at(x, y)..at(x, y) + 3].copy_from_slice(&palette.halo);
                    }
                }
            }
        }
    }
}

/// Desert canyon: banded strata walls, bright stream on the valley floor.
fn draw_canyon(px: &mut [u8], palette: &Palette, seed: u64) {
    let at = |x: usize, y: usize| (y * LO_W + x) * 3;
    let horizon = 115 + (hash2(3, 11, seed) % 10) as usize;
    paint_sky(px, palette, horizon);
    paint_sun(px, palette, seed, horizon, 4);
    if !palette.stars {
        paint_birds(px, palette, seed, horizon, 2);
    }
    paint_ground(px, palette, seed, horizon, false);
    let strata_a = blend(palette.near, palette.far, 0.3);
    let strata_b = shade(strata_a, 4, 5);
    let left = 70 + (hash2(41, 42, seed) % 30) as usize;
    let right = LO_W - 60 - (hash2(43, 44, seed) % 30) as usize;
    for y in 30..LO_H {
        let color = if (y / 9) % 2 == 0 { strata_a } else { strata_b };
        for x in 0..left.min(LO_W) {
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&color);
        }
        for x in right..LO_W {
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&color);
        }
    }
    let cx = (left + right) / 2;
    for y in horizon..LO_H {
        for x in cx.saturating_sub(1)..(cx + 2).min(LO_W) {
            if !hash2(x as u64, y as u64, seed).is_multiple_of(3) {
                px[at(x, y)..at(x, y) + 3].copy_from_slice(&palette.sun);
            }
        }
    }
}

fn paint_far_ridge(px: &mut [u8], palette: &Palette, seed: u64, horizon: usize, height: f64) {
    let at = |x: usize, y: usize| (y * LO_W + x) * 3;
    let phase = hash01(11, 13, seed) * std::f64::consts::TAU;
    for x in 0..LO_W {
        let top = ridge_top(x, seed, horizon as f64, height, phase).max(4.0) as usize;
        for y in top.min(horizon)..horizon {
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&palette.far);
        }
    }
}

/// Ground or water below the horizon. Strong mode widens the sun reflection
/// and densifies the shimmer for open water.
fn paint_ground(px: &mut [u8], palette: &Palette, seed: u64, horizon: usize, strong: bool) {
    let at = |x: usize, y: usize| (y * LO_W + x) * 3;
    let (sun_x, _, _) = sun_geometry(seed);
    let (width, threshold, every) = if strong { (5, 0.25, 3) } else { (3, 0.35, 4) };
    // Low mist hugging the horizon line, broken into chunky pairs. Skipped
    // for star palettes so the night sky stays clean.
    if !palette.stars {
        let mist = blend(palette.sky_bottom, [255, 255, 255], 0.35);
        for y in horizon.saturating_sub(3)..horizon {
            for x in (0..LO_W).step_by(2) {
                if hash01(x / 2, y, seed.wrapping_add(21)) > 0.45 {
                    let i = (y * LO_W + x) * 3;
                    px[i..i + 3].copy_from_slice(&mist);
                    let j = (y * LO_W + x + 1) * 3;
                    px[j..j + 3].copy_from_slice(&mist);
                }
            }
        }
    }
    for y in horizon..LO_H {
        let t = (y - horizon) as f64 / (LO_H - horizon).max(1) as f64;
        for x in 0..LO_W {
            let band = dither_band(t, 12, x, y);
            let color = blend(palette.ground_top, palette.ground_bottom, band);
            let mut pixel = color;
            if palette.water {
                // Sun reflection column with hash flicker, plus shimmer rows.
                if x + width >= sun_x && x <= sun_x + width && hash01(x, y, seed) > threshold {
                    pixel = blend(pixel, palette.sun, 0.55);
                } else if y % every == 0 && hash01(x / 4, y, seed) > 0.6 {
                    pixel = blend(pixel, palette.sky_bottom, 0.35);
                }
            } else if hash01(x, y, seed.wrapping_add(7)) > 0.96 {
                let dim = |channel: u8| (u16::from(channel) * 4 / 5) as u8;
                pixel = [dim(pixel[0]), dim(pixel[1]), dim(pixel[2])];
            }
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&pixel);
        }
    }
}

fn sun_geometry(seed: u64) -> (usize, usize, usize) {
    let sun_x = 40 + (hash2(5, 5, seed) % (LO_W as u64 - 80)) as usize;
    let sun_y = 25 + (hash2(6, 5, seed) % 45) as usize;
    let sun_r = 12 + (hash2(7, 5, seed) % 6) as usize;
    (sun_x, sun_y, sun_r)
}

/// Cheap strike heuristic to pick the best of the rendered variants: variance
/// of luminance plus colorfulness spread, all in-process. The flattest render
/// never wins.
fn scene_score(px: &[u8]) -> f64 {
    let mut sum = 0.0;
    let mut sum_sq = 0.0;
    let mut color = 0.0;
    let n = (px.len() / 3) as f64;
    for chunk in px.as_chunks::<3>().0 {
        let luma = 0.299 * chunk[0] as f64 + 0.587 * chunk[1] as f64 + 0.114 * chunk[2] as f64;
        sum += luma;
        sum_sq += luma * luma;
        let spread = chunk
            .iter()
            .max()
            .unwrap()
            .abs_diff(*chunk.iter().min().unwrap()) as f64;
        color += spread;
    }
    let mean = sum / n;
    (sum_sq / n - mean * mean).sqrt() + 0.5 * color / n
}

/// Nearest-neighbor upscale of the lo-res scene to the channel size.
fn upscale(lo: &[u8]) -> Vec<u8> {
    let mut hi = vec![0u8; WIDTH as usize * HEIGHT as usize * 3];
    for y in 0..HEIGHT as usize {
        for x in 0..WIDTH as usize {
            let src = ((y / SCALE) * LO_W + x / SCALE) * 3;
            let dst = (y * WIDTH as usize + x) * 3;
            hi[dst..dst + 3].copy_from_slice(&lo[src..src + 3]);
        }
    }
    hi
}

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 1 {
                0xEDB8_8320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

const CRC_TABLE: [u32; 256] = crc_table();

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc = CRC_TABLE[((crc ^ u32::from(*byte)) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

fn adler32(data: &[u8]) -> u32 {
    let mut low: u32 = 1;
    let mut high: u32 = 0;
    for byte in data {
        low = (low + u32::from(*byte)) % 65521;
        high = (high + low) % 65521;
    }
    (high << 16) | low
}

fn chunk(tag: &[u8; 4], data: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let mut tagged = Vec::with_capacity(4 + data.len());
    tagged.extend_from_slice(tag);
    tagged.extend_from_slice(data);
    out.extend_from_slice(&crc32(&tagged).to_be_bytes());
}

/// Minimal truecolor PNG writer: 8-bit RGB, filter 0, zlib stored blocks
/// (no compression, always valid). Mirrors the WAV/MIDI writers: no crates.
pub fn encode_png_rgb(width: u32, height: u32, px: &[u8]) -> Vec<u8> {
    assert_eq!(px.len(), width as usize * height as usize * 3);
    let mut out = Vec::new();
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &ihdr, &mut out);
    let mut raw = Vec::with_capacity(px.len() + height as usize);
    for row in px.chunks_exact(width as usize * 3) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut zlib = vec![0x78, 0x01];
    for (index, block) in raw.chunks(65535).enumerate() {
        let last = index == raw.len().div_ceil(65535) - 1;
        zlib.push(if last { 1 } else { 0 });
        zlib.extend_from_slice(&(block.len() as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    chunk(b"IDAT", &zlib, &mut out);
    chunk(b"IEND", &[], &mut out);
    out
}

/// ffprobe answers on a working machine, so the run prefers the channel
/// rubric for the pick and falls back to the in-process heuristic without
/// one. One subprocess per run, never in tests.
fn have_ffprobe() -> bool {
    std::process::Command::new("ffprobe")
        .arg("-version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Base seed from the vibe hash; `--seed` overrides it. Variants add their
/// index, so every vibe owns a stable variant family.
fn base_seed(vibe: &str, override_seed: Option<u64>) -> u64 {
    if let Some(seed) = override_seed {
        return seed;
    }
    let hash = sha2::Sha256::digest(vibe.to_ascii_lowercase().as_bytes());
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&hash[..8]);
    u64::from_le_bytes(bytes)
}

/// Renders the sketch family: `VARIANTS` thumbnails plus the selected one.
/// Pure CPU and files only, so the whole command works with every server down.
pub fn run_sketch(cfg: &Config, args: &[String]) -> Result<()> {
    let parsed = parse_sketch_args(args)?;
    let Some(vibe) = parsed.vibe else {
        anyhow::bail!("{SKETCH_USAGE}\nmissing the vibe");
    };
    let slug = pipeline::slugify(&vibe);
    let dir = match parsed.out {
        Some(path) => PathBuf::from(path),
        None => cfg.out_dir.join(format!("sketch-{slug}")),
    };
    let candidates_dir = dir.join("candidates");
    std::fs::create_dir_all(&candidates_dir).context("creating the output dir")?;
    let palette = palette_for(&vibe);
    let base = base_seed(&vibe, parsed.seed);
    // The channel rubric picks when ffmpeg answers; otherwise the in-process
    // contrast heuristic picks. Either way the pick is deterministic.
    let use_real = have_ffprobe();
    let mut best: Option<(usize, f64)> = None;
    let mut best_real: Option<(usize, f64)> = None;
    let mut files = Vec::with_capacity(VARIANTS);
    let mut layouts = Vec::with_capacity(VARIANTS);
    for index in 0..VARIANTS {
        let seed = base.wrapping_add(index as u64);
        // Layout rotates over the variant index from the family seed, so one
        // family always spreads its allowed layouts.
        let layout = layout_for(&palette, base, index);
        let scene = render_scene(&palette, seed, layout);
        let score = scene_score(&scene);
        let file = candidates_dir.join(format!("sketch-{:02}.png", index + 1));
        std::fs::write(&file, encode_png_rgb(WIDTH, HEIGHT, &upscale(&scene)))
            .with_context(|| format!("writing {}", file.display()))?;
        files.push(file.display().to_string());
        layouts.push(layout.name());
        if best.is_none_or(|(_, top)| score > top) {
            best = Some((index, score));
        }
        if use_real
            && let Ok((side, gates)) = crate::score::gated_image_side(&file)
            && gates.is_empty()
            && best_real.is_none_or(|(_, top)| side.score > top)
        {
            best_real = Some((index, side.score));
        }
    }
    let (selected, pick) = match parsed.variant {
        Some(variant) => ((variant - 1) % VARIANTS, "forced"),
        None => match best_real {
            Some((index, _)) => (index, "score-v3"),
            None => (best.map(|(index, _)| index).unwrap_or(0), "heuristic"),
        },
    };
    let thumbnail = dir.join("thumbnail.png");
    std::fs::copy(
        candidates_dir.join(format!("sketch-{:02}.png", selected + 1)),
        &thumbnail,
    )
    .context("selecting the thumbnail")?;
    let (width, height) = media::png_size(&thumbnail)?;
    if (width, height) != (WIDTH, HEIGHT) {
        anyhow::bail!("rendered {width}x{height} instead of {WIDTH}x{HEIGHT}");
    }
    let meta = serde_json::json!({
        "vibe": vibe,
        "seed": base,
        "palette": palette.name,
        "layouts": layouts,
        "variant": selected + 1,
        "pick": pick,
        "size": format!("{WIDTH}x{HEIGHT}"),
        "files": {
            "candidates": files,
            "thumbnail": thumbnail.display().to_string(),
        },
    });
    std::fs::write(dir.join("meta.json"), serde_json::to_vec_pretty(&meta)?)
        .context("writing meta.json")?;
    println!(
        "sketch: {vibe} ({}, {}, variant {}/{VARIANTS}, {pick})",
        palette.name,
        layouts[selected],
        selected + 1
    );
    println!("dir: {}", dir.display());
    Ok(())
}

#[cfg(test)]
#[path = "tests/sketch.rs"]
mod tests;
