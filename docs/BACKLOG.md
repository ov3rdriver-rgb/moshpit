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

## Open
- Long-session soak test: play, scrub and edit for 30+ minutes and watch frame rate. During debugging a dev window slowed to ~1 fps after many reloads (fresh instance fine); unclear if real.
- Monitor zoom magnifies the preview render; re-render at a higher resolution when zoomed in past 100%.
- Hot reload during `pnpm dev` resets the project (state lives in module scope); keep it across reloads for smoother iteration.
- Help → Report a bug: save a screenshot, project state and recent errors to `bug-reports/` in one click.
- Benchmark playback with several video tracks at once.
- Node-based chains ("graph of stacks"): designed in conversation, waiting on scope/timing decisions.
