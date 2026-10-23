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
- Soak test (2026-10-23, 30 min, deliberately heavy chain on 720p video, this laptop): memory flat (~3.4 GB) and render speed steady after an early dip, so no leak. But after a 5 s stall at minute 8, dropped frames rose from ~30 to ~340 per 13 s of playback and stayed there, while frames rendered per second stayed ~22. Suspected: CPU thermal throttling pushing the heavy chain just under 30 fps, plus temporal playback pinning frame runs to workers so it never catches up. To check: rerun `e2e/soak.mjs` (now also logs queue lag) on a lighter chain and/or a cooler machine. If it's the playback, let pinned runs fall back to free workers when they lag.
