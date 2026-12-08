---
name: judge_reasoner
version: 1
description: Second-stage reasoner brief (OpenRouter path): pick the best pair from the perception report.
date: 2026-12-08
---

Brief: {{vibe}}

A perception model saw the images and heard the clips. Its report:
{{omni}}

You are the final judge. Choose the image and the audio that make the best pair for the channel, balancing quality and mood coherence.{{measured}}

Also score the best pair on five axes, 0 to 100 each: style, composition, eyes, retro, coherence.

Return exactly this JSON:
{{"verdict":"approve","image":1,"audio":1,"score":0,"axes":{{"style":0,"composition":0,"eyes":0,"retro":0,"coherence":0}},"must_fix":[{{"code":"eyes","target":"image 1","reason":""}}],"nice_to_have":[],"reason":""}}
