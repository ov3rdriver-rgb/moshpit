// The curve editor for a curve automation clip: click to add a point, drag to move, double-click to delete;
// pick a point to set its segment shape and tension. Presets fill the curve, optionally cycling on the beat.
import { patternValue, targetDef, type CurvePoint } from '@moshpit/engine';
import { framesPerBeat, gridLines, PRESETS, type Preset, type Project } from '@moshpit/project';
import { useRef, useState } from 'react';
import { targetLabel } from '../automate';
import { tryRun } from '../controller';
import { actions, currentComp, store, useApp } from '../store';

const W = 900, H = 260, PAD = 24;
const CYCLES: { label: string; beats: number | null }[] = [
  { label: 'whole clip', beats: null }, { label: '1/4 beat', beats: 0.25 }, { label: '1/2 beat', beats: 0.5 }, { label: '1 beat', beats: 1 },
  { label: '2 beats', beats: 2 }, { label: '1 bar', beats: 4 }, { label: '2 bars', beats: 8 }, { label: '4 bars', beats: 16 },
];

export function CurveEditor() {
  const id = useApp((s) => s.editingCurve);
  const found = useApp((s) => currentComp(s).automation.flatMap((t) => t.clips).find((c) => c.id === s.editingCurve));
  const pattern = useApp((s) => (found?.pattern ? s.project.patterns[found.pattern] : undefined));
  const comp = useApp(currentComp);
  const tempo = useApp((s) => s.project.tempo);
  const snapMode = useApp((s) => s.snap);
  const label = useApp((s) => (found ? targetLabel(s.project, currentComp(s), found.target) : ''));
  const linked = useApp((s) => (found?.pattern ? s.project.comps.reduce((n, c) => n + c.automation.reduce((m, t) => m + t.clips.filter((k) => k.pattern === found.pattern).length, 0), 0) : 0));
  const [sel, setSel] = useState(0);
  const [preset, setPreset] = useState<Preset>('sine');
  const [cycle, setCycle] = useState<number | null>(4);
  const [steps, setSteps] = useState(4);
  // A drag edits one point of a copy of the points, always from the project as it was when the drag began.
  const drag = useRef<{ base: Project; points: CurvePoint[]; index: number } | null>(null);
  const svg = useRef<SVGSVGElement>(null);
  if (!id || !found || !pattern) return null;

  const len = Math.max(pattern.length, 1);
  const def = targetDef(comp, found.target);
  const sx = (t: number) => PAD + (t / len) * (W - 2 * PAD), sy = (v: number) => PAD + (1 - v) * (H - 2 * PAD);
  const fpb = framesPerBeat(tempo, comp.fps);
  // Snap point times to 1/4 beats in beat or bar snap mode, else to whole frames.
  const snapT = (t: number) => (snapMode === 'beats' || snapMode === 'bars' ? Math.round(t / (fpb / 4)) * (fpb / 4) : Math.round(t));
  const toPoint = (e: { clientX: number; clientY: number }) => {
    const r = svg.current!.getBoundingClientRect();
    const t = ((e.clientX - r.left) / r.width * W - PAD) / (W - 2 * PAD) * len, v = 1 - ((e.clientY - r.top) / r.height * H - PAD) / (H - 2 * PAD);
    return { t: Math.max(0, Math.min(len, snapT(t))), v: Math.max(0, Math.min(1, v)) };
  };
  const setPoints = (points: CurvePoint[], from?: Project) =>
    from ? actions.runFrom(from, 'auto.setPoints', { clip: found.id, points }) : tryRun('auto.setPoints', { clip: found.id, points });
  const pts = pattern.points;
  const cur = pts[Math.min(sel, pts.length - 1)];
  const curve: string[] = [];
  for (let i = 0; i <= 300; i++) {
    const t = (i / 300) * len;
    curve.push(`${sx(t).toFixed(1)},${sy(patternValue(pattern, t)).toFixed(1)}`);
  }
  const show = (v: number) => {
    if (!def) return v.toFixed(2);
    if (def.kind === 'number') return (def.min + v * (def.max - def.min)).toFixed(def.step < 1 ? 2 : 0);
    if (def.kind === 'enum') return def.options[Math.min(def.options.length - 1, Math.floor(v * def.options.length))];
    return v >= 0.5 ? 'on' : 'off';
  };

  return (
    <div className="overlay curveedit" role="dialog" aria-label="Curve editor">
      <div className="ph">
        <h2>Curve · {label}</h2>
        <button type="button" className="btn" title="Close the curve editor (Esc)" onClick={() => store.setState({ editingCurve: null })}>Close</button>
      </div>
      <svg
        ref={svg} viewBox={`0 0 ${W} ${H}`} className="curvesvg"
        onPointerDown={(e) => {
          if ((e.target as Element).tagName === 'circle') return;
          // Click on empty space: add a point there and start dragging it.
          const q = toPoint(e), added = { ...q, shape: 'linear' as const, tension: 0 };
          const next = [...pts, added].sort((a, b) => a.t - b.t), index = next.indexOf(added);
          const base = store.getState().project;
          setPoints(next, base);
          setSel(index);
          drag.current = { base, points: next, index };
          (e.currentTarget as Element).setPointerCapture(e.pointerId);
        }}
        onPointerMove={(e) => {
          const d = drag.current;
          if (!d) return;
          const q = toPoint(e);
          setPoints(d.points.map((x, i) => (i === d.index ? { ...x, ...q } : x)), d.base);
        }}
        onPointerUp={() => {
          drag.current = null;
        }}
        onDoubleClick={(e) => {
          // Double-click deletes the nearest point (within 12 px); the pointer is captured, so this lands on the svg.
          const r = svg.current!.getBoundingClientRect(), k = W / r.width;
          const x = (e.clientX - r.left) * k, y = (e.clientY - r.top) * k;
          let best = -1, dist = 12 * k;
          pts.forEach((q, i) => {
            const d = Math.hypot(sx(q.t) - x, sy(q.v) - y);
            if (d < dist) { best = i; dist = d; }
          });
          if (best >= 0 && pts.length > 1) {
            setPoints(pts.filter((_, j) => j !== best));
            setSel(0);
          }
        }}
      >
        {gridLines(tempo, comp.fps, 0, len, len / fpb > 32 ? 'bar' : 'beat').map((g) => (
          <line key={g.frame} x1={sx(g.frame)} x2={sx(g.frame)} y1={PAD} y2={H - PAD} className={g.beat % tempo.beatsPerBar === 0 ? 'bar' : 'beat'} />
        ))}
        <rect x={PAD} y={PAD} width={W - 2 * PAD} height={H - 2 * PAD} className="frame" />
        <polyline points={curve.join(' ')} className="line" />
        {pts.map((q, i) => (
          <circle
            key={i} cx={sx(q.t)} cy={sy(q.v)} r={i === sel ? 7 : 5} className={i === sel ? 'sel' : ''}
            onPointerDown={(e) => {
              e.stopPropagation();
              setSel(i);
              drag.current = { base: store.getState().project, points: pts, index: i };
              svg.current!.setPointerCapture(e.pointerId);
            }}
          >
            <title>{`${(q.t / fpb).toFixed(2)} beats · ${show(q.v)} (double-click to delete)`}</title>
          </circle>
        ))}
      </svg>
      <div className="curvebar">
        <div className="ctl">
          <label htmlFor="ptshape">segment</label>
          <select
            id="ptshape" title="How the curve moves from the selected point to the next" value={cur.shape}
            onChange={(e) => setPoints(pts.map((x, i) => (i === sel ? { ...x, shape: e.target.value as CurvePoint['shape'] } : x)))}
          >
            <option value="linear">linear</option>
            <option value="curve">curve</option>
            <option value="hold">hold (step)</option>
          </select>
          {cur.shape === 'curve' && (
            <input
              type="range" aria-label="Tension" title="Tension: left eases out (fast then slow), right eases in (slow then fast)" min={-1} max={1} step={0.05} value={cur.tension}
              onChange={(e) => tryRun('auto.setPoints', { clip: found.id, points: pts.map((x, i) => (i === sel ? { ...x, tension: +e.target.value } : x)) }, `tension:${found.id}`)}
              onPointerUp={() => actions.endGesture()}
            />
          )}
          <span className="aux">point {sel + 1}/{pts.length}: {show(cur.v)}</span>
        </div>
        <div className="ctl">
          <label htmlFor="preset">preset</label>
          <select id="preset" title="A shape to fill the curve with" value={preset} onChange={(e) => setPreset(e.target.value as Preset)}>
            {PRESETS.map((p) => <option key={p}>{p}</option>)}
          </select>
          <select aria-label="Cycle" title="How long one cycle of the preset lasts (it repeats across the clip)" value={String(cycle)} onChange={(e) => setCycle(e.target.value === 'null' ? null : +e.target.value)}>
            {CYCLES.map((c) => <option key={c.label} value={String(c.beats)}>{c.label}</option>)}
          </select>
          {preset === 'random steps' && (
            <input type="number" className="txt n" aria-label="Steps" title="Random steps per cycle" min={1} max={64} value={steps} onChange={(e) => setSteps(Math.max(1, +e.target.value || 1))} />
          )}
          <button
            type="button" className="btn mini" title="Replace the curve with this preset"
            onClick={() => tryRun('auto.preset', { clip: found.id, preset, ...(cycle ? { beats: cycle } : {}), steps })}
          >
            Apply
          </button>
        </div>
        <div className="ctl">
          <label title="Repeat the curve across the clip">
            <input type="checkbox" checked={!!found.loop} title="Repeat the curve across the clip" onChange={(e) => tryRun('auto.setClip', { clip: found.id, loop: e.target.checked })} /> loop
          </label>
          {linked > 1 && (
            <button type="button" className="btn mini" title={`This curve is shared by ${linked} clips; give this one its own copy`} onClick={() => tryRun('auto.makeUnique', { clip: found.id })}>
              Make unique (linked ×{linked})
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
