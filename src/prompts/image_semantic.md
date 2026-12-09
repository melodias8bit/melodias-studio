---
name: image_semantic
version: 1
description: Images-only semantic gate: catches subject, anatomy and spatial defects the deterministic image rubric cannot see.
date: 2026-12-08
---

Brief: {{vibe}}

Image prompt used for generation:
{{prompt}}

You will receive {{images}} generated thumbnails, labeled in order. Inspect only visible scene correctness. Pixel-art style, limited palette, stylization and minor asymmetry are not defects.

Mark an image as passing only when it has no major semantic defect. Fail it when any of these is visibly true:

- the requested subject count or main scene elements are missing, duplicated or merged;
- bodies or limbs are fused, pass through solid objects, or are severely deformed;
- hands or fingers are visibly broken, extra or malformed enough to distract at thumbnail size;
- a central object or structure is in an impossible position, cuts through a head or body, or overwhelms the subject;
- subjects that should be separated overlap or occupy the wrong side of a divider or boundary;
- a hand and prop appear meant to touch but visibly miss, or a prop floats ambiguously beside a hand;
- eyes are deformed, missing or unnatural.

Use only these defect codes: subject_count, separation, anatomy, object_position, interaction, eyes, text, other. Return exactly this JSON shape:
{{"images":[{{"index":1,"pass":true,"defects":[],"reason":""}}]}}
