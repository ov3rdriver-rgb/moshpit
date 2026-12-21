# Tester build: read me first

Thanks for testing. This is a glitch-art tool for posters, album art, music visuals and live sets. It moshes pictures and video together through a stack of effects, and it can lock everything to music.

This is the native rebuild (0.0.1): faster, with no browser inside. It has no name yet, so the files and the window are called `app`. Things will break, and that's the point: every crash, confusion or "why can't I…" you send makes it better.

## Install

**Windows 10/11, 64-bit**

1. Run `app_0.0.1_x64-setup.exe`.
2. Windows will probably say **"Windows protected your PC"**. The app isn't code-signed yet, so Windows doesn't recognise the publisher. Click **More info**, then **Run anyway**.
3. It installs for your user only (no admin prompt) and opens from the Start menu. Double-clicking a `.mosh` project opens it.

If you'd rather not install anything, unzip `app-0.0.1-windows-x64.zip` anywhere and run `app.exe`.

To remove it, go to Windows Settings → Apps → app → Uninstall.

**macOS and Linux**

Builds for macOS (`.dmg`, Apple silicon and Intel) and Linux (`.deb`, `.AppImage`) come from CI and have had far less testing than Windows. On macOS the app isn't signed: right-click it and choose **Open** the first time. Live cameras, Spout output and the hardware H.264 encoder are Windows-only for now.

## First launch

It opens empty. Drop a few pictures, a video or a song anywhere on the window, or use **File > Import media…**. A short walkthrough offers itself the first time; **Help > Walkthrough** brings it back, **Help > Quick guide** (F1) and **Keyboard shortcuts** cover the rest, and **Help > Info view** (?) explains whatever you point at.

## What to try

Do as much or as little as you like. The ✱ items are the ones most worth your time.

**Stills**
- ✱ Drop a few of your own images on the window, then add effects in the rack on the right and push the sliders hard. The effect list has a search box and pins for the ones you use most.
- ✱ The **look** of a comp has dice (effects, look, or both), an A/B switch and a morph between the two. Roll it until something sticks.
- **Variations** (V) shows six takes at once. Keep one as a preset in the preset library and use it on another clip.
- ✱ Export this frame as a PNG at a large size (**File > Export this frame as PNG**). Does it look like the monitor?

**Video and the timeline**
- ✱ Drop a video in and play it (Space, or J / K / L). Put clips on tracks; move, trim, slip, split (blade), ripple and roll them; copy, cut and paste; undo anything (**Edit > History** lists the steps).
- ✱ **Masks**: open **Mask** under any effect's settings and switch it on. Place the rectangle, ellipse or path on the monitor, or make it from the picture's brightness or a colour, from a person, face, hair, clothes or objects in it, or from another source (a matte). Feather it; automate it, single path points included. The **Mask** effect cuts a clip, a track or the comp to its mask. Show mask is on the monitor only.
- Drag a video clip's edge: it stops at the end of the video. **Shift-drag** the edge stretches the clip (slow motion or sped up). Sound clips do the same, and a clip made faster is cut back to its media.
- A clip of several videos mixes them: strips, blocks, collage. Try a clip's **speed**, **reverse** and **ping-pong**.
- ✱ Right-click a video clip → **Codec mosh**: a real broken-codec datamosh (key frames dropped), or one clip's motion spliced into the next. **+ Mosh** on the timeline puts a mosh clip over the tracks below.
- Nest a comp inside another, freeze a track, add a transition.
- ✱ **Export** (File > Export): H.264, ProRes 4444, WebM with alpha, GIF, a PNG sequence or the sound as WAV; the whole comp, the loop region or by section. Does the file match what you saw?

**Music**
- ✱ Drop a song in. It finds the tempo, the beat grid and the key; clips and keys snap to beats. The metronome (**Click**, on the transport bar) checks the grid by ear.
- ✱ Right-click a setting → automate it: draw a curve, follow the audio (kick, snare, level), or add an LFO synced to the bar.
- Set a loop region and play inside it while you change things.

**Motion graphics**
- Make a motion comp from the bin: text, shapes, solids, with keyframes and expressions, edited in the rack. Put it on a track and glitch it like any clip.

**Live**
- Right-click a setting → **Learn MIDI / OSC** (OSC on UDP port 9000), then move a knob. **Live > Follow MIDI clock** takes the tempo, start and stop from your DAW or drum machine.
- **Live** menu: a camera as a source, a second output window, and Spout output for Resolume, TouchDesigner or OBS (Windows).

**Faces and people**
- Face mesh, face-outline glitch, the AI cut-out and the blob tracker run on your machine; nothing is uploaded. They work best on clear, front-facing faces.

## What we'd love to hear

- Anything that **crashes, freezes or looks wrong**.
- Anywhere you got **stuck or confused**, even for a few seconds.
- What you **made**: send a picture or video if you're happy to share it.
- What you **wished it did**.
- Your **computer**: CPU, graphics card and RAM. Speed varies a lot between machines.

## Updates

When a build is set up for it, the app looks for a newer version at launch and once a day and offers it; **Help > Check for updates…** asks at any time. It installs only when you say so, and only an update signed by us. The check sends the version you have, your system and your processor, nothing else; **Settings > Updates** turns it off.

## Reporting a bug

**Help > Report a bug…** saves a folder in Documents with a screenshot, the current frame, the project, recent messages and versions, then opens it. Nothing is sent: zip that folder and send it with a sentence or two about what you were doing.

If the app closed on its own, also send the newest file in `%LOCALAPPDATA%\moshpit-native\crashes` (paste that into the Explorer address bar), if there is one.

## Known limits in this build

- No auto-update. New builds arrive as a new installer; install it over the old one.
- Unsaved work is snapshotted every 30 seconds; if the app closes without saving, the next launch offers it back, and **File > Earlier autosaves** goes further back. Still save often (**File > Save a new version** keeps the old one).
- Playback speed depends on the effects and the preview size. Each effect in the rack shows the milliseconds it took on the last frame; anything over about 25 ms on its own can't keep up with 30 fps, so turn it off while you edit or lower the preview size.
- Feedback and Datamosh bleed build on the previous frame, so they look different when you jump to a frame cold than when you play through to it. Exports play through, so they match playback.
- A few video files can't be decoded by the built-in codecs. If you have ffmpeg installed, point the app at it in the settings and those files go through it.
- Projects from the older Electron builds open, but some effects were changed on purpose and will look different.
- The name and the look of the app are placeholders.
