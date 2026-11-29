# 0005 · Structured thumbnail pipeline: design knowledge over a single-pass prompt

Status: proposed (research). This document is a decision document, not an implementation. It evaluates the options for issue #60 and recommends a Phase 1 vertical slice.

Date: 2026-11-29

Depends on: [0001](0001-adversary-review.md), [0002](0002-deterministic-scoring.md)

## Summary

The thumbnail stage should stop asking one local LLM for a 120 to 180 word paragraph and one diffusion pass for everything. It should ask one local LLM for a small, typed `ThumbnailBrief`, validate that brief in Rust, compile it into a deterministic prompt, and let MOSS-Image render inside that structure. Global tone, crop, palette reduction and a 120 px readability check should happen after diffusion in `media.rs`, not inside the prompt.

The layout backend is a separate decision and is not settled by this RFC. The first candidate to test is MOSS-Image's native JSON layout, because it is model-native and costs no extra VRAM. It is **not adopted until the Phase 0 spike proves that the layout survives the `sd-server` path and that the model honors the boxes**. If the spike fails, Phase 1 compiles a prose prompt from the same typed brief and the layout work moves to Phase 3.

The recommended split is:

```text
vibe
  |
  +-- one local LLM call: typed ThumbnailBrief (composition, character, scene, light)
  |
  +-- Rust validator: template id, palette id, framing, eyes, 16:9, fixed policy
  |
  +-- Rust compiler: prose prompt now; MOSS layout JSON only after the spike
  |
  +-- MOSS-Image text2image
  |
  +-- deterministic post: 16:9 safe crop, grade, palette pass, downscale
  |
  +-- deterministic QC: 120 px legibility, text, contrast, palette findings
  |
  +-- optional cloud judge: editorial eyes, style, composition
```

The first decision is that **the LLM does not write the prompt, the coordinates or the policy**. It writes semantic fields. Rust owns the template, the bbox arithmetic, the palette, the negative prompt and the QC thresholds. This is the same lesson as [Libretto](https://arxiv.org/abs/2606.22708) for music: a typed grammar plus measurable axes is more useful than more agents. It is also the lesson from RFC 0002: every lost point needs a code, a value and a threshold that code can act on.

The second decision is that **the existing hard gates are never overridden**. The brief, layout and post can fail open to a recorded fallback, but a candidate that fails `GATE_TYPE`, `GATE_BLANK`, `GATE_TEXT` or a calibrated `GATE_LEGIBLE_120` is not silently selected. Phase 1 keeps the new gate in warning mode until calibration; after promotion, an all-fail pool is a stage failure, not an override.

Phase 1 should add one LLM call, not four. It should persist the brief and the fallback reason in `meta.json`, add the validator and the deterministic post, and treat the new 120 px gate as a warning until it has been calibrated on real runs.

## Motivation

The current image path is one paragraph plus one diffusion run:

- `src/clients.rs::ask_image_prompt` asks for 120 to 180 words covering composition, character, background, palette and light.
- `src/clients.rs::sanitize_eye_prompt` patches bad eye phrases after the fact.
- `src/clients.rs::generate_image` sends the paragraph to `/v1/images/generations` or `/sdapi/v1/txt2img`.
- `src/pipeline.rs::image_pool` retries by changing the seed, appending prompt patches and rotating references.
- `src/score.rs::gated_image_side` checks type, blankness, text, palette, contrast, glow and saturation.

That design has three structural problems:

1. **The prompt suggests but does not enforce.** One paragraph cannot guarantee one focal point, a readable silhouette, natural eyes or a 16:9 safe composition. `sanitize_eye_prompt` is a string patch, not a constraint. A bad composition is only discoverable after the whole take, and the retry table can only append words.
2. **The largest deterministic loss is not a prompt problem.** RFC 0002's worked example reports an image side of about 29/50, with `IMG_PALETTE` at 0/20 because the frame has 216,853 unique colors. Those numbers are quoted from RFC 0002, not re-measured in this worktree. A different paragraph will not reliably turn a full-color diffusion render into pixel art. A deterministic palette pass can.
3. **The current failure policy is backwards.** The image prompt is a hard dependency: if `ask_image_prompt` fails, the run aborts, while the YouTube copy and the audio arrangement already fail open. A structured brief should be at least as safe as the current path.

The issue is not "add more agents". It is "move design knowledge out of the prompt and into code".

## Constraints from the current repository

Local facts come from `deploy/env.sh`, `docs/setup.md`, `src/clients.rs`, `src/pipeline.rs`, `src/score.rs` and `src/history.rs`. Model architecture claims about MOSS come from upstream documentation and are not verified locally. The local deployment pins filenames and sizes, not an architecture test.

| Constraint | Consequence |
| --- | --- |
| Stage 0 already makes three LLM calls: `ask_image_prompt`, `ask_youtube`, `ask_audio_arrangement`. | A new brief must replace `ask_image_prompt`, not add a fourth normal call. A repair attempt is acceptable; a permanent extra call is not. |
| The local LLM is `Qwen3-4B-Instruct-2507`, text only. | There is no local visual QC agent. A "QC agent" that cannot see the image is not useful. QC is deterministic code plus the optional cloud judge. |
| The deployment pins `MOSS-Image-SFT-UD-Q4_K_XL.gguf`, `Qwen3.5-9B-Q8_0.gguf`, a FLUX.2 VAE and a tokenizer. `docs/setup.md` measures about 11.4 GB for `sd-server` and 3.4 GB for the 4B LLM on a 24 GB P40. Upstream documentation describes MOSS as a 5B DiT with a Qwen3.5 9B text encoder; this research did not run the model. | A second diffusion stack or a large ControlNet is a real cost. Layout JSON costs zero extra VRAM. |
| `stable-diffusion.cpp` supports ControlNet with SD 1.5 only, plus IP-Adapter for SD 1.5 and SDXL. | A ControlNet path means leaving MOSS for SD 1.5. That is a model change, not a plugin. |
| Upstream MOSS documentation describes JSON layout prompts with `summary` and `items`, `bbox_coord_space: abs_centralized` and `bbox_format: yxyx`, but labels layout prompts experimental. | The format is a candidate, not a local capability. It must survive the `sd-server` path and honor boxes before Phase 1 uses it. |
| Community MOSS control LoRAs exist for pose, canny and depth, but the documented path is ComfyUI edit with a LoRA and a reference image. `sd.cpp` documents LoRA and reference images, not this specific edit path. | A MOSS control LoRA is a Phase 3 experiment, not a Phase 1 dependency. |
| Regional Prompter supports MOSS on Forge Neo in Latent and Attention modes, but not in `sd-server`. | Region prompts would require replacing the C++ server with a Python/Forge stack. Reject for Phase 1. |
| `meta.json` stores candidates without per-candidate gate codes. `score_run` stores soft scores and the final pair's gates, but not per-candidate gates. The history `candidates` table has no gate column. | Gate reject rate is only in logs today. Phase 1 must persist it before it can promise no regression. |
| There is no 120 px readability metric. Contrast is measured at 168x94. | The new gate needs a new scale, a formula and calibration against baseline runs. |
| RFC 0001 considered CLIP and a small vision critic and did not ship them. | Neural metrics are optional offline experiments, not Phase 1 gates. Tests stay offline. |

## Research question 1: prompt decomposition

### What the evidence says

Multi-agent image systems do improve compositional fidelity, but the gains come from structure, visual grounding and verification, not from the number of agents by itself.

| System | Split | Reported result | What transfers here |
| --- | --- | --- | --- |
| [coDrawAgents](https://arxiv.org/abs/2603.12829) (CVPR 2026 Findings) | Interpreter, Planner, Checker, Painter | On DPG-Bench: layout-free 77.60, layout-aware 82.61, plus visual context 84.51, plus Checker 85.17. Average calls per image: 1.00, 1.52, 1.62 and 1.95. | Layout-aware planning is the big gain; visual context is the next; the Checker is a smaller gain. The Checker works because it sees the canvas. A text-only Checker would not. |
| [T2I-Copilot](https://arxiv.org/abs/2507.20536) (ICCV 2025) | Input Interpreter, Generation Engine, Quality Evaluator | On GenAI-Bench, a VQA score comparable to commercial models, and +6.17% over FLUX1.1-pro at 16.59% of its cost. | Prompt interpretation is worth one structured pass. The quality evaluator is a VLM or aesthetic model. The local 4B LLM cannot replace it. |
| [LayoutLLM-T2I](https://arxiv.org/abs/2308.05095) (ACM MM 2023) | LLM layout induction, then layout-conditioned diffusion | Outperforms prior layout and image generation baselines. | A layout intermediate is useful, but it needs a layout-conditioned renderer to matter. |
| [ComposerX](https://arxiv.org/abs/2404.18081) | Multi-agent symbolic music composition | Multi-agent improves GPT-4 composition quality. | The mirror case. Structure and role separation help when the output is a typed artifact, not a paragraph. |
| [CoComposer](https://arxiv.org/abs/2509.00132) | Five music agents: plan, melody, accompaniment, revision, review | Better music quality than existing multi-agent systems, and more production complexity than a single agent. MusicLM still produces better audio. | More agents improve controllability and editability more than raw quality. That matches the thumbnail goal. |
| [Libretto](https://arxiv.org/abs/2606.22708) | One LLM-facing grammar plus corpus-calibrated structural axes | Turns symbolic music into a measurable, editable object for agents. | The strongest transferable idea: a typed grammar and measurable axes beat a bigger agent team. |

The coDrawAgents ablation is the most useful number. The step from layout-free to layout-aware is +5.01 DPG points. Visual context adds +1.90. The Checker adds +0.66. That is a strong argument for a layout and a visual check, and a weak argument for a large text-only agent team. The Checker's gain depends on seeing the evolving canvas, which the local stack cannot do.

Issue #51 makes the mirror proposal for audio: four agents plus an orchestrator and a typed `Composition.json` validated in Rust. That proposal fits music because the output is a symbolic object that can be inspected and edited. The image equivalent is not four agents writing prose. It is one typed brief plus a deterministic layout and a deterministic validator. The agent count should follow the artifact, not the other way around.

### Which split for this repository

The thumbnail is a single-subject scene, not a multi-object compositional benchmark. It needs one character, one readable silhouette, one background and one light direction. It does not need a planner that negotiates object salience across a canvas.

The best quality per extra LLM call is:

| Option | Calls | Strengths | Weaknesses | Verdict |
| --- | --- | --- | --- | --- |
| Current paragraph | 1 | Cheap, already works | No enforcement, prompt drift, hard failure aborts the run | Keep as fallback only |
| Typed brief, one call, Rust compiles prompt (layout only after the spike) | 1 | Structure, validation, no prompt drift, safe fallback, same GPU cost | The 4B model must emit valid JSON; the schema must stay small | **Recommended** |
| Typed brief plus a second "prompt writer" call | 2 | More fluent prose | The second call can contradict the brief; more latency and failure surface | Reject for Phase 1 |
| Four or five text-only agents | 4 to 5 | Roles are clear on paper | No visual grounding; the Checker cannot see; the local model is small; latency and failure multiply | Reject |
| Four agents with a VLM Checker | 4 to 5 plus a VLM | Closest to coDrawAgents | Needs a VLM, more VRAM and a new service; out of scope | Reject for Phase 1 |

The recommended split inside the one brief is **composition, character, scene, light**, with a `qc_profile` id instead of LLM-written thresholds. QC is code. The LLM writes content, not policy.

This is also the design-director pattern. In a human studio the art director sets the template, palette, focal point, safe area and approval; the illustrator executes. Here Rust is the art director and MOSS is the illustrator. coDrawAgents puts that role in an Interpreter and a Planner; we keep the Interpreter's decomposition and the Checker's rules, but the Planner is replaced by a deterministic compiler because the layout is a template, not a negotiation.

Why not split character and scene into separate calls? The fields are short, the local 4B model has no visual feedback, and a second call cannot verify the first. The marginal quality is low and the failure surface doubles. If the one-call brief proves too coarse, the next experiment is one repair call with validator findings, not a permanent second role.

### Prompt length and negative prompts

MOSS-Image supports long prompts, but long prose is not the same as structure. The official user guide recommends quality, score, meta, year, character, series, artist, general tag order for tag prompts, and a negative prompt of `nsfw, worst quality, bad anatomy, watermark, jpeg artifact`. The current 120 to 180 word paragraph mixes content and policy. The compiled prompt should be shorter:

- One summary caption, about 60 to 100 words, for the scene and style.
- One character caption, about 30 to 50 words, for pose, outfit, expression and eyes.
- One background caption, about 20 to 40 words, for depth and atmosphere.
- A fixed negative prompt from Rust, not from the LLM.

The negative prompt is a policy field. It should always contain the current forbidden tokens: `text`, `watermark`, `signature`, `logo`, `glowing eyes`, `neon eyes`, `empty eyes`, plus the MOSS quality negatives. The validator checks that the compiled negative prompt contains them.

## Research question 2: layout control

### Options compared

| Option | How it works | Cost here | Compatibility with the current stack | Verdict |
| --- | --- | --- | --- | --- |
| Prompt-only layout | Words such as "character on the left, negative space on the right" | Zero | Works on both endpoints today | Baseline, not enough for a template |
| MOSS JSON layout | `summary.caption` plus `items[]` with `label`, `caption` and `bbox` in `abs_centralized` / `yxyx` | Zero extra VRAM; one prompt format change | MOSS-native; the `sd-server` prompt path must be spiked because the JSON has to survive as text | First candidate, contingent on Phase 0 |
| ControlNet | A control image (pose, depth, canny, scribble) conditions a compatible base model | A control checkpoint, a loader, a preprocessing step and extra latency | `stable-diffusion.cpp` documents ControlNet for SD 1.5 only. MOSS is not SD 1.5. | Reject for Phase 1 |
| GLIGEN | Grounded boxes injected into new layers of a frozen model | A GLIGEN checkpoint trained for the base model | The reference implementation targets SD 1.4/1.5, with SDXL planned; `sd-server` does not expose GLIGEN. | Reject |
| BoxDiff | Training-free inner-box, outer-box and corner constraints on cross-attention | No training, but attention-level integration and extra optimization per step | Implemented for Stable Diffusion U-Net pipelines; MOSS is a DiT and `sd-server` does not expose attention maps. | Reject |
| Region prompts | Different prompts for grid or mask regions | A frontend that implements it; extra sampling in latent mode | A1111 Regional Prompter supports MOSS on Forge Neo, not on `sd-server`. `/sdapi/v1/txt2img` in `sd-server` does not implement `alwayson_scripts`. | Reject for Phase 1; keep as Phase 3 option |
| MOSS control LoRA | A small LoRA that follows a pose, canny or depth reference | About one LoRA file and one reference image; documented through ComfyUI edit | `sd.cpp` has LoRA and reference inputs, but the documented path is ComfyUI Text Encode MOSS-Image Edit with an `ai-toolkit` format. Needs a spike. | Phase 3 fallback |
| Deterministic crop and composite | Generate a wider scene, then crop or composite in `media.rs` | Milliseconds | Works with any model | Part of the deterministic post |

### Why MOSS JSON layout is the first candidate, not a decision

MOSS-Image was trained for layout-rich images and long text. Its official user guide documents a model-facing JSON format, but labels layout prompts experimental. This RFC does not commit to it. The spike decides whether Phase 1 compiles JSON or prose; the rest of the structured brief is useful either way.

```json
{
  "summary": {
    "meta": ["youtube thumbnail"],
    "canvas": "single",
    "caption": "An 8-bit anime scene at night, one character on the left, a quiet city behind."
  },
  "items": [
    {
      "label": "object",
      "caption": "One anime character, three-quarter view, green eyes, scarf and headphones.",
      "bbox": [-288, -560, 320, 128]
    }
  ],
  "bbox_coord_space": "abs_centralized",
  "bbox_format": "yxyx"
}
```

The format is simple enough for Rust to compile:

- Start from a normalized template box `[x0, y0, x1, y1]` in `[0, 1]`.
- Convert to pixels on the generation canvas `W x H`.
- Convert from top-left to center-origin: subtract `W/2` from x and `H/2` from y.
- Snap to the 16 px grid used by the MOSS tooling; confirm it in the spike.
- Emit `[y_min, x_min, y_max, x_max]` with `bbox_coord_space: "abs_centralized"` and `bbox_format: "yxyx"`.
- Clamp to the canvas and reject boxes outside the safe area.

For a 1280x720 canvas and a character box `[0.06, 0.10, 0.60, 0.94]`:

```text
x: 76.8 .. 768   -> centered -563.2 .. 128
y: 72   .. 676.8 -> centered -288   .. 316.8
16 px snap:       -> [-288, -560, 320, 128]
```

This is deterministic arithmetic. It is not evidence that the model or the server honors the box. The LLM never writes a coordinate; it writes the character caption and the scene caption, and Rust writes the box. The golden test for this transform belongs after the spike confirms the format, not before.

### What to verify in the spike

The MOSS user guide documents layout JSON for the Python, Gradio and ComfyUI paths. It does not explicitly document the `sd-server` prompt path. The stable-diffusion.cpp MOSS guide documents text-to-image and inline prompt images, not the JSON layout string. The server accepts a prompt string, so a JSON layout should pass through as text, but this cannot be assumed.

The three server paths carry the prompt differently:

| Path | Prompt transport | Reference field | Layout JSON risk |
| --- | --- | --- | --- |
| `/v1/images/generations` | Prompt string with a `<sd_cpp_extra_args>` JSON block appended | None | The wrapper or prompt normalization may alter the JSON |
| `/sdapi/v1/txt2img` | `prompt` plus `negative_prompt` fields | `extra_images` as base64 | The reference path may take a different prompt path |
| `/sdcpp/v1/img_gen` | Native `prompt`, `negative_prompt`, `ref_images` and sample fields | `ref_images` | The native schema may be the cleanest, but the client is async |

The Phase 1 spike should answer:

1. Does `/v1/images/generations` with `<sd_cpp_extra_args>` preserve a JSON layout prompt, or does the extra-args wrapper or prompt normalization break it?
2. Does `/sdapi/v1/txt2img` preserve the JSON, with and without `extra_images` references?
3. Does `/sdcpp/v1/img_gen` preserve the JSON and accept the same seed, steps and negative prompt?
4. Does the model respect a 16:9 canvas with a non-square bbox as well as the official square examples?
5. Does a second item, for the background, help or merge with the character? If it merges, keep one character box and put the background in `summary.caption`.

The spike should use at least 10 prompts and 2 seeds, with a fixed layout and a fixed palette. The pass criterion is visual bbox adherence on at least 70% of samples, judged by a human or by a saliency/edge mask, plus no regression in text and anatomy. If the layout path fails, Phase 1 keeps the same typed brief but compiles a prose prompt instead of JSON. That is a clean fallback, not a blocker.

The informal public report of about 80% layout adherence versus about 40% for natural language is a single tester's claim, not a benchmark. It is a reason to run the spike, not evidence to skip it.

### Why not ControlNet or GLIGEN now

ControlNet is the best-known way to enforce a pose or a depth map. It is also the wrong first move here:

- The current model is MOSS, not SD 1.5. `stable-diffusion.cpp` documents ControlNet support for SD 1.5 only. Using it would mean generating with SD 1.5, giving up the MOSS renderer and its quality baseline, then adding a control model and a preprocessing step.
- GLIGEN is a different architecture with new grounded layers, trained per base model. The reference implementation targets SD 1.4/1.5. `sd-server` does not expose it.
- BoxDiff is training-free but requires cross-attention access and extra optimization inside the denoising loop. MOSS is a DiT, and the server API does not expose attention maps. Implementing it would mean patching C++ and maintaining a fork.
- Region prompts are the closest workable alternative, and Regional Prompter now supports MOSS on Forge Neo. But that is a different server stack, with Python, Forge and its own memory profile. It is not a drop-in for `serve-sd.sh`.

The cost of layout JSON is a prompt format and a compiler. The cost of ControlNet is a model change. The cost of BoxDiff is a fork. The decision follows the cost.

## Research question 3: deterministic post

Diffusion should decide content, anatomy and local light. It should not decide global tone, crop, palette count or the final 16:9 frame. Those are deterministic operations with measurable outcomes.

### What moves out of diffusion

| Operation | Why it moves | Where it lives | Risk |
| --- | --- | --- | --- |
| 16:9 safe crop | The model can drift off-center or leave a weak edge; a crop is cheaper and more reliable than a re-roll | `media.rs` with `ffmpeg` `crop` and `scale` | Cropping can cut a hand or a prop; use a saliency-guided box with a margin and a fallback to center crop |
| Contrast curve | Global contrast is a tone operation; the model does not need to be re-prompted | `ffmpeg` `curves` or `eq` | Over-contrast can clip highlights; measure `IMG_CONTRAST` and `IMG_GLOW` after |
| Grade and saturation | Channel palette and mood are editorial, but global saturation is cheap to tune | `ffmpeg` `eq` | Pushing saturation can trip `IMG_GLOW`; keep the delta small and measure |
| Vignette | A vignette focuses the eye and hides border clutter | `ffmpeg` `vignette` | It adds colors, which can hurt `IMG_PALETTE`; apply before quantization |
| Palette reduction | `IMG_PALETTE` is 20 of 50 image points and diffusion does not reliably hit a color count | `media.rs`, a quantizer (median cut or k-means in Oklab), or `ffmpeg` palettegen/paletteuse | It can destroy fine edges and text; try 256, 512, 1024 and 2048 and keep the best scored variant |
| Downscale and 120 px check | Readability at feed size is a post condition, not a prompt condition | `media.rs` plus `score.rs` | A hard gate can reject everything before calibration; start as a warning |
| Deliberate text overlay (future) | Diffusion text is unreliable and often becomes a watermark | `media.rs` with a real font and a safe box | Current policy is no text; keep the box empty until the channel wants a title |

The order matters:

```text
decode
  -> safe crop to 16:9
  -> resize to 1280x720
  -> grade and contrast curve
  -> optional vignette
  -> palette pass (last, because it changes the color count)
  -> final PNG
  -> 120 px readability check
```

If the palette pass is applied before the grade or the vignette, the grade reintroduces colors and the `IMG_PALETTE` gain disappears. If the readability check runs before the palette pass, it cannot catch edge damage from quantization.

### The palette pass is a large estimated technical lever

RFC 0002's worked example reports an image side of about 29/50 and `IMG_PALETTE` at 0/20 because the frame has 216,853 unique colors. The exact contrast, text, glow and saturation subtotals are also quoted from that RFC; this worktree has no run, `score.json` or log that re-measures them. The current prompt asks for a limited palette, but the model still renders a full-color image. A deterministic quantizer can hit the target without another diffusion pass.

The pass should be a bounded search, not a fixed setting:

1. Score the raw post-grade image.
2. Quantize to 256, 512, 1024 and 2048 colors, and keep the unquantized image as a control.
3. Re-score each variant with the same `score-v3` rubric and the 120 px metrics.
4. Keep the variant with the best image side, with a tie-break toward the higher color count.
5. If the best variant loses more than 2 points of `IMG_CONTRAST` or fails the 120 px check, keep the unquantized image and record why.

This is cheap, deterministic and auditable. It also separates a technical gain from an editorial one: the palette points can rise while the judge's `style` or `composition` score stays flat or falls. The pass is off by default in Phase 1. Enable it only after the A/B shows that the technical gain does not come with an editorial regression, or after a human accepts the trade. It is not a substitute for the `style` axis.

### Why not let the LLM write the grade or the palette

The LLM cannot see the result, and a 4B model is not a colorist. A fixed grade and a measured palette search are more reliable than another paragraph. The palette itself can still be an editorial choice: a `palette` id in the brief selects a curated set of colors and a target color count, but the actual quantization and the decision to keep it are code.

## Research question 4: evaluation without a GPU

### What predicts thumbnail quality

No single no-GPU metric predicts CTR. The useful set is a small panel, each with a known bias:

| Metric | What it measures | Cost | Bias | Use |
| --- | --- | --- | --- | --- |
| `IMG_PALETTE` (unique colors) | Palette discipline | Pure Rust | Rewards posterization; can reward flat junk | Keep as score, add cluster and separation checks |
| `IMG_CONTRAST` at 168x94 | Global contrast | `ffmpeg` | Ignores subject/background separation | Keep |
| `IMG_TEXT` (OCR words) | Unintended text or watermark | `tesseract`, optional | Illustrated art invents tokens | Keep, with the current filter |
| `IMG_GLOW` | Neon bloom | Pure Rust | A natural iris does not trip it | Keep |
| `IMG_SATURATION` | Mean saturation | Pure Rust | Global, not local | Keep |
| 120 px luma std and percentile spread | Whether the frame still separates at feed size | `ffmpeg` or Rust | Can reward high-contrast clutter | New `IMG_LEGIBLE_120`, warning first |
| 120 px edge density | Whether the silhouette survives downscale | Rust Sobel/Canny | Pixel art is edge-heavy; high density is not always bad | New, use with border/center ratio |
| Border edge density | Background clutter | Rust | A detailed but intentional border can be penalized | New, soft |
| Subject/background contrast | Focal separation | Rust, saliency or a center-surround proxy | Crude without segmentation | New, soft |
| Palette cluster separation | Whether the palette is readable, not just small | Rust k-means plus delta E | Slow if naive; sample pixels | New, soft |
| Face and eye detectors | Whether a face and open eyes exist | OpenCV Haar or MediaPipe, CPU | Anime faces are out of distribution | Optional diagnostic, never a gate |
| CLIP aesthetic predictor | Learned aesthetic prior | CLIP ViT-L/14 plus a linear head, CPU or GPU | Inherits CLIP and LAION biases; does not see eyes | Optional offline calibration only |
| BRISQUE | No-reference naturalness | OpenCV | Penalizes stylized art and pixel art | Diagnostic only |

The [LAION aesthetic predictor](https://laion.ai/blog/laion-aesthetics/) is a lightweight MLP over CLIP ViT-L/14 embeddings, trained on SAC, LAION-Logos and AVA ratings. It is good at ranking broad aesthetic preference. It is not a thumbnail judge, it does not see composition or eyes, and it adds a large CLIP dependency. RFC 0001 already considered CLIP and did not ship it. Keep it as an offline experiment, not a Phase 1 gate.

[BRISQUE](https://live.ece.utexas.edu/publications/2012/TIP%20BRISQUE.pdf) is a no-reference natural-scene-statistics metric. It detects blur, noise and unnatural statistics, not design quality. Pixel art and anime are outside its natural-image model. It can flag a broken render, but it should not rank thumbnails.

### The 120 px readability gate

YouTube displays thumbnails at roughly 120 px wide on a phone feed, and industry guides explicitly say to test at about 120x67. The current contrast metric is measured at 168x94, which is not the same scale. Add a separate metric rather than changing the existing one, so `score-v3` stays comparable.

Proposed `IMG_LEGIBLE_120`:

```text
input: thumbnail.png, 1280x720
downscale: 120x68, Lanczos or area
luma: Rec. 601 or Rec. 709, 0..1
metrics:
  luma_std_120
  p05, p95, spread = p95 - p05
  edge_density_120 = share of pixels with Sobel magnitude > 0.12
  border_edge_density = edge density in the outer 15% frame
  center_contrast = |mean luma of central 50% - mean luma of border 20%|
  ocr_words_120 = OCR words at 120 px (should be 0)
gate:
  luma_std_120 >= 0.10
  spread >= 0.45
  edge_density_120 >= 0.015
  center_contrast >= 0.15
  ocr_words_120 == 0
```

These thresholds are provisional and the formula is a hypothesis, not a validated metric. Calibrate them on the last 10 to 20 accepted runs: choose thresholds that keep at least 90% of accepted runs and separate the worst decile. If the live data is available, check that the metric agrees with the judge's `composition` axis or with YouTube watch time before promoting it. Until that calibration exists, ship the metric as a warning and record `GATE_LEGIBLE_120` findings without discarding candidates. The issue asks for a gate definition, not a gate that rejects before it is calibrated.

The gate should be evaluated on the final `thumbnail.png`, after crop, grade and palette pass. Candidates are still gated on their raw images during the pool with the existing gates; the final gate runs on the post-processed artifact with the same metric code. If the palette pass drops `edge_density_120` below the threshold, the palette variant loses, not the run.

### Extending `gated_image_side` without a GPU

`src/score.rs::gated_image_side` already returns the soft side and the hard gates from one metric pass. Extend it in place:

- Add fields to `ImageMetrics`: `luma_std_120`, `spread_120`, `edge_density_120`, `border_edge_density`, `center_contrast`, `palette_clusters`, `min_cluster_delta_e`.
- Add a `legibility_gates(&ImageMetrics)` function next to `image_gates`.
- Keep hard gates for `GATE_TYPE`, `GATE_BLANK`, `GATE_TEXT`, and add `GATE_LEGIBLE_120` only after calibration.
- Add `GATE_LAYOUT` only after the layout spike: compare the requested character box with the saliency or edge bbox; gate if the IoU is below a calibrated threshold, or if the subject is outside the safe area. If `layout_effective` is false, do not run `GATE_LAYOUT`; the run belongs to the prose arm, not the layout arm.
- Persist the gate codes next to the candidate, not only in the log.

The per-candidate persistence is required before "gate reject rate" can be a real acceptance criterion. Today it is only a log line. Add `candidates.gates_json` and `candidates.metrics_json`, or store the same JSON inside `score_json` and add a queryable `gates` column. The history schema bump is described below.

### Why not a local vision model

The local LLM is text only. A small VLM would add a model, a load, VRAM and latency to a 24 GB card that already runs MOSS and later ACE-Step. RFC 0001 considered a small vision critic and did not ship it. The cloud judge already sees the image and returns editorial axes, and it is optional and fail-open. Do not add a local VLM in Phase 1.

Face and eye detectors are a different case: OpenCV Haar or MediaPipe are small and CPU-only. They can answer "is there a face and are the eyes open" on photographic or realistic anime faces, but they are unreliable on stylized art. Use them as a soft diagnostic only. The cloud judge remains the authority for eyes.

## Research question 5: baselines

The following table is a design comparison, not a causal CTR study. The percentage claims in the linked guides are vendor or marketing claims, not peer-reviewed effects. Use them as hypotheses for the YouTube A/B test.

| Source | Layout | Palette and light | Focal subject | Text | Post and QC | Retry |
| --- | --- | --- | --- | --- | --- | --- |
| Current pipeline | One prose paragraph; no template | Prompt asks for limited palette and rim light; full-color render | "one anime character in a scene" | Forbidden by prompt and OCR gate | Palette/contrast/glow score after the fact; no crop or grade | Seed, prompt patches, reference rotation |
| High-CTR entertainment channels (MrBeast-style) | One face plus one prop, strong left/right split, large negative space | High saturation, strong rim light, dark background separation | Face at 40% or more of the frame, exaggerated expression | 3 to 5 words, thick outline | Designed in Photoshop or a template; A/B tested | YouTube Test & Compare, 2 to 3 variants |
| Art channels | One artwork or one character, often a close-up or a clean silhouette | Cohesive palette, controlled background, series color | The artwork is the subject; no competing prop | Minimal or no text; series logo in a fixed spot | Manual crop and grade; consistent template | New thumbnail, sometimes a redraw |
| Music and lofi channels | Consistent template: character or scene, artist/track text, logo | Brand palette, moody light, strong figure/ground | One character or one central scene | Track and artist text, often 2 lines | Template compositing; brand consistency over CTR spikes | Series template, occasional variants |
| ComfyUI ControlNet workflow | Pose, depth, canny or scribble control | Prompt plus control image | Control image decides pose and framing | Optional | Upscale, face detail, manual pick | Re-roll or change control image |
| A1111 with Regional Prompter | Grid or mask regions with different prompts | Per-region prompt | Region masks decide | Optional | Manual | Re-roll or change regions |
| MOSS JSON layout (proposed) | Rust template compiles one character box and a background caption | Palette id plus deterministic grade and palette pass | The character box is explicit | None in Phase 1; optional later via deterministic overlay | 16:9 crop, grade, palette pass, 120 px check | Seed plus structured field changes, not prose patches |

What top channels do differently, in one sentence each:

- They choose one focal point and remove everything that competes with it.
- They design for the phone feed first, not for the 1280x720 master.
- They keep a recognizable template and palette across videos, so the channel is recognizable before the title is read.
- They use text as a short hook, not as a paragraph, and they keep it away from the face and the bottom-right duration badge.
- They test variants against watch time, not only CTR.

The last point matters for this repository. [YouTube's native A/B test](https://support.google.com/youtube/answer/16391400?hl=en) compares up to three titles and thumbnails and picks the winner by watch time share, with a control group. A thumbnail that wins CTR but loses watch time is not a win. The channel's history A/B method should mirror that: score, watch time and retention, not clicks alone.

The current channel's constraint is different from MrBeast's: it has no human face and no text by policy. The transferable rules are the ones that survive that constraint: one focal character, a clean silhouette, a limited palette, high figure/ground contrast and a consistent template. The text and face rules are future options, not Phase 1 requirements.

## Research question 6: phased plan

### Phase 0: layout spike, one week

The only unknown that can change the architecture is whether MOSS layout JSON works through `sd-server`.

- Build a fixed `LayoutPlan` for a 1280x720 hero-left template.
- Send it through `/v1/images/generations`, `/sdapi/v1/txt2img` and `/sdcpp/v1/img_gen`, with and without references.
- Run 10 prompts and 2 seeds per path.
- Measure bbox adherence by hand and with a saliency/edge mask; record text, anatomy and eye defects.
- Decide: JSON layout, prompt-only fallback, or a later MOSS control LoRA spike.

Exit criteria: a documented endpoint, a pass rate, and a known failure mode. If the pass rate is below 70%, Phase 1 uses the typed brief but compiles prose, and the layout work moves to Phase 3.

### Phase 1: typed brief and deterministic core

Phase 1 is a vertical slice with no new model and no GPU in the tests.

1. **Schema.** Add `ThumbnailBrief` (`thumbnail-brief-v1`) and, only after the spike, `LayoutPlan` (`moss-layout-v1`). Add `Template` and `Palette` constants in Rust.
2. **Compiler.** Convert a template plus a brief into a prose prompt first. Add the layout JSON compiler only if Phase 0 passes. The LLM never writes a bbox.
3. **Validator.** Validate the brief before generation and the compiled layout, when present, before the request. Return findings with codes, not strings.
4. **Stage 0.** Replace `ask_image_prompt` with `ask_thumbnail_brief`. One call normally, one repair at most, then a deterministic fallback. Stage 0 stays at three normal calls.
5. **Post.** Add safe crop, grade, palette pass and the 120 px metrics in `media.rs` and `score.rs`. Keep the raw candidate and the post-processed `thumbnail.png`.
6. **Persistence.** Store the brief, source, attempts, fallback reason, hash, template, palette, layout, post settings and QC findings in `meta.json`; add the history fields described below.
7. **Calibration.** Re-score the existing runs, set the 120 px thresholds, and keep the gate as a warning until at least 10 new runs exist.
8. **A/B.** Compare the new path against the history baseline offline, then run a YouTube Test & Compare on the first live videos.

### Phase 2: structured retry and editorial feedback

Only after Phase 1 has data:

- Replace prose patches with structured mutations: `IMG_LAYOUT` changes the anchor, `IMG_LEGIBLE_120` enlarges the subject or simplifies the background, `IMG_PALETTE` changes the palette pass, not the prompt.
- Let the judge's `must_fix` codes target a brief field instead of appending words.
- Add an optional layout-aware reference path if the spike shows that references and JSON layout conflict.
- Consider a deterministic text overlay if the channel decides to use titles. Do not use diffusion text.

### Phase 3: layout control beyond MOSS JSON

Only if the layout spike or the live data shows that JSON boxes are not enough:

- Spike a MOSS control LoRA (pose, canny or depth) through `sd.cpp` with a reference image, and measure VRAM, latency and quality. This keeps the base model.
- Or spike Forge Neo with Regional Prompter, accepting a second Python stack and its memory cost.
- Do not add SD 1.5 ControlNet or GLIGEN unless the channel explicitly accepts a base-model change.

## Schema draft

### `ThumbnailBrief` (`thumbnail-brief-v1`)

```json
{
  "schema": "thumbnail-brief-v1",
  "template": "hero-left-v1",
  "palette": "channel-8bit-v1",
  "qc_profile": "thumbnail-v1",
  "focal": {
    "subject": "one anime character",
    "framing": "full-body"
  },
  "character": {
    "count": 1,
    "pose": "three-quarter view, standing, one hand on headphones",
    "outfit": "oversized scarf, headphones, dark jacket",
    "expression": "calm, curious",
    "eyes": {
      "mode": "natural",
      "iris": "green",
      "glow": false
    }
  },
  "scene": {
    "location": "rainy city rooftop at night",
    "depth": [
      "foreground: wet railing and a small plant",
      "midground: the character",
      "background: layered skyline with warm windows"
    ],
    "props": ["paper lantern", "old radio"]
  },
  "light": {
    "key": "warm window light from camera left",
    "rim": "cool blue rim from behind",
    "contrast": "high",
    "mood": "nostalgic"
  }
}
```

The brief deliberately has no `negative`, `forbidden_tokens`, `palette_spec`, `bbox`, `anchor`, `scale` or `aspect` field. Rust owns the negative prompt, the palette colors, the geometry and the canvas aspect. The deserializer is strict, so an LLM reply that tries to add those fields is a schema error, not a policy change. `meta.json` still records the compiled negative prompt and the resolved palette for audit.

`qc_profile` is an id, not a threshold. The thresholds live in Rust:

```rust
pub struct QcProfile {
    pub min_luma_std_120: f64,
    pub min_spread_120: f64,
    pub min_edge_density_120: f64,
    pub min_center_contrast: f64,
    pub max_border_edge_density: f64,
    pub max_ocr_words_120: u32,
    pub min_subject_area: f64,
}
```

The LLM cannot weaken the gate by writing a low threshold. If the brief does not name a known `qc_profile`, the validator rejects it.

### `LayoutPlan` (`moss-layout-v1`)

```json
{
  "summary": {
    "meta": ["youtube thumbnail", "16:9"],
    "canvas": "single",
    "caption": "An 8-bit anime rooftop at night, one character on the left, warm windows and a cool skyline behind, limited palette, clear rim light."
  },
  "items": [
    {
      "label": "object",
      "caption": "One anime character, three-quarter view, oversized scarf and headphones, calm curious expression, natural green eyes, visible iris and pupil.",
      "bbox": [-288, -560, 320, 128]
    }
  ],
  "bbox_coord_space": "abs_centralized",
  "bbox_format": "yxyx"
}
```

The documented labels are `object` and `text`. Phase 1 uses `object` only because the channel is text-free; a `text` label stays a future option for a deterministic title. Start with one `object` item for the character. Put the background, light and palette in `summary.caption`. If the spike shows that a second `object` item for the background helps without merging, add it behind the character with a full-canvas box. If it merges, keep one item.

### Templates

Templates are Rust constants, not LLM choices. The first set:

| Id | Box | Use |
| --- | --- | --- |
| `hero-left-v1` | character `[0.06, 0.10, 0.60, 0.94]` | Default. Leaves right-side negative space for mood or a future title |
| `hero-center-v1` | character `[0.25, 0.08, 0.75, 0.96]` | Symmetric scene, centered subject |
| `close-up-v1` | character `[0.20, 0.02, 0.80, 0.72]` | Face and eyes dominate; background is secondary |
| `object-v1` | prop `[0.22, 0.14, 0.78, 0.90]` | No character; a single object or scene |

The template also defines the safe area and the allowed framing values. The framing enum is `full-body`, `bust`, `close-up` or `object`; the template decides which values are legal. A template with a character must have exactly one character. An object template must have zero. The template maps framing to the box; the LLM does not choose a coordinate.

### Palettes

Palettes are curated `Palette` constants with an id, 4 to 6 hex colors, a dark-mode background and a target color count. The first set can be derived from the existing channel art, but the ids must be stable:

- `channel-8bit-v1`
- `night-neon-v1`
- `cozy-warm-v1`
- `battle-red-v1`
- `calm-mint-v1`

The brief selects a palette id. The validator checks only that id against the Rust palette table. Colors, target count and hex validity are compile-time constants, not LLM input. The palette pass uses the resolved palette; the post pass may use a larger count if the score improves.

## Validator rules

The validator runs twice: on the LLM brief before generation, and on the compiled layout before the request. It returns findings with a code, a message and a field path. A brief with a high-severity finding is never sent to the model. This validator is an additional contract check; it does not replace `image_gates`, and it never overrides `GATE_TYPE`, `GATE_BLANK`, `GATE_TEXT` or `GATE_DECODE`.

| Code | Rule | Severity |
| --- | --- | --- |
| `BRIEF_SCHEMA` | Unknown schema, missing required field, wrong type, or unknown field | high |
| `BRIEF_POLICY` | The reply contains a policy, geometry or canvas field (`negative`, `forbidden_tokens`, `palette_spec`, `bbox`, `anchor`, `scale`, `aspect`); Rust owns those | high |
| `BRIEF_TEMPLATE` | Template id not in the allowed set | high |
| `BRIEF_PALETTE` | Palette id not in the allowed set | high |
| `BRIEF_FOCAL` | Character count not 1 for a character template, or not 0 for an object template | high |
| `BRIEF_FRAMING` | Framing not allowed by the template | high |
| `BRIEF_EYES` | `mode` not `natural`, `glow` true, or iris not in the palette or allowed list | high |
| `BRIEF_FORBIDDEN` | A forbidden token appears in any positive field, case-insensitive, word boundary | high |
| `BRIEF_NEGATIVE` | The compiled negative prompt is missing a required token | high |
| `BRIEF_LENGTH` | Summary over 120 words, item over 50 words, total over 220 words | medium |
| `BRIEF_DUPLICATE` | Duplicate item labels or empty captions | medium |
| `BRIEF_QC` | Unknown `qc_profile` or a profile outside the calibrated range | high |
| `LAYOUT_BOX` | A compiled bbox outside the canvas, zero area, or the character outside the safe area | high |
| `LAYOUT_ASPECT` | The compiled aspect is not 16:9 within 1% | high |
| `LAYOUT_AREA` | The character area is below the template minimum | medium |
| `LAYOUT_OVERLAP` | Two compiled items overlap more than the template allows | medium |

The forbidden-token check is a policy check, not a grammar check. It should use word boundaries and normalize case, so "text" in "texture" does not fail, but "text" in "text overlay" does. The token list comes from Rust, not from the brief. The compiled negative prompt carries the same list, so a brief that slips through still has the negative guard. `LAYOUT_*` rules run on the Rust-compiled layout, never on LLM-supplied coordinates.

The eyes rule is the replacement for `sanitize_eye_prompt`. `sanitize_eye_prompt` can stay as a last-resort string patch, but the brief must say `mode: natural` and `glow: false`. This makes the policy visible in `meta.json` and testable without a model.

## Fallback policy

Content generation may fail open; hard gates never do. The brief may fall back to a deterministic typed brief, the layout may fall back to prose, and the post may fall back to the raw candidate. A candidate that fails a hard gate is still rejected, and an all-fail pool is a stage failure. The fallback table is:

| Failure | Action | Record |
| --- | --- | --- |
| LLM call times out, returns empty, or returns no JSON | Use the deterministic fallback brief for the vibe and the configured template/palette | `brief_source: fallback`, `brief_fallback_reason` |
| JSON is valid but the validator finds a high-severity issue | One repair call with the findings and the schema; if it still fails, use the fallback | `brief_attempts: 2`, `brief_source: fallback`, findings |
| The 4B model returns a partial object | Repair once; then fallback | same |
| Layout compilation fails | Compile a prose prompt from the same brief; keep the template and palette for the post | `layout_source: prose`, `layout_fallback_reason` |
| The endpoint rejects the JSON layout | Use the prose prompt for this run; keep the layout for diagnostics | `layout_source: prose`, `layout_fallback_reason` |
| All candidates fail the 120 px warning only | Keep the best soft-scored candidate; the warning is diagnostic, not a gate | `image.qc.warning`, reasons |
| All candidates fail a hard gate, including a calibrated `GATE_LEGIBLE_120` | Return a `StageError` with the gate codes; keep the candidates and the brief for diagnosis; escalate as usual | `image.gate_failure`, candidate gates |
| The post pass fails or makes the score worse | Keep the pre-post candidate; record both scores | `post_fallback_reason` |
| The palette pass loses contrast or legibility | Keep the unquantized variant | `palette_pass: none`, variants |

The fallback brief is not the old paragraph. It is a typed brief built from the vibe with a small keyword map, the configured `image_style`, the template and the palette. It passes the same validator. This is the same pattern as the local audio arrangement template: the model's content is optional, the structure is not. The fallback is not claimed to be as good as a successful LLM brief. It is a controlled degradation that is recorded, scored and still subject to every hard gate; if it is not good enough, the run ends below target instead of pretending the model succeeded.

`ask_image_prompt` currently aborts the run. After this change, a failed brief should not abort. The image stage still has a usable prompt from the fallback, and the run reports why the LLM did not contribute.

### Number of LLM calls

| Scenario | Image calls | Stage 0 total |
| --- | --- | --- |
| Normal | 1 (`ask_thumbnail_brief`) | 3 (brief, YouTube, audio) |
| Brief repair | 2 (brief plus one repair) | 4 |
| Brief failure | 1 normal plus fallback | 3 |
| Judge enabled | 0 in stage 0; 1 optional cloud call later | 3 plus judge |

The table counts logical prompts, not HTTP attempts. `ask_youtube` already retries up to three times, so the HTTP request count can be higher; this RFC does not add another retry loop. The image brief gets one repair, not three, because it is on the critical path and the schema is small. There is no separate prompt writer and no local QC agent. The optional cloud judge is outside stage 0 and remains fail-open.

## `meta.json` fields

Add an `image.brief` block next to the existing `image.prompt`, `image.negative_prompt`, `image.candidates` and `image.selected`:

```json
{
  "image": {
    "brief_schema": "thumbnail-brief-v1",
    "brief_source": "llm",
    "brief_attempts": 1,
    "brief_fallback_reason": null,
    "brief_hash": "sha256:...",
    "brief": { "schema": "thumbnail-brief-v1", "template": "hero-left-v1" },
    "template": "hero-left-v1",
    "palette": "channel-8bit-v1",
    "layout_schema": "moss-layout-v1",
    "layout_requested": true,
    "layout_effective": false,
    "layout_source": "prose",
    "layout_fallback_reason": "spike has not confirmed the sd-server path",
    "layout": { "summary": {}, "items": [] },
    "prompt": "compiled positive prompt",
    "negative_prompt": "compiled negative prompt",
    "post": {
      "crop": "saliency",
      "grade": "contrast-1.05",
      "palette_pass": 256,
      "variants": [256, 512, 1024, 2048]
    },
    "qc": {
      "profile": "thumbnail-v1",
      "luma_std_120": 0.14,
      "spread_120": 0.52,
      "edge_density_120": 0.03,
      "center_contrast": 0.21,
      "gate": null
    },
    "candidates": []
  }
}
```

Each candidate should also record `gates` and `metrics`, not only `score`:

```json
{
  "file": "candidates/image-01.png",
  "seed": 12345,
  "prompt": "compiled prompt",
  "negative_prompt": "compiled negative",
  "template": "hero-left-v1",
  "palette": "channel-8bit-v1",
  "gates": [],
  "metrics": { "unique_colors": 812, "luma_std_120": 0.14 },
  "score": { "score": 84.0, "findings": [] }
}
```

`brief_source` is `llm`, `repair` or `fallback`. `layout_source` is `json` or `prose`. `layout_requested` records intent; `layout_effective` records whether the model actually received a layout. A `fallback` brief is still a full typed brief; it is not a missing value. A run where `layout_requested` is true and `layout_effective` is false must carry `layout_fallback_reason`, so a silent downgrade is visible in `meta.json`. `brief_hash` is SHA-256 over the canonical JSON serialization of the validated brief, so the same fields always produce the same hash.

The final `thumbnail.png` should record the post settings and the final gate findings, so a future `melodias score` can reproduce the decision.

## History and A/B method

### Schema v3

Add columns rather than a second database:

```sql
alter table runs add column image_template text;
alter table runs add column image_palette text;
alter table runs add column image_brief_schema text;
alter table runs add column image_brief_source text;
alter table runs add column image_brief_hash text;
alter table runs add column image_layout_source text;
alter table runs add column image_layout_effective integer;
alter table runs add column image_post_json text;
alter table runs add column image_gate_reject_rate real;

alter table candidates add column gates_json text;
alter table candidates add column metrics_json text;
```

`image_gate_reject_rate` is rejected image candidates divided by generated image candidates for the run, or null when no candidates were generated. Keep `score_json` for compatibility. Readers tolerate missing columns; the writer migrates on the next write. A run with no image brief (legacy) leaves the new columns null. The rubric does not change in Phase 1: keep `score-v3` for the existing axes, add warnings for the new metrics, and only bump the rubric when a new metric earns points. This preserves the "no regression" comparison.

### Baseline

The history has only a few shipped runs. Use them for a descriptive baseline, not a significance test:

- Re-score every run under `score-v3` with `melodias score`.
- Record the image side, `IMG_PALETTE`, `IMG_CONTRAST`, and the gate results that exist in the logs.
- Treat the first 10 runs after gate persistence as the gate reject rate baseline.
- Do not compare runs across model versions, prompt schemas or rubric versions.
- With three shipped runs, the only honest no-regression claim is a smoke test. The live YouTube A/B is the first powered test; the offline numbers are calibration, not proof.

### Phase 1 A/B

Do not change the brief, the layout and the post in one arm. That confounds three levers. Run three sequential tests, each with one variable, or a factorial design only if the sample size supports it:

| Test | Control | Treatment | Held constant |
| --- | --- | --- | --- |
| Brief | Current paragraph | Typed brief, prose layout, current post | Model, seed policy, post |
| Layout | Typed brief, prose | Typed brief, MOSS JSON | Model, brief content, post |
| Post | Typed brief, MOSS JSON, no post | Typed brief, MOSS JSON, deterministic post | Model, brief, layout |

If the layout spike fails, the layout test is skipped and the brief test uses prose in both arms. In the layout test, exclude any run with `layout_effective: false`; a prose fallback is not evidence for or against JSON layout. Match vibes where possible, randomize the arm, and keep the seed policy identical. Report:

- Image side score, with a bootstrap 95% confidence interval.
- `IMG_PALETTE` points and unique colors.
- `GATE_TYPE`, `GATE_TEXT`, `GATE_LEGIBLE_120` reject rate, with a two-proportion z-test or Fisher exact test.
- Editorial `composition`, `style`, `eyes` and `coherence` when the judge runs, using paired comparisons where possible.
- Wall time and failure rate.

With fewer than 10 runs per arm, report the numbers and the uncertainty, not a p-value. The live test is YouTube's [A/B test](https://support.google.com/youtube/answer/16391400?hl=en), which compares up to three variants and chooses by watch time share, not CTR. Use one variable per test: template, palette pass or layout. Do not change the model, the rubric and the template at the same time.

### What "no regression" means

Phase 1 is non-inferior, not necessarily better on every axis:

- Image side score: not more than 1 point below the baseline mean, with the confidence interval reported.
- Existing gate reject rate: not more than 2 percentage points above the baseline.
- New `GATE_LEGIBLE_120`: warning only until calibration; after calibration, no more than 10% of accepted candidates rejected.
- Failure rate: no increase in stage 0 failures; the brief must fail open.
- Editorial: no drop in `composition` or `eyes` beyond the judge's noise; if the judge is off, report that it was not measured.

If the palette pass raises the technical score but the judge's `composition` or `style` falls, the change is a technical win, not a quality win. Report both.

## Phase 1 acceptance criteria

The issue's proposed criteria, confirmed with amendments:

| Criterion | Decision |
| --- | --- |
| Number of LLM calls in stage 0 | 1 image brief normally, 2 with one repair; stage 0 total 3 normally, 4 with repair. No separate prompt writer and no local QC agent. |
| Fallback policy if any call fails | The brief fails open to a deterministic typed fallback; layout fails open to prose; post fails open to the raw candidate. Hard gates are never overridden. The new gate is warning-only until calibrated; after promotion, an all-fail pool is a `StageError`, not an override. |
| `meta.json` stores the brief or the fallback reason | Yes: `image.brief`, `brief_source`, `brief_attempts`, `brief_fallback_reason`, `brief_hash`, `template`, `palette`, `layout`, `post`, `qc`. |
| The merge passes a new validator | Yes: the brief and the compiled layout pass the contract validator before generation, and the final `thumbnail.png` still passes `GATE_TYPE`, `GATE_TEXT` and the calibrated 120 px check. "Merge" here means the final thumbnail artifact, not the audio merge stage. |
| No regression vs `history` baseline on image score and gate reject rate | Non-inferiority: image side not more than 1 point below baseline, existing gate reject rate not more than 2 percentage points above baseline, CIs reported. Baseline is reconstructed from the shipped runs and the first 10 persisted runs. With fewer than 10 runs per arm this is a descriptive smoke test, not statistical proof. |
| Readability at 120 px gate defined | Yes: `IMG_LEGIBLE_120` with `luma_std_120`, `spread_120`, `edge_density_120`, `center_contrast` and `ocr_words_120`; warning first, hard gate after calibration. |
| Tests without GPU or network | Yes: validator fixtures, contract fixtures for valid and broken LLM replies, template and bbox golden tests, palette pass tests, 120 px synthetic buffers, history v2 to v3 migration. |

Add two Phase 1 gates that the issue implies but does not list:

- **Layout spike exit:** JSON layout must pass the 70% adherence bar on 20 samples, or Phase 1 uses prose and the layout work moves to Phase 3.
- **Palette pass A/B:** the palette pass must not reduce `IMG_CONTRAST` by more than 2 points or fail the 120 px check on the best variant; otherwise it stays off.

## Tests without GPU or network

The suite already runs without services. The new tests should fit that rule:

- **Validator fixtures:** one valid brief, and one fixture per rule that fails with the expected code and field path.
- **Contract fixtures:** recorded LLM replies: valid JSON, JSON in a markdown fence, JSON with a trailing sentence, truncated JSON, missing field, forbidden token, unknown template. Each must parse, repair or fall back deterministically.
- **Compiler golden tests:** before the layout spike, test the normalized template boxes and the prose compiler only. After the spike confirms the format, add the exact `hero-left-v1` bbox and JSON at 1280x720 and 1024x1024, the other templates and the 16 px boundary. Do not freeze a server-facing golden before the server behavior is known.
- **Palette tests:** a synthetic gradient with a known color count quantizes to 256, 512 and 1024; the search keeps the best score and the unquantized control when all variants lose contrast.
- **120 px tests:** synthetic buffers for a high-contrast checkerboard (pass), a flat gray frame (fail), a busy border (border warning) and a text-like pattern (OCR skipped if `tesseract` is absent).
- **History migration:** a v2 database migrates to v3; readers tolerate missing columns; legacy runs have null image fields.
- **No network:** all fixtures are in the repository; no HTTP, no model, no GPU. `tesseract` remains optional, as it is today.

## Decisions

1. **One typed brief, not a paragraph.** The LLM writes semantic fields; Rust writes the prompt, the coordinates, the palette and the thresholds.
2. **MOSS JSON layout is the first candidate, gated by the spike.** It is model-native and costs no VRAM. It is not a Phase 1 dependency until `sd-server` is proven to preserve it and the model is proven to honor the boxes.
3. **No ControlNet, GLIGEN, BoxDiff or region prompts in Phase 1.** They require a different base model, a different backend or attention access that the server does not expose.
4. **Deterministic post is part of the pipeline, not an afterthought.** Crop, grade, palette pass and the 120 px check are code.
5. **The palette pass is a candidate technical lever, not an automatic win.** It should be a bounded search over color counts, scored against the existing rubric and the 120 px metrics, and off by default until the A/B shows no editorial regression.
6. **One image LLM call normally, one repair at most.** Stage 0 stays at three normal calls. No local visual QC agent.
7. **Content generation fails open, safety gates do not.** A failed LLM call never aborts the run; the fallback brief keeps the structure. A failed hard gate is still a failure.
8. **The new gate starts as a warning.** Calibrate `IMG_LEGIBLE_120` on real runs before it rejects candidates. Persist gate codes first. Once it is hard, an all-fail pool is a `StageError`, not an override.
9. **The rubric stays `score-v3` in Phase 1.** New metrics are warnings until they earn points in a later rubric bump. This keeps history comparisons valid.
10. **A/B against watch time, not only CTR.** Use the YouTube test and the history score together; report both technical and editorial effects.

## Open questions

- Does MOSS layout JSON survive `/v1/images/generations` with `<sd_cpp_extra_args>`, or does the native `/sdcpp/v1/img_gen` path work better?
- Does layout JSON work with `extra_images` references, or do the two conditioning paths conflict?
- Does MOSS respect a 16:9 layout as well as the official square examples?
- Does one character box plus a background caption beat two object boxes?
- How often does the 4B model produce a valid brief on the first try, and how often does the repair succeed?
- Does the deterministic palette pass improve the judge's `style` axis, or only the technical score?
- Which 120 px thresholds keep at least 90% of accepted runs while separating the worst decile?
- Does a MOSS control LoRA work through `sd.cpp` with a reference image, and what does it cost in VRAM and latency?
- Is 1280x720 enough for the channel, or should the final export be 1920x1080 or 3840x2160? YouTube recommends the larger sizes, but upsampling does not add detail.
- Should the channel ever use a deterministic title overlay, or stay text-free? The current policy is text-free; the schema leaves room but does not enable it.

## Evidence quality

| Claim | Source | Confidence |
| --- | --- | --- |
| ControlNet adds spatial control to diffusion | ControlNet paper, arXiv 2302.05543 | High |
| GLIGEN is grounded layout conditioning for SD 1.4/1.5 | GLIGEN paper and reference repo | High |
| BoxDiff is training-free but attention-based | BoxDiff paper, arXiv 2307.10816 | High |
| MOSS architecture (5B DiT, Qwen3.5 9B encoder, FLUX.2 VAE) | Upstream technical report and user guide | High that upstream says so; not locally verified |
| MOSS-Image documents JSON layout | Official MOSS-Image user guide; labelled experimental | High that it is documented, unknown locally |
| MOSS-Image runs on stable-diffusion.cpp | stable-diffusion.cpp MOSS guide and Unsloth guide | High |
| `sd-server` preserves MOSS layout JSON | Not documented | Low until the spike |
| Bbox transform arithmetic | This RFC, assuming the documented format | High for the arithmetic; server behavior unknown |
| RFC 0002 example numbers | RFC 0002, quoted in this RFC | High as a quotation; not re-measured here |
| Multi-agent layout planning improves compositional scores | coDrawAgents, DPG-Bench ablation | Medium-high, different domain |
| A VLM quality evaluator helps | T2I-Copilot | Medium, needs a VLM |
| Typed grammar plus measurable axes helps | Libretto | Medium, music domain |
| 120 px is the feed scale to design for | Industry guides and YouTube mobile behavior | Medium; calibrate locally |
| Palette pass improves the technical score | Estimated from RFC 0002 arithmetic; not measured in this worktree | Medium; unknown for editorial quality |
| Layout JSON improves bbox adherence from about 40% to about 80% | One informal public test | Low; spike required |
| Faces and text improve CTR | Vendor and marketing guides | Low; use as hypotheses, test with watch time |

## References

- ControlNet, Adding Conditional Control to Text-to-Image Diffusion Models: https://arxiv.org/abs/2302.05543
- GLIGEN, Open-Set Grounded Text-to-Image Generation: https://arxiv.org/abs/2301.07093
- BoxDiff, Text-to-Image Synthesis with Training-Free Box-Constrained Diffusion: https://arxiv.org/abs/2307.10816
- LayoutLLM-T2I: https://arxiv.org/abs/2308.05095
- coDrawAgents: https://arxiv.org/abs/2603.12829
- T2I-Copilot: https://arxiv.org/abs/2507.20536
- ComposerX: https://arxiv.org/abs/2404.18081
- CoComposer: https://arxiv.org/abs/2509.00132
- Libretto: https://arxiv.org/abs/2606.22708
- MOSS-Image repository: https://github.com/OpenMOSS/MOSS-Image
- MOSS-Image user guide: https://github.com/OpenMOSS/MOSS-Image/blob/main/USERGUIDE.md
- MOSS-Image technical report: https://arxiv.org/abs/2610.23374
- stable-diffusion.cpp: https://github.com/leejet/stable-diffusion.cpp
- stable-diffusion.cpp MOSS-Image guide: https://github.com/leejet/stable-diffusion.cpp/blob/master/docs/models/moss_image.md
- stable-diffusion.cpp server API: https://github.com/leejet/stable-diffusion.cpp/blob/master/examples/server/api.md
- stable-diffusion.cpp image preprocessing: https://github.com/leejet/stable-diffusion.cpp/blob/master/docs/guides/image_preprocessing.md
- MOSS-Image pose control LoRA card: https://huggingface.co/thedeoxen/MOSS-Image-pose-controlnet
- Regional Prompter: https://github.com/hako-mikan/sd-webui-regional-prompter
- ComfyUI ControlNet guide: https://docs.comfy.org/tutorials/controlnet/controlnet
- YouTube custom thumbnails: https://support.google.com/youtube/answer/72431?hl=en
- YouTube A/B test titles and thumbnails: https://support.google.com/youtube/answer/16391400?hl=en
- vidIQ thumbnail design tips: https://vidiq.com/blog/post/youtube-thumbnail-design-tips/
- Touhfa high-CTR thumbnail guide: https://touhfa.art/blog/thumbnails/high-ctr-thumbnails-guide/
- ThumbnailCreator focal points: https://www.thumbnailcreator.com/blog/ultimate-thumbnail-focal-points-guide
- LAION-Aesthetics: https://laion.ai/blog/laion-aesthetics/
- Improved aesthetic predictor: https://github.com/christophschuhmann/improved-aesthetic-predictor
- BRISQUE: https://live.ece.utexas.edu/publications/2012/TIP%20BRISQUE.pdf
- OpenCV object detection: https://docs.opencv.org/4.x/d5/d54/group__objdetect.html
- MediaPipe face landmarker: https://ai.google.dev/edge/mediapipe/solutions/vision/face_landmarker
- ffmpeg filters, `crop`, `scale`, `curves`, `eq`, `vignette`: https://ffmpeg.org/ffmpeg-filters.html
- RFC 0002, deterministic scoring and feedback loop: [0002](0002-deterministic-scoring.md)
- RFC 0001, adversary review and video assembly: [0001](0001-adversary-review.md)
