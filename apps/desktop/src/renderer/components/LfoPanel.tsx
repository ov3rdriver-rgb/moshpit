// The LFO animator under a setting (Mosh Pro's wave button): shape, speed, sweep, phase, chance and window.
import { LFO_RATES, LFO_SHAPES, type Lfo } from '@moshpit/engine';
import { setDrafting, tryRun } from '../controller';
import { actions } from '../store';
import type { ParamTarget } from './Params';

const RATE_LABEL = (r: number) => (r < 1 ? `1/${1 / r}` : String(r));
/**
 * Tempo sync as in music software: one cycle every note division or every n bars. 1/4 is a quarter note (one
 * beat), 1/8 half a beat, and so on; bars follow the time signature. Stored as the model's rate per beat or bar.
 */
const DIVISIONS: { label: string; sync: 'beat' | 'bar'; rate: number }[] = [
  { label: '1/32', sync: 'beat', rate: 8 }, { label: '1/16', sync: 'beat', rate: 4 }, { label: '1/8', sync: 'beat', rate: 2 },
  { label: '1/4', sync: 'beat', rate: 1 }, { label: '1/2', sync: 'beat', rate: 0.5 },
  { label: '1 bar', sync: 'bar', rate: 1 }, { label: '2 bars', sync: 'bar', rate: 0.5 }, { label: '4 bars', sync: 'bar', rate: 0.25 }, { label: '8 bars', sync: 'bar', rate: 0.125 },
];
const divisionOf = (l: Lfo) => DIVISIONS.find((d) => d.sync === l.sync && Math.abs(d.rate - l.rate) < 1e-9);
const SYNC_TIP: Record<string, string> = {
  tempo: 'Synced to the comp tempo: one cycle per note division or per bars (1/4 is one beat)',
  clip: 'Cycles per clip: the motion loops cleanly over the clip',
  second: 'Cycles per second',
};

/** Write one or more animator fields (slider drags merge into one undo step). */
export function animate(target: ParamTarget, param: string, lfo: Partial<Lfo> | null, gesture = false) {
  const where = 'effect' in target ? { effect: target.effect } : 'media' in target ? { media: target.media } : { clip: target.base };
  const owner = 'effect' in target ? target.effect : 'media' in target ? target.media : target.base;
  const key = gesture ? `lfo:${owner}:${param}` : undefined;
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
  const tempoSynced = lfo.sync === 'beat' || lfo.sync === 'bar', division = divisionOf(lfo);
  return (
    <div className="lfo" data-lfo={param}>
      <div className="lfo-row">
        <select title="Shape: how the value moves. Step holds a random value per cycle, noise drifts smoothly, random jumps every frame" value={lfo.shape} onChange={(e) => set({ shape: e.target.value as Lfo['shape'] })}>
          {LFO_SHAPES.map((s) => <option key={s}>{s}</option>)}
        </select>
        <select
          aria-label="Sync" title={SYNC_TIP[tempoSynced ? 'tempo' : lfo.sync]} value={tempoSynced ? 'tempo' : lfo.sync}
          onChange={(e) => set(e.target.value === 'tempo' ? { sync: 'beat', rate: 1 } : { sync: e.target.value as Lfo['sync'], rate: 1 })}
        >
          <option value="tempo" title={SYNC_TIP.tempo}>tempo</option>
          <option value="clip" title={SYNC_TIP.clip}>per clip</option>
          <option value="second" title={SYNC_TIP.second}>per second</option>
        </select>
        {tempoSynced ? (
          <select
            aria-label="Division" title="Cycle length: a note division (1/4 is one beat) or bars" value={division?.label ?? 'custom'}
            onChange={(e) => { const d = DIVISIONS.find((x) => x.label === e.target.value); if (d) set({ sync: d.sync, rate: d.rate }); }}
          >
            {DIVISIONS.map((d) => <option key={d.label} value={d.label}>{d.label}</option>)}
            {!division && <option value="custom">{RATE_LABEL(lfo.rate)}× per {lfo.sync}</option>}
          </select>
        ) : (
          <select aria-label="Rate" title={lfo.sync === 'clip' ? 'Cycles over the clip' : 'Cycles per second'} value={String(lfo.rate)} onChange={(e) => set({ rate: +e.target.value })}>
            {[...new Set([...LFO_RATES, lfo.rate])].sort((a, b) => a - b).map((r) => <option key={r} value={String(r)}>{RATE_LABEL(r)}{lfo.sync === 'second' ? ' Hz' : '×'}</option>)}
          </select>
        )}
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
