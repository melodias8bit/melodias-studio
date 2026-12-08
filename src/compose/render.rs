//! CPU rendering for Track B (RFC 0004, phase 2): a hand-rolled MIDI writer
//! plus a minimal chiptune synth (square lead, triangle bass, noise drums).
//! No GPU, no network, no new crates: the same JSON always renders the same
//! bytes, so the synth is covered by determinism tests instead of ears.

use super::model::{Composition, DrumVoice, TICKS_PER_BEAT, Track};

/// CD-grade clock for the synth. The MIDI division stays at
/// `TICKS_PER_BEAT` no matter the rate.
pub const SAMPLE_RATE: u32 = 44100;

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

/// Renders the composition to mono 16-bit PCM at `SAMPLE_RATE`. Square lead,
/// triangle bass, pitch-dropping kick plus noise snare/hats/crash, all from a
/// fixed-seed LFSR so the same JSON renders the same samples. The mix is
/// peak-normalized to 0.89, the same ceiling the channel master targets.
pub fn render_pcm(comp: &Composition, sample_rate: u32) -> Vec<i16> {
    finalize(render_floats(comp, sample_rate, None))
}

/// One voice of the mix (`lead.wav`, `bass.wav`, `drums.wav` next to the
/// guide): same clock and normalization as the full render, the other voices
/// silent. Deterministic like the mix.
pub fn render_stem(comp: &Composition, voice: Track, sample_rate: u32) -> Vec<i16> {
    finalize(render_floats(comp, sample_rate, Some(voice)))
}

fn render_floats(comp: &Composition, sample_rate: u32, only: Option<Track>) -> Vec<f64> {
    let sound = |voice: Track| only.is_none_or(|selected| selected == voice);
    let total_ticks = comp.total_ticks().unwrap_or(0);
    let seconds = total_ticks as f64 / TICKS_PER_BEAT as f64 * 60.0 / comp.tempo_bpm.max(1) as f64;
    let frames = (seconds * sample_rate as f64).ceil().max(1.0) as usize;
    let mut mix = vec![0.0f64; frames];
    let tick_sec = 60.0 / comp.tempo_bpm.max(1) as f64 / TICKS_PER_BEAT as f64;
    if sound(Track::Lead) {
        for note in &comp.lead {
            let freq = midi_freq(note.midi);
            let start = (note.tick as f64 * tick_sec * sample_rate as f64) as usize;
            let len = (note.duration_ticks as f64 * tick_sec * sample_rate as f64) as usize;
            let amp = 0.5 * note.velocity as f64 / 127.0;
            for (i, sample) in mix
                .iter_mut()
                .enumerate()
                .take((start + len).min(frames))
                .skip(start)
            {
                let time = (i - start) as f64 / sample_rate as f64;
                let phase = (freq * time) % 1.0;
                let square = if phase < 0.5 { 1.0 } else { -1.0 };
                *sample +=
                    square * amp * pluck_envelope(time, note.duration_ticks as f64 * tick_sec);
            }
        }
    }
    if sound(Track::Bass) {
        for note in &comp.bass {
            let freq = midi_freq(note.midi);
            let start = (note.tick as f64 * tick_sec * sample_rate as f64) as usize;
            let len = (note.duration_ticks as f64 * tick_sec * sample_rate as f64) as usize;
            let amp = 0.6 * note.velocity as f64 / 127.0;
            for (i, sample) in mix
                .iter_mut()
                .enumerate()
                .take((start + len).min(frames))
                .skip(start)
            {
                let time = (i - start) as f64 / sample_rate as f64;
                let phase = (freq * time) % 1.0;
                let triangle = if phase < 0.5 {
                    4.0 * phase - 1.0
                } else {
                    3.0 - 4.0 * phase
                };
                *sample +=
                    triangle * amp * pluck_envelope(time, note.duration_ticks as f64 * tick_sec);
            }
        }
    }
    let mut noise = Lfsr::new(0x9E36_7B9D);
    if sound(Track::Drums) {
        for hit in &comp.drums {
            let start = (hit.tick as f64 * tick_sec * sample_rate as f64) as usize;
            let amp = hit.velocity as f64 / 127.0;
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
                        *sample += wave * 0.9 * amp * (-time * 25.0).exp();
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
                        *sample += (noise.next() * 0.5 + tone * 0.3) * amp * (-time * 30.0).exp();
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
                        *sample += noise.next() * 0.35 * amp * (-time * 80.0).exp();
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
                        *sample += noise.next() * 0.35 * amp * (-time * 25.0).exp();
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
                        *sample += noise.next() * 0.4 * amp * (-time * 6.0).exp();
                    }
                }
            }
        }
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
