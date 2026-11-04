# Timeline workshop: Resolve × Ableton → Moshpit

A planning note, not a spec yet. It sets out how DaVinci Resolve's edit timeline and Ableton Live's Arrangement view each work, what Moshpit's timeline has today, and where the two models can be fused into something better suited to glitch video that runs on music. Decisions marked **?** are the owner's to make; everything else is a proposal.

## 1. What Moshpit's timeline is today

- **Model:** a comp holds picture tracks (compositing order, top wins), audio tracks, and automation tracks. A picture clip is one source and an effect chain (media clip) or several sources through a base mix and a chain (mosh clip). Tracks have blend and opacity; a group is a nested comp shown inline under its row. Comps nest.
- **Editing:** select / trim / blade tools; move, trim, slip, slide, ripple trim, roll, ripple delete, close gap, split (K), nudge, duplicate (Ctrl+D), combine (Ctrl+G with clips) and group (Ctrl+G with tracks), link picture and sound (Ctrl+L), lock, disable (D), insert vs overwrite drops (Alt), F9–F12 edits from the bin, J/K/L shuttle.
- **Time:** bars/beats and seconds on the ruler, tempo detect and tap, snapping to frames / beats / markers / clip edges / playhead, loop region (In/Out), markers.
- **Modulation:** automation clips are curves on their own tracks (edited inline), LFO animators and audio followers on any param, musical seed modes, triggers on beats and onsets.
- **Missing or awkward:** automation lives apart from the track it drives; no transitions; no clip speed; no clip looping (a short source past its end just holds); no overview/minimap; no "freeze"; clips carry everything (there is no track chain), which is the Resolve model, where the owner's instinct is the Ableton one.

## 2. Resolve's edit-page timeline, in brief

- **Tracks** V1…Vn stack upward (V1 at the back), A1…An downward. Headers: lock, auto-select (which tracks ripple ops touch), enable, solo/mute, height. Audio clips show a waveform, a **level line** you drag for gain, and **fade handles** at the top corners.
- **Clips** carry their own effects, transform (zoom, position, rotation, flip, crop), composite mode and opacity, speed/retime, and keyframes; the **Inspector** edits the selected clip, and keyframes show as a thin ribbon under the clip that expands into a curve editor. **Compound clips** nest; **adjustment clips** sit on a higher track and apply their effects to everything beneath; **Fusion clips** open the node graph.
- **Editing:** one-key tools (A select, T trim, B blade); in trim mode, the position of the grab decides ripple, roll, slip or slide; dynamic trim with J/K/L; 3-point edits from a source monitor (insert, overwrite, replace, fit to fill, place on top); linked selection; **transitions** dropped on edit points; markers with colour, duration and notes; flags; timeline view options (filmstrips, waveforms, stacked timelines); take selector for alternate shots.
- **Spirit:** the clip is the unit; the timeline is a picture of what plays when; mixing is the Fairlight page, elsewhere.

## 3. Ableton's Arrangement view, in brief

- **Tracks** are channel strips: each has one lane of clips, a device chain (instruments and effects live on the track, not the clip), volume/pan, sends, and it folds into **group tracks** (which are themselves tracks with a chain). **Return tracks** and the **Master** are tracks too.
- **Automation** is per track, per parameter, shown as **lanes stacked under the track** ("show automation"; a lane picker per lane; any number of lanes). Breakpoints are drawn or dragged on the lane; the pencil (B) draws steps on the grid. Clips also carry **clip envelopes** (relative modulation that travels with the clip). Automation is absolute and stays on the track when clips move, which is both its strength (mix moves) and its trap (clips shift under their automation).
- **Clips** are regions of a longer source: loop brace, start/end, warp, gain, fades, and **Consolidate** (Ctrl+J) renders a selection into a new clip; **Freeze** renders a whole track's chain to audio to save CPU. Duplicate (Ctrl+D), split (Ctrl+E), draw/erase, Ctrl+drag copies.
- **Time:** bars.beats ruler with an **overview strip** at the top for navigation, locators (markers), the **loop brace** that is both playback loop and selection, and **follow** scrolling. Zoom is around the mouse and per track height.
- **Spirit:** the track is the unit; the timeline is a mix; clips are material the track plays.

## 3b. FL Studio's Playlist, and why it matters here

FL's model is the odd one out, and it is the closest to what Moshpit already is:

- **Free lanes.** Playlist tracks are not channels: any lane takes audio clips, pattern clips and automation clips side by side. Lanes are organisation, not routing.
- **Patterns.** A pattern is a reusable block; its clips are instances, and editing the pattern changes every instance. (Moshpit: a comp used as a clip source is exactly this, and a group is a pattern of one use.)
- **Automation clips are clips.** They sit on the playlist, target any parameter anywhere (not just their own track's), and are cut, moved and copied like audio. (Moshpit's automation tracks are this, word for word.)
- **The mixer is separate.** Sound reaches effects by being *routed* to a mixer insert; the insert has the chain, sends and routing to other inserts. Several channels can share an insert; one channel can go to several.
- **The picker panel** lists patterns, audio and automation for dragging into the playlist (Moshpit's bin).

So: FL's playlist is the skeleton Moshpit has. What FL lacks is what the Ableton and Resolve sections supply: lanes-under-the-track as a *view* of automation (FL automation clips far from what they drive are hard to read), compositing order (video needs it), and edit tools. The synthesis, restated with FL in it:

- **Skeleton (FL):** free lanes for automation clips stay, targeting anything; comps are patterns; the bin is the picker.
- **Routing (FL mixer, Ableton strips):** picture tracks route to **inserts** (a chain + blend + opacity + sends) rather than owning a chain outright. A track's own insert is the Ableton default; several tracks sharing one insert, and sends to a return insert, are the FL extras. §5.1's "track chain" becomes "the track's insert", which is a better foundation for the mixer view on the DAW roadmap.
- **View (Ableton):** automation lanes fold out under the track they drive; a lane is a filtered view of the same automation clips, so nothing moves between models.
- **Tools (Resolve):** trim modes, transitions, takes.

## 4. Where they disagree, and what Moshpit should do

| Question | Resolve | Ableton | Moshpit today | Proposal |
| --- | --- | --- | --- | --- |
| Where do effects live? | On the clip | On the track | On the clip (and the comp's final chain) | **Both.** Keep clip chains (a glitch is often per shot). Add a **track chain** that every clip on the track passes through, then the blend. A group's chain is already this for a group. See §5.1. |
| Where does automation live? | Keyframes on the clip, shown under it | Lanes under the track, absolute | Separate automation tracks with curve clips | **Lanes under the track**, Ableton style, driving that track's chain, blend and opacity; **clip envelopes** for clip-chain params that move with the clip. Automation clips stay as the storage model. See §5.2. |
| Vertical order | Compositing (top wins) | Mixing (no overlap) | Compositing | Keep compositing: it is what video needs. Show it the Ableton way: every track is a strip with a header that reads like a mixer channel (blend, opacity, chain, automation). |
| What is a clip? | A shot with its own settings | A region of material the track plays | A shot with its own settings (plus mosh clips) | Keep, and add Ableton's region ideas: **loop** past the source's end, **speed**, **consolidate** (= Resample range, renamed and given Ctrl+J). |
| Transitions | On edit points | Crossfades on clips | None | **Mosh transitions** on edit points: a cut can crossfade, or bleed/datamosh across the cut (the second clip's motion drags the first clip's pixels). Glitch-native, and the thing a datamosh tool should obviously do. |
| Navigation | Zoom, scroll, markers | Overview strip, locators, follow | Zoom, Fit, markers | Add an **overview strip** (the comp's clips as blocks with a viewport window you drag) and **follow** during playback. |
| Saving CPU | Render cache (automatic) | Freeze track (explicit) | Stage cache (automatic), Resample range (manual) | **Freeze track**: render a track to a proxy video, show a snowflake, edits unfreeze. Automatic cache stays. |
| Alternate takes | Take selector | (Capture / comping) | Variations window | **Takes on a clip**: a clip keeps a list of seeds (takes); pick one on the clip or cycle with a key. The Variations window becomes "audition takes". |
| Loop region | In/Out marks | Loop brace = selection | Loop region | Make the loop brace **selectable from clips** (loop = selected clips' span) and a marker type with duration (sections: intro, drop…). |

## 5. The syntheses, in detail

### 5.1 Track chains (Ableton) on top of clip chains (Resolve)
A track gets its own chain, drawn in the Clip tab as a second rack when a track header is selected ("Track: Pixel sort → JPEG"), and run on the track's composited clip before the track blend. Nothing moves: clip chains stay as they are. Implementation is small because a group already does exactly this (a group clip's chain runs on the group's comp): a track chain can *be* a group of one track, rendered inline. Later milestones in the DAW roadmap (mixer view, macro racks, sends) hang off this.

Owner's call **?**: does a dropped effect go on the clip or the track by default? Proposal: on the clip when a clip is selected, on the track when its header is.

### 5.2 Automation lanes under tracks, plus clip envelopes
Today an automation track is its own row holding curve clips that target any param anywhere. Keep the storage, change the picture: a track header gets a ▾ that opens **lanes under the track**, one per automated param of that track (its chain, blend, opacity, and its clips' chains), with a lane picker like Ableton's. Curves for *track* params are absolute (time-based). Curves for *clip* params are **clip envelopes**: they are drawn inside the clip's own lane, and move, trim and split with the clip (as Ableton's clip envelopes do, and as Resolve's clip keyframes do). That fixes the trap in both programs: track automation stays with the mix, clip automation stays with the shot.

Musical glitch needs more than lines: keep the LFO animators and audio followers as **modulation**, drawn as a shaded band on the lane around the curve (Ableton 12's modulation display), so you can see what is automated versus what is modulated.

### 5.3 Clip regions: loop, hold, speed, consolidate
A clip past the end of its source currently holds the last frame. Add a clip **end behaviour**: hold, loop, ping-pong, reseed (for stills: a new take every loop). Add **speed** (retime: 25 % to 400 %, reverse) as a clip setting, with frame blending off (glitch tools want the stutter). "Resample range" becomes **Consolidate (Ctrl+J)**: render the selection into a new clip in place, source into the bin.

### 5.4 Transitions on edit points
A transition object sits on a cut between two clips on one track: crossfade (dissolve), wipe, and the Moshpit ones: **bleed** (the second clip's motion vectors drag the first clip's pixels for N frames), **stutter cut** (the cut repeats), **slit-scan wipe**. Rendered as a short overlap where the engine runs the transition's effect with both clips as sources (the mosh clip machinery already takes several sources and a chain, so a transition is a mosh clip the timeline makes for you).

### 5.5 Overview strip, follow, sections
A thin strip above the ruler draws every track's clips as blocks; drag the window to scroll, drag its edges to zoom (Ableton). Follow during playback (page or scroll, a toggle). Markers gain a duration and colour so a song's sections (intro, verse, drop) sit on the ruler as named ranges you can loop or select with a click.

### 5.6 Takes
A clip keeps **takes**: seed snapshots (and later, whole chain snapshots). The Variations window auditions takes for the selected clip; picking one adds it to the clip's take list; a key cycles takes live (performance: "next take" on a trigger). Resolve's take selector UI (a stacked strip above the clip) is the picture to borrow.

### 5.7 Freeze
Track header → Freeze renders the track to a proxy video (the comp's size, ProRes 4444 with alpha, in the app cache) and plays that instead; the track's clips grey out; any edit asks to unfreeze. Ableton's exact model, and it maps onto Resample range's machinery.

### 5.8 Small things worth stealing
- Audio clip **gain line** (Resolve/Ableton): drag the line on the clip up or down.
- **Auto-select** on track headers (Resolve): which tracks ripple edits and paste go to. Done 2026-11-01 (ripple edits, inserts and the playhead cut; not paste).
- **Ctrl+drag copies** a clip (Ableton); Alt already inserts.
- Pencil **draw tool** for automation that draws grid-sized steps (Ableton's B): stepped curves lock to the beat.
- Timeline **view options**: filmstrips on/off, waveforms on/off, automation lanes all open/closed, track heights preset.
- A **source monitor** with In/Out in the bin preview for 3-point edits is Resolve's best editing tool, and the one that needs the most UI; it waits.

## 5b. Progress

- 2026-10-31: **Inserts, phase 2: sends, returns, the mixer.** Return tracks (`track.return`, no clips) sum the sends of the tracks under them (`track.sends`, 0–1, pre-fader: the sender's opacity doesn't scale them) at their position in the stack, through their insert; the Mixer view (strips with blend, opacity, sends, M/S, fx, freeze) and a Sends panel in the Clip tab. Done 2026-11-04: macros (up to eight per comp on the Comp tab, each turning mapped settings over a range; a macro is a target itself), returns hear senders above them too (rendered first and reused by the composite; a sender above that mixes from below, or another return above, is ignored), and the insert's stages are cached (keyed on the clip picture under it). Done 2026-11-02: automatable sends (`{track, prop:'send', to}` targets; right-click a send slider, or the lane's "+ setting…").
- 2026-10-31: **Takes and Freeze.** Takes are seeds kept on a clip (`clip.seed`, `clip.takes`; Variations auditions them for the target clip, the Takes panel, Shift+R, a `take` trigger). Freeze renders a track's own picture to a ProRes 4444 proxy through the export queue (`onlyTrack`) and plays it in place of the clips; edits ask to unfreeze. Left: whole-chain take snapshots. Done 2026-11-04: the take strip on the selected clip (chips along its bottom edge), and stale freezes (a freeze signs what it depended on; the ❄ goes amber when that changes and its click refreezes; not automatic, since a refreeze is a render). Done 2026-11-02: freeze-and-flatten (right-click the ❄; `track.flatten` makes the video the track's one clip).
- 2026-10-30: **Transitions.** Dissolve, wipe, mosh bleed, stutter cut and slit-scan wipe on any cut (`clip.transition` on the outgoing clip; Ctrl+T, the clip menu, the Transition panel). Rendered over the incoming clip's first frames with the outgoing clip playing on underneath (DECISIONS.md). Done 2026-11-04: dissolve and wipe on the GPU (one shader pass; the others stay on the CPU). Done 2026-10-31: wipe and slit-scan direction, dragging the band to set the length, the audio crossfade on linked clips (`audioFades`: the outgoing sound plays on under the band and fades out, the incoming fades in).
- 2026-10-30: **Clip regions.** Speed, reverse and end behaviour (hold / loop / ping-pong) on every clip, applied where source frames are picked (`sourceLocal`); Consolidate on Ctrl+J. Left: retimed audio for linked clips, smooth (optical-flow) retime. Done 2026-11-04: reseed each loop, as the seed mode "every loop of the source" (per-pass index from `sourcePass`; a still loops by being nested as a comp).
- 2026-10-30: **Navigation.** Overview strip, Follow, Sections (markers with length and colour), Ctrl-drag copy. Done 2026-10-31: the audio gain line, view options (Strips, Waves). Done 2026-11-01: the pencil (P) drawing grid-sized hold steps on curve clips, and auto-select (⇅ on picture and audio headers, off by default): ripple edits, inserts and the Ctrl+K cut on other tracks act on an auto-selected track too (`rippleOthers`); paste still goes to the current track.
- 2026-10-30: **Clip envelopes.** Automation of a clip's own params follows the clip (move, split, duplicate, delete; not trims) through an AFTER hook, by matching a split half or duplicate to its source via the chain's seed keys. Track automation stays absolute. The pencil tool and the modulation bands came 2026-11-01: an LFO animator is a lane of its own (its sweep as a band, its wave on top, dimmed where a curve overrides it; `compAnimators` lists them for the render and the lanes alike), an audio follower is a band from what it adds to up or down by its amount with the envelope it really follows inside, and a curve with a follower on its setting is banded by the follower's reach.
- 2026-10-30: **Automation lanes, view only.** Lanes under each picture track (`TrackLanes`), a "+ setting…" picker from `trackTargets`, unclaimed clips at the bottom, a Lanes / Auto rows toggle. Storage unchanged. Clip envelopes, modulation bands and the pencil followed (above).
- 2026-10-30: **Inserts, phase 1.** Each track has its own insert chain (`track.chain`, the fx button on the header, `track:<id>` as a chain target); temporal effects in it read the track's earlier frames. A shared insert is a group. Still to do in this step: sends/returns (a return insert that receives weighted copies of tracks and composites as a layer), the mixer view, and stage-caching the insert's output.

## 6. Suggested order

Each step is a milestone with tests, in the usual way. Early steps are cheap and change how the timeline feels; later ones add machinery.

1. **Navigation and feel:** overview strip, follow, Ctrl+drag copy, auto-select, audio gain line, view options, marker durations and colours (sections). ~Small.
2. **Automation lanes under tracks + clip envelopes** (§5.2). Storage unchanged, so files are unaffected. ~Medium: the biggest change in how it looks.
3. **Track chains** (§5.1), built on groups. ~Medium. Opens the DAW roadmap (mixer, macros, sends).
4. **Clip regions:** end behaviour, speed, Consolidate (§5.3). ~Medium; speed touches the render path.
5. **Transitions** (§5.4). ~Medium: a transition is a generated mosh clip over the cut.
6. **Takes and Freeze** (§5.6, §5.7). ~Small each, on existing machinery.

## 7. Questions for the owner

0. FL's routing or Ableton's ownership: should a track *have* a chain (simple), or be *routed* to an insert that several tracks can share (FL; more flexible, one more concept)? Proposal: inserts, with every track given its own by default, so it feels like Ableton until you share one.

1. Default home for a dropped effect: clip, or track? (§5.1)
2. Automation lanes: should the separate automation *tracks* disappear from view entirely (lanes only), or stay available for automation that targets another comp or the final chain?
3. Transitions: which first: dissolve + bleed, or the full set?
4. Speed: frame-exact stutter only, or also smooth (optical-flow) retime?
5. Is a **source monitor** (3-point editing) wanted at all, or is drag-from-bin enough for how you cut?
