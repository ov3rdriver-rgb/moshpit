// The LFO animator under a setting (Mosh Pro's wave button): shape, speed, sweep, phase, chance and window.
import { LFO_RATES, LFO_SHAPES, LFO_SYNCS, type Lfo } from '@moshpit/engine';
import { setDrafting, tryRun } from '../controller';
import { actions } from '../store';
import type { ParamTarget } from './Params';

const RATE_LABEL = (r: number) => (r < 1 ? `1/${1 / r}` : String(r));
const SYNC_TIP: Record<string, string> = {
  clip: 'Cycles per clip: the motion loops cleanly over the clip',
  beat: 'Cycles per beat of the comp tempo',
  bar: 'Cycles per bar of the comp tempo',
  second: 'Cycles per second',
};

/** Write one or more animator fields (slider drags merge into one undo step). */
export function animate(target: ParamTarget, param: string, lfo: Partial<Lfo> | null, gesture = false) {
  const where = 'effect' in target ? { effect: target.effect } : { clip: target.base };
  const key = gesture ? `lfo:${'effect' in target ? target.effect : target.base}:${param}` : undefined;
  tryRun('param.animate', { ...where, param, lfo }, key);
  if (!gesture) actions.endGesture();
}

export function LfoPanel({ target, param, lfo }: { target: ParamTarget; param: string; lfo: Lfo }) {
  const set = (o: Partial<Lfo>) => animate(target, param, o);
  const slide = (k: keyof Lfo, label: string, tip: string) => (
    <label className="lfo-s" title={tip}>
      <span>{label}</span>
      <input
        type="range" min={0} max={1} step={0.01} value={lfo[k] as number}
        onPointerDown={() => setDrafting(true)} onPointerUp={() => setDrafting(false)} onKeyUp={() => actions.endGesture()}
        onChange={(e) => animate(target, param, { [k]: +e.target.value }, true)}
      />
      <output>{(lfo[k] as number).toFixed(2)}</output>
    </label>
  );
  const random = lfo.shape === 'step' || lfo.shape === 'random';
  return (
    <div className="lfo" data-lfo={param}>
      <div className="lfo-row">
        <select title="Shape: how the value moves. Step holds a random value per cycle, noise drifts smoothly, random jumps every frame" value={lfo.shape} onChange={(e) => set({ shape: e.target.value as Lfo['shape'] })}>
          {LFO_SHAPES.map((s) => <option key={s}>{s}</option>)}
        </select>
        <select title="Speed: cycles per unit" value={String(lfo.rate)} onChange={(e) => set({ rate: +e.target.value })}>
          {[...new Set([...LFO_RATES, lfo.rate])].sort((a, b) => a - b).map((r) => <option key={r} value={String(r)}>{RATE_LABEL(r)}×</option>)}
        </select>
        <select title={`Per: ${SYNC_TIP[lfo.sync]}`} value={lfo.sync} onChange={(e) => set({ sync: e.target.value as Lfo['sync'] })}>
          {LFO_SYNCS.map((s) => <option key={s} value={s} title={SYNC_TIP[s]}>per {s}</option>)}
        </select>
        <button type="button" className="btn mini" title="Remove the animator: the setting goes back to its slider value" onClick={() => animate(target, param, null)}>✕</button>
      </div>
      {slide('min', 'min', 'Min: the bottom of the sweep, as a share of the setting\'s range')}
      {slide('max', 'max', 'Max: the top of the sweep (below min runs it upside down)')}
      {slide('phase', 'phase', 'Phase: where in the cycle it starts')}
      {random && slide('chance', 'chance', 'Chance: how likely the value changes at each step')}
      {slide('from', 'from', 'From: where in the clip the animator starts (before that the slider applies)')}
      {slide('to', 'to', 'To: where in the clip the animator stops')}
    </div>
  );
}
