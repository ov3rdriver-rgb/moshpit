# How Mosh Pro animates stills (behaviour notes)

Observed by using Mosh Pro on this machine (2026-10-22). These notes cover its behaviour only. No code was read or copied. PhotoMosh Pro wasn't examined because it asks for a licence key on launch.

## The model

- A still loads as a **looping clip**. Its length is the export Duration (default 4 s at 30 fps), and the play bar loops it. Every effect re-renders each frame against loop time.
- **Every numeric setting has its own animator** (the small wave button next to its value). Opening it shows:
  - **Type:** linear, sine, bounce, step, noise, rand, const, audio, midi, keys.
  - **Speed:** 0.25, 0.5, 1, 2, 4 or 8 cycles per loop, so motion always loops seamlessly.
  - **Loop** (on/off), **Min**, **Max** (the range it sweeps, 0–1 of the setting's range), **Chance** (probability a step or rand changes), **Start** and **End** (the part of the loop it's active in).
- **BPM** (Settings > General, with a tap button) syncs the speeds to tempo.
- **Audio** (Settings > Audio): a file or mic input with gain and smoothing, as an animator type.
- Temporal effects (Data Mosh, Feedback, Optical Flow) do nothing on an un-animated still. They smear the motion that animated effects earlier in the chain create, for example Transform with a sine on position, then Data Mosh.

## What Moshpit already has

- Curve automation clips are the equivalent of `keys`, and audio-driven clips the equivalent of `audio`. Seed modes (every frame, every N, beat, bar, onset) cover part of `rand` and `step`.

## Gaps

1. A per-setting **LFO animator** (linear, sine, bounce, step, noise, rand, const) with speed in cycles per loop or per beat or bar, min, max, chance and an active window. It has to be deterministic: a function of frame index and seed, never wall-clock time.
2. **A still as a looping clip:** stills already sit on the timeline, so the animator's cycle can be based on the clip's length or on beats.
3. **Temporal effects** (feedback, flow-based datamosh), already planned in M4c, so stills animated by LFOs can be smeared.
