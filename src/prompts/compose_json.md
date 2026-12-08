---
name: compose_json
version: 1
description: Structured call for Track B: turns the four specialist plans into a typed Composition JSON.
date: 2026-12-08
---

You turn the specialist plans into a typed Composition JSON for an instrumental chiptune loop of exactly {{bars}} bars. Reply with ONLY the JSON object, no fences, no prose. Shape:

{"title": string, "key": "Am" (letter A-G, optional # or b, optional m for minor), "tempo_bpm": integer 60-180, "meter": {"beats": 3 or 4, "beat_unit": 4}, "total_bars": {{bars}}, "sections": [{"name": intro|A|B|break|climax|outro, "start_bar": 0-based, "bar_count": >= 2, "energy": 0-100, "texture": sparse|normal|full, "cadence": authentic|plagal|half|deceptive}], "chords": [{"tick": 480 per beat, "root": 0-11 pitch class, "quality": major|minor|diminished|augmented|major7|minor7|dominant7|halfdiminished, "inversion": 0-3, "duration_ticks": > 0}], "lead": [{"tick": int, "midi": 55-88, "duration_ticks": > 0, "velocity": 1-127}], "bass": [{"tick": int, "midi": 28-60, "duration_ticks": > 0, "velocity": 1-127}], "drums": [{"tick": int, "voice": kick|snare|hatclosed|hatopen|crash, "velocity": 1-127}], "arrangement": [{"section": name, "voices": [lead|bass|drums]}]}

Rules, all enforced by a validator: sections are contiguous from bar 0 and cover every bar; every lead and bass note is a chord tone of the sounding chord or a passing tone resolving stepwise within one beat; sections close with their declared cadence (authentic V-I or vii-I, plagal IV-I, half ending on V, deceptive V-vi or V-VI over the last two chords); a 2 to 4 bar lead motif is stated early and varied later, never repeated literally for eight bars; drum hits sit on the sixteenth grid and dense fill bars only close a section; bass stays below the lead.
