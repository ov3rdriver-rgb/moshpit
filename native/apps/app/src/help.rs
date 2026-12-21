//! Help: the Quick guide (F1), the keyboard shortcuts, the walkthrough offered on first launch, and the third-party
//! licences (THIRD-PARTY.txt beside the executable, as native/scripts/package.ps1 writes it).

use crate::theme::T;
use eframe::egui::{self, RichText};

#[derive(Default, PartialEq, Clone, Copy)]
pub enum Open {
    #[default]
    None,
    Guide,
    Keys,
    Licences,
}

/// The Quick guide (the Electron Guide's sections, for this app's controls).
const GUIDE: &[(&str, &[&str])] = &[
    ("Start", &[
        "Drop images, video or audio anywhere (or Import… in the bin). Drag them onto a track, or double-click to put them at the playhead.",
        "Click a clip to edit it in the rack on the left: its sources, base mix and effect chain. Add effect… adds one; drag an effect's name to reorder.",
        "R reseeds, S resamples the frame back into the clip's sources, V auditions six takes. Ctrl+E exports; File > Export this frame as PNG for stills up to 8K.",
    ]),
    ("Make a still move", &[
        "Right-click any slider > Animate with an LFO: a sine, saw, step or noise sweep in tempo, per clip or per second.",
        "Transform and Wave move the picture; Feedback, Datamosh bleed, Stutter and Slit-scan smear that motion over time.",
        "Try the recipes Moving datamosh, Kaleido tunnel or Slit-scan drift. Space plays; a still becomes 4 s long when you play it.",
    ]),
    ("Music", &[
        "Put songs or stems on audio tracks. Detect finds the tempo (right-click a sound in the bin for its BPM and key); snapping follows beats and bars.",
        "Right-click a slider > Automate with a curve, or from audio. Lanes sit under the track they drive; P draws steps, Alt-drag bends a segment.",
        "Triggers (Comp tab) fire on beats, bars, onsets or markers: reseed, toggle, gate, switch recipes or takes, resample.",
        "Macros (Comp tab): right-click a slider > Map to a macro; one knob turns everything mapped to it.",
        "F on a track header freezes it: a rendered video plays instead of its clips while you work on the others.",
    ]),
    ("Go deeper", &[
        "Right-click a video clip > Codec mosh: a real broken-codec datamosh, or one clip's motion spliced onto another.",
        "Nodes (over the monitor; Both shows them side by side) wrap a clip in a graph: blend, key, delay and branch around its chain.",
        "Tools: A select, T trim (ripple, roll, slip, slide), B blade, P pencil. J/K/L shuttle; F9–F12 edit from the bin item you clicked. A on a header is auto-select. Shift/Ctrl-click headers and Ctrl+G groups tracks.",
    ]),
    ("Live", &[
        "Live > output on a second screen, a camera, the mic; Spout sends the picture to VJ software.",
        "Right-click a slider > Learn MIDI / OSC, then move a knob. MIDI notes and OSC can fire triggers.",
        "Scripts and AI assistants can drive the open app: the control API, and `cli mcp` as an MCP server.",
    ]),
];

/// The walkthrough's steps (offered on first launch): a title and what to do.
pub const TOUR: &[(&str, &str)] = &[
    ("Welcome", "This is a glitch-art tool: pictures, video and sound go in, effects mosh them, and stills or video come out. Six short steps."),
    ("The bin", "On the right. Drop files on the window, or use Import…. Use sample pictures below to start with three generated ones."),
    ("The timeline", "At the bottom. Drag bin items onto a track; drag clips to move them, their edges to trim. Space plays."),
    ("The rack", "On the left: the selected clip's sources, base mix and effects. Pick a Recipe… for a whole look, or Add effect… one at a time."),
    ("Make it move", "Right-click any slider: Animate with an LFO, Automate with a curve, map it to a macro or a MIDI knob."),
    ("Out", "Ctrl+E exports video (H.264, ProRes, WebM, GIF); File > Export this frame as PNG makes stills up to 8K. Help > Quick guide (F1) has the rest."),
];

const KEYS: &[(&str, &[(&str, &str)])] = &[
    ("Project", &[("F1", "Quick guide"), ("?", "info view"), ("Ctrl+N", "new project"), ("Ctrl+O", "open"), ("Ctrl+S / Ctrl+Shift+S", "save / save as"), ("Ctrl+Alt+S", "save a new numbered version"), ("Ctrl+E", "export"), ("Ctrl+Z / Ctrl+Shift+Z", "undo / redo")]),
    ("Monitor", &[("\\", "before: every effect off (again: the look)"), ("`", "the monitor alone (again: everything)"), ("wheel / middle-drag", "zoom / pan (double-click fits)"), ("right-click", "guides, copy the picture")]),
    ("Playback", &[("Space", "play / pause"), ("J / K / L", "backwards / stop / forwards (again: faster)"), ("Left / Right", "a frame (Shift: 10)"), ("Up / Down", "previous / next edit point"), ("Home / End", "start / end"), ("I / O", "loop in / out"), ("M", "marker at the playhead")]),
    (
        "Editing",
        &[
            ("A / T / B", "Selection / Trim / Blade tool"),
            ("Ctrl+K, Ctrl+B", "split at the playhead"),
            ("Delete (Shift: ripple)", "remove the selection"),
            ("Shift/Ctrl-click", "select more"),
            ("Y / Alt+Y", "select forward on the track / every track"),
            (", / . (Shift: 5)", "nudge the selection"),
            ("Ctrl+C / Ctrl+X / Ctrl+V", "copy / cut / paste clips (picture, sound, automation); Ctrl+V also pastes copied effects onto the selected clip"),
            ("Ctrl+A", "select every clip"),
            ("Ctrl+D", "duplicate"),
            ("Ctrl+G", "combine into a mosh clip"),
            ("Ctrl+J", "consolidate: render the clip into its only source"),
            ("D", "disable / enable"),
            ("Alt-drag", "slip (Trim tool: Alt on an edge rolls)"),
            ("Ctrl-drag", "drop a copy"),
            ("N", "cycle snapping"),
            ("Shift+Z", "fit the timeline"),
        ],
    ),
    ("Look", &[("R / Shift+R", "reseed the comp / next take of the clip"), ("V", "variations"), ("X / Shift+X", "roll the clip's effects / roll the comp's look"), ("Q", "A/B: back to the look before the last roll"), ("S", "resample this frame into the clip's sources"), ("Wheel on the monitor", "zoom (middle-drag pans, double-click fits)"), ("Right-click a setting", "automate, LFO, macro, MIDI / OSC learn")]),
];

/// One-line help for every effect and setting: packages/engine/src/help.ts, exported to help.json (re-export it
/// with `node -e "import('./packages/engine/src/help.ts')…"` as CLAUDE.md says when the TypeScript text changes).
fn table() -> &'static serde_json::Value {
    static T: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    T.get_or_init(|| serde_json::from_str(include_str!("help.json")).unwrap_or_default())
}

/// What an effect does.
pub fn effect(kind: &str) -> Option<&'static str> {
    NATIVE.iter().find(|(k, _, _)| *k == kind).map(|(_, t, _)| *t).or_else(|| table()["effects"][kind].as_str())
}

/// What a setting does ("base" for the base mix).
pub fn param(kind: &str, key: &str) -> Option<&'static str> {
    NATIVE.iter().find(|(k, _, _)| *k == kind).and_then(|(_, _, p)| p.iter().find(|(x, _)| *x == key)).map(|(_, t)| *t).or_else(|| table()["params"][kind][key].as_str())
}

/// Help for the native-only effects and the ones changed since (engine/src/effects/modes.rs, blobs.rs, glyphs.rs),
/// which help.json (exported from TypeScript) doesn't have or describes as they were. It comes first.
const NATIVE: &[(&str, &str, &[(&str, &str)])] = &[
    ("droste", "The picture inside itself, for ever: each level is the whole frame, smaller. Animate Zoom with a saw LFO for an endless zoom.", &[
        ("scale", "How big each level is against the one around it"),
        ("zoom", "Travels inwards; 1 is one level in and looks the same as 0, so it loops"),
        ("spin", "Turns each level against the one around it"),
        ("cx", "Where the levels shrink towards, across"),
        ("cy", "Where the levels shrink towards, down"),
    ]),
    ("shatter", "Broken glass: the picture cut into pieces, each pushed and turned a random way, with cracks between them. R reseeds the break.", &[
        ("pieces", "How many pieces"),
        ("amount", "How far the pieces are pushed"),
        ("spin", "How far the pieces turn"),
        ("crack", "Width of the cracks between pieces (0: none)"),
        ("line", "Colour of the cracks"),
    ]),
    ("halftone", "Print dots: the picture as a screen of ink dots, lines or squares on paper, or as cyan, magenta and yellow screens.", &[
        ("mode", "Ink: one colour of dots; Colour: cyan, magenta and yellow screens at their own angles"),
        ("cell", "Distance between dots"),
        ("angle", "Angle of the screen"),
        ("shape", "Dots, lines or squares"),
        ("ink", "The dots' colour"),
        ("paper", "What shows between the dots"),
        ("amount", "Mixes back to the picture"),
    ]),
    ("threshold", "Two colours, split at a brightness: a stencil. Channels splits red, green and blue on their own.", &[
        ("mode", "Brightness: two colours; Channels: each of red, green and blue on or off"),
        ("level", "Where the split is"),
        ("soft", "Blends the edge between the two"),
        ("dark", "The colour below the level"),
        ("light", "The colour above it"),
        ("amount", "Mixes back to the picture"),
    ]),
    ("vhs", "Tape: rows that wobble, colour smeared to the right, a rolling tracking band, snow, scanlines and a washed-out picture.", &[
        ("jitter", "How far each row wobbles sideways"),
        ("bleed", "How far colour smears to the right of the picture"),
        ("band", "The rolling tracking band: tearing and snow"),
        ("speed", "How fast the band rolls down"),
        ("noise", "Snow over the picture"),
        ("lines", "Dark scanlines"),
        ("fade", "Washes the colour out and lifts the blacks"),
        ("amount", "Mixes back to the picture"),
    ]),
    ("coral", "Reaction-diffusion grown out of the picture: seeds in its bright parts grow into coral, spots, a maze or worms. Automate Growth to watch it grow.", &[
        ("pattern", "What grows: coral, spots, a maze or worms"),
        ("growth", "How long it grows"),
        ("grain", "How fine the pattern is"),
        ("mode", "Ink: drawn over the picture; Mask: the picture shows only through it; Warp: it bends the picture"),
        ("ink", "The pattern's colour"),
        ("amount", "Mixes back to the picture"),
    ]),
    ("tiles", "The picture repeated in a grid, every other tile mirrored, rows offset like bricks, tiles scrambled.", &[
        ("count", "Tiles across and down"),
        ("mirror", "Flips every other tile so they meet edge to edge"),
        ("shift", "Offsets each row like bricks"),
        ("scramble", "Each tile shows a random part of the picture"),
        ("gap", "Space between tiles"),
        ("gapColor", "Colour of the gaps"),
    ]),
    ("twist", "A whirlpool: the picture turned round a centre, most in the middle.", &[
        ("angle", "How far the middle turns"),
        ("radius", "How far out the twist reaches"),
        ("pinch", "Pulls the middle in (or pushes it out, below 0)"),
        ("cx", "The centre, across"),
        ("cy", "The centre, down"),
    ]),
    ("flyeye", "An insect's eye: hexagonal facets, each a lens over the picture or a tiny copy of all of it.", &[
        ("mode", "Local: each facet magnifies what's under it; Whole: each facet shows the whole picture"),
        ("size", "Facet size"),
        ("zoom", "How much each facet magnifies"),
        ("border", "Dark rims between facets"),
        ("shade", "Darkens each facet towards its edge"),
    ]),
    ("glitchmap", "Corruption steered by a map: where the map is bright past the level, blocks are pushed, rows tear, colour splits and crushes, and pixels smear. Use another source of the clip (a gradient, a matte, type) to put the damage exactly where you want.", &[
        ("map", "The map: this picture, or another source of the clip"),
        ("key", "What of the map counts: brightness, a channel or saturation"),
        ("invert", "Damage where the map is dark instead"),
        ("level", "How bright the map must be before damage starts"),
        ("mode", "Damage in blocks, or pixel by pixel"),
        ("block", "Block size"),
        ("shift", "How far damaged blocks are pushed sideways"),
        ("vshift", "How far they're pushed up or down"),
        ("tear", "Bands of rows torn sideways"),
        ("split", "Red and blue pulled apart"),
        ("quantize", "Colours crushed to a few levels"),
        ("smear", "Some blocks repeat their edge across themselves"),
        ("amount", "Mixes back to the picture"),
    ]),
    ("mask", "Cuts the picture to a mask: what is outside goes transparent. On a clip it masks the clip, on a track's insert the whole track, on the final chain the comp. Its Mask section says where: a shape, the picture's brightness or colour, a person, another source", &[]),
    ("crt", "A tube television: phosphor mask, scanlines, a curved screen, bloom, vignette, colour guns out of line, and when you want it, rolling, interference, dropouts and flicker. Automate Dropouts or Roll from audio for hits.", &[
        ("mask", "The phosphor pattern: aperture grille (stripes), shadow mask (dots), slot mask (cells), or none"),
        ("maskSize", "How big the phosphors are"),
        ("maskStrength", "How strongly the mask shows"),
        ("maskAmt", "How strongly the mask shows"),
        ("scan", "How dark the gaps between scanlines are"),
        ("lineSize", "Scanline spacing"),
        ("curve", "How curved the screen is (the corners go dark)"),
        ("bloom", "Bright parts glow"),
        ("vignette", "Darker towards the edges"),
        ("chroma", "Red and blue guns out of line"),
        ("roll", "The picture rolls up, with a dark bar where it wraps"),
        ("interference", "Waves and jitter across the rows"),
        ("dropouts", "Rows of snow where the signal drops"),
        ("dropout", "Rows of snow where the signal drops"),
        ("flicker", "The brightness flickers"),
        ("amount", "Mixes back to the picture"),
    ]),    ("pixelsort", "Strips of pixels along an angle, wherever a value falls inside two thresholds, reordered: the classic sorting glitch. Simple shows threshold, affect and angle; Advanced the rest.", &[
        ("mode", "Simple: just the threshold band, what it affects and the angle. Advanced: everything"),
        ("lo", "Strips start where the trigger value rises above this"),
        ("hi", "and stop where it rises above this"),
        ("affect", "Sort what's inside the thresholds, or everything outside them"),
        ("angle", "The direction pixels are sorted in: 0° across, 90° down"),
        ("trigger", "The value compared with the thresholds: luminosity, a channel, the darkest or brightest channel, saturation or hue"),
        ("sortBy", "The value pixels are ordered by inside each strip (XOR for a harsher order)"),
        ("trigFrom", "Take the trigger from another source of the clip (a gradient or a matte you control)"),
        ("sortFrom", "Take the order from another source of the clip"),
        ("fill", "Also sort strips that run off the edge of the frame"),
        ("where", "Sort everywhere, only inside the cut-out, or only outside it"),
        ("stretch", "Strips smear further than where they came from"),
        ("factor", "How much longer stretched strips get"),
        ("priority", "Where a stretched strip runs over another: the sorted pixels win, or the picture does"),
        ("pop", "Boosts saturation, brightness and contrast inside the strips"),
        ("popWhere", "Pop everywhere in a strip, or ramping along it"),
        ("blur", "Smooths pixels along each strip, for a liquid look"),
        ("blockW", "Caps a strip's length (0: no cap)"),
        ("blockH", "Lines in groups this tall share their strips: a grid of tiles"),
        ("invert", "Reverses the order"),
        ("mirror", "Sorts up to the middle of each strip and back down"),
        ("res", "Sorts at a lower resolution for chunky, pixel-art strips"),
        ("resBg", "Pixelates the unsorted parts too"),
        ("cycle", "Rotates the pixels along each strip (animate it for a flowing sort)"),
        ("growth", "Grows or shrinks the strips (animate from 0 to 1 to grow the sort out of the picture)"),
        ("offset", "Shifts where every strip starts"),
        ("offsetRand", "Shifts each strip's start by a random amount"),
        ("seed", "A different random offset per strip"),
        ("featherStart", "Fades each strip's start back into the picture"),
        ("featherEnd", "Fades each strip's end back into the picture"),
        ("noise", "Noise in the trigger, so strips break at irregular places"),
        ("noiseScale", "The size of the noise"),
        ("noiseDetail", "Layers of finer noise"),
        ("output", "The sorted pixels, a gradient per strip, its first or last pixel stretched, a matte of the strips, or a map (position, key, strip)"),
        ("keepAlpha", "Keeps the picture's transparency where pixels moved"),
    ]),    ("ascii", "The picture as a grid of glyphs: characters or drawn shapes, each cell's glyph picked by its brightness, with a glitch and motion built in.", &[
        ("chars", "The glyphs: character sets (classic, soft, heavy, hex, letters, digits, binary, symbols, kana, braille, data, your own) or drawn ones (blocks, pixel graphics, quadrants, bars, waveform, pinstripe, dither, shapes, lines and circles, halftone, tech grid, strokes along the picture's edges, ripple)"),
        ("custom", "Your own glyphs, emptiest first (Style: custom)"),
        ("mixWith", "A second style some cells use instead"),
        ("mix", "How many cells use the second style"),
        ("cell", "Cell size"),
        ("sizeMap", "Cells grow two or four times where the picture is bright, or where it's flat"),
        ("sizeAmt", "How readily cells grow"),
        ("gamma", "Bends which glyph each brightness gets (below 1: fuller glyphs)"),
        ("density", "Pushes every cell towards fuller (or emptier) glyphs"),
        ("invert", "Bright parts get the emptiest glyphs"),
        ("hide", "Cells darker than this are left empty"),
        ("colour", "Glyph colour: from the picture, one ink, four steps by brightness, or a gradient through the four"),
        ("ink", "The one ink colour"),
        ("c1", "The darkest step"),
        ("c2", "The second step"),
        ("c3", "The third step"),
        ("c4", "The brightest step"),
        ("bg", "What's behind the glyphs"),
        ("bgColor", "The background colour"),
        ("blend", "How glyphs go over the background"),
        ("amount", "Mixes back to the picture"),
        ("glitch", "Rows of glyphs pushed sideways, glyphs swapped and colour split, changing every frame (automate it from audio to hit on the beat)"),
        ("glitchBy", "Where the glitch lands: anywhere, in bright parts, along edges, or inside the cut-out"),
        ("offset", "Strips of cells slide sideways, changing every frame"),
        ("echo", "Fading glyphs from earlier frames behind the current ones"),
        ("step", "Holds each picture for this many frames: stepped, stop-motion movement"),
        ("flicker", "The whole picture dips and single glyphs drop out"),
        ("lines", "Rows of glyphs swap with their neighbours, and scanlines darken"),
    ]),    ("blobs", "Tracks regions (bright, dark, a colour, every colour, skin, motion or a cut-out), faces, people, objects, bodies or what stands out, and dresses them as interface graphics: boxes with treatments inside, markers, connections, skeletons, readouts and a grid. Draws on the picture, on black or on nothing, or makes the boxes the cut-out.", &[
        ("from", "What a blob is: bright or dark areas, one colour, every colour in groups, skin, a cut-out, what moved since the last frame, faces, people (the segmenter), objects (80 kinds: people, cars, cups, dogs…), bodies with their skeletons (pose), or what stands out (saliency)"),
        ("minScore", "Objects and bodies the model is less sure of than this are left out"),
        ("classes", "Only these kinds of object, by name, with commas (person, car, dog); empty: all"),
        ("skeleton", "Draws each body's skeleton (routed as the connections are) with a marker at each joint"),
        ("heat", "Shows the saliency map as a heatmap under the graphics"),
        ("target", "The colour to track"),
        ("tol", "How far from the key colour's hue still counts"),
        ("groups", "How many hue groups every colour is split into"),
        ("sat", "How colourful a pixel must be to count as a colour"),
        ("thr", "Brightness threshold (motion: how much change counts; saliency: how much a place must stand out)"),
        ("minSize", "Blobs smaller than this are ignored"),
        ("count", "The most blobs shown (the biggest, or the most confident, first)"),
        ("trail", "Frames each blob's path is drawn back through"),
        ("gate", "How far a blob may move between frames and keep its ID"),
        ("smooth", "Eases each blob towards where it has been"),
        ("shape", "Each blob's frame: rectangle, square, ellipse, circle or corner brackets"),
        ("pad", "Grows (or shrinks) each box"),
        ("radius", "Rounds the corners of rectangles and squares"),
        ("fill", "What happens inside each box: hatching, invert, a patch from elsewhere, X-ray, duotone, glitch or a solid tint"),
        ("fillAmt", "How strongly the fill shows"),
        ("fillOwn", "Hatching and solid fills in their own colour instead of the line colour"),
        ("fillColor", "The fill's colour"),
        ("marker", "The mark at each blob's centre"),
        ("markerSize", "Marker size"),
        ("markerRot", "Turns the marker"),
        ("stretch", "Plus and cross arms reach the box's edges"),
        ("sides", "The polygon's sides"),
        ("markerFill", "Fills the polygon"),
        ("links", "How blobs connect: in a chain left to right, each to its nearest, all to the topmost (star), every pair (full), or the shortest tree"),
        ("route", "How a connection runs: straight, a spline, a smooth bend, a stepped bend, or circuit traces"),
        ("bend", "How far a spline bows, or how round a smooth bend is"),
        ("balance", "Which way a bend leans (bends: below half across first, above half down first)"),
        ("corner", "Where along the way a bend or trace turns"),
        ("maxLink", "Connections longer than this aren't drawn (0: any length)"),
        ("grid", "A grid: rulers on the frame's edges with each blob projected onto them, or axes through the centre"),
        ("units", "Readouts and the grid in pixels or percent of the frame"),
        ("gridStep", "Distance between grid ticks"),
        ("label", "Each blob's readout: ID, name (the object's kind), confidence, coordinates, size, area, colour, share of the frame, or a matrix of position and size"),
        ("font", "The readout's font (any installed font)"),
        ("fontSize", "Readout size"),
        ("tag", "Readouts on a solid chip"),
        ("color", "Line and text colour"),
        ("palette", "Colours: one colour, each blob's own, or a palette (objects of a kind share a colour)"),
        ("width", "Line width"),
        ("opacity", "How strongly the overlay shows"),
        ("output", "Draw on the picture, on black, or on nothing (transparent); matte keeps only what's inside the boxes, as a cut-out the effects after it can use"),
    ]),    ("wrap3d", "The picture wrapped onto a sphere, a cylinder or a tunnel. Animate Spin or Travel with a saw LFO to turn it or fly through it.", &[
        ("shape", "Sphere, cylinder or tunnel"),
        ("spin", "Turns the shape (360 is a whole turn, so it loops)"),
        ("tilt", "Tips the sphere towards you or away"),
        ("travel", "Scrolls the cylinder, or flies down the tunnel (loops)"),
        ("size", "How big the shape is (the tunnel: how deep the picture repeats)"),
        ("repeat", "How many times the picture goes round"),
        ("light", "Shading from a light up and to the left"),
        ("behind", "What shows around the shape: black, the picture, or nothing"),
    ]),
];

/// The walkthrough window (offered on first launch, and from Help). Returns true once it's finished or skipped.
pub fn tour(ctx: &egui::Context, step: &mut Option<usize>, actions: &mut Vec<crate::Action>) -> bool {
    let Some(i) = *step else { return false };
    let (title, text) = TOUR[i.min(TOUR.len() - 1)];
    let mut done = false;
    egui::Window::new(format!("Walkthrough · {} of {}", i + 1, TOUR.len())).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        ui.label(RichText::new(title).strong());
        ui.label(text);
        if i == 1 && ui.button("Use sample pictures").on_hover_text("Three generated pictures (a gradient, a solid colour and a title) in the bin and on the timeline").clicked() {
            for g in ["gradient", "solid", "text"] {
                actions.push(crate::Action::Generator(g.into()));
            }
        }
        ui.horizontal(|ui| {
            if i > 0 && ui.button("Back").clicked() {
                *step = Some(i - 1);
            }
            if i + 1 < TOUR.len() {
                if ui.button("Next").clicked() {
                    *step = Some(i + 1);
                }
                if ui.button("Skip").clicked() {
                    done = true;
                }
            } else if ui.button("Done").clicked() {
                done = true;
            }
        });
    });
    if done {
        *step = None;
    }
    done
}

pub fn show(ctx: &egui::Context, open: &mut Open) {
    let mut keep = true;
    match *open {
        Open::None => return,
        Open::Guide => {
            egui::Window::new("Quick guide").open(&mut keep).collapsible(false).default_width(560.0).show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(560.0).show(ui, |ui| {
                    for (title, lines) in GUIDE {
                        ui.label(RichText::new(*title).strong());
                        for l in *lines {
                            ui.label(format!("· {l}"));
                        }
                        ui.add_space(6.0);
                    }
                    ui.label(RichText::new("Point at anything for its tooltip; Help > Info view (?) shows them at once. Help > Keyboard shortcuts lists the keys, and Report a bug saves what's needed to fix one.").small().color(T.dim));
                });
            });
        }
        Open::Keys => {
            egui::Window::new("Keyboard shortcuts").open(&mut keep).collapsible(false).default_width(460.0).show(ctx, |ui| {
                ui.label(RichText::new("These are the keys as they come. Help > Change shortcuts gives any of them another key.").small().color(T.dim));
                egui::ScrollArea::vertical().max_height(520.0).show(ui, |ui| {
                    for (group, keys) in KEYS {
                        ui.label(RichText::new(*group).strong());
                        egui::Grid::new(group).num_columns(2).spacing([16.0, 2.0]).show(ui, |ui| {
                            for (k, what) in *keys {
                                ui.monospace(*k);
                                ui.label(RichText::new(*what).color(T.dim));
                                ui.end_row();
                            }
                        });
                        ui.add_space(6.0);
                    }
                });
            });
        }
        Open::Licences => {
            let text = std::env::current_exe().ok().and_then(|e| std::fs::read_to_string(e.with_file_name("THIRD-PARTY.txt")).ok());
            egui::Window::new("Third-party licences").open(&mut keep).collapsible(false).default_width(520.0).show(ctx, |ui| match &text {
                Some(t) => {
                    egui::ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
                        ui.monospace(t);
                    });
                }
                None => {
                    ui.label("This build runs from the source tree: the packaged app lists every crate and its licence in THIRD-PARTY.txt beside the executable (native/scripts/package.ps1 writes it).");
                }
            });
        }
    }
    if !keep {
        *open = Open::None;
    }
}

#[cfg(test)]
mod tests {
    /// Every effect and every one of its settings has help (the native image modes from NATIVE).
    #[test]
    fn every_effect_has_help() {
        for e in engine::effects::effects() {
            assert!(super::effect(e.kind).is_some(), "{} has no help", e.kind);
            if engine::effects::native_only(e.kind) {
                for d in &e.params {
                    assert!(super::param(e.kind, d.key).is_some(), "{}.{} has no help", e.kind, d.key);
                }
            }
        }
    }
}
