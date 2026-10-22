// Param panels generated from engine schemas: one control per param kind, nothing hand-built.
import type { ParamDef, ParamSchema } from '@moshpit/engine';
import { setDrafting, setStatus } from '../controller';
import { actions, store, useApp, type Scope } from '../store';

const wrap = (v: number, n: number) => ((v % n) + n) % n;

function ParamControl({ scope, k, def, value }: { scope: Scope; k: string; def: ParamDef; value: unknown }) {
  const id = `${scope}-${k}`;
  const set = (v: unknown) => actions.setParam(scope, k, v);
  const sources = useApp((s) => s.doc.sources);
  const picking = useApp((s) => s.picking);
  const label = <label htmlFor={id}>{def.label}</label>;

  switch (def.kind) {
    case 'number': {
      const fmt = (v: number) => (def.step < 1 ? v.toFixed(2) : String(v));
      return (
        <div className="prm">
          {label}
          <input
            type="range"
            id={id}
            min={def.min}
            max={def.max}
            step={def.step}
            value={value as number}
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
          <select id={id} value={value as string} onChange={(e) => set(e.target.value)}>
            {def.options.map((o) => (
              <option key={o}>{o}</option>
            ))}
          </select>
        </div>
      );
    case 'source': {
      const v = value as number,
        n = Math.max(1, sources.length);
      return (
        <div className="prm wide">
          {label}
          <select
            id={id}
            value={String(v < 0 && def.allowSelf ? -1 : wrap(v, n))}
            onChange={(e) => set(+e.target.value)}
          >
            {def.allowSelf && <option value="-1">this frame</option>}
            {sources.map((s, i) => (
              <option key={s.id} value={String(i)}>{`${i + 1} · ${s.name}`}</option>
            ))}
          </select>
        </div>
      );
    }
    case 'color': {
      const active = picking?.scope === scope && picking.key === k;
      return (
        <div className="prm wide">
          {label}
          <div className="colorpick">
            <input type="color" id={id} value={value as string} onChange={(e) => set(e.target.value)} />
            <button
              type="button"
              className={'btn mini' + (active ? ' on' : '')}
              onClick={() => {
                store.setState({ picking: active ? null : { scope, key: k } });
                setStatus(
                  active ? 'Colour pick cancelled' : 'Click the image to pick a colour',
                  active ? '' : 'busy',
                );
              }}
            >
              Pick from image
            </button>
          </div>
        </div>
      );
    }
    case 'text':
      return (
        <div className="prm wide">
          {label}
          <input
            type="text"
            className="txt"
            id={id}
            value={value as string}
            onChange={(e) => set(e.target.value)}
            onBlur={() => actions.endGesture()}
          />
        </div>
      );
    case 'bool':
      return (
        <div className="prm wide">
          {label}
          <input type="checkbox" id={id} checked={!!value} onChange={(e) => set(e.target.checked)} />
        </div>
      );
  }
}

export function ParamList({
  scope,
  schema,
  values,
}: {
  scope: Scope;
  schema: ParamSchema;
  values: Record<string, unknown>;
}) {
  return (
    <>
      {Object.entries(schema).map(([k, def]) =>
        def.visibleWhen && !def.visibleWhen(values) ? null : (
          <ParamControl key={k} scope={scope} k={k} def={def} value={values[k]} />
        ),
      )}
    </>
  );
}
