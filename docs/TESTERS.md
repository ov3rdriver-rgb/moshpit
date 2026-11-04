# Moshpit beta: read me first

Thanks for testing! Moshpit is a glitch-art tool for posters, album art, music visuals and live sets. It moshes pictures and video together through a stack of effects, and it can lock everything to music.

This is an early build (0.2.0-beta.20). Things will break, and that's the point: every crash, confusion or "why can't I…" you send makes it better.

## Install (Windows 10/11, 64-bit)

1. Run `Moshpit-0.2.0-beta.20-win-x64.exe`.
2. Windows will probably say **"Windows protected your PC"**. The app isn't code-signed yet, so Windows doesn't recognise the publisher. Click **More info**, then **Run anyway**.
3. Pick an install folder and finish. Moshpit opens from the Start menu.

If you'd rather not install anything, use `Moshpit-0.2.0-beta.20-win-x64-portable.exe` instead. It runs straight from wherever you put it, and it starts a little slower.

To remove it, go to Windows Settings → Apps → Moshpit → Uninstall.

## First launch

Moshpit opens empty: drop a few pictures or a video anywhere on the window (or make a **Solid**, **Gradient** or **Text** from the Media tab), and it offers a **3-minute walkthrough**. Take it if you like; you can bring it back any time from **Help → Walkthrough**. **Help → Quick Guide** (F1) is a one-page cheat sheet. Point at any control, and the **Info** box in the bottom left says what it does.

## What to try

Do as much or as little as you like. The ✱ items are the ones most worth your time.

**Stills**
- ✱ Drop a few of your own images on the window. Try the **recipes** (top bar), press **R** to reseed, and click **Variations** to see six takes at once.
- Add effects from **+ Add effect…** at the bottom of the chain and push the sliders hard. New this build: Lens, Splitter, Smear, Stretch, Melt, Shake, Glitch blocks, Strobe, ASCII, Colour, Glow, Blur, Solarize, Duotone, Dither and Edges.
- **Fit** (Clip tab) places the picture: contain, scale, rotate, and **Handles** to drag it around in the monitor. Media tab → **New** makes a solid, gradient or text layer; the text's **Font** box lists every font on your machine, and its size, position and colours animate (∿) or automate like any slider.
- The **fx** button on a track header is the track's insert: effects there run on every clip of the track, like a DAW channel.
- ✱ **Export** a PNG at 4K or 8K. Does it look like the preview?
- **Track** (in the effect list): follow a face or a colour, then hold it still, centre it or punch in. Make the clip a mosh clip, add a Text from the Media tab as a second source, and tick **Pin a source to it** to have the text ride on the face.

**Moving pictures**
- ✱ Click a slider's **∿** button to animate it, then press **Space**. A still becomes a 4-second loop.
- Try the recipes *Moving datamosh*, *Kaleido tunnel* and *Slit-scan drift*.
- The strip above the ruler is an overview of the whole comp: drag its window to scroll. Set a loop and click **Section** to name that stretch (intro, drop…); click the band later to loop it. Ctrl-drag a clip to copy it.
- Drop in a video. Scrub, play, and drag clips around the timeline. **B** is the blade (cut) tool, **A** is select. Dragging a video's picture now moves its sound with it; **Ctrl+L** unlinks them. The **⇅** by a track's name is auto-select, as in Resolve: a ripple delete (Shift+Delete), a ripple trim or an insert on another track moves this one along too, and **Ctrl+K** cuts every auto-selected track at the playhead. Leave it off on the song.
- Clip tab → **Time**: slow a clip down (it stutters, on purpose), reverse it, or make it loop or ping-pong past its end; its sound slows and reverses with it, tape-style. On a looping clip, set an effect's **Seed** to *every loop of the source* and each pass gets a fresh take. **Ctrl+J** bakes the selected clip into a new video source.
- ✱ Cut a clip in two (**B**, or **Ctrl+K** at the playhead), select the first half and press **Ctrl+T**: a dissolve into the second. In the Clip tab under **Transition**, try **Mosh bleed** (a real broken-keyframe datamosh across the cut), **Stutter cut** and **Slit-scan wipe**, and drag the length. If the clip's sound is linked, the sound crosses the cut with it.
- Right-click a video clip → **Codec mosh** for a real broken-codec datamosh.
- Select a clip and click **Variations**: six takes for that clip; click one to keep it. **Shift+R** steps through the takes you kept; the selected clip shows them as chips along its bottom edge (click one), and the Clip tab's **Takes** panel lists them. A heavy track can be frozen with the **❄** on its header: it plays a rendered video while you work on the others, and any edit offers to unfreeze it. If you change something the frozen track depended on (reseed the comp, say), the ❄ turns amber: click it to refreeze. Right-click the ❄ to flatten: the video becomes the track's only clip, for good.
- Open the **Mixer** (timeline bar) and click **+ Return** for a return track: put an effect on it (its fx button) and turn up a track's send to it. The dry track plays on; the return shows the sent part through its effect, wherever it sits in the stack. Right-click the send slider to automate it, like any other setting.
- Export an MP4.

**Music** (the heart of it)
- ✱ Click **+ Audio**, drop a song on the new track, and click **Detect** to find the tempo (right-click the song for its BPM and key). Drag a clip's top corners to fade it in or out, and its gain line up or down for volume.
- ✱ Right-click a slider → **Automate with a curve**. The curve appears as a lane under the track it drives (Ableton style); the bar above it has **+ setting…** for more. Click the purple clip on the timeline, then click inside it to add points and drag them around. Right-click a point to delete it; drag the small dots between points to bend the curve. Press **P** for the pencil and drag across the clip: it draws steps on the beat grid (16ths), Ableton style. **A** is the normal tool again. A slider's ∿ animator shows up as a wave in its own lane under the track, and an audio follower draws as a band around the curve it pushes, so you can see what's drawn and what's modulated.
- Right-click a slider → **Automate from audio**, so the slider follows the kick or the bass.
- In the **Comp** tab, open **Triggers** and make something happen on every beat or every hit.
- ✱ Right-click a slider → **Map to a new macro**. Map a few more settings to it, then turn the one macro knob on the Comp tab: everything moves together (Ableton's rack macros). Right-click the knob to automate it or put it on a MIDI knob.
- Export an MP4 with the soundtrack.

**Live** (if you do live visuals)
- Comp tab → **Perform**: open the output on a second screen, add a webcam, listen to a mic. Keys 1–6 switch recipes.
- Right-click a slider → **Learn MIDI / OSC**, then twist a knob on your controller.
- If you use Resolume, TouchDesigner or OBS with Spout, Moshpit can send its picture to them as "Moshpit".

## What we'd love to hear

- Anything that **crashes, freezes or looks wrong**.
- Anywhere you got **stuck or confused**, even for a few seconds.
- What you **made**: send a picture or video if you're happy to share it.
- What you **wished it did**.
- Your **computer**: CPU, graphics card and RAM. Speed varies a lot between machines.

## Reporting a bug

**Help → Report a Bug…** saves a folder in *Documents\Moshpit bug reports* containing a screenshot, the current frame, the project and recent errors, then opens it. Zip that folder and send it with a sentence or two about what you were doing. If the app froze and you had to close it, just tell us what happened.

## Known limits in this build

- Windows only for now; a Mac build is coming.
- No auto-update. New builds arrive as a new installer; install it over the old one.
- Unsaved work is snapshotted every 30 seconds; if the app closes without saving, the next launch offers it back. Still save often.
- Playback speed depends on the effects and the preview size. Each effect in the chain shows how many milliseconds it took in the last frame; anything over about 25 ms on its own can't keep up with 30 fps, so turn it off while you edit or drop the **preview** size (transport bar) to 540p or 360p. The preview size never changes the export, which is rendered at the full size you set.
- Feedback and Datamosh bleed build on the previous frame, so they play smoothly in order but look different when you scrub to a frame cold (shorter trails) than when you play through to it; exports play through, so they match playback. Effects that read earlier frames (Slit-scan, Stutter, Feedback, bleed) are cheapest early in the chain: everything before them is what the history costs. The pixel-heavy CPU ones (Pixel sort, Mosaic, Cut-out, JPEG) are the slow ones now.
- Scrubbing a freshly imported long video is slow until its half-size proxy is made ("making proxy…" in the transport bar). After that it's instant.
- Projects you save (`.mosh`) will keep opening in future builds.
- Face effects and the AI cut-out work best on clear, front-facing faces.
