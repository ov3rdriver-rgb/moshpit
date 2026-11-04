// Help → Quick Guide (F1): one screen on how Moshpit fits together. Details live in the tooltips and the Info view.
import { store, useApp } from '../store';

const SECTIONS: [string, string[]][] = [
  ['Start', [
    'Drop images, video or audio anywhere (or File → Add Media). They go in the Media bin.',
    'Drag from the bin onto a track. Click a clip to edit it in the rack on the left: its sources, base mix and effect chain.',
    'Add effects with "+ Add effect…" at the bottom of the chain; the ↑↓ buttons reorder them. Recipes (top bar) load a whole look.',
    'R reseeds, S resamples the frame back into the sources, Variations auditions six takes for the clip (Shift+R cycles the ones you kept). Export from the top bar.',
  ]],
  ['Make a still move', [
    'Every slider has a ∿ button: an LFO that sweeps it (sine, saw, step, noise…) in tempo (1/16 to 8 bars), per clip or per second.',
    'Transform and Wave move the picture; Feedback, Datamosh bleed, Stutter and Slit-scan smear that motion over time.',
    'Try the recipes Moving datamosh, Kaleido tunnel or Slit-scan drift. Play is Space; a still becomes 4 s long when you play it.',
  ]],
  ['Music', [
    'Put songs or stems on audio tracks (+ Audio). Detect finds the tempo; snapping follows beats and bars.',
    'Right-click a slider → Automate: draw a curve, or follow an audio track (level, bands, onsets). The lanes under a track show what modulates it too: a follower as a band around the curve, an LFO as its own wave.',
    'Triggers (Comp tab) fire on beats, bars, onsets or markers: reseed, toggle, gate, switch recipes or takes, resample.',
    'Macros (Comp tab): right-click a slider → Map to a macro, and one knob turns every setting mapped to it; the knob automates and takes MIDI like a slider.',
    'The ❄ on a track header freezes it: a rendered video plays instead of its clips while you work on the others.',
  ]],
  ['Go deeper', [
    'Right-click a video clip → Codec mosh: a real broken-codec datamosh, or one clip’s motion spliced onto another.',
    'Nodes (tab over the monitor) wrap a clip in a graph: blend, key, delay and branch around its chain. Optional.',
    'Timeline tools: A select, T trim (ripple, roll, slip, slide), B blade, P pencil (draws grid-sized steps on a curve clip). J/K/L shuttle, F9–F12 edit from the bin. ⇅ on a header is auto-select: ripples, inserts and Ctrl+K on other tracks act on that track too. Select tracks (click headers, Shift/Ctrl) and Ctrl+G groups them behind one clip you can put effects on; double-click it to edit inside.',
  ]],
  ['Live', [
    'Comp tab → Perform: open the output on a second screen, add a camera, listen to a mic. Keys 1–6 switch recipes.',
    'Right-click a slider → Learn MIDI / OSC, then move a knob. MIDI notes and OSC can fire triggers.',
    'Scripts and AI assistants can drive the open app (control API and MCP server; see packages/cli/README.md).',
  ]],
];

export function Guide() {
  const open = useApp((s) => s.guide);
  if (!open) return null;
  const close = () => store.setState({ guide: false });
  return (
    <div className="guide-back" role="dialog" aria-label="Quick guide" onPointerDown={(e) => e.target === e.currentTarget && close()}>
      <div className="guide">
        <div className="ph">
          <h2>Quick guide</h2>
          <button type="button" className="btn mini" title="Close (Esc)" onClick={close}>Close</button>
        </div>
        <div className="guide-cols">
          {SECTIONS.map(([title, lines]) => (
            <section key={title}>
              <h3>{title}</h3>
              <ul>{lines.map((l) => <li key={l}>{l}</li>)}</ul>
            </section>
          ))}
        </div>
        <p className="hint">Point at anything for its tooltip and the Info view (bottom left). Help → Report a Bug saves what's needed to fix one.</p>
      </div>
    </div>
  );
}
