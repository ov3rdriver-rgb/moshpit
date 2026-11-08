# Moshpit

Moshpit is a desktop glitch-art tool. It takes a set of images and videos and moshes them together through a stackable chain of effects: datamosh, pixel sort, JPEG corruption, cut-outs, detail mosaic, pixel drips, collage, tracking overlays, type, and more. It renders stills and video, places clips on a timeline, and drives any parameter with keyframes, LFOs, audio, MIDI or OSC.

The owner is a music producer and visual artist. The tool is for making posters, album art, music visuals and live sets. Treat audio-reactivity and tempo sync as core features, not extras.

## Read these first

1. `docs/SPEC.md` describes what the product does: the effect catalogue, the timeline and automation models, the project file and export.
2. `docs/ARCHITECTURE.md` describes how it is built: the stack, the process layout, the render engine, video I/O and performance.
3. `docs/ROADMAP.md` lists the milestones with acceptance criteria. Work through them in order.
4. `prototype/moshpit.html` is the working single-file browser prototype. It is the **reference behaviour** for every effect. Open it in Chrome to see what each effect should do. When the spec and the prototype disagree about how an effect looks, the prototype wins unless the spec explicitly says it is changing something.

## Native rebuild (under way)

The app is being rebuilt natively in Rust (wgpu + egui), on FilmCraft's codecs and EffectCraft's image crates: no browser, no Electron, no bundled ffmpeg. The plan, milestones (N0 to N6) and the owner's decisions are in `docs/NATIVE-PLAN.md`; the work lives in `native/` (N0 to N4 done, N5 next: `crates/model`, `crates/engine`, `crates/modulate`, `crates/timeline`, `crates/media`, `crates/gpu`, `crates/audio`, `crates/session`, `crates/commands`, `crates/control`, `crates/live`, `crates/vision`, `apps/app`, `apps/cli`, `apps/spike`). The TypeScript engine is the native engine's parity oracle: a TypeScript change that affects pixels needs `pnpm --filter @moshpit/engine oracle` and a green `cargo test` in `native/`. N4 is done: new features land in the native app first; the Electron app below gets bug fixes until the switch-over (N6). There is **no product name yet**: the native app, its crates and binaries use neutral working names, and its look is undecided (neutral tokens only).

## Stack of the Electron app (decided; ask before changing)

- Electron + TypeScript (strict) + Vite.
- UI: React + Zustand.
- Render engine: a framework-free TypeScript package (`packages/engine`) that runs in Web Workers and in a hidden Electron window for the CLI.
- GPU: WebGL2 fragment shaders for per-pixel effects. Use CPU workers for effects that need sorting or connected components.
- Video and audio I/O: a bundled ffmpeg, LGPL build, spawned from the main process and piping raw frames.
- Faces: MediaPipe Tasks (Face Landmarker, Face Detector), running locally.
- MIDI: Web MIDI. OSC: the `osc` package in the main process.

## Repo layout (target)

```
apps/desktop/        Electron main + preload + React renderer
packages/engine/     effects, pipeline, timeline evaluation, modulation (no DOM/React imports)
packages/media/      ffmpeg wrappers: probe, decode, encode, audio analysis
packages/project/    project model, .mosh format + migrations, the command layer, tempo/snapping
packages/cli/        `moshpit` command (render, batch, variations)
prototype/           the original HTML prototype (read-only reference)
native/              the Rust rebuild (cargo workspace; NATIVE-PLAN.md §4 has its target layout)
docs/
```

## Engineering rules

- **Effects are pure.** Signature: `(frame: Frame, params: Resolved<P>, ctx: EffectContext) => Frame | Promise<Frame>`. They have no UI imports and no globals. Any randomness comes from `ctx.rng`. An effect that needs earlier frames declares `temporal: true` and reads them from `ctx.history`.
- **One schema per effect.** Each effect exports a param schema (number/enum/bool/colour/text/source, with min/max/step/default, plus `animatable` and `visibleWhen`). The UI, the project file, automation and the CLI are all generated from that schema. Extend the prototype's `R/S/C` param pattern; don't hand-build panels.
- **Determinism.** The same project, seed and frame index must give the same pixels on every run on the same machine. Small differences between machines (GPU maths, drivers) are accepted: speed comes first (owner's call, M5). Seed every RNG from `(projectSeed, effectInstanceId, frameSeedIndex)`. Never call `Math.random()` inside the engine.
- **Resolution independence.** Size params are authored at 1024px on the long side and scaled by `k = longSide / 1024`, as in the prototype. Previews at 1/2 or 1/4 resolution must look like the full render.
- **Alpha everywhere.** Frames are premultiplied-free RGBA8. Every effect preserves alpha unless changing alpha is its job, as with Cut-out.
- **Project files are versioned.** Every project and preset carries `version`. Add a migration whenever the schema changes, and never break old files.
- **Tests.** Every effect gets a golden-image test: fixed input, fixed seed, compared against a stored PNG within a perceptual tolerance. While porting, generate the goldens by running the prototype headlessly with Playwright, so the port can be shown to match the prototype.
- **Performance budgets** (ARCHITECTURE.md lists them). Measure before optimising, and keep a `bench` script per milestone.

## How to work

- Take one milestone at a time from `docs/ROADMAP.md`. At the end of each milestone the app runs, tests pass, the milestone's acceptance checklist is ticked in ROADMAP.md, and a short note goes in `docs/CHANGELOG.md`.
- Do not build features from later milestones early. If something later forces a design decision now, record it in `docs/DECISIONS.md` and keep going.
- Ask before changing the stack, adding a paid or GPL dependency, or changing the project file format in a way that breaks old files.
- Commands (keep this section current as they are created):
  - `pnpm test`: all workspace tests. Engine tests run in headless Chromium (Vitest browser mode), because the engine draws through OffscreenCanvas.
  - `pnpm goldens`: re-render the golden PNGs and `schema.json` from `prototype/moshpit.html` with Playwright. Only re-run this when the prototype changes.
  - `pnpm bench`: still-render timings against the ARCHITECTURE.md budgets (1024/1920, cached edits, temporal playback). Its WebGL is software (SwiftShader), so judge GPU speed with `bench:video`.
  - `pnpm typecheck`, `pnpm lint`, `pnpm format`.
  - `pnpm dev`: run the desktop app with hot reload. `pnpm build`: build it into `apps/desktop/out`.
  - `pnpm dist`: package installers for the current OS into `apps/desktop/release/`. macOS builds come from `.github/workflows/desktop.yml`.
  - `pnpm ffmpeg`: fetch (Windows) or build (macOS) the bundled LGPL ffmpeg into `apps/desktop/resources/ffmpeg/`. Needed before `dev`, tests and `dist`.
  - `pnpm models`: fetch the MediaPipe models (face landmarker, face detector, segmenter; Apache-2.0, checksum-pinned in `tools/models/pins.json`) and copy the tasks-vision WASM into `apps/desktop/resources/models/`. Needed for face mesh and the AI cut-out keys in `dev`, e2e and `dist`.
  - `pnpm e2e`: build, then drive the app with Playwright: the stills smoke test (render, undo, 8K export, save, reopen), the video test (import, scrub, play, seed modes, every export format) the timeline test (tracks, move/trim/slip/split, snapping, nested comps, range resample, transitions, takes, freeze), the audio test (stems, tempo detection, playback, mixdown) the automation test (curve clips, curve editor, audio-driven automation, musical seeds) and the editing test (trim, blade, ripple, roll, slide, nudge, lock, F9–F12, J/K/L) the animate test (LFO animators, a moving still with feedback, triggers) the vision test (face mesh, face-outline glitch, AI cut-out, codec datamosh) the nodes test (open as nodes, wiring with the mouse, stack and blend editing) the CLI test (render PNG and H.264, variations, batch, watch, errors), the control test (token and origin checks, JSON-RPC methods, the MCP server through an MCP client) the live test (MIDI learn with simulated MIDI, OSC over UDP, live triggers) and the perform test (output window, fake camera and mic via `MOSHPIT_FAKE_MEDIA`, live onset trigger, recipe keys). Set `MOSHPIT_EXE` to test a packaged build.
  - `pnpm profile` (after `pnpm build`): the default chain at 1080p, milliseconds per effect in one worker. The rack shows the same per-effect times live. `pnpm profile:export`: a 1080p H.264 export of it, with the time per frame split into request building, rendering, waiting and the write to main. `pnpm profile:project -- <file.mosh>`: open any project, play 4 s, print fps, drops and per-effect ms (use a bug report's project.mosh to profile a user's session).
  - `pnpm hotspots` (after `pnpm build`): times every effect alone, every track blend and the temporal effects playing in order, at 1080p/540p preview, flags anything that can't hold 30 fps on one worker, and fails on a regression against `apps/desktop/e2e/hotspots.json` (`--baseline` re-records it; do that after a deliberate speed change, on a quiet machine).
  - `pnpm bench:video`: steady-state playback fps, worker ms per frame and stage-cache hit rate, plus final-render speed, against the ARCHITECTURE.md video budgets, on the real GPU.
  - `node apps/desktop/e2e/soak.mjs` (after `pnpm build`): a long session (`SOAK_MINUTES`, default 30) of editing and playback, reporting fps, dropped frames, render ms and memory per minute; fails on a slowdown or memory growth. Not part of `pnpm e2e`.
  - `pnpm moshpit render|variations|batch …`: the command line (`packages/cli`, README there). It runs the built app (`pnpm build` first) in a hidden window; set `MOSHPIT_EXE` for a packaged build.
  - `node packages/cli/bin/moshpit-mcp.mjs`: the MCP server (stdio) for a running app, over its control API (WebSocket JSON-RPC on 127.0.0.1; port and token in `~/.moshpit/control.json`). See packages/cli/README.md.
  - MIDI comes in through Web MIDI; OSC on UDP port 9000 (`MOSHPIT_OSC_PORT` changes it). Map either with right-click → Learn MIDI / OSC.
- Native commands (run from `native/`; Rust is installed per-user and **not on the PATH**: prefix commands with `$env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path`):
  - `cargo test`: every native test: the model's format tests, the engine's parity with the TypeScript engine (`crates/engine/tests/parity.rs`: 162 references within delta 1.5 / SSIM 0.97, deviations listed in its `KNOWN`; `PARITY_ONLY=<id>` filters, `PARITY_SAVE=1` writes renders and references to `target/parity/`), the JPEG codec against Chrome's, schemas and recipes, whole comps over time against the TypeScript timeline (`crates/timeline/tests/oracle.rs`: in order and cold; same `PARITY_ONLY` / `PARITY_SAVE`, to `target/timeline-parity/`), the GPU kernels against the CPU (`crates/gpu`; skipped without an adapter), the command layer against TypeScript's (`crates/commands/tests/oracle.rs`: every recorded command gives the same project, result or error; `ORACLE_ONLY=<command>` filters), and the CLI's renders and exports read back. About a minute.
  - `cargo run --release -p cli -- render <project.mosh> -o <out.png> [--comp <id|name>] [--frame <n>] [--size <px>]`: one frame as PNG. `-o <out.mp4 | out.mov | out_%05d.png> [--from <n>] [--to <n>] [--audio tracks|none]`: H.264 + AAC, ProRes 4444 + PCM, or a PNG sequence, rendered on all cores, in runs that keep history (one thread when an effect carries its output on) (`crates/timeline` + `crates/media`; video decoded by FilmCraft; files it can't decode go through an ffmpeg proxy when `MOSHPIT_FFMPEG` or the PATH has an ffmpeg that writes ProRes or DNxHD). H.264 goes through the OS's hardware encoder when there is one (`--encoder auto|hardware|software`; software is FilmCraft's, the same file everywhere), `--effort fast|balanced|best` sets the software encoder (fast by default); the run prints the encoder used. `--gpu` runs kernels on the GPU (correct, not yet faster).
  - `cargo run --release -p cli -- play <project.mosh> [--comp] [--from <n>] [--size <px> | --full] [--mute] [--headless [--seconds <s>]]`: real-time playback in a window with sound (the audio device's clock leads; headless measures fps, drops and lateness). `cli analyze <file> [-o out.json]`: the audio analysis (tempo, key, onsets, features) the renderer uses; analyses are kept in `%LOCALAPPDATA%\moshpit-native\analysis` by media hash.
  - `cargo run --release -p app [-- <project.mosh>]`: the desktop app (`apps/app`: bin, rack, monitor, timeline, transport, export queue). It runs the control API like `cli serve`, with `app.screenshot {out}`, `app.select {clip}`, `app.view {mixer?, nodes?}`, `app.learn {target}`, `app.control {event}` (a MIDI or OSC message, or `{kind:"live onset"}`, as if it arrived) , `app.live {camera?, output?}` and `app.variations` added (`MOSHPIT_FAKE_MEDIA` lists a fake camera); MIDI comes from every input port and OSC on UDP 9000 (`MOSHPIT_OSC_PORT`), through `crates/live`; `node apps/desktop/e2e/app-native.mjs` (after a release build of `app`) drives the window end to end. `powershell -File native/scripts/package.ps1`: a portable zip and, with cargo-packager installed (`cargo install cargo-packager --locked`), an NSIS installer, in `native/target/package/`.
  - `cargo run --release -p cli -- serve [<project.mosh> | --new <image>…]`: a headless session with the control API (`crates/control`: the Electron app's WebSocket JSON-RPC methods, token, origin check and `~/.moshpit/control.json`), so the MCP server drives the native engine. `node apps/desktop/e2e/control-native.mjs` (after a release build of `cli`) checks it and the MCP server end to end.
  - `pnpm --filter @moshpit/project oracle`: the command layer's references for `crates/commands` (the project tests plus `packages/project/oracle/commands.oracle.ts`, every `runCommand` recorded with deterministic ids, and the registry). Run it when a command changes, then `cargo test -p commands`.
  - Vision (`crates/vision`): the app and the CLI load MediaPipe's face landmarker and selfie segmenter from `MOSHPIT_MODELS`, a `models` folder by the executable, or `apps/desktop/resources/models` (`pnpm models`); `MOSHPIT_VISION=off` keeps the classic finders; the segmenter runs on the GPU when there is one (`MOSHPIT_VISION_GPU=off`: the CPU). `cargo test -p vision` checks the models and the vision effects against MediaPipe's own results in `crates/vision/tests/oracle`, written by `packages/engine/oracle/vision.oracle.ts` (part of the engine oracle; needs `pnpm models`). `cargo run --release -p vision --example bench` times the models (`TFLITE_PROFILE=1` per operator, `TFLITE_PROFILE_SHAPES=1` per layer).
  - `pnpm --filter @moshpit/media oracle`: the reference audio analysis for `crates/audio` (a synthetic beat analysed by the TypeScript code).
  - `cargo run --release -p cli -- bench [--gpu]`: the ARCHITECTURE.md budgets on media it makes itself (still edit, half-res preview with a GPU-only chain and with pixel sort, final 1080p render). `BENCH_THREADS`, `BENCH_SCALING=1` (thread scaling, decode and encode alone) `BENCH_EFFECTS=1` (each default-chain effect at 1080p) and `BENCH_FINAL_FRAMES=<n>` (a longer final export than 30 frames) add detail; `cargo run --release -p engine --example stages` times JPEG corrupt's stages and the heavy effects. Timings on this laptop vary by a third or more under full load. `cli render <preset.json> -o <out.png> --source <img>… [--recipe <name>] [--seed <n>]` renders a prototype preset; `cli effects` lists the effects.
  - `pnpm --filter @moshpit/engine oracle` (from the repo root, not `native/`): re-render the native parity references from the TypeScript engine in headless Chromium, plus the `.mosh` fixtures, the comp fixture and the timeline references (`timeline.oracle.ts`), and the canvas probes (`probe.oracle.ts`, to `native/target/probe`, for `crates/engine/tests/probes.rs`). Run it when a TypeScript change affects pixels, then `cargo test`.
  - `cargo build --release -p spike`: the N0 spike (`apps/spike`). FilmCraft crates are git dependencies pinned to one commit in `native/Cargo.toml`; update the `rev` on purpose only.
  - `target\release\spike.exe decode <a.mp4>`: decode an H.264 MP4 headless and report fps. `spike mosh <a.mp4> <b.mp4> <out-dir>`: a scripted splice / drop-keys run that saves PNGs and reports decode errors. `spike view [--demo] <a.mp4> [b.mp4] [c.mp4]`: the live window (K drop keys, 1/2/3 splice, R restart, Space pause); `--demo` runs a timed script, prints shown fps and exact key-to-screen latency, and closes. `SPIKE_THREADS` (decode threads; 2 is the live setting), `SPIKE_DEPTH` (frames queued for the screen; 1 for live) and `SPIKE_SNAPSHOT` (save the GPU's last frame as a PNG) tune it.
