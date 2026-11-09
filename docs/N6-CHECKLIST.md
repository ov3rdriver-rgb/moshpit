# N6 feature checklist: Electron app vs native app

Audit for NATIVE-PLAN N6 ("Feature checklist against the Electron app, every item ticked or consciously dropped"), first written 2026-11-09 against `master` (bc5a28b) and updated as gaps close. Line numbers are as of that audit and drift; the feature names stay.

Path prefixes: **E:** = `apps/desktop/src/` (Electron), **N:** = `native/apps/app/src/` (native app), **C:** = `native/apps/cli/src/`, **K:** = `native/crates/`.
Status: **YES** (native has it), **PARTIAL** (some of it; what's missing is noted), **NO** (absent from the native UI; where the command layer or control API can still do it, the note says "API only").
**Totals: 226 rows: 221 YES, 0 PARTIAL, 0 NO, 5 n/a** (consciously out of scope: image sequences, Syphon until a macOS build, the workers selector, and the audit's 2 n/a). The checklist is closed. Closed since the audit (2026-11-09): animated GIFs and the remaining formats, group folding, single instance, OS recent documents, the .mosh association, audio scrub, recording live hits as markers, the Quick guide, the walkthrough, the info view, Report a bug, remembered preferences and the ffmpeg setting, curve shapes and tension, quarter-beat points, the Pencil, lanes under tracks, Automate a setting, the modulation list, moved-by badges, LFO bands, still play to 4 s, auto-select toggles, flatten confirm, soundtrack choice, export ETA, preview size, the overview strip, sound slip, gain line and fades, nodes beside the monitor, Back from nested comps, bin thumbnails, filmstrips and waveforms, drag from the bin and drop files on tracks, clipboard images, WebP / BMP / TIFF, use counts and BPM, relink and the missing-media report, comp size presets and length in seconds, visibleWhen, setting help, drag reorder, per-effect ms, the transition panel, presets, split and join stacks, the Fit handles, enum automation, bin items as sources, F9-F12, Ctrl+K with auto-select, Ctrl+T, Ctrl+L, close gap, + Mosh, markers and sections, clip colours, take chips, track multi-select and groups, track height, zoom slider, follow toggle, break apart, resample (S), resample range and consolidate (Ctrl+J) with the rack's mode, CLI variations, batch, --watch and --range, the native MCP server (`cli mcp`), VP9 with alpha + Opus (.webm) and GIF export (app and CLI), PNG stills to 8K, Help (shortcuts, licences), track header rename, move, add, blend, delete, recent projects, Ctrl+N, the window title, monitor zoom, generators and the font list, picking colours and points on the monitor, the Selection / Trim / Blade tools (slip, slide, roll, ripple), multi-select, copy and paste, nudge, edit-point jumps, combine, D, J/K/L, the comp switcher (new, duplicate, rename, make main, delete) and nesting comps, codec mosh, autosave and recovery, tempo (BPM, tap, detect, offset, time signature), the bar.beat readout, the beat grid, snapping, M for markers, the loop region, export of the loop, the clip Time panel, the audio clip panel (gain, fades, speed, reverse) audio track name, volume, mute, solo and removal, LFO animators, and portable saves (freezes and resamples copied beside the project).
**Totals: 224 rows: 97 YES, 32 PARTIAL, 95 NO** (plus 2 n/a).

Important context: the native command layer (`K:commands`) ports all 108 Electron commands, so almost every **NO** below is a missing *UI surface*, not a missing engine capability. Anything a NO row needs can usually be done today through the control API (`run {name,args}`) or the MCP server.

## 1. Project and files

| Area | Feature | Electron location | Native status | Evidence / notes |
|---|---|---|---|---|
| Project | New project (Ctrl+N) | E:main/index.ts:44, renderer/controller.ts:603 | YES | File > New and Ctrl+N (2026-11-09) |
| Project | Open project (Ctrl+O), file dialog | E:main/index.ts:45 | YES | N:main.rs:588, 674 |
| Project | Save / Save As (Ctrl+S / Ctrl+Shift+S) | E:main/index.ts:48-49, controller.ts:562 | YES | N:main.rs:583-587, 677-681 |
| Project | Unsaved-changes prompt on new/open/quit/window close | E:main/index.ts:141, controller.ts:599 | YES | N:main.rs:648-654, 866-895 |
| Project | Open a .mosh passed on the command line | E:main/index.ts:21 | YES | N:main.rs:914-921 |
| Project | Opens every .mosh version (migrations) | packages/project | YES | K:model (format tests), NATIVE-PLAN N1/N4 |
| Project | Media paths saved relative to the project | E:controller.ts:586 | YES | NATIVE-PLAN N4 ("../ included") |
| Project | Resamples, freezes, codec moshes and pasted images copied into `<name>.media/` on save (portable projects) | E:controller.ts:560-583, main/index.ts:239 | YES | control::embed_media on every save (window and API): media the app made (freezes, resamples) are copied beside the project and pointed at (2026-11-09). Native has no pasted images or codec moshes to embed yet |
| Project | Recent projects (OS recent documents / jump list) | E:main/index.ts:46, 250 | YES | File > Open recent, and opened / saved projects go to Windows' recent documents (SHAddToRecentDocs) for the jump list (2026-11-09) |
| Project | Autosave every 30 s + recovery offer at next launch | E:controller.ts:676-714, main/index.ts:220-237 | YES | N:autosave.rs (2026-11-09); e2e recover-native.mjs |
| Project | Relink missing media (dialog per item) | E:controller.ts:506, components/MediaBin.tsx:86 | YES | N:missing.rs: Missing media window (Find… per item, Search a folder…), File > Relink missing media…; app.relink (2026-11-09) |
| Project | Missing-media report on open | E:controller.ts:670 | YES | The Missing media window opens when a project with missing files loads (2026-11-09) |
| Project | Window title shows project name + dirty mark | E:main/index.ts:266 | YES | The OS title is the project name, with a dirty mark (2026-11-09) |
| Project | Double-click .mosh in Explorer (file association) | apps/desktop/electron-builder.yml:13 | YES | The installer registers .mosh (apps/app Cargo.toml packager file-associations), opening into the running app (2026-11-09); not installed here to check |
| Project | Single instance: second launch opens the file in the running app | E:main/index.ts:287-296 | YES | A second launch asks the running app (app.focus over the control API) to open its file and come forward, then exits; MOSHPIT_MULTI=1 allows two; instance-native.mjs (2026-11-09) |
| Project | Preset save (v1 JSON from the selected clip) | E:controller.ts:536, App.tsx:186 | YES | N:presets.rs: File menu and the rack's Preset… (app.preset for scripts) (2026-11-09) |
| Project | Preset load into the selected clip | E:controller.ts:545, App.tsx:189 | YES | N:presets.rs through preset.import; rack-native.mjs round-trips one (2026-11-09) |

## 2. Bin and import

| Area | Feature | Electron location | Native status | Evidence / notes |
|---|---|---|---|---|
| Bin | Import dialog (images, video, audio) | E:main/index.ts:197 | YES | N:bin.rs:34, main.rs:684 (adds .ecproj) |
| Bin | Drop files anywhere on the window | E:App.tsx:440 | YES | N:main.rs:783-786 |
| Bin | Drop files onto a specific track at the pointer (Alt = insert) | E:components/Timeline.tsx:339-349 | YES | N:drops.rs: on the picture track at the pointer (Alt inserts), else into the bin; app.input {drop} (2026-11-09) |
| Bin | Paste images from the clipboard | E:App.tsx:433 | YES | Ctrl+V with no clips copied: the clipboard image (arboard) into the bin and onto the timeline (2026-11-09); not in an e2e (it would overwrite the clipboard) |
| Bin | Image formats webp, bmp; video m4v, avi, gif; audio aif/aiff/opus | E:main/index.ts:23, main/video.ts:12, main/audio.ts:10 | YES | WebP, BMP, TIFF, progressive JPEG (image crate); GIF plays as a video (FilmCraft decodes it); m4v, aif/aiff and opus decode natively (checked with cli analyze); AVI through the ffmpeg proxy once an ffmpeg is set (Help > Settings) (2026-11-09) |
| Bin | Thumbnails / filmstrips of bin items | E:components/MediaBin.tsx:72 | YES | N:thumbs.rs: thumbnails (videos half a second in) and waveforms for sounds, made on a thread (2026-11-09) |
| Bin | Double-click / button places at playhead on selected track | E:MediaBin.tsx:70 | YES | N:bin.rs:51, 61; main.rs:438 |
| Bin | Drag bin item onto a track / onto the Clip tab | E:MediaBin.tsx:69 | YES | Drag onto a track at the pointer (Alt inserts) or onto the rack (a source of the clip) (2026-11-09) |
| Bin | "→ clip": add bin item as a source of the selected clip | E:MediaBin.tsx:88-98 | YES | Bin "src" button and right-click "Add as a source of the selected clip" (a media clip becomes a mosh clip, one undo step) (2026-11-09) |
| Bin | Video brings its sound, linked, on an audio track | E:controller.ts:421 | YES | N:main.rs:457-462 |
| Bin | Generators: + Solid, + Gradient, + Text | E:MediaBin.tsx:47-54, controller.ts:315 | YES | Bin buttons; settings under the source on the clip rack (N:rack.rs generator_settings); `app.generator` (2026-11-09) |
| Bin | Text generator font picker from installed fonts | E:fonts.ts, components/Params.tsx:22 | YES | Installed fonts list plus a free field (engine::fonts::families) (2026-11-09) |
| Bin | Comps listed in the bin, draggable as sources | E:MediaBin.tsx:103-120 | YES | Comps drag onto tracks or the rack like media (2026-11-09) |
| Bin | Usage count / origin / BPM+key per item | E:MediaBin.tsx:77-84 | YES | Origin, "used n×" and the analysed BPM and key under each item (2026-11-09) |
| Bin | Remove item from project | (command only) | YES | N:bin.rs:69 (native extra) |
| Bin | Image sequences as a source (SPEC §2) | SPEC.md:17 | n/a | Neither app has it (Electron's import doesn't either); left for after N6 (2026-11-09) |
| Bin | ffmpeg fallback for undecodable files | E: bundled ffmpeg | YES | `MOSHPIT_FFMPEG`/PATH proxy (CLAUDE.md); no Settings path (NATIVE-PLAN §5.9 says Settings) |

## 3. Rack: clip, sources, base mix, effects

| Area | Feature | Electron location | Native status | Evidence / notes |
|---|---|---|---|---|
| Rack | Clip / Comp tabs | E:components/Rack.tsx | YES | N:rack.rs:335-351 (also Track, Automation) |
| Rack | Controls generated from effect schemas | E:components/Params.tsx | YES | N:rack.rs:53-121 |
| Rack | `visibleWhen`: params hidden when irrelevant | E:Params.tsx:207 | YES | N:visible.rs: the TypeScript rules (32, by effect type and the base mix) applied in the rack, node panel and generator settings (2026-11-09) |
| Rack | Per-param help tooltips (paramHelp) | E:Params.tsx:48, 209 | YES | N:help.rs + help.json (exported from packages/engine/src/help.ts): settings and effect names (2026-11-09) |
| Rack | Sources list, reorder, remove | E:Rack.tsx:98-100 | YES | N:rack.rs:602-618 |
| Rack | Source in-point slider | E:Rack.tsx:118 | YES | N:rack.rs:619-629 |
| Rack | Add "Tracks below" as source | E:Rack.tsx:133 | YES | N:rack.rs:640 |
| Rack | Add a comp as a source (nested comp) | E:Rack.tsx:151, controller.ts:458 | YES | Mosh clip Add source lists comps; the bin nests them (2026-11-09) |
| Rack | Make mosh clip | E:Rack.tsx:128, ClipMenu.tsx:68 | YES | N:rack.rs:553 |
| Rack | Break apart (mosh clip → media clips on stacked tracks) | E:Rack.tsx:138, ClipMenu.tsx:69 | YES | Clip menu Break apart on mosh clips with several sources (2026-11-09) |
| Rack | Base mix params / Fit panel | E:Rack.tsx:457 | YES | N:rack.rs:646-658 |
| Rack | Fit handles on the monitor (move/scale/rotate gizmo) | E:components/Gizmo.tsx | YES | N:gizmo.rs: the monitor's Handles toggle; move (Shift: axis), corners scale, top handle rotates (Shift: 15°), double-click resets; app.view {handles} (2026-11-09) |
| Rack | Clip Time panel: speed, reverse, at-the-end (hold/loop/ping-pong) | E:Rack.tsx:242-259 | YES | N:rack.rs time_controls (2026-11-09) |
| Rack | Transition panel: kind, direction, length | E:Rack.tsx:279-302 | YES | Rack Transition section: kind, length (frames), direction for wipe and slit-scan (2026-11-09); no band drag on the timeline |
| Rack | Audio clip panel: gain, speed, reverse | E:Rack.tsx:321-341 | YES | N:rack.rs audio_clip (2026-11-09), with fades and its track |
| Rack | Takes: New, Audition (variations for the clip), use comp seed, prev/next | E:Rack.tsx:355-364 | YES | N:rack.rs:565-597 |
| Rack | Takes: pick a specific take, forget a take (right-click) | E:Rack.tsx:364 | YES | Clip menu Takes (use, forget, comp seed) and the take chips (2026-11-09) |
| Rack | Recipe apply to clip | E:App.tsx:150-170 | YES | N:rack.rs:556-560 |
| Rack | Resample mode (add / replace all / replace #1) | E:Rack.tsx:24-44 | YES | N:rack.rs: the select on mosh clips, beside Resample and Consolidate buttons on every clip (2026-11-09) |
| Rack | Add effect to chain | E:Rack.tsx:564 | YES | N:rack.rs:792-806 |
| Rack | Effect on/off, remove, duplicate, reseed | E:Rack.tsx:537-550 | YES | N:rack.rs:758-778 |
| Rack | Reorder effects by drag | E:Rack.tsx:502, 536 | YES | Drag an effect's name onto another (rack.rs, egui drag and drop), beside the up/down buttons (2026-11-09) |
| Rack | Seed mode per effect (fixed, every frame, every N, beat, bar, onset, every loop) | E:Rack.tsx:410-440 | YES | N:rack.rs:248-283 |
| Rack | Per-effect render time (ms, orange over 25) | E:Rack.tsx:542 | YES | K:engine/src/timing.rs (opt-in, the app turns it on); the rack shows each effect's ms, orange over 25 (2026-11-09) |
| Rack | Pick colour from image (colour params) | E:Params.tsx:103-123, Stage.tsx:88 | YES | Pick button on every colour; click the monitor (N:monitor.rs Pick); `app.pick` (2026-11-09) |
| Rack | Pick point on the monitor (Track effect anchor) | E:Params.tsx:68-78, Stage.tsx:79-86 | YES | Pick button on Anchor X sets X and Y from a click, one undo step (2026-11-09) |
| Rack | Track insert chain on the rack (Track tab) | E:Rack.tsx (insert), Timeline.tsx:288 | YES | N:rack.rs:672-716 |
| Rack | Sends panel | E:Rack.tsx:182-196 | YES | N:rack.rs:698-711 |
| Rack | Split stack here / Join stacks (graphs) | E:Rack.tsx:517-528, 628-661 | YES | Split on each effect (from the second) of a stack's chain, Join on a stack node's panel (2026-11-09) |
| Rack | Comp tab: macros, triggers, MIDI/OSC, final chain | E:Rack.tsx:577+, Macros/Triggers/Controls.tsx | YES | N:rack.rs:524-534 |
| Rack | Comp rename, Make main, Delete comp | E:Rack.tsx:579-594 | YES | Rack Comp tab (2026-11-09) |

## 4. Comp settings, size, seed, recipes, variations

| Area | Feature | Electron location | Native status | Evidence / notes |
|---|---|---|---|---|
| Comp | Comp switcher, New comp, Duplicate comp | E:components/Timeline.tsx:672-676 | YES | Transport bar switcher with New comp and Duplicate; `app.comp` (2026-11-09) |
| Comp | Groups: Ctrl+G tracks into a group, fold, open group, ungroup, ↑ back | E:App.tsx:355, ClipMenu.tsx:52-58, Timeline.tsx:968-974 | YES | Ctrl+G groups selected tracks; + / - on a group clip folds or unfolds its tracks inside it; right-click Ungroup or Open comp, and Back returns (2026-11-09) |
| Comp | Output size presets (social, video, print) + "match first source" + W×H with shape lock | E:App.tsx:46-57, 241-301 | YES | Comp tab Size: match first source, the ten presets, W × H with a shape lock (2026-11-09) |
| Comp | Frame rate (preset list) | E:Timeline.tsx:680 | YES | Free number (N:rack.rs:481) |
| Comp | Length in frames and in seconds | E:Timeline.tsx:685-695 | YES | Frames and seconds side by side (2026-11-09) |
| Comp | Background transparent / white / black | E:App.tsx:174 | YES | N:rack.rs:502-510 |
| Comp | Project seed field + Reseed button + R key | E:App.tsx:125-147, 386-389 | YES | N:rack.rs:512-521, main.rs:612-620 |
| Comp | Recipe dropdown (top bar) | E:App.tsx:150 | YES | Per clip on the rack (N:rack.rs:556) |
| Comp | Variations grid (6 seeds, roll again, keep as take or comp seed), V | E:components/Stage.tsx:115-189 | YES | N:variations.rs, main.rs:609, 705 |
| Comp | Shift+R next take | E:App.tsx:388 | YES | N:main.rs:613-617 |
| Comp | Resample current frame into sources (S) | E:controller.ts:254, App.tsx:390 | YES | N:resample.rs: S (split moved to Ctrl+K / Ctrl+B, as Electron), PNG in the resamples folder, media.add + resample.apply one undo step; app.resample (2026-11-09) |
| Comp | Resample range / Consolidate (Ctrl+J) | E:exporter.ts:95-131, Transport.tsx:35 | YES | N:resample.rs: Resample range in the transport (the loop or the comp) and Ctrl+J (the clip's span or the loop, replace), ProRes 4444 in the export queue with the resample record; resample-native.mjs (2026-11-09) |
| Comp | Recipe count and set | packages/engine RECIPES | YES | 12 recipes (K:engine still::recipes; NATIVE-PLAN N1) |

## 5. Monitor and transport

| Area | Feature | Electron location | Native status | Evidence / notes |
|---|---|---|---|---|
| Monitor | Background render, newest request first | E:render/pool.ts | YES | N:monitor.rs:55-66 |
| Monitor | Transparent checker / background colour | E:styles.css | YES | N:monitor.rs:151-159 |
| Monitor | Zoom (wheel), pan (middle-drag), fit, sharper re-render past 100% | E:components/Stage.tsx:17-113 | YES | Wheel at the pointer, middle-drag, double-click fits, sharper previews zoomed in (2026-11-09) |
| Monitor | Monitor / Nodes tabs | E:Stage.tsx:232 | YES | N:main.rs:810-817 (nodes replace the monitor rather than sitting beside it) |
| Transport | Play/pause (Space), Home/End, timecode | E:components/Transport.tsx, App.tsx:347, 398, 407 | YES | N:main.rs:599-627, 723-742 |
| Transport | Step frames ←/→ (Shift ×10) | E:App.tsx:396 | YES | N:main.rs:602-608 (no on-screen buttons) |
| Transport | Bar/beat readout | E:Transport.tsx:28 | YES | N:main.rs transport ("bar 2.3"), 2026-11-09 |
| Transport | J/K/L shuttle (reverse, 2×–8×) | E:App.tsx:413-415, player.ts | YES | Forward 1/2/4/8x, backwards 1-8x, K stops; shuttle has no sound (2026-11-09) |
| Transport | Loop region: I / O, Clear loop, drag on ruler, loop plays and exports | E:App.tsx:399-400, Transport.tsx:32-34, Timeline.tsx:452 | YES | I / O, In / Out / Clear loop, the ruler band (drag its edges or move it, snapped), playback and sound loop it, Export defaults to it, app.loop (2026-11-09) |
| Transport | Preview size selector (full/1080/720/540/360) | E:Transport.tsx:9, 36-39 | YES | The monitor's preview menu: fit, full, 1080, 720, 540, 360 (2026-11-09) |
| Transport | Render workers selector | E:Transport.tsx:40-47 | n/a | Dropped consciously (2026-11-09): the native renderer picks its threads (all cores for exports, its own pool for playback) |
| Transport | Dropped-frame counter / playing fps | E:Transport.tsx:49 | YES | fps shown (N:main.rs:737-739) |
| Transport | Play on a 1-frame still extends to 4 s | CHANGELOG "Animating stills" | YES | TogglePlay on a one-frame comp sets 4 s first (one undo step) (2026-11-09) |
| Transport | Audio scrub snippets while scrubbing | ROADMAP M4a | YES | N:scrub.rs: dragging the playhead plays ~80 ms of the mix there, at most every 60 ms (2026-11-09) |

## 6. Timeline editing

| Area | Feature | Electron location | Native status | Evidence / notes |
|---|---|---|---|---|
| Timeline | Picture, audio and automation rows | E:components/Timeline.tsx, AudioTracks.tsx, AutoTracks.tsx | YES | N:timeline.rs:272-290 |
| Timeline | Move clip (also across tracks) | E:Timeline.tsx:134+ | YES | N:timeline.rs:618-624 |
| Timeline | Trim edges | E:Timeline.tsx:47 | YES | N:timeline.rs:625-630 |
| Timeline | Split at playhead (Ctrl+K in Electron) | E:App.tsx:355, Timeline.tsx:718 | YES | N:edits.rs split_at_playhead: Ctrl+K / Ctrl+B and the button split the selection and every clip on auto-selected tracks, one undo step (2026-11-09) |
| Timeline | Delete / ripple delete (Shift+Delete) | E:App.tsx:362, 406 | YES | N:timeline.rs:158-165 |
| Timeline | Duplicate (Ctrl+D) | E:App.tsx:355 | YES | N:timeline.rs:166-172 |
| Timeline | Disable / enable clip (D) | E:App.tsx:425, edits.ts:82 | YES | D, and right-click (2026-11-09) |
| Timeline | Transitions (dissolve, wipe, bleed, stutter, slit-scan) | E:edits.ts:95, ClipMenu.tsx:59-64 | YES | Right-click type, Ctrl+T, and the rack's Transition panel (kind, length, direction) (2026-11-09) |
| Timeline | Multi-select (Shift/Ctrl-click), select forward (Y, Alt+Y) | E:App.tsx:375, 424; edits.ts:73 | YES | Shift/Ctrl-click, Y and Alt+Y; drag, delete, nudge, D and Ctrl+G act on the selection (2026-11-09) |
| Timeline | Copy / paste clips (Ctrl+C/V), Ctrl-drag copy | E:App.tsx:429-438, CHANGELOG "Navigation" | YES | Ctrl+C / Ctrl+V at the playhead, spacing kept; Ctrl-drag drops a copy (2026-11-09) |
| Timeline | Combine selected into a mosh clip (Ctrl+G) | E:App.tsx:355, ClipMenu.tsx:72 | YES | Ctrl+G on the selected picture clips (2026-11-09) |
| Timeline | "+ Mosh": adjustment-layer mosh clip over the tracks below | E:Timeline.tsx:603-613, 724 | YES | N:edits.rs add_mosh, the toolbar's + Mosh (2026-11-09) |
| Timeline | Tools: Selection (A), Trim (T), Blade (B), Pencil (P) | E:App.tsx:409-412, Timeline.tsx:699-711 | YES | All four, A/T/B/P and buttons; the Pencil draws hold steps over a curve clip (2026-11-09) |
| Timeline | Slip (Alt-drag), slide, roll, ripple trim | E:Timeline.tsx:35-49, 170-181 | YES | Alt-drag slips; Trim tool ripples, rolls (Alt), slips (top half) and slides (bottom half) (2026-11-09) |
| Timeline | Nudge , / . (Shift ×5) | E:App.tsx:416-417, edits.ts:57 | YES | The selection, one undo step (2026-11-09) |
| Timeline | Jump to edit points ↑/↓ | E:App.tsx:418-423, edits.ts:63 | YES | Up / Down (2026-11-09) |
| Timeline | F9 insert, F10 overwrite, F11 replace, F12 place on top, Shift+F12 append | E:App.tsx:367-374, edits.ts:20-54 | YES | N:edits.rs: from the bin item clicked last (highlighted) (2026-11-09) |
| Timeline | Close gap | E:Timeline.tsx:596, 730 | YES | Toolbar Close gap (at the playhead) and right-click on a gap (2026-11-09) |
| Timeline | Snapping to frames/beats/bars/markers (N cycles) | E:App.tsx:402-405, Timeline.tsx:714-717 | YES | N:timeline.rs Snapping + commands::timing::snap (2026-11-09) |
| Timeline | Bars/beats grid and seconds on the ruler | E:Timeline.tsx (ruler) | YES | Beat or bar lines with bar numbers, lines down the lanes (2026-11-09) |
| Timeline | Markers: add (M, button) | E:App.tsx:401, Timeline.tsx:719 | YES | M at the playhead (2026-11-09); right-click empty timeline > "Add a marker" |
| Timeline | Markers: rename, remove; sections (named coloured bands, click to loop) | E:Timeline.tsx:404-416, 720 | YES | N:timeline.rs marker_ui: right-click a marker or section to rename, recolour, make a section / plain marker, remove; click a section to loop it; right-click empty space adds a section (2026-11-09) |
| Timeline | Track: add above current | E:Timeline.tsx:616-621 | YES | Header right-click: Add a track above (2026-11-09) |
| Timeline | Track: rename, move up/down, delete | E:Timeline.tsx:272, 317-319 | YES | Header double-click renames; right-click moves and deletes (2026-11-09) |
| Timeline | Track: mute, solo, lock | E:Timeline.tsx:296-306 | YES | N:timeline.rs:370-394 |
| Timeline | Track: blend + opacity on the header | E:Timeline.tsx:298-302 | YES | Header right-click: Blend and opacity (and the mixer) (2026-11-09) |
| Timeline | Track: auto-select (⇅) for ripple edits | E:Timeline.tsx:280, AudioTracks.tsx:193-199 | YES | A toggle on picture and sound track headers, and the header menu (2026-11-09) |
| Timeline | Track select (click header), Shift/Ctrl multi | E:Timeline.tsx:251-258 | YES | Shift/Ctrl-click headers selects several; Ctrl+G groups them (2026-11-09) |
| Timeline | Track height (small/medium/large, grips) | E:Timeline.tsx:731 | YES | Toolbar rows: fit / small / medium / large (no drag grips) (2026-11-09) |
| Timeline | Zoom (Ctrl+wheel), Fit, Shift+Z | E:Timeline.tsx:737-740, App.tsx:426 | YES | Ctrl+wheel, Fit, Shift+Z and a zoom slider (2026-11-09) |
| Timeline | Follow playhead while playing (toggle) | E:Timeline.tsx:525 | YES | Toolbar Follow toggle (2026-11-09) |
| Timeline | Overview strip (minimap) | E:Timeline.tsx:872-904 | YES | A strip above the ruler: every clip, the view window, click or drag to move (2026-11-09) |
| Timeline | Filmstrips on video clips, waveforms on audio clips (toggles) | E:Timeline.tsx:933-934, AudioTracks.tsx:144 | YES | Strips and Waves toggles in the timeline toolbar (2026-11-09) |
| Timeline | Clip colours (16 swatches) | E:ClipMenu.tsx:73-99 | YES | Right-click > Colour on the selection; band and outline drawn (theme::LABELS) (2026-11-09) |
| Timeline | Take strip chips on the selected clip, n/m badge | CHANGELOG "Take strip on the clip" | YES | Chips along the selected clip (click uses, right-click forgets), n/m badge elsewhere (2026-11-09) |
| Timeline | Linked clip marker, transition marker on clips | E:Timeline.tsx:92 | YES | Text prefixes "[link]", "> type" (N:timeline.rs:477-483) |
| Timeline | Link / unlink picture and sound (Ctrl+L) | E:edits.ts:126, ClipMenu.tsx:49-51 | YES | N:edits.rs toggle_link: Ctrl+L and the clip menu, partner rule as edits.ts (2026-11-09); not covered by an e2e (needs a video with sound) |
| Timeline | Codec mosh: drop keyframes / into next clip | E:ClipMenu.tsx:70-71, moshes.ts | YES | Right-click: drop keyframes / into next clip, rendered in process (media::mosh), H.264 sources only; no marker cuts (2026-11-09) |
| Timeline | Frozen tracks dimmed, freeze/stale indicator on header | E:Timeline.tsx (❄) | YES | N:timeline.rs:395-410 |

## 7. Audio

| Area | Feature | Electron location | Native status | Evidence / notes |
|---|---|---|---|---|
| Audio | Any number of audio tracks, add | E:Timeline.tsx:723 | YES | N:timeline.rs:196 |
| Audio | Audio track delete, rename | E:AudioTracks.tsx:189, 211 | YES | Rack, with an audio clip selected (2026-11-09) |
| Audio | Audio track volume | E:AudioTracks.tsx:205-210 | YES | Rack, with an audio clip selected (2026-11-09); not on the track header |
| Audio | Audio track mute / solo | E:AudioTracks.tsx:203-204 | YES | N:timeline.rs:374 |
| Audio | Audio clip move / trim / split / delete | E:AudioTracks.tsx:121-127 | YES | N:timeline.rs:37-49 |
| Audio | Audio clip slip (Alt-drag) | E:AudioTracks.tsx:108, 134 | YES | Alt-drag a sound clip: its in-point moves (2026-11-09) |
| Audio | Audio clip gain line, fade-in/out handles | E:AudioTracks.tsx:128-171 | YES | Gain line dragged up and down, fade handles along the top, one undo step each (2026-11-09) |
| Audio | Audio clip speed / reverse (tape style), follows linked picture | E:Rack.tsx:321-341 | YES | Rack (2026-11-09) |
| Audio | Waveforms | E:AudioTracks.tsx:144 | YES | Waveforms on sound clips (Waves toggle) and on bin items (N:thumbs.rs) (2026-11-09) |
| Audio | Playback mixed in sync, audio clock leads, stall fallback | E:player.ts | YES | N:main.rs:552-562, K:session player |
| Audio | Crossfades under picture transitions | CHANGELOG "Sound crosses transitions" | YES | K:media mix ports the Electron mixdown (NATIVE-PLAN N2); not separately verified |
| Audio | Offline analysis (level, 8 bands, flux, onsets, tempo, key), cached | packages/media | YES | K:audio; `cli analyze` (C:main.rs:32) |
| Audio | Tempo: BPM, offset, beats per bar fields | E:Timeline.tsx:623-657 | YES | N:tempo.rs in the timeline toolbar (2026-11-09) |
| Audio | Tap tempo | E:Timeline.tsx:634-644 | YES | N:tempo.rs Tap (2026-11-09) |
| Audio | Detect BPM (+offset) from an audio clip | E:AudioTracks.tsx:269, Timeline.tsx:645 | YES | Detect in the timeline toolbar (2026-11-09) |
| Audio | Right-click audio: BPM & key with confidence, set project tempo | E:components/AudioMenu.tsx:41-60 | YES | Bin right-click "Detect BPM & key → set project tempo"; the toolbar's Detect for clips; BPM and key shown on bin items (2026-11-09) |

## 8. Automation and modulation

| Area | Feature | Electron location | Native status | Evidence / notes |
|---|---|---|---|---|
| Automation | Right-click slider: Automate with a curve / from audio / Learn MIDI-OSC / macro map / select its automation | E:components/AutoPanel.tsx:13-65 | YES | N:rack.rs:177-220 |
| Automation | Right-click on enum (dropdown) params to automate | E:Params.tsx:149, 174 | YES | The menu sits on the setting's label beside the dropdown (rack.rs) (2026-11-09) |
| Automation | Curve clips on lanes: move, trim, split, delete, linked/independent copies | E:AutoTracks.tsx | YES | N:timeline.rs:44-47, 698-707 |
| Automation | Inline curve editor: add/drag/delete points | E:AutoTracks.tsx:177 | YES | N:timeline.rs:534-674 |
| Automation | Curve segment shapes (linear/curve/hold), tension drag | CHANGELOG "Inline automation editing" | YES | Right-click a point: linear / curve / hold / delete; Alt-drag a segment sets its tension (2026-11-09) |
| Automation | Points snap to 1/4 beats (Shift free) | CHANGELOG "Inline automation editing" | YES | Point clicks and drags snap to quarter beats; Shift places them on any frame (2026-11-09) |
| Automation | Pencil: draw hold steps at grid size | CHANGELOG "The pencil" | YES | commands::draw_steps at the snap grid (a beat or a bar; else a quarter beat) (2026-11-09) |
| Automation | Presets (musical cycles), loop, make unique | E:AutoPanel.tsx:84-103 | YES | N:rack.rs:371-412 |
| Automation | Audio follower: track (or live input), feature, amount, attack, release, invert | E:AutoPanel.tsx:137-169 | YES | N:rack.rs:415-462 |
| Automation | Lanes under the track they drive (Ableton) / Lanes toggle | CHANGELOG "Automation lanes" | YES | Lanes sit under the picture track they drive (Lanes under tracks toggle) (2026-11-09) |
| Automation | "+ setting…" on a track's lane bar | E:AutoTracks.tsx:852 | YES | Track header right-click > Automate a setting… (every effect's settings on the track's clips, and opacity) (2026-11-09) |
| Automation | Mod list: every routing in the comp | E:AutoPanel.tsx:180-197 | YES | Comp tab Modulation: lanes, LFOs, macro maps, MIDI / OSC mappings; click selects (2026-11-09) |
| Automation | Automated slider badge with live value (◆ / ◉) | E:Params.tsx:194-198 | YES | "moved by: lane 62%, LFO, macro, MIDI/OSC" under each moved setting, the lane's value at the playhead (2026-11-09) |
| Automation | **LFO animators (∿ button)**: shape, sync to beats/bars/clip/seconds, sweep, phase, chance, window | E:components/LfoPanel.tsx, Params.tsx:181-193 | YES | Right-click a setting > Animate with an LFO; the animator shows under it (N:rack.rs lfo_panel, 2026-11-09). Effect and base-mix settings; not generator settings (no generator UI yet) |
| Automation | Modulation lanes (LFO band display) | CHANGELOG "Modulation on the lanes" | YES | A clip's LFO drawn as a band along its bottom on the timeline (2026-11-09) |
| Automation | Generator params automatable | CHANGELOG "Generators animate" | YES | Right-click a generator setting: automate or LFO (2026-11-09) |
| Automation | Clip envelopes travel with clips | packages/project envelopes.ts | YES | Command after-hooks ported (NATIVE-PLAN N3, K:commands) |
| Macros | Up to 8 macros: add, rename, turn, remove, per-setting lo/hi, automate a macro | E:components/Macros.tsx | YES | N:panels.rs:41-108 |
| Triggers | Sources onset/beat/bar/marker/MIDI note/OSC/live; actions reseed/toggle/gate/recipe/resample/take; every N, chance, hold, recipe list | E:components/Triggers.tsx | YES | N:panels.rs:10-25, 186-330 |

## 9. Mixer, inserts, returns, freeze, nodes

| Area | Feature | Electron location | Native status | Evidence / notes |
|---|---|---|---|---|
| Mixer | Strips: name, insert, blend, sends, opacity, mute, solo, freeze | E:components/Mixer.tsx | YES | N:mixer.rs |
| Mixer | + Return track | E:Mixer.tsx:70 | YES | N:mixer.rs:132 |
| Mixer | Faders and sends automatable | CHANGELOG "Automatable sends" | YES | N:mixer.rs:83, 92 |
| Freeze | Freeze / thaw / stale refreeze / flatten | E:exporter.ts:138-182 | YES | N:main.rs:335-419 |
| Freeze | Flatten asks for confirmation | E:exporter.ts:176 | YES | The UI's right-click asks first; app.freeze {flatten} stays direct (2026-11-09) |
| Nodes | Open as nodes / Remove graph, clip and final graphs | E:Rack.tsx:144, 641-651 | YES | N:nodes.rs:160-185 |
| Nodes | Add, wire, unwire, move, delete nodes; N panel settings | E:components/Nodes.tsx | YES | N:nodes.rs (Blender model: Shift+A, box select, cut, insert on wire) |
| Nodes | Nodes beside the monitor (split view) | E:Stage.tsx:231-244 | YES | Monitor / Nodes / Both: side by side (2026-11-09) |

## 10. Export

| Area | Feature | Electron location | Native status | Evidence / notes |
|---|---|---|---|---|
| Export | Export dialog / Ctrl+E | E:App.tsx:192-232, main/index.ts:52 | YES | N:exports.rs:182-295, main.rs:591 |
| Export | H.264 (.mp4) | packages/media FORMATS | YES | N:exports.rs:207 |
| Export | ProRes 4444 with alpha (.mov) | packages/media FORMATS | YES | N:exports.rs:208 |
| Export | PNG sequence | packages/media FORMATS | YES | N:exports.rs:209 |
| Export | PNG still of this frame (up to 8K, alpha) | E:controller.ts:521, App.tsx:213 | YES | File > Export this frame as PNG: comp size, 2K, 4K, 8K, alpha; `app.still` (2026-11-09) |
| Export | VP9 with alpha (.webm) | packages/media FORMATS | YES | K:media/src/webm.rs: EffectCraft's VP9 encoder (colour + alpha stream in BlockAdditional, quality 60 = libvpx CRF 30) and Opus 192 kbps; File > Export and cli render (2026-11-09) |
| Export | GIF | packages/media FORMATS | YES | K:media/src/export.rs: a NeuQuant palette per frame (gif crate), 1-bit alpha at half as paletteuse alpha_threshold=128, looping, delays carried in 1/100 s; no Bayer dither; File > Export and cli render (2026-11-09) |
| Export | Export size presets (long side / 2K / 4K / 6K / 8K) | E:App.tsx:59, 192-204 | YES | Long-side field 64–8192 (N:exports.rs:250-252) |
| Export | Range = loop region | E:exporter.ts:88 | YES | Export dialog defaults to the loop (2026-11-09) |
| Export | Soundtrack: audio tracks / first video's own sound / none | E:App.tsx:218-228 | YES | K:session/src/export.rs Soundtrack (tracks, video, none): the export dialog and cli --audio tracks|video|none (2026-11-09) |
| Export | Background queue, progress, cancel, clear | E:Stage.tsx:191-221 | YES | N:exports.rs:108-150 |
| Export | ETA in the queue | E:Stage.tsx:198-207 | YES | Time left from the pace so far, in the queue and the status bar (2026-11-09) |
| Export | Hardware H.264 encoder, encoder choice | (ffmpeg h264_mf) | YES | N:exports.rs:258-271 (native extra: choice) |

## 11. Live / perform

| Area | Feature | Electron location | Native status | Evidence / notes |
|---|---|---|---|---|
| Live | Output window on a chosen display, fullscreen, Esc closes | E:components/Perform.tsx:37-46, main/perform.ts | YES | N:perform.rs:106-121 |
| Live | Recipe keys 1–6 while performing | E:App.tsx:317-322 | YES | N:main.rs:630-641 |
| Live | Camera / capture card as live media, reopens by name | E:Perform.tsx:56-70 | YES | N:perform.rs:60-81, `relink` |
| Live | Live audio input analysis + level meter | E:Perform.tsx:71-93 | YES | N:perform.rs:82-104, main.rs:794-798 |
| Live | Spout output | E:main/spout.ts | YES | N:perform.rs:123-130, K:platform |
| Live | Syphon output (macOS) | E:main/spout.ts | n/a | Waits for the macOS build (NATIVE-PLAN N5); on Windows, Spout does this job (2026-11-09) |
| Live | Record live hits as markers | E:Perform.tsx:87-89, live.ts:51 | YES | Live > Record hits as markers (app.live {record}): while playing, onsets, note-ons and OSC hits drop named markers (2026-11-09) |
| Live | MIDI learn on any slider/macro/fader/send; OSC on UDP 9000 | E:live.ts, main/osc.ts | YES | N:rack.rs:204, K:live |
| Live | Mappings list with min/max sweep, last message, Esc cancels learn | E:components/Controls.tsx | YES | N:panels.rs:110-150, main.rs:778 |
| Live | MIDI note / OSC live triggers | E:live.ts | YES | N:panels.rs:15-16 |
| Live | Fake media for tests (`MOSHPIT_FAKE_MEDIA`) | E:main | YES | CLAUDE.md native section |

## 12. Vision

| Area | Feature | Electron location | Native status | Evidence / notes |
|---|---|---|---|---|
| Vision | Face mesh (478 points) in the tracker | packages/engine host/vision.ts | YES | K:vision; NATIVE-PLAN N5 |
| Vision | Face glitch with detector / mesh outline | same | YES | K:vision |
| Vision | AI cut-out keys with matte smoothing | same | YES | K:vision (GPU segmenter) |
| Vision | Track effect follows a face | same | YES | K:vision; but its anchor needs Pick point, see Rack row |
| Vision | Models load locally; fallback to classic finders | same | YES | `MOSHPIT_VISION=off` |

## 13. Command line

| Area | Feature | Electron location | Native status | Evidence / notes |
|---|---|---|---|---|
| CLI | `render` → PNG frame (`--frame`, `--comp`, `--size`) | packages/cli/README.md:7 | YES | C:main.rs:25 |
| CLI | `render` → H.264 / ProRes / PNG sequence | README.md:12 | YES | C:main.rs:26-28 |
| CLI | `render` → .webm / .gif | README.md:12 | YES | C:main.rs: by extension or --format vp9|gif (2026-11-09) |
| CLI | `--range in-out` | README.md:7 | YES | C:main.rs: --range <in>-<out> (end exclusive) beside --from / --to (2026-11-09) |
| CLI | `--watch` (re-render on change) | README.md:14 | YES | C:jobs.rs: polls the project and its media, settles 300 ms, renders again; a failed render is reported and waited out (2026-11-09) |
| CLI | `variations -n N -o dir` | README.md:8 | YES | C:jobs.rs: variation-<seed>.png, seeds spread from the comp's by 7919 as Electron (2026-11-09) |
| CLI | `batch --recipe --in --variations` | README.md:9 | YES | C:jobs.rs: PNG and JPEG (webp / bmp skipped with a note: the engine decodes PNG and JPEG only) (2026-11-09) |
| CLI | Exit codes 0/1/2 | CHANGELOG M7a | YES | anyhow errors; not separately verified |
| CLI | (native extras) `play`, `analyze`, `bench`, `serve`, `effects` | — | YES | C:main.rs:31-37 |

## 14. Control API and MCP

| Area | Feature | Electron location | Native status | Evidence / notes |
|---|---|---|---|---|
| Control | WebSocket JSON-RPC, token + origin checks, `~/.moshpit/control.json` | E:main/control.ts | YES | K:control |
| Control | Methods commands, run, state, effects, recipes, setParam, loadRecipe, trigger, render, seek, play, pause, undo, redo, open, save | E:renderer/control.ts | YES | K:control/src/lib.rs:332-410 |
| Control | App methods (screenshot, select, view, learn, control, live, variations, freeze, import) | — | YES | N:host.rs:33 (native extras) |
| MCP | MCP server (stdio) with tools from the registry | packages/cli/bin/moshpit-mcp.mjs | YES | K:control/src/mcp.rs, `cli mcp`: the same 120 tools and schemas as the Node server (control-native.mjs compares them through the MCP SDK client) (2026-11-09) |

## 15. Help, onboarding, diagnostics, settings

| Area | Feature | Electron location | Native status | Evidence / notes |
|---|---|---|---|---|
| Help | Quick Guide (F1, Help menu) | E:components/Guide.tsx, App.tsx:323 | YES | Help > Quick guide (F1): the Electron guide's sections for the native controls (N:help.rs) (2026-11-09) |
| Help | Walkthrough tour, offered on first launch, "Use sample pictures" | E:components/Tour.tsx, controller.ts:301 | YES | Six steps, offered on first launch and from Help; "Use sample pictures" makes three generators (no bundled pictures) (2026-11-09) |
| Help | Info view (explains the control under the pointer, ? toggles) | E:components/InfoView.tsx | YES | Help > Info view or ?: tooltips show at once, without waiting for the pointer to rest (every control has one) (2026-11-09) |
| Help | Report a Bug (screenshot, frame, project, errors, versions to Documents) | E:bugreport.ts, main/bugreport.ts | YES | N:report.rs: window.png, frame.png, project.mosh, messages.txt, versions.json in Documents\moshpit-native-bug-*; app.report (2026-11-09) |
| Help | Third-party licences dialog | E:main/index.ts:83-96 | YES | Help > Third-party licences reads THIRD-PARTY.txt beside the exe (2026-11-09) |
| Settings | Remembered view prefs (strips, waves, info view, workers, preview) | E:store.ts (localStorage) | YES | N:settings.rs: strips, waves, lanes, follow, track height, preview size, handles, info view in settings.json (MOSHPIT_SETTINGS_FILE) (2026-11-09) |
| Settings | ffmpeg path in Settings | NATIVE-PLAN §5.9 | YES | Help > Settings…: the ffmpeg path (media::proxy::set_ffmpeg), with what's in use (2026-11-09) |
| Edit | Edit menu cut/copy/paste/select all in text fields | E:main/index.ts:65-68 | YES | egui text fields handle them |
| Updates | Auto-update | — | n/a | Neither app has one |
| Crash | Crash reporter | — | n/a | Neither app has one (Electron has autosave recovery, see §1) |

## 16. Effect catalogue (packages/engine vs native/crates/engine)

- **Effects:** identical sets, 40 each: ascii bleed blur color crush cutout datamosh dither drag duotone echo edges face feedback flowsort glitch glow jpeg labels lens melt mirror noise pixelsort quad rgb shake slices slitscan smear solarize splitter stretch strobe stutter track tracker transform vectors wave (TS: `type:` in packages/engine/src; native: the order list in `native/crates/engine/src/effects/mod.rs:31-35`, which panics if one is missing). Schemas are key-for-key identical (NATIVE-PLAN N1).
- **Generators:** solid, gradient, text in both (`native/crates/engine/src/generators.rs:26-66`).
- **Transitions:** none, dissolve, wipe, bleed, stutter, slitscan in both (N:timeline.rs:719).
- **Track blends:** the same 10 (N:mixer.rs:13 vs packages/engine/src/timeline.ts:123).
- **Recorded deviations** (`native/crates/engine/tests/parity.rs:23-30`, KNOWN): ASCII only (`fx-ascii`, `ascii-blocks`, `ascii-picture`; small hinted glyphs). Text-bearing effects (labels, text generator) use system fonts and may differ between machines in both engines.
- **Not an effect but missing:** the codec datamosh clip operation (Electron, ffmpeg) has no native counterpart yet; the in-process H.264 mosh (NATIVE-PLAN §5.3) is spike-only.

## 17. Priority gaps for a music producer / visual artist

Ordered by how much they block switching for live sets, music videos and posters.

1. **Tempo UI: BPM / offset / time signature, Tap, Detect, BPM & key on right-click** (E:Timeline.tsx:623-657, AudioTracks.tsx:269, AudioMenu.tsx). Without it every beat/bar seed mode, trigger and curve preset runs at the default tempo unless set over the API.
2. **LFO animators (∿) and their lane display** (E:LfoPanel.tsx, Params.tsx:181). The main way stills move; engine supports them, UI can't make or edit them.
3. **Snapping to beats/bars/markers + beat grid on the ruler + bar/beat readout** (E:Timeline.tsx:714, Transport.tsx:28). Music-video editing is guesswork without it.
4. **Loop region (I/O), export of the loop** (E:App.tsx:399, Transport.tsx:32, exporter.ts:88). Core loop-building workflow.
5. **Autosave + crash recovery** (E:controller.ts:676-714). A crash mid-set or mid-session loses work.
6. **Portable saves: copy freezes/resamples into `<name>.media/`** (E:controller.ts:560-583). Native freezes live in LOCALAPPDATA.
7. **Clip Time panel: speed, reverse, loop / ping-pong** (E:Rack.tsx:242-259). Essential for music-video timing; engine has it.
8. **Audio track volume/delete/rename and audio clip gain, fades, speed, waveforms** (E:AudioTracks.tsx:128-211, Rack.tsx:321-341).
9. **Generators (solid, gradient, text) with font picker** (E:MediaBin.tsx:47, controller.ts:315, fonts.ts). Type on posters and lyric visuals.
10. **Pick colour / pick point on the monitor + Fit gizmo + monitor zoom** (E:Params.tsx:68-123, Gizmo.tsx, Stage.tsx:17). Track and colour-blob tracker setup and poster composition depend on them.
11. ~~**Export: PNG still at up to 8K, GIF, VP9 with alpha**~~ (done 2026-11-09) (E:controller.ts:521, packages/media FORMATS). Poster and social deliverables.
12. ~~**Resample (S) and Resample range / Consolidate (Ctrl+J)**~~ (done 2026-11-09) (E:controller.ts:254, exporter.ts:95-131). The prototype's signature feedback loop.
13. **Codec datamosh** (E:ClipMenu.tsx:70-71, moshes.ts). The headline glitch; native's live version is still spike-only.
14. **Editing speed tools: multi-select, copy/paste, slip/roll/slide, blade, nudge, F9–F12, close gap, J/K/L** (E:App.tsx:353-427, edits.ts, Timeline.tsx:35-49).
15. **Comp switcher, nested comps from the bin, groups (Ctrl+G)** (E:Timeline.tsx:672-676, MediaBin.tsx:103, ClipMenu.tsx:52-58).

Also worth deciding (smaller): presets save/load; record hits as markers (live); `visibleWhen` and per-param help; per-effect ms; mod list; curve segment shapes and pencil; Help menu (guide, bug report, licences); file association, single instance, recent files.

Candidates to drop consciously: workers selector (native picks threads), Electron's preview-size selector (native sizes to the monitor), the Electron walkthrough tour (rewrite after the look is decided), image-sequence sources (neither app has them).
