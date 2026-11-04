// Param panels generated from engine schemas: one control per param kind, nothing hand-built.
import { compBases, compEffects, macroOf, paramHelp, type AutoTarget, type ParamDef, type ParamSchema } from '@moshpit/engine';
import { setDrafting, setStatus, tryRun } from '../controller';
import { sourceName } from '../names';
import { clipsFor, liveValue } from '../automate';
import { useState } from 'react';
import { actions, currentClip, currentComp, store, useApp } from '../store';
import { animate, LfoPanel } from './LfoPanel';

const wrap = (v: number, n: number) => ((v % n) + n) % n;

/** Where a param list writes: an effect instance, a clip's base mix (and fit), or a generator media item. */
export type ParamTarget = { effect: string } | { base: string } | { media: string };

function setValue(t: ParamTarget, key: string, value: unknown) {
  if ('effect' in t) tryRun('param.set', { effect: t.effect, key, value }, `param:${t.effect}:${key}`);
  else if ('media' in t) tryRun('media.set', { media: t.media, generator: { params: { [key]: value } } }, `gen:${t.media}:${key}`);
  else tryRun('base.set', { clip: t.base, key, value }, `base:${t.base}:${key}`);
}

/** A font name, typed or picked from the machine's installed fonts; the box shows the font itself. */
function FontInput({ id, tip, value, set }: { id: string; tip: string; value: string; set: (v: string) => void }) {
  const fonts = useApp((s) => s.fonts);
  return (
    <>
      <input
        type="text" className="txt font" id={id} list={`${id}-list`} title={tip + (fonts.length ? ` (${fonts.length} installed fonts to pick from)` : '')} value={value}
        style={{ fontFamily: value ? `"${value.replace(/"/g, '')}"` : undefined }}
        onChange={(e) => set(e.target.value)} onBlur={() => actions.endGesture()}
      />
      <datalist id={`${id}-list`}>
        {fonts.map((f) => <option key={f} value={f} />)}
      </datalist>
    </>
  );
}

function ParamControlInner({ target, k, def, value, help, pickY }: { target: ParamTarget; k: string; def: ParamDef; value: unknown; help?: string; pickY?: string }) {
  const scope = 'effect' in target ? target.effect : 'media' in target ? `gen-${target.media}` : `base-${target.base}`;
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
      const pickingPoint = 'effect' in target && def.pick === 'x' && pickY && picking?.effect === target.effect && picking.key === k;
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
          {'effect' in target && def.pick === 'x' && pickY && (
            <button
              type="button" className={'btn mini pickpt' + (pickingPoint ? ' on' : '')} title="Click a point in the monitor to set this (Esc cancels)"
              onClick={() => {
                store.setState({ picking: pickingPoint ? null : { effect: target.effect, key: k, point: { y: pickY } } });
                setStatus(pickingPoint ? 'Point pick cancelled' : 'Click the image to pick the point', pickingPoint ? '' : 'busy');
              }}
            >
              Pick point
            </button>
          )}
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
          {def.multiline ? (
            <textarea className="txt" id={id} title={tip + ' (Enter for a new line)'} rows={Math.min(6, Math.max(2, String(value).split('\n').length))} value={value as string} onChange={(e) => set(e.target.value)} onBlur={() => actions.endGesture()} />
          ) : def.suggest === 'fonts' ? (
            <FontInput id={id} tip={tip} value={value as string} set={set} />
          ) : (
            <input type="text" className="txt" id={id} title={tip} value={value as string} onChange={(e) => set(e.target.value)} onBlur={() => actions.endGesture()} />
          )}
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
const automatable = (d: ParamDef) => d.kind === 'number' || d.kind === 'enum' || d.kind === 'bool';

/**
 * A param control with automation: right-click for "Automate"; automated params are marked and show their
 * value at the playhead (what the render uses).
 */
function ParamControl(props: { target: ParamTarget; k: string; def: ParamDef; value: unknown; help?: string; pickY?: string }) {
  const { target, k, def } = props;
  const auto: AutoTarget | null = 'effect' in target ? { effect: target.effect, param: k } : 'base' in target ? { base: target.base, param: k } : { media: target.media, param: k };
  const curves = useApp((s) => !!auto && clipsFor(currentComp(s), auto).length > 0);
  const lfo = useApp((s) => {
    const comp = currentComp(s);
    if ('media' in target) return s.project.media.find((m) => m.id === target.media)?.generator?.anim?.[k];
    if ('base' in target) return compBases(comp).find((b) => b.id === target.base)?.baseAnim?.[k];
    return compEffects(comp).find((f) => f.id === target.effect)?.anim?.[k];
  });
  const [open, setOpen] = useState(false);
  const macro = useApp((s) => (auto ? macroOf(currentComp(s), auto)?.macro.name ?? null : null));
  const automated = curves || !!lfo || !!macro;
  const live = useApp((s) => (automated && auto ? liveValue(s.project, currentComp(s), s.frame, auto) : undefined));
  const canAnimate = !!auto && automatable(def) && def.animatable;
  const fmt = (v: unknown) => (typeof v === 'number' ? (def.kind === 'number' && def.step < 1 ? v.toFixed(2) : String(v)) : String(v));
  return (
    <div
      className={'pwrap' + (automated ? ' automated' : '') + (canAnimate ? ' animatable' : '')}
      onContextMenu={(e) => {
        if (!auto || !automatable(def)) return;
        e.preventDefault();
        store.setState({ menu: { x: e.clientX, y: e.clientY, target: auto } });
      }}
    >
      <ParamControlInner {...props} />
      {canAnimate && (
        <button
          type="button" className={'wavebtn' + (lfo ? ' on' : '') + (open ? ' open' : '')} aria-pressed={!!lfo}
          title={lfo ? `Animated (${lfo.shape}): click to show or hide the animator` : 'media' in target ? 'Animate: sweep this setting over time with an LFO (on comp time)' : 'Animate: sweep this setting over time with an LFO'}
          onClick={() => {
            if (!lfo) animate(target, k, {});
            setOpen(!lfo || !open);
          }}
        >
          ∿
        </button>
      )}
      {lfo && open && <LfoPanel target={target} param={k} lfo={lfo} />}
      {automated && (
        <span className="autobadge" title={macro && !curves ? `Turned by the macro "${macro}" (Comp tab): this is its value now (right-click to unmap)` : 'Automated: this is its value at the playhead (right-click for automation)'}>
          {macro && !curves ? '◉' : '◆'} {fmt(live)}
        </span>
      )}
    </div>
  );
}

export function ParamList({ target, schema, values, helpFor }: { target: ParamTarget; schema: ParamSchema; values: Record<string, unknown>; helpFor: string }) {
  return (
    <>
      {Object.entries(schema).map(([k, def]) =>
        def.visibleWhen && !def.visibleWhen(values) ? null : (
          <ParamControl
            key={k} target={target} k={k} def={def} value={values[k]} help={paramHelp(helpFor, k)}
            // The x of a pickable point knows its y, so one button sets both.
            pickY={def.kind === 'number' && def.pick === 'x' ? Object.entries(schema).find(([, d]) => d.kind === 'number' && d.pick === 'y')?.[0] : undefined}
          />
        ),
      )}
    </>
  );
}
