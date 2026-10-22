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
