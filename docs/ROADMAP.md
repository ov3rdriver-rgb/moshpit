# Moshpit roadmap

Work the milestones in order. Each one ends with a running app, passing tests, the checklist below ticked, and an entry in `docs/CHANGELOG.md`.

Each milestone also ends with a short **polish pass**: work through the open items in `docs/BACKLOG.md` that belong to what was just built, using the app hands-on. Small issues found along the way are fixed immediately with a regression test.

## M0: Engine port and parity harness
- [x] Monorepo set up: pnpm workspaces, TypeScript strict, Vitest, ESLint, Prettier.
- [x] Playwright script that loads `prototype/moshpit.html`, injects fixed test images, sets each effect alone with default params and seed 4417, and saves golden PNGs to `packages/engine/test/goldens/`.
- [x] Every effect and base-mix mode ported to `packages/engine` behind the `defineEffect` schema. Pure CPU for now.
- [x] Golden tests pass within tolerance (pixel-mean-delta < 1.5 and SSIM > 0.97). Any intentional deviation is listed in DECISIONS.md.
- [x] The prototype's recipes and preset JSON (v1) load into the engine model.

## M1: Desktop app with stills parity
- [x] Electron shell with the prototype's UI rebuilt in React: sources, base mix, chain, monitor, seed, variations, resample (add / replace all / replace #1), recipes, presets, background, aspect, long side.
- [x] UI panels generated from the effect schemas.
- [x] Rendering runs in a worker pool, and the UI never blocks.
- [x] Native open and save of `.mosh` projects. PNG export up to 8K with alpha.
- [x] Undo and redo for every edit.
- [x] Packaged builds for macOS (arm64 and x64) and Windows x64. Windows x64 is built and smoke-tested locally. The macOS builds are set up in CI (`.github/workflows/desktop.yml`) but have **not yet run**, because the repo has no GitHub remote yet.

## M2: Video in, video out
- [x] Bundled LGPL ffmpeg. Video import with probe, thumbnails and an optional proxy transcode. Windows uses a pinned BtbN win64-lgpl build. macOS builds ffmpeg from source in CI, which **has not run yet** (no GitHub remote).
- [x] Single-comp playback of one video clip through the chain, with transport, scrubbing, loop region and proxy resolution.
- [x] Seed modes per effect instance (fixed, every frame, every N frames).
- [x] Export: PNG sequence, ProRes 4444, H.264, VP9 with alpha, GIF. Background export queue with progress and cancel.
- [x] Audio passthrough on export.

## M3: Timeline
- [x] Tracks and clips: move, trim, split, slip; track blend, opacity, mute and solo.
- [x] Multi-source clips: the base mix works with video sources, each with its own in-point.
- [x] Nested comps as sources. Resample a frame or range into a new media item.
- [x] Snapping to frames and markers. Tempo map set manually (BPM and offset) with bar and beat snapping.

## M3.1: Clips and the media bin (added after M3 hands-on use)
- [x] Two kinds of clip: media clips (one source and a chain, like an editor) and mosh clips (containers: several sources, a base mix and a chain).
- [x] Mosh clips can take the composite of the tracks below as a source (a moshing adjustment layer).
- [x] Combine clips into a mosh clip (Ctrl/Cmd+G), break a mosh clip apart, turn a media clip into a mosh clip.
- [x] Media bin: imports land in the bin; drag items (or files from Explorer) onto a track, or double-click to place at the playhead.
- [x] Editing: copy/paste, duplicate (Ctrl/Cmd+D), ripple delete (Shift+Delete), close gap, insert drops (Alt), multi-select, new tracks above the current one, track height.
- [x] Project format v4 with a migration (existing clips become mosh clips and render unchanged).

## M4: Audio, automation and temporal effects (split into three parts)

### M4a: Audio
- [x] Audio tracks per comp (any number, for stems), holding audio clips from audio files or videos' sound: move, trim, split, slip, gain, mute, solo, waveforms.
- [x] Playback mixes the audio tracks in sync with the picture (audio clock leads), with scrub snippets.
- [x] Export soundtrack: the audio tracks mixed, the first video's own sound, or none.
- [x] Offline analysis per audio file (level, 8 bands, flux, onsets, tempo), cached; Detect sets BPM and offset.

### M4b: Automation clips
- [x] Automation clips (FL Studio style) on automation tracks, targeting any animatable param: curve editor (linear, hold, curved with tension), beat-snapped points, tempo-synced presets, linked copies. (Covers "keyframes on any animatable param".)
- [x] Audio-driven automation clips from the M4a analysis (level, band, onsets) with gain, attack, release and invert. Several clips on one param add, then clamp. A mod list shows every routing.
- [x] Right-click any slider to create an automation clip; automated sliders are marked and show their live value.
- [x] Seed modes: every beat or bar, and on onset.

### M4c: Temporal effects and triggers
- [x] LFO animators on every animatable setting (the wave button), as in Mosh Pro, so stills animate. Added ahead of M4c on request; see DECISIONS.
- [x] Temporal plumbing (`ctx.history`), Feedback and Datamosh bleed (block-matched motion carrying the previous output), plus Transform and Wave to make stills move.
- [ ] Temporal effects: datamosh "simulated" with optical flow and previous-frame feedback; echo frame-buffer feedback; tracker persistent IDs and trails.
- [x] Triggers can reseed, toggle an effect, load a recipe or resample. Sources: audio onsets, beats, bars and markers, plus a gate action. MIDI and OSC sources come with their inputs in M7.

## M5: GPU and performance
- [x] WebGL2 path for the GPU-suitable effects in the ARCHITECTURE.md split. Frames stay on the GPU between GPU effects. Ported: RGB split, slice shift, mirror/kaleido, crush, grain/scanlines, plus Transform and Wave. Still on Canvas 2D: echo, base mixes and track compositing (they're draw calls, not per-pixel loops, and were never the bottleneck in the profiles).
- [x] Per-stage frame cache, plus a bench script reporting fps against the budgets in ARCHITECTURE.md.
- [x] Budgets met, or the gaps documented with profiles. All met on an RTX 3060 laptop; see the M5 CHANGELOG entry.

## M6: Vision upgrades
- [x] MediaPipe Face Landmarker (478-point mesh) as a tracker mesh source and as a face-glitch region.
- [x] Segmentation model as a cut-out key mode, with temporal matte smoothing.
- [x] Codec datamosh clip operation through ffmpeg (I-frame removal and splice), reproducible from its params.

## M6.5: Node graph ("graph of stacks")
Added on request before M7; the design is in DECISIONS.md.
- [x] A clip (and a comp's final chain) can be a graph. Node types: Source, Base mix, Stack (an effect chain), Blend, Key (alpha or luma matte), Delay (an input N frames ago) and Output. A clip without a graph renders exactly as before.
- [x] Nodes are an add-on: "Open as nodes" wraps a clip in a graph whose linked nodes read its sources, base mix and chain (still edited in the rack), without changing a pixel. "Remove graph" takes it off once no extra nodes are left.
- [x] Effects with a source param read the Stack node's extra input ports.
- [x] Automation, LFO animators, triggers, seeds, the stage cache and temporal history all work on effects inside graphs.
- [x] Commands: node.add, node.remove, node.connect, node.disconnect, node.move, node.set, clip.toGraph and clip.toStack, with undo.
- [x] A node editor (hand-built, as a tab in the monitor area): drag nodes, drag wires between ports, select a Stack node to edit its chain in the rack.

## M7: Automation surfaces and performance mode (split into four parts)

### M7a: Command line
- [x] CLI: `render`, `batch` (recipe × folder × N variations), `variations`, and watch mode (re-renders when the project or its media change).

### M7b: Control API and MCP
- [x] WebSocket JSON-RPC control API (`setParam`, `trigger`, `loadRecipe`, `render`), plus every project command.
- [x] MCP server on top of it, its tools generated from the command registry.

### M7c: MIDI and OSC
- [x] MIDI-learn on any control. OSC input mapping. MIDI notes and OSC messages as trigger sources.

### M7d: Performance mode
- [x] Performance mode: fullscreen output window, live camera and capture input, live audio analysis, recipe switching on triggers.
- [x] Later: Syphon and Spout output, and new effects from SPEC.md section 3 (slit-scan, motion-vector visualiser, stutter, flow sort). Syphon is untested until macOS CI runs.
