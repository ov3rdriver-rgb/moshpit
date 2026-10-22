// The left rack: the selected clip (sources, base mix, chain) or the comp (settings, final chain).
import { TriggersPanel } from './Triggers';
import { showNodes } from './Nodes';
import { BASE_PARAMS, compDependsOn, KEY_MODES, NODE_BLENDS, EFFECT_HELP, EFFECT_LIST, EFFECTS, type EffectInstance, type ParamSchema, type SeedMode } from '@moshpit/engine';
import { Fragment, useState } from 'react';
import { addBelowSource, addBrowserFiles, addCompSource, addImagesDialog, relink, setStatus, tryRun } from '../controller';
import { BIN_MIME, sourceName } from '../names';
import { AutoClipPanel, ModList } from './AutoPanel';
import { MediaBin } from './MediaBin';
import { breakApartSelected } from './Timeline';
import { isAvailable, mediaUrl } from '../media';
import { actions, currentChain, currentClip, currentComp, currentNode, store, useApp, type ResampleMode } from '../store';
import { ParamList } from './Params';

function Sources() {
  const clip = useApp(currentClip);
  const project = useApp((s) => s.project);
  const compId = useApp((s) => currentComp(s).id);
  const fps = useApp((s) => currentComp(s).fps);
  const mode = useApp((s) => s.resampleMode);
  const strips = useApp((s) => s.strips);
  const [over, setOver] = useState(false);
  if (!clip) return <p className="hint panel">Select a clip on the timeline to edit it, or drag media in from the bin.</p>;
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
                <img src={mediaUrl(m!.hash)} alt={name} />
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
        {!mosh && (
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
        <button type="button" className="btn mini" title="Open this clip as a node graph (it looks the same until you rewire it)" onClick={() => { if (tryRun('clip.toGraph', { clip: clip.id }) !== undefined || currentClip(store.getState())?.graph) showNodes(); }}>
          Open as nodes
        </button>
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
          title="Fixed holds one random look; the others re-roll it over time: every frame, every N frames, on every beat or bar of the tempo, or on every onset (hit) of an audio track"
          value={mode.kind}
          onChange={(e) => {
            const k = e.target.value;
            set(
              k === 'everyN' ? { kind: 'everyN', n }
              : k === 'everyFrame' || k === 'everyBeat' || k === 'everyBar' ? { kind: k }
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

function BaseMix() {
  const clip = useApp(currentClip);
  if (!clip || clip.kind !== 'mosh') return null;
  return (
    <section className="panel">
      <div className="ph"><h2>Base mix</h2><span className="aux">how sources combine</span></div>
      <div className="params">
        <ParamList target={{ base: clip.id }} schema={BASE_PARAMS as unknown as ParamSchema} values={clip.base as Record<string, unknown>} helpFor="base" />
      </div>
    </section>
  );
}

function Chain({ title, aux, target }: { title: string; aux: string; target: string }) {
  const chain: EffectInstance[] = useApp(currentChain);
  const open = useApp((s) => s.open);
  const notes = useApp((s) => s.notes);
  const openCard = (id: string | undefined) => id && store.setState((s) => ({ open: { ...s.open, [id]: true } }));
  return (
    <section className="panel">
      <div className="ph"><h2>{title}</h2><span className="aux">{aux}</span></div>
      <div className="stack">
        {chain.map((fx, i) => {
          const def = EFFECTS[fx.type];
          const ib = (t: string, label: string, fn: () => void, dis = false) => (
            <button type="button" className="ib" aria-label={label} title={label} disabled={dis} onClick={fn}>{t}</button>
          );
          // In a graph, a Stack can be split between any two effects into two stacks in series.
          const split = target.startsWith('node:') && i > 0 && (
            <button
              type="button" className="splitfx" key={`split-${fx.id}`}
              title="Split the stack here: the effects below go to a new Stack node wired after this one, so you can branch in between"
              onClick={() => {
                const id = tryRun<string>('node.split', { node: target.slice(5), at: i });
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
            <div className={'fx' + (fx.on ? '' : ' off')} data-fx={fx.type}>
              <header>
                <span className="idx">{String(i + 1).padStart(2, '0')}</span>
                <input type="checkbox" checked={fx.on} aria-label={'Enable ' + def.label} title="Turn this effect on or off" onChange={() => tryRun('effect.set', { effect: fx.id, on: !fx.on })} />
                <button type="button" className="name" title={`${EFFECT_HELP[fx.type] ?? def.label} Click to show or hide its settings.`} aria-expanded={!!open[fx.id]} onClick={() => actions.toggleOpen(fx.id)}>
                  {def.label}
                  <span>{fx.on ? (notes[fx.id] ?? '') : 'off'}</span>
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

/** A graph's selected node: a stack's chain, a mix's base mix, or a source, blend, key or delay's settings. */
function NodePanel({ owner }: { owner: string }) {
  const node = useApp(currentNode);
  const project = useApp((s) => s.project);
  const set = (o: Record<string, unknown>, gesture = false) => {
    tryRun('node.set', { node: node!.id, set: o }, gesture ? `node:${node!.id}` : null);
    if (!gesture) actions.endGesture();
  };
  const head = (
    <section className="panel">
      <div className="ph">
        <h2>Node graph</h2>
        <span className="aux">{owner.startsWith('final:') ? 'final chain' : 'this clip'}</span>
      </div>
      <p className="hint">{node ? `Selected: ${node.kind} node.` : 'Select a node in the Nodes view to edit it.'}</p>
      <button type="button" className="btn mini" title="Show the node editor beside the monitor" onClick={showNodes}>Show nodes</button>
    </section>
  );
  if (!node) return head;
  if (node.kind === 'stack')
    return (
      <>
        {head}
        <Chain title="Stack" aux="runs top to bottom" target={`node:${node.id}`} />
        <button
          type="button" className="btn mini" title="Join this stack with the Stack it feeds into one chain (when it only feeds that one)"
          onClick={() => { const id = tryRun<string>('node.join', { node: node.id }); if (id) store.setState({ nodeId: id }); }}
        >
          Join with next stack
        </button>
      </>
    );
  if (node.kind === 'mix')
    return (
      <>
        {head}
        <section className="panel">
          <div className="ph"><h2>Base mix</h2><span className="aux">how its inputs combine</span></div>
          <div className="params">
            <ParamList target={{ base: node.id }} schema={BASE_PARAMS as unknown as ParamSchema} values={(node.base ?? {}) as Record<string, unknown>} helpFor="base" />
          </div>
        </section>
      </>
    );
  return (
    <>
      {head}
      <section className="panel nodeprops">
        <div className="ph"><h2>{node.kind}</h2></div>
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
        {node.kind === 'output' && <p className="hint">Whatever is wired into the output is what this {owner.startsWith('final:') ? 'comp shows' : 'clip shows'}.</p>}
      </section>
    </>
  );
}

export function Rack() {
  const tab = useApp((s) => s.tab);
  const autoClip = useApp((s) => (s.autoClipId ? currentComp(s).automation.flatMap((t) => t.clips).find((c) => c.id === s.autoClipId) : undefined));
  const clip = useApp(currentClip);
  const compId = useApp((s) => currentComp(s).id);
  const finalGraph = useApp((s) => !!currentComp(s).finalGraph);
  return (
    <div className="rack">
      <div className="tabs" role="tablist">
        {(['bin', 'clip', 'comp'] as const).map((t) => (
          <button key={t} type="button" title={t === 'bin' ? 'Media bin: everything imported' : t === 'clip' ? 'The selected clip: sources, base mix and chain' : 'Comp settings and the final chain'} role="tab" aria-selected={tab === t} className={tab === t ? 'on' : ''} onClick={() => store.setState({ tab: t })}>
            {t === 'bin' ? 'Media' : t === 'clip' ? 'Clip' : 'Comp'}
          </button>
        ))}
      </div>
      {tab === 'bin' && <MediaBin />}
      {tab === 'clip' && autoClip && <AutoClipPanel clip={autoClip} />}
      {tab === 'clip' && clip?.graph && <NodePanel owner={clip.id} />}
      {tab === 'clip' && !clip?.graph && (
        <>
          <Sources />
          <BaseMix />
          {clip && <Chain title="Effect chain" aux="runs top to bottom" target={clip.id} />}
        </>
      )}
      {tab === 'comp' && (
        <>
          <CompPanel />
          {finalGraph ? (
            <NodePanel owner={`final:${compId}`} />
          ) : (
            <Chain title="Final chain" aux="runs on the composite" target={`final:${compId}`} />
          )}
          <TriggersPanel />
          <ModList />
        </>
      )}
    </div>
  );
}
