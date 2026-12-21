# Changelog

## Prototype (2026-10-22)

Single-file browser prototype in prototype/moshpit.html. This is the reference behaviour for M0 parity.

## M0: Engine port and parity harness (2026-10-22)

- pnpm monorepo (TypeScript 5.9 strict, Vitest 5 browser mode, ESLint, Prettier). `packages/engine` holds all 15 prototype effects and all 6 base-mix modes behind `defineEffect` and typed param schemas (`num`/`enumP`/`bool`/`color`/`text`/`source`, with `animatable` and `visibleWhen`).
- `pnpm goldens` drives the prototype in headless Chromium and writes 44 goldens: every effect alone, every base-mix mode, 18 extra mode cases and all 6 recipes, at seed 4417 and 512px. It also writes the prototype's param schemas.
- Golden parity: 42 of 44 cases are pixel-exact. Face swap and face ghost are within 0.02 mean delta (canvas resampling), and every case has SSIM of 0.999 or better. The engine's schemas match the prototype's (keys, kinds, defaults, ranges, options). Total: 67 tests passing.
- v1 presets and recipes import into the engine's `Still` model, with legacy seed keys so they render the same as in the prototype.
- Bench (`pnpm bench`, this laptop): the default chain at 1024px takes about 158 ms against the 120 ms budget. About 25 ms of every render is source fitting and canvas readback, which the per-stage cache (M5) removes. The gap is left open until M5, as the roadmap plans.

## M1: Desktop app with stills parity (2026-10-22)

- `apps/desktop`: Electron 45 + electron-vite + React 19 + Zustand, with sandboxed, context-isolated renderers and a typed preload bridge. The prototype's UI is rebuilt: sources (add, drop, paste, reorder, remove, relink), base mix, effect chain, monitor with colour picking, seed and reseed (R), variations (6 seeds), resample (S) with add / replace all / replace #1, recipes, presets, background, aspect and long side. There are also native menus and keyboard shortcuts.
- Every param control is generated from the engine schemas (`components/Params.tsx`), including base mix and `visibleWhen`.
- Rendering runs in a worker pool (cores − 1, at most 6). Previews skip ahead of other jobs, only the newest pending preview is kept, and they render at half size while a slider is dragged. The worst UI frame gap during a 2048px render is about 6 ms.
- `.mosh` project v1 with a migration registry, relative media paths and content hashes, plus native open, save and save-as, a dirty-state title and a close prompt, recent documents, and the `.mosh` file association. PNG export goes up to 8192px with alpha.
- Undo and redo cover every document edit. A slider drag or a typing burst is one step, and history is limited to 200 steps.
- The Windows x64 NSIS installer and portable exe are built and smoke-tested here. The macOS arm64 and x64 builds are set up in GitHub Actions but haven't run yet, because there's no remote. Nothing is code-signed.
- Tests: 19 desktop tests (project format, paths, undo and edits in Node, the worker pool in Chromium), an Electron smoke test (`pnpm e2e`), and the 67 engine tests, all passing.

## M2: Video in, video out (2026-10-22)
- A bundled LGPL ffmpeg (`pnpm ffmpeg` fetches or builds it). `packages/media` wraps probe, quick hash, frame-accurate RGBA decode streams, single-frame decode, filmstrips, MJPEG proxies and an encoder fed raw frames with backpressure. 11 tests run against generated clips.
- Video import by dialog or drop: probed in main, with a filmstrip and a background proxy. The first video sets the comp's fps and length. A comp with no video can be given a length too.
- Player: play/pause (Space), frame step (←/→), timecode, a scrub bar with filmstrip, a loop region (I/O), preview resolution (full, 1/2, 1/4) and a dropped-frame counter. Frames render ahead across the worker pool in a 'play' lane that sits between preview and batch jobs.
- Seed modes per effect (fixed, every frame, every N frames) through `seedIndexFor` in the engine. Golden tests are unchanged.
- Background export queue: PNG sequence, ProRes 4444 (alpha), H.264 (OS encoder), VP9 (alpha) and GIF (1-bit alpha), with progress, time left and cancel. Exports cover the loop region or the whole comp, and pass the video's audio through.
- Project format v2 with a v1→v2 migration. Help → Third-Party Licences shows the ffmpeg licence and build.
- Fixed: leftover prototype HTML in `styles.css` was swallowing the app's full-height rule, and Space on a focused button toggled playback twice.
- Bench (`pnpm bench:video`, this laptop, CPU path): 1/2 preview at about 29 fps for both a light chain (budget 30) and the default chain (budget 12). A final 1600px H.264 render of the default chain took 1.94× real time (budget ≤ 2×).
- Tests: engine 70, media 11, desktop 22, plus `pnpm e2e` (stills smoke test and video: import, scrub, play, seed modes, every export format probed). Everything passes in dev and against the packaged Windows build. macOS video is unverified until CI runs.

## M3: Timeline (2026-10-22)
- **Command layer:** a new `packages/project` package holds the project model, the `.mosh` v3 format (migrating v1 and v2 files), tempo and snapping maths, and 35 named commands with typed argument schemas (comps, tracks, clips, sources, effects, params, recipes, presets, tempo, markers). The app's undo history wraps it, and it's ready for the CLI, JSON-RPC and MCP adapters in M7.
- **Engine:** `renderComp` composites tracks (blend, opacity, mute, solo), renders nested comps recursively, and runs a comp's final chain. `framesNeeded` lists the video frames a render will need, so the host can decode them first. Six new tests, including a one-clip comp matching the M2 still render pixel for pixel.
- **Timeline UI:**
  - A ruler with bars or beats, markers (M) and the loop region.
  - Tracks with name, blend, opacity, mute/solo and reorder.
  - Clips you drag to move (also between tracks), trim from either edge, slip (Alt-drag), split (Ctrl/Cmd+K) and delete.
  - Snapping to frames, beats or bars (N). Tempo set by BPM, offset and time signature, with tap tempo.
  - Comp switcher with new and duplicate.
- **Rack:** Clip and Comp tabs. Clips can hold several videos and comps as sources, each with its own in-point. The Comp tab has settings and a final chain.
- **Resample range:** the loop becomes a new ProRes 4444 video source, recorded so it can be remade and copied next to the project on save.
- **Playback and export** now render whole comps. Each distinct use of a video gets its own buffered stream.
- **Tests:** engine 76, media 11, project 14, desktop 9. `pnpm e2e` now runs the stills, video and timeline suites (build two tracks, trim, move onto a beat, slip, undo/redo, split, blend, marker, nested comp, range resample, export and check the frame count, save, reopen). All of them pass in dev and against the packaged Windows build.
- **Bench** (`pnpm bench:video`): 1/2 preview about 30 fps on a light chain (budget 30) and about 28 fps on the default chain (budget 12). A final 1600px H.264 render took 1.87× real time. These numbers are for one video stream; multi-track playback hasn't been benched yet.

## M3.1: Clips and the media bin (2026-10-22)
- **Two kinds of clip:** media clips (one source and a chain, like an editor) and mosh clips (the container: several sources, a base mix and a chain). Mosh clips can use the **tracks below** as a source, which makes them a moshing adjustment layer. **+ Mosh** adds one over the loop region or from the playhead.
- **Combine** selected clips into a mosh clip (Ctrl/Cmd+G), **Break apart** a mosh clip into media clips on stacked tracks, and **Make mosh clip** from a media clip.
- **Media bin** (rack tab "Media"): every imported item and comp, with thumbnails, durations, a usage count and relink. Drag items or files from Explorer onto a track (Alt to insert), or double-click to place at the playhead. Drop onto a mosh clip's sources to add them there.
- **Editing:** multi-select (Ctrl/Cmd/Shift-click), copy/paste, duplicate (Ctrl/Cmd+D), ripple delete (Shift+Delete), close gap, overwrite that splits the clip it lands inside, new tracks above the current track, and track height.
- **Tooltips:** every effect, effect parameter and base-mix setting has a one-line description (`EFFECT_HELP` and `PARAM_HELP` in the engine, enforced by a test). Every button, dropdown and slider in the app has a tooltip (sliders also show their range and current value), checked by the timeline e2e test.
- **New commands:** `clip.addMedia`, `clip.combine`, `clip.breakApart`, `clip.convert`, `clip.duplicate`, `clip.paste`, `clip.rippleDelete`, `gap.close` and `media.remove`, plus the `{below: true}` source. Project format v4, migrating v3.
- **Fixed:** playback froze when a clip ran past the end of its video (it now holds the last frame, as intended), and playback cancels renders for frames that are already late, so the render queue can't back up.
- **Fixed:** inserting into a track pushed the split-off tail twice, an overwrite inside a clip dropped its tail, and clips trimmed from the front by an overwrite didn't move their content.
- **Tests:** engine 78, project 21, media 11, desktop 9. The timeline e2e test now covers bin drag-and-drop, double-click placement, combine, break apart and undo, copy/duplicate/ripple delete, and + Mosh. All three e2e suites pass.

## M4a: Audio (2026-10-22)
- **Audio tracks for stems:** any number per comp, each with audio clips from audio files (WAV, MP3, FLAC, AIFF, M4A, AAC, OGG, Opus) or a video's sound. Drag from the bin or Explorer onto an audio track. Move, trim, split (Ctrl/Cmd+K) and slip (Alt-drag), with clip and track gain, mute and solo. Waveforms are drawn on the clips. A still comp takes the length of the first audio placed on it.
- **Playback** mixes the audio tracks through Web Audio, locked to the playhead (the audio clock leads), with short snippets while scrubbing, and seamless looping. Changing mute, solo or gain while playing updates the mix.
- **Export soundtrack:** the audio tracks mixed down (default), the first video's own sound, or none.
- **Analysis** per file, cached: level, 8 frequency bands, spectral flux, onsets and tempo. **Detect** sets BPM and offset from the selected (or first) audio clip. The data is ready for audio-driven automation in M4b.
- **Fixed:** projects with audio files tried to decode them as images for rendering. The bin's usage count now includes audio clips.
- **Tests:** media 14 (tempo and onsets on a click track, FLAC playback copy, two-stem mixdown), project 23 (audio commands, v4 migration). The new audio e2e test checks two stems on two tracks, waveforms, Detect (128 BPM), playback on the audio clock, mute, an H.264 export (kick present, muted hats 42 dB down), and save/reopen. All four e2e suites pass.

## M4b: Automation clips (2026-10-22)
- **Automate anything by right-clicking a slider, dropdown or checkbox:** "Automate with a curve" or "Automate from audio". The new clip lands on its own automation track, spanning the loop, the setting's clip or the whole comp.
- **Curve clips (FL Studio style):** drawn as their curve on the timeline. Double-click to open the curve editor: click to add a point, drag to move (snaps to quarter beats), double-click to delete. Points have linear, curve (with tension) or hold segments.
  - **Presets:** flat, ramps, sine, triangle, square, saw and random steps, cycling every 1/4 beat up to 4 bars, or once over the clip.
  - **Linked copies** share one curve; **Make unique** splits one off.
  - Clips move, trim (the curve stays in place), split, copy and delete like any clip.
- **Audio clips** follow an audio track's level, onsets, spectral flux or one of 8 bands, with amount (±), attack, release and invert. Several clips on one setting add up and clamp.
- **Automated settings are marked** in the rack and show their value at the playhead. The **Comp tab lists every automation routing**.
- **Seed modes** gain "every beat", "every bar" and "on onset".
- **Automation renders everywhere:** preview, playback, nested comps and exports. Workers receive the audio analysis they need.
- **Resizable layout:** a drag bar above the transport sizes the track area against the monitor, and each track (picture, automation or audio) resizes from the bottom edge of its header. Double-click either to reset. Sizes are remembered between sessions.
- **Fixed during the work:** a selector that returned a new array on each read sent React into an update loop, and selecting an automation clip hid the effect chain.
- **Tests:** engine 86 (curves, looping, enums and bools, followers, clamping, beat and onset seeds, a render that follows a curve), project 27 (automation commands, linked patterns, comp duplicates re-targeting automation, v5 migration). The new automation e2e test covers right-click automate, the curve editor (add and delete points, a preset), the live value going from -120 to 116 with the render changing, a linked copy, onset-driven grain (0.37 on a beat vs 0.14 between beats), every-beat seeds, the mod list, and save/reopen. All five e2e suites pass.

## Editing tools, Resolve style (2026-10-22)

- Timeline tools: Selection (A), Trim (T) and Blade (B). With Trim, edges ripple-trim (later clips follow), Alt+edge rolls the edit point, the top half slips and the bottom half slides between neighbours.
- New commands: `clip.rippleTrim`, `clip.roll`, `clip.slide`, `clips.nudge`, `clip.set` (enable/disable, colour) and `clip.replace`. Tracks can be locked.
- Keys: J/K/L shuttle (L/J again doubles up to 8×, reverse plays without audio), `,`/`.` nudge (Shift ×5), Up/Down edit points, Y select forward (Alt: all tracks), D enable/disable, Shift+Z fit, F9 insert, F10 overwrite, F11 replace, F12 place on top, Shift+F12 append from the selected bin item.
- Right-click clip menu: split, copy, duplicate, enable, delete, ripple delete, mosh/break apart, combine, and 16 clip colours. Context menus stay inside the window.
- Tests: editing unit tests in `packages/project` and a new `e2e/editing.mjs`.
- Info view (bottom left, as in Ableton): explains whatever the pointer is over, using its tooltip text ("Name: what it does" shows as a heading and a description). Press ? or click its header to show or hide it; the choice is remembered.

## Animating stills (2026-10-22)

- LFO animators, modelled on how Mosh Pro behaves (notes in docs/reference/mosh-pro-animation.md). Every animatable setting has a ∿ button. It adds an animator with a shape (sine, triangle, saw, ramp down, square, step, noise, random), a speed per clip, beat, bar or second, a min/max sweep, phase, chance and a from/to window. New `param.animate` command.
- New effects: Transform (move, zoom, rotate, wrap) and Wave (sine displacement) to make stills move, plus two temporal effects. Feedback lays the last output, zoomed, turned and drifted, over each frame. Datamosh bleed drags the previous output along the new frame's block-matched motion, with a refresh chance.
- Temporal effects read earlier frames through `ctx.history`, which re-renders the clip (or the comp, for a final chain) at those frames, memoised per render. Video frames that far back are decoded automatically.
- Tests: LFO and temporal engine tests (determinism, history, video needs), `param.animate` project tests, and `e2e/animate.mjs`.
- The transport always shows, even on a one-frame (still) comp. Play on a still makes it 4 seconds long (one undo step), as Mosh Pro does, so animators and feedback can play.

## M4c: Triggers (2026-10-22)

- Triggers on the Comp tab fire on audio onsets (per track), beats, bars or markers, with "every Nth" and a seeded chance. Actions: reseed an effect, toggle it, gate it (on for N frames after each hit), step a clip through a list of recipes, or resample the clip's output at the hit back into itself as a source.
- `trigger.add`, `trigger.set` and `trigger.remove` commands. Triggers are an optional `comp.triggers` list, so no format bump.
- Tests: trigger hits, each action, a deterministic resample render, the commands, and trigger steps in `e2e/animate.mjs`.

## M5: GPU and performance (2026-10-22)

- WebGL2 in every render worker. RGB split, slice shift, mirror/kaleido, crush, grain/scanlines, Transform and Wave have shaders. Runs of GPU effects stay on the GPU and are read back once. Each one is tested against its CPU version within a tolerance. Small differences between machines are accepted (DECISIONS.md).
- A per-stage cache in each worker (2 GB in total). Editing a later effect doesn't re-run the earlier ones or the source fit and mix. Temporal effects take their history from it, and playback of temporal comps pins runs of 4 frames to one worker. Datamosh bleed memoises its motion search by frame content and copies whole block rows.
- Benchmarks:
  - `pnpm bench` now also covers 1920, GPU chains, cached edits and temporal playback.
  - `pnpm bench:video` reports steady-state fps, worker ms per frame and cache hit rate, adds full-res and temporal cases, and logs the GPU.
- Results on an RTX 3060 laptop (`pnpm bench:video`; the engine bench uses software WebGL, so its GPU numbers aren't meaningful):
  - 1/2 preview, GPU-suitable chain: 30 fps, 0 dropped, 6 ms a frame in a worker (budget 30 fps). Full preview: 30 fps, 22 ms.
  - 1/2 preview, default chain: 30 fps, 0 dropped, 30 ms a frame (budget 12 fps).
  - Feedback and Datamosh bleed (memory 8) on video at 1/2: 30 fps, about 80 ms a frame across workers, about 68% cache hits.
  - Final 1600px H.264 of the default chain: 1.3–1.4× real time (budget 2×; was 1.70×).
  - Still at 1024, default chain: 103 ms (budget 120). Editing the last effect with a warm cache: 20 ms.
- Remaining cost: about 20 ms (1024) to 59 ms (1920) of source fitting and base mixing on every uncached render, which the cache skips for stills and edits. Video playback is capped by the comp's own frame rate, not by rendering.

## M6: Vision upgrades (2026-10-23)

- **Codec datamosh** (`@moshpit/media` `codecMosh`), on a video clip's right-click menu:
  - "Drop keyframes" re-encodes the clip to MPEG-4 Part 2 with no B-frames, with keyframes at scene cuts and any markers. It drops every keyframe after the first at the packet level (`noise=drop` bitstream filter) and decodes the broken stream to ProRes.
  - "Into next clip" splices the next clip's motion onto this one's picture, and joins them.
  - The result is a new `mosh` media item with its params recorded, saved next to the project like resamples. It is all LGPL ffmpeg (native `mpeg4` encoder).
- **MediaPipe** (Apache-2.0) runs in every render worker (`host/vision.ts`, module-worker WASM build, CPU delegate). Models load on first use from the app's resources over `moshpit-media://models/`, so nothing touches the network. Results are memoised by frame content. `pnpm models` fetches the models and their pinned checksums.
  - **Tracking overlay → face mesh:** the 478-point mesh, its edges and a label per face.
  - **Face glitch:** "auto" uses the face model in the app (the skin-tone finder elsewhere). "face mesh" also keeps the glitch inside the face outline.
  - **Cut-out:** AI keys (person, face, hair, clothes) from the multiclass selfie segmenter, with matte smoothing that votes over up to 8 earlier frames through `ctx.history`.
- The schema-parity test now allows the SPEC's additions to prototype effects (appended enum options and the new `smooth` param) while still checking every prototype param and default. The goldens are unchanged.
- Tests: codec mosh (repeatable, actually moshed) in `packages/media`, and `e2e/vision.mjs` (face mesh, face-outline glitch, AI cut-out, splice and drop-keyframes moshes, undo).
- Not verified here: segmentation and face mesh quality on real photos and video. The tests use the generated cartoon portrait: the face is found, but the AI key keeps only about 10% (face, hair, skin), since the model is trained on photos.
- If a vision model can't load, the effects fall back: face glitch to the skin-tone finder, and the tracker and AI cut-out leave the frame as it is and say why in their note.

## M6.5: Node graph (2026-10-23)

- **A graph of stacks.** A clip, or a comp's final chain, can be a node graph. The nodes are Source, Base mix, Stack (an effect chain), Blend (mode and opacity), Key (alpha, luma or their inverses as a matte), Delay (an input some frames ago) and Output.
  - "Open as nodes" turns the clip's sources → base mix → chain into that exact graph, with no pixel change (tested in the engine and in e2e).
  - "Back to stack" turns it back while it's still a single line.
- **Effects with a source param** read a Stack node's extra input ports (source i is port i + 1).
- **Everything reaches inside graphs:** automation clips, LFO animators, triggers, musical seeds, the stage cache (each node's output is keyed), temporal history (re-evaluates the graph at earlier frames) and video pre-decoding (stack history plus delays).
- **Commands:** `clip.toGraph`, `clip.toStack`, `final.toGraph`, `final.toStack`, `node.add`, `node.remove`, `node.connect` (refuses loops and bad ports), `node.disconnect`, `node.move` and `node.set`. Effect commands take `node:<id>` targets, and `base.set` and `param.animate` take a mix node's id.
- **UI:**
  - The monitor area has Monitor and Nodes tabs. Nodes shows a hand-built editor beside the monitor: drag headers to move nodes, drag from an output to an input to wire, click a wired input to unwire, and add nodes from its toolbar.
  - Selecting a node shows its settings in the rack: a stack's effect chain, a mix's base mix, or a source, blend, key or delay's controls.
  - Timeline clips with a graph are marked ⬡.
- **Guards:** recipes, presets, combine and preset export refuse graph clips with a message (they need a single chain).
- Tests: engine (pixel identity, blend, key, delay, automation inside graphs, history video), project (commands, save, duplicate with fresh node ids, back to stack), and `e2e/nodes.mjs`.
- **Split and join stacks.** In a Stack node's chain, "✂ split here" between two effects moves the effects below into a new Stack node wired after it, sharing the same sources, so you can branch in between. "Join with next stack" merges them back. New commands: `node.split` and `node.join`.
- **Node canvas navigation, as in Blender's node editor** (the behaviour, written fresh; Blender's code is GPL): middle-drag pans, the wheel zooms around the cursor, Ctrl or Shift + wheel pans, and Home or "Frame all" fits the graph. New nodes appear in the middle of the view.
- **Nodes are now an add-on.** The rack works exactly as before for every clip.
  - "Open as nodes" wraps the clip in a graph with two linked nodes: **Clip** (its sources and base mix) and **Clip chain** (its effect chain). You keep editing them in the rack, and extra nodes are wired around them.
  - Extra stacks show in the rack below the chain.
  - "✂ split here" works in the clip's own chain and moves the lower effects into an extra stack.
  - "Back to stack" is now "Remove graph", which works once no extra nodes are left.
  - The linked default graph is pixel-identical (tested for media and mosh clips).
- Resize splitter, track grips and the monitor's middle-drag pan apply the release position too (a quick drag could end before its last move was handled, losing the end of the drag).

## M7a: Command line (2026-10-23)

- **`moshpit` command** (`packages/cli`, `pnpm moshpit …`):
  - `render <project> -o <out>` picks the format from the extension: PNG frame, H.264, ProRes 4444, VP9, GIF or a PNG sequence. It takes `--comp`, `--range in-out`, `--size` and `--frame`.
  - `variations <project> -n N -o <dir>` makes repeatable seeds.
  - `batch --recipe … --in <dir> -o <dir> --variations N` runs every image in a folder through a recipe.
  - `render … --watch` re-renders whenever the project or its media change.
- **How it runs:** the launcher starts the app with `--cli`. The app opens a hidden, unthrottled window that loads the project the normal way and renders with the app's own workers, GPU path, vision models and ffmpeg encoders, so output matches the app exactly. Progress goes to stdout, and the exit code is 0 for done, 1 for a failed job and 2 for a usage error.
- CLI runs use their own profile (`<userData>-cli`), so they work beside an open app. They exit when the launcher goes, which they check by watching its pid.
- Tests: `e2e/cli.mjs` covers PNG and H.264 range (frame count checked with ffprobe), variations, batch, watch, and errors with exit codes.

## M7b: Control API and MCP (2026-10-23)

- **Control API:** WebSocket JSON-RPC 2.0 in the app, on 127.0.0.1. The port and a random token go in `~/.moshpit/control.json`; the file is removed on quit. Browser origins are refused.
  - Methods: `commands`, `run` (any project command, undoable), `state`, `effects`, `recipes`, the SPEC's `setParam`, `loadRecipe`, `trigger` and `render` (PNG as base64, or to a file), plus `seek`, `play`, `pause`, `undo`, `redo`, `open` and `save`.
  - Calls run in the renderer through the same command layer as the UI.
- **MCP server** (`packages/cli/bin/moshpit-mcp.mjs`, stdio): 100 tools. That's every project command, generated from the registry with JSON Schema from its ArgSpecs, plus state, render (returned as an image), params, recipes, triggers, seek, undo/redo and open/save. It connects to the running app over the control API and says so when the app isn't open.
- Tests: `e2e/control.mjs` covers a wrong token and a browser origin (both refused), every method family, undo of API edits, errors, and the MCP server through a real MCP client (tool list, schema, command, image render, error).

## M7c: MIDI and OSC (2026-10-23)

- **MIDI-learn and OSC mapping:** right-click any slider → Learn MIDI / OSC, then move a knob, press a key or send an OSC message. Mappings are stored in the project (`controls`, optional), with a min/max sweep. A CC or OSC value (0–1) sweeps the setting; a note sets it from velocity, and back to min on note-off. Each knob burst is one undo step.
- The **Controls panel** (Comp tab) shows the MIDI inputs and the OSC port, the last message received, the learning state (Esc cancels), and every mapping with min/max sliders and remove.
- **Live triggers:** new sources "midi note" (note and channel, or any) and "osc" (an address). They fire the trigger's action as messages arrive: reseed (an effect, via the new `effect.reseed`, or the comp), toggle, gate (on for `hold` frames), or the next recipe. Renders don't see them; use beat, bar, onset or marker triggers for that.
- **Inputs:** Web MIDI in the renderer (every input, hot-plugged), and OSC over UDP in main (port 9000, or `MOSHPIT_OSC_PORT`; bundles are flattened) using the `osc` package's message reader (MIT).
- Commands: `control.add`, `control.set`, `control.remove` and `effect.reseed`.
- Tests: project tests for mappings and live trigger fields, and `e2e/live.mjs` (MIDI learn from the menu with simulated MIDI, range, one-step undo, OSC learn and drive over real UDP, OSC and MIDI-note triggers).
- Not verified here: real MIDI hardware. The Web MIDI path is the same handler the test drives, but no device was connected.

## M7d: Performance mode (2026-10-23)

- **Output window:** "Open output" in the Perform panel (Comp tab) opens a borderless window that mirrors the monitor, fullscreen on a second display (or a chosen one). It's opened by the page itself, so frames are drawn straight into it with no copying between processes, and it shows the current frame as soon as it opens. Esc in it closes it.
- **Live cameras and capture cards:** "Add to bin" adds the device as live media, a video that never ends, which you place like any clip. Each render grabs its current frame, cover-fitted. Projects reopen their cameras by device name.
- **Live audio input:** "Listen" analyses a mic or interface in real time: RMS level, 8 log bands, spectral flux and onsets (an adaptive threshold), each normalised against a slowly falling peak.
  - It appears as the **Live input** track: audio automation clips can follow it, and onset triggers on it fire live. Each render request carries the features' current values.
  - A level meter shows it's running.
- **Recipe switching:** live triggers can step through recipes (M7c), and while the output is open, keys 1–6 load a recipe onto the selected clip.
- Test runs can use Chromium's fake camera and microphone (`MOSHPIT_FAKE_MEDIA=1`).
- Tests: an engine test for the live sampler, and `e2e/perform.mjs`: output mirroring, fake camera in the bin rendering on a track, mic level, a live onset trigger, recipe keys, Esc closing the output.
- Not verified here: a real projector or second display (this machine has one screen), a real capture card and a real audio interface. The test uses Chromium's fake devices.

## After M7: time effects, tracker trails, packaged build check (2026-10-23)

- **New effects** (SPEC section 3's "later" list), all temporal and repeatable per frame:
  - **Stutter:** windows of N frames hold, rewind or slow down, by a seeded chance per window.
  - **Slit-scan:** each row or column comes from further back in time.
  - **Flow sort:** pixel-sorts blocks that move, along their motion.
  - **Motion vectors:** the block-motion field drawn as arrows, coloured or by direction.
- **Tracker trails and IDs** (the open M4c item), in blob mode:
  - a Trail setting (0–16 frames) draws each blob's path, chained by nearest centroid within Max jump;
  - births fade in and lost blobs leave fading ghosts;
  - Smoothing steadies the boxes;
  - IDs persist across the trail window.
  At trail 0 the overlay is exactly the prototype's (goldens unchanged).
- **Packaged build:** `pnpm dist` built the NSIS installer and portable exe, and all 13 e2e suites pass against the packaged app (`MOSHPIT_EXE`). The installer itself wasn't run on this machine.
- The timeline e2e retries its bin-to-track HTML5 drag once (Playwright occasionally drops one), as the audio test does.
- **Record hits as markers** (Perform panel): live MIDI-note, OSC and live-onset trigger hits also drop a marker at the playhead, so a marker trigger can replay them in renders and exports.
- **Monitor zoom:** past 100% the monitor re-renders sharper (up to the comp's full size) at the same on-screen size.
- **Help → Report a Bug…** saves a window screenshot, the current frame, the project, recent errors and warnings, app state and versions to `Documents/Moshpit bug reports/<time>/`, and opens it. Nothing is sent.
- **`pnpm dev`** keeps the project across reloads (dev only).
- `bench:video` gains a three-video-track case.
- Tests: hit recording and the bug report in `e2e/live.mjs`, and zoom sharpening in `e2e/timeline.mjs`. The dev reload restore was checked by hand (change the seed, reload, it's kept).
- **Six new recipes** that move: Moving datamosh, Kaleido tunnel, Slit-scan drift, Stutter cut, VHS melt and Motion map. Recipes can now carry LFO animators; the prototype's six are unchanged (goldens). An engine test checks that each one renders and animates.
- **Quick Guide** (Help → Quick Guide, or F1; Esc closes): one screen on how everything fits together: start, making stills move, music, deeper tools, live. The Info view's idle text points to it.
- **Soak test** (`apps/desktop/e2e/soak.mjs`, `SOAK_MINUTES`): a 30-minute run showed flat memory and steady render speed (no leak), but playback dropped far more frames after a stall at minute 8. That's logged in the backlog with the suspected cause, and the script now also reports queue lag.
- **Spout / Syphon output** (Perform panel → Send): the picture goes to VJ software (Resolume, TouchDesigner, OBS…) as a GPU texture source named "Moshpit". It uses `@napolab/texture-bridge` (MIT, prebuilt from npm; it bundles Spout2 and the Syphon Framework, both BSD, with notices in `resources/licenses` and Help → Third-Party Licences). Main runs a hidden offscreen window that receives each frame over a direct MessageChannel from the page, and its painted GPU textures go to the sender without copies. Checked here: frames reach the sender, and "Moshpit" shows in the system's Spout sender list. Not checked here: receiving it in a VJ app. macOS (Syphon) is untested until CI runs.

## Inline automation editing (2026-10-23)

Curve automation clips are edited in place on the timeline, Ableton/FL style; the pop-up curve editor is gone. Select a clip, then: click to add a point, drag to move it (snaps to 1/4 beats, Shift for free), right-click or double-click to delete it; drag a segment's small dot to bend it, right-click the dot to step linear → curve → hold, double-click it to straighten. Drag the name strip (or Alt-drag) to move the clip. Automation tracks start at 72px and show the setting's range. Presets, loop and make unique moved to the Clip panel.

- A video with sound brings its sound: dropping it on the timeline (or as the first import) also places its audio on a free audio track, matching the picture's span. Moving the picture doesn't move the sound yet (they aren't linked).
- Linked picture and sound: a video's clip and its sound share a link (optional `link` field, old files unaffected), so moving, trimming, splitting and deleting one does the other. Ctrl/Cmd+L or right-click ? Unlink/Link sound. Linked clips have a yellow underline. Copies and duplicates come out unlinked.

## 0.2.0-beta.1: first tester build (2026-10-23)

Help ? Walkthrough: an optional step-by-step tour that points at the real controls and ticks steps off as you do them, offered once on first launch (never in tests or CLI runs). docs/TESTERS.md is the tester note (install, SmartScreen, what to try, bug reports, known limits); `pnpm dist` builds the installers it refers to.

## Speed and feel (2026-10-28)

Fixes for the first round of hands-on feedback: slow video playback, an app that selected its own text, no way to get a bin item into a clip, a length only in frames, and no way to set a real resolution.

- **Preview size is its own setting** (transport bar: full, 1080p, 720p, 540p, 360p; default 540p). It used to be half the export size, so picking a big export quietly made playback four times heavier. Stills still preview at full size.
- **Output size** (top bar) replaces "frame" and "long side": presets for social, video and print (square, 4:5, 9:16, 720p, 1080p, 4K, 12″ sleeve, A4, A3, 24 × 36″ poster), "match first source", or any width × height up to 8192, with a shape lock.
- **Temporal effects play 2–3× faster.** Runs of frames pinned to a worker are now sized to the history the effects read (8–24 frames instead of 4), and video streams remember the frames those effects ask for again (they remembered 4, so every temporal frame restarted its ffmpeg stream). Exports pin runs the same way.
- **Each effect shows its milliseconds** in the rack (orange over 25 ms), so you can see what's slow.
- **Length in seconds** next to frames. **No text selection or I-beam** anywhere but fields. **Bin → clip:** drag a bin item onto the Clip tab (the tab opens under the drag), or press its "→ clip" button; a plain media clip becomes a mosh clip to take it.
- Bench (`pnpm bench:video`, RTX 3060 laptop, 1080p comp, 960px preview): GPU chain 30 fps (10 ms a frame); 3 video tracks 30 fps; default chain 26–29 fps (124–162 ms a frame across workers; it's CPU-bound); Feedback 3 → 5–9 fps and Datamosh bleed 7.6 → 9–11 fps (they replay their whole window every frame by design: 105–150 ms); full 1080p preview of the GPU chain 22 fps (readback-bound). Final 1080p export of the default chain 3.2–3.6× real time (over the 2× budget; CPU effects). See BACKLOG for the follow-ups.
- Fixed: `pnpm typecheck` had been failing silently (engine `performance`, desktop `'tour'` menu id); both fixed.

## Feedback and Datamosh bleed in real time (2026-10-28)

- **They carry on from their last output** when played or exported in order (owner's call), instead of replaying their whole Memory window every frame. Scrubbed cold, they replay the window as before, so a frame can look different scrubbed than played through (longer trails in play). Exports play through, so they match playback. A comp with a carrying effect renders every frame on one worker, in order.
- Per-frame work trimmed on the way: a single source at the frame's size is the mix as it is (no scaling or canvas pass: 18 → 3 ms), and in-order requests fetch one frame back instead of the window (68 → 2 ms a request on the main thread).
- Measured (1080p comp, 540p preview, RTX 3060 laptop, Transform + Feedback memory 8): 3 fps with 97 dropped → **30 fps, 0 dropped**, 15 ms a frame in the worker. `pnpm bench:video` runs the same case; its numbers vary with whatever else the machine is doing.
- Engine: `ctx.previous(n)` (a temporal effect's own output n frames back, from the cache only), `cachedStill`, `carriesState`, the `carries` flag on effects, `framesNeeded(..., historyCap)`; trace points `_mix`, `_sig`, `_flatten`, `_total`.
- Bench after (same machine, quiet): Feedback 29.9 fps and Datamosh bleed 30.2 fps, 0 dropped, 17–21 ms a frame; every playback case at budget. Tester build 0.2.0-beta.3.

## Faster heavy effects (2026-10-28)

The default chain at 1080p, per frame in one worker (`pnpm profile`): **355 → 184 ms**.
- **Datamosh on the GPU** (88 → 6 ms): the block field (motion, hits) is computed on the CPU in the same RNG order, one texel per macroblock; the frame loop is a multi-pass shader. Matches the CPU version to within rounding (new parity tests).
- **Pixel sort** (135 → 57 ms): a counting sort on the key with small in-place bucket sorts replaces the float-keyed sort; the order is identical (goldens unchanged). What's left is memory access down columns.
- **JPEG corrupt** (62 → 55 ms): the codec round trip runs at 1024 px at most and scales up, so its blocks follow `k` like every other size.
- Engine: GPU effects may take several passes (`gpu.passes`), read their input (`gpu.needsInput`, with a readback only after other GPU steps) and use 2-D data textures.
- Bench (`pnpm bench:video`): default chain at 960px preview 30.8 fps, 85 ms a frame (from 162); every playback case at budget. The final 1080p export is 2.5–3× real time (from 3.3×): under full load a frame costs ~400 ms rather than the 184 ms it takes alone, and the CPU effects left (pixel sort, JPEG, face) set the limit; see BACKLOG. `pnpm profile:export` shows the split. The decoder's frame reader now copies each frame once instead of twice. Tester build 0.2.0-beta.4.

## Automation: faster, and in musical divisions (2026-10-28)

- **Automating the base mix no longer refits every source.** The fitted sources are their own cache stage (by source identity and size); the mix sits on top (seed and mix settings). Automating Pieces on the default still: 17.5 fps with drops → 30 fps, 0 dropped; the mix stage 81 → 7 ms a frame. What's left when a mix setting is automated is the chain re-running on a changed picture, which is what it costs.
- **Tempo sync reads like a DAW.** An LFO synced to tempo picks a cycle length: 1/32, 1/16, 1/8, 1/4 (one beat), 1/2, 1, 2, 4 or 8 bars, instead of "n cycles per beat or bar"; per clip and per second keep their rates. Automation presets use the same divisions (bars follow the time signature). Saved projects are unchanged: the divisions are the same rate-per-beat/bar underneath, and an old rate that isn't a division shows as "custom".

## Temporal effects as a pipeline (2026-10-28)

Slit-scan (depth 16) after the default chain played at **0.4 fps**: each frame fetched 16 video frames (319 ms a request on the main thread), and a worker starting a run rebuilt 15 frames of history through every effect before slit-scan (2.8 s), by which time the clock had passed and the run was cancelled, so every frame started cold. Now **18–28 fps**.
- **History lookups need keys, not pixels.** A history frame's stage key comes from the video frame's index, so in-order requests fetch one frame back for every temporal chain, not the window (6 ms a request).
- **Workers share history through the pool.** The inputs of temporal steps (and carrying effects' outputs) are shared the moment they exist; a worker that lacks one waits for it instead of re-rendering it (the pool answers once it arrives, or at once when no earlier frame can still produce it). Temporal frames go round-robin in order, so the effects before the temporal step run on all workers and the temporal step pulls its inputs as they land. Feedback and Datamosh bleed use the same path: 30 fps on five workers instead of one.
- Chunk pinning is gone (it was the warm-up problem).

## From a real session (2026-10-28)

Profiled the owner's heavy comp (two 10-source collage clips with four LFOs on the mix, two Face glitches, Pixel sort and a tracker each, hue-blended): 8 fps. `pnpm profile:project <file.mosh>` now does this for any project.
- **Four workers by default, and a workers setting** (transport bar). On this 6P + 8E hybrid laptop, 6 workers made every frame take twice as long (the extra ones ran on efficiency cores): 9.5 fps with 6, 12.2 with 4. `MOSHPIT_WORKERS` overrides it too.
- **Face glitch uses the face detector** (BlazeFace, a new 224 KB model, pinned) when it only needs boxes ('auto'); 'face mesh' keeps the landmarker. Both models get a small nearest-sampled copy of the frame instead of the full one (the conversion of a 960 px frame cost more than the network): 27 → 14 ms per effect.
- The comp now plays at 11–12 fps. What's left per frame, both clips: collage mix 71 ms, two pixel sorts 94, four face glitches 61, two trackers 40. A GPU pixel sort is the next big step (BACKLOG).

## Tracks blend on the GPU (2026-10-28)

A second track blended over the first cost 50 ms a frame at 960 px through the 2-D canvas (two putImageData, a software blend, a getImageData; hue was the worst). Track compositing now runs as one shader pass with the canvas's blend modes and the track's opacity: 10 ms. Matches the canvas within rounding (parity tests for every mode). The owner's two-track comp: ~350 → ~270 ms a frame; trace point `_blend` shows it.

## Hotspots suite, draggable effects (2026-10-28)

- **`pnpm hotspots`**: times every effect on its own, every track blend and each temporal effect playing in order (1080p clip, 540p preview), flags what can't hold 30 fps on one worker (over 25 ms a frame), and fails on a regression of more than 25 % + 3 ms against `apps/desktop/e2e/hotspots.json` (`--baseline` re-records it). First baseline on the RTX 3060 laptop: one hot spot at default settings, Cut-out (39 ms); Echo 18, Tracker 16, Datamosh bleed 15, Flow sort 14, Pixel sort 13; every blend 3–4 ms; every temporal effect plays at 30 fps.
- **Effects drag up and down the chain** by their number (a line shows where they'll land); the arrows stay.

## Temporal effects over heavy chains: the two-phase pipeline (2026-10-28)

The owner's comp (ten-source collage with LFOs, Pixel sort, tracker, then Slit-scan depth 16) played at **1.2 fps** — 2.8 s a frame. Slit-scan's history isn't rows in a buffer, it's the whole chain before it at each of 15 earlier frames, so a frame that got cancelled made the next one rebuild its history, which made it late too. Now **22–27 fps, 0 dropped**, one or two tracks.
- **Two jobs a frame.** Any worker renders a clip's chain up to its first temporal effect (a *pre-render*) and shares that stage through the pool; worker 0 renders the frame in full, in order, taking that input from the pool (waiting for it if it's still being made) and keeping the window in its own cache. Pre-renders go to workers 1–n. Exports do the same. The window before a play's first frame is pre-rendered across the workers too.
- **Temporal comps render every frame they ask for.** Frames go out strictly in sequence and are never discarded for being late: if the workers fall behind the clock the picture lags, it never skips (a skip would cost a rebuild). Non-temporal comps keep dropping late frames as before.
- History frames are fetched from the pool before being re-rendered, and the per-frame trace counts those fetches (`_inputHit/_inputMiss`, `_fetchHit/_fetchMiss`).

## Track groups (2026-10-28)

- **Select tracks** by clicking a header (Shift extends, Ctrl/Cmd toggles; Shift/Ctrl-click the name too). **Ctrl/Cmd+G** with tracks selected groups them: they move into a new comp ("Group 1"), and one track with a clip of that comp takes their place; effects on that clip run on top of the group. With clips selected, Ctrl+G still combines them into a mosh clip. A **Group** button appears in the timeline bar when tracks are selected.
- **Double-click a group clip** (or right-click → Open group) to edit inside it; the **↑ back** button in the timeline bar returns to where you were (frame and loop kept). Right-click → **Ungroup** puts the tracks back in place (shifted if the clip moved) and drops the group's chain.
- Commands `track.group` and `track.ungroup`; `groupOf` says whether a clip is a group (a clip of a comp nothing else uses). Nothing new in the file format: groups are nested comps.

## Group tracks, Ableton style (2026-10-28)

A group is now a row with its tracks shown beneath it, indented and editable in place (clips move, trim, split and take effects there like anywhere else); ▾ on the group row folds them away (they still render). The group's clip spans the whole comp and doesn't move: the group *is* the track, and its chain runs on top of its tracks. Groups nest (select tracks inside a group, Ctrl+G). Underneath nothing changed: a group is still a nested comp, kept the twin of the comp holding it (rate, length, size follow `comp.set`), so files stay compatible and rendering is as before. Right-click → Open group still shows the group as a comp of its own; ↑ comes back.

## Fit, fades, generators, seconds (2026-10-29)

- **Fresh projects open empty.** No more generated sample pictures: the first drop fills the clip, as before. The walkthrough has a "Use sample pictures" button for people with nothing to hand (`__moshpitSamples()` in tests), so the tour and the e2e flows are unchanged.
- **Seconds on the ruler**, along the bottom, under the bars and beats, at a step that keeps the labels apart (0.1 s to 10 min).
- **Fit.** Every clip has a Fit panel (Clip tab): cover / contain / stretch, position, scale and rotation, applied to the whole, uncropped source before the mix, so zooming out shows its edges. They are base params (`fit`, `px`, `py`, `scale`, `turn`), so they automate and animate like the rest; old files get the defaults, which are the old centre-crop exactly. **Handles** in the monitor (the Fit panel's button, `#gizmo`): drag the box to move (Shift locks an axis), its corners to scale, the handle above it to rotate (Shift snaps to 15°); double-click resets. The Transform *effect* still moves the fitted frame; use Fit for the source.
- **Audio clip fades.** Drag a clip's top corners for a fade-in or fade-out (linear, in frames); the waveform shows the envelope. Playback ramps the gain; exports apply the same ramps in ffmpeg (`volume` expression per piece); a split keeps the fade-in with the first part and the fade-out with the second. `audio.setClip` takes `fadeIn` / `fadeOut`.
- **Generators: Solid colour, Gradient, Text.** Media tab → New: the item goes in the bin and onto the timeline at the playhead (or into a fresh project's empty clip), sized to the comp. Its settings edit on the Clip tab (Generators panel; text takes several lines; fonts are system fonts). A generator is a media item with `generator: { type, params }` and no file; its hash follows its settings, so every cache refreshes on an edit, and it is drawn in the workers straight at the preview size (`drawGenerator`). Command `media.set`. Not animatable yet (BACKLOG).

## Autosave, instant scrub, safer ungroup (2026-10-28)

- **Autosave and recovery.** While a project has unsaved changes, a snapshot is written every 30 s to the app's profile (one per project; media by absolute path). If Moshpit closes without saving, the next launch offers to recover it; saving, or choosing to discard on close, clears the snapshot. Untitled projects are covered too.
- **Scrubbing fresh footage is instant.** Before a video's proxy exists, a scrub shows the nearest earlier keyframe of the original (`-noaccurate_seek`) instead of decoding a whole GOP for the exact frame (1–2 s on 4K). Once the proxy is made, scrubs are exact; playback and exports always were.
- **Ungroup asks first** when the group has effects on it, since they're dropped.
- Still open: the Mac build has never run (no CI remote yet).

## Native N1: engine core and stills parity (2026-11-07)

The Rust rebuild's engine (docs/NATIVE-PLAN.md, N1), in `native/`:
- **`crates/model`**: `.mosh` files of every version (1 to 6) through the ported migration chain, typed where the engine reads them and lossless elsewhere; the TypeScript format tests translated, on files written by packages/project.
- **`crates/engine`**: all 40 effects and the 6 base mixes on the CPU, with the TypeScript schemas key for key; the RNG bit-exact with `rng.ts`; prototype presets and all 12 recipes; the still pipeline (fit, mix, chain). Its canvas reproduces Chrome's where it matters (Skia's bilinear sampler and blend arithmetic), and its JPEG codec writes Chrome's bytes and decodes as Chrome does, so JPEG corrupt matches pixel for pixel.
- **Parity**: 159 of 162 references within delta 1.5 / SSIM 0.97 (117 pixel-exact): the 44 prototype goldens and 118 renders from the TypeScript engine (`pnpm --filter @moshpit/engine oracle`, new). ASCII's tiny glyphs are the one recorded deviation.
- **`apps/cli`** (working name): `cli render <project.mosh> -o out.png [--comp] [--frame] [--size]` renders image comps (tracks, blends, opacity, inserts, nested comps, final chain) and `cli render <preset.json> --source … [--recipe]` renders presets. Video, automation and transitions come with N2.
- `cargo test` in `native/`: 28 tests; the spike still builds.

## Native N2: video, timeline and temporal effects (2026-11-08)

The Rust rebuild renders whole comps over time and exports them (docs/NATIVE-PLAN.md, N2), in `native/`:
- **`crates/timeline`**: comp evaluation ported from timeline.ts: tracks, media and mosh clips (speed, reverse, hold/loop/ping-pong), nested comps and groups, tracks below, inserts, sends and returns, transitions (dissolve, wipe, stutter, mosh bleed, slit-scan), node graphs and the final graph, frozen tracks, resample. A session keeps a stage cache, so played in order, Feedback and Datamosh bleed continue from their own output; cold, they replay their window, as in TypeScript.
- **`crates/modulate`**: curves, LFOs, audio followers, macros, musical and per-loop seed modes, and triggers (reseed, toggle, gate, recipe, take, resample), resolved per frame.
- **Parity**: 72 frames from the TypeScript timeline (`timeline.oracle.ts`, new: synthetic video and audio features, so no decoder is involved), all within delta 0.8. Chrome's turned image draws are now reproduced (Skia's float sampling, then its 8-bit alpha, blend and coverage stages, found with probes): Feedback in order over 12 frames went from delta 6.3 to 0.04, and Echo's blend modes from up to 1.38 to 0.02.
- **`crates/media`**: decoding through FilmCraft's codecs, the comp's sound mixed as the Electron exporter mixes it, and export: H.264 with AAC in MP4, ProRes 4444 with alpha and PCM in MOV (both tagged BT.709), PNG sequences. ffmpeg reads both files without errors.
- **`crates/gpu`**: the WebGL kernels as wgpu compute shaders (RGB split, Slices, Mirror, Crush, Noise, Wave, Transform, Datamosh, track blends, dissolve and wipe), matching the CPU (most pixel-exact). Not faster yet: each step reads its frame back, which N3 removes.
- **`cli render`** now uses the timeline: one PNG, or `-o out.mp4 | out.mov | out_%05d.png` over `--from`/`--to`, with `--audio tracks|none` and `--gpu`. Generators (solid, gradient, text) render too.
- `cargo test` in `native/`: 30 tests; the spike still builds.
## Native N3: playback and audio (2026-11-08)

- **Tested on a real project.** The owner's "uncultured swine2" renders natively within delta 2.4 of the Electron app. Archive footage in MPEG-4 Part 2 opens through a ProRes proxy made once by the user's own ffmpeg (`MOSHPIT_FFMPEG` or the PATH; never bundled). Translucent images are now sampled as Chrome samples them, which fixed JPEG corrupt over transparency.
- **Faster.** Still edits 33 ms, half-res 1080p preview 44 fps on the CPU, exports on all cores; `cli bench` measures the ARCHITECTURE.md budgets on media it makes itself. The final 1080p render is 2.7× real time on one video, as the Electron app's is (budget 2×). H.264 exports use the encoder's Fast effort unless `--effort balanced|best`. Media are read in place instead of whole.
- **Audio analysis** (`crates/audio`): exact against the TypeScript analysis on the same samples; on real songs, tempo identical and features within a few percent. Renders analyse a comp's songs, so audio followers, onset seeds and onset triggers work natively. `cli analyze <file>`.
- **Playback** (`cli play`): a window with the comp's sound, the audio device's clock leading and wall time taking over if it stalls; frames are rendered ahead on several threads and late ones skipped.
- **The command layer** (`crates/commands`): all 108 commands, the same names, arguments and messages, with undo. Checked against TypeScript command by command: `pnpm --filter @moshpit/project oracle` records the 661 commands the project tests and extra scenarios run, and the port gives the same project (key order included), result or error for every one.
- **The control API** (`crates/control`, `cli serve [project | --new images…]`): the Electron app's WebSocket JSON-RPC methods (commands, run, state, effects, recipes, setParam, loadRecipe, trigger, render, seek, play, pause, undo, redo, open, save) with the same token and origin checks and `~/.moshpit/control.json`, so the MCP server (`packages/cli`) edits and renders natively without a change. `apps/desktop/e2e/control-native.mjs` runs control.mjs's checks against it.
- **Exports meet the budget**: the default chain on a 1080p video renders at 1.2–1.4× real time (budget 2×; it was 2.7×). H.264 goes through the OS's hardware encoder when there is one (`--encoder auto|hardware|software`; software gives the same file on every machine), and five default-chain effects are faster with identical pixels.
## Native N5, part 1: automation lanes (2026-11-08)

- **Automation lanes** on the native timeline: curve clips show their curve, audio followers what they follow; move, trim, split, delete, linked and independent copies; mute and remove a lane. Rows scroll vertically when they don't fit (wheel; Shift+wheel scrolls in time; middle-drag pans both ways).
- **The curve editor** opens on the selected curve clip's lane: click to add a point, drag to move one, right-click or double-click to delete one; drag the clip by its top strip. The rack offers presets cycling every 1/16 to 8 bars or once over the clip, loop, make unique.
- **Automate** from any slider's right-click (with a curve, or from audio); the rack edits a follower's track, feature, amount, attack, release and invert.
- **Macros, triggers and the mixer** (part 2): with nothing selected the rack shows the comp's macros (name, value, each mapped setting's range; right-click a macro to automate it) and triggers (source, action, target, every, chance, hold, recipes). Any slider's right-click maps it to a macro, a new one or unmaps it. The timeline's Mixer button shows the tracks as strips: blend, sends to return tracks, opacity fader, mute, solo, + Return; faders and sends automate from their right-click. `app.view {mixer}` switches it from the control API.
- **MIDI and OSC** (`crates/live`): every MIDI input (plugged in later too) and OSC on UDP 9000 (`MOSHPIT_OSC_PORT`). Right-click any slider, macro, fader or send > Learn MIDI / OSC, then move a knob; the Comp tab's MIDI / OSC section lists the mappings with their min/max sweep and the last message. A burst of knob moves is one undo step. 'midi note' and 'osc' triggers fire live. The rack has Clip / Comp tabs, and choice dropdowns open again (a right-click menu shared the dropdown's popup id).
- **Perform** (Live menu): cameras and capture cards go in the bin as live media and play through the timeline (each render shows the camera now; reopened projects reconnect them). The audio input (a mic or interface) is analysed every 10 ms into level, 8 bands, flux and onsets: automation follows it as the track `live` and onset triggers on it fire live; its level shows in the status bar. The output window shows the picture on a chosen screen, full screen on a double-click, Esc closes it; while it's open keys 1–6 load recipes. `MOSHPIT_FAKE_MEDIA` adds a fake camera for tests.
- **Variations**: Edit > Variations… (V), or Audition… by the clip's seed, renders six seeds of the frame side by side; click one to keep it as a take of the target clip (or the comp's seed), Roll again for six more. R reseeds the comp, Shift+R steps the clip to its next take.
- **Nodes**: a Nodes tab over the monitor shows the selected clip's graph (or the final graph on the rack's Comp tab), with Open as nodes / Remove graph. It works like Blender's node editor: Shift+A adds a node at the pointer, drag from an output to an input to wire, drag a wired input to pick its wire up, box select (Shift adds), Ctrl+right-drag cuts wires, drop a lone node on a wire to insert it, X or Delete removes, Home frames all, middle-drag pans and the wheel zooms. The N panel edits the selected node: its source, blend and opacity, key mode, delay, a stack's chain or a mix node's base mix.
- **Vision** (`crates/vision`): face mesh (the tracker's 478-point mesh), the face glitch (the detector for 'auto', the mesh outline for 'face mesh'), the AI cut-out keys (person, face, hair, clothes, with matte smoothing) and Track's face, on MediaPipe's own models in pure Rust (EffectCraft's face landmarker; its TensorFlow Lite interpreter vendored and given the segmenter's operators). Checked against MediaPipe itself in headless Chromium (`packages/engine/oracle/vision.oracle.ts`). The app and the CLI load the models on first use; `MOSHPIT_VISION=off` keeps the classic finders. Packages ship the two models.
- **A faster AI cut-out**: segmenting a 720p frame went from 525 ms to about 100 ms (about 15 frames a second when the player renders frames side by side): the class mask is resized row by row in parallel, and the model's 1×1 and k×k convolutions run as a few large matrix multiplies per layer with the bias and activation fused (EffectCraft's kernels split them into 64-row blocks and repacked the weights for each). The results are unchanged. `cargo run --release -p vision --example bench` times it (`TFLITE_PROFILE=1`: per operator).
- **The AI cut-out on the GPU**: the segmenter runs as wgpu compute kernels (`crates/vision/src/tflite/gpu.rs`, `kernels.wgsl`: tiled matrix multiplies for the 1×1 layers, direct kernels for the rest), every tensor kept on the card. A 720p frame takes about 14 ms on the laptop's RTX 3060 (60–90 frames a second), against about 100 on the CPU; its classes match the CPU interpreter's on 99.9999% of pixels. Without a GPU, or with `MOSHPIT_VISION_GPU=off`, it runs on the CPU.
- **Spout output** (Live > Spout output, `crates/platform`): the monitor's pictures go out as a Spout sender called `moshpit-native` (`MOSHPIT_SPOUT_NAME` changes it; a second one becomes `moshpit-native_2`) for Resolume, TouchDesigner, OBS and other receivers, at the size they render at, with alpha. It speaks Spout's protocol directly (a DirectX 11 texture with a shared handle, the sender list and the access mutex in shared memory), so it needs no Spout SDK or DLL. It is written on a thread of its own and a frame that arrives while the last is being written is dropped, so a slow receiver never holds the app up. `cargo run -p platform --example spout -- list | receive [name] | send [name]` lists, receives and sends test pictures. Syphon (macOS) follows.
- **Track inserts and freeze**, which finish N5: click a picture track's header (or its name or insert in the mixer) to select it; the rack's Track tab shows its insert chain (every clip on the track passes through it, before the blend) and its sends, and a selected clip shows its track's insert under its own chain. F on the header or strip freezes the track: it renders alone over its clips' span to ProRes 4444 in the export queue, the video goes in the bin and plays instead of the clips (dimmed), and edits to them are refused. F again thaws it; a stale freeze (orange F) refreezes; right-click flattens the video into the track's one clip. Each is one undo step. `app.freeze {track, flatten?}` does the same from the control API, and the app e2e checks the frozen picture matches the live one.
## Native N4: the desktop app, part 1 (2026-11-08)

The native app (`native/apps/app`, working name `app`) is usable:
- **Bin** (import by dialog or drop; double-click puts media on the timeline at the playhead, a video's sound linked on an audio track), **rack** (the selected clip's sources, base mix, seed (the comp's, or its own takes) and effect chain with each effect's seed mode and reseed, or the comp's settings and final chain; controls generated from the schemas), **monitor** (renders in the background; plays with sound), **timeline** (move, trim by the edges, split, delete, ripple delete, duplicate, transitions, mute/solo/lock, scrub, zoom, middle-drag to pan), **transport**, **export queue** (H.264, ProRes 4444, PNG sequences; progress and cancel), **undo/redo**, open and save with unsaved-changes prompts.
- Opens and saves the Electron app's projects without changing them; media paths stay relative to the project.
- Runs the control API, so the MCP server and scripts drive the window; `app.screenshot` and `app.select` are the app's own methods.
- `native/scripts/package.ps1` builds a portable zip and an installer.
## Native: the performance layer (2026-11-11)

Ideas taken from Photism's live controls, built on our own modulation:
- **Look** (rack > Comp tab): big knobs over the whole comp.
  - **React**: a gain on every audio-driven setting.
  - **Chaos**: pushes each effect's strength past where it's set.
  - **Dry/wet**: grows the effects out of the plain picture instead of fading them in.
  - **Trails**, **Heat** (a glow the hits push through) and **Bright**.
  - **Decay**: how long hits hold.
  - **EQ low / high**: the part of the sound Heat and the new **focus** audio feature listen to.

  Every knob automates, maps to a macro and learns MIDI / OSC from its right-click menu. A double-click resets it.
- **X** rolls fresh settings for the selected clip's effects, and **Shift+X** rolls a fresh look. **Q** swaps back to the look before (and forward again). Each change is one undo step.
- **Morph ms**: rolls, A/B and loaded presets glide into place over that time instead of cutting. A preset morphs when its effects match the clip's, and still takes one undo step.
- **Take its colours** (right-click a picture in the bin): five colours from it go onto the selected clip's colour settings (Duotone's shadows and highlights, Glow's tint, tracked colours).
- Tests:
  - crates/modulate/tests/look.rs.
  - pps/desktop/e2e/look-native.mjs, which covers dry/wet, heat, roll and undo, A/B, morph, palette, and MIDI and automation on look knobs.
  - The control API's new pp.look {roll, ab, morph, palette} drives it.
## Native: icon transport and timeline toolbar (2026-11-10)

- The transport moved from the menu bar to a bar under the monitor, laid out like an NLE viewer. The timecode (mm:ss:ff), frame and bar.beat sit on the left. In the middle: back and forward one frame, start, reverse (J), stop (K), play/pause, end, and a loop toggle (off: playback stops at the end of the comp or loop region). On the right are the loop in and out marks, the loop region and the fps.
- The timeline toolbar is now icon buttons. They cover:
  - the mixer, an add menu (track, audio track, automation lane, mosh clip) and a view menu (rows, follow, lanes, filmstrips, waveforms);
  - the select, trim, blade and pencil tools;
  - insert, overwrite and replace (F9–F11);
  - split, delete, ripple delete and close gap;
  - a snapping magnet with its grid menu, link (Ctrl+L) and lock on the selected track, and a marker flag;
  - the tempo controls, and fit, zoom out, the zoom slider and zoom in.
- The toolbar also has the monitor's volume: mute, a volume slider (−60 to +6 dB) and DIM (−20 dB). These set a master playback gain in `audio::clock`, so they act on playback and scrub but not on exports.
- The icons are drawn with the painter (`apps/app/src/icons.rs`), because egui has no icon font.

## Native: clips on a new project's timeline (2026-11-10)

- A new project's comp is one frame long (as in the Electron app). Placing stills left every clip one frame wide, so nothing on the timeline could be moved or trimmed.
- Now a still placed into a one-frame comp, or at its end, gets 4 seconds. Any edit that puts a clip past the end (placing, moving, trimming, pasting) lengthens the comp in the same undo step, so the timeline is open-ended. A project opened as saved keeps its length.
- The zoom slider no longer clamps a fitted view back to its range: before, a short comp couldn't be fitted.
- New `Doc::amend` (`crates/control`) applies a consequence inside the last undo step. `apps/desktop/e2e/grow-native.mjs` covers it with scripted mouse input.

## Native: the N6 checklist closed (2026-11-09)

- **One window**: a second launch (a double-clicked project, say) asks the running app to open its file and come forward over the control API (`app.focus`), then exits. `MOSHPIT_MULTI=1` allows two.
- **Windows integration**: opened and saved projects go to the OS recent documents, for the jump list. The installer registers `.mosh` (checked in the generated NSIS script; not installed here).
- **Live > Record hits as markers**: while playing, each mic onset, MIDI note-on or OSC hit drops a marker at the playhead, named for it.
- **Audio scrub**: dragging the playhead plays about 80 ms of the mix under it.
- **GIFs play as video** (FilmCraft decodes them). M4V, AIF/AIFF and Opus also decode natively. AVI opens through the ffmpeg proxy once an ffmpeg is set.
- **Groups fold**: + / − on a group clip shows its tracks and their clips inside it.
- Fixed: the timeline toolbar could widen its panel past the window, pushing the lanes and the comp's end off screen.
- `docs/N6-CHECKLIST.md`: 221 of 224 rows present and 5 consciously out of scope: image sequences (in neither app), Syphon (waits for the macOS build), the workers selector, and the 2 rows that were n/a from the start. `apps/desktop/e2e/instance-native.mjs` covers single instance and recorded hits; `crates/session/tests/gif.rs` covers GIF import.
## Native: help and settings (2026-11-09)

- **Help > Quick guide** (now on F1) explains how the app fits together, written for the native controls. The keyboard shortcuts moved to their own menu item.
- **Walkthrough**: six steps, offered on the first launch and from Help. Its "Use sample pictures" button makes three generated pictures.
- **Info view** (Help, or ?): tooltips show at once, so pointing at a control explains it.
- **Report a bug** saves a screenshot of the window, the frame on the monitor, the project, recent messages and versions to a folder in Documents, then opens it. Nothing is sent anywhere.
- **Settings** (Help > Settings…) sets the ffmpeg used for files FilmCraft can't decode. The view preferences (strips, waves, lanes, follow, track height, preview size, handles, info view) are remembered in `%LOCALAPPDATA%\moshpit-native\settings.json` (`MOSHPIT_SETTINGS_FILE`; off in test runs).
- `app.report {out}` and `apps/desktop/e2e/help-native.mjs` (first launch, preferences kept across a restart, the report, the guide).
## Native: automation editing (2026-11-09)

- **Curve points** snap to quarter beats; hold Shift to place one on any frame.
- Right-click a point to set the shape of the segment after it (linear, curve, hold) or delete it. Double-click also deletes. Alt-drag a segment to set its tension.
- **The Pencil (P)** draws hold steps over a curve clip at the grid size: a beat or a bar, else a quarter beat.
- **Automation lanes** sit under the picture track they drive (the "Lanes under tracks" toggle puts them back at the bottom).
- A track header's right-click has **Automate a setting…**, listing every effect setting on the track's clips, and the track's opacity.
- **Comp tab**: a Modulation list of every lane, LFO, macro mapping and MIDI / OSC mapping in the comp.
- Each moved setting shows what moves it (lane, with its value at the playhead; LFO; macro; MIDI/OSC).
- Picture clips with an LFO draw its wave as a band along their bottom.
- `apps/desktop/e2e/automation-native.mjs` drives these with the mouse.
## Native: transport and sound-clip details (2026-11-09)

- **Play** on a one-frame comp first makes it 4 seconds long, in one undo step.
- **Track headers** get an auto-select toggle (A) on picture and sound tracks.
- **Flatten** asks before it replaces a track's clips with the frozen video.
- **Exports** take a soundtrack: the audio tracks, the first video's own sound, or none (also `cli render --audio tracks|video|none`). The queue shows the time left.
- **Monitor**: a preview size menu (fit, full, 1080, 720, 540, 360). Monitor / Nodes / **Both** shows the node editor beside the monitor.
- **Timeline**: an **overview strip** above the ruler (click or drag to move the view). **Back** returns from a nested comp or group opened from its clip.
- **Sound clips**: Alt-drag slips the sound. They also draw a gain line you drag up and down, and fade handles you drag along the top.
- Fixed: a rack slider that rounded a value set elsewhere (a timeline drag, an undo) reported it as an edit, which split the other edit's undo step.
- The render workers selector is dropped consciously: the native renderer picks its own threads.
- `apps/desktop/e2e/transport-native.mjs` covers still play, the sound slip and the gain line (one undo step). The CLI's export test covers `--audio video` and `none`.
## Native: the bin, media and comp size (2026-11-09)

- **Pictures of media** are made on a background thread (`apps/app/src/thumbs.rs`): bin thumbnails (a video half a second in), waveforms for sounds, **filmstrips** along picture clips and **waveforms** on sound clips. Each has a toggle in the timeline toolbar.
- **Drag and drop**: drag a bin item or comp onto a track at the pointer (Alt inserts), or onto the rack to make it a source of the selected clip. Files dropped from the desktop land on the track under the pointer, or in the bin. **Ctrl+V** with no clips copied pastes a clipboard image into the bin and onto the timeline.
- **WebP, BMP, TIFF and progressive JPEG** now import, through the `image` crate (`crates/session`). The import dialog also lists m4v, avi, gif, opus and aif/aiff.
- **Bin items** show where they came from, how many clips use them, and their BPM and key once analysed. Right-click a sound for **Detect BPM & key → set project tempo**.
- **Missing media**: a window lists the files a project can't find when it opens (also under File). Find… relinks one file, and Search a folder… relinks every missing file it finds by name.
- **Comp tab**: a Size control (match first source, ten social, video and print presets, W × H with a shape lock) and the length in seconds beside the frames.
- New control methods: `app.relink` and `app.input {drop}`. `app.input`'s reply now includes the bin rows and the timeline's track rows. `apps/desktop/e2e/bin-native.mjs` drives this batch.
## Native: the rack and the Fit handles (2026-11-09)

- Settings that only matter in some modes are hidden in the others, as the TypeScript schemas' `visibleWhen` does (`apps/app/src/visible.rs`).
- Every setting and effect name has its one-line help as a tooltip. The text is exported from `packages/engine/src/help.ts` into `apps/app/src/help.json`.
- Drag an effect's name onto another effect to move it there.
- Each effect shows its render time, orange over 25 ms (`crates/engine/src/timing.rs`, on only in the app).
- A **Transition** section in the rack sets the kind, the length in frames and, for wipe and slit-scan, the direction.
- **Presets**: File > Save preset of the clip / Load preset into the clip, or the rack's Preset… button. The file is the prototype's v1 JSON, so `cli render <preset.json>` reads it.
- Stacks in the node editor: **Split** at an effect, and **Join with the stack it feeds**.
- **Fit handles** on the monitor (the Handles toggle): drag to move (Shift locks an axis), drag a corner to scale, drag the top handle to rotate (Shift snaps to 15°), and double-click to reset.
- Dropdown settings can be automated from a right-click on their label.
- A bin item can become a source of the selected clip: the "src" button, or right-click.
- New control methods: `app.preset` and `app.view {handles}`. `apps/desktop/e2e/rack-native.mjs` checks the preset round trip and a handle drag.
## Native: timeline edits (2026-11-09)

- **Edits from the bin**, as on Resolve's Edit page: clicking a bin item picks it, and it shows highlighted. Then **F9** inserts it at the playhead on the current track, **F10** overwrites, **F11** replaces the clip under the playhead, **F12** places it on a new track above, and **Shift+F12** appends it after the last clip.
- **Ctrl+K** (or Ctrl+B, or the Split button) splits the selected clip and every clip under the playhead on auto-selected tracks, picture and sound, in one undo step.
- **Ctrl+T** toggles a dissolve on the selected clips' cuts. **Ctrl+L** links or unlinks a clip's picture and sound.
- **Close gap**: on the toolbar (at the playhead), or by right-clicking a gap.
- **+ Mosh** adds a Classic mosh clip over the tracks below.
- **Ctrl+G** with several tracks selected (Shift/Ctrl-click their headers) groups them. Right-click the group to ungroup it.
- **Markers and sections**: right-click one to rename it, recolour it, turn a marker into a section (a bar long) or back, or remove it. Clicking a section loops it, and right-clicking empty space adds a section.
- **Clip menu**: label colours (16 swatches, drawn as a band and outline), Break apart for mosh clips, and Takes (use one or forget one).
- **Take chips** run along the selected clip, and other clips show an n/m badge.
- **Toolbar**: a zoom slider, a track height setting (fit, small, medium, large) and a Follow toggle.
- New control methods for scripts: `app.do`, `app.project` and `app.select {bin}`. `apps/desktop/e2e/timeline-native.mjs` drives these edits.
## Native: resample and consolidate (2026-11-09)

- **S** resamples this frame into the clip's sources: the selected clip, or else the top clip under the playhead. A media clip that gains a source becomes a mosh clip. Split moved to Ctrl+K and Ctrl+B, as in the Electron app.
- **Resample range** in the transport renders the loop (or the whole comp) to ProRes 4444 with alpha in the export queue. The result goes in the clip, and its media item records the comp, frames and seed (the bin shows them).
- **Consolidate** (Ctrl+J, or the rack's button) renders the clip's span, or the loop, into a video that becomes the clip's only source.
- The rack's **Resample** select on mosh clips sets what a resample does: add to the sources, replace them all, or replace source 1. Each resample is one undo step. The files live in the resamples folder and are copied beside the project on save.
- New control methods: `app.resample` and `app.media` (bin items in full). `apps/desktop/e2e/resample-native.mjs` drives the window through S and Ctrl+J and checks undo and the save copies.
## Native: CLI variations, batch, watch, and the MCP server (2026-11-09)

- `cli variations <project.mosh> -n <count> -o <dir>` writes `variation-<seed>.png`. The seeds spread from the comp's own (+7919 each, as the Electron CLI does), so a run repeats and the first is the project as saved.
- `cli batch --recipe <name> --in <dir> -o <dir> [--variations <n>]` puts every PNG and JPEG in a folder through a recipe as `<name>-<i>.png`. The recipe name is matched in any case. WebP and BMP are skipped with a note, because the engine decodes only PNG and JPEG.
- `cli render … --watch` renders again whenever the project or a media file it uses changes. Several writes in a row count as one change. A failed render is reported and the watch goes on. `--range <in>-<out>` works as in the Electron CLI.
- `cli mcp` is a native MCP server (stdio, `crates/control/src/mcp.rs`). It has the same tools and schemas as `packages/cli`'s Node server and drives a running app or `cli serve`. `control-native.mjs` runs the MCP SDK client against both servers and checks they list the same tools. `apps/cli/tests/jobs.rs` covers all of the above.
## Native: WebM and GIF export (2026-11-09)

- **VP9 with alpha + Opus (.webm)** in File > Export and `cli render -o out.webm` (or `--format vp9`): EffectCraft's pure-Rust VP9 encoder codes the colour, and a second VP9 stream codes the alpha (WebM's BlockAdditional, `AlphaMode` 1). Quality 60, which matches libvpx's CRF 30 in the Electron export, with a key frame every 2 s. Sound is EffectCraft's Opus at 192 kbps. `crates/media/src/webm.rs` writes the container. FilmCraft reads the files back as VP9 with alpha, and the bundled ffmpeg's libvpx decodes them to RGBA.
- **GIF** (`-o out.gif`, `--format gif`): a NeuQuant palette per frame (the `gif` crate), 1-bit alpha at half (as `alpha_threshold=128`), looping. Delays are in 1/100 s with the rounding carried, so 30 fps keeps time. There is no Bayer dither, unlike the Electron export's paletteuse.
- Tests: `crates/media/tests/webm_gif.rs` (picture, sound, timing, transparency) and the CLI's export test (the right frame, alpha, sound and length in WebM; frames and looping in GIF).
## Native: stills and Help (2026-11-09)

- **File > Export this frame as PNG**: the comp's size, 2K, 4K or 8K on the long side, with alpha, rendered on a thread (the status line says where it went). `app.still {out, size?}`.
- **Help** menu: **Keyboard shortcuts** (F1 toggles it) and **Third-party licences** (THIRD-PARTY.txt beside a packaged executable). `apps/desktop/e2e/still-native.mjs` checks a 4K RGBA still and F1.

## Native: track headers, recent projects, monitor zoom (2026-11-09)

- **Track headers** (picture, sound and automation): double-click renames in place (Enter keeps, Esc drops); right-click has Rename, Add a track above, Move up / down, Blend and opacity, Auto-select (ripple edits act on it too) and Delete track.
- **File > Open recent** (the last ten, newest first; a missing file drops off the list) in `%LOCALAPPDATA%\moshpit-native\recent.json` (`MOSHPIT_RECENT_FILE`; off under `MOSHPIT_CONTROL_FILE` without it, so tests never touch the real list). **Ctrl+N** makes a new project. The **window title** is the project's name, with • while unsaved.
- **Monitor zoom**: the wheel zooms at the pointer (up to 16×), middle-drag pans, double-click fits; zoomed previews render bigger (up to the comp's size) so they stay sharp.
- `app.input` takes typed text, the right button and the wheel, and answers the monitor's view too. `apps/desktop/e2e/tracks-native.mjs`.

## Native: codec mosh (2026-11-09)

- **Codec mosh** is in the app, in process (no ffmpeg): right-click a clip whose source is an H.264 video for **Codec mosh: drop keyframes** (the clip re-rendered with its keyframes left out, so each new shot smears the last one's pixels) or **Codec mosh: into next clip** (the touching video clip after it spliced in without its keyframe: its motion moves this clip's last picture). The render runs on a thread with progress in the status line; the result (an H.264 MP4, at most 1920 on the long side) goes in the bin as "name (mosh)" with its pieces recorded, and into the clip (a splice covers both clips), one undo step. Saving copies it beside the project. `media::mosh` (the N0 spike's feed, made a library; `crates/media/tests/mosh.rs` checks a spliced clip's motion carries the old picture), `app.mosh {clip, next?}`, `apps/desktop/e2e/mosh-native.mjs`.
- Not yet: the Electron app's extra cuts at markers (it re-encodes with keyframes there first), other codecs than H.264, and the live mosh effect NATIVE-PLAN §5.3 aims for.

## Native: comps (2026-11-09)

- The transport bar has a **comp switcher**: every comp (the main one marked), New comp and Duplicate. Switching edits that comp: the playhead goes to its start, the selection and loop clear. The rack's Comp tab names the comp, and (when it isn't the main one) **Make main** and **Delete comp** (refused while another comp uses it).
- **Nesting**: the bin lists the other comps; + or double-click nests one on the timeline at the playhead, right-click opens it. A mosh clip's Add source lists comps too, and a nested clip shows its comp's name and has **Open comp** on its right-click menu. `app.comp {open?, new?, duplicate?, nest?}`; `apps/desktop/e2e/comps-native.mjs`.

## Native: editing tools (2026-11-09)

- **Tools** (A, T, B, and buttons in the timeline bar), as in Resolve and the Electron app. Selection: drag moves, edges trim, Alt-drag slips the content under the clip, Ctrl-drag drops a copy. Trim: edges ripple-trim (the clips after follow), Alt on an edge rolls the edit point with the neighbour, the top half slips, the bottom half slides the clip between its neighbours. Blade: click a clip to cut it there (snapped). Picture clips; sound and automation clips keep move and trim.
- **Multi-select**: Shift- or Ctrl-click adds or removes a clip; Y selects the selected clip's track from the playhead on, Alt+Y every track. Dragging a selected clip moves the whole selection; Delete (Shift: ripple), D (disable / enable), **, .** (nudge a frame, Shift 5) and Ctrl+G (combine into a mosh clip) work on all of it, each one undo step.
- **Ctrl+C / Ctrl+V**: copy picture clips, paste them at the playhead from the selected track down, spacing kept. **Up / Down** jump to the previous / next edit point. **Ctrl+K** splits too, **Shift+Z** fits the view.
- **J / K / L**: L plays (again: 2×, 4×, 8×), J runs backwards (again: faster), K stops. Shuttling moves the playhead and the monitor shows what it can render, without sound.
- `app.input {events}` feeds keys, copy / paste and the mouse to the window (through egui, as real input) and answers the timeline's layout, so scripts drive the UI; `apps/desktop/e2e/editing-native.mjs` uses it for all of the above.

## Native: pick from the monitor (2026-11-09)

- Every colour setting (effects, base mix, generators) has a **Pick** button, and so has an anchor (Track's Anchor X with its Y): the monitor gets a crosshair and an accent border, shows what a click would set (the colour swatch and hex, or the point as 0–1), and a click sets it, one undo step (x and y together). Esc cancels. The colour comes from the picture shown. `app.pick {effect, key, u, v, color?}` does the same from the control API; `apps/desktop/e2e/pick-native.mjs` checks both.

## Native: generators (2026-11-09)

- **+ Solid, + Gradient, + Text** in the bin: a generator at the comp's size goes into the bin and onto the timeline at the playhead (on the selected track), one undo step. Its settings show under its source on the clip's rack and edit the generator itself (every clip using it follows; its hash follows, so caches re-render). Right-click a setting to automate it or give it an LFO. The text generator's Font is a list of the installed fonts (`engine::fonts::families`), with a field for any name or CSS list. `app.generator {type}` does the same from the control API; `apps/desktop/e2e/generators-native.mjs` adds all three, undoes one and edits the text.

## Native: portable saves (2026-11-09)

- Saving copies media the app made itself (frozen tracks, resamples: anything not an imported file, a live input or a generator) from the app's cache into `<name>.media/` beside the project, as the Electron app does, and the project points at the copies (relative in the file). Before, a project with a frozen track opened elsewhere without its video. A copy already there isn't made again.

## Native: clip time and audio clips in the rack (2026-11-09)

- A clip with a media or comp source has a **Time** section: speed (¼× to 16× on a log slider, double-click for 1×; linked sound follows, tape-style), reverse, and at the end: hold the last frame, loop or ping-pong.
- **LFO animators**: right-click an effect or base-mix setting > Animate with an LFO (Remove the LFO takes it off). The animator shows under the setting: shape, sync (tempo with note divisions 1/32 to 8 bars, per clip, per second), rate, min, max, phase, chance (step and random shapes) and the from / to window; an effect with LFOs says so in its header and starts open.
- Selecting an **audio clip** shows its panel: gain, fade in and out (frames), speed and reverse (a linked picture clip follows), and its track: name, volume, mute, solo, remove.

## Native: autosave and recovery (2026-11-09)

- Every 30 s unsaved work is written as a snapshot (one per project, or "untitled"; in `%LOCALAPPDATA%\moshpit-native\autosave`). Saving, from the window or the control API, removes it, and a clean quit removes this session's. When the app crashed or was killed, the next launch asks "Recover unsaved work?", newest first: Recover brings the project back unsaved at the comp and frame it was on, Discard drops it. `app.recover {recover?}` answers from scripts; `MOSHPIT_AUTOSAVE_DIR` / `MOSHPIT_AUTOSAVE_SECONDS` move it and change the interval, and a session driven by a script doesn't autosave unless the folder is given. `apps/desktop/e2e/recover-native.mjs` kills the app mid-edit and recovers.

## Native: tempo, snapping and the loop region (2026-11-09)

- **Tempo** in the timeline's toolbar: BPM (drag or type), Tap, Detect (BPM and downbeat offset from the selected audio clip, or the first, with its key in the status line; the analysis runs off the UI thread and is cached), the offset in seconds and beats per bar (2/4 to 8/4). The transport shows bar.beat at the playhead.
- **Beat grid and snapping**: the ruler shows beats (or bars when beats crowd), with bar numbers, and faint lines run down the lanes. Clip moves and trims snap as the Electron app's do (off / frames / beats / bars, beats by default, N cycles; markers, other clips' edges, the playhead, 0 and the end pull within 8 px; a move snaps whichever edge lands nearer). M drops a marker at the playhead.
- **Loop region**: I and O (or In / Out in the transport) set it at the playhead, Clear loop removes it; the ruler shows it (drag its edges to resize it or the band to move it, snapped like clips) and the lanes outside it dim. A timeline fitted to the comp refits when the comp's length changes. Playback starts at its in when the playhead is outside it and goes round it, the sound too (the player's `to` / `loop_from`; the audio output wraps with it, which also fixes sound going silent when a whole-comp loop came round), and Export defaults to it. `app.loop {in, out}` sets it from scripts; `apps/desktop/e2e/tempo-native.mjs` checks tempo, the loop and the window.

## Native: the EffectCraft spike (2026-11-08)

- **EffectCraft compositions as media**: import an `.ecproj` (EffectCraft's project file) and it joins the bin as a silent video of its main composition, rendered by EffectCraft's compositor: text with animators, shape layers, repeaters, masks, precomps, AE expressions. On a track it takes glitch chains, inserts, automation, freeze and export like any clip (`crates/motion`; footage inside the project doesn't draw yet).
- `apps/cli/tests/motion.rs` builds a title comp in code, glitches it on the timeline and exports it; about 19 ms a 720p frame and 40 ms at 1080p. The CLI grows from 29 to 60 MB, the app by about as much (NATIVE-PLAN E0 has the measurements and the open questions).
- **Footage inside compositions** (2026-11-09): video, still and image-sequence layers in an `.ecproj` now draw, decoded by the same media library as the timeline (FilmCraft for video, our PNG/JPEG for stills), with frames picked as EffectCraft picks them (loops, holds) and paths relative to the project's folder. A missing file is reported once in the monitor's problems, and the rest of the comp still draws.

## Macros (2026-11-04)

- A comp has up to eight **macros** (Ableton's rack macros): knobs on the Comp tab that turn several settings at once, each over a range of its own. Right-click any slider → "Map to macro …" or "Map to a new macro"; the Macros panel lists each macro's settings with their lo → hi range (% of the setting's range) and lets you rename, turn and remove it. A setting maps to one macro at a time, mapping it again moves it, and a setting that goes (an effect removed) drops off.
- A macro is a target like any slider: right-click its knob to automate it with a curve, follow audio, or learn MIDI/OSC. The engine resolves macros per frame after the curves: a setting with a curve of its own keeps the curve, followers add on top of a macro's value, and generator settings follow too. A mapped setting wears a ◉ badge with its live value, and macros count in a freeze's signature.
- New commands `macro.add`, `macro.remove`, `macro.set`, `macro.map`, `macro.unmap`; `{macro: id}` as an automation and control target. Engine and project unit tests; the automation e2e maps Grain to a new macro, turns it, narrows the range and unmaps.

## Returns hear the tracks above them (2026-11-04)

- A return track now hears every track that sends to it, above or below it in the stack, as a bus would: a sender above it renders first and the composite reuses that picture. Two things it still can't hear: a track above it whose clip mixes from the tracks below (its picture would have to contain the return's own), and another return above it (two returns feeding each other would never finish). Those sends are ignored. The send lists in the Mixer, the Sends panel and the lanes' "+ setting…" now offer every return. Engine test: a return under its sender shows it, a mixing-from-below sender above is ignored.

## Dissolve and wipe on the GPU (2026-11-04)

- Dissolve and wipe render as one shader pass when the worker has a GPU (two uploads, a draw, a readback), the same per-pixel mix as the CPU path to within rounding; bleed, stutter and slit-scan stay on the CPU, where their block and line work lives. Engine tests compare the two paths for dissolve and every wipe direction.

## Insert stages are cached (2026-11-04)

- A track insert's steps now go through the stage cache like a clip's chain, keyed on the clip picture they start from. Editing another track, a later step of the insert, or scrubbing back to a frame already rendered no longer re-runs the insert from its first step; a change to the clip under it, or to the insert's own steps, renders again as before. Returns (a sum of sends) and frames under a transition still run uncached. Engine test: the same frame again does not run the insert's effect, and an edit to it renders as cold.

## Stale freezes (2026-11-04)

- A freeze now records a signature of what the track's render depended on: its clips and insert, the comp's size, rate, seed and background, the tempo, the media and generators it shows, the comps it nests, the tracks under it when a clip mixes from below, and the automation (with its curves) aimed at any of that. When any of it changes, the ❄ on the header and the mixer strip turns amber (stale) and its click refreezes: the track renders again from its clips and the new video replaces the old one. Mixer settings and the freeze itself don't count. Freezes from older files have no signature and never read as stale. `freezeSignature` and `freezeStale` in the project package; unit test for what counts; the timeline e2e reseeds the comp, sees the ❄ go stale and refreezes.

## Tracker goldens back in the green (2026-11-04)

- The two blob-tracker goldens that failed by a hair since 2026-10-28 differed only in their label rows: Playwright's Chromium was updated (1228 → 1248) the day the goldens were made, and the newer build draws the fallback monospace text slightly differently. Regenerated with `pnpm goldens`; only the six text-bearing goldens changed, and all 44 pass again.

## Playback survives a stalled audio device (2026-11-04)

- When the comp has sound, the picture follows the audio clock. An output device that has stalled (unplugged, or held exclusively by another app) leaves the Web Audio context "running" with its time stuck, and playback stuck on its first frame with it. The player now notices the audio clock not moving for 400 ms, hands over to the frame clock from where it stopped, and says so in the status bar; sound is off for that play. Found through the video e2e, which stuck on frame 1 on a machine in that state and passes again.

## Reseed every loop (2026-11-04)

- A new seed mode, **every loop of the source**: an effect re-rolls its randomness on each pass of the clip's video or nested comp when the clip loops or ping-pongs (Clip tab → Time), so a looping clip gets a fresh take every time round. The first pass looks as *fixed* does; a held source or a still never repeats (nest a still as a comp to loop it); the clip's speed and in-point count. Resolved per frame like the musical modes (`sourcePass`; `applyAutomation` takes the media and comps for the source lengths), so playback and export agree. Engine unit test; the video e2e sets it from the Seed menu.

## Take strip on the clip (2026-11-04)

- The selected clip shows its takes as a strip of chips along its bottom edge (Resolve's take selector): `c` is the comp seed, 1…n the takes, the one in use lit. Click a chip to switch, right-click to forget it; Shift+R still steps. Unselected clips keep the small `n/m` badge, as does a clip too narrow for the strip.

## Freeze and flatten (2026-11-02)

- Right-click the ❄ of a frozen track (header or mixer strip) to flatten it: the rendered video becomes the track's one media clip over the frozen span, and its clips, transitions and insert go, since the video has them baked in. The video stays in the bin as a resample, named after the track. Undo brings the frozen track back. `track.flatten` returns the clip's id; the clips' envelopes go with them.

## Automatable sends (2026-11-02)

- A track's send to a return is an automation target of its own (`{track, prop: 'send', to}`): right-click the send slider in the Mixer or the Clip tab's Sends panel to automate it with a curve or from audio, map it to MIDI/OSC, or pick "Track › send to …" from a lane's "+ setting…". Its lane sits under the sending track; the render reads the curve where one plays, the slider elsewhere. The send stays 0–1 and the target disappears with the return.
- Engine `trackProp` reads a track target (opacity or a send); the prefetch counts an automated send as live so a return's temporal effects get their history. Engine unit test for the target; the timeline e2e automates a send from the mixer and checks the render reads it.

## Auto-select on the headers (2026-11-01)

- The ⇅ button by a track's name (picture and audio tracks) is Resolve's auto-select: a ripple edit made on another track acts on this one too, so it stays in sync. A ripple delete, a ripple trim that shortens, and closing a gap take the same frames out of it (what lies inside goes, what spans them is cut around them, what follows moves left); an insert edit and a trim that extends push its later clips right. Off by default, so nothing changes in old projects; the usual choice for a song is off.
- Ctrl+K (Split) cuts the selected clip and every clip under the playhead on an auto-selected track, picture and sound, in one undo step. With nothing selected and no auto-select it still cuts the top clip.
- `track.set` and `audio.setTrack` take `autoSelect`; `clip.rippleTrim`, `clip.rippleDelete`, `gap.close` and the insert edits (`clip.addMedia`, `clip.paste` with `insert`) ripple the auto-selected tracks (`rippleOthers` in the project package). Locked and frozen tracks never follow. Automation lanes don't move (clip envelopes follow their clips already; track automation stays absolute).
- Fixed in passing: a clip split around an insert point kept its in-point on the tail, so the tail restarted the content; it now continues where it was.
- Unit tests cover the ripple delete, trim, gap and insert across tracks; the editing e2e toggles the headers, ripple-deletes across them and cuts them all with Ctrl+K.

## Modulation on the lanes (2026-11-01)

- An LFO animator shows under its track as a modulation lane (Ableton 12's modulation display): the sweep it covers as a band, its wave on top, sampled exactly as the render reads it (`compAnimators` and `animatorValue` in the engine list every animator with its clip's span and time base, and `applyAutomation` now runs on that list). Where a curve clip on the same setting plays, the curve wins, and the lane is dimmed there. The lane is read-only; its edit button selects the clip or track the setting is on, where the ∿ opens the animator.
- An audio follower clip draws as a band: from what it adds to (the curve on the setting, else the animator, else the slider) up or down by its amount, with the envelope it really follows (through the analysed audio, once that's in) as a line inside.
- A curve clip whose setting also has a follower is banded by the follower's reach around the curve.
- The automation e2e checks the follower's band and moving envelope, the animator lane and its override, and the band on a curve.

## The pencil (2026-11-01)

Ableton's draw mode for automation. **P** (or the ✎ on the timeline bar) is the pencil: drag across a curve clip and it draws **hold steps the size of the grid**, so a filter sweep becomes a 16th-note stutter or a per-beat ladder with one stroke. The step is a 16th with snap on beats, a beat on bars, a frame otherwise or with Shift held. Fast strokes fill every step between, the curve under the stroke goes, the curve after it comes back in the shape it had, and a stroke is one undo step. **A** goes back to the selection tool; Alt-drag still moves the clip. `drawSteps` in the project package does the maths (unit-tested), the automation e2e draws a stroke.

## Sound crosses transitions (2026-10-31)

A transition on a cut between linked clips now carries the sound across too. The outgoing clip's sound plays on under the band for the transition's length, fading out, while the incoming clip's sound fades in over it: an audio crossfade the length of the picture's, in Web Audio playback and in exports with the tracks' audio. No new data: `audioFades` works it out from the linked picture clip's transition, and at that edge the crossfade stands in for the clip's own fade. The outgoing sound clip shows a ⤳ badge and a dashed end on the timeline; the incoming one draws the fade-in. Nothing changes for unlinked sound or for cuts without a transition.

## Timeline small things (2026-10-31)

Four of the plan's loose ends. **Wipe** and **Slit-scan wipe** have a **Direction** (left to right, right to left, top to bottom, bottom to top; `clip.transition {dir}`). The transition band on a clip's head has an edge you **drag to set the length**. Audio clips have a **gain line** (Ableton's, Resolve's): drag it up or down, double-click for 1×; the clip's height runs from silence to 2×. The timeline bar has **Strips** and **Waves** toggles for filmstrips on video clips and waveforms on audio clips (remembered between sessions; off is lighter on a long timeline). Also fixed: an audio clip with a speed badge had lost its right-edge trim zone.

## Generators animate (2026-10-31)

Solid, gradient and text settings were drawn once per edit; now they animate like any effect setting. Every number, choice and switch on a generator has the **∿** animator button and **right-click → Automate** (curves, or follow the audio), and they can be MIDI/OSC-mapped. Text size pulsing on the beat, a gradient angle sweeping, a background flashing on onsets: `{media, param}` is the new automation target, `param.animate {media}` the command, and the picture is drawn per frame from the resolved settings (`generatorAt`), with the hash following them so caches stay right. Animators on generators run on comp time ("clip" sync spans the comp, since a generator can sit in several clips). The lanes' "+ setting…" menu lists the generators a track's clips show. Text content and the font stay static.

## Sound follows clip speed and reverse (2026-10-31)

A slowed, sped-up or reversed video clip used to keep its sound at 1× forwards. Now its linked audio clip takes the same speed and direction (and setting them on the sound sets the picture), tape-style: the pitch drops as it slows and rises as it speeds up, in playback (Web Audio's playback rate; a reversed copy of the buffer) and in exports (ffmpeg `asetrate` and `areverse`), so what you hear while editing is what the file gets. Audio-only clips have the same controls in a new **Audio clip** panel on the Clip tab (gain, speed, reverse) when the clip is selected, and show their speed at their tail. `audio.setClip {speed, reverse}` is the command; `audioSpan` works out the stretch of the file a window plays. Hold/loop/ping-pong past the end are picture-only: the sound stops at the file's end.

## Sends, returns and the mixer (2026-10-31)

Inserts, phase 2. **+ Return** in the Mixer adds a **return track** (Ableton's) on top of the comp: it has no clips; its picture is the tracks under it that **send** to it, each at its send level (the track's picture after its own insert), summed, then through the return's own insert, then blended like any track. So one effect can sit on a return and several tracks can feed it at different amounts, the way a reverb send works, and a track's send to a datamosh or feedback return gives the "wet" version a life of its own over the dry one. A return only hears the tracks under it (compositing order is the signal flow). Sends live in the **Mixer** (the Mixer button on the timeline bar: every track as a channel strip with name, blend, opacity fader, sends, mute, solo, insert and freeze) and in the Clip tab's **Sends** panel under the track insert. `track.addReturn`, `track.send {to, level}` are the commands; removing a return removes its sends; clips can't go on a return. Returns freeze like any track.

## Takes and Freeze (2026-10-31)

Step 6 of the timeline plan, the last of the editing steps.

- **Takes.** A clip keeps a list of seeds. With a clip selected (or under the playhead), **Variations** auditions six takes for that clip; clicking one keeps it on the clip and picks it (the comp seed is untouched, so the other clips keep their look). The Clip tab's **Takes** panel lists them: click one to use it, right-click to forget it, **New** adds a random one, **comp** goes back to the comp seed. **Shift+R** steps the clip to its next take (R still reseeds the whole comp), and a **take** trigger (Comp tab → Triggers) steps it on beats, bars, onsets, markers, MIDI notes or OSC, so a live set can flip a clip's look on the downbeat. A clip on a take shows `2/3` at its tail. Stored as `clip.seed` and `clip.takes`; `clip.take {seed | step | forget | clear}` is the command. Old files are unchanged (no take means the comp seed, as before).
- **Freeze** (Ableton's). The **❄** on a track header renders the track's own picture, over the span of its clips, to a ProRes 4444 video in the app cache and plays that in place of the clips, transitions and insert: a heavy track costs one video decode while you work on the others. Mute, solo, blend and opacity stay live; the clips sit greyed under a frost. Any edit to a frozen track (a move, a slider, a take…) asks whether to unfreeze; **❄** again unfreezes; the video leaves the project either way. Frozen tracks save and reopen (the video is copied next to the project like a resample), and exports play the frozen video too, so freeze what you are happy with. `track.freeze {media, from, to}` is the command; the render goes through the export queue with a new `onlyTrack` option, so clips that read the tracks below still see them.

## Text uses the installed fonts (2026-10-31)

The Text generator's **Font** was a fixed list of nine names. It is now any font on the machine: the box lists the installed families (Chromium's Local Font Access, granted by the main process) and shows the chosen one in its own face; a name can also be typed, including a comma-separated stack. Family names are quoted for the canvas (`fontFamily`), so names with spaces work. Old files keep working: the stored name was already a string.

## Transitions on edit points (2026-10-30)

Step 5 of the timeline plan. A cut can now be a **transition**: select the clip before it and press **Ctrl/Cmd+T** (or right-click → Transition into next clip) for a dissolve, then pick the kind and length in the Clip tab under **Transition**: **Dissolve**, **Wipe**, **Mosh bleed** (the incoming clip's motion drags the outgoing picture along and fresh blocks of the new picture arrive until it has taken over: the broken-keyframe look, done the way a decoder does it, with the new picture's blocks matched in the old one at the cut), **Stutter cut** (the two pictures alternate, the new one holding longer each time) and **Slit-scan wipe** (a slit sweeps across, freezing the new picture column by column). The transition plays over the incoming clip's first frames while the outgoing clip plays on underneath, so neither clip's timing moves (DECISIONS.md); it shows as a hatched band on the head of the clip it plays on. Ctrl+T on a clip that already has one removes it; a split leaves the transition with the half that touches the next clip. `clip.transition {type, length}` is the command; the sound isn't crossfaded (use the audio clips' fades).

## Clip regions: speed, reverse, loop, Consolidate (2026-10-30)

Step 4 of the timeline plan. Every clip has a **Time** panel (Clip tab): **Speed** (0.25× to 16×, frame-exact: slowed clips stutter, no blending; the clip's own length doesn't change), **Reverse**, and **At the end**: hold the last frame (as before), **loop**, or **ping-pong**. They apply to video and nested-comp sources; the clip's chain, seeds and envelopes stay on clip time. `clip.set` takes `speed`, `reverse`, `end`; defaults are left out of the file. **Consolidate (Ctrl/Cmd+J)**: renders the selected clip's span (the loop, if set) to a new video and makes it the clip's only source, Ableton's Ctrl+J; it is Resample range with the selection as its range. Engine: `sourceLocal` maps clip frames to source frames for both the render and the pre-decode walk. Linked audio is not retimed yet (BACKLOG).

## Track: the easy tracker (2026-10-30)

A **Track** effect that needs one click to set up. **Follow** a face (the nearest to the anchor; BlazeFace when the models are there, the classic skin finder when not), a **colour** (Pick from image), or the **brightest** or **darkest** patch. **Then**: *hold still* (shifts the frame so the thing stays at the anchor: a one-effect stabiliser), *centre*, *zoom in* (punch in on it), *mark* (a target), or *nothing*. **Pin a source to it**: in a mosh clip, any source (a text generator, a sticker PNG) rides on the tracked point at a size and offset you set. The anchor is set with **Pick point** → click the monitor (a new `pick` flag on number params, usable by any effect). Stateless per frame, so it scrubs, exports and renders in parallel with no drift; the card reports where it found the thing. Unit tests in `track.test.ts`; the smoke test covers the picker.

## Navigation: overview, follow, sections, Ctrl-drag copy (2026-10-30)

Step 3 of the timeline plan, the Ableton navigation set.
- An **overview strip** above the ruler: the whole comp as clip blocks (one row per track, mosh clips purple) with the window the timeline shows; drag the window to scroll, click anywhere to jump there.
- **Follow** (timeline bar, on by default): while playing, the view pages along when the playhead leaves it.
- **Sections**: markers with a length and colour. **Section** in the timeline bar makes one over the loop region ("Section n", colours in turn); it shows as a band on the ruler: click to loop and jump to it, double-click to rename, right-click to remove. `marker.add` / `marker.set` take `length` and `color`; plain markers are unchanged.
- **Ctrl/Cmd-drag a clip copies it** and drags the copy (its envelopes come along); a Ctrl/Cmd-click without a drag still adds to the selection.

## Clip envelopes (2026-10-30)

Automation that drives a clip's own settings (its effects, base mix and fit) now **travels with the clip**, as keyframes do in an NLE and clip envelopes in Ableton: move or slide the clip and its curves move; split it and the curve splits at the cut, the second part driving the second clip's copy of the effect; duplicate it and the curves are copied (linked, sharing the pattern) after it; delete it and they go. Trimming leaves them where they are, since the content stays put. Track automation (opacity, the insert's effects) is absolute and never follows a clip. Implemented as an `AFTER` hook (`packages/project/src/envelopes.ts`), so every command and the CLI get it; nothing changed in the file format.

## Automation lanes (2026-10-30)

Step 2 of the timeline plan. Automation now shows **under the track it drives**, Ableton style: a thin bar ("automation · n", fold caret, **+ setting…**) under each picture track with automation, then one lane per automation track holding only the clips that drive that track (its opacity, its insert's effects, its clips' effects and mixes). Clips no track claims (the final chain's, another comp's) stay as rows at the bottom. The **Lanes / Auto rows** button in the timeline bar switches back to the old picture. The storage is unchanged: lanes are a view of the same automation tracks and clips, so files, commands and drags between lanes work as before. `targetTrack` and `trackTargets` in automate.ts. Clip envelopes (automation that travels with the clip) are the next step.

## Sixteen new effects (2026-10-30)

Recreated from the kinds of effect the owner reaches for in other glitch tools (own implementations: CPU reference plus a GPU version with the same maths where the effect is per pixel). **Glitch:** Lens (barrel/pincushion), Splitter (alternating strips), Smear (light streaks / motion blur), Stretch (the stretched-pixels line, with wave and jaggies), Melt (noise-field drips; animate Phase), Shake (random frame throw; seed mode every frame for a tremor), Glitch blocks (thrown blocks with channel split), Strobe (flash every N frames: white, black, invert, transparent), ASCII (text rendering, five character sets). **Look:** Colour (brightness, contrast, saturation, hue, invert), Glow (threshold bloom with a tint), Blur, Solarize, Duotone, Dither (ordered Bayer), Edges (Sobel outlines). The value noise behind Melt is bit-exact between CPU and GPU (`vnoise`). Tests: `packages/engine/test/effects2.test.ts` (determinism, alpha, GPU parity within tolerances).

## Fit on media clips (2026-10-30)

- **Fix:** a dragged-in picture or video (a media clip) ignored its Fit: media clips rendered with a fixed "show the one source" base. The clip's fit params are now merged in (`baseOf`), so position, scale, rotation and contain work on every clip. Engine test added.

## Track inserts (2026-10-30)

The first step of the timeline plan (docs/TIMELINE-PLAN.md, inserts first): every picture track has an **insert**, a chain every clip on the track passes through after its own chain and before the track's blend, like a DAW channel's effects. The **fx** button on a track header opens it on the Clip tab (it also shows under the selected clip's own chain, as "Track insert: name"); it takes effects, drag-reorder, seed modes, LFOs, automation and triggers like any chain, and its temporal effects (Feedback, Stutter, Slit-scan…) read the track's earlier frames. Command target `track:<trackId>` for `effect.add`. Files: `track.chain`, absent when empty, so old files are untouched. A shared insert is a group (Ctrl+G); sends and returns come next.

## BPM and key on right-click (2026-10-30)

- **Key detection** joins the audio analysis: a chroma over the whole file, matched against Krumhansl-Kessler major and minor profiles (`estimateKey`); `analysis.key` is the name ("F minor"), root, mode and a confidence (how far the best key stands above the runner-up). Old cached analyses are remade on first use.
- **Right-click audio** (a bin item with sound, or an audio clip) shows the BPM and key with confidences, and **Detect BPM & key → set project tempo** sets the tempo and beat offset (as the Detect button does) and names the key in the status. Bin items with sound show "128 BPM · F minor" once analysed. The bin menu also places the audio on an audio track at the playhead.
- docs/TIMELINE-PLAN.md: the timeline workshop (Resolve × Ableton × FL Studio → Moshpit).

## Clip thumbnails and edge trims (2026-10-30)

- Clip filmstrips are scaled to the video's length and slid by the in-point, so a clip shows the part of the video it plays (before, every clip showed the start of the video, tiled).
- The trim zones at a clip's edges are the same 8 px the ↔ cursor shows (inside the border), so a drag that shows the resize cursor always trims; before, a pixel or two of the cursor zone moved the clip instead.

## Native: image modes (2026-11-11)

- Ten new effects, native only, at the end of Add effect:
  - **Droste:** the picture inside itself, for ever. Zoom loops.
  - **Shatter:** broken glass with cracks.
  - **Halftone:** ink dots, lines or squares, or CMY screens.
  - **Threshold:** two colours, or per channel.
  - **VHS:** row jitter, colour bleed, a rolling tracking band, snow, scanlines, fade.
  - **Coral:** Gray-Scott reaction-diffusion grown from the picture's bright parts, drawn as ink, a mask or a warp.
  - **Tiles:** mirrored, brick-shifted or scrambled, with gaps.
  - **Twist:** a whirlpool with pinch.
  - **Fly eye:** hex facets that magnify locally or each show the whole picture.
  - **3D wrap:** a sphere, cylinder or tunnel; spin and travel loop.
- Each effect has help on every setting, settings that hide when they don't apply, and comp-look Dry/wet / Chaos support where it has a strength setting.
- Tests: engine/tests/modes.rs (goldens, determinism, alpha, half-size, loops, and settings that do nothing) and apps/desktop/e2e/modes-native.mjs (listed, rendered in the window, Dry/wet on Twist, an LFO turning 3D wrap).

## Native: video read-ahead (2026-11-19)

- Video frames now come through one reader per file and size (`media::Library::video_frame_ahead`). Each reader decodes its file's frames in order, a few ahead of the latest requested, on its own small thread pool. Playback and export render up to 12 frames at once, which used to make one decoder jump back and forth to key frames. About 10% faster on a clip collaging four 1080×1920 videos (9.1 to 10.2 fps at 960 px). Rendering is still all on the CPU, and the full-size YUV-to-RGBA conversion, resize and fit of each video is most of that clip's cost. `cargo run --release -p media --example sourcecost -- <files>` times those steps.

## Native: video and the collage on the GPU (2026-11-19)

- Video pictures are converted, scaled and placed on the GPU (`gpu::video::VideoGpu`), one compute pass per picture:
  - The decoder's YUV planes go to the GPU as they are, with the same BT.601/709/2020 and range constants as FilmCraft's own RGBA conversion. Other formats are converted on the CPU first.
  - The clip's Fit (cover, contain, scale, turn, offset) is applied in the same pass. This replaces the full-size RGBA conversion, the cover resize and the canvas fit.
  - Readers keep decoded pictures raw (`media::Library::video_raw_ahead`).
- The collage base mix is drawn on the GPU (`gpu::video::Mixer`, the engine's new `Gpu::base_mix` hook). The pieces come from `basemix::collage_pieces`, the same random numbers in the same order, and the CPU now draws from that list too.
- The app's monitor, playback and exports, `cli play`, and `cli render --gpu` use the GPU. `MOSHPIT_GPU=off` keeps the CPU, and so does a machine without a GPU adapter. A render picks up its media provider's GPU (`Provider::gpu`) when it isn't given one.
- A clip collaging four 1080×1920 videos, measured with `cli play --headless` on an RTX 3060 laptop:

  | Size | Before (CPU) | Now (GPU) |
  |---|---|---|
  | 960 px | 9.7 fps | 24 fps |
  | 1280 px | about 13 fps | 24 fps |
  | 1920 px | 2.3 fps | 23.8 fps |

- Tests:
  - `crates/session/tests/gpu_video.rs`: GPU placement against the CPU's cover / fit, delta ≤ 0.8 and SSIM ≥ 0.997.
  - `crates/gpu/tests/video.rs`: the GPU collage against the CPU's, delta ≤ 0.06, with the generator left in the same state.
  - Both are skipped without an adapter.

## Native: text drawn at its own size (2026-11-19)

- `fill_text` drew every string through a mask the size of the whole canvas: it allocated it, ran the text gamma over all of it, and blended a full-canvas rectangle. Now:
  - only the text's box (plus 2 px) is gamma-corrected and blended;
  - the mask is a blank kept per thread and cleared after use;
  - font lookups are cached per family list and weight.
- Same pixels: parity, probes and the timeline oracle pass unchanged.
- 90 labels on a 1280×720 canvas take 2.7 ms, down from about 200 (`cargo run --release -p engine --example textcost`). Tracker with point labels drops from 226 to about 12 ms a frame. A project with Tracker labels over four collaged 1080×1920 videos now plays at 24 fps at 1280 px throughout; it was 12 fps.
- `cli render … --frame <n> --times` prints each effect's milliseconds for that frame, as the rack shows them. The first render in a process includes loading the system fonts.

## Native: Blob tracker replaces the overlay's blob mode (2026-11-24)

- **Blob tracker** (`engine/src/effects/blobs.rs`) is the one place blobs are tracked now:
  - **Detection:** bright, dark, a key colour, every colour, skin, a cut-out, or **motion** (the change from the previous frame).
  - **Tracking:** IDs, trails and smoothing, as before.
  - **Box shapes:** rectangle, square, ellipse, circle, corner brackets, with padding.
  - **Box fills:** hatch, invert, random patch, X-ray, duotone, glitch, solid.
  - **Markers:** dot, plus, cross, polygon (3–12 sides, filled or outlined), turned, with plus/cross stretched to the box.
  - **Connections:** chain, nearest, star, full, minimum spanning tree, each routed straight, as a spline, a smooth bend, a step bend, or circuit traces. Bend amount, balance and corner position shape the routes; there is a length limit.
  - **Grid:** rulers on the edges with projection lines, or Cartesian axes, in pixels or percent.
  - **Readouts:** ID, coordinates, dimensions, area, hex, percent, matrix, in any installed font, on a chip or bare.
  - **Style:** colour or colour by blob, line width, opacity.
- The Tracking overlay keeps mesh, points + lines and face mesh. Its blob mode and blob settings are gone. Old projects open with it turned into a Blob tracker with the same detection and look (`Resolver::upgrade`). The two blob recipes use the Blob tracker's new looks.
- The canvas gained `bezier_to` and `close_path`.
- Tests:
  - five Blob tracker goldens in `engine/tests/modes.rs`, plus a test that old projects convert;
  - the Blob tracker in `modes-native.mjs`;
  - parity, schema, recipe and command checks skip what changed on purpose (`CHANGED` lists).
- Motion with trails asks for one earlier frame per trail frame; with trails off it plays at 24 fps over four collaged videos.

## Native: blocks, strips and track blends on the GPU (2026-11-24)

- **Blocks and strips** come from shared piece lists (`basemix::blocks_pieces` and `strips_pieces`), the same random numbers in the same order. The CPU draws the same rectangles as before, and the GPU draws them with the collage shader.
- **Track blending** (all 10 modes, any opacity) runs on the shared video GPU. The shader is assembled from the effect kernels' blend section in `kernels.wgsl`, so there's one blend for both. A blend it doesn't draw stays on the CPU.
- Tested against the CPU in `crates/gpu/tests/video.rs`: blocks and strips are exact (delta 0.00); blends are within delta 0.66, SSIM ≥ 0.998.
- Exports have a `gpu` switch (`session::export::Job`): on for the app's exports, and on for `cli render` only with `--gpu`. That keeps the CLI's export tests checking the CPU: a PNG sequence matches single-frame renders exactly. Before, the CLI's exports already went through the shared GPU without `--gpu`.
- Measured: four collaged videos over four in blocks, with a Blob tracker, play at 24 fps at 1280 px and 9–15 fps at full 1920 px. Without the GPU: 1 and 0.3 fps. What's left at full size is copying: each picture is read back from the GPU and sent up again between placement, mix and blend.

## Native: a clip's videos placed and mixed on the GPU in one pass (2026-11-24)

- When every source of a clip is a video and nothing in its chain reads the sources (Face glitch, Datamosh and Track do), the media provider places all of them and mixes them in one GPU command buffer (`Provider::videos_mixed` → `VideoGpu::place_and_mix`):
  - each picture is placed straight into a layer of one texture array;
  - the clip's mix plan (single, collage, blocks, strips; `basemix::mix_plan`, the same random numbers) draws from those layers;
  - only the mixed picture is read back.
- The render continues from there (`pipeline::render_mixed`, the second half of `render_fitted`), with the same stage cache keys. Other clips take the earlier path.
- That's one readback per clip instead of a readback and an upload per video. The four-videos-per-track project (collage + Blob tracker over blocks) now plays at 23–24 fps at full 1920 px, up from 9–15.
- `crates/session/tests/gpu_video.rs` renders whole frames this way and without the GPU, for single, collage, blocks and strips through an effect: delta ≤ 0.70, SSIM 0.998.

## Native: Glyphs replaces ASCII (2026-11-24)

- The `ascii` effect is now **Glyphs** (`engine/src/effects/glyphs.rs`).
- **Styles:**
  - Character sets: classic, soft, heavy, hex, letters, digits, binary, symbols, kana, braille, data, custom text.
  - Drawn: blocks, pixel graphics, quadrants, vertical and horizontal bars, waveform, pinstripe, dither, shapes, lines and circles, halftone, tech grid, strokes turned along the picture's edges, ripple.
- **Controls:**
  - a second style mixed in by share of cells;
  - cells that grow 2× or 4× where the picture is bright or flat;
  - gamma, density, invert, hide below;
  - colour from the picture, one ink, four steps, or a gradient;
  - background (black, transparent, picture, dimmed picture, a colour), blend (normal, screen, add, multiply, difference) and amount.
- **Glitch:** rows pushed, glyphs swapped and colour split, at random or by brightness, edges or the cut-out. Automating it from audio makes it hit on the beat.
- **Motion:** strip offset, echo frames, stepped time, flicker, line switch.
- **Speed:** each glyph is drawn once per style and size into a cached stencil, and cells are stamped from those. About 35–47 ms per 1080p frame on one thread (`cargo run --release -p engine --example glyphcost`).
- **Old projects:** "colour from picture" off becomes the single-ink colour mode; the other settings keep their keys.
- **Tests:** 16 Glyphs goldens and an old-settings test in `engine/tests/modes.rs` (`MODES_LONG=1024` saves the renders at a size you can read). The three old ASCII parity cases are now in `CHANGED`.

## Native: Pixel sort rebuilt (2026-11-24)

- Pixel sort (`engine/src/effects/sort.rs`) sorts strips along **any angle**: every pixel belongs to one line at that angle, lines are cached per size and angle, and they sort in parallel.
- **Simple and Advanced controls:** Simple shows the threshold band, Affect and Angle.
- **Detection:**
  - thresholds 0–1, sorting inside or outside them;
  - trigger and sort-by keys: luminosity, red, green, blue, min, max, saturation, hue; sort-by also has XOR;
  - trigger from / sort from another source of the clip;
  - fill to the edge, and only inside or outside the cut-out.
- **Strips:**
  - stretch (factor, priority);
  - pop, everywhere or ramped along the strip;
  - blur along strips;
  - block width and height (a grid of tiles);
  - invert, mirror;
  - lower resolution, optionally pixelating the background too;
  - cycle, growth, offset and random offset (seeded), feather at start and end;
  - noise breaks (amount, scale, detail).
- **Output:** sorted, gradient, first, last, matte or map; preserve alpha.
- **Speed:** keys and the band are computed once per frame, and strips are bucket-sorted. 11.6 ms per 1080p frame in `cli bench`'s effect list (was 27.3), and the half-res preview with pixel sort runs at 31.8 fps (was 26.5). `cargo run --release -p engine --example sortcost` times settings on a harsh synthetic image.
- **Old projects:** direction becomes the angle, 0–255 thresholds become 0–1, the sort key, max streak becomes block width, reverse becomes invert, and edge strips stay sorted.
- **Tests:**
  - effects changed on purpose are one list, `engine::effects::CHANGED` (tracker, ascii, pixelsort); parity, schema and recipe checks skip cases that use them, and loader and command comparisons leave out their settings;
  - the timeline oracle's cases that use them, and the CLI's Classic mosh recipe render, are held to native goldens (`crates/timeline/tests/oracle-native`, `apps/cli/tests/goldens`; `GOLDEN_UPDATE=1` rewrites them);
  - nine Pixel sort goldens and an old-settings test are in `engine/tests/modes.rs`.

## Native: Glitch map, CRT and Solo (2026-11-24)

- **Glitch map** (`engine/src/effects/glitchmap.rs`):
  - corruption steered by a map: this picture, or another source of the clip, read by brightness, a channel or saturation, optionally inverted;
  - past a level, it damages in blocks or pixel by pixel: pushes sideways and up/down, tears rows, splits colour, crushes colour, smears.
  - Any effect whose source picker points at a source now counts as reading the clip's sources (`pipeline::reads_sources`), so that clip keeps its separate source pictures.
- **CRT** (`engine/src/effects/crt.rs`):
  - aperture-grille, shadow or slot mask, scanlines, curvature with dark corners, bloom, vignette, colour-gun convergence;
  - rolling, interference, signal dropouts and flicker that move with the frame;
  - mask and scanlines fade out when they'd be finer than 1.5 px, so small previews don't show moiré.
- **Solo** in the rack: S on an effect leaves only it on in its chain, and S again turns the others back on as they were. Soloing another effect in the same chain keeps the first set of others to restore. Each is one undo step. Checked in the real window with clicks through `app.input`.
- Tests: seven goldens in `engine/tests/modes.rs`; both effects in `modes-native.mjs`.

## Native: Blob tracker sees objects, bodies and faces (2026-11-24)

- New sources in **Detect** (`engine/src/effects/blobs.rs`):
  - **faces**: the face detector's boxes, or the skin-tone finder without models;
  - **people**: the selfie segmenter's mask. A person's parts are grouped on a coarse grid with small gaps closed, because the segmenter often loses a neck or an arm;
  - **objects**: 80 COCO kinds (EfficientDet-Lite0). Each object has a name and a confidence. **Min confidence** and **Only these objects** (names, comma-separated) filter them;
  - **pose**: 33-point bodies. **Skeleton** draws the bones with the chosen route style and puts markers on the visible joints;
  - **saliency**: where the picture stands out (opponent colour against the frame's mean and the surroundings), with no model. **Heatmap** overlays the map in turbo colours.
- Readouts gain **name**, **confidence** and **name + confidence**.
- **Draw on** chooses the background: the picture, black or transparent. **Matte** draws nothing; the boxes become the alpha, so later effects with cut-out options follow the objects.
- **Palette** replaces the colour-by-blob switch. The options are one colour, the blob's own colour, random, poppy, military, pastel, turbo, red alert, neon, sunset, retro and night vision. Objects of the same kind share a colour, and random colours stay put from frame to frame. Old settings convert on load: `byBlob` becomes `palette: "blob colour"`.
- Styling: **corner radius** for rectangles and squares (matte uses it too), and an **own fill colour** for hatching and solid fills.
- Vision (`vision/src/detect.rs`):
  - `Models::objects` runs MediaPipe's object detector on our TFLite interpreter. The file has no post-processing operator, so anchors, box decoding and NMS are in Rust. Input is the frame stretched to 320 and sampled at pixel corners; on the drawn test scenes the classes, boxes and confidences match MediaPipe's ObjectDetector to three decimals.
  - `Models::poses` runs the pose landmarks model from `pose_landmarker_lite.task`. A minimal reader pulls the model out of the stored zip. MediaPipe's own pose detector is sparse and this interpreter can't run it, so bodies are found differently:
    - in the detector's person boxes;
    - else in the segmenter's body box;
    - else in the whole frame, where a much surer presence is required.
    - On the drawn figure the points land within 2.8% of MediaPipe's.
  - Both are memoised by frame in `Host`. The engine's `Vision` trait gains `objects` and `poses`, with `OBJECT_CLASSES` and `POSE_EDGES`.
- Models: `efficientdet_lite0.tflite` and `pose_landmarker_lite.task` are added to `pnpm models` (Apache-2.0, checksum-pinned). Without them the new sources say so in the effect's note. `cargo run -p vision --example ops -- <model.tflite>` lists a model's operators and whether the interpreter loads it.
- Tests:
  - `vision/tests/detect.rs` checks against `tests/oracle/detect.json` from the new `packages/engine/oracle/detect.oracle.ts`, and runs the Blob tracker through every model source;
  - three new goldens and an output-mode test in `engine/tests/modes.rs`;
  - saliency and drawing on black in `modes-native.mjs`.

## Native: motion graphics in the rack (MG1, 2026-11-24)

- **+ Motion** in the bin makes a motion comp at the comp's size and rate, puts it on the timeline, and selects its clip. Motion comps are kept inside the `.mosh` file, in the media item's `motion`. An imported `.ecproj` is copied in.
- **The rack's Motion layers section** (with a motion clip selected):
  - **Layers:** add text, rectangle, ellipse, star, polygon, solid or null; pick, rename (double-click), show/hide, reorder, duplicate, delete.
  - **The picked layer's properties**, generated from EffectCraft's property tree: transform, the text (content, size, tracking, fill, font, justification, stroke), shape contents and effects.
  - **Keys and expressions:** a key toggle at the playhead (right-click stops animating), previous/next key, an expression per property, and `+ Effect…` from EffectCraft's library (searchable).
- **Edits:** every edit runs `motion::edit` on the document and writes it back with the native-only `media.motion`, one undo step each (a drag is one step), and draws at once.
- **Removed:** a first version that ran EffectCraft's own editor in a separate Motion window was built and dropped the same day: a second window was poor for the workflow (DECISIONS.md). Its egui and winit forks went with it.
- **Control API and tests:**
  - `app.motion {new?, edit?: op, media?}` drives the same operations.
  - The tests are `crates/motion/tests/edit.rs` and `motion-rack-native.mjs`.

## Native: beats, bars and transients, DJ-software style (2026-11-24)

- **What the analysis finds** (`audio/src/analysis.rs`, analysis version 2; analyses kept from before are made again):
  - **Beat grid:** every beat, tracked by dynamic programming (Ellis 2007), so the grid follows drift and pushed beats. On a song speeding up from 118 to 124 BPM the tracked beats hit 100% while one fixed grid hits 50%.
  - **Downbeats:** the first beat of each 4/4 bar, from where the low end hits and the harmony changes.
  - **Transients:** each hit with its strength and band:
    - **low** (kicks, bass): the low end rises at least half as much as the mids;
    - **high** (hats, cymbals) or **mid** (snares, claps): split by the centre of the hit's energy, at a line found from each song.
    - Faint ones (tails, ghost notes) are left out.
  - The onsets, tempo and key are unchanged and still match the TypeScript analysis.
- **The app:**
  - Sounds are analysed in the background the first time they're shown (as the Electron app did on import). The bin shows "analysing…", then BPM and key.
  - **Detect** puts bar 1 on the first detected downbeat.
  - Audio clips show their beats (faint), downbeats (orange) and transients: red low, yellow mid, cyan high. **Beats & hits** in the timeline's view options turns them off.
  - Downbeats and clear transients are snap targets.
- **Triggers:** new sources **kick**, **snare**, **hat** and **downbeat** (a track's detected low, mid and high hits, and its bars).
- **CLI:** `cli analyze` reports beats, bars and transients by band.
- **Test material:** `cargo run -p audio --example groove -- out.wav` writes a test groove.
- **Tests:**
  - `audio/tests/beats.rs`: a steady and a drifting groove with known beats, bars, kicks, snares and hats;
  - `modulate/tests/hits.rs`: hit triggers placed through clips;
  - `beats-native.mjs`: in the window.

## Native: automation clips on motion graphics (2026-11-24)

- **Automating a property:** right-click its name in the rack's Motion section and pick **Automate X: curve** or **Automate X: follow audio**. Each component of position, anchor, scale, colour and so on is a target of its own.
  - The clip lands on an automation track named after the layer and property ("Motion > Title > Position X") and spans the motion clip.
  - It plays like any automation clip: curves from shared patterns, audio followers, macros mapped to it. An automated property's name shows lit.
- **Targets** are the media item and `mo:layer:prop:dim`, as a generator's settings are:
  - each frame, `modulate::motion_at` collects what curves set and audio adds;
  - the renderer (`motion::doc_frame_driven`, `motion::edit::drive`) applies them over the property's range. A property's keys give way for the frame; its expression still runs.
  - The ranges: position and anchor across the comp, scale 0–400%, opacity and percents 0–100, angles 0–360°, colours 0–1, sliders their range.
  - The command layer reads these targets through a hook the host installs (`session::files::install_motion`), so a new curve starts where the property is.
- **Tests:** `crates/motion/tests/edit.rs` (ranges, drives); `motion-rack-native.mjs` (a ramp clip moving a text layer, undo).

## Native: tempo detection fixed for fast songs (2026-11-24)

- **The bug:** a 174 BPM jungle track ("Jungle Temple") read 115.4: two thirds of its tempo. The old search weighted every tempo toward 120 BPM, which let a weaker 2/3 relative win.
- **How the tempo is picked now** (analysis version 3; analyses kept from before are redone):
  1. The candidates are the strongest periodicities, plus their doubles and halves.
  2. The winner is the one the music hits most on its own beat grid. A 2/3 or 3/2 grid lands on a hit only every other step.
  3. The reported tempo is its double or half when that lands in 90–180 BPM and is nearly as strong, as DJ software does: jungle's 87 reads as 174.
  4. The BPM comes from a line fitted through the tracked beats.
- **Results:** Jungle Temple reads 174, and test grooves at 174, 140, 124, 120 and 90 read as themselves. The TypeScript reference beat (made at 124) read 125 before.
- **×2 and ÷2** next to the BPM field switch between half time and double time.

## Native: fixes: motion text fonts, sound clip fades off screen (2026-11-24)

- **Fonts in motion text:** the font list in the rack only offered EffectCraft's bundled fonts, so no installed font could be picked. The system's fonts are now scanned at startup, and the rack has a font picker and a style picker (the font's own styles) in place of the text field.
- **Sound clip fades:** a sound clip's fade and gain line was drawn over the track headers when the clip was scrolled partly off screen. It is now drawn only inside the clip's visible box, and the fade handles hide when they're off screen.

## Native: playback of clips of several videos, much faster (2026-11-25)

- **The symptom:** a project with two clips of four 1080×1920 videos each (ping-pong ends) played at 6 to 22 fps, and seemed worse with a difference blend. The blend was not the cause: it costs the same in every mode (about 26 ms on the GPU). The time went into decoding the videos.
- **Opening a file once:** threads opening the same file at once each opened and probed it (a decode from its first key frame), and all but one were thrown away. Starting playback on twelve render threads decoded every video twelve times over (up to 10 s before the first frames). They now wait for one open.
- **The read-ahead:**
  - It has one thread per file read at once, up to one per core; before, it had a quarter of the cores (3 here), so a clip of four videos always had one waiting its turn.
  - Frames asked for just behind it step it back instead of being decoded beside it (FilmCraft decodes a frame asked for during another decode of the same file on a private decoder, from its key frame).
  - Played backwards (a ping-pong end, a reversed clip) it decodes 24 frames at a time below the playhead, in order, from one key frame, instead of restarting at the key frame for every frame.
- **Results** (four 1080×1920 H.264 videos, twelve threads asking, as playback does): starting 4.5 → 29–34 fps, forwards 8–10 → 32–36 fps, backwards 9–17 → 27–45 fps. The decode wait in a frame went from 130–680 ms to about 32 ms, and the project plays at 17–24 fps of 24 at 960 px.
- **First frame with text:** the engine's fonts (blob tracker readouts, type) load on a thread at startup, so the first such frame doesn't wait about 100 ms. The blob tracker itself costs 5–10 ms a frame.
- **Tests:** `crates/media/tests/ahead.rs` (twelve threads forwards, then backwards: every frame right, three restarts at most to start, about one per stretch backwards; the old code restarted twelve times). `cargo run --release -p media --example pingpong -- <videos>` measures it on real files.

## Native: playback fixes found by testing other cases (2026-12-02)

Playback was tested on copies of a real project (two tracks of a four-video clip) changed eleven ways: blend modes, speed 2 and 0.5, reverse, one video, fifty cuts, a nested comp, motion graphics over it, each from the start and from the middle (`cli play --headless`).

- **Slow starts, by chance:** twelve render threads starting at once can ask for their first frames last first, and four new lowest frames in a row were taken for playing backwards. The read-ahead then decoded stretches below the frames and left the threads to decode their own from the key frame: about thirty decoder restarts and 3–5 fps starting four videos, on some runs and not others. Playing backwards now also needs the frames to have moved more than 16 frames down. Starting: 3–5 → 28–30 fps.
- **Faster clips read ahead further:** the read-ahead reads 8 frames ahead (was 4), times the step between frames asked for (a clip at twice the speed asks for every other one). Four videos at twice the speed: 11–12 → 17–19 fps forwards, 8–11 → 15–19 backwards; at normal speed 22–24 → 35–36 forwards, 17–18 → 25–27 backwards.
- **A hang:** with the read-ahead's memory full (twelve threads rendering ahead at twice the speed through a slow chain), a frame a thread waited for could be dropped, the reader filled a new slot, and the thread sent it back for that frame for ever (hours on five cores). A waiting thread now looks its frame up on every wake, and frames being waited for are never dropped.
- **Results:** the project plays at 23.9 fps of 24 (was 22.9); blend modes, half speed, reverse, cuts, nested comps and motion graphics hold 22–24 fps. Still slow: the full project at twice the speed (under 1 fps, though each track's effects alone play at 22–24), and motion graphics over it started mid-clip (14 fps).
- **Tests:** `media` unit tests for the direction (a jumbled start is forwards, backwards is seen at any speed), the stride, and memory never dropping a frame waited for; `tests/ahead.rs` adds a jumbled start and twice the speed with a ping-pong end. The pingpong example takes `PINGPONG_SPEED`.

## Native: editing fixes: copy and paste, trim preview, touching clips, comp length, effect folders, exports (2026-12-02)

- **Copy and paste:** the app was built without eframe's system clipboard (default features off), so Ctrl+V never saw the Windows clipboard: copied clips pasted only when text copied inside the app happened to be there, images never pasted, nor did text from other programs. The clipboard is on; copied clips also go on it as text (they paste into another window too), and an image pastes into the bin. The editing e2e reads the real clipboard after a copy (the injected events had skipped it).
- **Trim preview:** while a clip edge is dragged (trim, and the Trim tool's ripple, roll, slip and slide), the monitor shows the frame at that edge as the edit would leave it; on release the edit applies once and the monitor returns to the playhead. `app.input` answers the monitor's `shown` frame and `trimming`.
- **Touching clips:** where two clips meet, the shared edge is the selected clip's (else the one under the pointer): the left clip's end always won, so the selected clip on the right couldn't be trimmed there.
- **Comp length:** changing it no longer cuts or deletes clips (DECISIONS.md), and the rack's length fields apply when typing is done.
- **Effects in folders:** Add effect is a menu of eight folders (Glitch, Sort & smear, Time & feedback, Distort, Colour & light, Texture & retro, Tracking & overlays, Faces & cut-outs); a click adds the effect, hovering shows its help. A test keeps every effect in exactly one folder.
- **Exports:** the queue scrolls under the bin, and the Export dialog starts in the folder the last export went to (`exportDir` in settings.json).
- **Crash log:** a panic writes `%LOCALAPPDATA%\moshpit-native\crashes\crash-<ms>.txt` (message, thread, place, backtrace); the window has no console, so a crash used to leave no trace.

## Native: colour channels automatable, glyph and panel generators (2026-12-02)

- **Colour clips' RGB automatable:** a generator's colour settings (Solid's colour, Gradient's from and to, Text's colour and background) have red, green and blue channels (`color.r`, `.g`, `.b`, 0–255) that curves, the music, LFOs and macros drive one at a time; the rack shows them as sliders under the colour (right-click to automate). The colour stays one hex value in the file; automated channels are written into it where the generator is drawn (`engine::generators::param_def`, `set_param`). Tests: `commands/tests/colour.rs`, the engine's channel test, and a render (red with green automated 0→255 renders red, then yellow).
- **Glyph and Panel generators** (native only, `engine::hud`; bin: + Glyph, + Panel): procedural cyber/techwear graphics from a seed. Glyphs: emblems of thick bands on 45° paths with 45° tips and jogs, mirrored or turned as pinwheels (kept out of the middle, so arms never meet at the centre), bracket frames, chevrons, hazard stripes, barcodes, dot fields, arrow runs and orbits; solid, outlined (one contour round the union of the bands), or cut out of a plate. Panels (redone, text-free): a plate's outline only, from the seed: tags, cards, squares, strips and wide strips whose corners are cut or stepped (shoulders: an edge stepped in by a 45° ramp, arriving at the corner or leaving it, long enough for a narrow top over a wide foot), whose edges have notches with 45° ramps, corners rounded; sometimes an ink tab with a window set into a corner where it fits whole. Settings: edge steps, step depth, corner roundness, ink tabs, solid or outline. The seed is a number, so automating it steps through designs on the beat. `cargo run --release -p engine --example hud -- <dir> [kind] [layout] [fill]` writes sheets of 48 seeds (`HUD_SYMMETRY`). Everything is drawn from the seed; no asset is traced or bundled.
- **Glyph arrangements, overlap and spacing:** an emblem's motif is arranged radially (turned and mirrored), as a pinwheel, mirrored left to right, mirrored both ways (quad), along a row or a column, in a grid of cells, or once. Overlap (off by default) lets bands cross; off, each band grows segment by segment only while it stays clear of every other band, its own mirrored and turned copies and the centre piece. Spacing is that clearance, and opens the centre (radial, pinwheel), the gap down the axes (mirror, quad) and between cells; in cells the lines thin with the cell. The geometry is worked in points (the copies as affine maps), so clearance is measured between the bands as drawn.
- **Each glyph kind and the panel have their own settings:** the shared Detail and Corner cut are gone. Emblem: arrangement, repeats, grid columns and rows, bands, band length, segment length, jogs, tips, centre and its size, studs, overlap, spacing. Frame: shape, corner cut, arm length, side ticks, inner frame, what's inside and its size. Chevrons: count, columns, direction (four ways), depth, gap, taper. Stripes: count, width, slant (either way), gaps, height. Barcode: density, fill, widest bar, guard bars, height. Dots: columns, rows, fill, dot size and shape (round, square, diamond), brackets (which sides; they now open inwards) and their cut. Arrows: group size, group and arrow gaps, direction (right, left, outwards, inwards), head angle, height. Orbit: rings, ring width and weight, spread, core and its size. Every kind: fill, outline thickness, line weight, size, rotation, colours. A kind's settings show for that kind only (`visible.rs`); with Kind on any the seed picks them all, and lists with "seed" leave that one choice to the seed. Panel: proportion within the layout, shoulders, notches and cut corners as separate counts (replacing Edge steps), step depth, shoulder and notch length, ramp (45° or square), roundness, ink tabs as a count with size, corner and window, outline width, rotation. Old glyphs and panels open but draw differently (the seeds map to new designs). The preview example takes `HUD_GLYPH` and `HUD_PANEL` (settings as JSON).
- **Overlap off moves bands instead of dropping them:** a band that didn't fit where it started was dropped, and one stopped at its first blocked step, so Bands and Band length often did nothing. Each band now tries many starts (the roomiest of a few each time), every turn at each step, and shorter runs before ending early; the longest try is kept, and later tries ask for less room (down to touching, never crossing). A band is left out only when the motif's area is full.
- **Glyph settings found missing against the references:** every kind: Corner roundness (bands' bends and shapes' corners) and round tips. Emblem: Stretch (wider or taller than square; what turns round the centre keeps to the short side), Parallel bands and their gap, Weight variation, Diagonal bias, Brackets (pieces of an octagon round the centre: count, span, radius, rings; lengthened along a stretched design), a closed Ring with width and teeth (a gear), a centre cluster of dots, and Accent dots in rows above or below; Bands may be 0 (brackets or a ring alone). Frame: the corner cut runs up to most of the corner, Corner slashes, Side markers (ticks across the sides or flat chevrons pointing in or out, on all sides or two, in one ring or two), and a solid block inside. Chevrons: Flat (a flat middle), Enclosure (octagon or corner brackets) and a Solid cap. Dots: Stagger. New kind Slats: bars with stepped ends, alternate ones shifted (count, slant, shift, gap, tips).

## Native: tests for the Glyph and Panel generators, and what they found (2026-12-02)

- **Tests:** `engine/src/hud_tests.rs` checks the generators' promises on the geometry they record under test (`hud::trace`) and on pixels: with overlap off no band comes nearer another, a bracket, the ring, a dot or the centre than their widths (about 60,000 pairs over every arrangement); bands and their length are honoured where there is room; every numeric setting at its least and most draws within 3 s; nothing is drawn past a glyph's box; the seed picks every setting when it picks the kind; a 256 px preview matches the 1024 px picture; outlines lie inside the solid design and plates are solid at the rim; mirror, quad, radial and pinwheel are the symmetries they are named for; a panel's outline never crosses itself, has the steps asked for, and its tabs sit whole in their corner. `engine/tests/hud.rs` holds 38 goldens (`GOLDEN_UPDATE=1` rewrites them, `HUD_SAVE=1` writes renders to `target/hud`). The app's `visible.rs` tests that every setting shows somewhere, belongs to one kind, and changes the picture where it shows. `cli/tests/hud.rs` renders projects: a glyph and a panel draw as their settings say, a curve on the seed steps through designs, and a project from before the settings changed still opens.
- **Found and fixed:** the distance between two segments along one line was read as 0 (rounding noise in the crossing test), so bands were refused room they had; a heavy band or its tip, the fallback band, long slat tips and slanted stripes drew past the glyph's box (bands now stop short of the edge by their own reach; slats and stripes scale to fit); outlines did nothing on thin lines, as in grids (the outline is now a share of each shape's own width); brackets' cut tips broke mirror symmetry (each bracket now mirrors itself, bar pinwheels); a panel's facing steps could meet and cross the outline, and a shoulder didn't check the edge beside it had room; a tab's corner is now chosen first and kept clear, so the tab asked for is the tab drawn (on strips too). Hidden where they did nothing: Line weight for slats, stripes and barcodes, Corner roundness for barcodes, a panel's Ink without tabs and Tab size on strips.
- **Faster:** the overlap check tests only a band's newest step, and where the copies are turns and mirrors of each other only the first copy against the other bands.

## Native: everyday editing gaps (2026-12-02)

From a read through the whole app for holes (the list is in the session; this is its first batch).

- **Cut and select all:** Ctrl+X cuts the selected clips (one undo step) and Ctrl+A selects every clip of the comp. The A key alone is still the Select tool.
- **Every kind of clip copies:** sound clips and automation clips copy, cut and paste like picture clips, each kind onto its own tracks from the selected one down. A sound clip keeps its in-point, length, gain, fades and direction; a curve clip carries its curve and gets its own copy of it, so a cut clip pastes back and clips paste into another project. New native commands `audio.pasteClip` and `auto.pasteClip`. The clipboard text gained the kind of track and the curve (`[offset, tracks below, clip, "tracks" | "audio" | "automation", curve]`); text from an older build still pastes.
- **Edit menu:** History, Cut, Copy, Paste, Duplicate, Delete, Ripple delete, Select all and Deselect, beside Undo and Redo. Cut, Copy and Paste go through the system clipboard as the keys do.
- **Copy and paste effects:** right-click an effect's name for Copy, Paste after, Duplicate, Reset settings and Remove; **Copy all** and **Paste** sit beside Add effect. Copied effects are on the system clipboard too, so Ctrl+V pastes them onto the selected clip (or, with nothing selected, the comp's final chain), in this window or another. A pasted effect keeps its settings, LFOs, seed mode and seed key, so it looks as it did (`effect.paste`).
- **Reset:** double-click any number slider in the rack (effects, base mix, generators, node settings) to put it back to its default; Reset settings on an effect's menu resets all of it (`effect.reset`; LFOs, seed mode and its place stay).
- **Undo history:** Edit > History lists the last 40 steps by name, newest first ("Add effect: rgb", "Ripple delete clip", "Change setting: amount"), with what redo would bring back above them; a click goes back or forward to that step. The history keeps each step's name (`commands::step_name`); `app.history {step?}` answers it and steps through it.
- **Export:** a file that is already there is no longer replaced silently. The dialog says so, the button reads "Replace it and add to queue", and **Keep both** moves to the next free name (`song-2.mp4`; a PNG sequence is checked by its first frame). The dialog starts from the last export's format, sound, encoder and size (as a share of the comp's size, so half size stays half size), not only its folder.
- **Tests:** `crates/commands/tests/paste.rs` (pasted effects, sound and curve clips, reset, history names), unit tests for the clipboard text and export names in the app, and `apps/desktop/e2e/clipboard-native.mjs` in the real window (select all, cut and paste back, sound and curve clips, effects onto a clip and the final chain, stepping through the history).

## Native: bin, export and settings gaps (2026-12-02)

The second batch from the read through the app.

- **Bin:** a find box (every word must be in the item's name or kind: video, image, audio, generator), an order (as added, by name, by kind, unused first), and **Remove unused**, which takes every item no clip uses out of the project in one undo step. An item's right-click menu gained **Rename**, **Show in Explorer** and **Replace the file…** (every clip using it follows; it was only offered for missing media).
- **Export:** size buttons beside the long side (half, the comp's size, double, 720, 1080, 4K), the software encoder's effort (fast, balanced, best: a smaller file for a slower export) where it applies, and it is remembered with the rest. A finished job has **show** (the file in Explorer), and the taskbar button flashes when an export ends while the window is behind others.
- **Settings:** the interface size (70% to 200% in steps; Ctrl + and Ctrl - too), the sound output playback uses (`audio::clock::set_output`; the system's default when it is gone), and the time between autosaves (`MOSHPIT_AUTOSAVE_SECONDS` still wins). The window opens at the size it had last time, maximised if it was; its place is left to the system, so a window last on a screen that has gone still opens where it can be seen.
- **Not done:** a sound-only (WAV) export (there is no WAV writer yet), a frame-rate override, bin folders and multi-select, and changing shortcuts.
- **Tests:** the bin's find and order (`bin::listed`), the settings file (round trip, bad values fall back) and the scale steps, in the app's unit tests.

## Native: finding effects, a preset library, and the monitor's view (2026-12-10)

The third batch from the read through the app: the less obvious gaps.

- **Add effect:** the menu has a find box (typing goes to it as soon as the menu opens): every word must be in the effect's name, kind or folder, names that start with the search come first, and Enter adds the first one. Each effect has a **pin**; pinned effects sit at the top of the menu, and are kept in the settings (`favourites`).
- **Preset library:** the rack's **Presets** button opens a row where the clip's look is kept by name (**Keep**; the same name replaces it) and every kept preset is a button that loads it into the clip; a right-click shows its file or deletes it. They are v1 preset files in `%LOCALAPPDATA%\moshpit-native\presets` (`MOSHPIT_PRESETS_DIR`; off in test runs unless it is set), so the CLI and the file buttons (Save file…, Load file…) read them too. `app.preset {keep: name | use: name | library: true}`.
- **Before / after:** `\` (or the monitor's **View** menu, or a right-click on the monitor) shows the frame with every effect off: each clip's chain, track inserts, the final chain and chains inside graphs (`monitor::without_effects`); sources, base mixes and blends stay. It is a view: the project is not changed, and playback and exports always show the look.
- **Guides:** thirds, a centre cross, safe areas (90% and 80%), and crops for 1:1, 4:5, 9:16 and 16:9 (what falls outside is dimmed), from the same menu; the choice is kept in the settings.
- **Monitor alone:** `` ` `` hides the rack, the bin and the timeline so the monitor fills the window; the transport and playback keys stay.
- **Copy picture:** Edit > Copy picture (and the monitor's menu) renders this frame at the comp's full size and puts it on the clipboard as an image.
- `app.view {before?, guides?, alone?, copy?}`; `app.input` answers the monitor's `before` and `guides`, and `alone`.
- **Tests:** the search (`rack::found`), the library's names and files, `without_effects` and the crop shapes in the app's unit tests; `apps/desktop/e2e/monitor-native.mjs` in the real window (before changes the picture and comes back, a crop guide, the monitor alone, a look kept and loaded from the library).

## Native: versions, earlier autosaves, collect, sections, metronome, MIDI clock (2026-12-10)

The fourth batch from the read through the app.

- **Save a new version** (File, Ctrl+Alt+S): saves as the next numbered file beside the project (`song.mosh` → `song-v2.mosh` → `song-v3.mosh`, numbers already there passed over) and carries on in it (`versions::next_version`).
- **Earlier autosaves** (File): each autosave is also kept in a history, the last 20 per project (`autosave/history`), which stays after a save or a clean quit. Picking one goes back to the project as it was then; what was open goes into the list first, so it can be undone the same way.
- **Collect project** (File): a copy of the project with every media file it uses in one folder (`<name>.mosh` and `<name>.media/`, paths inside it), on a thread. Missing files are named and left as they were; the project open stays the original. Files inside a motion comp (`.ecproj` footage) are not followed.
- **Export by section:** with markers on the timeline the Export dialog offers **each section**: the markers' sections when there are any, else the stretches between markers. One job per part, named `song-02-Drop.mp4` (`exports::sections`, `section_out`); files already there are counted before they are replaced.
- **Metronome:** **Click** on the transport mixes a click on each beat of the project's tempo into playback (higher on a bar's first beat; over silence when the comp has no sound), never into an export (`audio::click`).
- **Follow MIDI clock** (Live): MIDI clock on any input sets the project's tempo (24 ticks a beat, averaged over two beats, to a tenth of a BPM: `live::ClockIn`; one undo step), and MIDI start, continue and stop play and stop. Off, they are ignored. Ableton Link is not done: its licence is GPL.
- `app.file {version?, collect?, restore?, metronome?, clock?, export?}` (answers the path and the earlier autosaves' times); `app.control` takes `{kind: "clock", bpm}` and `{kind: "transport", state}`.
- **Tests:** the click's beats and samples, the clock's tempo, version names, history pruning, sections and their file names as unit tests; `apps/desktop/e2e/keeping-native.mjs` in the real window (versions, going back to an autosave, a collected project read back, clock and transport followed, the dialog's sections).

## Native: WAV export, export frame rate, bin folders and multi-select, changing shortcuts (2026-12-10)

The last gaps from the read through the app.

- **WAV export:** a sound-only format in the Export dialog and `cli render -o out.wav`: the comp's audio tracks mixed (or the first video's own sound), 24-bit stereo at 48 kHz (`media::export::write_wav`, `Format::Wav`). No picture is rendered.
- **Export frame rate:** the dialog's Frame rate (and `cli render --fps <rate>`) writes the file at another rate than the comp's. The comp plays at its own speed: frames are repeated or left out to fit (`session::export::copies`), each comp frame still rendered once and in order, and the sound is unchanged.
- **Bin folders:** an item's right-click menu moves it into a folder (an existing one or a new name); folders list under the loose items, open and close with a click, take items dropped on them, and rename or empty from their menu. A folder is a name on its items (`folder`, kept in the project; the native-only command `media.folder {media, folder}`), so an empty one is gone.
- **Bin multi-select:** Ctrl+click adds or takes a row, Shift+click picks from the row clicked last. A picked row's menu moves or removes all of them in one undo step, and dragging one onto a folder takes them all.
- **Changing shortcuts** (Help > Change shortcuts): 62 shortcuts can take another key: click one, press the new key. A key already in use moves over and the shortcut it came from has none; reset per shortcut or all. Kept in the settings (`shortcuts`). The app still looks only for the default keys: changed ones are rewritten before each frame (`keys.rs`), and nothing is touched while a text field has the keyboard or when nothing was changed. Copy, cut and paste, Esc, and mouse modifiers are not changeable. Menus and tooltips still name the default keys.
- `app.keys {set: {id: key | "" | null}, open?}`, `app.do {action: "binFolder", folder?}`; `app.input` answers `binPicked` and `keys`.
- **Tests:** frame-rate fitting, folders and picking, and the shortcut rewriting as unit tests; `cli` render test for the WAV and a 50 fps file read back; `apps/desktop/e2e/extras-native.mjs` in the real window.

## Native: fast and reversed clips play at full rate (2026-12-10)

A two-track project of four-video clips at twice the speed with ping-pong played at 3 to 6 fps of 24 when started inside the backwards half, and fell apart at the turn-round: the read-ahead decoded 10,000 to 30,000 frames in a few seconds where 2,000 were needed, dropping nearly all of them before they were drawn.

- **The clip says how it plays** (`Provider::playing`, `media::playing`): the timeline tells the read-ahead each clip's step in source frames (negative: backwards) before asking for a frame. Direction and stride no longer come from guessing at the order frames are asked in, which a dozen render threads starting at once jumble. At a whole step of two or more only the frames in step are decoded, forwards and backwards, while every clip on the file agrees which.
- **Windows follow the speed:** a lane's recent window, its backward stretches and the distance that counts as a jump scale with the step, so playing fast no longer starts lanes over.
- **Frame memory follows the machine:** an eighth of its memory, 768 MB at least and 3 GB at most (`MOSHPIT_FRAME_MEMORY_MB` sets it), where it was 768 MB everywhere.
- **A render thread that is behind aims ahead** (`player::lead_frames`): at the frame due when its render will be done, by its average render time, not the frame due now.
- **A cold start played backwards:** render threads start in no order, so the first backward stretch began at whichever frame was asked for first, and the frames above it were each decoded by their render thread from the key frame (110 of them starting the project above, the first second or two lost). The reader now decodes up to the highest frame asked for.
- Measured with `cli play --headless` on this laptop: double speed from inside the backwards half 3 to 6 fps before, 22 to 24 after; through the turn-round 4 to 6.5 before, 24 after; reversed 22 to 24; normal, half speed, cuts, nested comps and motion over mosh 24. `MOSHPIT_AHEAD_STATS=1 cli play …` prints the read-ahead's counts (frames by readers and by render threads, lanes started over, reader moves, backward stretches, dropped for memory).

## Native: the tester build (N6) (2026-12-10)

- **TESTERS.md** rewritten for the native app: install, first launch, what to try, reporting a bug (and the crash log), known limits.
- **Packages carry the vision models:** the installer had none (face mesh and the AI cut-out were off after installing) and the zip two of four. `vision::models_dir` also looks in a macOS bundle's Resources and a Linux package's `lib/app`.
- **CI for three platforms** (`.github/workflows/native.yml`, by hand or on a `native-v*` tag): `cargo test`, a release build and cargo-packager's NSIS installer, `.dmg` (Apple silicon and Intel), `.deb` and AppImage, uploaded as artifacts. `node tools/models/fetch.mjs --models-only` fetches the models without the Node workspace. Not yet run: the repository has no remote.

## Native: fade curves, and zoom on the playhead (2026-12-10)

- **Fade curves:** a sound clip's fades bend. Hold Alt over a fade on the timeline and drag up (louder sooner) or down (quiet for longer); pressing Alt while a fade's handle is held does the same, and Alt+double-click makes it straight again. One undo step a drag. The clip draws the curve, and the rack has **Fade in curve** and **Fade out curve** sliders. Stored as `fadeInCurve` / `fadeOutCurve` (-1 to 1; absent: a straight line), set by the native-only command `audio.fadeCurve {clip, in?, out?}`; the gain through a fade is u to the power 4^-curve (`media::mix::fade_gain`), in playback and exports. Alt-drag elsewhere on a sound clip still slips its sound.
- **Zoom keeps the playhead in place:** Ctrl+wheel, the zoom buttons and the slider zoom around the playhead (it comes to the middle if it was out of view), where the wheel zoomed around the pointer and the buttons around the middle of the view. Ctrl+Shift+wheel zooms around the pointer.
- **Tests:** `apps/desktop/e2e/fades-native.mjs` in the real window; the zoom arithmetic as a unit test.

## Native: effects with a memory on a mosh clip over the tracks below (2026-12-10)

- **Datamosh bleed did nothing** first in the chain of a mosh clip whose source is the tracks below (or on its track's insert): an effect's earlier frames were all given this frame's picture of the tracks below, so nothing in them moved. Feedback, Slit-scan and Stutter had the same fault there. Earlier frames now get the tracks below as they were then (`Render::under_clip`), kept by frame in the session's cache; such a clip's stages are cached like any clip's.
- **Track inserts carry on:** an insert's stages are kept by frame, so Feedback and Datamosh bleed on a track continue from the frame before as they do on a clip, where they started again from their whole memory on every frame. Bleed on a track: 3 fps to 20 on the owner's project, 6.7 to 19 on a plain video track (`cli play --headless`, 960 px).
- **Bleed bridges frames playback left out** in one step (from the input at the frame it carries from), not one step per frame left out.
- Known: a chain with Slit-scan after a heavy effect (pixel sort, then a 27-frame slit-scan) still plays at 1 to 2 fps, as every earlier frame is rendered for each run of frames; not changed here. No test was added for this fix: it was checked by renders of a copy of the owner's project.

## Native: Datamosh bleed works as a codec does; earlier frames shared in playback (2026-12-10)

- **Datamosh bleed is rewritten** (`engine::effects::CHANGED`; its timeline-oracle cases are held to native goldens). It copied whole blocks of the kept picture along coarse vectors, which read as blocks smeared together. Now each frame is what a decoder would make with its keyframes gone: the kept picture moved by the new frame's motion (vectors found to the pixel, eased across block edges by **Smooth**), plus what the motion did not explain of the new frame (the residual, by **Detail**). A cut in the input brings no picture in: the old scene stays and the new scene's motion moves it. **Motion** bends the vectors before the picture is moved (follow, sideways, updown, swap, mirror, zoom, spin, wave), with Motion boost as its strength. Refresh now defaults to 0 and Motion boost to 1. How a vector-editing mosh is put together (real vectors and residuals, only the vectors changed) was read from the plain-text script of a commercial plug-in the owner has; no code or names are taken from it.
- **Earlier frames are made once in playback:** the player's render threads share one cache of stages (`timeline::SharedStages`), and with an effect that reads earlier frames a thread waits for a frame another is making, making others meanwhile. A 27-frame Slit-scan on the owner's mosh track: 1.5 to 2 fps before, 4 to 5 now; it is still far from full rate (a frame's own stages and the same frame as another's earlier frame are still made twice).
- Checked by frame sequences of a copy of the owner's project, looked at; `app-native.mjs` timed out once on a screenshot during this work and passed three times after.

## Native: playback behind on an effect that reads earlier frames (2026-12-10)

- A frame's input to an effect that reads earlier frames (Slit-scan, Stutter on a track's insert) is kept, as the frame is rendered, as the earlier frame it will be for the frames after it.
- **Frames playback left out are not made for such an effect:** the nearest frame playback did render stands in (`SharedStages::skip`, `Render::earlier`; playback only, the main comp only; a paused frame and an export use every frame). Making each of them cost what showing them would have, so playback behind could not catch up.
- The owner's 27-frame Slit-scan over four video tracks: 4 to 5 fps before, 5 to 6 now, of 24. What is left is the tracks underneath (about 150 ms a track picture on one thread; without the effect the comp plays at 23 to 24 with nothing to spare), not the effect. `MOSHPIT_STAGE_STATS=1` with `cli play` prints the frames made, found and waited for. No test was added; clip chains (as against track inserts) do not keep their input this way yet.

## Native: Slit-scan at full rate (2026-12-11)

- **Slit-scan converted a whole earlier frame for every line it copied** (540 or 960 conversions of a 960 px frame: about half a second a frame). It copies the bytes of the line now; the pixels are the same. The note above blamed the tracks underneath: wrong, they were waiting on this.
- The owner's 27-frame Slit-scan over four video tracks at 960 px: 5 to 6 fps before, 22 to 24 of 24 now (alone, after pixel sort, and in the whole chain).
- `MOSHPIT_STAGE_STATS=1` with `cli play` also prints each frame's time, each track insert's, and the video GPU's work (placing, blending, the wait for the copy back) and the wait for a decoded picture. No test was added for the speed.

## Native: updates (2026-12-14)

- **Help > Check for updates…** asks a feed for a newer version, shows its notes, and on "Install and restart" downloads it, checks its signature against the key built into the app, runs the installer in its passive mode and opens the app again (`apps/app/src/update.rs`, on `cargo-packager-updater`). Unsaved changes are asked about first; changes made during the download are written as a snapshot the new version offers back.
- The app checks by itself at launch and once a day (Settings > Updates, or the window's "Check by itself", turns it off; never in a scripted session). "Skip this version" stops the offer for that one. A copy that wasn't installed is told about the version and doesn't replace itself.
- A tampered download, or one signed with another key, is refused and nothing is kept.
- Packaging: `native/scripts/package.ps1` and the `native` workflow sign the packages and write `latest-<system>-<processor>.json` (`native/scripts/feed.mjs`) when `MOSHPIT_UPDATE_BASE`, `MOSHPIT_UPDATE_PUBKEY` and `CARGO_PACKAGER_SIGN_PRIVATE_KEY` are set. **No address or key is set yet, so no build looks for updates until the owner picks where the packages are hosted and makes the key.**
- `app.update {check?, download?, install?}`; `apps/desktop/e2e/update-native.mjs` checks it against a feed it serves, up to "downloaded and checked". **The installer step itself (the passive install and the restart) has not been run**, nor has the Mac or Linux install.

## Native: updates from GitHub Releases (2026-12-14)

- Updates are hosted on GitHub Releases (owner's call). `MOSHPIT_UPDATE_REPO=owner/name` when packaging builds the app to ask that repository's newest release for `latest-<system>-<processor>.json`, and the feed points at the package in the release `native-v<version>`.
- `native/scripts/release.ps1 [-Notes <file>] [-Draft]` packages and publishes that release with the GitHub CLI (the installer, the portable zip, the feed); it refuses a version that already has one. The `native` workflow does the same on a `native-v*` tag, for every system in one release.
- The Mac app archive is copied to a name with its processor, so the two Mac builds don't collide in one release.
- `update-native.mjs` now reads the feed and the package through redirects, as GitHub serves them. The releases repository is `ov3rdriver-rgb/native-app-releases` (public, releases only; `release.ps1`'s default). **Nothing has been published and no key is made yet**, and the release script and the workflow's release job have not been run.

## Native: the Mac builds pass in CI (2026-12-16)

- The code is on GitHub (`ov3rdriver-rgb/moshpit`, public), so the `native` workflow runs. Its Mac runners were retired ones: it uses `macos-15` (Apple silicon) and `macos-15-intel` now. Both test, build and package (`.app` and `.dmg`); Windows does too.
- The app compiled on the Mac unchanged. What failed were tests: goldens with text (Glyphs, one labelled Blob tracker case) are drawn with the system's fonts and were made on Windows, so they are compared on Windows only; and `render --watch` missed a change made while it was rendering (its file times are now taken before the render), which the Intel runner hit.
- The workflow lists every failing test in one run (`--no-fail-fast`), packages without a signing key when none is set, and packages into `native/target/package`.
- **The Mac app has not been opened by anyone**: the builds pass their tests on runners with no screen, GPU or sound. It is unsigned. **Linux still fails at packaging** (the AppImage wants a square icon, and there is none yet).

## Native: masks on effects; clip edges stop at the media; Shift-drag stretches (2026-12-21)

- **Masks.** Every effect in the rack has a **Mask** section: the effect shows inside the mask and its input outside. A mask is a rectangle, an ellipse or a path of points (straight or curved), or comes from the picture the effect is given: a range of brightness, a colour range (Pick takes the colour from the monitor), or what is opaque. Grow, Feather (both authored at 1024 px), Invert and Amount shape it; Show mask tints what is outside red on the monitor only (playback included): exports, stills, frozen tracks and the command line never draw it (`engine::mask::view`, `Timeline::mask_views`).
- **From the vision models.** From: person, face, hair, clothes (the segmenter) or objects (the detector's boxes, all of them or the classes named in Only: "person, dog"). They follow the picture frame by frame. Without the models the mask hides nothing and the effect's note says why.
- **From another source (a matte).** From: source reads one of the clip's sources as the matte, by its brightness or by what of it is opaque. Add the matte to the clip's sources: a bin item, another comp, or "Tracks below". (On a mosh clip set the base mix to single, or the matte is mixed into the picture too; track inserts and the final chain have no sources.)
- **On clips and tracks.** The **Mask** effect (Faces & cut-outs) changes nothing itself: its mask cuts the picture's alpha, so what is outside goes transparent. On a clip's chain it masks the clip, on a track's insert the track, on the final chain the comp. Every kind of mask works in it.
- **Path points keyframe one by one.** Under a path mask, Points lists each point's X and Y (0 to 1 of the frame): right-click one to automate it with a curve, from audio, with an LFO or a macro (`maskPath.<n>.<x|y>` as a param; it lives in the path, `engine::mask::get` / `put`).
- **On the monitor.** "Place on monitor" (on as soon as a mask is switched on; Esc ends it) draws the mask over the picture: drag to move, corners size it (Shift keeps its proportions), the top handle turns it (Shift snaps to 15°). A path: click to add a point (on the nearest edge), drag a point, right-click one to remove it, drag elsewhere to move the path.
- **How it is stored.** A mask is settings of the effect, beside its own (`maskOn`, `maskFrom`, `maskX`, … and the path's points in `maskPath`; `engine::mask`). So every mask setting automates, takes an LFO and learns MIDI / OSC like any other, copies and pastes with the effect, is part of the stage cache's key, and old projects open unchanged. The Electron app drops them. The effect renders the whole frame as before and the chain mixes its output with its input through the mask (`pipeline::run_chain_with`), so no effect changed and temporal effects keep their history. The mix runs on the CPU (a masked GPU effect is read back for it).
- **Clip edges stop at the end of the media.** Dragging a video clip's end past its video only froze the last frame, and its start past the video's start slid the content. Now the edge stops there (`commands::edge_room`, in `clip.trim`, `clip.rippleTrim` and `clip.roll`, and in the drag's ghost, which says "end of the media"). A clip of several sources goes as far as its longest; pictures and generators have no end; a clip set to loop or ping-pong goes on as before. A clip that is already longer than its video keeps its length and can't grow.
- **Shift-drag an edge stretches the clip in time** (`clip.stretch`, native only): the clip gets longer or shorter and its speed changes so it plays the same part of its sources; the ghost shows the speed it will leave. The speed stays within 0.05× to 16×. Linked sound that sat under the picture follows, tape-style.
- **A faster clip is cut back to its media.** Raising a clip's speed in the rack (`clip.set`), or setting a looping clip back to hold, shortens a clip left longer than its sources (`core::keep_in_media`); its sound, where it sat under it, with it.
- **Sound clips too.** A sound clip's edges stop at the ends of its audio (`audio.trimClip`, `commands::sound_room`), a slip stops where the clip would run out of sound, a faster sound clip is cut back (`audio.setClip`), and Shift-drag on its edge stretches it tape-style (`audio.stretch`, native only; a linked picture over it stretches with it).
- Tests: `engine::mask` (shapes, picture masks, grow, feather, the chain and the stage key, the view, the Mask effect, mattes, path points), `crates/vision/tests/effects.rs` (person, clothes and object masks with the real models), `crates/commands/tests/edges.rs`, and two window tests with real input: `apps/desktop/e2e/mask-native.mjs` and `stretch-native.mjs`.
- **Not covered:** a mask made from a source on a mosh clip also puts that source in the base mix unless the mix is single; object masks are the detector's boxes, not outlines; no test photo of a real person has been through the person and face masks (the drawn test portrait has no face skin the segmenter finds).
