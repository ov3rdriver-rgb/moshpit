// The left rack: the selected clip (sources, base mix, chain) or the comp (settings, final chain).
import { BASE_PARAMS, compDependsOn, EFFECT_LIST, EFFECTS, type EffectInstance, type ParamSchema, type SeedMode } from '@moshpit/engine';
import { useState } from 'react';
import { addBrowserFiles, addCompSource, addImagesDialog, relink, tryRun } from '../controller';
import { isAvailable, mediaUrl } from '../media';
import { actions, currentChain, currentClip, currentComp, store, useApp, type ResampleMode } from '../store';
import { ParamList } from './Params';

function Sources() {
  const clip = useApp(currentClip);
  const project = useApp((s) => s.project);
  const compId = useApp((s) => currentComp(s).id);
  const fps = useApp((s) => currentComp(s).fps);
  const mode = useApp((s) => s.resampleMode);
  const strips = useApp((s) => s.strips);
  const [over, setOver] = useState(false);
  const { media, comps } = project;
  const sources = clip?.sources ?? [];
  const samples = sources.length > 0 && sources.every((x) => 'media' in x && media.find((m) => m.id === x.media)?.origin === 'sample');
  // A comp can nest any comp that doesn't (eventually) contain it.
  const nestable = comps.filter((c) => c.id !== compId && !compDependsOn(project, c.id, compId));
  return (
    <section className="panel">
      <div className="ph">
        <h2>Sources</h2>
        <span className="aux">{clip ? `${sources.length} source${sources.length === 1 ? '' : 's'}` : 'no clip selected'}</span>
      </div>
      <div className="prm wide">
        <label htmlFor="resMode">Resample</label>
        <select id="resMode" value={mode} onChange={(e) => store.setState({ resampleMode: e.target.value as ResampleMode })}>
          <option value="add">adds to sources</option>
          <option value="replace">replaces all sources</option>
          <option value="first">replaces source 1</option>
        </select>
      </div>
      <button
        type="button"
        className={'drop' + (over ? ' over' : '')}
        onClick={addImagesDialog}
        onDragEnter={(e) => { e.preventDefault(); setOver(true); }}
        onDragOver={(e) => { e.preventDefault(); setOver(true); }}
        onDragLeave={() => setOver(false)}
        onDrop={(e) => {
          e.preventDefault();
          e.stopPropagation();
          setOver(false);
          addBrowserFiles(e.dataTransfer.files);
        }}
      >
        {clip ? 'Drop images or video here, or click to add' : 'Drop media to make a clip at the playhead'}
      </button>
      {clip && (
        <div className="thumbs">
          {sources.map((src, i) => {
            const m = 'media' in src ? media.find((x) => x.id === src.media) : undefined;
            const nested = 'comp' in src ? comps.find((c) => c.id === src.comp) : undefined;
            const name = m?.name ?? (nested ? `comp: ${nested.name}` : 'missing');
            const ok = nested ? true : !!m && isAvailable(m);
            return (
              <div className={'th' + (ok ? '' : ' missing') + (m?.video ? ' vid' : '') + (nested ? ' nested' : '')} key={i} title={name}>
                {!ok && m ? (
                  <button type="button" className="relink" onClick={() => relink(m)}>Relink {m.name}</button>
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
                <div className="thb">
                  <button type="button" aria-label={`Move ${name} earlier`} disabled={i === 0} onClick={() => tryRun('source.move', { clip: clip.id, index: i, delta: -1 })}>‹</button>
                  <button type="button" aria-label={`Move ${name} later`} disabled={i === sources.length - 1} onClick={() => tryRun('source.move', { clip: clip.id, index: i, delta: 1 })}>›</button>
                  <button type="button" aria-label={`Remove ${name}`} className="x" onClick={() => tryRun('source.remove', { clip: clip.id, index: i })}>✕</button>
                </div>
              </div>
            );
          })}
        </div>
      )}
      {clip &&
        sources.map((src, i) => {
          // Each video or comp source has its own in-point.
          const m = 'media' in src ? media.find((x) => x.id === src.media) : undefined;
          const nested = 'comp' in src ? comps.find((c) => c.id === src.comp) : undefined;
          if (!m?.video && !nested) return null;
          const max = m?.video ? Math.max(0, m.video.duration - 1 / fps) : Math.max(0, nested!.frames - 1);
          return (
            <div className="prm" key={`in${i}`}>
              <label htmlFor={`in-${i}`}>{`${i + 1} in`}</label>
              <input
                type="range" id={`in-${i}`} className="src-in" min={0} max={max} step={m?.video ? 1 / fps : 1} value={src.in ?? 0}
                onChange={(e) => tryRun('source.set', { clip: clip.id, index: i, in: +e.target.value }, `in:${clip.id}:${i}`)}
                onPointerUp={() => actions.endGesture()}
              />
              <output>{m?.video ? `${(src.in ?? 0).toFixed(2)}s` : `${src.in ?? 0}f`}</output>
            </div>
          );
        })}
      {clip && nestable.length > 0 && (
        <select aria-label="Add comp as source" value="" onChange={(e) => e.target.value && addCompSource(e.target.value)}>
          <option value="">+ Add comp as source…</option>
          {nestable.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
        </select>
      )}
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
          value={mode.kind}
          onChange={(e) => {
            const k = e.target.value;
            set(k === 'everyN' ? { kind: 'everyN', n } : k === 'everyFrame' ? { kind: 'everyFrame' } : { kind: 'fixed' });
            actions.endGesture();
          }}
        >
          <option value="fixed">fixed</option>
          <option value="everyFrame">every frame</option>
          <option value="everyN">every N frames</option>
        </select>
        {mode.kind === 'everyN' && (
          <input
            type="number" className="txt n" aria-label="Frames per seed" min={1} max={9999} value={n}
            onChange={(e) => set({ kind: 'everyN', n: Math.max(1, Math.floor(+e.target.value) || 1) })}
          />
        )}
      </div>
    </div>
  );
}

function BaseMix() {
  const clip = useApp(currentClip);
  if (!clip) return null;
  return (
    <section className="panel">
      <div className="ph"><h2>Base mix</h2><span className="aux">how sources combine</span></div>
      <div className="params">
        <ParamList target={{ base: clip.id }} schema={BASE_PARAMS as unknown as ParamSchema} values={clip.base as Record<string, unknown>} />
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
          return (
            <div className={'fx' + (fx.on ? '' : ' off')} key={fx.id} data-fx={fx.type}>
              <header>
                <span className="idx">{String(i + 1).padStart(2, '0')}</span>
                <input type="checkbox" checked={fx.on} aria-label={'Enable ' + def.label} onChange={() => tryRun('effect.set', { effect: fx.id, on: !fx.on })} />
                <button type="button" className="name" aria-expanded={!!open[fx.id]} onClick={() => actions.toggleOpen(fx.id)}>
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
                  <ParamList target={{ effect: fx.id }} schema={def.params} values={fx.params} />
                </div>
              )}
            </div>
          );
        })}
        {!chain.length && <p className="hint">The chain is empty. Add an effect below.</p>}
      </div>
      <select aria-label="Add effect" value="" onChange={(e) => e.target.value && openCard(tryRun<string>('effect.add', { target, type: e.target.value }))}>
        <option value="">+ Add effect…</option>
        {EFFECT_LIST.map((e) => <option key={e.type} value={e.type}>{e.label}</option>)}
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
          id="compName" className="txt" value={comp.name}
          onChange={(e) => tryRun('comp.set', { comp: comp.id, name: e.target.value }, `name:${comp.id}`)}
          onBlur={() => actions.endGesture()}
        />
      </div>
      {!isMain && (
        <div className="prm wide">
          <span />
          <div className="colorpick">
            <button type="button" className="btn mini" onClick={() => tryRun('comp.setMain', { comp: comp.id })}>Make main</button>
            <button
              type="button" className="btn mini"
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

export function Rack() {
  const tab = useApp((s) => s.tab);
  const clip = useApp(currentClip);
  const compId = useApp((s) => currentComp(s).id);
  return (
    <div className="rack">
      <div className="tabs" role="tablist">
        <button type="button" role="tab" aria-selected={tab === 'clip'} className={tab === 'clip' ? 'on' : ''} onClick={() => store.setState({ tab: 'clip' })}>Clip</button>
        <button type="button" role="tab" aria-selected={tab === 'comp'} className={tab === 'comp' ? 'on' : ''} onClick={() => store.setState({ tab: 'comp' })}>Comp</button>
      </div>
      {tab === 'clip' ? (
        <>
          <Sources />
          <BaseMix />
          {clip ? <Chain title="Effect chain" aux="runs top to bottom" target={clip.id} /> : <p className="hint panel">Select a clip on the timeline to edit it.</p>}
        </>
      ) : (
        <>
          <CompPanel />
          <Chain title="Final chain" aux="runs on the composite" target={`final:${compId}`} />
        </>
      )}
    </div>
  );
}
