# Moshpit native: the plan

Status: **under way.** The owner approved the program on the condition that the N0 spike passed (2026-11-07); it passed the same day (§7, N0). N1 (engine core and stills parity), N2 (video, timeline and temporal effects) and N3 (playback and audio) are done; N4 and N5 (the desktop app, parts 1 and 2) are done and N6 (the switch-over) is next. The decision is in `docs/DECISIONS.md`, and `CLAUDE.md` describes both stacks until the switch-over. Owner's answers to the questions are in §10.

**No product name yet.** "Moshpit" below means today's app and its features. The native app, its crates and binaries get neutral working names (`app`, `cli`, crates named for what they do) until the owner picks a name.

## 1. What and why

Moshpit becomes a native desktop app in Rust for Windows, macOS and Linux: no browser, no Electron, and no ffmpeg inside (it can use one the user has, as a fallback; §5.9). It is a combination of three things:

- **FilmCraft** (github.com/storytold/filmcraft), a Rust NLE, gives the media foundations: its own codecs and containers, exact time, audio analysis.
- **EffectCraft** (github.com/storytold/effectcraft), a Rust compositor, gives image foundations: raster ops and optical flow, keyframe curves, blend modes, a pure-Rust face landmarker.
- **Moshpit** keeps what neither has: the stateful glitch engine, the 40 effects, modulation (curves, LFOs, audio followers, macros, triggers, tempo grid), the timeline with inserts and sends, live performance, and the command layer as it is.

It is not a fork of either app. Both are clones of their category (Premiere, After Effects). Their engines rebuild earlier frames on demand and keep no state between frames, they have no modulation and no live I/O, and their UIs are tied to their own documents. Their low-level crates are another matter: self-contained, MIT/Apache-2.0, and very close to what Moshpit needs.

Why go native at all:

| | Electron today | Native target |
|---|---|---|
| Installed size | 652 MB (Chromium 357, ffmpeg 256) | around 100 MB or less (N0 measures it) |
| Frames between threads | copied (workers, IPC, ffmpeg pipes) | shared memory and GPU textures |
| Datamosh | ffmpeg spawned on a file, offline | in-process, live, on the beat |
| Audio | Web Audio | cpal, low latency, the audio clock |
| Memory per worker | a JavaScript heap each | one process |

## 2. The stack

| Layer | Choice | Notes |
|---|---|---|
| Language | Rust, edition 2024 | MSRV follows FilmCraft's (1.95 today) so their crates build |
| GPU | wgpu | DirectX 12, Vulkan, Metal. Shaders in WGSL; the 14 GLSL ES shaders are ported by hand (they are short), checked against the CPU path |
| UI | egui (eframe on wgpu) + egui_dock | the monitor is a wgpu texture registered with egui: no copy |
| Video decode/encode | FilmCraft codecs | H.264 (forked for datamosh), HEVC, ProRes, VP9, AV1, AAC, Opus; MP4/MOV and Matroska containers |
| Audio I/O | cpal | output and input (mic as a source) |
| Audio analysis | filmcraft-audio-dsp | FFT, spectral-flux onsets, tempo, beat tracker |
| Image ops | effectcraft-raster, -color, -keyframe | warps, blurs, optical flow, 38 blend modes, curve interpolation |
| Face landmarks | effectcraft-segment | MediaPipe Face Landmarker in pure Rust, no ML runtime |
| 2D drawing and text | tiny-skia, fontdb + ttf-parser | the canvas the effects draw on (N1: Skia's own sampling and blend arithmetic where Chrome's differs from tiny-skia's); text from the system's fonts |
| CPU parallelism | rayon | effects split by rows or tiles |
| MIDI, OSC | midir, rosc | |
| Camera | nokhwa | webcam input for Perform |
| Spout / Syphon | a small FFI crate | the only `unsafe` in the workspace, kept in `platform` |
| Files, commands | serde | `.mosh` stays the same JSON |
| Control API, MCP | tokio + tungstenite; rmcp | the same WebSocket JSON-RPC protocol, so scripts keep working |
| Packaging | cargo-packager | Windows installer and portable, a signed Mac app, Linux AppImage and .deb |

Licences: everything above is MIT, Apache-2.0, BSD or Zlib, apart from symphonia (MPL-2.0, used unmodified by FilmCraft's audio decoding). Their notices go in our NOTICE file. The ArtCraft name and logos stay out.

## 3. What we take from them

All as git dependencies **pinned to a commit**, updated on purpose, never floating. Their workspaces patch egui and winit with their own forks; we use upstream egui unless a crate we take forces the fork.

| Crate | From | For | How |
|---|---|---|---|
| `filmcraft-h264` | FilmCraft | decode, and native datamosh | **forked** into `crates/mosh-h264` (see §5.3) |
| `filmcraft-hevc`, `-vp9`, `-av1`, `-prores`, `-aac`, `-opus` | FilmCraft | decode | git dep |
| `filmcraft-isobmff`, `-matroska` | FilmCraft | demux both; mux MP4/MOV (moshed streams included) | git dep |
| `filmcraft-h264enc`, `filmcraft-prores` (encode); `effectcraft-vp9enc` | both | export: H.264, ProRes 4444 with alpha, VP9 | git dep |
| `filmcraft-time` | FilmCraft | exact rational time for media | git dep |
| `filmcraft-audio-dsp` | FilmCraft | analysis for followers, Detect, onset seeds | git dep (no dependencies of its own) |
| `effectcraft-raster`, `-color`, `-keyframe` | EffectCraft | image ops, flow, blends, curves | git dep |
| `effectcraft-segment` | EffectCraft | face landmarks | git dep |

What we copy as **patterns**, not code: one command registry for UI, CLI, control channel and MCP; undo as immutable project snapshots; a crash-recovery journal; a prioritised, cancellable frame server; a CI check that the engine never imports UI crates; CPU-reference vs GPU parity tests with NaN-filled scratch textures; a registry test that every time-dependent effect says so.

What we leave: their project models, render pipelines, effect catalogues and UIs.

## 4. Workspace layout

```
native/
  crates/
    model/      project model, .mosh serde, migrations v1 to current        (L0)
    commands/   the command layer: every edit, typed args, undo snapshots  (L1)
    engine/     frames, effects, base mixes, pipeline, stage cache         (L1)
    timeline/   comp evaluation: tracks, clips, inserts, sends, transitions (L2)
    modulate/   automation, LFOs, followers, macros, triggers, seed modes  (L2)
    mosh-h264/  FilmCraft's H.264 decoder, forked for datamosh             (L0)
    media/      decode, encode, mux, probe, proxies (on FilmCraft codecs)   (L2)
    audio/      analysis, mixdown, playback clock                          (L2)
    vision/     face landmarks, segmentation, tracking                     (L2)
    gpu/        wgpu effect shaders, compositing                           (L2)
    session/    the app session: project, history, jobs, playback          (L3)
    control/    WebSocket JSON-RPC and the MCP server                      (L4)
    platform/   Spout/Syphon, OS bits; the only crate allowed `unsafe`     (L4)
    ui/         egui panels: rack, monitor, bin, timeline, lanes, mixer    (L5)
  apps/
    app/          the desktop app (working name)
    cli/          render, variations, batch, watch, mcp
  xtask/          ci: fmt, clippy, tests, layering check, goldens
```

It lives in `native/` inside this repo, so the TypeScript engine stays next to it as the reference until the switch-over.

## 5. Key designs

### 5.1 Frames and determinism
- A frame stays **RGBA8, straight alpha**, as today. JPEG corruption, crush and dither depend on 8-bit quantisation, and every golden is 8-bit. Effects that need precision use f32 scratch buffers inside themselves. (This is a deliberate difference from both Craft apps, which work in linear f32.)
- Sizes are authored at 1024 px on the long side and scaled by `k`, as now.
- Every RNG is seeded from `(projectSeed, seedKey, frameSeedIndex)` with the same mixing as `rng.ts`, so a seed gives the same look in both engines. No global randomness anywhere in the engine.
- Small differences between machines are accepted (DECISIONS, M5); differences between the Rust and TypeScript engines are bounded by the parity tolerance (§6).

### 5.2 Effects and stateful time
- One effect = one Rust module with a param schema (the same keys, kinds, ranges and defaults as the TypeScript schema, so `.mosh` files load), a CPU function (the reference), and optionally a WGSL kernel.
- Temporal effects get `ctx.history(n)` (earlier inputs, rebuilt or cached, as now) **and** `ctx.previous(n)` (their own earlier output from the stage cache). The second is what neither Craft app has, and what Feedback, Datamosh bleed and stateful glitches need. A cold seek replays a short window, exactly like the TypeScript engine.
- The stage cache keys each step on its input key, type, params and seed index, as now, and is shared across render threads in one process (no copying between workers).

### 5.3 Native datamosh
The headline new capability. FilmCraft's H.264 decoder decodes access units we hand it and keeps its reference pictures across them, and it survives corrupt input (a panic becomes a grey picture). The fork adds:
- a **mosh mode** that relaxes two checks: an inter slice with no reference picture (it predicts from grey or the last picture) and the 16-frame `frame_num` gap limit;
- hooks to **read and rewrite motion vectors and residuals** per macroblock as they are decoded;
- a stream API so the timeline can **drop IDR frames, repeat P-frames, or splice clip B's P-frames onto clip A's pictures** at any point, in real time.

So "Codec mosh" stops being an offline ffmpeg job and becomes an effect and a transition that play live, can be automated, and can follow the beat. Moshed results can still be written out with the H.264 encoder and MP4 muxer.

### 5.4 Time and the timeline
- The file model stays: comp frames as integers at the comp's rate, media in-points in seconds. `filmcraft-time` does the exact conversions where media meets the comp.
- Tracks, clips, mosh clips, groups, inserts, sends and returns, transitions, takes, freeze and flatten all port as they are. The editing commands (ripple, roll, slip, slide, auto-select) port from `packages/project`, with its unit tests translated.

### 5.5 Modulation and audio
- Curves, LFOs, audio followers, macros, triggers and the musical seed modes port from `automation.ts`, resolved per frame into plain values before a comp renders, as now.
- Audio plays through cpal with the audio clock leading and the frame-clock fallback when the device stalls. Analysis (level, 8 bands, flux, onsets, tempo) runs on `filmcraft-audio-dsp` and is cached per file.

### 5.6 Live
MIDI learn (midir), OSC on UDP 9000 (rosc), webcam (nokhwa) and mic (cpal input) as sources, an output window on a second screen (an egui viewport), and Spout/Syphon through the `platform` crate. (As built: cameras through Media Foundation rather than nokhwa; Spout without its SDK, see DECISIONS.)

### 5.7 Commands, control and files
- Every edit is a command with typed args, as now; the same names (`clip.move`, `macro.map`…), so the CLI, the control API and the MCP server keep their vocabulary. Undo keeps project snapshots.
- The control API keeps today's WebSocket JSON-RPC with the token and origin checks; `packages/cli`'s MCP server works against the native app unchanged; the native `cli mcp` (`crates/control/src/mcp.rs`, 2026-11-09) serves the same tools, so it survives `packages/` moving to `legacy/`.
- `.mosh` files: every version from 1 to current opens, through the same migration chain, translated and tested against the same fixtures. The native app writes the next version only when the format changes.

### 5.8 UI
egui with egui_dock. The panels follow today's app (rack on the left, monitor, bin, timeline with lanes, mixer, nodes, perform). **The look is not decided** (owner, 2026-11-07): it is not tied to the prototype's theme. Until a design is chosen the app uses a plain neutral dark theme built from a small set of tokens (colours, type, spacing), so restyling it later is one file. Every widget gets an automation id so e2e tests and agents can drive it.

### 5.9 ffmpeg as an optional fallback
The Rust decoders come first. For a file they can't read, the app can use an ffmpeg the user already has (on the PATH, or a path set in Settings), run as a separate program to transcode the file into a proxy the app can read. It is never bundled or linked, so the app stays MIT/Apache-clean and small. Without ffmpeg, such a file is refused with a message saying what would open it.

## 6. Proving it matches

- **The TypeScript engine is the oracle.** `pnpm --filter @moshpit/engine oracle` renders reference PNGs for every effect alone, every base mix and every recipe at fixed seeds and frames (in headless Chromium, on the CPU), the way `pnpm goldens` once used the prototype, plus `.mosh` fixtures and a whole-comp render from packages/project, and whole comps over time, in order and cold (`timeline.oracle.ts`, on synthetic video and audio features so no decoder is involved). They live in `native/crates/engine/tests/oracle`, `native/crates/model/tests/fixtures`, `native/apps/cli/tests/fixtures` and `native/crates/timeline/tests/oracle`; re-run it when a TypeScript change affects pixels (§8). The Rust engine must match each within the current thresholds (mean delta < 1.5, SSIM > 0.97). Intentional deviations go in DECISIONS.md.
- **Temporal effects** are checked over a run of frames, played in order and cold.
- **GPU kernels** are checked against the Rust CPU reference.
- **Commands** keep their unit tests, translated test by test from `packages/project/test`.
- **The app** is driven end to end through the control API, replacing the Playwright e2e suites one by one.
- **Speed** is measured against the ARCHITECTURE.md budgets from the first playback milestone, with `cargo xtask bench`.

## 7. Milestones

Each ends with tests passing, its checklist ticked here and a CHANGELOG entry. Sizes are relative.

### N0: Spike (go / no-go), small: **passed 2026-11-07**
- [x] `native/` workspace builds on Windows with FilmCraft's H.264 and MP4 crates pinned (commit `da535c18`).
- [x] Decode real footage and show it in an egui window from a wgpu texture, at full rate. (The owner's own renders: three 1080×1080 clips and a 1920×1080 one, all H.264 High.)
- [x] Mosh it live: drop the IDR frames and splice a second clip's P-frames onto the first, toggled by a key (`native/apps/spike`: K drops keys, 1/2/3 splice, R restarts).
- [x] Measure: decode fps at 1080p, frame-to-screen latency, build time, binary size.
- **Go if** it decodes your own footage, moshes without crashing and holds 30 fps at 1080p on this machine. **It does** (the clips are 24 fps; decoding runs at 138 fps at 1080p, far above 30).

**Results** (this laptop: 20 logical CPUs, RTX 3060 Laptop GPU, Windows 11):

| | |
|---|---|
| Decode, software, all threads | 237 fps at 1080×1080; 138 fps at 1920×1080 |
| Display | Vulkan on the RTX 3060; a steady 24 fps (lowest one-second sample 23.8), YUV to RGB in one shader pass, the GPU frame checked against the CPU conversion |
| Mosh | splice and drop-keys ran on FilmCraft's **unmodified** decoder: 0 decode errors over every run, and frames show the real thing (clip B's motion and residuals smearing clip A's pixels) |
| Key-to-screen latency, exact | 736 ms with all 16 decode threads and a 3-frame queue; 175–200 ms with 2 threads and a 1-frame queue (holds 24 fps at 1080p); 147 ms with 1 thread at 1080×1080 (1 thread can't hold 1080p: 22.4 fps) |
| Build | dependencies fetched in 28 s; first release build 3 min 22 s; incremental 4–7 s |
| Binary | 12.9 MB for the spike (decoder, MP4 reader, egui, wgpu) |

**What it changes in the plan:**
- **The fork is smaller than expected.** The decoder already tolerates spliced streams and dropped keyframes (inline SPS/PPS, a reference buffer that survives the splice, frame-number gaps under 16). The pull request (§10.5) becomes: a configurable in-flight picture limit and an optional output-in-decode-order mode (both for live latency), then the motion-vector hooks. The relaxed checks only matter for longer gaps and streams that start mid-GOP.
- **Latency is the live-use number to beat.** Most of it is pipeline depth: decoder in-flight pictures (threads + 2), B-frame reordering, and the queue to the screen. Live playback should run the decoder with 2 threads and a 1-frame queue now, and the decoder settings above in N3; the goal for live triggers is under 100 ms.
- **Software decode is enough.** No hardware decode is needed for 1080p, which also keeps moshing (which needs software decode) on the same path as playback.

### N1: Engine core and stills parity, large: **done 2026-11-07**
- [x] Model and `.mosh` loading for v1 to current; migrations tested on fixtures (`crates/model`: the format tests from packages/project, on files the TypeScript project package wrote; v6 files load exactly as `fromFile` loads them and save back unchanged).
- [x] Every effect and base mix on the CPU, matching the TypeScript goldens (`crates/engine`: all 40 effects and the 6 base mixes, schemas identical key for key; ASCII is the one recorded deviation, see below).
- [x] Recipes and seeds match (all 12 recipes build the same chains; project seeds, seed keys, `everyFrame`, `everyN` and `index` seed modes render the same).
- [x] The native `cli render` writes PNGs from a `.mosh` (`apps/cli`: image comps with tracks, blends, opacity, track inserts, nested comps and the final chain; also v1 presets over source images).

**Results** (this laptop, `cargo test` in `native/`: 28 tests, about 40 s with the build):

| | |
|---|---|
| References | 162: the 44 prototype goldens (which the TypeScript engine matches) and 118 renders from the TypeScript engine itself (`pnpm --filter @moshpit/engine oracle`: every other effect, more modes, temporal effects over a synthetic history, seeds and seed modes, all 12 recipes) |
| Within delta 1.5 / SSIM 0.97 | 159 of 162; **117 pixel-exact**, 147 under delta 0.5. Worst passing: Echo in exclusion mode, 1.38 (turned, blended draws) |
| Deviation | ASCII (3 cases): 4–5 px glyphs, which Chrome hints through DirectWrite; held to bounds (DECISIONS) |
| JPEG corrupt | pixel-exact: the native codec writes Chrome's scan byte for byte and decodes corrupt scans as Chrome does |
| A whole comp | `cli render` of a three-track comp (fit, tracks below, blends, opacity, an insert, a final chain) against `renderComp`: delta 0.22 |
| Speed (release, one thread, PNG in and out included) | Classic mosh at 1024 px: 202 ms; at 2048 px: 659 ms |

**What it changes in the plan:**
- **The canvas is emulated, not just approximated.** Chrome's canvas is Skia, and the parts the effects lean on are reproduced exactly: image draws through Skia's legacy bilinear sampler (4-bit weights, fixed-point stepping), the separable blend modes in Skia's 8-bit pipeline arithmetic, non-antialiased rect edges rounded as Skia rounds them. tiny-skia does the rest (paths, strokes, antialiased edges, hue and dodge). The GPU kernels of N2 should be checked against this CPU path, not against tiny-skia.
- **Text needs a decision before N4.** It is drawn from the system's fonts with Chromium's default families, so it matches on this machine and will differ on others (as the TypeScript engine's does). Bundling a small set of fonts with the app would make text the same everywhere; that is a look decision (§10.4).
- **comp evaluation in `apps/cli` is a stopgap.** It renders image comps at one frame without automation, video, transitions, graphs, returns or freezes, and says so; N2's `crates/timeline` replaces it.

### N2: Video, timeline and temporal effects, large: **done 2026-11-08**
- [x] Comp evaluation: tracks, clips, mosh clips, groups, inserts, sends and returns, transitions, freeze (`crates/timeline`: timeline.ts's `renderComp` ported whole, with node graphs, the final graph, resample, clip speed/reverse/end behaviour and generators; groups render as the nested comps they are).
- [x] Temporal effects with `history` and `previous`; matching in order and cold (a session's stage cache: played in order, Feedback and Datamosh bleed continue from their own cached output; cold, they replay their window, as in TypeScript).
- [x] Modulation resolved per frame: curves, LFOs, followers, macros, triggers, seed modes (`crates/modulate`: automation.ts, lfo.ts and triggers.ts; followers read analysis data in the media package's shape, which N3 produces from real audio).
- [x] Export H.264, ProRes 4444 and PNG sequences from the CLI, with sound (`crates/media` on FilmCraft's codecs, encoders and muxer: H.264 + AAC in MP4, ProRes 4444 with alpha + PCM in MOV, PNG sequences; the comp's sound mixed as the Electron exporter mixes it). VP9 with alpha and GIF followed in N6 (2026-11-09: `crates/media/src/webm.rs` on `effectcraft-vp9enc` and `effectcraft-opusenc`; GIF through the `gif` crate).
- [x] GPU kernels for the effects that have them today, checked against the CPU (`crates/gpu`: wgpu compute shaders for RGB split, Slices, Mirror, Crush, Noise, Wave, Transform and Datamosh, track blends and dissolve/wipe; the chain runner keeps runs of them on the card).

**Results** (this laptop, `cargo test` in `native/`: 30 tests, about a minute with the build):

| | |
|---|---|
| Whole comps over time | 72 reference frames from the TypeScript timeline (`timeline.oracle.ts`: tracks and clip timing, nested comps, transitions, returns and a frozen track, node graphs, automation with LFOs, followers and macros, triggers, generators, temporal effects in order and cold), all within delta 0.8; transitions, graphs and Datamosh bleed pixel-exact |
| In order vs cold | where a carrying effect fills the picture, the two references differ by delta 40–54, and the native renders match each within 0.04 |
| Turned image draws | Chrome samples them in Skia's float pipeline, then blends in its 8-bit stages (found with probes, now reproduced): Feedback after 12 frames in order went from delta 6.3 to 0.04; Echo's blends from up to 1.38 to 0.02; engine parity 152 of 162 under 0.5 (was 147) |
| Export | MP4 (H.264 High, BT.709, AAC 256 kbps) and MOV (ProRes 4444 with alpha, 16-bit PCM) read back through FilmCraft's decoders and ffmpeg without errors; the right frames, colours unshifted, the sound at its exact level; ffmpeg's and FilmCraft's decodes of the H.264 agree within 2.3 levels |
| GPU vs CPU (RTX 3060, Vulkan) | RGB, Slices, Mirror, Wave, Datamosh pixel-exact; Kaleido, Crush, Transform under 0.95; blends under 0.55; dissolve and wipes under 0.005; Noise the same strength with other grains (as in TypeScript); whole comps under 0.34 |
| Speed (release, one thread) | a three-track comp with sound to H.264: 99 ms a frame at 512 px, 413 ms at 1080 px; ProRes at 1080 px 311 ms. The GPU path is slower today (5.9 s vs 3.8 s for 12 frames at 1080 px) |

**What it changes in the plan:**
- **The GPU needs pictures to stay on the card.** Each GPU step and blend uploads and reads back its frame synchronously, as the TypeScript host does, and on this comp that costs more than it saves. N3 keeps a clip's picture on the GPU from its first kernel to the composite and reads back asynchronously; until then `cli render` uses the CPU unless asked (`--gpu`).
- **Rendering is single-threaded.** N3 needs frames (or tiles of heavy effects) in parallel to meet the playback budgets: rayon over rows for the per-pixel effects, and frames ahead on other threads for export.
- **Media files are read whole into memory** (FilmCraft's `open_path`). Fine for clips; long footage wants its streaming readers in N3.
- **Real audio analysis is N3's.** Followers, onset seeds and onset triggers are exact against analysis data; producing that data from audio files (`filmcraft-audio-dsp`) is N3's "Audio analysis and Detect".

### N3: Playback and audio, medium: **done** (2026-11-08)
- [x] Real-time playback with the stage cache, the audio clock and the stall fallback (`session::player`, `audio::clock`; `cli play`: render threads ahead of the clock, late frames skipped, the device leading and wall time after a 200 ms stall).
- [x] Audio analysis and Detect (`crates/audio`: exact against TypeScript on the same PCM; on the owner's songs tempo identical, bands within 3%, 97–99% of onsets within 10 ms; `cli analyze`; renders analyse a comp's songs, so followers, onset seeds and onset triggers work).
- [x] The control API and MCP server work against it (`crates/control`: the same WebSocket JSON-RPC methods, token and origin checks and connection file as the Electron app, over the command layer; hosted headless by `cli serve` until the N4 app; `packages/cli`'s MCP server drives it unchanged, 120 tools).
- [x] Meets the ARCHITECTURE.md playback budgets (`cli bench`, this laptop): still edit 31–39 ms (120); half-res 1080p preview with a GPU-only chain 36–43 fps rendered in order, and the player shows 148–149 of 150 frames on time (30; the misses are in the first quarter second); with pixel sort 25–34 fps (12); the final 1080p render of the default chain on one video 39–46 ms a frame, 1.2–1.4× real time (2×; the Electron app 2.5–3×). A mosh clip over a video and two stills, which the bench adds as a stress row, exports at 107–157 ms a frame.

**So far** (`cli bench`, this laptop; timings vary by a third under full load):
- **Real footage.** Rendering the owner's "uncultured swine2" project against the Electron app found an undecodable codec (MPEG-4 Part 2, now opened through an ffmpeg proxy, §5.9) and a canvas difference (translucent images sampled as Skia's float pipeline does). Frames then match within delta 2.4; glitches over text can't match exactly (text differs, and JPEG corruption magnifies any input difference).
- **Speed.** Fitted stills cached per session, the canvas's loops in parallel, exports rendered on all cores in order, fixed-point YUV, the H.264 encoder at Fast by default (the software encoder, not rendering, was the limit on glitched footage), mimalloc. Media are read in place (a frame using a 1.1 GB proxy: 3.6 s → 0.5 s, 385 MB).
- **The final-render budget** was the software encoder: on glitched footage FilmCraft's H.264 encoder took 80–90 ms a frame under load, above the whole 67 ms budget. Exports now use the OS's hardware encoder (Media Foundation; NVENC on this laptop), as the Electron app's ffmpeg `h264_mf` did, and the frame feeding it is converted to NV12 on its own thread (a parallel pass waited on busy render threads: 50–78 ms). The effects also got cheaper with pixels unchanged (all 312 parity renders byte-identical): RGB split 20 → 8 ms, grain 48 → 25, datamosh 42 → 20, pixel sort 45 → 28, JPEG corrupt 55–80 → 46 (reciprocals computed once, a Huffman lookup table, row copies), and `u8c` rounds without a library call.
- **The command layer** (`crates/commands`): all 108 commands of packages/project, with validation, the frozen, return-track and lock checks, the after-hooks (linked clips, clip envelopes, macro pruning, group twins), undo history, and the timing helpers. Commands run on the project as JSON with its key order kept, so saves and freeze signatures come out as the Electron app's. `pnpm --filter @moshpit/project oracle` records every command the TypeScript tests and extra scenarios run (661, 50 of them errors, deterministic ids); the Rust port replays each from the project it started on and gives the same project byte for byte, the same result or the same message, and the registry (names, order, descriptions, argument schemas) is identical.

### N4: Desktop app, part 1: usable, large: **done** (2026-11-08)
- [x] Rack (sources, base mix, chain, generated from schemas), monitor, bin, timeline with editing tools, transport, export queue, undo (`apps/app`: the rack edits the selected clip, or the comp's settings and final chain, with every control generated from the param schemas and a slider drag as one undo step; the monitor renders on a background thread, newest request first, and plays through `session::player` with sound; the bin imports by dialog or by dropping files, and puts media on the timeline with a video's sound linked; the timeline moves (across tracks too), trims, splits, deletes and ripple-deletes, sets transitions, mutes, solos and locks, scrubs and zooms; the export queue runs jobs one after another with progress and cancelling; undo and redo cover every edit).
- [x] Opens and saves your existing projects (the owner's "uncultured swine2" opens, plays at 24 fps at preview size with its sound, and saves with every comp, clip and param equal to the Electron app's file; media paths are written relative to the project, `../` included).
- [x] Packaged Windows build (`native/scripts/package.ps1`: a portable zip and an NSIS installer from cargo-packager, with the third-party licences listed). **From here new features land in the native app first.**

**How it's built and checked:** the document is `control`'s, and the app runs the control API, so `apps/desktop/e2e/app-native.mjs` drives the real window (edits, selection, window screenshots through `app.screenshot`, render, save and reopen, undo, playback, the MCP server) and checks the window never edits the project by itself. Panels are fixed and resizable (no egui_dock yet), and labels are plain text (egui's bundled fonts have no icon glyphs); both wait for the design.

### N5: Desktop app, part 2: everything, large: **done** (2026-11-08)
- [x] Lanes and the curve editor, mixer, nodes, takes, variations, triggers, macros, controls: automation lanes (curve clips draw their curve, audio followers their feature; move, trim, split, delete, linked copies), the curve editor on the lane (add, drag and delete points; presets cycling in note divisions or bars; loop; make unique), follower settings, Automate from any slider's right-click; takes (a clip's own seed, New, Prev/Next) and each effect's seed mode; macros (knobs mapping settings over a range, Map to macro from any slider, automatable), triggers (every source and action) and the mixer (blend, sends, opacity, mute, solo, return tracks; faders and sends automate); variations (six seeds side by side, kept as a take or the comp seed; V, R, Shift+R); the node editor (Monitor / Nodes tabs; Blender's interaction model: Shift+A, socket dragging, picking a wire up, box select, Ctrl+right-drag cut, drop-on-wire insert, X, Home, an N panel with each node's settings and a stack's chain); track inserts (a selected track, or the selected clip's, shows its insert chain and sends in the rack) and freeze (F on the header or strip renders the track alone to ProRes 4444 in the export queue and plays it; stale freezes refreeze; right-click flattens).
- [x] Live: MIDI, OSC, camera, mic, output window, Spout: MIDI from every input port (midir) and OSC on UDP 9000 (rosc) in `crates/live`: Learn MIDI / OSC from any slider's right-click, the mappings with their sweep, and live 'midi note' and 'osc' triggers; cameras and capture cards as live media (Media Foundation's source reader in `crates/media`, not nokhwa: no new dependency); the audio input (cpal) analysed into the track `live` with onset triggers; the output window (an egui viewport, on a chosen screen, full screen) and recipe keys 1–6. Spout output from `crates/platform` (Spout's protocol spoken directly: a DirectX 11 shared texture and its shared-memory registry, no SDK; the monitor's pictures, on a thread of its own). Syphon waits for macOS CI.
- [x] Vision: face mesh, face glitch, AI cut-out, tracker (`crates/vision`: EffectCraft's pure-Rust MediaPipe Face Landmarker and its TensorFlow Lite interpreter, vendored and extended for the multiclass selfie segmenter; no ML runtime. Faces within 0.2 px of MediaPipe's, segmentation agreeing on 99.3% of pixels, and the six vision effect cases within the parity tolerance of the TypeScript engine running MediaPipe. The segmenter runs on the GPU where there is one (wgpu compute, about 14 ms a 720p frame on the laptop's RTX 3060, 60–90 frames a second) and on the CPU otherwise (about 100 ms).)

### N6: Switch-over, medium
- [x] Feature checklist against the Electron app, every item ticked or consciously dropped (2026-11-09): [N6-CHECKLIST.md](N6-CHECKLIST.md) (226 rows: 221 yes and 5 consciously out of scope: image sequences, Syphon until the macOS build, the workers selector, and 2 n/a from the audit).
- [ ] Tester build, TESTERS.md rewritten, installers for Windows, macOS and Linux (Mac and Linux from CI). Done 2026-12-10: TESTERS.md describes the native app; the Windows installer and portable zip are built and carry the four vision models (`native/scripts/package.ps1`); `.github/workflows/native.yml` tests, builds and packages on Windows, macOS (arm64, x64) and Linux. **Open:** the workflow has never run (the repository has no remote yet), so the macOS and Linux builds are unproven.
- [ ] The name and the look are decided and applied.
- [ ] The Electron app and `packages/*` move to `legacy/`; CLAUDE.md describes the native stack.

### E0: EffectCraft spike (motion graphics), small: **passed 2026-11-08**
The owner's direction after N5 (option 2, chosen 2026-11-08): AE-style motion graphics by reusing EffectCraft's document and compositor, nested inside Moshpit comps, with Moshpit's glitch and music timeline on top. The spike asked whether its project and render crates build alongside our wgpu 30 / egui 0.37, whether a text-and-shape comp plays as a Moshpit clip under a glitch, and what it costs.
- [x] Build: `effectcraft-project`, `-render`, `-keyframe`, `-time`, `-color` and `-expr` (AE expressions on boa) at the commit `crates/vision` already pins build in our workspace with no source changes. One lockfile change: boa needs `icu_normalizer` 2.3.x (we had 2.4.0). The render path pulls in no FilmCraft, no GPU crate and no egui, so the FilmCraft pin mismatch (EffectCraft pins `d5ead4b`, we pin `da535c1`) doesn't arise.
- [x] Clip: `crates/motion` opens an `.ecproj` as a silent video of its main composition (the first that no other uses); `session::files` probes and plays it like any video (feature `motion`, on in the app and the CLI), and the app's import dialogs accept `.ecproj`. `apps/cli/tests/motion.rs` builds a demo comp in code (text typing on through a text animator, a stroked rounded rectangle with scale keys, a 12-star repeater turned by the expression `time * 45`, a solid), saves it, imports it, puts it on a track with pixel sort, JPEG corruption and an RGB split, and renders it through the timeline. The clip matches EffectCraft's own frame (mean difference < 1) and the CLI exports it to H.264 (120 frames in 1.4 s on all cores).
- [x] Measured on the laptop:

| | |
|---|---|
| Render, 1280×720 | ~19 ms a frame (first frame ~55 ms: opening the project) |
| Render, 1920×1080 | ~40 ms a frame |
| Clip + three glitches through the timeline, 720p | ~54 ms |
| Build, from nothing (`-p motion`, engine included) | 2 min 04 s wall; EffectCraft's crates ~320 s of CPU (effects 82 s, track 42 s, project 40 s), boa ~113 s |
| Build, incremental | EffectCraft never rebuilds when our crates change; only `motion` and the link |
| `cli.exe` | 29.3 MB → 46.6 MB with the compositor → 59.8 MB with expressions too (boa and its ICU data: 13.2 MB) |

Open questions for the motion-graphics milestones (to be written with the owner):
- ~~Footage inside an `.ecproj` draws nothing yet.~~ Done (2026-11-09): footage layers (videos, stills, image sequences) read through our own decoders (`motion::Media`, implemented by `session::files::MotionMedia` over `media::Library`), picking frames as EffectCraft's media pool does (loops, holds, sequence gaps, Interpret Footage's alpha); relative paths are read from the project's folder, and missing or undecodable files are reported once as the timeline reports media. Not yet: audio of footage layers, layered PSD and PDF stills, OpenEXR channels, 3D models.
- Authoring. EffectCraft's editor (`effectcraft-ui-egui`, 6.4 MB of source) runs on its own fork of egui 0.37, patched in at their workspace root; embedding it means taking that fork for our app too, or opening `.ecproj` files from EffectCraft itself and reloading on change (what the spike supports today: the cache reopens a changed file).
- Comps the other way round: Moshpit clips as footage inside an EffectCraft comp.
- Size: expressions are 13 MB of a 60 MB binary; keep them, or load them on demand.
- The renderer is the CPU path; EffectCraft's GPU crate (`effectcraft-gpu`) is untried here (NATIVE-PLAN §9: its DirectX 12 reports).

## 8. The Electron app meanwhile

It stays the daily driver until N4. Bug fixes and small features continue; large new features wait for the native app, so nothing is built twice. Every TypeScript change that affects pixels updates the oracle goldens.

## 9. Risks

| Risk | Mitigation |
|---|---|
| The Craft apps are five weeks old, agent-written, alpha, mostly tested on macOS | take only low-level crates with their own tests; pin commits; N0 tests them on this machine first |
| Their decoders are less tested on real-world camera and phone files | test with the owner's footage in N0; the optional ffmpeg fallback (§5.9) covers files they can't read |
| EffectCraft reports DirectX 12 problems on Windows | we don't use its GPU crate; wgpu picks Vulkan or DX12, and N0 checks both |
| Their crates depend on forks of egui/winit and on craft-libs | take crates below their UI layer; vendor the few files we need rather than pull a whole UI stack |
| The H.264 fork drifts from upstream | the changes are small and behind a mode flag, and offered upstream as a pull request (§10.5); until then, pull upstream fixes on a schedule |
| egui looks like a tool by default | the look is a design decision for later; tokens keep the restyle in one place |
| Text and canvas drawing won't match Chrome pixel for pixel | effects with text compare within tolerance; recorded in DECISIONS |
| Scope: the UI is the long pole | N4 ships a usable subset; the Electron app covers the rest until N5 |

## 10. Owner's answers (2026-11-07)

1. **Go after the spike:** yes. N0 runs first; the rest follows if it passes.
2. **ffmpeg:** an optional fallback, never bundled (§5.9).
3. **Platforms:** Windows, macOS and Linux.
4. **Name and look:** neither is kept for now. No names until later; the look is decided later too.
5. **Upstream:** yes. The H.264 mosh hooks (§5.3) are offered back to FilmCraft as a pull request: an optional mosh mode, off by default, that their decoder behaves exactly as before without. Until it's accepted we build on a pinned fork that carries only that change. If they take it, the fork goes away; if they decline, the fork stays as thin as it is.

## Motion graphics (MG1–MG4), after E0

The owner's plan (2026-11-24): motion graphics edited in our rack over EffectCraft's project model and renderer (DECISIONS.md); motion comps nested in Moshpit comps, with Moshpit's glitch and music timeline on top. Order: MG1 → MG4, the N6 switch-over items after.

### MG1: Motion graphics in the rack, large
Replaces the first MG1 (EffectCraft's editor in a Motion window, built and tried 2026-11-24; the owner found the second window poor for the workflow: DECISIONS.md).
- [x] The Motion window, `effectcraft-ui-egui`, `effectcraft-engine` and EffectCraft's egui/winit forks are gone; the workspace is back on stock egui.
- [x] Motion comps live inside the `.mosh` project (importing an `.ecproj` copies it in); the bin makes a new one; `media.motion` writes edits, one undo step each.
- [x] With a clip of a motion comp selected, the rack shows its layers (add text, shape, solid, null; rename, reorder, duplicate, delete, show/hide) and the selected layer's properties, generated from its property tree: transform, text, shape contents, effects (EffectCraft's library).
- [x] Keyframes at the playhead (a key toggle per property, previous/next key), expressions per property; edits draw on the monitor at once (`motion::edit`, `apps/app/src/motion_rack.rs`; `crates/motion/tests/edit.rs`, `motion-rack-native.mjs`).
- [x] Automation clips (curves, audio followers, macros) drive motion properties as they drive effects (right-click a property in the rack).
- [ ] Next: keys as a lane on our timeline (on the beat grid), dragging layers on the monitor, the pen tool, text animators, masks, parenting.
### MG2: Both ways, and music, large
- [ ] Moshpit media and comps as footage inside motion comps.
- [ ] Tempo, beats and audio features in expressions (`beat`, `bar`, `audio("kick")`) and our modulators (LFOs, audio followers, MIDI, OSC) on motion-comp properties.

### MG3: Scripts and interchange, medium
- [ ] AE scripts (ExtendScript) run from a menu and through the control API; `.aep` import; Lottie import and export; motion tools in our MCP server.

### MG4: Simple mode, medium
- [ ] Motion templates (titles, typographic loops, lower thirds) with macro knobs, in a simple panel over EffectCraft's engine commands.