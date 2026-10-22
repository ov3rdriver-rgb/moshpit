// Param panels generated from engine schemas: one control per param kind, nothing hand-built.
import { paramHelp, type ParamDef, type ParamSchema } from '@moshpit/engine';
import { setDrafting, setStatus, tryRun } from '../controller';
import { sourceName } from '../names';
import { actions, currentClip, store, useApp } from '../store';

const wrap = (v: number, n: number) => ((v % n) + n) % n;

/** Where a param list writes: an effect instance, or a clip's base mix. */
export type ParamTarget = { effect: string } | { base: string };

function setValue(t: ParamTarget, key: string, value: unknown) {
  if ('effect' in t) tryRun('param.set', { effect: t.effect, key, value }, `param:${t.effect}:${key}`);
  else tryRun('base.set', { clip: t.base, key, value }, `base:${t.base}:${key}`);
}

function ParamControl({ target, k, def, value, help }: { target: ParamTarget; k: string; def: ParamDef; value: unknown; help?: string }) {
  const scope = 'effect' in target ? target.effect : `base-${target.base}`;
  const id = `${scope}-${k}`;
  const set = (v: unknown) => setValue(target, k, v);
  const sourceCount = useApp((s) => currentClip(s)?.sources.length ?? 0);
  const sourceNames = useApp((s) => {
    const c = currentClip(s);
    return (c?.sources ?? []).map((x) => sourceName(s.project, x)).join('\u0000');
  });
  const picking = useApp((s) => s.picking);
  const tip =
    (help ?? def.label) +
    (def.kind === 'number' ? ` (${def.min} to ${def.max}, now ${def.step < 1 ? (value as number).toFixed(2) : value})` : '');
  const label = <label htmlFor={id} title={tip}>{def.label}</label>;

  switch (def.kind) {
    case 'number': {
      const fmt = (v: number) => (def.step < 1 ? v.toFixed(2) : String(v));
      return (
        <div className="prm" title={tip}>
          {label}
          <input
            type="range" id={id} min={def.min} max={def.max} step={def.step} value={value as number}
            onPointerDown={() => setDrafting(true)}
            onPointerUp={() => setDrafting(false)}
            onKeyUp={() => actions.endGesture()}
            onChange={(e) => set(+e.target.value)}
          />
          <output htmlFor={id}>{fmt(value as number)}</output>
        </div>
      );
    }
    case 'enum':
      return (
        <div className="prm wide">
          {label}
          <select id={id} title={tip} value={value as string} onChange={(e) => { set(e.target.value); actions.endGesture(); }}>
            {def.options.map((o) => <option key={o}>{o}</option>)}
          </select>
        </div>
      );
    case 'source': {
      const v = value as number, n = Math.max(1, sourceCount), names = sourceNames ? sourceNames.split('\u0000') : [];
      return (
        <div className="prm wide">
          {label}
          <select id={id} title={tip} value={String(v < 0 && def.allowSelf ? -1 : wrap(v, n))} onChange={(e) => { set(+e.target.value); actions.endGesture(); }}>
            {def.allowSelf && <option value="-1">this frame</option>}
            {names.map((name, i) => <option key={i} value={String(i)}>{`${i + 1} · ${name}`}</option>)}
          </select>
        </div>
      );
    }
    case 'color': {
      const active = 'effect' in target && picking?.effect === target.effect && picking.key === k;
      return (
        <div className="prm wide">
          {label}
          <div className="colorpick">
            <input type="color" id={id} title={tip} value={value as string} onChange={(e) => set(e.target.value)} />
            {'effect' in target && (
              <button
                type="button" className={'btn mini' + (active ? ' on' : '')} title="Click a pixel in the monitor to use its colour (Esc cancels)"
                onClick={() => {
                  store.setState({ picking: active ? null : { effect: target.effect, key: k } });
                  setStatus(active ? 'Colour pick cancelled' : 'Click the image to pick a colour', active ? '' : 'busy');
                }}
              >
                Pick from image
              </button>
            )}
          </div>
        </div>
      );
    }
    case 'text':
      return (
        <div className="prm wide">
          {label}
          <input type="text" className="txt" id={id} title={tip} value={value as string} onChange={(e) => set(e.target.value)} onBlur={() => actions.endGesture()} />
        </div>
      );
    case 'bool':
      return (
        <div className="prm wide">
          {label}
          <input type="checkbox" id={id} title={tip} checked={!!value} onChange={(e) => { set(e.target.checked); actions.endGesture(); }} />
        </div>
      );
  }
}

/** `helpFor` is the help table key: an effect type, or 'base' for the base mix. */
export function ParamList({ target, schema, values, helpFor }: { target: ParamTarget; schema: ParamSchema; values: Record<string, unknown>; helpFor: string }) {
  return (
    <>
      {Object.entries(schema).map(([k, def]) =>
        def.visibleWhen && !def.visibleWhen(values) ? null : <ParamControl key={k} target={target} k={k} def={def} value={values[k]} help={paramHelp(helpFor, k)} />,
      )}
    </>
  );
}
