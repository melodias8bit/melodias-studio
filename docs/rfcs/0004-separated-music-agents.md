# 0004 · Separated music responsibilities: multi-agent composition over ACE-Step

Status: implemented.

> Update 2026-12-08: the pipeline no longer falls back to the deterministic template. Any Track A or Track B failure aborts the run in stage 0; the template only survives in the standalone `melodias compose` no-GPU path. Realization mode, two calls: the first structured call writes a harmony skeleton (sections, one chord root per bar, voices) and `src/compose/builder.rs` expands it deterministically; the second writes the motif for the settled harmony with the chord tones spelled out. Root bass, chord-tone lead from a transposed motif, energy-patterned drums and filler parallel repair all happen in code, so the model never does pitch arithmetic and the two constraint sets never fight in one reply. Track A (four agents plus orchestrator, `audio.agents` in `meta.json`) landed in #93; Track B phase 2 (typed `Composition`, theory validator, CPU synth, `melodias compose`) landed in #95; Track B phase 3 (pipeline wiring: `work/composition.json`, synth guide as the ACE-Step reference, `audio.composition` in `meta.json`) landed in #96. Phase 4 (curated knowledge base) stays out per its own condition: only if phases 1 to 3 justify it with usage data. Production validation (a full composed run to review, `AUD_VARIETY` against the history baseline) still needs GPU runs.

Date: 2026-11-28

> Update 2026-12-08: `melodias chip` and `src/chip.rs` were removed from the
> pipeline in #91, after this RFC was written. References below to the `chip`
> prototype and its paths describe the pre-removal state; treat them as
> historical. Track B reuses their direction (typed score, validator, CPU
> render) with a new implementation under `src/compose/`.

Depends on: [0002](0002-deterministic-scoring.md), [0003](0003-nes-chiptune-composer-agent.md)

## Summary

Today ACE-Step does everything in one pass: composition, arrangement, performance and mix are resolved inside a single diffusion run from one prompt plus a timbre reference (`src/clients.rs`, `generate_audio`). The LLM-written 8-section arrangement (`TEMPO AND RHYTHM` through `STRUCTURE`) only steers the prompt; it cannot enforce a chord progression, fix a weak melody, or remix one layer.

This RFC proposes separating music generation into distinct responsibilities with their own theory, keeping ACE-Step as the renderer but no longer as the composer. Two tracks:

- **Track A (prompt-level, cheap):** four specialist LLM agents (Harmony, Melody, Rhythm, Production) plus one Orchestrator that merges their outputs into the single ACE-Step prompt we already send. No GPU change, no new model.
- **Track B (symbolic-first, structural):** the agents write a typed symbolic score (chords, lead, bass, drums, structure as MIDI/JSON), a validator checks music-theory rules in code, and ACE-Step, SoundFonts or FamiStudio render it. Generalizes the `melodias chip` prototype (`src/chip.rs`) from cover mode to compose mode.

Track A ships first. Track B is the quality ceiling.

## Motivation

Three observed limits of the single-pass approach:

1. **One prompt, one take, no partial fix.** When `score.rs` reports `AUD_REPEAT` (15 s stall) or `AUD_VARIETY` (no motif turnover), the only fix is a new seed with appended patch text (`src/retry.rs`). A bad bridge cannot be rewritten without discarding a good verse.
2. **Prompt text is not enforceable theory.** "Strong harmonic movement" does not guarantee a functional progression, voice leading, or a resolved cadence. ACE-Step may ignore it silently; there is no validation step.
3. **Timbre reference is not composition.** `reference_audio` conditions sound color (ACE-Step samples three 10 s windows), not melody or form. Two runs with the same reference can have opposite structures.

The literature converges on the same split: keep a symbolic, verifiable layer for notes and form, and a neural renderer for sound. Multi-agent papers assign one agent per musical role and pass ABC notation or MIDI between them; the renderer (diffusion audio model, SoundFont, or tracker) only performs.

## Goals

- Separate composition (what notes, when) from rendering (how it sounds) so each side can be tested and fixed independently.
- Give each musical role its own theory and its own validation: harmony (functional progressions, cadences), melody (motif, range, phrasing), rhythm (meter, groove, drum patterns), arrangement (texture, energy curve), production (balance, stereo, loudness).
- Keep the channel pipeline working at every step: Track A is a drop-in prompt change; Track B is always on since #96.
- Reuse the existing rubric (`score.rs`), retry vocabulary (`retry.rs`), history (`history.rs`) and judge (`judge.rs`) instead of inventing a second scoring system.
- Stay inside one P40 24 GB box: agents run on the LLM already loaded in stage 0 or on CPU; no parallel audio models.

## Non-goals

- Training or fine-tuning ACE-Step, MusicGen, or any diffusion model.
- Replacing ACE-Step in the default pipeline before Track B proves itself on short loops.
- Real-time generation or streaming.
- Vocal synthesis, lyrics, or song-form pop structures with verses about text. The channel stays instrumental.
- A vector database, RAG pipeline, or MCP server in phase 1 (same decision as 0003).

## Current state

```
vibe -> ask_audio_arrangement (1 LLM call, 8 sections) -> compose_audio_prompt
     -> generate_audio (ACE-Step text2music, reference + seed + steps)
     -> score -> retry patch text -> new seed
```

What each piece can and cannot do:

| Piece | Can | Cannot |
| --- | --- | --- |
| 8-section arrangement | suggest mood, tempo words, texture words | enforce chords, enforce form bar counts |
| `retry.rs` patches | nudge timbre/build/continuity | rewrite one section only |
| `reference_audio` | steer timbre and style | transfer melody or structure |
| `score.rs` audio side | measure centroid, highs, build, silence, repeat, variety, loudness, peak, duration | hear melody quality, harmony correctness, groove |
| `judge.rs` | rank pairs editorially | return corrected notes or stems |
| `chip.rs` cover path (removed in #91) | separate stems, transcribe, render NES-valid project | compose original material |

## Design

### Track A: prompt-level agents (phase 1)

Replace the single `ask_audio_arrangement` call with five small calls in the same stage-0 LLM session, while the GPU layout is unchanged:

```
vibe
  ├─ HarmonyAgent    -> key, progression per section, cadences, modulations
  ├─ MelodyAgent     -> motif, range, phrasing, call-and-response plan
  ├─ RhythmAgent     -> BPM, meter, drum/bass patterns per section, breaks
  └─ ProductionAgent -> layers, energy curve, transitions, intro/outro shape
        │
        └─ Orchestrator -> one merged arrangement text, same 8 headers
              -> compose_audio_prompt (unchanged format)
              -> ACE-Step (unchanged request shape)
```

Each agent receives: the vibe, `AUDIO_STYLE`, the fixed section skeleton, and the outputs of the agents before it. Each agent validates the previous one and returns findings instead of silently continuing (for example Melody rejects a motif with notes outside the Harmony progression and asks for a correction, at most one repair per agent).

The merged text keeps the exact 8 headers (`src/clients.rs:AUDIO_SECTIONS`) so `valid_audio_arrangement` still passes and `compose_audio_prompt` needs no format change. The per-agent texts are stored in `meta.json` under `audio.agents` alongside the final prompt, so `melodias image`-style reproduction works for audio too.

Cost: four extra short LLM calls (each 100 to 200 tokens) inside stage 0. Seconds on Qwen3-4B, no extra VRAM, no new service.

### Track B: symbolic-first composition (phases 2 to 3)

```
vibe
  ├─ agents (same four) -> Composition JSON (typed, bar-level)
  ├─ validate (Rust, theory rules, no model)
  ├─ render per voice (SoundFont/FamiStudio on CPU, or one ACE-Step stem pass each)
  ├─ mix (ffmpeg, same loudnorm chain as the channel master)
  └─ evaluate (score.rs gates + metrics + judge)
```

The contract between agents and renderer is a typed `Composition`, serialized to JSON:

```text
Composition
  title, key, tempo_bpm, meter, total_bars
  sections[]      name, start_bar, bar_count, energy, texture
  chords[]        bar, root, quality, inversion, duration_bars
  lead[]          bar, beat, midi, duration_beats, velocity
  bass[]          bar, beat, midi, duration_beats
  drums[]         bar, pattern_id, fills[]
  arrangement     section -> voices active, dynamics curve
```

The agents never write FamiStudio text, WAV bytes, or ACE-Step parameters directly. A Rust builder does that after validation, reusing the `src/compose/model.rs` and `src/compose/validate.rs` direction from 0003.

Validation rules enforced in code (not in prose):

- Every melody and bass note belongs to the current chord or to an explicit passing-tone list with resolution on the next beat.
- No parallel fifths or octaves between lead and bass on consecutive strong beats.
- Cadence at every section end (authentic, plagal, half, or deceptive, declared in the JSON).
- One motif of 2 to 4 bars stated in section A and varied (not repeated literally) in later sections.
- Drum pattern matches the declared meter; fills only on the last bar of a section.
- Range checks per voice (lead inside chiptune-friendly mids, bass below it, no overlap crossing).
- Duration, section count and pattern count inside configured limits.

A composition that fails validation returns findings to the responsible agent (at most two repairs), exactly like the 0003 compose-mode loop.

Rendering options in order of preference for this repo:

1. **CPU synths first:** square/triangle/noise SoundFonts or the FamiStudio engine for chiptune voices; zero GPU pressure, bit-exact reproduction, editable project as artifact.
2. **ACE-Step as timbre renderer:** one short pass per stem or a single full-mix pass conditioned on a rendered guide via `reference_audio`. Keeps the channel sound while the notes come from the validated score.
3. **Hybrid:** drums and bass from synth (tight, cheap), lead and pads from ACE-Step (expressive), mixed with the existing `ffmpeg` chain.

### Where it hooks into the pipeline

- Stage 0 (`STAGES[0]`): Track A replaces one LLM call with five (four agents plus orchestrator); the stage boundary does not move and the LLM still unloads before sd-server starts.
- Stage 6 (Audio drafts): Track A changes nothing in the request shape; drafts and retry keep working. Track B always renders the validated composition to `work/composition.json` and `work/validation.json` plus `work/composition-guide.wav` and per-voice stems before the first draft; there is no `COMPOSE_MODE` flag.
- `meta.json`: adds `audio.agents` (per-agent texts), and for Track B `audio.composition` (the validated JSON path plus validator version).
- `score.rs`: no new metrics in phase 1. Track B adds validator findings as `source: symbolic` rows next to `deterministic` rows, without changing the technical scale (same lesson rule as 0002: code, patch or reason, test, rubric bump only if the scale changes).
- `history.rs`: one new nullable column family or JSON sidecar for agent outputs; readers tolerate its absence like the v1 to v2 migration.

## Agents and their theory

| Agent | Theory it owns | Input | Output | Rejects |
| --- | --- | --- | --- | --- |
| Harmony | functional harmony, circle of fifths, cadences, modal interchange | vibe, style, meter | key + progression per section with Roman numerals | progression without cadence, chromatic chord without preparation |
| Melody | motivic development, phrase symmetry, range and tessitura | harmony output + vibe | motif + variations + phrasing plan | motif outside key without declared passing tone, literal repeat over 8 bars |
| Rhythm | meter, groove, drum vocabulary per style, fills and breaks | vibe + tempo intent | BPM + pattern per section | fill mid-section, meter change without bridge bar |
| Production | orchestration, texture (sparse/normal/full), energy curve | all of the above | layer plan + intro/build/climax/outro targets | full texture everywhere, climax before 60 percent mark |
| Orchestrator | prompt synthesis, no new theory | four outputs | merged 8-section text within 900 tokens | any missing header, any vocal instruction |

Each agent system prompt is short (role + 5 to 8 rules + 1 few-shot example in ABC or JSON), pinned in `src/clients.rs` next to the existing prompts, and covered by the same thinking-model guard (`chat_template_kwargs.enable_thinking: false`).

## Example (Track A, calm vibe)

Input vibe: `haunted music box waltz`.

- Harmony: `A minor, 3/4, | Am | Dm | E7 | Am |` for A, `| F | Dm | Bdim | E7 |` for B, authentic cadence into the climax, half cadence into the break.
- Melody: 4-bar box motif (E5 G5 A5 G5), range A4 to C6, call-and-response between lead and glockenspiel layer, variation by inversion in B.
- Rhythm: 90 BPM 3/4, soft felt pulse, no kick; shaker on beats 2 and 3; break drops to motif alone.
- Production: sparse intro (motif only), normal A, full B with pads, break near silence, warmest return, resolved outro with box decay.
- Orchestrator: merges into the 8 headers verbatim; ACE-Step request unchanged.

## Phases

### Phase 1: Track A prompt agents

- Split `ask_audio_arrangement` into the four specialist calls plus the orchestrator in `src/clients.rs`.
- Store per-agent texts in `meta.json` under `audio.agents`.
- Keep the 8-header contract and the 900-token budget so `valid_audio_arrangement` still gates.
- Tests: header presence for merged output, per-agent repair on out-of-key motif fixture, token cap, fallback to `keyword_template` when any agent fails (fail open like today).
- Acceptance: three consecutive runs produce progressions with declared cadences in `meta.json`; `AUD_VARIETY` does not regress against the pre-change baseline in `history`.

### Phase 2: typed Composition and validator

- New `src/compose/` module: `model.rs` (the JSON above), `validate.rs` (the rule list), `render.rs` (CPU synth path).
- `melodias compose "<prompt>" --bars 16` writes `composition.json`, `composition.mid`, `audio.wav`, `master.wav`, `work/validation.json` and `meta.json`.
- Tests: model round trip, each validator rule with a passing and a failing fixture, builder determinism from the same JSON.
- Acceptance: an 8 to 16 bar loop renders from JSON with zero manual steps and a validation report listing measured and unmeasured checks.

### Phase 3: wire composition into the channel

- Always-on Track B wiring in stage 0/6: the validated composition renders stems, ACE-Step re-renders the mix with the synth guide as `reference_audio`, then the normal draft scoring, retry, review, final take and master run unchanged.
- Validator findings stay out of `retry.rs` on purpose: compositions reaching stage 6 are clean by construction.
- Acceptance: a full run reaches the review with `work/composition.json` and `work/validation.json` present and the technical score at or above the default-pipeline baseline.

### Phase 4: knowledge base (only if phases 1 to 3 justify it)

- Curated local set of own or CC0 progressions, motifs, drum patterns and instrument presets with origin and license per entry.
- Simple lookup first; a vector store only when the set outgrows it (same stance as 0003 phase 4).

## Tests

- Pure-function tests with JSON fixtures: validator accepts a correct ii-V-I, rejects parallel fifths, rejects a section without cadence, rejects a literal 8-bar repeat.
- Agent contract tests: each agent output parses as its schema; the orchestrator output passes `valid_audio_arrangement`.
- Golden test: the haunted-waltz example above produces the expected Roman numerals and the expected 3/4 meter flag.
- Pipeline tests: stage 0 falls back to `keyword_template` when any agent call fails; `meta.json` always contains either `audio.agents` or a recorded fallback reason.
- No GPU, no network in tests. Same suite (`cargo test <name>`) as the rest of the repo.

## Risks

- **Agents agree, renderer ignores.** ACE-Step can still flatten a good progression into pads. Counterweight: Track B, where notes are enforced before rendering; Track A success is measured by `AUD_VARIETY` and judge `coherence`, not by prompt beauty.
- **More LLM calls, more failure modes.** Five calls instead of one means five chances to return malformed text. Counterweight: per-agent schema validation plus fail-open fallback to the current single-call path.
- **Theory rules too strict.** Real chiptune uses parallel motion and modal mixture. Counterweight: rules encode declared exceptions (passing tones, prepared chromaticism) and every rejection cites the exact bar and rule.
- **VRAM and time.** A P40 cannot hold the LLM, sd-server and ACE-Step together; the pipeline already serializes them. Track A adds only seconds inside stage 0. Track B renders on CPU first, so the audio stage keeps its current budget (about six minutes per 210 s take at 32 steps).
- **Evaluation gap.** `score.rs` cannot hear harmony. Counterweight: validator findings are symbolic and exact; the judge keeps the editorial half; the report always lists what was not measured.

## Open questions

- Should the inter-agent format be ABC notation (compact, LLM-native, used by ComposerX and CoComposer) or the JSON above (explicit onsets, easier to validate in Rust)?
- Which LLM for the agents: the local Qwen3-4B already on the GPU, or the judge backend for harder theory? Schema adherence matters more than model size for phase 1.
- Per-stem ACE-Step rendering or full-mix only? Per-stem gives mix control but multiplies GPU time by the voice count.
- Do agent outputs belong in SQLite (`history.rs`) or only in `meta.json`? `meta.json` first; database columns when queries need them.

## Alternatives considered

- **Single bigger prompt.** Rejected: longer prose does not become enforceable, and one malformed reply loses the whole arrangement instead of one voice.
- **Fine-tune ACE-Step on chiptune.** Rejected for now: data licensing, GPU cost, and the pipeline would still lack partial fixes.
- **Replace ACE-Step with MusicGen or Stable Audio.** Not rejected, deferred: they have the same single-pass limit. The agent split helps any renderer, so the renderer swap stays independent.
- **Separate service with its own runtime and vector DB.** Rejected for phase 1, same reason as 0003: prove the musical loop inside the synchronous binary first.

## References

Music-theory grounding for the agent rules:

- Functional harmony and cadences: https://en.wikipedia.org/wiki/Functional_harmony
- Circle of fifths: https://en.wikipedia.org/wiki/Circle_of_fifths
- Voice leading and parallel fifths: https://en.wikipedia.org/wiki/Voice_leading
- Motivic development: https://en.wikipedia.org/wiki/Motif_(music)
- Musical form and section contrast: https://en.wikipedia.org/wiki/Musical_form
- Rhythm, meter and groove: https://en.wikipedia.org/wiki/Metre_(music)

Multi-agent and symbolic generation prior art:

- ACE-Step foundation model (what we render with today): https://arxiv.org/abs/2506.00045
- ACE-Step 1.5 (edits, covers, repainting, prompt adherence): https://arxiv.org/abs/2602.00744
- ACE-Step prompt guide (how the renderer actually reads prompts): https://github.com/ace-step/ACE-Step/wiki/Prompt-Guide
- ComposerX, multi-agent symbolic composition with LLMs in ABC notation: https://arxiv.org/abs/2404.18081
- CoComposer, LLM multi-agent collaborative composition (melody, harmony, rhythm agents): https://arxiv.org/abs/2509.00132
- Libretto, agent-facing framework for symbolic music with explicit onsets and bars: https://arxiv.org/abs/2606.22708
- Magenta symbolic music diffusion (why symbolic plus diffusion is the standard split): https://github.com/magenta/symbolic-music-diffusion
- Basic Pitch, melody and bass transcription used by `melodias chip`: https://github.com/spotify/basic-pitch
- Demucs, stem separation used by `melodias chip`: https://github.com/facebookresearch/demucs
- NES APU constraints behind the chiptune sound: https://www.nesdev.org/wiki/APU_basics
