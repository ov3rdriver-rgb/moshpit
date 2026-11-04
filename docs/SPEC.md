# Moshpit product spec

## 1. What it is for

The tool makes glitch art from several sources at once:

- stills for posters and covers
- loops and clips for music visuals
- live, audio-reactive output for performance

The reference look is the poster work in `prototype/`: subject cut-outs with mosaic and pixel drips, grid-snapped body-part collages with type labels, and face-mesh and blob tracking overlays.

## 2. Core concepts

| Concept | Meaning |
|---|---|
| **Source** | An image, image sequence, video, or a *resample* (a frozen render of a frame or a range of frames). |
| **Base mix** | How a clip's sources combine before any effects run: strips, blocks, collage, layer, luma key or single. |
| **Effect chain** | An ordered list of effect instances. Each one can be toggled, duplicated and reordered, and every parameter can be animated. |
| **Clip** | One or more sources, plus a base mix, an effect chain, a time range and a transform. |
| **Track** | A stack of clips over time, composited with a blend mode and opacity. |
| **Composition** | Width, height, fps, duration, background (transparent, white, black or a colour), a seed, tracks, and a final chain applied after compositing. Compositions can be nested, so a comp can be used as a source. |
| **Project** | Compositions, a media library, presets, the tempo map and the modulation sources. |

## 3. Effect catalogue (parity with the prototype first)

Port each effect from `prototype/moshpit.html` with its params and behaviour intact. The **New** column lists the additions for video. "Temporal" means the effect needs earlier frames.

| Effect | What it does | New for video |
|---|---|---|
| Cut-out subject | Keys the background to transparency using background colour, brights, darks, non-skin or dull colours. Keeps the largest 1 or 3 shapes, fills holes, and can make the edge blocky. | Optional segmentation model (MediaPipe Selfie/Image Segmenter) as another key mode. Matte smoothing across frames. |
| Detail mosaic | Quadtree blocks: large where the image is flat, small where it is detailed. Can keep fine detail and can be limited to the subject. | Block-grid hold, so blocks don't shimmer from frame to frame. |
| Pixel drip | Drags edge pixels outward in stepped stairs, in four directions, starting from cut-out edges, bright areas or dark areas. | Drip length can grow over time. Temporal. |
| Tracking overlay | Three modes: mesh (corner features plus Delaunay), points and lines, or blobs. Blobs come from bright, dark, skin, a picked colour (hue range, minimum saturation), every colour (hue groups) or the cut-out. Boxes, crosshairs, ID/hex/coordinate labels, inverted box insides, and lines drawn in each blob's colour. | **Persistent IDs across frames** (centroid matching with a max-distance gate), trails, birth/death fades, smoothing. Face mesh from the MediaPipe Face Landmarker (478 points) as a mesh source. |
| Type labels | Scattered words from a comma-separated list. Grotesk, mono or serif; 90° turns, tag backgrounds, glow. | Word timing: hold, re-scatter every N beats, or appear on audio onsets. Can attach labels to tracked blobs or faces. |
| Face glitch | Detects faces (native detector or skin finder), then pixelates, melts, sorts, swaps, inverts or ghosts them. | MediaPipe detector. Region follows the face over time. |
| Datamosh | Drags macroblocks along a motion field taken from another source. | Two modes. **Simulated:** optical flow (Farnebäck or DIS) from a motion source moves the *previous output frame* forward, giving the true P-frame bleed. **Codec:** an offline clip operation through ffmpeg that removes I-frames, or splices clip B's P-frames onto clip A's last I-frame. Temporal. |
| JPEG corrupt | Real JPEG encode, byte hits after the SOS marker, then decode. Alpha is preserved. | Corruption pattern seeded per frame-seed index, so it can be held for several frames or changed every frame. |
| Pixel sort | Sorts by brightness, hue, red or blue between two thresholds, with a maximum streak length and reverse. | Threshold automation is the main use. Optional sort angle. |
| RGB split | Separate red and blue X/Y offsets. | — |
| Slice shift | Shifts horizontal bands, or splits or smears them by colour channel. | — |
| Mirror / kaleido | Mirrors left/right, top/bottom or in four quadrants; kaleidoscope with segment, rotate and zoom controls. | — |
| Echo feedback | Blended copies with scale, rotate and drift. | **Temporal feedback:** blends with the previous output frame (frame-buffer feedback). |
| Crush | Pixelate, posterize, black and white. | — |
| Grain + scanlines | Mono or colour grain, scanline darkening and spacing. | Grain re-seeded every frame by default. |

**Base mix modes:** strips, blocks, collage (grid snap, crop zoom, rotate chance), layer (blend mode and opacity), luma key, single. Collage gaps are transparent.

**App features carried over:** global seed with reseed (R), variations grid (6 seeds), resample into sources (S), with add / replace all / replace #1, recipes, preset save and load as JSON, background colour, frame aspect ratio, render long side, and drag, drop and paste of images.

### New effects worth adding after parity
- **Time displacement / slit-scan:** each row or region samples a different past frame, driven by luma or a gradient.
- **Motion-vector visualiser:** draws the flow field as arrows, in the same visual language as the tracker.
- **Frame stutter / hold:** repeats or reverses short frame windows, triggered by beats or onsets.
- **Optical-flow pixel sort:** sorts along the motion direction.

## 4. Timeline

- Multiple tracks with clips that can be trimmed, split, moved and slipped. Each track has a blend mode, opacity, mute and solo.
- A clip's sources can be video (with an in-point and speed), a still, an image sequence, or a nested comp.
- Snapping to frames, beats and bars (tempo map, set manually or detected from an audio track) and to markers.
- One audio track per comp, used for playback and as a modulation source.
- Playback at proxy resolution (1/1, 1/2, 1/4), loop region, and frame-accurate scrubbing.
- **Seed modes** per effect instance: *fixed*, *every frame*, *every N frames*, *every beat or bar*, *on trigger* (onset, MIDI note, OSC), *every loop* (a fresh look on each pass of the clip's looping or ping-ponging source). This is how a glitch "holds" and then "jumps", the most important feel control for music visuals.

## 5. Automation and modulation

Every parameter with `animatable: true` is resolved per frame:

```
value(t) = clamp( keyframes(t)  +  Σ depth_i · modulator_i(t) , min, max )
```

- **Keyframes:** linear, hold, bezier and ease presets. Enums and booleans use hold keyframes.
- **Modulators** (any number per param, each with depth, offset and invert):
  - LFO: sine, triangle, saw, square or sample-and-hold. Rate in Hz or tempo-synced (1/16 to 4 bars). Phase.
  - Random: smooth or stepped, seeded.
  - Audio: band energy (low, mid, high or custom), RMS, onset trigger, envelope follower with attack and release. Analysis runs **offline per frame** for renders and live for performance mode.
  - MIDI: CC value, note gate, note velocity, with MIDI-learn on any control.
  - OSC: any address mapped to a value.
- A modulation matrix view lists every routing in the project.
- Triggers (onset, MIDI note, OSC) can also reseed an effect, toggle it, jump to a recipe, or resample the current frame into sources.

## 6. Automation in the batch and scripting sense

- **CLI:** `moshpit render project.mosh -o out.mp4 [--comp name] [--range 0-240] [--scale 0.5]`.
- **Batch:** `moshpit batch --recipe "Mosaic drip portrait" --in ./photos --variations 8 -o ./out`. Applies a recipe to every input and writes N seeds each.
- **Watch folder:** re-renders when the inputs or the project change.
- **Control API:** local OSC and a WebSocket JSON-RPC (`setParam`, `trigger`, `loadRecipe`, `render`), so Ableton, TouchDesigner or a script can drive the app.

## 7. Performance mode

A fullscreen output window, which can go to a second display, with:

- live camera or capture-card input as a source
- live audio input analysis
- MIDI and OSC control
- recipe switching on triggers

It runs at preview resolution with GPU effects, and CPU-heavy effects run at a lower internal resolution. Syphon (macOS) and Spout (Windows) output are a later nice-to-have.

## 8. Project file

JSON with a `.mosh` extension, holding:

- `version`
- `media` (paths relative to the project, with content hashes)
- `comps`
- `presets`
- `tempo`
- `modulators`
- `routings`

Effect instances store `{id, type, on, params, seedMode}`. Each param is either a plain value or `{keys:[…], mods:[…]}`.

The prototype's preset JSON (`app: 'moshpit', v: 1`) must import as a single-clip comp.

## 9. Export

| Format | Use | Alpha |
|---|---|---|
| PNG / PNG sequence | stills, compositing | yes |
| ProRes 4444 (.mov) | editing | yes |
| H.264 / H.265 (.mp4) | sharing | no |
| VP9 (.webm) | web | yes |
| GIF | loops | 1-bit |

Audio is passed through on video exports. Stills can be exported at up to 8K on the long side. Export runs in the background with a progress display and can be cancelled.

## 10. UI

- Keep the prototype's look: dark edit-bay theme, cyan and magenta chromatic-split logo, IBM Plex Sans Condensed and Mono, rack on the left, monitor on the right.
- The timeline sits under the monitor. A param inspector shows keyframe diamonds and mod badges on every control. Right-click any control to add a keyframe, add an LFO or start MIDI-learn.
- The variations grid and the resample button stay one click away.
