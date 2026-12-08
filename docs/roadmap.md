# Roadmap

- [x] Candidate pools, review screen, cloud judge and video assembly, with Remotion by default ([RFC 0001](rfcs/0001-adversary-review.md)).
- [x] Local hard gates and the assembly preset agent for the review ([RFC 0001](rfcs/0001-adversary-review.md)).
- [x] Deterministic score, findings, history database and retry loop ([RFC 0002](rfcs/0002-deterministic-scoring.md)); the five editorial axes and their weights are implemented under `score-v3`.
- [x] Static history export to a self-contained page (`melodias export` over CSV).
- [x] Structured thumbnail pipeline research (RFC 0005, spike-gated, no code yet).
- [x] Generate without a reference track, from the vibe alone (ACE-Step without `reference_audio`).
- [ ] Cancel a run in progress and retry a single stage.
- [ ] Read the video title to name the output folder instead of the vibe.
- [ ] Write the video entry straight into the channel content repo.
- [ ] Compare two takes side by side before picking one.
