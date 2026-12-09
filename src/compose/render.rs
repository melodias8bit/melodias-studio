//! CPU rendering for Track B (RFC 0004, phase 2): a hand-rolled MIDI writer
//! plus a minimal chiptune synth (square lead, triangle bass, noise drums).
//! No GPU, no network, no new crates: the same JSON always renders the same
//! bytes, so the synth is covered by determinism tests instead of ears.

use super::model::{Composition, DrumVoice, TICKS_PER_BEAT, Track};

use sha2::{Digest, Sha256};

/// CD-grade clock for the synth. The MIDI division stays at
/// `TICKS_PER_BEAT` no matter the rate.
pub const SAMPLE_RATE: u32 = 44100;

/// Lead oscillator voice. Square is the historical chiptune voice; saw is
/// brighter and cuts through driving mixes; pulse (25% duty) is hollow and
/// soft for calm ones. All naive and deterministic: aliasing is the aesthetic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeadWave {
    Square,
    Saw,
    Pulse,
}

/// Bass oscillator voice. Triangle is the historical fill; sine is a round
/// sub for calm mixes; square is a hollow low end for driving ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BassWave {
    Triangle,
    Sine,
    Square,
}

/// Synth voice per run. Candidates in one run share it and differ in mix, so
/// the review compares balances; runs differ in voice, so vibes sound apart.
/// Same prompt, same voice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timbre {
    pub lead: LeadWave,
    pub bass: BassWave,
    /// Produced rendering: detuned lead, soft envelopes, dull drums and
    /// dotted-eighth space. Same notes, no chip. The pipeline code backend
    /// always renders dry; only `melodias compose --song --free` sets this.
    pub free: bool,
}

impl Timbre {
    /// The historical voice: square lead over triangle bass.
    pub const CHIPTUNE: Self = Self {
        lead: LeadWave::Square,
        bass: BassWave::Triangle,
        free: false,
    };

    /// Deterministic voice from the vibe: calm prompts get a hollow pulse
    /// over a sine sub, bright ones a square over triangle or sine, driving
    /// ones a saw or square over triangle or square.
    pub fn for_prompt(prompt: &str) -> Self {
        let hash = Sha256::digest(prompt.to_ascii_lowercase().as_bytes());
        let pick = hash[0] % 2;
        if crate::prompts::is_calm(prompt) {
            Self {
                lead: if pick == 0 {
                    LeadWave::Pulse
                } else {
                    LeadWave::Square
                },
                bass: BassWave::Sine,
                free: false,
            }
        } else if crate::prompts::is_bright(prompt) {
            Self {
                lead: if pick == 0 {
                    LeadWave::Square
                } else {
                    LeadWave::Pulse
                },
                bass: if pick == 0 {
                    BassWave::Triangle
                } else {
                    BassWave::Sine
                },
                free: false,
            }
        } else if pick == 0 {
            Self {
                lead: LeadWave::Saw,
                bass: BassWave::Triangle,
                free: false,
            }
        } else {
            Self {
                lead: LeadWave::Square,
                bass: BassWave::Square,
                free: false,
            }
        }
    }

    /// Produced rendering of the same voice: detuned lead, soft envelopes,
    /// dull drums and dotted-eighth space. Same notes, no chip.
    pub fn free(self) -> Self {
        Self { free: true, ..self }
    }
}

fn lead_sample(wave: LeadWave, phase: f64) -> f64 {
    match wave {
        LeadWave::Square => {
            if phase < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        LeadWave::Saw => 2.0 * phase - 1.0,
        LeadWave::Pulse => {
            if phase < 0.25 {
                1.0
            } else {
                -1.0
            }
        }
    }
}

fn bass_sample(wave: BassWave, phase: f64) -> f64 {
    match wave {
        BassWave::Triangle => {
            if phase < 0.5 {
                4.0 * phase - 1.0
            } else {
                3.0 - 4.0 * phase
            }
        }
        BassWave::Sine => (2.0 * std::f64::consts::PI * phase).sin(),
        BassWave::Square => {
            if phase < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
    }
}

/// MIDI writer: format 1, four tracks (tempo map, lead, bass, drums).
/// Returns the raw `.mid` bytes.
pub fn to_midi(comp: &Composition) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"MThd");
    out.extend_from_slice(&6u32.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&4u16.to_be_bytes());
    out.extend_from_slice(&(TICKS_PER_BEAT as u16).to_be_bytes());
    out.extend(track_tempo(comp));
    out.extend(track_pitched(0, 80, &comp.lead));
    out.extend(track_pitched(1, 34, &comp.bass));
    out.extend(track_drums(&comp.drums));
    out
}

fn track_tempo(comp: &Composition) -> Vec<u8> {
    let mut events: Vec<u8> = Vec::new();
    events.push(0x00);
    events.extend_from_slice(&[0xFF, 0x58, 0x04]);
    events.push(comp.meter.beats);
    events.push(match comp.meter.beat_unit {
        2 => 1,
        4 => 2,
        8 => 3,
        _ => 4,
    });
    events.extend_from_slice(&[24, 8]);
    let us_per_quarter = (60_000_000u32 / comp.tempo_bpm.max(1)).min(0xFF_FFFF);
    events.push(0x00);
    events.extend_from_slice(&[0xFF, 0x51, 0x03]);
    events.extend_from_slice(&us_per_quarter.to_be_bytes()[1..]);
    events.push(0x00);
    events.extend_from_slice(&[0xFF, 0x2F, 0x00]);
    wrap_track(events)
}

fn track_pitched(channel: u8, program: u8, notes: &[super::model::Note]) -> Vec<u8> {
    // Order matters at shared ticks: program change, note-offs, then
    // note-ons, so a repeated pitch never sticks.
    let mut events: Vec<(u64, u8, Vec<u8>)> = vec![(0, 0, vec![0xC0 | channel, program])];
    for note in notes {
        events.push((note.tick, 0, vec![0x80 | channel, note.midi, 64]));
        events.push((
            note.tick + note.duration_ticks,
            1,
            vec![0x90 | channel, note.midi, note.velocity],
        ));
    }
    events.sort();
    let mut body: Vec<u8> = Vec::new();
    let mut last = 0u64;
    for (tick, _, bytes) in events {
        body.extend(vlq(tick - last));
        body.extend(bytes);
        last = tick;
    }
    body.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);
    wrap_track(body)
}

fn track_drums(hits: &[super::model::DrumHit]) -> Vec<u8> {
    let channel = 9u8;
    let mut events: Vec<(u64, u8, Vec<u8>)> = Vec::new();
    for hit in hits {
        events.push((hit.tick, 0, vec![0x90 | channel, hit.voice.gm_note(), 0]));
        events.push((
            hit.tick + TICKS_PER_BEAT / 4,
            1,
            vec![0x90 | channel, hit.voice.gm_note(), hit.velocity],
        ));
    }
    events.sort();
    let mut body: Vec<u8> = Vec::new();
    let mut last = 0u64;
    for (tick, _, bytes) in events {
        body.extend(vlq(tick - last));
        body.extend(bytes);
        last = tick;
    }
    body.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);
    wrap_track(body)
}

fn wrap_track(body: Vec<u8>) -> Vec<u8> {
    let mut track = Vec::with_capacity(body.len() + 8);
    track.extend_from_slice(b"MTrk");
    track.extend_from_slice(&(body.len() as u32).to_be_bytes());
    track.extend(body);
    track
}

fn vlq(mut value: u64) -> Vec<u8> {
    let mut bytes = vec![(value & 0x7F) as u8];
    value >>= 7;
    while value > 0 {
        bytes.push(((value & 0x7F) as u8) | 0x80);
        value >>= 7;
    }
    bytes.reverse();
    bytes
}

/// Per-voice gains for the mix. The code backend cycles one preset per
/// candidate so the drafts differ in balance, not in composition: the
/// symbolic loop stays identical, only the blend changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mix {
    pub lead: f64,
    pub bass: f64,
    pub drums: f64,
}

impl Mix {
    pub const BALANCED: Self = Self {
        lead: 1.0,
        bass: 1.0,
        drums: 1.0,
    };

    /// How many mix presets [`Mix::for_candidate`] cycles through.
    pub const PRESET_COUNT: usize = 4;

    /// Deterministic preset per candidate index: the final take reuses the
    /// selected candidate's preset, so the review hears what ships.
    pub fn for_candidate(index: usize) -> Self {
        const PRESETS: [Mix; 4] = [
            Mix {
                lead: 1.0,
                bass: 1.0,
                drums: 1.0,
            },
            Mix {
                lead: 1.15,
                bass: 0.9,
                drums: 0.9,
            },
            Mix {
                lead: 0.9,
                bass: 1.1,
                drums: 1.05,
            },
            Mix {
                lead: 1.05,
                bass: 0.95,
                drums: 1.15,
            },
        ];
        PRESETS[index % Self::PRESET_COUNT]
    }
}

/// Renders the composition to mono 16-bit PCM at `SAMPLE_RATE`. Square lead,
/// triangle bass, pitch-dropping kick plus noise snare/hats/crash, all from a
/// fixed-seed LFSR so the same JSON renders the same samples. The mix is
/// peak-normalized to 0.89, the same ceiling the channel master targets.
pub fn render_pcm(comp: &Composition, sample_rate: u32) -> Vec<i16> {
    render_pcm_with_mix(comp, sample_rate, Mix::BALANCED)
}

/// Same as [`render_pcm`] with per-voice gains applied before normalization.
pub fn render_pcm_with_mix(comp: &Composition, sample_rate: u32, mix: Mix) -> Vec<i16> {
    finalize(render_floats(
        comp,
        sample_rate,
        None,
        mix,
        Timbre::CHIPTUNE,
        1,
    ))
}

/// Renders the loop repeated to cover `target_sec`, in one pass so note
/// envelopes ring across the loop points instead of clicking at a PCM tile
/// boundary. The result is truncated or zero-padded to exactly
/// `target_sec * sample_rate` frames.
pub fn render_long(
    comp: &Composition,
    sample_rate: u32,
    target_sec: u32,
    mix: Mix,
    timbre: Timbre,
) -> Vec<i16> {
    let target_sec = target_sec.max(1);
    let loop_sec = loop_seconds(comp).max(0.01);
    let repeats = (target_sec as f64 / loop_sec).ceil().max(1.0) as u64;
    let mut pcm = finalize(render_floats(comp, sample_rate, None, mix, timbre, repeats));
    let target_frames = target_sec as usize * sample_rate as usize;
    if pcm.len() > target_frames {
        pcm.truncate(target_frames);
    } else {
        pcm.resize(target_frames, 0);
    }
    pcm
}

/// Length of one loop pass in seconds, from the tick grid and the tempo.
fn loop_seconds(comp: &Composition) -> f64 {
    let total_ticks = comp.total_ticks().unwrap_or(0);
    total_ticks as f64 / TICKS_PER_BEAT as f64 * 60.0 / comp.tempo_bpm.max(1) as f64
}

/// One voice of the mix (`lead.wav`, `bass.wav`, `drums.wav` next to the
/// guide): same clock and normalization as the full render, the other voices
/// silent. Deterministic like the mix.
pub fn render_stem(comp: &Composition, voice: Track, sample_rate: u32) -> Vec<i16> {
    finalize(render_floats(
        comp,
        sample_rate,
        Some(voice),
        Mix::BALANCED,
        Timbre::CHIPTUNE,
        1,
    ))
}

fn render_floats(
    comp: &Composition,
    sample_rate: u32,
    only: Option<Track>,
    gain: Mix,
    timbre: Timbre,
    repeats: u64,
) -> Vec<f64> {
    let sound = |voice: Track| only.is_none_or(|selected| selected == voice);
    let total_ticks = comp.total_ticks().unwrap_or(0);
    let seconds = total_ticks as f64 / TICKS_PER_BEAT as f64 * 60.0 / comp.tempo_bpm.max(1) as f64;
    let frames = (seconds * repeats.max(1) as f64 * sample_rate as f64)
        .ceil()
        .max(1.0) as usize;
    let mut mix = vec![0.0f64; frames];
    let tick_sec = 60.0 / comp.tempo_bpm.max(1) as f64 / TICKS_PER_BEAT as f64;
    for repeat in 0..repeats.max(1) {
        let shift = repeat * total_ticks;
        if sound(Track::Lead) {
            for note in &comp.lead {
                let freq = midi_freq(note.midi);
                let start = ((note.tick + shift) as f64 * tick_sec * sample_rate as f64) as usize;
                let len = (note.duration_ticks as f64 * tick_sec * sample_rate as f64) as usize;
                let amp = 0.5 * gain.lead * note.velocity as f64 / 127.0;
                let envelope = if timbre.free {
                    soft_envelope as fn(f64, f64) -> f64
                } else {
                    pluck_envelope as fn(f64, f64) -> f64
                };
                for (i, sample) in mix
                    .iter_mut()
                    .enumerate()
                    .take((start + len).min(frames))
                    .skip(start)
                {
                    let time = (i - start) as f64 / sample_rate as f64;
                    let phase = (freq * time) % 1.0;
                    let osc = lead_sample(timbre.lead, phase);
                    // Free mode detunes a second oscillator a touch sharp and
                    // blends it in: width instead of edge.
                    let osc = if timbre.free {
                        let phase2 = (freq * 1.004 * time) % 1.0;
                        0.72 * osc + 0.28 * lead_sample(timbre.lead, phase2)
                    } else {
                        osc
                    };
                    *sample += osc * amp * envelope(time, note.duration_ticks as f64 * tick_sec);
                }
            }
        }
        if sound(Track::Bass) {
            for note in &comp.bass {
                let freq = midi_freq(note.midi);
                let start = ((note.tick + shift) as f64 * tick_sec * sample_rate as f64) as usize;
                let len = (note.duration_ticks as f64 * tick_sec * sample_rate as f64) as usize;
                let amp = 0.6 * gain.bass * note.velocity as f64 / 127.0;
                let envelope = if timbre.free {
                    soft_envelope as fn(f64, f64) -> f64
                } else {
                    pluck_envelope as fn(f64, f64) -> f64
                };
                for (i, sample) in mix
                    .iter_mut()
                    .enumerate()
                    .take((start + len).min(frames))
                    .skip(start)
                {
                    let time = (i - start) as f64 / sample_rate as f64;
                    let phase = (freq * time) % 1.0;
                    *sample += bass_sample(timbre.bass, phase)
                        * amp
                        * envelope(time, note.duration_ticks as f64 * tick_sec);
                }
            }
        }
        let mut noise = Lfsr::new(0x9E36_7B9D);
        if sound(Track::Drums) {
            for hit in &comp.drums {
                let start = ((hit.tick + shift) as f64 * tick_sec * sample_rate as f64) as usize;
                let amp = gain.drums * hit.velocity as f64 / 127.0;
                // Free mode dulls the kit: softer transient, quieter noise.
                let kick_level = if timbre.free { 0.7 } else { 0.9 };
                let noise_level = if timbre.free { 0.45 } else { 1.0 };
                match hit.voice {
                    DrumVoice::Kick => {
                        let len = (0.12 * sample_rate as f64) as usize;
                        for (i, sample) in mix
                            .iter_mut()
                            .enumerate()
                            .take((start + len).min(frames))
                            .skip(start)
                        {
                            let time = (i - start) as f64 / sample_rate as f64;
                            let freq = 45.0 + 105.0 * (-time * 30.0).exp();
                            let wave = (2.0 * std::f64::consts::PI * freq * time).sin();
                            *sample += wave * kick_level * amp * (-time * 25.0).exp();
                        }
                    }
                    DrumVoice::Snare => {
                        let len = (0.12 * sample_rate as f64) as usize;
                        for (i, sample) in mix
                            .iter_mut()
                            .enumerate()
                            .take((start + len).min(frames))
                            .skip(start)
                        {
                            let time = (i - start) as f64 / sample_rate as f64;
                            let tone = (2.0 * std::f64::consts::PI * 180.0 * time).sin();
                            *sample += (noise.next() * 0.5 * noise_level + tone * 0.3)
                                * amp
                                * (-time * 30.0).exp();
                        }
                    }
                    DrumVoice::HatClosed => {
                        let len = (0.05 * sample_rate as f64) as usize;
                        for (i, sample) in mix
                            .iter_mut()
                            .enumerate()
                            .take((start + len).min(frames))
                            .skip(start)
                        {
                            let time = (i - start) as f64 / sample_rate as f64;
                            *sample +=
                                noise.next() * 0.35 * noise_level * amp * (-time * 80.0).exp();
                        }
                    }
                    DrumVoice::HatOpen => {
                        let len = (0.15 * sample_rate as f64) as usize;
                        for (i, sample) in mix
                            .iter_mut()
                            .enumerate()
                            .take((start + len).min(frames))
                            .skip(start)
                        {
                            let time = (i - start) as f64 / sample_rate as f64;
                            *sample +=
                                noise.next() * 0.35 * noise_level * amp * (-time * 25.0).exp();
                        }
                    }
                    DrumVoice::Crash => {
                        let len = (0.8 * sample_rate as f64).min((frames - start) as f64) as usize;
                        for (i, sample) in mix
                            .iter_mut()
                            .enumerate()
                            .take((start + len).min(frames))
                            .skip(start)
                        {
                            let time = (i - start) as f64 / sample_rate as f64;
                            *sample += noise.next() * 0.4 * noise_level * amp * (-time * 6.0).exp();
                        }
                    }
                }
            }
        }
    }
    if timbre.free {
        free_space(&mut mix, sample_rate, comp.tempo_bpm);
    }
    mix
}

/// Peak-normalize to 0.89 and quantize to 16-bit, shared by the mix and the
/// stems so every artifact peaks the same.
fn finalize(mix: Vec<f64>) -> Vec<i16> {
    let peak = mix.iter().fold(0.0f64, |max, sample| max.max(sample.abs()));
    let gain = if peak > 0.0 { 0.89 / peak } else { 1.0 };
    mix.into_iter()
        .map(|sample| (sample * gain).clamp(-1.0, 1.0) * 32767.0)
        .map(|sample| sample as i16)
        .collect()
}

fn midi_freq(midi: u8) -> f64 {
    440.0 * 2.0f64.powf((midi as f64 - 69.0) / 12.0)
}

/// Fast pluck: 5 ms attack, gentle decay through the note, 30 ms release.
fn pluck_envelope(time: f64, duration: f64) -> f64 {
    let attack = (time / 0.005).min(1.0);
    let release = ((duration - time) / 0.03).clamp(0.0, 1.0);
    attack * (0.7 + 0.3 * (-time * 2.0).exp()) * release
}

/// Free-mode envelope: 25 ms attack, gentle decay, 80 ms release. Pads and
/// sub-bass instead of plucks.
fn soft_envelope(time: f64, duration: f64) -> f64 {
    let attack = (time / 0.025).min(1.0);
    let release = ((duration - time) / 0.08).clamp(0.0, 1.0);
    attack * (0.85 + 0.15 * (-time).exp()) * release
}

/// Free-mode space: a gentle one-pole lowpass to dull the aliasing edge,
/// then a single dotted-eighth echo. The echo reads already-echoed samples,
/// so one pass yields decaying repeats; the wet gain stays below one, so it
/// is stable, and everything stays in the buffer and deterministic.
fn free_space(mix: &mut [f64], sample_rate: u32, tempo_bpm: u32) {
    if mix.len() < 2 {
        return;
    }
    let mut last = 0.0;
    for sample in mix.iter_mut() {
        last += 0.35 * (*sample - last);
        *sample = last;
    }
    let delay = (60.0 / tempo_bpm.max(1) as f64 * 0.75 * sample_rate as f64) as usize;
    let delay = delay.clamp(1, mix.len() - 1);
    for i in delay..mix.len() {
        mix[i] += 0.22 * mix[i - delay];
    }
}

/// Deterministic noise: 32-bit LFSR, fixed seed per render, uniform in
/// -1.0..1.0. No RNG crate, no wall-clock seed, same bytes every run.
struct Lfsr(u32);

impl Lfsr {
    fn new(seed: u32) -> Self {
        Self(seed.max(1))
    }

    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f64 / u32::MAX as f64 * 2.0 - 1.0
    }
}

/// 16-bit mono WAV bytes for `samples` at `sample_rate`.
pub fn write_wav(samples: &[i16], sample_rate: u32) -> Vec<u8> {
    let data = samples.len() * 2;
    let mut out = Vec::with_capacity(44 + data);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data as u32).to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}
