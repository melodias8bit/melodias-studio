# RFCs

Design documents for work that is bigger than one change. An RFC describes the intended behavior; the code and the user docs describe what exists today. Status values: `proposed`, `accepted`, `partly implemented`, `implemented`, `rejected`.

| RFC | Status | Summary |
| --- | --- | --- |
| [0001](0001-adversary-review.md) | partly implemented | Candidate pools, hard gates (incl. `GATE_BAND`/`GATE_RAMP`), the cloud judge with editorial axes, the retry loop and video assembly exist. CLIP/CLAP critics, seam splicing, stable-tempo and vocal gates do not; `REVIEW_ROUNDS`/`REVIEW_THRESHOLD` were never built as specified. |
| [0002](0002-deterministic-scoring.md) | implemented | Technical and editorial score (`score-v3`), `melodias score`, the SQLite history, the read-only dashboard, the CSV static export and the deterministic retry loop exist. |
| [0003](0003-nes-chiptune-composer-agent.md) | rejected | NES cover and compose modes on FamiStudio. Cover died with chip (#91); compose was realized differently under 0004 Track B with a CPU synth. Do not implement from this document. |
| [0004](0004-separated-music-agents.md) | implemented | Separated music responsibilities: Harmony, Melody, Rhythm and Production agents over ACE-Step. Track A plus Track B phases 2 and 3 are in the pipeline; phase 4 (knowledge base) only if usage justifies it. |
| [0005](0005-structured-thumbnail-pipeline.md) | proposed | A typed thumbnail brief, a spike-gated MOSS JSON layout, deterministic post and a no-GPU 120 px readability gate. Research only; no code yet. |

The split between deterministic and editorial scoring in 0002 depends on the judge from 0001 and replaces its single opaque score. 0003 reuses the 0002 rubric for the technical audio checks and does not change the channel pipeline.
