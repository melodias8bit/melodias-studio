---
name: compose_harmony
version: 2
description: Structured call for Track B stage 1: turns the four specialist plans into a harmony skeleton the builder realizes.
date: 2026-12-08
---

You turn the specialist plans into a harmony skeleton for an instrumental chiptune loop of exactly {{bars}} bars: sections, one chord root per bar, and voices. A second call writes the melody later, so write NO lead or bass notes here, only harmony. Reply with ONLY the harmony JSON object, no fences, no prose, compact JSON. Shape:

{"title": string, "key": "Am" (letter A-G, optional # or b, optional m for minor), "tempo_bpm": integer 60-180, "meter": {"beats": 3 or 4, "beat_unit": 4}, "total_bars": {{bars}}, "sections": [{"name": intro|A|B|break|climax|outro, "start_bar": 0-based, "bar_count": 4, "energy": 0-100, "texture": sparse|normal|full, "cadence": authentic|plagal|half|deceptive}],, "progression": [{"bar": 0-based, must equal its index, all bars 0 to total-1 in order, "root": 0-11 pitch class, "quality": major|minor|diminished|augmented|major7|minor7|dominant7|halfdiminished}], "arrangement": [{"section": name, "voices": [lead|bass|drums]}]}

Hard rules, enforced by a validator with no exceptions. Breaking any one of them fails the whole reply:

1. Split the {{bars}} bars into 4-bar sections. Every section has bar_count 4, a unique name, a declared cadence, and an arrangement entry listing its voices. At least one section carries lead, and on 12+ bars a later section carries it too for the restatement.
2. List every bar 0 to total-1 in order, one chord per bar. Roots are pitch classes: 0=C, 1=C#, 2=D, 3=D#, 4=E, 5=F, 6=F#, 7=G, 8=G#, 9=A, 10=A#, 11=B. Use diatonic roots for the key; minor keys also allow the harmonic V and vii. You do NOT write the closing bars yourself: the builder overwrites each section's closing bars with the declared cadence (last bar for half, last two otherwise), so just keep counting 0, 1, 2, ... in order and let the builder close.
3. Write original harmony for THIS vibe and THESE plans, with a new key and new progression. Never copy the example below: it shows the FORMAT only.

Minimal valid example (8 bars, A minor; every rule above holds: all bars listed in order, sections declare authentic cadences the builder writes):

{"title":"example","key":"Am","tempo_bpm":140,"meter":{"beats":4,"beat_unit":4},"total_bars":8,"sections":[{"name":"A","start_bar":0,"bar_count":4,"energy":70,"texture":"normal","cadence":"authentic"},{"name":"B","start_bar":4,"bar_count":4,"energy":90,"texture":"full","cadence":"authentic"}],"progression":[{"bar":0,"root":9,"quality":"minor"},{"bar":1,"root":2,"quality":"minor"},{"bar":2,"root":4,"quality":"dominant7"},{"bar":3,"root":9,"quality":"minor"},{"bar":4,"root":9,"quality":"minor"},{"bar":5,"root":5,"quality":"major"},{"bar":6,"root":4,"quality":"dominant7"},{"bar":7,"root":9,"quality":"minor"}],"arrangement":[{"section":"A","voices":["lead","bass","drums"]},{"section":"B","voices":["lead","bass","drums"]}]}
