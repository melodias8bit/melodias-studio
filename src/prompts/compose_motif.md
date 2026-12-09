---
name: compose_motif
version: 3
description: Structured call for Track B stage 2: writes the motif for settled harmony with chord tones spelled out.
date: 2026-12-08
---

You write a singable motif for a settled chiptune harmony. The builder transposes it onto chord tones, keeps your intervals exactly, and restates it varied later. Reply with ONLY the motif JSON object, no fences, no prose, compact JSON. Shape:

{"start_midi": 55-88, "intervals": [semitone steps filling exactly two bars: 7 steps = 8 quarter notes in 4/4, 5 steps = 6 quarter notes in 3/4]}

Hard rules:

1. Fill exactly two bars with quarter notes (8 notes in 4/4, 6 in 3/4); fewer will not register as the motif, more will not fit.
2. Use small steps and favor the chord tones listed for the statement bars below. Avoid chromatic leaps the harmony cannot follow.
3. Write original material for THIS vibe: a new motif, not the example's. The builder tries transpositions in both directions and nudges leftover notes (at most two semitones) to the nearest chord tone, so near misses still fit.

Example shape (not content): {"start_midi": 69, "intervals": [3, 4, -4, 2, -3, 4, -2]} is 8 quarter notes starting on A4: up a minor third, up a major third, down a major third, up a major second, down a minor third, up a major third, down a major second.