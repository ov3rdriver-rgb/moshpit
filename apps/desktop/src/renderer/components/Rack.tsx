import { BASE_PARAMS, EFFECT_LIST, EFFECTS, type ParamSchema, type SeedMode } from '@moshpit/engine';
import { useState } from 'react';
import { addBrowserFiles, addImagesDialog, relink } from '../controller';
import { isAvailable, mediaUrl } from '../media';
import { actions, store, useApp, type ResampleMode } from '../store';
import { ParamList } from './Params';

function Sources() {
  const sources = useApp((s) => s.doc.sources);
  const mode = useApp((s) => s.resampleMode);
  const [over, setOver] = useState(false);
  const strips = useApp((s) => s.strips);
  const video = sources.find((s) => s.video);
  const samples = sources.length > 0 && sources.every((s) => s.origin === 'sample');
  return (
    <section className="panel">
      <div className="ph">
        <h2>Sources</h2>
        <span className="aux">{`${sources.length} source${sources.length === 1 ? '' : 's'}`}</span>
      </div>
      <div className="prm wide">
        <label htmlFor="resMode">Resample</label>
        <select
          id="resMode"
          value={mode}
          onChange={(e) => store.setState({ resampleMode: e.target.value as ResampleMode })}
        >
          <option value="add">adds to sources</option>
          <option value="replace">replaces all sources</option>
          <option value="first">replaces source 1</option>
        </select>
      </div>
      <button
        type="button"
        className={'drop' + (over ? ' over' : '')}
        onClick={addImagesDialog}
        onDragEnter={(e) => {
          e.preventDefault();
          setOver(true);
        }}
        onDragOver={(e) => {
          e.preventDefault();
          setOver(true);
        }}
        onDragLeave={() => setOver(false)}
        onDrop={(e) => {
          e.preventDefault();
          e.stopPropagation();
          setOver(false);
          addBrowserFiles(e.dataTransfer.files);
        }}
      >
        Drop images or a video here, or click to add
      </button>
      <div className="thumbs">
        {sources.map((s, i) => {
          const ok = isAvailable(s);
          return (
            <div className={'th' + (ok ? '' : ' missing') + (s.video ? ' vid' : '')} key={s.id} title={s.name}>
              {ok ? (
                s.video ? (
                  <div className="vthumb" style={strips[s.hash] ? { backgroundImage: `url(${strips[s.hash]})` } : undefined}>
                    <span>▶ {s.video.duration.toFixed(1)}s</span>
                  </div>
                ) : (
                  <img src={mediaUrl(s.hash)} alt={s.name} />
                )
              ) : (
                <button type="button" className="relink" onClick={() => relink(s)}>
                  Relink {s.name}
                </button>
              )}
              <span className="n">{i + 1}</span>
              <div className="thb">
                <button
                  type="button"
                  aria-label={`Move ${s.name} earlier`}
                  disabled={i === 0}
                  onClick={() => actions.moveSource(i, -1)}
                >
                  ‹
                </button>
                <button
                  type="button"
                  aria-label={`Move ${s.name} later`}
                  disabled={i === sources.length - 1}
                  onClick={() => actions.moveSource(i, 1)}
                >
                  ›
                </button>
                <button
                  type="button"
                  aria-label={`Remove ${s.name}`}
                  className="x"
                  onClick={() => actions.removeSource(i)}
                >
                  ✕
                </button>
              </div>
            </div>
          );
        })}
      </div>
      {video && (
        <div className="prm">
          <label htmlFor="vin">Video in</label>
          <input
            type="range" id="vin" min={0} max={Math.max(0, video.video!.duration - 0.04)} step={0.04} value={video.in ?? 0}
            onChange={(e) => actions.setSourceIn(video.id, +e.target.value)}
            onPointerUp={() => actions.endGesture()}
          />
          <output htmlFor="vin">{(video.in ?? 0).toFixed(2)}s</output>
        </div>
      )}
      {samples && (
        <div className="tag">Showing generated sample images. Your first upload replaces them.</div>
      )}
    </section>
  );
}

/** How the instance's randomness changes over time (only matters for comps longer than one frame). */
function SeedModeControl({ id, mode }: { id: string; mode: SeedMode }) {
  const anim = useApp((s) => s.doc.timing.frames > 1);
  if (!anim) return null;
  const n = mode.kind === 'everyN' ? mode.n : 4;
  return (
    <div className="prm wide seedmode">
      <label htmlFor={`${id}-seedmode`}>Seed</label>
      <div className="colorpick">
        <select
          id={`${id}-seedmode`} value={mode.kind}
          onChange={(e) => {
            const k = e.target.value;
            actions.setSeedMode(id, k === 'everyN' ? { kind: 'everyN', n } : k === 'everyFrame' ? { kind: 'everyFrame' } : { kind: 'fixed' });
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
            onChange={(e) => actions.setSeedMode(id, { kind: 'everyN', n: Math.max(1, Math.floor(+e.target.value) || 1) })}
          />
        )}
      </div>
    </div>
  );
}

function BaseMix() {
  const base = useApp((s) => s.doc.still.clip.base) as Record<string, unknown>;
  return (
    <section className="panel">
      <div className="ph">
        <h2>Base mix</h2>
        <span className="aux">how sources combine</span>
      </div>
      <div className="params">
        <ParamList scope="base" schema={BASE_PARAMS as unknown as ParamSchema} values={base} />
      </div>
    </section>
  );
}

function Chain() {
  const chain = useApp((s) => s.doc.still.clip.chain);
  const open = useApp((s) => s.open);
  const notes = useApp((s) => s.notes);
  return (
    <section className="panel">
      <div className="ph">
        <h2>Effect chain</h2>
        <span className="aux">runs top to bottom</span>
      </div>
      <div className="stack">
        {chain.map((fx, i) => {
          const def = EFFECTS[fx.type];
          const ib = (t: string, label: string, fn: () => void, dis = false) => (
            <button type="button" className="ib" aria-label={label} title={label} disabled={dis} onClick={fn}>
              {t}
            </button>
          );
          return (
            <div className={'fx' + (fx.on ? '' : ' off')} key={fx.id} data-fx={fx.type}>
              <header>
                <span className="idx">{String(i + 1).padStart(2, '0')}</span>
                <input
                  type="checkbox"
                  checked={fx.on}
                  aria-label={'Enable ' + def.label}
                  onChange={() => actions.toggleEffect(fx.id)}
                />
                <button
                  type="button"
                  className="name"
                  aria-expanded={!!open[fx.id]}
                  onClick={() => actions.toggleOpen(fx.id)}
                >
                  {def.label}
                  <span>{fx.on ? (notes[fx.id] ?? '') : 'off'}</span>
                </button>
                {ib('↑', 'Move up', () => actions.moveEffect(fx.id, -1), i === 0)}
                {ib('↓', 'Move down', () => actions.moveEffect(fx.id, 1), i === chain.length - 1)}
                {ib('⧉', 'Duplicate', () => actions.duplicateEffect(fx.id))}
                {ib('✕', 'Remove', () => actions.removeEffect(fx.id))}
              </header>
              {open[fx.id] && (
                <div className="body">
                  <SeedModeControl id={fx.id} mode={fx.seedMode} />
                  <ParamList scope={fx.id} schema={def.params} values={fx.params} />
                </div>
              )}
            </div>
          );
        })}
        {!chain.length && <p className="hint">The chain is empty. Add an effect below.</p>}
      </div>
      <select
        aria-label="Add effect"
        value=""
        onChange={(e) => e.target.value && actions.addEffect(e.target.value)}
      >
        <option value="">+ Add effect…</option>
        {EFFECT_LIST.map((e) => (
          <option key={e.type} value={e.type}>
            {e.label}
          </option>
        ))}
      </select>
    </section>
  );
}

export function Rack() {
  return (
    <div className="rack">
      <Sources />
      <BaseMix />
      <Chain />
    </div>
  );
}
