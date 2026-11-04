// The left rack: the selected clip (sources, base mix, chain) or the comp (settings, final chain).
import { TriggersPanel } from './Triggers';
import { MacrosPanel } from './Macros';
import { ControlsPanel } from './Controls';
import { PerformPanel } from './Perform';
import { showNodes } from './Nodes';
import { BASE_PARAMS, compDependsOn, FIT_KEYS, GENERATORS, KEY_MODES, NODE_BLENDS, EFFECT_HELP, EFFECT_LIST, EFFECTS, resolveParams, TRANSITION_DIRS, TRANSITION_TYPES, TRANSITIONS, transitionDirected, transitionTarget, type EffectInstance, type ParamSchema, type SeedMode } from '@moshpit/engine';
import { Fragment, useRef, useState } from 'react';
import { addBelowSource, addBrowserFiles, addCompSource, addImagesDialog, addSourceToClip, randomSeed, relink, setStatus, tryRun } from '../controller';
import { BIN_MIME, sourceName } from '../names';
import { AutoClipPanel, ModList } from './AutoPanel';
import { clipsFor } from '../automate';
import { MediaBin } from './MediaBin';
import { breakApartSelected } from './Timeline';
import { isAvailable, thumbUrl } from '../media';
import { actions, chainFor, currentClip, currentComp, currentGraph, currentNode, store, useApp, visibleTracks, type ResampleMode } from '../store';
import { ParamList } from './Params';

function Sources() {
  const clip = useApp(currentClip);
  const project = useApp((s) => s.project);
  const compId = useApp((s) => currentComp(s).id);
  const fps = useApp((s) => currentComp(s).fps);
  const mode = useApp((s) => s.resampleMode);
  const strips = useApp((s) => s.strips);
  const [over, setOver] = useState(false);
  if (!clip) return <p className="hint panel">Select a clip on the timeline to edit it, or drag media in from the bin. A selected track shows its insert below.</p>;
  const { media, comps } = project;
  const mosh = clip.kind === 'mosh';
  const sources = clip.sources;
  const samples = sources.length > 0 && sources.every((x) => 'media' in x && media.find((m) => m.id === x.media)?.origin === 'sample');
  // A comp can nest any comp that doesn't (eventually) contain it.
  const nestable = comps.filter((c) => c.id !== compId && !compDependsOn(project, c.id, compId));
  const hasBelow = sources.some((x) => 'below' in x);
  return (
    <section className="panel">
      <div className="ph">
        <h2>{mosh ? 'Mosh clip' : 'Media clip'}</h2>
        <span className="aux">{mosh ? `${sources.length} source${sources.length === 1 ? '' : 's'}` : 'one source'}</span>
      </div>
      {mosh && (
        <div className="prm wide">
          <label htmlFor="resMode">Resample</label>
          <select id="resMode" title="What Resample (S) does with the rendered frame in this clip" value={mode} onChange={(e) => store.setState({ resampleMode: e.target.value as ResampleMode })}>
            <option value="add">adds to sources</option>
            <option value="replace">replaces all sources</option>
            <option value="first">replaces source 1</option>
          </select>
        </div>
      )}
      {mosh && (
        <button
          type="button"
          className={'drop' + (over ? ' over' : '')}
          title="Add images, video or bin items as sources of this mosh clip"
          onClick={() => addImagesDialog({ to: 'clip', clip: clip.id })}
          onDragEnter={(e) => { e.preventDefault(); setOver(true); }}
          onDragOver={(e) => { e.preventDefault(); setOver(true); }}
          onDragLeave={() => setOver(false)}
          onDrop={(e) => {
            e.preventDefault();
            e.stopPropagation();
            setOver(false);
            // From the bin: add that item; from your files: import and add.
            const bin = e.dataTransfer.getData(BIN_MIME);
            if (bin) tryRun('source.add', { clip: clip.id, source: JSON.parse(bin) });
            else addBrowserFiles(e.dataTransfer.files, { to: 'clip', clip: clip.id });
          }}
        >
          Drop media here (from the bin or your files), or click to add
        </button>
      )}
      <div className="thumbs">
        {sources.map((src, i) => {
          const m = 'media' in src ? media.find((x) => x.id === src.media) : undefined;
          const nested = 'comp' in src ? comps.find((c) => c.id === src.comp) : undefined;
          const below = 'below' in src;
          const name = sourceName(project, src);
          const ok = below || nested ? true : !!m && isAvailable(m);
          return (
            <div className={'th' + (ok ? '' : ' missing') + (m?.video ? ' vid' : '') + (nested ? ' nested' : '') + (below ? ' below' : '')} key={i} title={name}>
              {!ok && m ? (
                <button type="button" className="relink" title="This file wasn't found: choose where it is now" onClick={() => relink(m)}>Relink {m.name}</button>
              ) : below ? (
                <div className="vthumb comp"><span>⇣ tracks below</span></div>
              ) : nested ? (
                <div className="vthumb comp"><span>▣ {nested.name}</span></div>
              ) : m?.video ? (
                <div className="vthumb" style={strips[m.hash] ? { backgroundImage: `url(${strips[m.hash]})` } : undefined}>
                  <span>▶ {m.video.duration.toFixed(1)}s</span>
                </div>
              ) : (
                <img src={thumbUrl(m!)} alt={name} />
              )}
              <span className="n">{i + 1}</span>
              {mosh && (
                <div className="thb">
                  <button type="button" aria-label={`Move ${name} earlier`} title="Move this source earlier (source order matters to the base mix)" disabled={i === 0} onClick={() => tryRun('source.move', { clip: clip.id, index: i, delta: -1 })}>‹</button>
                  <button type="button" aria-label={`Move ${name} later`} title="Move this source later" disabled={i === sources.length - 1} onClick={() => tryRun('source.move', { clip: clip.id, index: i, delta: 1 })}>›</button>
                  <button type="button" aria-label={`Remove ${name}`} title="Remove this source from the clip (it stays in the bin)" className="x" onClick={() => tryRun('source.remove', { clip: clip.id, index: i })}>✕</button>
                </div>
              )}
            </div>
          );
        })}
      </div>
      {sources.map((src, i) => {
        // Each video or comp source has its own in-point.
        if ('below' in src) return null;
        const m = 'media' in src ? media.find((x) => x.id === src.media) : undefined;
        const nested = 'comp' in src ? comps.find((c) => c.id === src.comp) : undefined;
        if (!m?.video && !nested) return null;
        const max = m?.video ? Math.max(0, m.video.duration - 1 / fps) : Math.max(0, nested!.frames - 1);
        return (
          <div className="prm" key={`in${i}`}>
            <label htmlFor={`in-${i}`}>{mosh ? `${i + 1} in` : 'In'}</label>
            <input
              type="range" id={`in-${i}`} className="src-in" title="In-point: where in this source the clip starts" min={0} max={max} step={m?.video ? 1 / fps : 1} value={src.in ?? 0}
              onChange={(e) => tryRun('source.set', { clip: clip.id, index: i, in: +e.target.value }, `in:${clip.id}:${i}`)}
              onPointerUp={() => actions.endGesture()}
            />
            <output>{m?.video ? `${(src.in ?? 0).toFixed(2)}s` : `${src.in ?? 0}f`}</output>
          </div>
        );
      })}
      <div className="srcactions">
        {!mosh && !sources.some((x) => 'media' in x && media.find((m) => m.id === x.media)?.generator) && (
          <button type="button" className="btn mini" title="Turn into a mosh clip: several sources and a base mix" onClick={() => tryRun('clip.convert', { clip: clip.id })}>
            Make mosh clip
          </button>
        )}
        {mosh && !hasBelow && (
          <button type="button" className="btn mini" title="Use everything on the tracks under this one as a source" onClick={() => addBelowSource(clip.id)}>
            + Tracks below
          </button>
        )}
        {mosh && sources.some((x) => !('below' in x)) && (
          <button type="button" className="btn mini" title="Split into media clips on stacked tracks" onClick={breakApartSelected}>
            Break apart
          </button>
        )}
        {!clip.graph && (
          <button
            type="button" className="btn mini" title="Add a node graph around this clip (optional): its sources, base mix and chain stay here, and you can wire extra nodes around them"
            onClick={() => { tryRun('clip.toGraph', { clip: clip.id }); if (currentClip(store.getState())?.graph) showNodes(); }}
          >
            Open as nodes
          </button>
        )}
        {mosh && nestable.length > 0 && (
          <select aria-label="Add comp as source" title="Use another comp as a source of this clip" value="" onChange={(e) => e.target.value && addCompSource(e.target.value)}>
            <option value="">+ Comp as source…</option>
            {nestable.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
          </select>
        )}
      </div>
      {samples && <div className="tag">Showing generated sample images. Your first upload replaces them.</div>}
    </section>
  );
}

/**
 * The track insert: a chain every clip on the track passes through, after its own chain and before the blend
 * (a DAW's channel effects). Shown for the selected clip's track, or for the selected track when no clip is.
 */
function TrackInsert() {
  // Selectors return the stable track object (visibleTracks makes fresh row objects each call).
  const track = useApp((s) => {
    const rows = visibleTracks(s);
    if (s.clipId) return rows.find((r) => r.track.clips.some((k) => k.id === s.clipId))?.track ?? null;
    return rows.find((r) => r.track.id === s.trackId)?.track ?? null;
  });
  const comp = useApp(currentComp);
  const tracks = comp.tracks;
  if (!track) return null;
  const sendsTo = tracks.filter((r) => r.return && r.id !== track.id);
  return (
    <div className="insert" data-track={track.id}>
      <Chain title={`Track insert: ${track.name}`} aux={track.return ? 'on what the sends bring in, before the blend' : 'every clip on the track, before the blend'} target={`track:${track.id}`} />
      {sendsTo.length > 0 && (
        <section className="panel sends">
          <div className="ph"><h2>Sends</h2><span className="aux">to the comp's return tracks</span></div>
          <div className="params">
            {sendsTo.map((r) => {
              const level = track.sends?.[r.id] ?? 0;
              return (
                <div
                  className={'prm' + (clipsFor(comp, { track: track.id, prop: 'send', to: r.id }).length ? ' automated' : '')} key={r.id}
                  title={`How much of this track's picture (after its insert) ${r.name} shows. A return above this track hears it; one below hears it too unless this track mixes from the tracks below. Right-click to automate it`}
                  onContextMenu={(e) => { e.preventDefault(); store.setState({ menu: { x: e.clientX, y: e.clientY, target: { track: track.id, prop: 'send', to: r.id } } }); }}
                >
                  <label htmlFor={`sendp-${track.id}-${r.id}`}>{r.name}</label>
                  <input
                    type="range" id={`sendp-${track.id}-${r.id}`} min={0} max={1} step={0.01} value={level}
                    onChange={(e) => tryRun('track.send', { track: track.id, to: r.id, level: +e.target.value }, `send:${track.id}:${r.id}`)}
                    onPointerUp={() => actions.endGesture()} onDoubleClick={() => tryRun('track.send', { track: track.id, to: r.id, level: 0 })}
                  />
                  <output>{Math.round(level * 100)}%</output>
                </div>
              );
            })}
          </div>
        </section>
      )}
    </div>
  );
}

/** The settings of a generator (solid, gradient, text) the clip uses, one panel per generator source. */
function Generators() {
  const clip = useApp(currentClip);
  const media = useApp((s) => s.project.media);
  if (!clip) return null;
  const gens = clip.sources.flatMap((src) => ('media' in src ? media.filter((m) => m.id === src.media && m.generator) : []));
  return (
    <>
      {gens.map((m) => {
        const def = GENERATORS[m.generator!.type];
        if (!def) return null;
        const values = resolveParams(def.params, m.generator!.params) as Record<string, unknown>;
        return (
          <section className="panel gen" key={m.id} data-gen={m.generator!.type}>
            <div className="ph"><h2>{def.label}</h2><span className="aux">{m.width}×{m.height}</span></div>
            <div className="params">
              <ParamList target={{ media: m.id }} schema={def.params} values={values} helpFor={`gen:${def.type}`} />
            </div>
          </section>
        );
      })}
    </>
  );
}

/** How the clip plays its sources: speed, direction, and what happens past a source's end. */
function ClipTime() {
  const clip = useApp(currentClip);
  if (!clip || !clip.sources.some((s) => !('below' in s))) return null;
  const set = (o: Record<string, unknown>, gesture?: string) => tryRun('clip.set', { clip: clip.id, ...o }, gesture);
  const speed = clip.speed ?? 1;
  return (
    <section className="panel cliptime">
      <div className="ph"><h2>Time</h2><span className="aux">how the sources play</span></div>
      <div className="params">
        <div className="prm" title="Playback speed of the sources: below 1 slows (frames repeat, no blending), above 1 skips. The clip's own length doesn't change. Linked sound follows, tape-style (its pitch moves with the speed)">
          <label htmlFor={`speed-${clip.id}`}>Speed</label>
          <input
            type="range" id={`speed-${clip.id}`} min={-2} max={4} step={0.05} value={Math.log2(speed)}
            onChange={(e) => set({ speed: Math.round(2 ** +e.target.value * 100) / 100 }, `speed:${clip.id}`)}
            onPointerUp={() => actions.endGesture()}
            onDoubleClick={() => set({ speed: 1 })}
          />
          <output>{speed.toFixed(2)}×</output>
        </div>
        <div className="prm wide" title="Play the sources backwards">
          <label htmlFor={`rev-${clip.id}`}>Reverse</label>
          <input type="checkbox" id={`rev-${clip.id}`} checked={!!clip.reverse} onChange={(e) => set({ reverse: e.target.checked })} />
        </div>
        <div className="prm wide" title="Past the end of a video or comp source: hold its last frame, start over, or turn around">
          <label htmlFor={`end-${clip.id}`}>At the end</label>
          <select id={`end-${clip.id}`} value={clip.end ?? 'hold'} onChange={(e) => set({ end: e.target.value })}>
            <option value="hold">hold the last frame</option>
            <option value="loop">loop</option>
            <option value="ping-pong">ping-pong</option>
          </select>
        </div>
      </div>
    </section>
  );
}

/** The clip's hand-over to the clip that follows it on the track: a transition over that clip's first frames. */
function TransitionPanel() {
  const clip = useApp(currentClip);
  const comp = useApp(currentComp);
  if (!clip) return null;
  const track = comp.tracks.find((t) => t.clips.includes(clip));
  if (!track) return null;
  const next = transitionTarget(track, clip), tr = clip.transition;
  const set = (o: Record<string, unknown>, gesture?: string) => tryRun('clip.transition', { clip: clip.id, type: tr?.type ?? 'dissolve', ...o }, gesture);
  const max = Math.max(1, Math.round(comp.fps * 4));
  return (
    <section className="panel transition">
      <div className="ph"><h2>Transition</h2><span className="aux">{next ? 'into the next clip' : 'needs a clip right after this one'}</span></div>
      <div className="params">
        <div className="prm wide" title={(tr ? TRANSITIONS[tr.type].help : 'How this clip hands over to the clip that starts where it ends: it plays on underneath while the next clip arrives (Ctrl/Cmd+T adds a dissolve)') + '. Linked sound crosses with it: the outgoing sound plays on under the band, fading out, while the next clip\'s fades in'}>
          <label htmlFor={`tr-${clip.id}`}>Kind</label>
          <select id={`tr-${clip.id}`} value={tr?.type ?? 'none'} onChange={(e) => set({ type: e.target.value })}>
            <option value="none">none (a cut)</option>
            {TRANSITION_TYPES.map((t) => <option key={t} value={t}>{TRANSITIONS[t].label}</option>)}
          </select>
        </div>
        {tr && transitionDirected(tr.type) && (
          <div className="prm wide" title="Which way the edge travels across the picture">
            <label htmlFor={`trd-${clip.id}`}>Direction</label>
            <select id={`trd-${clip.id}`} value={tr.dir ?? 'right'} onChange={(e) => set({ dir: e.target.value })}>
              {TRANSITION_DIRS.map((d) => <option key={d} value={d}>{d === 'right' ? 'left to right' : d === 'left' ? 'right to left' : d === 'down' ? 'top to bottom' : 'bottom to top'}</option>)}
            </select>
          </div>
        )}
        {tr && (
          <div className="prm" title="How many of the next clip's frames the transition takes (or drag the band's edge on the timeline)">
            <label htmlFor={`trl-${clip.id}`}>Length</label>
            <input
              type="range" id={`trl-${clip.id}`} min={1} max={max} step={1} value={Math.min(max, tr.length)}
              onChange={(e) => set({ length: +e.target.value }, `trlen:${clip.id}`)}
              onPointerUp={() => actions.endGesture()}
            />
            <output>{tr.length} f · {(tr.length / comp.fps).toFixed(2)} s</output>
          </div>
        )}
      </div>
    </section>
  );
}

/** A selected audio clip: gain, speed and direction (a linked picture clip shares the speed and direction). */
function AudioClipPanel() {
  const clip = useApp((s) => (s.audioClipId ? currentComp(s).audio.flatMap((t) => t.clips).find((k) => k.id === s.audioClipId) ?? null : null));
  const name = useApp((s) => (clip ? s.project.media.find((m) => m.id === clip.media)?.name : undefined));
  if (!clip) return null;
  const set = (o: Record<string, unknown>, gesture?: string) => tryRun('audio.setClip', { clip: clip.id, ...o }, gesture);
  const speed = clip.speed ?? 1;
  return (
    <section className="panel audioclip">
      <div className="ph"><h2>Audio clip</h2><span className="aux">{name ?? 'missing'}{clip.link ? ' · linked to its picture' : ''}</span></div>
      <div className="params">
        <div className="prm" title="The clip's own volume (linear; the track's volume is on its header)">
          <label htmlFor={`again-${clip.id}`}>Gain</label>
          <input type="range" id={`again-${clip.id}`} min={0} max={2} step={0.01} value={clip.gain} onChange={(e) => set({ gain: +e.target.value }, `again:${clip.id}`)} onPointerUp={() => actions.endGesture()} onDoubleClick={() => set({ gain: 1 })} />
          <output>{clip.gain.toFixed(2)}</output>
        </div>
        <div className="prm" title="Playback speed, tape-style: the pitch drops as it slows and rises as it speeds up. A linked picture clip follows">
          <label htmlFor={`aspeed-${clip.id}`}>Speed</label>
          <input
            type="range" id={`aspeed-${clip.id}`} min={-2} max={4} step={0.05} value={Math.log2(speed)}
            onChange={(e) => set({ speed: Math.round(2 ** +e.target.value * 100) / 100 }, `aspeed:${clip.id}`)} onPointerUp={() => actions.endGesture()} onDoubleClick={() => set({ speed: 1 })}
          />
          <output>{speed.toFixed(2)}×</output>
        </div>
        <div className="prm wide" title="Play the sound backwards (from the end of the file back to the in-point). A linked picture clip follows">
          <label htmlFor={`arev-${clip.id}`}>Reverse</label>
          <input type="checkbox" id={`arev-${clip.id}`} checked={!!clip.reverse} onChange={(e) => set({ reverse: e.target.checked })} />
        </div>
      </div>
    </section>
  );
}

/** The clip's takes: seeds kept on it (from Variations, or New), one of which its effects run on. */
function Takes() {
  const clip = useApp(currentClip);
  const compSeed = useApp((s) => currentComp(s).seed);
  if (!clip) return null;
  const takes = clip.takes ?? [], on = clip.seed;
  const take = (o: Record<string, unknown>) => tryRun('clip.take', { clip: clip.id, ...o });
  return (
    <section className="panel takes">
      <div className="ph">
        <h2>Takes</h2>
        <span className="aux">{on === undefined ? 'on the comp seed' : `seed ${on}`}</span>
        <button type="button" className="btn mini" id="take-new" title="A new random take for this clip: kept in the list and picked" onClick={() => take({ seed: randomSeed() })}>New</button>
        <button type="button" className="btn mini" id="take-audition" title="Audition six seeds for this clip side by side; click one to keep it (Variations)" onClick={() => store.setState({ variations: true })}>Audition…</button>
      </div>
      <div className="takelist" title="The clip's takes: click one to use it, Shift+R steps to the next, right-click forgets one. Takes change this clip's effects only; R still reseeds the whole comp">
        <button type="button" className={'take' + (on === undefined ? ' on' : '')} data-take="comp" title={`The comp's seed (${compSeed}), as every clip without a take of its own`} onClick={() => take({ clear: true })}>comp</button>
        {takes.map((s, i) => (
          <button
            type="button" key={s} className={'take' + (s === on ? ' on' : '')} data-take={s} title={`Take ${i + 1}: seed ${s}. Click to use it; right-click to forget it`}
            onClick={() => take({ seed: s })} onContextMenu={(e) => { e.preventDefault(); take({ forget: s }); }}
          >
            {i + 1}
          </button>
        ))}
      </div>
    </section>
  );
}

/** Where the clip's sources land in the frame: every clip has one (media clips too), apart from the mix. */
function Fit() {
  const clip = useApp(currentClip);
  const gizmo = useApp((s) => s.gizmo);
  if (!clip || !clip.sources.some((s) => !('below' in s))) return null;
  const schema = Object.fromEntries(FIT_KEYS.map((k) => [k, BASE_PARAMS[k]])) as unknown as ParamSchema;
  return (
    <section className="panel fit">
      <div className="ph">
        <h2>Fit</h2>
        <span className="aux">where the source sits</span>
        <button
          type="button" id="gizmo" className={'btn mini' + (gizmo ? ' on' : '')} aria-pressed={gizmo}
          title="Show handles in the monitor: drag the picture to move it, its corners to scale, the top handle to rotate; double-click resets"
          onClick={() => store.setState({ gizmo: !gizmo })}
        >
          {gizmo ? 'Handles on' : 'Handles'}
        </button>
      </div>
      <div className="params">
        <ParamList target={{ base: clip.id }} schema={schema} values={clip.base as Record<string, unknown>} helpFor="base" />
      </div>
    </section>
  );
}

/** How the instance's randomness changes over time (only matters for comps longer than one frame). */
function SeedModeControl({ id, mode }: { id: string; mode: SeedMode }) {
  const anim = useApp((s) => currentComp(s).frames > 1);
  if (!anim) return null;
  const n = mode.kind === 'everyN' ? mode.n : 4;
  const set = (m: SeedMode) => tryRun('effect.set', { effect: id, seedMode: m }, `seed:${id}`);
  return (
    <div className="prm wide seedmode">
      <label htmlFor={`${id}-seedmode`}>Seed</label>
      <div className="colorpick">
        <select
          id={`${id}-seedmode`}
          title="Fixed holds one random look; the others re-roll it over time: every frame, every N frames, on every beat or bar of the tempo, on every onset (hit) of an audio track, or on every pass of the clip's source when it loops or ping-pongs (Clip tab → Time; a still never repeats: nest it as a comp to loop it)"
          value={mode.kind}
          onChange={(e) => {
            const k = e.target.value;
            set(
              k === 'everyN' ? { kind: 'everyN', n }
              : k === 'everyFrame' || k === 'everyBeat' || k === 'everyBar' || k === 'everyLoop' ? { kind: k }
              : k === 'onset' ? { kind: 'onset' }
              : { kind: 'fixed' },
            );
            actions.endGesture();
          }}
        >
          <option value="fixed">fixed</option>
          <option value="everyFrame">every frame</option>
          <option value="everyN">every N frames</option>
          <option value="everyBeat">every beat</option>
          <option value="everyBar">every bar</option>
          <option value="onset">on onset (audio hits)</option>
          <option value="everyLoop">every loop of the source</option>
        </select>
        {mode.kind === 'everyN' && (
          <input
            type="number" className="txt n" aria-label="Frames per seed" title="Re-roll the randomness every this many frames" min={1} max={9999} value={n}
            onChange={(e) => set({ kind: 'everyN', n: Math.max(1, Math.floor(+e.target.value) || 1) })}
          />
        )}
      </div>
    </div>
  );
}

/** The base-mix schema without the fit keys (those get their own panel). */
const MIX_SCHEMA = Object.fromEntries(Object.entries(BASE_PARAMS).filter(([k]) => !(FIT_KEYS as readonly string[]).includes(k))) as unknown as ParamSchema;

function BaseMix() {
  const clip = useApp(currentClip);
  if (!clip || clip.kind !== 'mosh') return null;
  return (
    <section className="panel">
      <div className="ph"><h2>Base mix</h2><span className="aux">how sources combine</span></div>
      <div className="params">
        <ParamList target={{ base: clip.id }} schema={MIX_SCHEMA} values={clip.base as Record<string, unknown>} helpFor="base" />
      </div>
    </section>
  );
}

function Chain({ title, aux, target }: { title: string; aux: string; target: string }) {
  const chain: EffectInstance[] = useApp((s) => chainFor(s, target));
  // The node this chain is in a graph, if any: an extra stack, or the clip's (or final chain's) linked stack.
  const splitNode = useApp((s) => {
    if (target.startsWith('node:')) return target.slice(5);
    const g = target.startsWith('final:') ? currentComp(s).finalGraph : currentClip(s)?.graph;
    return g?.nodes.find((n) => n.kind === 'stack' && n.linked)?.id ?? null;
  });
  const open = useApp((s) => s.open);
  const notes = useApp((s) => s.notes);
  const times = useApp((s) => s.times);
  const openCard = (id: string | undefined) => id && store.setState((s) => ({ open: { ...s.open, [id]: true } }));
  // Dragging a card by its number: `over` is the slot the pointer is above (0 … chain.length).
  const [drag, setDrag] = useState<{ id: string; from: number; over: number } | null>(null);
  const stackRef = useRef<HTMLDivElement>(null);
  const slotAt = (y: number) => {
    const cards = [...(stackRef.current?.querySelectorAll<HTMLElement>('.fx') ?? [])];
    let over = 0;
    for (const c of cards) {
      const r = c.getBoundingClientRect();
      if (y > r.top + r.height / 2) over++;
    }
    return over;
  };
  const grab = (e: React.PointerEvent, id: string, from: number) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    setDrag({ id, from, over: from });
    const move = (m: PointerEvent) => setDrag({ id, from, over: slotAt(m.clientY) });
    const up = (m: PointerEvent) => {
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', up);
      el.removeEventListener('pointercancel', up);
      const over = slotAt(m.clientY), to = over > from ? over - 1 : over;
      setDrag(null);
      if (to !== from) tryRun('effect.move', { effect: id, delta: to - from });
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', up);
    el.addEventListener('pointercancel', up);
  };
  return (
    <section className="panel">
      <div className="ph"><h2>{title}</h2><span className="aux">{aux}</span></div>
      <div className={'stack' + (drag && drag.over === chain.length ? ' drop-end' : '')} ref={stackRef}>
        {chain.map((fx, i) => {
          const def = EFFECTS[fx.type];
          const ib = (t: string, label: string, fn: () => void, dis = false) => (
            <button type="button" className="ib" aria-label={label} title={label} disabled={dis} onClick={fn}>{t}</button>
          );
          // In a graph, a Stack can be split between any two effects into two stacks in series.
          const split = splitNode && i > 0 && (
            <button
              type="button" className="splitfx" key={`split-${fx.id}`}
              title="Split the stack here: the effects below go to a new Stack node wired after this one, so you can branch in between"
              onClick={() => {
                const id = tryRun<string>('node.split', { node: splitNode, at: i });
                if (id) setStatus('Split the stack: the new Stack node is selected in the Nodes view');
                if (id) store.setState({ nodeId: id, stageView: 'nodes' });
              }}
            >
              ✂ split here
            </button>
          );
          return (
            <Fragment key={fx.id}>
            {split}
            <div className={'fx' + (fx.on ? '' : ' off') + (drag?.id === fx.id ? ' dragging' : '') + (drag && drag.over === i ? ' drop-before' : '')} data-fx={fx.type} data-fxid={fx.id}>
              <header>
                <span className="idx grip" title="Drag to move this effect up or down the chain" onPointerDown={(e) => grab(e, fx.id, i)}>{String(i + 1).padStart(2, '0')}</span>
                <input type="checkbox" checked={fx.on} aria-label={'Enable ' + def.label} title="Turn this effect on or off" onChange={() => tryRun('effect.set', { effect: fx.id, on: !fx.on })} />
                <button type="button" className="name" title={`${EFFECT_HELP[fx.type] ?? def.label} Click to show or hide its settings.`} aria-expanded={!!open[fx.id]} onClick={() => actions.toggleOpen(fx.id)}>
                  {def.label}
                  <span>{fx.on ? (notes[fx.id] ?? '') : 'off'}</span>
                  {fx.on && times[fx.id] !== undefined && (
                    <em className={times[fx.id] >= 25 ? 'slow' : ''} title="How long this effect took in the last frame (over 25 ms is too slow for 30 fps on its own)">
                      {Math.round(times[fx.id])} ms
                    </em>
                  )}
                </button>
                {ib('↑', 'Move up', () => tryRun('effect.move', { effect: fx.id, delta: -1 }), i === 0)}
                {ib('↓', 'Move down', () => tryRun('effect.move', { effect: fx.id, delta: 1 }), i === chain.length - 1)}
                {ib('⧉', 'Duplicate', () => openCard(tryRun<string>('effect.duplicate', { effect: fx.id })))}
                {ib('✕', 'Remove', () => tryRun('effect.remove', { effect: fx.id }))}
              </header>
              {open[fx.id] && (
                <div className="body">
                  <SeedModeControl id={fx.id} mode={fx.seedMode} />
                  <ParamList target={{ effect: fx.id }} schema={def.params} values={fx.params} helpFor={fx.type} />
                </div>
              )}
            </div>
            </Fragment>
          );
        })}
        {!chain.length && <p className="hint">The chain is empty. Add an effect below.</p>}
      </div>
      <select aria-label="Add effect" title="Add an effect to the end of this chain" value="" onChange={(e) => e.target.value && openCard(tryRun<string>('effect.add', { target, type: e.target.value }))}>
        <option value="">+ Add effect…</option>
        {EFFECT_LIST.map((e) => <option key={e.type} value={e.type} title={EFFECT_HELP[e.type]}>{e.label}</option>)}
      </select>
    </section>
  );
}

function CompPanel() {
  const comp = useApp(currentComp);
  const isMain = useApp((s) => s.project.mainComp === currentComp(s).id);
  return (
    <section className="panel">
      <div className="ph"><h2>Comp</h2><span className="aux">{isMain ? 'main comp' : ''}</span></div>
      <div className="prm wide">
        <label htmlFor="compName">Name</label>
        <input
          id="compName" className="txt" title="The comp's name, shown in the bin and the comp switcher" value={comp.name}
          onChange={(e) => tryRun('comp.set', { comp: comp.id, name: e.target.value }, `name:${comp.id}`)}
          onBlur={() => actions.endGesture()}
        />
      </div>
      {!isMain && (
        <div className="prm wide">
          <span />
          <div className="colorpick">
            <button type="button" className="btn mini" title="Open on this comp, and export it by default" onClick={() => tryRun('comp.setMain', { comp: comp.id })}>Make main</button>
            <button
              type="button" className="btn mini" title="Delete this comp (only when no other comp uses it)"
              onClick={() => {
                tryRun('comp.remove', { comp: comp.id });
                if (!store.getState().project.comps.some((c) => c.id === comp.id)) actions.selectComp(store.getState().project.mainComp);
              }}
            >
              Delete comp
            </button>
          </div>
        </div>
      )}
    </section>
  );
}

/**
 * Node-graph extras under the usual panels (the graph is an add-on: the clip's sources, base mix and chain stay in
 * the panels above). Extra stacks get their own chain panels; the selected extra node gets its settings.
 */
function GraphExtras({ owner }: { owner: string }) {
  const graph = useApp(currentGraph);
  const node = useApp(currentNode);
  const project = useApp((s) => s.project);
  if (!graph) return null;
  const extras = graph.nodes.filter((n) => !n.linked && n.kind !== 'output' && !(n.kind === 'source' && n.source && 'composite' in n.source));
  const stacks = graph.nodes.filter((n) => n.kind === 'stack' && !n.linked);
  const linked = graph.nodes.find((n) => n.kind === 'stack' && n.linked);
  const feedsStack = (id: string) => {
    const out = graph.edges.filter((e) => e.from === id);
    return out.length === 1 && out[0].port === 0 && graph.nodes.find((n) => n.id === out[0].to)?.kind === 'stack';
  };
  const set = (o: Record<string, unknown>, gesture = false) => {
    tryRun('node.set', { node: node!.id, set: o }, gesture ? `node:${node!.id}` : null);
    if (!gesture) actions.endGesture();
  };
  const final = owner.startsWith('final:');
  const join = (id: string, label: string) =>
    feedsStack(id) && (
      <button
        type="button" className="btn mini" title="Join this stack with the Stack it feeds into one chain"
        onClick={() => { const k = tryRun<string>('node.join', { node: id }); if (k) store.setState({ nodeId: k }); }}
      >
        {label}
      </button>
    );
  return (
    <>
      <section className="panel">
        <div className="ph">
          <h2>Nodes</h2>
          <span className="aux">{extras.length ? `${extras.length} extra node${extras.length === 1 ? '' : 's'}` : 'no extra nodes yet'}</span>
        </div>
        <p className="hint">
          {final ? 'The final chain above runs inside a node graph.' : 'This clip runs inside a node graph: its sources, base mix and chain above are the linked nodes.'} Wire extra nodes around it in the Nodes view.
        </p>
        <div className="srcactions">
          <button type="button" className="btn mini" title="Show the node editor beside the monitor" onClick={showNodes}>Show nodes</button>
          {linked && join(linked.id, 'Join next stack into the chain')}
          <button
            type="button" className="btn mini" title="Remove the node graph (once it has no extra nodes left)"
            onClick={() => tryRun(final ? 'final.toStack' : 'clip.toStack', final ? { comp: owner.slice(6) } : { clip: owner })}
          >
            Remove graph
          </button>
        </div>
      </section>
      {stacks.map((n, i) => (
        <Fragment key={n.id}>
          <Chain title={`Extra stack ${i + 1}`} aux="a Stack node" target={`node:${n.id}`} />
          {join(n.id, 'Join with next stack')}
        </Fragment>
      ))}
      {node && !node.linked && node.kind !== 'stack' && node.kind !== 'output' && (
        <section className="panel nodeprops">
          <div className="ph"><h2>{node.kind} node</h2><span className="aux">selected in Nodes</span></div>
          {node.kind === 'mix' && (
            <div className="params">
              <ParamList target={{ base: node.id }} schema={BASE_PARAMS as unknown as ParamSchema} values={(node.base ?? {}) as Record<string, unknown>} helpFor="base" />
            </div>
          )}
          {node.kind === 'source' && node.source && !('composite' in node.source) && (
            <select aria-label="Node source" title="What this source node reads" value={JSON.stringify(node.source)} onChange={(e) => set({ source: JSON.parse(e.target.value) })}>
              <option value={JSON.stringify({ below: true })}>tracks below</option>
              {project.media.filter((m) => !(m.audio && !m.video)).map((m) => <option key={m.id} value={JSON.stringify({ media: m.id })}>{m.name}</option>)}
              {project.comps.map((c) => <option key={c.id} value={JSON.stringify({ comp: c.id })}>comp: {c.name}</option>)}
            </select>
          )}
          {node.kind === 'blend' && (
            <>
              <select aria-label="Blend mode" title="How input 1 lays over input 0" value={node.blend ?? 'normal'} onChange={(e) => set({ blend: e.target.value })}>
                {NODE_BLENDS.map((b) => <option key={b}>{b}</option>)}
              </select>
              <label className="prm" title="Opacity of input 1">
                <span>Opacity</span>
                <input type="range" min={0} max={1} step={0.01} value={node.opacity ?? 1} onChange={(e) => set({ opacity: +e.target.value }, true)} onPointerUp={() => actions.endGesture()} />
                <output>{(node.opacity ?? 1).toFixed(2)}</output>
              </label>
            </>
          )}
          {node.kind === 'key' && (
            <select aria-label="Key mode" title="Which part of input 1 becomes the matte for input 0" value={node.key ?? 'alpha'} onChange={(e) => set({ key: e.target.value })}>
              {KEY_MODES.map((k) => <option key={k}>{k}</option>)}
            </select>
          )}
          {node.kind === 'delay' && (
            <label className="prm" title="How many frames back input 0 is read">
              <span>Frames back</span>
              <input type="range" min={0} max={60} step={1} value={node.frames ?? 0} onChange={(e) => set({ frames: +e.target.value }, true)} onPointerUp={() => actions.endGesture()} />
              <output>{node.frames ?? 0}</output>
            </label>
          )}
        </section>
      )}
    </>
  );
}

/** A rack tab that also opens when a drag hovers over it for a moment, so bin items can be dragged onto the Clip tab. */
function DragTab({ tab, current }: { tab: 'bin' | 'clip' | 'comp'; current: string }) {
  const [over, setOver] = useState(false);
  const timer = useRef(0);
  const title = tab === 'bin' ? 'Media bin: everything imported' : tab === 'clip' ? 'The selected clip: sources, base mix and chain (drag bin items here to add them as sources)' : 'Comp settings and the final chain';
  return (
    <button
      type="button" title={title} role="tab" aria-selected={current === tab} className={(current === tab ? 'on' : '') + (over ? ' dragover' : '')}
      onClick={() => store.setState({ tab })}
      onDragEnter={(e) => {
        if (!e.dataTransfer.types.includes(BIN_MIME)) return;
        setOver(true);
        clearTimeout(timer.current);
        timer.current = window.setTimeout(() => store.setState({ tab }), 250);
      }}
      onDragOver={(e) => e.dataTransfer.types.includes(BIN_MIME) && e.preventDefault()}
      onDragLeave={() => {
        setOver(false);
        clearTimeout(timer.current);
      }}
      onDrop={() => {
        setOver(false);
        clearTimeout(timer.current);
      }}
    >
      {tab === 'bin' ? 'Media' : tab === 'clip' ? 'Clip' : 'Comp'}
    </button>
  );
}

export function Rack() {
  const tab = useApp((s) => s.tab);
  const autoClip = useApp((s) => (s.autoClipId ? currentComp(s).automation.flatMap((t) => t.clips).find((c) => c.id === s.autoClipId) : undefined));
  const clip = useApp(currentClip);
  const compId = useApp((s) => currentComp(s).id);
  const finalGraph = useApp((s) => !!currentComp(s).finalGraph);
  return (
    <div
      className="rack"
      // A bin item dragged onto the Clip tab becomes a source of the selected clip.
      onDragOver={(e) => {
        if (tab === 'clip' && clip && e.dataTransfer.types.includes(BIN_MIME)) e.preventDefault();
      }}
      onDrop={(e) => {
        const bin = e.dataTransfer.getData(BIN_MIME);
        if (!bin || tab !== 'clip' || !clip) return;
        e.preventDefault();
        e.stopPropagation();
        addSourceToClip(clip.id, JSON.parse(bin));
      }}
    >
      <div className="tabs" role="tablist">
        {(['bin', 'clip', 'comp'] as const).map((t) => (
          <DragTab key={t} tab={t} current={tab} />
        ))}
      </div>
      {tab === 'bin' && <MediaBin />}
      {tab === 'clip' && autoClip && <AutoClipPanel clip={autoClip} />}
      {tab === 'clip' && <AudioClipPanel />}
      {tab === 'clip' && (
        <>
          <Sources />
          <Generators />
          <Fit />
          <ClipTime />
          <TransitionPanel />
          <Takes />
          <BaseMix />
          {clip && <Chain title="Effect chain" aux="runs top to bottom" target={clip.id} />}
          {clip?.graph && <GraphExtras owner={clip.id} />}
          <TrackInsert />
        </>
      )}
      {tab === 'comp' && (
        <>
          <CompPanel />
          <Chain title="Final chain" aux="runs on the composite" target={`final:${compId}`} />
          {finalGraph && <GraphExtras owner={`final:${compId}`} />}
          <MacrosPanel />
          <TriggersPanel />
          <PerformPanel />
          <ControlsPanel />
          <ModList />
        </>
      )}
    </div>
  );
}
