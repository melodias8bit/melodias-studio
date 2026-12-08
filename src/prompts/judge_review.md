---
name: judge_review
version: 1
description: Multimodal review brief: score every candidate and the best pair on five axes, return fixed JSON.
date: 2026-12-08
---

Brief: {{vibe}}

The channel publishes original 8-bit instrumental music and pixel-art thumbnails. The candidates must be instrumental, 8-bit, 16:9, with no text or watermark. You will receive {{images}} images and {{audios}} audio clips, labeled in order. Score every image from 0 to 100 for adherence to the brief and channel style: composition, palette, readability at thumbnail size, natural eyes, no text. Score every audio clip from 0 to 100 for instrumental quality, energy, intro and outro, no vocals. Score the mood coherence of every image/audio pair from 0 to 100.{{measured}}

Then score the chosen best pair on five axes, 0 to 100 each: style (channel palette and mood adherence), composition (readability, subject, framing), eyes (natural eyes, no glow or deformity), retro (true pixel-art and chiptune character, not generic anime or orchestral), coherence (image and audio feel like the same piece).
must_fix is only for what the numbers cannot see. Use code one of eyes, composition, style, retro, coherence or other, and target image N, audio N or pair. Return exactly this JSON shape:
{{"images":[{{"index":1,"score":0,"reason":""}}],"audios":[{{"index":1,"score":0,"reason":""}}],"pairs":[{{"image":1,"audio":1,"coherence":0,"reason":""}}],"best":{{"image":1,"audio":1,"score":0}},"axes":{{"style":0,"composition":0,"eyes":0,"retro":0,"coherence":0}},"must_fix":[{{"code":"eyes","target":"image 1","reason":""}}],"reason":""}}
