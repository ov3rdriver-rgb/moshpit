# Backlog

Small quality-of-life items and bugs noticed while using the app. Quick fixes are made as they come up, each with a regression test; anything bigger is parked here and picked up in the polish pass at the end of the next milestone (see ROADMAP.md).

## Done (M3 polish)
- Scrubbing spawned an ffmpeg process per mouse move (thousands during a long scrub): previews now run one at a time, scrubbing pauses playback, stale requests are dropped, and main caps one-off decodes at two.
- Space didn't play/pause after using a dropdown or slider.
- Timeline zoom pushed the monitor off to the right and couldn't zoom out far; added a log-scale zoom, Fit, and Ctrl+scroll zoom around the pointer.
- Monitor pan and zoom: middle-drag pans, wheel zooms around the cursor, double middle-click or the % badge resets.
- Loop markers are draggable: either edge, or the whole region; they snap like clips.

- Playback froze when a clip ran past the end of its video (held last frame); playback also never cancelled late renders.
- Clip model rework (M3.1): media vs mosh clips, media bin, combine/break apart, copy/paste, ripple, insert.

- Resizable timeline area (splitter above the transport) and per-track heights.

## Done (after M7)
- Monitor zoom past 100% re-renders sharper (up to the comp's size) at the same on-screen size.
- `pnpm dev` keeps the project across reloads (session storage; dev only).
- Help → Report a Bug saves a screenshot, the frame, the project, recent errors and versions to Documents/Moshpit bug reports.
- `bench:video` has a three-video-track case.

## Open
- Clip speed/reverse retimes the picture only: a linked audio clip keeps playing at 1×. Retime it with ffmpeg's atempo (and reverse) when the picture clip's speed changes, or warn.
- Generator settings (text, colours) aren't animatable or automatable: a generator is drawn once per hash. To animate them, resolve the generator's params per frame (automation + LFOs on a `media` target) and draw at render time with a key from the resolved values.
- Soak test (2026-10-23, 30 min, deliberately heavy chain on 720p video, this laptop): memory flat (~3.4 GB) and render speed steady after an early dip, so no leak. But after a 5 s stall at minute 8, dropped frames rose from ~30 to ~340 per 13 s of playback and stayed there, while frames rendered per second stayed ~22. Suspected: CPU thermal throttling pushing the heavy chain just under 30 fps, plus temporal playback pinning frame runs to workers so it never catches up. To check: rerun `e2e/soak.mjs` (now also logs queue lag) on a lighter chain and/or a cooler machine. If it's the playback, let pinned runs fall back to free workers when they lag.
- Golden tests `x-tracker-blobs` and `recipe-colour-blob-tracker` fail by a hair (SSIM 0.9646 vs 0.97; delta 1.68 vs 1.5) as of 2026-10-28, on a clean tree too; they passed on the 23rd. Nothing in the engine changed between. Suspects: the Chromium that Vitest browser mode runs (fonts for the blob labels), or the deleted `.vite` cache changing dep bundling. Check against the prototype render and either fix the cause or widen those two tolerances with a note.
- `pnpm typecheck` had been failing (engine: `performance` out of lib; desktop: `'tour'` missing from `MenuCommand`) without anyone noticing because its output was piped through `Select-Object` with `-s`. Both are fixed; add typecheck + lint to a pre-commit hook or CI once there's a remote.
- GPU chain at full 1080p preview: 60 ms a frame for seven shader passes, which is readback-bound (`readPixels` is synchronous per render, and five workers share one D3D11 device through ANGLE). Options: async readback with a pixel buffer and a fence, or keep GPU results on the GPU between frames for temporal effects. The 960px preview is fine (10 ms).
- Final 1080p export of the default chain runs about 3× real time (budget 2×): the chain is CPU-bound (Pixel sort, JPEG, Cut-out, Face). The fix is GPU ports of the heavy effects, or a cheaper face detector (BlazeFace boxes instead of the 478-point landmarker when only boxes are needed).
- Scrubbing before the proxy exists now shows the nearest keyframe instantly (2026-10-28); the proxy still takes a while on long 4K files. A faster proxy pipeline (hardware-encoded proxies, or making the proxy from the in-point outwards) would shorten that window. Hardware decode doesn't help the seek itself (measured: CUDA 1.2 s, software 1.9 s per exact frame).
- `e2e/video.mjs` "played past the video's end" is load-sensitive: it plays for 2 s and expects frame > 40; under load it reached 24 once (2026-10-28) and 58 on a rerun. Past the end, frames come from one-off decodes. Make the check time-based (frames per second of play) or wait for a frame count instead of a fixed 2 s.
- Pixel sort is now memory-bound (57 ms at 1080p, from 135): the vertical direction walks columns with a stride of the row, so most of the time is cache misses, not sorting. A tiled transpose (sort 8–16 columns at a time from a transposed block) or a GPU bitonic sort would take it to ~10–20 ms.
- JPEG corrupt: 55 ms at 1080p after capping the codec at 1024 px; what's left is the native encode/decode through Blob and createImageBitmap, plus two 8 MB canvas round trips. A WASM JPEG codec on the raw buffer would cut the Blob and bitmap steps.
- Face glitch: 27 ms a frame is MediaPipe's 478-point landmarker; when only boxes are needed (every action but face mesh), the Face Detector model (BlazeFace, ~5 ms) would do. Needs the model added to `tools/models/pins.json`.
- Exports are compute-bound under load: a frame that renders in 184 ms alone takes ~400 ms when five workers, ffmpeg decode and encode and the GPU all run at once (`pnpm profile:export`: 12 fps, 2.5× real time at 1080p). The write to main (8 MB a frame over `ipcRenderer.invoke`) costs 64 ms a frame and is hidden under rendering today, but would cap exports near 15 fps once rendering gets faster. Fix: encode in the renderer with WebCodecs (hardware H.264 through Chromium) and send only compressed chunks to main for muxing (`-c copy`); or a MessagePort with transferred buffers. The ffmpeg encoders themselves are fast (libopenh264 126 fps, h264_mf 185 fps at 1080p).
- **GPU pixel sort**: the biggest CPU cost left in real chains (40–50 ms at 960 px per instance). Plan: run ids from a CPU pass over the input (`gpu.needsInput`, a W×H data texture), then a bitonic sort per column/row within runs on the GPU (~20 full-frame passes), keeping the key-then-value order. A tiled transpose on the CPU was tried and measured slower (57 → 66 ms); reverted.
- Collage mix: ~35 ms per clip at 960 px for five rotated `drawImage`s plus `getImageData`; worth a look (software canvas in workers; maybe draw from the fitted frames directly, or on the GPU).
- Segmenter input could be shrunk like the face models' (the mask would then be scaled back to frame size).
