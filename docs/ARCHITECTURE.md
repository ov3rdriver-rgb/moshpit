# Moshpit architecture

## Why Electron and TypeScript

- **Reuse.** The prototype already has 15+ working effects, the pipeline, recipes and presets in JavaScript. Porting them to TypeScript is mostly typing, not rewriting.
- **One Chromium everywhere.** That gives Web MIDI, WebGL2/WebGPU, OffscreenCanvas, WebCodecs and MediaPipe's WASM/GPU runtime, all behaving the same on macOS and Windows. Tauri uses the system webview, and WebKit has no Web MIDI, so it was ruled out.
- **The heavy lifting stays native.** ffmpeg handles codecs, and the GPU handles pixels. Electron's overhead is the UI shell, which doesn't matter here.

Python with PySide was considered: it has easy OpenCV and MediaPipe, but a slow UI loop, and it would mean rewriting every effect. Rust with wgpu was also considered: it's fastest, but it means a full rewrite and slower iteration. Revisit Rust only if profiling shows the TypeScript engine can't meet the budgets after the GPU port.

## Process layout

```
Main process (Node)
 ├─ ffmpeg manager: probe, decode → raw RGBA frame pipes, encode ← pipe, audio → PCM
 ├─ audio analysis (offline): per-frame RMS, bands, onsets, beat grid → cached .json
 ├─ OSC server, WebSocket control API, file watcher, project I/O
 └─ export queue

Renderer (React UI)
 ├─ state store (Zustand): project, selection, transport
 ├─ preview canvas (WebGL2), timeline, inspector, mod matrix
 └─ Web MIDI, live audio input (performance mode)

Engine workers (packages/engine, N = cores − 1)
 ├─ pipeline: evaluate comp at frame t → resolve params → run chains → composite
 ├─ GPU path: WebGL2 on OffscreenCanvas
 └─ CPU path: typed arrays, transferable buffers

CLI: launches Electron headless (hidden window) and runs the same engine.
```

## Engine design

- `Frame` = `{ width, height, data: Uint8ClampedArray (RGBA), gpu?: WebGLTexture }`. The pipeline keeps a frame on the GPU across consecutive GPU effects, and only reads back to CPU when a CPU effect needs it. Batch GPU effects to keep readbacks rare.
- **Effect definition:**
  ```ts
  defineEffect({
    type: 'pixelsort', label: 'Pixel sort',
    params: { dir: enumP(['vertical','horizontal'], 'vertical'), lo: num(0,255,70), ... },
    backend: 'cpu' | 'gpu',
    temporal?: boolean,            // needs ctx.history (previous outputs / inputs)
    analysis?: ['faces','flow'],   // shared analyses computed once per frame and cached
    run(frame, params, ctx) { ... }
  })
  ```
- **Shared analyses:** face boxes and landmarks, optical flow, segmentation masks and feature points are computed once per source frame, cached by `(mediaHash, frameIndex, analysisParams)`, and reused by every effect that asks for them.
- **Temporal effects** force sequential rendering from the nearest keyframe or cache point. The renderer keeps a ring buffer of the last N output frames per effect instance. Scrubbing a temporal chain backward re-renders from a pre-roll point; show "pre-rolling" in the UI.
- **Caching:** an LRU frame cache at each stage boundary, keyed by a hash of the upstream params. Changing effect #5 in the chain does not re-run effects #1–#4.
  - As built (M5): `StageCache` in each render worker (2 GB split across workers). Keys chain the clip's source identity (media hash or video frame key), size and base mix, then each step's type, params, seed index and, for temporal steps, the frame and a signature of the comp. Playback of temporal comps pins runs of 4 frames to one worker so its cache holds their history.
  - As built (M5): temporal effects replay a fixed window through `ctx.history` instead of a ring buffer of outputs (DECISIONS.md), so there's no pre-roll: history comes from the stage cache when it can.
- **RNG:** mulberry32, seeded as `hash(projectSeed, instanceId, seedIndex)`. `seedIndex` comes from the instance's seed mode (fixed, every frame, every N, every beat, on trigger).

## GPU versus CPU split

As built (M5): `Raster.gpu` is a WebGL2 host (`host/webgl.ts`) in each worker. An effect adds a `gpu` shader beside its CPU `run`, and consecutive GPU effects stay on the GPU. The CPU `run` remains the reference and prototype-parity path, and GPU results are tested against it with a tolerance.

| GPU (WebGL2 shader) | CPU worker (later: WASM SIMD) |
|---|---|
| RGB split, slice shift, mirror/kaleido, crush, grain/scanlines, echo, blends, luma key, base mixes, compositing, colour keying | pixel sort, quadtree mosaic, connected components (cut-out, blobs), Delaunay, JPEG corruption (needs encode/decode), pixel drip |

Pixel sort can move to WebGPU compute (bitonic sort per run) later if it becomes the bottleneck.

## Video I/O

- **Decode:** `ffmpeg -i in -f rawvideo -pix_fmt rgba -s WxH pipe:1`, read in fixed-size frame chunks. For scrubbing, seek with `-ss` before `-i`, and keep a decode-ahead buffer of about 2 s at proxy resolution.
- **Proxies:** on import, optionally transcode to an all-intra proxy (MJPEG or ProRes Proxy at 1/2 resolution) so scrubbing stays instant.
- **Encode:** pipe RGBA into ffmpeg with the chosen codec. For alpha: ProRes 4444 (`prores_ks -profile:v 4444 -pix_fmt yuva444p10le`) and VP9 (`-pix_fmt yuva420p`).
- **Codec datamosh:** encode to a long-GOP format (for example `libxvid` in AVI, or `libx264` with `-x264-params keyint=9999:scenecut=0` and no B-frames). Remove the I-frames after the first, or splice clip B's P-frames after clip A's I-frame, at the packet level. Then decode the broken stream back to frames. This is an offline clip operation that produces a new media item, and it must be reproducible from its params.
- **Licensing:** ship an **LGPL** ffmpeg build and call it as a separate executable. Don't link a GPL build if the app is going to be sold.

## Audio analysis

- Decode to mono 48 kHz PCM. For each video frame, compute RMS, 3–8 band energies (FFT), spectral flux, onset flags (adaptive threshold) and an estimated beat grid. Cache the results next to the project.
- Live mode runs the same features on a Web Audio `AnalyserNode` / AudioWorklet, with the same feature names, so routings work in both modes.

## Performance budgets (on an M1 / RTX 3060-class machine)

- Image editing at 1024px with the prototype's default chain: under 120 ms per change.
- Video preview at 1080p comp, 1/2 resolution, GPU-only chain: 30 fps or better.
- Video preview with one CPU-heavy effect (pixel sort or mosaic) at 1/2 resolution: 12 fps or better, with a frame-drop indicator.
- Final 1080p30 render of the default chain: no slower than 2× real time (a 10 s clip renders in 20 s or less).
- Memory: the frame cache is capped (default 2 GB) and evicts least-recently-used frames.
